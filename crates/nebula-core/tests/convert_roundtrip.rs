//! End-to-end conversion, validation, cancellation, and spacing behavior.

mod common;

use common::{
    random_cloud, write_e57, write_las, write_laz, write_ply_ascii, write_ply_binary, TestPoint,
};
use nebula_core::convert::{convert, CancelToken, ConvertOptions, NormalsMode, Pass, Progress};
use nebula_core::format::metadata::Quantizer;
use nebula_core::source::open_source;
use nebula_core::{Descend, Error, Octree};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

const UTM_MIN: [f64; 3] = [500_000.0, 4_000_000.0, 100.0];
const EDGE: f64 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct RecordKey {
    position: [i32; 3],
    rgb: [u16; 3],
    intensity: u16,
}

fn cloud(n: usize, seed: u64) -> Vec<TestPoint> {
    let bbox = nebula_core::Aabb::new(
        UTM_MIN,
        [UTM_MIN[0] + EDGE, UTM_MIN[1] + EDGE, UTM_MIN[2] + EDGE],
    );
    random_cloud(n, seed, bbox)
}

fn noop(_progress: Progress) {}

fn options(input: &Path, output: PathBuf) -> ConvertOptions {
    ConvertOptions {
        inputs: vec![input.to_path_buf()],
        output,
        spacing: None,
        memory_budget: None,
        threads: Some(2),
        force: false,
        normals: Default::default(),
    }
}

fn source_records(path: &Path, quantizer: &Quantizer) -> HashMap<RecordKey, usize> {
    let mut source = open_source(path).unwrap();
    let mut records = HashMap::new();
    source
        .read_batches(8_192, &mut |batch| {
            let rgb = batch.rgb.as_ref().expect("fixture rgb");
            let intensity = batch.intensity.as_ref().expect("fixture intensity");
            for index in 0..batch.len() {
                let key = RecordKey {
                    position: quantizer.quantize(batch.xyz[index]),
                    rgb: rgb[index],
                    intensity: intensity[index],
                };
                *records.entry(key).or_default() += 1;
            }
            Ok(())
        })
        .unwrap();
    records
}

fn octree_records(octree: &Octree) -> HashMap<RecordKey, usize> {
    let quantizer = *octree.quantizer();
    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    let mut records = HashMap::new();
    for id in ids {
        let node = octree.node(id);
        let data = octree.read_node(id).unwrap();
        assert_eq!(
            data.len() as u32,
            node.num_points,
            "{}",
            octree.node_name(id)
        );
        let rgb = data.rgb.as_ref().expect("output rgb");
        let intensity = data.intensity.as_ref().expect("output intensity");
        for index in 0..data.len() {
            let local = data.positions[index];
            let global = [
                local[0] as f64 + quantizer.offset[0],
                local[1] as f64 + quantizer.offset[1],
                local[2] as f64 + quantizer.offset[2],
            ];
            let key = RecordKey {
                position: quantizer.quantize(global),
                rgb: rgb[index],
                intensity: intensity[index],
            };
            *records.entry(key).or_default() += 1;
        }
    }
    records
}

fn assert_roundtrip(input: &Path) {
    let output = input.parent().unwrap().join("out.octree");
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let report = convert(&options(input, output.clone()), &noop, &cancel).unwrap();
    let octree = Octree::open(&output).unwrap();
    let metadata = octree.metadata();

    assert_eq!(report.output, output);
    assert_eq!(report.points, metadata.points);
    assert_eq!(metadata.version, "2.0");
    assert_eq!(metadata.encoding, "DEFAULT");
    assert!(metadata.sources[0].matches_disk());

    let mut seen = HashSet::new();
    let mut hierarchy_points = 0u64;
    octree.traverse(|node| {
        assert!(
            seen.insert(node.id),
            "{} visited twice",
            octree.node_name(node.id)
        );
        hierarchy_points += node.num_points as u64;
        Descend::Yes
    });
    assert_eq!(seen.len(), octree.node_count_loaded());
    assert_eq!(hierarchy_points, metadata.points);

    let quantizer = *octree.quantizer();
    assert_eq!(octree_records(&octree), source_records(input, &quantizer));
}

