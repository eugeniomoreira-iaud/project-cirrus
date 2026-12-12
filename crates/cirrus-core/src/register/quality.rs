//! Scores of a registration result: the truncated RMS `S`, RMSE and overlap at
//! the final threshold, the pair errors and the signed residual histogram.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::align::ResidualField;
use super::pairs::Pair;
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
    let pair_errors: Vec<f64> = pairs
        .iter()
        .map(|p| {
            let t = transform.apply(p.moving);
            (0..3)
                .map(|k| (t[k] - p.target[k]).powi(2))
                .sum::<f64>()
                .sqrt()
        })
        .collect();
    let pair_rmse =
        (pair_errors.iter().map(|e| e * e).sum::<f64>() / pair_errors.len().max(1) as f64).sqrt();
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
