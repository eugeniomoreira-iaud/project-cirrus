//! The fine alignment: normals on voxel samples, then a coarse-to-fine robust
//! point-to-plane Gauss-Newton loop anchored on the picked pairs.

use std::sync::atomic::Ordering;
use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::linalg::{
    cholesky_solve, invert_similarity, mat_vec, quat_matrix, sym_eigen, transform_point,
};
use super::pairs::{precision, Pair, PairSolve};
use super::quality::{quality, Quality};
use super::sample::{
    box_through, check_region, load, local_box, sample_level, CloudInput, CloudPoints, Event,
    Region,
};
use super::{Similarity, Vec3};
use crate::edits::{key, Grid};
use crate::{Aabb, CancelToken, Error, Result};

/// Samples are summed in fixed chunks of this many points, in chunk order, so
/// a run is bit-identical whatever the thread count.
const CHUNK: usize = 4096;
/// A normal needs this many neighbours besides the point itself.
const MIN_NEIGHBOURS: usize = 6;
/// Fewer accepted correspondences than this (or 1 % of the moving samples) end the run.
const MIN_CORRESPONDENCES: u64 = 100;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Params {
    /// Points per cloud at the finest level.
    pub sample: u64,
    pub levels: u32,
    /// Per level.
    pub iterations: u32,
    /// Upper bound of the correspondence threshold, metres.
    pub max_start: f64,
    /// In units of the level's spacing.
    pub normal_radius: f64,
    pub normal_angle_deg: f64,
    /// A point is planar when `λ_min ≤ planarity · Σλ`.
    pub planarity: f64,
    /// Total anchor weight over total surface weight.
    pub anchor_weight: f64,
    /// Relative bound of the scale around the pair scale.
    pub scale_bound: f64,
    pub estimate_scale: bool,
    pub keep_vertical: bool,
    pub converged_rotation_deg: f64,
    /// In units of the level's spacing.
    pub converged_translation: f64,
    pub converged_scale: f64,
    pub bootstrap_draws: u32,
    /// Cells per diagonal of the region's box.
    pub bootstrap_cells: u32,
    pub condition_limit: f64,
    pub seed: u64,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            sample: 200_000,
            levels: 3,
            iterations: 30,
            max_start: 0.20,
            normal_radius: 2.5,
            normal_angle_deg: 30.0,
            planarity: 0.05,
            anchor_weight: 0.20,
            scale_bound: 0.02,
            estimate_scale: false,
            keep_vertical: true,
            converged_rotation_deg: 0.001,
            converged_translation: 0.01,
            converged_scale: 1e-6,
            bootstrap_draws: 200,
            bootstrap_cells: 8,
            condition_limit: 1e3,
            seed: 0x5EED,
        }
    }
}

impl Params {
    /// Refuses a value outside its range, naming the field.
    pub fn validate(&self) -> Result<()> {
        fn within<T: PartialOrd + Copy + std::fmt::Display>(
            field: &str,
            value: T,
            low: T,
            high: T,
        ) -> Result<()> {
            if (low..=high).contains(&value) {
                return Ok(());
            }
            Err(Error::Invalid(format!(
                "{field} must be {low} to {high}, not {value}."
            )))
        }
        within("sample", self.sample, 20_000, 2_000_000)?;
        within("levels", self.levels, 1, 5)?;
        within("iterations", self.iterations, 1, 200)?;
        let positive = self.max_start > 0.0;
        if !positive {
            return Err(Error::Invalid(format!(
                "max_start must be above 0, not {}.",
                self.max_start
            )));
        }
        within("normal_angle_deg", self.normal_angle_deg, 5.0, 90.0)?;
        within("anchor_weight", self.anchor_weight, 0.0, 1.0)?;
        within("scale_bound", self.scale_bound, 0.001, 0.10)
    }
}

/// What a run needs besides the two clouds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    pub region: Region,
    pub pairs: Vec<Pair>,
    /// The pair solve to start from, for `pairs`.
    pub start: PairSolve,
    pub params: Params,
}

