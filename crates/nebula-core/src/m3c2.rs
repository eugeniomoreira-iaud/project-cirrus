//! M3C2 (Lague et al. 2013): signed distance along a local normal between
//! the means of two clouds inside a cylinder, with a 95 % level of detection.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::c2c::{
    axis, orient, read_named, rel, root_world, shift, world_box, write_runs, C2cCloud, C2cStats,
    Vec3,
};
use crate::convert::CancelToken;
use crate::edits::{region, tiles, Members, RegionPoint, Tile};
use crate::grid::{around, build_grid, nearest, Grid};
use crate::register::linalg::{invert_similarity, sym_eigen, transform_point};
use crate::{Error, NodeData, Octree, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct M3c2Params {
    /// Normal scale `D`, metres.
    pub normal_scale: f64,
    /// Cylinder diameter `d`, metres.
    pub diameter: f64,
    /// Core spacing, metres.
    pub core_spacing: f64,
    /// Cylinder half-length either side of the core, metres.
    pub max_depth: f64,
    /// Registration error added to the level of detection, metres.
    pub registration_error: f64,
}

impl Default for M3c2Params {
    fn default() -> Self {
        Self {
            normal_scale: 0.20,
            diameter: 0.10,
            core_spacing: 0.05,
            max_depth: 0.10,
            registration_error: 0.0,
        }
    }
}

impl M3c2Params {
    /// Tile margin `max(D, d)/2 + max_depth + 2·core_spacing`.
    pub fn margin(&self) -> f64 {
        self.normal_scale.max(self.diameter) / 2.0 + self.max_depth + 2.0 * self.core_spacing
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Core {
    /// Same frame as the inputs.
    pub position: Vec3,
    /// Oriented; NaN when fewer than 3 normal points.
    pub normal: Vec3,
    /// NaN when no value.
    pub d: f32,
    /// NaN when no value.
    pub lod: f32,
    /// Reference cylinder count.
    pub n1: u32,
    /// Compared cylinder count.
    pub n2: u32,
}

impl Core {
    /// `|d| > lod`; false when either is NaN.
    pub fn significant(&self) -> bool {
        self.d.abs() > self.lod
    }
}

/// M3C2 per core. One frame throughout; rayon over `cores`; one grid per
/// cloud with cell `max(D/2, sqrt((d/2)² + max_depth²))`, 27-cell scan, then
/// exact tests.
pub fn m3c2_cores(
    cores: &[Vec3],
    compared: &[Vec3],
    reference: &[Vec3],
    axis: [f64; 2],
    p: &M3c2Params,
) -> Vec<Core> {
    cores_or_cancel(cores, compared, reference, axis, p, &AtomicBool::new(false))
}

/// `m3c2_cores` that gives NaN cores once `cancel` is set; callers check
/// `cancel` afterwards and drop the values.
fn cores_or_cancel(
    cores: &[Vec3],
    compared: &[Vec3],
    reference: &[Vec3],
    axis: [f64; 2],
    p: &M3c2Params,
    cancel: &AtomicBool,
) -> Vec<Core> {
    let cell = (p.normal_scale / 2.0).max((p.diameter.powi(2) / 4.0 + p.max_depth.powi(2)).sqrt());
    let g1 = build_grid(reference, cell);
    let g2 = build_grid(compared, cell);
    cores
        .par_iter()
        .map(|&c| {
            if cancel.load(Ordering::Relaxed) {
                let nan = f64::NAN;
                return Core {
                    position: c,
                    normal: [nan; 3],
                    d: f32::NAN,
                    lod: f32::NAN,
                    n1: 0,
                    n2: 0,
                };
            }
            core(c, (reference, &g1), (compared, &g2), cell, axis, p)
        })
        .collect()
}

/// Smallest level whose spacing <= core_spacing, capped at the deepest
/// node depth of `octree`.
pub fn core_level(octree: &Octree, core_spacing: f64) -> Result<u32> {
    let mut deepest = 0;
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        deepest = deepest.max(octree.node_name(id).len() as u32 - 1);
        stack.extend(octree.try_children(id)?);
    }
    let m = octree.metadata();
    Ok((0..deepest)
        .find(|&l| m.level_spacing(l) <= core_spacing)
        .unwrap_or(deepest))
}

/// M3C2 at `cores` (indices into `compared`); then each of `targets`
/// (indices into `compared`) takes its own value when it is a core, else
/// its nearest core's within `2·core_spacing` (ties to the lower core
/// index), else NaN. Values in `targets` order.
fn solve(
    compared: &[Vec3],
    cores: &[usize],
    targets: &[usize],
    reference: &[Vec3],
    axis: [f64; 2],
    p: &M3c2Params,
    cancel: &AtomicBool,
) -> (Vec<Core>, Vec<f32>) {
    let positions: Vec<Vec3> = cores.iter().map(|&i| compared[i]).collect();
    let out = cores_or_cancel(&positions, compared, reference, axis, p, cancel);
    let mut slot = vec![None; compared.len()];
    for (k, &i) in cores.iter().enumerate() {
        slot[i] = Some(k);
    }
    let cell = 2.0 * p.core_spacing;
    let grid = build_grid(&positions, cell);
    let values = targets
        .par_iter()
        .map(|&i| {
            slot[i]
                .or_else(|| nearest(&grid, cell, &positions, compared[i], cell))
                .map_or(f32::NAN, |k| out[k].d)
        })
        .collect();
    (out, values)
}

type TileOut = (Vec<RegionPoint>, Vec<f32>, Vec<Core>, [Duration; 2]);

/// As `c2c::c2c`: compared tiles of at most `tile_points`, read with
/// margin `p.margin()` (all points; cores = depth <= core_level within the
/// tile grown by 2·core_spacing), the reference in the tile's world box
/// grown by `p.margin()`; `m3c2_cores`, then the fill for the tile's owned
/// points. `write` gets runs per node of owned points (and kept ones when
/// `keep`); `cores` gets the owned cores' results (world positions) per
/// tile, in tile order. A tile with no owned kept point is skipped after
/// its read. `stats.cores` counts owned cores; `read` and `query` as C2C
/// (normals, cylinders and the fill count as query; `grid` stays zero).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn m3c2(
    compared: &C2cCloud,
    reference: &C2cCloud,
    p: &M3c2Params,
    tile_points: u64,
    threads: usize,
    keep: Option<&Members>,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64) + Sync),
    write: &mut dyn FnMut(&str, u32, &[f32]) -> Result<()>,
    cores: &mut dyn FnMut(&[Core]) -> Result<()>,
) -> Result<C2cStats> {
    let tiles = tiles(compared.octree, tile_points)?;
    let level = core_level(compared.octree, p.core_spacing)?;
    let margin = p.margin();
    let mut stats = C2cStats {
        signed: true,
        tiles: tiles.len(),
        ..Default::default()
    };
    let axis = axis(reference);
    let to_reference = invert_similarity(&reference.local_to_world);
    let all = |_: &str, data: &NodeData| vec![true; data.positions.len()];
    let done = AtomicU64::new(0);
    let run = |tile: &Tile| -> Result<Option<TileOut>> {
        let t = Instant::now();
        let points = region(compared.octree, tile, margin, &all, cancel)?;
        let kept = |q: &RegionPoint| {
            keep.is_none_or(|m| m.get(&q.node).is_some_and(|s| s.contains(q.index)))
        };
        let targets: Vec<usize> = (0..points.len())
            .filter(|&i| points[i].owned && kept(&points[i]))
            .collect();
        if targets.is_empty() {
            return Ok(None);
        }
        // ponytail: cores within 2·core_spacing of the tile are computed by
        // both neighbouring tiles; share them if it shows in timings.
        let core_box = shift(compared.octree, &tile.bbox, -1.0).expanded(2.0 * p.core_spacing);
        let core_idx: Vec<usize> = (0..points.len())
            .filter(|&i| {
                points[i].node.len() as u32 - 1 <= level && core_box.contains(points[i].position)
            })
            .collect();
        let world = world_box(
            &compared.local_to_world,
            &shift(compared.octree, &tile.bbox, -1.0),
        );
        let centre = world.center();
        let box_local = world_box(&to_reference, &world.expanded(margin));
        let reference_tile = Tile {
            bbox: shift(reference.octree, &box_local, 1.0),
        };
        let m = &reference.local_to_world;
        let found: Vec<Vec3> = region(reference.octree, &reference_tile, 0.0, &all, cancel)?
            .iter()
            .map(|q| rel(transform_point(m, q.position), centre))
            .collect();
        let queries: Vec<Vec3> = points
            .iter()
            .map(|q| {
                rel(
                    transform_point(&compared.local_to_world, q.position),
                    centre,
                )
            })
            .collect();
        let read = t.elapsed();
        let t = Instant::now();
        let axis = [axis[0] - centre[0], axis[1] - centre[1]];
        let (out, values) = solve(&queries, &core_idx, &targets, &found, axis, p, cancel);
        let owned: Vec<Core> = out
            .into_iter()
            .zip(&core_idx)
            .filter(|(_, &i)| points[i].owned)
            .map(|(c, _)| world_core(c, centre))
            .collect();
        let n = targets.len() as u64;
        progress(done.fetch_add(n, Ordering::Relaxed) + n);
        let written = targets.iter().map(|&i| points[i].clone()).collect();
        Ok(Some((written, values, owned, [read, t.elapsed()])))
    };
    // `threads` tiles at a time; writes stay in tile order.
    for chunk in tiles.chunks(threads.max(1)) {
        let outs = chunk.par_iter().map(run).collect::<Result<Vec<_>>>()?;
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        for (points, values, owned, [read, query]) in outs.into_iter().flatten() {
            stats.read += read;
            stats.query += query;
            write_runs(&points, &values, write)?;
            cores(&owned)?;
            stats.compared += points.len() as u64;
            stats.with_value += values.iter().filter(|v| !v.is_nan()).count() as u64;
            stats.cores += owned.len() as u64;
        }
    }
    Ok(stats)
}

