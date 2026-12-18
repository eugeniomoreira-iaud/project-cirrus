//! Synthetic building scene for the registration tests: a gabled hall on flat
//! ground, seen from a terrestrial scan station or from a drone, plus three
//! tree blobs. Fixed geometry, deterministic per seed.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use nebula_core::convert::{convert, ConvertOptions, NormalsMode};
use nebula_core::register::{CloudPoints, Similarity, Vec3};
use nebula_core::Octree;

use super::{write_las, Rng, TestPoint};

#[derive(Clone)]
/// A flat rectangle `origin + a·u + b·v` with `a`, `b` in `[0, 1]`.
struct Quad {
    origin: Vec3,
    u: Vec3,
    v: Vec3,
}

impl Quad {
    fn area(&self) -> f64 {
        let (u, v) = (self.u, self.v);
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        n.iter().map(|c| c * c).sum::<f64>().sqrt()
    }
}

fn quad(origin: Vec3, u: Vec3, v: Vec3) -> Quad {
    Quad { origin, u, v }
}

/// Outer walls from height `z0` to 6 m (footprint x 0-20, y 0-12).
fn facades(z0: f64) -> Vec<Quad> {
    let h = [0.0, 0.0, 6.0 - z0];
    vec![
        quad([0.0, 0.0, z0], [20.0, 0.0, 0.0], h),
        quad([0.0, 12.0, z0], [20.0, 0.0, 0.0], h),
        quad([0.0, 0.0, z0], [0.0, 12.0, 0.0], h),
        quad([20.0, 0.0, z0], [0.0, 12.0, 0.0], h),
    ]
}

/// Two gable planes meeting at the ridge (y 6, z 9).
fn roof() -> Vec<Quad> {
    vec![
        quad([0.0, 0.0, 6.0], [20.0, 0.0, 0.0], [0.0, 6.0, 3.0]),
        quad([0.0, 12.0, 6.0], [20.0, 0.0, 0.0], [0.0, -6.0, 3.0]),
    ]
}

/// Ground at z 0 over x -15-35, y -15-27, outside the footprint.
fn ground() -> Vec<Quad> {
    vec![
        quad([-15.0, -15.0, 0.0], [15.0, 0.0, 0.0], [0.0, 42.0, 0.0]),
        quad([20.0, -15.0, 0.0], [15.0, 0.0, 0.0], [0.0, 42.0, 0.0]),
        quad([0.0, -15.0, 0.0], [20.0, 0.0, 0.0], [0.0, 15.0, 0.0]),
        quad([0.0, 12.0, 0.0], [20.0, 0.0, 0.0], [0.0, 15.0, 0.0]),
    ]
}

/// The floor and the interior walls at x 7 and x 14.
fn interior() -> Vec<Quad> {
    vec![
        quad([0.0, 0.0, 0.0], [20.0, 0.0, 0.0], [0.0, 12.0, 0.0]),
        quad([7.0, 0.0, 0.0], [0.0, 12.0, 0.0], [0.0, 0.0, 6.0]),
        quad([14.0, 0.0, 0.0], [0.0, 12.0, 0.0], [0.0, 0.0, 6.0]),
    ]
}

/// A point uniform by area over `quads`.
fn sample(quads: &[Quad], rng: &mut Rng) -> Vec3 {
    let mut t = rng.next_unit() * quads.iter().map(Quad::area).sum::<f64>();
    let q = quads
        .iter()
        .find(|q| {
            t -= q.area();
            t < 0.0
        })
        .unwrap_or(&quads[quads.len() - 1]);
    let (a, b) = (rng.next_unit(), rng.next_unit());
    std::array::from_fn(|k| q.origin[k] + a * q.u[k] + b * q.v[k])
}

