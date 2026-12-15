//! Plane detection by efficient RANSAC: candidates seeded from local cells,
//! scored on a subset, kept as the largest connected patch of their inliers.

use crate::c2c::{world_normal, C2cCloud};
use crate::convert::normals::pca_normal;
use crate::convert::CancelToken;
use crate::edits::filter::k_nearest;
use crate::grid::{build_grid, key};
use crate::m3c2::core_level;
use crate::plane::{fit_points, node_ids, Plane, Vec3};
use crate::register::linalg::{transform_point, SplitMix64};
use crate::{Error, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::Ordering;
use std::time::Instant;

const SEED: u64 = 0x9a9e;
const SUBSET: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaneParams {
    /// m²
    pub min_area: f64,
    /// m
    pub max_distance: f64,
    /// radians
    pub normal_tolerance: f64,
}

impl Default for PlaneParams {
    fn default() -> Self {
        PlaneParams {
            min_area: 1.0,
            max_distance: 0.01,
            normal_tolerance: 10f64.to_radians(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DetectedPlane {
    /// Refit over the component; `count` = its points.
    pub plane: Plane,
    /// On the plane, counter-clockwise about `plane.normal`.
    pub hull: Vec<Vec3>,
    /// Box axes: `plane.axes[0]`, `plane.axes[1]`, `plane.normal`.
    pub box_centre: Vec3,
    /// `half[2]` = max distance.
    pub half: [f64; 3],
    /// m², occupied cells × g².
    pub area: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlaneStats {
    pub level: u32,
    /// Sample spacing `s`, m.
    pub spacing: f64,
    pub sample: u64,
    /// Seconds.
    pub read: f64,
    pub normals: f64,
    pub detect: f64,
}

/// Unoriented PCA normal over each point's `k` nearest (grid cell 2·spacing).
pub fn pca_normals(points: &[Vec3], k: usize, spacing: f64) -> Vec<Vec3> {
    let cell = 2.0 * spacing;
    let grid = build_grid(points, cell);
    (0..points.len())
        .into_par_iter()
        .map(|i| {
            let near: Vec<Vec3> = std::iter::once(points[i])
                .chain(
                    k_nearest(
                        |j| points[j],
                        points.len(),
                        &grid,
                        cell,
                        i,
                        k.saturating_sub(1),
                    )
                    .into_iter()
                    .map(|(_, j)| points[j]),
                )
                .collect();
            pca_normal(&near).map(f64::from)
        })
        .collect()
}

/// Median nearest-neighbour distance over at most 10,000 points taken at a
/// fixed stride; `cell` sizes the search grid.
fn median_spacing(points: &[Vec3], cell: f64) -> f64 {
    let grid = build_grid(points, cell);
    let stride = points.len().div_ceil(10_000).max(1);
    let picks: Vec<usize> = (0..points.len()).step_by(stride).collect();
    let mut d: Vec<f64> = picks
        .into_par_iter()
        .filter_map(|i| {
            k_nearest(|j| points[j], points.len(), &grid, cell, i, 1)
                .first()
                .map(|x| x.0)
        })
        .collect();
    d.sort_unstable_by(f64::total_cmp);
    d.get(d.len() / 2).copied().unwrap_or(0.0)
}

/// Samples nodes of `names` at depth <= L whose points `keep(node, index,
/// local)` keeps, in world coordinates; normals from the octree when every
/// sampled node has them, else `pca_normals(.., 16, ..)`; then `detect`.
/// `progress`: reads 0–0.4, normals 0.4–0.5, detection 0.5–1.0.
pub fn detect_planes(
    cloud: &C2cCloud,
    names: &[String],
    keep: &(dyn Fn(&str, u32, Vec3) -> bool + Sync),
    p: &PlaneParams,
    cancel: &CancelToken,
    progress: &(dyn Fn(f64) + Sync),
) -> Result<(Vec<DetectedPlane>, PlaneStats)> {
    let m = &cloud.local_to_world;
    let scale = dot([m[0][0], m[0][1], m[0][2]], [m[0][0], m[0][1], m[0][2]]).sqrt();
    let level = core_level(cloud.octree, p.max_distance / 2.0 / scale)?;
    let names: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|n| n.len() <= level as usize + 1)
        .collect();
    let ids = node_ids(cloud.octree, &names)?;
    let t = Instant::now();
    let (mut points, mut normals, mut has_normals) = (Vec::new(), Vec::new(), true);
    for (k, (name, id)) in ids.iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let data = cloud.octree.read_node(*id)?;
        has_normals &= data.normals.is_some();
        for (i, q) in data.positions.iter().enumerate() {
            let local = q.map(f64::from);
            if keep(name, i as u32, local) {
                points.push(transform_point(m, local));
                if let Some(n) = &data.normals {
                    normals.push(world_normal(m, n[i]));
                }
            }
        }
        progress(0.4 * (k + 1) as f64 / ids.len() as f64);
    }
    let mut stats = PlaneStats {
        level,
        sample: points.len() as u64,
        read: t.elapsed().as_secs_f64(),
        ..PlaneStats::default()
    };
    let t = Instant::now();
    if points.len() >= 3 {
        let cell = cloud.octree.metadata().level_spacing(level) * scale;
        stats.spacing = median_spacing(&points, cell);
    }
    if stats.spacing <= 0.0 {
        return Ok((Vec::new(), stats));
    }
    if !has_normals {
        normals = pca_normals(&points, 16, stats.spacing);
    }
    stats.normals = t.elapsed().as_secs_f64();
    progress(0.5);
    let t = Instant::now();
    let planes = detect(&points, &normals, stats.spacing, p, cancel, &|f| {
        progress(0.5 + 0.5 * f)
    })?;
    stats.detect = t.elapsed().as_secs_f64();
    Ok((planes, stats))
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Point `p` agrees with the plane through `c` with unit normal `n`.
fn fits(p: Vec3, np: Vec3, c: Vec3, n: Vec3, max_d: f64, cos: f64) -> bool {
    dot(sub(p, c), n).abs() <= max_d && dot(np, n).abs() >= cos
}

/// Efficient RANSAC for planes; `normals` unit, unoriented, one per point;
/// `spacing` = sample spacing `s`. Planes in detection order.
pub fn detect(
    points: &[Vec3],
    normals: &[Vec3],
    spacing: f64,
    p: &PlaneParams,
    cancel: &CancelToken,
    progress: &(dyn Fn(f64) + Sync),
) -> Result<Vec<DetectedPlane>> {
    let n = points.len();
    let g = 2.0 * spacing;
    let n_min = ((p.min_area / (g * g)).ceil() as usize).max(3);
    let cos = p.normal_tolerance.cos();
    let seed_cell = (p.min_area.sqrt() / 2.0).max(4.0 * spacing);
    let seeds = build_grid(points, seed_cell);
    let mut alive = vec![true; n];
    let mut remaining: Vec<u32> = (0..n as u32).collect();
    let mut rng = SplitMix64(SEED);
    let mut planes = Vec::new();
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        if remaining.len() < n_min {
            break;
        }
        // Draw candidates: a random remaining point and two from its cell.
        let r = remaining.len() as f64;
        let draws = (0.01f64.ln() / (1.0 - n_min as f64 / r).ln()).ceil();
        let draws = if draws.is_finite() { draws as usize } else { 0 }.clamp(16, 4096);
        let mut candidates: Vec<(Vec3, Vec3)> = Vec::new();
        for _ in 0..draws {
            let a = remaining[(rng.next_u64() % remaining.len() as u64) as usize] as usize;
            let cell: Vec<usize> = seeds[&key(points[a], seed_cell)]
                .iter()
                .map(|&j| j as usize)
                .filter(|&j| alive[j] && j != a)
                .collect();
            if cell.len() < 2 {
                continue;
            }
            let b = cell[(rng.next_u64() % cell.len() as u64) as usize];
            let c = cell[(rng.next_u64() % cell.len() as u64) as usize];
            let m = cross(sub(points[b], points[a]), sub(points[c], points[a]));
            let len = dot(m, m).sqrt();
            if b == c || len <= 0.0 {
                continue;
            }
            let m = m.map(|v| v / len);
            if [a, b, c].iter().all(|&i| dot(normals[i], m).abs() >= cos) {
                candidates.push((points[a], m));
            }
        }
        // Score on every k-th remaining point; ties go to the earlier draw.
        let k = remaining.len().div_ceil(SUBSET);
        let scores: Vec<usize> = candidates
            .par_iter()
            .map(|&(c, m)| {
                remaining
                    .iter()
                    .step_by(k)
                    .filter(|&&i| {
                        let i = i as usize;
                        fits(points[i], normals[i], c, m, p.max_distance, cos)
                    })
                    .count()
            })
            .collect();
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let Some(best) = (0..candidates.len()).max_by_key(|&i| (scores[i], std::cmp::Reverse(i)))
        else {
            break;
        };
        let inliers = |c: Vec3, m: Vec3| -> Vec<usize> {
            remaining
                .iter()
                .map(|&i| i as usize)
                .filter(|&i| fits(points[i], normals[i], c, m, p.max_distance, cos))
                .collect()
        };
        let (c, m) = candidates[best];
        let first: Vec<Vec3> = inliers(c, m).iter().map(|&i| points[i]).collect();
        let Some(refit) = fit_points(&first) else {
            break;
        };
        let component = largest_component(&inliers(refit.centre, refit.normal), points, &refit, g);
        let area = component.cells as f64 * g * g;
        if area < p.min_area {
            break;
        }
        let own: Vec<Vec3> = component.members.iter().map(|&i| points[i]).collect();
        let Some(plane) = fit_points(&own) else {
            break;
        };
        planes.push(shape(plane, &own, area, p.max_distance));
        for &i in &component.members {
            alive[i] = false;
        }
        remaining.retain(|&i| alive[i as usize]);
        progress(1.0 - remaining.len() as f64 / n as f64);
    }
    Ok(planes)
}

struct Component {
    members: Vec<usize>,
    cells: usize,
}

/// Largest 8-connected group of occupied `g` cells of `idx` projected on the
/// plane's axes; ties go to the group holding the lowest cell.
fn largest_component(idx: &[usize], points: &[Vec3], plane: &Plane, g: f64) -> Component {
    let mut cells: HashMap<[i64; 2], Vec<usize>> = HashMap::new();
    for &i in idx {
        let d = sub(points[i], plane.centre);
        let ab = [dot(d, plane.axes[0]), dot(d, plane.axes[1])];
        cells
            .entry(ab.map(|v| (v / g).floor() as i64))
            .or_default()
            .push(i);
    }
    let mut keys: Vec<[i64; 2]> = cells.keys().copied().collect();
    keys.sort_unstable();
    let mut seen: HashSet<[i64; 2]> = HashSet::new();
    let mut best: Vec<[i64; 2]> = Vec::new();
    for start in keys {
        if !seen.insert(start) {
            continue;
        }
        let mut group = vec![start];
        let mut queue = VecDeque::from([start]);
        while let Some([x, y]) = queue.pop_front() {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let nb = [x + dx, y + dy];
                    if cells.contains_key(&nb) && seen.insert(nb) {
                        group.push(nb);
                        queue.push_back(nb);
                    }
                }
            }
        }
        if group.len() > best.len() {
            best = group;
        }
    }
    let mut members: Vec<usize> = best.iter().flat_map(|c| cells[c].iter().copied()).collect();
    members.sort_unstable();
    Component {
        members,
        cells: best.len(),
    }
}

/// Hull (monotone chain in the plane's axes) and oriented box of `own`.
fn shape(plane: Plane, own: &[Vec3], area: f64, max_d: f64) -> DetectedPlane {
    let [u, v] = plane.axes;
    let mut ab: Vec<[f64; 2]> = own
        .iter()
        .map(|&q| {
            let d = sub(q, plane.centre);
            [dot(d, u), dot(d, v)]
        })
        .collect();
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for q in &ab {
        for k in 0..2 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    ab.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    ab.dedup();
    let turn = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut hull: Vec<[f64; 2]> = Vec::new();
    for pass in [ab.clone(), ab.into_iter().rev().collect()] {
        let base = hull.len();
        for q in pass {
            while hull.len() >= base + 2
                && turn(hull[hull.len() - 2], hull[hull.len() - 1], q) <= 0.0
            {
                hull.pop();
            }
            hull.push(q);
        }
        hull.pop();
    }
    let at = |a: f64, b: f64| std::array::from_fn(|k| plane.centre[k] + a * u[k] + b * v[k]);
    let mut hull: Vec<Vec3> = hull.into_iter().map(|[a, b]| at(a, b)).collect();
    if dot(cross(u, v), plane.normal) < 0.0 {
        hull.reverse();
    }
    DetectedPlane {
        plane,
        hull,
        box_centre: at((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0),
        half: [(hi[0] - lo[0]) / 2.0, (hi[1] - lo[1]) / 2.0, max_d],
        area,
    }
}