fn assert_spacing_in_every_inner_node(octree: &Octree) {
    let metadata = octree.metadata();
    let quantizer = *octree.quantizer();
    let mut inner_levels = HashSet::new();
    octree.traverse(|node| {
        if node.child_mask != 0 {
            inner_levels.insert(node.level);
            let spacing = metadata.level_spacing(node.level);
            let resolution = (node.bbox.size()[0] / spacing).ceil().max(1.0) as i64;
            let mut cells = HashSet::new();
            let data = octree.read_node(node.id).unwrap();
            for local in data.positions {
                let global = [
                    local[0] as f64 + quantizer.offset[0],
                    local[1] as f64 + quantizer.offset[1],
                    local[2] as f64 + quantizer.offset[2],
                ];
                let mut cell = [0i64; 3];
                for axis in 0..3 {
                    cell[axis] = ((global[axis] - node.bbox.min[axis]) / spacing)
                        .floor()
                        .clamp(0.0, (resolution - 1) as f64)
                        as i64;
                }
                assert!(cells.insert(cell), "duplicate cell at level {}", node.level);
            }
        }
        Descend::Yes
    });
    assert!(
        inner_levels.len() >= 2,
        "expected multiple inner levels, got {inner_levels:?}"
    );
}

#[test]
fn las_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.las");
    write_las(&path, &cloud(50_000, 1));
    assert_roundtrip(&path);
}

#[test]
fn laz_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.laz");
    write_laz(&path, &cloud(50_000, 2));
    assert_roundtrip(&path);
}

#[test]
fn e57_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.e57");
    write_e57(&path, &cloud(50_000, 3), None);
    assert_roundtrip(&path);
}

#[test]
fn binary_ply_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.ply");
    write_ply_binary(&path, &cloud(50_000, 4));
    assert_roundtrip(&path);
}

#[test]
fn ascii_ply_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("in.ply");
    write_ply_ascii(&path, &cloud(50_000, 5));
    assert_roundtrip(&path);
}

#[test]
fn custom_coarser_and_finer_spacing_apply_at_multiple_levels() {
    for (seed, spacing) in [(31, EDGE / 32.0), (32, EDGE / 256.0)] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.ply");
        write_ply_binary(&input, &cloud(100_000, seed));
        let output = dir.path().join("out.octree");
        let mut opts = options(&input, output.clone());
        opts.spacing = Some(spacing);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let report = convert(&opts, &noop, &cancel).unwrap();
        let octree = Octree::open(&output).unwrap();
        assert_eq!(octree.metadata().spacing, spacing);
        assert_eq!(report.points, 100_000);
        assert_eq!(
            octree_records(&octree),
            source_records(&input, octree.quantizer())
        );
        assert_spacing_in_every_inner_node(&octree);
    }
}

#[test]
fn coincident_cloud_converts_with_default_spacing() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("point.ply");
    let point = TestPoint {
        xyz: [1.25, -2.5, 3.75],
        rgb: [257, 514, 771],
        intensity: 42,
    };
    write_ply_binary(&input, &[point; 32]);
    let output = dir.path().join("out.octree");
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let report = convert(&options(&input, output.clone()), &noop, &cancel).unwrap();
    assert_eq!(report.points, 32);
    assert_eq!(Octree::open(&output).unwrap().metadata().points, 32);
}

#[test]
fn cancellation_after_indexing_leaves_closed_partial_and_no_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.las");
    write_las(&input, &cloud(50_000, 6));
    let output = dir.path().join("out.octree");
    let partial = dir.path().join("out.octree.partial");
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let sink = move |progress: Progress| {
        if progress.pass == Pass::Indexing {
            flag.store(true, Ordering::Relaxed);
        }
    };

    let error = convert(&options(&input, output.clone()), &sink, &cancel).unwrap_err();

    assert!(matches!(error, Error::Cancelled));
    assert!(partial.is_dir());
    assert!(!output.exists());
    std::fs::remove_dir_all(partial).expect("writer must be joined and octree.bin closed");
}

#[test]
fn cancellation_during_chunking_leaves_partial_and_no_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.ply");
    write_ply_binary(&input, &cloud(50_000, 60));
    let output = dir.path().join("out.octree");
    let partial = dir.path().join("out.octree.partial");
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let sink = move |progress: Progress| {
        if progress.pass == Pass::Chunking {
            flag.store(true, Ordering::Relaxed);
        }
    };

    let error = convert(&options(&input, output.clone()), &sink, &cancel).unwrap_err();

    assert!(matches!(error, Error::Cancelled));
    assert!(partial.is_dir());
    assert!(!output.exists());
}

