//! Plane detection throughput in sample points per second on 1 M and 10 M
//! points of a room.

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use common::synth::{octree, room};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use nebula_core::c2c::C2cCloud;
use nebula_core::planes::{detect_planes, PlaneParams};
use nebula_core::{CancelToken, Octree};

fn names(octree: &Octree) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        out.push(octree.node_name(id));
        stack.extend(octree.try_children(id).unwrap());
    }
    out
}

fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("ransac_planes");
    group.sample_size(10);
    for (name, n) in [("1m", 1_000_000usize), ("10m", 10_000_000)] {
        let (points, _) = room((98.0 / n as f64).sqrt(), 0.002, 11);
        let (_dir, tree) = octree(&points, 6.0 / 64.0);
        let o = tree.metadata().offset;
        let cloud = C2cCloud {
            octree: &tree,
            local_to_world: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [o[0], o[1], o[2], 1.0],
            ],
        };
        let names = names(&tree);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let run = || {
            detect_planes(
                &cloud,
                &names,
                &|_, _, _| true,
                &PlaneParams::default(),
                &cancel,
                &|_| {},
            )
            .unwrap()
        };
        let (planes, stats) = run();
        eprintln!("ransac_planes {name}: {} planes, {stats:?}", planes.len());
        group.throughput(Throughput::Elements(n as u64));
        group.bench_function(name, |b| b.iter(run));
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
