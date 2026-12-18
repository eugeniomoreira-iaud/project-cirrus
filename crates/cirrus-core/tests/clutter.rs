mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use cirrus_core::clutter::{find_clutter, ClutterParams, ClutterResult, StructurePlane};
use cirrus_core::plane::Plane;
use cirrus_core::register::Vec3;
use cirrus_core::{CancelToken, Error, NodeData, Octree, Result};
use common::synth::{octree, room};

/// The room without its table top, which `room` puts last.
fn shell() -> Vec<Vec3> {
    let spacing = 0.02;
    let (mut points, _) = room(spacing, 0.002, 1);
    let table = ((0.6f64 / spacing).round() as usize + 1).pow(2);
    points.truncate(points.len() - table);
    points
}

/// The room's six faces as structure planes.
fn faces() -> Vec<StructurePlane> {
    let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let face = |centre: Vec3, normal: Vec3, axes: [Vec3; 2], half: [f64; 2]| StructurePlane {
        plane: Plane {
            centre,
            normal,
            axes,
            ..Plane::default()
        },
        half,
    };
    vec![
        face([3.0, 2.0, 0.0], z, [x, y], [3.0, 2.0]),
        face([3.0, 2.0, 2.5], z, [x, y], [3.0, 2.0]),
        face([0.0, 2.0, 1.25], x, [y, z], [2.0, 1.25]),
        face([6.0, 2.0, 1.25], x, [y, z], [2.0, 1.25]),
        face([3.0, 0.0, 1.25], y, [x, z], [3.0, 1.25]),
        face([3.0, 4.0, 1.25], y, [x, z], [3.0, 1.25]),
    ]
}

/// Points of the box `lo` to `hi` on a lattice of `spacing`.
fn block(lo: Vec3, hi: Vec3, spacing: f64) -> Vec<Vec3> {
    let n: Vec<usize> = (0..3)
        .map(|k| ((hi[k] - lo[k]) / spacing).round() as usize + 1)
        .collect();
    let mut points = Vec::new();
    for i in 0..n[0] {
        for j in 0..n[1] {
            for k in 0..n[2] {
                let step = |a: usize, at: usize| lo[a] + at as f64 * spacing;
                points.push([step(0, i), step(1, j), step(2, k)]);
            }
        }
    }
    points
}

fn block_at(lo: Vec3, hi: Vec3) -> Vec<Vec3> {
    block(lo, hi, 0.02)
}

/// Three boxes standing in the room, away from the walls.
fn boxes() -> [(Vec3, Vec3); 3] {
    [
        ([1.0, 0.5, 0.04], [1.4, 0.9, 0.44]),
        ([4.0, 0.4, 0.04], [4.6, 0.8, 0.34]),
        ([4.2, 2.8, 0.04], [4.6, 3.2, 0.64]),
    ]
}

/// A seat on four legs with a back.
fn chair() -> Vec<Vec3> {
    let mut points = block_at([2.2, 2.4, 0.40], [2.6, 2.8, 0.44]);
    points.extend(block_at([2.2, 2.76, 0.44], [2.6, 2.8, 0.84]));
    for (x, y) in [(2.2, 2.4), (2.56, 2.4), (2.2, 2.76), (2.56, 2.76)] {
        points.extend(block_at([x, y, 0.04], [x + 0.04, y + 0.04, 0.40]));
    }
    points
}

fn run_with(
    points: &[Vec3],
    planes: &[StructurePlane],
    keep: &(dyn Fn(&str, &NodeData) -> Vec<bool> + Sync),
    params: &ClutterParams,
    cancel: &CancelToken,
) -> Result<ClutterResult> {
    let (_dir, tree) = octree(points, 6.0 / 64.0);
    find_clutter(
        &tree,
        &to_world(&tree),
        planes,
        keep,
        params,
        cancel,
        &|_, _| {},
    )
}

fn to_world(tree: &Octree) -> [[f64; 4]; 4] {
    let o = tree.metadata().offset;
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [o[0], o[1], o[2], 1.0],
    ]
}

fn run(points: &[Vec3], planes: &[StructurePlane], params: &ClutterParams) -> ClutterResult {
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    run_with(
        points,
        planes,
        &|_, data| vec![true; data.len()],
        params,
        &cancel,
    )
    .unwrap()
}

fn close(a: Vec3, b: Vec3) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 2e-3)
}

#[test]
fn a_room_alone_has_no_objects() {
    let points = shell();
    let result = run(&points, &faces(), &ClutterParams::default());
    assert!(result.objects.is_empty());
    assert_eq!(result.candidates, 0);
    assert_eq!(result.noise, 0);
    assert_eq!(result.structure, points.len() as u64);
}

