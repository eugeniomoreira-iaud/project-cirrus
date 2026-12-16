//! The fine alignment: normals on voxel samples, then a coarse-to-fine robust
//! point-to-plane Gauss-Newton loop anchored on the picked pairs.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::auto::{refine_auto, PassRecord, KEEP_OVERLAP, WORSE};
use super::linalg::{
    cholesky_solve, invert_similarity, mat_vec, quat_matrix, sym_eigen, transform_point, SplitMix64,
};
use super::pairs::{check_scale, precision, Pair, PairSolve};
use super::quality::{
    degeneracy, matched_rms, quality, Direction, Quality, ScaleReport, Uncertainty,
};
use super::sample::{
    box_through, check_region, load, local_box, sample_level, CloudInput, CloudPoints, Event,
    Region,
};
use super::{Similarity, Vec3};
use crate::grid::{around, build_grid, key, nearest, Grid};
use crate::{Aabb, CancelToken, Error, Result};

/// Samples are summed in fixed chunks of this many points, in chunk order, so
/// a run is bit-identical whatever the thread count.
const CHUNK: usize = 4096;
/// A normal needs this many neighbours besides the point itself.
const MIN_NEIGHBOURS: usize = 6;
/// Fewer accepted correspondences than this (or 1 % of the moving samples) end the run.
const MIN_CORRESPONDENCES: u64 = 100;
/// Anchors and Keep vertical are reported when the surfaces alone fit this much better, as a
/// ratio and in metres. Real data, free tilt: good picks 1.01, biased ones 1.31 and up.
const ANCHOR_MISFIT: (f64, f64) = (1.15, 0.005);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Params {
    /// Passes from wide to tight that pick their own start distance and samples.
    #[serde(default)]
    pub auto: bool,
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
            auto: false,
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
        fn above_zero(field: &str, value: f64) -> Result<()> {
            if value.is_finite() && value > 0.0 {
                return Ok(());
            }
            Err(Error::Invalid(format!(
                "{field} must be above 0, not {value}."
            )))
        }
        within("sample", self.sample, 20_000, 2_000_000)?;
        within("levels", self.levels, 1, 5)?;
        within("iterations", self.iterations, 1, 200)?;
        above_zero("max_start", self.max_start)?;
        above_zero("normal_radius", self.normal_radius)?;
        within("normal_angle_deg", self.normal_angle_deg, 5.0, 90.0)?;
        above_zero("planarity", self.planarity)?;
        within("anchor_weight", self.anchor_weight, 0.0, 1.0)?;
        within("scale_bound", self.scale_bound, 0.001, 0.10)?;
        above_zero("converged_rotation_deg", self.converged_rotation_deg)?;
        above_zero("converged_translation", self.converged_translation)?;
        above_zero("converged_scale", self.converged_scale)?;
        within("bootstrap_draws", self.bootstrap_draws, 2, u32::MAX)?;
        within("bootstrap_cells", self.bootstrap_cells, 1, u32::MAX)?;
        above_zero("condition_limit", self.condition_limit)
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
    /// Why the guard kept the starting alignment: the sentence also ending `warnings`.
    /// `None` when `offered` is `Refined`.
    #[serde(default)]
    pub refusal: Option<String>,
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
    /// Standard deviation of the final estimate over the spatial block
    /// bootstrap: rx, ry, rz in degrees, tx, ty, tz in metres, scale. The
    /// translations are of the shift about the level's target-sample centroid,
    /// not of `Similarity::translation`. `None` for a parameter held fixed, or
    /// with too little overlap.
    pub sigma: [Option<f64>; 7],
    /// Of the surface-only rotation-translation normal matrix, rotations per
    /// region radius; 0 with too little overlap.
    pub condition: f64,
    /// The weakest direction when `condition` is above the limit.
    pub weak: Option<Direction>,
    /// With `estimate_scale`, once the finest level ran.
    pub scale: Option<ScaleReport>,
    pub warnings: Vec<String>,
    /// Seconds per named phase.
    pub timings: Vec<(String, f64)>,
    /// Each pass of the automatic mode; empty for a manual run.
    #[serde(default)]
    pub passes: Vec<PassRecord>,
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

/// PCA normal of each point from its neighbours within `radius`: none with
/// `MIN_NEIGHBOURS` or fewer, planar when `λ_min ≤ planarity · Σλ`.
fn normals(points: &[Vec3], radius: f64, planarity: f64) -> Vec<Option<Normal>> {
    let grid = build_grid(points, radius);
    points
        .par_iter()
        // Leaves of 64: split down to single points, a debug build needs
        // 0.7 MB of stack on a rayon worker, and tests share the pool.
        .with_min_len(64)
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

/// Normal equations over the unknowns `[ωx, ωy, ωz, τx, τy, τz, log s]`.
type Equations = ([f64; 49], [f64; 7]);

const EMPTY: Equations = ([0.0; 49], [0.0; 7]);

/// `(a, b) += part`.
fn add_to(a: &mut [f64; 49], b: &mut [f64; 7], part: &Equations) {
    for (t, x) in a.iter_mut().zip(&part.0) {
        *t += x;
    }
    for (t, x) in b.iter_mut().zip(&part.1) {
        *t += x;
    }
}

/// Partial normal equations of a chunk of moving samples.
struct Sums {
    a: [f64; 49],
    b: [f64; 7],
    weight: f64,
    squares: f64,
    residuals: Vec<f64>,
    /// Per block of a world grid, when asked for, in key order.
    blocks: BTreeMap<[i64; 3], Equations>,
}

impl Default for Sums {
    fn default() -> Self {
        Sums {
            a: [0.0; 49],
            b: [0.0; 7],
            weight: 0.0,
            squares: 0.0,
            residuals: Vec::new(),
            blocks: BTreeMap::new(),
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
    /// Sums over the moving samples carried by `delta`, threshold `d`; with
    /// `blocks`, also per block of a world grid of that cell.
    fn sums(&self, delta: &Similarity, d: f64, blocks: Option<f64>) -> Sums {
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
                    let y = sub(x, self.centre);
                    let rotation = cross(y, nq);
                    let row = [
                        rotation[0],
                        rotation[1],
                        rotation[2],
                        nq[0],
                        nq[1],
                        nq[2],
                        dot(nq, y),
                    ];
                    add_row(&mut s.a, &mut s.b, &row, r, w);
                    if let Some(cell) = blocks {
                        let (a, b) = s.blocks.entry(key(x, cell)).or_insert(EMPTY);
                        add_row(a, b, &row, r, w);
                    }
                    s.weight += w;
                    s.squares += r * r;
                    s.residuals.push(r);
                }
                s
            })
            .collect();
        let mut total = Sums::default();
        for s in chunks {
            add_to(&mut total.a, &mut total.b, &(s.a, s.b));
            total.weight += s.weight;
            total.squares += s.squares;
            total.residuals.extend(s.residuals);
            for (k, block) in s.blocks {
                let (a, b) = total.blocks.entry(k).or_insert(EMPTY);
                add_to(a, b, &block);
            }
        }
        total
    }
}

/// `A += w·rowᵀrow`, `b += w·r·row`.
fn add_row(a: &mut [f64; 49], b: &mut [f64; 7], row: &[f64; 7], r: f64, w: f64) {
    for i in 0..7 {
        for j in 0..7 {
            a[i * 7 + j] += w * row[i] * row[j];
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
            let row = [
                rotation[0],
                rotation[1],
                rotation[2],
                e[0],
                e[1],
                e[2],
                y[axis],
            ];
            add_row(&mut sums.a, &mut sums.b, &row, x[axis] - target[axis], w);
        }
    }
}

/// The unknowns a step solves for: two rotations less with the vertical
/// kept, the log scale on top when it is estimated.
fn free_unknowns(keep_vertical: bool, scale: bool) -> Vec<usize> {
    let mut free = if keep_vertical {
        vec![2, 3, 4, 5]
    } else {
        vec![0, 1, 2, 3, 4, 5]
    };
    if scale {
        free.push(6);
    }
    free
}

/// Solves `A δ = −b` over the free unknowns, the rest zero. `scale` is
/// `None` to solve for the log scale, or the value it is held at.
fn solve_step(sums: &Sums, keep_vertical: bool, scale: Option<f64>) -> Result<[f64; 7]> {
    let free = free_unknowns(keep_vertical, scale.is_none());
    let n = free.len();
    let mut a = vec![0.0; n * n];
    for (i, &fi) in free.iter().enumerate() {
        for (j, &fj) in free.iter().enumerate() {
            a[i * n + j] = sums.a[fi * 7 + fj];
        }
    }
    // ponytail: a ridge keeps a flat geometry solvable (zero step along the
    // unconstrained direction); the degeneracy report names it.
    let ridge = 1e-9 * (0..n).map(|i| a[i * n + i]).sum::<f64>() / n as f64;
    for i in 0..n {
        a[i * n + i] += ridge;
    }
    let held = scale.unwrap_or(0.0);
    let rhs: Vec<f64> = free
        .iter()
        .map(|&i| -sums.b[i] - sums.a[i * 7 + 6] * held)
        .collect();
    let solved = cholesky_solve(&a, &rhs, n)
        .ok_or_else(|| Error::Invalid("The alignment step could not be solved.".to_string()))?;
    let mut delta = [0.0; 7];
    delta[6] = held;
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

fn check(cancel: &CancelToken) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// What the runs of a level share besides the level itself.
struct Env<'a> {
    params: &'a Params,
    cos: f64,
    /// The scale the pairs gave; the scale bound is about it.
    pair_scale: f64,
    cancel: &'a CancelToken,
    on_event: &'a (dyn Fn(Event) + Sync),
}

/// One level's moving samples and normals, the planes to align them to and
/// the anchors, at the estimate the level starts from.
struct Level<'a> {
    k: u32,
    h: f64,
    samples: Vec<Vec3>,
    normals: Vec<Option<Normal>>,
    planes: &'a Planes,
    /// The solve centre: the target samples' centroid.
    centre: Vec3,
    /// Pair picks as `(moving at the level start, target, share)`.
    anchors: Vec<(Vec3, Vec3, f64)>,
    need: u64,
    start: Similarity,
}

