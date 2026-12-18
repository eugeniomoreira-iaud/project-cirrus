//! Overlap thinning throughput on 1 M and 10 M points per cloud.

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use common::synth::{octree, offset_pair};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use nebula_core::c2c::C2cCloud;
use nebula_core::edits::TILE_POINTS;
use nebula_core::thin::thin_overlaps;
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
    let mut group = c.benchmark_group("thin_overlaps");
    group.sample_size(10);
    for (name, n) in [("1m", 1_000_000usize), ("10m", 10_000_000)] {
        let side = (n as f64).sqrt() * 0.01;
        let (reference, compared) = offset_pair(n, side, 0.02, 11);
        let (_reference_dir, reference) = octree(&reference, side / 64.0);
        let (_compared_dir, compared) = octree(&compared, side / 64.0);
        let others = [cloud(&reference)];
        let compared = cloud(&compared);
        let cancel = Arc::new(AtomicBool::new(false));
        // Points read across both clouds.
        group.throughput(Throughput::Elements(2 * n as u64));
        group.bench_function(name, |b| {
            b.iter(|| {
                thin_overlaps(
                    &compared,
                    &others,
                    1,
                    0.05,
                    TILE_POINTS,
                    rayon::current_num_threads(),
                    &cancel,
                    &|_| {},
                )
                .unwrap()
            })
        });
        let run = thin_overlaps(
            &compared,
            &others,
            1,
            0.05,
            TILE_POINTS,
            rayon::current_num_threads(),
            &cancel,
            &|_| {},
        )
        .unwrap();
        eprintln!(
            "thin_overlaps {name}: {} of {} selected, {} read, {} tiles, read {:.2} s, count {:.2} s",
            run.selected, run.points, run.read_points, run.tiles, run.read, run.count
        );
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
