//! Ground filter throughput on 1 M and 10 M points of the synthetic terrain scene.

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::edits::{default_filter, run_filter, TILE_POINTS};
use cirrus_core::NodeData;
use common::synth::{ground_scene, octree};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};

fn all(_: &str, data: &NodeData) -> Vec<bool> {
    vec![true; data.positions.len()]
}

fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("ground");
    group.sample_size(10);
    eprintln!("rayon threads: {}", rayon::current_num_threads());
    for (name, n) in [("1m", 1_000_000usize), ("10m", 10_000_000)] {
        let (_dir, octree) = octree(&ground_scene(n, 3), 0.05);
        let spec = default_filter(3, octree.metadata());
        let cancel = Arc::new(AtomicBool::new(false));
        group.throughput(Throughput::Elements(n as u64));
        group.bench_function(name, |b| {
            b.iter(|| run_filter(&octree, &spec, &all, TILE_POINTS, &cancel, &|_, _| {}).unwrap())
        });
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
