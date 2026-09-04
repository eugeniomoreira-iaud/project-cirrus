mod common;

use std::f64::consts::FRAC_1_SQRT_2;

use cirrus_core::source::open_source;
use cirrus_core::source::E57Source;
use cirrus_core::source::PlySource;
use cirrus_core::source::{AttributeSet, LasSource, PointBatch, PointSource, SourceInfo};
use cirrus_core::Aabb;
use cirrus_core::Error;
use common::{
    assert_same_points, bbox_of, random_cloud, write_e57, write_e57_two_scans, write_las,
    write_laz, write_ply_ascii, write_ply_binary, TestPoint,
};
use e57::{Quaternion, Transform, Translation};
use std::io::Write as _;
use std::sync::{Mutex, Once, OnceLock};
use tempfile::TempDir;

fn test_bbox() -> Aabb {
    Aabb::new([100.0, 200.0, -5.0], [300.0, 400.0, 45.0])
}

fn assert_non_empty(path: &std::path::Path) {
    let len = std::fs::metadata(path)
        .unwrap_or_else(|e| panic!("{path:?} was not created: {e}"))
        .len();
    assert!(len > 0, "{path:?} is empty");
}

fn check_ply(path: &std::path::Path, pts: &[TestPoint], xyz_tol: f64) {
    let mut src = PlySource::open(path).expect("open ply source");
    let info = src.info().clone();
    assert_eq!(info.num_points, Some(pts.len() as u64));
    assert_eq!(info.bbox, None, "a PLY header carries no bounds");
    assert!(info.has_rgb);
    assert!(info.has_intensity);
    assert!(!info.has_normals);
    assert!(info.extras.is_empty());

    let (batches, total) = drain(&mut src, 4096);
    assert_eq!(total, pts.len());

    let (xyz, rgb, intensity) = flatten(&batches);
    let expected_xyz: Vec<[f64; 3]> = pts.iter().map(|p| p.xyz).collect();
    assert_same_points(&expected_xyz, &xyz, xyz_tol);

    for (i, p) in pts.iter().enumerate() {
        let expected = [
            (p.rgb[0] >> 8) * 257,
            (p.rgb[1] >> 8) * 257,
            (p.rgb[2] >> 8) * 257,
        ];
        assert_eq!(rgb[i], expected, "rgb at {i}");
        assert_eq!(intensity[i], p.intensity, "intensity at {i}");
    }
}

#[test]
fn ply_binary_round_trips_ten_thousand_points() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 31, test_bbox());
    let path = dir.path().join("cloud.ply");
    write_ply_binary(&path, &pts);
    check_ply(&path, &pts, 0.0);
}

#[test]
fn ply_ascii_round_trips_ten_thousand_points() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 32, test_bbox());
    let path = dir.path().join("cloud.ply");
    write_ply_ascii(&path, &pts);
    check_ply(&path, &pts, 0.0);
}

#[test]
fn ply_maps_unknown_scalar_properties_to_extras() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("curv.ply");
    let n = 256usize;

    let mut file = std::fs::File::create(&path).expect("create ply");
    let header = format!(
        "ply\n\
         format binary_little_endian 1.0\n\
         element vertex {n}\n\
         property float x\n\
         property float y\n\
         property float z\n\
         property float curvature\n\
         end_header\n"
    );
    file.write_all(header.as_bytes()).expect("write header");
    for i in 0..n {
        for v in [i as f32, (i * 2) as f32, (i * 3) as f32, i as f32 * 0.25] {
            file.write_all(&v.to_le_bytes()).expect("write value");
        }
    }
    drop(file);

    let mut src = PlySource::open(&path).expect("open ply source");
    assert_eq!(src.info().num_points, Some(n as u64));
    assert!(!src.info().has_rgb);
    assert!(!src.info().has_intensity);
    assert_eq!(src.info().extras, vec!["curvature".to_string()]);

    let (batches, total) = drain(&mut src, 100);
    assert_eq!(total, n);

    let mut xyz = Vec::new();
    let mut curvature = Vec::new();
    for b in &batches {
        assert_eq!(b.extras.len(), 1);
        assert_eq!(b.extras[0].0, "curvature");
        xyz.extend_from_slice(&b.xyz);
        curvature.extend_from_slice(&b.extras[0].1);
    }
    for i in 0..n {
        assert_eq!(
            xyz[i],
            [i as f64, (i * 2) as f64, (i * 3) as f64],
            "xyz at {i}"
        );
        assert_eq!(curvature[i], i as f32 * 0.25, "curvature at {i}");
    }
}

