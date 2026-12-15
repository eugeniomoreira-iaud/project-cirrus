//! Section output: line fitting on a section's 2D slab points.

mod fit;

pub use fit::{fit_lines, thin, Segment, GAP, MAX_ITERATIONS, MAX_SEGMENTS, MIN_INLIERS, SEED};
