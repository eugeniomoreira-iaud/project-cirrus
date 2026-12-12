//! Full-resolution LAS/LAZ export of one or more clouds into a single file.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufWriter, Seek, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::edits::{merge_classes, ClassIndex, Layer};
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportOptions {
    /// Class indices whose export toggle is on.
    pub classes: Vec<ClassIndex>,
    pub rgb: bool,
    pub laz: bool,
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
    builder.point_format = format;
    builder.generating_software = format!("Cirrus {}", env!("CARGO_PKG_VERSION"));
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
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        stack.extend(octree.try_children(id)?.into_iter().rev());
        let count = u64::from(octree.node(id).num_points);
        if count == 0 {
            continue;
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
            writer
                .write_point(las::Point {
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
                })
                .map_err(las_error)?;
            written += 1;
        }
        done(count, written);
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
    fn failed_close_returns_error_without_panicking() {
        let broken = Arc::new(AtomicBool::new(false));
        let sink = Flaky(Cursor::new(Vec::new()), broken.clone());
        let writer = las::Writer::new(sink, las::Header::default()).unwrap();
        broken.store(true, Ordering::Relaxed);
        assert!(matches!(finish(writer), Err(Error::Invalid(_))));
    }
}