#[test]
fn cancellation_from_bounds_callback_leaves_partial_and_no_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.ply");
    write_ply_binary(&input, &cloud(1_000, 59));
    let output = dir.path().join("out.octree");
    let partial = dir.path().join("out.octree.partial");
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let sink = move |progress: Progress| {
        if progress.pass == Pass::Bounds {
            flag.store(true, Ordering::Relaxed);
        }
    };

    let error = convert(&options(&input, output.clone()), &sink, &cancel).unwrap_err();

    assert!(matches!(error, Error::Cancelled));
    assert!(partial.is_dir());
    assert!(!output.exists());
}

#[test]
fn source_read_failure_leaves_partial_and_no_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("truncated.ply");
    std::fs::write(
        &input,
        b"ply\nformat binary_little_endian 1.0\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nend_header\n",
    )
    .unwrap();
    let output = dir.path().join("out.octree");
    let partial = dir.path().join("out.octree.partial");
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));

    assert!(convert(&options(&input, output.clone()), &noop, &cancel).is_err());
    assert!(partial.is_dir());
    assert!(!output.exists());
}

#[test]
fn force_preserves_existing_output_when_source_read_fails() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("truncated.ply");
    std::fs::write(
        &input,
        b"ply\nformat binary_little_endian 1.0\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nend_header\n",
    )
    .unwrap();
    let output = dir.path().join("out.octree");
    std::fs::create_dir(&output).unwrap();
    std::fs::write(output.join("KEEP"), b"old output").unwrap();
    let partial = dir.path().join("out.octree.partial");
    let mut opts = options(&input, output.clone());
    opts.force = true;
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));

    assert!(convert(&opts, &noop, &cancel).is_err());
    assert_eq!(std::fs::read(output.join("KEEP")).unwrap(), b"old output");
    assert!(partial.is_dir());
}

#[test]
fn cancellation_from_finalize_callback_prevents_publication() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.ply");
    write_ply_binary(&input, &cloud(20_000, 61));
    let output = dir.path().join("out.octree");
    let partial = dir.path().join("out.octree.partial");
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let sink = move |progress: Progress| {
        if progress.pass == Pass::Finalize {
            flag.store(true, Ordering::Relaxed);
        }
    };

    let error = convert(&options(&input, output.clone()), &sink, &cancel).unwrap_err();

    assert!(matches!(error, Error::Cancelled));
    assert!(partial.is_dir());
    assert!(!output.exists());
}

#[test]
fn force_replaces_an_existing_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.las");
    write_las(&input, &cloud(20_000, 7));
    let output = dir.path().join("out.octree");
    let mut opts = options(&input, output.clone());
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    convert(&opts, &noop, &cancel).unwrap();
    std::fs::write(output.join("STALE"), b"x").unwrap();

    assert!(
        matches!(convert(&opts, &noop, &cancel), Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::AlreadyExists)
    );
    opts.force = true;
    convert(&opts, &noop, &cancel).unwrap();
    assert!(!output.join("STALE").exists());
}

#[test]
fn invalid_options_do_not_delete_forced_output() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.ply");
    write_ply_binary(&input, &cloud(10, 8));
    let output = dir.path().join("out.octree");
    std::fs::create_dir(&output).unwrap();
    std::fs::write(output.join("KEEP"), b"x").unwrap();
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));

    for spacing in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let mut opts = options(&input, output.clone());
        opts.spacing = Some(spacing);
        opts.force = true;
        assert!(convert(&opts, &noop, &cancel).is_err());
        assert!(output.join("KEEP").is_file());
    }
    let mut opts = options(&input, output.clone());
    opts.threads = Some(0);
    opts.force = true;
    assert!(convert(&opts, &noop, &cancel).is_err());
    assert!(output.join("KEEP").is_file());
}

