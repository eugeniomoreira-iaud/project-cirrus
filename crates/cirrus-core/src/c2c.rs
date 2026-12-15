//! Cloud-to-cloud distance: nearest reference point, signed by its normal.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::convert::CancelToken;
use crate::edits::{region, tiles, Members, RegionPoint, Tile};
use crate::grid::{build_grid, key, Grid};
use crate::register::linalg::{invert_similarity, transform_point};
use crate::{Aabb, Error, NodeData, Octree, Result};
use rayon::prelude::*;

pub type Vec3 = [f64; 3];

type TileOut = (Vec<RegionPoint>, Vec<f32>, [Duration; 3]);

/// A cloud placed in the world.
pub struct C2cCloud<'a> {
    pub octree: &'a Octree,
    /// Column-major, local metres to world, as `ExportCloud::local_to_world`.
    pub local_to_world: [[f64; 4]; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct C2cStats {
    /// Points queried.
    pub compared: u64,
    pub with_value: u64,
    /// The reference has normals.
    pub signed: bool,
    pub tiles: usize,
    pub read: Duration,
    pub grid: Duration,
    pub query: Duration,
    /// M3C2 core points owned by the run's tiles; 0 for C2C.
    pub cores: u64,
}

/// World AABB of `b`'s 8 corners through `m`.
pub(crate) fn world_box(m: &[[f64; 4]; 4], b: &Aabb) -> Aabb {
    let mut out = Aabb::new([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for i in 0..8 {
        let c = std::array::from_fn(|k| if i >> k & 1 == 1 { b.max[k] } else { b.min[k] });
        let w = transform_point(m, c);
        for k in 0..3 {
            out.min[k] = out.min[k].min(w[k]);
            out.max[k] = out.max[k].max(w[k]);
        }
    }
    out
}

/// `b` (global, as node boxes) in the local frame, or back with `sign` +1.
pub(crate) fn shift(octree: &Octree, b: &Aabb, sign: f64) -> Aabb {
    let o = octree.metadata().offset;
    let f = |p: Vec3| std::array::from_fn(|k| p[k] + sign * o[k]);
    Aabb::new(f(b.min), f(b.max))
}

pub(crate) fn root_world(cloud: &C2cCloud) -> Aabb {
    let root = cloud.octree.node(cloud.octree.root()).bbox;
    world_box(&cloud.local_to_world, &shift(cloud.octree, &root, -1.0))
}

/// `w − centre`, rounded to `f32`.
pub(crate) fn rel(w: Vec3, centre: Vec3) -> Vec3 {
    std::array::from_fn(|k| (w[k] - centre[k]) as f32 as f64)
}

/// A local normal in the world: the linear part, normalised.
pub(crate) fn world_normal(m: &[[f64; 4]; 4], n: [f32; 3]) -> Vec3 {
    let v: Vec3 = std::array::from_fn(|r| (0..3).map(|c| m[c][r] * f64::from(n[c])).sum());
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 {
        v.map(|c| c / l)
    } else {
        v
    }
}

pub(crate) fn axis(reference: &C2cCloud) -> [f64; 2] {
    let c = root_world(reference).center();
    [c[0], c[1]]
}

/// Streams compared tiles of at most `tile_points`; for each, reads the
/// reference inside the tile's world box grown by `cutoff` (8 corners
/// through the reference's inverse transform, `region` margin 0), queries
/// with `distances` around the tile's world centre, and hands `write` runs
/// of consecutive indices per node. `keep` limits the queried points;
/// others are not written. `progress` gets points done so far. `threads`
/// tiles run at once (memory grows with it); stats times are summed over
/// tiles.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn c2c(
    compared: &C2cCloud,
    reference: &C2cCloud,
    cutoff: f64,
    tile_points: u64,
    threads: usize,
    keep: Option<&Members>,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64) + Sync),
    write: &mut dyn FnMut(&str, u32, &[f32]) -> Result<()>,
) -> Result<C2cStats> {
    let tiles = tiles(compared.octree, tile_points)?;
    let signed = reference.octree.layout().normal.is_some();
    let mut stats = C2cStats {
        signed,
        tiles: tiles.len(),
        ..Default::default()
    };
    let axis = axis(reference);
    let to_reference = invert_similarity(&reference.local_to_world);
    let kept = |name: &str, data: &NodeData| -> Vec<bool> {
        let n = data.positions.len();
        match keep.map(|m| m.get(name)) {
            None => vec![true; n],
            Some(None) => vec![false; n],
            Some(Some(m)) => (0..n as u32).map(|i| m.contains(i)).collect(),
        }
    };
    let done = AtomicU64::new(0);
    // One tile's points, values and (read, grid, query) times; None if empty.
    let run = |tile: &Tile| -> Result<Option<TileOut>> {
        let t = Instant::now();
        let points: Vec<RegionPoint> = region(compared.octree, tile, 0.0, &kept, cancel)?
            .into_iter()
            .filter(|p| p.owned)
            .collect();
        if points.is_empty() {
            return Ok(None);
        }
        let world = world_box(
            &compared.local_to_world,
            &shift(compared.octree, &tile.bbox, -1.0),
        );
        let centre = world.center();
        let node_normals = Mutex::new(HashMap::new());
        let all = |name: &str, data: &NodeData| {
            if let Some(n) = &data.normals {
                node_normals
                    .lock()
                    .unwrap()
                    .insert(name.to_string(), n.clone());
            }
            vec![true; data.positions.len()]
        };
        let found = read_around(reference, &to_reference, &world, cutoff, &all, cancel)?;
        let node_normals = node_normals.into_inner().unwrap();
        let m = &reference.local_to_world;
        let targets: Vec<Vec3> = found
            .iter()
            .map(|p| rel(transform_point(m, p.position), centre))
            .collect();
        let normals: Option<Vec<Vec3>> = signed.then(|| {
            found
                .iter()
                .map(|p| world_normal(m, node_normals[&*p.node][p.index as usize]))
                .collect()
        });
        let queries: Vec<Vec3> = points
            .iter()
            .map(|p| {
                rel(
                    transform_point(&compared.local_to_world, p.position),
                    centre,
                )
            })
            .collect();
        let read = t.elapsed();
        let t = Instant::now();
        let (grid, cell) = index(&targets, cutoff);
        let grid_time = t.elapsed();
        let t = Instant::now();
        let axis = [axis[0] - centre[0], axis[1] - centre[1]];
        let values = query(
            &grid,
            cell,
            &queries,
            &targets,
            normals.as_deref(),
            axis,
            cutoff,
            cancel,
        );
        let n = points.len() as u64;
        progress(done.fetch_add(n, Ordering::Relaxed) + n);
        Ok(Some((points, values, [read, grid_time, t.elapsed()])))
    };
    // `threads` tiles at a time; writes stay in tile order.
    for chunk in tiles.chunks(threads.max(1)) {
        let outs = chunk.par_iter().map(run).collect::<Result<Vec<_>>>()?;
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        for (points, values, [read, grid, query]) in outs.into_iter().flatten() {
            stats.read += read;
            stats.grid += grid;
            stats.query += query;
            write_runs(&points, &values, write)?;
            stats.compared += points.len() as u64;
            stats.with_value += values.iter().filter(|v| !v.is_nan()).count() as u64;
        }
    }
    Ok(stats)
}

