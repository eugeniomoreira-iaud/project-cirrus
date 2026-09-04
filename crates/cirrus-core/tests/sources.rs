#![allow(unused_imports)]

mod common;

use std::f64::consts::FRAC_1_SQRT_2;

use cirrus_core::source::E57Source;
use cirrus_core::source::{LasSource, PointBatch, PointSource};
use cirrus_core::Aabb;
use cirrus_core::Error;
use common::{
    assert_same_points, bbox_of, random_cloud, write_e57, write_e57_two_scans, write_las,
    write_laz, write_ply_ascii, write_ply_binary, TestPoint,
};
use e57::{Quaternion, Transform, Translation};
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
    assert_same_points(&expected_xyz, &xyz, 0.001);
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
