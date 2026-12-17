//! Plane fit from streamed sums, orientation rules and the straightedge gap.

use crate::c2c::C2cCloud;
use crate::convert::CancelToken;
use crate::edits::Members;
use crate::register::linalg::{sym_eigen, transform_point};
use crate::{Error, NodeId, Octree, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::Instant;

pub type Vec3 = [f64; 3];

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plane {
    pub centre: Vec3,
    /// Unit, unoriented.
    pub normal: Vec3,
    /// In-plane unit axes, largest spread first.
    pub axes: [Vec3; 2],
    /// Variances along `axes`.
    pub spread: [f64; 2],
    /// sqrt of the smallest eigenvalue: RMS of the residuals.
    pub rms: f64,
    pub count: u64,
}

/// Sums relative to the first point added (large world coordinates).
#[derive(Clone, Debug, Default)]
pub struct PlaneSums {
    origin: Vec3,
    count: u64,
    sum: Vec3,
    outer: [f64; 6],
    z: Option<[f64; 2]>,
}

impl PlaneSums {
    pub fn add(&mut self, p: Vec3) {
        if self.count == 0 {
            self.origin = p;
        }
        let d = [
            p[0] - self.origin[0],
            p[1] - self.origin[1],
            p[2] - self.origin[2],
        ];
        self.count += 1;
        for i in 0..3 {
            self.sum[i] += d[i];
        }
        let pairs = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)];
        for (o, (i, j)) in self.outer.iter_mut().zip(pairs) {
            *o += d[i] * d[j];
        }
        let [lo, hi] = self.z.get_or_insert([p[2], p[2]]);
        *lo = lo.min(p[2]);
        *hi = hi.max(p[2]);
    }

    /// None below 3 points or with zero in-plane spread (collinear).
    pub fn fit(&self) -> Option<Plane> {
        if self.count < 3 {
            return None;
        }
        let n = self.count as f64;
        let m = self.sum.map(|s| s / n);
        let o = &self.outer;
        let cov = [
            o[0] / n - m[0] * m[0],
            o[1] / n - m[0] * m[1],
            o[2] / n - m[0] * m[2],
            o[1] / n - m[0] * m[1],
            o[3] / n - m[1] * m[1],
            o[4] / n - m[1] * m[2],
            o[2] / n - m[0] * m[2],
            o[4] / n - m[1] * m[2],
            o[5] / n - m[2] * m[2],
        ];
        let (val, vec) = sym_eigen(&cov, 3);
        if val[2] <= 0.0 || val[1] <= 1e-9 * val[2] {
            return None;
        }
        let v = |k: usize| [vec[k * 3], vec[k * 3 + 1], vec[k * 3 + 2]];
        Some(Plane {
            centre: [
                self.origin[0] + m[0],
                self.origin[1] + m[1],
                self.origin[2] + m[2],
            ],
            normal: v(0),
            axes: [v(2), v(1)],
            spread: [val[2], val[1]],
            rms: val[0].max(0.0).sqrt(),
            count: self.count,
        })
    }

    /// World z extent of the points added.
    pub fn z_range(&self) -> [f64; 2] {
        self.z.unwrap_or([0.0; 2])
    }
}

pub fn fit_points(points: &[Vec3]) -> Option<Plane> {
    let mut s = PlaneSums::default();
    for &p in points {
        s.add(p);
    }
    s.fit()
}

/// (oriented normal, wall): wall when |n_z| < sin 45°; floor n_z >= 0;
/// wall n · (eye − centre) >= 0.
pub fn orient_plane(normal: Vec3, centre: Vec3, eye: Vec3) -> (Vec3, bool) {
    let wall = normal[2].abs() < std::f64::consts::FRAC_1_SQRT_2;
    let flip = if wall {
        (0..3)
            .map(|i| normal[i] * (eye[i] - centre[i]))
            .sum::<f64>()
            < 0.0
    } else {
        normal[2] < 0.0
    };
    (if flip { normal.map(|c| -c) } else { normal }, wall)
}