/// `c` with its position moved from `centre`-relative to world.
fn world_core(mut c: Core, centre: Vec3) -> Core {
    c.position = std::array::from_fn(|k| c.position[k] + centre[k]);
    c
}

/// One pass over the named nodes of each cloud, as `c2c_loaded`; cores
/// are the loaded compared points at depth <= core_level.
#[allow(clippy::type_complexity)]
pub fn m3c2_loaded(
    compared: &C2cCloud,
    reference: &C2cCloud,
    p: &M3c2Params,
    compared_nodes: &[String],
    reference_nodes: &[String],
    cancel: &CancelToken,
) -> Result<(Vec<(String, Vec<f32>)>, Vec<Core>, C2cStats)> {
    let t = Instant::now();
    let level = core_level(compared.octree, p.core_spacing)?;
    let centre = root_world(compared).center();
    let world = |m: &[[f64; 4]; 4], data: &NodeData| -> Vec<Vec3> {
        data.positions
            .iter()
            .map(|q| rel(transform_point(m, q.map(f64::from)), centre))
            .collect()
    };
    let mut targets = Vec::new();
    for (_, data) in read_named(reference.octree, reference_nodes, cancel)? {
        targets.extend(world(&reference.local_to_world, &data));
    }
    let nodes = read_named(compared.octree, compared_nodes, cancel)?;
    let (mut queries, mut core_idx) = (Vec::new(), Vec::new());
    for (name, data) in &nodes {
        if name.len() as u32 - 1 <= level {
            core_idx.extend(queries.len()..queries.len() + data.positions.len());
        }
        queries.extend(world(&compared.local_to_world, data));
    }
    let mut stats = C2cStats {
        compared: queries.len() as u64,
        signed: true,
        tiles: 1,
        read: t.elapsed(),
        cores: core_idx.len() as u64,
        ..Default::default()
    };
    let t = Instant::now();
    let a = axis(reference);
    let a = [a[0] - centre[0], a[1] - centre[1]];
    let all: Vec<usize> = (0..queries.len()).collect();
    let (out, mut values) = solve(&queries, &core_idx, &all, &targets, a, p, cancel);
    stats.query = t.elapsed();
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    stats.with_value = values.iter().filter(|v| !v.is_nan()).count() as u64;
    let cores = out.into_iter().map(|c| world_core(c, centre)).collect();
    let mut per_node = Vec::new();
    for (name, data) in nodes.into_iter().rev() {
        let rest = values.split_off(values.len() - data.positions.len());
        per_node.push((name, rest));
    }
    per_node.reverse();
    Ok((per_node, cores, stats))
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|k| a[k] - b[k])
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn core(
    c: Vec3,
    (reference, g1): (&[Vec3], &Grid),
    (compared, g2): (&[Vec3], &Grid),
    cell: f64,
    axis: [f64; 2],
    p: &M3c2Params,
) -> Core {
    let mut out = Core {
        position: c,
        normal: [f64::NAN; 3],
        d: f32::NAN,
        lod: f32::NAN,
        n1: 0,
        n2: 0,
    };
    let r2 = (p.normal_scale / 2.0).powi(2);
    let near: Vec<Vec3> = around(g1, cell, c)
        .map(|j| reference[j])
        .filter(|&q| dot(sub(q, c), sub(q, c)) <= r2)
        .collect();
    if near.len() < 3 {
        return out;
    }
    let k = near.len() as f64;
    let m: Vec3 = std::array::from_fn(|i| near.iter().map(|q| q[i]).sum::<f64>() / k);
    let mut cov = [0.0; 9];
    for q in &near {
        let e = sub(*q, m);
        for i in 0..3 {
            for j in 0..3 {
                cov[i * 3 + j] += e[i] * e[j];
            }
        }
    }
    let (_, v) = sym_eigen(&cov, 3);
    let n = orient([v[0], v[1], v[2]], c, axis);
    out.normal = n;

    // Count, sum and sum of squares of `t` for the points in the cylinder.
    let rr = (p.diameter / 2.0).powi(2);
    let cylinder = |pts: &[Vec3], g: &Grid| {
        let (mut cnt, mut s, mut s2) = (0u32, 0.0, 0.0);
        for j in around(g, cell, c) {
            let e = sub(pts[j], c);
            let t = dot(e, n);
            let r = sub(e, n.map(|v| v * t));
            if t.abs() <= p.max_depth && dot(r, r) <= rr {
                cnt += 1;
                s += t;
                s2 += t * t;
            }
        }
        (cnt, s, s2)
    };
    let (n1, s1, q1) = cylinder(reference, g1);
    let (n2, s2, q2) = cylinder(compared, g2);
    out.n1 = n1;
    out.n2 = n2;
    if n1 < 3 || n2 < 3 {
        return out;
    }
    let (f1, f2) = (n1 as f64, n2 as f64);
    let var = |n: f64, s: f64, q: f64| ((q - s * s / n) / (n - 1.0)).max(0.0);
    let d = s2 / f2 - s1 / f1;
    let lod = 1.96 * (var(f1, s1, q1) / f1 + var(f2, s2, q2) / f2).sqrt() + p.registration_error;
    out.d = d as f32;
    out.lod = lod as f32;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        /// Uniform in (0, 1).
        fn unit(&mut self) -> f64 {
            ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        }
        /// Normal with standard deviation `s` (Box–Muller).
        fn gauss(&mut self, s: f64) -> f64 {
            let (u, v) = (self.unit(), self.unit());
            s * (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
        }
    }

    fn median(mut v: Vec<f32>) -> f32 {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    }

    #[test]
    fn hand_checked_cylinder() {
        let p = M3c2Params {
            registration_error: 0.001,
            ..M3c2Params::default()
        };
        let reference = [
            [0.08, 0.0, 0.0],
            [-0.08, 0.0, 0.0],
            [0.0, 0.08, 0.0],
            [0.0, -0.08, 0.0],
            [0.0, 0.0, -0.001],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.001],
        ];
        let mut compared = vec![
            [0.0, 0.0, 0.010],
            [0.0, 0.0, 0.012],
            [0.01, 0.0, 0.014],
            [0.06, 0.0, 0.012],
            [0.0, 0.0, 0.2],
        ];
        let c = m3c2_cores(&[[0.0; 3]], &compared, &reference, [0.0, 0.0], &p)[0];
        for (a, b) in c.normal.iter().zip([0.0, 0.0, 1.0]) {
            assert!((a - b).abs() < 1e-12, "{:?}", c.normal);
        }
        assert_eq!((c.n1, c.n2), (3, 3));
        assert!((c.d as f64 - 0.012).abs() < 1e-6, "{}", c.d);
        let lod = 1.96 * (1e-6 / 3.0 + 4e-6 / 3.0_f64).sqrt() + 0.001;
        assert!((c.lod as f64 - lod).abs() < 1e-6, "{} vs {lod}", c.lod);
        assert!(c.significant());

        compared.remove(2);
        let c = m3c2_cores(&[[0.0; 3]], &compared, &reference, [0.0, 0.0], &p)[0];
        assert_eq!(c.n2, 2);
        assert!(c.d.is_nan() && c.lod.is_nan());
        assert!(!c.significant());
    }

    #[test]
    fn parallel_noisy_planes() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut plane = |z: f64| {
            let mut pts = Vec::new();
            for i in 0..200 {
                for j in 0..200 {
                    pts.push([
                        (i as f64 + rng.unit()) * 0.01,
                        (j as f64 + rng.unit()) * 0.01,
                        z + rng.gauss(0.002),
                    ]);
                }
            }
            pts
        };
        let reference = plane(0.0);
        let compared = plane(0.030);
        let cores: Vec<Vec3> = (0..=32)
            .flat_map(|i| {
                (0..=32).map(move |j| [0.2 + i as f64 * 0.05, 0.2 + j as f64 * 0.05, 0.0])
            })
            .collect();
        let p = M3c2Params::default();
        let out = m3c2_cores(&cores, &compared, &reference, [1.0, 1.0], &p);
        assert!((median(out.iter().map(|c| c.d).collect()) - 0.030).abs() < 0.0003);
        assert!(out.iter().all(|c| c.normal[2] > 0.99));
        let lod = median(out.iter().map(|c| c.lod).collect());
        assert!((0.0004..=0.0009).contains(&lod), "{lod}");
        assert!(out.iter().all(Core::significant));

        let p5 = M3c2Params {
            registration_error: 0.005,
            ..p
        };
        let out5 = m3c2_cores(&cores, &compared, &reference, [1.0, 1.0], &p5);
        for (a, b) in out.iter().zip(&out5) {
            let delta = b.lod as f64 - a.lod as f64;
            assert!((delta - 0.005).abs() < 1e-9, "{delta}");
        }
    }

    #[test]
    fn walls_read_outward_positive() {
        let mut rng = Rng(0x2545_F491_4F6C_DD1D);
        let mut walls = |x0: f64, x1: f64| {
            let mut pts = Vec::new();
            for x in [x0, x1] {
                for i in 0..=300 {
                    for j in 0..=200 {
                        pts.push([x + rng.gauss(0.001), i as f64 * 0.01, j as f64 * 0.01]);
                    }
                }
            }
            pts
        };
        let reference = walls(0.0, 4.0);
        let compared = walls(-0.03, 4.03);
        let cores: Vec<Vec3> = [0.0, 4.0]
            .into_iter()
            .flat_map(|x| {
                (0..9).flat_map(move |i| {
                    (0..5).map(move |j| [x, 0.5 + i as f64 * 0.25, 0.5 + j as f64 * 0.25])
                })
            })
            .collect();
        let out = m3c2_cores(
            &cores,
            &compared,
            &reference,
            [2.0, 1.5],
            &M3c2Params::default(),
        );
        let finite: Vec<_> = out.iter().filter(|c| c.d.is_finite()).collect();
        assert_eq!(finite.len(), cores.len());
        for c in finite {
            assert!((c.d - 0.03).abs() < 0.001, "{:?}", c);
        }
        for c in out.iter().filter(|c| c.position[0] == 0.0) {
            assert!(c.normal[0] < -0.99, "{:?}", c.normal);
        }
    }
}
