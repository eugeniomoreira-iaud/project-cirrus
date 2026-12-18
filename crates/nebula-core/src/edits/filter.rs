//! Noise filters as a selection shape: the parameters a layer stores, and the
//! full-resolution job that finds their hits.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::members::Members;
use super::tiles::{region, tiles, RegionPoint, Tile};
use crate::convert::CancelToken;
use crate::grid::{key, Grid};
use crate::ground::{ground_members, hag_members, simulate, terrain};
use crate::vegetation::vegetation;
use crate::{Error, NodeData, Octree, Result};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FilterSpec {
    StatisticalOutlier {
        k: u32,
        n: f64,
    },
    RadiusOutlier {
        radius: f64,
        min_neighbours: u32,
    },
    SmallCluster {
        voxel: f64,
        min_points: u32,
    },
    /// Thin overlaps' selection: hits come from the thinning run `run`
    /// (an analysis run id), never from `run_filter`.
    Overlap {
        voxel: f64,
        run: u64,
    },
    Ground {
        rigidness: u32,
        cell: f64,
        max_distance: f64,
    },
    /// Points `low` to `high` m above the terrain of ground model `model`
    /// (see `ground::set_terrain`); `to_ground` maps the cloud's local
    /// points into the ground file frame, `None` for the ground cloud itself.
    HeightAboveGround {
        model: i64,
        low: f64,
        high: f64,
        to_ground: Option<[[f64; 4]; 4]>,
    },
    /// Points `low` to `high` m above the terrain of ground model `model`
    /// whose 16-point neighbourhood has scatter over `scatter_over` and
    /// planarity under `planarity_under` (see `vegetation::vegetation`).
    Vegetation {
        model: i64,
        low: f64,
        high: f64,
        scatter_over: f64,
        planarity_under: f64,
        to_ground: Option<[[f64; 4]; 4]>,
    },
}

/// Parameter limits, shared with the filter dialog.
pub const K_RANGE: std::ops::RangeInclusive<u32> = 1..=100;
pub const N_RANGE: std::ops::RangeInclusive<f64> = 0.1..=10.0;
pub const MIN_NEIGHBOURS_RANGE: std::ops::RangeInclusive<u32> = 1..=1000;
pub const MIN_POINTS_RANGE: std::ops::RangeInclusive<u32> = 2..=1_000_000;
pub const RIGIDNESS_RANGE: std::ops::RangeInclusive<u32> = 1..=3;
pub const CELL_RANGE: std::ops::RangeInclusive<f64> = 0.05..=5.0;
pub const MAX_DISTANCE_RANGE: std::ops::RangeInclusive<f64> = 0.01..=2.0;
pub const HAG_RANGE: std::ops::RangeInclusive<f64> = -100.0..=1000.0;

impl FilterSpec {
    /// Whether the parameters are within the limits, for a cloud of cube
    /// edge `edge`.
    pub fn is_valid(&self, edge: f64) -> bool {
        let length = |v: f64| v.is_finite() && v > 0.0 && v <= edge;
        match *self {
            FilterSpec::StatisticalOutlier { k, n } => K_RANGE.contains(&k) && N_RANGE.contains(&n),
            FilterSpec::RadiusOutlier {
                radius,
                min_neighbours,
            } => length(radius) && MIN_NEIGHBOURS_RANGE.contains(&min_neighbours),
            FilterSpec::SmallCluster { voxel, min_points } => {
                length(voxel) && MIN_POINTS_RANGE.contains(&min_points)
            }
            FilterSpec::Overlap { voxel, .. } => voxel.is_finite() && voxel > 0.0,
            FilterSpec::Ground {
                rigidness,
                cell,
                max_distance,
            } => {
                RIGIDNESS_RANGE.contains(&rigidness)
                    && CELL_RANGE.contains(&cell)
                    && MAX_DISTANCE_RANGE.contains(&max_distance)
            }
            FilterSpec::HeightAboveGround { low, high, .. } => {
                HAG_RANGE.contains(&low) && HAG_RANGE.contains(&high) && low <= high
            }
            FilterSpec::Vegetation {
                low,
                high,
                scatter_over,
                planarity_under,
                ..
            } => {
                HAG_RANGE.contains(&low)
                    && HAG_RANGE.contains(&high)
                    && low <= high
                    && (0.0..=1.0).contains(&scatter_over)
                    && (0.0..=1.0).contains(&planarity_under)
            }
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            FilterSpec::StatisticalOutlier { .. } => "Statistical outlier",
            FilterSpec::RadiusOutlier { .. } => "Radius outlier",
            FilterSpec::SmallCluster { .. } => "Small cluster",
            FilterSpec::Overlap { .. } => "Overlap thinning",
            FilterSpec::Ground { .. } => "Ground",
            FilterSpec::HeightAboveGround { .. } => "Height above ground",
            FilterSpec::Vegetation { .. } => "Vegetation",
        }
    }
}

