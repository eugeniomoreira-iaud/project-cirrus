use super::*;
use crate::convert::chunker::{chunk_sources, AttrStats, ChunkLimits, ChunkResult};
use crate::convert::progress::Progress;

use crate::convert::test_support::{random_points, MemSource};
use crate::convert::writer::{OctreeWriter, WRITER_BUFFER_CAPACITY};
use crate::format::hierarchy::TreeNode;
use crate::format::layout::RecordLayout;
use crate::format::metadata::Quantizer;
use crate::format::node::Aabb;
use crate::source::{AttributeSet, PointSource};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

#[test]
fn output_and_partial_paths_must_not_contain_each_other() {
    let output = Path::new("root/cloud.octree");
    let nested = output.join("staging");
    let sibling = Path::new("root/cloud.octree.partial");

    assert!(paths_overlap(output, &nested));
    assert!(paths_overlap(&nested, output));
    assert!(paths_overlap(output, output));
    assert!(!paths_overlap(output, sibling));
}

fn noop(_progress: Progress) {}

struct Fixture {
    _dir: tempfile::TempDir,
    chunks: ChunkResult,
    layout: RecordLayout,
    quantizer: Quantizer,
    cube_local: Aabb,
    out: PathBuf,
}

fn chunked(n: usize, level: u32) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let tmp = dir.path().join("tmp/chunks");
    std::fs::create_dir_all(&tmp).unwrap();
    let attrs = AttributeSet {
        rgb: true,
        intensity: true,
        normals: false,
        classification: false,
        extras: Vec::new(),
    };
    let attributes = attrs.to_attributes();
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let cube = Aabb::new([0.0, 0.0, 0.0], [200.0, 200.0, 200.0]);
    let quantizer = Quantizer {
        offset: cube.min,
        scale: [0.001, 0.001, 0.001],
    };
    let points = random_points(n, 11, Aabb::new([0.5, 0.5, 0.5], [199.5, 199.5, 199.5]));
    let sources: Vec<Box<dyn PointSource>> =
        vec![Box::new(MemSource::new("a.las", &points, 16_384, true))];
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let chunks = chunk_sources(
        sources,
        &attrs,
        &layout,
        &quantizer,
        &cube,
        n as u64,
        level,
        ChunkLimits::default(),
        &tmp,
        &noop,
        &cancel,
    )
    .unwrap();
    let out = dir.path().to_path_buf();
    Fixture {
        _dir: dir,
        chunks,
        layout,
        quantizer,
        cube_local: cube,
        out,
    }
}

fn manual_chunk(points: usize, record_size: usize) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let tmp = dir.path().join("tmp/chunks");
    std::fs::create_dir_all(&tmp).unwrap();
    let path = tmp.join("r.bin");
    let layout = RecordLayout {
        record_size,
        position: 0,
        rgb: None,
        intensity: None,
        normal: None,
        classification: None,
        extras: Vec::new(),
    };
    let quantizer = Quantizer {
        offset: [0.0; 3],
        scale: [0.001; 3],
    };
    let mut records = Vec::with_capacity(points * record_size);
    for index in 0..points {
        let value = (index % 100_000) as i32;
        layout.write_record(&mut records, [value; 3], None, None, None, &[]);
    }
    std::fs::write(&path, records).unwrap();
    let chunks = ChunkResult {
        level: 0,
        cells: vec![(0, "r".to_string(), path, points as u64)],
        stats: AttrStats::new(0),
        observed_points: points as u64,
    };
    let out = dir.path().to_path_buf();
    Fixture {
        _dir: dir,
        chunks,
        layout,
        quantizer,
        cube_local: Aabb::new([0.0; 3], [200.0; 3]),
        out,
    }
}

#[test]
fn node_bbox_walks_name_digits() {
    let cube = Aabb::new([0.0, 0.0, 0.0], [8.0, 8.0, 8.0]);
    assert_eq!(node_bbox(&cube, "r").unwrap(), cube);
    assert_eq!(
        node_bbox(&cube, "r0").unwrap(),
        Aabb::new([0.0, 0.0, 0.0], [4.0, 4.0, 4.0])
    );
    assert_eq!(
        node_bbox(&cube, "r7").unwrap(),
        Aabb::new([4.0, 4.0, 4.0], [8.0, 8.0, 8.0])
    );
    assert!(node_bbox(&cube, "rx").is_err());
}