#[test]
fn ply_truncated_binary_data_reports_the_file_length() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 33, test_bbox());
    let path = dir.path().join("cut.ply");
    write_ply_binary(&path, &pts);

    let full_len = std::fs::metadata(&path).expect("metadata").len();
    let truncated_len = full_len - 5;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("reopen ply");
    file.set_len(truncated_len).expect("truncate ply");
    drop(file);

    let mut src = PlySource::open(&path).expect("open ply source");
    let err = src
        .read_batches(4096, &mut |_| Ok(()))
        .expect_err("truncated data must fail");

    match err {
        Error::Source {
            file,
            offset,
            detail,
        } => {
            assert_eq!(file, path);
            assert_eq!(offset, truncated_len, "offset must be the file length");
            assert!(detail.contains("truncated"), "detail was {detail:?}");
        }
        other => panic!("expected Error::Source, got {other:?}"),
    }
}

#[test]
fn ply_big_endian_is_rejected() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("be.ply");
    std::fs::write(
        &path,
        b"ply\nformat binary_big_endian 1.0\nelement vertex 1\n\
          property float x\nproperty float y\nproperty float z\nend_header\n",
    )
    .expect("write ply");

    let err = PlySource::open(&path).expect_err("big-endian must be rejected");
    match err {
        Error::Source { detail, .. } => assert_eq!(detail, "big-endian PLY not supported"),
        other => panic!("expected Error::Source, got {other:?}"),
    }
}

#[test]
fn ply_rejects_floating_list_count_types() {
    let dir = TempDir::new().expect("temp dir");
    for format in ["ascii", "binary_little_endian"] {
        let path = dir.path().join(format!("{format}.ply"));
        std::fs::write(
            &path,
            format!(
                "ply\nformat {format} 1.0\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nproperty list float int neighbours\nend_header\n"
            ),
        )
        .expect("write ply");
        let err = PlySource::open(&path).expect_err("floating list counts must fail");
        assert!(matches!(err, Error::Source { .. }), "got {err:?}");
    }
}

#[test]
fn ply_ascii_error_reports_the_failing_token_offset() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("bad-token.ply");
    let header = "ply\nformat ascii 1.0\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nend_header\n";
    std::fs::write(&path, format!("{header}1 bad 3\n")).expect("write ply");
    let mut source = PlySource::open(&path).expect("open header");
    let err = source
        .read_batches(1, &mut |_| Ok(()))
        .expect_err("bad token must fail");
    match err {
        Error::Source { offset, .. } => assert_eq!(offset, header.len() as u64 + 2),
        other => panic!("expected Error::Source, got {other:?}"),
    }
}

#[test]
fn ply_invalid_utf8_is_a_source_error() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("bad-utf8.ply");
    let mut bytes = b"ply\ncomment ".to_vec();
    bytes.push(0xff);
    bytes.extend_from_slice(b"\nformat ascii 1.0\nelement vertex 0\nproperty double x\nproperty double y\nproperty double z\nend_header\n");
    std::fs::write(&path, bytes).expect("write ply");
    let err = PlySource::open(&path).expect_err("invalid UTF-8 must fail");
    assert!(matches!(err, Error::Source { .. }), "got {err:?}");
}

#[test]
fn every_fixture_writer_produces_a_non_empty_file() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(64, 7, test_bbox());
    let pose = Transform {
        rotation: Quaternion {
            w: 1.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        translation: Translation {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        },
    };

    let las = dir.path().join("a.las");
    write_las(&las, &pts);
    assert_non_empty(&las);

    let laz = dir.path().join("a.laz");
    write_laz(&laz, &pts);
    assert_non_empty(&laz);

    let e57 = dir.path().join("a.e57");
    write_e57(&e57, &pts, Some(pose));
    assert_non_empty(&e57);

    let two = dir.path().join("two.e57");
    write_e57_two_scans(&two, &pts, &pts);
    assert_non_empty(&two);

    let bin = dir.path().join("bin.ply");
    write_ply_binary(&bin, &pts);
    assert_non_empty(&bin);

    let ascii = dir.path().join("ascii.ply");
    write_ply_ascii(&ascii, &pts);
    assert_non_empty(&ascii);
}

fn drain(src: &mut dyn PointSource, batch_size: usize) -> (Vec<PointBatch>, usize) {
    let mut batches = Vec::new();
    src.read_batches(batch_size, &mut |batch| {
        batches.push(batch);
        Ok(())
    })
    .expect("read_batches");
    let total = batches.iter().map(PointBatch::len).sum();
    (batches, total)
}