#[test]
fn impossible_grid_and_quantization_ranges_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));

    let input = dir.path().join("grid.ply");
    write_ply_binary(&input, &cloud(10, 81));
    let mut opts = options(&input, dir.path().join("grid.octree"));
    opts.spacing = Some(1e-20);
    opts.memory_budget = Some(16 * 1024 * 1024);
    assert!(matches!(
        convert(&opts, &noop, &cancel),
        Err(Error::OutOfMemory { .. })
    ));

    let wide = dir.path().join("wide.ply");
    let points = [
        TestPoint {
            xyz: [-2_000_000_000.0; 3],
            rgb: [0; 3],
            intensity: 0,
        },
        TestPoint {
            xyz: [2_000_000_000.0; 3],
            rgb: [u16::MAX; 3],
            intensity: u16::MAX,
        },
    ];
    write_ply_binary(&wide, &points);
    assert!(matches!(
        convert(
            &options(&wide, dir.path().join("wide.octree")),
            &noop,
            &cancel
        ),
        Err(Error::Format { .. })
    ));
}

#[test]
fn force_preserves_existing_output_for_impossible_grid_and_quantization() {
    let dir = tempfile::tempdir().unwrap();
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));

    let grid_input = dir.path().join("grid.ply");
    write_ply_binary(&grid_input, &cloud(10, 92));
    let grid_output = dir.path().join("grid.octree");
    std::fs::create_dir(&grid_output).unwrap();
    std::fs::write(grid_output.join("KEEP"), b"old grid output").unwrap();
    let mut grid_opts = options(&grid_input, grid_output.clone());
    grid_opts.spacing = Some(1e-20);
    grid_opts.memory_budget = Some(16 * 1024 * 1024);
    grid_opts.force = true;

    assert!(matches!(
        convert(&grid_opts, &noop, &cancel),
        Err(Error::OutOfMemory { .. })
    ));
    assert_eq!(
        std::fs::read(grid_output.join("KEEP")).unwrap(),
        b"old grid output"
    );
    assert!(dir.path().join("grid.octree.partial").is_dir());

    let wide_input = dir.path().join("wide.ply");
    let points = [
        TestPoint {
            xyz: [-2_000_000_000.0; 3],
            rgb: [0; 3],
            intensity: 0,
        },
        TestPoint {
            xyz: [2_000_000_000.0; 3],
            rgb: [u16::MAX; 3],
            intensity: u16::MAX,
        },
    ];
    write_ply_binary(&wide_input, &points);
    let wide_output = dir.path().join("wide.octree");
    std::fs::create_dir(&wide_output).unwrap();
    std::fs::write(wide_output.join("KEEP"), b"old wide output").unwrap();
    let mut wide_opts = options(&wide_input, wide_output.clone());
    wide_opts.force = true;

    assert!(matches!(
        convert(&wide_opts, &noop, &cancel),
        Err(Error::Format { .. })
    ));
    assert_eq!(
        std::fs::read(wide_output.join("KEEP")).unwrap(),
        b"old wide output"
    );
    assert!(dir.path().join("wide.octree.partial").is_dir());
}

#[test]
fn each_conversion_honors_its_local_thread_count() {
    for (seed, threads) in [(82, 1usize), (83, 3usize)] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.ply");
        write_ply_binary(&input, &cloud(1_000, seed));
        let mut opts = options(&input, dir.path().join("out.octree"));
        opts.threads = Some(threads);
        let observed = AtomicUsize::new(0);
        let sink = |progress: Progress| {
            if progress.pass == Pass::Bounds {
                observed.store(rayon::current_num_threads(), Ordering::Relaxed);
            }
        };
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));

        convert(&opts, &sink, &cancel).unwrap();

        assert_eq!(observed.load(Ordering::Relaxed), threads);
    }
}

#[test]
fn force_rejects_input_inside_output_before_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.octree");
    std::fs::create_dir(&output).unwrap();
    let input = output.join("input.ply");
    write_ply_binary(&input, &cloud(10, 9));
    let mut opts = options(&input, output.clone());
    opts.force = true;
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));

    assert!(convert(&opts, &noop, &cancel).is_err());
    assert!(input.is_file());
}

#[test]
fn force_rejects_input_inside_partial_before_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.octree");
    let partial = dir.path().join("out.octree.partial");
    std::fs::create_dir(&partial).unwrap();
    let input = partial.join("input.ply");
    write_ply_binary(&input, &cloud(10, 91));
    let mut opts = options(&input, output);
    opts.force = true;
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));

    assert!(convert(&opts, &noop, &cancel).is_err());
    assert!(input.is_file());
}

