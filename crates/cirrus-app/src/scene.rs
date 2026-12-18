use std::collections::{HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, PI};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use cirrus_core::edits::{
    plane_from_points, ClassIndex, Layer, LayerKind, LayerSpec, Members, PlaneGeometry, SelectOp,
};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::Metadata;
use cirrus_core::format::metadata::SourceFingerprint;
use cirrus_core::{Aabb, Octree};
use cirrus_render::{
    Camera, ClipBox, CloudKey, CloudView, ColorMode, Projection, RenderLimits, ScalarRamp,
    Transform,
};
use glam::{DQuat, DVec2, DVec3, DVec4, EulerRot};

use crate::analysis::{
    is_stored, stored_fields, Analysis, AnalysisRun, Coverage, FieldRecord, Shown, HAG_CLAMP,
    HAG_FIELD,
};
use crate::classes::ClassTable;
use crate::cloud_tree::{CloudTree, DropAt, NodeRef};
use crate::edits::{EditLayer, EditStack, LayerState};
use crate::georef::GeorefRecord;
use crate::measurements::Measurement;
use crate::open_jobs::OpenResult;
use crate::registration::RegistrationRecord;
use crate::scene_file::TransformDto;
use crate::section::{next_section_name, Section, SectionKind, MIN_THICKNESS};
use crate::transform_steps::{cloud_matrix, StepSource, TransformStep};
use crate::undo::{ClipTarget, EditCommand, StepChange, UndoStack};
use crate::views::ViewsState;

pub struct Scene {
    pub clouds: Vec<CloudState>,
    pub camera: Camera,
    pub limits: RenderLimits,
    /// Selected clouds in click order, no duplicates.
    pub selected_clouds: Vec<CloudKey>,
    pub history: UndoStack,
    /// Uncommitted numeric-edit preview: the state before it and its latest value.
    pub preview: Option<EditCommand>,
    pub revision: u64,
    pub saved_revision: u64,
    /// The one authoritative collection; the measure tool holds only a
    /// pending first endpoint.
    pub measurements: Vec<Measurement>,
    /// Highest persistent cloud ID handed out, including saved clouds that
    /// are still opening or missing, so new clouds never reuse one.
    pub last_cloud_id: u64,
    /// Class names, colors, visibility and export flags shared by every cloud.
    pub classes: ClassTable,
    pub edits: EditStack,
    /// Loaded nodes whose classes changed through undo, redo or a discarded
    /// layer; the app reloads them in the renderer.
    pub pending_reloads: Vec<(CloudKey, Vec<String>)>,
    /// The pending selection's layer ID.
    pub selection: Option<u64>,
    /// One per moving cloud, kept for the report.
    pub registrations: Vec<RegistrationRecord>,
    /// Persistent ID of the cloud the others register to; see [`Scene::reference_id`].
    pub reference: Option<u64>,
    /// Every cloud's transform history, each cloud's steps in order; see
    /// [`Scene::steps`].
    pub transform_steps: Vec<TransformStep>,
    /// The box that clips every cloud, in world coordinates.
    pub scene_clip: Option<ClipBox>,
    pub saved_boxes: Vec<SavedBox>,
    /// The Clouds panel's folders; a cloud shows only while they are all on.
    pub tree: CloudTree,
    /// Saved sections; at most one is applied.
    pub sections: Vec<Section>,
    /// Draw the clipped-away points dimmed; not saved.
    pub section_dim: bool,
    /// The last applied georeference.
    pub georeference: Option<GeorefRecord>,
    /// EPSG code of the world coordinates.
    pub crs: Option<u32>,
    /// Saved camera views and the path settings.
    pub views: ViewsState,
    /// Analysis runs, their scalar fields and the field each cloud shows.
    pub analysis: Analysis,
    /// The last ground model found by the Ground filter.
    pub ground: Option<crate::ground::GroundModel>,
    /// Clouds whose adding was undone, kept with their layers until redo
    /// brings them back or the redo entry goes. Not drawn and not saved.
    pub shelved: HashMap<CloudKey, Shelved>,
}

/// An undone added cloud and where it sat in the tree.
pub struct Shelved {
    pub cloud: CloudState,
    index: usize,
    place: DropAt,
}

/// A named clip box kept with the scene.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedBox {
    pub name: String,
    /// Persistent ID of the cloud whose box it is; `None` for the scene box.
    pub cloud: Option<u64>,
    pub clip: ClipBox,
}

pub struct CloudState {
    pub key: CloudKey,
    pub name: String,
    pub metadata: cirrus_core::format::metadata::Metadata,
    pub original_input: PathBuf,
    pub output_path: PathBuf,
    pub source_identity: SourceIdentity,
    /// Scene-unique ID that survives saving; runtime keys never persist.
    pub persistent_cloud_id: u64,
    pub view: CloudView,
    /// Set for a part of another cloud; its point mask lives in the octree.
    pub part: Option<Part>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub source_name: String,
    /// Kept points in cache numbering; `None` for a clone of a whole cloud.
    pub mask: Option<Arc<Members>>,
}

/// Global box of the cloud's extent: a part's points, not the cache's cube.
pub fn extent(cloud: &CloudState) -> [[f64; 3]; 2] {
    let cube = &cloud.metadata.bounding_box;
    match &cloud.part {
        Some(part) if part.mask.is_some() => tight_bounds(&cloud.metadata),
        _ => [cube.min, cube.max],
    }
}

pub fn color_supported(mode: ColorMode, has_rgb: bool, has_intensity: bool) -> bool {
    match mode {
        ColorMode::Rgb => has_rgb,
        ColorMode::Intensity => has_intensity,
        // Classes assigned or deleted in Cirrus show on any cloud; points the
        // source never classified show as class 0.
        ColorMode::Elevation | ColorMode::Uniform(_) | ColorMode::Classification => true,
        // Display-only: never stored in a cloud's view.
        ColorMode::Scalar { .. } => false,
    }
}

/// `Camera::fit` for a `viewport`, keeping the view direction and projection
/// of `camera`.
pub fn fitted(camera: &Camera, bounds: Aabb, viewport: [u32; 2]) -> Camera {
    let aspect = f64::from(viewport[0].max(1)) / f64::from(viewport[1].max(1));
    Camera {
        yaw: camera.yaw,
        pitch: camera.pitch,
        projection: camera.projection,
        ..Camera::fit(bounds, aspect)
    }
}

/// World-space box around the eight corners of the cloud's `extent` after
/// its whole-cloud transform.
pub fn transformed_bounds(cloud: &CloudState) -> Aabb {
    let [low, high] = extent(cloud);
    let offset = DVec3::from_array(cloud.metadata.offset);
    let mut min = DVec3::INFINITY;
    let mut max = DVec3::NEG_INFINITY;
    for corner in 0..8 {
        let pick = |axis: usize| {
            if corner & (1 << axis) == 0 {
                low[axis]
            } else {
                high[axis]
            }
        };
        let global = DVec3::new(pick(0), pick(1), pick(2));
        let world = cloud.view.transform.local_to_world(global - offset, offset);
        min = min.min(world);
        max = max.max(world);
    }
    Aabb::new(min.to_array(), max.to_array())
}

/// Default rotation pivot: the cloud-local bounding-box center.
pub fn default_pivot(metadata: &Metadata) -> DVec3 {
    DVec3::from_array(metadata.bounding_box.min) * 0.5
        + DVec3::from_array(metadata.bounding_box.max) * 0.5
        - DVec3::from_array(metadata.offset)
}

/// Clip box around the whole cloud in cloud-local coordinates.
pub fn default_clip(metadata: &Metadata) -> ClipBox {
    let offset = DVec3::from_array(metadata.offset);
    let [min, max] = tight_bounds(metadata);
    ClipBox::new(
        Aabb::new(
            (DVec3::from_array(min) - offset).to_array(),
            (DVec3::from_array(max) - offset).to_array(),
        ),
        true,
    )
}

pub fn rotation_from_degrees(degrees: DVec3) -> DQuat {
    DQuat::from_euler(
        EulerRot::XYZ,
        degrees.x.to_radians(),
        degrees.y.to_radians(),
        degrees.z.to_radians(),
    )
}

pub fn rotation_degrees(rotation: DQuat) -> DVec3 {
    let (x, y, z) = rotation.to_euler(EulerRot::XYZ);
    DVec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

/// A cloud's scale as parts per million off 1: `+12,700 ppm`, `−20,000 ppm`, `0 ppm`.
pub fn ppm_text(scale: f64) -> String {
    let ppm = ((scale - 1.0) * 1e6).round() as i64;
    let sign = match ppm.signum() {
        1 => "+",
        -1 => "−",
        _ => "",
    };
    format!("{sign}{} ppm", crate::app::format_count(ppm.unsigned_abs()))
}

/// Moves the rotation pivot while keeping every point in place, by
/// compensating translation: `t' = t + (I - s·R)(p - p')`.
pub fn move_pivot(mut transform: Transform, pivot: DVec3) -> Transform {
    let shift = transform.pivot - pivot;
    transform.translation += shift - transform.scale * (transform.rotation * shift);
    transform.pivot = pivot;
    transform
}

pub fn pivot_world(cloud: &CloudState) -> DVec3 {
    let transform = &cloud.view.transform;
    DVec3::from_array(cloud.metadata.offset) + transform.pivot + transform.translation
}

/// World-space edges of the cloud's local clip box after its transform.
pub fn clip_edges(cloud: &CloudState) -> Vec<[DVec3; 2]> {
    let Some(clip) = cloud.view.clip.filter(|clip| clip.shown) else {
        return Vec::new();
    };
    let offset = DVec3::from_array(cloud.metadata.offset);
    crate::clip_handles::edges(&clip, cloud.view.transform.local_to_world_matrix(offset))
}

/// Global box around a cloud's points: the converter's position range, or
/// the octree's cube when the metadata has none.
pub fn tight_bounds(metadata: &Metadata) -> [[f64; 3]; 2] {
    metadata
        .attributes
        .iter()
        .find(|attribute| attribute.name == "position")
        .and_then(|position| {
            Some([
                position.min.as_slice().try_into().ok()?,
                position.max.as_slice().try_into().ok()?,
            ])
        })
        .unwrap_or([metadata.bounding_box.min, metadata.bounding_box.max])
}

/// The 12 world edges of the global box `bounds` under the cloud's transform.
pub fn selection_edges(cloud: &CloudState, bounds: [[f64; 3]; 2]) -> Vec<[DVec3; 2]> {
    let offset = DVec3::from_array(cloud.metadata.offset);
    let corner = |index: usize| {
        let pick = |axis: usize| bounds[usize::from(index & (1 << axis) != 0)][axis];
        let global = DVec3::new(pick(0), pick(1), pick(2));
        cloud.view.transform.local_to_world(global - offset, offset)
    };
    (0..8)
        .flat_map(|index| (0..3).map(move |axis| (index, index | 1 << axis)))
        .filter(|(start, end)| start != end)
        .map(|(start, end)| [corner(start), corner(end)])
        .collect()
}

/// Projects a world segment to physical viewport pixels (origin top-left)
/// with camera-relative f64 math, clipped to the near plane and viewport.
pub fn project_segment(
    camera: &Camera,
    viewport: [u32; 2],
    start: DVec3,
    end: DVec3,
) -> Option<[DVec2; 2]> {
    let matrix = camera.view_projection(viewport);
    let origin = camera.origin();
    let mut start = matrix * (start - origin).extend(1.0);
    let mut end = matrix * (end - origin).extend(1.0);
    // Near plane, then the four side planes, so pixels stay inside the viewport.
    for plane in [
        DVec4::Z,
        DVec4::new(1.0, 0.0, 0.0, 1.0),
        DVec4::new(-1.0, 0.0, 0.0, 1.0),
        DVec4::new(0.0, 1.0, 0.0, 1.0),
        DVec4::new(0.0, -1.0, 0.0, 1.0),
    ] {
        let (from, to) = (plane.dot(start), plane.dot(end));
        if from < 0.0 && to < 0.0 {
            return None;
        }
        if from < 0.0 {
            start += (end - start) * (from / (from - to));
        } else if to < 0.0 {
            end += (start - end) * (to / (to - from));
        }
    }
    let size = DVec2::new(f64::from(viewport[0]), f64::from(viewport[1]));
    let pixel = |clip: DVec4| DVec2::new(clip.x / clip.w + 1.0, 1.0 - clip.y / clip.w) * 0.5 * size;
    Some([pixel(start), pixel(end)])
}

fn valid_transform(mut value: Transform) -> Result<Transform, String> {
    if !value.translation.is_finite() || !value.pivot.is_finite() {
        return Err("Translation and pivot must be finite numbers.".to_owned());
    }
    let length = value.rotation.length();
    if !length.is_finite() || (length - 1.0).abs() > 1e-6 {
        return Err(format!(
            "Rotation must be a unit quaternion, not length {length}."
        ));
    }
    if !value.scale.is_finite() || value.scale <= 0.0 {
        return Err(format!(
            "Scale must be a finite number above 0, not {}.",
            value.scale
        ));
    }
    value.rotation = value.rotation.normalize();
    Ok(value)
}

fn valid_clip(clip: ClipBox) -> Result<ClipBox, String> {
    let min = DVec3::from_array(clip.bounds.min);
    let max = DVec3::from_array(clip.bounds.max);
    if !min.is_finite() || !max.is_finite() || !clip.yaw.is_finite() {
        Err("Clip bounds must be finite numbers.".to_owned())
    } else if min.cmpgt(max).any() {
        Err("Clip minimum must not exceed maximum on any axis.".to_owned())
    } else {
        Ok(clip)
    }
}

/// The union of the shown clouds' transformed bounds.
fn visible_union<'a>(scene: &Scene, clouds: impl Iterator<Item = &'a CloudState>) -> Option<Aabb> {
    clouds
        .filter(|cloud| scene.shown(cloud))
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
        })
}

impl Scene {
    /// The selected cloud when exactly one is selected.
    pub fn selected(&self) -> Option<&CloudState> {
        match self.selected_clouds[..] {
            [key] => self.clouds.iter().find(|cloud| cloud.key == key),
            _ => None,
        }
    }

    pub fn is_selected(&self, key: CloudKey) -> bool {
        self.selected_clouds.contains(&key)
    }

    /// The selected clouds in scene order.
    pub fn selected_states(&self) -> Vec<&CloudState> {
        self.clouds
            .iter()
            .filter(|cloud| self.is_selected(cloud.key))
            .collect()
    }

    /// Whether the cloud draws, picks and fits: its own eye and every
    /// enclosing folder's eye are on.
    pub fn shown(&self, cloud: &CloudState) -> bool {
        cloud.view.visible && !self.tree.hidden_by_folder(cloud.persistent_cloud_id)
    }

    /// The renderer's views: scene clip and applied section slab applied,
    /// folder-hidden clouds off.
    pub fn cloud_views(&self) -> Vec<CloudView> {
        let section_clip = self
            .applied_section()
            .zip(self.all_bounds())
            .map(|(section, bounds)| section.clip_box(bounds));
        self.clouds
            .iter()
            .map(|cloud| CloudView {
                scene_clip: self.scene_clip,
                section_clip,
                section_dim: self.section_dim,
                visible: self.shown(cloud),
                ..cloud.view.clone()
            })
            .collect()
    }