fn flatten(batches: &[PointBatch]) -> (Vec<[f64; 3]>, Vec<[u16; 3]>, Vec<u16>) {
    let mut xyz = Vec::new();
    let mut rgb = Vec::new();
    let mut intensity = Vec::new();
    for batch in batches {
        xyz.extend_from_slice(&batch.xyz);
        rgb.extend_from_slice(batch.rgb.as_ref().expect("rgb present"));
        intensity.extend_from_slice(batch.intensity.as_ref().expect("intensity present"));
    }
    (xyz, rgb, intensity)
}

fn check_las_like(path: &std::path::Path, pts: &[TestPoint]) {
    let mut src = LasSource::open(path).expect("open las source");
    let info = src.info().clone();
    assert_eq!(info.num_points, Some(pts.len() as u64));
    assert!(info.has_rgb);
    assert!(info.has_intensity);
    assert!(!info.has_normals);
    assert!(info.extras.is_empty());

    // LAS header bounds round outward, whereas point coordinates round to the
    // nearest quantization step. Their tolerances deliberately differ.
    let (min, max) = bbox_of(pts);
    let bbox = info.bbox.expect("las header carries bounds");
    for axis in 0..3 {
        assert!(
            (bbox.min[axis] - min[axis]).abs() <= 0.001,
            "bbox min axis {axis}"
        );
        assert!(
            (bbox.max[axis] - max[axis]).abs() <= 0.001,
            "bbox max axis {axis}: {} vs {}, delta {}",
            bbox.max[axis],
            max[axis],
            (bbox.max[axis] - max[axis]).abs()
        );
    }

    let (batches, total) = drain(&mut src, 4096);
    assert_eq!(total, pts.len());
    let (xyz, rgb, intensity) = flatten(&batches);
    let expected_xyz: Vec<_> = pts.iter().map(|point| point.xyz).collect();
    assert_same_points(&expected_xyz, &xyz, 0.0005 + 1e-10);
    for (index, point) in pts.iter().enumerate() {
        assert_eq!(rgb[index], point.rgb, "rgb at {index}");
        assert_eq!(intensity[index], point.intensity, "intensity at {index}");
    }
}

#[test]
fn las_round_trips_ten_thousand_points() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 11, test_bbox());
    let path = dir.path().join("cloud.las");
    write_las(&path, &pts);
    check_las_like(&path, &pts);
}

#[test]
fn laz_round_trips_ten_thousand_points() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 12, test_bbox());
    let path = dir.path().join("cloud.laz");
    write_laz(&path, &pts);
    check_las_like(&path, &pts);
}

#[test]
fn las_batches_are_capped_at_batch_size() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 13, test_bbox());
    let path = dir.path().join("cloud.las");
    write_las(&path, &pts);
    let mut src = LasSource::open(&path).expect("open las source");
    let (batches, total) = drain(&mut src, 3000);
    assert_eq!(
        batches.iter().map(PointBatch::len).collect::<Vec<_>>(),
        [3000, 3000, 3000, 1000]
    );
    assert_eq!(total, 10_000);
}

#[test]
fn las_callback_error_stops_reading_and_propagates() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 14, test_bbox());
    let path = dir.path().join("cloud.las");
    write_las(&path, &pts);
    let mut src = LasSource::open(&path).expect("open las source");
    let mut seen = 0;
    let err = src
        .read_batches(3000, &mut |_| {
            seen += 1;
            Err(Error::Cancelled)
        })
        .expect_err("callback error must propagate");
    assert!(matches!(err, Error::Cancelled), "got {err:?}");
    assert_eq!(seen, 1);
}

fn z90_pose() -> Transform {
    Transform {
        rotation: Quaternion {
            w: FRAC_1_SQRT_2,
            x: 0.0,
            y: 0.0,
            z: FRAC_1_SQRT_2,
        },
        translation: Translation {
            x: 10.0,
            y: -5.0,
            z: 2.5,
        },
    }
}

#[test]
fn e57_applies_the_scan_pose_and_round_trips_attributes() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 21, test_bbox());
    let path = dir.path().join("cloud.e57");
    write_e57(&path, &pts, Some(z90_pose()));
    let mut src = E57Source::open(&path).expect("open e57 source");
    let info = src.info().clone();
    assert_eq!(info.num_points, Some(10_000));
    assert!(info.has_rgb && info.has_intensity);
    assert!(!info.has_normals);
    assert!(info.extras.is_empty());
    let (batches, total) = drain(&mut src, 4096);
    assert_eq!(total, 10_000);
    let (xyz, rgb, intensity) = flatten(&batches);
    let expected_xyz: Vec<_> = pts.iter().map(|point| point.xyz).collect();
    assert_same_points(&expected_xyz, &xyz, 1e-6);
    for (index, point) in pts.iter().enumerate() {
        let expected = [
            (point.rgb[0] >> 8) * 257,
            (point.rgb[1] >> 8) * 257,
            (point.rgb[2] >> 8) * 257,
        ];
        assert_eq!(rgb[index], expected, "rgb at {index}");
        assert_eq!(intensity[index], point.intensity, "intensity at {index}");
    }
    let bbox = info.bbox.expect("e57 scan carries cartesian bounds");
    for point in &pts {
        assert!(
            bbox.contains(point.xyz),
            "posed bbox {bbox:?} does not contain {:?}",
            point.xyz
        );
    }
}

