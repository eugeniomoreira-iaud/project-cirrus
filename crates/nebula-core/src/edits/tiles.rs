//! Filter tiles: a partition of the cloud's space cut from the octree, and the
//! points of a tile plus a margin.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use rayon::prelude::*;

use crate::convert::CancelToken;
use crate::{Aabb, Error, NodeData, NodeId, Octree, Result};

/// Owned points a tile reads at most, before its margin.
pub const TILE_POINTS: u64 = 4_000_000;

/// A cell of the partition, in global coordinates. Half-open `[min, max)`
/// except on the cloud's outer faces, which are unbounded (quantised points may
/// fall just outside the cube).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile {
    pub bbox: Aabb,
}

/// A point read for a tile; `position` is local.
#[derive(Debug, Clone)]
pub struct RegionPoint {
    pub node: Arc<str>,
    pub index: u32,
    pub position: [f64; 3],
    /// Inside the tile itself, not only its margin.
    pub owned: bool,
}

fn totals(octree: &Octree, id: NodeId, sums: &mut HashMap<NodeId, u64>) -> Result<u64> {
    let mut sum = u64::from(octree.node(id).num_points);
    for child in octree.try_children(id)? {
        sum += totals(octree, child, sums)?;
    }
    sums.insert(id, sum);
    Ok(sum)
}

fn cut(
    octree: &Octree,
    id: NodeId,
    bbox: Aabb,
    max_points: u64,
    sums: &HashMap<NodeId, u64>,
    out: &mut Vec<Tile>,
) -> Result<()> {
    let children = octree.try_children(id)?;
    if sums[&id] <= max_points || children.is_empty() {
        out.push(Tile { bbox });
        return Ok(());
    }
    for index in 0..8u8 {
        let octant = bbox.child(index);
        match children
            .iter()
            .find(|&&c| octree.node(c).child_index == index)
        {
            Some(&child) => cut(octree, child, octant, max_points, sums, out)?,
            None => out.push(Tile { bbox: octant }),
        }
    }
    Ok(())
}

/// Cuts the octree into tiles of at most `max_points` points per subtree
/// (a leaf may exceed it). Every octant of a split node is a tile, even one
/// with no node, so the split node's own points there are owned. DFS order.
pub fn tiles(octree: &Octree, max_points: u64) -> Result<Vec<Tile>> {
    let root = octree.root();
    let mut sums = HashMap::new();
    totals(octree, root, &mut sums)?;
    let mut out = Vec::new();
    cut(
        octree,
        root,
        octree.node(root).bbox,
        max_points,
        &sums,
        &mut out,
    )?;
    Ok(out)
}

/// `p` in `bbox`, half-open; faces on the `root` box's outer faces are
/// unbounded, so every point is in exactly one tile.
fn inside(bbox: &Aabb, root: &Aabb, p: [f64; 3]) -> bool {
    (0..3).all(|i| {
        (p[i] >= bbox.min[i] || bbox.min[i] <= root.min[i])
            && (p[i] < bbox.max[i] || bbox.max[i] >= root.max[i])
    })
}

/// Reads the eligible points inside `tile` grown by `margin` (clamped to the
/// cloud's box); `owned` marks those inside the tile itself. DFS, children in
/// index order.
pub fn region(
    octree: &Octree,
    tile: &Tile,
    margin: f64,
    eligible: &(dyn Fn(&str, &NodeData) -> Vec<bool> + Sync),
    cancel: &CancelToken,
) -> Result<Vec<RegionPoint>> {
    let root_box = octree.node(octree.root()).bbox;
    let mut grown = tile.bbox.expanded(margin);
    for i in 0..3 {
        grown.min[i] = grown.min[i].max(root_box.min[i]);
        grown.max[i] = grown.max[i].min(root_box.max[i]);
    }
    // Node boxes are global, positions local: compare in the local frame.
    let offset = octree.metadata().offset;
    let local = |b: &Aabb| Aabb::new(sub(b.min, offset), sub(b.max, offset));
    let (grown_local, tile_local, root_local) =
        (local(&grown), local(&tile.bbox), local(&root_box));
    let mut ids = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        let node = octree.node(id);
        if !node.bbox.intersects(&grown) {
            continue;
        }
        if node.num_points > 0 {
            ids.push(id);
        }
        stack.extend(octree.try_children(id)?.into_iter().rev());
    }
    // Nodes decode in parallel; the collect keeps DFS order.
    let nodes = ids
        .into_par_iter()
        .map(|id| -> Result<Vec<Vec<RegionPoint>>> {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let name = octree.node_name(id);
            let data = octree.read_node(id)?;
            let keep = eligible(&name, &data);
            // Each chunk has its own name, so no reference count is shared
            // across threads.
            Ok(data
                .positions
                .par_chunks(CHUNK)
                .enumerate()
                .map(|(c, chunk)| {
                    let node: Arc<str> = name.as_str().into();
                    let mut out = Vec::new();
                    for (k, position) in chunk.iter().enumerate() {
                        let index = c * CHUNK + k;
                        let position = position.map(f64::from);
                        if keep[index] && inside(&grown_local, &root_local, position) {
                            out.push(RegionPoint {
                                node: node.clone(),
                                index: index as u32,
                                position,
                                owned: inside(&tile_local, &root_local, position),
                            });
                        }
                    }
                    out
                })
                .collect::<Vec<_>>())
        })
        .collect::<Result<Vec<_>>>()?;
    let mut out = Vec::with_capacity(nodes.iter().flatten().map(Vec::len).sum());
    for chunk in nodes.into_iter().flatten() {
        out.extend(chunk);
    }
    Ok(out)
}

/// Points per parallel slice of a node in `region`.
const CHUNK: usize = 1 << 16;

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