/// Precomputed hits of each filter a layer uses, matched by equal spec.
pub type FilterHits = [(FilterSpec, Arc<Members>)];

pub(crate) type Eligible<'a> = &'a (dyn Fn(&str, &NodeData) -> Vec<bool> + Sync);
/// A tile's hits, grouped by node in region order.
type Hits = Vec<(Arc<str>, Vec<u32>)>;
/// A point's SOR mean, `None` with no neighbour.
type Mean = (Arc<str>, u32, Option<f64>);

/// Tiles filtered at once. Each holds up to `TILE_POINTS` owned points plus
/// its margin (roughly 300 MB), so the peak stays near 1.2 GB whatever the
/// core count.
// ponytail: fixed cap; size it from the memory probe's CPU budget if 4 is
// too slow on big machines or too much on small ones.
pub(crate) const FILTER_THREADS: usize = 4;

/// Finds the hits of `filter` over the full-resolution cloud, tile by tile on
/// a pool of at most `FILTER_THREADS` threads. Only points `eligible` keeps take part, as hits and as
/// neighbours. `progress` counts owned points processed; SOR's two passes
/// each count once.
pub fn run_filter(
    octree: &Octree,
    filter: &FilterSpec,
    eligible: Eligible,
    tile_points: u64,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<Members> {
    if let FilterSpec::Overlap { .. } = filter {
        return Err(Error::Invalid("Run Thin overlaps again".into()));
    }
    let valid = filter.is_valid(octree.metadata().cube_edge());
    if !valid {
        return Err(Error::Invalid(format!(
            "filter parameters out of range: {filter:?}"
        )));
    }
    if let FilterSpec::Ground {
        rigidness,
        cell,
        max_distance,
    } = *filter
    {
        let all = octree.metadata().points;
        let cloth_total = AtomicU64::new(0);
        let (terrain, _) = simulate(
            octree,
            (rigidness, cell, max_distance),
            false,
            eligible,
            cancel,
            &|done, total| {
                cloth_total.store(total, Ordering::Relaxed);
                progress(done, total + all)
            },
        )?;
        let before = cloth_total.load(Ordering::Relaxed);
        return ground_members(
            octree,
            &terrain,
            max_distance,
            eligible,
            cancel,
            &|done, total| progress(before + done, before + total),
        );
    }
    if let FilterSpec::HeightAboveGround {
        model,
        low,
        high,
        to_ground,
    } = *filter
    {
        let terrain = terrain(model).ok_or_else(|| Error::Invalid("Run Ground first".into()))?;
        return hag_members(
            octree,
            &terrain,
            to_ground,
            [low, high],
            eligible,
            cancel,
            progress,
        );
    }
    if let FilterSpec::Vegetation { model, .. } = *filter {
        let terrain = terrain(model).ok_or_else(|| Error::Invalid("Run Ground first".into()))?;
        return vegetation(
            octree,
            &terrain,
            filter,
            eligible,
            tile_points,
            cancel,
            progress,
        )
        .map(|(members, _)| members);
    }
    let tiles = tiles(octree, tile_points)?;
    let mut nodes = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        if octree.node(id).num_points > 0 {
            nodes.push(id);
        }
        stack.extend(octree.try_children(id)?);
    }
    let counts = nodes
        .par_iter()
        .map(|&id| {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let keep = eligible(&octree.node_name(id), &octree.read_node(id)?);
            Ok(keep.iter().filter(|&&k| k).count() as u64)
        })
        .collect::<Result<Vec<_>>>()?;
    let eligible_points: u64 = counts.iter().sum();
    let done = AtomicU64::new(0);
    let step = |owned: usize, total: u64| {
        progress(
            done.fetch_add(owned as u64, Ordering::AcqRel) + owned as u64,
            total,
        )
    };
    let by_node = Mutex::new(HashMap::<Arc<str>, Vec<u32>>::new());
    let merge = |hits: Hits| {
        let mut by_node = by_node.lock().unwrap();
        for (node, indices) in hits {
            by_node.entry(node).or_default().extend(indices);
        }
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(FILTER_THREADS.min(rayon::current_num_threads()))
        .build()
        .map_err(std::io::Error::other)?;
    pool.install(|| -> Result<()> {
        match *filter {
            FilterSpec::Overlap { .. } => unreachable!("refused above"),
            FilterSpec::RadiusOutlier {
                radius,
                min_neighbours,
            } => tiles.par_iter().try_for_each(|tile| -> Result<()> {
                let (hits, owned) =
                    radius_tile(octree, tile, radius, min_neighbours, eligible, cancel)?;
                step(owned, eligible_points);
                merge(hits);
                Ok(())
            })?,
            FilterSpec::StatisticalOutlier { k, n } => {
                let total = 2 * eligible_points;
                let start = 2.0
                    * octree
                        .metadata()
                        .level_spacing(octree.metadata().hierarchy.depth);
                let k = k as usize;
                let first = tiles
                    .par_iter()
                    .map(|tile| {
                        let (margin, means) =
                            mean_distances(octree, tile, k, start, eligible, cancel)?;
                        step(means.len(), total);
                        let mut sums = (0u64, 0.0, 0.0);
                        for mean in means.iter().filter_map(|m| m.2) {
                            sums = (sums.0 + 1, sums.1 + mean, sums.2 + mean * mean);
                        }
                        Ok((margin, sums))
                    })
                    .collect::<Result<Vec<_>>>()?;
                let (mut count, mut sum, mut squares) = (0u64, 0.0, 0.0);
                for (_, tile) in &first {
                    (count, sum, squares) = (count + tile.0, sum + tile.1, squares + tile.2);
                }
                // No mean at all leaves NaN here, which no mean is compared with.
                let mu = sum / count as f64;
                let sigma = (squares / count as f64 - mu * mu).max(0.0).sqrt();
                let threshold = mu + n * sigma;
                tiles
                    .par_iter()
                    .zip(&first)
                    .try_for_each(|(tile, &(margin, _))| -> Result<()> {
                        let (_, means) = mean_distances(octree, tile, k, margin, eligible, cancel)?;
                        step(means.len(), total);
                        let mut hits = Hits::new();
                        for (node, index, mean) in means {
                            if mean.is_none_or(|mean| mean > threshold) {
                                push(&mut hits, node, index);
                            }
                        }
                        merge(hits);
                        Ok(())
                    })?
            }
            FilterSpec::Ground { .. }
            | FilterSpec::HeightAboveGround { .. }
            | FilterSpec::Vegetation { .. } => {
                unreachable!("handled above")
            }
            FilterSpec::SmallCluster { voxel, min_points } => {
                tiles.par_iter().try_for_each(|tile| -> Result<()> {
                    let (hits, owned) =
                        cluster_tile(octree, tile, voxel, min_points, eligible, cancel)?;
                    step(owned, eligible_points);
                    merge(hits);
                    Ok(())
                })?
            }
        }
        Ok(())
    })?;
    let points: HashMap<String, u32> = nodes
        .iter()
        .map(|&id| (octree.node_name(id), octree.node(id).num_points))
        .collect();
    let mut members = Members::default();
    for (node, indices) in by_node.into_inner().unwrap() {
        members.insert(&node, points[&*node], indices);
    }
    Ok(members)
}

/// ROR over one tile: its owned points with fewer than `min` other points
/// within `radius`, and the owned count.
fn radius_tile(
    octree: &Octree,
    tile: &Tile,
    radius: f64,
    min: u32,
    eligible: Eligible,
    cancel: &CancelToken,
) -> Result<(Hits, usize)> {
    // Slack covers the global-to-local rounding of the region's box, also for
    // a small r on large (UTM) coordinates.
    let slack = 1e-6 * octree.metadata().cube_edge();
    let points = region(
        octree,
        tile,
        radius * (1.0 + 1e-6) + slack,
        eligible,
        cancel,
    )?;
    // A cell a hair wider than r keeps every neighbour within the 27 cells
    // despite rounding in `floor(p / cell)`.
    let cell = radius * (1.0 + 1e-9);
    let grid = grid(&points, cell);
    let mut owned = 0;
    let mut hits = Hits::new();
    for (i, p) in points.iter().enumerate().filter(|(_, p)| p.owned) {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        owned += 1;
        let c = key(p.position, cell);
        let mut near = 0;
        'search: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    for &j in grid
                        .get(&[c[0] + dx, c[1] + dy, c[2] + dz])
                        .into_iter()
                        .flatten()
                    {
                        let q = points[j as usize].position;
                        if j as usize != i && distance2(p.position, q) <= radius * radius {
                            near += 1;
                            if near >= min {
                                break 'search;
                            }
                        }
                    }
                }
            }
        }
        if near < min {
            push(&mut hits, p.node.clone(), p.index);
        }
    }
    Ok((hits, owned))
}