#[cfg(windows)]
#[test]
fn force_rejects_partial_junction_inside_output_before_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.ply");
    write_ply_binary(&input, &cloud(10, 93));
    let output = dir.path().join("out.octree");
    let staging = output.join("staging");
    let partial = dir.path().join("out.octree.partial");
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(output.join("KEEP"), b"old output").unwrap();
    std::fs::write(staging.join("KEEP_STAGING"), b"old staging").unwrap();
    let status = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&partial)
        .arg(&staging)
        .status()
        .unwrap();
    assert!(status.success());
    let mut opts = options(&input, output.clone());
    opts.force = true;
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));

    let error = convert(&opts, &noop, &cancel).unwrap_err();
    assert!(
        matches!(error, Error::Format { path, detail } if path == output && detail.contains("overlapping"))
    );
    assert_eq!(std::fs::read(output.join("KEEP")).unwrap(), b"old output");
    assert_eq!(
        std::fs::read(staging.join("KEEP_STAGING")).unwrap(),
        b"old staging"
    );

    std::fs::remove_dir(&partial).unwrap();
}

fn write_las_classes(path: &Path, classes: &[u8]) {
    let mut builder = las::Builder::from((1, 4));
    builder.point_format = las::point::Format::new(2).expect("las point format 2");
    builder.transforms = las::Vector {
        x: las::Transform {
            scale: 0.001,
            offset: UTM_MIN[0],
        },
        y: las::Transform {
            scale: 0.001,
            offset: UTM_MIN[1],
        },
        z: las::Transform {
            scale: 0.001,
            offset: UTM_MIN[2],
        },
    };
    let header = builder.into_header().expect("las header");
    let mut writer = las::Writer::from_path(path, header).expect("open las writer");
    for (i, class) in classes.iter().enumerate() {
        let point = las::Point {
            x: UTM_MIN[0] + i as f64,
            y: UTM_MIN[1] + i as f64 * 2.0,
            z: UTM_MIN[2] + i as f64 * 3.0,
            color: Some(las::Color::default()),
            classification: las::point::Classification::new(*class).expect("classification"),
            ..Default::default()
        };
        writer.write_point(point).expect("write las point");
    }
    writer.close().expect("close las writer");
}

fn convert_las_classes(classes: &[u8]) -> (tempfile::TempDir, Octree) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in.las");
    let output = dir.path().join("out.octree");
    write_las_classes(&input, classes);
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    convert(&options(&input, output.clone()), &noop, &cancel).unwrap();
    (dir, Octree::open(&output).unwrap())
}

fn class_histogram(octree: &Octree) -> Vec<i64> {
    let attribute = octree
        .metadata()
        .attributes
        .iter()
        .find(|attribute| attribute.name == "classification")
        .expect("classification attribute");
    attribute.histogram.clone()
}

#[test]
fn las_classification_survives_conversion() {
    let (_dir, octree) = convert_las_classes(&[2, 6, 6, 18]);
    let histogram = class_histogram(&octree);
    assert_eq!(histogram.len(), 256);
    assert_eq!(
        (histogram[2], histogram[6], histogram[18]),
        (1, 2, 1),
        "{histogram:?}"
    );
    assert_eq!(histogram.iter().sum::<i64>(), 4);

    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    let mut codes = Vec::new();
    for id in ids {
        codes.extend(octree.read_node(id).unwrap().classification.expect("codes"));
    }
    codes.sort_unstable();
    assert_eq!(codes, vec![2, 6, 6, 18]);
}

#[test]
fn all_zero_classification_has_one_bin() {
    let (_dir, octree) = convert_las_classes(&[0, 0, 0]);
    let histogram = class_histogram(&octree);
    assert_eq!(histogram[0], 3);
    assert_eq!(histogram.iter().sum::<i64>(), 3);
}

