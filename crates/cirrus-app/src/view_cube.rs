use cirrus_render::Camera;
use eframe::egui;
use glam::{DVec3, Vec3Swizzles};

use crate::scene::Scene;

/// Points per face unit (half a face width): fits the cube in `VIEW_CUBE_SIZE`.
const SCALE: f32 = crate::theme::VIEW_CUBE_SIZE / (2.0 * 1.732_050_8);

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
            Self::Top => "TOP",
            Self::Bottom => "BTM",
            Self::Front => "FRONT",
            Self::Back => "BACK",
            Self::Left => "L",
            Self::Right => "R",
        }
    }

    /// The face's own right and up directions, as seen from its preset, so
    /// its label reads upright and unmirrored when the face is head-on.
    fn text_axes(self) -> (DVec3, DVec3) {
        match self {
            Self::Top => (DVec3::X, DVec3::Y),
            Self::Bottom => (DVec3::X, DVec3::NEG_Y),
            Self::Front => (DVec3::X, DVec3::Z),
            Self::Back => (DVec3::NEG_X, DVec3::Z),
            Self::Left => (DVec3::NEG_Y, DVec3::Z),
            Self::Right => (DVec3::Y, DVec3::Z),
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

/// Outer share of a face's half-width that picks its edge, and on two sides
/// its corner: the face reads as a 3 by 3 grid, as in CAD view cubes.
const EDGE_ZONE: f32 = 0.5;

/// Where a click on the cube looks from: a face, an edge or a corner, as the
/// sum of the outward normals of the faces it touches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubeView(pub DVec3);

impl CubeView {
    /// A face keeps its exact preset; an edge looks from 45° between its
    /// faces and a corner from the isometric direction.
    pub fn apply(self, scene: &mut Scene) {
        match Face::ALL.into_iter().find(|face| face.normal() == self.0) {
            Some(face) => face.apply(scene),
            None => {
                let eye = self.0.normalize();
                scene.camera.yaw = eye.y.atan2(eye.x);
                scene.camera.pitch = eye.z.asin();
            }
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
    let (eye, screen) = basis(camera);
    let project = |point: DVec3| center + screen(point) * scale;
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

/// The camera's eye direction and the orthographic map from a world vector
/// to its screen offset (y down) per world unit.
fn basis(camera: &Camera) -> (DVec3, impl Fn(DVec3) -> egui::Vec2) {
    let (sin_yaw, cos_yaw) = camera.yaw.sin_cos();
    let (sin_pitch, cos_pitch) = camera.pitch.sin_cos();
    let eye = DVec3::new(cos_pitch * cos_yaw, cos_pitch * sin_yaw, sin_pitch);
    let right = DVec3::new(-sin_yaw, cos_yaw, 0.0);
    let up = eye.cross(right);
    (eye, move |vector: DVec3| {
        egui::vec2(vector.dot(right) as f32, -vector.dot(up) as f32)
    })
}

/// `point` in the face's own coordinates, each -1 to 1 across the face. The
/// cube is drawn orthographically, so a face is a parallelogram.
fn face_coords(quad: &[egui::Pos2; 4], point: egui::Pos2) -> (f32, f32) {
    let center = quad[0] + (quad[2] - quad[0]) / 2.0;
    let (u, v) = ((quad[1] - quad[0]) / 2.0, (quad[3] - quad[0]) / 2.0);
    let d = point - center;
    let det = u.x * v.y - u.y * v.x;
    ((d.x * v.y - d.y * v.x) / det, (u.x * d.y - u.y * d.x) / det)
}

/// -1, 0 or 1: which third of a face a coordinate falls in.
fn zone(coord: f32) -> f64 {
    if coord > EDGE_ZONE {
        1.0
    } else if coord < -EDGE_ZONE {
        -1.0
    } else {
        0.0
    }
}

/// The visible face under `point`, with the zone of it under `point`.
fn hit_face(faces: &[FaceOutline], point: egui::Pos2) -> Option<(Face, [egui::Pos2; 4], f64, f64)> {
    faces
        .iter()
        .find(|(_, quad, _)| {
            let sides: [f32; 4] = std::array::from_fn(|index| {
                let (a, b) = (quad[index], quad[(index + 1) % 4]);
                (b - a).x * (point - a).y - (b - a).y * (point - a).x
            });
            sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0)
        })
        .map(|(face, quad, _)| {
            let (s, t) = face_coords(quad, point);
            (*face, *quad, zone(s), zone(t))
        })
}

/// The face, edge or corner under `point`, if any.
pub fn hit(faces: &[FaceOutline], point: egui::Pos2) -> Option<CubeView> {
    hit_face(faces, point).map(|(face, _, s, t)| {
        let normal = face.normal();
        CubeView(normal + normal.yzx() * s + normal.zxy() * t)
    })
}

/// The zone of `face`'s grid that `view` covers, if `view` touches `face`.
fn zone_on(view: CubeView, face: Face) -> Option<(f64, f64)> {
    let normal = face.normal();
    (view.0.dot(normal) > 0.5).then(|| (view.0.dot(normal.yzx()), view.0.dot(normal.zxy())))
}

/// The screen outline of zone (`s`, `t`) of a face's 3 by 3 grid.
fn zone_outline(quad: &[egui::Pos2; 4], s: f64, t: f64) -> Vec<egui::Pos2> {
    let center = quad[0] + (quad[2] - quad[0]) / 2.0;
    let (u, v) = ((quad[1] - quad[0]) / 2.0, (quad[3] - quad[0]) / 2.0);
    let span = |zone: f64| match zone {
        z if z > 0.0 => (EDGE_ZONE, 1.0),
        z if z < 0.0 => (-1.0, -EDGE_ZONE),
        _ => (-EDGE_ZONE, EDGE_ZONE),
    };
    let ((s0, s1), (t0, t1)) = (span(s), span(t));
    [(s0, t0), (s1, t0), (s1, t1), (s0, t1)]
        .map(|(a, b)| center + u * a + v * b)
        .to_vec()
}

/// The cube's square in the viewport's top-right corner.
pub fn rect(viewport: egui::Rect) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(
            viewport.right() - crate::theme::VIEW_CUBE_SIZE - crate::theme::VIEW_CUBE_INSET,
            viewport.top() + crate::theme::VIEW_CUBE_INSET,
        ),
        egui::Vec2::splat(crate::theme::VIEW_CUBE_SIZE),
    )
}

/// Paints the cube over the viewport's top-right corner and returns the face,
/// edge or corner under `click`, a viewport click position. The cube owns no input: drags
/// and clicks on its empty corners stay with the viewport.
pub fn show(
    ctx: &egui::Context,
    viewport: egui::Rect,
    camera: &Camera,
    click: Option<egui::Pos2>,
) -> Option<CubeView> {
    let rect = rect(viewport);
    let scale = SCALE;
    let faces = visible_faces(camera, rect.center(), scale);
    let hovered = ctx.pointer_hover_pos().and_then(|point| hit(&faces, point));
    if hovered.is_some() {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ctx
        .layer_painter(egui::LayerId::background())
        .with_clip_rect(viewport);
    let (_, screen) = basis(camera);
    for (face, quad, facing) in &faces {
        // Faces turned away from the eye are darker, so the cube reads as a
        // solid lit from the viewer.
        let fill = crate::theme::INK.lerp_to_gamma(crate::theme::INK_3, *facing as f32);
        painter.add(egui::Shape::convex_polygon(
            quad.to_vec(),
            fill,
            egui::Stroke::new(1.0_f32, crate::theme::INK),
        ));
        // The hovered face, edge or corner lights up on every visible face it
        // touches: an edge on two faces, a corner on three.
        if let Some((s, t)) = hovered.and_then(|view| zone_on(view, *face)) {
            painter.add(egui::Shape::convex_polygon(
                zone_outline(quad, s, t),
                crate::theme::ACCENT,
                egui::Stroke::NONE,
            ));
        }
        if *facing > 0.2 {
            let center = quad.iter().fold(egui::Vec2::ZERO, |sum, corner| {
                sum + corner.to_vec2() * 0.25
            });
            let (right, up) = face.text_axes();
            painter.add(label_on_face(
                &painter,
                face.label(),
                center.to_pos2(),
                screen(right) * scale,
                screen(up) * scale,
            ));
        }
    }
    click.and_then(|point| hit(&faces, point))
}

/// The face label as a mesh lying in the face's plane. `right` and `up` are
/// the screen offsets of one face unit (half the face width) along the
/// face's text axes; the label spans at most 80 % of the face width and is
/// never larger than 11 points head-on.
fn label_on_face(
    painter: &egui::Painter,
    label: &str,
    center: egui::Pos2,
    right: egui::Vec2,
    up: egui::Vec2,
) -> egui::Mesh {
    let galley = painter.layout_no_wrap(
        label.to_owned(),
        egui::FontId::new(11.0, egui::FontFamily::Name(crate::theme::SEMIBOLD.into())),
        crate::theme::viewport_text(),
    );
    let size = galley.size();
    // Face units per text point: 1 / face scale keeps 11 pt head-on.
    let unit = (1.0 / SCALE).min(1.6 / size.x);
    let [width, height] = painter.ctx().fonts(|fonts| fonts.font_image_size());
    let texel = egui::vec2(1.0 / width as f32, 1.0 / height as f32);
    let mut mesh = egui::Mesh::default();
    for row in &galley.rows {
        let offset = mesh.vertices.len() as u32;
        mesh.indices
            .extend(row.visuals.mesh.indices.iter().map(|index| index + offset));
        mesh.vertices
            .extend(row.visuals.mesh.vertices.iter().map(|vertex| {
                let local = row.pos.to_vec2() + vertex.pos.to_vec2() - size / 2.0;
                egui::epaint::Vertex {
                    pos: center + right * (local.x * unit) - up * (local.y * unit),
                    uv: (vertex.uv.to_vec2() * texel).to_pos2(),
                    color: vertex.color,
                }
            }));
    }
    mesh
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

    use cirrus_core::Aabb;
    use cirrus_render::{Camera, RenderLimits};
    use eframe::egui::pos2;

    use glam::DVec3;

    use super::{hit, visible_faces, CubeView, Face};
    use crate::scene::Scene;

    fn camera(yaw: f64, pitch: f64) -> Camera {
        Camera {
            yaw,
            pitch,
            ..Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0)
        }
    }

    #[test]
    fn face_labels_match_design() {
        // The design names five faces; BACK labels the sixth.
        let labels = Face::ALL.map(Face::label);
        assert_eq!(labels, ["TOP", "BTM", "FRONT", "BACK", "L", "R"]);
    }

    #[test]
    fn front_view_hits_only_the_front_face() {
        let faces = visible_faces(&camera(-FRAC_PI_2, 0.0), pos2(100.0, 100.0), 10.0);
        assert_eq!(faces.len(), 1);
        assert_eq!(
            hit(&faces, pos2(100.0, 100.0)),
            Some(CubeView(DVec3::NEG_Y))
        );
        // Near the face's corner the click picks the corner view.
        assert_eq!(
            hit(&faces, pos2(109.0, 91.0)),
            Some(CubeView(DVec3::new(1.0, -1.0, 1.0)))
        );
        assert_eq!(hit(&faces, pos2(112.0, 100.0)), None);
    }

    #[test]
    fn tilted_view_separates_top_from_front() {
        let faces = visible_faces(&camera(-FRAC_PI_2, FRAC_PI_4), pos2(0.0, 0.0), 10.0);
        let mut visible = faces.iter().map(|(face, _, _)| *face).collect::<Vec<_>>();
        visible.sort_by_key(|face| *face as u8);
        assert_eq!(visible, [Face::Top, Face::Front]);
        assert_eq!(hit(&faces, pos2(0.0, -8.0)), Some(CubeView(DVec3::Z)));
        assert_eq!(hit(&faces, pos2(0.0, 8.0)), Some(CubeView(DVec3::NEG_Y)));
        assert_eq!(hit(&faces, pos2(0.0, 20.0)), None);
        // Empty corners of the cube's square fall through to the viewport.
        assert_eq!(hit(&faces, pos2(17.0, -17.0)), None);
    }

    #[test]
    fn every_face_snaps_to_the_preset_viewing_it() {
        for face in Face::ALL {
            let mut scene = Scene {
                scene_clip: None,
                saved_boxes: Vec::new(),
                clouds: Vec::new(),
                camera: camera(1.0, 0.3),
                limits: RenderLimits::default(),
                selected_clouds: Vec::new(),
                history: Default::default(),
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
                tree: Default::default(),
                ground: None,
                shelved: Default::default(),
            };
            face.apply(&mut scene);
            let camera = &scene.camera;
            let eye = (camera.origin() - camera.target) / camera.distance;
            assert!(eye.abs_diff_eq(face.normal(), 1e-9), "{face:?}: {eye:?}");
            let faces = visible_faces(camera, pos2(0.0, 0.0), 10.0);
            assert_eq!(hit(&faces, pos2(0.0, 0.0)), Some(CubeView(face.normal())));
        }
    }

    #[test]
    fn corners_and_edges_pick_isometric_and_45_degree_views() {
        // Front view, cube of half-width 10 at the origin: the front face
        // spans -10..10; right is +X on screen and up is +Z (screen y down).
        let faces = visible_faces(&camera(-FRAC_PI_2, 0.0), pos2(0.0, 0.0), 10.0);
        let top_right = hit(&faces, pos2(9.0, -9.0)).unwrap();
        assert_eq!(top_right, CubeView(DVec3::new(1.0, -1.0, 1.0)));
        assert_eq!(
            hit(&faces, pos2(0.0, -9.0)),
            Some(CubeView(DVec3::new(0.0, -1.0, 1.0)))
        );
        assert_eq!(
            hit(&faces, pos2(-9.0, 0.0)),
            Some(CubeView(DVec3::new(-1.0, -1.0, 0.0)))
        );

        let mut scene = crate::scene::tests::two_cloud_scene();
        top_right.apply(&mut scene);
        let camera = &scene.camera;
        let eye = (camera.origin() - camera.target) / camera.distance;
        assert!(
            eye.abs_diff_eq(DVec3::new(1.0, -1.0, 1.0).normalize(), 1e-9),
            "{eye}"
        );
    }

    #[test]
    fn a_corner_lights_its_zone_on_all_three_faces() {
        use super::zone_on;
        let corner = CubeView(DVec3::new(1.0, -1.0, 1.0));
        let lit: Vec<_> = Face::ALL
            .into_iter()
            .filter_map(|face| zone_on(corner, face).map(|zone| (face, zone)))
            .collect();
        assert_eq!(lit.len(), 3, "{lit:?}");
        for (face, (s, t)) in lit {
            let normal = face.normal();
            let back =
                normal + glam::Vec3Swizzles::yzx(normal) * s + glam::Vec3Swizzles::zxy(normal) * t;
            assert_eq!(CubeView(back), corner, "{face:?}");
        }
        let edge = CubeView(DVec3::new(0.0, -1.0, 1.0));
        assert_eq!(
            Face::ALL
                .into_iter()
                .filter(|f| zone_on(edge, *f).is_some())
                .count(),
            2
        );
    }
}
