use std::f64::consts::FRAC_PI_2;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cirrus_core::format::metadata::SourceFingerprint;
use cirrus_core::{Aabb, Octree};
use cirrus_render::{Camera, CloudKey, CloudView, ColorMode, RenderLimits, Transform};
use glam::DVec3;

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

pub fn color_supported(mode: ColorMode, has_rgb: bool, has_intensity: bool) -> bool {
    match mode {
        ColorMode::Rgb => has_rgb,
        ColorMode::Intensity => has_intensity,
        ColorMode::Elevation | ColorMode::Uniform(_) => true,
    }
}

/// World-space box around the cloud's eight global bounding-box corners after
/// its whole-cloud transform.
pub fn transformed_bounds(cloud: &CloudState) -> Aabb {
    let bounds = &cloud.metadata.bounding_box;
    let offset = DVec3::from_array(cloud.metadata.offset);
    let mut min = DVec3::INFINITY;
    let mut max = DVec3::NEG_INFINITY;
    for corner in 0..8 {
        let pick = |axis: usize| {
            if corner & (1 << axis) == 0 {
                bounds.min[axis]
            } else {
                bounds.max[axis]
            }
        };
        let global = DVec3::new(pick(0), pick(1), pick(2));
        let world = cloud.view.transform.local_to_world(global - offset, offset);
        min = min.min(world);
        max = max.max(world);
    }
    Aabb::new(min.to_array(), max.to_array())
}

impl Scene {
    pub fn selected(&self) -> Option<&CloudState> {
        self.clouds
            .iter()
            .find(|cloud| Some(cloud.key) == self.selected_cloud)
    }

    fn cloud_mut(&mut self, key: CloudKey) -> Result<&mut CloudState, String> {
        self.clouds
            .iter_mut()
            .find(|cloud| cloud.key == key)
            .ok_or_else(|| "That cloud is no longer open.".to_owned())
    }

    pub fn set_visible(&mut self, key: CloudKey, visible: bool) -> Result<(), String> {
        self.cloud_mut(key)?.view.visible = visible;
        Ok(())
    }

    /// Changes the selected cloud's color mode, keeping the old mode when the
    /// cloud lacks the attribute the new mode needs.
    pub fn set_color_mode(&mut self, mode: ColorMode) -> Result<(), String> {
        if let ColorMode::Uniform(color) = mode {
            if !color.iter().all(|value| (0.0..=1.0).contains(value)) {
                return Err(format!(
                    "Uniform color components must be 0 to 1, not {color:?}."
                ));
            }
        }
        let key = self.selected_cloud.ok_or("Select a cloud first.")?;
        let cloud = self.cloud_mut(key)?;
        let available = color_availability(&cloud.metadata.attributes);
        if !color_supported(mode, available.rgb, available.intensity) {
            return Err(format!(
                "{} has no usable data for {mode:?} color.",
                cloud.name
            ));
        }
        cloud.view.color = mode;
        Ok(())
    }

    pub fn set_point_size(&mut self, key: CloudKey, pixels: f32) -> Result<(), String> {
        if !(1.0..=20.0).contains(&pixels) {
            return Err(format!("Point size must be 1 to 20 pixels, not {pixels}."));
        }
        self.cloud_mut(key)?.view.point_size = pixels;
        Ok(())
    }

    pub fn fit_all(&mut self, viewport: [u32; 2]) {
        let bounds = self
            .clouds
            .iter()
            .filter(|cloud| cloud.view.visible)
            .map(transformed_bounds)
            .reduce(|a, b| {
                Aabb::new(
                    DVec3::from_array(a.min)
                        .min(DVec3::from_array(b.min))
                        .to_array(),
                    DVec3::from_array(a.max)
                        .max(DVec3::from_array(b.max))
                        .to_array(),
                )
            });
        if let Some(bounds) = bounds {
            self.fit(bounds, viewport);
        }
    }

    pub fn fit_selected(&mut self, viewport: [u32; 2]) {
        if let Some(bounds) = self
            .selected()
            .filter(|cloud| cloud.view.visible)
            .map(transformed_bounds)
        {
            self.fit(bounds, viewport);
        }
    }

