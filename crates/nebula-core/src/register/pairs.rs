//! The point-pair solve: Horn rigid fit, Umeyama scale, keep-vertical yaw.

use super::linalg::{mat_vec, quat_matrix, sym_eigen};
use super::{Similarity, Vec3};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// One picked pair, in world coordinates with the moving cloud at its current
/// transform. Each sigma is half the drawn spacing of its pick.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pair {
    pub moving: Vec3,
    pub target: Vec3,
    pub sigma_moving: f64,
    pub sigma_target: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PairOptions {
    /// Rotate about world Z only.
    pub keep_vertical: bool,
    pub estimate_scale: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairSolve {
    pub transform: Similarity,
    /// `|T(m_j) - r_j|` per pair.
    pub errors: Vec<f64>,
    pub rmse: f64,
    pub flagged: Vec<bool>,
    /// Angle between the full solve's rotated Z and world Z, whatever the options.
    pub implied_tilt_deg: f64,
    /// Scale of the full similarity solve, whatever the options.
    pub implied_scale: f64,
}

/// Solves the pairs for `w' = s·R·w + t` on the moving world points.
///
/// Refuses fewer than 3 pairs, a non-finite point, pairs on (almost) one
/// line, and a scale that is not above 0. From 4 pairs on, an error above 3
/// times the median and above twice the pick precision is flagged.
pub fn solve_pairs(pairs: &[Pair], options: PairOptions) -> Result<PairSolve> {
    let invalid = |msg: String| Err(Error::Invalid(msg));
    let n = pairs.len();
    if n < 3 {
        return invalid("Pick at least 3 pairs.".into());
    }
    if let Some(j) = pairs
        .iter()
        .position(|p| !p.moving.iter().chain(&p.target).all(|c| c.is_finite()))
    {
        return invalid(format!("Pair {} is not a finite point.", j + 1));
    }
    let (m_mean, m) = centred(pairs.iter().map(|p| p.moving));
    let (r_mean, r) = centred(pairs.iter().map(|p| p.target));
    if almost_collinear(&m) || almost_collinear(&r) {
        return invalid("Pairs lie almost on one line. Add a pair off that line.".into());
    }

    let full = horn(&m, &r);
    let implied_scale = umeyama_scale(full, &m, &r);
    let z = quat_matrix(full);
    let implied_tilt_deg = z[0][2].hypot(z[1][2]).atan2(z[2][2]).to_degrees();

    let rotation = if options.keep_vertical {
        yaw(&m, &r)
    } else {
        full
    };
    let scale = if options.estimate_scale {
        umeyama_scale(rotation, &m, &r)
    } else {
        1.0
    };
    check_scale(scale)?;
    let rotated = mat_vec(&quat_matrix(rotation), m_mean);
    let transform = Similarity {
        rotation,
        translation: std::array::from_fn(|k| r_mean[k] - scale * rotated[k]),
        scale,
    };

    let errors = pair_errors(&transform, pairs);
    let rmse = rms(&errors);
    let flagged = if n >= 4 {
        let mut sorted = errors.clone();
        sorted.sort_by(f64::total_cmp);
        let median = (sorted[(n - 1) / 2] + sorted[n / 2]) / 2.0;
        errors
            .iter()
            .zip(pairs)
            .map(|(&e, p)| e > 3.0 * median && e > 2.0 * precision(p))
            .collect()
    } else {
        vec![false; n]
    };
    Ok(PairSolve {
        transform,
        errors,
        rmse,
        flagged,
        implied_tilt_deg,
        implied_scale,
    })
}

/// Refuses a scale that is not finite and above 0: the yaw-only fit goes
/// negative when wrong pairs swap heights, and a stored setup can carry one.
pub(super) fn check_scale(scale: f64) -> Result<()> {
    if scale.is_finite() && scale > 0.0 {
        return Ok(());
    }
    Err(Error::Invalid(
        "The pairs give a negative scale. Check the pairs.".into(),
    ))
}

/// `|T(m_j) - r_j|` per pair.
pub(super) fn pair_errors(transform: &Similarity, pairs: &[Pair]) -> Vec<f64> {
    pairs
        .iter()
        .map(|p| {
            let t = transform.apply(p.moving);
            (0..3)
                .map(|k| (t[k] - p.target[k]).powi(2))
                .sum::<f64>()
                .sqrt()
        })
        .collect()
}

/// Root mean square; 0 for no values.
pub(super) fn rms(values: &[f64]) -> f64 {
    (values.iter().map(|v| v * v).sum::<f64>() / values.len().max(1) as f64).sqrt()
}

/// Pick precision `p_j`, floored at 0.1 mm so a zero sigma cannot make a
/// perfect fit look like an outlier.
pub(super) fn precision(p: &Pair) -> f64 {
    p.sigma_moving.hypot(p.sigma_target).max(1e-4)
}

fn centred(points: impl Iterator<Item = Vec3> + Clone) -> (Vec3, Vec<Vec3>) {
    let n = points.clone().count() as f64;
    let sum = points
        .clone()
        .fold([0.0; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
    let mean = sum.map(|x| x / n);
    let out = points
        .map(|p| [p[0] - mean[0], p[1] - mean[1], p[2] - mean[2]])
        .collect();
    (mean, out)
}

/// Middle over largest singular value of the centred points below 0.05, tested
/// on the covariance eigenvalues (squared, so a tiny negative rounding of the
/// middle one cannot slip through as NaN).
fn almost_collinear(c: &[Vec3]) -> bool {
    let mut cov = [0.0; 9];
    for p in c {
        for (i, row) in cov.chunks_mut(3).enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x += p[i] * p[j];
            }
        }
    }
    let (l, _) = sym_eigen(&cov, 3);
    l[2] <= 0.0 || l[1] < 0.05 * 0.05 * l[2]
}

/// Horn's rotation (unit quaternion `xyzw`, `w >= 0`) taking the centred `m`
/// onto the centred `r` in the least-squares sense.
fn horn(m: &[Vec3], r: &[Vec3]) -> [f64; 4] {
    let mut s = [[0.0; 3]; 3];
    for (p, q) in m.iter().zip(r) {
        for (a, row) in s.iter_mut().enumerate() {
            for (b, x) in row.iter_mut().enumerate() {
                *x += p[a] * q[b];
            }
        }
    }
    let [[sxx, sxy, sxz], [syx, syy, syz], [szx, szy, szz]] = s;
    #[rustfmt::skip]
    let n = [
        sxx + syy + szz, syz - szy,        szx - sxz,        sxy - syx,
        syz - szy,       sxx - syy - szz,  sxy + syx,        szx + sxz,
        szx - sxz,       sxy + syx,        -sxx + syy - szz, syz + szy,
        sxy - syx,       szx + sxz,        syz + szy,        -sxx - syy + szz,
    ];
    let (_, v) = sym_eigen(&n, 4);
    let sign = if v[12] < 0.0 { -1.0 } else { 1.0 };
    [v[13] * sign, v[14] * sign, v[15] * sign, v[12] * sign]
}

/// Rotation about Z only: 2D Procrustes on the centred XY.
fn yaw(m: &[Vec3], r: &[Vec3]) -> [f64; 4] {
    let (mut sin, mut cos) = (0.0, 0.0);
    for (a, b) in m.iter().zip(r) {
        sin += a[0] * b[1] - a[1] * b[0];
        cos += a[0] * b[0] + a[1] * b[1];
    }
    let (s, c) = (f64::atan2(sin, cos) / 2.0).sin_cos();
    [0.0, 0.0, s, c]
}

/// Umeyama: `s = sum r·(R m) / sum |m|²` over the centred points.
fn umeyama_scale(rotation: [f64; 4], m: &[Vec3], r: &[Vec3]) -> f64 {
    let rot = quat_matrix(rotation);
    let (mut num, mut den) = (0.0, 0.0);
    for (a, b) in m.iter().zip(r) {
        let ra = mat_vec(&rot, *a);
        num += b[0] * ra[0] + b[1] * ra[1] + b[2] * ra[2];
        den += a[0] * a[0] + a[1] * a[1] + a[2] * a[2];
    }
    num / den
}

#[cfg(test)]
mod tests {
    use super::super::linalg::{mat_vec, quat_matrix};
    use super::*;
    use crate::Error;

    const PTS: [Vec3; 5] = [
        [0.0, 0.0, 0.0],
        [4.0, 0.0, 1.0],
        [0.0, 3.0, 2.0],
        [-2.0, -1.0, 5.0],
        [3.0, 4.0, -1.0],
    ];

    fn quat(axis: Vec3, angle: f64) -> [f64; 4] {
        let n = axis.iter().map(|x| x * x).sum::<f64>().sqrt();
        let (s, c) = (angle / 2.0).sin_cos();
        [axis[0] * s / n, axis[1] * s / n, axis[2] * s / n, c]
    }

    fn truth(scale: f64) -> Similarity {
        let v: Vec3 = [0.3, -0.2, 1.1];
        let angle = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        Similarity {
            rotation: quat(v, angle),
            translation: [5.0, -3.0, 2.0],
            scale,
        }
    }

    fn pairs(t: &Similarity, offset: Vec3) -> Vec<Pair> {
        pairs_of(&PTS, t, offset)
    }

    fn pairs_of(points: &[Vec3], t: &Similarity, offset: Vec3) -> Vec<Pair> {
        points
            .iter()
            .map(|&m| {
                let r = t.apply(m);
                Pair {
                    moving: std::array::from_fn(|k| m[k] + offset[k]),
                    target: std::array::from_fn(|k| r[k] + offset[k]),
                    sigma_moving: 0.002,
                    sigma_target: 0.002,
                }
            })
            .collect()
    }

    fn assert_matches(got: &Similarity, want: &Similarity, tol: f64) {
        for p in [[1.0, 2.0, 3.0], [-6.0, 0.5, 8.0], [10.0, -7.0, -2.0]] {
            let (a, b) = (got.apply(p), want.apply(p));
            assert!(
                a.iter().zip(b).all(|(x, y)| (x - y).abs() < tol),
                "{a:?} {b:?}"
            );
        }
    }

    fn refusal(pairs: &[Pair]) -> String {
        match solve_pairs(pairs, PairOptions::default()) {
            Err(Error::Invalid(msg)) => msg,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn pairs_recover_rigid_exactly() {
        let t = truth(1.0);
        let solve = solve_pairs(&pairs(&t, [0.0; 3]), PairOptions::default()).unwrap();
        assert_matches(&solve.transform, &t, 1e-9);
        assert!(solve.rmse < 1e-9);
        assert!((solve.implied_scale - 1.0).abs() < 1e-9);
        assert_eq!(solve.transform.scale, 1.0);
    }

    #[test]
    fn pairs_recover_similarity_exactly() {
        let t = truth(1.0132);
        let options = PairOptions {
            estimate_scale: true,
            ..Default::default()
        };
        let solve = solve_pairs(&pairs(&t, [0.0; 3]), options).unwrap();
        assert!((solve.transform.scale - 1.0132).abs() < 1e-9);
        assert_matches(&solve.transform, &t, 1e-9);
    }

    #[test]
    fn keep_vertical_recovers_yaw_only() {
        let options = PairOptions {
            keep_vertical: true,
            ..Default::default()
        };
        let yaw = Similarity {
            rotation: quat([0.0, 0.0, 1.0], 0.7),
            translation: [5.0, -3.0, 2.0],
            scale: 1.0,
        };
        let solve = solve_pairs(&pairs(&yaw, [0.0; 3]), options).unwrap();
        assert_matches(&solve.transform, &yaw, 1e-9);
        assert!(solve.implied_tilt_deg < 1e-6);

        let tilt = Similarity {
            rotation: quat([1.0, 0.0, 0.0], 0.5_f64.to_radians()),
            ..Similarity::IDENTITY
        };
        let solve = solve_pairs(&pairs(&yaw.then(&tilt), [0.0; 3]), options).unwrap();
        let z = mat_vec(&quat_matrix(solve.transform.rotation), [0.0, 0.0, 1.0]);
        assert!(z
            .iter()
            .zip([0.0, 0.0, 1.0])
            .all(|(a, b)| (a - b).abs() < 1e-12));
        assert!(
            (solve.implied_tilt_deg - 0.5).abs() < 1e-6,
            "{}",
            solve.implied_tilt_deg
        );
    }

    #[test]
    fn implied_scale_reported_when_scale_off() {
        let solve = solve_pairs(&pairs(&truth(1.02), [0.0; 3]), PairOptions::default()).unwrap();
        assert_eq!(solve.transform.scale, 1.0);
        assert!((solve.implied_scale - 1.02).abs() < 1e-9);
    }

    #[test]
    fn refusals_name_the_reason() {
        let all = pairs(&truth(1.0), [0.0; 3]);
        assert_eq!(refusal(&all[..2]), "Pick at least 3 pairs.");

        let line: Vec<Pair> = (0..4)
            .map(|i| {
                let p = [i as f64, if i % 2 == 0 { 1e-4 } else { -1e-4 }, 0.0];
                Pair {
                    moving: p,
                    target: p,
                    sigma_moving: 0.002,
                    sigma_target: 0.002,
                }
            })
            .collect();
        assert_eq!(
            refusal(&line),
            "Pairs lie almost on one line. Add a pair off that line."
        );

        let mut bad = all.clone();
        bad[1].target[2] = f64::NAN;
        assert_eq!(refusal(&bad), "Pair 2 is not a finite point.");
    }

    #[test]
    fn swapped_heights_give_a_refused_scale() {
        // The yaw-only scale sums the height products: pairs that swap the
        // heights over a narrow footprint make it negative.
        let pair = |moving: Vec3, target: Vec3| Pair {
            moving,
            target,
            sigma_moving: 0.002,
            sigma_target: 0.002,
        };
        let swapped = [
            pair([0.0, 0.0, 0.0], [0.0, 0.0, 10.0]),
            pair([1.0, 0.0, 5.0], [1.0, 0.0, 5.0]),
            pair([0.0, 1.0, 10.0], [0.0, 1.0, 0.0]),
        ];
        let options = PairOptions {
            keep_vertical: true,
            estimate_scale: true,
        };
        match solve_pairs(&swapped, options) {
            Err(Error::Invalid(msg)) => {
                assert_eq!(msg, "The pairs give a negative scale. Check the pairs.")
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn large_world_coordinates_keep_precision() {
        let solve = solve_pairs(
            &pairs(&truth(1.0), [1e6, 2e6, 50.0]),
            PairOptions::default(),
        )
        .unwrap();
        assert!(solve.errors.iter().all(|&e| e < 1e-6), "{:?}", solve.errors);
    }

    #[test]
    fn outlier_pair_is_flagged() {
        // The outlier sits near the centroid: a least-squares fit smears an
        // outlier with rotational leverage over its neighbours, and the
        // 3x-median rule only catches one the fit cannot absorb.
        let points = [
            [3.0, 0.0, 0.0],
            [-3.0, 0.0, 0.0],
            [0.0, 3.0, 1.0],
            [0.0, -3.0, -1.0],
            [0.1, 0.1, 0.0],
        ];
        let mut all = pairs_of(&points, &truth(1.0), [0.0; 3]);
        all[4].target[0] += 0.5;
        let solve = solve_pairs(&all, PairOptions::default()).unwrap();
        assert_eq!(
            solve.flagged,
            [false, false, false, false, true],
            "{:?}",
            solve.errors
        );

        all.truncate(3);
        all[2].target[0] += 0.5;
        let solve = solve_pairs(&all, PairOptions::default()).unwrap();
        assert_eq!(solve.flagged, [false; 3]);
    }
}