#[test]
fn e57_num_points_sums_every_scan() {
    let dir = TempDir::new().expect("temp dir");
    let a = random_cloud(400, 22, test_bbox());
    let b = random_cloud(600, 23, test_bbox());
    let path = dir.path().join("two.e57");
    write_e57_two_scans(&path, &a, &b);
    let mut src = E57Source::open(&path).expect("open e57 source");
    assert_eq!(src.info().num_points, Some(1000));
    assert_eq!(drain(&mut src, 256).1, 1000);
}

#[test]
fn open_source_dispatches_on_the_file_extension() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(128, 51, test_bbox());
    let las_path = dir.path().join("cloud.LAS");
    write_las(&las_path, &pts);
    let laz_path = dir.path().join("cloud.laz");
    write_laz(&laz_path, &pts);
    let e57_path = dir.path().join("cloud.e57");
    write_e57(&e57_path, &pts, None);
    let ply_path = dir.path().join("cloud.ply");
    write_ply_binary(&ply_path, &pts);

    for path in [&las_path, &laz_path, &e57_path, &ply_path] {
        let mut src = open_source(path).unwrap_or_else(|error| panic!("open {path:?}: {error}"));
        assert_eq!(src.info().num_points, Some(128), "num_points for {path:?}");
        assert_eq!(
            drain(src.as_mut(), 64).1,
            128,
            "streamed points for {path:?}"
        );
    }
}

static CAPTURED: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static LOGGER_INIT: Once = Once::new();

fn captured() -> &'static Mutex<Vec<String>> {
    CAPTURED.get_or_init(|| Mutex::new(Vec::new()))
}

struct CaptureLogger;

impl log::Log for CaptureLogger {
    fn enabled(&self, _metadata: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        captured()
            .lock()
            .expect("capture mutex")
            .push(record.args().to_string());
    }

    fn flush(&self) {}
}

fn install_capture_logger() {
    LOGGER_INIT.call_once(|| {
        log::set_boxed_logger(Box::new(CaptureLogger)).expect("install capture logger");
        log::set_max_level(log::LevelFilter::Warn);
    });
}

fn write_ply_without_colour(path: &std::path::Path, pts: &[TestPoint]) {
    let mut file = std::fs::File::create(path).expect("create ply");
    let header = format!(
        "ply\n\
         format binary_little_endian 1.0\n\
         element vertex {}\n\
         property double x\n\
         property double y\n\
         property double z\n\
         property ushort intensity\n\
         end_header\n",
        pts.len()
    );
    file.write_all(header.as_bytes()).expect("write header");
    for point in pts {
        for value in point.xyz {
            file.write_all(&value.to_le_bytes()).expect("write xyz");
        }
        file.write_all(&point.intensity.to_le_bytes())
            .expect("write intensity");
    }
}

#[test]
fn a_missing_attribute_is_dropped_across_formats_and_warned_about() {
    install_capture_logger();
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(256, 61, test_bbox());
    let las_path = dir.path().join("with_rgb.las");
    write_las(&las_path, &pts);
    let e57_path = dir.path().join("with_rgb.e57");
    write_e57(&e57_path, &pts, None);
    let ply_path = dir.path().join("without_rgb.ply");
    write_ply_without_colour(&ply_path, &pts);

    let infos: Vec<SourceInfo> = [&las_path, &e57_path, &ply_path]
        .into_iter()
        .map(|path| {
            open_source(path)
                .unwrap_or_else(|error| panic!("open {path:?}: {error}"))
                .info()
                .clone()
        })
        .collect();
    assert!(infos[0].has_rgb);
    assert!(infos[1].has_rgb);
    assert!(!infos[2].has_rgb);
    assert!(infos.iter().all(|info| info.has_intensity));

    let set = AttributeSet::intersect(&infos);
    assert!(!set.rgb);
    assert!(set.intensity);
    assert!(!set.normals);
    assert!(set.extras.is_empty());

    let needle = ply_path.display().to_string();
    let hits: Vec<_> = captured()
        .lock()
        .expect("capture mutex")
        .iter()
        .filter(|message| message.contains(&needle) && message.contains("rgb"))
        .cloned()
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "expected exactly one rgb warning naming the PLY file, got {hits:?}"
    );
}