/// One iteration of the log. `level` and `iteration` count from 0.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct IterationRow {
    pub level: u32,
    pub iteration: u32,
    pub scale_estimated: bool,
    pub h: f64,
    /// The correspondence threshold this iteration searched with.
    pub threshold: f64,
    pub correspondences: u64,
    pub moving_samples: u64,
    /// Of the accepted point-to-plane residuals.
    pub rmse: f64,
    /// Accepted correspondences over moving samples.
    pub overlap: f64,
    pub rotation_step_deg: f64,
    pub translation_step: f64,
    /// Scale of the estimate after the iteration.
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Stop {
    Converged,
    Limit,
    TooLittleOverlap,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LevelRun {
    pub level: u32,
    pub scale_estimated: bool,
    pub stop: Stop,
    pub iterations: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Role {
    Moving,
    Target,
}

/// What one level kept of one cloud.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SamplingRow {
    pub level: u32,
    pub cloud: Role,
    pub levels_read: u32,
    pub h: f64,
    /// Points the cloud was loaded with.
    pub points_read: u64,
    /// In-region voxel samples.
    pub points_kept: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Which {
    Pairs,
    Refined,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Refinement {
    pub pair_result: Similarity,
    pub refined: Similarity,
    pub offered: Which,
    /// The level-0 starting threshold; the cutoff of the residual field.
    pub d_eval: f64,
    /// The threshold of the last correspondence search.
    pub d_final: f64,
    /// Scores of the pair result and of the refined result, on the same `E`.
    pub quality_pairs: Quality,
    pub quality_refined: Quality,
    /// `2 · √(mean p_j²)`: how far refining may move the pairs, metres.
    pub pair_slack: f64,
    pub levels: Vec<LevelRun>,
    pub log: Vec<IterationRow>,
    pub sampling: Vec<SamplingRow>,
    pub warnings: Vec<String>,
    /// Seconds per named phase.
    pub timings: Vec<(String, f64)>,
}

#[derive(Clone, Copy, Debug)]
struct Normal {
    n: Vec3,
    planar: bool,
}

/// Planar target samples with their normals, oriented away from the centroid
/// of the target samples.
#[derive(Clone, Debug, Default)]
pub(super) struct Planes {
    pub(super) points: Vec<Vec3>,
    pub(super) normals: Vec<Vec3>,
}

/// The finest-level planar target samples, for signed point-to-plane
/// residuals of a cloud's points.
#[derive(Clone, Debug)]
pub struct ResidualField {
    planes: Planes,
    grid: Grid,
    cutoff: f64,
}

impl ResidualField {
    pub(super) fn new(planes: Planes, cutoff: f64) -> Self {
        ResidualField {
            grid: build_grid(&planes.points, cutoff),
            planes,
            cutoff,
        }
    }

    pub fn cutoff(&self) -> f64 {
        self.cutoff
    }

    /// Signed `n_q · (p − q)` per point, `q` the nearest planar target sample
    /// within the cutoff and `p` the point through `local_to_world`;
    /// `f32::NAN` where there is none.
    pub fn residuals(&self, local: &[[f32; 3]], local_to_world: &[[f64; 4]; 4]) -> Vec<f32> {
        local
            .par_iter()
            .map(|p| {
                let w = transform_point(local_to_world, p.map(f64::from));
                self.probe(w).map_or(f32::NAN, |(r, _)| r as f32)
            })
            .collect()
    }

    /// The signed residual and the distance of `w` to the nearest planar
    /// target sample within the cutoff.
    pub(super) fn probe(&self, w: Vec3) -> Option<(f64, f64)> {
        let j = nearest(&self.grid, self.cutoff, &self.planes.points, w, self.cutoff)?;
        let d = sub(w, self.planes.points[j]);
        Some((dot(self.planes.normals[j], d), norm(d)))
    }
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

fn centroid(points: &[Vec3]) -> Vec3 {
    let sum = points
        .iter()
        .fold([0.0; 3], |s, p| [s[0] + p[0], s[1] + p[1], s[2] + p[2]]);
    sum.map(|x| x / points.len().max(1) as f64)
}

fn build_grid(points: &[Vec3], cell: f64) -> Grid {
    let mut grid = Grid::new();
    for (i, &p) in points.iter().enumerate() {
        grid.entry(key(p, cell)).or_default().push(i as u32);
    }
    grid
}

/// Indices of the points in the 27 cells around `p`, which hold every point
/// within one `cell` of it.
fn around<'a>(grid: &'a Grid, cell: f64, p: Vec3) -> impl Iterator<Item = usize> + 'a {
    let c = key(p, cell);
    (-1..=1).flat_map(move |dx| {
        (-1..=1).flat_map(move |dy| {
            (-1..=1).flat_map(move |dz| {
                grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz])
                    .into_iter()
                    .flatten()
                    .map(|&j| j as usize)
            })
        })
    })
}

