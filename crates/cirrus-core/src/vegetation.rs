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
use crate::edits::filter::{bounded, Eligible, FILTER_THREADS};
use crate::edits::{tiles, FilterSpec, Members, RegionPoint, Tile};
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

/// An owned point's outcome: outside the HAG range, short of neighbours
/// within the region (by how far), or a candidate's HAG and shape.
#[derive(Clone, Copy)]
enum Found {
    Skip,
    Short(f64),
    Shape(f64, Option<(f64, f64)>),
}

/// Splits `items` (and its `axis` slots) at its middle on the widest axis,
/// then each half, in parallel. Positions sit next to their indices so the
/// splits read contiguous memory.
fn build(items: &mut [([f64; 3], u32)], axis: &mut [u8]) {
    if items.len() <= LEAF {
        return;
    }
    let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for (p, _) in items.iter() {
        for a in 0..3 {
            (min[a], max[a]) = (min[a].min(p[a]), max[a].max(p[a]));
        }
    }
    let a = (0..3)
        .max_by(|&x, &y| (max[x] - min[x]).total_cmp(&(max[y] - min[y])))
        .unwrap_or(0);
    let mid = items.len() / 2;
    items.select_nth_unstable_by(mid, |x, y| x.0[a].total_cmp(&y.0[a]));
    axis[mid] = a as u8;
    let (items_lo, items_hi) = items.split_at_mut(mid);
    let (axis_lo, axis_hi) = axis.split_at_mut(mid);
    rayon::join(
        || build(items_lo, axis_lo),
        || build(&mut items_hi[1..], &mut axis_hi[1..]),
    );
}

/// Points per k-d tree leaf.
const LEAF: usize = 8;

/// A k-d tree over a region: a permutation of its points, each range split
/// at its middle element on the axis `axis[middle]`. Unlike one hash grid it
/// stays fast where density varies (trunks among sparse terrain).
struct KdTree<'a> {
    points: &'a [RegionPoint],
    order: Vec<u32>,
    axis: Vec<u8>,
    /// Positions in `order`, for locality.
    at: Vec<[f64; 3]>,
}

