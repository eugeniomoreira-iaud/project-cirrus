//! Per-point geometric features over a fixed-radius neighbourhood, as
//! CloudCompare's *Compute geometric features*: covariance eigenvalue ratios,
//! normal angles, roughness, density, intensity anomaly and point spacing.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::c2c::{write_runs, C2cCloud};
use crate::convert::CancelToken;
use crate::edits::filter::grid_by;
use crate::edits::{region, tiles, Members, RegionPoint};
use crate::grid::key;
use crate::plane::orient_plane;
use crate::register::linalg::{sym_eigen, transform_point};
use crate::{Error, NodeData, Result};

pub type Vec3 = [f64; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Feature {
    Linearity,
    Planarity,
    Sphericity,
    Anisotropy,
    Omnivariance,
    Eigenentropy,
    SurfaceVariation,
    Verticality,
    Roughness,
    Density,
    SignedRoughness,
    Dip,
    DipDirection,
    IntensityAnomaly,
    PointSpacing,
}

const COUNT: usize = 15;

impl Feature {
    pub const ALL: [Feature; COUNT] = [
        Feature::Linearity,
        Feature::Planarity,
        Feature::Sphericity,
        Feature::Anisotropy,
        Feature::Omnivariance,
        Feature::Eigenentropy,
        Feature::SurfaceVariation,
        Feature::Verticality,
        Feature::Roughness,
        Feature::Density,
        Feature::SignedRoughness,
        Feature::Dip,
        Feature::DipDirection,
        Feature::IntensityAnomaly,
        Feature::PointSpacing,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Feature::Linearity => "Linearity",
            Feature::Planarity => "Planarity",
            Feature::Sphericity => "Sphericity",
            Feature::Anisotropy => "Anisotropy",
            Feature::Omnivariance => "Omnivariance",
            Feature::Eigenentropy => "Eigenentropy",
            Feature::SurfaceVariation => "Surface variation",
            Feature::Verticality => "Verticality",
            Feature::Roughness => "Roughness",
            Feature::Density => "Density",
            Feature::SignedRoughness => "Signed roughness",
            Feature::Dip => "Dip",
            Feature::DipDirection => "Dip direction",
            Feature::IntensityAnomaly => "Intensity anomaly",
            Feature::PointSpacing => "Point spacing",
        }
    }

    /// Empty for ratios and intensity.
    pub fn unit(self) -> &'static str {
        match self {
            Feature::Roughness | Feature::SignedRoughness => "m",
            Feature::Density => "pts/m³",
            Feature::Dip | Feature::DipDirection => "°",
            Feature::PointSpacing => "mm",
            _ => "",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FeatureStats {
    /// Points computed.
    pub points: u64,
    /// Neighbours summed over the computed points, the point itself excluded.
    pub neighbours: u64,
    pub tiles: usize,
}

/// The cloud's frame for one run.
struct Frame {
    m: [[f64; 4]; 4],
    /// Uniform scale of `m`.
    scale: f64,
    eye: Vec3,
    /// Sphere volume in scene units.
    volume: f64,
    roughness: bool,
}

impl Frame {
    /// A local direction in the world, unit.
    fn world(&self, n: Vec3) -> Vec3 {
        let v: Vec3 = std::array::from_fn(|r| (0..3).map(|c| self.m[c][r] * n[c]).sum());
        let l = dot(v, v).sqrt();
        v.map(|c| c / l)
    }
}

/// Computes the `wanted` features of the points `keep` selects, over the
/// points `keep` selects within `radius` scene metres (the point included),
/// tile by tile (at most `tile_points` owned points each, in order) with the
/// points of a tile in parallel. `write` gets runs of consecutive indices per
/// node and feature. `eye` (world) orients Signed roughness (positive towards
/// it) and Dip direction (as `plane::orient_plane`: floors up, walls towards
/// it). Intensity anomaly is NaN on a cloud without intensity. `progress`
/// counts points done. Values do not depend on the thread count or tiling.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn features(
    cloud: &C2cCloud,
    keep: &Members,
    radius: f64,
    wanted: &[Feature],
    eye: Vec3,
    tile_points: u64,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64) + Sync),
    write: &mut dyn FnMut(Feature, &str, u32, &[f32]) -> Result<()>,
) -> Result<FeatureStats> {
    if !(radius.is_finite() && radius > 0.0) {
        return Err(Error::Invalid(format!("radius must be positive: {radius}")));
    }
    let octree = cloud.octree;
    let m = cloud.local_to_world;
    let scale = (m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[0][2] * m[0][2]).sqrt();
    let frame = Frame {
        m,
        scale,
        eye,
        volume: 4.0 / 3.0 * std::f64::consts::PI * radius.powi(3),
        roughness: wanted
            .iter()
            .any(|f| matches!(f, Feature::Roughness | Feature::SignedRoughness)),
    };
    let intensity =
        wanted.contains(&Feature::IntensityAnomaly) && octree.layout().intensity.is_some();
    let r = radius / scale;
    // As `radius_tile`: slack for the global-to-local rounding of the box, a
    // cell a hair wider than r so the 27 cells hold every neighbour.
    let margin = r * (1.0 + 1e-6) + 1e-6 * octree.metadata().cube_edge();
    let cell = r * (1.0 + 1e-9);
    let tiles = tiles(octree, tile_points)?;
    let mut stats = FeatureStats {
        tiles: tiles.len(),
        ..Default::default()
    };
    for tile in &tiles {
        // Node intensities, read only while the anomaly is wanted.
        let node_intensity = Mutex::new(HashMap::<String, Vec<u16>>::new());
        let kept = |name: &str, data: &NodeData| -> Vec<bool> {
            let n = data.positions.len();
            let Some(m) = keep.get(name) else {
                return vec![false; n];
            };
            if let (true, Some(values)) = (intensity, &data.intensity) {
                node_intensity
                    .lock()
                    .unwrap()
                    .insert(name.to_owned(), values.clone());
            }
            (0..n as u32).map(|i| m.contains(i)).collect()
        };
        let points = region(octree, tile, margin, &kept, cancel)?;
        let owned: Vec<usize> = (0..points.len()).filter(|&i| points[i].owned).collect();
        if owned.is_empty() {
            continue;
        }
        let node_intensity = node_intensity.into_inner().unwrap();
        let intensities: Vec<u16> = if intensity {
            points
                .iter()
                .map(|p| node_intensity[&*p.node][p.index as usize])
                .collect()
        } else {
            Vec::new()
        };
        let grid = grid_by(|i| points[i].position, points.len(), cell);
        let r2 = r * r;
        let values: Vec<([f32; COUNT], u64)> = owned
            .par_iter()
            .map_init(
                || (Vec::new(), Vec::new(), Vec::new()),
                |(near, d, ints), &i| {
                    if cancel.load(Ordering::Relaxed) {
                        return ([f32::NAN; COUNT], 0);
                    }
                    let p = points[i].position;
                    near.clear();
                    let c = key(p, cell);
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            for dz in -1..=1 {
                                for &j in grid
                                    .get(&[c[0] + dx, c[1] + dy, c[2] + dz])
                                    .into_iter()
                                    .flatten()
                                {
                                    let j = j as usize;
                                    if j != i && distance2(p, points[j].position) <= r2 {
                                        near.push(j);
                                    }
                                }
                            }
                        }
                    }
                    // Region order is global, so sorted neighbours sum in the
                    // same order in any tile.
                    near.sort_unstable();
                    d.clear();
                    d.extend(near.iter().map(|&j| sub(points[j].position, p)));
                    let ints = intensity.then(|| {
                        ints.clear();
                        ints.push(intensities[i]);
                        ints.extend(near.iter().map(|&j| intensities[j]));
                        &mut ints[..]
                    });
                    let world = transform_point(&frame.m, p);
                    (compute(d, world, ints, &frame), near.len() as u64)
                },
            )
            .collect();
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let owned_points: Vec<RegionPoint> = owned.iter().map(|&i| points[i].clone()).collect();
        for &f in wanted {
            let column: Vec<f32> = values.iter().map(|v| v.0[f as usize]).collect();
            write_runs(&owned_points, &column, &mut |node, start, run| {
                write(f, node, start, run)
            })?;
        }
        stats.points += owned.len() as u64;
        stats.neighbours += values.iter().map(|v| v.1).sum::<u64>();
        progress(stats.points);
    }
    Ok(stats)
}

