#![allow(unused_imports)]

mod common;

use std::f64::consts::FRAC_1_SQRT_2;

use cirrus_core::Aabb;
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
