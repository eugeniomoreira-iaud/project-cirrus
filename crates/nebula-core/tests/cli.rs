//! Smoke tests of the built binary.

mod common;

use common::{random_cloud, write_las};
use std::process::Command;

#[test]
fn converts_a_las_file_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let bbox = nebula_core::format::node::Aabb::new(
        [500_000.0, 4_000_000.0, 100.0],
        [500_100.0, 4_000_100.0, 200.0],
    );
    let pts = random_cloud(20_000, 41, bbox);
    let input = dir.path().join("fixture.las");
    write_las(&input, &pts);
    let output = dir.path().join("out.octree");

    let status = Command::new(env!("CARGO_BIN_EXE_nebula-convert"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--threads")
        .arg("2")
        .status()
        .expect("failed to run nebula-convert");
    assert!(status.success(), "exit status {status:?}");

    assert!(output.is_dir());
    let octree = nebula_core::Octree::open(&output).unwrap();
    assert_eq!(octree.metadata().points, 20_000);
    drop(octree);

    let status = Command::new(env!("CARGO_BIN_EXE_nebula-convert"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1), "existing output must be an error");

    let status = Command::new(env!("CARGO_BIN_EXE_nebula-convert"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--force")
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn invalid_memory_size_is_a_usage_error() {
    let status = Command::new(env!("CARGO_BIN_EXE_nebula-convert"))
        .arg("input.las")
        .arg("-o")
        .arg("out.octree")
        .arg("--memory")
        .arg("18446744073709551615G")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(2));
}

#[test]
fn cli_normals_flag() {
    let dir = tempfile::tempdir().unwrap();
    let bbox = nebula_core::format::node::Aabb::new([0.0; 3], [50.0, 50.0, 50.0]);
    let input = dir.path().join("in.las");
    write_las(&input, &random_cloud(5_000, 43, bbox));
    let output = dir.path().join("out.octree");
    let status = Command::new(env!("CARGO_BIN_EXE_nebula-convert"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--normals")
        .status()
        .unwrap();
    assert!(status.success(), "exit status {status:?}");
    let octree = nebula_core::Octree::open(&output).unwrap();
    assert!(octree
        .metadata()
        .attributes
        .iter()
        .any(|a| a.name == "normal"));
}
