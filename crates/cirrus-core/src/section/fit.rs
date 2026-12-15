//! Sequential RANSAC line fit on 2D points (spec section 6).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::convert::progress::check_cancel;
use crate::register::SplitMix64;
use crate::{CancelToken, Result};

/// A run of inliers split where the gap along the line exceeds this, in metres.
pub const GAP: f64 = 0.05;
pub const MIN_INLIERS: usize = 30;
pub const MAX_SEGMENTS: usize = 500;
pub const MAX_ITERATIONS: u32 = 1000;
pub const SEED: u64 = 0x5EC7_10E5;

/// One fitted line segment in the section's 2D frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub u1: f64,
    pub v1: f64,
    pub u2: f64,
    pub v2: f64,
    pub inliers: u32,
    /// Root mean square perpendicular distance of the inliers, in metres.
    pub rms: f64,
}

impl Segment {
    pub fn length(&self) -> f64 {
        (self.u2 - self.u1).hypot(self.v2 - self.v1)
    }
}

/// The first point of each `cell`-sized grid cell, in input order.
pub fn thin(points: &[[f64; 2]], cell: f64) -> Vec<[f64; 2]> {
    let mut seen = HashSet::new();
    points
        .iter()
        .copied()
        .filter(|p| seen.insert(((p[0] / cell).floor() as i64, (p[1] / cell).floor() as i64)))
        .collect()
}

/// Sequential RANSAC. `Err(Error::Cancelled)` when `cancel` is set.
pub fn fit_lines(
    points: &[[f64; 2]],
    tolerance: f64,
    min_length: f64,
    cancel: &CancelToken,
) -> Result<Vec<Segment>> {
    let mut rest = thin(points, tolerance / 2.0);
    let mut rng = SplitMix64(SEED);
    let mut segments = Vec::new();
    while segments.len() < MAX_SEGMENTS && rest.len() >= MIN_INLIERS {
        let n = rest.len();
        // ponytail: serial inlier count; rayon par_iter if the bench passes 1 s.
        let (mut best, mut best_count) = ([0.0; 3], 0);
        let mut budget = MAX_ITERATIONS;
        let mut it = 0;
        while it < budget {
            it += 1;
            // Per iteration: one pass over a noisy slab can take tens of ms.
            check_cancel(cancel)?;
            let a = rest[(rng.next_u64() % n as u64) as usize];
            let b = rest[(rng.next_u64() % n as u64) as usize];
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            if len < tolerance {
                continue;
            }
            // Unit normal and offset: n . q = c on the line.
            let (nx, ny) = (-(b[1] - a[1]) / len, (b[0] - a[0]) / len);
            let c = nx * a[0] + ny * a[1];
            let count = rest
                .iter()
                .filter(|q| (nx * q[0] + ny * q[1] - c).abs() <= tolerance)
                .count();
            if count > best_count {
                (best, best_count) = ([nx, ny, c], count);
                let w2 = (count as f64 / n as f64).powi(2);
                if w2 >= 1.0 {
                    break;
                }
                budget = budget.min((0.01_f64.ln() / (1.0 - w2).ln()).ceil() as u32);
            }
        }
        if best_count < MIN_INLIERS {
            break;
        }
        let [nx, ny, c] = best;
        let (inliers, outliers): (Vec<[f64; 2]>, Vec<[f64; 2]>) = rest
            .iter()
            .partition(|q| (nx * q[0] + ny * q[1] - c).abs() <= tolerance);
        rest = outliers;
        // Order along the line, then split at gaps.
        let (dx, dy) = (ny, -nx);
        let mut along: Vec<(f64, [f64; 2])> = inliers
            .iter()
            .map(|q| (dx * q[0] + dy * q[1], *q))
            .collect();
        along.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut start = 0;
        for end in 1..=along.len() {
            if end < along.len() && along[end].0 - along[end - 1].0 <= GAP {
                continue;
            }
            let run = &along[start..end];
            start = end;
            if run.len() >= 2 && run[run.len() - 1].0 - run[0].0 >= min_length {
                if segments.len() == MAX_SEGMENTS {
                    break;
                }
                segments.push(refine(run.iter().map(|r| r.1)));
            }
        }
    }
    Ok(segments)
}