    /// Selects `keys`, or with `toggle` adds or removes them as a group:
    /// removes them all when all are selected, else adds the missing ones.
    pub fn select_clouds(&mut self, keys: &[CloudKey], toggle: bool) {
        self.commit_preview();
        if !toggle {
            self.selected_clouds = keys.to_vec();
        } else if keys.iter().all(|key| self.is_selected(*key)) {
            self.selected_clouds.retain(|key| !keys.contains(key));
        } else {
            for key in keys {
                if !self.is_selected(*key) {
                    self.selected_clouds.push(*key);
                }
            }
        }
    }

    /// Selects only `key`.
    pub fn select_only(&mut self, key: CloudKey) {
        if self.selected_clouds != [key] {
            self.commit_preview();
            self.selected_clouds = vec![key];
        }
    }

    /// Adds `key` to the selection or removes it.
    pub fn toggle_selected(&mut self, key: CloudKey) {
        self.commit_preview();
        if let Some(index) = self.selected_clouds.iter().position(|k| *k == key) {
            self.selected_clouds.remove(index);
        } else {
            self.selected_clouds.push(key);
        }
    }

    pub fn clear_cloud_selection(&mut self) {
        if !self.selected_clouds.is_empty() {
            self.commit_preview();
            self.selected_clouds.clear();
        }
    }

    fn cloud_mut(&mut self, key: CloudKey) -> Result<&mut CloudState, String> {
        self.clouds
            .iter_mut()
            .find(|cloud| cloud.key == key)
            .ok_or_else(|| "That cloud is no longer open.".to_owned())
    }

    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    pub fn mark_dirty(&mut self) {
        self.revision += 1;
    }

    /// Replaces the views and path settings as one undo step.
    pub fn set_views(&mut self, after: ViewsState) {
        if after == self.views {
            return;
        }
        let before = std::mem::replace(&mut self.views, after.clone());
        self.history.push(EditCommand::Views { before, after });
        self.mark_dirty();
    }

    /// Lists the classes a cloud's classification histogram contains; a cloud
    /// with no classification attribute is all code 0.
    pub fn register_classes(&mut self, metadata: &Metadata) {
        if !has_classification(&metadata.attributes) {
            self.classes.register_histogram(&[1]);
            return;
        }
        if let Some(attribute) = metadata
            .attributes
            .iter()
            .find(|attribute| attribute.name == "classification")
        {
            self.classes.register_histogram(&attribute.histogram);
        }
    }

    /// Adds an opened cloud under the next persistent ID and selects it.
    pub fn add_cloud(&mut self, mut cloud: CloudState) -> Result<(), String> {
        cloud.persistent_cloud_id = self
            .clouds
            .iter()
            .map(|cloud| cloud.persistent_cloud_id)
            .fold(self.last_cloud_id, u64::max)
            .checked_add(1)
            .ok_or("This scene has no persistent cloud ID left.")?;
        self.last_cloud_id = cloud.persistent_cloud_id;
        self.register_classes(&cloud.metadata);
        self.select_only(cloud.key);
        self.tree.insert(cloud.persistent_cloud_id);
        self.clouds.push(cloud);
        self.mark_dirty();
        Ok(())
    }