/// Small clusters over one tile: its owned points whose 26-connected component
/// of occupied `voxel`s holds fewer than `min` region points, and the owned
/// count. Voxels are `floor(local / voxel)`, the same in every tile. A
/// component the margin box cuts reaches a point more than `min * voxel` away
/// (Chebyshev) from an owned point, so its region part spans at least `min`
/// voxels and is never small; where the box is clamped to the cloud nothing
/// lies beyond it, so the count is exact.
// ponytail: a large `min * voxel` makes the region the whole cloud (memory =
// whole cloud); an out-of-core union-find would lift it.
fn cluster_tile(
    octree: &Octree,
    tile: &Tile,
    voxel: f64,
    min: u32,
    eligible: Eligible,
    cancel: &CancelToken,
) -> Result<(Hits, usize)> {
    // The margin exceeds the proof's `min * voxel` by √3, covering rounding.
    let points = region(
        octree,
        tile,
        f64::from(min) * voxel * 3f64.sqrt(),
        eligible,
        cancel,
    )?;
    if !points.iter().any(|p| p.owned) {
        return Ok((Hits::new(), 0));
    }
    let mut ids = HashMap::<[i64; 3], usize>::new();
    let mut parent = Vec::<usize>::new();
    let mut count = Vec::<u64>::new();
    let cells: Vec<usize> = points
        .iter()
        .map(|p| {
            let id = *ids.entry(key(p.position, voxel)).or_insert_with(|| {
                parent.push(parent.len());
                count.push(0);
                parent.len() - 1
            });
            count[id] += 1;
            id
        })
        .collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for (c, &i) in &ids {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        // The 13 forward offsets: each adjacent pair is visited once.
        for d in 14..27i64 {
            let n = [
                c[0].saturating_add(d % 3 - 1),
                c[1].saturating_add(d / 3 % 3 - 1),
                c[2].saturating_add(d / 9 - 1),
            ];
            if let Some(&j) = ids.get(&n) {
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                parent[a] = b;
            }
        }
    }
    let mut total = vec![0u64; parent.len()];
    for (i, &n) in count.iter().enumerate() {
        total[find(&mut parent, i)] += n;
    }
    let mut owned = 0;
    let mut hits = Hits::new();
    for (p, &cell) in points.iter().zip(&cells).filter(|(p, _)| p.owned) {
        owned += 1;
        if total[find(&mut parent, cell)] < u64::from(min) {
            push(&mut hits, p.node.clone(), p.index);
        }
    }
    Ok((hits, owned))
}

