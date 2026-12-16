use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

use cirrus_core::Aabb;
use glam::{DVec3, DVec4};

use crate::{Camera, CloudKey, CloudView, NodeKey, Projection};

#[derive(Clone, Debug)]
pub struct NodeSnapshot {
    pub key: NodeKey,
    pub bounds: Aabb,
    pub offset: DVec3,
    pub spacing: f64,
    pub points: u32,
    pub children: Vec<NodeKey>,
    pub resident: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawNode {
    pub key: NodeKey,
    pub count: u32,
}

#[derive(Clone, Copy, Debug)]
struct Candidate {
    key: NodeKey,
    error: f64,
    drawn: u32,
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.error.to_bits() == other.error.to_bits() && self.key == other.key
    }
}

impl Eq for Candidate {}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.error
            .total_cmp(&other.error)
            .then_with(|| other.key.cloud.id.cmp(&self.key.cloud.id))
            .then_with(|| other.key.cloud.generation.cmp(&self.key.cloud.generation))
            .then_with(|| other.key.node.0.cmp(&self.key.node.0))
    }
}

#[derive(Clone, Copy)]
struct Metrics {
    area: f64,
    error: f64,
}

struct VisibleCloud<'a> {
    key: CloudKey,
    view: &'a CloudView,
    roots: Vec<&'a NodeSnapshot>,
    area: f64,
    quota: u64,
}

pub fn select_nodes(
    nodes: &[NodeSnapshot],
    views: &[CloudView],
    camera: &Camera,
    viewport: [u32; 2],
    budget: u64,
) -> Vec<DrawNode> {
    if budget == 0 || viewport[0] == 0 || viewport[1] == 0 {
        return Vec::new();
    }
    let available = nodes
        .iter()
        .filter(|node| node.resident)
        .fold(0u64, |sum, node| sum.saturating_add(u64::from(node.points)));
    let budget = budget.min(available);
    if budget == 0 {
        return Vec::new();
    }

    let by_key: HashMap<NodeKey, &NodeSnapshot> =
        nodes.iter().map(|node| (node.key, node)).collect();
    let child_keys: HashSet<NodeKey> = nodes
        .iter()
        .flat_map(|node| node.children.iter().copied())
        .collect();
    let mut visible = views
        .iter()
        .filter(|view| view.visible)
        .filter_map(|view| {
            let mut roots = nodes
                .iter()
                .filter(|node| node.key.cloud == view.key && !child_keys.contains(&node.key))
                .filter(|node| projected_metrics(node, view, camera, viewport).is_some())
                .collect::<Vec<_>>();
            roots.sort_by_key(|node| node.key.node.0);
            if roots.is_empty() {
                return None;
            }
            let area = roots
                .iter()
                .filter_map(|root| projected_metrics(root, view, camera, viewport))
                .map(|metrics| metrics.area)
                .sum::<f64>();
            Some(VisibleCloud {
                key: view.key,
                view,
                roots,
                area,
                quota: 0,
            })
        })
        .collect::<Vec<_>>();
    visible.sort_by_key(|cloud| (cloud.key.id, cloud.key.generation));
    if visible.is_empty() {
        return Vec::new();
    }

    allocate_quotas(&mut visible, budget);

    let mut draws = HashMap::<NodeKey, u32>::new();
    let mut heap = BinaryHeap::new();
    let mut remaining = budget;
    for cloud in &visible {
        let mut quota = cloud.quota.min(remaining);
        for root in &cloud.roots {
            if quota == 0 || remaining == 0 {
                break;
            }
            if !root.resident && root.points > 0 {
                continue;
            }
            let count = u64::from(root.points).min(quota).min(remaining) as u32;
            if count > 0 {
                draws.insert(root.key, count);
                quota -= u64::from(count);
                remaining -= u64::from(count);
            }
            let metrics = projected_metrics(root, cloud.view, camera, viewport)
                .expect("visible root was already measured");
            heap.push(Candidate {
                key: root.key,
                error: metrics.error,
                drawn: count,
            });
        }
    }

    // Nodes drawn whole by the greedy pass, as (key, error, points). Roots
    // drawn by quota are fixed and stay out of the blend.
    let mut explored = Vec::new();
    while remaining > 0 {
        let Some(candidate) = heap.pop() else {
            break;
        };
        let Some(node) = by_key.get(&candidate.key).copied() else {
            continue;
        };
        let Some(cloud) = visible.iter().find(|cloud| cloud.key == node.key.cloud) else {
            continue;
        };

        if candidate.drawn < node.points {
            let needed = u64::from(node.points - candidate.drawn);
            if needed > remaining {
                heap.push(candidate);
                break;
            }
            *draws.entry(node.key).or_default() += needed as u32;
            remaining -= needed;
            if candidate.drawn == 0 {
                explored.push((node.key, candidate.error, node.points));
            }
        }

        for child_key in &node.children {
            let Some(child) = by_key.get(child_key).copied() else {
                continue;
            };
            if !child.resident && child.points > 0 {
                continue;
            }
            if let Some(metrics) = projected_metrics(child, cloud.view, camera, viewport) {
                heap.push(Candidate {
                    key: child.key,
                    error: metrics.error,
                    drawn: 0,
                });
            }
        }
    }

    // The budget ran out with nodes still queued: trade the whole-node cut
    // for a smooth blend over everything explored.
    if !heap.is_empty() {
        let pool = remaining
            + explored
                .iter()
                .map(|&(_, _, points)| u64::from(points))
                .sum::<u64>();
        explored.extend(heap.into_iter().filter_map(|queued| {
            let node = by_key.get(&queued.key)?;
            (queued.drawn == 0 && node.points > 0).then_some((
                queued.key,
                queued.error,
                node.points,
            ))
        }));
        for (key, count) in blend_counts(&explored, pool) {
            if count == 0 {
                draws.remove(&key);
            } else {
                draws.insert(key, count);
            }
        }
    }

    let mut selected = draws
        .into_iter()
        .map(|(key, count)| DrawNode { key, count })
        .collect::<Vec<_>>();
    selected.sort_by_key(|node| {
        (
            node.key.cloud.id,
            node.key.cloud.generation,
            node.key.node.0,
        )
    });
    selected
}

