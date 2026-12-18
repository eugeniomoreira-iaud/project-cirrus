//! Clutter finder: the points of a room scan that are not on the room's
//! planes, grouped into objects.

use std::cmp::Ordering::Equal;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::convert::CancelToken;
use crate::edits::filter::Eligible;
use crate::edits::Members;
use crate::grid::key;
use crate::plane::{Plane, Vec3};
use crate::planes::DetectedPlane;
use crate::register::linalg::transform_point;
use crate::{Error, Octree, Result};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClutterParams {
    /// m: how far a point may sit from a plane and still be that plane.
    pub tolerance: f64,
    /// m: how far outside a plane's outline a point may sit and still be that plane.
    pub margin: f64,
    /// m: candidates in neighbouring voxels of this edge are one object.
    pub cluster_distance: f64,
    /// Objects with fewer points are noise.
    pub min_points: u64,
}

impl Default for ClutterParams {
    fn default() -> Self {
        ClutterParams {
            tolerance: 0.03,
            margin: 0.10,
            cluster_distance: 0.05,
            min_points: 100,
        }
    }
}

/// A plane of the room's structure in the world frame, with its outline.
#[derive(Clone, Debug, PartialEq)]
pub struct StructurePlane {
    /// `centre` is the outline's centre.
    pub plane: Plane,
    /// Half extents of the outline along `plane.axes`.
    pub half: [f64; 2],
}

impl From<&DetectedPlane> for StructurePlane {
    fn from(detected: &DetectedPlane) -> Self {
        StructurePlane {
            plane: Plane {
                centre: detected.box_centre,
                ..detected.plane
            },
            half: [detected.half[0], detected.half[1]],
        }
    }
}