/// SOR's mean distance to the `k` nearest neighbours of each owned point of
/// `tile` (`None` with no neighbour at all), and the margin that held them.
/// A tile is redone with double the margin while an owned point's k-th
/// distance passes the region's boundary, up to the cloud's box.
fn mean_distances(
    octree: &Octree,
    tile: &Tile,
    k: usize,
    mut margin: f64,
    eligible: Eligible,
    cancel: &CancelToken,
) -> Result<(f64, Vec<Mean>)> {
    'grow: loop {
        let Some(search) = search(octree, tile, margin, k, eligible, cancel)? else {
            return Ok((margin, Vec::new()));
        };
        let mut means = Vec::new();
        let points = &search.points;
        for (i, p) in points.iter().enumerate().filter(|(_, p)| p.owned) {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let d = nearest(points, &search.grid, search.cell, i, k);
            let far = if d.len() < k { f64::INFINITY } else { d[k - 1] };
            let boundary = search.boundary(p.position);
            // ponytail: one far point regrows the whole tile, up to the root
            // box; per-point k-heaps streamed over the nodes if that bites.
            if far > boundary * (1.0 - 1e-9) {
                margin *= 2.0;
                continue 'grow;
            }
            // Ascending sum: bit-identical whichever tile holds the point.
            let mean = (!d.is_empty()).then(|| d.iter().sum::<f64>() / d.len() as f64);
            means.push((p.node.clone(), p.index, mean));
        }
        return Ok((margin, means));
    }
}