/// The point of `points` (on `grid`, cell at least `within`) nearest to `p`
/// and within `within`; ties go to the lower index.
fn nearest(grid: &Grid, cell: f64, points: &[Vec3], p: Vec3, within: f64) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for j in around(grid, cell, p) {
        let d2 = dot(sub(p, points[j]), sub(p, points[j]));
        if d2 <= within * within && best.is_none_or(|(b, bj)| d2 < b || (d2 == b && j < bj)) {
            best = Some((d2, j));
        }
    }
    best.map(|b| b.1)
}

/// PCA normal of each point from its neighbours within `radius`: none with
/// `MIN_NEIGHBOURS` or fewer, planar when `λ_min ≤ planarity · Σλ`.
fn normals(points: &[Vec3], radius: f64, planarity: f64) -> Vec<Option<Normal>> {
    let grid = build_grid(points, radius);
    points
        .par_iter()
        .map(|&p| {
            // The point itself is in its own neighbourhood.
            let near: Vec<Vec3> = around(&grid, radius, p)
                .map(|j| points[j])
                .filter(|&q| norm(sub(p, q)) <= radius)
                .collect();
            if near.len() <= MIN_NEIGHBOURS {
                return None;
            }
            let mean = centroid(&near);
            let mut cov = [0.0; 9];
            for q in &near {
                let d = sub(*q, mean);
                for (i, row) in cov.chunks_mut(3).enumerate() {
                    for (j, x) in row.iter_mut().enumerate() {
                        *x += d[i] * d[j];
                    }
                }
            }
            let (values, vectors) = sym_eigen(&cov, 3);
            Some(Normal {
                n: [vectors[0], vectors[1], vectors[2]],
                planar: values[0] <= planarity * values.iter().sum::<f64>(),
            })
        })
        .collect()
}

/// `d_0 = min(max_start, max(3 · pair RMSE, 4 · h_0))`.
fn start_threshold(max_start: f64, pair_rmse: f64, h0: f64) -> f64 {
    max_start.min((3.0 * pair_rmse).max(4.0 * h0))
}

/// `f_k = min(2 · h_k, d_k)` for the level's starting threshold `d_k`.
fn threshold_floor(h: f64, start: f64) -> f64 {
    (2.0 * h).min(start)
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    (values[(n - 1) / 2] + values[n / 2]) / 2.0
}

/// Median absolute deviation about the median.
fn mad(values: &mut [f64]) -> f64 {
    let centre = median(values);
    values.iter_mut().for_each(|v| *v = (*v - centre).abs());
    median(values)
}

#[derive(Clone, Copy)]
struct TargetInfo {
    /// In-region target samples at the level's spacing.
    kept: u64,
    /// Their centroid, the level's solve centre.
    centroid: Vec3,
    sampling: f64,
    normals: f64,
}

fn target_level(
    target: &CloudPoints,
    region: &Region,
    h: f64,
    params: &Params,
) -> (Planes, TargetInfo) {
    let started = Instant::now();
    let samples = sample_level(
        target,
        &Similarity::IDENTITY,
        &target.local_to_world,
        region,
        h,
    );
    let sampling = started.elapsed().as_secs_f64();
    let started = Instant::now();
    let found = normals(&samples, params.normal_radius * h, params.planarity);
    let centre = centroid(&samples);
    // ponytail: away from the target samples' centroid keeps one sign per
    // surface of a compact scene; scan-station origins would be exact.
    let mut planes = Planes::default();
    for (&p, found) in samples.iter().zip(&found) {
        if let Some(Normal { n, planar: true }) = *found {
            let sign = if dot(n, sub(p, centre)) < 0.0 {
                -1.0
            } else {
                1.0
            };
            planes.points.push(p);
            planes.normals.push(n.map(|x| sign * x));
        }
    }
    let info = TargetInfo {
        kept: samples.len() as u64,
        centroid: centre,
        sampling,
        normals: started.elapsed().as_secs_f64(),
    };
    (planes, info)
}

