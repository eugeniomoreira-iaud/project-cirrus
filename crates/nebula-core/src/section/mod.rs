//! Section output: slab extraction and line fitting on a section's 2D points.

mod dxf;
mod extract;
mod fit;
mod world;

pub use dxf::{write_dxf, write_polylines_dxf, Polyline};
pub use extract::{extract_slab, SlabCloud};
pub use fit::{fit_lines, thin, Segment, GAP, MAX_ITERATIONS, MAX_SEGMENTS, MIN_INLIERS, SEED};
pub use world::world_file;
