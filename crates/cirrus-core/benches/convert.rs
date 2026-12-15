//! Convert throughput on 10M synthetic points.
//!
//! Benches cannot see test-only helpers, so the fixture is a binary PLY
//! written once into a temp directory by this file.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use cirrus_core::convert::{convert, CancelToken, ConvertOptions, Progress};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};

const POINTS: usize = 10_000_000;

/// Writes binary-little-endian PLY with float64 xyz and uchar rgb.
fn write_fixture(path: &Path) {
    let mut file = std::io::BufWriter::with_capacity(8 << 20, std::fs::File::create(path).unwrap());
    write!(
        file,
        "ply\nformat binary_little_endian 1.0\nelement vertex {POINTS}\n\
         property float64 x\nproperty float64 y\nproperty float64 z\n\
         property uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n"
    )
    .unwrap();

    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / ((1u64 << 53) as f64)
    };
    for _ in 0..POINTS {
        let x = 500_000.0 + next() * 200.0;
        let y = 4_000_000.0 + next() * 200.0;
        let z = 100.0 + next() * 200.0;
        file.write_all(&x.to_le_bytes()).unwrap();
        file.write_all(&y.to_le_bytes()).unwrap();
        file.write_all(&z.to_le_bytes()).unwrap();
        file.write_all(&[
            (next() * 255.0) as u8,
            (next() * 255.0) as u8,
            (next() * 255.0) as u8,
        ])
        .unwrap();
    }
    file.flush().unwrap();
}

fn bench_convert(c: &mut Criterion) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bench.ply");
    write_fixture(&input);
    let output = dir.path().join("bench.octree");

    let opts = ConvertOptions {
        inputs: vec![input],
        output,
        spacing: None,
        memory_budget: None,
        threads: None,
        force: true,
        normals: Default::default(),
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let sink = |_progress: Progress| {};

    let mut group = c.benchmark_group("convert");
    group.sample_size(10);
    group.warm_up_time(Duration::from_secs(1));
    group.measurement_time(Duration::from_secs(120));
    group.throughput(Throughput::Elements(POINTS as u64));
    group.bench_function("ply_10m", |bencher| {
        bencher.iter(|| convert(&opts, &sink, &cancel).unwrap())
    });
    group.finish();
}

criterion_group!(benches, bench_convert);
criterion_main!(benches);
