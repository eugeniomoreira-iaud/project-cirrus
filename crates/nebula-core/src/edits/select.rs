//! Selection jobs: the points of an octree a lasso or plane layer contains.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use rayon::prelude::*;

use super::filter::{FilterHits, FilterSpec};
use super::layer::{
    ClassIndex, ClipFrame, LassoGeometry, LayerKind, LayerSpec, PlaneGeometry, SelectOp,
};
use super::members::{Members, NodeMembers};
use crate::convert::CancelToken;
use crate::{Error, NodeData, NodeId, Octree, Result};

type Vec3 = [f64; 3];

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The plane through three picked points, in the frame they are given in.
pub fn plane_from_points(a: Vec3, b: Vec3, c: Vec3, tolerance: f64) -> Result<PlaneGeometry> {
    let (ab, ac, bc) = (sub(b, a), sub(c, a), sub(c, b));
    let normal = cross(ab, ac);
    let length = dot(normal, normal).sqrt();
    let longest = dot(ab, ab).max(dot(ac, ac)).max(dot(bc, bc));
    if length < 1e-9 * longest || length == 0.0 {
        return Err(Error::Invalid(
            "The three points are in a line.".to_string(),
        ));
    }
    Ok(PlaneGeometry {
        point: a,
        normal: normal.map(|value| value / length),
        tolerance,
        bounds: None,
    })
}

/// Even-odd rule.
fn inside_polygon(polygon: &[[f64; 2]], [x, y]: [f64; 2]) -> bool {
    let mut inside = false;
    let mut previous = polygon.len().wrapping_sub(1);
    for (index, &[xi, yi]) in polygon.iter().enumerate() {
        let [xj, yj] = polygon[previous];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        previous = index;
    }
    inside
}

pub(crate) fn in_lasso(lasso: &LassoGeometry, p: Vec3) -> bool {
    // Column-major: column 3 holds the translation.
    let m = &lasso.local_to_clip;
    let row = |r: usize| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r];
    let w = row(3);
    if w <= 0.0 {
        return false;
    }
    let [width, height] = lasso.viewport.map(f64::from);
    let pixel = [
        (row(0) / w + 1.0) * 0.5 * width,
        (1.0 - row(1) / w) * 0.5 * height,
    ];
    inside_polygon(&lasso.polygon, pixel)
}

pub(crate) fn in_plane(plane: &PlaneGeometry, p: Vec3) -> bool {
    dot(plane.normal, sub(p, plane.point)).abs() <= plane.tolerance
        && plane.bounds.as_ref().is_none_or(|b| b.keeps(p))
}

/// Each filter's members in one node, looked up once per node.
type NodeHits<'a> = [(&'a FilterSpec, Option<NodeMembers<'a>>)];

/// A point hits a filter when its index is in the filter's node members.
fn in_filter(hits: &NodeHits, filter: &FilterSpec, index: u32) -> bool {
    hits.iter().any(|(spec, members)| {
        *spec == filter && members.is_some_and(|members| members.contains(index))
    })
}

fn hit(kind: &LayerKind, p: Vec3, class: ClassIndex, hits: &NodeHits, index: u32) -> bool {
    match kind {
        LayerKind::Lasso(lasso) => in_lasso(lasso, p),
        LayerKind::Plane(plane) => in_plane(plane, p),
        LayerKind::Filter(filter) => in_filter(hits, filter, index),
        LayerKind::Class(wanted) => class == *wanted,
    }
}

/// Whether a point takes part in a selection or filter: its effective class
/// is visible and the cloud's and the scene's clip boxes keep it.
pub fn eligible(
    visible: &HashSet<ClassIndex>,
    clip: Option<&ClipFrame>,
    scene_clip: Option<&ClipFrame>,
    p: [f64; 3],
    class: ClassIndex,
) -> bool {
    visible.contains(&class)
        && clip.is_none_or(|frame| frame.keeps(p))
        && scene_clip.is_none_or(|frame| frame.keeps(p))
}

/// Indices of `data`'s points that `spec` selects: eligible points (visible
/// effective class, kept by the clip box) that `spec.ops` leave in the set.
fn select_node(
    spec: &LayerSpec,
    filters: &FilterHits,
    node: &str,
    visible: &HashSet<ClassIndex>,
    data: &NodeData,
    classes: &[ClassIndex],
) -> Vec<u32> {
    let hits = filters
        .iter()
        .map(|(spec, members)| (spec, members.get(node)))
        .collect::<Vec<_>>();
    let clip = spec.clip.map(|clip| clip.frame());
    data.positions
        .iter()
        .zip(classes)
        .enumerate()
        .filter(|&(index, (position, class))| {
            let p = position.map(f64::from);
            eligible(visible, clip.as_ref(), spec.scene_clip.as_ref(), p, *class)
                && spec.ops.iter().fold(false, |selected, op| match op {
                    SelectOp::Add(kind) => selected || hit(kind, p, *class, &hits, index as u32),
                    SelectOp::Subtract(kind) => {
                        selected && !hit(kind, p, *class, &hits, index as u32)
                    }
                    SelectOp::Invert => !selected,
                })
        })
        .map(|(index, _)| index as u32)
        .collect()
}

