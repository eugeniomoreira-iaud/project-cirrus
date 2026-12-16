//! Registration engine: aligns one cloud to another from picked point pairs.
//! Everything here works on world points as plain `f64` arrays.

mod align;
mod auto;
pub(crate) mod linalg;
mod pairs;
mod quality;
mod sample;

pub(crate) use linalg::SplitMix64;
use linalg::{mat_vec, quat_matrix, quat_mul};
use serde::{Deserialize, Serialize};

pub use align::{
    refine, refine_points, IterationRow, LevelRun, Params, Refinement, ResidualField, Role,
    SamplingRow, Setup, Stop, Which,
};
pub use auto::PassRecord;
pub use pairs::{solve_pairs, Pair, PairOptions, PairSolve};
pub use quality::{Direction, Histogram, Quality, ScaleReport};
pub use sample::{load, CloudInput, CloudPoints, Event, Region};

pub type Vec3 = [f64; 3];

/// The generator of the bootstrap, whose seed `Params::seed` the record keeps.
pub const PRNG: &str = "splitmix64";

/// `p ↦ scale · R(rotation) · p + translation`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Similarity {
    /// Unit quaternion, `(x, y, z, w)`.
    pub rotation: [f64; 4],
    pub translation: Vec3,
    pub scale: f64,
}

impl Similarity {
    pub const IDENTITY: Similarity = Similarity {
        rotation: [0.0, 0.0, 0.0, 1.0],
        translation: [0.0; 3],
        scale: 1.0,
    };

    pub fn apply(&self, p: Vec3) -> Vec3 {
        let r = mat_vec(&quat_matrix(self.rotation), p);
        std::array::from_fn(|k| self.scale * r[k] + self.translation[k])
    }

    /// `next ∘ self`: this transform first, then `next`.
    pub fn then(&self, next: &Similarity) -> Similarity {
        let q = quat_mul(next.rotation, self.rotation);
        let norm = q.iter().map(|x| x * x).sum::<f64>().sqrt();
        Similarity {
            rotation: q.map(|x| x / norm),
            translation: next.apply(self.translation),
            scale: self.scale * next.scale,
        }
    }

    /// Column-major 4x4 (`m[column][row]`), as `ExportCloud::local_to_world`.
    pub fn matrix(&self) -> [[f64; 4]; 4] {
        let r = quat_matrix(self.rotation);
        let col = |c: usize| {
            [
                self.scale * r[0][c],
                self.scale * r[1][c],
                self.scale * r[2][c],
                0.0,
            ]
        };
        let t = self.translation;
        [col(0), col(1), col(2), [t[0], t[1], t[2], 1.0]]
    }
}

#[cfg(test)]
mod tests {
    use super::linalg::{invert_similarity, transform_point};
    use super::*;

    fn close(a: Vec3, b: Vec3, tol: f64) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < tol)
    }

    fn quat(axis: Vec3, angle: f64) -> [f64; 4] {
        let n = axis.iter().map(|x| x * x).sum::<f64>().sqrt();
        let (s, c) = (angle / 2.0).sin_cos();
        [axis[0] * s / n, axis[1] * s / n, axis[2] * s / n, c]
    }

    #[test]
    fn similarity_then_and_matrix_agree() {
        let a = Similarity {
            rotation: quat([1.0, 2.0, -1.0], 0.9),
            translation: [3.0, -1.0, 7.0],
            scale: 1.25,
        };
        let b = Similarity {
            rotation: quat([-0.3, 0.2, 1.0], -2.1),
            translation: [-10.0, 4.0, 0.5],
            scale: 0.8,
        };
        let ab = a.then(&b);
        let inv = invert_similarity(&a.matrix());
        for p in [[1.0, 2.0, 3.0], [-4.0, 0.5, 9.0], [0.0; 3]] {
            assert!(close(ab.apply(p), b.apply(a.apply(p)), 1e-9));
            assert!(close(transform_point(&a.matrix(), p), a.apply(p), 1e-9));
            assert!(close(transform_point(&inv, a.apply(p)), p, 1e-9));
        }
        assert_eq!(Similarity::IDENTITY.apply([1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
    }
}
