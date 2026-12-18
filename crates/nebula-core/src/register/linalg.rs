//! Small dense linear algebra for the registration solves: a symmetric
//! eigen-solver, Cholesky, and the 4x4 similarity matrices (column-major,
//! `m[column][row]`, as `ExportCloud::local_to_world`).

use super::Vec3;

/// SplitMix64, the bootstrap's generator (`register::PRNG`).
pub(crate) struct SplitMix64(pub(crate) u64);

impl SplitMix64 {
    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// Eigen-decomposition of the symmetric `n x n` row-major `a` by cyclic Jacobi.
/// Eigenvalues ascend; eigenvector `k` is `vectors[k * n..(k + 1) * n]`.
pub(crate) fn sym_eigen(a: &[f64], n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut m = a.to_vec();
    let mut v = vec![0.0; n * n];
    for i in 0..n {
        v[i * n + i] = 1.0;
    }
    let fro: f64 = m.iter().map(|x| x * x).sum();
    for _ in 0..100 {
        let mut off = 0.0;
        for p in 0..n {
            for q in p + 1..n {
                off += m[p * n + q] * m[p * n + q];
            }
        }
        if off <= 1e-30 * fro {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let apq = m[p * n + q];
                if apq == 0.0 {
                    continue;
                }
                let theta = (m[q * n + q] - m[p * n + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                // A <- Jᵀ A J, V <- V J with J = [[c, s], [-s, c]] on (p, q).
                for k in 0..n {
                    let (kp, kq) = (m[k * n + p], m[k * n + q]);
                    m[k * n + p] = c * kp - s * kq;
                    m[k * n + q] = s * kp + c * kq;
                    let (vp, vq) = (v[k * n + p], v[k * n + q]);
                    v[k * n + p] = c * vp - s * vq;
                    v[k * n + q] = s * vp + c * vq;
                }
                for k in 0..n {
                    let (pk, qk) = (m[p * n + k], m[q * n + k]);
                    m[p * n + k] = c * pk - s * qk;
                    m[q * n + k] = s * pk + c * qk;
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| m[i * n + i].total_cmp(&m[j * n + j]));
    let values = order.iter().map(|&i| m[i * n + i]).collect();
    let mut vectors = vec![0.0; n * n];
    for (k, &i) in order.iter().enumerate() {
        for r in 0..n {
            vectors[k * n + r] = v[r * n + i];
        }
    }
    (values, vectors)
}

/// Solves `A x = b` for the symmetric row-major `a`; `None` unless `a` is
/// positive definite (a pivot at or below 1e-12 of its own diagonal fails).
pub(crate) fn cholesky_solve(a: &[f64], b: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut l = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            let s = a[i * n + j] - (0..j).map(|k| l[i * n + k] * l[j * n + k]).sum::<f64>();
            if i == j {
                let positive = s > 1e-12 * a[i * n + i];
                if !positive {
                    return None;
                }
                l[i * n + i] = s.sqrt();
            } else {
                l[i * n + j] = s / l[j * n + j];
            }
        }
    }
    let mut x = vec![0.0; n];
    for i in 0..n {
        let s: f64 = (0..i).map(|k| l[i * n + k] * x[k]).sum();
        x[i] = (b[i] - s) / l[i * n + i];
    }
    for i in (0..n).rev() {
        let s: f64 = (i + 1..n).map(|k| l[k * n + i] * x[k]).sum();
        x[i] = (x[i] - s) / l[i * n + i];
    }
    Some(x)
}

/// `m · (p, 1)` for a column-major 4x4 with a fixed last row.
pub(crate) fn transform_point(m: &[[f64; 4]; 4], p: Vec3) -> Vec3 {
    std::array::from_fn(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
}

/// Inverse of a similarity matrix `s·R | t`: `(1/s²)(sR)ᵀ`, then `-(that)·t`.
pub(crate) fn invert_similarity(m: &[[f64; 4]; 4]) -> [[f64; 4]; 4] {
    let s2 = m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[0][2] * m[0][2];
    let mut out = [
        [0.0, 0.0, 0.0, 0.0],
        [0.0; 4],
        [0.0; 4],
        [0.0, 0.0, 0.0, 1.0],
    ];
    for (c, col) in out.iter_mut().take(3).enumerate() {
        for (r, x) in col.iter_mut().take(3).enumerate() {
            *x = m[r][c] / s2;
        }
    }
    let t = [m[3][0], m[3][1], m[3][2]];
    let inv_t: Vec3 =
        std::array::from_fn(|r| -(out[0][r] * t[0] + out[1][r] * t[1] + out[2][r] * t[2]));
    out[3] = [inv_t[0], inv_t[1], inv_t[2], 1.0];
    out
}

/// Rotation matrix (row-major) of the unit quaternion `q = (x, y, z, w)`.
pub(crate) fn quat_matrix(q: [f64; 4]) -> [[f64; 3]; 3] {
    let [x, y, z, w] = q;
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

/// Hamilton product `a * b` of `(x, y, z, w)` quaternions: `R(a*b) = R(a)·R(b)`.
pub(crate) fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// `R · v` for a row-major 3x3.
pub(crate) fn mat_vec(r: &[[f64; 3]; 3], v: Vec3) -> Vec3 {
    r.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `MᵀM + I` for the fixed 7x7 `M[i][j] = sin(0.7 (7i + j + 1))`.
    fn spd7() -> Vec<f64> {
        let m: Vec<f64> = (0..49).map(|k| (0.7 * (k + 1) as f64).sin()).collect();
        let mut a = vec![0.0; 49];
        for i in 0..7 {
            for j in 0..7 {
                a[i * 7 + j] = (0..7).map(|k| m[k * 7 + i] * m[k * 7 + j]).sum::<f64>()
                    + if i == j { 1.0 } else { 0.0 };
            }
        }
        a
    }

    #[test]
    fn sym_eigen_matches_known_spectrum() {
        let r = quat_matrix({
            let (h, n) = (0.4_f64, (1.0_f64 + 4.0 + 9.0).sqrt());
            [h.sin() / n, 2.0 * h.sin() / n, 3.0 * h.sin() / n, h.cos()]
        });
        let d = [3.0, 1.0, 2.0];
        let mut a = vec![0.0; 9];
        for i in 0..3 {
            for j in 0..3 {
                a[i * 3 + j] = (0..3).map(|k| r[i][k] * d[k] * r[j][k]).sum();
            }
        }
        let (vals, vecs) = sym_eigen(&a, 3);
        for (got, want) in vals.iter().zip([1.0, 2.0, 3.0]) {
            assert!((got - want).abs() < 1e-12, "{vals:?}");
        }
        for k in 0..3 {
            for i in 0..3 {
                let av: f64 = (0..3).map(|j| a[i * 3 + j] * vecs[k * 3 + j]).sum();
                assert!((av - vals[k] * vecs[k * 3 + i]).abs() < 1e-12);
            }
        }

        let a = spd7();
        let (vals, vecs) = sym_eigen(&a, 7);
        assert!(vals.windows(2).all(|w| w[0] <= w[1]));
        for i in 0..7 {
            for j in 0..7 {
                let rebuilt: f64 = (0..7)
                    .map(|k| vecs[k * 7 + i] * vals[k] * vecs[k * 7 + j])
                    .sum();
                assert!((rebuilt - a[i * 7 + j]).abs() < 1e-10);
            }
        }
    }

    #[test]
    fn splitmix64_matches_reference() {
        let mut rng = SplitMix64(0);
        let got = [rng.next_u64(), rng.next_u64(), rng.next_u64()];
        assert_eq!(
            got,
            [
                0xE220_A839_7B1D_CDAF,
                0x6E78_9E6A_A1B9_65F4,
                0x06C4_5D18_8009_454F
            ]
        );
    }

    #[test]
    fn cholesky_solves_and_refuses_singular() {
        let a = spd7();
        let b: Vec<f64> = (0..7).map(|i| (i as f64 - 3.0) * 0.5).collect();
        let x = cholesky_solve(&a, &b, 7).expect("positive definite");
        for i in 0..7 {
            let ax: f64 = (0..7).map(|j| a[i * 7 + j] * x[j]).sum();
            assert!((ax - b[i]).abs() < 1e-10);
        }
        let rank1 = [1.0, 2.0, 3.0, 2.0, 4.0, 6.0, 3.0, 6.0, 9.0];
        assert!(cholesky_solve(&rank1, &[1.0, 1.0, 1.0], 3).is_none());
    }
}