/// `cloud`'s points kept by `keep` inside the world box `world` grown by
/// `grow`: its 8 corners through `to_cloud` (the cloud's inverse transform),
/// `region` margin 0.
pub(crate) fn read_around(
    cloud: &C2cCloud,
    to_cloud: &[[f64; 4]; 4],
    world: &Aabb,
    grow: f64,
    keep: &(dyn Fn(&str, &NodeData) -> Vec<bool> + Sync),
    cancel: &CancelToken,
) -> Result<Vec<RegionPoint>> {
    // ponytail: an AABB of a rotated box overreads at 45°; an oriented
    // box test in `region` if it shows in timings.
    let box_local = world_box(to_cloud, &world.expanded(grow));
    let tile = Tile {
        bbox: shift(cloud.octree, &box_local, 1.0),
    };
    region(cloud.octree, &tile, 0.0, keep, cancel)
}

/// Hands `write` runs of consecutive indices per node.
#[allow(clippy::type_complexity)]
pub(crate) fn write_runs(
    points: &[RegionPoint],
    values: &[f32],
    write: &mut dyn FnMut(&str, u32, &[f32]) -> Result<()>,
) -> Result<()> {
    let mut start = 0;
    for i in 1..=points.len() {
        let (a, b) = (&points[i - 1], points.get(i));
        if b.is_none_or(|b| b.node != a.node || b.index != a.index + 1) {
            let s = &points[start];
            write(&s.node, s.index, &values[start..i])?;
            start = i;
        }
    }
    Ok(())
}

