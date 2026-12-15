mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::c2c::C2cCloud;
use cirrus_core::planes::{
    detect, detect_planes, pca_normals, DetectedPlane, PlaneParams, PlaneStats,
};
use cirrus_core::register::Vec3;
use cirrus_core::{CancelToken, Error, Octree, Result};
use common::synth::{octree, octree_normals, patch, room};

fn run(points: &[Vec3], normals: &[Vec3]) -> Result<Vec<DetectedPlane>> {
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    detect(
        points,
        normals,
        0.02,
        &PlaneParams::default(),
        &cancel,
        &|_| {},
    )
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn inside(p: Vec3, lo: Vec3, hi: Vec3, grow: f64) -> bool {
    (0..3).all(|k| p[k] >= lo[k] - grow && p[k] <= hi[k] + grow)
}

#[test]
fn room_walls_found() {
    let (points, normals) = room(0.02, 0.002, 1);
    assert_room(&run(&points, &normals).unwrap());
}

/// The room's six faces, each once, and nothing on the table.
fn assert_room(planes: &[DetectedPlane]) {
    assert_eq!(planes.len(), 6);
    // (normal, point on face, area, rectangle lo, hi)
    let faces: [(Vec3, Vec3, f64, Vec3, Vec3); 6] = [
        (
            [0.0, 0.0, 1.0],
            [0.0; 3],
            24.0,
            [0.0, 0.0, 0.0],
            [6.0, 4.0, 0.0],
        ),
        (
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 2.5],
            24.0,
            [0.0, 0.0, 2.5],
            [6.0, 4.0, 2.5],
        ),
        (
            [1.0, 0.0, 0.0],
            [0.0; 3],
            10.0,
            [0.0, 0.0, 0.0],
            [0.0, 4.0, 2.5],
        ),
        (
            [1.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
            10.0,
            [6.0, 0.0, 0.0],
            [6.0, 4.0, 2.5],
        ),
        (
            [0.0, 1.0, 0.0],
            [0.0; 3],
            15.0,
            [0.0, 0.0, 0.0],
            [6.0, 0.0, 2.5],
        ),
        (
            [0.0, 1.0, 0.0],
            [0.0, 4.0, 0.0],
            15.0,
            [0.0, 4.0, 0.0],
            [6.0, 4.0, 2.5],
        ),
    ];
    let cos = 0.5f64.to_radians().cos();
    for (n, at, area, lo, hi) in faces {
        let hits: Vec<_> = planes
            .iter()
            .filter(|d| {
                dot(d.plane.normal, n).abs() >= cos
                    && dot(sub(d.plane.centre, at), n).abs() <= 0.003
            })
            .collect();
        assert_eq!(hits.len(), 1, "face {at:?} {n:?}");
        let d = hits[0];
        assert!(
            (d.area - area).abs() <= 0.1 * area,
            "area {} vs {area}",
            d.area
        );
        assert!(
            (0.0015..=0.0025).contains(&d.plane.rms),
            "rms {}",
            d.plane.rms
        );
        assert!(d.hull.iter().all(|&v| inside(v, lo, hi, 0.05)));
    }
    assert!(planes
        .iter()
        .all(|d| (d.plane.centre[2] - 0.8).abs() > 0.05));
}

#[test]
fn coplanar_patches_are_two_planes() {
    let (y, z) = ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let mut points = patch([0.0, 1.0, 0.75], y, z, 2.0, 1.5, 0.02, 0.002, 7);
    points.extend(patch([0.0, 4.0, 0.75], y, z, 2.0, 1.5, 0.02, 0.002, 8));
    let normals = vec![[1.0, 0.0, 0.0]; points.len()];
    let planes = run(&points, &normals).unwrap();
    assert_eq!(planes.len(), 2);
    let patches = [
        ([0.0, 0.0, 0.0], [0.0, 2.0, 1.5]),
        ([0.0, 3.0, 0.0], [0.0, 5.0, 1.5]),
    ];
    for (lo, hi) in patches {
        let hits: Vec<_> = planes
            .iter()
            .filter(|d| d.hull.iter().all(|&v| inside(v, lo, hi, 0.05)))
            .collect();
        assert_eq!(hits.len(), 1, "patch {lo:?}");
        assert!((hits[0].area - 3.0).abs() <= 0.3, "area {}", hits[0].area);
    }
}

#[test]
fn runs_repeat() {
    let (points, normals) = room(0.02, 0.002, 1);
    assert_eq!(
        run(&points, &normals).unwrap(),
        run(&points, &normals).unwrap()
    );
}

#[test]
fn table_alone_finds_nothing() {
    let (points, normals) = room(0.02, 0.002, 1);
    let (points, normals): (Vec<_>, Vec<_>) = points
        .into_iter()
        .zip(normals)
        .filter(|(p, _)| inside(*p, [2.0, 1.0, 0.8], [2.6, 1.6, 0.8], 0.01))
        .unzip();
    assert!(points.len() > 900);
    assert_eq!(run(&points, &normals).unwrap(), vec![]);
}

#[test]
fn cancel_stops() {
    let (points, normals) = room(0.02, 0.002, 1);
    let cancel: CancelToken = Arc::new(AtomicBool::new(true));
    let got = detect(
        &points,
        &normals,
        0.02,
        &PlaneParams::default(),
        &cancel,
        &|_| {},
    );
    assert!(matches!(got, Err(Error::Cancelled)));
}

fn names(octree: &Octree) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        out.push(octree.node_name(id));
        stack.extend(octree.try_children(id).unwrap());
    }
    out
}