/// Worst gap and window count of one profile (NaN = empty cell). Each
/// window of `window` cells sliding one cell at a time with at least 2
/// valued cells counts; its line is the edge of the valued cells' upper
/// hull spanning the window centre; gap = max(line − value) over valued cells.
/// A gap is read only with a valued cell in both outer quarters of the window,
/// and never exceeds the valued cells' range.
pub fn straightedge(profile: &[f64], window: usize) -> (f64, u64) {
    let (mut worst, mut windows) = (0.0_f64, 0);
    // Valued cells once; each window is a slice of them.
    let all: Vec<(f64, f64)> = (0..profile.len())
        .filter(|&i| !profile[i].is_nan())
        .map(|i| (i as f64, profile[i]))
        .collect();
    let (mut lo, mut hi) = (0, 0);
    let mut hull: Vec<(f64, f64)> = Vec::new();
    for s in 0..(profile.len() + 1).saturating_sub(window) {
        while lo < all.len() && all[lo].0 < s as f64 {
            lo += 1;
        }
        while hi < all.len() && all[hi].0 < (s + window) as f64 {
            hi += 1;
        }
        let pts = &all[lo..hi];
        if pts.len() < 2 {
            continue;
        }
        windows += 1;
        // No surface under an end: the line would run off into empty space.
        let reach = (window - 1) as f64 / 4.0;
        let end = (s + window - 1) as f64;
        if pts[0].0 - s as f64 > reach || end - pts[pts.len() - 1].0 > reach {
            continue;
        }
        hull.clear();
        for &p in pts {
            while hull.len() >= 2 {
                let (a, b) = (hull[hull.len() - 2], hull[hull.len() - 1]);
                if (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) >= 0.0 {
                    hull.pop();
                } else {
                    break;
                }
            }
            hull.push(p);
        }
        // Edge spanning the centre.
        let xc = s as f64 + (window as f64 - 1.0) / 2.0;
        let e = hull
            .windows(2)
            .position(|w| xc <= w[1].0)
            .unwrap_or(hull.len() - 2);
        let (a, b) = (hull[e], hull[e + 1]);
        let slope = (b.1 - a.1) / (b.0 - a.0);
        // Capped at the highest cell: noise on two neighbours tilts the line.
        let top = pts.iter().map(|p| p.1).fold(f64::MIN, f64::max);
        for &(x, v) in pts {
            worst = worst.max((a.1 + slope * (x - a.0)).min(top) - v);
        }
    }
    (worst, windows)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Flatness {
    pub points: u64,
    /// Normal oriented.
    pub plane: Plane,
    pub wall: bool,
    /// Radians.
    pub tilt: f64,
    /// Metres.
    pub span: f64,
    /// `span × tan(tilt)`.
    pub offset: f64,
    pub direction: Option<[f64; 2]>,
    pub rms: f64,
    pub p95: f64,
    pub max_abs: f64,
    pub min: f64,
    pub max: f64,
    pub straightedge: f64,
    pub gap: f64,
    pub windows: u64,
    pub step: f64,
    /// 64 over `[-range, range]`.
    pub bins: Vec<u64>,
    /// `max(3 × rms, 0.001)`.
    pub range: f64,
    /// (position m, mean residual m).
    pub profile: Vec<[f64; 2]>,
    /// Sums, residuals, straightedge.
    pub seconds: [f64; 3],
}

/// Name → id of the named nodes; walks from the root into name prefixes.
pub(crate) fn node_ids(octree: &Octree, names: &[&str]) -> Result<Vec<(String, NodeId)>> {
    let prefixes: HashSet<&str> = names
        .iter()
        .flat_map(|n| (1..=n.len()).map(move |k| &n[..k]))
        .collect();
    let mut ids = HashMap::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        let name = octree.node_name(id);
        if prefixes.contains(name.as_str()) {
            stack.extend(octree.try_children(id)?);
            ids.insert(name, id);
        }
    }
    Ok(names
        .iter()
        .filter_map(|n| ids.get(*n).map(|&id| (n.to_string(), id)))
        .collect())
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

/// Pass 1: PlaneSums over the selected points of each node of `keep` (read
/// node by node). Pass 2: residuals; `write` gets runs of consecutive
/// selected indices per node; statistics; sparse raster (mean residual
/// per cell). `progress` counts pass 1 then pass 2 points (2 × total).
#[allow(clippy::type_complexity)]
pub fn flatness(
    cloud: &C2cCloud,
    keep: &Members,
    eye: Vec3,
    straightedge_length: f64,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64) + Sync),
    write: &mut dyn FnMut(&str, u32, &[f32]) -> Result<()>,
) -> Result<Flatness> {
    let names: Vec<&str> = keep.nodes().collect();
    let ids = node_ids(cloud.octree, &names)?;
    let m = &cloud.local_to_world;
    // Selected points of one node: index and world position.
    let read = |name: &str, id: NodeId| -> Result<Vec<(u32, Vec3)>> {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let data = cloud.octree.read_node(id)?;
        let sel = keep.get(name).expect("named from keep");
        Ok(sel
            .iter()
            .filter_map(|i| {
                let p = data.positions.get(i as usize)?;
                Some((i, transform_point(m, p.map(f64::from))))
            })
            .collect())
    };

    let t = Instant::now();
    let mut sums = PlaneSums::default();
    for (name, id) in &ids {
        for (_, p) in read(name, *id)? {
            sums.add(p);
        }
        progress(sums.count);
    }
    let plane = sums
        .fit()
        .ok_or_else(|| Error::Invalid("plane fit needs at least 3 non-collinear points".into()))?;
    let mut seconds = [t.elapsed().as_secs_f64(), 0.0, 0.0];
    let (normal, wall) = orient_plane(plane.normal, plane.centre, eye);
    let plane = Plane { normal, ..plane };
    let (u, v) = if wall {
        let u = cross([0.0, 0.0, 1.0], normal);
        let l = dot(u, u).sqrt();
        let u = u.map(|c| c / l);
        (u, cross(normal, u))
    } else {
        (plane.axes[0], cross(normal, plane.axes[0]))
    };
    let finest = ids
        .iter()
        .map(|(n, _)| cloud.octree.metadata().spacing / f64::from(1u32 << (n.len() - 1)))
        .fold(f64::INFINITY, f64::min);
    // `spread` holds variances; a uniform side L has variance L²/12.
    let area = 12.0 * (plane.spread[0] * plane.spread[1]).sqrt();
    let step = finest
        .max(straightedge_length / 200.0)
        .max((area / 1e6).sqrt())
        .min(straightedge_length / 2.0);

    let t = Instant::now();
    let hi = (8.0 * plane.rms).max(1e-12);
    let range = (3.0 * plane.rms).max(0.001);
    let (mut fine, mut bins) = (vec![0u64; 4096], vec![0u64; 64]);
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut amin, mut amax) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut cells: HashMap<(i64, i64), (f64, u32)> = HashMap::new();
    let mut done = sums.count;
    for (name, id) in &ids {
        let pts = read(name, *id)?;
        let (mut run, mut start) = (Vec::new(), 0);
        for (k, &(i, p)) in pts.iter().enumerate() {
            let d = [
                p[0] - plane.centre[0],
                p[1] - plane.centre[1],
                p[2] - plane.centre[2],
            ];
            let r = dot(normal, d);
            let (a, b) = (dot(u, d), dot(v, d));
            (min, max) = (min.min(r), max.max(r));
            (amin, amax) = (amin.min(a), amax.max(a));
            fine[((r.abs() / hi * 4096.0) as usize).min(4095)] += 1;
            bins[(((r + range) / (2.0 * range) * 64.0).max(0.0) as usize).min(63)] += 1;
            let c = cells
                .entry(((a / step).floor() as i64, (b / step).floor() as i64))
                .or_default();
            c.0 += r;
            c.1 += 1;
            if run.is_empty() {
                start = i;
            }
            run.push(r as f32);
            if pts.get(k + 1).is_none_or(|n| n.0 != i + 1) {
                write(name, start, &run)?;
                run.clear();
            }
        }
        done += pts.len() as u64;
        progress(done);
    }
    seconds[1] = t.elapsed().as_secs_f64();

    let t = Instant::now();
    let points = sums.count;
    let max_abs = min.abs().max(max.abs());
    let mut acc = 0;
    let p95 = (0..4096)
        .find(|&k| {
            acc += fine[k];
            acc as f64 >= 0.95 * points as f64
        })
        .map_or(max_abs, |k| ((k + 1) as f64 * hi / 4096.0).min(max_abs));
    // Lines of cell means: rows (constant v index) and columns (constant u index).
    let mut rows: BTreeMap<i64, Vec<(i64, f64)>> = BTreeMap::new();
    let mut cols: BTreeMap<i64, Vec<(i64, f64)>> = BTreeMap::new();
    for (&(i, j), &(s, c)) in &cells {
        let mean = s / f64::from(c);
        rows.entry(j).or_default().push((i, mean));
        cols.entry(i).or_default().push((j, mean));
    }
    let window = ((straightedge_length / step).round() as usize).max(2);
    let (mut gap, mut windows) = (0.0_f64, 0);
    for lines in [&mut rows, &mut cols] {
        // Lines run in parallel; a max and a count do not depend on order.
        let (g, w) = lines
            .par_iter_mut()
            .map(|(_, line)| {
                line.sort_by_key(|c| c.0);
                let first = line[0].0;
                let mut dense = vec![f64::NAN; (line[line.len() - 1].0 - first + 1) as usize];
                for &(k, v) in line.iter() {
                    dense[(k - first) as usize] = v;
                }
                // ponytail: O(cells × window), capped by the step rule at 1 M cells
                // and 200 cells per window; a monotone-queue hull if it shows in timings.
                straightedge(&dense, window)
            })
            .reduce(|| (0.0_f64, 0), |a, b| (a.0.max(b.0), a.1 + b.1));
        gap = gap.max(g);
        windows += w;
    }
    let lines = if wall { &rows } else { &cols };
    let profile = lines
        .iter()
        .map(|(&k, line)| {
            let pos = (k as f64 + 0.5) * step;
            let pos = if wall {
                plane.centre[2] + pos * v[2]
            } else {
                pos
            };
            [
                pos,
                line.iter().map(|c| c.1).sum::<f64>() / line.len() as f64,
            ]
        })
        .collect();
    seconds[2] = t.elapsed().as_secs_f64();

    let tilt = if wall {
        normal[2].abs().asin()
    } else {
        normal[2].abs().acos()
    };
    let span = if wall {
        let [lo, hi] = sums.z_range();
        hi - lo
    } else {
        amax - amin
    };
    let hl = normal[0].hypot(normal[1]);
    let sign = if wall { -normal[2].signum() } else { 1.0 };
    Ok(Flatness {
        points,
        plane,
        wall,
        tilt,
        span,
        offset: span * tilt.tan(),
        direction: (hl >= 1e-12).then(|| [sign * normal[0] / hl, sign * normal[1] / hl]),
        rms: plane.rms,
        p95,
        max_abs,
        min,
        max,
        straightedge: straightedge_length,
        gap,
        windows,
        step,
        bins,
        range,
        profile,
        seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(a: Vec3, b: Vec3) -> f64 {
        (0..3).map(|i| a[i] * b[i]).sum()
    }

    fn tilted(offset: Vec3) -> Vec<Vec3> {
        let t = 0.5_f64.to_radians();
        let u = [t.cos(), 0.0, -t.sin()];
        let mut pts = Vec::new();
        for i in 0..=60 {
            for j in 0..=60 {
                let (a, b) = (i as f64 * 0.05, j as f64 * 0.05);
                pts.push([
                    1.0 + a * u[0] + offset[0],
                    2.0 + b + offset[1],
                    3.0 + a * u[2] + offset[2],
                ]);
            }
        }
        pts
    }

    #[test]
    fn fit_recovers_a_tilted_plane() {
        let pts = tilted([0.0; 3]);
        let p = fit_points(&pts).unwrap();
        let t = 0.5_f64.to_radians();
        let n = [t.sin(), 0.0, t.cos()];
        assert!((dot(p.normal, n).abs() - 1.0).abs() < 1e-9);
        assert!(p.rms < 1e-9);
        assert_eq!(p.count, pts.len() as u64);
        assert!(dot(p.axes[0], p.normal).abs() < 1e-9);
        assert!(dot(p.axes[1], p.normal).abs() < 1e-9);
        assert!(dot(p.axes[0], p.axes[1]).abs() < 1e-9);
    }

    #[test]
    fn fit_far_from_origin() {
        let p = fit_points(&tilted([500_000.0, 4_000_000.0, 100.0])).unwrap();
        let tilt = p.normal[2].abs().acos().to_degrees();
        assert!((tilt - 0.5).abs() < 0.01, "{tilt}");
    }

    #[test]
    fn fit_rejects_degenerate() {
        assert!(fit_points(&[[0.0; 3], [1.0, 0.0, 0.0]]).is_none());
        let line: Vec<Vec3> = (0..100).map(|i| [i as f64 * 0.1, 0.0, 0.0]).collect();
        assert!(fit_points(&line).is_none());
    }

    #[test]
    fn orient_plane_rules() {
        assert_eq!(
            orient_plane([0.0, 0.0, -1.0], [0.0; 3], [0.0; 3]),
            ([0.0, 0.0, 1.0], false)
        );
        assert_eq!(
            orient_plane([1.0, 0.0, 0.0], [0.0; 3], [-5.0, 0.0, 0.0]),
            ([-1.0, 0.0, 0.0], true)
        );
        let l = (0.70_f64 * 0.70 + 0.71 * 0.71).sqrt();
        assert!(!orient_plane([0.70 / l, 0.0, 0.71 / l], [0.0; 3], [0.0; 3]).1);
    }

    #[test]
    fn straightedge_reads_a_dip() {
        let mut v = vec![0.0; 100];
        v[40..=49].fill(-0.003);
        let (gap, n) = straightedge(&v, 20);
        assert!((gap - 0.003).abs() < 1e-12, "{gap}");
        assert_eq!(n, 81);
    }

    #[test]
    fn straightedge_rests_on_a_slope() {
        let v: Vec<f64> = (0..100).map(|i| 0.001 * i as f64).collect();
        assert!(straightedge(&v, 20).0 < 1e-12);
    }

    #[test]
    fn straightedge_skips_holes() {
        let mut v = vec![0.0; 100];
        v[40..=49].fill(f64::NAN);
        assert_eq!(straightedge(&v, 20), (0.0, 81));
        assert_eq!(straightedge(&[f64::NAN; 100], 20), (0.0, 0));
    }

    #[test]
    fn straightedge_gap_stays_within_the_surface_relief() {
        // Two neighbouring high cells at the centre tilt the line.
        let mut v = vec![0.0; 20];
        (v[9], v[10]) = (0.010, 0.011);
        let gap = straightedge(&v, 20).0;
        assert!(gap <= 0.011, "{gap}");
    }

    #[test]
    fn straightedge_needs_surface_under_both_ends() {
        // Surface ends in a 15 mm step, with nothing past it.
        let mut v = vec![f64::NAN; 200];
        v[..10].fill(0.0);
        v[10] = -0.015;
        let gap = straightedge(&v, 20).0;
        assert!(gap <= 0.015, "{gap}");
        v.reverse();
        let gap = straightedge(&v, 20).0;
        assert!(gap <= 0.015, "{gap}");
    }
}
