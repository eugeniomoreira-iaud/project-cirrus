//! PCA normals for the converter's normals pass: the eigenvector of the
//! smallest eigenvalue of each point's 16-point neighbourhood, searched over
//! the chunk's own points plus a halo from the neighbouring chunks.

use rayon::prelude::*;

use crate::edits::filter::{grid_by, k_nearest};
use crate::register::linalg::sym_eigen;
use crate::register::Vec3;
use crate::Aabb;

/// Neighbourhood size, the point itself included.
pub(crate) const NORMAL_K: usize = 16;

/// Unoriented unit normal (smallest-eigenvalue vector of the covariance of
/// `near`), or `[0.0; 3]` for fewer than 3 points or zero spread.
pub(crate) fn pca_normal(near: &[Vec3]) -> [f32; 3] {
    if near.len() < 3 {
        return [0.0; 3];
    }
    let n = near.len() as f64;
    let mean = near
        .iter()
        .fold([0.0; 3], |m, p| [0, 1, 2].map(|a| m[a] + p[a] / n));
    let mut cov = [0.0; 9];
    for p in near {
        let d = [0, 1, 2].map(|a| p[a] - mean[a]);
        for (i, row) in cov.chunks_mut(3).enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x += d[i] * d[j];
            }
        }
    }
    let (values, vectors) = sym_eigen(&cov, 3);
    if values.iter().sum::<f64>() <= 1e-18 {
        return [0.0; 3];
    }
    [vectors[0] as f32, vectors[1] as f32, vectors[2] as f32]
}

