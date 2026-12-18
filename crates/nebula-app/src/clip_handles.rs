//! Clip-box geometry for the Clip tool: outlines, which face or edge the
//! pointer grabs, and the box a drag makes.

use glam::{DMat4, DVec2, DVec3};
use nebula_core::Aabb;
use nebula_render::{Camera, ClipBox};

use crate::handles::{pixel_ray, segment_distance};
use crate::scene::project_segment;

/// Smallest box size along an axis a drag leaves, in the box's frame units.
const MIN_SIZE: f64 = 1e-3;

/// What the viewport draws for clip boxes and whether a box drag owns the
/// pointer.
#[derive(Clone, Debug, Default)]
pub struct ClipView {
    /// Outlines of the shown boxes not drawn elsewhere.
    pub edges: Vec<[DVec3; 2]>,
    /// The hovered or dragged face, filled lightly.
    pub face: Option<[DVec3; 4]>,
    /// The hovered or dragged vertical edge.
    pub edge: Option<[DVec3; 2]>,
    pub captured: bool,
}

/// The world segment of vertical edge `index` (0-3).
pub fn vertical_edge(clip: &ClipBox, frame_to_world: DMat4, index: usize) -> [DVec3; 2] {
    let matrix = box_matrix(clip, frame_to_world);
    [
        matrix.transform_point3(corner(index)),
        matrix.transform_point3(corner(index | 4)),
    ]
}

/// What a drag on the box moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// A face, by axis and side; it moves along its normal.
    Face { axis: usize, positive: bool },
    /// A vertical edge, by corner index 0-3; it turns the yaw.
    Edge(usize),
}

/// The box's unit cube (-1 to 1) to world, through `frame_to_world`.
pub fn box_matrix(clip: &ClipBox, frame_to_world: DMat4) -> DMat4 {
    let min = DVec3::from_array(clip.bounds.min);
    let max = DVec3::from_array(clip.bounds.max);
    let half = ((max - min) * 0.5).max(DVec3::splat(1e-12));
    frame_to_world
        * DMat4::from_translation((min + max) * 0.5)
        * DMat4::from_rotation_z(clip.yaw)
        * DMat4::from_scale(half)
}

fn corner(index: usize) -> DVec3 {
    DVec3::new(
        if index & 1 == 0 { -1.0 } else { 1.0 },
        if index & 2 == 0 { -1.0 } else { 1.0 },
        if index & 4 == 0 { -1.0 } else { 1.0 },
    )
}

/// The 12 world edges of the box.
pub fn edges(clip: &ClipBox, frame_to_world: DMat4) -> Vec<[DVec3; 2]> {
    let matrix = box_matrix(clip, frame_to_world);
    (0..8)
        .flat_map(|index| (0..3).map(move |axis| (index, index | 1 << axis)))
        .filter(|(start, end)| start != end)
        .map(|(start, end)| {
            [
                matrix.transform_point3(corner(start)),
                matrix.transform_point3(corner(end)),
            ]
        })
        .collect()
}

/// The four world corners of a face, in order around it.
pub fn face_corners(
    clip: &ClipBox,
    frame_to_world: DMat4,
    axis: usize,
    positive: bool,
) -> [DVec3; 4] {
    let matrix = box_matrix(clip, frame_to_world);
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| {
        let mut point = DVec3::ZERO;
        point[axis] = if positive { 1.0 } else { -1.0 };
        point[u] = a;
        point[v] = b;
        matrix.transform_point3(point)
    })
}

/// The face the ray through `pixel` enters (`back`: leaves) the box by.
fn face_at(
    matrix: DMat4,
    camera: &Camera,
    viewport: [u32; 2],
    pixel: DVec2,
    back: bool,
) -> Option<Grip> {
    let (origin, direction) = pixel_ray(camera, viewport, pixel);
    let inverse = matrix.inverse();
    let origin = inverse.transform_point3(origin);
    let direction = inverse.transform_vector3(direction);
    let mut enter = (f64::NEG_INFINITY, 0);
    let mut leave = (f64::INFINITY, 0);
    for axis in 0..3 {
        if direction[axis].abs() < 1e-15 {
            if origin[axis].abs() > 1.0 {
                return None;
            }
            continue;
        }
        let a = (-1.0 - origin[axis]) / direction[axis];
        let b = (1.0 - origin[axis]) / direction[axis];
        let (near, far) = (a.min(b), a.max(b));
        if near > enter.0 {
            enter = (near, axis);
        }
        if far < leave.0 {
            leave = (far, axis);
        }
    }
    if leave.0 < enter.0.max(0.0) {
        return None;
    }
    // From inside the box only the back face is grabbed, so a click there
    // still orbits.
    let ((_, axis), ahead) = if back {
        (leave, true)
    } else if enter.0 >= 0.0 {
        (enter, false)
    } else {
        return None;
    };
    let along = direction[axis] > 0.0;
    Some(Grip::Face {
        axis,
        positive: along == ahead,
    })
}