/// One run of a level's iterations from its start.
struct Run {
    /// The steps taken, applied to the samples.
    delta: Similarity,
    estimate: Similarity,
    /// The threshold after the last shrink, for the next level.
    d: f64,
    /// The threshold of the last correspondence search.
    d_used: f64,
    stop: Stop,
    iterations: u32,
    scaled: bool,
    /// The last step was cut at the scale bound.
    bound_hit: bool,
}

impl Run {
    fn level_run(&self, level: u32) -> LevelRun {
        LevelRun {
            level,
            scale_estimated: self.scaled,
            stop: self.stop,
            iterations: self.iterations,
        }
    }
}

impl Level<'_> {
    /// Gauss-Newton steps from threshold `d` until converged, at the iteration
    /// limit, or short of overlap; with `scaled` the log scale is a free
    /// unknown, kept within the bound around the pair scale.
    fn run(&self, env: &Env, scaled: bool, mut d: f64, log: &mut Vec<IterationRow>) -> Result<Run> {
        let params = env.params;
        let floor = threshold_floor(self.h, d);
        let (low, high) = (
            env.pair_scale * (1.0 - params.scale_bound),
            env.pair_scale * (1.0 + params.scale_bound),
        );
        let mut cell = d;
        let mut grid = build_grid(&self.planes.points, cell);
        let mut delta = Similarity::IDENTITY;
        let mut estimate = self.start;
        let (mut stop, mut iterations, mut d_used, mut bound_hit) = (Stop::Limit, 0, d, false);
        for iteration in 0..params.iterations {
            check(env.cancel)?;
            if d < cell / 2.0 {
                cell = d;
                grid = build_grid(&self.planes.points, cell);
            }
            d_used = d;
            let pass = Pass {
                moving: &self.samples,
                normals: &self.normals,
                planes: self.planes,
                grid: &grid,
                cell,
                centre: self.centre,
                cos: env.cos,
            };
            let mut sums = pass.sums(&delta, d, None);
            let count = sums.residuals.len() as u64;
            if count < self.need {
                stop = Stop::TooLittleOverlap;
                break;
            }
            let rmse = (sums.squares / count as f64).sqrt();
            add_anchors(
                &mut sums,
                &self.anchors,
                &delta,
                self.centre,
                params.anchor_weight,
            );
            let held = if scaled { None } else { Some(0.0) };
            let mut step = solve_step(&sums, params.keep_vertical, held)?;
            if scaled {
                let now = self.start.scale * delta.scale;
                let wanted = now * step[6].exp();
                bound_hit = wanted < low || wanted > high;
                if bound_hit {
                    // Solve again with the scale held at the bound.
                    let held = (wanted.clamp(low, high) / now).ln();
                    step = solve_step(&sums, params.keep_vertical, Some(held))?;
                }
            }
            let (omega, tau) = ([step[0], step[1], step[2]], [step[3], step[4], step[5]]);
            let grow = step[6].exp();
            let rotation = rotation_from(omega);
            let carried = mat_vec(&quat_matrix(rotation), self.centre).map(|x| grow * x);
            delta = delta.then(&Similarity {
                rotation,
                translation: std::array::from_fn(|a| self.centre[a] + tau[a] - carried[a]),
                scale: grow,
            });
            estimate = self.start.then(&delta);
            let (rotation_step_deg, translation_step) = (norm(omega).to_degrees(), norm(tau));
            let row = IterationRow {
                level: self.k,
                iteration,
                scale_estimated: scaled,
                h: self.h,
                threshold: d,
                correspondences: count,
                moving_samples: self.samples.len() as u64,
                rmse,
                overlap: count as f64 / self.samples.len() as f64,
                rotation_step_deg,
                translation_step,
                scale: estimate.scale,
            };
            log.push(row);
            d = floor.max(d.min(3.0 * 1.4826 * mad(&mut sums.residuals)));
            (env.on_event)(Event::Iteration(row, estimate));
            check(env.cancel)?;
            iterations += 1;
            if rotation_step_deg < params.converged_rotation_deg
                && translation_step < params.converged_translation * self.h
                && step[6].abs() < params.converged_scale
            {
                stop = Stop::Converged;
                break;
            }
        }
        Ok(Run {
            delta,
            estimate,
            d,
            d_used,
            stop,
            iterations,
            scaled,
            bound_hit,
        })
    }

    /// The bootstrap σ and the degeneracy of `run`, from the correspondences
    /// at its final estimate and threshold; none with too little overlap.
    /// `diagonal` is that of the evaluation set's box.
    fn uncertainty(&self, env: &Env, run: &Run, diagonal: f64) -> Result<Uncertainty> {
        check(env.cancel)?;
        let params = env.params;
        let block = diagonal / f64::from(params.bootstrap_cells);
        if !(block > 0.0 && block.is_finite()) {
            return Ok(Uncertainty::default());
        }
        let grid = build_grid(&self.planes.points, run.d_used);
        let pass = Pass {
            moving: &self.samples,
            normals: &self.normals,
            planes: self.planes,
            grid: &grid,
            cell: run.d_used,
            centre: self.centre,
            cos: env.cos,
        };
        let sums = pass.sums(&run.delta, run.d_used, Some(block));
        if (sums.residuals.len() as u64) < self.need {
            return Ok(Uncertainty::default());
        }
        let (condition, weak) = degeneracy(
            &sums.a,
            &free_unknowns(params.keep_vertical, false),
            diagonal / 2.0,
            params.condition_limit,
        );

        // The anchors weigh what they weighed in the last step, whatever blocks a draw holds.
        let mut anchors = Sums {
            weight: sums.weight,
            ..Sums::default()
        };
        add_anchors(
            &mut anchors,
            &self.anchors,
            &run.delta,
            self.centre,
            params.anchor_weight,
        );
        let blocks: Vec<&Equations> = sums.blocks.values().collect();
        let held = if run.scaled { None } else { Some(0.0) };
        let mut rng = SplitMix64(params.seed);
        let steps: Vec<[f64; 7]> = (0..params.bootstrap_draws)
            .filter_map(|_| {
                let mut draw = Sums {
                    a: anchors.a,
                    b: anchors.b,
                    ..Sums::default()
                };
                for _ in &blocks {
                    let pick = blocks[(rng.next_u64() % blocks.len() as u64) as usize];
                    add_to(&mut draw.a, &mut draw.b, pick);
                }
                solve_step(&draw, params.keep_vertical, held).ok()
            })
            .collect();
        let mut sigma = [None; 7];
        if blocks.len() > 1 && steps.len() > 1 {
            let n = steps.len() as f64;
            for i in free_unknowns(params.keep_vertical, run.scaled) {
                let mean = steps.iter().map(|s| s[i]).sum::<f64>() / n;
                let spread = (steps.iter().map(|s| (s[i] - mean).powi(2)).sum::<f64>() / n).sqrt();
                sigma[i] = Some(match i {
                    0..=2 => spread.to_degrees(),
                    6 => spread * run.estimate.scale,
                    _ => spread,
                });
            }
        }
        Ok(Uncertainty {
            sigma,
            condition,
            weak,
        })
    }
}

