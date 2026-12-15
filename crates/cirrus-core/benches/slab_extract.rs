//! Cost of `extract_slab` for a 0.05 m horizontal slab through 10M points.
//!
//! Benches cannot see test-only helpers, so the fixture is a binary PLY
//! written once into a temp directory by this file, then converted once.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::convert::{convert, CancelToken, ConvertOptions};
use cirrus_core::edits::ClipFrame;
use cirrus_core::export::ExportCloud;
use cirrus_core::section::{extract_slab, SlabCloud};
use cirrus_core::Octree;
use criterion::{criterion_group, criterion_main, Criterion};

const POINTS: usize = 10_000_000;

/// Writes binary-little-endian PLY with float64 xyz in a 200 m cube.
fn write_fixture(path: &Path) {
    let mut file = std::io::BufWriter::with_capacity(8 << 20, std::fs::File::create(path).unwrap());
    write!(
        file,
        "ply\nformat binary_little_endian 1.0\nelement vertex {POINTS}\n\
         property float64 x\nproperty float64 y\nproperty float64 z\nend_header\n"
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
        for v in [next() * 200.0, next() * 200.0, next() * 200.0] {
            file.write_all(&v.to_le_bytes()).unwrap();
        }
    }
    file.flush().unwrap();
}

fn bench(c: &mut Criterion) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bench.ply");
    write_fixture(&input);
    let output = dir.path().join("bench.octree");
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let options = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: None,
        force: true,
        normals: Default::default(),
    };
    convert(&options, &|_| {}, &cancel).unwrap();
    let octree = Octree::open(&output).unwrap();
    let offset = octree.metadata().offset;
    // Local to world is a translation by the offset.
    let to_world = [
        [1.0, 0.0, 0.0, offset[0]],
        [0.0, 1.0, 0.0, offset[1]],
        [0.0, 0.0, 1.0, offset[2]],
    ];
    let cloud = SlabCloud {
        cloud: ExportCloud {
            octree: Arc::new(octree),
            layers: Vec::new(),
            local_to_world: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [offset[0], offset[1], offset[2], 1.0],
            ],
            fields: Vec::new(),
        },
        visible: (0..256).collect(),
        clip: None,
        scene_clip: None,
        slab: ClipFrame::new(
            [-1.0, -1.0, 99.975],
            [201.0, 201.0, 100.025],
            0.0,
            to_world,
            true,
        ),
    };
    let to_uv = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
    let mut group = c.benchmark_group("slab_extract");
    group.sample_size(10);
    group.bench_function("ply_10m", |b| {
        b.iter(|| extract_slab(std::slice::from_ref(&cloud), to_uv, &cancel).unwrap())
    });
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
