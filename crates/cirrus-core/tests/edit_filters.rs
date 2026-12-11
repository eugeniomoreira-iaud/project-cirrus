//! Filter tiles and regions over a converted multi-level octree.

mod common;

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::convert::{convert, ConvertOptions};
use cirrus_core::edits::{region, tiles, Tile};
use cirrus_core::{Aabb, CancelToken, Octree};
use common::{random_cloud, write_las, TestPoint};

fn cancel() -> CancelToken {
    Arc::new(AtomicBool::new(false))
}

/// Converts `points` with `spacing` into an octree.
fn fixture(points: &[TestPoint], spacing: f64) -> (tempfile::TempDir, Octree) {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.las");
    write_las(&input, points);
    let output = directory.path().join("out.octree");
    let options = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: Some(spacing),
        memory_budget: None,
        threads: Some(2),
        force: false,
    };
    convert(&options, &|_| {}, &cancel()).unwrap();
    (directory, Octree::open(&output).unwrap())
}

fn all(_: &str, data: &cirrus_core::NodeData) -> Vec<bool> {
    vec![true; data.len()]
}

/// Owned `(node, index)` pairs over all tiles; panics on a duplicate.
fn assert_owned_once(octree: &Octree, max_points: u64) -> Vec<Tile> {
    let tiles = tiles(octree, max_points).unwrap();
    let mut owned = HashSet::new();
    for tile in &tiles {
        for p in region(octree, tile, 0.0, &all, &cancel()).unwrap() {
            if p.owned {
                assert!(owned.insert((p.node, p.index)), "owned twice");
            }
        }
    }
    assert_eq!(owned.len() as u64, octree.metadata().points);
    tiles
}

fn cube(edge: f64) -> Aabb {
    Aabb::new([0.0; 3], [edge; 3])
}

/// 20 000 points in one octant of a 20 m cube, so the octree has depth 2+.
fn deep_cloud(seed: u64) -> Vec<TestPoint> {
    let mut points = random_cloud(20_000, seed, cube(10.0));
    points.push(TestPoint {
        xyz: [20.0; 3],
        ..points[0]
    });
    points
}

#[test]
fn every_point_is_owned_once() {
    let (_dir, octree) = fixture(&deep_cloud(7), 4.0);
    assert!(assert_owned_once(&octree, 1_000).len() > 8);
}

#[test]
fn ancestor_points_in_empty_octants_are_owned() {
    let mut points = random_cloud(12_000, 3, Aabb::new([0.0; 3], [1.0; 3]));
    points.extend(random_cloud(6, 4, cube(100.0)));
    let (_dir, octree) = fixture(&points, 20.0);
    assert!(assert_owned_once(&octree, 1_000).len() > 1);
}

#[test]
fn region_holds_the_margin() {
    let (_dir, octree) = fixture(&deep_cloud(11), 4.0);
    let tiles = tiles(&octree, 1_000).unwrap();
    let tile = &tiles[tiles.len() / 2];
    let margin = 0.5;
    let found = region(&octree, tile, margin, &all, &cancel()).unwrap();
    let have: HashSet<_> = found.iter().map(|p| (p.node.clone(), p.index)).collect();
    let mut everything = Vec::new();
    octree.traverse(|node| {
        let name: Arc<str> = octree.node_name(node.id).into();
        for (index, position) in octree
            .read_node(node.id)
            .unwrap()
            .positions
            .iter()
            .enumerate()
        {
            everything.push((name.clone(), index as u32, position.map(f64::from)));
        }
        cirrus_core::Descend::Yes
    });
    let owned: Vec<_> = found
        .iter()
        .filter(|p| p.owned)
        .map(|p| p.position)
        .collect();
    assert!(!owned.is_empty());
    for (node, index, position) in everything {
        let near = owned.iter().any(|o| {
            (o[0] - position[0]).abs() <= margin
                && (0..3).map(|a| (o[a] - position[a]).powi(2)).sum::<f64>() <= margin * margin
        });
        assert!(
            !near || have.contains(&(node, index)),
            "margin point missing"
        );
    }
}