/// Normals of `owned` (in order), searching `owned` and `halo` together.
/// Also returns the indices of owned points whose 16th neighbour is farther
/// than their distance to a face of `cell` plus the halo's extent beyond it
/// (the halo is too thin).
pub(crate) fn estimate(owned: &[Vec3], halo: &[Vec3], cell: &Aabb) -> (Vec<[f32; 3]>, Vec<usize>) {
    let split = owned.len();
    let len = split + halo.len();
    let position = |j: usize| if j < split { owned[j] } else { halo[j - split] };
    // The halo's reach past the cell: the farthest halo point outside it.
    let reach = halo
        .iter()
        .map(|p| {
            (0..3)
                .map(|a| (cell.min[a] - p[a]).max(p[a] - cell.max[a]).max(0.0))
                .fold(0.0, f64::max)
        })
        .fold(0.0, f64::max);
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for j in 0..len {
        for (a, v) in position(j).into_iter().enumerate() {
            low[a] = low[a].min(v);
            high[a] = high[a].max(v);
        }
    }
    let edge = (0..3).map(|a| high[a] - low[a]).fold(0.0, f64::max);
    let width = edge / (len as f64 / 4.0).cbrt();
    // A point alone, or all points equal, has no extent to cut into cells.
    let width = if width > 0.0 { width } else { 1.0 };
    let grid = grid_by(position, len, width);
    let found: Vec<([f32; 3], bool)> = (0..split)
        .into_par_iter()
        .with_min_len(64)
        .map(|i| {
            let p = owned[i];
            let others = k_nearest(position, len, &grid, width, i, NORMAL_K - 1);
            let near: Vec<Vec3> = std::iter::once(p)
                .chain(others.iter().map(|&(_, j)| position(j)))
                .collect();
            let far = if others.len() < NORMAL_K - 1 {
                f64::INFINITY
            } else {
                others[NORMAL_K - 2].0
            };
            let face = (0..3)
                .map(|a| (p[a] - cell.min[a]).min(cell.max[a] - p[a]))
                .fold(f64::INFINITY, f64::min);
            (pca_normal(&near), far > face + reach)
        })
        .collect();
    let short = found
        .iter()
        .enumerate()
        .filter(|(_, (_, s))| *s)
        .map(|(i, _)| i)
        .collect();
    (found.into_iter().map(|(n, _)| n).collect(), short)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: u64) -> impl FnMut() -> f64 {
        let mut state = seed;
        move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn dot(n: [f32; 3], v: [f64; 3]) -> f64 {
        (0..3).map(|a| n[a] as f64 * v[a]).sum()
    }

    fn unit(v: [f64; 3]) -> [f64; 3] {
        let l = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        v.map(|x| x / l)
    }

    fn plane_points() -> Vec<Vec3> {
        let mut r = lcg(1);
        (0..100)
            .map(|_| {
                let (x, y) = (r(), r());
                [x, y, 0.3 * x + 0.1 * y + (r() - 0.5) * 0.002]
            })
            .collect()
    }

    #[test]
    fn pca_normal_of_a_plane() {
        let n = pca_normal(&plane_points());
        assert!(dot(n, unit([-0.3, -0.1, 1.0])).abs() > 0.999, "{n:?}");
        assert_eq!(pca_normal(&[[0.0; 3], [1.0, 0.0, 0.0]]), [0.0; 3]);
        assert_eq!(pca_normal(&[[0.37, 0.11, 0.2]; 100]), [0.0; 3]);
    }

    #[test]
    fn pca_normal_of_an_edge() {
        let mut pts = Vec::new();
        for i in 0..=50 {
            for j in 0..=50 {
                let (a, b) = (i as f64 * 0.01, j as f64 * 0.01);
                pts.push([a, b, 0.0]); // floor, x >= 0
                pts.push([0.0, b, a]); // wall, z >= 0
            }
        }
        let cell = Aabb::new([-1.0; 3], [1.0; 3]);
        let (normals, _) = estimate(&pts, &[], &cell);
        for (p, n) in pts.iter().zip(&normals) {
            let len = dot(*n, [n[0] as f64, n[1] as f64, n[2] as f64]).sqrt();
            assert!(len == 0.0 || (len - 1.0).abs() < 1e-5, "{n:?}");
            if (p[1] - 0.25).abs() < 1e-9 && (p[0] - 0.1).abs() < 1e-9 && p[2] == 0.0 {
                assert!(dot(*n, [0.0, 0.0, 1.0]).abs() > 0.99, "floor {n:?}");
            }
            if (p[1] - 0.25).abs() < 1e-9 && (p[2] - 0.1).abs() < 1e-9 && p[0] == 0.0 {
                assert!(dot(*n, [1.0, 0.0, 0.0]).abs() > 0.99, "wall {n:?}");
            }
        }
    }

    #[test]
    fn normals_are_not_oriented() {
        let pts = plane_points();
        let cell = Aabb::new([-1.0; 3], [2.0; 3]);
        let (normals, _) = estimate(&pts, &[], &cell);
        let width = 0.1;
        let grid = grid_by(|j| pts[j], pts.len(), width);
        for (i, n) in normals.iter().enumerate() {
            let near: Vec<Vec3> = std::iter::once(pts[i])
                .chain(
                    k_nearest(|j| pts[j], pts.len(), &grid, width, i, NORMAL_K - 1)
                        .into_iter()
                        .map(|(_, j)| pts[j]),
                )
                .collect();
            assert_eq!(*n, pca_normal(&near));
        }
    }

    #[test]
    fn halo_matches_the_whole_cloud() {
        let mut r = lcg(7);
        let all: Vec<Vec3> = (0..20_000)
            .map(|_| [r() * 2.0 - 1.0, r() - 0.5, 0.0])
            .collect();
        let (left, right): (Vec<Vec3>, Vec<Vec3>) = all.iter().partition(|p| p[0] < 0.0);
        let cell = Aabb::new([-10.0; 3], [0.0, 10.0, 10.0]);
        let whole = Aabb::new([-10.0; 3], [10.0; 3]);
        let (want, _) = estimate(&all, &[], &whole);
        let want: Vec<[f32; 3]> = all
            .iter()
            .zip(&want)
            .filter(|(p, _)| p[0] < 0.0)
            .map(|(_, n)| *n)
            .collect();

        let halo: Vec<Vec3> = right.iter().copied().filter(|p| p[0] < 0.1).collect();
        let (got, short) = estimate(&left, &halo, &cell);
        assert!(short.is_empty(), "{}", short.len());
        for (g, w) in got.iter().zip(&want) {
            for a in 0..3 {
                assert!((g[a] - w[a]).abs() < 1e-6, "{g:?} {w:?}");
            }
        }

        // No halo: exactly the points nearer the face than their 16th neighbour.
        let (_, short) = estimate(&left, &[], &cell);
        let grid = grid_by(|j| left[j], left.len(), 0.05);
        let expect: Vec<usize> = (0..left.len())
            .filter(|&i| {
                let d = k_nearest(|j| left[j], left.len(), &grid, 0.05, i, NORMAL_K - 1);
                d[NORMAL_K - 2].0 > -left[i][0]
            })
            .collect();
        assert!(!expect.is_empty());
        assert_eq!(short, expect);
    }
}
