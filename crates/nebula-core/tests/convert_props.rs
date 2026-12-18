//! Property checks through chunking, indexing, merge, publication, and reopen.

mod common;

use common::{random_cloud, write_ply_binary};
use nebula_core::convert::{convert, CancelToken, ConvertOptions, Progress};
use nebula_core::source::open_source;
use nebula_core::{Aabb, Descend, Octree};
use proptest::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct RecordKey {
    position: [i32; 3],
    rgb: [u16; 3],
    intensity: u16,
}

fn check_convert(n: usize, seed: u64, edge: f64, origin: [f64; 3]) {
    let bbox = Aabb::new(
        origin,
        [origin[0] + edge, origin[1] + edge, origin[2] + edge],
    );
    let points = random_cloud(n, seed, bbox);
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("cloud.ply");
    write_ply_binary(&input, &points);
    let output = dir.path().join("cloud.octree");
    let opts = ConvertOptions {
        inputs: vec![input.clone()],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: Some(2),
        force: false,
        normals: Default::default(),
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let report = convert(&opts, &(|_progress: Progress| {}), &cancel).unwrap();
    assert_eq!(report.points, n as u64);

    let octree = Octree::open(&output).unwrap();
    let metadata = octree.metadata();
    let quantizer = *octree.quantizer();
    assert_eq!(metadata.points, n as u64);

    let mut expected = HashMap::new();
    let mut source = open_source(&input).unwrap();
    source
        .read_batches(8_192, &mut |batch| {
            let rgb = batch.rgb.as_ref().unwrap();
            let intensity = batch.intensity.as_ref().unwrap();
            for index in 0..batch.len() {
                let key = RecordKey {
                    position: quantizer.quantize(batch.xyz[index]),
                    rgb: rgb[index],
                    intensity: intensity[index],
                };
                *expected.entry(key).or_insert(0usize) += 1;
            }
            Ok(())
        })
        .unwrap();

    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    octree.traverse(|node| {
        assert!(seen.insert(node.id), "node visited twice");
        ids.push(node.id);
        Descend::Yes
    });
    assert_eq!(seen.len(), octree.node_count_loaded());

    let mut found = HashMap::new();
    let mut total = 0usize;
    for id in ids {
        let node = octree.node(id);
        let data = octree.read_node(id).unwrap();
        assert_eq!(data.len() as u32, node.num_points);
        total += data.len();
        let rgb = data.rgb.as_ref().unwrap();
        let intensity = data.intensity.as_ref().unwrap();
        for index in 0..data.len() {
            let local = data.positions[index];
            let global = [
                local[0] as f64 + quantizer.offset[0],
                local[1] as f64 + quantizer.offset[1],
                local[2] as f64 + quantizer.offset[2],
            ];
            for axis in 0..3 {
                assert!(
                    global[axis] >= node.bbox.min[axis] - metadata.scale[axis]
                        && global[axis] <= node.bbox.max[axis] + metadata.scale[axis],
                    "point {global:?} outside {}",
                    octree.node_name(id)
                );
            }
            let key = RecordKey {
                position: quantizer.quantize(global),
                rgb: rgb[index],
                intensity: intensity[index],
            };
            *found.entry(key).or_insert(0usize) += 1;
        }
    }
    assert_eq!(total, n);
    assert_eq!(found, expected);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 6, .. ProptestConfig::default() })]
    #[test]
    fn convert_preserves_every_record(
        n in 1_000usize..100_000,
        seed in any::<u64>(),
        edge in 1.0f64..1000.0,
        ox in -1.0e6f64..1.0e6,
        oy in -1.0e6f64..1.0e6,
        oz in -1.0e3f64..1.0e3,
    ) {
        check_convert(n, seed, edge, [ox, oy, oz]);
    }
}
