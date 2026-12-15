mod common;

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::c2c::C2cCloud;
use cirrus_core::edits::Members;
use cirrus_core::plane::{flatness, Flatness};
use cirrus_core::register::Vec3;
use cirrus_core::{Error, NodeData, Octree, Result};
use common::synth::{octree, patch};

fn translation(t: Vec3) -> [[f64; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

fn cloud(octree: &Octree) -> C2cCloud<'_> {
    C2cCloud {
        octree,
        local_to_world: translation(octree.metadata().offset),
    }
}

fn nodes(octree: &Octree) -> Vec<(String, NodeData)> {
    let mut out = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        out.push((octree.node_name(id), octree.read_node(id).unwrap()));
        stack.extend(octree.try_children(id).unwrap());
    }
    out
}

fn all(octree: &Octree) -> Members {
    let mut m = Members::default();
    for (name, data) in nodes(octree) {
        let n = data.positions.len() as u32;
        m.insert(&name, n, (0..n).collect());
    }
    m
}

type Written = HashMap<(String, u32), f32>;

fn run(octree: &Octree, keep: &Members, eye: Vec3, cancel: bool) -> (Result<Flatness>, Written) {
    let mut out = Written::new();
    let mut write = |node: &str, start: u32, vals: &[f32]| -> Result<()> {
        for (i, &v) in vals.iter().enumerate() {
            out.insert((node.to_string(), start + i as u32), v);
        }
        Ok(())
    };
    let r = flatness(
        &cloud(octree),
        keep,
        eye,
        2.0,
        &Arc::new(AtomicBool::new(cancel)),
        &|_| {},
        &mut write,
    );
    (r, out)
}

fn wall_cloud() -> (tempfile::TempDir, Octree) {
    let t = 0.5_f64.to_radians();
    let pts = patch(
        [0.0, 0.0, 1.5],
        [1.0, 0.0, 0.0],
        [0.0, t.sin(), t.cos()],
        3.0,
        3.0,
        0.01,
        0.002,
        1,
    );
    octree(&pts, 0.2)
}

#[test]
fn wall_tilt_lean_and_rms() {
    let (_d, o) = wall_cloud();
    let (f, _) = run(&o, &all(&o), [0.0, 10.0, 1.5], false);
    let f = f.unwrap();
    let t = 0.5_f64.to_radians();
    assert!(f.wall);
    assert!((f.tilt - t).abs() < 0.01_f64.to_radians(), "{}", f.tilt);
    assert!((f.rms / 0.002 - 1.0).abs() < 0.05, "{}", f.rms);
    assert!((f.offset - 3.0 * t.tan()).abs() < 1e-3, "{}", f.offset);
    let d = f.direction.unwrap();
    assert!(d[0].abs() < 1e-3 && (d[1] - 1.0).abs() < 1e-3, "{d:?}");
    assert!(f.plane.normal[1] > 0.0);
    assert!(f.gap > 0.0 && f.windows > 0);
}

#[test]
fn other_side_flips_signs() {
    let (_d, o) = wall_cloud();
    let keep = all(&o);
    let a = run(&o, &keep, [0.0, 10.0, 1.5], false).0.unwrap();
    let b = run(&o, &keep, [0.0, -10.0, 1.5], false).0.unwrap();
    for k in 0..3 {
        assert!((a.plane.normal[k] + b.plane.normal[k]).abs() < 1e-9);
    }
    assert!((a.min + b.max).abs() < 1e-9 && (a.max + b.min).abs() < 1e-9);
    assert!((a.tilt - b.tilt).abs() < 1e-9 && (a.rms - b.rms).abs() < 1e-9);
}

#[test]
fn floor_level_and_fall() {
    let t = 0.2_f64.to_radians();
    let pts = patch(
        [3.0, 2.0, 0.0],
        [t.cos(), 0.0, -t.sin()],
        [0.0, 1.0, 0.0],
        6.0,
        4.0,
        0.02,
        0.0,
        2,
    );
    let (_d, o) = octree(&pts, 0.2);
    let f = run(&o, &all(&o), [0.0, 0.0, 10.0], false).0.unwrap();
    assert!(!f.wall && f.plane.normal[2] > 0.0);
    assert!((f.tilt - t).abs() < 0.01_f64.to_radians(), "{}", f.tilt);
    let d = f.direction.unwrap();
    assert!((d[0] - 1.0).abs() < 1e-3 && d[1].abs() < 1e-3, "{d:?}");
    // LAS quantises to 1 mm, so a noise-free ramp still reads about one step.
    assert!(f.gap < 2e-3, "{}", f.gap);
    assert!(f.profile.windows(2).all(|w| w[0][0] < w[1][0]));
}

#[test]
fn writes_selected_points_only() {
    let (_d, o) = wall_cloud();
    let mut keep = Members::default();
    let root = o.read_node(o.root()).unwrap();
    let n = root.positions.len() as u32;
    keep.insert("r", n, (0..n).collect());
    let (f, out) = run(&o, &keep, [0.0, 10.0, 1.5], false);
    let f = f.unwrap();
    assert_eq!(f.points, u64::from(n));
    assert_eq!(out.len(), n as usize);
    let off = o.metadata().offset;
    for (&(ref name, i), &v) in &out {
        assert_eq!(name, "r");
        let p = root.positions[i as usize];
        let want: f64 = (0..3)
            .map(|k| f.plane.normal[k] * (f64::from(p[k]) + off[k] - f.plane.centre[k]))
            .sum();
        assert!((f64::from(v) - want).abs() < 1e-6);
    }
}

#[test]
fn cancel_and_degenerate() {
    let (_d, o) = wall_cloud();
    let (r, _) = run(&o, &all(&o), [0.0, 10.0, 1.5], true);
    assert!(matches!(r, Err(Error::Cancelled)));
    let mut keep = Members::default();
    keep.insert("r", 100, vec![0, 1]);
    let (r, _) = run(&o, &keep, [0.0, 10.0, 1.5], false);
    assert!(matches!(r, Err(Error::Invalid(_))));
}
