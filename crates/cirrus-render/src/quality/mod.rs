//! Still-image quality rendering: looks, sample offsets and the jittered lens camera.

mod look;
pub(crate) mod renderer;
mod sample;

pub use look::{Look, LookMode, ToneMap};
pub use renderer::RenderedImage;
pub use sample::{halton, sample_offsets, sample_view_projection, SampleOffsets};