    /// Refits target and distance while keeping the current view direction
    /// and projection, so fitting after a preset stays in that preset.
    fn fit(&mut self, bounds: Aabb, viewport: [u32; 2]) {
        let aspect = f64::from(viewport[0].max(1)) / f64::from(viewport[1].max(1));
        self.camera = Camera {
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            projection: self.camera.projection,
            ..Camera::fit(bounds, aspect)
        };
    }

    /// Looks down -Z; yaw -90 degrees makes the analytic screen-up +Y.
    pub fn top(&mut self) {
        self.camera.yaw = -FRAC_PI_2;
        self.camera.pitch = FRAC_PI_2;
    }

    /// Eye on -Y looking toward +Y with Z up.
    pub fn front(&mut self) {
        self.camera.yaw = -FRAC_PI_2;
        self.camera.pitch = 0.0;
    }

    /// Eye on +X looking toward -X with Z up.
    pub fn side(&mut self) {
        self.camera.yaw = 0.0;
        self.camera.pitch = 0.0;
    }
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

    use cirrus_core::format::metadata::{
        Attribute, AttributeType, BoundingBox, HierarchyInfo, Metadata, SourceFingerprint,
    };
    use cirrus_render::{Camera, CloudKey, CloudView, ColorMode, RenderLimits, Transform};
    use glam::{DQuat, DVec3};

    use super::{
        color_supported, rebuild_source, transformed_bounds, CloudState, Scene, SourceIdentity,
    };

    fn cloud(id: u64, min: f64, max: f64, attributes: Vec<Attribute>) -> CloudState {
        let key = CloudKey { id, generation: 0 };
        let offset = [min; 3];
        CloudState {
            key,
            name: format!("cloud {id}"),
            metadata: Metadata {
                version: "2.0".to_owned(),
                name: String::new(),
                description: String::new(),
                points: 1,
                projection: String::new(),
                hierarchy: HierarchyInfo {
                    first_chunk_size: 0,
                    step_size: 0,
                    depth: 0,
                },
                offset,
                scale: [0.001; 3],
                spacing: 1.0,
                bounding_box: BoundingBox {
                    min: [min; 3],
                    max: [max; 3],
                },
                encoding: "DEFAULT".to_owned(),
                attributes,
                sources: Vec::new(),
            },
            original_input: PathBuf::new(),
            output_path: PathBuf::new(),
            source_identity: SourceIdentity { files: Vec::new() },
            view: CloudView {
                key,
                visible: true,
                transform: Transform::identity(DVec3::splat((max - min) * 0.5)),
                clip: None,
                color: ColorMode::Elevation,
                point_size: 2.0,
            },
        }
    }