/// Box-Muller, standard normal.
fn gauss(rng: &mut Rng) -> f64 {
    let (a, b) = (1.0 - rng.next_unit(), rng.next_unit());
    (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
}

fn jitter(p: Vec3, sigma: f64, rng: &mut Rng) -> Vec3 {
    p.map(|c| c + sigma * gauss(rng))
}

/// `n` points of the building and ground seen from a scan station: every
/// surface within 25 m, kept with probability `min(1, (5/r)²)`, so density
/// falls with range. Gaussian noise of `noise` metres per axis.
pub fn building_tls(n: usize, station: Vec3, noise: f64, seed: u64) -> Vec<Vec3> {
    let quads = [facades(0.0), roof(), ground(), interior()].concat();
    let mut rng = Rng::new(seed);
    let mut points = Vec::with_capacity(n);
    let mut tries = 0usize;
    while points.len() < n {
        tries += 1;
        assert!(tries < 1000 * n + 1000, "no surface near the station");
        let p = sample(&quads, &mut rng);
        let r = (0..3)
            .map(|k| (p[k] - station[k]).powi(2))
            .sum::<f64>()
            .sqrt();
        if r <= 25.0 && rng.next_unit() < (5.0 / r).powi(2) {
            points.push(jitter(p, noise, &mut rng));
        }
    }
    points
}

/// `n` points of the roof, the ground and the façades above 3 m, uniform per
/// area, with Gaussian noise of `noise` metres per axis.
pub fn building_drone(n: usize, noise: f64, seed: u64) -> Vec<Vec3> {
    let quads = [facades(3.0), roof(), ground()].concat();
    let mut rng = Rng::new(seed);
    (0..n)
        .map(|_| {
            let p = sample(&quads, &mut rng);
            jitter(p, noise, &mut rng)
        })
        .collect()
}

/// `n` points in three Gaussian blobs (σ 1.5 m) standing in for trees.
pub fn trees(n: usize, seed: u64) -> Vec<Vec3> {
    const CENTRES: [Vec3; 3] = [[-5.0, -5.0, 4.0], [25.0, 18.0, 5.0], [-8.0, 20.0, 3.0]];
    let mut rng = Rng::new(seed);
    (0..n)
        .map(|i| jitter(CENTRES[i % 3], 1.5, &mut rng))
        .collect()
}

/// `n` random points on z = 0.2·sin(x/3)·cos(y/2) over [0, side]² for the
/// reference, `n` more for the compared cloud raised by `offset` in z.
pub fn offset_pair(n: usize, side: f64, offset: f64, seed: u64) -> (Vec<Vec3>, Vec<Vec3>) {
    let mut rng = Rng::new(seed);
    let mut cloud = |dz: f64| -> Vec<Vec3> {
        (0..n)
            .map(|_| {
                let (x, y) = (rng.next_unit() * side, rng.next_unit() * side);
                [x, y, 0.2 * (x / 3.0).sin() * (y / 2.0).cos() + dz]
            })
            .collect()
    };
    let reference = cloud(0.0);
    (reference, cloud(offset))
}

/// A vertical wall: origin + a·along + b·Z, a in [0, width], b in [0, height],
/// on a `spacing` grid, jittered by Gaussian `noise` along the wall normal.
pub fn wall(
    origin: Vec3,
    along: Vec3,
    width: f64,
    height: f64,
    spacing: f64,
    noise: f64,
    seed: u64,
) -> Vec<Vec3> {
    let mut rng = Rng::new(seed);
    let normal = [along[1], -along[0], 0.0];
    let na = (width / spacing).round() as usize;
    let nb = (height / spacing).round() as usize;
    let mut points = Vec::with_capacity((na + 1) * (nb + 1));
    for i in 0..=na {
        for j in 0..=nb {
            let (a, b) = (i as f64 * spacing, j as f64 * spacing);
            let e = noise * gauss(&mut rng);
            points.push(std::array::from_fn(|k| {
                origin[k] + a * along[k] + if k == 2 { b } else { 0.0 } + e * normal[k]
            }));
        }
    }
    points
}

/// As `octree`, with `NormalsMode::Estimate` (unoriented PCA normals).
pub fn octree_normals(points: &[Vec3], spacing: f64) -> (tempfile::TempDir, Octree) {
    convert_points(points, spacing, NormalsMode::Estimate)
}

/// Converts `points` into an octree of root spacing `spacing`.
pub fn octree(points: &[Vec3], spacing: f64) -> (tempfile::TempDir, Octree) {
    convert_points(points, spacing, NormalsMode::Off)
}

fn convert_points(
    points: &[Vec3],
    spacing: f64,
    normals: NormalsMode,
) -> (tempfile::TempDir, Octree) {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.las");
    let points: Vec<TestPoint> = points
        .iter()
        .map(|&xyz| TestPoint {
            xyz,
            rgb: [0; 3],
            intensity: 0,
        })
        .collect();
    write_las(&input, &points);
    let output = directory.path().join("out.octree");
    let options = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: Some(spacing),
        memory_budget: None,
        threads: Some(2),
        force: false,
        normals,
    };
    convert(&options, &|_| {}, &Arc::new(AtomicBool::new(false))).unwrap();
    (directory, Octree::open(&output).unwrap())
}

