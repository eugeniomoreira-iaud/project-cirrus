mod common;

use std::path::PathBuf;
use std::sync::Arc;

use cirrus_core::edits::Members;
use cirrus_core::{Descend, NodeData, NodeId, Octree};
use common::synth::octree;
use common::Rng;

/// 20 000 random points over 100 × 100 × 10 m plus two dense 20 cm clusters,
/// one inside the west mask and one outside, deep enough for several
/// hierarchy chunks.
fn fixture() -> (tempfile::TempDir, PathBuf) {
    let mut rng = Rng::new(7);
    let mut cube = |origin: [f64; 3], side: f64| -> [f64; 3] {
        std::array::from_fn(|axis| origin[axis] + rng.next_unit() * side)
    };
    let mut points: Vec<[f64; 3]> = Vec::new();
    for i in 0..40_000 {
        points.push(match i % 4 {
            0 => cube([10.0, 10.0, 5.0], 0.2),
            1 => cube([80.0, 80.0, 5.0], 0.2),
            _ => {
                let p = cube([0.0; 3], 100.0);
                [p[0], p[1], p[2] / 10.0]
            }
        });
    }
    let (dir, _) = octree(&points, 2.0);
    let path = dir.path().join("out.octree");
    (dir, path)
}

/// Every node in traversal order with its name and stored positions.
fn nodes(octree: &Octree) -> Vec<(String, NodeId, Vec<[i32; 3]>)> {
    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    ids.into_iter()
        .map(|id| (octree.node_name(id), id, octree.read_positions(id).unwrap()))
        .collect()
}

/// Points with x below 30 m.
fn west(octree: &Octree) -> Members {
    let mut mask = Members::default();
    for (name, _, positions) in nodes(octree) {
        let indices = (0..positions.len() as u32)
            .filter(|&i| octree.quantizer().dequantize_global(positions[i as usize])[0] < 30.0)
            .collect();
        mask.insert(&name, positions.len() as u32, indices);
    }
    mask
}

#[test]
fn masked_reader_returns_only_members() {
    let (_dir, path) = fixture();
    let full = Octree::open(&path).unwrap();
    let full_nodes = nodes(&full);
    let mask = west(&full);
    assert!(mask.point_count() > 0 && mask.point_count() < full.metadata().points);

    let mut part = Octree::open(&path).unwrap();
    part.apply_mask(Arc::new(mask.clone())).unwrap();
    assert_eq!(part.mask().map(|m| &**m), Some(&mask));
    let loaded = part.node_count_loaded();

    let part_nodes = nodes(&part);
    assert_eq!(
        part_nodes.len(),
        full_nodes.len(),
        "children stay reachable"
    );
    assert!(
        part.node_count_loaded() > loaded,
        "chunks outside the mask expand after apply_mask"
    );
    let quantizer = *part.quantizer();
    let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut total = 0u64;
    for ((name, id, positions), (full_name, _, full_positions)) in
        part_nodes.iter().zip(&full_nodes)
    {
        assert_eq!(name, full_name);
        let expected: Vec<[i32; 3]> = mask
            .get(name)
            .map(|m| m.iter().map(|i| full_positions[i as usize]).collect())
            .unwrap_or_default();
        assert_eq!(positions, &expected, "node {name}");
        assert_eq!(part.node(*id).num_points as usize, expected.len());
        let data = part.read_node(*id).unwrap();
        let local: Vec<[f32; 3]> = expected
            .iter()
            .map(|&q| quantizer.dequantize_local(q))
            .collect();
        assert_eq!(data.positions, local, "node {name}");
        if let Some(classes) = &data.classification {
            assert_eq!(classes.len(), expected.len());
        }
        for &q in &expected {
            let g = quantizer.dequantize_global(q);
            for axis in 0..3 {
                min[axis] = min[axis].min(g[axis]);
                max[axis] = max[axis].max(g[axis]);
            }
        }
        total += expected.len() as u64;

        let values: Vec<f32> = (0..full_positions.len()).map(|i| i as f32).collect();
        let kept: Vec<f32> = mask
            .get(name)
            .map(|m| m.iter().map(|i| i as f32).collect())
            .unwrap_or_default();
        assert_eq!(part.compact(name, values.clone()), kept);
        assert_eq!(full.compact(name, values.clone()), values);
        // Any other length is not in cache numbering and comes back unchanged.
        let stale = vec![1.0; full_positions.len() + 1];
        assert_eq!(part.compact(name, stale.clone()), stale);
    }

    let metadata = part.metadata();
    assert_eq!(metadata.points, mask.point_count());
    assert_eq!(total, mask.point_count());
    let position = metadata
        .attributes
        .iter()
        .find(|a| a.name == "position")
        .unwrap();
    assert_eq!(position.min, min.to_vec());
    assert_eq!(position.max, max.to_vec());
    assert!(max[0] < 30.0);
    assert_eq!(metadata.bounding_box, full.metadata().bounding_box);
    if let Some(classes) = metadata
        .attributes
        .iter()
        .find(|a| a.name == "classification")
    {
        assert_eq!(classes.histogram.iter().sum::<i64>() as u64, total);
    }
}

