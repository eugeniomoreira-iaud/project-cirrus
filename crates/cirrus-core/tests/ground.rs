//! Cloth simulation over synthetic planes.

mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::ground::cloth;
use cirrus_core::{Error, NodeData};
use common::synth::octree;

fn all(_: &str, data: &NodeData) -> Vec<bool> {
    vec![true; data.len()]
}

/// Jittered 0.1 m grid over [0, 40]^2 with height `z(x, y, noise)`.
fn plane(z: impl Fn(f64, f64, f64) -> f64) -> Vec<[f64; 3]> {
    let mut rng = common::Rng::new(7);
    let mut points = Vec::new();
    for i in 0..400 {
        for j in 0..400 {
            let x = i as f64 * 0.1 + 0.02 * rng.next_unit();
            let y = j as f64 * 0.1 + 0.02 * rng.next_unit();
            points.push([x, y, z(x, y, rng.next_unit() - 0.5)]);
        }
    }
    points
}

fn run(
    points: &[[f64; 3]],
    rigidness: u32,
    cell: f64,
) -> cirrus_core::Result<(
    cirrus_core::ground::Terrain,
    cirrus_core::ground::ClothStats,
)> {
    let (_dir, octree) = octree(points, 0.5);
    cloth(
        &octree,
        rigidness,
        cell,
        0.2,
        &all,
        &Arc::new(AtomicBool::new(false)),
        &|_, _| {},
    )
}

#[test]
fn cloth_settles_on_a_flat_plane() {
    let (terrain, stats) = run(&plane(|_, _, n| 5.0 + 0.01 * n), 3, 0.5).unwrap();
    assert!(terrain.z.iter().all(|&z| (z - 5.0).abs() < 0.02));
    assert!(stats.iterations < 500, "{}", stats.iterations);
}

#[test]
fn cloth_follows_a_tilted_plane() {
    let (terrain, _) = run(&plane(|x, _, _| 0.1 * x), 1, 0.5).unwrap();
    for r in 2..terrain.rows - 2 {
        for c in 2..terrain.cols - 2 {
            let x = terrain.origin[0] + c as f64 * terrain.cell;
            let z = terrain.z[r * terrain.cols + c] as f64;
            assert!((z - 0.1 * x).abs() < 0.05, "({c}, {r}): {z} vs {}", 0.1 * x);
        }
    }
}

#[test]
fn cloth_refuses_more_than_16m_cells() {
    let Err(Error::Invalid(message)) = run(&plane(|_, _, _| 5.0), 3, 0.005) else {
        panic!("expected Invalid");
    };
    assert!(
        message.contains("16 M") && message.contains("0.01 m"),
        "{message}"
    );
}