#[test]
fn merge_with_ply_fills_classification_zero() {
    let dir = tempfile::tempdir().unwrap();
    let las = dir.path().join("a.las");
    let ply = dir.path().join("b.ply");
    write_las_classes(&las, &[2, 6, 6, 18]);
    let ply_points = cloud(100, 3);
    write_ply_ascii(&ply, &ply_points);
    let output = dir.path().join("out.octree");
    let mut opts = options(&las, output.clone());
    opts.inputs.push(ply);
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    convert(&opts, &noop, &cancel).unwrap();
    let octree = Octree::open(&output).unwrap();

    let total = 4 + ply_points.len() as i64;
    let histogram = class_histogram(&octree);
    assert_eq!(histogram.iter().sum::<i64>(), total);
    assert_eq!(
        (histogram[0], histogram[2], histogram[6], histogram[18]),
        (ply_points.len() as i64, 1, 2, 1),
        "{histogram:?}"
    );

    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    let mut codes = Vec::new();
    for id in ids {
        codes.extend(octree.read_node(id).unwrap().classification.expect("codes"));
    }
    codes.sort_unstable();
    assert_eq!(codes.len() as i64, total);
    assert_eq!(&codes[codes.len() - 4..], &[2, 6, 6, 18]);
    assert!(codes[..codes.len() - 4].iter().all(|code| *code == 0));
}

#[test]
fn flat_cloud_overfilling_one_chunk_is_chunked_deeper() {
    // A drone capture is a surface: every point lands in the bottom cells of
    // the chunk grid, so a chunk can hold far more than its 3D share.
    let bbox = nebula_core::Aabb::new(
        UTM_MIN,
        [UTM_MIN[0] + EDGE, UTM_MIN[1] + EDGE, UTM_MIN[2] + 1.0],
    );
    let points = random_cloud(300_000, 7, bbox);
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("flat.ply");
    write_ply_binary(&input, &points);
    let mut opts = options(&input, dir.path().join("flat.octree"));
    opts.memory_budget = Some(96 * 1024 * 1024);
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let report = convert(&opts, &noop, &cancel).unwrap();
    assert_eq!(report.points, 300_000);
    let octree = Octree::open(&opts.output).unwrap();
    let quantizer = *octree.quantizer();
    assert_eq!(octree_records(&octree), source_records(&input, &quantizer));
}

/// Unit normal of the test plane `z = 0.3x + 0.1y`.
const PLANE_NORMAL: [f64; 3] = [-0.286_038_9, -0.095_346_3, 0.953_462_6];

/// `n` random points on the test plane over `side × side` metres.
fn plane(n: usize, side: f64, seed: u64) -> Vec<[f64; 3]> {
    let mut rng = common::Rng::new(seed);
    (0..n)
        .map(|_| {
            let (x, y) = (rng.next_unit() * side, rng.next_unit() * side);
            [x, y, 0.3 * x + 0.1 * y]
        })
        .collect()
}

/// Binary PLY of positions, with the same normal on every point if given.
fn write_plane_ply(path: &Path, points: &[[f64; 3]], normal: Option<[f32; 3]>) {
    use std::io::Write;
    let mut header = format!(
        "ply\nformat binary_little_endian 1.0\nelement vertex {}\n\
         property double x\nproperty double y\nproperty double z\n",
        points.len()
    );
    if normal.is_some() {
        header.push_str("property float nx\nproperty float ny\nproperty float nz\n");
    }
    header.push_str("end_header\n");
    let mut bytes = header.into_bytes();
    for p in points {
        p.iter().for_each(|v| bytes.extend(v.to_le_bytes()));
        if let Some(n) = normal {
            n.iter().for_each(|v| bytes.extend(v.to_le_bytes()));
        }
    }
    std::fs::File::create(path)
        .unwrap()
        .write_all(&bytes)
        .unwrap();
}

fn convert_plane(
    points: &[[f64; 3]],
    normal: Option<[f32; 3]>,
    mode: NormalsMode,
) -> (tempfile::TempDir, Octree) {
    convert_plane_with(points, normal, mode, None)
}

fn convert_plane_with(
    points: &[[f64; 3]],
    normal: Option<[f32; 3]>,
    mode: NormalsMode,
    budget: Option<u64>,
) -> (tempfile::TempDir, Octree) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("plane.ply");
    write_plane_ply(&input, points, normal);
    let mut opts = options(&input, dir.path().join("plane.octree"));
    opts.normals = mode;
    opts.memory_budget = budget;
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    convert(&opts, &noop, &cancel).unwrap();
    let octree = Octree::open(&opts.output).unwrap();
    (dir, octree)
}

