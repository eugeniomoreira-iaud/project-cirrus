//! Scores of a registration result: the truncated RMS `S`, RMSE and overlap at
//! the final threshold, the pair errors and the signed residual histogram.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::align::ResidualField;
use super::linalg::sym_eigen;
use super::pairs::{pair_errors, rms, Pair};
use super::{Similarity, Vec3};

/// Bins of a histogram over `±half_width`.
const BINS: usize = 61;

/// Signed residuals over `±half_width`: `BINS` bins `[low, high)`, the last
/// one closed, with the counts outside beside them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Histogram {
    pub half_width: f64,
    pub bins: Vec<u64>,
    pub under: u64,
    pub over: u64,
    /// Of `|r|`, nearest rank.
    pub median_abs: f64,
    pub p95_abs: f64,
}

/// How well a transform fits, on the evaluation set `E` and the pairs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quality {
    /// `S = √(mean over E of min(r², d_eval²))`; a point with no planar
    /// target within `d_eval` counts `d_eval`.
    pub score: f64,
    /// Of the signed point-to-plane residuals within `d_final`.
    pub rmse: f64,
    /// `E` points with a planar target within `d_final`, over all of `E`.
    pub overlap: f64,
    pub correspondences: u64,
    /// `√(mean |T(m_j) − r_j|²)`.
    pub pair_rmse: f64,
    pub pair_errors: Vec<f64>,
    pub histogram: Histogram,
}

/// A world direction the geometry holds weakly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    AlongX,
    AlongY,
    AlongZ,
    AboutX,
    AboutY,
    AboutZ,
}

impl Direction {
    /// Of the unknowns `[ωx, ωy, ωz, τx, τy, τz]`.
    fn of_unknown(i: usize) -> Direction {
        [
            Direction::AboutX,
            Direction::AboutY,
            Direction::AboutZ,
            Direction::AlongX,
            Direction::AlongY,
            Direction::AlongZ,
        ][i]
    }

    pub fn warning(self) -> String {
        let (axis, along) = match self {
            Direction::AlongX => ('X', true),
            Direction::AlongY => ('Y', true),
            Direction::AlongZ => ('Z', true),
            Direction::AboutX => ('X', false),
            Direction::AboutY => ('Y', false),
            Direction::AboutZ => ('Z', false),
        };
        if along {
            format!("Weakly constrained along {axis} (long flat wall). Add a region with another wall or a pair along {axis}.")
        } else {
            format!("Weakly constrained in rotation about {axis}. Add a region with another wall or a pair far from the others.")
        }
    }
}

/// The scale estimate against the pair scale, from the run that estimated it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScaleReport {
    pub pair_scale: f64,
    /// Scale of the scaled run, whether or not it was offered.
    pub estimate: f64,
    /// `s · σ_log s`, from the bootstrap of the scaled run.
    pub sigma: f64,
    /// Relative: `|estimate / pair_scale − 1| ≤ bound`.
    pub bound: f64,
    /// The last step was cut at the bound.
    pub bound_hit: bool,
    /// `|estimate − pair_scale| > 2σ`.
    pub significant: bool,
    /// `S` of the scaled and of the fixed-scale run.
    pub score_scaled: f64,
    pub score_fixed: f64,
}

/// What the bootstrap and the degeneracy test say about the final estimate.
#[derive(Clone, Debug, Default)]
pub(crate) struct Uncertainty {
    pub sigma: [Option<f64>; 7],
    pub condition: f64,
    pub weak: Option<Direction>,
}

/// Condition number of the `free` rotation-translation block of the surface
/// normal matrix `a` (7x7, row-major), rotations per `radius` so every
/// unknown is in metres, and the weakest direction when it is above `limit`.
pub(super) fn degeneracy(
    a: &[f64; 49],
    free: &[usize],
    radius: f64,
    limit: f64,
) -> (f64, Option<Direction>) {
    let n = free.len();
    let unit = |i: usize| if i < 3 { radius } else { 1.0 };
    let mut block = vec![0.0; n * n];
    for (r, &i) in free.iter().enumerate() {
        for (c, &j) in free.iter().enumerate() {
            block[r * n + c] = a[i * 7 + j] / (unit(i) * unit(j));
        }
    }
    let (values, vectors) = sym_eigen(&block, n);
    let high = values[n - 1];
    let condition = high / values[0].max(1e-12 * high);
    let weak = (condition > limit).then(|| {
        let weakest = &vectors[..n];
        let k = (0..n).fold(0, |k, c| {
            if weakest[c].abs() > weakest[k].abs() {
                c
            } else {
                k
            }
        });
        Direction::of_unknown(free[k])
    });
    (condition, weak)
}

