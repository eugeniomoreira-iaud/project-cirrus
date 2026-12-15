mod common;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use cirrus_core::planes::{detect, PlaneParams};
use cirrus_core::register::Vec3;
use cirrus_core::segment::{label_planes, Label};
use cirrus_core::CancelToken;
use common::synth::patch;

/// Face centre, normal, bounding box, label.
type Face = (Vec3, Vec3, (Vec3, Vec3), Label);

/// Points, exact normals and the true faces of a two-storey gabled block
/// (8 × 6 m) with a detached flat-roofed annex.
fn building(spacing: f64, noise: f64, seed: u64) -> (Vec<Vec3>, Vec<Vec3>, Vec<Face>) {
    let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let (s, c) = (0.5f64, 30f64.to_radians().cos());
    let rise = 3.0 * 30f64.to_radians().tan();
    let slope = 3.0 / c;
    // (centre, u, v, width, height, label)
    let faces: Vec<(Vec3, Vec3, Vec3, f64, f64, Label)> = vec![
        ([4.0, 3.0, 0.0], x, y, 8.0, 6.0, Label::Floor),
        ([4.0, 3.0, 3.0], x, y, 8.0, 6.0, Label::Floor),
        ([4.0, 3.0, 2.7], x, y, 8.0, 6.0, Label::Ceiling),
        ([4.0, 3.0, 5.7], x, y, 8.0, 6.0, Label::Ceiling),
        ([4.0, 0.0, 3.0], x, z, 8.0, 6.0, Label::Wall),
        ([4.0, 6.0, 3.0], x, z, 8.0, 6.0, Label::Wall),
        ([0.0, 3.0, 3.0], y, z, 6.0, 6.0, Label::Wall),
        ([8.0, 3.0, 3.0], y, z, 6.0, 6.0, Label::Wall),
        (
            [4.0, 1.5, 6.0 + rise / 2.0],
            x,
            [0.0, c, s],
            8.0,
            slope,
            Label::Roof,
        ),
        (
            [4.0, 4.5, 6.0 + rise / 2.0],
            x,
            [0.0, -c, s],
            8.0,
            slope,
            Label::Roof,
        ),
        ([12.0, 1.5, 3.2], x, y, 4.0, 3.0, Label::Roof),
        ([12.0, 1.5, 0.0], x, y, 4.0, 3.0, Label::Floor),
    ];
    let (mut points, mut normals, mut truth) = (Vec::new(), Vec::new(), Vec::new());
    for (i, (centre, u, v, w, h, label)) in faces.into_iter().enumerate() {
        let p = patch(centre, u, v, w, h, spacing, noise, seed * 16 + i as u64);
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        normals.extend(std::iter::repeat_n(n, p.len()));
        points.extend(p);
        let corner = |a: f64, b: f64| -> Vec3 {
            std::array::from_fn(|k| centre[k] + a * w / 2.0 * u[k] + b * h / 2.0 * v[k])
        };
        let cs = [corner(-1.0, -1.0), corner(1.0, 1.0)];
        let lo = std::array::from_fn(|k| cs[0][k].min(cs[1][k]));
        let hi = std::array::from_fn(|k| cs[0][k].max(cs[1][k]));
        truth.push((centre, n, (lo, hi), label));
    }
    (points, normals, truth)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[test]
fn two_storey_building_labels() {
    let (points, normals, truth) = building(0.05, 0.002, 1);
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let planes = detect(
        &points,
        &normals,
        0.05,
        &PlaneParams::default(),
        &cancel,
        &|_| {},
    )
    .unwrap();
    assert_eq!(planes.len(), 12);
    let labels = label_planes(&planes);
    let cos = 1f64.to_radians().cos();
    for (centre, n, (lo, hi), label) in truth {
        let hits: Vec<_> = planes
            .iter()
            .zip(&labels)
            .filter(|(d, _)| {
                let pc = d.plane.centre;
                let off = [pc[0] - centre[0], pc[1] - centre[1], pc[2] - centre[2]];
                dot(d.plane.normal, n).abs() >= cos
                    && dot(off, n).abs() <= 0.05
                    && (0..3).all(|k| pc[k] >= lo[k] - 0.1 && pc[k] <= hi[k] + 0.1)
            })
            .collect();
        assert_eq!(hits.len(), 1, "face {centre:?} {n:?}");
        assert_eq!(*hits[0].1, label, "face {centre:?} {n:?}");
    }
}