/// `names`' nodes of `octree` with their data, in `names` order; names the
/// octree lacks are skipped. Walks from the root into prefixes of a name.
pub(crate) fn read_named(
    octree: &Octree,
    names: &[String],
    cancel: &CancelToken,
) -> Result<Vec<(String, NodeData)>> {
    let prefixes: HashSet<&str> = names
        .iter()
        .flat_map(|n| (1..=n.len()).map(move |k| &n[..k]))
        .collect();
    let mut ids = HashMap::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        let name = octree.node_name(id);
        if prefixes.contains(name.as_str()) {
            stack.extend(octree.try_children(id)?);
            ids.insert(name, id);
        }
    }
    let mut out = Vec::new();
    for name in names {
        if let Some(&id) = ids.get(name) {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            out.push((name.clone(), octree.read_node(id)?));
        }
    }
    Ok(out)
}

/// One query over the named nodes of each cloud (the viewer's loaded set),
/// centred on the compared root box's world centre. (node, values) in
/// compared-name order; names the octree lacks are skipped.
#[allow(clippy::type_complexity)]
pub fn c2c_loaded(
    compared: &C2cCloud,
    reference: &C2cCloud,
    cutoff: f64,
    compared_nodes: &[String],
    reference_nodes: &[String],
    cancel: &CancelToken,
) -> Result<(Vec<(String, Vec<f32>)>, C2cStats)> {
    let t = Instant::now();
    let signed = reference.octree.layout().normal.is_some();
    let centre = root_world(compared).center();
    let world = |m: &[[f64; 4]; 4], data: &NodeData| -> Vec<Vec3> {
        data.positions
            .iter()
            .map(|p| rel(transform_point(m, p.map(f64::from)), centre))
            .collect()
    };
    let (mut targets, mut normals) = (Vec::new(), Vec::new());
    for (_, data) in read_named(reference.octree, reference_nodes, cancel)? {
        targets.extend(world(&reference.local_to_world, &data));
        if let Some(n) = &data.normals {
            normals.extend(
                n.iter()
                    .map(|&n| world_normal(&reference.local_to_world, n)),
            );
        }
    }
    let nodes = read_named(compared.octree, compared_nodes, cancel)?;
    let mut queries = Vec::new();
    for (_, data) in &nodes {
        queries.extend(world(&compared.local_to_world, data));
    }
    let mut stats = C2cStats {
        compared: queries.len() as u64,
        signed,
        tiles: 1,
        read: t.elapsed(),
        ..Default::default()
    };
    let t = Instant::now();
    let (grid, cell) = index(&targets, cutoff);
    stats.grid = t.elapsed();
    let t = Instant::now();
    let a = axis(reference);
    let a = [a[0] - centre[0], a[1] - centre[1]];
    let normals = signed.then_some(normals.as_slice());
    let mut values = query(&grid, cell, &queries, &targets, normals, a, cutoff, cancel);
    stats.query = t.elapsed();
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    stats.with_value = values.iter().filter(|v| !v.is_nan()).count() as u64;
    let mut out = Vec::new();
    for (name, data) in nodes.into_iter().rev() {
        let rest = values.split_off(values.len() - data.positions.len());
        out.push((name, rest));
    }
    out.reverse();
    Ok((out, stats))
}

/// +Z when |n_z| >= 0.5, else horizontally away from `axis` (x, y)
/// through `q`; a zero horizontal dot keeps `n`.
pub fn orient(n: Vec3, q: Vec3, axis: [f64; 2]) -> Vec3 {
    let flip = if n[2].abs() >= 0.5 {
        n[2] < 0.0
    } else {
        n[0] * (q[0] - axis[0]) + n[1] * (q[1] - axis[1]) < 0.0
    };
    if flip {
        n.map(|v| -v)
    } else {
        n
    }
}

/// Per compared point: |p − q| to the nearest reference point within
/// `cutoff` (ties: lower index), negated when n_q · (p − q) < 0 with
/// n_q = orient(normals[q], q, axis); NaN with none. One frame throughout;
/// rayon over `compared`.
pub fn distances(
    compared: &[Vec3],
    reference: &[Vec3],
    normals: Option<&[Vec3]>,
    axis: [f64; 2],
    cutoff: f64,
) -> Vec<f32> {
    let (grid, cell) = index(reference, cutoff);
    query(
        &grid,
        cell,
        compared,
        reference,
        normals,
        axis,
        cutoff,
        &AtomicBool::new(false),
    )
}