/// Partial normal equations of a chunk of moving samples, over the unknowns
/// `[ωx, ωy, ωz, τx, τy, τz]`.
struct Sums {
    a: [f64; 36],
    b: [f64; 6],
    weight: f64,
    squares: f64,
    residuals: Vec<f64>,
}

impl Default for Sums {
    fn default() -> Self {
        Sums {
            a: [0.0; 36],
            b: [0.0; 6],
            weight: 0.0,
            squares: 0.0,
            residuals: Vec::new(),
        }
    }
}

/// One correspondence pass over a level.
struct Pass<'a> {
    moving: &'a [Vec3],
    normals: &'a [Option<Normal>],
    planes: &'a Planes,
    grid: &'a Grid,
    cell: f64,
    centre: Vec3,
    cos: f64,
}

impl Pass<'_> {
    /// Sums over the moving samples carried by `delta`, threshold `d`.
    fn sums(&self, delta: &Similarity, d: f64) -> Sums {
        let rot = quat_matrix(delta.rotation);
        let chunks: Vec<Sums> = self
            .moving
            .par_chunks(CHUNK)
            .zip(self.normals.par_chunks(CHUNK))
            .map(|(points, normals)| {
                let mut s = Sums::default();
                for (&p, normal) in points.iter().zip(normals) {
                    let Some(normal) = normal else { continue };
                    let moved = mat_vec(&rot, p);
                    let x: Vec3 =
                        std::array::from_fn(|k| delta.scale * moved[k] + delta.translation[k]);
                    let Some(j) = nearest(self.grid, self.cell, &self.planes.points, x, d) else {
                        continue;
                    };
                    let nq = self.planes.normals[j];
                    if dot(mat_vec(&rot, normal.n), nq).abs() < self.cos {
                        continue;
                    }
                    let r = dot(nq, sub(x, self.planes.points[j]));
                    let w = (1.0 - (r / d).powi(2)).powi(2);
                    let rotation = cross(sub(x, self.centre), nq);
                    let row = [rotation[0], rotation[1], rotation[2], nq[0], nq[1], nq[2]];
                    add_row(&mut s.a, &mut s.b, &row, r, w);
                    s.weight += w;
                    s.squares += r * r;
                    s.residuals.push(r);
                }
                s
            })
            .collect();
        let mut total = Sums::default();
        for s in chunks {
            for (t, x) in total.a.iter_mut().zip(s.a) {
                *t += x;
            }
            for (t, x) in total.b.iter_mut().zip(s.b) {
                *t += x;
            }
            total.weight += s.weight;
            total.squares += s.squares;
            total.residuals.extend(s.residuals);
        }
        total
    }
}

/// `A += w·rowᵀrow`, `b += w·r·row`.
fn add_row(a: &mut [f64; 36], b: &mut [f64; 6], row: &[f64; 6], r: f64, w: f64) {
    for i in 0..6 {
        for j in 0..6 {
            a[i * 6 + j] += w * row[i] * row[j];
        }
        b[i] += w * r * row[i];
    }
}

/// Adds the pair anchors to `sums`: three point-to-point rows per pair, the
/// pairs together weighing `alpha` times the surface weight, split by `share`.
fn add_anchors(
    sums: &mut Sums,
    anchors: &[(Vec3, Vec3, f64)],
    delta: &Similarity,
    centre: Vec3,
    alpha: f64,
) {
    for &(moving, target, share) in anchors {
        let x = delta.apply(moving);
        let y = sub(x, centre);
        let w = alpha * sums.weight * share;
        for axis in 0..3 {
            let mut e = [0.0; 3];
            e[axis] = 1.0;
            let rotation = cross(y, e);
            let row = [rotation[0], rotation[1], rotation[2], e[0], e[1], e[2]];
            add_row(&mut sums.a, &mut sums.b, &row, x[axis] - target[axis], w);
        }
    }
}

