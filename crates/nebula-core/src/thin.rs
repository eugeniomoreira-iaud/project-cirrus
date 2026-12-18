//! Overlap thinning: select a cloud's points in world voxels where another
//! cloud is denser.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crate::c2c::{read_around, shift, world_box, C2cCloud};
use crate::convert::CancelToken;
use crate::edits::{region, tiles, Members, Tile};
use crate::grid::key;
use crate::register::linalg::{invert_similarity, transform_point};
use crate::{Error, NodeData, Result};
use rayon::prelude::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thinning {
    /// The thinned cloud's selected points.
    pub members: Members,
    /// The thinned cloud's points.
    pub points: u64,
    pub selected: u64,
    /// Per `others` index: points yielded to it.
    pub by_cloud: Vec<u64>,
    /// Points read across all clouds.
    pub read_points: u64,
    pub tiles: u64,
    /// Seconds, summed over tiles.
    pub read: f64,
    pub count: f64,
}

/// One tile's selected (node, index, winning `others` index), points read,
/// and (read, count) seconds.
type TileOut = (Vec<(Arc<str>, u32, usize)>, u64, [f64; 2]);

/// A thinned point is selected when some other cloud has more points in its
/// world voxel `grid::key(world, voxel)`, or as many and comes earlier in
/// scene order; counts use every point of every cloud. `before` = how many
/// of `others` precede the thinned cloud in scene order (they win ties).
/// Tiles of the thinned cloud read with margin `voxel·√3 / scale`, each
/// other cloud in the tile's world box grown by `voxel·√3`; counts only for
/// voxels holding owned thinned points. Up to `threads` tiles at once as
/// `c2c::c2c`; `progress` counts owned thinned points.
#[allow(clippy::too_many_arguments)]
pub fn thin_overlaps(
    thinned: &C2cCloud,
    others: &[C2cCloud],
    before: usize,
    voxel: f64,
    tile_points: u64,
    threads: usize,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64) + Sync),
) -> Result<Thinning> {
    let tiles = tiles(thinned.octree, tile_points)?;
    let m = &thinned.local_to_world;
    let scale = (m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[0][2] * m[0][2]).sqrt();
    let reach = voxel * 3f64.sqrt();
    let to_others: Vec<_> = others
        .iter()
        .map(|o| invert_similarity(&o.local_to_world))
        .collect();
    let all = |_: &str, data: &NodeData| vec![true; data.positions.len()];
    let done = AtomicU64::new(0);
    let run = |tile: &Tile| -> Result<TileOut> {
        let t = Instant::now();
        let points = region(thinned.octree, tile, reach / scale, &all, cancel)?;
        let keys: Vec<[i64; 3]> = points
            .iter()
            .map(|p| key(transform_point(m, p.position), voxel))
            .collect();
        // Counts per voxel holding owned points: thinned first, then others.
        let mut counts: HashMap<[i64; 3], Vec<u64>> = HashMap::new();
        for (p, k) in points.iter().zip(&keys) {
            if p.owned {
                counts
                    .entry(*k)
                    .or_insert_with(|| vec![0; others.len() + 1]);
            }
        }
        if counts.is_empty() {
            return Ok((
                Vec::new(),
                points.len() as u64,
                [t.elapsed().as_secs_f64(), 0.0],
            ));
        }
        for k in &keys {
            if let Some(c) = counts.get_mut(k) {
                c[0] += 1;
            }
        }
        let world = world_box(m, &shift(thinned.octree, &tile.bbox, -1.0));
        let mut read_points = points.len() as u64;
        let (mut read, mut count) = (t.elapsed().as_secs_f64(), 0.0);
        for (j, (other, to_other)) in others.iter().zip(&to_others).enumerate() {
            let t = Instant::now();
            let found = read_around(other, to_other, &world, reach, &all, cancel)?;
            read_points += found.len() as u64;
            read += t.elapsed().as_secs_f64();
            let t = Instant::now();
            for p in &found {
                let k = key(transform_point(&other.local_to_world, p.position), voxel);
                if let Some(c) = counts.get_mut(&k) {
                    c[j + 1] += 1;
                }
            }
            count += t.elapsed().as_secs_f64();
        }
        let t = Instant::now();
        // Winner per voxel in scene order; strictly more points to take over.
        let order: Vec<usize> = (1..=before)
            .chain([0])
            .chain(before + 1..=others.len())
            .collect();
        let winners: HashMap<[i64; 3], usize> = counts
            .into_iter()
            .map(|(k, c)| {
                let w = order
                    .iter()
                    .fold(order[0], |w, &i| if c[i] > c[w] { i } else { w });
                (k, w)
            })
            .collect();
        let mut selected = Vec::new();
        let mut owned = 0;
        for (p, k) in points.iter().zip(&keys) {
            if p.owned {
                owned += 1;
                let w = winners[k];
                if w != 0 {
                    selected.push((p.node.clone(), p.index, w - 1));
                }
            }
        }
        progress(done.fetch_add(owned, Ordering::Relaxed) + owned);
        count += t.elapsed().as_secs_f64();
        Ok((selected, read_points, [read, count]))
    };
    let mut out = Thinning {
        by_cloud: vec![0; others.len()],
        tiles: tiles.len() as u64,
        ..Default::default()
    };
    let mut by_node: HashMap<Arc<str>, Vec<u32>> = HashMap::new();
    for chunk in tiles.chunks(threads.max(1)) {
        let outs = chunk.par_iter().map(run).collect::<Result<Vec<_>>>()?;
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        for (selected, read_points, [read, count]) in outs {
            out.read_points += read_points;
            out.read += read;
            out.count += count;
            for (node, index, w) in selected {
                out.by_cloud[w] += 1;
                by_node.entry(node).or_default().push(index);
            }
        }
    }
    let mut stack = vec![thinned.octree.root()];
    while let Some(id) = stack.pop() {
        let points = thinned.octree.node(id).num_points;
        out.points += u64::from(points);
        if let Some(indices) = by_node.remove(&*thinned.octree.node_name(id)) {
            out.members
                .insert(&thinned.octree.node_name(id), points, indices);
        }
        stack.extend(thinned.octree.try_children(id)?);
    }
    out.selected = out.members.point_count();
    Ok(out)
}
