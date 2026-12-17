//! Cloud loading, region test and common-spacing sampling for the fine alignment.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::align::IterationRow;
use super::linalg::{invert_similarity, transform_point};
use super::{Similarity, Vec3};
use crate::edits::{in_lasso, in_plane, CloudClip, LayerKind, SelectOp};
use crate::{Aabb, CancelToken, Error, NodeData, NodeId, Octree, Result};

/// One cloud to read: its octree, its cloud-local to world matrix, and which
/// points take part. `eligible` bakes in the visible effective classes and the
/// cloud's own clip box, as the app builds it for `run_filter`.
pub struct CloudInput<'a> {
    pub octree: &'a Octree,
    pub local_to_world: [[f64; 4]; 4],
    pub eligible: &'a (dyn Fn(&str, &NodeData) -> Vec<bool> + Sync),
}

/// The eligible points of the octree levels read, in cloud-local coordinates.
#[derive(Clone, Debug)]
pub struct CloudPoints {
    pub local_to_world: [[f64; 4]; 4],
    /// World spacing of the finest level read.
    pub spacing: f64,
    pub levels_read: u32,
    /// Ordered by (node name, record).
    pub points: Vec<Vec3>,
}

/// The part of the clouds that takes part, in the target's cloud-local frame.
/// Empty ops mean whole clouds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Region {
    /// A selection's ops, folded in order as in `edits::select`.
    pub ops: Vec<SelectOp>,
    /// The target's clip box.
    pub clip: Option<CloudClip>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// Points read so far out of the points of the nodes to read.
    Read { done: u64, total: u64 },
    /// An alignment iteration finished: its log row and the estimate after it
    /// (a world similarity on the moving cloud's current transform).
    Iteration(IterationRow, Similarity),
}

/// Box of the 8 corners of `local` mapped through `m`.
pub(super) fn box_through(m: &[[f64; 4]; 4], local: &Aabb) -> Aabb {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for corner in 0..8 {
        let p = std::array::from_fn(|a| {
            if corner >> a & 1 == 0 {
                local.min[a]
            } else {
                local.max[a]
            }
        });
        let w = transform_point(m, p);
        for a in 0..3 {
            min[a] = min[a].min(w[a]);
            max[a] = max[a].max(w[a]);
        }
    }
    Aabb::new(min, max)
}

/// The cloud-local box of a node.
pub(super) fn local_box(octree: &Octree, id: NodeId) -> Aabb {
    let (node, offset) = (octree.node(id), octree.metadata().offset);
    Aabb::new(
        std::array::from_fn(|a| node.bbox.min[a] - offset[a]),
        std::array::from_fn(|a| node.bbox.max[a] - offset[a]),
    )
}

/// Reads the finest levels of `cloud` whose nodes touching `world_box` hold at
/// most `sample` points (always level 0), keeps the eligible points and
/// orders them by node name. Counts come from the hierarchy; only the chosen
/// nodes are read.
pub fn load(
    cloud: &CloudInput,
    world_box: &Aabb,
    sample: u64,
    cancel: &CancelToken,
    on_event: &(dyn Fn(Event) + Sync),
) -> Result<CloudPoints> {
    let cancelled = || cancel.load(Ordering::Acquire);
    let octree = cloud.octree;
    let mut touching = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let node = octree.node(id);
        if !box_through(&cloud.local_to_world, &local_box(octree, id)).intersects(world_box) {
            continue;
        }
        touching.push((id, node.level, node.num_points));
        stack.extend(octree.try_children(id)?);
    }

    let mut per_level = vec![0u64; touching.iter().map(|n| n.1 as usize + 1).max().unwrap_or(0)];
    for &(_, level, points) in &touching {
        per_level[level as usize] += u64::from(points);
    }
    let (mut finest, mut total) = (0, 0);
    for (level, points) in per_level.iter().enumerate() {
        total += points;
        if total > sample {
            break;
        }
        finest = level as u32;
    }

    let mut visit: Vec<_> = touching
        .into_iter()
        .filter(|&(_, level, points)| level <= finest && points > 0)
        .map(|(id, _, points)| (octree.node_name(id), id, points))
        .collect();
    visit.sort_by(|a, b| a.0.cmp(&b.0));
    let total: u64 = visit.iter().map(|n| u64::from(n.2)).sum();
    let done = Mutex::new(0u64);
    let parts = visit
        .par_iter()
        .map(|(name, id, points)| {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let data = octree.read_node(*id)?;
            let keep = (cloud.eligible)(name, &data);
            let kept: Vec<Vec3> = data
                .positions
                .iter()
                .zip(keep)
                .filter(|(_, keep)| *keep)
                .map(|(p, _)| p.map(f64::from))
                .collect();
            let mut done = done.lock().unwrap();
            *done += u64::from(*points);
            on_event(Event::Read { done: *done, total });
            Ok(kept)
        })
        .collect::<Result<Vec<_>>>()?;

    let column = cloud.local_to_world[0];
    Ok(CloudPoints {
        local_to_world: cloud.local_to_world,
        spacing: octree.metadata().level_spacing(finest)
            * (column[0] * column[0] + column[1] * column[1] + column[2] * column[2]).sqrt(),
        levels_read: finest + 1,
        points: parts.concat(),
    })
}

