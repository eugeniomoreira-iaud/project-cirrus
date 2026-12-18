mod common;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use common::synth::{octree, patch};
use nebula_core::c2c::C2cCloud;
use nebula_core::edits::Members;
use nebula_core::register::Vec3;
use nebula_core::thin::{thin_overlaps, Thinning};
use nebula_core::{Error, Octree, Result};

const VOXEL: f64 = 0.05;

type Point = (String, u32);

/// A: 2 × 1 m at 1 cm from x = 0; B: 2 × 1 m at 1.5 cm from x = 1, turned
/// +10° about its centre by its matrix; C: 2 × 1 m at 2 cm from x = 0.5,
/// raised 3 mm.
fn clouds() -> Vec<(tempfile::TempDir, Octree, Vec3, f64)> {
    let (x, y) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    [
        ([1.0, 0.5, 0.0], 0.01, 0.0),
        ([2.0, 0.5, 0.0], 0.015, 10.0),
        ([1.5, 0.5, 0.003], 0.02, 0.0),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (c, s, degrees))| {
        let (dir, tree) = octree(&patch(c, x, y, 2.0, 1.0, s, 0.0, i as u64), 0.2);
        (dir, tree, c, degrees)
    })
    .collect()
}

/// Local to world: the offset, then a turn of `degrees` about z through `c`.
fn matrix(octree: &Octree, c: Vec3, degrees: f64) -> [[f64; 4]; 4] {
    let (s, k) = degrees.to_radians().sin_cos();
    let o = octree.metadata().offset;
    let d = [o[0] - c[0], o[1] - c[1]];
    [
        [k, s, 0.0, 0.0],
        [-s, k, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [
            c[0] + k * d[0] - s * d[1],
            c[1] + s * d[0] + k * d[1],
            o[2],
            1.0,
        ],
    ]
}

fn placed(trees: &[(tempfile::TempDir, Octree, Vec3, f64)]) -> Vec<C2cCloud<'_>> {
    trees
        .iter()
        .map(|(_, t, c, d)| C2cCloud {
            octree: t,
            local_to_world: matrix(t, *c, *d),
        })
        .collect()
}

/// Every point of `cloud` with its world voxel, as the library computes it.
fn voxels(cloud: &C2cCloud) -> Vec<(Point, [i64; 3])> {
    let m = &cloud.local_to_world;
    let mut out = Vec::new();
    let mut stack = vec![cloud.octree.root()];
    while let Some(id) = stack.pop() {
        let name = cloud.octree.node_name(id);
        let data = cloud.octree.read_node(id).unwrap();
        for (i, p) in data.positions.iter().enumerate() {
            let p = p.map(f64::from);
            let w: Vec3 =
                std::array::from_fn(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r]);
            out.push((
                (name.clone(), i as u32),
                w.map(|v| (v / VOXEL).floor() as i64),
            ));
        }
        stack.extend(cloud.octree.try_children(id).unwrap());
    }
    out
}

fn set(members: &Members) -> BTreeSet<Point> {
    members
        .nodes()
        .flat_map(|n| {
            let node = members.get(n).unwrap();
            node.iter().map(|i| (n.to_string(), i)).collect::<Vec<_>>()
        })
        .collect()
}

/// Thins cloud `t` against the others, in scene order.
fn thin(clouds: &[C2cCloud], t: usize, tile_points: u64, cancel: bool) -> Result<Thinning> {
    let others: Vec<C2cCloud> = clouds
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != t)
        .map(|(_, c)| C2cCloud {
            octree: c.octree,
            local_to_world: c.local_to_world,
        })
        .collect();
    thin_overlaps(
        &clouds[t],
        &others,
        t,
        VOXEL,
        tile_points,
        3,
        &Arc::new(AtomicBool::new(cancel)),
        &|_| {},
    )
}

#[test]
fn matches_brute_force() {
    let trees = clouds();
    let clouds = placed(&trees);
    let all: Vec<_> = clouds.iter().map(voxels).collect();
    let mut counts: HashMap<[i64; 3], [u64; 3]> = HashMap::new();
    for (c, points) in all.iter().enumerate() {
        for (_, v) in points {
            counts.entry(*v).or_default()[c] += 1;
        }
    }
    // Most points wins; ties go to the earlier cloud.
    let winner = |v: &[i64; 3]| {
        let n = counts[v];
        (0..3).fold(0, |w, c| if n[c] > n[w] { c } else { w })
    };
    for (t, points) in all.iter().enumerate() {
        let expected: BTreeSet<Point> = points
            .iter()
            .filter(|(_, v)| winner(v) != t)
            .map(|(p, _)| p.clone())
            .collect();
        assert!(!expected.is_empty() && expected.len() < points.len());
        for tile_points in [u64::MAX, 2_000] {
            let run = thin(&clouds, t, tile_points, false).unwrap();
            assert_eq!(
                set(&run.members),
                expected,
                "cloud {t}, tiles {tile_points}"
            );
            assert_eq!(run.selected, expected.len() as u64);
            assert_eq!(run.points, points.len() as u64);
            assert_eq!(run.by_cloud.iter().sum::<u64>(), run.selected);
            // B and C (9,045 and 5,151 points) convert to a single node.
            if tile_points == 2_000 && t == 0 {
                assert!(run.tiles > 1, "cloud {t}: {} tiles", run.tiles);
            }
        }
    }
}

#[test]
fn one_cloud_left_per_voxel() {
    let trees = clouds();
    let clouds = placed(&trees);
    let mut results = Vec::new();
    for order in [[0, 1, 2], [2, 1, 0]] {
        let mut members = vec![Members::default(); 3];
        for t in order {
            members[t] = thin(&clouds, t, 2_000, false).unwrap().members;
        }
        let mut left: HashMap<[i64; 3], HashSet<usize>> = HashMap::new();
        for (c, cloud) in clouds.iter().enumerate() {
            let gone = set(&members[c]);
            for (p, v) in voxels(cloud) {
                if !gone.contains(&p) {
                    left.entry(v).or_default().insert(c);
                }
            }
        }
        assert!(left.values().all(|c| c.len() == 1));
        results.push(members);
    }
    assert_eq!(results[0], results[1]);
}

#[test]
fn cancel_stops() {
    let trees = clouds();
    let clouds = placed(&trees);
    assert!(matches!(
        thin(&clouds, 0, 2_000, true),
        Err(Error::Cancelled)
    ));
}
