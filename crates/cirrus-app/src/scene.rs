use std::path::{Path, PathBuf};
use std::sync::Arc;

use cirrus_core::format::metadata::SourceFingerprint;
use cirrus_core::{Aabb, Octree};
use cirrus_render::{Camera, CloudKey, CloudView, ColorMode, RenderLimits, Transform};

use crate::open_jobs::OpenResult;

pub struct Scene {
    pub clouds: Vec<CloudState>,
    pub camera: Camera,
    pub limits: RenderLimits,
    pub selected_cloud: Option<CloudKey>,
}

pub struct CloudState {
    pub key: CloudKey,
    pub name: String,
    pub metadata: cirrus_core::format::metadata::Metadata,
    pub original_input: PathBuf,
    pub output_path: PathBuf,
    pub source_identity: SourceIdentity,
    pub view: CloudView,
}

/// File identity based on canonical path, byte length, and whole-second mtime.
///
/// This detects ordinary replacement without hashing multi-gigabyte point-cloud
/// data. Same-length changes within one filesystem timestamp tick can therefore
/// remain undetected.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SourceIdentity {
    pub files: Vec<SourceFingerprint>,
}

impl SourceIdentity {
    pub fn of_paths(paths: &[PathBuf]) -> cirrus_core::Result<Self> {
        let mut files = paths
            .iter()
            .map(|path| SourceFingerprint::of(path))
            .collect::<cirrus_core::Result<Vec<_>>>()?;
        files.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(Self { files })
    }

    pub fn from_cache(output: &Path) -> cirrus_core::Result<Self> {
        Self::of_paths(&[
            output.join("metadata.json"),
            output.join("hierarchy.bin"),
            output.join("octree.bin"),
        ])
    }

    pub fn matches_disk(&self) -> bool {
        self.files.iter().all(SourceFingerprint::matches_disk)
    }
}

/// Resolves the one recorded source a cache can be rebuilt from.
///
/// The viewer converts a single source per cache, so a merged multi-source
/// cache is reported instead of being silently rebuilt from one of its inputs.
pub fn rebuild_source(sources: &[SourceFingerprint]) -> Result<PathBuf, String> {
    match sources {
        [single] => Ok(PathBuf::from(&single.path)),
        [] => Err("Rebuild disabled: this cache records no source file.".to_owned()),
        merged => Err(format!(
            "Rebuild disabled: this cache was merged from {} sources and the viewer rebuilds one source at a time.",
            merged.len()
        )),
    }
}

pub fn into_cloud_state(result: OpenResult) -> (CloudState, Arc<Octree>) {
    let bounds = Aabb::new(
        result.metadata.bounding_box.min,
        result.metadata.bounding_box.max,
    );
    let center = bounds.center();
    let pivot = glam::DVec3::new(
        center[0] - result.metadata.offset[0],
        center[1] - result.metadata.offset[1],
        center[2] - result.metadata.offset[2],
    );
    let color = color_availability(&result.metadata.attributes).default_mode();
    let name = if result.metadata.name.trim().is_empty() {
        result
            .output_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Octree")
            .to_owned()
    } else {
        result.metadata.name.clone()
    };
    let view = CloudView {
        key: result.key,
        visible: true,
        transform: Transform::identity(pivot),
        clip: None,
        color,
        point_size: 2.0,
    };
    let octree = result.octree;
    (
        CloudState {
            key: result.key,
            name,
            metadata: result.metadata,
            original_input: result.original_input,
            output_path: result.output_path,
            source_identity: result.source_identity,
            view,
        },
        octree,
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ColorAvailability {
    pub rgb: bool,
    pub rgb_all_zero: bool,
    pub intensity: bool,
}

impl ColorAvailability {
    pub fn default_mode(self) -> ColorMode {
        if self.rgb {
            ColorMode::Rgb
        } else if self.intensity {
            ColorMode::Intensity
        } else {
            ColorMode::Elevation
        }
    }
}

pub(crate) fn color_availability(
    attributes: &[cirrus_core::format::metadata::Attribute],
) -> ColorAvailability {
    let rgb = attributes
        .iter()
        .find(|attribute| attribute.name.eq_ignore_ascii_case("rgb"));
    let rgb_all_zero = rgb.is_some_and(|attribute| {
        !attribute.min.is_empty()
            && !attribute.max.is_empty()
            && attribute
                .min
                .iter()
                .chain(&attribute.max)
                .all(|value| *value == 0.0)
    });
    ColorAvailability {
        rgb: rgb.is_some() && !rgb_all_zero,
        rgb_all_zero,
        intensity: attributes
            .iter()
            .any(|attribute| attribute.name.eq_ignore_ascii_case("intensity")),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cirrus_core::format::metadata::SourceFingerprint;

    use super::{rebuild_source, SourceIdentity};

    fn recorded(path: &str) -> SourceFingerprint {
        SourceFingerprint {
            path: path.to_owned(),
            size: 0,
            mtime: 0,
        }
    }

    #[test]
    fn rebuild_source_requires_exactly_one_recorded_source() {
        assert_eq!(
            rebuild_source(&[recorded("C:/data/a.ply")]),
            Ok(PathBuf::from("C:/data/a.ply"))
        );
        let merged =
            rebuild_source(&[recorded("C:/data/a.ply"), recorded("C:/data/b.ply")]).unwrap_err();
        assert!(merged.contains("2 sources"), "{merged}");
        let none = rebuild_source(&[]).unwrap_err();
        assert!(none.contains("no source"), "{none}");
    }

    #[test]
    fn identity_detects_changed_file_length() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("octree.bin");
        std::fs::write(&path, [0_u8]).unwrap();
        let before = SourceIdentity::of_paths(std::slice::from_ref(&path)).unwrap();
        std::fs::write(&path, [0_u8, 1]).unwrap();
        assert_ne!(before, SourceIdentity::of_paths(&[path]).unwrap());
        assert!(!before.matches_disk());
    }

    #[test]
    fn cache_identity_uses_only_the_three_reader_files_in_sorted_order() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "octree.bin",
            "metadata.json",
            "hierarchy.bin",
            "ignored.bin",
        ] {
            std::fs::write(dir.path().join(name), name.as_bytes()).unwrap();
        }

        let identity = SourceIdentity::from_cache(dir.path()).unwrap();
        let names = identity
            .files
            .iter()
            .map(|fingerprint| {
                std::path::Path::new(&fingerprint.path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>();

        assert_eq!(names, ["hierarchy.bin", "metadata.json", "octree.bin"]);
    }
}
