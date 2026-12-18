//! Clutter finder throughput in points per second on 1 M and 10 M points of a
//! room; its table top is the one object.

#[path = "../tests/common/mod.rs"]
mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use common::synth::{octree, room};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use nebula_core::clutter::{find_clutter, ClutterParams, StructurePlane};
use nebula_core::plane::Plane;
use nebula_core::CancelToken;

/// The room's six faces, as in `tests/clutter.rs`.
fn faces() -> Vec<StructurePlane> {
    let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let face = |centre, normal, axes, half| StructurePlane {
        plane: Plane {
            centre,
            normal,
            axes,
            ..Plane::default()
        },
        half,
    };
    vec![
        face([3.0, 2.0, 0.0], z, [x, y], [3.0, 2.0]),
        face([3.0, 2.0, 2.5], z, [x, y], [3.0, 2.0]),
        face([0.0, 2.0, 1.25], x, [y, z], [2.0, 1.25]),
        face([6.0, 2.0, 1.25], x, [y, z], [2.0, 1.25]),
        face([3.0, 0.0, 1.25], y, [x, z], [3.0, 1.25]),
        face([3.0, 4.0, 1.25], y, [x, z], [3.0, 1.25]),
    ]
}

fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("clutter");
    group.sample_size(10);
    let planes = faces();
    for (name, n) in [("1m", 1_000_000usize), ("10m", 10_000_000)] {
        let (points, _) = room((98.0 / n as f64).sqrt(), 0.002, 11);
        let (_dir, tree) = octree(&points, 6.0 / 64.0);
        let o = tree.metadata().offset;
        let to_world = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [o[0], o[1], o[2], 1.0],
        ];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let run = || {
            find_clutter(
                &tree,
                &to_world,
                &planes,
                &|_, data| vec![true; data.len()],
                &ClutterParams::default(),
                &cancel,
                &|_, _| {},
            )
            .unwrap()
        };
        let result = run();
        eprintln!(
            "clutter {name}: {} points, {} objects, {} structure, {} candidates",
            points.len(),
            result.objects.len(),
            result.structure,
            result.candidates
        );
        group.throughput(Throughput::Elements(points.len() as u64));
        group.bench_function(name, |b| b.iter(run));
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
