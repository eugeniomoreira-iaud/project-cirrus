//! Versioned `.cirrus-scene` JSON records: what a saved scene holds, how it
//! is validated, and atomic save and load. Runtime keys, GPU data, undo
//! history and point records never enter the file.

use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_2, PI};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use glam::{DQuat, DVec3};
use nebula_core::Aabb;
use nebula_render::{Camera, ClipBox, ColorMode, EdlSettings, Projection, RenderLimits, Transform};

use nebula_core::edits::{read_layer, write_layer, Layer, LayerSpec, Members};

use crate::analysis::{is_stored, stored_fields, Analysis, Coverage};
use crate::classes::{ClassEntry, ClassTable, FIRST_DELETION_INDEX};
use crate::cloud_tree::{CloudTree, Folder, FolderId, TreeNode, UNNUMBERED};
use crate::edits::{EditLayer, EditStack, LayerState};
use crate::georef::GeorefRecord;
use crate::looks::{AutoInputs, LookDto, RenderSettingsDto};
use crate::measurements::{MeasureKind, Measurement, MeasurementEndpoint};
use crate::registration::RegistrationRecord;
use crate::scene::{
    color_availability, color_supported, CloudState, Part, SavedBox, Scene, SourceIdentity,
};
use crate::section::Section;
use crate::transform_steps::TransformStep;
use crate::views::{PathDto, ViewDto, ViewsState};