    /// Removes a closed or replaced cloud generation, its edit history, edit
    /// layers and measurements, so the scene keeps no dangling cloud IDs.
    /// A shelved cloud goes the same way.
    pub fn remove_cloud(&mut self, key: CloudKey) {
        let count = self.clouds.len();
        if let Some(id) = self
            .clouds
            .iter()
            .find(|cloud| cloud.key == key)
            .map(|cloud| cloud.persistent_cloud_id)
            .or_else(|| {
                let shelved = self.shelved.remove(&key)?;
                Some(shelved.cloud.persistent_cloud_id)
            })
        {
            self.measurements.retain(|measurement| {
                measurement
                    .points
                    .iter()
                    .all(|end| end.persistent_cloud_id != id)
            });
            if self
                .selection
                .and_then(|layer| self.edits.get(layer))
                .is_some_and(|edit| edit.cloud == id)
            {
                self.clear_selection();
            }
            self.edits.remove_cloud(id);
            self.tree.remove_cloud(id);
        }
        self.clouds.retain(|cloud| cloud.key != key);
        self.history.remove_cloud(key);
        if self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.touches(key))
        {
            self.cancel_preview();
        }
        self.deselect(key);
        if self.clouds.len() != count {
            self.mark_dirty();
        }
    }

    /// Drops `key` from the selection; an emptied selection takes the first cloud.
    fn deselect(&mut self, key: CloudKey) {
        if self.is_selected(key) {
            self.selected_clouds.retain(|selected| *selected != key);
            if self.selected_clouds.is_empty() {
                self.selected_clouds
                    .extend(self.clouds.first().map(|cloud| cloud.key));
            }
        }
    }

    /// Undo of adding a cloud: it leaves the scene with its ID, layers and
    /// tree place kept, unlike [`Scene::remove_cloud`].
    pub(crate) fn shelve(&mut self, key: CloudKey) {
        let Some(index) = self.clouds.iter().position(|cloud| cloud.key == key) else {
            return;
        };
        let id = self.clouds[index].persistent_cloud_id;
        if self
            .selection
            .and_then(|layer| self.edits.get(layer))
            .is_some_and(|edit| edit.cloud == id)
        {
            self.clear_selection();
        }
        let place = self.tree.place(id);
        self.tree.remove_cloud(id);
        let cloud = self.clouds.remove(index);
        self.deselect(key);
        self.shelved.insert(
            key,
            Shelved {
                cloud,
                index,
                place,
            },
        );
    }

    /// Redo of adding a cloud: back where it was, selected.
    fn unshelve(&mut self, key: CloudKey) {
        let Some(Shelved {
            cloud,
            index,
            place,
        }) = self.shelved.remove(&key)
        else {
            return;
        };
        let id = cloud.persistent_cloud_id;
        self.tree.insert(id);
        // When the anchor is gone the cloud stays last.
        let _ = self.tree.move_node(NodeRef::Cloud(id), place);
        self.clouds.insert(index.min(self.clouds.len()), cloud);
        self.select_only(key);
    }

    /// Forgets the shelved clouds no redo entry can bring back, like
    /// [`Scene::remove_cloud`], and returns their keys for closing.
    pub fn take_dropped_shelved(&mut self) -> Vec<CloudKey> {
        let dropped = self
            .shelved
            .keys()
            .copied()
            .filter(|key| !self.history.redo_adds(*key))
            .collect::<Vec<_>>();
        for &key in &dropped {
            self.remove_cloud(key);
        }
        dropped
    }

    /// True when `measurement` touches a shelved (undone) cloud: it is then
    /// neither listed nor saved.
    pub fn on_shelved(&self, measurement: &Measurement) -> bool {
        measurement.points.iter().any(|end| {
            (self.shelved.values()).any(|s| s.cloud.persistent_cloud_id == end.persistent_cloud_id)
        })
    }

    /// Union of every open cloud's transformed bounds.
    pub fn all_bounds(&self) -> Option<Aabb> {
        self.clouds.iter().map(transformed_bounds).reduce(|a, b| {
            Aabb::new(
                std::array::from_fn(|i| a.min[i].min(b.min[i])),
                std::array::from_fn(|i| a.max[i].max(b.max[i])),
            )
        })
    }

    /// Numbers each section above every current ID, names and dates it, and
    /// applies the first when `apply`. Returns the new IDs.
    pub fn add_sections(&mut self, sections: Vec<Section>, apply: bool) -> Vec<u64> {
        let created = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let mut ids = Vec::new();
        for mut section in sections {
            section.id = self
                .sections
                .iter()
                .map(|s| s.id)
                .max()
                .map_or(1, |m| m + 1);
            section.name = next_section_name(&self.sections);
            section.created = created;
            section.applied = false;
            ids.push(section.id);
            self.sections.push(section);
        }
        if let (true, Some(first)) = (apply, ids.first().copied()) {
            self.apply_section(Some(first));
        }
        self.mark_dirty();
        ids
    }

    /// Applies `id`, or none; clears every other `applied`.
    pub fn apply_section(&mut self, id: Option<u64>) {
        for section in &mut self.sections {
            section.applied = Some(section.id) == id;
        }
        self.mark_dirty();
    }

    pub fn applied_section(&self) -> Option<&Section> {
        self.sections.iter().find(|section| section.applied)
    }

    /// Replaces the section of the same ID, thickness kept at least 1 mm.
    /// A change of its slab clears the lines and point count, which described the old one.
    pub fn update_section(&mut self, mut section: Section) {
        section.thickness = section.thickness.max(MIN_THICKNESS);
        if let Some(old) = self.sections.iter_mut().find(|s| s.id == section.id) {
            if (
                old.kind,
                old.origin,
                old.yaw,
                old.thickness,
                old.length,
                old.flip,
            ) != (
                section.kind,
                section.origin,
                section.yaw,
                section.thickness,
                section.length,
                section.flip,
            ) {
                section.lines.clear();
                section.points = None;
            }
            *old = section;
            self.mark_dirty();
        }
    }

    pub fn remove_section(&mut self, id: u64) {
        self.sections.retain(|section| section.id != id);
        self.mark_dirty();
    }

    /// Replaces the record (one per scene); outside undo, as registrations.
    pub fn set_georeference(&mut self, record: GeorefRecord) {
        self.georeference = Some(record);
        self.mark_dirty();
    }

    /// Marks dirty only on change.
    pub fn set_crs(&mut self, crs: Option<u32>) {
        if self.crs != crs {
            self.crs = crs;
            self.mark_dirty();
        }
    }

    /// Numbers `record` above every current ID, then replaces the record of
    /// the same moving cloud (one per cloud). Returns its ID.
    pub fn add_registration(&mut self, mut record: RegistrationRecord) -> u64 {
        record.id = self
            .registrations
            .iter()
            .map(|record| record.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        self.registrations
            .retain(|old| old.moving.id != record.moving.id);
        let id = record.id;
        self.registrations.push(record);
        self.mark_dirty();
        id
    }

    /// The cloud the others register to: the stored one while it is open,
    /// else the first open cloud.
    pub fn reference_id(&self) -> Option<u64> {
        let open = |id: u64| self.clouds.iter().any(|c| c.persistent_cloud_id == id);
        self.reference
            .filter(|&id| open(id))
            .or_else(|| self.clouds.first().map(|c| c.persistent_cloud_id))
    }

    pub fn set_reference(&mut self, id: u64) {
        if self.reference != Some(id) {
            self.reference = Some(id);
            self.mark_dirty();
        }
    }

    /// Adds a measurement under an ID above every current one.
    pub fn add_measurement(&mut self, mut measurement: Measurement) {
        measurement.id = self
            .measurements
            .iter()
            .map(|m| m.id + 1)
            .max()
            .unwrap_or(1);
        self.measurements.push(measurement);
        self.mark_dirty();
    }

    pub fn delete_measurement(&mut self, index: usize) {
        if index < self.measurements.len() {
            self.measurements.remove(index);
            self.mark_dirty();
        }
    }

    pub fn set_visible(&mut self, key: CloudKey, visible: bool) -> Result<(), String> {
        let view = &mut self.cloud_mut(key)?.view;
        if view.visible != visible {
            view.visible = visible;
            self.mark_dirty();
        }
        Ok(())
    }

    pub fn set_transform(&mut self, key: CloudKey, value: Transform) -> Result<(), String> {
        self.set_transform_as(key, value, StepSource::Transform, None)
    }

    /// [`Scene::set_transform`] recording the history step as `source`.
    pub fn set_transform_as(
        &mut self,
        key: CloudKey,
        value: Transform,
        source: StepSource,
        rms: Option<f64>,
    ) -> Result<(), String> {
        self.preview_transform(key, value)?;
        self.commit_preview_as(source, rms);
        Ok(())
    }

    /// One cloud's transform history in order.
    pub fn steps(&self, cloud: u64) -> Vec<&TransformStep> {
        self.transform_steps
            .iter()
            .filter(|step| step.cloud == cloud)
            .collect()
    }

    /// Removes the last `count` history steps of `cloud`.
    fn drop_steps(&mut self, cloud: u64, count: usize) {
        for _ in 0..count {
            if let Some(index) = self.transform_steps.iter().rposition(|s| s.cloud == cloud) {
                self.transform_steps.remove(index);
            }
        }
    }

    /// Moves the cloud back to history step `index` and drops the later
    /// steps as one undoable command; `false` when `index` is the last step.
    pub fn revert_transform(&mut self, key: CloudKey, index: usize) -> Result<bool, String> {
        self.commit_preview();
        let cloud = self.cloud_mut(key)?;
        let (id, before) = (cloud.persistent_cloud_id, cloud.view.transform);
        let steps = self.steps(id);
        let step = steps
            .get(index)
            .ok_or("That history step no longer exists.")?;
        if index + 1 == steps.len() {
            return Ok(false);
        }
        let after = Transform::from(&step.transform);
        let dropped: Vec<TransformStep> = steps[index + 1..]
            .iter()
            .map(|step| (*step).clone())
            .collect();
        self.drop_steps(id, dropped.len());
        self.cloud_mut(key)?.view.transform = after;
        self.history.push(EditCommand::Transform {
            key,
            before,
            after,
            steps: StepChange {
                added: Vec::new(),
                dropped,
            },
        });
        self.mark_dirty();
        Ok(true)
    }

    pub fn set_clip(&mut self, key: CloudKey, value: Option<ClipBox>) -> Result<(), String> {
        self.set_box(ClipTarget::Cloud(key), value)
    }

    /// Sets a cloud's or the scene's clip box as one undo step.
    pub fn set_box(&mut self, target: ClipTarget, value: Option<ClipBox>) -> Result<(), String> {
        self.preview_box(target, value)?;
        self.commit_preview();
        Ok(())
    }

    /// The current box of `target`.
    pub fn clip_box(&self, target: ClipTarget) -> Option<ClipBox> {
        match target {
            ClipTarget::Scene => self.scene_clip,
            ClipTarget::Cloud(key) => self
                .clouds
                .iter()
                .find(|cloud| cloud.key == key)
                .and_then(|cloud| cloud.view.clip),
        }
    }

    /// Clears translation and rotation and restores the default pivot.
    pub fn reset_transform(&mut self, key: CloudKey) -> Result<(), String> {
        let cloud = self.cloud_mut(key)?;
        let [min, max] = extent(cloud).map(DVec3::from_array);
        let pivot = (min + max) * 0.5 - DVec3::from_array(cloud.metadata.offset);
        self.set_transform_as(key, Transform::identity(pivot), StepSource::Reset, None)
    }

    pub fn reset_clip(&mut self, key: CloudKey) -> Result<(), String> {
        self.set_clip(key, None)
    }

    /// Shows a validated transform without recording it; consecutive
    /// previews of one cloud's transform commit as a single command.
    pub fn preview_transform(&mut self, key: CloudKey, value: Transform) -> Result<(), String> {
        let after = valid_transform(value)?;
        let before = std::mem::replace(&mut self.cloud_mut(key)?.view.transform, after);
        self.stage(EditCommand::Transform {
            key,
            before,
            after,
            steps: StepChange::default(),
        });
        Ok(())
    }

    /// Group counterpart of [`Scene::preview_transform`]: validates every
    /// value and key before changing any cloud; consecutive previews of the
    /// same clouds in the same order commit as a single command.
    pub fn preview_transforms(&mut self, values: &[(CloudKey, Transform)]) -> Result<(), String> {
        let mut valid: Vec<(CloudKey, Transform)> = Vec::with_capacity(values.len());
        for &(key, value) in values {
            self.cloud_mut(key)?;
            let value = valid_transform(value)?;
            // A repeated key keeps its last value, so `before` stays the original.
            match valid.iter_mut().find(|(k, _)| *k == key) {
                Some(entry) => entry.1 = value,
                None => valid.push((key, value)),
            }
        }
        if valid.is_empty() {
            return Ok(());
        }
        let commands = valid
            .into_iter()
            .map(|(key, after)| {
                let cloud = self.cloud_mut(key).expect("checked above");
                let before = std::mem::replace(&mut cloud.view.transform, after);
                EditCommand::Transform {
                    key,
                    before,
                    after,
                    steps: StepChange::default(),
                }
            })
            .collect();
        self.stage(EditCommand::Group(commands));
        Ok(())
    }

    /// Clip counterpart of [`Scene::preview_transform`].
    pub fn preview_clip(&mut self, key: CloudKey, value: Option<ClipBox>) -> Result<(), String> {
        self.preview_box(ClipTarget::Cloud(key), value)
    }

    /// Clip counterpart of [`Scene::preview_transform`] for either box.
    pub fn preview_box(
        &mut self,
        target: ClipTarget,
        value: Option<ClipBox>,
    ) -> Result<(), String> {
        let after = value.map(valid_clip).transpose()?;
        let slot = match target {
            ClipTarget::Scene => &mut self.scene_clip,
            ClipTarget::Cloud(key) => &mut self.cloud_mut(key)?.view.clip,
        };
        let before = std::mem::replace(slot, after);
        self.stage(EditCommand::Clip {
            target,
            before,
            after,
        });
        Ok(())
    }

    fn stage(&mut self, command: EditCommand) {
        self.preview = match (self.preview.take(), command) {
            (
                Some(EditCommand::Transform { key, before, .. }),
                EditCommand::Transform {
                    key: next, after, ..
                },
            ) if key == next => Some(EditCommand::Transform {
                key,
                before,
                after,
                steps: StepChange::default(),
            }),
            (
                Some(EditCommand::Clip { target, before, .. }),
                EditCommand::Clip {
                    target: next,
                    after,
                    ..
                },
            ) if target == next => Some(EditCommand::Clip {
                target,
                before,
                after,
            }),
            (Some(EditCommand::Group(pending)), EditCommand::Group(mut next))
                if pending.len() == next.len()
                    && pending.iter().zip(&next).all(|pair| {
                        matches!(pair, (
                            EditCommand::Transform { key, .. },
                            EditCommand::Transform { key: other, .. },
                        ) if key == other)
                    }) =>
            {
                for pair in pending.iter().zip(&mut next) {
                    if let (
                        EditCommand::Transform { before, .. },
                        EditCommand::Transform { before: first, .. },
                    ) = pair
                    {
                        *first = *before;
                    }
                }
                Some(EditCommand::Group(next))
            }
            (pending, command) => {
                self.preview = pending;
                self.commit_preview();
                Some(command)
            }
        };
    }

    /// Records the pending preview as one command if it changed anything.
    pub fn commit_preview(&mut self) {
        self.commit_preview_as(StepSource::Transform, None);
    }

    /// [`Scene::commit_preview`] recording a transform history step as
    /// `source` when the cloud matrix changed (a pivot move does not).
    pub fn commit_preview_as(&mut self, source: StepSource, rms: Option<f64>) {
        let Some(mut command) = self.preview.take() else {
            return;
        };
        let changed = match &command {
            EditCommand::Transform { before, after, .. } => before != after,
            EditCommand::Clip { before, after, .. } => before != after,
            EditCommand::Views { before, after } => before != after,
            EditCommand::AddLayer { .. }
            | EditCommand::Restore { .. }
            | EditCommand::AddCloud { .. }
            | EditCommand::HideClouds { .. }
            | EditCommand::RemoveRun { .. } => true,
            EditCommand::Group(commands) => commands.iter().any(|command| {
                matches!(command, EditCommand::Transform { before, after, .. } if before != after)
            }),
        };
        if !changed {
            return;
        }
        if let EditCommand::Group(commands) = &mut command {
            for command in commands {
                self.record_steps(command, source, rms);
            }
        } else {
            self.record_steps(&mut command, source, rms);
        }
        self.history.push(command);
        self.mark_dirty();
    }

    /// Appends the history steps of a `Transform` command whose cloud matrix
    /// changed (a pivot move does not) and records them in the command.
    fn record_steps(&mut self, command: &mut EditCommand, source: StepSource, rms: Option<f64>) {
        if let EditCommand::Transform {
            key,
            before,
            after,
            steps,
        } = command
        {
            let cloud = self.clouds.iter().find(|cloud| cloud.key == *key);
            if let Some((id, offset)) =
                cloud.map(|cloud| (cloud.persistent_cloud_id, cloud.metadata.offset))
            {
                if !cloud_matrix(before, offset).abs_diff_eq(cloud_matrix(after, offset), 1e-9) {
                    let created = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64);
                    let step = |transform: &Transform, source, rms| TransformStep {
                        cloud: id,
                        transform: TransformDto::from(transform),
                        source,
                        created,
                        rms,
                    };
                    if self.steps(id).is_empty() {
                        steps.added.push(step(before, StepSource::Initial, None));
                    }
                    steps.added.push(step(after, source, rms));
                    self.transform_steps.extend(steps.added.iter().cloned());
                }
            }
        }
    }

    /// Restores the state from before the pending preview.
    pub fn cancel_preview(&mut self) {
        if let Some(command) = self.preview.take() {
            self.apply(&command, true);
        }
    }

    pub fn undo(&mut self) -> bool {
        self.commit_preview();
        let Some(command) = self.history.undo() else {
            return false;
        };
        self.apply(&command, true);
        self.mark_dirty();
        true
    }

    pub fn redo(&mut self) -> bool {
        self.commit_preview();
        let Some(command) = self.history.redo() else {
            return false;
        };
        self.apply(&command, false);
        self.mark_dirty();
        true
    }

    /// Opens a clip draft: undo cannot go below this point until it ends.
    pub fn begin_draft(&mut self) {
        self.commit_preview();
        self.history.begin_draft(self.revision);
    }

    /// Ends the draft and undoes everything it recorded. The scene is clean
    /// again when nothing outside the draft changed it meanwhile.
    pub fn discard_draft(&mut self) {
        self.cancel_preview();
        let Some(draft) = self.history.end_draft() else {
            return;
        };
        for command in draft.commands.iter().rev() {
            self.apply(command, true);
        }
        if self.revision == draft.revision + draft.ops {
            self.revision = draft.revision;
        } else if !draft.commands.is_empty() {
            self.mark_dirty();
        }
    }

    /// Ends the draft, keeping its steps as one undo step.
    pub fn save_draft(&mut self) {
        self.commit_preview();
        let Some(draft) = self.history.end_draft() else {
            return;
        };
        if !draft.commands.is_empty() {
            self.history.push(EditCommand::Group(draft.commands));
        }
    }

    fn apply(&mut self, command: &EditCommand, undo: bool) {
        let layer = match *command {
            EditCommand::AddLayer { key, layer_id } => Some((key, layer_id, !undo)),
            EditCommand::Restore { key, layer_id } => Some((key, layer_id, undo)),
            _ => None,
        };
        if let EditCommand::Group(commands) = command {
            if undo {
                commands.iter().rev().for_each(|c| self.apply(c, true));
            } else {
                commands.iter().for_each(|c| self.apply(c, false));
            }
            return;
        }
        if let EditCommand::RemoveRun { run, fields, shown } = command {
            let analysis = &mut self.analysis;
            if undo {
                analysis.runs.push(run.clone());
                analysis.fields.extend(fields.iter().cloned());
                analysis.shown.extend(shown.iter().copied());
            } else {
                analysis.runs.retain(|r| r.id != run.id);
                analysis.fields.retain(|f| f.run != run.id);
                for (cloud, _) in shown {
                    analysis.shown.remove(cloud);
                }
            }
            for &(cloud, entry) in shown {
                if let Some(open) = self
                    .clouds
                    .iter_mut()
                    .find(|open| open.persistent_cloud_id == cloud)
                {
                    open.view.color = if undo {
                        entry.color()
                    } else {
                        ColorMode::Elevation
                    };
                }
            }
            return;
        }
        if let EditCommand::Views { before, after } = command {
            self.views = if undo { before } else { after }.clone();
            return;
        }
        if let EditCommand::AddCloud { key } = *command {
            if undo {
                self.shelve(key);
            } else {
                self.unshelve(key);
            }
            return;
        }
        if let EditCommand::HideClouds { keys } = command {
            for key in keys {
                // A cloud closed meanwhile has nothing to show or hide.
                if let Ok(cloud) = self.cloud_mut(*key) {
                    cloud.view.visible = undo;
                }
            }
            return;
        }
        if let Some((key, layer_id, active)) = layer {
            let state = if active {
                LayerState::Active
            } else {
                LayerState::Undone
            };
            self.edits.set_state(layer_id, state);
            self.pending_reloads
                .push((key, self.edits.node_names(layer_id)));
            return;
        }
        if let EditCommand::Transform { key, steps, .. } = command {
            if let Some(id) = self
                .clouds
                .iter()
                .find(|cloud| cloud.key == *key)
                .map(|cloud| cloud.persistent_cloud_id)
            {
                let (remove, append) = if undo {
                    (&steps.added, &steps.dropped)
                } else {
                    (&steps.dropped, &steps.added)
                };
                self.drop_steps(id, remove.len());
                self.transform_steps.extend(append.iter().cloned());
            }
        }
        match *command {
            EditCommand::Transform {
                key, before, after, ..
            } => {
                if let Ok(cloud) = self.cloud_mut(key) {
                    cloud.view.transform = if undo { before } else { after };
                }
            }
            EditCommand::Clip {
                target,
                before,
                after,
            } => {
                let value = if undo { before } else { after };
                match target {
                    ClipTarget::Scene => self.scene_clip = value,
                    ClipTarget::Cloud(key) => {
                        if let Ok(cloud) = self.cloud_mut(key) {
                            cloud.view.clip = value;
                        }
                    }
                }
            }
            EditCommand::AddLayer { .. }
            | EditCommand::Restore { .. }
            | EditCommand::Views { .. }
            | EditCommand::AddCloud { .. }
            | EditCommand::HideClouds { .. }
            | EditCommand::RemoveRun { .. }
            | EditCommand::Group(_) => {
                unreachable!("handled above")
            }
        }
    }

    fn layer_key(&self, layer_id: u64) -> Option<CloudKey> {
        let cloud = self.edits.get(layer_id)?.cloud;
        self.clouds
            .iter()
            .find(|state| state.persistent_cloud_id == cloud)
            .map(|state| state.key)
    }

    /// Adds `op` to the selection on cloud `key`, replacing its ops when
    /// `replace`; the first op creates the pending layer and its highlighted
    /// "Selection" class. Returns the spec to (re)submit.
    pub fn select(
        &mut self,
        key: CloudKey,
        op: SelectOp,
        replace: bool,
    ) -> Result<LayerSpec, String> {
        let cloud = self
            .clouds
            .iter()
            .find(|cloud| cloud.key == key)
            .ok_or("That cloud is no longer open.")?;
        let persistent = cloud.persistent_cloud_id;
        let id = match self.selection {
            Some(id) => id,
            None => {
                let id = self.edits.next_id();
                let target = self.classes.add_deletion("Selection".to_owned());
                let entry = self.classes.entry_mut(target).expect("just added");
                let [r, g, b, _] = crate::theme::PENDING.to_array();
                entry.color = [r, g, b];
                entry.visible = true;
                entry.highlight = true;
                self.edits.push(
                    persistent,
                    LayerSpec {
                        id,
                        ops: Vec::new(),
                        target,
                        visible: Vec::new(),
                        clip: None,
                        scene_clip: None,
                    },
                );
                self.selection = Some(id);
                id
            }
        };
        self.edits.update(id, |layer| {
            if replace {
                layer.spec.ops.clear();
            }
            layer.spec.ops.push(op);
        });
        self.refresh_selection();
        Ok(self.edits.get(id).expect("pending layer").layer.spec)
    }

    /// The indices of the classes shown now.
    pub fn visible_classes(&self) -> Vec<ClassIndex> {
        (0..)
            .zip(self.classes.styles())
            .filter(|(_, style)| style.visible)
            .map(|(index, _)| index)
            .collect()
    }

    /// Which points of cloud `key` a selection or split sees now: the visible
    /// classes and the active clip boxes. `id`, `target` and `ops` are empty.
    pub fn eligibility(&self, key: CloudKey) -> Option<LayerSpec> {
        let cloud = self.clouds.iter().find(|cloud| cloud.key == key)?;
        let clip = cloud
            .view
            .clip
            .filter(|clip| clip.active)
            .map(|clip| clip.cloud_clip());
        let scene_clip = self.scene_clip.filter(|clip| clip.active).map(|clip| {
            clip.frame(
                cloud
                    .view
                    .transform
                    .local_to_world_matrix(DVec3::from_array(cloud.metadata.offset)),
            )
        });
        Some(LayerSpec {
            id: 0,
            ops: Vec::new(),
            target: 0,
            visible: self.visible_classes(),
            clip,
            scene_clip,
        })
    }

    /// Re-reads the visible classes and the clip box into the pending
    /// selection; returns its spec when either changed, to restart its job.
    pub fn refresh_selection(&mut self) -> Option<LayerSpec> {
        let id = self.selection?;
        let (edit_cloud, spec) = self.edits.spec(id)?;
        let key = self
            .clouds
            .iter()
            .find(|cloud| cloud.persistent_cloud_id == edit_cloud)?
            .key;
        let now = self.eligibility(key)?;
        if spec.visible == now.visible && spec.clip == now.clip && spec.scene_clip == now.scene_clip
        {
            return None;
        }
        self.edits.update(id, |layer| {
            layer.spec.visible = now.visible;
            layer.spec.clip = now.clip;
            layer.spec.scene_clip = now.scene_clip;
        });
        self.edits.spec(id).map(|(_, spec)| spec)
    }

    /// Removes the last op of the selection; `None` once none is left and
    /// the selection is cleared.
    pub fn pop_selection_op(&mut self) -> Option<LayerSpec> {
        let id = self.selection?;
        self.edits.update(id, |layer| {
            layer.spec.ops.pop();
        });
        let spec = self.edits.get(id)?.layer.spec;
        if spec.ops.is_empty() {
            self.clear_selection();
            return None;
        }
        Some(spec)
    }

    /// Turns the selection into an edit layer and one undo step: it assigns
    /// `target`, or deletes into its own deletion class when `None`.
    pub fn commit_selection(&mut self, target: Option<u32>) -> Option<u64> {
        self.commit_preview();
        let id = self.selection.take()?;
        let key = self.layer_key(id)?;
        let spec = self.edits.get(id)?.layer.spec;
        match target {
            None => {
                let shape = spec
                    .ops
                    .iter()
                    .map(|op| match op {
                        SelectOp::Add(LayerKind::Filter(filter))
                        | SelectOp::Subtract(LayerKind::Filter(filter)) => filter.name(),
                        SelectOp::Add(LayerKind::Lasso(_))
                        | SelectOp::Subtract(LayerKind::Lasso(_)) => "Lasso",
                        SelectOp::Add(LayerKind::Plane(_))
                        | SelectOp::Subtract(LayerKind::Plane(_)) => "Plane",
                        SelectOp::Add(LayerKind::Class(_))
                        | SelectOp::Subtract(LayerKind::Class(_)) => "Class",
                        SelectOp::Invert => "Selection",
                    })
                    .reduce(|a, b| if a == b { a } else { "Selection" })
                    .unwrap_or("Selection");
                let entry = self.classes.entry_mut(spec.target)?;
                entry.name = format!("Deleted — {shape} #{id}");
                entry.visible = false;
                entry.highlight = false;
                entry.export = false;
            }
            Some(class) => {
                self.edits.update(id, |layer| layer.spec.target = class);
                self.classes.remove(spec.target);
                self.pending_reloads.push((key, self.edits.node_names(id)));
            }
        }
        self.edits.set_state(id, LayerState::Active);
        self.history
            .push(EditCommand::AddLayer { key, layer_id: id });
        self.mark_dirty();
        Some(id)
    }

    /// Deletes each `(part name, members)` group from cloud `key` into a
    /// hidden "Split off — <name>" class of its own, as one undo step. The
    /// layers have no ops: they are complete and never run again. Returns
    /// the layer IDs.
    pub fn add_split_deletions(
        &mut self,
        key: CloudKey,
        deletions: Vec<(String, Members)>,
    ) -> Vec<u64> {
        self.commit_preview();
        let Some(cloud) = self.clouds.iter().find(|cloud| cloud.key == key) else {
            return Vec::new();
        };
        let cloud = cloud.persistent_cloud_id;
        let mut ids = Vec::new();
        for (name, members) in deletions {
            let id = self.edits.next_id();
            // A layer may target a class with no entry; a new class must not land on one.
            let taken = self.edits.targets();
            let name = format!("Split off — {name}");
            let mut skipped = Vec::new();
            let mut target = self.classes.add_deletion(name.clone());
            while taken.contains(&target) {
                skipped.push(target);
                target = self.classes.add_deletion(name.clone());
            }
            skipped
                .into_iter()
                .for_each(|index| self.classes.remove(index));
            let nodes = members.nodes().map(str::to_owned).collect();
            self.pending_reloads.push((key, nodes));
            self.edits.add(EditLayer {
                cloud,
                layer: Layer {
                    spec: LayerSpec {
                        id,
                        ops: Vec::new(),
                        target,
                        visible: Vec::new(),
                        clip: None,
                        scene_clip: None,
                    },
                    members,
                    complete: true,
                },
                state: LayerState::Active,
            });
            ids.push(id);
        }
        if !ids.is_empty() {
            let steps = (ids.iter())
                .map(|&layer_id| EditCommand::AddLayer { key, layer_id })
                .collect();
            self.history.push(EditCommand::Group(steps));
            self.mark_dirty();
        }
        ids
    }

    /// Gives `members` of cloud `key` to the existing class `class` as one
    /// undo step. The layer has no ops: it is complete and never runs
    /// again. Returns its ID, or `None` when the cloud is gone.
    pub fn add_class_assignment(
        &mut self,
        key: CloudKey,
        class: u32,
        members: Members,
    ) -> Option<u64> {
        self.commit_preview();
        let cloud = self.clouds.iter().find(|cloud| cloud.key == key)?;
        let cloud = cloud.persistent_cloud_id;
        let id = self.edits.next_id();
        let nodes = members.nodes().map(str::to_owned).collect();
        self.pending_reloads.push((key, nodes));
        self.edits.add(EditLayer {
            cloud,
            layer: Layer {
                spec: LayerSpec {
                    id,
                    ops: Vec::new(),
                    target: class,
                    visible: Vec::new(),
                    clip: None,
                    scene_clip: None,
                },
                members,
                complete: true,
            },
            state: LayerState::Active,
        });
        self.history
            .push(EditCommand::AddLayer { key, layer_id: id });
        self.mark_dirty();
        Some(id)
    }

    /// Drops the pending selection, with no undo step.
    pub fn clear_selection(&mut self) {
        if let Some(id) = self.selection {
            self.discard_edit(id);
        }
    }

    /// Disables an edit layer as one undo step.
    pub fn restore_edit(&mut self, layer_id: u64) {
        self.commit_preview();
        let Some(key) = self.layer_key(layer_id) else {
            return;
        };
        let command = EditCommand::Restore { key, layer_id };
        self.apply(&command, false);
        self.history.push(command);
        self.mark_dirty();
    }

    /// Drops the layer of a failed or cancelled job: the pending selection
    /// with no trace, a committed layer with its undo steps.
    pub fn drop_edit(&mut self, id: u64) {
        if self.selection == Some(id) {
            self.clear_selection();
        } else {
            self.discard_edit(id);
        }
    }

    /// Removes a cancelled or failed layer, its undo steps and the deletion
    /// class it created, and queues its loaded nodes for reloading. Dropping
    /// the pending selection leaves the scene clean.
    fn discard_edit(&mut self, id: u64) {
        let pending = self.selection == Some(id);
        if pending {
            self.selection = None;
        }
        let Some(edit) = self.edits.remove(id) else {
            return;
        };
        self.history.remove_layer(id);
        if edit.layer.spec.target >= 256 {
            self.classes.remove(edit.layer.spec.target);
        }
        if let Some(cloud) = self
            .clouds
            .iter()
            .find(|cloud| cloud.persistent_cloud_id == edit.cloud)
        {
            let names = edit.layer.members.nodes().map(str::to_owned).collect();
            self.pending_reloads.push((cloud.key, names));
        }
        if !pending {
            self.mark_dirty();
        }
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
        let key = self.selected().ok_or("Select one cloud first.")?.key;
        let cloud = self.cloud_mut(key)?;
        let available = color_availability(&cloud.metadata.attributes);
        if !color_supported(mode, available.rgb, available.intensity) {
            return Err(format!(
                "{} has no usable data for {mode:?} color.",
                cloud.name
            ));
        }
        if cloud.view.color != mode {
            cloud.view.color = mode;
            let id = cloud.persistent_cloud_id;
            if !matches!(mode, ColorMode::Scalar { .. }) {
                self.analysis.shown.remove(&id);
            }
            self.mark_dirty();
        }
        Ok(())
    }

    /// Numbers the run and its fields above every current id, sets each
    /// field's `run`, appends them; marks dirty. Returns the run id.
    pub fn add_run(&mut self, mut run: AnalysisRun, fields: Vec<FieldRecord>) -> u64 {
        // Previews are never saved, so they leave the scene clean.
        let preview =
            !fields.is_empty() && fields.iter().all(|f| f.coverage == Coverage::VisiblePart);
        let analysis = &mut self.analysis;
        let top = |ids: &mut dyn Iterator<Item = u64>, issued: u64| ids.fold(issued, u64::max);
        run.id = top(&mut analysis.runs.iter().map(|r| r.id), analysis.issued_run) + 1;
        analysis.issued_run = run.id;
        let mut next = top(
            &mut analysis.fields.iter().map(|f| f.id),
            analysis.issued_field,
        );
        for mut field in fields {
            next += 1;
            field.id = next;
            field.run = run.id;
            analysis.fields.push(field);
        }
        analysis.issued_field = next;
        let id = run.id;
        self.analysis.runs.push(run);
        if !preview {
            self.mark_dirty();
        }
        id
    }

    /// Removes the run, its fields and their `shown` entries as one undo step;
    /// undo puts all three back. False for an unknown id.
    pub fn remove_run(&mut self, id: u64) -> bool {
        let Some(at) = self.analysis.runs.iter().position(|run| run.id == id) else {
            return false;
        };
        let run = self.analysis.runs[at].clone();
        let fields: Vec<_> = self
            .analysis
            .fields
            .iter()
            .filter(|field| field.run == id)
            .cloned()
            .collect();
        let shown = self
            .analysis
            .shown
            .iter()
            .filter(|(_, shown)| fields.iter().any(|field| field.id == shown.field))
            .map(|(cloud, shown)| (*cloud, *shown))
            .collect();
        // Scenes loaded without counters must not reissue these ids.
        let analysis = &mut self.analysis;
        analysis.issued_run = analysis.issued_run.max(run.id);
        let top = fields.iter().map(|f| f.id).max().unwrap_or(0);
        analysis.issued_field = analysis.issued_field.max(top);
        let command = EditCommand::RemoveRun { run, fields, shown };
        self.commit_preview();
        self.apply(&command, false);
        self.history.push(command);
        self.mark_dirty();
        true
    }

    /// Removes run `old`, recomputed as run `new`; the new fields stay on,
    /// and shown on, the clouds the old ones were shared with.
    pub fn replace_run(&mut self, new: u64, old: u64) {
        let fields = &self.analysis.fields;
        let replaced: Vec<&FieldRecord> = fields.iter().filter(|f| f.run == old).collect();
        let shared: Vec<u64> = replaced.iter().flat_map(|f| f.shared.clone()).collect();
        let shown: Vec<(u64, Shown)> = self
            .analysis
            .shown
            .iter()
            .filter(|(_, shown)| replaced.iter().any(|f| f.id == shown.field))
            .map(|(cloud, shown)| (*cloud, *shown))
            .collect();
        if let Some(field) = self
            .analysis
            .fields
            .iter_mut()
            .find(|f| f.run == new && f.coverage != Coverage::VisiblePart)
        {
            for id in shared {
                if !field.on(id) {
                    field.shared.push(id);
                }
            }
            let (id, [low, high]) = (field.id, field.clamp);
            let on: Vec<u64> = std::iter::once(field.cloud.id)
                .chain(field.shared.iter().copied())
                .collect();
            for (cloud, old) in shown.into_iter().filter(|(cloud, _)| on.contains(cloud)) {
                let entry = Shown {
                    field: id,
                    low,
                    high,
                    ..old
                };
                self.analysis.shown.insert(cloud, entry);
                if let Some(open) = self
                    .clouds
                    .iter_mut()
                    .find(|open| open.persistent_cloud_id == cloud)
                {
                    open.view.color = entry.color();
                }
            }
        }
        // Last: clouds rebound above stay out of its undo step.
        self.remove_run(old);
    }

    /// Removes runs whose fields are all VisiblePart on persistent cloud
    /// `cloud`, their fields and `shown` entries. Not undoable, not dirty.
    pub fn drop_previews(&mut self, cloud: u64) {
        let analysis = &mut self.analysis;
        let is_preview =
            |f: &FieldRecord| f.cloud.id == cloud && f.coverage == Coverage::VisiblePart;
        let runs: Vec<u64> = analysis
            .runs
            .iter()
            .map(|run| run.id)
            .filter(|id| {
                let mut fields = analysis.fields.iter().filter(|f| f.run == *id).peekable();
                fields.peek().is_some() && fields.all(is_preview)
            })
            .collect();
        let gone: HashSet<u64> = analysis
            .fields
            .iter()
            .filter(|f| runs.contains(&f.run))
            .map(|f| f.id)
            .collect();
        analysis.runs.retain(|run| !runs.contains(&run.id));
        analysis.fields.retain(|f| !gone.contains(&f.id));
        analysis
            .shown
            .retain(|_, shown| !gone.contains(&shown.field));
    }

    /// Fields of persistent cloud `cloud`, newest `created` first.
    pub fn cloud_fields(&self, cloud: u64) -> Vec<&FieldRecord> {
        let mut fields: Vec<_> = self
            .analysis
            .fields
            .iter()
            .filter(|field| field.on(cloud))
            .collect();
        fields.sort_by_key(|field| std::cmp::Reverse(field.created));
        fields
    }

    /// (id, name) the Display list offers for `cloud`: its analysis fields, its stored fields, then
    /// height above ground when there is a ground model.
    pub fn field_choices(&self, cloud: &CloudState) -> Vec<(u64, String)> {
        let mut choices: Vec<(u64, String)> = self
            .cloud_fields(cloud.persistent_cloud_id)
            .iter()
            .map(|f| (f.id, f.name.clone()))
            .collect();
        choices.extend(stored_fields(cloud).into_iter().map(|f| (f.0, f.1)));
        if self.ground.is_some() {
            choices.push((HAG_FIELD, "Height above ground".to_owned()));
        }
        choices
    }

    /// The open cloud that shows `record`: the selected one if it can, else the
    /// one it was computed on, else any it is shared with.
    pub fn field_target(&self, record: &FieldRecord) -> Option<&CloudState> {
        let open = |id| self.clouds.iter().find(|c| c.persistent_cloud_id == id);
        self.selected()
            .filter(|c| record.on(c.persistent_cloud_id))
            .or_else(|| open(record.cloud.id))
            .or_else(|| record.shared.iter().find_map(|&id| open(id)))
    }

    /// Shows the field on its cloud (see `field_target`) at its default clamp, keeping the cloud's
    /// ramp and hiding: `shown` entry and `view.color = Scalar`. Err
    /// `Open <name> first` when the cloud is not open.
    pub fn show_field(&mut self, field: u64) -> Result<(), String> {
        let (clamp, id, name) = if field == HAG_FIELD {
            let cloud = self.selected().filter(|_| self.ground.is_some());
            let cloud = cloud.ok_or("Run Ground first")?;
            (HAG_CLAMP, cloud.persistent_cloud_id, cloud.name.clone())
        } else if is_stored(field) {
            let cloud = self.selected().ok_or("No such scalar field.")?;
            let stored = stored_fields(cloud).into_iter().find(|f| f.0 == field);
            let (_, _, clamp) = stored.ok_or("No such scalar field.")?;
            (clamp, cloud.persistent_cloud_id, cloud.name.clone())
        } else {
            let record = self
                .analysis
                .fields
                .iter()
                .find(|record| record.id == field)
                .ok_or("No such scalar field.")?;
            let target = self.field_target(record);
            let id = target.map_or(record.cloud.id, |c| c.persistent_cloud_id);
            (record.clamp, id, record.cloud.name.clone())
        };
        let [low, high] = clamp;
        let cloud = self
            .clouds
            .iter_mut()
            .find(|cloud| cloud.persistent_cloud_id == id)
            .ok_or(format!("Open {name} first"))?;
        let shown = match self.analysis.shown.get(&id) {
            Some(old) => Shown {
                field,
                low,
                high,
                ..*old
            },
            None => Shown::new(field, low, high),
        };
        cloud.view.color = shown.color();
        self.analysis.shown.insert(id, shown);
        self.mark_dirty();
        Ok(())
    }

    /// Sets the shown field's ramp and hiding; updates the view.
    pub fn set_ramp(&mut self, cloud: u64, ramp: ScalarRamp, hide_outside: bool) {
        let Some(shown) = self.analysis.shown.get_mut(&cloud) else {
            return;
        };
        (shown.ramp, shown.hide_outside) = (ramp, hide_outside);
        let color = shown.color();
        if let Some(open) = self
            .clouds
            .iter_mut()
            .find(|open| open.persistent_cloud_id == cloud)
        {
            open.view.color = color;
        }
        self.mark_dirty();
    }

    /// Ignored unless `low < high` and both finite; updates `shown` and the view.
    pub fn set_clamp(&mut self, cloud: u64, low: f32, high: f32) {
        if !(low.is_finite() && high.is_finite() && low < high) {
            return;
        }
        let Some(shown) = self.analysis.shown.get_mut(&cloud) else {
            return;
        };
        (shown.low, shown.high) = (low, high);
        let color = shown.color();
        if let Some(open) = self
            .clouds
            .iter_mut()
            .find(|open| open.persistent_cloud_id == cloud)
        {
            open.view.color = color;
        }
        self.mark_dirty();
    }

    pub fn set_point_size(&mut self, key: CloudKey, pixels: f32) -> Result<(), String> {
        if !(1.0..=20.0).contains(&pixels) {
            return Err(format!("Point size must be 1 to 20 pixels, not {pixels}."));
        }
        let view = &mut self.cloud_mut(key)?.view;
        if view.point_size != pixels {
            view.point_size = pixels;
            self.mark_dirty();
        }
        Ok(())
    }

    pub fn fit_all(&mut self, viewport: [u32; 2]) {
        if let Some(bounds) = visible_union(self, self.clouds.iter()) {
            self.fit(bounds, viewport);
        }
    }

    /// Fits the union of the selected visible clouds.
    pub fn fit_selected(&mut self, viewport: [u32; 2]) {
        if let Some(bounds) = visible_union(self, self.selected_states().into_iter()) {
            self.fit(bounds, viewport);
        }
    }

    /// Refits target and distance while keeping the current view direction
    /// and projection, so fitting after a preset stays in that preset.
    pub fn fit(&mut self, bounds: Aabb, viewport: [u32; 2]) {
        self.camera = fitted(&self.camera, bounds, viewport);
    }

    /// Orthographic, facing the plane from its view side, framed on the slab.
    /// False when the section is unknown or no cloud is open.
    pub fn look_along(&mut self, id: u64, viewport: [u32; 2]) -> bool {
        let Some(section) = self.sections.iter().find(|s| s.id == id) else {
            return false;
        };
        let Some(scene) = self.all_bounds() else {
            return false;
        };
        let slab = section.clip_box(scene);
        let (min, max) = (
            DVec3::from_array(slab.bounds.min),
            DVec3::from_array(slab.bounds.max),
        );
        let (centre, rotation) = ((min + max) / 2.0, DQuat::from_rotation_z(slab.yaw));
        let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
        for corner in 0..8 {
            let pick = |axis: usize| {
                if corner & (1 << axis) == 0 {
                    min[axis]
                } else {
                    max[axis]
                }
            };
            let world = centre + rotation * (DVec3::new(pick(0), pick(1), pick(2)) - centre);
            lo = lo.min(world);
            hi = hi.max(world);
        }
        match section.kind {
            SectionKind::Horizontal => self.top(),
            SectionKind::Vertical => {
                let normal = section.normal();
                self.camera.yaw = normal.y.atan2(normal.x);
                self.camera.pitch = 0.0;
            }
        }
        self.camera.projection = Projection::Orthographic;
        self.fit(Aabb::new(lo.to_array(), hi.to_array()), viewport);
        true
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

    /// Looks up +Z, the opposite of [`Scene::top`].
    pub fn bottom(&mut self) {
        self.camera.yaw = -FRAC_PI_2;
        self.camera.pitch = -FRAC_PI_2;
    }

    /// Eye on +Y looking toward -Y with Z up, the opposite of [`Scene::front`].
    pub fn back(&mut self) {
        self.camera.yaw = FRAC_PI_2;
        self.camera.pitch = 0.0;
    }

    /// Eye on -X looking toward +X with Z up, the opposite of [`Scene::side`].
    pub fn left(&mut self) {
        self.camera.yaw = PI;
        self.camera.pitch = 0.0;
    }
}

