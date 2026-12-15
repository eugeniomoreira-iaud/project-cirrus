//! Plane fit from streamed sums, orientation rules and the straightedge gap.

use crate::register::linalg::sym_eigen;
use serde::{Deserialize, Serialize};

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
pub fn straightedge(profile: &[f64], window: usize) -> (f64, u64) {
    let (mut worst, mut windows) = (0.0_f64, 0);
    for s in 0..(profile.len() + 1).saturating_sub(window) {
        let pts: Vec<(f64, f64)> = (s..s + window)
            .filter(|&i| !profile[i].is_nan())
            .map(|i| (i as f64, profile[i]))
            .collect();
        if pts.len() < 2 {
            continue;
        }
        windows += 1;
        let mut hull: Vec<(f64, f64)> = Vec::new();
        for &p in &pts {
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
        // Edge spanning the centre; the nearest edge when the valued cells do not.
        let xc = s as f64 + window as f64 / 2.0;
        let e = hull
            .windows(2)
            .position(|w| xc <= w[1].0)
            .unwrap_or(hull.len() - 2);
        let (a, b) = (hull[e], hull[e + 1]);
        let slope = (b.1 - a.1) / (b.0 - a.0);
        for &(x, v) in &pts {
            worst = worst.max(a.1 + slope * (x - a.0) - v);
        }
    }
    (worst, windows)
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
}