/// One group of candidate points.
#[derive(Clone, Debug, PartialEq)]
pub struct ClutterObject {
    pub members: Members,
    pub points: u64,
    /// World box of the points.
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClutterResult {
    /// Largest first.
    pub objects: Vec<ClutterObject>,
    /// Eligible points on a plane.
    pub structure: u64,
    /// Eligible points off every plane, kept for grouping: objects and noise.
    pub candidates: u64,
    /// Candidates in groups under `min_points`.
    pub noise: u64,
}

/// The candidates of one voxel of one node.
struct Cell {
    key: [i64; 3],
    min: Vec3,
    max: Vec3,
    indices: Vec<u32>,
}

/// The size and world box of a voxel, or once joined of a group.
#[derive(Clone, Copy)]
struct Extent {
    points: u64,
    min: Vec3,
    max: Vec3,
}

const EMPTY: Extent = Extent {
    points: 0,
    min: [f64::INFINITY; 3],
    max: [f64::NEG_INFINITY; 3],
};

impl Extent {
    fn add(&mut self, other: &Extent) {
        self.points += other.points;
        for a in 0..3 {
            self.min[a] = self.min[a].min(other.min[a]);
            self.max[a] = self.max[a].max(other.max[a]);
        }
    }
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Whether world point `p` is on `plane`: within the tolerance of it and
/// inside its outline grown by the margin.
fn on_plane(plane: &StructurePlane, p: Vec3, params: &ClutterParams) -> bool {
    let c = plane.plane.centre;
    let d = [p[0] - c[0], p[1] - c[1], p[2] - c[2]];
    dot(d, plane.plane.normal).abs() <= params.tolerance
        && (0..2).all(|a| dot(d, plane.plane.axes[a]).abs() <= plane.half[a] + params.margin)
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Streams the octree once, node by node. An eligible point on none of
/// `planes` is a candidate and only its index and voxel (edge
/// `cluster_distance`, in the world frame) are kept, so memory follows the
/// candidates, not the cloud. Voxels that touch (26 neighbours) are joined
/// into groups; a group of at least `min_points` points is an object, the
/// rest is noise. `progress` counts points read.
// shortcut: points in touching voxels can be up to 2√3 × the distance apart
// (about 0.17 m at the default), so two clusters that far apart can join; no
// exact distance test, add one if objects merge that should not.
pub fn find_clutter(
    octree: &Octree,
    local_to_world: &[[f64; 4]; 4],
    planes: &[StructurePlane],
    keep: Eligible,
    params: &ClutterParams,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<ClutterResult> {
    let positive = |v: f64| v.is_finite() && v > 0.0;
    if !(positive(params.tolerance)
        && positive(params.cluster_distance)
        && params.margin.is_finite()
        && params.margin >= 0.0)
    {
        return Err(Error::Invalid(format!(
            "clutter parameters out of range: {params:?}"
        )));
    }
    let mut nodes = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        if octree.node(id).num_points > 0 {
            nodes.push(id);
        }
        stack.extend(octree.try_children(id)?);
    }
    let total = octree.metadata().points;
    let (done, structure) = (AtomicU64::new(0), AtomicU64::new(0));
    let scanned = nodes
        .par_iter()
        .map(|&id| {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let data = octree.read_node(id)?;
            let name = octree.node_name(id);
            let eligible = keep(&name, &data);
            let (mut cells, mut at, mut on) = (Vec::<Cell>::new(), HashMap::new(), 0u64);
            for (i, &local) in data.positions.iter().enumerate() {
                if !eligible[i] {
                    continue;
                }
                let world = transform_point(local_to_world, local.map(f64::from));
                if planes.iter().any(|plane| on_plane(plane, world, params)) {
                    on += 1;
                    continue;
                }
                let key = key(world, params.cluster_distance);
                let c = *at.entry(key).or_insert_with(|| {
                    cells.push(Cell {
                        key,
                        min: world,
                        max: world,
                        indices: Vec::new(),
                    });
                    cells.len() - 1
                });
                let cell = &mut cells[c];
                cell.indices.push(i as u32);
                for a in 0..3 {
                    cell.min[a] = cell.min[a].min(world[a]);
                    cell.max[a] = cell.max[a].max(world[a]);
                }
            }
            structure.fetch_add(on, Ordering::Relaxed);
            let seen = done.fetch_add(data.len() as u64, Ordering::AcqRel) + data.len() as u64;
            progress(seen, total);
            Ok((name, octree.node(id).num_points, cells))
        })
        .collect::<Result<Vec<_>>>()?;

    // One id per occupied voxel across nodes.
    let (mut ids, mut extents) = (HashMap::<[i64; 3], usize>::new(), Vec::<Extent>::new());
    let cell_ids: Vec<Vec<usize>> = scanned
        .iter()
        .map(|(_, _, cells)| {
            cells
                .iter()
                .map(|cell| {
                    let id = *ids.entry(cell.key).or_insert_with(|| {
                        extents.push(EMPTY);
                        extents.len() - 1
                    });
                    extents[id].add(&Extent {
                        points: cell.indices.len() as u64,
                        min: cell.min,
                        max: cell.max,
                    });
                    id
                })
                .collect()
        })
        .collect();
    let mut parent: Vec<usize> = (0..extents.len()).collect();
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
    let mut groups = vec![EMPTY; extents.len()];
    for (i, extent) in extents.iter().enumerate() {
        groups[find(&mut parent, i)].add(extent);
    }
    let candidates: u64 = extents.iter().map(|e| e.points).sum();
    // Non-roots hold nothing, so a minimum of 1 keeps them out.
    let mut roots: Vec<usize> = (0..groups.len())
        .filter(|&i| groups[i].points >= params.min_points.max(1))
        .collect();
    // Largest first; equal sizes by position, so the order is the same every run.
    roots.sort_by(|&a, &b| {
        let (a, b) = (&groups[a], &groups[b]);
        b.points.cmp(&a.points).then_with(|| {
            (0..3)
                .map(|k| a.min[k].total_cmp(&b.min[k]))
                .find(|o| o.is_ne())
                .unwrap_or(Equal)
        })
    });
    let object_of: HashMap<usize, usize> = roots.iter().enumerate().map(|(o, &r)| (r, o)).collect();
    let mut members = vec![Members::default(); roots.len()];
    for ((name, node_points, cells), ids) in scanned.iter().zip(&cell_ids) {
        let mut by_object = HashMap::<usize, Vec<u32>>::new();
        for (cell, &id) in cells.iter().zip(ids) {
            if let Some(&o) = object_of.get(&find(&mut parent, id)) {
                by_object.entry(o).or_default().extend(&cell.indices);
            }
        }
        for (o, indices) in by_object {
            members[o].insert(name, *node_points, indices);
        }
    }
    let objects: Vec<ClutterObject> = roots
        .iter()
        .zip(members)
        .map(|(&r, members)| ClutterObject {
            members,
            points: groups[r].points,
            min: groups[r].min,
            max: groups[r].max,
        })
        .collect();
    let noise = candidates - objects.iter().map(|o| o.points).sum::<u64>();
    progress(total, total);
    Ok(ClutterResult {
        objects,
        structure: structure.into_inner(),
        candidates,
        noise,
    })
}
