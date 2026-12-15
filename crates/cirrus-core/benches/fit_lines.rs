//! Cost of `fit_lines` on a 1,000,000-point room slice scaled to 20 x 15 m.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::section::fit_lines;
use criterion::{criterion_group, criterion_main, Criterion};

/// Four walls with a deterministic +-3 mm perpendicular ripple.
fn room(n: usize) -> Vec<[f64; 2]> {
    let walls = [
        ([0.0, 0.0], [20.0, 0.0]),
        ([20.0, 0.0], [20.0, 15.0]),
        ([20.0, 15.0], [0.0, 15.0]),
        ([0.0, 15.0], [0.0, 0.0]),
    ];
    let mut state = 12345u64;
    (0..n)
        .map(|k| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let o = ((state >> 33) as f64 / (1u64 << 31) as f64 * 2.0 - 1.0) * 0.003;
            let (a, b) = walls[k % 4];
            let t = (k / 4) as f64 / (n / 4) as f64;
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = f64::hypot(dx, dy);
            [a[0] + dx * t - dy / len * o, a[1] + dy * t + dx / len * o]
        })
        .collect()
}

fn bench(c: &mut Criterion) {
    let pts = room(1_000_000);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut group = c.benchmark_group("fit_lines");
    group.sample_size(10);
    group.bench_function("room_1m", |b| {
        b.iter(|| fit_lines(&pts, 0.01, 0.20, &cancel).unwrap())
    });
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