/// Cloud-local position to clip space for the current camera: view-projection
/// × translate(−camera origin) × the cloud's local-to-world transform. A
/// lasso stores it so its selection stays fixed to the cloud's points.
pub fn lasso_local_to_clip(
    camera: &Camera,
    viewport: [u32; 2],
    cloud: &CloudState,
) -> [[f64; 4]; 4] {
    let offset = DVec3::from_array(cloud.metadata.offset);
    (camera.view_projection(viewport)
        * glam::DMat4::from_translation(-camera.origin())
        * cloud.view.transform.local_to_world_matrix(offset))
    .to_cols_array_2d()
}

/// The plane through three world picks as a cloud-local shape. The tolerance
/// is typed in world units, so it is divided by the cloud's scale.
pub fn plane_in_cloud(
    cloud: &CloudState,
    picks: [DVec3; 3],
    tolerance: f64,
) -> cirrus_core::Result<PlaneGeometry> {
    let transform = &cloud.view.transform;
    let offset = DVec3::from_array(cloud.metadata.offset);
    let local = |world| transform.world_to_local(world, offset).to_array();
    plane_from_points(
        local(picks[0]),
        local(picks[1]),
        local(picks[2]),
        tolerance / transform.scale,
    )
}

/// Outlines of the slab within `tolerance` of the plane through three world
/// points: the plane's cut through `bounds`, shifted to each side. Empty when
/// the points are collinear or the plane misses the box.
pub fn slab_outlines(points: [DVec3; 3], tolerance: f64, bounds: Aabb) -> Vec<[DVec3; 2]> {
    let normal = (points[1] - points[0])
        .cross(points[2] - points[0])
        .normalize_or_zero();
    if normal == DVec3::ZERO {
        return Vec::new();
    }
    let (min, max) = (DVec3::from_array(bounds.min), DVec3::from_array(bounds.max));
    let corner = |index: usize| {
        DVec3::new(
            if index & 1 == 0 { min.x } else { max.x },
            if index & 2 == 0 { min.y } else { max.y },
            if index & 4 == 0 { min.z } else { max.z },
        )
    };
    let mut outlines = Vec::new();
    for side in [-tolerance, tolerance] {
        let origin = points[0] + normal * side;
        let mut cut = Vec::new();
        for a in 0..8 {
            for bit in [1, 2, 4] {
                let b = a | bit;
                if b == a {
                    continue;
                }
                let (da, db) = (
                    normal.dot(corner(a) - origin),
                    normal.dot(corner(b) - origin),
                );
                if (da <= 0.0) != (db <= 0.0) {
                    cut.push(corner(a) + (corner(b) - corner(a)) * (da / (da - db)));
                }
            }
        }
        if cut.len() < 3 {
            continue;
        }
        // Order around the centre so consecutive points share a box face.
        let centre = cut.iter().sum::<DVec3>() / cut.len() as f64;
        let u = (cut[0] - centre).normalize_or_zero();
        let v = normal.cross(u);
        cut.sort_by(|p, q| {
            let angle = |p: &DVec3| (p - centre).dot(v).atan2((p - centre).dot(u));
            angle(p).total_cmp(&angle(q))
        });
        for index in 0..cut.len() {
            outlines.push([cut[index], cut[(index + 1) % cut.len()]]);
        }
    }
    outlines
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

    /// Same files by role (file name), size and mtime wherever the folder now
    /// lives, so relocating an unchanged cache keeps its identity.
    pub fn same_content(&self, other: &Self) -> bool {
        let files = |identity: &Self| {
            let mut files = identity
                .files
                .iter()
                .map(|file| {
                    let role = file.path.rsplit('/').next().unwrap_or_default();
                    (role.to_owned(), file.size, file.mtime)
                })
                .collect::<Vec<_>>();
            files.sort();
            files
        };
        files(self) == files(other)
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

/// True when the cache can be rebuilt from a LAS/LAZ source, the only format
/// that carries classification.
pub fn rebuilds_from_las(sources: &[SourceFingerprint]) -> bool {
    rebuild_source(sources).is_ok_and(|path| {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("las") || extension.eq_ignore_ascii_case("laz")
            })
    })
}

