//! Vegetation filter: points within a height range above the ground model
//! whose 16-point neighbourhood is scattered and not planar (Weinmann et al.
//! 2015 eigenvalue features).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::convert::normals::{pca_eigenvalues, shape, NORMAL_K};
use crate::convert::CancelToken;
use crate::edits::filter::{k_nearest, search, Eligible, FILTER_THREADS};
use crate::edits::{tiles, FilterSpec, Members, Tile};
use crate::ground::{ground_point, Terrain};
use crate::{Error, Octree, Result};

const BINS: usize = 50;

/// Upper HAG bounds of the Low and Medium bands; High is everything above.
const BAND_TOPS: [f64; 2] = [0.5, 2.0];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VegetationStats {
    /// Selected points per Low (under 0.5 m), Medium (under 2 m) and High HAG.
    pub bands: [u64; 3],
    /// 50 bins over [0, 1] of the selected points' scatter and planarity.
    pub scatter: Vec<u64>,
    pub planarity: Vec<u64>,
    /// Points within the HAG range, the ones whose shape was computed.
    pub candidates: u64,
    pub seconds: f64,
}

impl VegetationStats {
    fn empty() -> VegetationStats {
        VegetationStats {
            scatter: vec![0; BINS],
            planarity: vec![0; BINS],
            ..Default::default()
        }
    }

    fn add(&mut self, other: &VegetationStats) {
        for (a, b) in self.bands.iter_mut().zip(other.bands) {
            *a += b;
        }
        for (a, b) in self.scatter.iter_mut().zip(&other.scatter) {
            *a += b;
        }
        for (a, b) in self.planarity.iter_mut().zip(&other.planarity) {
            *a += b;
        }
        self.candidates += other.candidates;
    }
}

/// The selected points of a tile, by node.
type Hits = HashMap<Arc<str>, Vec<u32>>;

/// Runs `spec` (a `FilterSpec::Vegetation`) over `terrain`, tile by tile on
/// at most `FILTER_THREADS` threads. Neighbourhoods are the 16 nearest
/// eligible points, the candidate included. `progress` counts owned points.
pub fn vegetation(
    octree: &Octree,
    terrain: &Terrain,
    spec: &FilterSpec,
    eligible: Eligible,
    tile_points: u64,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<(Members, VegetationStats)> {
    let FilterSpec::Vegetation {
        low,
        high,
        scatter_over,
        planarity_under,
        to_ground,
        ..
    } = *spec
    else {
        return Err(Error::Invalid(format!("not a vegetation filter: {spec:?}")));
    };
    let start = Instant::now();
    let m = octree.metadata();
    let (offset, total) = (m.offset, m.points);
    let margin = 2.0 * m.level_spacing(m.hierarchy.depth);
    let done = AtomicU64::new(0);
    let merged = Mutex::new((Hits::new(), VegetationStats::empty()));
    let tile_job = |tile: &Tile| -> Result<()> {
        let mut margin = margin;
        let (hits, stats, owned) = 'grow: loop {
            let Some(s) = search(octree, tile, margin, NORMAL_K - 1, eligible, cancel)? else {
                break (Hits::new(), VegetationStats::empty(), 0);
            };
            let (mut hits, mut stats, mut owned) = (Hits::new(), VegetationStats::empty(), 0);
            for (i, p) in s.points.iter().enumerate().filter(|(_, p)| p.owned) {
                if cancel.load(Ordering::Acquire) {
                    return Err(Error::Cancelled);
                }
                owned += 1;
                let g = ground_point(offset, &to_ground, p.position);
                let Some(hag) = terrain.height(g[0], g[1]).map(|t| g[2] - t) else {
                    continue;
                };
                if !(low..=high).contains(&hag) {
                    continue;
                }
                stats.candidates += 1;
                let position = |j: usize| s.points[j].position;
                let others = k_nearest(position, s.points.len(), &s.grid, s.cell, i, NORMAL_K - 1);
                // A missing 15th neighbour is infinitely far, as in SOR.
                let far = others.get(NORMAL_K - 2).map_or(f64::INFINITY, |o| o.0);
                // ponytail: one far point regrows the whole tile, as SOR does.
                if far > s.boundary(p.position) * (1.0 - 1e-9) {
                    margin *= 2.0;
                    continue 'grow;
                }
                if others.len() < NORMAL_K - 1 {
                    continue;
                }
                let near: Vec<[f64; 3]> = std::iter::once(p.position)
                    .chain(others.iter().map(|&(_, j)| position(j)))
                    .collect();
                let Some((planarity, scatter)) = shape(pca_eigenvalues(&near)) else {
                    continue;
                };
                if scatter > scatter_over && planarity < planarity_under {
                    hits.entry(p.node.clone()).or_default().push(p.index);
                    stats.bands[BAND_TOPS.iter().filter(|&&top| hag >= top).count()] += 1;
                    let bin = |v: f64| ((v * BINS as f64) as usize).min(BINS - 1);
                    stats.scatter[bin(scatter)] += 1;
                    stats.planarity[bin(planarity)] += 1;
                }
            }
            break (hits, stats, owned);
        };
        progress(done.fetch_add(owned, Ordering::AcqRel) + owned, total);
        let mut merged = merged.lock().unwrap_or_else(|e| e.into_inner());
        for (node, indices) in hits {
            merged.0.entry(node).or_default().extend(indices);
        }
        merged.1.add(&stats);
        Ok(())
    };
    let tiles = tiles(octree, tile_points)?;
    rayon::ThreadPoolBuilder::new()
        .num_threads(FILTER_THREADS.min(rayon::current_num_threads()))
        .build()
        .map_err(std::io::Error::other)?
        .install(|| tiles.par_iter().try_for_each(tile_job))?;
    let (by_node, mut stats) = merged.into_inner().unwrap_or_else(|e| e.into_inner());
    let mut points = HashMap::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        points.insert(octree.node_name(id), octree.node(id).num_points);
        stack.extend(octree.try_children(id)?);
    }
    let mut members = Members::default();
    for (node, indices) in by_node {
        members.insert(&node, points[&*node], indices);
    }
    stats.seconds = start.elapsed().as_secs_f64();
    Ok((members, stats))
}
