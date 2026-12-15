//! Local plane snapping: RANSAC planes over the points near a pick.

use crate::c2c::{shift, world_box, C2cCloud};
use crate::plane::{fit_points, node_ids, Plane, Vec3};
use crate::register::linalg::{transform_point, SplitMix64};
use crate::{Aabb, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapMode {
    Plane,
    Intersection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapKind {
    Plane,
    Edge,
    Corner,
}

pub struct Snap {
    pub position: Vec3,
    pub kind: SnapKind,
    pub planes: Vec<Plane>,
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|k| a[k] - b[k])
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

fn distance(p: &Plane, q: Vec3) -> f64 {
    dot(sub(q, p.centre), p.normal).abs()
}

/// World points of `loaded` nodes of `cloud` within `radius` of `centre`
/// (world); nodes whose box misses the sphere's box are not read.
pub fn gather(cloud: &C2cCloud, loaded: &[String], centre: Vec3, radius: f64) -> Result<Vec<Vec3>> {
    let ball = Aabb::new(centre.map(|c| c - radius), centre.map(|c| c + radius));
    let names: Vec<&str> = loaded.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for (_, id) in node_ids(cloud.octree, &names)? {
        let local = shift(cloud.octree, &cloud.octree.node(id).bbox, -1.0);
        if !world_box(&cloud.local_to_world, &local).intersects(&ball) {
            continue;
        }
        for p in cloud.octree.read_node(id)?.positions {
            let w = transform_point(&cloud.local_to_world, p.map(f64::from));
            let d = sub(w, centre);
            if dot(d, d) <= radius * radius {
                out.push(w);
            }
        }
    }
    Ok(out)
}

/// The best RANSAC plane of `pts`, refit twice; with its inlier indices.
fn ransac(pts: &[Vec3], max: f64, rng: &mut SplitMix64) -> Option<(Plane, Vec<usize>)> {
    let need = 30.max(pts.len() / 20);
    let mut best: Option<(Vec<usize>, Plane)> = None;
    for _ in 0..256 {
        let [a, b, c] = std::array::from_fn(|_| pts[rng.next_u64() as usize % pts.len()]);
        let n = cross(sub(b, a), sub(c, a));
        let len = dot(n, n).sqrt();
        if len < 1e-12 {
            continue;
        }
        let n = n.map(|v| v / len);
        let inliers: Vec<usize> = (0..pts.len())
            .filter(|&i| dot(sub(pts[i], a), n).abs() <= max)
            .collect();
        if inliers.len() >= need && best.as_ref().is_none_or(|(b, _)| inliers.len() > b.len()) {
            let sel: Vec<Vec3> = inliers.iter().map(|&i| pts[i]).collect();
            if let Some(p) = fit_points(&sel) {
                best = Some((inliers, p));
            }
        }
    }
    let (_, mut plane) = best?;
    let mut inliers = Vec::new();
    for _ in 0..2 {
        let limit = if inliers.is_empty() {
            max
        } else {
            3.0 * plane.rms
        };
        inliers = (0..pts.len())
            .filter(|&i| distance(&plane, pts[i]) <= limit)
            .collect();
        let sel: Vec<Vec3> = inliers.iter().map(|&i| pts[i]).collect();
        plane = fit_points(&sel)?;
    }
    Some((plane, inliers))
}

/// Plane: one plane, `pick` projected. Intersection: up to 3 planes in
/// turn on the points left; 2 → nearest point of their line, 3 → corner.
/// Err holds the status copy.
pub fn snap(
    points: &[Vec3],
    pick: Vec3,
    mode: SnapMode,
    radius: f64,
) -> std::result::Result<Snap, String> {
    if points.len() < 30 {
        return Err("Snap: too few points near the pick".into());
    }
    let max = 2.0 * (std::f64::consts::PI * radius * radius / points.len() as f64).sqrt();
    let mut rng = SplitMix64(0x5eed);
    let mut left = points.to_vec();
    let mut planes: Vec<Plane> = Vec::new();
    let wanted = if mode == SnapMode::Plane { 1 } else { 3 };
    let cos20 = 20f64.to_radians().cos();
    while planes.len() < wanted && left.len() >= 30 {
        let Some((plane, inliers)) = ransac(&left, max, &mut rng) else {
            break;
        };
        let parallel = planes
            .iter()
            .any(|q| dot(q.normal, plane.normal).abs() > cos20);
        if parallel {
            if planes.len() == 1 {
                return Err("Snap: planes too close to parallel".into());
            }
            break;
        }
        planes.push(plane);
        let gone: std::collections::HashSet<usize> = inliers.into_iter().collect();
        left = left
            .into_iter()
            .enumerate()
            .filter_map(|(i, p)| (!gone.contains(&i)).then_some(p))
            .collect();
    }
    let (position, kind) = match (mode, planes.len()) {
        (_, 0) => return Err("Snap: no plane near the pick".into()),
        (SnapMode::Plane, _) => {
            let p = &planes[0];
            let d = dot(sub(pick, p.centre), p.normal);
            (
                std::array::from_fn(|k| pick[k] - d * p.normal[k]),
                SnapKind::Plane,
            )
        }
        (_, 1) => return Err("Snap: only one plane near the pick".into()),
        (_, 2) => {
            // Nearest point of the line to `pick`: solve with the line direction as third plane.
            let (a, b) = (&planes[0], &planes[1]);
            let d = cross(a.normal, b.normal);
            let third = Plane {
                centre: pick,
                normal: d,
                ..Default::default()
            };
            (corner(a, b, &third), SnapKind::Edge)
        }
        _ => (corner(&planes[0], &planes[1], &planes[2]), SnapKind::Corner),
    };
    let off = sub(position, pick);
    if dot(off, off) > radius * radius {
        return Err("Snap: result outside the snap radius".into());
    }
    Ok(Snap {
        position,
        kind,
        planes,
    })
}

/// Cramer's rule on three plane equations `n · x = n · c`.
fn corner(a: &Plane, b: &Plane, c: &Plane) -> Vec3 {
    let rhs = [
        dot(a.normal, a.centre),
        dot(b.normal, b.centre),
        dot(c.normal, c.centre),
    ];
    let det = dot(a.normal, cross(b.normal, c.normal));
    let t = cross(b.normal, c.normal).map(|v| v * rhs[0]);
    let u = cross(c.normal, a.normal).map(|v| v * rhs[1]);
    let v = cross(a.normal, b.normal).map(|v| v * rhs[2]);
    std::array::from_fn(|k| (t[k] + u[k] + v[k]) / det)
}
