//! Cost of expanding proxy chunks: `children()` over a freshly opened octree
//! whose every level-1 node is a proxy (stepSize 1).

use std::hint::black_box;
use std::path::Path;

use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{BoundingBox, HierarchyInfo, Metadata, Quantizer};
use cirrus_core::format::node::Aabb;
use cirrus_core::Octree;
use criterion::{criterion_group, criterion_main, BatchSize, Criterion};

const POINTS_PER_NODE: u32 = 100;

/// Appends `n` points spread through `bbox` and returns their `(byte_offset, byte_size)`.
fn append_points(
    data: &mut Vec<u8>,
    bbox: Aabb,
    n: u32,
    layout: &RecordLayout,
    quantizer: &Quantizer,
) -> (i64, i64) {
    let byte_offset = data.len() as i64;
    let size = bbox.size();
    for k in 0..n {
        let t = (f64::from(k) + 0.5) / f64::from(n);
        let global = [
            bbox.min[0] + size[0] * t,
            bbox.min[1] + size[1] * t,
            bbox.min[2] + size[2] * t,
        ];
        layout.write_record(
            data,
            quantizer.quantize(global),
            Some([k as u16, 1, 2]),
            Some(k as u16),
            None,
            &[],
        );
    }
    (byte_offset, data.len() as i64 - byte_offset)
}

/// Writes a 3-level full octree (1 + 8 + 64 nodes) with `stepSize` 1, so every
/// level-1 node is a proxy that `children()` has to read from hierarchy.bin.
fn write_full_octree(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();

    let attributes = RecordLayout::standard_attributes(true, true, false, &[]);
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let offset = [1000.0, 2000.0, 3000.0];
    let quantizer = Quantizer {
        offset,
        scale: [0.001, 0.001, 0.001],
    };
    let bbox = Aabb::new([1000.0, 2000.0, 3000.0], [1064.0, 2064.0, 3064.0]);

    let mut data = Vec::new();
    let (root_offset, root_size) =
        append_points(&mut data, bbox, POINTS_PER_NODE, &layout, &quantizer);
    let mut root = TreeNode {
        num_points: POINTS_PER_NODE,
        byte_offset: root_offset,
        byte_size: root_size,
        children: Default::default(),
    };

    for ci in 0..8u8 {
        let child_box = bbox.child(ci);
        let (child_offset, child_size) =
            append_points(&mut data, child_box, POINTS_PER_NODE, &layout, &quantizer);
        let mut child = TreeNode {
            num_points: POINTS_PER_NODE,
            byte_offset: child_offset,
            byte_size: child_size,
            children: Default::default(),
        };
        for gi in 0..8u8 {
            let (g_offset, g_size) = append_points(
                &mut data,
                child_box.child(gi),
                POINTS_PER_NODE,
                &layout,
                &quantizer,
            );
            child.children[gi as usize] = Some(Box::new(TreeNode {
                num_points: POINTS_PER_NODE,
                byte_offset: g_offset,
                byte_size: g_size,
                children: Default::default(),
            }));
        }
        root.children[ci as usize] = Some(Box::new(child));
    }

    let encoded = encode_hierarchy(&root, 1);
    std::fs::write(dir.join("octree.bin"), &data).unwrap();
    std::fs::write(dir.join("hierarchy.bin"), &encoded.bytes).unwrap();

    let metadata = Metadata {
        version: "2.0".to_string(),
        name: "bench".to_string(),
        description: String::new(),
        points: u64::from(POINTS_PER_NODE) * 73,
        projection: String::new(),
        hierarchy: HierarchyInfo {
            first_chunk_size: encoded.first_chunk_size,
            step_size: 1,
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

fn bench_expand_proxy_chunks(c: &mut Criterion) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bench.octree");
    write_full_octree(&dir);

    c.bench_function("expand_8_proxy_chunks", |b| {
        b.iter_batched(
            // Setup is untimed: a fresh handle whose level-1 nodes are proxies.
            || Octree::open(&dir).unwrap(),
            |octree| {
                let mut seen = 0usize;
                for child in octree.children(octree.root()) {
                    seen += octree.children(child).count();
                }
                assert_eq!(seen, 64);
                black_box(seen)
            },
            BatchSize::SmallInput,
        )
    });
}

criterion_group!(benches, bench_expand_proxy_chunks);
criterion_main!(benches);
