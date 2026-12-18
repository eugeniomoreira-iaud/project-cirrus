//! Uncompressed LAS export of 10 M points with one scalar field.

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use common::synth::{octree, offset_pair};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use nebula_core::export::{export_las, ExportCloud, ExportField, ExportOptions, FieldSource};
use nebula_core::field::{field_nodes, FieldHeader, FieldWriter};

fn bench(c: &mut Criterion) {
    let n = 10_000_000usize;
    let side = (n as f64).sqrt() * 0.01;
    let (points, _) = offset_pair(n, side, 0.02, 11);
    let (dir, octree) = octree(&points, side / 64.0);
    let nodes = field_nodes(&octree).unwrap();
    let field = dir.path().join("z.field");
    let header = FieldHeader {
        name: "z".into(),
        unit: "m".into(),
    };
    let mut writer = FieldWriter::create(&field, &header, &octree).unwrap();
    // Same traversal as `field_nodes`, so ids line up with `nodes`.
    let mut ids = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        stack.extend(octree.try_children(id).unwrap().into_iter().rev());
        if octree.node(id).num_points > 0 {
            ids.push(id);
        }
    }
    for ((name, _), id) in nodes.iter().zip(ids) {
        let z: Vec<f32> = octree
            .read_node(id)
            .unwrap()
            .positions
            .iter()
            .map(|p| p[2])
            .collect();
        writer.write(name, 0, &z).unwrap();
    }
    writer.finish().unwrap();
    let o = octree.metadata().offset;
    let cloud = [ExportCloud {
        octree: Arc::new(octree),
        layers: Vec::new(),
        local_to_world: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [o[0], o[1], o[2], 1.0],
        ],
        fields: vec![Some(FieldSource::File(field))],
    }];
    let options = ExportOptions {
        classes: (0..=255).collect(),
        rgb: false,
        laz: false,
        fields: vec![ExportField {
            name: "z".into(),
            description: String::new(),
        }],
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let mut group = c.benchmark_group("export_las");
    group.sample_size(10);
    group.throughput(Throughput::Elements(n as u64));
    group.bench_function("10m", |b| {
        b.iter(|| {
            let out = dir.path().join("out.las");
            let summary = export_las(&cloud, &out, &options, &cancel, &|_, _| {}).unwrap();
            std::fs::remove_file(&out).unwrap();
            summary
        })
    });
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