/// Every point of every node, as (local position, normal).
fn points_and_normals(octree: &Octree) -> Vec<([f32; 3], [f32; 3])> {
    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    ids.into_iter()
        .flat_map(|id| {
            let data = octree.read_node(id).unwrap();
            let normals = data.normals.expect("normal attribute");
            data.positions.into_iter().zip(normals).collect::<Vec<_>>()
        })
        .collect()
}

fn plane_dot(n: [f32; 3]) -> f64 {
    (0..3)
        .map(|a| n[a] as f64 * PLANE_NORMAL[a])
        .sum::<f64>()
        .abs()
}

#[test]
fn convert_with_normals_writes_the_attribute() {
    let (_dir, octree) = convert_plane(&plane(20_000, 20.0, 3), None, NormalsMode::Estimate);
    let attribute = octree
        .metadata()
        .attributes
        .iter()
        .find(|a| a.name == "normal")
        .expect("normal attribute");
    assert_eq!(
        attribute.attr_type,
        nebula_core::format::metadata::AttributeType::Float
    );
    assert_eq!(attribute.num_elements, 3);
    assert_eq!(attribute.min, vec![-1.0; 3]);
    assert_eq!(attribute.max, vec![1.0; 3]);
    let root = octree.read_node(octree.root()).unwrap();
    let mut leaf = octree.root();
    while let Some(child) = octree.children(leaf).next() {
        leaf = child;
    }
    let leaf = octree.read_node(leaf).unwrap();
    for data in [root, leaf] {
        for n in data.normals.unwrap() {
            assert!(n == [0.0; 3] || plane_dot(n) > 0.99, "{n:?}");
        }
    }
}

#[test]
fn normals_are_continuous_across_chunks() {
    // The budget forces chunk level >= 1 (see the flat-cloud test), so the
    // mid planes x = edge / 2 and y = edge / 2 are chunk faces.
    let (_dir, octree) = convert_plane_with(
        &plane(300_000, 200.0, 5),
        None,
        NormalsMode::Estimate,
        Some(96 * 1024 * 1024),
    );
    let half = (octree.metadata().cube_edge() / 2.0) as f32;
    let spacing = octree.metadata().spacing as f32;
    let mut near = 0;
    for (p, n) in points_and_normals(&octree) {
        if (p[0] - half).abs() < spacing || (p[1] - half).abs() < spacing {
            near += 1;
            assert!(plane_dot(n) > 0.99, "{p:?} {n:?}");
        }
    }
    assert!(near > 1_000, "{near}");
}

#[test]
fn source_normals_are_kept_unless_recomputed() {
    let points = plane(5_000, 20.0, 9);
    let (_dir, kept) = convert_plane(&points, Some([0.0, 0.0, 1.0]), NormalsMode::Estimate);
    for (_, n) in points_and_normals(&kept) {
        assert_eq!(n, [0.0, 0.0, 1.0]);
    }
    let (_dir2, recomputed) = convert_plane(&points, Some([0.0, 0.0, 1.0]), NormalsMode::Recompute);
    for (_, n) in points_and_normals(&recomputed) {
        assert!(plane_dot(n) > 0.99, "{n:?}");
    }
}

#[test]
fn normals_pass_respects_the_memory_budget() {
    // The smallest budget a successful conversion test uses. The gate never
    // grants more than the budget, so converting proves every reservation fit.
    let (_dir, octree) = convert_plane_with(
        &plane(300_000, 200.0, 11),
        None,
        NormalsMode::Estimate,
        Some(96 * 1024 * 1024),
    );
    assert_eq!(octree.metadata().points, 300_000);
}

#[test]
fn old_octree_without_normals_still_opens() {
    let (_dir, octree) = convert_plane(&plane(5_000, 20.0, 13), None, NormalsMode::Off);
    assert!(octree.layout().normal.is_none());
    assert!(!octree
        .metadata()
        .attributes
        .iter()
        .any(|a| a.name == "normal"));
    let data = octree.read_node(octree.root()).unwrap();
    assert!(data.normals.is_none());
    assert!(!data.is_empty());
}
