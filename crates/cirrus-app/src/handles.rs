//! Transform handle geometry and drag math. Pure, so it is tested without a GPU.
//! Pixels are physical, origin top-left, as `scene::project_segment`.

use cirrus_render::{Camera, CloudKey, Transform};
use glam::{DQuat, DVec2, DVec3, DVec4};

use crate::scene::{pivot_world, project_segment, CloudState};
use crate::theme::{HANDLE_ARROW, HANDLE_RING};

pub const MOVE_SNAP: f64 = 0.1;
pub const ROTATE_SNAP_DEGREES: f64 = 5.0;

const RING_SEGMENTS: usize = 64;
const AXES: [DVec3; 3] = [DVec3::X, DVec3::Y, DVec3::Z];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransformMode {
    #[default]
    Move,
    Rotate,
}

/// Axis 0, 1, 2 = X, Y, Z.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Arrow(usize),
    Ring(usize),
}

/// The Transform tool's handle state, kept between frames.
#[derive(Default)]
pub struct HandleState {
    pub mode: TransformMode,
    pub hover: Option<Handle>,
    pub drag: Option<Drag>,
    /// Escape cancelled a drag whose button is still held.
    pub cancelled: bool,
    /// The open move and rotate dialog, while the Transform tool has clouds.
    pub session: Option<Session>,
}

pub struct Drag {
    pub handle: Handle,
    pub press: DVec2,
    /// The handles' centre when the drag began.
    pub center: DVec3,
    /// The session pose when the drag began.
    pub pose: Pose,
    /// Scene units for an arrow, radians for a ring.
    pub amount: f64,
}

/// A move and a rotation made in one session: the group turns by `rotation`
/// about the session centre, then moves by `translation`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub translation: DVec3,
    pub rotation: DQuat,
}

impl Pose {
    pub fn apply(self, start: Transform, offset: DVec3, center: DVec3) -> Transform {
        let turned = rotate_about(start, offset, center, self.rotation);
        Transform {
            translation: turned.translation + self.translation,
            ..turned
        }
    }
}

/// Drags and typed values preview a pose until Apply records it as one step.
pub struct Session {
    /// Each cloud's key, transform and offset when the session began.
    pub start: Vec<(CloudKey, Transform, DVec3)>,
    /// The group centre when the session began.
    pub center: DVec3,
    pub pose: Pose,
    /// The pose after the last finished drag or edit.
    pub settled: Pose,
    /// Settled poses to go back to, oldest first.
    pub undo: Vec<Pose>,
}

impl Session {
    pub fn new(start: Vec<(CloudKey, Transform, DVec3)>, center: DVec3) -> Self {
        Session {
            start,
            center,
            pose: Pose::default(),
            settled: Pose::default(),
            undo: Vec::new(),
        }
    }

    /// Each cloud's transform at the current pose.
    pub fn transforms(&self) -> Vec<(CloudKey, Transform)> {
        self.start
            .iter()
            .map(|&(key, start, offset)| (key, self.pose.apply(start, offset, self.center)))
            .collect()
    }

    /// Ends a drag or an edit: the pose before it becomes an undo step.
    pub fn settle(&mut self) {
        if self.pose != self.settled {
            self.undo.push(self.settled);
            self.settled = self.pose;
        }
    }

    /// Back to the pose before the last finished drag or edit.
    pub fn undo(&mut self) -> bool {
        let Some(pose) = self.undo.pop() else {
            return false;
        };
        self.pose = pose;
        self.settled = pose;
        true
    }

    pub fn changed(&self) -> bool {
        self.pose != Pose::default()
    }
}

/// What the viewport draws for the handles.
pub struct GizmoView {
    pub center: DVec3,
    pub mode: TransformMode,
    pub active: Option<Handle>,
    pub label: Option<String>,
    pub captured: bool,
}