    fn two_cloud_scene() -> Scene {
        Scene {
            clouds: vec![
                cloud(1, -1.0, 1.0, Vec::new()),
                cloud(2, 1.0, 3.0, Vec::new()),
            ],
            camera: Camera::fit(cirrus_core::Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
            limits: RenderLimits::default(),
            selected_cloud: None,
        }
    }

    fn key(id: u64) -> CloudKey {
        CloudKey { id, generation: 0 }
    }

    fn assert_near(actual: DVec3, expected: [f64; 3]) {
        assert!(
            actual.abs_diff_eq(DVec3::from_array(expected), 1e-9),
            "{actual:?} != {expected:?}"
        );
    }

    #[test]
    fn display_modes_follow_available_attributes() {
        assert!(!color_supported(ColorMode::Rgb, false, true));
        assert!(color_supported(ColorMode::Intensity, false, true));
        assert!(color_supported(ColorMode::Elevation, false, false));
        assert!(color_supported(ColorMode::Uniform([0.5; 3]), false, false));
    }

    #[test]
    fn rejected_edits_preserve_previous_values() {
        let intensity = Attribute::new("intensity", AttributeType::Uint16, 1);
        let mut scene = two_cloud_scene();
        scene.clouds[0] = cloud(1, -1.0, 1.0, vec![intensity]);
        scene.selected_cloud = Some(key(1));

        assert!(scene.set_color_mode(ColorMode::Rgb).is_err());
        assert_eq!(scene.selected().unwrap().view.color, ColorMode::Elevation);
        scene.set_color_mode(ColorMode::Intensity).unwrap();
        assert_eq!(scene.selected().unwrap().view.color, ColorMode::Intensity);
        for invalid in [[f32::NAN, 0.5, 0.5], [0.5, 1.5, 0.5], [0.5, 0.5, -0.1]] {
            assert!(scene.set_color_mode(ColorMode::Uniform(invalid)).is_err());
            assert_eq!(scene.selected().unwrap().view.color, ColorMode::Intensity);
        }
        scene
            .set_color_mode(ColorMode::Uniform([0.0, 1.0, 0.5]))
            .unwrap();

        for invalid in [0.5, 20.5, f32::NAN, f32::INFINITY] {
            assert!(scene.set_point_size(key(1), invalid).is_err(), "{invalid}");
            assert_eq!(scene.selected().unwrap().view.point_size, 2.0);
        }
        scene.set_point_size(key(1), 20.0).unwrap();
        assert_eq!(scene.selected().unwrap().view.point_size, 20.0);
        assert!(scene.set_point_size(key(9), 3.0).is_err());
        assert!(scene.set_visible(key(9), false).is_err());
    }

    #[test]
    fn transformed_bounds_rotate_all_eight_corners() {
        let mut cloud = cloud(1, 0.0, 1.0, Vec::new());
        cloud.metadata.offset = [0.0; 3];
        cloud.metadata.bounding_box.max = [4.0, 2.0, 1.0];
        cloud.view.transform = Transform::identity(DVec3::new(2.0, 1.0, 0.5));
        let half = 3.0 / 2.0_f64.sqrt();
        for (degrees, min, max) in [
            (90.0, [1.0, -1.0, 0.0], [3.0, 3.0, 1.0]),
            (
                45.0,
                [2.0 - half, 1.0 - half, 0.0],
                [2.0 + half, 1.0 + half, 1.0],
            ),
        ] {
            cloud.view.transform.rotation = DQuat::from_rotation_z(f64::to_radians(degrees));
            let bounds = transformed_bounds(&cloud);
            assert_near(DVec3::from_array(bounds.min), min);
            assert_near(DVec3::from_array(bounds.max), max);
        }
    }

    #[test]
    fn fitting_uses_transformed_visible_bounds() {
        let mut scene = two_cloud_scene();
        scene.selected_cloud = Some(key(2));
        scene.fit_selected([800, 600]);
        assert_near(scene.camera.target, [2.0; 3]);

        scene.clouds[1].view.transform.translation = DVec3::new(1.0, 0.0, 0.0);
        scene.fit_selected([800, 600]);
        assert_near(scene.camera.target, [3.0, 2.0, 2.0]);

        scene.set_visible(key(2), false).unwrap();
        let before = scene.camera.clone();
        scene.fit_selected([800, 600]);
        assert_eq!(scene.camera.target, before.target);
        assert_eq!(scene.camera.distance, before.distance);

        scene.fit_all([800, 600]);
        assert_near(scene.camera.target, [0.0; 3]);

        scene.selected_cloud = None;
        let before = scene.camera.clone();
        scene.fit_selected([800, 600]);
        assert_eq!(scene.camera.target, before.target);
    }

    #[test]
    fn fit_uses_current_viewport_aspect() {
        let mut scene = two_cloud_scene();
        scene.fit_all([500, 1000]);
        let portrait = scene.camera.distance;
        scene.fit_all([1000, 500]);
        assert!(portrait > scene.camera.distance);
    }

    #[test]
    fn presets_are_finite_z_up_views_preserving_target_and_distance() {
        let viewport = [800, 600];
        let presets = [
            (Scene::front as fn(&mut Scene), [0.0, -1.0, 0.0], DVec3::Z),
            (Scene::side, [1.0, 0.0, 0.0], DVec3::Z),
            (Scene::top, [0.0, 0.0, 1.0], DVec3::Y),
        ];
        for (preset, eye, screen_up) in presets {
            let mut scene = two_cloud_scene();
            scene.camera.target = DVec3::new(5.0, -2.0, 7.0);
            scene.camera.distance = 12.0;
            preset(&mut scene);

            let camera = &scene.camera;
            assert_eq!(camera.target, DVec3::new(5.0, -2.0, 7.0));
            assert_eq!(camera.distance, 12.0);
            assert_near((camera.origin() - camera.target) / camera.distance, eye);
            let matrix = camera.view_projection(viewport);
            assert!(matrix.is_finite(), "{matrix:?}");
            let clip = matrix * (camera.target + screen_up - camera.origin()).extend(1.0);
            assert!(clip.x.abs() < 1e-9 && clip.y > 0.0, "{clip:?}");
        }
    }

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
