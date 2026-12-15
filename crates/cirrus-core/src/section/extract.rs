//! Full-detail slab extraction: the points of every cloud that a section keeps.

use std::collections::HashSet;
use std::sync::atomic::Ordering;

use rayon::prelude::*;

use crate::edits::{eligible, merge_classes, ClassIndex, ClipFrame, CloudClip, Layer};
use crate::export::ExportCloud;
use crate::{CancelToken, Error, NodeId, Result};

/// One cloud as a section sees it.
#[derive(Clone, Debug)]
pub struct SlabCloud {
    /// Octree, active layers (stack order) and column-major local_to_world.
    pub cloud: ExportCloud,
    pub visible: Vec<ClassIndex>,
    /// The cloud's clip box, local frame.
    pub clip: Option<CloudClip>,
    /// The scene's clip box seen from the local frame, as `LayerSpec::scene_clip`.
    pub scene_clip: Option<ClipFrame>,
    /// The section's slab seen from the local frame.
    pub slab: ClipFrame,
}

/// Kept slab points as (u, v): `to_uv` rows map world to the drawing frame.
/// A point is kept when it is inside the slab, kept by both clip boxes, not
/// deleted (class below 256) and in a visible class.
pub fn extract_slab(
    clouds: &[SlabCloud],
    to_uv: [[f64; 4]; 2],
    cancel: &CancelToken,
) -> Result<Vec<[f64; 2]>> {
    let mut points = Vec::new();
    for cloud in clouds {
        points.extend(extract_cloud(cloud, to_uv, cancel)?);
    }
    Ok(points)
}

fn check(cancel: &CancelToken) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    Ok(())
}

/// Whether the slab's unit cube can hold a point of the local box `min`..`max`.
fn touches(slab: &ClipFrame, min: [f64; 3], max: [f64; 3]) -> bool {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for corner in 0..8 {
        let p = std::array::from_fn(|a| if corner >> a & 1 == 0 { min[a] } else { max[a] });
        for (a, u) in slab.unit(p).into_iter().enumerate() {
            lo[a] = lo[a].min(u);
            hi[a] = hi[a].max(u);
        }
    }
    (0..3).all(|a| lo[a] <= 1.0 && hi[a] >= -1.0)
}

fn extract_cloud(
    slab: &SlabCloud,
    to_uv: [[f64; 4]; 2],
    cancel: &CancelToken,
) -> Result<Vec<[f64; 2]>> {
    let octree = &slab.cloud.octree;
    let offset = octree.metadata().offset;
    let mut nodes: Vec<NodeId> = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        check(cancel)?;
        let node = octree.node(id);
        let min = std::array::from_fn(|a| node.bbox.min[a] - offset[a]);
        let max = std::array::from_fn(|a| node.bbox.max[a] - offset[a]);
        if !touches(&slab.slab, min, max) {
            continue;
        }
        stack.extend(octree.try_children(id)?);
        if node.num_points > 0 {
            nodes.push(id);
        }
    }

    let layers: Vec<&Layer> = slab.cloud.layers.iter().collect();
    let visible: HashSet<ClassIndex> = slab.visible.iter().copied().collect();
    let clip = slab.clip.map(|clip| clip.frame());
    let step = octree.metadata().scale;
    let m = &slab.cloud.local_to_world;
    let per_node = nodes
        .par_iter()
        .map(|&id| {
            check(cancel)?;
            let positions = octree.read_positions(id)?;
            let base = octree
                .read_node(id)?
                .classification
                .unwrap_or_else(|| vec![0; positions.len()]);
            let classes = merge_classes(&base, &octree.node_name(id), &layers);
            let kept = positions
                .iter()
                .zip(classes)
                .filter_map(|(q, class)| {
                    let p = std::array::from_fn(|a| f64::from(q[a]) * step[a]);
                    let keep = class < 256
                        && slab.slab.keeps(p)
                        && eligible(&visible, clip.as_ref(), slab.scene_clip.as_ref(), p, class);
                    keep.then(|| {
                        let world: [f64; 3] = std::array::from_fn(|row| {
                            m[0][row] * p[0] + m[1][row] * p[1] + m[2][row] * p[2] + m[3][row]
                        });
                        to_uv.map(|r| r[0] * world[0] + r[1] * world[1] + r[2] * world[2] + r[3])
                    })
                })
                .collect::<Vec<_>>();
            Ok(kept)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(per_node.concat())
}