#[test]
fn indexes_every_chunk_and_preserves_all_points() {
    let input_points = 200_000u64;
    let fixture = chunked(input_points as usize, 1);
    let stride = fixture.layout.record_size;
    let mut expected_records: Vec<Vec<u8>> = fixture
        .chunks
        .cells
        .iter()
        .flat_map(|(_, _, path, _)| std::fs::read(path).unwrap())
        .collect::<Vec<_>>()
        .chunks_exact(stride)
        .map(<[u8]>::to_vec)
        .collect();
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let writer = OctreeWriter::new(&fixture.out).unwrap();
    let tx = writer.sender();
    let trees = index_chunks(
        &fixture.chunks,
        &fixture.cube_local,
        &fixture.layout,
        &fixture.quantizer,
        &tx,
        8 * 1024 * 1024 * 1024,
        &noop,
        &cancel,
    )
    .unwrap();
    drop(tx);
    let map = writer.finish().unwrap();

    let octree_bytes = std::fs::read(fixture.out.join("octree.bin")).unwrap();
    let mut actual_records: Vec<Vec<u8>> = octree_bytes
        .chunks_exact(stride)
        .map(<[u8]>::to_vec)
        .chain(
            trees
                .roots
                .values()
                .flat_map(|root| root.records.chunks_exact(stride))
                .map(<[u8]>::to_vec),
        )
        .collect();
    expected_records.sort_unstable();
    actual_records.sort_unstable();
    assert_eq!(actual_records, expected_records, "record multiset changed");

    assert_eq!(trees.skeletons.len(), fixture.chunks.cells.len());
    assert_eq!(trees.roots.len(), fixture.chunks.cells.len());
    assert!(
        trees
            .skeletons
            .values()
            .any(|tree| tree.children.iter().any(Option::is_some)),
        "fixture must produce written descendants"
    );
    assert!(!map.is_empty(), "descendant writer map must not be empty");
    for (_, name, _, _) in &fixture.chunks.cells {
        assert!(
            !map.contains_key(name),
            "chunk root {name} must stay unwritten"
        );
    }
    for tree in trees.skeletons.values() {
        for child in tree.children.iter().flatten() {
            assert_ranges_unset(child);
        }
    }
    let root_capacity: u64 = trees
        .roots
        .values()
        .map(|root| root.records.capacity() as u64)
        .sum();
    assert!(
        trees.retained_bytes >= WRITER_BUFFER_CAPACITY as u64 + root_capacity,
        "retained accounting must include writer buffer and root Vec capacities"
    );
    let written: u64 = trees
        .skeletons
        .values()
        .map(|tree| {
            tree.children
                .iter()
                .flatten()
                .map(|child| sum_tree_points(child))
                .sum::<u64>()
        })
        .sum();
    let retained: u64 = trees
        .roots
        .values()
        .map(|node| node.num_points(&fixture.layout) as u64)
        .sum();
    let stride = fixture.layout.record_size as i64;
    let emitted: u64 = map
        .values()
        .map(|(_, len)| {
            assert_eq!(len % stride, 0, "writer range must hold whole records");
            (len / stride) as u64
        })
        .sum();
    assert_eq!(written, emitted, "skeleton counts must match writer ranges");
    assert_eq!(emitted + retained, input_points);
    for (_, _, path, _) in &fixture.chunks.cells {
        assert!(!path.exists(), "{} was not deleted", path.display());
    }
}

#[test]
fn chunk_larger_than_available_budget_is_an_error() {
    let fixture = manual_chunk(20_000, 12);
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let writer = OctreeWriter::new(&fixture.out).unwrap();
    let tx = writer.sender();
    let err = index_chunks(
        &fixture.chunks,
        &fixture.cube_local,
        &fixture.layout,
        &fixture.quantizer,
        &tx,
        1,
        &noop,
        &cancel,
    )
    .unwrap_err();
    drop(tx);
    writer.finish().unwrap();
    assert!(matches!(err, crate::Error::OutOfMemory { budget: 1, .. }));
}

