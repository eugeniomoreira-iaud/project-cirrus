//! Full-resolution LAS/LAZ export of one or more clouds into a single file.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufWriter, Seek, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use rayon::prelude::*;

use crate::edits::{merge_classes, ClassIndex, Layer};
use crate::field::FieldFile;
use crate::{CancelToken, Error, Octree, Result};

/// One cloud to export: its octree, the layers that reclassify it and where it sits.
#[derive(Clone, Debug)]
pub struct ExportCloud {
    pub octree: Arc<Octree>,
    /// The cloud's active layers, in stack order.
    pub layers: Vec<Layer>,
    /// Column-major, as `LassoGeometry::local_to_clip`; maps local metres
    /// (relative to `metadata.offset`) to world. Assumed to be a similarity
    /// (rotation, translation and one uniform scale): the LAS step per axis
    /// is taken from the length of the matching column.
    pub local_to_world: [[f64; 4]; 4],
    /// One per `ExportOptions::fields`; None writes NaN.
    pub fields: Vec<Option<FieldSource>>,
}

/// Where a cloud's values for one exported field come from.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldSource {
    /// A `.field` file of the cloud's cache.
    File(PathBuf),
    /// The extra attribute of this name stored in the cloud's cache.
    Extra(String),
}

/// A scalar field written as a float extra byte.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportField {
    pub name: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportOptions {
    /// Class indices whose export toggle is on.
    pub classes: Vec<ClassIndex>,
    pub rgb: bool,
    pub laz: bool,
    pub fields: Vec<ExportField>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportSummary {
    pub points: u64,
    pub scale: [f64; 3],
    pub offset: [f64; 3],
}

fn las_error(error: las::Error) -> Error {
    Error::Invalid(format!("LAS write failed: {error}"))
}

/// `text` cut to at most `max` bytes on a char boundary.
pub fn cut_bytes(text: &str, max: usize) -> &str {
    let end = (0..=max.min(text.len()))
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    &text[..end]
}

/// `text` cut to at most 32 bytes on a char boundary, NUL padded.
fn padded_32(text: &str) -> [u8; 32] {
    let cut = cut_bytes(text, 32);
    let mut out = [0; 32];
    out[..cut.len()].copy_from_slice(cut.as_bytes());
    out
}

/// `LASF_Spec` record 4, one 192-byte float descriptor per field.
pub fn extra_bytes_vlr(fields: &[ExportField]) -> las::Vlr {
    let mut data = Vec::with_capacity(fields.len() * 192);
    for field in fields {
        let mut raw = [0u8; 192];
        // Data type 9 (float); options 1: the no-data value is set.
        raw[2] = 9;
        raw[3] = 1;
        raw[4..36].copy_from_slice(&padded_32(&field.name));
        raw[40..48].copy_from_slice(&f64::NAN.to_le_bytes());
        raw[160..192].copy_from_slice(&padded_32(&field.description));
        data.extend_from_slice(&raw);
    }
    las::Vlr {
        user_id: "LASF_Spec".to_owned(),
        record_id: 4,
        description: String::new(),
        data,
    }
}

/// How a point is written: its LAS class code and whether it is withheld (deleted).
struct Code {
    classification: las::point::Classification,
    overlap: bool,
    withheld: bool,
}

/// The way a point is written, or `None` when its class is left out. A deletion
/// class (index >= 256) is written withheld with the code it would keep, `kept`;
/// code 12 has no LAS class and becomes unclassified with the overlap flag.
fn export_code(
    class: ClassIndex,
    wanted: &BTreeSet<ClassIndex>,
    kept: impl FnOnce() -> ClassIndex,
) -> Result<Option<Code>> {
    if !wanted.contains(&class) {
        return Ok(None);
    }
    let withheld = class >= 256;
    let code = u8::try_from(if withheld { kept() } else { class })
        .map_err(|_| Error::Invalid(format!("Class {class} has no LAS code")))?;
    let overlap = code == 12;
    let classification = if overlap {
        las::point::Classification::Unclassified
    } else {
        las::point::Classification::new(code).map_err(las_error)?
    };
    Ok(Some(Code {
        classification,
        overlap,
        withheld,
    }))
}

/// Writes every point of every cloud whose effective class is toggled on to
/// `path`, through `<path>.part` so a failure or cancel leaves nothing behind.
/// `progress(done, total)` follows each node and counts visited points.
pub fn export_las(
    clouds: &[ExportCloud],
    path: &Path,
    options: &ExportOptions,
    cancel: &CancelToken,
    progress: &dyn Fn(u64, u64),
) -> Result<ExportSummary> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    // create_new: a `.part` that is not ours is never truncated or removed.
    let file = File::create_new(&part)?;
    let result = write_part(clouds, file, options, cancel, progress).and_then(|summary| {
        // Rename replaces an existing file on Windows; never overwrite one.
        if path.exists() {
            return Err(Error::Invalid(format!("{} already exists", path.display())));
        }
        fs::rename(&part, path)
            .map(|()| summary)
            .map_err(Error::from)
    });
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

fn write_part(
    clouds: &[ExportCloud],
    file: File,
    options: &ExportOptions,
    cancel: &CancelToken,
    progress: &dyn Fn(u64, u64),
) -> Result<ExportSummary> {
    let first = clouds
        .first()
        .ok_or_else(|| Error::Invalid("Nothing to export".to_string()))?;
    // The finest octree step per axis, as the cloud's transform scales it; the
    // first cloud's origin in world space.
    let mut scale = [f64::INFINITY; 3];
    for cloud in clouds {
        for (axis, step) in cloud.octree.metadata().scale.iter().enumerate() {
            let [x, y, z, _] = cloud.local_to_world[axis];
            scale[axis] = scale[axis].min(step * (x * x + y * y + z * z).sqrt());
        }
    }
    let m = &first.local_to_world;
    let offset = [m[3][0], m[3][1], m[3][2]];
    let total: u64 = clouds.iter().map(|c| c.octree.metadata().points).sum();

    let mut builder = las::Builder::from((1, 4));
    let mut format = las::point::Format::new(if options.rgb { 7 } else { 6 }).map_err(las_error)?;
    format.is_compressed = options.laz;
    format.extra_bytes = 4 * options.fields.len() as u16;
    builder.point_format = format;
    if !options.fields.is_empty() {
        builder.vlrs.push(extra_bytes_vlr(&options.fields));
    }
    builder.generating_software = format!("Nebula {}", env!("CARGO_PKG_VERSION"));
    let transform = |axis: usize| las::Transform {
        scale: scale[axis],
        offset: offset[axis],
    };
    builder.transforms = las::Vector {
        x: transform(0),
        y: transform(1),
        z: transform(2),
    };
    let header = builder.into_header().map_err(las_error)?;
    let mut writer = las::Writer::new(BufWriter::new(file), header).map_err(las_error)?;

    let wanted: BTreeSet<ClassIndex> = options.classes.iter().copied().collect();
    let mut written = 0u64;
    let mut visited = 0u64;
    let outcome = clouds.iter().try_for_each(|cloud| {
        write_cloud(
            cloud,
            &mut writer,
            options,
            &wanted,
            cancel,
            &mut |node_points, node_written| {
                visited += node_points;
                written += node_written;
                progress(visited, total);
            },
        )
    });
    let closed = finish(writer);
    outcome?;
    closed?;
    Ok(ExportSummary {
        points: written,
        scale,
        offset,
    })
}

/// Closes `writer`. A failed `close` leaves the writer open, and its `Drop`
/// closes it again and panics on failure; swallow that panic so the caller can
/// still remove the `.part` and report the error.
fn finish<W: 'static + Seek + Write + Send + Sync>(mut writer: las::Writer<W>) -> Result<()> {
    let closed = writer.close().map_err(las_error);
    if closed.is_err() {
        let _ = catch_unwind(AssertUnwindSafe(move || drop(writer)));
    }
    closed
}