/// Ray through `pixel` relative to the camera origin, with a unit direction.
fn ray_relative(camera: &Camera, viewport: [u32; 2], pixel: DVec2) -> (DVec3, DVec3) {
    let inverse = camera.view_projection(viewport).inverse();
    let ndc = DVec2::new(
        2.0 * pixel.x / f64::from(viewport[0]) - 1.0,
        1.0 - 2.0 * pixel.y / f64::from(viewport[1]),
    );
    let unproject = |depth: f64| {
        let point = inverse * DVec4::new(ndc.x, ndc.y, depth, 1.0);
        point.truncate() / point.w
    };
    let near = unproject(0.0);
    (near, (unproject(1.0) - near).normalize())
}

/// World origin and unit direction of the ray through `pixel`.
pub fn pixel_ray(camera: &Camera, viewport: [u32; 2], pixel: DVec2) -> (DVec3, DVec3) {
    let (origin, direction) = ray_relative(camera, viewport, pixel);
    (origin + camera.origin(), direction)
}

/// Pixel of `point` without clipping; `None` when it is behind the eye.
pub(crate) fn pixel_of(camera: &Camera, viewport: [u32; 2], point: DVec3) -> Option<DVec2> {
    let clip = camera.view_projection(viewport) * (point - camera.origin()).extend(1.0);
    let size = DVec2::new(f64::from(viewport[0]), f64::from(viewport[1]));
    (clip.w > 0.0).then(|| DVec2::new(clip.x / clip.w + 1.0, 1.0 - clip.y / clip.w) * 0.5 * size)
}

/// World units per pixel at `center`'s depth; NaN when `center` is behind the eye.
pub fn world_per_pixel(camera: &Camera, viewport: [u32; 2], center: DVec3) -> f64 {
    let Some(pixel) = pixel_of(camera, viewport, center) else {
        return f64::NAN;
    };
    let center = center - camera.origin();
    let closest = |pixel| {
        let (origin, direction) = ray_relative(camera, viewport, pixel);
        origin + direction * (center - origin).dot(direction)
    };
    (closest(pixel + DVec2::X) - closest(pixel)).length()
}

pub fn handle_lines(
    camera: &Camera,
    viewport: [u32; 2],
    center: DVec3,
    mode: TransformMode,
    pixels_per_point: f32,
) -> Vec<(Handle, Vec<DVec2>)> {
    let ppp = f64::from(pixels_per_point);
    let per_pixel = world_per_pixel(camera, viewport, center);
    if !per_pixel.is_finite() || per_pixel <= 0.0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for (axis, direction) in AXES.into_iter().enumerate() {
        match mode {
            TransformMode::Move => {
                let length = f64::from(HANDLE_ARROW) * ppp;
                let Some(line) = project_segment(
                    camera,
                    viewport,
                    center,
                    center + direction * length * per_pixel,
                ) else {
                    continue;
                };
                if line[0].distance(line[1]) >= 0.2 * length {
                    lines.push((Handle::Arrow(axis), line.to_vec()));
                }
            }
            TransformMode::Rotate => {
                let radius = f64::from(HANDLE_RING) * ppp * per_pixel;
                let (u, v) = (AXES[(axis + 1) % 3], AXES[(axis + 2) % 3]);
                // Visible runs only; the ring splits where it leaves the screen.
                let world = |step: usize| {
                    let angle = std::f64::consts::TAU * step as f64 / RING_SEGMENTS as f64;
                    center + (u * angle.cos() + v * angle.sin()) * radius
                };
                let mut run: Vec<DVec2> = Vec::new();
                for step in 0..RING_SEGMENTS {
                    let edge = project_segment(camera, viewport, world(step), world(step + 1));
                    let joined = edge.is_some_and(|[a, _]| {
                        run.last().is_some_and(|last| last.distance(a) < 1e-6)
                    });
                    if !joined && run.len() > 1 {
                        lines.push((Handle::Ring(axis), std::mem::take(&mut run)));
                    }
                    let Some([a, b]) = edge else {
                        run.clear();
                        continue;
                    };
                    if !joined {
                        run = vec![a];
                    }
                    run.push(b);
                }
                if run.len() > 1 {
                    lines.push((Handle::Ring(axis), run));
                }
            }
        }
    }
    lines
}