/// `points` as one already-loaded level of a cloud with an identity matrix.
pub fn cloud(points: Vec<Vec3>, spacing: f64) -> CloudPoints {
    CloudPoints {
        local_to_world: Similarity::IDENTITY.matrix(),
        spacing,
        levels_read: 1,
        points,
    }
}

/// centre + a·u + b·v, a ∈ [−width/2, width/2], b ∈ [−height/2, height/2]
/// on a `spacing` grid, jittered by Gaussian `noise` along u × v.
#[allow(clippy::too_many_arguments)]
pub fn patch(
    centre: Vec3,
    u: Vec3,
    v: Vec3,
    width: f64,
    height: f64,
    spacing: f64,
    noise: f64,
    seed: u64,
) -> Vec<Vec3> {
    let mut rng = Rng::new(seed);
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let (na, nb) = (
        (width / spacing).round() as i64,
        (height / spacing).round() as i64,
    );
    let mut points = Vec::new();
    for i in 0..=na {
        for j in 0..=nb {
            let (a, b) = (
                i as f64 * spacing - width / 2.0,
                j as f64 * spacing - height / 2.0,
            );
            let e = noise * gauss(&mut rng);
            points.push(std::array::from_fn(|k| {
                centre[k] + a * u[k] + b * v[k] + e * n[k]
            }));
        }
    }
    points
}

/// 6 × 4 × 2.5 m room (floor z 0, ceiling z 2.5, walls x 0, x 6, y 0, y 4)
/// plus a 0.6 × 0.6 m table top at z 0.8 over [2, 2.6] × [1, 1.6], each a
/// `patch` on a `spacing` grid with Gaussian `noise`; returns points and
/// their exact unit normals.
pub fn room(spacing: f64, noise: f64, seed: u64) -> (Vec<Vec3>, Vec<Vec3>) {
    let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let faces: [(Vec3, Vec3, Vec3, f64, f64); 7] = [
        ([3.0, 2.0, 0.0], x, y, 6.0, 4.0),
        ([3.0, 2.0, 2.5], x, y, 6.0, 4.0),
        ([0.0, 2.0, 1.25], y, z, 4.0, 2.5),
        ([6.0, 2.0, 1.25], y, z, 4.0, 2.5),
        ([3.0, 0.0, 1.25], x, z, 6.0, 2.5),
        ([3.0, 4.0, 1.25], x, z, 6.0, 2.5),
        ([2.3, 1.3, 0.8], x, y, 0.6, 0.6),
    ];
    let (mut points, mut normals) = (Vec::new(), Vec::new());
    for (i, (c, u, v, w, h)) in faces.into_iter().enumerate() {
        let p = patch(c, u, v, w, h, spacing, noise, seed * 16 + i as u64);
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        normals.extend(std::iter::repeat_n(n, p.len()));
        points.extend(p);
    }
    (points, normals)
}

