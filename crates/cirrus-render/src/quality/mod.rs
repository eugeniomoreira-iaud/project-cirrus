//! Still-image quality rendering: looks, sample offsets and the jittered lens camera.

mod look;
mod sample;

pub use look::{Look, LookMode, ToneMap};
pub use sample::{halton, sample_offsets, sample_view_projection, SampleOffsets};