/// Refines `setup.start` against `target` on points already loaded.
///
/// Per level, both clouds are voxel-sampled (the moving one under the current
/// estimate), the moving samples get normals, and robust point-to-plane
/// Gauss-Newton steps run until converged or at the iteration limit. A
/// level short of overlap hands its estimate to the next one; the run ends
/// there only if the finest level matches nothing either. With
/// `estimate_scale` the finest level runs twice from the same start, scaled
/// and at the pair scale, and keeps the scaled run only if its scale is
/// significant and fits the shared points no worse. The bootstrap and the degeneracy test run
/// at the end of the last run's level.
pub fn refine_points(
    moving: &CloudPoints,
    target: &CloudPoints,
    setup: &Setup,
    cancel: &CancelToken,
    on_event: &(dyn Fn(Event) + Sync),
) -> Result<(Refinement, ResidualField)> {
    let pair_scale = setup.start.transform.scale;
    refine_about(moving, target, setup, pair_scale, cancel, on_event)
}

/// [`refine_points`] with the scale bound and report about `pair_scale`, which
/// is not the start's scale once an earlier automatic pass has moved it.
pub(super) fn refine_about(
    moving: &CloudPoints,
    target: &CloudPoints,
    setup: &Setup,
    pair_scale: f64,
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
    check_scale(start.transform.scale)?;
    check(cancel)?;

    let levels = params.levels;
    let h_final = moving.spacing.max(target.spacing);
    let spacing = |k: u32| h_final * f64::from(1u32 << (levels - 1 - k));
    let d_eval = if pairs.is_empty() {
        params.max_start
    } else {
        start_threshold(params.max_start, start.rmse, spacing(0))
    };
    let env = Env {
        params,
        cos: params.normal_angle_deg.to_radians().cos(),
        pair_scale,
        cancel,
        on_event,
    };

    let (fine_planes, fine_info) = target_level(target, region, h_final, params);
    let field = ResidualField::new(fine_planes, d_eval);
    check(cancel)?;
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
    check(cancel)?;
    let diagonal = if e.is_empty() {
        0.0
    } else {
        let (low, high) = e
            .iter()
            .fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), p| {
                (
                    std::array::from_fn(|k| lo[k].min(p[k])),
                    std::array::from_fn(|k| hi[k].max(p[k])),
                )
            });
        norm(sub(high, low))
    };

    let inverse_square: Vec<f64> = pairs.iter().map(|p| 1.0 / precision(p).powi(2)).collect();
    let total_inverse: f64 = inverse_square.iter().sum();
    let mm = |x: f64| format!("{:.1}", x * 1000.0);

    let mut estimate = start.transform;
    let (mut d, mut d_used) = (d_eval, d_eval);
    let mut runs = Vec::new();
    let (mut log, mut sampling, mut warnings, mut timings) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut uncertainty = Uncertainty::default();
    let mut scale = None;
    let mut took_scale = false;
    // The truncated score is dominated by points only one cloud has, so a
    // scale is judged on the matched ones, with the overlap as a guard
    // against a fit that collapsed onto a few. Why `after` fits worse, if so.
    let worse_shared = |before: &Similarity, after: &Similarity, d: f64| {
        let (was, now) = matched_rms(&field, &e, before, after);
        let overlap = |t| quality(&field, &e, t, d, pairs).overlap;
        if now > WORSE * was {
            Some(format!("matched RMS {} mm to {} mm", mm(was), mm(now)))
        } else if overlap(after) < KEEP_OVERLAP * overlap(before) {
            Some("the overlap fell".to_string())
        } else {
            None
        }
    };
    for k in 0..levels {
        check(cancel)?;
        let h = spacing(k);
        let started = Instant::now();
        let samples = sample_level(moving, &estimate, &target.local_to_world, region, h);
        let moving_sampling = started.elapsed().as_secs_f64();
        check(cancel)?;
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
        check(cancel)?;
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
        let level = Level {
            k,
            h,
            need: MIN_CORRESPONDENCES.max((0.01 * samples.len() as f64).ceil() as u64),
            anchors: pairs
                .iter()
                .zip(&inverse_square)
                .map(|(p, w)| (estimate.apply(p.moving), p.target, w / total_inverse))
                .collect(),
            samples,
            normals: moving_normals,
            planes,
            centre: info.centroid,
            start: estimate,
        };
        // Carried from the level before, raised to the floor of this one.
        d = d.max(params.max_start.min(2.0 * h));
        let fixed = level.run(&env, false, d, &mut log)?;
        runs.push(fixed.level_run(k));
        let scaled = if k + 1 == levels && params.estimate_scale {
            let run = level.run(&env, true, d, &mut log)?;
            runs.push(run.level_run(k));
            Some(run)
        } else {
            None
        };
        timings.push((format!("level {k}"), started.elapsed().as_secs_f64()));

        let started = Instant::now();
        let mut chosen = fixed;
        let mut found = None;
        if let Some(scaled) = scaled {
            let bootstrap = level.uncertainty(&env, &scaled, diagonal)?;
            let sigma = bootstrap.sigma[6].unwrap_or(0.0);
            let score = |run: &Run| quality(&field, &e, &run.estimate, run.d_used, pairs).score;
            let report = ScaleReport {
                pair_scale: env.pair_scale,
                estimate: scaled.estimate.scale,
                sigma,
                bound: params.scale_bound,
                bound_hit: scaled.bound_hit,
                significant: sigma > 0.0
                    && (scaled.estimate.scale - env.pair_scale).abs() > 2.0 * sigma,
                score_scaled: score(&scaled),
                score_fixed: score(&chosen),
            };
            if report.bound_hit {
                warnings.push(format!(
                    "Scale hit its ±{} % bound. The estimate is not trustworthy; check the pairs or widen the bound.",
                    (params.scale_bound * 1e4).round() / 100.0
                ));
            }
            let worse = worse_shared(&chosen.estimate, &scaled.estimate, chosen.d_used);
            let held = chosen.estimate.scale;
            let which = if held == env.pair_scale {
                "the pair scale"
            } else {
                "the scale"
            };
            if !report.significant {
                warnings.push(format!(
                    "Scale not significant: kept {which} (factor {held:.7}; with scale {} mm, without {} mm).",
                    mm(report.score_scaled),
                    mm(report.score_fixed)
                ));
            } else if let Some(worse) = worse {
                warnings.push(format!(
                    "Scale factor {:.7} fits the shared points worse ({worse}): kept {which} (factor {held:.7}).",
                    report.estimate
                ));
            } else {
                chosen = scaled;
                found = Some(bootstrap);
                took_scale = true;
            }
            scale = Some(report);
        }
        let from = d;
        (estimate, d, d_used) = (chosen.estimate, chosen.d, chosen.d_used);
        let starved = chosen.stop == Stop::TooLittleOverlap;
        // A coarse voxel far above the threshold can starve clouds that do
        // overlap, so the finest level decides whether to give up.
        let overlap_lost =
            starved && (k + 1 == levels || quality(&field, &e, &estimate, d, pairs).overlap == 0.0);
        if starved {
            let then = if overlap_lost {
                "stopped with the last good estimate"
            } else {
                "went on to the next level"
            };
            warnings.push(format!(
                "Too little overlap at level {} of {levels}: {then}.",
                k + 1
            ));
        }
        if k + 1 == levels || overlap_lost {
            uncertainty = match found {
                Some(found) => found,
                None => level.uncertainty(&env, &chosen, diagonal)?,
            };
            warnings.extend(uncertainty.weak.map(Direction::warning));
            timings.push(("bootstrap".to_string(), started.elapsed().as_secs_f64()));
        }
        // One more run of this level without what holds the cloud: the anchors,
        // then the level constraint. It shows what the surfaces allow.
        let anchored = params.anchor_weight > 0.0 && !pairs.is_empty();
        if k + 1 == levels && (anchored || params.keep_vertical) {
            let started = Instant::now();
            // The RMSE with `base` and with the run let loose, if that is much lower.
            let gain = |base: &Similarity, keep_vertical: bool| -> Result<_> {
                let loose = Params {
                    anchor_weight: 0.0,
                    keep_vertical,
                    ..params.clone()
                };
                let quiet = Env {
                    params: &loose,
                    on_event: &|_| {},
                    ..env
                };
                let free = level.run(&quiet, chosen.scaled, from, &mut Vec::new())?;
                let fit = |t| quality(&field, &e, t, free.d_used, pairs);
                let (held, loose) = (fit(base), fit(&free.estimate));
                let (ratio, least) = ANCHOR_MISFIT;
                let better = held.rmse > ratio * loose.rmse
                    && held.rmse - loose.rmse > least
                    && loose.overlap >= KEEP_OVERLAP * held.overlap;
                Ok((free.estimate, better.then_some((held.rmse, loose.rmse))))
            };
            let mut base = chosen.estimate;
            if anchored {
                let (free, better) = gain(&base, params.keep_vertical)?;
                if let Some((held, free)) = better {
                    warnings.push(format!(
                        "The point pairs held as anchors keep the cloud off the surfaces: RMSE {} mm, {} mm without them. Check the pairs, or untick anchors and run again.",
                        mm(held),
                        mm(free)
                    ));
                }
                base = free;
            }
            if params.keep_vertical {
                if let Some((held, free)) = gain(&base, false)?.1 {
                    warnings.push(format!(
                        "The surfaces fit much better tilted: RMSE {} mm level, {} mm tilted. Check that both clouds are levelled, or untick Keep vertical and run again.",
                        mm(held),
                        mm(free)
                    ));
                }
            }
            timings.push(("anchor check".to_string(), started.elapsed().as_secs_f64()));
        }
        if overlap_lost {
            break;
        }
    }
    let quality_pairs = quality(&field, &e, &start.transform, d_used, pairs);
    let quality_refined = quality(&field, &e, &estimate, d_used, pairs);
    let mean_square = pairs.iter().map(|p| precision(p).powi(2)).sum::<f64>();
    let pair_slack = 2.0 * (mean_square / pairs.len().max(1) as f64).sqrt();
    // A scaled result is judged as the scale was.
    let worse = if took_scale {
        worse_shared(&start.transform, &estimate, d_used)
    } else {
        (quality_refined.score > quality_pairs.score).then(|| {
            format!(
                "score {} mm to {} mm",
                mm(quality_pairs.score),
                mm(quality_refined.score)
            )
        })
    };
    let refused = if let Some(worse) = worse {
        Some(format!(
            "Refine made the fit worse ({worse}). Keeping the current alignment."
        ))
    } else if quality_refined.pair_rmse > quality_pairs.pair_rmse.max(pair_slack) {
        Some(format!(
            "Refine moved the pairs more than their pick precision (pair RMSE {} mm to {} mm, allowed {} mm). Keeping the current alignment.",
            mm(quality_pairs.pair_rmse),
            mm(quality_refined.pair_rmse),
            mm(quality_pairs.pair_rmse.max(pair_slack))
        ))
    } else {
        None
    };
    let offered = if refused.is_some() {
        Which::Pairs
    } else {
        Which::Refined
    };
    warnings.extend(refused.clone());
    let refinement = Refinement {
        pair_result: start.transform,
        refined: estimate,
        offered,
        refusal: refused,
        d_eval,
        d_final: d_used,
        quality_pairs,
        quality_refined,
        pair_slack,
        levels: runs,
        log,
        sampling,
        sigma: uncertainty.sigma,
        condition: uncertainty.condition,
        weak: uncertainty.weak,
        scale,
        warnings,
        timings,
        passes: Vec::new(),
    };
    Ok((refinement, field))
}

