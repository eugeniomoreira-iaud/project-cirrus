//! Section output: slab extraction and line fitting on a section's 2D points.

mod extract;
mod fit;

pub use extract::{extract_slab, SlabCloud};
pub use fit::{fit_lines, thin, Segment, GAP, MAX_ITERATIONS, MAX_SEGMENTS, MIN_INLIERS, SEED};
