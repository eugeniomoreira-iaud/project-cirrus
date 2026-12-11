//! Noise filters as a selection shape: the parameters a layer stores, and the
//! full-resolution job that finds their hits.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::members::Members;
use super::tiles::{region, tiles, RegionPoint, Tile};
use crate::convert::CancelToken;
use crate::{Error, NodeData, Octree, Result};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FilterSpec {
    StatisticalOutlier { k: u32, n: f64 },
    RadiusOutlier { radius: f64, min_neighbours: u32 },
    SmallCluster { voxel: f64, min_points: u32 },
}

impl FilterSpec {
    pub fn name(&self) -> &'static str {
        match self {
            FilterSpec::StatisticalOutlier { .. } => "Statistical outlier",
            FilterSpec::RadiusOutlier { .. } => "Radius outlier",
            FilterSpec::SmallCluster { .. } => "Small cluster",
        }
    }
}

/// Precomputed hits of each filter a layer uses, matched by equal spec.
pub type FilterHits = [(FilterSpec, Arc<Members>)];

type Eligible<'a> = &'a (dyn Fn(&str, &NodeData) -> Vec<bool> + Sync);
type Hit = (Arc<str>, u32);
/// A point's SOR mean, `None` with no neighbour.
type Mean = (Arc<str>, u32, Option<f64>);
type Grid = HashMap<[i64; 3], Vec<u32>>;

/// Finds the hits of `filter` over the full-resolution cloud, tile by tile on
/// rayon's pool. Only points `eligible` keeps take part, as hits and as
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
    let hits: Vec<Vec<Hit>> = match *filter {
        FilterSpec::RadiusOutlier {
            radius,
            min_neighbours,
        } => tiles
            .par_iter()
            .map(|tile| {
                let hits = radius_tile(octree, tile, radius, min_neighbours, eligible, cancel)?;
                step(hits.1, eligible_points);
                Ok(hits.0)
            })
            .collect::<Result<_>>()?,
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
                    let (margin, means) = mean_distances(octree, tile, k, start, eligible, cancel)?;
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
                .map(|(tile, &(margin, _))| {
                    let (_, means) = mean_distances(octree, tile, k, margin, eligible, cancel)?;
                    step(means.len(), total);
                    Ok(means
                        .into_iter()
                        .filter(|m| m.2.is_none_or(|mean| mean > threshold))
                        .map(|m| (m.0, m.1))
                        .collect())
                })
                .collect::<Result<_>>()?
        }
        FilterSpec::SmallCluster { .. } => {
            return Err(Error::Invalid(
                "small-cluster removal is not implemented".to_string(),
            ))
        }
    };
    let points: HashMap<String, u32> = nodes
        .iter()
        .map(|&id| (octree.node_name(id), octree.node(id).num_points))
        .collect();
    let mut by_node: HashMap<Arc<str>, Vec<u32>> = HashMap::new();
    for (node, index) in hits.into_iter().flatten() {
        by_node.entry(node).or_default().push(index);
    }
    let mut members = Members::default();
    for (node, indices) in by_node {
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
) -> Result<(Vec<Hit>, usize)> {
    // Slack covers the global-to-local rounding of the region's box.
    let points = region(octree, tile, radius * (1.0 + 1e-6), eligible, cancel)?;
    // A cell a hair wider than r keeps every neighbour within the 27 cells
    // despite rounding in `floor(p / cell)`.
    let cell = radius * (1.0 + 1e-9);
    let grid = grid(&points, cell);
    let mut owned = 0;
    let mut hits = Vec::new();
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
            hits.push((p.node.clone(), p.index));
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
    let root = octree.node(octree.root()).bbox;
    let offset = octree.metadata().offset;
    'grow: loop {
        let points = region(octree, tile, margin, eligible, cancel)?;
        if !points.iter().any(|p| p.owned) {
            return Ok((margin, Vec::new()));
        }
        // The region's faces in the local frame; the cloud's own faces have
        // nothing beyond them, so they bound nothing.
        let grown = tile.bbox.expanded(margin);
        let (mut low, mut high) = ([f64::NEG_INFINITY; 3], [f64::INFINITY; 3]);
        let mut volume = 1.0;
        for a in 0..3 {
            if grown.min[a] > root.min[a] {
                low[a] = grown.min[a] - offset[a];
            }
            if grown.max[a] < root.max[a] {
                high[a] = grown.max[a] - offset[a];
            }
            volume *= grown.max[a].min(root.max[a]) - grown.min[a].max(root.min[a]);
        }
        // Mean spacing over the region's box, halved while cells average more
        // than 2k points (surfaces fill little of a box) and halving still
        // splits them (coincident points never split).
        let mut cell = (volume / points.len() as f64).cbrt();
        let mut grid = grid(&points, cell);
        while points.len() > 2 * k * grid.len() {
            let finer = self::grid(&points, cell / 2.0);
            if finer.len() == grid.len() {
                break;
            }
            (cell, grid) = (cell / 2.0, finer);
        }
        let mut means = Vec::new();
        for (i, p) in points.iter().enumerate().filter(|(_, p)| p.owned) {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let d = nearest(&points, &grid, cell, i, k);
            let far = if d.len() < k { f64::INFINITY } else { d[k - 1] };
            let boundary = (0..3)
                .map(|a| (p.position[a] - low[a]).min(high[a] - p.position[a]))
                .fold(f64::INFINITY, f64::min);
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

/// Sorted distances from point `i` to its `k` nearest others in `points`
/// (fewer if the region holds fewer), searching shells of cells outward until
/// the k-th distance is within the searched cube.
fn nearest(points: &[RegionPoint], grid: &Grid, cell: f64, i: usize, k: usize) -> Vec<f64> {
    let p = points[i].position;
    let c = key(p, cell);
    let mut d = Vec::new();
    for ring in 0i64.. {
        // ponytail: past the occupied cell count a shell scan costs more than
        // reading the whole region.
        if ((2 * ring + 1) as usize).pow(3) > grid.len() {
            d = (0..points.len())
                .filter(|&j| j != i)
                .map(|j| distance2(p, points[j].position).sqrt())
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
                            d.push(distance2(p, points[j as usize].position).sqrt());
                        }
                    }
                }
            }
        }
        // Unsearched points lie more than `ring` cells away.
        if d.len() >= k
            && *d.select_nth_unstable_by(k - 1, f64::total_cmp).1
                <= ring as f64 * cell * (1.0 - 1e-9)
        {
            break;
        }
    }
    d.sort_by(f64::total_cmp);
    d.truncate(k);
    d
}

fn grid(points: &[RegionPoint], cell: f64) -> Grid {
    let mut grid = Grid::new();
    for (i, p) in points.iter().enumerate() {
        grid.entry(key(p.position, cell))
            .or_default()
            .push(i as u32);
    }
    grid
}

fn key(p: [f64; 3], cell: f64) -> [i64; 3] {
    p.map(|v| (v / cell).floor() as i64)
}

fn distance2(p: [f64; 3], q: [f64; 3]) -> f64 {
    let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}
