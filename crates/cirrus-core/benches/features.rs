//! Geometric features throughput: all 15 features at 0.2 m (5 x the mean
//! terrain spacing) on the synthetic terrain scene, 10 M points.
//! Prints the radius and the mean neighbours per point.

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::c2c::C2cCloud;
use cirrus_core::edits::{Members, TILE_POINTS};
use cirrus_core::features::{features, Feature};
use cirrus_core::Octree;
use common::synth::{ground_scene, octree};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};

fn all(octree: &Octree) -> Members {
    let mut m = Members::default();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        let n = octree.node(id).num_points;
        m.insert(&octree.node_name(id), n, (0..n).collect());
        stack.extend(octree.try_children(id).unwrap());
    }
    m
}

fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("features");
    group.sample_size(10);
    eprintln!("rayon threads: {}", rayon::current_num_threads());
    let n = 10_000_000usize;
    let (_dir, octree) = octree(&ground_scene(n, 3), 0.05);
    let meta = octree.metadata();
    let finest = meta.level_spacing(meta.hierarchy.depth);
    // shortcut: the spec's default (5 x the finest level spacing) is about
    // 0.0005 m here, far below the 0.04 m mean terrain spacing, so the bench
    // uses 5 x that mean spacing; switch to the dialog's default once Task 02
    // settles it.
    let radius = 0.2;
    let cloud = C2cCloud {
        octree: &octree,
        local_to_world: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [meta.offset[0], meta.offset[1], meta.offset[2], 1.0],
        ],
    };
    let keep = all(&octree);
    let cancel = Arc::new(AtomicBool::new(false));
    let run = || {
        features(
            &cloud,
            &keep,
            radius,
            &Feature::ALL,
            [0.0, 0.0, 100.0],
            TILE_POINTS,
            &cancel,
            &|_| {},
            &mut |_, _, _, _| Ok(()),
        )
        .unwrap()
    };
    let stats = run();
    eprintln!(
        "finest spacing {finest} m, radius {radius} m: {} points, {:.1} mean neighbours",
        stats.points,
        stats.neighbours as f64 / stats.points as f64
    );
    group.throughput(Throughput::Elements(stats.points));
    group.bench_function("all_10m", |b| b.iter(run));
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