/// A grid of `reference` with cells three point spacings wide (spacing from
/// the two largest extents of its box over the point count), within
/// `[cutoff / 16, cutoff]`; one spacing measured slower (more cell lookups).
// ponytail: spacing from the box assumes one surface per tile; a sampled
// nearest-neighbour spacing if cluttered tiles query slowly.
fn index(reference: &[Vec3], cutoff: f64) -> (Grid, f64) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in reference {
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    let mut e = [0, 1, 2].map(|a| (hi[a] - lo[a]).max(0.0));
    e.sort_by(f64::total_cmp);
    let spacing = (e[1] * e[2] / reference.len().max(1) as f64).sqrt();
    let cell = (3.0 * spacing).clamp(cutoff / 16.0, cutoff);
    (build_grid(reference, cell), cell)
}

/// The point of `points` (on `grid` of `cell`) nearest to `p` within
/// `within`, ties to the lower index; searches rings of cells outward and
/// stops at the first ring whose cells all lie beyond the best found.
fn nearest(grid: &Grid, cell: f64, points: &[Vec3], p: Vec3, within: f64) -> Option<usize> {
    let c = key(p, cell);
    // Squared distance from `p` to the box of cell `c + o`, shrunk by a
    // hair so points that `key` rounds into a cell are never pruned.
    let gap2 = |o: [i64; 3]| -> f64 {
        (0..3)
            .map(|a| {
                let lo = (c[a] + o[a]) as f64 * cell;
                let g = (lo - p[a]).max(p[a] - lo - cell).max(0.0);
                let g = (g - cell * 1e-6).max(0.0);
                g * g
            })
            .sum()
    };
    let mut best: Option<(f64, usize)> = None;
    for r in 0i64.. {
        let limit = best.map_or(within * within, |b| b.0);
        let mut open = false;
        for dx in -r..=r {
            for dy in -r..=r {
                let edge = dx.abs() == r || dy.abs() == r;
                let step = if edge { 1 } else { 2 * r };
                for dz in (-r..=r).step_by(step as usize) {
                    if gap2([dx, dy, dz]) > limit {
                        continue;
                    }
                    open = true;
                    let Some(cell) = grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) else {
                        continue;
                    };
                    for &j in cell {
                        let j = j as usize;
                        let q = points[j];
                        let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
                        let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                        if d2 <= within * within
                            && best.is_none_or(|(b, bj)| d2 < b || (d2 == b && j < bj))
                        {
                            best = Some((d2, j));
                        }
                    }
                }
            }
        }
        if !open {
            break;
        }
    }
    best.map(|b| b.1)
}

