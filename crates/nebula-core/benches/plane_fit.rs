//! Flatness on 10 M points (target under 2 s) and one snap pick (target under 50 ms).

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use common::synth::{octree, patch, wall};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use nebula_core::c2c::C2cCloud;
use nebula_core::edits::Members;
use nebula_core::plane::{flatness, Vec3};
use nebula_core::snap::{gather, snap, SnapMode};
use nebula_core::{CancelToken, Octree};

fn cloud(octree: &Octree) -> C2cCloud<'_> {
    let o = octree.metadata().offset;
    C2cCloud {
        octree,
        local_to_world: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [o[0], o[1], o[2], 1.0],
        ],
    }
}

/// Every node name with its point count.
fn nodes(octree: &Octree) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        let n = octree.read_node(id).unwrap().positions.len() as u32;
        out.push((octree.node_name(id), n));
        stack.extend(octree.try_children(id).unwrap());
    }
    out
}

fn flatness_bench(c: &mut Criterion) {
    let points = wall([0.0; 3], [1.0, 0.0, 0.0], 10.0, 10.0, 0.00316, 0.002, 11);
    let n = points.len() as u64;
    let (_dir, tree) = octree(&points, 10.0 / 64.0);
    let mut keep = Members::default();
    for (name, count) in nodes(&tree) {
        keep.insert(&name, count, (0..count).collect());
    }
    let cloud = cloud(&tree);
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let mut group = c.benchmark_group("flatness");
    group.sample_size(10);
    group.throughput(Throughput::Elements(n));
    let run = || {
        flatness(
            &cloud,
            &keep,
            [0.0, -5.0, 5.0],
            2.0,
            &cancel,
            &|_| {},
            &mut |_, _, _| Ok(()),
        )
        .unwrap()
    };
    eprintln!(
        "flatness 10m: sums, residuals, straightedge {:?} s",
        run().seconds
    );
    group.bench_function("10m", |b| b.iter(run));
    group.finish();
}

fn snap_bench(c: &mut Criterion) {
    let (x, y, z): (Vec3, Vec3, Vec3) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let face = |u: Vec3, v: Vec3, seed| {
        let centre = std::array::from_fn(|k| 0.5 * (u[k] + v[k]));
        patch(centre, u, v, 1.0, 1.0, 0.002, 0.002, seed)
    };
    let points = [face(y, z, 1), face(x, z, 2), face(x, y, 3)].concat();
    let (_dir, tree) = octree(&points, 1.0 / 64.0);
    let cloud = cloud(&tree);
    let loaded: Vec<String> = nodes(&tree).into_iter().map(|(n, _)| n).collect();
    let pick = [0.02, 0.01, 0.015];
    let run = || {
        let near = gather(&cloud, &loaded, pick, 0.25).unwrap();
        snap(&near, pick, SnapMode::Intersection, 0.25).unwrap()
    };
    let s = run();
    eprintln!("snap pick: {:?} at {:?}", s.kind, s.position);
    c.benchmark_group("snap")
        .bench_function("pick", |b| b.iter(run));
}

criterion_group!(benches, flatness_bench, snap_bench);
criterion_main!(benches);
