//! `read_node` throughput on a 50k-point node from the page cache.
//! Definition of done (spec 7.2): under 2 ms.

use std::hint::black_box;
use std::path::Path;

use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{BoundingBox, HierarchyInfo, Metadata, Quantizer};
use cirrus_core::format::node::Aabb;
use cirrus_core::Octree;
use criterion::{criterion_group, criterion_main, Criterion};

/// Writes a single-node octree holding `num_points` points spread through a 64 m cube.
fn write_single_node_octree(dir: &Path, num_points: u32) {
    std::fs::create_dir_all(dir).unwrap();

    let attributes = RecordLayout::standard_attributes(true, true, false, &[]);
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let offset = [1000.0, 2000.0, 3000.0];
    let quantizer = Quantizer {
        offset,
        scale: [0.001, 0.001, 0.001],
    };
    let bbox = Aabb::new([1000.0, 2000.0, 3000.0], [1064.0, 2064.0, 3064.0]);
    let size = bbox.size();

    let mut data = Vec::with_capacity(num_points as usize * layout.record_size);
    for k in 0..num_points {
        let t = (f64::from(k) + 0.5) / f64::from(num_points);
        let global = [
            bbox.min[0] + size[0] * t,
            bbox.min[1] + size[1] * t,
            bbox.min[2] + size[2] * t,
        ];
        layout.write_record(
            &mut data,
            quantizer.quantize(global),
            Some([k as u16, 1, 2]),
            Some(k as u16),
            None,
            &[],
        );
    }

    let tree = TreeNode {
        num_points,
        byte_offset: 0,
        byte_size: data.len() as i64,
        children: Default::default(),
    };
    let encoded = encode_hierarchy(&tree, 5);

    std::fs::write(dir.join("octree.bin"), &data).unwrap();
    std::fs::write(dir.join("hierarchy.bin"), &encoded.bytes).unwrap();

    let metadata = Metadata {
        version: "2.0".to_string(),
        name: "bench".to_string(),
        description: String::new(),
        points: u64::from(num_points),
        projection: String::new(),
        hierarchy: HierarchyInfo {
            first_chunk_size: encoded.first_chunk_size,
            step_size: 5,
            depth: encoded.depth,
        },
        offset,
        scale: [0.001, 0.001, 0.001],
        spacing: 0.5,
        bounding_box: BoundingBox {
            min: bbox.min,
            max: bbox.max,
        },
        encoding: "DEFAULT".to_string(),
        attributes,
        sources: Vec::new(),
    };
    metadata.write(&dir.join("metadata.json")).unwrap();
}

fn bench_read_node(c: &mut Criterion) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bench.octree");
    write_single_node_octree(&dir, 50_000);

    let octree = Octree::open(&dir).unwrap();
    let root = octree.root();
    // Warm the page cache so we measure decode, not the first fault.
    assert_eq!(octree.read_node(root).unwrap().len(), 50_000);

    c.bench_function("read_node_50k", |b| {
        b.iter(|| {
            let data = octree.read_node(black_box(root)).unwrap();
            black_box(data.len())
        })
    });
}

fn bench_open(c: &mut Criterion) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bench.octree");
    write_single_node_octree(&dir, 50_000);

    c.bench_function("open_single_node", |b| {
        b.iter(|| {
            let octree = Octree::open(black_box(&dir)).unwrap();
            black_box(octree.node_count_loaded())
        })
    });
}

criterion_group!(benches, bench_read_node, bench_open);
criterion_main!(benches);