/// Ground height of the terrain scene.
pub fn terrain_z(x: f64, y: f64) -> f64 {
    0.8 * (x / 18.0).sin() * (y / 23.0).cos() + 0.03 * x
}

/// What a `ground_scene_parts` point belongs to.
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    Terrain,
    Building,
    Tree,
}

/// `ground_scene_parts` without the labels.
pub fn ground_scene(n: usize, seed: u64) -> Vec<Vec3> {
    ground_scene_parts(n, seed)
        .into_iter()
        .map(|(p, _)| p)
        .collect()
}

/// 100 × 100 m from (0, 0): terrain (60 % of `n`, uniform), two box
/// buildings 12 × 16 m (flat roof at +6 m; pitched roof +5 to +8 m) with
/// walls and roof but no ground under them, five trees (trunk 0.3 m wide to
/// +2 m, Gaussian crown σ 1.5 m at +5 m); noise 0.01 m. Each point comes
/// with its part.
pub fn ground_scene_parts(n: usize, seed: u64) -> Vec<(Vec3, Part)> {
    // (x0, y0, pitched)
    const BUILDINGS: [(f64, f64, bool); 2] = [(20.0, 20.0, false), (60.0, 55.0, true)];
    const TREES: [(f64, f64); 5] = [
        (10.0, 80.0),
        (40.0, 60.0),
        (80.0, 20.0),
        (85.0, 85.0),
        (45.0, 10.0),
    ];
    let (w, d) = (12.0, 16.0);
    let mut rng = Rng::new(seed);
    let mut points = Vec::with_capacity(n);
    let on_ground = |x: f64, y: f64, dz: f64| [x, y, terrain_z(x, y) + dz];
    for _ in 0..n * 60 / 100 {
        let (x, y) = (rng.next_unit() * 100.0, rng.next_unit() * 100.0);
        points.push((on_ground(x, y, 0.0), Part::Terrain));
    }
    // Per building 12.5 % of n, roof and walls by area.
    let walls = 2.0 * (w + d) * 6.0;
    for &(x0, y0, pitched) in &BUILDINGS {
        let base = terrain_z(x0 + w / 2.0, y0 + d / 2.0);
        for _ in 0..n * 125 / 1000 {
            let (a, b) = (rng.next_unit(), rng.next_unit());
            if rng.next_unit() * (w * d + walls) < w * d {
                let (x, y) = (x0 + a * w, y0 + b * d);
                let roof = if pitched {
                    8.0 - 3.0 * (x - x0 - w / 2.0).abs() / (w / 2.0)
                } else {
                    6.0
                };
                points.push(([x, y, base + roof], Part::Building));
            } else {
                // A wall point: along the perimeter, from the ground to the eave.
                let t = a * 2.0 * (w + d);
                let (x, y) = if t < w {
                    (x0 + t, y0)
                } else if t < w + d {
                    (x0 + w, y0 + t - w)
                } else if t < 2.0 * w + d {
                    (x0 + 2.0 * w + d - t, y0 + d)
                } else {
                    (x0, y0 + 2.0 * (w + d) - t)
                };
                points.push(([x, y, terrain_z(x, y) + b * 6.0], Part::Building));
            }
        }
    }
    // Per tree 0.6 % of n in the trunk, 2.4 % in the crown (3 % per tree).
    for &(x, y) in &TREES {
        for _ in 0..n * 3 / 500 {
            let (dx, dy) = (rng.next_unit() * 0.3 - 0.15, rng.next_unit() * 0.3 - 0.15);
            points.push((on_ground(x + dx, y + dy, rng.next_unit() * 2.0), Part::Tree));
        }
        for _ in 0..n * 12 / 500 {
            let p = [x + 1.5 * gauss(&mut rng), y + 1.5 * gauss(&mut rng)];
            points.push((
                on_ground(p[0], p[1], 5.0 + 1.5 * gauss(&mut rng)),
                Part::Tree,
            ));
        }
    }
    points
        .iter_mut()
        .for_each(|(p, _)| *p = jitter(*p, 0.01, &mut rng));
    points
}