/// Solves `A δ = −b` over the free unknowns, the rest zero.
fn solve_step(sums: &Sums, keep_vertical: bool) -> Result<[f64; 6]> {
    let free: &[usize] = if keep_vertical {
        &[2, 3, 4, 5]
    } else {
        &[0, 1, 2, 3, 4, 5]
    };
    let n = free.len();
    let mut a = vec![0.0; n * n];
    for (i, &fi) in free.iter().enumerate() {
        for (j, &fj) in free.iter().enumerate() {
            a[i * n + j] = sums.a[fi * 6 + fj];
        }
    }
    // ponytail: a ridge keeps a flat geometry solvable (zero step along the
    // unconstrained direction); the Task 5 degeneracy report names it.
    let ridge = 1e-9 * (0..n).map(|i| a[i * n + i]).sum::<f64>() / n as f64;
    for i in 0..n {
        a[i * n + i] += ridge;
    }
    let rhs: Vec<f64> = free.iter().map(|&i| -sums.b[i]).collect();
    let solved = cholesky_solve(&a, &rhs, n)
        .ok_or_else(|| Error::Invalid("The alignment step could not be solved.".to_string()))?;
    let mut delta = [0.0; 6];
    for (&i, x) in free.iter().zip(solved) {
        delta[i] = x;
    }
    Ok(delta)
}

fn rotation_from(omega: Vec3) -> [f64; 4] {
    let angle = norm(omega);
    if angle == 0.0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let (s, c) = (angle / 2.0).sin_cos();
    [
        omega[0] / angle * s,
        omega[1] / angle * s,
        omega[2] / angle * s,
        c,
    ]
}

