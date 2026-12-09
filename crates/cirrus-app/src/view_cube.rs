use cirrus_render::Camera;
use eframe::egui;
use glam::{DVec3, Vec3Swizzles};

use crate::scene::Scene;

const SIZE: f32 = 64.0;
const MARGIN: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
}

impl Face {
    const ALL: [Self; 6] = [
        Self::Top,
        Self::Bottom,
        Self::Front,
        Self::Back,
        Self::Left,
        Self::Right,
    ];

    /// Outward normal; the face's preset puts the eye on this side.
    fn normal(self) -> DVec3 {
        match self {
            Self::Top => DVec3::Z,
            Self::Bottom => DVec3::NEG_Z,
            Self::Front => DVec3::NEG_Y,
            Self::Back => DVec3::Y,
            Self::Left => DVec3::NEG_X,
            Self::Right => DVec3::X,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::Front => "Front",
            Self::Back => "Back",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    /// Snaps the camera to the preset that looks at this face.
    pub fn apply(self, scene: &mut Scene) {
        match self {
            Self::Top => scene.top(),
            Self::Bottom => scene.bottom(),
            Self::Front => scene.front(),
            Self::Back => scene.back(),
            Self::Left => scene.left(),
            Self::Right => scene.side(),
        }
    }
}

/// A face turned toward the camera: its screen outline and how squarely it
/// faces the eye (0 edge-on, 1 head-on).
type FaceOutline = (Face, [egui::Pos2; 4], f64);

/// Screen outlines of the cube faces turned toward the camera, for a cube
/// centered at `center` whose unit half-size spans `scale` points. Uses the
/// same yaw/pitch basis as `Camera`, drawn orthographically.
pub fn visible_faces(camera: &Camera, center: egui::Pos2, scale: f32) -> Vec<FaceOutline> {
    let (sin_yaw, cos_yaw) = camera.yaw.sin_cos();
    let (sin_pitch, cos_pitch) = camera.pitch.sin_cos();
    let eye = DVec3::new(cos_pitch * cos_yaw, cos_pitch * sin_yaw, sin_pitch);
    let right = DVec3::new(-sin_yaw, cos_yaw, 0.0);
    let up = eye.cross(right);
    let project =
        |point: DVec3| center + egui::vec2(point.dot(right) as f32, -point.dot(up) as f32) * scale;
    Face::ALL
        .into_iter()
        .map(|face| (face, face.normal().dot(eye)))
        .filter(|(_, facing)| *facing > 1e-3)
        .map(|(face, facing)| {
            let normal = face.normal();
            let (u, v) = (normal.yzx(), normal.zxy());
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(s, t)| project(normal + u * s + v * t));
            (face, corners, facing)
        })
        .collect()
}

/// The visible face under `point`, if any.
pub fn hit(faces: &[FaceOutline], point: egui::Pos2) -> Option<Face> {
    faces
        .iter()
        .find(|(_, quad, _)| {
            let sides: [f32; 4] = std::array::from_fn(|index| {
                let (a, b) = (quad[index], quad[(index + 1) % 4]);
                (b - a).x * (point - a).y - (b - a).y * (point - a).x
            });
            sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0)
        })
        .map(|(face, _, _)| *face)
}

/// Paints the cube in the viewport's top-right corner and returns the face
/// clicked this frame. Drags outside its rectangle never reach it.
pub fn show(ctx: &egui::Context, viewport: egui::Rect, camera: &Camera) -> Option<Face> {
    let origin = egui::pos2(viewport.right() - SIZE - MARGIN, viewport.top() + MARGIN);
    egui::Area::new(egui::Id::new("view_cube"))
        .fixed_pos(origin)
        .movable(false)
        .show(ctx, |ui| {
            let (rect, response) =
                ui.allocate_exact_size(egui::Vec2::splat(SIZE), egui::Sense::click());
            let faces = visible_faces(camera, rect.center(), SIZE / (2.0 * 3_f32.sqrt()));
            let hovered = response.hover_pos().and_then(|point| hit(&faces, point));
            let visuals = ui.visuals();
            for (face, quad, facing) in &faces {
                let fill = if hovered == Some(*face) {
                    visuals.selection.bg_fill
                } else {
                    visuals.widgets.inactive.weak_bg_fill
                };
                ui.painter().add(egui::Shape::convex_polygon(
                    quad.to_vec(),
                    fill,
                    visuals.widgets.noninteractive.bg_stroke,
                ));
                if *facing > 0.35 {
                    let center = quad.iter().fold(egui::Vec2::ZERO, |sum, corner| {
                        sum + corner.to_vec2() * 0.25
                    });
                    ui.painter().text(
                        center.to_pos2(),
                        egui::Align2::CENTER_CENTER,
                        face.label(),
                        egui::FontId::proportional(9.0),
                        visuals.strong_text_color(),
                    );
                }
            }
            let clicked = response.clicked();
            let point = response.interact_pointer_pos();
            response.on_hover_text("View cube: click a face to view it (1 front, 3 side, 7 top)");
            clicked
                .then(|| point.and_then(|point| hit(&faces, point)))
                .flatten()
        })
        .inner
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

    use cirrus_core::Aabb;
    use cirrus_render::{Camera, RenderLimits};
    use eframe::egui::pos2;

    use super::{hit, visible_faces, Face};
    use crate::scene::Scene;

    fn camera(yaw: f64, pitch: f64) -> Camera {
        Camera {
            yaw,
            pitch,
            ..Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0)
        }
    }

    #[test]
    fn front_view_hits_only_the_front_face() {
        let faces = visible_faces(&camera(-FRAC_PI_2, 0.0), pos2(100.0, 100.0), 10.0);
        assert_eq!(faces.len(), 1);
        assert_eq!(hit(&faces, pos2(100.0, 100.0)), Some(Face::Front));
        assert_eq!(hit(&faces, pos2(109.0, 91.0)), Some(Face::Front));
        assert_eq!(hit(&faces, pos2(112.0, 100.0)), None);
    }

    #[test]
    fn tilted_view_separates_top_from_front() {
        let faces = visible_faces(&camera(-FRAC_PI_2, FRAC_PI_4), pos2(0.0, 0.0), 10.0);
        let mut visible = faces.iter().map(|(face, _, _)| *face).collect::<Vec<_>>();
        visible.sort_by_key(|face| *face as u8);
        assert_eq!(visible, [Face::Top, Face::Front]);
        assert_eq!(hit(&faces, pos2(0.0, -8.0)), Some(Face::Top));
        assert_eq!(hit(&faces, pos2(0.0, 8.0)), Some(Face::Front));
        assert_eq!(hit(&faces, pos2(0.0, 20.0)), None);
    }

    #[test]
    fn every_face_snaps_to_the_preset_viewing_it() {
        for face in Face::ALL {
            let mut scene = Scene {
                clouds: Vec::new(),
                camera: camera(1.0, 0.3),
                limits: RenderLimits::default(),
                selected_cloud: None,
                history: Default::default(),
                preview: None,
                revision: 0,
                saved_revision: 0,
                measurements: Vec::new(),
            };
            face.apply(&mut scene);
            let camera = &scene.camera;
            let eye = (camera.origin() - camera.target) / camera.distance;
            assert!(eye.abs_diff_eq(face.normal(), 1e-9), "{face:?}: {eye:?}");
            let faces = visible_faces(camera, pos2(0.0, 0.0), 10.0);
            assert_eq!(hit(&faces, pos2(0.0, 0.0)), Some(face));
        }
    }
}