impl<'a> KdTree<'a> {
    fn new(points: &'a [RegionPoint]) -> KdTree<'a> {
        let mut items: Vec<([f64; 3], u32)> = points
            .iter()
            .enumerate()
            .map(|(j, p)| (p.position, j as u32))
            .collect();
        let mut axis = vec![0; points.len()];
        build(&mut items, &mut axis);
        let (at, order) = items.into_iter().unzip();
        KdTree {
            points,
            order,
            axis,
            at,
        }
    }

    /// The same as `k_nearest`: `(distance, index)` of the `k` nearest others
    /// to point `i`, ascending with ties to the lower index.
    fn nearest(&self, i: usize, k: usize, best: &mut Vec<(f64, usize)>) {
        best.clear();
        self.visit(0, self.order.len(), self.points[i].position, i, k, best);
    }

    fn offer(&self, slot: usize, p: [f64; 3], i: usize, k: usize, best: &mut Vec<(f64, usize)>) {
        let j = self.order[slot] as usize;
        if j == i {
            return;
        }
        let q = self.at[slot];
        let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
        let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
        // Clearly farther than the k-th: skip the square root.
        if best.len() == k && d2 > best[k - 1].0 * best[k - 1].0 * (1.0 + 1e-12) {
            return;
        }
        let c = (d2.sqrt(), j);
        let order = |a: &(f64, usize)| a.0.total_cmp(&c.0).then(a.1.cmp(&c.1));
        if best.len() == k && order(&best[k - 1]).is_lt() {
            return;
        }
        let at = best.partition_point(|b| order(b).is_lt());
        best.insert(at, c);
        best.truncate(k);
    }

    fn visit(
        &self,
        lo: usize,
        hi: usize,
        p: [f64; 3],
        i: usize,
        k: usize,
        best: &mut Vec<(f64, usize)>,
    ) {
        if hi - lo <= LEAF {
            for slot in lo..hi {
                self.offer(slot, p, i, k, best);
            }
            return;
        }
        let mid = (lo + hi) / 2;
        let a = self.axis[mid] as usize;
        let diff = p[a] - self.at[mid][a];
        let (near, far) = if diff < 0.0 {
            ((lo, mid), (mid + 1, hi))
        } else {
            ((mid + 1, hi), (lo, mid))
        };
        self.visit(near.0, near.1, p, i, k, best);
        self.offer(mid, p, i, k, best);
        // Points beyond the split are at least |diff| away, computed as the
        // distances are; equal ones may still win a tie.
        if best.len() < k || (diff * diff).sqrt() <= best[k - 1].0 {
            self.visit(far.0, far.1, p, i, k, best);
        }
    }
}

/// Runs `spec` (a `FilterSpec::Vegetation`) over `terrain`, at most
/// `FILTER_THREADS` tiles at once. Neighbourhoods are the 16 nearest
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
        // Owned points come in the same order at every margin; results found
        // within a smaller region stand.
        let mut before: Vec<Found> = Vec::new();
        let (hits, stats, owned) = loop {
            let Some(s) = bounded(octree, tile, margin, eligible, cancel)? else {
                break (Hits::new(), VegetationStats::empty(), 0);
            };
            let tree = KdTree::new(&s.points);
            let owned: Vec<usize> = (0..s.points.len()).filter(|&i| s.points[i].owned).collect();
            let found = owned
                .par_iter()
                .enumerate()
                .map_init(
                    || (Vec::with_capacity(NORMAL_K), Vec::with_capacity(NORMAL_K)),
                    |(others, near), (n, &i)| -> Result<Found> {
                        if let Some(f) = before.get(n).filter(|f| !matches!(f, Found::Short(_))) {
                            return Ok(*f);
                        }
                        if cancel.load(Ordering::Acquire) {
                            return Err(Error::Cancelled);
                        }
                        let p = s.points[i].position;
                        let g = ground_point(offset, &to_ground, p);
                        let Some(hag) = terrain.height(g[0], g[1]).map(|t| g[2] - t) else {
                            return Ok(Found::Skip);
                        };
                        if !(low..=high).contains(&hag) {
                            return Ok(Found::Skip);
                        }
                        tree.nearest(i, NORMAL_K - 1, others);
                        // A missing 15th neighbour is infinitely far, as in SOR.
                        let far = others.get(NORMAL_K - 2).map_or(f64::INFINITY, |o| o.0);
                        let short = far - s.boundary(p) * (1.0 - 1e-9);
                        if short > 0.0 {
                            return Ok(Found::Short(short));
                        }
                        if others.len() < NORMAL_K - 1 {
                            return Ok(Found::Shape(hag, None));
                        }
                        near.clear();
                        near.push(p);
                        near.extend(others.iter().map(|&(_, j)| s.points[j].position));
                        Ok(Found::Shape(hag, shape(pca_eigenvalues(near))))
                    },
                )
                .collect::<Result<Vec<_>>>()?;
            // A short region grows by the largest shortfall (more points only
            // bring neighbours closer), at least doubling so rounding cannot
            // stall it; a missing neighbour (infinite shortfall) just doubles.
            let short = found.iter().fold(0.0, |m, f| match f {
                Found::Short(d) => f64::max(m, *d),
                _ => m,
            });
            if short > 0.0 {
                let grown = margin + 1.01 * short;
                margin = if grown.is_finite() {
                    grown.max(2.0 * margin)
                } else {
                    2.0 * margin
                };
                before = found;
                continue;
            }
            let (mut hits, mut stats) = (Hits::new(), VegetationStats::empty());
            for (&i, f) in owned.iter().zip(found) {
                let Found::Shape(hag, shape) = f else {
                    continue;
                };
                stats.candidates += 1;
                let Some((planarity, scatter)) = shape else {
                    continue;
                };
                if scatter > scatter_over && planarity < planarity_under {
                    let p = &s.points[i];
                    hits.entry(p.node.clone()).or_default().push(p.index);
                    stats.bands[BAND_TOPS.iter().filter(|&&top| hag >= top).count()] += 1;
                    let bin = |v: f64| ((v * BINS as f64) as usize).min(BINS - 1);
                    stats.scatter[bin(scatter)] += 1;
                    stats.planarity[bin(planarity)] += 1;
                }
            }
            break (hits, stats, owned.len() as u64);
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
    // Tiles hold the memory, so at most `FILTER_THREADS` at once; the points
    // of a tile run on every core.
    // ponytail: tiles run on the global pool (4 per chunk), so a report job
    // concurrent with a layer replay can hold 8 tiles (~2.4 GB); a shared
    // semaphore across jobs is the upgrade.
    for chunk in tiles.chunks(FILTER_THREADS) {
        chunk.par_iter().try_for_each(tile_job)?;
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kd_tree_matches_brute_force_on_ties() {
        // A lattice: many equal distances.
        let mut points = Vec::new();
        for x in 0..6 {
            for y in 0..6 {
                for z in 0..3 {
                    points.push(RegionPoint {
                        node: "r".into(),
                        index: points.len() as u32,
                        position: [f64::from(x), f64::from(y), f64::from(z)],
                        owned: true,
                    });
                }
            }
        }
        let tree = KdTree::new(&points);
        let k = 15;
        let mut best = Vec::new();
        for i in [0, 7, 40, 53, 107] {
            let p = points[i].position;
            let mut all: Vec<(f64, usize)> = (0..points.len())
                .filter(|&j| j != i)
                .map(|j| {
                    let q = points[j].position;
                    let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
                    ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt(), j)
                })
                .collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            all.truncate(k);
            tree.nearest(i, k, &mut best);
            assert_eq!(best, all, "query {i}");
        }
    }
}
