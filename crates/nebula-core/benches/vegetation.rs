//! HAG and vegetation throughput on the synthetic terrain scene: HAG at
//! 10 M points, vegetation at 1 M and 10 M. Vegetation throughput counts all
//! points; its candidates are the points within the HAG range (printed).

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use common::synth::{ground_scene, octree, terrain_z};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use nebula_core::edits::{run_filter, FilterSpec, TILE_POINTS};
use nebula_core::ground::{set_terrain, Terrain};
use nebula_core::NodeData;

fn all(_: &str, data: &NodeData) -> Vec<bool> {
    vec![true; data.positions.len()]
}

fn terrain() -> Arc<Terrain> {
    let cols = 201;
    let z = (0..cols * cols)
        .map(|i| terrain_z((i % cols) as f64 * 0.5, (i / cols) as f64 * 0.5) as f32)
        .collect();
    Arc::new(Terrain {
        origin: [0.0, 0.0],
        cell: 0.5,
        cols,
        rows: cols,
        z,
    })
}

fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("vegetation");
    group.sample_size(10);
    eprintln!("rayon threads: {}", rayon::current_num_threads());
    set_terrain(1, Some(terrain()));
    let hag = FilterSpec::HeightAboveGround {
        model: 1,
        low: 0.5,
        high: 2.0,
        to_ground: None,
    };
    let vegetation = FilterSpec::Vegetation {
        model: 1,
        low: 0.2,
        high: 1000.0,
        scatter_over: 0.05,
        planarity_under: 0.5,
        to_ground: None,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    for (name, n, spec) in [
        ("hag_10m", 10_000_000usize, &hag),
        ("vegetation_1m", 1_000_000, &vegetation),
        ("vegetation_10m", 10_000_000, &vegetation),
    ] {
        let (_dir, octree) = octree(&ground_scene(n, 3), 0.05);
        if let FilterSpec::Vegetation { .. } = spec {
            let (_, stats) = nebula_core::vegetation::vegetation(
                &octree,
                &terrain(),
                spec,
                &all,
                TILE_POINTS,
                &cancel,
                &|_, _| {},
            )
            .unwrap();
            eprintln!("{name}: {} candidates of {n} points", stats.candidates);
        }
        group.throughput(Throughput::Elements(n as u64));
        group.bench_function(name, |b| {
            b.iter(|| run_filter(&octree, spec, &all, TILE_POINTS, &cancel, &|_, _| {}).unwrap())
        });
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