#[test]
fn three_boxes_and_a_chair_make_four_objects() {
    let mut points = shell();
    let room_points = points.len();
    let mut expected = Vec::new();
    for (lo, hi) in boxes() {
        let b = block_at(lo, hi);
        expected.push((b.len() as u64, lo, hi));
        points.extend(b);
    }
    let chair = chair();
    expected.push((chair.len() as u64, [2.2, 2.4, 0.04], [2.6, 2.8, 0.84]));
    points.extend(chair);
    let result = run(&points, &faces(), &ClutterParams::default());
    assert_eq!(result.objects.len(), 4);
    assert_eq!(result.structure, room_points as u64);
    assert_eq!(result.candidates, (points.len() - room_points) as u64);
    assert_eq!(result.noise, 0);
    // Largest first, each object one of the four, its members its points.
    assert!(result
        .objects
        .windows(2)
        .all(|w| w[0].points >= w[1].points));
    for object in &result.objects {
        assert_eq!(object.members.point_count(), object.points);
        let (points, ..) = expected
            .iter()
            .find(|(_, lo, hi)| close(object.min, *lo) && close(object.max, *hi))
            .unwrap_or_else(|| panic!("no object matches {:?} {:?}", object.min, object.max));
        assert_eq!(object.points, *points);
    }
}

#[test]
fn a_box_against_a_wall_is_its_own_object() {
    let mut points = shell();
    // Touches the wall x 0: its first two lattice layers lie on the wall's plane.
    points.extend(block_at([0.0, 1.5, 0.5], [0.4, 1.9, 0.9]));
    let result = run(&points, &faces(), &ClutterParams::default());
    assert_eq!(result.objects.len(), 1);
    let object = &result.objects[0];
    assert_eq!(object.points, 19 * 21 * 21);
    assert!(close(object.min, [0.04, 1.5, 0.5]));
    assert!(close(object.max, [0.4, 1.9, 0.9]));
    // Every point of the room stays structure, those of the wall under the box too.
    assert_eq!(result.structure, (points.len() as u64) - object.points);
}

#[test]
fn a_point_outside_the_outline_is_not_absorbed() {
    let mut points = shell();
    // Next to the room: its first two lattice layers lie on the floor's plane,
    // but beyond the floor's outline and margin.
    let outside = block_at([6.5, 1.0, 0.0], [6.8, 1.3, 0.3]);
    let count = outside.len() as u64;
    points.extend(outside);
    let result = run(&points, &faces(), &ClutterParams::default());
    assert_eq!(result.objects.len(), 1);
    assert_eq!(result.objects[0].points, count);
}

#[test]
fn an_unticked_plane_makes_its_points_candidates() {
    let points = shell();
    let mut planes = faces();
    planes.remove(0);
    let result = run(&points, &planes, &ClutterParams::default());
    assert_eq!(result.objects.len(), 1);
    let floor = &result.objects[0];
    assert!(floor.points > 58_000, "{}", floor.points);
    assert!(floor.max[2] < 0.02);
    assert_eq!(result.structure + result.candidates, points.len() as u64);
}

#[test]
fn small_clusters_are_noise() {
    let mut points = shell();
    points.extend(block_at([1.0, 0.5, 0.2], [1.06, 0.56, 0.26]));
    points.extend(block_at([4.0, 2.0, 0.2], [4.2, 2.2, 0.4]));
    let result = run(&points, &faces(), &ClutterParams::default());
    assert_eq!(result.objects.len(), 1);
    assert_eq!(result.objects[0].points, 11 * 11 * 11);
    assert_eq!(result.noise, 4 * 4 * 4);
}

