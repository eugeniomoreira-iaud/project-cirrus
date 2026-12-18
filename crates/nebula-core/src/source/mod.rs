//! Input point sources. Every reader normalises to [`PointBatch`]: global f64
//! coordinates, 16-bit colour and intensity, f32 normals and f32 extra scalars.

use std::path::{Path, PathBuf};

pub mod e57;
pub mod las;
pub mod octree;
pub mod ply;

pub use self::e57::E57Source;
pub use self::las::LasSource;
pub use self::octree::{octree_info, MergeInput, OctreeSource};
pub use self::ply::PlySource;

use crate::format::layout::RecordLayout;
use crate::format::metadata::{Attribute, AttributeType};
use crate::format::node::Aabb;

/// What a reader can tell us about a file before streaming it.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceInfo {
    pub path: PathBuf,
    /// LAS header count; E57 sum of scan records; PLY vertex count.
    pub num_points: Option<u64>,
    /// LAS header bounds; E57 union of posed scan bounds (`None` if any scan
    /// lacks bounds); always `None` for PLY, which has no bbox in its header.
    pub bbox: Option<Aabb>,
    pub has_rgb: bool,
    pub has_intensity: bool,
    pub has_normals: bool,
    pub has_classification: bool,
    /// Extra scalar names in source order.
    pub extras: Vec<String>,
}

/// One chunk of points in global coordinates.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PointBatch {
    pub xyz: Vec<[f64; 3]>,
    /// 8-bit sources are scaled by 257 so 255 maps to 65535.
    pub rgb: Option<Vec<[u16; 3]>>,
    pub intensity: Option<Vec<u16>>,
    pub normals: Option<Vec<[f32; 3]>>,
    /// ASPRS class codes.
    pub classification: Option<Vec<u8>>,
    pub extras: Vec<(String, Vec<f32>)>,
}

impl PointBatch {
    pub fn len(&self) -> usize {
        self.xyz.len()
    }

    pub fn is_empty(&self) -> bool {
        self.xyz.is_empty()
    }
}

pub trait PointSource: Send {
    fn info(&self) -> &SourceInfo;

    /// Calls `f` with batches of at most `batch_size` points until end of file.
    /// `f` returning `Err` stops reading and propagates (used for cancellation).
    fn read_batches(
        &mut self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> crate::Result<()>,
    ) -> crate::Result<()>;
}

/// The attributes present in *every* source. Anything missing from any file is
/// dropped from the whole cloud, with a warning naming the file that lacks it.
/// Classification is the exception: kept if any source has it, and sources
/// without it get class 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributeSet {
    pub rgb: bool,
    pub intensity: bool,
    pub normals: bool,
    pub classification: bool,
    pub extras: Vec<String>,
}

impl AttributeSet {
    pub fn intersect(infos: &[SourceInfo]) -> AttributeSet {
        if infos.is_empty() {
            return AttributeSet {
                rgb: false,
                intensity: false,
                normals: false,
                classification: false,
                extras: Vec::new(),
            };
        }

        let rgb = keep_flag(infos, "rgb", |i| i.has_rgb);
        let intensity = keep_flag(infos, "intensity", |i| i.has_intensity);
        let normals = keep_flag(infos, "normal", |i| i.has_normals);
        let classification = infos.iter().any(|i| i.has_classification);

        // Union of extra names in first-appearance order, then keep only those
        // every file has. A name appearing in a later file but not the first is
        // still reported, so no attribute is dropped silently.
        let mut seen: Vec<String> = Vec::new();
        for info in infos {
            for name in &info.extras {
                if !seen.iter().any(|s| s == name) {
                    seen.push(name.clone());
                }
            }
        }
        let mut extras = Vec::new();
        for name in seen {
            if keep_flag(infos, &name, |i| i.extras.contains(&name)) {
                extras.push(name);
            }
        }

        AttributeSet {
            rgb,
            intensity,
            normals,
            classification,
            extras,
        }
    }

    /// Every attribute any source has, extras in first-appearance order.
    pub fn union(infos: &[SourceInfo]) -> AttributeSet {
        let mut extras: Vec<String> = Vec::new();
        for name in infos.iter().flat_map(|i| &i.extras) {
            if !extras.contains(name) {
                extras.push(name.clone());
            }
        }
        AttributeSet {
            rgb: infos.iter().any(|i| i.has_rgb),
            intensity: infos.iter().any(|i| i.has_intensity),
            normals: infos.iter().any(|i| i.has_normals),
            classification: infos.iter().any(|i| i.has_classification),
            extras,
        }
    }

    /// The Potree attribute schema our converter writes for this set.
    pub fn to_attributes(&self) -> Vec<Attribute> {
        let mut attrs =
            RecordLayout::standard_attributes(self.rgb, self.intensity, self.normals, &self.extras);
        if self.classification {
            attrs.push(Attribute::new("classification", AttributeType::Uint8, 1));
        }
        attrs
    }