/// Closed-form least-squares line through `pts`, as a segment between the extreme projections.
fn refine(pts: impl Iterator<Item = [f64; 2]> + Clone) -> Segment {
    let n = pts.clone().count() as f64;
    let (mx, my) = pts
        .clone()
        .fold((0.0, 0.0), |s, p| (s.0 + p[0], s.1 + p[1]));
    let (mx, my) = (mx / n, my / n);
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for p in pts.clone() {
        let (x, y) = (p[0] - mx, p[1] - my);
        (sxx, sxy, syy) = (sxx + x * x, sxy + x * y, syy + y * y);
    }
    let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (dx, dy) = (theta.cos(), theta.sin());
    let (mut lo, mut hi, mut sq) = (f64::MAX, f64::MIN, 0.0);
    for p in pts {
        let (x, y) = (p[0] - mx, p[1] - my);
        let t = dx * x + dy * y;
        let d = dx * y - dy * x;
        (lo, hi, sq) = (lo.min(t), hi.max(t), sq + d * d);
    }
    Segment {
        u1: mx + dx * lo,
        v1: my + dy * lo,
        u2: mx + dx * hi,
        v2: my + dy * hi,
        inliers: n as u32,
        rms: (sq / n).sqrt(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use super::*;
    use crate::Error;

    fn token() -> CancelToken {
        Arc::new(AtomicBool::new(false))
    }

    /// A 4 x 3 m room whose walls stop 0.10 m short of each corner; the bottom wall has a door.
    fn room() -> Vec<[f64; 2]> {
        let mut rng = SplitMix64(7);
        let mut noise = move || (rng.next_u64() as f64 / u64::MAX as f64 * 2.0 - 1.0) * 0.001;
        let mut pts = Vec::new();
        let mut wall = |from: [f64; 2], to: [f64; 2], pts: &mut Vec<[f64; 2]>| {
            let len = (to[0] - from[0]).hypot(to[1] - from[1]);
            let (ux, uy) = ((to[0] - from[0]) / len, (to[1] - from[1]) / len);
            for k in 0..=(len / 0.002) as usize {
                let (t, o) = (k as f64 * 0.002, noise());
                pts.push([from[0] + ux * t - uy * o, from[1] + uy * t + ux * o]);
            }
        };
        wall([0.1, 0.0], [1.5, 0.0], &mut pts);
        wall([2.4, 0.0], [3.9, 0.0], &mut pts);
        wall([0.1, 3.0], [3.9, 3.0], &mut pts);
        wall([0.0, 0.1], [0.0, 2.9], &mut pts);
        wall([4.0, 0.1], [4.0, 2.9], &mut pts);
        pts
    }

    #[test]
    fn fit_finds_the_walls_of_a_room_slice() {
        let segs = fit_lines(&room(), 0.01, 0.20, &token()).unwrap();
        assert_eq!(segs.len(), 5);
        let walls = [
            ([0.1, 0.0], [1.5, 0.0]),
            ([2.4, 0.0], [3.9, 0.0]),
            ([0.1, 3.0], [3.9, 3.0]),
            ([0.0, 0.1], [0.0, 2.9]),
            ([4.0, 0.1], [4.0, 2.9]),
        ];
        let near = |a: [f64; 2], u: f64, v: f64| (a[0] - u).hypot(a[1] - v) < 0.01;
        for (a, b) in walls {
            assert!(segs.iter().any(|s| {
                (near(a, s.u1, s.v1) && near(b, s.u2, s.v2))
                    || (near(a, s.u2, s.v2) && near(b, s.u1, s.v1))
            }));
        }
        assert!(segs.iter().all(|s| s.rms < 0.002));
    }

    #[test]
    fn fit_repeats_exactly() {
        let a = fit_lines(&room(), 0.01, 0.20, &token()).unwrap();
        assert_eq!(a, fit_lines(&room(), 0.01, 0.20, &token()).unwrap());
    }

    #[test]
    fn fit_ignores_fewer_than_30_points() {
        let pts: Vec<_> = (0..29).map(|k| [k as f64 * 0.02, 0.0]).collect();
        assert!(fit_lines(&pts, 0.01, 0.20, &token()).unwrap().is_empty());
    }

    #[test]
    fn fit_keeps_no_run_under_min_length() {
        let pts: Vec<_> = (0..200).map(|k| [k as f64 * 0.15 / 200.0, 0.0]).collect();
        assert!(fit_lines(&pts, 0.01, 0.20, &token()).unwrap().is_empty());
    }

    #[test]
    fn fit_stops_on_cancel() {
        let t = token();
        t.store(true, Ordering::Relaxed);
        assert!(matches!(
            fit_lines(&room(), 0.01, 0.20, &t),
            Err(Error::Cancelled)
        ));
    }

    #[test]
    fn thin_keeps_the_first_point_per_cell() {
        let pts = [[0.0, 0.0], [0.004, 0.0], [0.006, 0.0]];
        assert_eq!(thin(&pts, 0.005), vec![[0.0, 0.0], [0.006, 0.0]]);
    }
}
