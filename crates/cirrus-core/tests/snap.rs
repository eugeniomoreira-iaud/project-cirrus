mod common;

use cirrus_core::c2c::C2cCloud;
use cirrus_core::plane::Vec3;
use cirrus_core::snap::{gather, snap, SnapKind, SnapMode};
use common::synth::{octree, patch};

const X: Vec3 = [1.0, 0.0, 0.0];
const Y: Vec3 = [0.0, 1.0, 0.0];
const Z: Vec3 = [0.0, 0.0, 1.0];

/// 0.4 m patch on the plane through the origin spanned by `u`, `v`, in the positive octant.
fn face(u: Vec3, v: Vec3, seed: u64) -> Vec<Vec3> {
    let centre = std::array::from_fn(|k| 0.2 * (u[k] + v[k]));
    patch(centre, u, v, 0.4, 0.4, 0.005, 0.002, seed)
}

fn corner_points() -> Vec<Vec3> {
    [face(Y, Z, 1), face(X, Z, 2), face(X, Y, 3)].concat()
}

fn nearest(points: &[Vec3], to: Vec3) -> Vec3 {
    let d = |p: &Vec3| (0..3).map(|k| (p[k] - to[k]).powi(2)).sum::<f64>();
    *points.iter().min_by(|a, b| d(a).total_cmp(&d(b))).unwrap()
}

fn close(a: Vec3, b: Vec3) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3)
}

#[test]
fn corner_of_three_planes() {
    let pts = corner_points();
    let pick = nearest(&pts, [0.02, 0.01, 0.015]);
    let s = snap(&pts, pick, SnapMode::Intersection, 0.25).unwrap();
    assert_eq!(s.kind, SnapKind::Corner);
    assert!(close(s.position, [0.0; 3]), "{:?}", s.position);
    let miss = (0..3).map(|k| s.position[k].powi(2)).sum::<f64>().sqrt();
    assert!(miss < 1e-3, "corner off by {miss} m");
    assert_eq!(s.planes.len(), 3);
}

#[test]
fn edge_of_two_planes() {
    let pts = [face(Y, Z, 1), face(X, Z, 2)].concat();
    let pick = nearest(&pts, [0.02, 0.01, 0.15]);
    let s = snap(&pts, pick, SnapMode::Intersection, 0.25).unwrap();
    assert_eq!(s.kind, SnapKind::Edge);
    assert!(close(s.position, [0.0, 0.0, pick[2]]), "{:?}", s.position);
}

#[test]
fn plane_projects_the_pick() {
    let pts = face(X, Y, 3);
    let s = snap(&pts, [0.2, 0.2, 0.004], SnapMode::Plane, 0.25).unwrap();
    assert_eq!(s.kind, SnapKind::Plane);
    assert!(close(s.position, [0.2, 0.2, 0.0]), "{:?}", s.position);
}

#[test]
fn failures() {
    let flat = face(X, Y, 3);
    let err = |pts: &[Vec3], pick| snap(pts, pick, SnapMode::Intersection, 0.25).err();
    assert_eq!(
        err(&flat, [0.2, 0.2, 0.0]).as_deref(),
        Some("Snap: only one plane near the pick")
    );
    assert_eq!(
        err(&flat[..10], [0.2, 0.2, 0.0]).as_deref(),
        Some("Snap: too few points near the pick")
    );
    let (s, c) = (10f64.to_radians().sin(), 10f64.to_radians().cos());
    let tilted = patch([0.2, 0.2, 0.0], X, [0.0, c, s], 0.4, 0.4, 0.005, 0.002, 4);
    let both = [flat.clone(), tilted].concat();
    assert_eq!(
        err(&both, [0.2, 0.2, 0.0]).as_deref(),
        Some("Snap: planes too close to parallel")
    );
}

#[test]
fn gather_reads_loaded_nodes_in_the_ball() {
    let pts = corner_points();
    let (_dir, tree) = octree(&pts, 0.1);
    let cloud = C2cCloud {
        octree: &tree,
        local_to_world: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };
    let (centre, radius) = ([0.05, 0.05, 0.05], 0.1);
    let inside =
        |p: &Vec3| (0..3).map(|k| (p[k] - centre[k]).powi(2)).sum::<f64>() <= radius * radius;
    let root = gather(&cloud, &["r".to_string()], centre, radius).unwrap();
    let mut nodes = Vec::new();
    let mut stack = vec![tree.root()];
    while let Some(id) = stack.pop() {
        let pos = tree.read_node(id).unwrap().positions;
        let pts: Vec<Vec3> = pos.iter().map(|p| p.map(f64::from)).collect();
        nodes.push((tree.node_name(id), pts));
        stack.extend(tree.try_children(id).unwrap());
    }
    let count = |only: Option<&str>| {
        let n = nodes.iter().filter(|(n, _)| only.is_none_or(|o| o == n));
        n.map(|(_, p)| p.iter().filter(|p| inside(p)).count())
            .sum::<usize>()
    };
    assert!(!root.is_empty() && root.iter().all(inside));
    assert_eq!(root.len(), count(Some("r")));
    let names: Vec<String> = nodes.iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(
        gather(&cloud, &names, centre, radius).unwrap().len(),
        count(None)
    );
}
