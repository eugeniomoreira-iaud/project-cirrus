//! M3C2 throughput in core points per second on 1 M and 10 M compared points.

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use common::synth::{octree, offset_pair};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use nebula_core::c2c::C2cCloud;
use nebula_core::edits::TILE_POINTS;
use nebula_core::m3c2::{m3c2, M3c2Params};
use nebula_core::Octree;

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

fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("m3c2");
    group.sample_size(10);
    for (name, n) in [("1m", 1_000_000usize), ("10m", 10_000_000)] {
        let side = (n as f64).sqrt() * 0.01;
        let (reference, compared) = offset_pair(n, side, 0.02, 11);
        let (_reference_dir, reference) = octree(&reference, side / 64.0);
        let (_compared_dir, compared) = octree(&compared, side / 64.0);
        let (reference, compared) = (cloud(&reference), cloud(&compared));
        let cancel = Arc::new(AtomicBool::new(false));
        let ticks = Mutex::new(Vec::new());
        let run = || {
            ticks.lock().unwrap().clear();
            ticks.lock().unwrap().push(Instant::now());
            m3c2(
                &compared,
                &reference,
                &M3c2Params::default(),
                TILE_POINTS,
                rayon::current_num_threads(),
                None,
                &cancel,
                &|_| ticks.lock().unwrap().push(Instant::now()),
                &mut |_, _, _| Ok(()),
                &mut |_| Ok(()),
            )
            .unwrap()
        };
        let stats = run();
        eprintln!(
            "m3c2 {name}: {} cores, read {:?}, query {:?}",
            stats.cores, stats.read, stats.query
        );
        group.throughput(Throughput::Elements(stats.cores));
        group.bench_function(name, |b| {
            b.iter(|| {
                ticks.lock().unwrap().clear();
                ticks.lock().unwrap().push(Instant::now());
                run()
            })
        });
        let ticks = ticks.lock().unwrap();
        let worst = ticks.windows(2).map(|w| w[1] - w[0]).max().unwrap();
        eprintln!(
            "m3c2 {name}: worst progress gap {worst:?} over {} ticks",
            ticks.len()
        );
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