#[test]
fn wide_record_stride_changes_admission() {
    let fixture = manual_chunk(20_000, 128);
    let file_bytes = 20_000 * 128;
    let narrow = estimate_chunk_memory(20_000, 20_000 * 12, 0);
    let budget = WRITER_BUFFER_CAPACITY as u64 + narrow;
    assert!(estimate_chunk_memory(20_000, file_bytes, 0) > narrow);

    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let writer = OctreeWriter::new(&fixture.out).unwrap();
    let tx = writer.sender();
    let err = index_chunks(
        &fixture.chunks,
        &fixture.cube_local,
        &fixture.layout,
        &fixture.quantizer,
        &tx,
        budget,
        &noop,
        &cancel,
    )
    .unwrap_err();
    drop(tx);
    writer.finish().unwrap();
    assert!(matches!(err, crate::Error::OutOfMemory { .. }));
}

#[test]
fn configured_grid_bytes_are_fully_charged() {
    let default = estimate_chunk_memory_with_grid(20_000, 240_000, 0, 262_144);
    let configured = estimate_chunk_memory_with_grid(20_000, 240_000, 0, 2_097_152);

    assert_eq!(configured - default, 2_097_152 - 262_144);
}

#[test]
fn chunk_batch_limit_uses_widest_original_source_schema() {
    let output_attributes = RecordLayout::standard_attributes(false, false, false, &[]);
    let layout = RecordLayout::from_attributes(&output_attributes).unwrap();
    let infos = vec![SourceInfo {
        path: PathBuf::from("wide.ply"),
        num_points: Some(1),
        bbox: None,
        has_rgb: true,
        has_intensity: true,
        has_normals: true,
        has_classification: false,
        extras: vec!["a".into(), "b".into(), "c".into(), "d".into()],
    }];

    let limits = chunk_limits(500, 1, &infos, &layout);

    assert_eq!(limits.batch_size, 4);
}

#[test]
fn chunk_batch_limit_charges_classification_byte() {
    let output_attributes = RecordLayout::standard_attributes(false, false, false, &[]);
    let layout = RecordLayout::from_attributes(&output_attributes).unwrap();
    let mut info = SourceInfo {
        path: PathBuf::from("wide.las"),
        num_points: Some(1),
        bbox: None,
        has_rgb: true,
        has_intensity: true,
        has_normals: true,
        has_classification: false,
        extras: vec!["a".into(), "b".into(), "c".into(), "d".into()],
    };
    // 60 bytes per point: 240 / 60 = 4; the class byte makes it 61: 240 / 61 = 3.
    assert_eq!(chunk_limits(480, 1, &[info.clone()], &layout).batch_size, 4);
    info.has_classification = true;
    assert_eq!(chunk_limits(480, 1, &[info], &layout).batch_size, 3);
}

#[test]
fn many_small_chunks_charge_metadata_before_file_work() {
    let mut fixture = manual_chunk(1, 12);
    let dir = fixture._dir.path().to_path_buf();
    fixture.chunks.cells = (0..256)
        .map(|index| {
            (
                index,
                format!("r{index:08}"),
                dir.join(format!("missing-{index:08}.bin")),
                1,
            )
        })
        .collect();
    fixture.chunks.observed_points = 256;
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let writer = OctreeWriter::new(&fixture.out).unwrap();
    let tx = writer.sender();
    let budget = WRITER_BUFFER_CAPACITY as u64 + 1024;

    let err = index_chunks(
        &fixture.chunks,
        &fixture.cube_local,
        &fixture.layout,
        &fixture.quantizer,
        &tx,
        budget,
        &noop,
        &cancel,
    )
    .unwrap_err();
    drop(tx);
    writer.finish().unwrap();
    assert!(
        matches!(err, crate::Error::OutOfMemory { .. }),
        "got {err:?}"
    );
}