#[test]
fn empty_node_reads_empty() {
    let (_dir, path) = fixture();
    let full = Octree::open(&path).unwrap();
    let (name, _, positions) = nodes(&full)
        .into_iter()
        .rev()
        .find(|(_, _, positions)| !positions.is_empty())
        .unwrap();
    let mut mask = Members::default();
    mask.insert(&name, positions.len() as u32, vec![0]);

    let mut part = Octree::open(&path).unwrap();
    part.apply_mask(Arc::new(mask)).unwrap();
    let root = part.root();
    assert_eq!(part.node(root).num_points, 0);
    assert_eq!(part.read_node(root).unwrap(), NodeData::default());
    assert!(part.read_positions(root).unwrap().is_empty());
    assert!(part.children(root).count() > 0);
    assert_eq!(part.metadata().points, 1);

    let part_nodes = nodes(&part);
    let kept: Vec<_> = part_nodes
        .iter()
        .filter(|(_, _, positions)| !positions.is_empty())
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].0, name);
    assert_eq!(kept[0].2, vec![positions[0]]);
}

#[test]
fn lift_and_restrict_round_trip() {
    let (_dir, path) = fixture();
    let full = Octree::open(&path).unwrap();
    let m = west(&full);
    // Every other member of `m`, in cache numbering.
    let mut x = Members::default();
    for name in m.nodes() {
        let points = full_points(&full, name);
        let indices = m.get(name).unwrap().iter().step_by(2).collect();
        x.insert(name, points, indices);
    }
    assert!(x.point_count() > 0);

    let restricted = x.restrict(&m);
    assert_eq!(restricted.point_count(), x.point_count());
    assert_eq!(restricted.lift(Some(&m)), x);
    assert_eq!(x.lift(None), x);
    // Ranks inside the mask: every other one, from 0.
    let first = m.nodes().next().unwrap();
    assert_eq!(restricted.get(first).unwrap().iter().next(), Some(0));

    // Points outside the mask are dropped.
    let mut outside = Members::default();
    for name in m.nodes() {
        let points = full_points(&full, name);
        let members: Vec<u32> = m.get(name).unwrap().iter().collect();
        let indices = (0..points).filter(|i| !members.contains(i)).collect();
        outside.insert(name, points, indices);
    }
    assert_eq!(outside.restrict(&m).point_count(), 0);
}

#[test]
fn subtract_keeps_points_the_other_lacks() {
    let make = |indices: &[u32]| {
        let mut members = Members::default();
        members.insert("r", 8, indices.to_vec());
        members.insert("r0", 4, vec![1]);
        members
    };
    let mut other = Members::default();
    other.insert("r", 8, vec![2, 5]);
    let mut expected = make(&[1, 7]);
    assert_eq!(make(&[1, 2, 5, 7]).subtract(&other), expected);
    // A node emptied by the subtraction is gone.
    expected.insert("r", 8, Vec::new());
    assert_eq!(make(&[2, 5]).subtract(&other), expected);
}

#[test]
fn extend_adds_the_members_of_other() {
    let make = |r: &[u32], r0: &[u32]| {
        let mut members = Members::default();
        members.insert("r", 8, r.to_vec());
        members.insert("r0", 4, r0.to_vec());
        members
    };
    let mut held = make(&[1, 2], &[]);
    held.extend(&make(&[2, 7], &[3]));
    assert_eq!(held, make(&[1, 2, 7], &[3]));
    assert_eq!(held.point_count(), 4);
}

fn full_points(octree: &Octree, name: &str) -> u32 {
    nodes(octree)
        .into_iter()
        .find(|(n, _, _)| n == name)
        .unwrap()
        .2
        .len() as u32
}

#[test]
fn apply_mask_rejects_a_changed_cache() {
    let (_dir, path) = fixture();
    let full = Octree::open(&path).unwrap();
    let root_points = full.node(full.root()).num_points;

    let mut changed = Members::default();
    changed.insert("r", root_points + 1, vec![0]);
    let mut part = Octree::open(&path).unwrap();
    assert!(part.apply_mask(Arc::new(changed)).is_err());
    assert!(part.mask().is_none());
    assert_eq!(part.metadata(), full.metadata());

    let leaf = nodes(&full)
        .into_iter()
        .find(|(_, id, _)| full.node(*id).child_mask == 0)
        .unwrap()
        .0;
    let mut missing = Members::default();
    missing.insert(&format!("{leaf}0"), 4, vec![0]);
    assert!(part.apply_mask(Arc::new(missing)).is_err());

    let mut invalid = Members::default();
    invalid.insert("r9", 4, vec![0]);
    assert!(part.apply_mask(Arc::new(invalid)).is_err());
}
