//! Saved camera views: what a view stores, and capturing and applying one.
//! A view holds everything a path frame needs to look the same as the
//! viewport did when it was saved.

use serde::{Deserialize, Serialize};

use nebula_render::{Camera, ClipBox, ColorMode};

use crate::analysis::{is_stored, stored_fields, Analysis, Shown, HAG_FIELD};
use crate::cloud_tree::{FolderId, TreeNode};
use crate::looks::LookDto;
use crate::scene::{color_availability, color_supported, CloudState, Scene};
use crate::scene_file::{CameraDto, ClipDto, ColorDto};

fn default_step() -> f32 {
    3.0
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ViewDto {
    pub name: String,
    pub camera: CameraDto,
    pub clouds: Vec<ViewCloudDto>,
    pub scene_clip: Option<ClipDto>,
    /// (folder id, visible)
    pub folders: Vec<(u64, bool)>,
    pub classes: Vec<ViewClassDto>,
    pub look: LookDto,
    /// Seconds spent travelling into this view; unused on the first.
    #[serde(default = "default_step")]
    pub step_s: f32,
    /// Seconds the camera rests on this view.
    #[serde(default)]
    pub hold_s: f32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ViewCloudDto {
    pub id: u64,
    pub visible: bool,
    pub color: ColorDto,
    pub point_size: f32,
    pub clip: Option<ClipDto>,
    /// The shown scalar field and its display; absent in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scalar: Option<Shown>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ViewClassDto {
    pub index: u32,
    pub color: [u8; 3],
    pub visible: bool,
}

/// Camera path settings.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PathDto {
    /// 24, 30 or 60.
    pub fps: u32,
}

impl Default for PathDto {
    fn default() -> Self {
        Self { fps: 30 }
    }
}

/// The scene's saved views and path settings, edited as one undo step.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewsState {
    pub views: Vec<ViewDto>,
    pub path: PathDto,
}

fn folders(nodes: &[TreeNode], out: &mut Vec<(u64, bool)>) {
    for node in nodes {
        if let TreeNode::Folder(folder) = node {
            out.push((folder.id.0, folder.visible));
            folders(&folder.children, out);
        }
    }
}

pub fn capture_view(scene: &Scene, look: &LookDto, name: &str) -> ViewDto {
    let mut folder_states = Vec::new();
    folders(&scene.tree.roots, &mut folder_states);
    ViewDto {
        name: name.to_owned(),
        camera: CameraDto::from(&scene.camera),
        clouds: scene
            .clouds
            .iter()
            .map(|cloud| ViewCloudDto {
                id: cloud.persistent_cloud_id,
                visible: cloud.view.visible,
                color: cloud.view.color.into(),
                point_size: cloud.view.point_size,
                clip: cloud.view.clip.as_ref().map(ClipDto::from),
                scalar: scene
                    .analysis
                    .shown
                    .get(&cloud.persistent_cloud_id)
                    .copied(),
            })
            .collect(),
        scene_clip: scene.scene_clip.as_ref().map(ClipDto::from),
        folders: folder_states,
        classes: scene
            .classes
            .entries()
            .filter(|entry| !entry.highlight)
            .map(|entry| ViewClassDto {
                index: entry.index,
                color: entry.color,
                visible: entry.visible,
            })
            .collect(),
        look: look.clone(),
        step_s: default_step(),
        hold_s: 0.0,
    }
}

/// A saved scalar display can be shown again: its field is still in the
/// scene, or it is height above ground and there is a ground model.
fn field_exists(analysis: &Analysis, shown: &Shown, ground: bool, cloud: &CloudState) -> bool {
    if shown.field == HAG_FIELD {
        ground
    } else if is_stored(shown.field) {
        stored_fields(cloud).iter().any(|f| f.0 == shown.field)
    } else {
        analysis.fields.iter().any(|f| f.id == shown.field)
    }
}

/// Writes camera, cloud states, scene clip, folder and class visibility and
/// colours into `scene`; returns the view's look for the caller to adopt.
/// Clouds, folders and classes the view does not know are left as they are.
pub fn apply_view(scene: &mut Scene, view: &ViewDto) -> LookDto {
    let ground = scene.ground.is_some();
    scene.camera = Camera::from(&view.camera);
    scene.scene_clip = view.scene_clip.as_ref().map(ClipBox::from);
    for saved in &view.clouds {
        let Some(cloud) = scene
            .clouds
            .iter_mut()
            .find(|cloud| cloud.persistent_cloud_id == saved.id)
        else {
            continue;
        };
        let available = color_availability(&cloud.metadata.attributes);
        let color = ColorMode::from(saved.color);
        if let Some(shown) = saved
            .scalar
            .filter(|s| field_exists(&scene.analysis, s, ground, cloud))
        {
            cloud.view.color = shown.color();
            scene.analysis.shown.insert(saved.id, shown);
        } else if color_supported(color, available.rgb, available.intensity) {
            cloud.view.color = color;
            scene.analysis.shown.remove(&saved.id);
        }
        cloud.view.visible = saved.visible;
        cloud.view.point_size = saved.point_size;
        cloud.view.clip = saved.clip.as_ref().map(ClipBox::from);
    }
    for &(id, visible) in &view.folders {
        if let Some(folder) = scene.tree.folder_mut(FolderId(id)) {
            folder.visible = visible;
        }
    }
    for saved in &view.classes {
        if let Some(entry) = scene.classes.entry_mut(saved.index) {
            entry.color = saved.color;
            entry.visible = saved.visible;
        }
    }
    view.look.clone()
}