/// A region takes lasso and plane shapes only; filters need a whole octree.
pub(crate) fn check_region(region: &Region) -> Result<()> {
    let has_filter = region.ops.iter().any(|op| {
        matches!(
            op,
            SelectOp::Add(LayerKind::Filter(_) | LayerKind::Class(_))
                | SelectOp::Subtract(LayerKind::Filter(_) | LayerKind::Class(_))
        )
    });
    if has_filter {
        return Err(Error::Invalid(
            "A region takes lasso and plane shapes only.".to_string(),
        ));
    }
    Ok(())
}

/// Whether a target-local point is in the region: the ops folded from `false`
/// as `edits::select` does (none means all), then the clip box.
pub(crate) fn in_region(region: &Region, p: Vec3) -> bool {
    let hit = |kind: &LayerKind| match kind {
        LayerKind::Lasso(lasso) => in_lasso(lasso, p),
        LayerKind::Plane(plane) => in_plane(plane, p),
        LayerKind::Filter(_) | LayerKind::Class(_) => false, // refused by `check_region`
    };
    let selected = region.ops.is_empty()
        || region.ops.iter().fold(false, |selected, op| match op {
            SelectOp::Add(kind) => selected || hit(kind),
            SelectOp::Subtract(kind) => selected && !hit(kind),
            SelectOp::Invert => !selected,
        });
    selected && region.clip.is_none_or(|clip| clip.frame().keeps(p))
}