/// Share of a node's points drawn for a target on-screen spacing `target`
/// (pixels), given the node's projected spacing `error`. A node at or above
/// the target draws whole; below it, the fraction rises smoothly from 0 at
/// half the target so that the node plus its whole parent give the target
/// density: a level adds three times its parent's points on a surface.
fn blend_fraction(error: f64, target: f64) -> f64 {
    (((2.0 * error / target).powi(2) - 1.0) / 3.0).clamp(0.0, 1.0)
}

/// Per-node counts, as (key, count), for the smallest target spacing whose
/// blended total fits `budget`. `nodes` are (key, error, points) and must hold
/// every node within one level of the result: all whole-drawn nodes and their
/// queued children. A child's error is at most half its parent's, so a node
/// drawn in part always has a whole parent.
pub(crate) fn blend_counts(nodes: &[(NodeKey, f64, u32)], budget: u64) -> Vec<(NodeKey, u32)> {
    let counts = |target: f64| {
        nodes.iter().map(move |&(key, error, points)| {
            (
                key,
                (f64::from(points) * blend_fraction(error, target)) as u32,
            )
        })
    };
    let total = |target: f64| {
        counts(target)
            .map(|(_, count)| u64::from(count))
            .sum::<u64>()
    };
    let largest = nodes.iter().map(|&(_, error, _)| error).fold(0.0, f64::max);
    if largest <= 0.0 {
        return counts(1.0).collect();
    }
    // Bisect on a log scale between a target that draws nothing and one so
    // small that everything is whole.
    let (mut fits, mut over) = (largest * 2.0, largest * 1e-12);
    if total(over) <= budget {
        return counts(over).collect();
    }
    for _ in 0..64 {
        let middle = (fits * over).sqrt();
        if total(middle) <= budget {
            fits = middle;
        } else {
            over = middle;
        }
    }
    counts(fits).collect()
}

