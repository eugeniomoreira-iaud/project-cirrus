//! M3C2 (Lague et al. 2013): signed distance along a local normal between
//! the means of two clouds inside a cylinder, with a 95 % level of detection.

use crate::c2c::{orient, Vec3};
use crate::grid::{around, build_grid, Grid};
use crate::register::linalg::sym_eigen;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct M3c2Params {
    /// Normal scale `D`, metres.
    pub normal_scale: f64,
    /// Cylinder diameter `d`, metres.
    pub diameter: f64,
    /// Core spacing, metres.
    pub core_spacing: f64,
    /// Cylinder half-length either side of the core, metres.
    pub max_depth: f64,
    /// Registration error added to the level of detection, metres.
    pub registration_error: f64,
}

impl Default for M3c2Params {
    fn default() -> Self {
        Self {
            normal_scale: 0.20,
            diameter: 0.10,
            core_spacing: 0.05,
            max_depth: 0.10,
            registration_error: 0.0,
        }
    }
}

impl M3c2Params {
    /// Tile margin `max(D, d)/2 + max_depth + 2·core_spacing`.
    pub fn margin(&self) -> f64 {
        self.normal_scale.max(self.diameter) / 2.0 + self.max_depth + 2.0 * self.core_spacing
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Core {
    /// Same frame as the inputs.
    pub position: Vec3,
    /// Oriented; NaN when fewer than 3 normal points.
    pub normal: Vec3,
    /// NaN when no value.
    pub d: f32,
    /// NaN when no value.
    pub lod: f32,
    /// Reference cylinder count.
    pub n1: u32,
    /// Compared cylinder count.
    pub n2: u32,
}

impl Core {
    /// `|d| > lod`; false when either is NaN.
    pub fn significant(&self) -> bool {
        self.d.abs() > self.lod
    }
}

/// M3C2 per core. One frame throughout; rayon over `cores`; one grid per
/// cloud with cell `max(D/2, sqrt((d/2)² + max_depth²))`, 27-cell scan, then
/// exact tests.
pub fn m3c2_cores(
    cores: &[Vec3],
    compared: &[Vec3],
    reference: &[Vec3],
    axis: [f64; 2],
    p: &M3c2Params,
) -> Vec<Core> {
    let cell = (p.normal_scale / 2.0).max((p.diameter.powi(2) / 4.0 + p.max_depth.powi(2)).sqrt());
    let g1 = build_grid(reference, cell);
    let g2 = build_grid(compared, cell);
    cores
        .par_iter()
        .map(|&c| core(c, (reference, &g1), (compared, &g2), cell, axis, p))
        .collect()
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|k| a[k] - b[k])
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn core(
    c: Vec3,
    (reference, g1): (&[Vec3], &Grid),
    (compared, g2): (&[Vec3], &Grid),
    cell: f64,
    axis: [f64; 2],
    p: &M3c2Params,
) -> Core {
    let mut out = Core {
        position: c,
        normal: [f64::NAN; 3],
        d: f32::NAN,
        lod: f32::NAN,
        n1: 0,
        n2: 0,
    };
    let r2 = (p.normal_scale / 2.0).powi(2);
    let near: Vec<Vec3> = around(g1, cell, c)
        .map(|j| reference[j])
        .filter(|&q| dot(sub(q, c), sub(q, c)) <= r2)
        .collect();
    if near.len() < 3 {
        return out;
    }
    let k = near.len() as f64;
    let m: Vec3 = std::array::from_fn(|i| near.iter().map(|q| q[i]).sum::<f64>() / k);
    let mut cov = [0.0; 9];
    for q in &near {
        let e = sub(*q, m);
        for i in 0..3 {
            for j in 0..3 {
                cov[i * 3 + j] += e[i] * e[j];
            }
        }
    }
    let (_, v) = sym_eigen(&cov, 3);
    let n = orient([v[0], v[1], v[2]], c, axis);
    out.normal = n;

    // Count, sum and sum of squares of `t` for the points in the cylinder.
    let rr = (p.diameter / 2.0).powi(2);
    let cylinder = |pts: &[Vec3], g: &Grid| {
        let (mut cnt, mut s, mut s2) = (0u32, 0.0, 0.0);
        for j in around(g, cell, c) {
            let e = sub(pts[j], c);
            let t = dot(e, n);
            let r = sub(e, n.map(|v| v * t));
            if t.abs() <= p.max_depth && dot(r, r) <= rr {
                cnt += 1;
                s += t;
                s2 += t * t;
            }
        }
        (cnt, s, s2)
    };
    let (n1, s1, q1) = cylinder(reference, g1);
    let (n2, s2, q2) = cylinder(compared, g2);
    out.n1 = n1;
    out.n2 = n2;
    if n1 < 3 || n2 < 3 {
        return out;
    }
    let (f1, f2) = (n1 as f64, n2 as f64);
    let var = |n: f64, s: f64, q: f64| ((q - s * s / n) / (n - 1.0)).max(0.0);
    let d = s2 / f2 - s1 / f1;
    let lod = 1.96 * (var(f1, s1, q1) / f1 + var(f2, s2, q2) / f2).sqrt() + p.registration_error;
    out.d = d as f32;
    out.lod = lod as f32;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        /// Uniform in (0, 1).
        fn unit(&mut self) -> f64 {
            ((self.next() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        }
        /// Normal with standard deviation `s` (Box–Muller).
        fn gauss(&mut self, s: f64) -> f64 {
            let (u, v) = (self.unit(), self.unit());
            s * (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
        }
    }

    fn median(mut v: Vec<f32>) -> f32 {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    }

    #[test]
    fn hand_checked_cylinder() {
        let p = M3c2Params {
            registration_error: 0.001,
            ..M3c2Params::default()
        };
        let reference = [
            [0.08, 0.0, 0.0],
            [-0.08, 0.0, 0.0],
            [0.0, 0.08, 0.0],
            [0.0, -0.08, 0.0],
            [0.0, 0.0, -0.001],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.001],
        ];
        let mut compared = vec![
            [0.0, 0.0, 0.010],
            [0.0, 0.0, 0.012],
            [0.01, 0.0, 0.014],
            [0.06, 0.0, 0.012],
            [0.0, 0.0, 0.2],
        ];
        let c = m3c2_cores(&[[0.0; 3]], &compared, &reference, [0.0, 0.0], &p)[0];
        for (a, b) in c.normal.iter().zip([0.0, 0.0, 1.0]) {
            assert!((a - b).abs() < 1e-12, "{:?}", c.normal);
        }
        assert_eq!((c.n1, c.n2), (3, 3));
        assert!((c.d as f64 - 0.012).abs() < 1e-6, "{}", c.d);
        let lod = 1.96 * (1e-6 / 3.0 + 4e-6 / 3.0_f64).sqrt() + 0.001;
        assert!((c.lod as f64 - lod).abs() < 1e-6, "{} vs {lod}", c.lod);
        assert!(c.significant());

        compared.remove(2);
        let c = m3c2_cores(&[[0.0; 3]], &compared, &reference, [0.0, 0.0], &p)[0];
        assert_eq!(c.n2, 2);
        assert!(c.d.is_nan() && c.lod.is_nan());
        assert!(!c.significant());
    }

    #[test]
    fn parallel_noisy_planes() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut plane = |z: f64| {
            let mut pts = Vec::new();
            for i in 0..200 {
                for j in 0..200 {
                    pts.push([
                        (i as f64 + rng.unit()) * 0.01,
                        (j as f64 + rng.unit()) * 0.01,
                        z + rng.gauss(0.002),
                    ]);
                }
            }
            pts
        };
        let reference = plane(0.0);
        let compared = plane(0.030);
        let cores: Vec<Vec3> = (0..=32)
            .flat_map(|i| {
                (0..=32).map(move |j| [0.2 + i as f64 * 0.05, 0.2 + j as f64 * 0.05, 0.0])
            })
            .collect();
        let p = M3c2Params::default();
        let out = m3c2_cores(&cores, &compared, &reference, [1.0, 1.0], &p);
        assert!((median(out.iter().map(|c| c.d).collect()) - 0.030).abs() < 0.0003);
        assert!(out.iter().all(|c| c.normal[2] > 0.99));
        let lod = median(out.iter().map(|c| c.lod).collect());
        assert!((0.0004..=0.0009).contains(&lod), "{lod}");
        assert!(out.iter().all(Core::significant));

        let p5 = M3c2Params {
            registration_error: 0.005,
            ..p
        };
        let out5 = m3c2_cores(&cores, &compared, &reference, [1.0, 1.0], &p5);
        for (a, b) in out.iter().zip(&out5) {
            let delta = b.lod as f64 - a.lod as f64;
            assert!((delta - 0.005).abs() < 1e-9, "{delta}");
        }
    }

    #[test]
    fn walls_read_outward_positive() {
        let mut rng = Rng(0x2545_F491_4F6C_DD1D);
        let mut walls = |x0: f64, x1: f64| {
            let mut pts = Vec::new();
            for x in [x0, x1] {
                for i in 0..=300 {
                    for j in 0..=200 {
                        pts.push([x + rng.gauss(0.001), i as f64 * 0.01, j as f64 * 0.01]);
                    }
                }
            }
            pts
        };
        let reference = walls(0.0, 4.0);
        let compared = walls(-0.03, 4.03);
        let cores: Vec<Vec3> = [0.0, 4.0]
            .into_iter()
            .flat_map(|x| {
                (0..9).flat_map(move |i| {
                    (0..5).map(move |j| [x, 0.5 + i as f64 * 0.25, 0.5 + j as f64 * 0.25])
                })
            })
            .collect();
        let out = m3c2_cores(
            &cores,
            &compared,
            &reference,
            [2.0, 1.5],
            &M3c2Params::default(),
        );
        let finite: Vec<_> = out.iter().filter(|c| c.d.is_finite()).collect();
        assert_eq!(finite.len(), cores.len());
        for c in finite {
            assert!((c.d - 0.03).abs() < 0.001, "{:?}", c);
        }
        for c in out.iter().filter(|c| c.position[0] == 0.0) {
            assert!(c.normal[0] < -0.99, "{:?}", c.normal);
        }
    }
}