/// A tile's region with a nearest-neighbour grid.
pub(crate) struct Search {
    pub points: Vec<RegionPoint>,
    pub grid: Grid,
    pub cell: f64,
    /// The region's faces in the local frame; the cloud's own faces have
    /// nothing beyond them, so they bound nothing.
    low: [f64; 3],
    high: [f64; 3],
}

impl Search {
    /// Distance from local `p` to the nearest face that bounds the region.
    pub fn boundary(&self, p: [f64; 3]) -> f64 {
        (0..3)
            .map(|a| (p[a] - self.low[a]).min(self.high[a] - p[a]))
            .fold(f64::INFINITY, f64::min)
    }
}

/// The region of `tile` at `margin`, gridded for `k`-nearest searches;
/// `None` when the tile owns no point.
pub(crate) fn search(
    octree: &Octree,
    tile: &Tile,
    margin: f64,
    k: usize,
    eligible: Eligible,
    cancel: &CancelToken,
) -> Result<Option<Search>> {
    let Some(Search {
        points, low, high, ..
    }) = bounded(octree, tile, margin, eligible, cancel)?
    else {
        return Ok(None);
    };
    let (grown, root) = (tile.bbox.expanded(margin), octree.node(octree.root()).bbox);
    let mut volume = 1.0;
    for a in 0..3 {
        volume *= grown.max[a].min(root.max[a]) - grown.min[a].max(root.min[a]);
    }
    // Mean spacing over the region's box, halved while cells average more
    // than 2k points (surfaces fill little of a box) and halving still
    // splits them (coincident points never split).
    // ponytail: many coincident duplicates leave large ring-0 cells, each
    // scanned per point; dedupe positions first if real clouds hit it.
    let mut cell = (volume / points.len() as f64).cbrt();
    let mut grid = grid(&points, cell);
    while points.len() > 2 * k * grid.len() {
        let finer = self::grid(&points, cell / 2.0);
        if finer.len() == grid.len() {
            break;
        }
        (cell, grid) = (cell / 2.0, finer);
    }
    Ok(Some(Search {
        points,
        grid,
        cell,
        low,
        high,
    }))
}

/// The region of `tile` at `margin` with its bounding faces but no grid
/// (`cell` 0); `None` when the tile owns no point.
pub(crate) fn bounded(
    octree: &Octree,
    tile: &Tile,
    margin: f64,
    eligible: Eligible,
    cancel: &CancelToken,
) -> Result<Option<Search>> {
    let root = octree.node(octree.root()).bbox;
    let offset = octree.metadata().offset;
    let points = region(octree, tile, margin, eligible, cancel)?;
    if !points.iter().any(|p| p.owned) {
        return Ok(None);
    }
    let grown = tile.bbox.expanded(margin);
    let (mut low, mut high) = ([f64::NEG_INFINITY; 3], [f64::INFINITY; 3]);
    for a in 0..3 {
        if grown.min[a] > root.min[a] {
            low[a] = grown.min[a] - offset[a];
        }
        if grown.max[a] < root.max[a] {
            high[a] = grown.max[a] - offset[a];
        }
    }
    Ok(Some(Search {
        points,
        grid: Grid::new(),
        cell: 0.0,
        low,
        high,
    }))
}