/// The overlap of the clouds' world boxes (the moving one at the pair
/// result), cut to the target's clip box when that keeps its inside, and
/// grown by `max_start`, how far the result may sit from the pair result. In
/// the target's frame.
// ponytail: lasso and plane shapes do not shrink it, so a small lasso over a
// large cloud samples coarser than `sample`.
pub(super) fn overlap_box(moving: &CloudInput, target: &CloudInput, setup: &Setup) -> Aabb {
    let world = |cloud: &CloudInput| {
        let root = cloud.octree.root();
        box_through(&cloud.local_to_world, &local_box(cloud.octree, root))
    };
    let at_pair_result = box_through(&setup.start.transform.matrix(), &world(moving));
    let mut boxes = vec![at_pair_result, world(target)];
    // ponytail: a turned box is not cut (the overlap reads all of it);
    // in_region still applies the yaw. Cut by the turned box's bounds if
    // sampling cost matters.
    if let Some(clip) = setup.region.clip.filter(|c| c.keep_inside && c.yaw == 0.0) {
        boxes.push(box_through(
            &target.local_to_world,
            &Aabb::new(clip.min, clip.max),
        ));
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
    if setup.params.auto {
        return refine_auto(moving, target, setup, cancel, on_event);
    }
    let started = Instant::now();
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
    refinement
        .timings
        .push(("total".to_string(), started.elapsed().as_secs_f64()));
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
            auto: false,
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
        assert_eq!(
            refusal(Params {
                normal_radius: f64::NAN,
                ..with()
            }),
            "normal_radius must be above 0, not NaN."
        );
        assert_eq!(
            refusal(Params {
                bootstrap_cells: 0,
                ..with()
            }),
            "bootstrap_cells must be 1 to 4294967295, not 0."
        );
        assert_eq!(
            refusal(Params {
                bootstrap_draws: 1,
                ..with()
            }),
            "bootstrap_draws must be 2 to 4294967295, not 1."
        );
    }

    #[test]
    fn refine_refuses_a_negative_start_scale() {
        let cloud = CloudPoints {
            local_to_world: Similarity::IDENTITY.matrix(),
            spacing: 0.1,
            levels_read: 1,
            points: Vec::new(),
        };
        let pair = Pair {
            moving: [0.0; 3],
            target: [0.0; 3],
            sigma_moving: 0.002,
            sigma_target: 0.002,
        };
        let setup = Setup {
            region: Region::default(),
            pairs: vec![pair],
            start: PairSolve {
                transform: Similarity {
                    scale: -0.9,
                    ..Similarity::IDENTITY
                },
                errors: vec![0.0],
                rmse: 0.0,
                flagged: vec![false],
                implied_tilt_deg: 0.0,
                implied_scale: 1.0,
            },
            params: Params::default(),
        };
        let stop = CancelToken::default();
        match refine_points(&cloud, &cloud, &setup, &stop, &|_| {}) {
            Err(Error::Invalid(msg)) => {
                assert_eq!(msg, "The pairs give a negative scale. Check the pairs.")
            }
            other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
        }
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