/// World positions (`estimate ∘ local_to_world`) of the in-region points,
/// thinned to one per cell of a grid of edge `h` anchored at the world origin:
/// the point nearest the cell centre, ties to the lower index. Index order.
pub(crate) fn sample_level(
    cloud: &CloudPoints,
    estimate: &Similarity,
    target_to_world: &[[f64; 4]; 4],
    region: &Region,
    h: f64,
) -> Vec<Vec3> {
    let to_target = invert_similarity(target_to_world);
    let mut best: HashMap<[i64; 3], (f64, usize, Vec3)> = HashMap::new();
    for (index, &p) in cloud.points.iter().enumerate() {
        let w = estimate.apply(transform_point(&cloud.local_to_world, p));
        if !in_region(region, transform_point(&to_target, w)) {
            continue;
        }
        let cell = w.map(|c| (c / h).floor() as i64);
        let d2: f64 = (0..3)
            .map(|a| (w[a] - (cell[a] as f64 + 0.5) * h).powi(2))
            .sum();
        let entry = best.entry(cell).or_insert((d2, index, w));
        if d2 < entry.0 {
            *entry = (d2, index, w);
        }
    }
    let mut kept: Vec<_> = best.into_values().map(|(_, index, w)| (index, w)).collect();
    kept.sort_unstable_by_key(|k| k.0);
    kept.into_iter().map(|k| k.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edits::{FilterSpec, LayerKind, PlaneGeometry, SelectOp};

    fn plane(normal: Vec3, point: Vec3, tolerance: f64) -> LayerKind {
        LayerKind::Plane(PlaneGeometry {
            point,
            normal,
            tolerance,
            bounds: None,
        })
    }

    fn points_at_x(x0: f64, step: f64, count: usize) -> CloudPoints {
        CloudPoints {
            local_to_world: Similarity::IDENTITY.matrix(),
            spacing: step,
            levels_read: 1,
            points: (0..count)
                .map(|i| [x0 + step * i as f64, 0.0, 0.0])
                .collect(),
        }
    }

    fn shift(x: f64) -> Similarity {
        Similarity {
            translation: [x, 0.0, 0.0],
            ..Similarity::IDENTITY
        }
    }

    #[test]
    fn region_folds_ops_like_select() {
        // Slabs |z| <= 1 and |x| <= 1 stand in for "z <= 1" and "x <= 0".
        let region = Region {
            ops: vec![
                SelectOp::Add(plane([0.0, 0.0, 1.0], [0.0; 3], 1.0)),
                SelectOp::Subtract(plane([1.0, 0.0, 0.0], [0.0; 3], 1.0)),
                SelectOp::Invert,
            ],
            clip: None,
        };
        for p in [
            [0.0f64, 5.0, 0.5],
            [5.0, 5.0, 0.5],
            [5.0, 5.0, 5.0],
            [0.0, 0.0, 5.0],
        ] {
            let (a, b) = (p[2].abs() <= 1.0, p[0].abs() <= 1.0);
            assert_eq!(in_region(&region, p), !(a && !b), "{p:?}");
        }

        assert!(in_region(&Region::default(), [1e6, 0.0, 0.0]));
        let clip = Region {
            ops: vec![],
            clip: Some(CloudClip {
                min: [0.0; 3],
                max: [1.0; 3],
                keep_inside: false,
                yaw: 0.0,
            }),
        };
        assert!(!in_region(&clip, [0.5; 3]));
        assert!(in_region(&clip, [2.0, 0.5, 0.5]));
    }

    #[test]
    fn in_region_uses_the_clip_yaw() {
        let region = Region {
            ops: vec![],
            clip: Some(CloudClip {
                min: [-0.75, -0.1, -1.0],
                max: [0.75, 0.1, 1.0],
                keep_inside: true,
                yaw: std::f64::consts::FRAC_PI_2,
            }),
        };
        assert!(in_region(&region, [0.0, 0.5, 0.0]));
        assert!(!in_region(&region, [0.5, 0.0, 0.0]));
        let old: Region =
            serde_json::from_str(r#"{"ops":[],"clip":[[0,0,0],[1,1,1],false]}"#).unwrap();
        assert_eq!(old.clip.unwrap().yaw, 0.0);
    }

    #[test]
    fn filter_ops_are_refused() {
        let filter = LayerKind::Filter(FilterSpec::RadiusOutlier {
            radius: 0.1,
            min_neighbours: 2,
        });
        let region = Region {
            ops: vec![SelectOp::Add(filter)],
            clip: None,
        };
        let error = check_region(&region).unwrap_err();
        assert_eq!(
            error.to_string(),
            "A region takes lasso and plane shapes only."
        );
        check_region(&Region::default()).unwrap();
    }

    #[test]
    fn region_refuses_a_class_op() {
        let region = Region {
            ops: vec![SelectOp::Add(LayerKind::Class(2))],
            clip: None,
        };
        let error = check_region(&region).unwrap_err();
        assert_eq!(
            error.to_string(),
            "A region takes lasso and plane shapes only."
        );
        assert!(!in_region(&region, [0.0; 3]));
    }

    #[test]
    fn voxel_keeps_nearest_to_centre_ties_to_lower_index() {
        let points = vec![
            [0.4, 0.5, 0.5],
            [0.6, 0.5, 0.5],
            [0.5, 0.9, 0.5],
            [1.5, 0.5, 0.5],
        ];
        let cloud = CloudPoints {
            local_to_world: Similarity::IDENTITY.matrix(),
            spacing: 0.1,
            levels_read: 1,
            points: points.clone(),
        };
        let identity = Similarity::IDENTITY.matrix();
        let kept = sample_level(
            &cloud,
            &Similarity::IDENTITY,
            &identity,
            &Region::default(),
            1.0,
        );
        assert_eq!(kept, vec![points[0], points[3]]);
    }

    #[test]
    fn moving_region_maps_through_both_transforms() {
        let cloud = points_at_x(8.0, 0.1, 41);
        let target = shift(10.0).matrix();
        let region = Region {
            ops: vec![SelectOp::Add(plane([1.0, 0.0, 0.0], [0.0; 3], 0.5))],
            clip: None,
        };
        let sample = |estimate: &Similarity| sample_level(&cloud, estimate, &target, &region, 0.01);
        let in_band = |x: f64| (9.5 - 1e-9..=10.5 + 1e-9).contains(&x);

        let before = sample(&Similarity::IDENTITY);
        assert!(before.len() >= 10 && before.iter().all(|p| in_band(p[0])));

        // The region stays on the target: the cloud slides through it.
        let after = sample(&shift(1.0));
        assert!(after.iter().all(|p| in_band(p[0])));
        let from_original_band = after.iter().filter(|p| in_band(p[0] - 1.0)).count();
        assert!(
            from_original_band < before.len() / 2,
            "{from_original_band}"
        );
        assert!(after.len() >= 10);
    }
}