/// The grip under `pixel`: a vertical edge within `radius` pixels, else
/// the front face (`back`: the back face).
#[allow(clippy::too_many_arguments)]
pub fn grip_at(
    clip: &ClipBox,
    frame_to_world: DMat4,
    camera: &Camera,
    viewport: [u32; 2],
    pixel: DVec2,
    back: bool,
    radius: f64,
) -> Option<Grip> {
    let matrix = box_matrix(clip, frame_to_world);
    let edge = (0..4)
        .filter_map(|index| {
            let bottom = matrix.transform_point3(corner(index));
            let top = matrix.transform_point3(corner(index | 4));
            let [a, b] = project_segment(camera, viewport, bottom, top)?;
            Some((index, segment_distance(pixel, [a, b])))
        })
        .filter(|(_, distance)| *distance <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((index, _)) = edge {
        return Some(Grip::Edge(index));
    }
    face_at(matrix, camera, viewport, pixel, back)
}

/// Parameter along the line `point + s · axis` (unit `axis`) of its point
/// closest to the ray `origin + t · direction`.
pub(crate) fn line_parameter(
    point: DVec3,
    axis: DVec3,
    origin: DVec3,
    direction: DVec3,
) -> Option<f64> {
    let w = point - origin;
    let (b, c) = (axis.dot(direction), direction.dot(direction));
    let denominator = c - b * b;
    (denominator.abs() > 1e-12 * c).then(|| (b * direction.dot(w) - c * axis.dot(w)) / denominator)
}

/// The box after dragging `grip` of `start` from `press` to `now`; `None`
/// when the drag cannot be measured (edge-on, or a ray parallel to the
/// ground for a turn).
#[allow(clippy::too_many_arguments)]
pub fn dragged(
    start: &ClipBox,
    frame_to_world: DMat4,
    grip: Grip,
    camera: &Camera,
    viewport: [u32; 2],
    press: DVec2,
    now: DVec2,
) -> Option<ClipBox> {
    let to_frame = frame_to_world.inverse();
    let ray = |pixel| {
        let (origin, direction) = pixel_ray(camera, viewport, pixel);
        (
            to_frame.transform_point3(origin),
            to_frame.transform_vector3(direction),
        )
    };
    let min = DVec3::from_array(start.bounds.min);
    let max = DVec3::from_array(start.bounds.max);
    let centre = (min + max) * 0.5;
    let half = (max - min) * 0.5;
    match grip {
        Grip::Face { axis, positive } => {
            let mut unit = DVec3::ZERO;
            unit[axis] = 1.0;
            let direction = glam::DQuat::from_rotation_z(start.yaw) * unit;
            let parameter = |pixel| {
                let (origin, ray) = ray(pixel);
                line_parameter(centre, direction, origin, ray)
            };
            let delta = parameter(now)? - parameter(press)?;
            let sign = if positive { 1.0 } else { -1.0 };
            let fixed = -sign * half[axis];
            let moving = sign * half[axis] + delta;
            let moving = if positive {
                moving.max(fixed + MIN_SIZE)
            } else {
                moving.min(fixed - MIN_SIZE)
            };
            let new_centre = centre + direction * ((fixed + moving) * 0.5);
            let mut new_half = half;
            new_half[axis] = (moving - fixed).abs() * 0.5;
            Some(ClipBox {
                bounds: Aabb::new(
                    (new_centre - new_half).to_array(),
                    (new_centre + new_half).to_array(),
                ),
                ..*start
            })
        }
        Grip::Edge(_) => {
            let angle = |pixel| {
                let (origin, ray) = ray(pixel);
                if ray.z.abs() < 1e-12 {
                    return None;
                }
                let hit = origin + ray * ((centre.z - origin.z) / ray.z);
                Some((hit.y - centre.y).atan2(hit.x - centre.x))
            };
            Some(ClipBox {
                yaw: start.yaw + angle(now)? - angle(press)?,
                ..*start
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_2;

    use glam::{DMat4, DVec2, DVec3};
    use nebula_core::Aabb;
    use nebula_render::{Camera, ClipBox};

    use super::{dragged, edges, grip_at, Grip};
    use crate::scene::project_segment;

    const VP: [u32; 2] = [800, 600];

    /// Looking straight down at the box from above.
    fn top() -> Camera {
        let mut camera = Camera::fit(Aabb::new([-2.0; 3], [2.0; 3]), 800.0 / 600.0);
        camera.yaw = -FRAC_PI_2;
        camera.pitch = FRAC_PI_2;
        camera
    }

    fn px(camera: &Camera, point: DVec3) -> DVec2 {
        project_segment(camera, VP, point, point).unwrap()[0]
    }

    fn unit_box() -> ClipBox {
        ClipBox::new(Aabb::new([-1.0; 3], [1.0; 3]), true)
    }

    #[test]
    fn from_above_the_front_face_is_the_top_and_the_back_the_bottom() {
        let camera = top();
        let pixel = px(&camera, DVec3::new(0.2, 0.3, 1.0));
        let grip = |back| grip_at(&unit_box(), DMat4::IDENTITY, &camera, VP, pixel, back, 6.0);
        assert_eq!(
            grip(false),
            Some(Grip::Face {
                axis: 2,
                positive: true
            })
        );
        assert_eq!(
            grip(true),
            Some(Grip::Face {
                axis: 2,
                positive: false
            })
        );
        let outside = px(&camera, DVec3::new(1.8, 0.0, 1.0));
        assert_eq!(
            grip_at(
                &unit_box(),
                DMat4::IDENTITY,
                &camera,
                VP,
                outside,
                false,
                6.0
            ),
            None
        );
    }

    #[test]
    fn a_vertical_edge_wins_near_a_corner() {
        let camera = top();
        let pixel = px(&camera, DVec3::new(1.0, 1.0, 1.0));
        let grip = grip_at(&unit_box(), DMat4::IDENTITY, &camera, VP, pixel, false, 6.0);
        assert_eq!(grip, Some(Grip::Edge(3)));
    }

    #[test]
    fn an_edge_of_a_moved_box_is_grabbed() {
        let mut camera = top();
        // Centred over the moved box, so its corner is on screen.
        camera.target.x += 10.0;
        let pixel = px(&camera, DVec3::new(11.0, 1.0, 1.0));
        let frame = DMat4::from_translation(DVec3::new(10.0, 0.0, 0.0));
        let grip = grip_at(&unit_box(), frame, &camera, VP, pixel, false, 6.0);
        assert_eq!(grip, Some(Grip::Edge(3)));
    }

    #[test]
    fn dragging_a_turned_face_moves_only_that_face() {
        // Seen from above, the +X face of a box turned a quarter faces +Y.
        let camera = top();
        let start = ClipBox {
            yaw: FRAC_PI_2,
            ..unit_box()
        };
        let press = px(&camera, DVec3::new(0.0, 1.0, 0.0));
        let now = px(&camera, DVec3::new(0.0, 1.5, 0.0));
        let grip = Grip::Face {
            axis: 0,
            positive: true,
        };
        let moved = dragged(&start, DMat4::IDENTITY, grip, &camera, VP, press, now).unwrap();
        let points = edges(&moved, DMat4::IDENTITY)
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        let max_y = points.iter().map(|p| p.y).fold(f64::MIN, f64::max);
        let min_y = points.iter().map(|p| p.y).fold(f64::MAX, f64::min);
        assert!(
            (max_y - 1.5).abs() < 1e-6 && (min_y + 1.0).abs() < 1e-6,
            "{min_y} {max_y}"
        );
        assert_eq!(moved.yaw, start.yaw);
        // Past the opposite face, the box keeps a minimum size.
        let far = px(&camera, DVec3::new(0.0, -3.0, 0.0));
        let flat = dragged(&start, DMat4::IDENTITY, grip, &camera, VP, press, far).unwrap();
        assert!(flat.bounds.max[0] - flat.bounds.min[0] > 0.0);
    }

    #[test]
    fn dragging_an_edge_turns_the_yaw_by_the_swept_angle() {
        let camera = top();
        let press = px(&camera, DVec3::new(1.0, 0.0, 0.0));
        let now = px(&camera, DVec3::new(0.0, 1.0, 0.0));
        let turned = dragged(
            &unit_box(),
            DMat4::IDENTITY,
            Grip::Edge(1),
            &camera,
            VP,
            press,
            now,
        )
        .unwrap();
        assert!((turned.yaw - FRAC_PI_2).abs() < 1e-6, "{}", turned.yaw);
    }
}