#[test]
fn malformed_chunk_size_wins_over_budget_error() {
    let mut fixture = manual_chunk(1, 12);
    fixture.chunks.cells[0].3 = 2;
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let writer = OctreeWriter::new(&fixture.out).unwrap();
    let tx = writer.sender();
    let budget = WRITER_BUFFER_CAPACITY as u64 + 128 * 1024;
    let err = index_chunks(
        &fixture.chunks,
        &fixture.cube_local,
        &fixture.layout,
        &fixture.quantizer,
        &tx,
        budget,
        &noop,
        &cancel,
    )
    .unwrap_err();
    drop(tx);
    writer.finish().unwrap();
    assert!(matches!(err, crate::Error::Format { .. }));
    assert!(fixture.chunks.cells[0].2.exists());
}

#[test]
fn writer_failure_preserves_chunk_file() {
    let fixture = manual_chunk(20_000, 12);
    let (tx, rx) = mpsc::sync_channel(1);
    drop(rx);
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let err = index_chunks(
        &fixture.chunks,
        &fixture.cube_local,
        &fixture.layout,
        &fixture.quantizer,
        &tx,
        8 * 1024 * 1024 * 1024,
        &noop,
        &cancel,
    )
    .unwrap_err();
    assert!(matches!(err, crate::Error::Io(_)));
    assert!(fixture.chunks.cells[0].2.exists());
}

#[test]
fn cancellation_set_by_progress_callback_is_observed() {
    let fixture = manual_chunk(1, 12);
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let callback_cancel = cancel.clone();
    let progress = move |_progress: Progress| {
        callback_cancel.store(true, Ordering::Relaxed);
    };
    let writer = OctreeWriter::new(&fixture.out).unwrap();
    let tx = writer.sender();
    let err = index_chunks(
        &fixture.chunks,
        &fixture.cube_local,
        &fixture.layout,
        &fixture.quantizer,
        &tx,
        8 * 1024 * 1024 * 1024,
        &progress,
        &cancel,
    )
    .unwrap_err();
    drop(tx);
    writer.finish().unwrap();
    assert!(matches!(err, crate::Error::Cancelled));
}

#[test]
fn memory_gate_blocks_until_active_reservation_releases() {
    let gate = Arc::new(MemoryGate::new(100));
    gate.acquire(60).unwrap();
    let worker_gate = gate.clone();
    let (started_tx, started_rx) = mpsc::channel();
    let (admitted_tx, admitted_rx) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        started_tx.send(()).unwrap();
        worker_gate.acquire(60).unwrap();
        admitted_tx.send(()).unwrap();
        worker_gate.release(60);
    });

    started_rx.recv().unwrap();
    assert!(matches!(
        admitted_rx.recv_timeout(Duration::from_millis(50)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    gate.release(60);
    admitted_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    worker.join().unwrap();
}

#[test]
fn retained_reservation_makes_impossible_request_fail() {
    let gate = Arc::new(MemoryGate::new(100));
    gate.acquire_reservation(70).unwrap().retain(70).unwrap();
    let err = gate.acquire(40).unwrap_err();
    assert!(matches!(
        err,
        crate::Error::OutOfMemory {
            needed: 110,
            budget: 100
        }
    ));
}

#[test]
fn reservation_drop_releases_after_unwind() {
    let gate = Arc::new(MemoryGate::new(100));
    let panic_gate = gate.clone();
    let result = std::panic::catch_unwind(move || {
        let _reservation = panic_gate.acquire_reservation(100).unwrap();
        panic!("test unwind");
    });
    assert!(result.is_err());
    gate.acquire(100).unwrap();
    gate.release(100);
}

fn sum_tree_points(tree: &TreeNode) -> u64 {
    tree.num_points as u64
        + tree
            .children
            .iter()
            .flatten()
            .map(|child| sum_tree_points(child))
            .sum::<u64>()
}

fn assert_ranges_unset(tree: &TreeNode) {
    assert_eq!(tree.byte_offset, UNSET);
    assert_eq!(tree.byte_size, UNSET);
    for child in tree.children.iter().flatten() {
        assert_ranges_unset(child);
    }
}