/// Every node of `octree`, offset-only frame, points kept by `keep` (world).
fn run_octree(
    octree: &Octree,
    keep: &(dyn Fn(Vec3) -> bool + Sync),
) -> (Vec<DetectedPlane>, PlaneStats) {
    let o = octree.metadata().offset;
    let cloud = C2cCloud {
        octree,
        local_to_world: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [o[0], o[1], o[2], 1.0],
        ],
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    detect_planes(
        &cloud,
        &names(octree),
        &|_, _, l| keep([l[0] + o[0], l[1] + o[1], l[2] + o[2]]),
        &PlaneParams::default(),
        &cancel,
        &|_| {},
    )
    .unwrap()
}

#[test]
fn octree_room_matches_points() {
    let (points, _) = room(0.02, 0.002, 1);
    let (_dir, tree) = octree(&points, 0.2);
    let (planes, stats) = run_octree(&tree, &|_| true);
    assert_room(&planes);
    assert_eq!(stats.sample, points.len() as u64);
    assert!(
        (0.015..=0.025).contains(&stats.spacing),
        "spacing {}",
        stats.spacing
    );
}

#[test]
fn octree_normals_path() {
    let (points, _) = room(0.02, 0.002, 1);
    let (_dir, tree) = octree_normals(&points, 0.2);
    assert_room(&run_octree(&tree, &|_| true).0);
}

#[test]
fn keep_limits_the_scope() {
    let (points, _) = room(0.02, 0.002, 1);
    let (_dir, tree) = octree(&points, 0.2);
    let (planes, _) = run_octree(&tree, &|w| w[2] < 0.1);
    assert_eq!(planes.len(), 1);
    assert!(planes[0].plane.normal[2].abs() > 0.999);
    assert!(planes[0].plane.centre[2].abs() < 0.003);
}

#[test]
fn small_scope_finds_nothing() {
    let (points, _) = room(0.02, 0.002, 1);
    let (_dir, tree) = octree(&points, 0.2);
    let (planes, _) = run_octree(&tree, &|w| {
        inside(w, [2.0, 1.0, 0.8], [2.6, 1.6, 0.8], 0.01)
    });
    assert_eq!(planes, vec![]);
}

#[test]
fn pca_normals_on_a_plane() {
    let points = patch(
        [0.5, 0.5, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        1.0,
        1.0,
        0.01,
        0.0,
        3,
    );
    let normals = pca_normals(&points, 16, 0.01);
    assert_eq!(normals.len(), points.len());
    assert!(normals.iter().all(|n| n[2].abs() > 0.999));
}