/// The scene format version this build writes; it also reads version 1,
/// which has no class table, version 2, which has no edit layers, version
/// 3, which has no cloud scale, and version 4, which has no parts.
pub const SCENE_VERSION: u32 = 5;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct SceneFileV1 {
    pub version: u32,
    pub clouds: Vec<CloudDto>,
    pub camera: CameraDto,
    pub limits: LimitsDto,
    pub edl: EdlDto,
    /// The scene's look; absent in older files, which open with the default.
    #[serde(default)]
    pub look: Option<LookDto>,
    /// Still render settings; absent in older files.
    #[serde(default)]
    pub render_still: Option<RenderSettingsDto>,
    pub measurements: Vec<MeasurementDto>,
    /// Absent in version 1 files, which open with the standard table.
    #[serde(default)]
    pub classes: Vec<ClassEntry>,
    /// Edit layers in stack order; absent before version 3.
    #[serde(default)]
    pub layers: Vec<LayerRefDto>,
    /// Registration records, one per moving cloud; absent before version 4.
    #[serde(default)]
    pub registrations: Vec<RegistrationRecord>,
    /// ID of the reference cloud; absent before it was stored.
    #[serde(default)]
    pub reference: Option<u64>,
    /// Every cloud's transform history; absent in older files.
    #[serde(default)]
    pub transform_steps: Vec<TransformStep>,
    /// The box clipping every cloud; absent in older files.
    #[serde(default)]
    pub scene_clip: Option<ClipDto>,
    /// Named clip boxes; absent in older files.
    #[serde(default)]
    pub saved_boxes: Vec<SavedBoxDto>,
    /// Saved sections; absent in older files.
    #[serde(default)]
    pub sections: Vec<Section>,
    /// The last applied georeference; absent in older files.
    #[serde(default)]
    pub georeference: Option<GeorefRecord>,
    /// EPSG code; absent in older files.
    #[serde(default)]
    pub crs: Option<u32>,
    /// The Clouds panel's folders; absent in older files, which open flat.
    #[serde(default)]
    pub tree: Vec<TreeNodeDto>,
    /// Saved camera views; absent in older files.
    #[serde(default)]
    pub views: Vec<ViewDto>,
    /// Camera path settings; absent in older files.
    #[serde(default)]
    pub path: Option<PathDto>,
    /// Path render settings; absent in older files.
    #[serde(default)]
    pub render_path: Option<RenderSettingsDto>,
    /// Analysis runs, fields and shown fields; absent in older files.
    #[serde(default)]
    pub analysis: Analysis,
    /// Field file names that undo or redo of a removed run still needs.
    #[serde(skip)]
    pub kept_fields: Vec<String>,
    /// Contents of `layers`, one per entry, kept in the edits folder next to
    /// the scene rather than in its JSON.
    #[serde(skip)]
    pub layer_data: Vec<Layer>,
    /// One status line per layer or part file that could not be read; the
    /// scene opens without those layers, and those parts stay unresolved.
    #[serde(skip)]
    pub layer_errors: Vec<String>,
    /// The last ground model; absent in older files.
    #[serde(default)]
    pub ground: Option<crate::ground::GroundModel>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum TreeNodeDto {
    Cloud(u64),
    Folder {
        /// Absent in older files; `CloudTree::from_roots` numbers those.
        #[serde(default)]
        id: Option<u64>,
        name: String,
        open: bool,
        visible: bool,
        children: Vec<TreeNodeDto>,
    },
}

impl From<&TreeNode> for TreeNodeDto {
    fn from(node: &TreeNode) -> Self {
        match node {
            TreeNode::Cloud(id) => TreeNodeDto::Cloud(*id),
            TreeNode::Folder(folder) => TreeNodeDto::Folder {
                id: Some(folder.id.0),
                name: folder.name.clone(),
                open: folder.open,
                visible: folder.visible,
                children: folder.children.iter().map(Self::from).collect(),
            },
        }
    }
}

impl From<&TreeNodeDto> for TreeNode {
    fn from(node: &TreeNodeDto) -> Self {
        match node {
            TreeNodeDto::Cloud(id) => TreeNode::Cloud(*id),
            TreeNodeDto::Folder {
                id,
                name,
                open,
                visible,
                children,
            } => TreeNode::Folder(Folder {
                id: id.map_or(UNNUMBERED, FolderId),
                name: name.clone(),
                open: *open,
                visible: *visible,
                children: children.iter().map(Self::from).collect(),
            }),
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct LayerRefDto {
    pub id: u64,
    pub cloud_id: u64,
    /// `{id}.layer`, inside the edits folder next to the scene file
    /// (`site.cirrus-edits` for `site.cirrus-scene`).
    pub file: String,
    /// False when the cloud's source changed since the layer was made.
    pub enabled: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct CloudDto {
    pub id: u64,
    pub name: String,
    pub original_input: String,
    pub output_path: String,
    pub source_identity: SourceIdentity,
    pub visible: bool,
    pub point_size: f32,
    pub color: ColorDto,
    pub transform: TransformDto,
    pub clip: Option<ClipDto>,
    /// Set for a part of another cloud; absent before version 5.
    #[serde(default)]
    pub part: Option<PartDto>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct PartDto {
    /// `{cloud id}.part` in the edits folder, holding the kept points in
    /// cache numbering; absent for a clone of a whole cloud. Once opened it
    /// is the file's absolute path, which a later save copies from.
    pub file: Option<String>,
    pub source_name: String,
    /// The kept points: in memory for an open part, read from `file` on open.
    #[serde(skip)]
    pub mask: Option<Arc<Members>>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct TransformDto {
    pub translation: [f64; 3],
    pub pivot: [f64; 3],
    pub rotation_xyzw: [f64; 4],
    /// Absent before version 4, which opens at scale 1.
    #[serde(default = "unit_scale")]
    pub scale: f64,
}

fn unit_scale() -> f64 {
    1.0
}

impl From<&Transform> for TransformDto {
    fn from(transform: &Transform) -> Self {
        TransformDto {
            translation: transform.translation.to_array(),
            pivot: transform.pivot.to_array(),
            rotation_xyzw: transform.rotation.to_array(),
            scale: transform.scale,
        }
    }
}

impl From<&TransformDto> for Transform {
    fn from(dto: &TransformDto) -> Self {
        Transform {
            translation: DVec3::from_array(dto.translation),
            rotation: DQuat::from_array(dto.rotation_xyzw).normalize(),
            pivot: DVec3::from_array(dto.pivot),
            scale: dto.scale,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct SavedBoxDto {
    pub name: String,
    /// Persistent cloud ID; absent for the scene box.
    pub cloud: Option<u64>,
    pub clip: ClipDto,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ClipDto {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub keep_inside: bool,
    /// Radians; absent before clip boxes turned.
    #[serde(default)]
    pub yaw: f64,
    /// Absent before boxes could be switched off or hidden.
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(default = "yes")]
    pub shown: bool,
}

fn yes() -> bool {
    true
}

fn check_clip(at: &str, clip: &ClipDto) -> Result<(), String> {
    finite(&format!("{at}.min"), &clip.min)?;
    finite(&format!("{at}.max"), &clip.max)?;
    if !clip.yaw.is_finite() {
        return Err(format!("{at}.yaw: not a finite number"));
    }
    if (0..3).any(|axis| clip.min[axis] > clip.max[axis]) {
        return Err(format!("{at}: minimum exceeds maximum on an axis"));
    }
    Ok(())
}

impl From<&ClipBox> for ClipDto {
    fn from(clip: &ClipBox) -> Self {
        Self {
            min: clip.bounds.min,
            max: clip.bounds.max,
            keep_inside: clip.keep_inside,
            yaw: clip.yaw,
            active: clip.active,
            shown: clip.shown,
        }
    }
}

impl From<&ClipDto> for ClipBox {
    fn from(clip: &ClipDto) -> Self {
        Self {
            bounds: Aabb::new(clip.min, clip.max),
            yaw: clip.yaw,
            keep_inside: clip.keep_inside,
            active: clip.active,
            shown: clip.shown,
            fade: 1.0,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(tag = "mode", content = "value")]
pub enum ColorDto {
    Rgb,
    Intensity,
    Elevation,
    Uniform([f32; 3]),
    Classification,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(tag = "mode", content = "value")]
pub enum ProjectionDto {
    Perspective,
    Orthographic,
}

fn dolly_below() -> f64 {
    nebula_render::DOLLY_BELOW
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct CameraDto {
    pub target: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub distance: f64,
    pub vertical_fov: f64,
    pub ortho_height: f64,
    pub projection: ProjectionDto,
    /// `Camera::dolly_below`; older files have none.
    #[serde(default = "dolly_below")]
    pub dolly_below: f64,
}

impl From<&Camera> for CameraDto {
    fn from(camera: &Camera) -> Self {
        Self {
            target: camera.target.to_array(),
            yaw: camera.yaw,
            pitch: camera.pitch,
            distance: camera.distance,
            vertical_fov: camera.vertical_fov,
            ortho_height: camera.ortho_height,
            dolly_below: camera.dolly_below,
            projection: match camera.projection {
                Projection::Perspective => ProjectionDto::Perspective,
                Projection::Orthographic => ProjectionDto::Orthographic,
            },
        }
    }
}

impl From<&CameraDto> for Camera {
    fn from(camera: &CameraDto) -> Self {
        Self {
            target: DVec3::from_array(camera.target),
            yaw: camera.yaw,
            pitch: camera.pitch,
            distance: camera.distance,
            vertical_fov: camera.vertical_fov,
            ortho_height: camera.ortho_height,
            dolly_below: camera.dolly_below,
            projection: match camera.projection {
                ProjectionDto::Perspective => Projection::Perspective,
                ProjectionDto::Orthographic => Projection::Orthographic,
            },
        }
    }
}

impl From<ColorMode> for ColorDto {
    fn from(mode: ColorMode) -> Self {
        match mode {
            ColorMode::Rgb => ColorDto::Rgb,
            ColorMode::Intensity => ColorDto::Intensity,
            ColorMode::Elevation => ColorDto::Elevation,
            ColorMode::Uniform(color) => ColorDto::Uniform(color),
            ColorMode::Classification => ColorDto::Classification,
            // Stored as the analysis `shown` entry, or a view's `scalar`.
            ColorMode::Scalar { .. } => ColorDto::Rgb,
        }
    }
}

impl From<ColorDto> for ColorMode {
    fn from(color: ColorDto) -> Self {
        match color {
            ColorDto::Rgb => ColorMode::Rgb,
            ColorDto::Intensity => ColorMode::Intensity,
            ColorDto::Elevation => ColorMode::Elevation,
            ColorDto::Uniform(color) => ColorMode::Uniform(color),
            ColorDto::Classification => ColorMode::Classification,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct LimitsDto {
    pub point_budget: u64,
    pub cpu_bytes: u64,
    pub gpu_bytes: u64,
}

/// Viewport-wide eye-dome lighting, saved with the scene.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct EdlDto {
    pub enabled: bool,
    pub strength: f32,
    pub radius: f32,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct EndpointDto {
    pub cloud: u64,
    pub source_identity: SourceIdentity,
    pub node_name: String,
    pub record_index: u32,
    pub local_position: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap: Option<nebula_core::snap::SnapKind>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct MeasurementDto {
    pub first: EndpointDto,
    pub second: EndpointDto,
    #[serde(default)]
    pub kind: MeasureKind,
    /// Vertices after the second.
    #[serde(default)]
    pub more: Vec<EndpointDto>,
}

/// Checks every record before it is written or after it is read, naming the
/// offending field.
pub fn validate(file: &SceneFileV1) -> Result<(), String> {
    if !(1..=SCENE_VERSION).contains(&file.version) {
        return Err(unsupported_version(u64::from(file.version)));
    }
    let mut layer_ids = HashSet::new();
    for (index, layer) in file.layers.iter().enumerate() {
        if !layer_ids.insert(layer.id) {
            return Err(format!("layers[{index}].id: {} is not unique", layer.id));
        }
        if layer.file != format!("{}.layer", layer.id) {
            return Err(format!(
                "layers[{index}].file: must be {}.layer, not {:?}",
                layer.id, layer.file
            ));
        }
    }
    let mut indices = HashSet::new();
    for (index, entry) in file.classes.iter().enumerate() {
        if !indices.insert(entry.index) {
            return Err(format!(
                "classes[{index}].index: must be unique, not {}",
                entry.index
            ));
        }
        let code_matches = match entry.code {
            Some(code) => u32::from(code) == entry.index,
            None => entry.index >= 256,
        };
        if !code_matches {
            return Err(format!(
                "classes[{index}].code: must equal the index below 256 and be absent from 256, not {:?}",
                entry.code
            ));
        }
    }
    let camera = &file.camera;
    finite("camera.target", &camera.target)?;
    finite("camera.yaw", &[camera.yaw])?;
    if !(-FRAC_PI_2..=FRAC_PI_2).contains(&camera.pitch) {
        return Err(format!(
            "camera.pitch: must be within -pi/2 to pi/2 radians, not {}",
            camera.pitch
        ));
    }
    for (field, value) in [
        ("camera.distance", camera.distance),
        ("camera.ortho_height", camera.ortho_height),
    ] {
        if !(value.is_finite() && value > 0.0) {
            return Err(format!("{field}: must be positive, not {value}"));
        }
    }
    if !(camera.vertical_fov > 0.0 && camera.vertical_fov < PI) {
        return Err(format!(
            "camera.vertical_fov: must be between 0 and pi radians, not {}",
            camera.vertical_fov
        ));
    }
    let limits = &file.limits;
    if limits.point_budget == 0 || limits.cpu_bytes == 0 || limits.gpu_bytes == 0 {
        return Err("limits: point budget and memory limits must be positive".to_owned());
    }
    edl_settings(&file.edl)
        .validate()
        .map_err(|error| format!("edl: {error}"))?;
    if let Some(look) = &file.look {
        let auto = AutoInputs {
            target_distance: 1.0,
            visible_points: 0,
            viewport: [1920, 1080],
            ..AutoInputs::default()
        };
        look.resolve(&auto)
            .validate()
            .map_err(|error| format!("look: {error}"))?;
    }
    for (name, settings) in [
        ("render_still", &file.render_still),
        ("render_path", &file.render_path),
    ] {
        if let Some(settings) = settings {
            settings
                .validate()
                .map_err(|error| format!("{name}: {error}"))?;
        }
    }
    if let Some(path) = &file.path {
        if ![24, 30, 60].contains(&path.fps) {
            return Err(format!("path.fps: must be 24, 30 or 60, not {}", path.fps));
        }
    }
    for (index, view) in file.views.iter().enumerate() {
        for (field, value) in [("step_s", view.step_s), ("hold_s", view.hold_s)] {
            if !value.is_finite() || value < 0.0 {
                return Err(format!("views[{index}].{field}: must be 0 or more"));
            }
        }
    }
    let mut ids = HashSet::new();
    for (index, cloud) in file.clouds.iter().enumerate() {
        let at = |field: &str| format!("clouds[{index}].{field}");
        if !ids.insert(cloud.id) {
            return Err(format!("{}: duplicate cloud ID {}", at("id"), cloud.id));
        }
        for (field, path) in [
            ("output_path", &cloud.output_path),
            ("original_input", &cloud.original_input),
        ] {
            if path.trim().is_empty() {
                return Err(format!("{}: must not be empty", at(field)));
            }
        }
        let part_file = cloud.part.as_ref().and_then(|part| part.file.as_ref());
        if let Some(file) = part_file.filter(|file| **file != part_file_name(cloud.id)) {
            return Err(format!(
                "{}: must be {}, not {file:?}",
                at("part.file"),
                part_file_name(cloud.id)
            ));
        }
        if !(1.0..=20.0).contains(&cloud.point_size) {
            return Err(format!(
                "{}: must be 1 to 20 pixels, not {}",
                at("point_size"),
                cloud.point_size
            ));
        }
        if let ColorDto::Uniform(color) = cloud.color {
            if !color.iter().all(|value| (0.0..=1.0).contains(value)) {
                return Err(format!(
                    "{}: uniform components must be 0 to 1, not {color:?}",
                    at("color")
                ));
            }
        }
        check_transform(&at("transform"), &cloud.transform)?;
        if let Some(clip) = &cloud.clip {
            check_clip(&at("clip"), clip)?;
        }
    }
    if let Some(clip) = &file.scene_clip {
        check_clip("scene_clip", clip)?;
    }
    for (index, saved) in file.saved_boxes.iter().enumerate() {
        check_clip(&format!("saved_boxes[{index}].clip"), &saved.clip)?;
    }
    let mut section_ids = HashSet::new();
    for (index, section) in file.sections.iter().enumerate() {
        if !section_ids.insert(section.id) {
            return Err(format!(
                "sections[{index}].id: {} is not unique",
                section.id
            ));
        }
        section
            .check()
            .map_err(|why| format!("sections[{index}] ({}): {why}", section.name))?;
    }
    if let Some(id) = file.reference.filter(|id| !ids.contains(id)) {
        return Err(format!("reference: no cloud with ID {id}"));
    }
    check_tree(&file.tree, &ids, &mut HashSet::new())?;
    let mut record_ids = HashSet::new();
    for (index, record) in file.registrations.iter().enumerate() {
        if !record_ids.insert(record.id) {
            return Err(format!(
                "registrations[{index}].id: {} is not unique",
                record.id
            ));
        }
        if !ids.contains(&record.moving.id) {
            return Err(format!(
                "registrations[{index}].moving.id: no cloud with ID {}",
                record.moving.id
            ));
        }
    }
    let mut run_ids = HashSet::new();
    for (index, run) in file.analysis.runs.iter().enumerate() {
        if !run_ids.insert(run.id) {
            return Err(format!(
                "analysis.runs[{index}].id: {} is not unique",
                run.id
            ));
        }
    }
    let mut field_ids = HashSet::new();
    for (index, field) in file.analysis.fields.iter().enumerate() {
        if !field_ids.insert(field.id) {
            return Err(format!(
                "analysis.fields[{index}].id: {} is not unique",
                field.id
            ));
        }
        if !run_ids.contains(&field.run) {
            return Err(format!(
                "analysis.fields[{index}].run: no run with ID {}",
                field.run
            ));
        }
    }
    for (index, step) in file.transform_steps.iter().enumerate() {
        if !ids.contains(&step.cloud) {
            return Err(format!(
                "transform_steps[{index}].cloud: no cloud with ID {}",
                step.cloud
            ));
        }
        check_transform(
            &format!("transform_steps[{index}].transform"),
            &step.transform,
        )?;
    }
    for (index, measurement) in file.measurements.iter().enumerate() {
        let count = 2 + measurement.more.len();
        let (fits, need) = match measurement.kind {
            MeasureKind::Distance | MeasureKind::Height => (count == 2, "exactly 2 points"),
            MeasureKind::Polyline => (true, ""),
            MeasureKind::Area => (count >= 3, "at least 3 points"),
        };
        if !fits {
            return Err(format!(
                "measurements[{index}].more: {:?} needs {need}, not {count}",
                measurement.kind
            ));
        }
        let ends = [
            ("first".to_owned(), &measurement.first),
            ("second".to_owned(), &measurement.second),
        ]
        .into_iter()
        .chain(
            measurement
                .more
                .iter()
                .enumerate()
                .map(|(j, end)| (format!("more[{j}]"), end)),
        );
        for (end, endpoint) in ends {
            let at = |field: &str| format!("measurements[{index}].{end}.{field}");
            if !ids.contains(&endpoint.cloud) {
                return Err(format!(
                    "{}: no cloud with ID {}",
                    at("cloud"),
                    endpoint.cloud
                ));
            }
            if !legal_node_name(&endpoint.node_name) {
                return Err(format!(
                    "{}: {:?} is not r followed by digits 0 to 7",
                    at("node_name"),
                    endpoint.node_name
                ));
            }
            finite(&at("local_position"), &endpoint.local_position)?;
        }
    }
    Ok(())
}

fn check_transform(at: &str, transform: &TransformDto) -> Result<(), String> {
    finite(&format!("{at}.translation"), &transform.translation)?;
    finite(&format!("{at}.pivot"), &transform.pivot)?;
    let length = DQuat::from_array(transform.rotation_xyzw).length();
    if !length.is_finite() || (length - 1.0).abs() > 1e-6 {
        return Err(format!(
            "{at}.rotation_xyzw: must be a unit quaternion, not length {length}"
        ));
    }
    if !(transform.scale.is_finite() && transform.scale > 0.0) {
        return Err(format!(
            "{at}.scale: must be a positive finite number, not {}",
            transform.scale
        ));
    }
    Ok(())
}

fn unsupported_version(version: u64) -> String {
    format!(
        "Scene format version {version} is not supported; this Cirrus reads versions 1 to {SCENE_VERSION}"
    )
}

fn finite(field: &str, values: &[f64]) -> Result<(), String> {
    if values.iter().all(|value| value.is_finite()) {
        Ok(())
    } else {
        Err(format!("{field}: must be finite numbers, not {values:?}"))
    }
}

/// Octree node names: `r` followed by child indices 0 to 7.
fn legal_node_name(name: &str) -> bool {
    name.strip_prefix('r')
        .is_some_and(|rest| rest.bytes().all(|byte| (b'0'..=b'7').contains(&byte)))
}

/// Validates, then replaces `path` through a staged file in the same
/// directory, so a failed save leaves the previous file untouched.
pub fn save_atomic(path: &Path, file: &SceneFileV1) -> Result<(), String> {
    validate(file)?;
    let bytes = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
    write_atomic(path, &bytes)
}

/// Replaces `path` with `bytes` through a staged file in the same directory.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut temp, bytes).map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

/// Reads and validates a scene file; versions other than 1 to 5 are refused
/// before their contents are interpreted.
pub fn load(path: &Path) -> Result<SceneFileV1, String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("{} is not valid scene JSON: {error}", path.display()))?;
    match value.get("version").and_then(serde_json::Value::as_u64) {
        Some(version) if (1..=u64::from(SCENE_VERSION)).contains(&version) => {}
        Some(version) => return Err(unsupported_version(version)),
        None => return Err(format!("{} has no scene format version", path.display())),
    }
    let file = serde_json::from_value(value)
        .map_err(|error| format!("{} is not a valid scene: {error}", path.display()))?;
    validate(&file)?;
    Ok(file)
}

/// File worker: stores paths relative to the scene's directory where they
/// share its root, then saves atomically.
///
/// Before relocating: every field whose file is not directly in the target
/// edits folder is copied to `<folder>/<id>.field` and its path rewritten.
/// Returns (field id, new absolute path) per copy.
pub fn save_to(path: &Path, mut file: SceneFileV1) -> Result<Vec<(u64, String)>, String> {
    let dir = scene_dir(path)?;
    let folder = dir.join(edits_folder(path));
    let home = std::fs::canonicalize(&folder).ok();
    let mut moved = Vec::new();
    for field in &mut file.analysis.fields {
        let source = PathBuf::from(&field.path);
        let inside = home.is_some()
            && source
                .parent()
                .and_then(|parent| std::fs::canonicalize(parent).ok())
                == home;
        // Previews have no file; a missing source keeps its record as is.
        if field.path.is_empty() || inside || !source.is_file() {
            continue;
        }
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("Cannot create {}: {error}", folder.display()))?;
        let target = folder.join(format!("{}.field", field.id));
        std::fs::copy(&source, &target)
            .map_err(|error| format!("Cannot copy field {}: {error}", field.id))?;
        let cores = crate::c2c_job::cores_path(&source);
        if cores.is_file() {
            std::fs::copy(&cores, crate::c2c_job::cores_path(&target))
                .map_err(|error| format!("Cannot copy core points {}: {error}", field.id))?;
        }
        field.path = portable(&target);
        moved.push((field.id, field.path.clone()));
    }
    if let Some(ground) = &mut file.ground {
        let source = PathBuf::from(&ground.path);
        let target = folder.join(GROUND_RASTER);
        let inside = std::fs::canonicalize(&target).ok() == std::fs::canonicalize(&source).ok();
        if !inside && source.is_file() {
            std::fs::create_dir_all(&folder)
                .map_err(|error| format!("Cannot create {}: {error}", folder.display()))?;
            std::fs::copy(&source, &target)
                .map_err(|error| format!("Cannot copy the ground model: {error}"))?;
            ground.path = portable(&target);
        }
    }
    // Names first: validation wants `<id>.part`; files are written after it.
    let mut stored_parts = Vec::new();
    for (index, cloud) in file.clouds.iter_mut().enumerate() {
        let name = part_file_name(cloud.id);
        // A clone of a whole cloud has no mask file to name.
        if let Some(file) = (cloud.part.as_mut()).and_then(|part| part.file.as_mut()) {
            stored_parts.push((index, std::mem::replace(file, name)));
        }
    }
    relocate(&mut file, |stored| relative_path(&dir, stored));
    validate(&file)?;
    for (index, stored) in stored_parts {
        let cloud = &file.clouds[index];
        let name = part_file_name(cloud.id);
        let part = cloud.part.as_ref().expect("collected above");
        let target = folder.join(&name);
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("Cannot create {}: {error}", folder.display()))?;
        match &part.mask {
            // An open part: its points are in memory.
            Some(mask) if stored == name => {
                let layer = Layer {
                    spec: LayerSpec {
                        id: cloud.id,
                        ops: Vec::new(),
                        target: 0,
                        visible: Vec::new(),
                        clip: None,
                        scene_clip: None,
                    },
                    members: (**mask).clone(),
                    complete: true,
                };
                write_layer(&target, &layer)
                    .map_err(|error| format!("Cannot save part {}: {error}", cloud.name))?;
            }
            // An unresolved part keeps its file as it is; Save as copies it.
            _ => {
                let source = PathBuf::from(&stored);
                let same =
                    std::fs::canonicalize(&source).ok() == std::fs::canonicalize(&target).ok();
                if !same && source.is_file() {
                    std::fs::copy(&source, &target)
                        .map_err(|error| format!("Cannot copy part {}: {error}", cloud.name))?;
                } else if !same {
                    // An older file of that name would open with the wrong points.
                    match std::fs::remove_file(&target) {
                        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                            return Err(format!("Cannot remove {}: {error}", target.display()));
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    if !file.layers.is_empty() {
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("Cannot create {}: {error}", folder.display()))?;
    }
    for (entry, layer) in file.layers.iter().zip(&file.layer_data) {
        write_layer(&folder.join(&entry.file), layer)
            .map_err(|error| format!("Cannot save layer {}: {error}", entry.id))?;
    }
    save_atomic(path, &file)?;
    // Undone and discarded layers leave once the scene no longer lists them.
    let kept = file
        .layers
        .iter()
        .map(|entry| folder.join(&entry.file))
        .collect::<HashSet<_>>();
    let fields = file
        .analysis
        .fields
        .iter()
        .map(|field| field.path.rsplit('/').next().unwrap_or_default())
        .chain(file.kept_fields.iter().map(String::as_str))
        .collect::<HashSet<_>>();
    // Open and unresolved parts alike; an undone part holds its points in memory.
    let parts = (file.clouds.iter())
        .filter_map(|cloud| cloud.part.as_ref()?.file.as_ref())
        .map(|name| folder.join(name))
        .collect::<HashSet<_>>();
    if let Ok(entries) = std::fs::read_dir(&folder) {
        for entry in entries.flatten() {
            let path = entry.path();
            let extension = path.extension().and_then(|extension| extension.to_str());
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // `<id>.cores.csv` goes with `<id>.field`.
            let cores_of = name
                .strip_suffix(".cores.csv")
                .map(|stem| format!("{stem}.field"));
            if (name == GROUND_RASTER && file.ground.is_none())
                || (extension == Some("layer") && !kept.contains(&path))
                || (extension == Some("part") && !parts.contains(&path))
                || (extension == Some("field") && !fields.contains(name.as_ref()))
                || cores_of.is_some_and(|field| !fields.contains(field.as_str()))
            {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    Ok(moved)
}

const GROUND_RASTER: &str = "ground.raster";

/// Where `save_to` keeps the ground raster of the scene at `path`, if it is there.
pub fn saved_ground_raster(path: &Path) -> Option<String> {
    let dir = scene_dir(path).ok()?;
    let raster = existing_edits_folder(&dir, path).join(GROUND_RASTER);
    raster.is_file().then(|| portable(&raster))
}

/// The absolute path of cloud `id`'s part file in the scene at `path`, once saved.
pub fn saved_part_file(path: &Path, id: u64) -> Option<String> {
    let dir = scene_dir(path).ok()?;
    let file = existing_edits_folder(&dir, path).join(part_file_name(id));
    file.is_file().then(|| portable(&file))
}

/// Scene and edits-folder extensions: the new ones are written, the legacy
/// ones are read for good.
pub const SCENE_EXT: &str = "nebula-scene";
pub const LEGACY_SCENE_EXT: &str = "cirrus-scene";
const EDITS_EXT: &str = "nebula-edits";
const LEGACY_EDITS_EXT: &str = "cirrus-edits";

/// `site.nebula-edits` for `site.nebula-scene`, `site.cirrus-edits` for
/// `site.cirrus-scene`: the sidecar follows the scene's extension.
fn edits_folder(scene: &Path) -> String {
    let stem = scene
        .file_stem()
        .map_or("scene".into(), |stem| stem.to_string_lossy());
    let legacy = scene.extension().is_some_and(|ext| ext == LEGACY_SCENE_EXT);
    format!(
        "{stem}.{}",
        if legacy { LEGACY_EDITS_EXT } else { EDITS_EXT }
    )
}

/// The edits folder to read in `dir`: a new scene without new edits falls
/// back to the legacy folder of that name.
fn existing_edits_folder(dir: &Path, scene: &Path) -> PathBuf {
    let folder = dir.join(edits_folder(scene));
    let legacy = folder.with_extension(LEGACY_EDITS_EXT);
    if !folder.exists() && legacy.exists() {
        legacy
    } else {
        folder
    }
}

/// File worker: loads a scene and resolves its paths against its directory.
pub fn open_from(path: &Path) -> Result<SceneFileV1, String> {
    let mut file = load(path)?;
    let dir = scene_dir(path)?;
    relocate(&mut file, |stored| absolute_path(&dir, stored));
    let folder = existing_edits_folder(&dir, path);
    for entry in std::mem::take(&mut file.layers) {
        match read_layer(&folder.join(&entry.file)) {
            Ok(layer) => {
                file.layer_data.push(layer);
                file.layers.push(entry);
            }
            Err(error) => file
                .layer_errors
                .push(format!("Layer {} could not be read: {error}", entry.id)),
        }
    }
    for cloud in &mut file.clouds {
        let Some(part) = &mut cloud.part else {
            continue;
        };
        let Some(name) = &part.file else {
            continue;
        };
        let path = folder.join(name);
        match read_layer(&path) {
            Ok(layer) => part.mask = Some(Arc::new(layer.members)),
            Err(error) => file.layer_errors.push(format!(
                "{} stays closed: its part file could not be read: {error}",
                cloud.name
            )),
        }
        part.file = Some(portable(&path));
    }
    Ok(file)
}

/// `<cloud id>.part`, in the edits folder.
fn part_file_name(id: u64) -> String {
    format!("{id}.part")
}

fn scene_dir(path: &Path) -> Result<PathBuf, String> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let canonical = std::fs::canonicalize(&parent)
        .map_err(|error| format!("Cannot resolve {}: {error}", parent.display()))?;
    Ok(PathBuf::from(portable(&canonical)))
}

fn relocate(file: &mut SceneFileV1, map: impl Fn(&str) -> String) {
    let identity = |identity: &mut SourceIdentity| {
        for fingerprint in &mut identity.files {
            fingerprint.path = map(&fingerprint.path);
        }
    };
    for cloud in &mut file.clouds {
        cloud.original_input = map(&cloud.original_input);
        cloud.output_path = map(&cloud.output_path);
        identity(&mut cloud.source_identity);
    }
    for field in &mut file.analysis.fields {
        field.path = map(&field.path);
    }
    if let Some(ground) = &mut file.ground {
        ground.path = map(&ground.path);
    }
    for measurement in &mut file.measurements {
        identity(&mut measurement.first.source_identity);
        identity(&mut measurement.second.source_identity);
        for end in &mut measurement.more {
            identity(&mut end.source_identity);
        }
    }
}

/// Forward slashes, without the Windows verbatim `\\?\` prefix, matching
/// source fingerprint paths.
fn portable(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    if let Some(rest) = text.strip_prefix("//?/UNC/") {
        format!("//{rest}")
    } else {
        text.strip_prefix("//?/").unwrap_or(&text).to_owned()
    }
}

/// `path` relative to `dir` when both share a drive or root; otherwise the
/// absolute path unchanged. Purely lexical: both are already canonical.
fn relative_path(dir: &Path, path: &str) -> String {
    let target = Path::new(path);
    if !target.is_absolute() {
        return path.to_owned();
    }
    let base = dir.components().collect::<Vec<_>>();
    let target = target.components().collect::<Vec<_>>();
    let root = base
        .iter()
        .take_while(|part| matches!(part, Component::Prefix(_) | Component::RootDir))
        .count();
    let common = base.iter().zip(&target).take_while(|(a, b)| a == b).count();
    if common < root {
        return path.to_owned();
    }
    let mut parts = vec![".."; base.len() - common]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    parts.extend(
        target[common..]
            .iter()
            .map(|part| part.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

/// Resolves a stored path against `dir`, removing `.` and `..` lexically.
fn absolute_path(dir: &Path, stored: &str) -> String {
    let mut resolved = PathBuf::new();
    for part in dir.join(stored).components() {
        match part {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            part => resolved.push(part),
        }
    }
    portable(&resolved)
}

fn check_tree(
    nodes: &[TreeNodeDto],
    ids: &HashSet<u64>,
    seen: &mut HashSet<u64>,
) -> Result<(), String> {
    for node in nodes {
        match node {
            TreeNodeDto::Cloud(id) if !ids.contains(id) => {
                return Err(format!("tree: cloud {id} is not in clouds"))
            }
            TreeNodeDto::Cloud(id) if !seen.insert(*id) => {
                return Err(format!("tree: cloud {id} appears twice"))
            }
            TreeNodeDto::Cloud(_) => {}
            TreeNodeDto::Folder { name, .. } if name.trim().is_empty() => {
                return Err("tree: folder name must not be empty".to_owned())
            }
            TreeNodeDto::Folder { children, .. } => check_tree(children, ids, seen)?,
        }
    }
    Ok(())
}

/// In-memory scene record; paths stay absolute until a file worker saves it.
pub fn snapshot(
    scene: &Scene,
    unresolved: &[CloudDto],
    edl: EdlSettings,
    look: &LookDto,
    render_still: &RenderSettingsDto,
) -> SceneFileV1 {
    let camera = &scene.camera;
    // A shelved (undone) cloud leaves nothing in the file.
    let shelved = scene
        .shelved
        .values()
        .map(|s| s.cloud.persistent_cloud_id)
        .collect::<HashSet<_>>();
    let (saved_layers, shelved_layers): (Vec<_>, Vec<_>) = scene
        .edits
        .layers()
        .into_iter()
        .filter(|edit| matches!(edit.state, LayerState::Active | LayerState::SourceChanged))
        .partition(|edit| !shelved.contains(&edit.cloud));
    let shelved_classes = shelved_layers
        .iter()
        .map(|edit| edit.layer.spec.target)
        .filter(|target| *target >= FIRST_DELETION_INDEX)
        .collect::<HashSet<_>>();
    let mut clouds = scene
        .clouds
        .iter()
        .map(|cloud| {
            let view = &cloud.view;
            CloudDto {
                id: cloud.persistent_cloud_id,
                name: cloud.name.clone(),
                original_input: portable(&cloud.original_input),
                output_path: portable(&cloud.output_path),
                source_identity: cloud.source_identity.clone(),
                visible: view.visible,
                point_size: view.point_size,
                color: view.color.into(),
                transform: TransformDto::from(&view.transform),
                clip: view.clip.as_ref().map(ClipDto::from),
                part: cloud.part.as_ref().map(|part| PartDto {
                    file: part
                        .mask
                        .is_some()
                        .then(|| part_file_name(cloud.persistent_cloud_id)),
                    source_name: part.source_name.clone(),
                    mask: part.mask.clone(),
                }),
            }
        })
        .collect::<Vec<_>>();
    clouds.extend(unresolved.iter().cloned());
    // A record whose moving cloud was closed goes; one whose cloud is only
    // missing on disk (unresolved) stays.
    let registrations = scene
        .registrations
        .iter()
        .filter(|record| clouds.iter().any(|cloud| cloud.id == record.moving.id))
        .cloned()
        .collect();
    // A field whose cloud is closed goes; one whose cloud is only missing on
    // disk (unresolved) stays.
    let mut analysis = scene.analysis.clone();
    analysis.fields.retain(|field| {
        field.coverage != Coverage::VisiblePart && clouds.iter().any(|cloud| field.on(cloud.id))
    });
    let runs: HashSet<u64> = scene
        .analysis
        .fields
        .iter()
        .filter(|f| f.coverage != Coverage::VisiblePart)
        .map(|f| f.run)
        .collect();
    let previews: HashSet<u64> = scene
        .analysis
        .fields
        .iter()
        .filter(|f| f.coverage == Coverage::VisiblePart && !runs.contains(&f.run))
        .map(|f| f.run)
        .collect();
    analysis.runs.retain(|run| !previews.contains(&run.id));
    for field in &mut analysis.fields {
        field.shared.retain(|id| !shelved.contains(id));
    }
    let kept = analysis.fields.iter().map(|f| f.id).collect::<HashSet<_>>();
    analysis.shown.retain(|id, shown| {
        let closed = !clouds.iter().any(|cloud| cloud.id == *id);
        let stored = is_stored(shown.field) && !closed;
        (kept.contains(&shown.field) || stored) && !shelved.contains(id)
    });
    let transform_steps = scene
        .transform_steps
        .iter()
        .filter(|step| clouds.iter().any(|cloud| cloud.id == step.cloud))
        .cloned()
        .collect();
    let reference = scene
        .reference
        .filter(|id| clouds.iter().any(|cloud| cloud.id == *id));
    let endpoint = |endpoint: &MeasurementEndpoint| EndpointDto {
        cloud: endpoint.persistent_cloud_id,
        source_identity: endpoint.source_identity.clone(),
        node_name: endpoint.node_name.clone(),
        record_index: endpoint.record_index,
        local_position: endpoint.local_position.to_array(),
        snap: endpoint.snap,
    };
    SceneFileV1 {
        version: SCENE_VERSION,
        clouds,
        camera: CameraDto::from(camera),
        limits: LimitsDto {
            point_budget: scene.limits.point_budget,
            cpu_bytes: scene.limits.cpu_bytes,
            gpu_bytes: scene.limits.gpu_bytes,
        },
        edl: EdlDto {
            enabled: edl.enabled,
            strength: edl.strength,
            radius: edl.radius,
        },
        look: Some(look.clone()),
        render_still: Some(render_still.clone()),
        measurements: scene
            .measurements
            .iter()
            .filter(|measurement| !scene.on_shelved(measurement))
            .map(|measurement| MeasurementDto {
                first: endpoint(&measurement.points[0]),
                second: endpoint(&measurement.points[1]),
                kind: measurement.kind,
                more: measurement.points[2..].iter().map(endpoint).collect(),
            })
            .collect(),
        classes: scene
            .classes
            .entries()
            .filter(|entry| !entry.highlight && !shelved_classes.contains(&entry.index))
            .cloned()
            .collect(),
        layers: saved_layers
            .iter()
            .map(|edit| LayerRefDto {
                id: edit.layer.spec.id,
                cloud_id: edit.cloud,
                file: format!("{}.layer", edit.layer.spec.id),
                enabled: edit.state == LayerState::Active,
            })
            .collect(),
        registrations,
        reference,
        transform_steps,
        scene_clip: scene.scene_clip.as_ref().map(ClipDto::from),
        sections: scene.sections.clone(),
        georeference: scene.georeference.clone(),
        ground: scene.ground.clone(),
        crs: scene.crs,
        saved_boxes: scene
            .saved_boxes
            .iter()
            .map(|saved| SavedBoxDto {
                name: saved.name.clone(),
                cloud: saved.cloud,
                clip: ClipDto::from(&saved.clip),
            })
            .collect(),
        tree: scene.tree.roots.iter().map(TreeNodeDto::from).collect(),
        views: scene.views.views.clone(),
        path: Some(scene.views.path.clone()),
        // The app fills this in, like `render_still`.
        render_path: None,
        analysis,
        // Files of fields trimmed above (closed cloud) stay too.
        kept_fields: scene
            .history
            .removed_fields()
            .into_iter()
            .chain(
                scene
                    .analysis
                    .fields
                    .iter()
                    .filter_map(|f| f.path.rsplit('/').next().map(str::to_owned)),
            )
            .collect(),
        layer_data: saved_layers.into_iter().map(|edit| edit.layer).collect(),
        layer_errors: Vec::new(),
    }
}

pub fn edl_settings(edl: &EdlDto) -> EdlSettings {
    EdlSettings {
        enabled: edl.enabled,
        strength: edl.strength,
        radius: edl.radius,
    }
}

/// A scene with the saved camera, limits and measurements and no clouds
/// open yet; its clouds reopen through [`restore_cloud`].
pub fn scene_from_file(file: &SceneFileV1) -> Scene {
    let camera = &file.camera;
    let endpoint = |endpoint: &EndpointDto| MeasurementEndpoint {
        persistent_cloud_id: endpoint.cloud,
        source_identity: endpoint.source_identity.clone(),
        node_name: endpoint.node_name.clone(),
        record_index: endpoint.record_index,
        local_position: DVec3::from_array(endpoint.local_position),
        snap: endpoint.snap,
    };
    Scene {
        clouds: Vec::new(),
        camera: Camera::from(camera),
        limits: RenderLimits {
            point_budget: file.limits.point_budget,
            cpu_bytes: file.limits.cpu_bytes,
            gpu_bytes: file.limits.gpu_bytes,
        },
        selected_clouds: Vec::new(),
        history: Default::default(),
        preview: None,
        revision: 0,
        saved_revision: 0,
        measurements: file
            .measurements
            .iter()
            .zip(1..)
            .map(|(measurement, id)| Measurement {
                id,
                kind: measurement.kind,
                points: [&measurement.first, &measurement.second]
                    .into_iter()
                    .chain(&measurement.more)
                    .map(endpoint)
                    .collect(),
            })
            .collect(),
        // A kept field may name an unsaved cloud; its id is never reissued.
        last_cloud_id: file
            .clouds
            .iter()
            .map(|cloud| cloud.id)
            .chain(
                file.analysis
                    .fields
                    .iter()
                    .flat_map(|field| field.shared.iter().copied().chain([field.cloud.id])),
            )
            .max()
            .unwrap_or(0),
        classes: ClassTable::from_entries(file.classes.iter().cloned()),
        edits: EditStack::from_layers(
            file.layers
                .iter()
                .zip(&file.layer_data)
                .map(|(entry, layer)| EditLayer {
                    cloud: entry.cloud_id,
                    layer: layer.clone(),
                    state: if entry.enabled {
                        LayerState::Active
                    } else {
                        LayerState::SourceChanged
                    },
                })
                .collect(),
        ),
        pending_reloads: Vec::new(),
        selection: None,
        registrations: file.registrations.clone(),
        reference: file.reference,
        transform_steps: file.transform_steps.clone(),
        sections: {
            let mut sections = file.sections.clone();
            // At most one stays applied, whatever a hand-edited file says.
            for section in sections.iter_mut().filter(|s| s.applied).skip(1) {
                section.applied = false;
            }
            sections
        },
        section_dim: false,
        shelved: Default::default(),
        georeference: file.georeference.clone(),
        ground: file.ground.clone(),
        crs: file.crs,
        analysis: file.analysis.clone(),
        views: ViewsState {
            views: file.views.clone(),
            path: file.path.clone().unwrap_or_default(),
        },
        scene_clip: file.scene_clip.as_ref().map(ClipBox::from),
        saved_boxes: file
            .saved_boxes
            .iter()
            .map(|saved| SavedBox {
                name: saved.name.clone(),
                cloud: saved.cloud,
                clip: ClipBox::from(&saved.clip),
            })
            .collect(),
        tree: {
            let mut tree = CloudTree::from_roots(file.tree.iter().map(TreeNode::from).collect());
            // Older files hold no tree: their clouds open flat.
            for cloud in &file.clouds {
                tree.insert(cloud.id);
            }
            tree
        },
    }
}

/// Adds a reopened saved cloud under its saved ID and settings. Returns
/// whether its source still matches the saved identity; measurements on a
/// changed source stay unavailable instead of rebinding. The scene turns
/// dirty only when the cloud's location or content differs from the record.
pub fn restore_cloud(scene: &mut Scene, mut cloud: CloudState, saved: &CloudDto) -> bool {
    let matches = saved.source_identity.same_content(&cloud.source_identity);
    let location = portable(&cloud.output_path);
    // Windows paths compare case-insensitively.
    let moved = if cfg!(windows) {
        !location.eq_ignore_ascii_case(&saved.output_path)
    } else {
        location != saved.output_path
    };
    let changed = moved || !matches;
    cloud.persistent_cloud_id = saved.id;
    cloud.name = saved.name.clone();
    cloud.original_input = PathBuf::from(&saved.original_input);
    cloud.part = saved.part.as_ref().map(|part| Part {
        source_name: part.source_name.clone(),
        mask: part.mask.clone(),
    });
    let color = ColorMode::from(saved.color);
    let available = color_availability(&cloud.metadata.attributes);
    let stored = stored_fields(&cloud);
    let view = &mut cloud.view;
    if color_supported(color, available.rgb, available.intensity) {
        view.color = color;
    }
    if let Some(shown) = scene.analysis.shown.get(&saved.id).copied() {
        if is_stored(shown.field) {
            // The attribute is gone from the cache: no field, like a missing record.
            if stored.iter().any(|f| f.0 == shown.field) {
                view.color = shown.color();
            } else {
                scene.analysis.shown.remove(&saved.id);
            }
        } else if scene.analysis.fields.iter().any(|f| f.id == shown.field) {
            view.color = shown.color();
        }
    }
    view.visible = saved.visible;
    view.point_size = saved.point_size;
    view.transform = Transform::from(&saved.transform);
    view.clip = saved.clip.as_ref().map(ClipBox::from);
    scene.last_cloud_id = scene.last_cloud_id.max(saved.id);
    scene.register_classes(&cloud.metadata);
    if scene.selected_clouds.is_empty() {
        scene.selected_clouds.push(cloud.key);
    }
    scene.tree.insert(saved.id);
    scene.clouds.push(cloud);
    if changed {
        scene.mark_dirty();
    }
    matches
}

#[cfg(test)]
pub(crate) mod tests {
    use std::f64::consts::PI;

    use crate::scene::tests::two_cloud_scene;
    use crate::scene::SourceIdentity;
    use crate::test_support::registration_record;

    use super::*;

    pub(crate) fn empty_scene_file() -> SceneFileV1 {
        let limits = nebula_render::RenderLimits::default();
        let edl = nebula_render::EdlSettings::default();
        SceneFileV1 {
            version: 2,
            clouds: Vec::new(),
            camera: CameraDto {
                target: [0.0; 3],
                yaw: 0.0,
                pitch: 0.0,
                distance: 1.0,
                vertical_fov: PI / 3.0,
                ortho_height: 1.0,
                projection: ProjectionDto::Perspective,
                dolly_below: 2.0,
            },
            limits: LimitsDto {
                point_budget: limits.point_budget,
                cpu_bytes: limits.cpu_bytes,
                gpu_bytes: limits.gpu_bytes,
            },
            edl: EdlDto {
                enabled: edl.enabled,
                strength: edl.strength,
                radius: edl.radius,
            },
            look: None,
            render_still: None,
            measurements: Vec::new(),
            classes: {
                let mut table = ClassTable::default();
                table.register_histogram(&[1, 1, 1]);
                table.entries().cloned().collect()
            },
            layers: Vec::new(),
            registrations: Vec::new(),
            reference: None,
            transform_steps: Vec::new(),
            sections: Vec::new(),
            georeference: None,
            ground: None,
            crs: None,
            scene_clip: None,
            saved_boxes: Vec::new(),
            tree: Vec::new(),
            views: Vec::new(),
            path: None,
            render_path: None,
            analysis: Default::default(),
            kept_fields: Vec::new(),
            layer_data: Vec::new(),
            layer_errors: Vec::new(),
        }
    }

    fn cloud(id: u64) -> CloudDto {
        CloudDto {
            id,
            name: format!("cloud {id}"),
            original_input: "C:/data/scan.las".to_owned(),
            output_path: "C:/data/scan.octree".to_owned(),
            source_identity: SourceIdentity { files: Vec::new() },
            visible: true,
            point_size: 2.0,
            color: ColorDto::Uniform([0.5, 0.25, 1.0]),
            transform: TransformDto {
                translation: [1.0, 2.0, 3.0],
                pivot: [0.5; 3],
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                scale: 1.0,
            },
            clip: Some(ClipDto {
                yaw: 0.0,
                active: true,
                shown: true,
                min: [0.0; 3],
                max: [1.0; 3],
                keep_inside: false,
            }),
            part: None,
        }
    }

    fn endpoint(cloud: u64) -> EndpointDto {
        EndpointDto {
            cloud,
            source_identity: SourceIdentity { files: Vec::new() },
            node_name: "r07".to_owned(),
            record_index: 3,
            local_position: [0.1, 0.2, 0.3],
            snap: None,
        }
    }

    #[test]
    fn endpoint_snap_round_trips() {
        use nebula_core::snap::SnapKind;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.cirrus-scene");
        let mut file = sample();
        file.measurements[0].first.snap = Some(SnapKind::Corner);
        save_atomic(&path, &file).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded, file);
        let scene = scene_from_file(&loaded);
        assert_eq!(scene.measurements[0].points[0].snap, Some(SnapKind::Corner));
        let plain = serde_json::to_value(endpoint(1)).unwrap();
        assert!(plain.get("snap").is_none());
        let read: EndpointDto = serde_json::from_value(plain).unwrap();
        assert_eq!(read.snap, None);
    }

    fn sample() -> SceneFileV1 {
        let mut file = empty_scene_file();
        file.clouds = vec![cloud(1), cloud(2)];
        file.measurements = vec![MeasurementDto {
            first: endpoint(1),
            second: endpoint(2),
            kind: MeasureKind::Distance,
            more: Vec::new(),
        }];
        file
    }

    #[test]
    fn old_measurements_load_as_distances() {
        let mut json = serde_json::to_value(sample().measurements[0].clone()).unwrap();
        let object = json.as_object_mut().unwrap();
        object.remove("kind");
        object.remove("more");
        let dto: MeasurementDto = serde_json::from_value(json).unwrap();
        assert_eq!(dto.kind, MeasureKind::Distance);
        assert!(dto.more.is_empty());
    }

    #[test]
    fn polyline_measurement_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.cirrus-scene");
        let mut file = sample();
        file.measurements[0].kind = MeasureKind::Polyline;
        file.measurements[0].more = vec![endpoint(1), endpoint(2)];
        save_atomic(&path, &file).unwrap();
        assert_eq!(load(&path).unwrap(), file);
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(
            json.contains(r#""first""#) && json.contains(r#""second""#),
            "{json}"
        );
    }

    #[test]
    fn rejected_save_preserves_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.cirrus-scene");
        std::fs::write(&path, b"original").unwrap();
        let mut bad = empty_scene_file();
        bad.version = 99;
        assert!(save_atomic(&path, &bad).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
    }

    #[test]
    fn save_replaces_an_existing_file_and_loads_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.cirrus-scene");
        std::fs::write(&path, b"original").unwrap();
        let file = sample();
        save_atomic(&path, &file).unwrap();
        assert_eq!(load(&path).unwrap(), file);
        // Only the destination remains; the staging file was renamed onto it.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(json.contains(r#""mode": "Uniform""#), "{json}");
    }

    #[cfg(windows)]
    #[test]
    fn sharing_denied_replacement_keeps_the_original() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.cirrus-scene");
        std::fs::write(&path, b"original").unwrap();
        // No sharing: Windows refuses to replace a file another handle holds.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(save_atomic(&path, &sample()).is_err());
        drop(held);
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn validation_rejects_bad_records_with_field_context() {
        type Corrupt = fn(&mut SceneFileV1);
        let cases: [(&str, Corrupt); 25] = [
            ("version", |file| file.version = 6),
            ("duplicate cloud ID", |file| file.clouds[1].id = 1),
            ("camera.target", |file| file.camera.target[1] = f64::NAN),
            ("camera.distance", |file| file.camera.distance = 0.0),
            ("camera.vertical_fov", |file| file.camera.vertical_fov = PI),
            ("camera.pitch", |file| file.camera.pitch = 1.6),
            ("limits", |file| file.limits.gpu_bytes = 0),
            ("clouds[0].point_size", |file| {
                file.clouds[0].point_size = 21.0
            }),
            ("clouds[1].color", |file| {
                file.clouds[1].color = ColorDto::Uniform([f32::INFINITY, 0.0, 0.0])
            }),
            ("clouds[0].transform.rotation_xyzw", |file| {
                file.clouds[0].transform.rotation_xyzw = [0.0, 0.0, 0.0, 2.0]
            }),
            ("clouds[0].transform.scale", |file| {
                file.clouds[0].transform.scale = 0.0
            }),
            ("clouds[0].clip", |file| {
                file.clouds[0].clip.as_mut().unwrap().min[2] = 5.0
            }),
            ("measurements[0].second.node_name", |file| {
                file.measurements[0].second.node_name = "r8".to_owned()
            }),
            ("measurements[0].first.cloud", |file| {
                file.measurements[0].first.cloud = 9
            }),
            ("measurements[0].more[0].node_name", |file| {
                let mut bad = endpoint(1);
                bad.node_name = "r8".to_owned();
                file.measurements[0].kind = MeasureKind::Polyline;
                file.measurements[0].more = vec![bad];
            }),
            ("measurements[0].more", |file| {
                file.measurements[0].kind = MeasureKind::Area
            }),
            ("classes[1].index", |file| {
                file.classes[1].index = file.classes[0].index
            }),
            ("layers[1].id", |file| {
                let layer = LayerRefDto {
                    id: 4,
                    cloud_id: 1,
                    file: "4.layer".to_owned(),
                    enabled: true,
                };
                file.layers = vec![layer.clone(), layer];
            }),
            ("registrations[1].id", |file| {
                let mut record = registration_record(false);
                record.moving.id = 1;
                file.registrations = vec![record.clone(), record];
            }),
            ("registrations[0].moving.id", |file| {
                let mut record = registration_record(false);
                record.moving.id = 9;
                file.registrations = vec![record];
            }),
            ("layers[0].file", |file| {
                file.layers = vec![LayerRefDto {
                    id: 4,
                    cloud_id: 1,
                    file: "../4.layer".to_owned(),
                    enabled: true,
                }];
            }),
            ("clouds[0].part.file", |file| {
                file.clouds[0].part = Some(PartDto {
                    file: Some("../1.part".to_owned()),
                    source_name: "cloud 2".to_owned(),
                    mask: None,
                });
            }),
            ("tree: cloud 9 is not in clouds", |file| {
                file.tree = vec![TreeNodeDto::Cloud(9)]
            }),
            ("tree: cloud 1 appears twice", |file| {
                file.tree = vec![TreeNodeDto::Cloud(1), TreeNodeDto::Cloud(1)]
            }),
            ("tree: folder name must not be empty", |file| {
                file.tree = vec![TreeNodeDto::Folder {
                    id: None,
                    name: " ".to_owned(),
                    open: true,
                    visible: true,
                    children: Vec::new(),
                }]
            }),
        ];
        assert_eq!(validate(&sample()), Ok(()));
        for (field, corrupt) in cases {
            let mut file = sample();
            corrupt(&mut file);
            let error = validate(&file).unwrap_err();
            assert!(error.contains(field), "{field}: {error}");
        }
        let mut file = sample();
        file.clouds[0].output_path.clear();
        assert!(validate(&file)
            .unwrap_err()
            .contains("clouds[0].output_path"));
        let mut file = sample();
        file.clouds[0].transform.translation[0] = f64::INFINITY;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.cirrus-scene");
        assert!(save_atomic(&path, &file).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn version_3_file_opens_with_scale_1() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.cirrus-scene");
        let mut old = serde_json::to_value(sample()).unwrap();
        old["version"] = 3.into();
        old.as_object_mut().unwrap().remove("registrations");
        for cloud in old["clouds"].as_array_mut().unwrap() {
            cloud["transform"].as_object_mut().unwrap().remove("scale");
        }
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let file = load(&path).unwrap();
        assert_eq!(file.version, 3);
        assert!(file.clouds.iter().all(|cloud| cloud.transform.scale == 1.0));
        assert!(file.registrations.is_empty());
    }

    #[test]
    fn version_4_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.cirrus-scene");
        let mut old = serde_json::to_value(sample()).unwrap();
        old["version"] = 4.into();
        for cloud in old["clouds"].as_array_mut().unwrap() {
            assert!(cloud.as_object_mut().unwrap().remove("part").is_some());
        }
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let file = open_from(&path).unwrap();
        assert_eq!(file.version, 4);
        assert_eq!(file.clouds.len(), sample().clouds.len());
        assert!(file.clouds.iter().all(|cloud| cloud.part.is_none()));
        assert!(file.layer_errors.is_empty());
    }

    #[test]
    fn reference_round_trips_and_is_validated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.cirrus-scene");
        let mut json = serde_json::to_value(sample()).unwrap();
        json["version"] = 3.into();
        json.as_object_mut().unwrap().remove("reference");
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(load(&path).unwrap().reference, None);

        let mut file = sample();
        file.reference = Some(2);
        save_atomic(&path, &file).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.reference, Some(2));
        assert_eq!(scene_from_file(&loaded).reference, Some(2));

        json["reference"] = 9.into();
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        let error = load(&path).unwrap_err();
        assert!(error.contains("reference: no cloud with ID 9"), "{error}");

        let key = |id| nebula_render::CloudKey { id, generation: 0 };
        let edl = EdlSettings::default();
        let mut scene = two_cloud_scene();
        assert_eq!(
            snapshot(&scene, &[], edl, &Default::default(), &Default::default()).reference,
            None
        );
        scene.set_reference(2);
        assert_eq!(
            snapshot(&scene, &[], edl, &Default::default(), &Default::default()).reference,
            Some(2)
        );
        scene.remove_cloud(key(2));
        assert_eq!(
            snapshot(&scene, &[], edl, &Default::default(), &Default::default()).reference,
            None
        );
        assert_eq!(
            snapshot(
                &scene,
                &[cloud(2)],
                edl,
                &Default::default(),
                &Default::default()
            )
            .reference,
            Some(2)
        );
    }

    #[test]
    fn tree_round_trips_names_open_and_eyes() {
        let mut scene = two_cloud_scene();
        let id = scene.tree.new_folder("Nave", &[2]);
        let folder = scene.tree.folder_mut(id).unwrap();
        folder.open = false;
        folder.visible = false;
        let json = serde_json::to_string(&snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        ))
        .unwrap();
        let read: SceneFileV1 = serde_json::from_str(&json).unwrap();
        assert_eq!(scene_from_file(&read).tree.roots, scene.tree.roots);
    }

    #[test]
    fn older_scene_without_tree_opens_flat() {
        let mut json = serde_json::to_value(sample()).unwrap();
        json.as_object_mut().unwrap().remove("tree");
        let read: SceneFileV1 = serde_json::from_value(json).unwrap();
        assert_eq!(
            scene_from_file(&read).tree.roots,
            [TreeNode::Cloud(1), TreeNode::Cloud(2)]
        );
    }

    #[test]
    fn old_scene_opens_and_gains_folder_ids() {
        let mut json = serde_json::to_value(sample()).unwrap();
        let object = json.as_object_mut().unwrap();
        for key in ["views", "path", "render_path"] {
            object.remove(key);
        }
        let folder = |name: &str| {
            serde_json::json!({"folder": {"name": name, "open": true, "visible": true,
                "children": []}})
        };
        object.insert("tree".into(), serde_json::json!([folder("A"), folder("B")]));
        let read: SceneFileV1 = serde_json::from_value(json).unwrap();
        let scene = scene_from_file(&read);
        let ids = |scene: &Scene| {
            scene
                .tree
                .roots
                .iter()
                .filter_map(|node| match node {
                    TreeNode::Folder(f) => Some(f.id),
                    TreeNode::Cloud(_) => None,
                })
                .collect::<Vec<_>>()
        };
        let first = ids(&scene);
        assert_eq!(first.len(), 2);
        assert_ne!(first[0], first[1]);
        let again = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        assert_eq!(ids(&scene_from_file(&again)), first);
        assert!(read.views.is_empty() && read.render_path.is_none());
    }

    #[test]
    fn scene_round_trips_views_and_path() {
        use crate::views::{capture_view, ViewClassDto};
        let mut scene = two_cloud_scene();
        scene.scene_clip = Some(ClipBox::new(Aabb::new([0.0; 3], [2.0; 3]), true));
        scene.clouds[0].view.color = ColorMode::Uniform([0.2, 0.4, 0.6]);
        let mut first = capture_view(&scene, &Default::default(), "One");
        first.classes.push(ViewClassDto {
            index: 2,
            color: [1, 2, 3],
            visible: false,
        });
        scene.scene_clip = None;
        let second = capture_view(&scene, &Default::default(), "Two");
        scene.views.views = vec![first, second];
        scene.views.path.fps = 60;
        let mut file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        file.render_path = Some(RenderSettingsDto {
            samples: 24,
            ..Default::default()
        });
        let json = serde_json::to_string(&file).unwrap();
        let read: SceneFileV1 = serde_json::from_str(&json).unwrap();
        assert_eq!(read, file);
        let back = scene_from_file(&read);
        assert_eq!(back.views, scene.views);
        assert_eq!(read.render_path.unwrap().samples, 24);
    }

    #[test]
    fn scene_box_and_saved_boxes_round_trip() {
        let mut scene = two_cloud_scene();
        let mut clip = ClipBox::new(Aabb::new([0.0; 3], [2.0, 1.0, 3.0]), false);
        clip.yaw = 0.25;
        clip.shown = false;
        scene.scene_clip = Some(clip);
        scene.saved_boxes.push(SavedBox {
            name: "Nave".to_owned(),
            cloud: Some(1),
            clip,
        });
        let file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        let json = serde_json::to_string(&file).unwrap();
        let read: SceneFileV1 = serde_json::from_str(&json).unwrap();
        let back = scene_from_file(&read);
        assert_eq!(back.scene_clip, Some(clip));
        assert_eq!(back.saved_boxes, scene.saved_boxes);
        // Older files have neither; their clip boxes are active and shown.
        let old: ClipDto =
            serde_json::from_str(r#"{"min":[0,0,0],"max":[1,1,1],"keep_inside":true}"#).unwrap();
        let old = ClipBox::from(&old);
        assert!(old.active && old.shown && old.yaw == 0.0);
    }

    #[test]
    fn georeference_and_crs_round_trip() {
        let mut scene = two_cloud_scene();
        for cloud in &mut scene.clouds {
            cloud.original_input = PathBuf::from("C:/data/scan.las");
            cloud.output_path = PathBuf::from("C:/data/scan.octree");
        }
        crate::georef::tests::solvable(&scene)
            .apply(&mut scene)
            .unwrap();
        scene.set_crs(Some(25829));
        let file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        let json = serde_json::to_value(&file).unwrap();
        let read: SceneFileV1 = serde_json::from_value(json.clone()).unwrap();
        let back = scene_from_file(&read);
        assert_eq!(back.georeference, scene.georeference);
        assert_eq!(back.crs, Some(25829));
        let mut old = json;
        for key in ["georeference", "crs"] {
            old.as_object_mut().unwrap().remove(key);
        }
        let old = scene_from_file(&serde_json::from_value(old).unwrap());
        assert_eq!((old.georeference, old.crs), (None, None));
    }

    #[test]
    fn look_and_render_still_round_trip() {
        let look = (crate::looks::BUILT_INS[2].look)([0.0; 3]);
        assert_eq!(crate::looks::BUILT_INS[2].name, "Illustration");
        let still = RenderSettingsDto {
            size: [3840, 2160],
            samples: 256,
            ..Default::default()
        };
        let file = snapshot(
            &two_cloud_scene(),
            &[],
            EdlSettings::default(),
            &look,
            &still,
        );
        let json = serde_json::to_string(&file).unwrap();
        let back: SceneFileV1 = serde_json::from_str(&json).unwrap();
        assert_eq!(back.look, Some(look));
        assert_eq!(back.render_still, Some(still));
    }

    #[test]
    fn older_scene_opens_with_default_look() {
        let mut json = serde_json::to_value(empty_scene_file()).unwrap();
        json["version"] = 4.into();
        json.as_object_mut().unwrap().remove("look");
        json.as_object_mut().unwrap().remove("render_still");
        let file: SceneFileV1 = serde_json::from_value(json).unwrap();
        assert_eq!((file.look, file.render_still), (None, None));
    }

    #[test]
    fn invalid_look_is_refused() {
        let mut file = empty_scene_file();
        file.look = Some(LookDto {
            point_size: 99.0,
            ..Default::default()
        });
        assert!(validate(&file).is_err());
        file.look = None;
        file.render_still = Some(RenderSettingsDto {
            samples: 0,
            ..Default::default()
        });
        assert!(validate(&file).is_err());
    }

    #[test]
    fn sections_round_trip_and_older_scenes_open_empty() {
        use crate::section::Section;
        let mut scene = two_cloud_scene();
        for cloud in &mut scene.clouds {
            cloud.original_input = PathBuf::from("C:/data/scan.las");
            cloud.output_path = PathBuf::from("C:/data/scan.octree");
        }
        let mut section = Section::vertical(DVec3::ZERO, DVec3::X, 0.05).unwrap();
        section.points = Some(7);
        scene.add_sections(vec![section], true);
        let file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        let json = serde_json::to_value(&file).unwrap();
        let read: SceneFileV1 = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(validate(&read), Ok(()));
        assert_eq!(scene_from_file(&read).sections, scene.sections);
        let mut old = json;
        old.as_object_mut().unwrap().remove("sections");
        let old: SceneFileV1 = serde_json::from_value(old).unwrap();
        assert!(old.sections.is_empty());
    }

    #[test]
    fn a_broken_section_fails_the_load() {
        use crate::section::Section;
        let mut scene = two_cloud_scene();
        for cloud in &mut scene.clouds {
            cloud.original_input = PathBuf::from("C:/data/scan.las");
            cloud.output_path = PathBuf::from("C:/data/scan.octree");
        }
        scene.add_sections(vec![Section::horizontal(DVec3::ZERO, 0.05)], false);
        let mut file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        file.sections[0].thickness = 0.0;
        let error = validate(&file).unwrap_err();
        assert!(error.contains("Section 1"), "{error}");
        file.sections[0].thickness = 0.05;
        file.sections[0].origin[0] = f64::NAN;
        assert!(validate(&file).unwrap_err().contains("Section 1"));
    }

    #[test]
    fn transform_steps_round_trip_and_older_scenes_open_empty() {
        use crate::transform_steps::StepSource;

        let key = |id| nebula_render::CloudKey { id, generation: 0 };
        let edl = EdlSettings::default();
        let mut scene = two_cloud_scene();
        for cloud in &mut scene.clouds {
            cloud.original_input = PathBuf::from("C:/data/scan.las");
            cloud.output_path = PathBuf::from("C:/data/scan.octree");
        }
        for id in [1, 2] {
            let mut moved = scene.clouds[id as usize - 1].view.transform;
            moved.translation.x = 1.0;
            scene.set_transform(key(id), moved).unwrap();
        }
        let file = snapshot(&scene, &[], edl, &Default::default(), &Default::default());
        assert_eq!(file.transform_steps.len(), 4);
        let json = serde_json::to_value(&file).unwrap();
        let back: SceneFileV1 = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(back, file);
        assert_eq!(validate(&back), Ok(()));

        let mut old = json;
        old.as_object_mut().unwrap().remove("transform_steps");
        let old: SceneFileV1 = serde_json::from_value(old).unwrap();
        assert!(old.transform_steps.is_empty());

        scene.remove_cloud(key(2));
        let file = snapshot(&scene, &[], edl, &Default::default(), &Default::default());
        assert!(file.transform_steps.iter().all(|step| step.cloud == 1));
        assert_eq!(file.transform_steps.len(), 2);

        let mut bad = file.clone();
        bad.transform_steps[0].cloud = 9;
        assert_eq!(
            validate(&bad),
            Err("transform_steps[0].cloud: no cloud with ID 9".to_owned())
        );
        let mut bad = file;
        bad.transform_steps[0].transform.scale = 0.0;
        assert_eq!(bad.transform_steps[0].source, StepSource::Initial);
        let error = validate(&bad).unwrap_err();
        assert!(
            error.contains("transform_steps[0].transform.scale"),
            "{error}"
        );
    }

    #[test]
    fn registrations_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let path = root.join("scene.cirrus-scene");
        let mut file = sample();
        for cloud in &mut file.clouds {
            cloud.original_input = portable(&root.join("scan.las"));
            cloud.output_path = portable(&root.join("scan.octree"));
        }
        file.registrations = vec![registration_record(true)];
        save_to(&path, file.clone()).unwrap();
        assert_eq!(open_from(&path).unwrap(), file);
    }

    #[test]
    fn an_unsaved_cloud_named_by_a_field_keeps_its_id() {
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let mut record = field_record(Path::new("d"), 0, &scene.clouds[0], 5);
        record.shared = vec![9];
        scene.add_run(analysis_run(0, 0), vec![record]);
        let file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        assert_eq!(scene_from_file(&file).last_cloud_id, 9);
    }

    #[test]
    fn analysis_round_trips() {
        use crate::analysis::{FieldRecord, Shown};
        use crate::test_support::{analysis_run, field_record};
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let path = root.join("scene.cirrus-scene");
        let mut scene = two_cloud_scene();
        let record = field_record(Path::new(&portable(&root)), 3, &scene.clouds[0], 5);
        scene.analysis.runs = vec![analysis_run(7, 1)];
        scene.analysis.fields = vec![FieldRecord { run: 7, ..record }];
        scene.analysis.shown.insert(
            1,
            Shown {
                ramp: nebula_render::ScalarRamp::Viridis,
                hide_outside: true,
                ..Shown::new(3, -0.05, 0.05)
            },
        );
        let mut file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        for cloud in &mut file.clouds {
            cloud.original_input = portable(&root.join("scan.las"));
            cloud.output_path = portable(&root.join("scan.octree"));
        }
        assert_eq!(file.analysis, scene.analysis);
        save_to(&path, file).unwrap();
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(json.contains("\"path\": \"3.field\""), "{json}");
        assert!(json.contains("\"ramp\": \"Viridis\""), "{json}");
        let loaded = open_from(&path).unwrap();
        assert_eq!(loaded.analysis, scene.analysis);

        // Older files have neither ramp nor hiding.
        let mut old = serde_json::to_value(&loaded).unwrap();
        let shown = &mut old["analysis"]["shown"]["1"];
        let shown = shown.as_object_mut().unwrap();
        shown.remove("ramp");
        shown.remove("hide_outside");
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let shown = load(&path).unwrap().analysis.shown[&1];
        assert_eq!(shown, Shown::new(3, -0.05, 0.05));

        let mut old = serde_json::to_value(&loaded).unwrap();
        old.as_object_mut().unwrap().remove("analysis");
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(load(&path).unwrap().analysis, Analysis::default());

        let mut bad = loaded;
        bad.analysis.fields[0].run = 7;
        bad.analysis.runs.clear();
        let error = validate(&bad).unwrap_err();
        assert!(
            error.contains("analysis.fields[0].run: no run with ID 7"),
            "{error}"
        );
    }

    #[test]
    fn removed_field_file_lives_while_undo_holds_it() {
        use crate::test_support::{analysis_run, field_record};
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let path = root.join("scene.cirrus-scene");
        let folder = root.join("scene.cirrus-edits");
        std::fs::create_dir_all(&folder).unwrap();
        let mut scene = two_cloud_scene();
        let record = field_record(Path::new(&portable(&folder)), 0, &scene.clouds[0], 5);
        let run = scene.add_run(analysis_run(0, 1), vec![record]);
        let file = folder.join("0.field");
        std::fs::write(&file, b"x").unwrap();
        std::fs::write(folder.join("9.field"), b"x").unwrap();
        let save = |scene: &Scene| {
            let mut file = snapshot(
                scene,
                &[],
                EdlSettings::default(),
                &Default::default(),
                &Default::default(),
            );
            for cloud in &mut file.clouds {
                cloud.original_input = portable(&root.join("scan.las"));
                cloud.output_path = portable(&root.join("scan.octree"));
            }
            save_to(&path, file).unwrap();
        };
        save(&scene);
        assert!(file.exists());
        assert!(!folder.join("9.field").exists(), "stray file");
        assert!(scene.remove_run(run));
        save(&scene);
        assert!(file.exists(), "undo still holds it");
        assert!(scene.undo());
        save(&scene);
        assert!(file.exists());
        assert_eq!(scene.analysis.fields.len(), 1);
        assert!(scene.redo());
        for _ in 0..128 {
            scene.history.push(crate::undo::EditCommand::Views {
                before: scene.views.clone(),
                after: ViewsState::default(),
            });
        }
        save(&scene);
        assert!(!file.exists(), "the command left the history");
    }

    #[test]
    fn moved_field_paths_reach_the_undo_history() {
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let record = field_record(Path::new("tmp"), 0, &scene.clouds[0], 5);
        let run = scene.add_run(analysis_run(0, 1), vec![record]);
        let id = scene.analysis.fields[0].id;
        assert!(scene.remove_run(run));
        assert!(scene.undo());
        // A save moved the file; the scene's record follows, history too.
        scene
            .history
            .rename_fields(&[(id, "edits/1.field".to_owned())]);
        assert!(scene.redo());
        assert_eq!(scene.history.removed_fields(), vec![format!("{id}.field")]);
    }

    #[test]
    fn closed_cloud_field_file_survives_save() {
        use crate::test_support::{analysis_run, field_record};
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let path = root.join("scene.cirrus-scene");
        let folder = root.join("scene.cirrus-edits");
        std::fs::create_dir_all(&folder).unwrap();
        let mut scene = two_cloud_scene();
        let record = field_record(Path::new(&portable(&folder)), 0, &scene.clouds[0], 5);
        scene.add_run(analysis_run(0, 1), vec![record]);
        std::fs::write(folder.join("0.field"), b"x").unwrap();
        std::fs::write(folder.join("0.cores.csv"), b"x").unwrap();
        std::fs::write(folder.join("9.cores.csv"), b"x").unwrap();
        scene.clouds.remove(0);
        scene.tree =
            crate::cloud_tree::CloudTree::from_roots(vec![crate::cloud_tree::TreeNode::Cloud(2)]);
        let mut file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        assert!(file.analysis.fields.is_empty());
        for cloud in &mut file.clouds {
            cloud.original_input = portable(&root.join("scan.las"));
            cloud.output_path = portable(&root.join("scan.octree"));
        }
        save_to(&path, file).unwrap();
        assert!(folder.join("0.field").exists());
        assert!(folder.join("0.cores.csv").exists());
        assert!(
            !folder.join("9.cores.csv").exists(),
            "a stray core CSV is pruned"
        );
    }

    #[test]
    fn shared_field_is_one_file_after_save() {
        use crate::test_support::{analysis_run, field_record};
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let path = root.join("scene.cirrus-scene");
        let mut scene = two_cloud_scene();
        let mut record = field_record(Path::new(&portable(&root)), 0, &scene.clouds[0], 5);
        record.shared = vec![2];
        std::fs::write(&record.path, b"x").unwrap();
        scene.add_run(analysis_run(0, 1), vec![record]);
        // The cloud it was computed on is removed; the other still shows it.
        scene.clouds.remove(0);
        scene.tree =
            crate::cloud_tree::CloudTree::from_roots(vec![crate::cloud_tree::TreeNode::Cloud(2)]);
        let mut file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        assert_eq!(file.analysis.fields.len(), 1);
        for cloud in &mut file.clouds {
            cloud.original_input = portable(&root.join("scan.las"));
            cloud.output_path = portable(&root.join("scan.octree"));
        }
        assert_eq!(save_to(&path, file).unwrap().len(), 1);
        let files = std::fs::read_dir(root.join("scene.cirrus-edits"))
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|x| x == "field")
            })
            .count();
        assert_eq!(files, 1);
    }

    #[test]
    fn save_copies_fields_into_the_edits_folder() {
        use crate::test_support::{analysis_run, field_record};
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let mut scene = two_cloud_scene();
        let mut record = field_record(&root, 0, &scene.clouds[0], 5);
        let source = std::fs::canonicalize(outside.path())
            .unwrap()
            .join("c2c-1.field");
        std::fs::write(&source, b"x").unwrap();
        std::fs::write(source.with_extension("cores.csv"), b"x").unwrap();
        record.path = portable(&source);
        scene.add_run(analysis_run(0, 1), vec![record]);
        let id = scene.analysis.fields[0].id;
        let mut file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        for cloud in &mut file.clouds {
            cloud.original_input = portable(&root.join("scan.las"));
            cloud.output_path = portable(&root.join("scan.octree"));
        }
        let a = root.join("a.cirrus-scene");
        let in_a = root.join(format!("a.cirrus-edits/{id}.field"));
        assert_eq!(save_to(&a, file).unwrap(), [(id, portable(&in_a))]);
        assert!(in_a.is_file());
        assert!(root
            .join(format!("a.cirrus-edits/{id}.cores.csv"))
            .is_file());
        assert!(source.is_file(), "the source stays");
        let json = std::fs::read_to_string(&a).unwrap();
        assert!(
            json.contains(&format!("\"path\": \"a.cirrus-edits/{id}.field\"")),
            "{json}"
        );

        let b = root.join("b.cirrus-scene");
        let in_b = root.join(format!("b.cirrus-edits/{id}.field"));
        let moved = save_to(&b, open_from(&a).unwrap()).unwrap();
        assert_eq!(moved, [(id, portable(&in_b))]);
        assert!(in_b.is_file());
        assert!(save_to(&a, open_from(&a).unwrap()).unwrap().is_empty());
        assert!(in_a.is_file() && in_b.is_file());
        assert!(save_to(&b, open_from(&b).unwrap()).unwrap().is_empty());
        assert!(in_a.is_file() && in_b.is_file());
    }

    #[test]
    fn ground_model_survives_save() {
        use nebula_core::ground::Terrain;
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let source = std::fs::canonicalize(outside.path())
            .unwrap()
            .join("ground-1.raster");
        let terrain = Terrain {
            origin: [1.0, 2.0],
            cell: 0.5,
            cols: 2,
            rows: 2,
            z: vec![0.0, 1.0, 2.0, 3.0],
        };
        terrain.write(&source).unwrap();
        let mut model = crate::ground::tests::model();
        model.path = portable(&source);
        let mut file = sample();
        file.ground = Some(model);
        for cloud in &mut file.clouds {
            cloud.original_input = portable(&root.join("scan.las"));
            cloud.output_path = portable(&root.join("scan.octree"));
        }
        let a = root.join("a.cirrus-scene");
        let in_a = root.join("a.cirrus-edits/ground.raster");
        save_to(&a, file).unwrap();
        assert!(in_a.is_file() && source.is_file());
        assert_eq!(saved_ground_raster(&a), Some(portable(&in_a)));
        let back = open_from(&a).unwrap();
        let path = back.ground.as_ref().unwrap().path.clone();
        assert_eq!(path, portable(&in_a));
        assert_eq!(Terrain::read(Path::new(&path)).unwrap(), terrain);
        save_to(&a, back).unwrap();
        assert!(in_a.is_file(), "a second save keeps the raster");
        let mut old = serde_json::to_value(open_from(&a).unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("ground");
        let old: SceneFileV1 = serde_json::from_value(old).unwrap();
        assert_eq!(old.ground, None);
    }

    #[test]
    fn snapshot_drops_preview_fields() {
        use crate::analysis::{Coverage, Shown};
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let shown = Shown::new(0, -0.05, 0.05);
        let mut preview = field_record(Path::new("f"), 0, &scene.clouds[0], 5);
        preview.coverage = Coverage::VisiblePart;
        scene.add_run(analysis_run(0, 1), vec![preview]);
        let whole = field_record(Path::new("f"), 0, &scene.clouds[1], 5);
        scene.add_run(analysis_run(0, 2), vec![whole]);
        let [preview, whole] = [0, 1].map(|i| scene.analysis.fields[i].id);
        scene.analysis.shown.insert(
            1,
            Shown {
                field: preview,
                ..shown
            },
        );
        scene.analysis.shown.insert(
            2,
            Shown {
                field: whole,
                ..shown
            },
        );
        let file = snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        let saved = &file.analysis;
        assert_eq!(saved.runs.len(), 1);
        assert_eq!(saved.runs[0].id, scene.analysis.fields[1].run);
        assert_eq!(saved.fields.len(), 1);
        assert_eq!(saved.fields[0].id, whole);
        assert_eq!(saved.shown.len(), 1);
        assert_eq!(saved.shown[&2].field, whole);
    }

    #[test]
    fn snapshot_keeps_missing_and_drops_closed_moving_clouds() {
        let key = |id| nebula_render::CloudKey { id, generation: 0 };
        let scene = || {
            let mut scene = two_cloud_scene();
            for cloud in &mut scene.clouds {
                cloud.original_input = PathBuf::from("C:/data/scan.las");
                cloud.output_path = PathBuf::from("C:/data/scan.octree");
            }
            scene.add_registration(registration_record(true));
            scene
        };
        let edl = EdlSettings::default();

        let mut target_closed = scene();
        target_closed.remove_cloud(key(1));
        let file = snapshot(
            &target_closed,
            &[],
            edl,
            &Default::default(),
            &Default::default(),
        );
        assert_eq!(file.registrations.len(), 1);
        assert_eq!(validate(&file), Ok(()));

        let mut missing = scene();
        missing.remove_cloud(key(2));
        let file = snapshot(
            &missing,
            &[cloud(2)],
            edl,
            &Default::default(),
            &Default::default(),
        );
        assert_eq!(file.registrations.len(), 1);
        assert_eq!(validate(&file), Ok(()));

        let file = snapshot(&missing, &[], edl, &Default::default(), &Default::default());
        assert!(file.registrations.is_empty());
        assert_eq!(validate(&file), Ok(()));
    }

    #[test]
    fn load_rejects_malformed_json_and_future_versions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.cirrus-scene");
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(load(&path).unwrap_err().contains("not valid scene JSON"));
        let mut future = serde_json::to_value(sample()).unwrap();
        future["version"] = 7.into();
        future["unknown_future_field"] = true.into();
        std::fs::write(&path, serde_json::to_vec(&future).unwrap()).unwrap();
        let error = load(&path).unwrap_err();
        assert!(error.contains("version 7"), "{error}");
        std::fs::write(&path, br#"{"version": 1, "clouds": 3}"#).unwrap();
        assert!(load(&path).is_err());
    }

    #[test]
    fn paths_are_relative_on_shared_roots_and_resolve_back() {
        let dir = Path::new("C:/projects/site/scenes");
        let cases = [
            ("C:/projects/site/clouds/a.octree", "../clouds/a.octree"),
            ("C:/projects/site/scenes/b.octree", "b.octree"),
            ("C:/other/c.octree", "../../../other/c.octree"),
        ];
        for (absolute, relative) in cases {
            if cfg!(windows) {
                assert_eq!(relative_path(dir, absolute), relative);
            }
            assert_eq!(absolute_path(dir, relative), absolute);
        }
        // A relative path never climbs above the root.
        assert_eq!(absolute_path(Path::new("/a"), "../../b"), "/b");
        #[cfg(windows)]
        assert_eq!(relative_path(dir, "D:/data/d.octree"), "D:/data/d.octree");
        #[cfg(not(windows))]
        assert_eq!(
            relative_path(Path::new("/srv/scenes"), "/srv/clouds/a.octree"),
            "../clouds/a.octree"
        );
    }
}