pub(crate) fn segment_distance(point: DVec2, [a, b]: [DVec2; 2]) -> f64 {
    let edge = b - a;
    let length = edge.length_squared();
    let t = if length > 0.0 {
        ((point - a).dot(edge) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    point.distance(a + edge * t)
}

/// The handle whose polyline is nearest to `pixel`, if within `radius`.
pub fn hit(lines: &[(Handle, Vec<DVec2>)], pixel: DVec2, radius: f64) -> Option<Handle> {
    lines
        .iter()
        .flat_map(|(handle, points)| {
            points
                .windows(2)
                .map(move |pair| (*handle, segment_distance(pixel, [pair[0], pair[1]])))
        })
        .filter(|(_, distance)| *distance <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(handle, _)| handle)
}

/// Axis parameter of the point of the line `center + s · axis` closest to the ray through `pixel`.
fn axis_parameter(
    camera: &Camera,
    viewport: [u32; 2],
    center: DVec3,
    axis: DVec3,
    pixel: DVec2,
) -> Option<f64> {
    let (origin, direction) = ray_relative(camera, viewport, pixel);
    if axis.cross(direction).length() < 1e-6 {
        return None;
    }
    let from_eye = center - camera.origin() - origin;
    let along = axis.dot(direction);
    Some((along * direction.dot(from_eye) - axis.dot(from_eye)) / (1.0 - along * along))
}

/// Distance moved along `axis` (scene units) when the cursor goes from `press` to `now`.
pub fn move_amount(
    camera: &Camera,
    viewport: [u32; 2],
    center: DVec3,
    axis: usize,
    press: DVec2,
    now: DVec2,
) -> Option<f64> {
    let parameter = |pixel| axis_parameter(camera, viewport, center, AXES[axis], pixel);
    Some(parameter(now)? - parameter(press)?)
}

/// Radians swept from `press` to `now` around `center`'s pixel, about the world axis
/// (right-handed, so the sign follows the axis, not the screen).
pub fn rotate_angle(
    camera: &Camera,
    viewport: [u32; 2],
    center: DVec3,
    axis: usize,
    press: DVec2,
    now: DVec2,
) -> Option<f64> {
    let pixel = pixel_of(camera, viewport, center)?;
    // Screen y points down; flip it so counter-clockwise is positive.
    let from_center = |p: DVec2| DVec2::new(p.x - pixel.x, pixel.y - p.y);
    let (from, to) = (from_center(press), from_center(now));
    if from.length() < 1.0 || to.length() < 1.0 {
        return None;
    }
    let angle = from.perp_dot(to).atan2(from.dot(to));
    let (_, toward) = ray_relative(camera, viewport, pixel);
    Some(if AXES[axis].dot(toward) > 0.0 {
        -angle
    } else {
        angle
    })
}

/// `transform` turned by `rotation` about the world point `center`.
pub fn rotate_about(
    transform: Transform,
    offset: DVec3,
    center: DVec3,
    rotation: DQuat,
) -> Transform {
    // Relative to the offset so survey-sized coordinates cancel before they are combined.
    let relative = center - offset;
    Transform {
        rotation: rotation * transform.rotation,
        translation: relative + rotation * (transform.pivot + transform.translation - relative)
            - transform.pivot,
        ..transform
    }
}

pub fn snap(value: f64, step: f64) -> f64 {
    (value / step).round() * step
}

/// Arrows take scene units, rings radians.
pub fn delta_label(handle: Handle, amount: f64) -> String {
    let (prefix, axis, value, decimals, unit) = match handle {
        Handle::Arrow(axis) => ("Δ", axis, amount, 3, ""),
        Handle::Ring(axis) => ("R", axis, amount.to_degrees(), 1, "°"),
    };
    let magnitude = format!("{:.decimals$}", value.abs());
    let sign = if value < 0.0 && magnitude.bytes().any(|b| matches!(b, b'1'..=b'9')) {
        '−'
    } else {
        '+'
    };
    let letter = ['x', 'y', 'z'][axis];
    format!("{prefix}{letter} {sign}{magnitude}{unit}")
}

/// Mean of the clouds' world pivots.
pub fn group_center(clouds: &[&CloudState]) -> Option<DVec3> {
    (!clouds.is_empty())
        .then(|| clouds.iter().map(|c| pivot_world(c)).sum::<DVec3>() / clouds.len() as f64)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use cirrus_core::Aabb;
    use cirrus_render::Projection;

    use super::*;
    use crate::scene::tests::two_cloud_scene;

    const VP: [u32; 2] = [800, 600];

    fn top(projection: Projection) -> Camera {
        let mut cam = Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 800.0 / 600.0);
        cam.yaw = -FRAC_PI_2;
        cam.pitch = FRAC_PI_2;
        cam.projection = projection;
        cam
    }

    fn px(cam: &Camera, p: DVec3) -> DVec2 {
        project_segment(cam, VP, p, p).unwrap()[0]
    }

    const BOTH: [Projection; 2] = [Projection::Perspective, Projection::Orthographic];

    #[test]
    fn pixel_ray_passes_through_the_projected_point() {
        let p = DVec3::new(0.3, -0.2, 0.1);
        for projection in BOTH {
            let cam = top(projection);
            let (origin, direction) = pixel_ray(&cam, VP, px(&cam, p));
            let miss = (p - origin).cross(direction).length();
            assert!(miss < 1e-6, "{projection:?} misses by {miss}");
        }
    }

    #[test]
    fn move_tracks_the_cursor_along_the_axis() {
        for projection in BOTH {
            let cam = top(projection);
            let amount = move_amount(
                &cam,
                VP,
                DVec3::ZERO,
                0,
                px(&cam, DVec3::ZERO),
                px(&cam, DVec3::X * 0.75),
            )
            .unwrap();
            assert!((amount - 0.75).abs() < 1e-6, "{projection:?}: {amount}");
            assert!(move_amount(
                &cam,
                VP,
                DVec3::ZERO,
                2,
                px(&cam, DVec3::ZERO),
                px(&cam, DVec3::X * 0.75)
            )
            .is_none());
        }
    }

    #[test]
    fn rotate_angle_is_right_handed() {
        let mut cam = top(Projection::Perspective);
        for pitch in [FRAC_PI_2, -FRAC_PI_2] {
            cam.pitch = pitch;
            let angle = rotate_angle(
                &cam,
                VP,
                DVec3::ZERO,
                2,
                px(&cam, DVec3::X * 0.5),
                px(&cam, DVec3::Y * 0.5),
            )
            .unwrap();
            assert!((angle - FRAC_PI_2).abs() < 1e-6, "pitch {pitch}: {angle}");
        }
    }

    #[test]
    fn move_handles_skip_the_axis_toward_the_eye_and_hit_the_tip() {
        let cam = top(Projection::Perspective);
        let lines = handle_lines(&cam, VP, DVec3::ZERO, TransformMode::Move, 1.0);
        let handles: Vec<Handle> = lines.iter().map(|l| l.0).collect();
        assert_eq!(handles, [Handle::Arrow(0), Handle::Arrow(1)]);
        let x = &lines[0].1;
        assert!((x[0].distance(x[1]) - 90.0).abs() < 1.0);
        assert_eq!(hit(&lines, x[1], 6.0), Some(Handle::Arrow(0)));
        let far = x[1] + DVec2::new(100.0, 100.0);
        assert_eq!(hit(&lines, far, 6.0), None);
        let twice = handle_lines(&cam, VP, DVec3::ZERO, TransformMode::Move, 2.0);
        assert!((twice[0].1[0].distance(twice[0].1[1]) - 180.0).abs() < 2.0);
    }

    #[test]
    fn ring_near_the_edge_keeps_its_visible_part() {
        let cam = top(Projection::Orthographic);
        let center = (0..400)
            .map(|i| DVec3::X * f64::from(i) * 0.01)
            .find(|p| project_segment(&cam, VP, *p, *p).is_some_and(|l| l[0].x > 780.0))
            .unwrap();
        let lines = handle_lines(&cam, VP, center, TransformMode::Rotate, 1.0);
        let z: Vec<_> = lines.iter().filter(|l| l.0 == Handle::Ring(2)).collect();
        assert!(!z.is_empty() && z.iter().all(|l| l.1.iter().all(|p| p.x <= 800.0 + 1e-6)));
        assert!(z.iter().map(|l| l.1.len()).sum::<usize>() < 65);
    }

    #[test]
    fn rings_are_screen_constant() {
        let mut cam = top(Projection::Perspective);
        for distance in [cam.distance, cam.distance * 3.0] {
            cam.distance = distance;
            let lines = handle_lines(&cam, VP, DVec3::ZERO, TransformMode::Rotate, 1.0);
            assert_eq!(lines.len(), 3);
            assert!(lines.iter().all(|l| l.1.len() == 65));
            let ring = lines.iter().find(|l| l.0 == Handle::Ring(2)).unwrap();
            let center = px(&cam, DVec3::ZERO);
            for point in &ring.1 {
                assert!((point.distance(center) - 70.0).abs() < 1.0);
            }
        }
    }

    fn transform() -> Transform {
        Transform {
            translation: DVec3::new(0.5, -1.0, 2.0),
            rotation: DQuat::from_rotation_y(0.7),
            pivot: DVec3::new(1.0, 2.0, 3.0),
            scale: 1.5,
        }
    }

    #[test]
    fn rotate_about_keeps_the_pivot_and_turns_points() {
        let (t, offset) = (transform(), DVec3::new(-1.0, 4.0, 0.5));
        let q = DQuat::from_axis_angle(DVec3::new(1.0, 2.0, 3.0).normalize(), 0.9);
        let pivot_world = offset + t.pivot + t.translation;
        let about_pivot = rotate_about(t, offset, pivot_world, q);
        assert!((about_pivot.translation - t.translation).length() < 1e-12);
        let c = DVec3::new(3.0, -2.0, 1.0);
        let turned = rotate_about(t, offset, c, q);
        for local in [
            DVec3::ZERO,
            DVec3::new(3.0, 4.0, 5.0),
            DVec3::new(-2.0, 1.0, 0.0),
        ] {
            let want = c + q * (t.local_to_world(local, offset) - c);
            assert!((turned.local_to_world(local, offset) - want).length() < 1e-9);
        }
    }

    #[test]
    fn rotate_about_at_survey_offsets() {
        let (t, offset) = (transform(), DVec3::new(5e6, 4e6, 100.0));
        let c = offset + t.pivot + t.translation + DVec3::new(10.0, 0.0, 0.0);
        let q = DQuat::from_rotation_z(30f64.to_radians());
        let local = DVec3::new(3.0, 4.0, 5.0);
        let want = c + q * (t.local_to_world(local, offset) - c);
        let got = rotate_about(t, offset, c, q).local_to_world(local, offset);
        assert!(
            (got - want).length() < 1e-6,
            "off by {}",
            (got - want).length()
        );
    }

    #[test]
    fn snap_and_labels() {
        assert!((snap(1.04, 0.1) - 1.0).abs() < 1e-12);
        assert!((snap(-0.26, 0.1) + 0.3).abs() < 1e-12);
        assert_eq!(delta_label(Handle::Arrow(0), 0.25), "Δx +0.250");
        assert_eq!(delta_label(Handle::Arrow(1), -1.3), "Δy −1.300");
        assert_eq!(
            delta_label(Handle::Ring(2), 12.5f64.to_radians()),
            "Rz +12.5°"
        );
        assert_eq!(delta_label(Handle::Arrow(2), 0.0), "Δz +0.000");
    }

    #[test]
    fn group_center_is_the_mean_pivot() {
        let scene = two_cloud_scene();
        let clouds: Vec<&CloudState> = scene.clouds.iter().collect();
        let center = group_center(&clouds).unwrap();
        assert!((center - DVec3::ONE).length() < 1e-12);
        assert!(group_center(&[]).is_none());
    }
}