/// `distances` over a prebuilt `grid` of `reference` (cell `cell`).
#[allow(clippy::too_many_arguments)]
fn query(
    grid: &Grid,
    cell: f64,
    compared: &[Vec3],
    reference: &[Vec3],
    normals: Option<&[Vec3]>,
    axis: [f64; 2],
    cutoff: f64,
    cancel: &AtomicBool,
) -> Vec<f32> {
    compared
        .par_iter()
        .map(|&p| {
            // Callers check `cancel` after the query and drop the values.
            if cancel.load(Ordering::Relaxed) {
                return f32::NAN;
            }
            let Some(j) = nearest(grid, cell, reference, p, cutoff) else {
                return f32::NAN;
            };
            let q = reference[j];
            let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let negative = normals.is_some_and(|n| {
                let n = orient(n[j], q, axis);
                n[0] * d[0] + n[1] * d[1] + n[2] * d[2] < 0.0
            });
            (if negative { -len } else { len }) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orient_follows_the_m3c2_rule() {
        let q = [0.0; 3];
        let a = [0.0; 2];
        assert_eq!(orient([0.0, 0.0, -1.0], q, a), [0.0, 0.0, 1.0]);
        assert_eq!(orient([0.6, 0.0, 0.8], q, a), [0.6, 0.0, 0.8]);
        assert_eq!(orient([0.866, 0.0, -0.5], q, a), [-0.866, 0.0, 0.5]);
        assert_eq!(orient([1.0, 0.0, 0.0], q, [5.0, 0.0]), [-1.0, 0.0, 0.0]);
        assert_eq!(
            orient([-1.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 0.0]),
            [1.0, 0.0, 0.0]
        );
        assert_eq!(
            orient([1.0, 0.0, 0.0], [5.0, 0.0, 0.0], [5.0, 0.0]),
            [1.0, 0.0, 0.0]
        );
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn unit(&mut self) -> f64 {
            ((self.next() >> 11) % 1025) as f64 / 1024.0
        }
        fn point(&mut self) -> Vec3 {
            [self.unit(), self.unit(), self.unit()]
        }
        fn normal(&mut self) -> Vec3 {
            loop {
                let v = [
                    self.unit() * 2.0 - 1.0,
                    self.unit() * 2.0 - 1.0,
                    self.unit() * 2.0 - 1.0,
                ];
                let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                if l > 0.1 && l <= 1.0 {
                    return v.map(|c| c / l);
                }
            }
        }
    }

    #[test]
    fn distances_match_brute_force_with_ties() {
        let mut r = Rng(0x9e37_79b9_7f4a_7c15);
        let mut reference: Vec<Vec3> = (0..3000).map(|_| r.point()).collect();
        for _ in 0..300 {
            let i = (r.next() % 3000) as usize;
            reference.push(reference[i]);
        }
        let normals: Vec<Vec3> = reference.iter().map(|_| r.normal()).collect();
        let compared: Vec<Vec3> = (0..3000).map(|_| r.point()).collect();
        let (axis, cutoff) = ([0.5, 0.5], 0.05);
        let brute = |signed: bool| -> Vec<f32> {
            compared
                .iter()
                .map(|&p| {
                    let mut best: Option<(f64, usize)> = None;
                    for (j, q) in reference.iter().enumerate() {
                        let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
                        let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                        if d2 <= cutoff * cutoff && best.is_none_or(|(b, _)| d2 < b) {
                            best = Some((d2, j));
                        }
                    }
                    let Some((d2, j)) = best else { return f32::NAN };
                    let q = reference[j];
                    let n = orient(normals[j], q, axis);
                    let dot = n[0] * (p[0] - q[0]) + n[1] * (p[1] - q[1]) + n[2] * (p[2] - q[2]);
                    (if signed && dot < 0.0 {
                        -d2.sqrt()
                    } else {
                        d2.sqrt()
                    }) as f32
                })
                .collect()
        };
        let got = distances(&compared, &reference, Some(&normals), axis, cutoff);
        let want = brute(true);
        assert!(want.iter().any(|v| v.is_nan()) && want.iter().any(|v| *v < 0.0));
        for (g, w) in got.iter().zip(&want) {
            assert_eq!(g.to_bits(), w.to_bits());
        }
        let got = distances(&compared, &reference, None, axis, cutoff);
        let want = brute(false);
        for (g, w) in got.iter().zip(&want) {
            assert!(g.is_nan() || *g >= 0.0);
            assert_eq!(g.to_bits(), w.to_bits());
        }
    }

    #[test]
    fn small_cells_match_brute_force_on_a_surface() {
        let mut r = Rng(0x2545_f491_4f6c_dd1d);
        let wave = |x: f64, y: f64| 0.05 * (x * 9.0).sin() * (y * 7.0).cos();
        let mut reference: Vec<Vec3> = (0..10_000)
            .map(|_| {
                let (x, y) = (r.unit(), r.unit());
                [x, y, wave(x, y)]
            })
            .collect();
        for _ in 0..500 {
            let i = (r.next() % 10_000) as usize;
            reference.push(reference[i]);
        }
        let compared: Vec<Vec3> = (0..2000)
            .map(|_| {
                let (x, y) = (r.unit() * 1.2 - 0.1, r.unit() * 1.2 - 0.1);
                [x, y, wave(x, y) + r.unit() * 0.2 - 0.1]
            })
            .collect();
        let cutoff = 0.1;
        let got = distances(&compared, &reference, None, [0.0; 2], cutoff);
        assert!(got.iter().any(|v| v.is_nan()));
        for (p, g) in compared.iter().zip(&got) {
            let best = reference
                .iter()
                .map(|q| (0..3).map(|a| (p[a] - q[a]) * (p[a] - q[a])).sum::<f64>())
                .filter(|&d2| d2 <= cutoff * cutoff)
                .min_by(f64::total_cmp);
            let want = best.map_or(f32::NAN, |d2| d2.sqrt() as f32);
            assert_eq!(g.to_bits(), want.to_bits());
        }
    }

    #[test]
    fn beyond_the_cutoff_is_nan() {
        let reference = [[0.0; 3]];
        let d = |x: f64| distances(&[[x, 0.0, 0.0]], &reference, None, [0.0; 2], 0.1)[0];
        assert!(d(0.11).is_nan());
        assert_eq!(d(0.1), 0.1);
    }
}