#[test]
fn hidden_classes_and_deleted_points_are_not_searched() {
    let mut points = shell();
    for (lo, hi) in boxes().into_iter().take(2) {
        points.extend(block_at(lo, hi));
    }
    let (_dir, tree) = octree(&points, 6.0 / 64.0);
    let offset = tree.metadata().offset;
    // The second box (x 4 to 4.6) is in a hidden class.
    let keep = |_: &str, data: &NodeData| -> Vec<bool> {
        data.positions
            .iter()
            .map(|p| f64::from(p[0]) + offset[0] < 3.0)
            .collect()
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let result = find_clutter(
        &tree,
        &to_world(&tree),
        &faces(),
        &keep,
        &ClutterParams::default(),
        &cancel,
        &|_, _| {},
    )
    .unwrap();
    assert_eq!(result.objects.len(), 1);
    assert!(close(result.objects[0].min, boxes()[0].0));
    assert!(result.structure + result.candidates < points.len() as u64);
    // Nothing of the hidden box is a candidate.
    assert_eq!(result.candidates, result.objects[0].points);
}

#[test]
fn cancel_returns_cancelled_and_no_objects() {
    let mut points = shell();
    points.extend(block_at(boxes()[0].0, boxes()[0].1));
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    cancel.store(true, Ordering::Release);
    let result = run_with(
        &points,
        &faces(),
        &|_, data| vec![true; data.len()],
        &ClutterParams::default(),
        &cancel,
    );
    assert!(matches!(result, Err(Error::Cancelled)));
}

#[test]
fn memory_is_bounded_by_candidates() {
    let mut points = shell();
    let b = block_at(boxes()[0].0, boxes()[0].1);
    let count = b.len() as u64;
    points.extend(b);
    let result = run(&points, &faces(), &ClutterParams::default());
    // `candidates` is the length of what the pass kept for grouping: the
    // box, not the cloud.
    assert_eq!(result.candidates, count);
    assert!(result.candidates * 20 < points.len() as u64);
}

/// Two boxes in the room `gap` m apart along x, as one run's objects.
fn two_boxes(gap: f64) -> ClutterResult {
    let mut points = shell();
    points.extend(block_at([1.0, 0.5, 0.2], [1.2, 0.7, 0.4]));
    points.extend(block_at([1.2 + gap, 0.5, 0.2], [1.4 + gap, 0.7, 0.4]));
    run(&points, &faces(), &ClutterParams::default())
}

#[test]
fn objects_farther_apart_than_the_cluster_distance_stay_two() {
    // 3 x the default 0.05 m: voxels two apart, not touching.
    assert_eq!(two_boxes(0.16).objects.len(), 2);
    // Closer than a voxel: one object.
    assert_eq!(two_boxes(0.04).objects.len(), 1);
}

#[test]
fn a_rotated_and_shifted_frame_is_used_for_the_planes() {
    let points = {
        let mut points = shell();
        points.extend(block_at([0.0, 1.5, 0.5], [0.4, 1.9, 0.9]));
        points
    };
    let (_dir, tree) = octree(&points, 6.0 / 64.0);
    let o = tree.metadata().offset;
    // World = quarter turn about z of (local + offset), then 100 m in x and y.
    let turn = |v: Vec3| [-v[1], v[0], v[2]];
    let shift = |p: Vec3| {
        let r = turn(p);
        [r[0] + 100.0, r[1] + 100.0, r[2]]
    };
    let at = turn(o);
    let to_world = [
        [0.0, 1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [at[0] + 100.0, at[1] + 100.0, at[2], 1.0],
    ];
    let planes: Vec<StructurePlane> = faces()
        .into_iter()
        .map(|s| StructurePlane {
            plane: Plane {
                centre: shift(s.plane.centre),
                normal: turn(s.plane.normal),
                axes: s.plane.axes.map(turn),
                ..s.plane
            },
            half: s.half,
        })
        .collect();
    let result = find_clutter(
        &tree,
        &to_world,
        &planes,
        &|_, data| vec![true; data.len()],
        &ClutterParams::default(),
        &Arc::new(AtomicBool::new(false)),
        &|_, _| {},
    )
    .unwrap();
    assert_eq!(result.objects.len(), 1);
    let object = &result.objects[0];
    assert_eq!(object.points, 19 * 21 * 21);
    // The turn swaps which corner is lowest, so sort the corners per axis.
    let (a, b) = (shift([0.04, 1.5, 0.5]), shift([0.4, 1.9, 0.9]));
    assert!(close(object.min, std::array::from_fn(|k| a[k].min(b[k]))));
    assert!(close(object.max, std::array::from_fn(|k| a[k].max(b[k]))));
    assert_eq!(result.structure, points.len() as u64 - object.points);
}

#[test]
fn parameters_out_of_range_are_refused() {
    let points = shell();
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    for params in [
        ClutterParams {
            cluster_distance: 0.0,
            ..ClutterParams::default()
        },
        ClutterParams {
            tolerance: f64::NAN,
            ..ClutterParams::default()
        },
    ] {
        let result = run_with(
            &points,
            &faces(),
            &|_, data| vec![true; data.len()],
            &params,
            &cancel,
        );
        assert!(matches!(result, Err(Error::Invalid(_))), "{params:?}");
    }
}