/// Refines `setup.start` against `target` on points already loaded.
///
/// Per level, both clouds are voxel-sampled (the moving one under the current
/// estimate), the moving samples get normals, and robust point-to-plane
/// Gauss-Newton steps run until converged or at the iteration limit. Too
/// little overlap ends the run with the last estimate.
pub fn refine_points(
    moving: &CloudPoints,
    target: &CloudPoints,
    setup: &Setup,
    cancel: &CancelToken,
    on_event: &(dyn Fn(Event) + Sync),
) -> Result<(Refinement, ResidualField)> {
    let Setup {
        region,
        pairs,
        start,
        params,
    } = setup;
    params.validate()?;
    check_region(region)?;
    if pairs.len() != start.errors.len() {
        return Err(Error::Invalid(
            "The pair result does not match the pairs.".to_string(),
        ));
    }
    let check = || {
        if cancel.load(Ordering::Acquire) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    };
    check()?;

    let levels = params.levels;
    let h_final = moving.spacing.max(target.spacing);
    let spacing = |k: u32| h_final * f64::from(1u32 << (levels - 1 - k));
    let d_eval = start_threshold(params.max_start, start.rmse, spacing(0));
    let cos = params.normal_angle_deg.to_radians().cos();

    let (fine_planes, fine_info) = target_level(target, region, h_final, params);
    let field = ResidualField::new(fine_planes, d_eval);
    check()?;
    // E: the finest-level moving samples at the pair result, fixed for the
    // run, in the frame the pairs and both transforms apply to.
    let back = invert_similarity(&start.transform.matrix());
    let e: Vec<Vec3> = sample_level(
        moving,
        &start.transform,
        &target.local_to_world,
        region,
        h_final,
    )
    .into_iter()
    .map(|w| transform_point(&back, w))
    .collect();
    check()?;

    let inverse_square: Vec<f64> = pairs.iter().map(|p| 1.0 / precision(p).powi(2)).collect();
    let total_inverse: f64 = inverse_square.iter().sum();

    let mut estimate = start.transform;
    let (mut d, mut d_used) = (d_eval, d_eval);
    let mut runs = Vec::new();
    let (mut log, mut sampling, mut warnings, mut timings) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for k in 0..levels {
        check()?;
        let h = spacing(k);
        let started = Instant::now();
        let samples = sample_level(moving, &estimate, &target.local_to_world, region, h);
        let moving_sampling = started.elapsed().as_secs_f64();
        check()?;
        let owned;
        let (planes, info) = if k + 1 == levels {
            (&field.planes, fine_info)
        } else {
            owned = target_level(target, region, h, params);
            (&owned.0, owned.1)
        };
        let started = Instant::now();
        let moving_normals = normals(&samples, params.normal_radius * h, params.planarity);
        let moving_normals_secs = started.elapsed().as_secs_f64();
        check()?;
        let sampling_row = |cloud, levels_read, read: usize, kept| SamplingRow {
            level: k,
            cloud,
            levels_read,
            h,
            points_read: read as u64,
            points_kept: kept,
        };
        sampling.push(sampling_row(
            Role::Moving,
            moving.levels_read,
            moving.points.len(),
            samples.len() as u64,
        ));
        sampling.push(sampling_row(
            Role::Target,
            target.levels_read,
            target.points.len(),
            info.kept,
        ));
        timings.push((
            format!("level {k} sampling"),
            moving_sampling + info.sampling,
        ));
        timings.push((
            format!("level {k} normals"),
            moving_normals_secs + info.normals,
        ));

        let started = Instant::now();
        let level_start = estimate;
        // Carried from the level before, raised to the floor of this one.
        d = d.max(params.max_start.min(2.0 * h));
        let floor = threshold_floor(h, d);
        let centre = info.centroid;
        let anchors: Vec<(Vec3, Vec3, f64)> = pairs
            .iter()
            .zip(&inverse_square)
            .map(|(p, w)| (level_start.apply(p.moving), p.target, w / total_inverse))
            .collect();
        let need = MIN_CORRESPONDENCES.max((0.01 * samples.len() as f64).ceil() as u64);
        let mut cell = d;
        let mut grid = build_grid(&planes.points, cell);
        let mut delta = Similarity::IDENTITY;
        let (mut stop, mut iterations) = (Stop::Limit, 0);
        for iteration in 0..params.iterations {
            check()?;
            if d < cell / 2.0 {
                cell = d;
                grid = build_grid(&planes.points, cell);
            }
            d_used = d;
            let pass = Pass {
                moving: &samples,
                normals: &moving_normals,
                planes,
                grid: &grid,
                cell,
                centre,
                cos,
            };
            let mut sums = pass.sums(&delta, d);
            let count = sums.residuals.len() as u64;
            if count < need {
                stop = Stop::TooLittleOverlap;
                break;
            }
            let rmse = (sums.squares / count as f64).sqrt();
            add_anchors(&mut sums, &anchors, &delta, centre, params.anchor_weight);
            let step = solve_step(&sums, params.keep_vertical)?;
            let (omega, tau) = ([step[0], step[1], step[2]], [step[3], step[4], step[5]]);
            let rotation = rotation_from(omega);
            let carried = mat_vec(&quat_matrix(rotation), centre);
            delta = delta.then(&Similarity {
                rotation,
                translation: std::array::from_fn(|a| centre[a] + tau[a] - carried[a]),
                scale: 1.0,
            });
            estimate = level_start.then(&delta);
            let (rotation_step_deg, translation_step) = (norm(omega).to_degrees(), norm(tau));
            let row = IterationRow {
                level: k,
                iteration,
                scale_estimated: false,
                h,
                threshold: d,
                correspondences: count,
                moving_samples: samples.len() as u64,
                rmse,
                overlap: count as f64 / samples.len() as f64,
                rotation_step_deg,
                translation_step,
                scale: estimate.scale,
            };
            log.push(row);
            d = floor.max(d.min(3.0 * 1.4826 * mad(&mut sums.residuals)));
            on_event(Event::Iteration(row, estimate));
            check()?;
            iterations += 1;
            if rotation_step_deg < params.converged_rotation_deg
                && translation_step < params.converged_translation * h
            {
                stop = Stop::Converged;
                break;
            }
        }
        timings.push((format!("level {k}"), started.elapsed().as_secs_f64()));
        runs.push(LevelRun {
            level: k,
            scale_estimated: false,
            stop,
            iterations,
        });
        if stop == Stop::TooLittleOverlap {
            warnings.push(format!(
                "Too little overlap at level {} of {levels}: stopped with the last good estimate.",
                k + 1
            ));
            break;
        }
    }
    let quality_pairs = quality(&field, &e, &start.transform, d_used, pairs);
    let quality_refined = quality(&field, &e, &estimate, d_used, pairs);
    let mean_square = pairs.iter().map(|p| precision(p).powi(2)).sum::<f64>();
    let pair_slack = 2.0 * (mean_square / pairs.len().max(1) as f64).sqrt();
    let mm = |x: f64| format!("{:.1}", x * 1000.0);
    let refused = if quality_refined.score > quality_pairs.score {
        Some(format!(
            "Refine made the fit worse (score {} mm to {} mm). Keeping the pair result.",
            mm(quality_pairs.score),
            mm(quality_refined.score)
        ))
    } else if quality_refined.pair_rmse > quality_pairs.pair_rmse.max(pair_slack) {
        Some(format!(
            "Refine moved the pairs beyond their pick precision (pair RMSE {} mm to {} mm). Keeping the pair result.",
            mm(quality_pairs.pair_rmse),
            mm(quality_refined.pair_rmse)
        ))
    } else {
        None
    };
    let offered = if refused.is_some() {
        Which::Pairs
    } else {
        Which::Refined
    };
    warnings.extend(refused);
    let refinement = Refinement {
        pair_result: start.transform,
        refined: estimate,
        offered,
        d_eval,
        d_final: d_used,
        quality_pairs,
        quality_refined,
        pair_slack,
        levels: runs,
        log,
        sampling,
        warnings,
        timings,
    };
    Ok((refinement, field))
}