/// `residuals` binned over `±half_width`, with the percentiles of `|r|`.
fn histogram(residuals: &[f64], half_width: f64) -> Histogram {
    let mut bins = vec![0; BINS];
    let (mut under, mut over) = (0, 0);
    for &r in residuals {
        if r < -half_width {
            under += 1;
        } else if r > half_width {
            over += 1;
        } else {
            let bin = ((r + half_width) / (2.0 * half_width) * BINS as f64) as usize;
            bins[bin.min(BINS - 1)] += 1;
        }
    }
    let mut abs: Vec<f64> = residuals.iter().map(|r| r.abs()).collect();
    abs.sort_by(f64::total_cmp);
    let rank = |p: f64| {
        let rank = (p * abs.len() as f64).ceil() as usize;
        abs.get(rank.max(1) - 1).copied().unwrap_or(0.0)
    };
    Histogram {
        half_width,
        bins,
        under,
        over,
        median_abs: rank(0.5),
        p95_abs: rank(0.95),
    }
}

/// RMS residual at `before` and at `after` over the points of `e` that have a
/// surface within the cutoff at both, so unmatched points do not decide it.
pub(super) fn matched_rms(
    field: &ResidualField,
    e: &[Vec3],
    before: &Similarity,
    after: &Similarity,
) -> (f64, f64) {
    let both: Vec<(f64, f64)> = e
        .par_iter()
        .with_min_len(64)
        .filter_map(|&p| {
            let a = field.probe(before.apply(p))?.0;
            Some((a, field.probe(after.apply(p))?.0))
        })
        .collect();
    let n = both.len().max(1) as f64;
    let rms = |sum: f64| (sum / n).sqrt();
    (
        rms(both.iter().map(|r| r.0 * r.0).sum()),
        rms(both.iter().map(|r| r.1 * r.1).sum()),
    )
}

/// Scores `transform` (applied to the points of `e` and of the pairs'
/// moving picks) against the target planes of `field`; `d_final` is the
/// threshold of `rmse`, `overlap` and `correspondences`.
pub(crate) fn quality(
    field: &ResidualField,
    e: &[Vec3],
    transform: &Similarity,
    d_final: f64,
    pairs: &[Pair],
) -> Quality {
    let d_eval = field.cutoff();
    // Probed in parallel, summed in index order, so the scores do not depend
    // on the thread count.
    let probes: Vec<Option<(f64, f64)>> = e
        .par_iter()
        .with_min_len(64)
        .map(|&p| field.probe(transform.apply(p)))
        .collect();
    let mut residuals = Vec::new();
    let (mut squares, mut hit_squares, mut correspondences) = (0.0, 0.0, 0u64);
    for (r, distance) in probes.into_iter().flatten() {
        residuals.push(r);
        squares += r * r;
        if distance <= d_final {
            hit_squares += r * r;
            correspondences += 1;
        }
    }
    // A residual is at most the distance, so `min(r², d_eval²)` is `r²`.
    let misses = (e.len() - residuals.len()) as f64;
    let score = if e.is_empty() {
        d_eval
    } else {
        ((squares + misses * d_eval * d_eval) / e.len() as f64).sqrt()
    };
    let (rmse, overlap) = if correspondences == 0 {
        (0.0, 0.0)
    } else {
        (
            (hit_squares / correspondences as f64).sqrt(),
            correspondences as f64 / e.len() as f64,
        )
    };
    let pair_errors = pair_errors(transform, pairs);
    let pair_rmse = rms(&pair_errors);
    Quality {
        score,
        rmse,
        overlap,
        correspondences,
        pair_rmse,
        pair_errors,
        histogram: histogram(&residuals, d_eval),
    }
}

#[cfg(test)]
mod tests {
    use super::super::align::Planes;
    use super::*;

    /// Planar samples z = 0 on a 1 m square, pitch 0.01, normals up.
    fn floor(cutoff: f64) -> ResidualField {
        let points: Vec<Vec3> = (0..=100)
            .flat_map(|i| (0..=100).map(move |j| [i as f64 * 0.01, j as f64 * 0.01, 0.0]))
            .collect();
        let normals = vec![[0.0, 0.0, 1.0]; points.len()];
        ResidualField::new(Planes { points, normals }, cutoff)
    }