/// Visits one cloud depth-first, pre-order. `done(visited, written)` follows each node.
fn write_cloud(
    cloud: &ExportCloud,
    writer: &mut las::Writer<BufWriter<File>>,
    options: &ExportOptions,
    wanted: &BTreeSet<ClassIndex>,
    cancel: &CancelToken,
    done: &mut dyn FnMut(u64, u64),
) -> Result<()> {
    let octree = &cloud.octree;
    let layers: Vec<&Layer> = cloud.layers.iter().collect();
    let keeping: Vec<&Layer> = layers
        .iter()
        .copied()
        .filter(|layer| layer.spec.target < 256)
        .collect();
    let m = &cloud.local_to_world;
    let step = octree.metadata().scale;
    // An unreadable file writes NaN, like a missing node; the app checks files first.
    let files: Vec<Option<FieldFile>> = (0..options.fields.len())
        .map(|i| {
            let FieldSource::File(path) = cloud.fields.get(i)?.as_ref()? else {
                return None;
            };
            FieldFile::open(path).ok()
        })
        .collect();
    let format = *writer.header().point_format();
    let transforms = *writer.header().transforms();
    // Extra bytes are appended by hand, to not allocate a `Vec` per point.
    let mut base_format = format;
    base_format.extra_bytes = 0;
    let mut nodes = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        stack.extend(octree.try_children(id)?.into_iter().rev());
        if octree.node(id).num_points > 0 {
            nodes.push(id);
        }
    }
    // One node's points as LAS records, with how many were kept.
    let encode = |id| -> Result<(Vec<u8>, u64)> {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let data = octree.read_node(id)?;
        let positions = octree.read_positions(id)?;
        let base = data
            .classification
            .clone()
            .unwrap_or_else(|| vec![0; positions.len()]);
        let name = octree.node_name(id);
        let classes = merge_classes(&base, &name, &layers);
        // The merge without deletions, only for nodes with a deleted point to write.
        let kept = classes
            .iter()
            .any(|class| *class >= 256 && wanted.contains(class))
            .then(|| merge_classes(&base, &name, &keeping));
        let values: Vec<Option<Vec<f32>>> = (0..options.fields.len())
            .map(|i| {
                let read = match cloud.fields.get(i)?.as_ref()? {
                    FieldSource::File(_) => {
                        octree.compact(&name, files[i].as_ref()?.values(&name).ok()??)
                    }
                    // Already reduced to the part's points by `read_node`.
                    FieldSource::Extra(extra) => {
                        data.extras.iter().find(|(n, _)| n == extra)?.1.clone()
                    }
                };
                (read.len() == positions.len()).then_some(read)
            })
            .collect();
        let mut bytes = Vec::with_capacity(positions.len() * usize::from(format.len()));
        let mut written = 0;
        for (i, q) in positions.iter().enumerate() {
            let Some(code) = export_code(classes[i], wanted, || {
                kept.as_ref().map_or(0, |kept| kept[i])
            })?
            else {
                continue;
            };
            let local = [
                f64::from(q[0]) * step[0],
                f64::from(q[1]) * step[1],
                f64::from(q[2]) * step[2],
            ];
            let world = |row: usize| {
                m[0][row] * local[0] + m[1][row] * local[1] + m[2][row] * local[2] + m[3][row]
            };
            let color = options.rgb.then(|| {
                let [r, g, b] = data.rgb.as_ref().map_or([0; 3], |rgb| rgb[i]);
                las::Color::new(r, g, b)
            });
            las::Point {
                x: world(0),
                y: world(1),
                z: world(2),
                intensity: data.intensity.as_ref().map_or(0, |v| v[i]),
                return_number: 1,
                number_of_returns: 1,
                classification: code.classification,
                is_overlap: code.overlap,
                is_withheld: code.withheld,
                gps_time: Some(0.0),
                color,
                ..Default::default()
            }
            .into_raw(&transforms)
            .and_then(|raw| raw.write_to(&mut bytes, &base_format))
            .map_err(las_error)?;
            for v in &values {
                let v = v.as_ref().map_or(f32::NAN, |v| v[i]);
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            written += 1;
        }
        Ok((bytes, written))
    };
    // Encoded in parallel, written in order; a batch bounds the memory held.
    for batch in nodes.chunks(4 * rayon::current_num_threads()) {
        let encoded: Vec<_> = batch.par_iter().map(|&id| encode(id)).collect();
        for (&id, node) in batch.iter().zip(encoded) {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let (bytes, written) = node?;
            let points = las::PointDataBuilder::new()
                .with_format(format)
                .with_transforms(transforms)
                .build_from_bytes(bytes)
                .map_err(las_error)?;
            writer.write_points(&points).map_err(las_error)?;
            done(u64::from(octree.node(id).num_points), written);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Cursor, SeekFrom};
    use std::sync::atomic::AtomicBool;

    /// A sink that starts failing once `broken` is set.
    struct Flaky(Cursor<Vec<u8>>, Arc<AtomicBool>);

    impl Write for Flaky {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.1.load(Ordering::Relaxed) {
                return Err(io::Error::other("disk full"));
            }
            self.0.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Seek for Flaky {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            self.0.seek(pos)
        }
    }

    #[test]
    fn descriptor_truncates_long_names() {
        let long = "a".repeat(40);
        let accented = format!("{}é", "a".repeat(31));
        let vlr = extra_bytes_vlr(&[
            ExportField {
                name: long,
                description: String::new(),
            },
            ExportField {
                name: accented,
                description: String::new(),
            },
        ]);
        let len = |raw: &[u8]| raw[4..36].iter().position(|b| *b == 0).unwrap_or(32);
        assert_eq!(len(&vlr.data[..192]), 32);
        assert_eq!(len(&vlr.data[192..]), 31);
    }

    #[test]
    fn failed_close_returns_error_without_panicking() {
        let broken = Arc::new(AtomicBool::new(false));
        let sink = Flaky(Cursor::new(Vec::new()), broken.clone());
        let writer = las::Writer::new(sink, las::Header::default()).unwrap();
        broken.store(true, Ordering::Relaxed);
        assert!(matches!(finish(writer), Err(Error::Invalid(_))));
    }
}