/// Sorted distances from point `i` to its `k` nearest others in `points`
/// (fewer if the region holds fewer).
fn nearest(points: &[RegionPoint], grid: &Grid, cell: f64, i: usize, k: usize) -> Vec<f64> {
    k_nearest(|j| points[j].position, points.len(), grid, cell, i, k)
        .into_iter()
        .map(|(d, _)| d)
        .collect()
}

/// `(distance, index)` of the `k` nearest others to point `i` of `len`
/// points, sorted ascending with ties to the lower index (fewer if there are
/// fewer), searching shells of cells outward until the k-th distance is
/// within the searched cube.
pub(crate) fn k_nearest(
    position: impl Fn(usize) -> [f64; 3],
    len: usize,
    grid: &Grid,
    cell: f64,
    i: usize,
    k: usize,
) -> Vec<(f64, usize)> {
    let order = |a: &(f64, usize), b: &(f64, usize)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
    let p = position(i);
    let c = key(p, cell);
    let mut d: Vec<(f64, usize)> = Vec::new();
    for ring in 0i64.. {
        // ponytail: past the occupied cell count a shell scan costs more than
        // reading the whole region.
        if ((2 * ring + 1) as usize).pow(3) > grid.len() {
            d = (0..len)
                .filter(|&j| j != i)
                .map(|j| (distance2(p, position(j)).sqrt(), j))
                .collect();
            break;
        }
        for dx in -ring..=ring {
            for dy in -ring..=ring {
                for dz in -ring..=ring {
                    if dx.abs().max(dy.abs()).max(dz.abs()) != ring {
                        continue;
                    }
                    for &j in grid
                        .get(&[c[0] + dx, c[1] + dy, c[2] + dz])
                        .into_iter()
                        .flatten()
                    {
                        if j as usize != i {
                            d.push((distance2(p, position(j as usize)).sqrt(), j as usize));
                        }
                    }
                }
            }
        }
        // Unsearched points lie more than `ring` cells away.
        if d.len() >= k
            && d.select_nth_unstable_by(k - 1, order).1 .0 <= ring as f64 * cell * (1.0 - 1e-9)
        {
            break;
        }
    }
    if d.len() > k {
        d.select_nth_unstable_by(k - 1, order);
        d.truncate(k);
    }
    d.sort_by(order);
    d
}

/// Appends a hit; region points come grouped by node.
fn push(hits: &mut Hits, node: Arc<str>, index: u32) {
    match hits.last_mut() {
        Some((last, indices)) if *last == node => indices.push(index),
        _ => hits.push((node, vec![index])),
    }
}

fn grid(points: &[RegionPoint], cell: f64) -> Grid {
    grid_by(|i| points[i].position, points.len(), cell)
}

pub(crate) fn grid_by(position: impl Fn(usize) -> [f64; 3], len: usize, cell: f64) -> Grid {
    let mut grid = Grid::new();
    for i in 0..len {
        grid.entry(key(position(i), cell))
            .or_default()
            .push(i as u32);
    }
    grid
}

fn distance2(p: [f64; 3], q: [f64; 3]) -> f64 {
    let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

#[cfg(test)]
mod k_nearest_tests {
    use super::*;

    #[test]
    fn k_nearest_matches_brute_force() {
        let mut state = 12345u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let pts: Vec<[f64; 3]> = (0..500).map(|_| [next(), next(), next()]).collect();
        let cell = 0.1;
        let grid = grid_by(|i| pts[i], pts.len(), cell);
        for i in 0..pts.len() {
            let got = k_nearest(|j| pts[j], pts.len(), &grid, cell, i, 16);
            let mut want: Vec<(f64, usize)> = (0..pts.len())
                .filter(|&j| j != i)
                .map(|j| (distance2(pts[i], pts[j]).sqrt(), j))
                .collect();
            want.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            want.truncate(16);
            assert_eq!(got, want, "point {i}");
        }
    }
}