/// The non-empty nodes of `octree` that `nodes` accepts, with their point counts.
fn visit(
    octree: &Octree,
    nodes: &(dyn Fn(&str) -> bool + Sync),
) -> Result<Vec<(String, NodeId, u32)>> {
    let mut visit = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        let node = octree.node(id);
        let name = octree.node_name(id);
        if node.num_points > 0 && nodes(&name) {
            visit.push((name, id, node.num_points));
        }
        stack.extend(octree.try_children(id)?);
    }
    Ok(visit)
}

/// A point's group from its node's data and effective classes; `None` leaves
/// it out.
pub type GroupKey = dyn Fn(&str, &NodeData, &[ClassIndex]) -> Result<Vec<Option<u32>>> + Sync;

/// Sorts the eligible points of `octree` into groups by `key`. Only the
/// eligibility fields of `spec` are read: `visible`, `clip` and `scene_clip`.
/// Members are in the octree's own numbering, so a masked octree's must be
/// lifted to cache numbering. `publish` gets each node's per-group counts as
/// the node finishes.
pub fn group(
    octree: &Octree,
    spec: &LayerSpec,
    effective: &(dyn Fn(&str, &NodeData) -> Vec<ClassIndex> + Sync),
    key: &GroupKey,
    cancel: &CancelToken,
    publish: &(dyn Fn(&BTreeMap<u32, u64>) + Sync),
) -> Result<BTreeMap<u32, Members>> {
    let visible = spec.visible.iter().copied().collect::<HashSet<_>>();
    let clip = spec.clip.map(|clip| clip.frame());
    let results = visit(octree, &|_| true)?
        .into_par_iter()
        .map(|(name, id, points)| {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let data = octree.read_node(id)?;
            let classes = effective(&name, &data);
            let keys = key(&name, &data, &classes)?;
            let mut groups = BTreeMap::<u32, Vec<u32>>::new();
            for (index, ((position, class), group)) in
                data.positions.iter().zip(&classes).zip(keys).enumerate()
            {
                let p = position.map(f64::from);
                if let Some(group) = group.filter(|_| {
                    eligible(&visible, clip.as_ref(), spec.scene_clip.as_ref(), p, *class)
                }) {
                    groups.entry(group).or_default().push(index as u32);
                }
            }
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            publish(
                &(groups.iter())
                    .map(|(&group, indices)| (group, indices.len() as u64))
                    .collect(),
            );
            Ok((name, points, groups))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut members = BTreeMap::<u32, Members>::new();
    for (name, points, groups) in results {
        for (group, indices) in groups {
            members
                .entry(group)
                .or_default()
                .insert(&name, points, indices);
        }
    }
    Ok(members)
}

/// Runs `spec` over the nodes of `octree` that `nodes` accepts; the rest are
/// skipped and not published. `effective` gives each point's class after
/// earlier layers; points whose class is not in `spec.visible` are skipped.
/// Positions, clip box and geometry are all in the cloud's local frame.
/// `filters` holds the hits of every filter in `spec.ops`.
/// `publish` receives each node's members as it finishes, with its point
/// count, and `progress` the points done out of the visited total.
#[allow(clippy::too_many_arguments)]
pub fn select(
    octree: &Octree,
    spec: &LayerSpec,
    filters: &FilterHits,
    effective: &(dyn Fn(&str, &NodeData) -> Vec<ClassIndex> + Sync),
    nodes: &(dyn Fn(&str) -> bool + Sync),
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
    publish: &(dyn Fn(&str, u32, Vec<u32>) + Sync),
) -> Result<Members> {
    for op in &spec.ops {
        if let SelectOp::Add(LayerKind::Filter(filter))
        | SelectOp::Subtract(LayerKind::Filter(filter)) = op
        {
            if !filters.iter().any(|(known, _)| known == filter) {
                return Err(Error::Invalid("filter hits missing".to_string()));
            }
        }
    }
    let visit = visit(octree, nodes)?;
    let total = visit.iter().map(|node| u64::from(node.2)).sum();
    let done = AtomicU64::new(0);
    let visible = spec.visible.iter().copied().collect::<HashSet<_>>();
    let mut members = Members::default();
    let results = visit
        .par_iter()
        .map(|(name, id, points)| {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let data = octree.read_node(*id)?;
            let classes = effective(name, &data);
            let indices = select_node(spec, filters, name, &visible, &data, &classes);
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            publish(name, *points, indices.clone());
            progress(
                done.fetch_add(u64::from(*points), Ordering::AcqRel) + u64::from(*points),
                total,
            );
            Ok((name, *points, indices))
        })
        .collect::<Result<Vec<_>>>()?;
    for (name, points, indices) in results {
        members.insert(name, points, indices);
    }
    Ok(members)
}