/// The overlap of the clouds' world boxes (the moving one at the pair
/// result), cut to the target's clip box when that keeps its inside, and
/// grown by `max_start`, how far the result may sit from the pair result. In
/// the target's frame.
// ponytail: lasso and plane shapes do not shrink it, so a small lasso over a
// large cloud samples coarser than `sample`.
fn overlap_box(moving: &CloudInput, target: &CloudInput, setup: &Setup) -> Aabb {
    let world = |cloud: &CloudInput| {
        let root = cloud.octree.root();
        box_through(&cloud.local_to_world, &local_box(cloud.octree, root))
    };
    let at_pair_result = box_through(&setup.start.transform.matrix(), &world(moving));
    let mut boxes = vec![at_pair_result, world(target)];
    if let Some((min, max, true)) = setup.region.clip {
        boxes.push(box_through(&target.local_to_world, &Aabb::new(min, max)));
    }
    let mut overlap = boxes[0];
    for b in &boxes[1..] {
        overlap = Aabb::new(
            std::array::from_fn(|a| overlap.min[a].max(b.min[a])),
            std::array::from_fn(|a| overlap.max[a].min(b.max[a])),
        );
    }
    overlap.expanded(setup.params.max_start)
}

/// Loads both octrees over the overlap of their boxes, then
/// [`refine_points`]. Cancel and progress as there; `Event::Read` reports the
/// loads.
pub fn refine(
    moving: &CloudInput,
    target: &CloudInput,
    setup: &Setup,
    cancel: &CancelToken,
    on_event: &(dyn Fn(Event) + Sync),
) -> Result<(Refinement, ResidualField)> {
    setup.params.validate()?;
    check_region(&setup.region)?;
    let overlap = overlap_box(moving, target, setup);
    // The moving cloud is read in its own frame, before the pair result.
    let back = invert_similarity(&setup.start.transform.matrix());
    let boxes = [box_through(&back, &overlap), overlap];
    let mut loads = Vec::new();
    let mut points = Vec::new();
    for ((name, cloud), world_box) in [("load moving", moving), ("load target", target)]
        .into_iter()
        .zip(&boxes)
    {
        let started = Instant::now();
        points.push(load(
            cloud,
            world_box,
            setup.params.sample,
            cancel,
            on_event,
        )?);
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        loads.push((name.to_string(), started.elapsed().as_secs_f64()));
    }
    let (mut refinement, field) = refine_points(&points[0], &points[1], setup, cancel, on_event)?;
    refinement.timings.splice(0..0, loads);
    Ok((refinement, field))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane_z0(n: usize, h: f64) -> Vec<Vec3> {
        (0..n)
            .flat_map(|i| (0..n).map(move |j| [i as f64 * h, j as f64 * h, 0.0]))
            .collect()
    }

    fn not_planar(n: &Option<Normal>) -> bool {
        n.is_none_or(|n| !n.planar)
    }

    #[test]
    fn params_default_matches_the_spec() {
        let want = Params {
            sample: 200_000,
            levels: 3,
            iterations: 30,
            max_start: 0.20,
            normal_radius: 2.5,
            normal_angle_deg: 30.0,
            planarity: 0.05,
            anchor_weight: 0.20,
            scale_bound: 0.02,
            estimate_scale: false,
            keep_vertical: true,
            converged_rotation_deg: 0.001,
            converged_translation: 0.01,
            converged_scale: 1e-6,
            bootstrap_draws: 200,
            bootstrap_cells: 8,
            condition_limit: 1e3,
            seed: 0x5EED,
        };
        assert_eq!(Params::default(), want);
        want.validate().unwrap();

        let refusal = |params: Params| params.validate().unwrap_err().to_string();
        let with = Params::default;
        assert_eq!(
            refusal(Params {
                sample: 10_000,
                ..with()
            }),
            "sample must be 20000 to 2000000, not 10000."
        );
        assert_eq!(
            refusal(Params {
                scale_bound: 0.2,
                ..with()
            }),
            "scale_bound must be 0.001 to 0.1, not 0.2."
        );
        assert_eq!(
            refusal(Params {
                max_start: 0.0,
                ..with()
            }),
            "max_start must be above 0, not 0."
        );
        assert_eq!(
            refusal(Params {
                levels: 6,
                ..with()
            }),
            "levels must be 1 to 5, not 6."
        );
        assert_eq!(
            refusal(Params {
                anchor_weight: f64::NAN,
                ..with()
            }),
            "anchor_weight must be 0 to 1, not NaN."
        );
    }

    #[test]
    fn normals_on_plane_corner_and_blob() {
        let h = 0.1;
        let radius = 2.5 * h;

        let plane = plane_z0(20, h);
        let found = normals(&plane, radius, 0.05);
        for n in &found {
            let n = n.expect("every plane point has neighbours");
            assert!(n.planar);
            assert!(n.n[0].abs() < 1e-9 && n.n[1].abs() < 1e-9);
            assert!((n.n[2].abs() - 1.0).abs() < 1e-9, "{:?}", n.n);
        }

        // Floor z = 0 (x 0..2) meeting a wall x = 0 (z 0.1..2), along y.
        let mut corner = Vec::new();
        for y in 0..=20 {
            for i in 0..=20 {
                corner.push([i as f64 * h, y as f64 * h, 0.0]);
                if i > 0 {
                    corner.push([0.0, y as f64 * h, i as f64 * h]);
                }
            }
        }
        let found = normals(&corner, radius, 0.05);
        let (mut near_edge, mut flat) = (0, 0);
        for (p, n) in corner.iter().zip(&found) {
            // Interior in y, so the sheets' own ends are not at play. One of
            // x and z is 0, so their sum is the distance to the edge.
            let to_edge = p[0] + p[2];
            if !(0.4..=1.6).contains(&p[1]) {
                continue;
            }
            if to_edge <= 0.15 {
                near_edge += 1;
                assert!(not_planar(n), "{p:?} {n:?}");
            } else if to_edge >= 0.4 {
                flat += 1;
                assert!(n.is_some_and(|n| n.planar), "{p:?} {n:?}");
            }
        }
        assert!(near_edge > 20 && flat > 20, "{near_edge} {flat}");

        let blob: Vec<Vec3> = (0..8)
            .flat_map(|i| {
                (0..8).flat_map(move |j| (0..8).map(move |k| [i, j, k].map(|c| c as f64 * h)))
            })
            .collect();
        assert!(normals(&blob, radius, 0.05).iter().all(not_planar));

        // Six points in a flat cluster have 5 neighbours each; a seventh
        // gives each 6.
        let mut cluster: Vec<Vec3> = (0..6)
            .map(|i| [(i / 2) as f64 * 0.04, (i % 2) as f64 * 0.04, 0.0])
            .collect();
        assert!(normals(&cluster, radius, 0.05).iter().all(Option::is_none));
        cluster.push([0.12, 0.02, 0.0]);
        let found = normals(&cluster, radius, 0.05);
        assert!(found.iter().all(|n| n.is_some_and(|n| n.planar)));
    }

    #[test]
    fn thresholds_follow_builder_check_1() {
        assert_eq!(start_threshold(0.2, 0.1, 0.01), 0.2);
        assert!((start_threshold(0.2, 0.001, 0.01) - 0.04).abs() < 1e-12);
        assert_eq!(start_threshold(0.02, 0.001, 0.01), 0.02);
        assert_eq!(threshold_floor(0.1, 0.5), 0.2);
        assert_eq!(threshold_floor(0.1, 0.15), 0.15);
    }
}