fn allocate_quotas(clouds: &mut [VisibleCloud<'_>], budget: u64) {
    let minimum = if budget >= clouds.len() as u64 { 1 } else { 0 };
    for cloud in clouds.iter_mut() {
        cloud.quota = minimum;
    }
    let remaining = budget.saturating_sub(minimum * clouds.len() as u64);
    if remaining == 0 {
        return;
    }

    let total_area = clouds.iter().map(|cloud| cloud.area.max(0.0)).sum::<f64>();
    let equal_weights = !total_area.is_finite() || total_area <= f64::EPSILON;
    let denominator = if equal_weights {
        clouds.len() as f64
    } else {
        total_area
    };
    let mut assigned = 0u64;
    let mut remainders = Vec::with_capacity(clouds.len());
    for (index, cloud) in clouds.iter_mut().enumerate() {
        let weight = if equal_weights {
            1.0
        } else {
            cloud.area.max(0.0)
        };
        let exact = remaining as f64 * weight / denominator;
        let share = exact.floor() as u64;
        cloud.quota += share;
        assigned += share;
        remainders.push((exact - share as f64, index));
    }
    remainders.sort_by(
        |(left_fraction, left_index), (right_fraction, right_index)| {
            right_fraction
                .total_cmp(left_fraction)
                .then_with(|| left_index.cmp(right_index))
        },
    );
    for (_, index) in remainders.into_iter().take((remaining - assigned) as usize) {
        clouds[index].quota += 1;
    }
}

fn projected_metrics(
    node: &NodeSnapshot,
    view: &CloudView,
    camera: &Camera,
    viewport: [u32; 2],
) -> Option<Metrics> {
    let (camera, viewport) = view.lens(camera, viewport);
    let corners = transformed_corners(node, view, camera.origin());
    let matrix = camera.view_projection(viewport);
    let clips = corners.map(|corner| matrix * corner.extend(1.0));
    if outside_frustum(&clips) {
        return None;
    }

    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    let mut projected = false;
    for clip in clips {
        if clip.w > 0.0 && clip.is_finite() {
            let ndc = clip.truncate() / clip.w;
            min[0] = min[0].min(ndc.x.clamp(-1.0, 1.0));
            min[1] = min[1].min(ndc.y.clamp(-1.0, 1.0));
            max[0] = max[0].max(ndc.x.clamp(-1.0, 1.0));
            max[1] = max[1].max(ndc.y.clamp(-1.0, 1.0));
            projected = true;
        }
    }
    let area = if projected {
        ((max[0] - min[0]).max(0.0) * f64::from(viewport[0]))
            * ((max[1] - min[1]).max(0.0) * f64::from(viewport[1]))
    } else {
        f64::from(viewport[0]) * f64::from(viewport[1])
    };
    // Corners are camera relative, so the eye is the origin. Measure to the
    // nearest point of the node's box, not its center, so a large node that
    // reaches toward the eye refines as densely as small nodes beside it.
    let low = corners.iter().copied().fold(DVec3::INFINITY, DVec3::min);
    let high = corners
        .iter()
        .copied()
        .fold(DVec3::NEG_INFINITY, DVec3::max);
    let spacing = node.spacing.max(0.0) * view.transform.scale;
    let error = match camera.projection {
        Projection::Perspective => {
            let distance = DVec3::ZERO.clamp(low, high).length().max(1e-9);
            spacing * f64::from(viewport[1])
                / (2.0 * (camera.vertical_fov * 0.5).tan().abs().max(1e-9) * distance)
        }
        Projection::Orthographic => {
            spacing * f64::from(viewport[1]) / camera.ortho_height.abs().max(1e-9)
        }
    };
    Some(Metrics {
        area: if area.is_finite() { area } else { 0.0 },
        error: if error.is_finite() { error } else { 0.0 },
    })
}

pub(crate) fn node_priority(
    node: &NodeSnapshot,
    view: &CloudView,
    camera: &Camera,
    viewport: [u32; 2],
) -> Option<f64> {
    projected_metrics(node, view, camera, viewport).map(|metrics| metrics.error)
}

fn transformed_corners(node: &NodeSnapshot, view: &CloudView, camera_origin: DVec3) -> [DVec3; 8] {
    std::array::from_fn(|index| {
        let global = DVec3::new(
            if index & 4 == 0 {
                node.bounds.min[0]
            } else {
                node.bounds.max[0]
            },
            if index & 2 == 0 {
                node.bounds.min[1]
            } else {
                node.bounds.max[1]
            },
            if index & 1 == 0 {
                node.bounds.min[2]
            } else {
                node.bounds.max[2]
            },
        );
        let local = global - node.offset;
        view.transform.local_to_world(local, node.offset) - camera_origin
    })
}

fn outside_frustum(corners: &[DVec4; 8]) -> bool {
    let outside = [
        |point: &DVec4| point.x < -point.w,
        |point: &DVec4| point.x > point.w,
        |point: &DVec4| point.y < -point.w,
        |point: &DVec4| point.y > point.w,
        |point: &DVec4| point.z < 0.0,
        |point: &DVec4| point.z > point.w,
    ];
    outside.iter().any(|plane| corners.iter().all(plane))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cirrus_core::NodeId;

    fn key(node: u32) -> NodeKey {
        NodeKey {
            cloud: crate::CloudKey {
                id: 1,
                generation: 1,
            },
            node: NodeId(node),
        }
    }

    #[test]
    fn blend_fits_the_budget_and_never_favors_a_coarser_on_screen_node_less() {
        let nodes = [
            (key(1), 10.0, 100),
            (key(2), 5.0, 100),
            (key(3), 4.0, 100),
            (key(4), 2.4, 100),
        ];
        for budget in [0, 50, 150, 250, 400] {
            let counts = blend_counts(&nodes, budget);
            let total = counts.iter().map(|&(_, c)| u64::from(c)).sum::<u64>();
            assert!(total <= budget, "budget {budget}: {total}");
            assert!(
                counts.windows(2).all(|pair| pair[0].1 >= pair[1].1),
                "budget {budget}: {counts:?}"
            );
        }
        assert!(blend_counts(&nodes, 400).iter().all(|&(_, c)| c == 100));
    }

    #[test]
    fn scaling_a_cloud_scales_its_projected_spacing() {
        let camera = Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 16.0 / 9.0);
        let metrics = |half: f64, spacing: f64, scale: f64| {
            let node = NodeSnapshot {
                key: key(0),
                bounds: Aabb::new([-half; 3], [half; 3]),
                offset: DVec3::ZERO,
                spacing,
                points: 1,
                children: Vec::new(),
                resident: true,
            };
            let mut view = CloudView {
                scene_clip: None,
                section_clip: None,
                section_dim: false,
                key: node.key.cloud,
                visible: true,
                transform: crate::Transform::identity(DVec3::ZERO),
                clip: None,
                color: crate::ColorMode::Rgb,
                point_size: 1.0,
                fade: 1.0,
                color_from: None,
                pane: None,
            };
            view.transform.scale = scale;
            projected_metrics(&node, &view, &camera, [1920, 1080]).unwrap()
        };
        let scaled = metrics(1.0, 1.0, 2.0);
        let large = metrics(2.0, 2.0, 1.0);
        assert!((scaled.error - large.error).abs() < 1e-9 * large.error);
        assert!(scaled.error > 0.0);
    }

    #[test]
    fn blend_fraction_is_whole_at_the_target_and_empty_at_half() {
        assert_eq!(blend_fraction(8.0, 8.0), 1.0);
        assert_eq!(blend_fraction(4.0, 8.0), 0.0);
        assert!((blend_fraction(6.0, 8.0) - 5.0 / 12.0).abs() < 1e-12);
    }
}