pub fn into_cloud_state(result: OpenResult) -> (CloudState, Arc<Octree>) {
    let pivot = default_pivot(&result.metadata);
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
        scene_clip: None,
        section_clip: None,
        section_dim: false,
        color,
        point_size: 2.0,
        fade: 1.0,
        color_from: None,
        pane: None,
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
            persistent_cloud_id: 0,
            view,
            part: None,
        },
        octree,
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ColorAvailability {
    pub rgb: bool,
    pub rgb_all_zero: bool,
    pub intensity: bool,
    pub classification: bool,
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
        classification: has_classification(attributes),
    }
}

/// True when the decoder will read a classification column from this schema.
fn has_classification(attributes: &[cirrus_core::format::metadata::Attribute]) -> bool {
    RecordLayout::from_attributes(attributes).is_ok_and(|layout| layout.classification.is_some())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use cirrus_core::format::metadata::{
        Attribute, AttributeType, BoundingBox, HierarchyInfo, Metadata, SourceFingerprint,
    };
    use cirrus_render::{
        Camera, ClipBox, CloudKey, CloudView, ColorMode, EdlSettings, RenderLimits, ScalarRamp,
        Transform,
    };
    use glam::{DQuat, DVec3};

    use crate::cloud_tree::{CloudTree, DropAt, FolderId, NodeRef, TreeNode};
    use crate::transform_steps::{cloud_matrix, StepSource};

    use super::{
        clip_edges, color_supported, default_clip, move_pivot, pivot_world, ppm_text,
        project_segment, rebuild_source, rebuilds_from_las, rotation_degrees,
        rotation_from_degrees, transformed_bounds, CloudState, Scene, SourceIdentity,
    };
    use crate::undo::{ClipTarget, UndoStack};

    pub(crate) fn cloud(id: u64, min: f64, max: f64, attributes: Vec<Attribute>) -> CloudState {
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
            persistent_cloud_id: id,
            part: None,
            view: CloudView {
                scene_clip: None,
                section_clip: None,
                section_dim: false,
                key,
                visible: true,
                transform: Transform::identity(DVec3::splat((max - min) * 0.5)),
                clip: None,
                color: ColorMode::Elevation,
                point_size: 2.0,
                fade: 1.0,
                color_from: None,
                pane: None,
            },
        }
    }

    pub(crate) fn two_cloud_scene() -> Scene {
        Scene {
            scene_clip: None,
            saved_boxes: Vec::new(),
            clouds: vec![
                cloud(1, -1.0, 1.0, Vec::new()),
                cloud(2, 1.0, 3.0, Vec::new()),
            ],
            camera: Camera::fit(cirrus_core::Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
            limits: RenderLimits::default(),
            selected_clouds: Vec::new(),
            history: UndoStack::default(),
            preview: None,
            revision: 0,
            saved_revision: 0,
            measurements: Vec::new(),
            last_cloud_id: 0,
            classes: crate::classes::ClassTable::default(),
            edits: Default::default(),
            pending_reloads: Vec::new(),
            selection: None,
            registrations: Vec::new(),
            reference: None,
            transform_steps: Vec::new(),
            sections: Vec::new(),
            section_dim: false,
            georeference: None,
            crs: None,
            views: Default::default(),
            analysis: Default::default(),
            tree: CloudTree::from_roots(vec![TreeNode::Cloud(1), TreeNode::Cloud(2)]),
            ground: None,
            shelved: Default::default(),
        }
    }

    #[test]
    fn removed_run_ids_are_not_reused() {
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let dir = std::path::Path::new("d");
        let make = |scene: &Scene| vec![field_record(dir, 0, &scene.clouds[0], 5)];
        let first = scene.add_run(analysis_run(0, 0), make(&scene));
        assert!(scene.remove_run(first));
        let second = scene.add_run(analysis_run(0, 0), make(&scene));
        assert_ne!(first, second);
        assert!(scene.undo()); // the add is not a command: this restores the first run
        let ids: Vec<_> = scene.analysis.runs.iter().map(|r| r.id).collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        let fields: Vec<_> = scene.analysis.fields.iter().map(|f| f.id).collect();
        assert_ne!(fields[0], fields[1]);
    }

    #[test]
    fn legacy_scene_remove_add_undo_keeps_ids_distinct() {
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let dir = std::path::Path::new("d");
        scene.analysis.runs = vec![analysis_run(1, 0)];
        let mut record = field_record(dir, 1, &scene.clouds[0], 5);
        record.run = 1;
        scene.analysis.fields = vec![record];
        assert!(scene.remove_run(1));
        let fields = vec![field_record(dir, 0, &scene.clouds[0], 5)];
        scene.add_run(analysis_run(0, 0), fields);
        assert!(scene.undo());
        let runs: Vec<_> = scene.analysis.runs.iter().map(|r| r.id).collect();
        let fields: Vec<_> = scene.analysis.fields.iter().map(|f| f.id).collect();
        assert_ne!(runs[0], runs[1]);
        assert_ne!(fields[0], fields[1]);
    }

    #[test]
    fn drop_previews_removes_preview_runs_only() {
        use crate::analysis::Coverage;
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let dir = std::path::Path::new("d");
        let add = |scene: &mut Scene, cloud: usize, coverage| {
            let mut field = field_record(dir, 0, &scene.clouds[cloud], 0);
            field.coverage = coverage;
            let run = scene.add_run(analysis_run(0, 0), vec![field]);
            scene
                .analysis
                .fields
                .iter()
                .find(|f| f.run == run)
                .unwrap()
                .id
        };
        let preview = add(&mut scene, 0, Coverage::VisiblePart);
        let whole = add(&mut scene, 0, Coverage::WholeCloud);
        let other = add(&mut scene, 1, Coverage::VisiblePart);
        scene
            .analysis
            .shown
            .insert(1, crate::analysis::Shown::new(preview, 0.0, 1.0));
        let history = scene.history.undo_len();
        scene.drop_previews(1);
        let ids: Vec<u64> = scene.analysis.fields.iter().map(|f| f.id).collect();
        assert_eq!(ids, [whole, other]);
        assert_eq!(scene.analysis.runs.len(), 2);
        assert!(scene.analysis.shown.is_empty());
        assert_eq!(scene.history.undo_len(), history);
    }

    #[test]
    fn remove_run_clears_the_field_from_both_clouds() {
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let mut record = field_record(std::path::Path::new("d"), 0, &scene.clouds[0], 5);
        record.shared = vec![2];
        let run = scene.add_run(analysis_run(0, 0), vec![record]);
        let id = scene.analysis.fields[0].id;
        assert_eq!(scene.cloud_fields(2).len(), 1);
        // The selected cloud shows it, not the one it was computed on.
        scene.selected_clouds = vec![scene.clouds[1].key];
        scene.show_field(id).unwrap();
        assert_eq!(scene.analysis.shown.keys().collect::<Vec<_>>(), [&2]);
        scene.selected_clouds = vec![scene.clouds[0].key];
        scene.show_field(id).unwrap();
        assert!(scene.remove_run(run));
        assert!(scene.analysis.shown.is_empty());
        assert!(scene.cloud_fields(1).is_empty() && scene.cloud_fields(2).is_empty());
    }

    #[test]
    fn replace_run_keeps_the_field_shared_and_shown() {
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let dir = std::path::Path::new("d");
        let mut record = field_record(dir, 0, &scene.clouds[0], 5);
        record.shared = vec![2];
        let old = scene.add_run(analysis_run(0, 0), vec![record]);
        scene.selected_clouds = vec![scene.clouds[1].key];
        scene.show_field(scene.analysis.fields[0].id).unwrap();
        let record = field_record(dir, 0, &scene.clouds[0], 6);
        let new = scene.add_run(analysis_run(0, 0), vec![record]);
        scene.replace_run(new, old);
        let field = &scene.analysis.fields[0];
        assert_eq!((scene.analysis.fields.len(), &field.shared), (1, &vec![2]));
        assert_eq!(scene.analysis.shown[&2].field, field.id);
        assert!(matches!(
            scene.clouds[1].view.color,
            ColorMode::Scalar { .. }
        ));
    }

    #[test]
    fn undo_and_redo_after_replace_run_keep_the_new_field_shown() {
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let dir = std::path::Path::new("d");
        let mut record = field_record(dir, 0, &scene.clouds[0], 5);
        record.shared = vec![2];
        let old = scene.add_run(analysis_run(0, 0), vec![record]);
        let old_field = scene.analysis.fields[0].id;
        scene.selected_clouds = vec![scene.clouds[1].key];
        scene.show_field(old_field).unwrap();
        let record = field_record(dir, 0, &scene.clouds[0], 6);
        let new = scene.add_run(analysis_run(0, 0), vec![record]);
        scene.replace_run(new, old);
        let field = scene.analysis.shown[&2].field;
        assert!(scene.undo());
        assert!(scene.analysis.fields.iter().any(|f| f.id == old_field));
        assert!(scene.redo());
        assert_eq!(scene.analysis.shown[&2].field, field);
        assert!(matches!(
            scene.clouds[1].view.color,
            ColorMode::Scalar { .. }
        ));
    }

    #[test]
    fn show_field_and_clamp() {
        use crate::analysis::Shown;
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let dir = std::path::Path::new("d");
        let fields = vec![
            field_record(dir, 0, &scene.clouds[0], 5),
            field_record(dir, 0, &scene.clouds[0], 9),
        ];
        let run = scene.add_run(analysis_run(0, 0), fields);
        assert!(scene.analysis.fields.iter().all(|f| f.run == run));
        let ids: Vec<_> = scene
            .cloud_fields(1)
            .iter()
            .map(|f| (f.id, f.created))
            .collect();
        assert_eq!(ids.iter().map(|f| f.1).collect::<Vec<_>>(), [9, 5]);
        assert_ne!(ids[0].0, ids[1].0);
        let key = scene.clouds[0].key;
        scene.selected_clouds = vec![key];
        scene.show_field(ids[0].0).unwrap();
        assert_eq!(scene.analysis.shown[&1].field, ids[0].0);
        assert!(matches!(
            scene.clouds[0].view.color,
            ColorMode::Scalar { .. }
        ));
        let color = |scene: &Scene| scene.clouds[0].view.color;
        assert_eq!(color(&scene), Shown::new(ids[0].0, -0.1, 0.1).color());
        scene.set_clamp(1, 0.2, 0.1);
        scene.set_clamp(1, 0.0, 0.0);
        assert_eq!(color(&scene), Shown::new(ids[0].0, -0.1, 0.1).color());
        scene.set_ramp(1, ScalarRamp::Viridis, true);
        scene.set_clamp(1, -0.05, 0.02);
        let shown = Shown {
            ramp: ScalarRamp::Viridis,
            hide_outside: true,
            ..Shown::new(ids[0].0, -0.05, 0.02)
        };
        assert_eq!(scene.analysis.shown[&1], shown);
        assert_eq!(color(&scene), shown.color());
        // Another field keeps the ramp and hiding.
        scene.show_field(ids[1].0).unwrap();
        assert_eq!(scene.analysis.shown[&1].ramp, ScalarRamp::Viridis);
        assert!(scene.analysis.shown[&1].hide_outside);
        scene.set_color_mode(ColorMode::Elevation).unwrap();
        assert!(scene.analysis.shown.is_empty());
    }

    #[test]
    fn one_section_applied_at_a_time() {
        use crate::section::Section;
        let mut scene = two_cloud_scene();
        let flat = |z| Section::horizontal(DVec3::new(0.0, 0.0, z), 0.05);
        let ids = scene.add_sections(vec![flat(1.0), flat(2.0)], true);
        assert_eq!(scene.applied_section().map(|s| s.id), Some(ids[0]));
        scene.apply_section(Some(ids[1]));
        assert_eq!(scene.sections.iter().filter(|s| s.applied).count(), 1);
        assert_eq!(scene.applied_section().map(|s| s.id), Some(ids[1]));
        scene.saved_revision = scene.revision;
        scene.apply_section(None);
        assert!(scene.applied_section().is_none());
        assert!(scene.is_dirty());
    }

    #[test]
    fn slab_edits_clear_lines_and_points() {
        use crate::section::Section;
        use cirrus_core::section::Segment;
        let mut scene = two_cloud_scene();
        let id = scene.add_sections(vec![Section::horizontal(DVec3::ZERO, 0.05)], true)[0];
        let seg = Segment {
            u1: 0.0,
            v1: 0.0,
            u2: 1.0,
            v2: 0.0,
            inliers: 30,
            rms: 0.0,
        };
        let fitted = |scene: &Scene| {
            let mut s = scene.sections[0].clone();
            s.points = Some(9);
            s.lines = vec![seg];
            s
        };
        let s = fitted(&scene);
        scene.update_section(s);
        let mut s = scene.sections[0].clone();
        s.tolerance = 0.02;
        scene.update_section(s);
        assert_eq!(
            (scene.sections[0].lines.len(), scene.sections[0].points),
            (1, Some(9))
        );
        for edit in [
            |s: &mut Section| s.origin[2] = 1.0,
            |s: &mut Section| s.thickness = 0.5,
            |s: &mut Section| s.flip = true,
        ] {
            let s = fitted(&scene);
            scene.update_section(s);
            let mut s = scene.sections[0].clone();
            edit(&mut s);
            scene.update_section(s);
            assert!(scene.sections[0].lines.is_empty() && scene.sections[0].points.is_none());
        }
        assert_eq!(scene.sections[0].id, id);
    }

    #[test]
    fn neutral_fades_are_the_default() {
        for view in two_cloud_scene().cloud_views() {
            assert_eq!((view.fade, view.color_from), (1.0, None));
        }
        let styles = crate::classes::ClassTable::default().styles();
        assert!(styles.iter().all(|style| style.fade == 1.0));
    }

    #[test]
    fn cloud_views_carry_the_applied_section() {
        use crate::section::Section;
        let mut scene = two_cloud_scene();
        assert!(scene.cloud_views().iter().all(|v| v.section_clip.is_none()));
        let flat = Section::horizontal(DVec3::new(0.0, 0.0, 1.2), 0.05);
        scene.add_sections(vec![flat], true);
        let expected = scene
            .applied_section()
            .unwrap()
            .clip_box(scene.all_bounds().unwrap());
        let views = scene.cloud_views();
        assert_eq!(views.len(), 2);
        assert!(views.iter().all(|v| v.section_clip == Some(expected)));
        assert!(views.iter().all(|v| !v.section_dim));
        scene.section_dim = true;
        assert!(scene.cloud_views().iter().all(|v| v.section_dim));
    }

    #[test]
    fn look_along_a_vertical_section_faces_its_normal() {
        use crate::section::Section;
        use cirrus_render::Projection;
        use std::f64::consts::FRAC_PI_2;
        let mut scene = two_cloud_scene();
        let mut v = Section::vertical(DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0), 0.05).unwrap();
        scene.add_sections(vec![v.clone()], true);
        assert!(scene.look_along(1, [800, 600]));
        let camera = &scene.camera;
        assert_eq!(camera.projection, Projection::Orthographic);
        assert!((camera.yaw - FRAC_PI_2).abs() < 1e-12 && camera.pitch == 0.0);
        let slab = scene.sections[0]
            .clip_box(scene.all_bounds().unwrap())
            .bounds;
        for axis in 0..3 {
            let centre = (slab.min[axis] + slab.max[axis]) / 2.0;
            assert!((camera.target[axis] - centre).abs() < 1e-9);
        }
        v.flip = true;
        scene.add_sections(vec![v], false);
        assert!(scene.look_along(2, [800, 600]));
        assert!((scene.camera.yaw + FRAC_PI_2).abs() < 1e-12);
        assert!(!scene.look_along(9, [800, 600]));
    }

    #[test]
    fn look_along_a_horizontal_section_is_the_top_view() {
        use crate::section::Section;
        use cirrus_render::Projection;
        use std::f64::consts::FRAC_PI_2;
        let mut scene = two_cloud_scene();
        scene.add_sections(
            vec![Section::horizontal(DVec3::new(0.0, 0.0, 1.0), 0.05)],
            true,
        );
        assert!(scene.look_along(1, [800, 600]));
        assert_eq!(scene.camera.projection, Projection::Orthographic);
        assert_eq!(
            (scene.camera.yaw, scene.camera.pitch),
            (-FRAC_PI_2, FRAC_PI_2)
        );
    }

    #[test]
    fn closing_every_cloud_drops_the_slab() {
        use crate::section::Section;
        let mut scene = two_cloud_scene();
        let flat = Section::horizontal(DVec3::new(0.0, 0.0, 1.2), 0.05);
        scene.add_sections(vec![flat], true);
        for key in scene.clouds.iter().map(|c| c.key).collect::<Vec<_>>() {
            scene.remove_cloud(key);
        }
        assert!(scene.cloud_views().is_empty());
        assert!(scene.all_bounds().is_none());
        assert!(scene.applied_section().is_some());
    }

    fn key(id: u64) -> CloudKey {
        CloudKey { id, generation: 0 }
    }

    /// Identity at the test clouds' pivot, translated by `(x, 0, 0)`.
    fn t(x: f64) -> Transform {
        let mut transform = Transform::identity(DVec3::ONE);
        transform.translation = DVec3::new(x, 0.0, 0.0);
        transform
    }

    fn labels(scene: &Scene, cloud: u64) -> Vec<String> {
        scene
            .steps(cloud)
            .iter()
            .map(|step| step.source.label())
            .collect()
    }

    #[test]
    fn group_drag_is_one_undo_step_with_a_step_per_cloud() {
        let mut scene = two_cloud_scene();
        scene
            .preview_transforms(&[(key(1), t(1.0)), (key(2), t(1.0))])
            .unwrap();
        scene
            .preview_transforms(&[(key(1), t(2.0)), (key(2), t(2.0))])
            .unwrap();
        scene.commit_preview_as(StepSource::Move, None);
        assert_eq!(scene.history.undo_len(), 1);
        assert_eq!(labels(&scene, 1), ["Start", "Move"]);
        assert_eq!(labels(&scene, 2), ["Start", "Move"]);

        assert!(scene.undo());
        assert_eq!(scene.clouds[0].view.transform, t(0.0));
        assert_eq!(scene.clouds[1].view.transform, t(0.0));
        assert!(scene.steps(1).is_empty() && scene.steps(2).is_empty());

        assert!(scene.redo());
        assert_eq!(scene.clouds[0].view.transform, t(2.0));
        assert_eq!(scene.clouds[1].view.transform, t(2.0));
        assert_eq!(labels(&scene, 1), ["Start", "Move"]);
        assert_eq!(labels(&scene, 2), ["Start", "Move"]);
    }

    #[test]
    fn group_preview_validates_before_changing_anything() {
        let mut scene = two_cloud_scene();
        let mut bad = t(1.0);
        bad.scale = 0.0;
        assert!(scene
            .preview_transforms(&[(key(1), t(1.0)), (key(2), bad)])
            .is_err());
        assert_eq!(scene.clouds[0].view.transform, t(0.0));
        assert_eq!(scene.clouds[1].view.transform, t(0.0));
        assert!(scene.preview.is_none());
    }

    #[test]
    fn cancelled_group_preview_restores_every_cloud() {
        let mut scene = two_cloud_scene();
        scene
            .preview_transforms(&[(key(1), t(1.0)), (key(2), t(1.0))])
            .unwrap();
        scene.cancel_preview();
        assert_eq!(scene.clouds[0].view.transform, t(0.0));
        assert_eq!(scene.clouds[1].view.transform, t(0.0));
        assert!(!scene.history.can_undo());
    }

    #[test]
    fn group_preview_ignores_empty_and_dedupes_keys() {
        let mut scene = two_cloud_scene();
        scene.preview_transforms(&[]).unwrap();
        assert!(scene.preview.is_none());
        scene
            .preview_transforms(&[(key(1), t(1.0)), (key(1), t(2.0))])
            .unwrap();
        scene.commit_preview_as(StepSource::Move, None);
        assert_eq!(scene.clouds[0].view.transform, t(2.0));
        assert!(scene.undo());
        assert_eq!(scene.clouds[0].view.transform, t(0.0));
    }

    #[test]
    fn removing_a_cloud_cancels_a_group_preview() {
        let mut scene = two_cloud_scene();
        scene
            .preview_transforms(&[(key(1), t(1.0)), (key(2), t(1.0))])
            .unwrap();
        scene.remove_cloud(key(1));
        assert_eq!(scene.clouds[0].view.transform, t(0.0));
        assert!(scene.preview.is_none());

        scene.clouds.push(cloud(3, 0.0, 2.0, Vec::new()));
        scene
            .preview_transforms(&[(key(2), t(1.0)), (key(3), t(1.0))])
            .unwrap();
        scene.commit_preview_as(StepSource::Rotate, None);
        assert!(scene.history.can_undo());
        scene.remove_cloud(key(3));
        assert!(!scene.history.can_undo());
    }

    #[test]
    fn inspector_edit_after_a_group_preview_commits_the_group() {
        let mut scene = two_cloud_scene();
        scene
            .preview_transforms(&[(key(1), t(1.0)), (key(2), t(1.0))])
            .unwrap();
        scene.preview_transform(key(1), t(5.0)).unwrap();
        assert_eq!(scene.history.undo_len(), 1);
        assert_eq!(scene.clouds[1].view.transform, t(1.0));
    }

    #[test]
    fn add_registration_replaces_and_numbers() {
        use crate::registration::{RecordCloud, RegistrationRecord};

        let base = crate::test_support::registration_record(false);
        let record = |moving| RegistrationRecord {
            moving: RecordCloud {
                id: moving,
                ..base.moving.clone()
            },
            ..base.clone()
        };
        let mut scene = two_cloud_scene();
        assert!(!scene.is_dirty());
        assert_eq!(scene.add_registration(record(2)), 1);
        assert!(scene.is_dirty());
        assert_eq!(scene.add_registration(record(2)), 2);
        assert_eq!(scene.registrations.len(), 1);
        assert_eq!(scene.add_registration(record(1)), 3);
        let ids = scene.registrations.iter().map(|record| record.id);
        assert_eq!(ids.collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn reference_defaults_to_the_first_open_cloud() {
        let mut scene = two_cloud_scene();
        assert_eq!(scene.reference_id(), Some(1));
        assert!(!scene.is_dirty());
        scene.set_reference(2);
        assert_eq!(scene.reference_id(), Some(2));
        assert!(scene.is_dirty());
        scene.remove_cloud(key(2));
        assert_eq!(scene.reference_id(), Some(1));
    }

    #[test]
    fn lasso_matrix_projects_like_the_viewport() {
        let mut scene = two_cloud_scene();
        let mut transform = scene.clouds[1].view.transform;
        transform.translation = DVec3::new(0.3, -0.2, 0.1);
        transform.rotation = DQuat::from_rotation_z(0.6);
        transform.scale = 1.7;
        scene.set_transform(key(2), transform).unwrap();
        let cloud = &scene.clouds[1];
        let viewport = [800, 600];
        let m = super::lasso_local_to_clip(&scene.camera, viewport, cloud);
        let local = DVec3::new(0.4, 0.7, 0.2);
        let clip = glam::DMat4::from_cols_array_2d(&m) * local.extend(1.0);
        let pixel = [
            (clip.x / clip.w + 1.0) * 0.5 * 800.0,
            (1.0 - clip.y / clip.w) * 0.5 * 600.0,
        ];
        let world = cloud
            .view
            .transform
            .local_to_world(local, DVec3::from_array(cloud.metadata.offset));
        let [expected, _] = project_segment(&scene.camera, viewport, world, world).unwrap();
        assert!((pixel[0] - expected.x).abs() < 1e-6 && (pixel[1] - expected.y).abs() < 1e-6);
    }

    #[test]
    fn slab_outlines_cut_the_box_on_both_sides() {
        let bounds = cirrus_core::Aabb::new([0.0; 3], [1.0; 3]);
        let points = [
            DVec3::new(0.0, 0.0, 0.5),
            DVec3::new(1.0, 0.0, 0.5),
            DVec3::new(0.0, 1.0, 0.5),
        ];
        let outlines = super::slab_outlines(points, 0.1, bounds);
        assert_eq!(outlines.len(), 8, "two squares");
        let heights = outlines
            .iter()
            .map(|[a, _]| (a.z * 10.0).round() as i32)
            .collect::<Vec<_>>();
        assert!(heights.iter().all(|&z| z == 4 || z == 6));
        let collinear = [DVec3::ZERO, DVec3::X, DVec3::X * 2.0];
        assert!(super::slab_outlines(collinear, 0.1, bounds).is_empty());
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
        // Without a source classification the classes assigned in Cirrus show.
        assert!(color_supported(ColorMode::Classification, false, false));
    }

    #[test]
    fn rejected_edits_preserve_previous_values() {
        let intensity = Attribute::new("intensity", AttributeType::Uint16, 1);
        let mut scene = two_cloud_scene();
        scene.clouds[0] = cloud(1, -1.0, 1.0, vec![intensity]);
        scene.select_only(key(1));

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
    fn scene_box_edits_undo_and_reach_the_selection() {
        let mut scene = two_cloud_scene();
        let clip = ClipBox::new(cirrus_core::Aabb::new([0.0; 3], [1.0; 3]), true);
        let target = crate::undo::ClipTarget::Scene;
        scene.preview_box(target, Some(clip)).unwrap();
        let turned = ClipBox { yaw: 0.5, ..clip };
        scene.preview_box(target, Some(turned)).unwrap();
        scene.commit_preview();
        assert_eq!(scene.clip_box(target), Some(turned));
        assert!(scene.undo());
        assert_eq!(scene.scene_clip, None);
        assert!(scene.redo());
        assert_eq!(scene.scene_clip, Some(turned));
        scene.set_box(target, Some(turned)).unwrap();
        let spec = scene
            .select(key(1), cirrus_core::edits::SelectOp::Invert, true)
            .unwrap();
        assert!(spec.scene_clip.is_some());
        scene
            .set_box(
                target,
                Some(ClipBox {
                    active: false,
                    ..turned
                }),
            )
            .unwrap();
        let spec = scene.refresh_selection().unwrap();
        assert_eq!(spec.scene_clip, None);
    }

    #[test]
    fn refresh_selection_captures_the_cloud_box_yaw() {
        let mut scene = two_cloud_scene();
        scene
            .select(key(1), cirrus_core::edits::SelectOp::Invert, true)
            .unwrap();
        let clip = ClipBox::new(cirrus_core::Aabb::new([0.0; 3], [1.0; 3]), true);
        scene
            .set_clip(key(1), Some(ClipBox { yaw: 0.5, ..clip }))
            .unwrap();
        let spec = scene.refresh_selection().unwrap();
        assert_eq!(spec.clip.unwrap().yaw, 0.5);
        assert!(scene.refresh_selection().is_none());
    }

    #[test]
    fn selection_edges_follow_the_transform() {
        let mut scene = two_cloud_scene();
        let edges = super::selection_edges(
            &scene.clouds[0],
            super::tight_bounds(&scene.clouds[0].metadata),
        );
        assert_eq!(edges.len(), 12);
        let coords = |edges: &[[DVec3; 2]]| {
            edges
                .iter()
                .flatten()
                .flat_map(|p| p.to_array())
                .collect::<Vec<_>>()
        };
        assert!(coords(&edges).iter().all(|c| c.abs() == 1.0));
        let mut transform = scene.clouds[0].view.transform;
        transform.translation = DVec3::new(1.0, 0.0, 0.0);
        scene.set_transform(key(1), transform).unwrap();
        let edges = super::selection_edges(
            &scene.clouds[0],
            super::tight_bounds(&scene.clouds[0].metadata),
        );
        assert!(edges.iter().flatten().all(|p| p.x == 0.0 || p.x == 2.0));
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
        scene.select_only(key(2));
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

        scene.clear_cloud_selection();
        let before = scene.camera.clone();
        scene.fit_selected([800, 600]);
        assert_eq!(scene.camera.target, before.target);
    }

    #[test]
    fn cloud_selection_selects_toggles_and_clears() {
        let mut scene = two_cloud_scene();
        let names = |scene: &Scene| {
            scene
                .selected_states()
                .iter()
                .map(|cloud| cloud.name.clone())
                .collect::<Vec<_>>()
        };
        scene.select_only(key(1));
        assert_eq!(scene.selected().unwrap().key, key(1));
        scene.toggle_selected(key(2));
        assert!(scene.selected().is_none());
        assert!(scene.is_selected(key(1)) && scene.is_selected(key(2)));
        assert_eq!(names(&scene), ["cloud 1", "cloud 2"]);
        scene.toggle_selected(key(1));
        assert_eq!(scene.selected().unwrap().key, key(2));
        scene.clear_cloud_selection();
        assert!(scene.selected_clouds.is_empty());

        scene.select_only(key(2));
        scene.remove_cloud(key(2));
        assert_eq!(scene.selected().unwrap().key, key(1));
        scene.add_cloud(cloud(3, 5.0, 6.0, Vec::new())).unwrap();
        assert_eq!(scene.selected_clouds, [key(3)]);
        scene.toggle_selected(key(1));
        scene.remove_cloud(key(1));
        assert_eq!(scene.selected_clouds, [key(3)]);
    }

    #[test]
    fn fit_selected_fits_every_selected_cloud() {
        let mut scene = two_cloud_scene();
        scene.select_only(key(1));
        scene.toggle_selected(key(2));
        scene.fit_selected([800, 600]);
        assert_near(scene.camera.target, [1.0; 3]);

        scene.set_visible(key(2), false).unwrap();
        scene.fit_selected([800, 600]);
        assert_near(scene.camera.target, [0.0; 3]);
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
            (Scene::back, [0.0, 1.0, 0.0], DVec3::Z),
            (Scene::left, [-1.0, 0.0, 0.0], DVec3::Z),
            (Scene::bottom, [0.0, 0.0, -1.0], DVec3::NEG_Y),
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

    #[test]
    fn pivot_edit_keeps_points_in_place() {
        let mut transform = Transform::identity(DVec3::new(1.0, 2.0, 3.0));
        transform.translation = DVec3::new(4.0, -5.0, 6.0);
        transform.rotation = rotation_from_degrees(DVec3::new(30.0, -20.0, 75.0));
        let offset = DVec3::splat(100.0);
        let moved = move_pivot(transform, DVec3::new(-7.0, 8.0, 0.5));
        assert_eq!(moved.pivot, DVec3::new(-7.0, 8.0, 0.5));
        for local in [DVec3::ZERO, DVec3::new(3.0, -1.0, 9.0)] {
            assert!(moved
                .local_to_world(local, offset)
                .abs_diff_eq(transform.local_to_world(local, offset), 1e-9));
        }
    }

    #[test]
    fn ppm_text_signs_and_groups() {
        assert_eq!(ppm_text(1.0127), "+12,700 ppm");
        assert_eq!(ppm_text(0.98), "\u{2212}20,000 ppm");
        assert_eq!(ppm_text(1.0), "0 ppm");
    }

    #[test]
    fn move_pivot_keeps_points_with_scale() {
        let mut transform = Transform::identity(DVec3::new(1.0, 2.0, 3.0));
        transform.translation = DVec3::new(4.0, -5.0, 6.0);
        transform.rotation = rotation_from_degrees(DVec3::new(30.0, -20.0, 75.0));
        transform.scale = 1.25;
        let offset = DVec3::splat(100.0);
        let moved = move_pivot(transform, DVec3::new(-7.0, 8.0, 0.5));
        for local in [DVec3::ZERO, DVec3::new(3.0, -1.0, 9.0), DVec3::splat(-4.0)] {
            assert!(moved
                .local_to_world(local, offset)
                .abs_diff_eq(transform.local_to_world(local, offset), 1e-9));
        }
    }

    #[test]
    fn plane_tolerance_is_world_on_a_scaled_cloud() {
        let mut scene = two_cloud_scene();
        let mut transform = scene.clouds[1].view.transform;
        transform.scale = 2.0;
        scene.set_transform(key(2), transform).unwrap();
        let cloud = &scene.clouds[1];
        let picks = [
            DVec3::new(0.0, 0.0, 1.5),
            DVec3::new(1.0, 0.0, 1.5),
            DVec3::new(0.0, 1.0, 1.5),
        ];
        let plane = super::plane_in_cloud(cloud, picks, 0.1).unwrap();
        assert_eq!(plane.tolerance, 0.05);
        let offset = DVec3::from_array(cloud.metadata.offset);
        let local = cloud
            .view
            .transform
            .world_to_local(DVec3::new(0.5, 0.5, 1.5), offset);
        let distance =
            (local - DVec3::from_array(plane.point)).dot(DVec3::from_array(plane.normal));
        assert!(distance.abs() < 1e-9, "{distance}");
    }

    #[test]
    fn scale_undoes_redoes_and_resets() {
        let mut scene = two_cloud_scene();
        let mut transform = scene.clouds[0].view.transform;
        transform.scale = 1.5;
        scene.set_transform(key(1), transform).unwrap();
        assert_eq!(scene.clouds[0].view.transform.scale, 1.5);
        assert!(scene.undo());
        assert_eq!(scene.clouds[0].view.transform.scale, 1.0);
        assert!(scene.redo());
        assert_eq!(scene.clouds[0].view.transform.scale, 1.5);
        scene.reset_transform(key(1)).unwrap();
        assert_eq!(scene.clouds[0].view.transform.scale, 1.0);
    }

    #[test]
    fn rotation_turns_points_around_nonzero_pivot() {
        let mut scene = two_cloud_scene();
        let mut transform = Transform::identity(DVec3::new(1.0, 0.0, 0.0));
        transform.rotation = rotation_from_degrees(DVec3::new(0.0, 0.0, 90.0));
        scene.set_transform(key(1), transform).unwrap();

        let cloud = &scene.clouds[0];
        let offset = DVec3::splat(-1.0);
        assert_near(pivot_world(cloud), [0.0, -1.0, -1.0]);
        assert_near(
            cloud
                .view
                .transform
                .local_to_world(DVec3::new(2.0, 0.0, 0.0), offset),
            [0.0, 0.0, -1.0],
        );
        assert_near(
            rotation_degrees(cloud.view.transform.rotation),
            [0.0, 0.0, 90.0],
        );
    }

    #[test]
    fn clip_box_is_local_and_follows_translation_and_rotation() {
        let mut scene = two_cloud_scene();
        let clip = default_clip(&scene.clouds[1].metadata);
        assert_eq!(clip.bounds.min, [0.0; 3]);
        assert_eq!(clip.bounds.max, [2.0; 3]);
        assert!(clip.keep_inside);
        scene.set_clip(key(2), Some(clip)).unwrap();
        let mut transform = Transform::identity(DVec3::ZERO);
        transform.translation = DVec3::new(10.0, 0.0, 0.0);
        transform.rotation = DQuat::from_rotation_z(f64::to_radians(90.0));
        scene.set_transform(key(2), transform).unwrap();

        let edges = clip_edges(&scene.clouds[1]);
        assert_eq!(edges.len(), 12);
        let corners = edges.iter().flatten().copied().collect::<Vec<_>>();
        // Local corner (2, 0, 0) rotates onto +Y, then shifts by offset and +X.
        assert!(corners
            .iter()
            .any(|corner| corner.abs_diff_eq(DVec3::new(11.0, 3.0, 1.0), 1e-9)));
        let world = DVec3::new(10.5, 1.5, 1.5);
        let local = scene.clouds[1]
            .view
            .transform
            .world_to_local(world, DVec3::ONE);
        assert!(clip.bounds.contains(local.to_array()), "{local:?}");

        scene.camera.target = pivot_world(&scene.clouds[1]);
        let target = scene.camera.target;
        let [center, _] = project_segment(&scene.camera, [800, 600], target, target).unwrap();
        assert!(
            center.abs_diff_eq(glam::DVec2::new(400.0, 300.0), 1e-6),
            "{center:?}"
        );
        let behind = scene.camera.origin() * 2.0 - target;
        assert!(project_segment(&scene.camera, [800, 600], behind, behind).is_none());
        let [_, near] = project_segment(&scene.camera, [800, 600], target, behind).unwrap();
        assert!(near.is_finite());
        let size = glam::DVec2::new(800.0, 600.0);
        let side = scene.camera.target + DVec3::X * 1e9;
        let [start, end] = project_segment(&scene.camera, [800, 600], target, side).unwrap();
        for pixel in [start, end] {
            assert!(
                pixel.cmpge(glam::DVec2::ZERO).all() && pixel.cmple(size).all(),
                "{pixel:?}"
            );
        }
    }

    #[test]
    fn invalid_numeric_edits_leave_state_unchanged() {
        let mut scene = two_cloud_scene();
        let original = scene.clouds[0].view.transform;
        let mut invalid = Vec::new();
        for (translation, pivot) in [
            (DVec3::new(f64::NAN, 0.0, 0.0), original.pivot),
            (DVec3::ZERO, DVec3::new(0.0, f64::INFINITY, 0.0)),
        ] {
            invalid.push(Transform {
                translation,
                pivot,
                ..original
            });
        }
        for rotation in [
            DQuat::from_xyzw(0.0, 0.0, 0.0, 0.0),
            DQuat::from_xyzw(0.0, 0.0, 0.0, 2.0),
            DQuat::from_xyzw(f64::NAN, 0.0, 0.0, 1.0),
        ] {
            invalid.push(Transform {
                rotation,
                ..original
            });
        }
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            invalid.push(Transform { scale, ..original });
        }
        for transform in invalid {
            assert!(scene.set_transform(key(1), transform).is_err());
            assert!(scene.preview_transform(key(1), transform).is_err());
        }
        let local = cirrus_core::Aabb::new([0.0; 3], [1.0; 3]);
        for bounds in [
            cirrus_core::Aabb::new([1.0, 0.0, 0.0], [0.0, 1.0, 1.0]),
            cirrus_core::Aabb::new([f64::NAN, 0.0, 0.0], [1.0; 3]),
        ] {
            let clip = Some(ClipBox {
                yaw: 0.0,
                active: true,
                shown: true,
                bounds,
                keep_inside: true,
                fade: 1.0,
            });
            assert!(scene.set_clip(key(1), clip).is_err());
        }
        assert!(scene
            .set_clip(
                key(9),
                Some(ClipBox {
                    yaw: 0.0,
                    active: true,
                    shown: true,
                    bounds: local,
                    keep_inside: true,
                    fade: 1.0,
                })
            )
            .is_err());
        assert_eq!(scene.clouds[0].view.transform, original);
        assert_eq!(scene.clouds[0].view.clip, None);
        assert!(!scene.is_dirty());
        assert!(!scene.undo());

        let nearly_unit = Transform {
            rotation: DQuat::from_xyzw(0.0, 0.0, 0.0, 1.0 + 5e-7),
            ..original
        };
        scene.set_transform(key(1), nearly_unit).unwrap();
        assert_eq!(scene.clouds[0].view.transform.rotation, DQuat::IDENTITY);
    }

    #[test]
    fn undo_redo_restore_scene_state() {
        let mut scene = two_cloud_scene();
        let original = scene.clouds[0].view.transform;
        let mut moved = original;
        moved.translation = DVec3::new(1.0, 2.0, 3.0);
        moved.pivot = DVec3::new(5.0, 5.0, 5.0);
        let clip = Some(default_clip(&scene.clouds[0].metadata));

        scene.set_transform(key(1), moved).unwrap();
        scene.set_clip(key(1), clip).unwrap();
        assert!(scene.is_dirty());
        assert!(scene.undo());
        assert_eq!(scene.clouds[0].view.clip, None);
        assert!(scene.undo());
        assert_eq!(scene.clouds[0].view.transform, original);
        assert!(!scene.undo());
        assert!(scene.redo());
        assert_eq!(scene.clouds[0].view.transform, moved);
        assert!(scene.redo());
        assert_eq!(scene.clouds[0].view.clip, clip);
        assert!(!scene.redo());

        scene.reset_transform(key(1)).unwrap();
        assert_eq!(
            scene.clouds[0].view.transform,
            Transform::identity(DVec3::ONE)
        );
        scene.reset_clip(key(1)).unwrap();
        assert_eq!(scene.clouds[0].view.clip, None);
        assert!(scene.undo() && scene.undo());
        assert_eq!(scene.clouds[0].view.transform, moved);

        let revision = scene.revision;
        scene.set_transform(key(1), moved).unwrap();
        scene.set_visible(key(1), true).unwrap();
        assert_eq!(scene.revision, revision, "no-op edits are not changes");
        scene.set_visible(key(1), false).unwrap();
        assert_eq!(scene.revision, revision + 1);
        scene.saved_revision = scene.revision;
        assert!(!scene.is_dirty());

        scene.remove_cloud(key(1));
        assert!(scene.is_dirty());
        assert!(!scene.undo(), "closed cloud history is dropped");
    }

    #[test]
    fn previews_commit_one_command_and_cancel_restores() {
        let mut scene = two_cloud_scene();
        let original = scene.clouds[0].view.transform;
        let mut moved = original;
        for x in 1..=5 {
            moved.translation.x = f64::from(x);
            scene.preview_transform(key(1), moved).unwrap();
        }
        assert!(!scene.is_dirty(), "previews do not count until committed");
        scene.commit_preview();
        assert_eq!(scene.revision, 1);
        assert!(scene.undo());
        assert_eq!(scene.clouds[0].view.transform, original);
        assert!(!scene.undo(), "drag committed exactly one command");

        scene
            .preview_clip(key(1), Some(default_clip(&scene.clouds[0].metadata)))
            .unwrap();
        scene.cancel_preview();
        assert_eq!(scene.clouds[0].view.clip, None);
        scene.commit_preview();
        assert!(scene.redo(), "cancelled preview keeps redo");
        assert_eq!(scene.clouds[0].view.transform, moved);
    }

    fn sources(scene: &Scene, cloud: u64) -> Vec<StepSource> {
        scene.steps(cloud).iter().map(|step| step.source).collect()
    }

    fn translated(scene: &Scene, index: usize, x: f64) -> Transform {
        let mut transform = scene.clouds[index].view.transform;
        transform.translation = DVec3::new(x, 0.0, 0.0);
        transform
    }

    #[test]
    fn history_follows_undo_and_revert() {
        let mut scene = two_cloud_scene();
        let identity = scene.clouds[1].view.transform;
        let t1 = translated(&scene, 1, 1.0);
        let t2 = translated(&scene, 1, 2.0);
        scene.set_transform(key(2), t1).unwrap();
        assert_eq!(
            sources(&scene, 2),
            [StepSource::Initial, StepSource::Transform]
        );
        assert_eq!(Transform::from(&scene.steps(2)[0].transform), identity);
        scene
            .set_transform_as(key(2), t2, StepSource::Pairs, Some(0.004))
            .unwrap();
        assert_eq!(scene.steps(2).len(), 3);
        assert_eq!(scene.steps(2)[2].rms, Some(0.004));
        assert!(scene.steps(1).is_empty());

        assert_eq!(scene.revert_transform(key(2), 1), Ok(true));
        assert_eq!(scene.clouds[1].view.transform, t1);
        assert_eq!(scene.steps(2).len(), 2);
        assert_eq!(scene.revert_transform(key(2), 1), Ok(false));

        assert!(scene.undo());
        assert_eq!(scene.clouds[1].view.transform, t2);
        assert_eq!(
            sources(&scene, 2),
            [
                StepSource::Initial,
                StepSource::Transform,
                StepSource::Pairs
            ]
        );
        assert!(scene.redo());
        assert_eq!(scene.steps(2).len(), 2);
        assert!(scene.undo() && scene.undo());
        assert_eq!(
            sources(&scene, 2),
            [StepSource::Initial, StepSource::Transform]
        );
        assert!(scene.undo());
        assert!(scene.steps(2).is_empty());
        assert_eq!(scene.clouds[1].view.transform, identity);
    }

    #[test]
    fn pivot_moves_and_unchanged_commits_add_no_step() {
        let mut scene = two_cloud_scene();
        scene
            .set_transform(key(2), translated(&scene, 1, 1.0))
            .unwrap();
        let count = scene.steps(2).len();
        let current = scene.clouds[1].view.transform;
        scene
            .set_transform(key(2), move_pivot(current, DVec3::new(4.0, 5.0, 6.0)))
            .unwrap();
        assert_eq!(scene.steps(2).len(), count);
        let current = scene.clouds[1].view.transform;
        scene.set_transform(key(2), current).unwrap();
        assert_eq!(scene.steps(2).len(), count);
    }

    #[test]
    fn reset_records_a_reset_step() {
        let mut scene = two_cloud_scene();
        scene
            .set_transform(key(2), translated(&scene, 1, 1.0))
            .unwrap();
        scene.reset_transform(key(2)).unwrap();
        assert_eq!(scene.steps(2).last().unwrap().source, StepSource::Reset);
    }

    fn assert_history_matches(scene: &Scene) {
        let cloud = &scene.clouds[1];
        let offset = cloud.metadata.offset;
        let want = cloud_matrix(&cloud.view.transform, offset);
        let Some(last) = scene.steps(2).last().copied() else {
            // No steps: the cloud never moved.
            assert!(
                want.abs_diff_eq(glam::DMat4::IDENTITY, 1e-9),
                "no steps but moved"
            );
            return;
        };
        let got = cloud_matrix(&Transform::from(&last.transform), offset);
        assert!(
            want.abs_diff_eq(got, 1e-9),
            "history {got} differs from the cloud {want}"
        );
    }

    #[test]
    fn history_matches_the_cloud_through_undo_and_save() {
        let mut scene = two_cloud_scene();
        scene
            .set_transform(key(2), translated(&scene, 1, 1.0))
            .unwrap();
        assert_history_matches(&scene);
        let mut t = translated(&scene, 1, 2.0);
        t.rotation = rotation_from_degrees(DVec3::new(0.0, 0.0, 30.0));
        scene
            .set_transform_as(key(2), t, StepSource::Pairs, Some(0.002))
            .unwrap();
        assert_history_matches(&scene);
        for degrees in [10.0, 20.0, 45.0] {
            let mut t = scene.clouds[1].view.transform;
            t.rotation = rotation_from_degrees(DVec3::new(degrees, 0.0, 0.0));
            scene.preview_transform(key(2), t).unwrap();
        }
        scene.commit_preview();
        assert_history_matches(&scene);
        assert_eq!(scene.revert_transform(key(2), 1), Ok(true));
        assert_history_matches(&scene);
        assert!(scene.undo());
        assert_history_matches(&scene);
        assert!(scene.redo());
        assert_history_matches(&scene);
        scene.reset_transform(key(2)).unwrap();
        assert_history_matches(&scene);
        assert!(scene.undo());
        assert_history_matches(&scene);
        assert!(scene.undo());
        assert_history_matches(&scene);

        let file = crate::scene_file::snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        let json = serde_json::to_string(&file).unwrap();
        let file: crate::scene_file::SceneFileV1 = serde_json::from_str(&json).unwrap();
        let opened = crate::scene_file::scene_from_file(&file);
        assert!(!scene.transform_steps.is_empty());
        assert_eq!(opened.transform_steps, scene.transform_steps);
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
    fn only_a_single_las_or_laz_source_rebuilds_from_las() {
        assert!(rebuilds_from_las(&[recorded("C:/data/a.las")]));
        assert!(rebuilds_from_las(&[recorded("C:/data/a.LAZ")]));
        assert!(!rebuilds_from_las(&[recorded("C:/data/a.ply")]));
        assert!(!rebuilds_from_las(&[recorded("a.las"), recorded("b.las")]));
        assert!(!rebuilds_from_las(&[]));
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

    /// Clouds 1 and 2 in folder F inside folder G; returns G.
    fn foldered() -> (Scene, FolderId) {
        let mut scene = two_cloud_scene();
        let f = scene.tree.new_folder("F", &[1, 2]);
        let g = scene.tree.new_folder("G", &[]);
        scene
            .tree
            .move_node(NodeRef::Folder(f), DropAt::Into(g))
            .unwrap();
        (scene, g)
    }

    #[test]
    fn folder_off_hides_descendants_and_on_restores_own_eyes() {
        let (mut scene, g) = foldered();
        scene.set_visible(key(1), false).unwrap();
        scene.tree.folder_mut(g).unwrap().visible = false;
        assert!(scene.tree.hidden_by_folder(1) && scene.tree.hidden_by_folder(2));
        assert!(!scene.shown(&scene.clouds[0]) && !scene.shown(&scene.clouds[1]));
        // The row eye keeps the cloud's own state.
        assert!(scene.clouds[1].view.visible);
        scene.tree.folder_mut(g).unwrap().visible = true;
        assert!(!scene.shown(&scene.clouds[0]));
        assert!(scene.shown(&scene.clouds[1]));
    }

    #[test]
    fn select_folder_selects_descendants_and_toggles_as_a_group() {
        let (mut scene, g) = foldered();
        scene.clouds.push(cloud(3, 0.0, 1.0, Vec::new()));
        scene.tree.insert(3);
        let group: Vec<_> = scene.tree.clouds_in(g).into_iter().map(key).collect();
        scene.select_clouds(&group, false);
        assert_eq!(scene.selected_clouds, [key(1), key(2)]);
        scene.select_clouds(&[key(3)], true);
        assert_eq!(scene.selected_clouds, [key(1), key(2), key(3)]);
        scene.select_clouds(&group, true);
        assert_eq!(scene.selected_clouds, [key(3)]);
        scene.selected_clouds = vec![key(2)];
        scene.select_clouds(&group, true);
        assert_eq!(scene.selected_clouds, [key(2), key(1)]);
        scene.select_clouds(&[key(3)], false);
        assert_eq!(scene.selected_clouds, [key(3)]);
    }

    #[test]
    fn folder_hidden_cloud_is_not_fitted_or_drawn() {
        let mut scene = two_cloud_scene();
        let f = scene.tree.new_folder("F", &[2]);
        scene.tree.folder_mut(f).unwrap().visible = false;
        scene.selected_clouds = vec![key(1), key(2)];
        scene.fit_selected([100, 100]);
        let mut alone = two_cloud_scene();
        alone.selected_clouds = vec![key(1)];
        alone.fit_selected([100, 100]);
        assert_eq!(scene.camera.target, alone.camera.target);
        assert_eq!(scene.camera.distance, alone.camera.distance);
        let views = scene.cloud_views();
        assert!(views[0].visible && !views[1].visible);
    }

    #[test]
    fn closing_a_cloud_drops_a_polyline_through_it() {
        use crate::measurements::{endpoint, MeasureKind, Measurement};
        let mut scene = two_cloud_scene();
        let at = |scene: &Scene, i: usize| {
            endpoint(
                scene,
                &cirrus_render::PointRef {
                    cloud: scene.clouds[i].key,
                    node_name: "r0".to_owned(),
                    record_index: 0,
                    local_position: DVec3::ZERO,
                },
            )
            .unwrap()
        };
        let points = vec![at(&scene, 0), at(&scene, 1), at(&scene, 0)];
        scene.add_measurement(Measurement {
            id: 0,
            kind: MeasureKind::Polyline,
            points,
        });
        scene.remove_cloud(scene.clouds[1].key);
        assert!(scene.measurements.is_empty());
    }

    #[test]
    fn remove_folder_keeps_selection() {
        let (mut scene, g) = foldered();
        let group: Vec<_> = scene.tree.clouds_in(g).into_iter().map(key).collect();
        scene.select_clouds(&group, false);
        scene.tree.remove_folder(g);
        assert_eq!(scene.selected_clouds, [key(1), key(2)]);
        assert_eq!(scene.tree.order(), [1, 2]);
    }

    #[test]
    fn adding_and_removing_clouds_keeps_the_tree_in_step() {
        let mut scene = two_cloud_scene();
        scene.add_cloud(cloud(7, 0.0, 1.0, Vec::new())).unwrap();
        assert_eq!(scene.tree.order(), [1, 2, 3]);
        scene.remove_cloud(key(1));
        assert_eq!(scene.tree.order(), [2, 3]);
        assert_eq!(CloudTree::default().order(), Vec::<u64>::new());
    }

    fn bx(n: f64) -> ClipBox {
        ClipBox {
            bounds: cirrus_core::Aabb::new([0.0; 3], [n; 3]),
            yaw: 0.0,
            keep_inside: true,
            active: true,
            shown: true,
            fade: 1.0,
        }
    }

    #[test]
    fn discard_draft_restores_the_box_and_the_clean_state() {
        let mut scene = two_cloud_scene();
        scene.saved_revision = scene.revision;
        scene.begin_draft();
        scene.set_box(ClipTarget::Scene, Some(bx(1.0))).unwrap();
        scene.set_box(ClipTarget::Scene, Some(bx(2.0))).unwrap();
        scene.undo();
        scene.redo();
        scene.discard_draft();
        assert_eq!(scene.scene_clip, None);
        assert!(!scene.is_dirty());
        assert!(!scene.history.can_undo());
    }

    #[test]
    fn outside_changes_keep_the_scene_dirty_after_a_discard() {
        let mut scene = two_cloud_scene();
        scene.begin_draft();
        scene.set_box(ClipTarget::Scene, Some(bx(1.0))).unwrap();
        scene.mark_dirty();
        scene.discard_draft();
        assert_eq!(scene.scene_clip, None);
        assert!(scene.is_dirty());
    }

    #[test]
    fn a_long_draft_discards_exactly() {
        let mut scene = two_cloud_scene();
        scene.set_box(ClipTarget::Scene, Some(bx(0.5))).unwrap();
        scene.begin_draft();
        for i in 1..=140 {
            scene
                .set_box(ClipTarget::Scene, Some(bx(i as f64)))
                .unwrap();
        }
        scene.discard_draft();
        assert_eq!(scene.scene_clip, Some(bx(0.5)));
        assert_eq!(scene.history.undo_len(), 1);
    }

    #[test]
    fn save_draft_leaves_one_undo_step() {
        let mut scene = two_cloud_scene();
        scene.begin_draft();
        for i in 1..=3 {
            scene
                .set_box(ClipTarget::Scene, Some(bx(i as f64)))
                .unwrap();
        }
        scene.save_draft();
        assert_eq!(scene.history.undo_len(), 1);
        assert!(scene.undo());
        assert_eq!(scene.scene_clip, None);
        assert!(scene.redo());
        assert_eq!(scene.scene_clip, Some(bx(3.0)));
    }

    #[test]
    fn save_with_no_steps_pushes_nothing() {
        let mut scene = two_cloud_scene();
        scene.set_box(ClipTarget::Scene, Some(bx(0.5))).unwrap();
        scene.begin_draft();
        scene.save_draft();
        assert_eq!(scene.history.undo_len(), 1);
    }

    #[test]
    fn discard_cancels_a_pending_preview() {
        let mut scene = two_cloud_scene();
        scene.begin_draft();
        scene.preview_box(ClipTarget::Scene, Some(bx(1.0))).unwrap();
        scene.discard_draft();
        assert_eq!(scene.scene_clip, None);
        assert_eq!(scene.history.undo_len(), 0);
    }
}
