//! Cloud-to-cloud distance: nearest reference point, signed by its normal.

use crate::grid::{build_grid, nearest};
use rayon::prelude::*;

pub type Vec3 = [f64; 3];

/// +Z when |n_z| >= 0.5, else horizontally away from `axis` (x, y)
/// through `q`; a zero horizontal dot keeps `n`.
pub fn orient(n: Vec3, q: Vec3, axis: [f64; 2]) -> Vec3 {
    let flip = if n[2].abs() >= 0.5 {
        n[2] < 0.0
    } else {
        n[0] * (q[0] - axis[0]) + n[1] * (q[1] - axis[1]) < 0.0
    };
    if flip {
        n.map(|v| -v)
    } else {
        n
    }
}

/// Per compared point: |p − q| to the nearest reference point within
/// `cutoff` (ties: lower index), negated when n_q · (p − q) < 0 with
/// n_q = orient(normals[q], q, axis); NaN with none. One frame throughout;
/// rayon over `compared`.
pub fn distances(
    compared: &[Vec3],
    reference: &[Vec3],
    normals: Option<&[Vec3]>,
    axis: [f64; 2],
    cutoff: f64,
) -> Vec<f32> {
    let grid = build_grid(reference, cutoff);
    compared
        .par_iter()
        .map(|&p| {
            let Some(j) = nearest(&grid, cutoff, reference, p, cutoff) else {
                return f32::NAN;
            };
            let q = reference[j];
            let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let negative = normals.is_some_and(|n| {
                let n = orient(n[j], q, axis);
                n[0] * d[0] + n[1] * d[1] + n[2] * d[2] < 0.0
            });
            (if negative { -len } else { len }) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orient_follows_the_m3c2_rule() {
        let q = [0.0; 3];
        let a = [0.0; 2];
        assert_eq!(orient([0.0, 0.0, -1.0], q, a), [0.0, 0.0, 1.0]);
        assert_eq!(orient([0.6, 0.0, 0.8], q, a), [0.6, 0.0, 0.8]);
        assert_eq!(orient([0.866, 0.0, -0.5], q, a), [-0.866, 0.0, 0.5]);
        assert_eq!(orient([1.0, 0.0, 0.0], q, [5.0, 0.0]), [-1.0, 0.0, 0.0]);
        assert_eq!(
            orient([-1.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 0.0]),
            [1.0, 0.0, 0.0]
        );
        assert_eq!(
            orient([1.0, 0.0, 0.0], [5.0, 0.0, 0.0], [5.0, 0.0]),
            [1.0, 0.0, 0.0]
        );
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn unit(&mut self) -> f64 {
            ((self.next() >> 11) % 1025) as f64 / 1024.0
        }
        fn point(&mut self) -> Vec3 {
            [self.unit(), self.unit(), self.unit()]
        }
        fn normal(&mut self) -> Vec3 {
            loop {
                let v = [
                    self.unit() * 2.0 - 1.0,
                    self.unit() * 2.0 - 1.0,
                    self.unit() * 2.0 - 1.0,
                ];
                let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                if l > 0.1 && l <= 1.0 {
                    return v.map(|c| c / l);
                }
            }
        }
    }

    #[test]
    fn distances_match_brute_force_with_ties() {
        let mut r = Rng(0x9e37_79b9_7f4a_7c15);
        let mut reference: Vec<Vec3> = (0..3000).map(|_| r.point()).collect();
        for _ in 0..300 {
            let i = (r.next() % 3000) as usize;
            reference.push(reference[i]);
        }
        let normals: Vec<Vec3> = reference.iter().map(|_| r.normal()).collect();
        let compared: Vec<Vec3> = (0..3000).map(|_| r.point()).collect();
        let (axis, cutoff) = ([0.5, 0.5], 0.05);
        let brute = |signed: bool| -> Vec<f32> {
            compared
                .iter()
                .map(|&p| {
                    let mut best: Option<(f64, usize)> = None;
                    for (j, q) in reference.iter().enumerate() {
                        let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
                        let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                        if d2 <= cutoff * cutoff && best.is_none_or(|(b, _)| d2 < b) {
                            best = Some((d2, j));
                        }
                    }
                    let Some((d2, j)) = best else { return f32::NAN };
                    let q = reference[j];
                    let n = orient(normals[j], q, axis);
                    let dot = n[0] * (p[0] - q[0]) + n[1] * (p[1] - q[1]) + n[2] * (p[2] - q[2]);
                    (if signed && dot < 0.0 {
                        -d2.sqrt()
                    } else {
                        d2.sqrt()
                    }) as f32
                })
                .collect()
        };
        let got = distances(&compared, &reference, Some(&normals), axis, cutoff);
        let want = brute(true);
        assert!(want.iter().any(|v| v.is_nan()) && want.iter().any(|v| *v < 0.0));
        for (g, w) in got.iter().zip(&want) {
            assert_eq!(g.to_bits(), w.to_bits());
        }
        let got = distances(&compared, &reference, None, axis, cutoff);
        let want = brute(false);
        for (g, w) in got.iter().zip(&want) {
            assert!(g.is_nan() || *g >= 0.0);
            assert_eq!(g.to_bits(), w.to_bits());
        }
    }

    #[test]
    fn beyond_the_cutoff_is_nan() {
        let reference = [[0.0; 3]];
        let d = |x: f64| distances(&[[x, 0.0, 0.0]], &reference, None, [0.0; 2], 0.1)[0];
        assert!(d(0.11).is_nan());
        assert_eq!(d(0.1), 0.1);
    }
}