    /// Drops from `batch` anything not in the set, so the chunker never sees an
    /// attribute that is missing from some other input file.
    pub fn apply(&self, batch: &mut PointBatch) {
        if !self.rgb {
            batch.rgb = None;
        }
        if !self.intensity {
            batch.intensity = None;
        }
        if !self.normals {
            batch.normals = None;
        }
        if !self.classification {
            batch.classification = None;
        }
        batch
            .extras
            .retain(|(name, _)| self.extras.iter().any(|e| e == name));
    }
}

/// Opens a point source by file extension, case-insensitively.
pub fn open_source(path: &Path) -> crate::Result<Box<dyn PointSource>> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    match extension.as_str() {
        "las" | "laz" => Ok(Box::new(LasSource::open(path)?)),
        "e57" => Ok(Box::new(E57Source::open(path)?)),
        "ply" => Ok(Box::new(PlySource::open(path)?)),
        _ => Err(crate::Error::Source {
            file: path.to_path_buf(),
            offset: 0,
            detail: "unsupported extension".to_string(),
        }),
    }
}

/// True if every source has the attribute. Otherwise warns once, naming the
/// first file that lacks it, and returns false.
fn keep_flag(infos: &[SourceInfo], name: &str, present: impl Fn(&SourceInfo) -> bool) -> bool {
    match infos.iter().find(|i| !present(i)) {
        Some(missing) => {
            log::warn!(
                "attribute '{}' is missing from {} — dropping '{}' from the whole cloud",
                name,
                missing.path.display(),
                name
            );
            false
        }
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn info(path: &str, rgb: bool, extras: &[&str]) -> SourceInfo {
        SourceInfo {
            path: PathBuf::from(path),
            num_points: Some(1),
            bbox: None,
            has_rgb: rgb,
            has_intensity: true,
            has_normals: false,
            has_classification: false,
            extras: extras.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn intersect_keeps_only_attributes_present_everywhere() {
        let infos = vec![
            info("a.las", true, &["curvature"]),
            info("b.ply", false, &["curvature"]),
            info("c.e57", true, &[]),
        ];
        let set = AttributeSet::intersect(&infos);
        assert_eq!(
            set,
            AttributeSet {
                rgb: false,
                intensity: true,
                normals: false,
                classification: false,
                extras: Vec::new(),
            }
        );
    }

    #[test]
    fn intersect_keeps_classification_when_any_source_has_it() {
        let mut with = info("a.las", false, &[]);
        with.has_classification = true;
        let infos = vec![with, info("b.ply", false, &[])];
        assert!(AttributeSet::intersect(&infos).classification);
    }

    #[test]
    fn apply_drops_vectors_outside_the_set() {
        let set = AttributeSet {
            rgb: false,
            intensity: true,
            normals: false,
            classification: false,
            extras: Vec::new(),
        };
        let mut batch = PointBatch {
            xyz: vec![[1.0, 2.0, 3.0]],
            rgb: Some(vec![[10, 20, 30]]),
            intensity: Some(vec![7]),
            normals: Some(vec![[0.0, 0.0, 1.0]]),
            classification: None,
            extras: vec![("curvature".to_string(), vec![0.5])],
        };
        set.apply(&mut batch);
        assert_eq!(batch.rgb, None);
        assert_eq!(batch.intensity, Some(vec![7]));
        assert_eq!(batch.normals, None);
        assert!(batch.extras.is_empty());
        assert_eq!(batch.len(), 1);
        assert!(!batch.is_empty());
    }

    #[test]
    fn intersect_of_empty_input_is_empty() {
        let set = AttributeSet::intersect(&[]);
        assert_eq!(
            set,
            AttributeSet {
                rgb: false,
                intensity: false,
                normals: false,
                classification: false,
                extras: Vec::new(),
            }
        );
    }

    #[test]
    fn open_source_rejects_an_unknown_extension() {
        let err = match open_source(Path::new("foo.xyz")) {
            Err(error) => error,
            Ok(_) => panic!("xyz is not a point format"),
        };
        match err {
            crate::Error::Source {
                file,
                offset,
                detail,
            } => {
                assert_eq!(file, PathBuf::from("foo.xyz"));
                assert_eq!(offset, 0);
                assert_eq!(detail, "unsupported extension");
            }
            other => panic!("expected Error::Source, got {other:?}"),
        }
    }

    #[test]
    fn open_source_rejects_a_missing_extension() {
        let err = match open_source(Path::new("noext")) {
            Err(error) => error,
            Ok(_) => panic!("no extension is not a point format"),
        };
        assert!(matches!(err, crate::Error::Source { .. }));
    }
}