/// All features of one point from its neighbours' offsets `d` (local, the
/// point excluded, sorted), its world position, and the neighbourhood's
/// intensities with the point's own first. NaN where undefined: fewer than 3
/// neighbours or `l1 = 0` leave only Density (and Point spacing with at least
/// one neighbour and `l1 > 0`).
fn compute(d: &[Vec3], world: Vec3, intensity: Option<&mut [u16]>, f: &Frame) -> [f32; COUNT] {
    let mut out = [f32::NAN; COUNT];
    let mut set = |feature: Feature, v: f64| out[feature as usize] = v as f32;
    let k = d.len();
    set(Feature::Density, (k + 1) as f64 / f.volume);
    if k == 0 {
        return out;
    }
    // The point is the origin: it adds to the count only.
    let (mut sum, mut outer) = ([0.0; 3], [0.0; 6]);
    let mut nearest = f64::INFINITY;
    for q in d {
        for a in 0..3 {
            sum[a] += q[a];
        }
        let pairs = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)];
        for (o, (a, b)) in outer.iter_mut().zip(pairs) {
            *o += q[a] * q[b];
        }
        nearest = nearest.min(dot(*q, *q));
    }
    let covariance = |n: f64| -> [f64; 9] {
        let mean = sum.map(|s| s / n);
        let o = outer.map(|o| o / n);
        let c = |i: usize, a: usize, b: usize| o[i] - mean[a] * mean[b];
        let (xy, xz, yz) = (c(1, 0, 1), c(2, 0, 2), c(4, 1, 2));
        [c(0, 0, 0), xy, xz, xy, c(3, 1, 1), yz, xz, yz, c(5, 2, 2)]
    };
    let (val, vec) = sym_eigen(&covariance((k + 1) as f64), 3);
    let [l3, l2, l1] = [val[0], val[1], val[2]].map(|l| l.max(0.0));
    if l1 <= 0.0 {
        return out;
    }
    set(Feature::PointSpacing, nearest.sqrt() * f.scale * 1000.0);
    if k < 3 {
        return out;
    }
    let total = l1 + l2 + l3;
    let e = [l1, l2, l3].map(|l| l / total);
    set(Feature::Linearity, (l1 - l2) / l1);
    set(Feature::Planarity, (l2 - l3) / l1);
    set(Feature::Sphericity, l3 / l1);
    set(Feature::Anisotropy, (l1 - l3) / l1);
    set(Feature::Omnivariance, (e[0] * e[1] * e[2]).cbrt());
    set(
        Feature::Eigenentropy,
        -e.iter()
            .filter(|&&e| e > 0.0)
            .map(|e| e * e.ln())
            .sum::<f64>(),
    );
    set(Feature::SurfaceVariation, l3 / total);
    let normal = f.world([vec[0], vec[1], vec[2]]);
    let z = normal[2].abs().min(1.0);
    set(Feature::Verticality, 1.0 - z);
    let dip = z.acos().to_degrees();
    set(Feature::Dip, dip);
    if dip >= 1.0 {
        let (n, _) = orient_plane(normal, world, f.eye);
        set(
            Feature::DipDirection,
            n[0].atan2(n[1]).to_degrees().rem_euclid(360.0),
        );
    }
    if f.roughness {
        // The plane of the neighbours alone.
        let (val, vec) = sym_eigen(&covariance(k as f64), 3);
        if val[2] > 0.0 {
            let n = [vec[0], vec[1], vec[2]];
            let mut h = -dot(n, sum.map(|s| s / k as f64));
            if dot(f.world(n), sub(f.eye, world)) < 0.0 {
                h = -h;
            }
            set(Feature::Roughness, h.abs() * f.scale);
            set(Feature::SignedRoughness, h * f.scale);
        }
    }
    if let Some(ints) = intensity {
        let own = f64::from(ints[0]);
        ints.sort_unstable();
        let n = ints.len();
        let median = if n % 2 == 1 {
            f64::from(ints[n / 2])
        } else {
            (f64::from(ints[n / 2 - 1]) + f64::from(ints[n / 2])) / 2.0
        };
        set(Feature::IntensityAnomaly, own - median);
    }
    out
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn distance2(a: Vec3, b: Vec3) -> f64 {
    let d = sub(a, b);
    dot(d, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: [[f64; 4]; 4] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    fn frame(eye: Vec3) -> Frame {
        Frame {
            m: IDENTITY,
            scale: 1.0,
            eye,
            volume: 1.0,
            roughness: true,
        }
    }

    /// Features of the origin from `points` within `radius` (origin excluded).
    fn at_origin(points: &[Vec3], radius: f64, eye: Vec3) -> [f32; COUNT] {
        let d: Vec<Vec3> = points
            .iter()
            .copied()
            .filter(|&q| q != [0.0; 3] && dot(q, q) <= radius * radius)
            .collect();
        compute(&d, [0.0; 3], None, &frame(eye))
    }

    fn get(v: &[f32; COUNT], f: Feature) -> f32 {
        v[f as usize]
    }

    fn grid2(u: Vec3, w: Vec3) -> Vec<Vec3> {
        let mut out = Vec::new();
        for i in -10..=10 {
            for j in -10..=10 {
                let (a, b) = (f64::from(i) * 0.1, f64::from(j) * 0.1);
                out.push(std::array::from_fn(|k| a * u[k] + b * w[k]));
            }
        }
        out
    }

    #[test]
    fn floor_is_planar_and_level() {
        let v = at_origin(
            &grid2([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            0.55,
            [0.0, 0.0, 5.0],
        );
        assert!(get(&v, Feature::Planarity) > 0.99);
        assert!(get(&v, Feature::Linearity) < 0.01);
        assert!(get(&v, Feature::Verticality).abs() < 1e-6);
        assert!(get(&v, Feature::Dip).abs() < 1e-3);
        assert!(get(&v, Feature::DipDirection).is_nan());
        assert!(get(&v, Feature::Roughness).abs() < 1e-9);
        assert!((get(&v, Feature::PointSpacing) - 100.0).abs() < 1e-3);
    }

    #[test]
    fn wall_is_vertical_and_faces_the_eye() {
        // The plane x = 0; the eye on -x, so it faces west (270°).
        let v = at_origin(
            &grid2([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            0.55,
            [-5.0, 0.0, 0.0],
        );
        assert!((get(&v, Feature::Verticality) - 1.0).abs() < 1e-6);
        assert!((get(&v, Feature::Dip) - 90.0).abs() < 1e-3);
        assert!((get(&v, Feature::DipDirection) - 270.0).abs() < 1e-3);
    }

    #[test]
    fn line_is_linear() {
        let line: Vec<Vec3> = (-10..=10).map(|i| [f64::from(i) * 0.1, 0.0, 0.0]).collect();
        let v = at_origin(&line, 0.55, [0.0; 3]);
        assert!(get(&v, Feature::Linearity) > 0.99);
        assert!(get(&v, Feature::Planarity) < 0.01);
    }

    #[test]
    fn ball_is_spherical() {
        let mut ball = Vec::new();
        for i in -5..=5 {
            for j in -5..=5 {
                for k in -5..=5 {
                    ball.push([i, j, k].map(|c| f64::from(c) * 0.1));
                }
            }
        }
        let v = at_origin(&ball, 0.45, [0.0; 3]);
        assert!(get(&v, Feature::Sphericity) > 0.99);
        assert!((get(&v, Feature::Eigenentropy) - 3f32.ln()).abs() < 1e-3);
        assert!((get(&v, Feature::Omnivariance) - 1.0 / 3.0).abs() < 1e-3);
    }

    #[test]
    fn signed_roughness_is_positive_towards_the_eye() {
        let mut floor: Vec<Vec3> = grid2([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
            .into_iter()
            .filter(|&q| q != [0.0; 3])
            .map(|q| [q[0], q[1], -0.05])
            .collect();
        floor.push([0.0; 3]);
        let up = at_origin(&floor, 0.55, [0.0, 0.0, 5.0]);
        let down = at_origin(&floor, 0.55, [0.0, 0.0, -5.0]);
        assert!((get(&up, Feature::SignedRoughness) - 0.05).abs() < 1e-6);
        assert!((get(&down, Feature::SignedRoughness) + 0.05).abs() < 1e-6);
        assert!((get(&up, Feature::Roughness) - 0.05).abs() < 1e-6);
    }

    #[test]
    fn few_neighbours_leave_density_and_spacing() {
        let v = at_origin(&[[0.1, 0.0, 0.0], [0.0, 0.2, 0.0]], 1.0, [0.0; 3]);
        assert_eq!(get(&v, Feature::Density), 3.0);
        assert!((get(&v, Feature::PointSpacing) - 100.0).abs() < 1e-3);
        assert!(get(&v, Feature::Planarity).is_nan());
        let alone = at_origin(&[], 1.0, [0.0; 3]);
        assert_eq!(get(&alone, Feature::Density), 1.0);
        assert!(get(&alone, Feature::PointSpacing).is_nan());
    }

    #[test]
    fn intensity_anomaly_is_minus_the_median() {
        let d = [[0.1, 0.0, 0.0], [0.0, 0.1, 0.0], [0.0, 0.0, 0.1]];
        let mut ints = [100, 10, 20, 30];
        let v = compute(&d, [0.0; 3], Some(&mut ints), &frame([0.0; 3]));
        assert_eq!(get(&v, Feature::IntensityAnomaly), 75.0);
    }
}