    #[test]
    fn score_truncates_and_counts_misses() {
        let field = floor(0.1);
        let e: Vec<Vec3> = [0.01, -0.03, 0.2, 0.5]
            .map(|z| [0.5, 0.5, z])
            .into_iter()
            .collect();
        let quality = quality(&field, &e, &Similarity::IDENTITY, 0.05, &[]);
        let want = ((1e-4 + 9e-4 + 0.01 + 0.01) / 4.0_f64).sqrt();
        assert!((quality.score - want).abs() < 1e-9, "{}", quality.score);
        assert_eq!(quality.correspondences, 2);
        assert_eq!(quality.overlap, 0.5);
        let want = ((1e-4 + 9e-4) / 2.0_f64).sqrt();
        assert!((quality.rmse - want).abs() < 1e-9, "{}", quality.rmse);
        // Signed residuals of the two hits.
        assert_eq!(quality.histogram.bins.iter().sum::<u64>(), 2);

        let pair = Pair {
            moving: [0.0; 3],
            target: [0.003, 0.004, 0.0],
            sigma_moving: 0.0,
            sigma_target: 0.0,
        };
        let quality = super::quality(&field, &e, &Similarity::IDENTITY, 0.05, &[pair]);
        assert!((quality.pair_errors[0] - 0.005).abs() < 1e-12);
        assert!((quality.pair_rmse - 0.005).abs() < 1e-12);

        let none = quality_of_nothing(&field);
        assert_eq!(none.score, 0.1);
        assert_eq!(
            (none.rmse, none.overlap, none.correspondences),
            (0.0, 0.0, 0)
        );
    }

    fn quality_of_nothing(field: &ResidualField) -> Quality {
        quality(field, &[], &Similarity::IDENTITY, 0.05, &[])
    }

    #[test]
    fn degeneracy_names_the_weakest_direction() {
        let mut a = [0.0; 49];
        for (i, d) in [4.0, 9.0, 16.0, 0.001, 1.0, 1.0].into_iter().enumerate() {
            a[i * 7 + i] = d;
        }
        // Rotation columns are per radius 2: the first three become 1, 2.25, 4.
        let (condition, weak) = degeneracy(&a, &[0, 1, 2, 3, 4, 5], 2.0, 1e3);
        assert!((condition - 4.0 / 0.001).abs() < 1e-6, "{condition}");
        assert_eq!(weak, Some(Direction::AlongX));
        assert_eq!(degeneracy(&a, &[0, 1, 2, 4, 5], 2.0, 1e3).1, None);
        let (condition, weak) = degeneracy(&a, &[0, 1, 2, 3], 2.0, 1e3);
        assert!(condition > 1e3 && weak == Some(Direction::AlongX));

        a[3 * 7 + 3] = 1.0;
        a[0] = 0.0;
        let (condition, weak) = degeneracy(&a, &[0, 1, 2, 3, 4, 5], 2.0, 1e3);
        assert_eq!(
            (condition, weak),
            (4.0 / (1e-12 * 4.0), Some(Direction::AboutX))
        );
        assert_eq!(
            Direction::AboutZ.warning(),
            "Weakly constrained in rotation about Z. Add a region with another wall or a pair far from the others."
        );
    }

    #[test]
    fn histogram_bins_and_percentiles() {
        let h = histogram(&[-0.1, 0.0, 0.0333, 0.1], 0.1);
        assert_eq!(h.bins.len(), 61);
        assert_eq!((h.under, h.over), (0, 0));
        for bin in [0, 30, 40, 60] {
            assert_eq!(h.bins[bin], 1, "{:?}", h.bins);
        }
        assert_eq!(h.bins.iter().sum::<u64>(), 4);
        assert_eq!(h.half_width, 0.1);
        assert_eq!(h.median_abs, 0.0333);
        assert_eq!(h.p95_abs, 0.1);

        let out = histogram(&[-0.2, 0.2, 0.05], 0.1);
        assert_eq!((out.under, out.over), (1, 1));
        assert_eq!(out.bins.iter().sum::<u64>(), 1);

        let empty = histogram(&[], 0.1);
        assert_eq!((empty.median_abs, empty.p95_abs), (0.0, 0.0));
    }
}