#[cfg(test)]
mod tests {
    use nebula_render::ColorMode;

    use crate::scene::tests::{cloud, two_cloud_scene};
    use crate::undo::EditCommand;

    use super::*;

    #[test]
    fn apply_view_ignores_unknown_ids_and_keeps_new_clouds() {
        let mut scene = two_cloud_scene();
        let view = capture_view(&scene, &LookDto::default(), "a");
        scene.clouds.retain(|c| c.persistent_cloud_id != 2);
        let mut c = cloud(3, 0.0, 1.0, Vec::new());
        c.view.color = ColorMode::Uniform([1.0, 0.0, 0.0]);
        scene.clouds.push(c);
        scene.clouds[0].view.point_size = 9.0;
        apply_view(&mut scene, &view);
        assert_eq!(scene.clouds[0].view.point_size, 2.0);
        assert_eq!(
            scene.clouds[1].view.color,
            ColorMode::Uniform([1.0, 0.0, 0.0])
        );
    }

    #[test]
    fn apply_view_drops_shown_field_for_non_scalar_color() {
        let mut scene = two_cloud_scene();
        let view = capture_view(&scene, &LookDto::default(), "a");
        scene.analysis.shown.insert(1, Shown::new(0, 0.0, 1.0));
        apply_view(&mut scene, &view);
        assert!(scene.analysis.shown.is_empty());
    }

    #[test]
    fn view_keeps_the_scalar_display() {
        use crate::test_support::{analysis_run, field_record};
        let mut scene = two_cloud_scene();
        let record = field_record(std::path::Path::new("f"), 0, &scene.clouds[0], 5);
        scene.add_run(analysis_run(0, 0), vec![record]);
        let field = scene.analysis.fields[0].id;
        let shown = Shown {
            ramp: nebula_render::ScalarRamp::Rainbow,
            hide_outside: true,
            ..Shown::new(field, -1.0, 2.0)
        };
        scene.analysis.shown.insert(1, shown);
        let view = capture_view(&scene, &LookDto::default(), "a");
        scene.clouds[0].view.color = ColorMode::Elevation;
        scene.analysis.shown.clear();
        apply_view(&mut scene, &view);
        assert_eq!(scene.analysis.shown[&1], shown);
        assert_eq!(scene.clouds[0].view.color, shown.color());

        // Older views have no `scalar`.
        let mut old = serde_json::to_value(&view).unwrap();
        old["clouds"][0].as_object_mut().unwrap().remove("scalar");
        let old: ViewDto = serde_json::from_value(old).unwrap();
        assert_eq!(old.clouds[0].scalar, None);
    }

    #[test]
    fn capture_then_apply_restores_folders_classes_and_scene_clip() {
        let mut scene = two_cloud_scene();
        scene.classes.register_histogram(&[1, 1, 1]);
        let folder = scene.tree.new_folder("F", &[1]);
        scene.scene_clip = Some(ClipBox::new(
            nebula_core::Aabb::new([0.0; 3], [1.0; 3]),
            true,
        ));
        let view = capture_view(&scene, &LookDto::default(), "a");
        let camera = scene.camera.clone();
        scene.tree.folder_mut(folder).unwrap().visible = false;
        scene.classes.entry_mut(2).unwrap().visible = false;
        scene.classes.entry_mut(2).unwrap().color = [1, 2, 3];
        scene.scene_clip = None;
        scene.camera.yaw += 1.0;
        apply_view(&mut scene, &view);
        assert!(scene.tree.folder(folder).unwrap().visible);
        let class = scene.classes.entries().find(|e| e.index == 2).unwrap();
        assert!(class.visible && class.color != [1, 2, 3]);
        assert!(scene.scene_clip.is_some());
        assert_eq!(scene.camera, camera);
    }

    #[test]
    fn views_edit_undoes_and_redoes() {
        let mut scene = two_cloud_scene();
        let before = scene.views.clone();
        let mut after = before.clone();
        after
            .views
            .push(capture_view(&scene, &LookDto::default(), "a"));
        scene.views = after.clone();
        scene.history.push(EditCommand::Views { before, after });
        assert!(scene.undo());
        assert!(scene.views.views.is_empty());
        assert!(scene.redo());
        assert_eq!(scene.views.views.len(), 1);
    }
}
