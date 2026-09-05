//! Converter passes.
//!
//! Plan 03 lands the in-memory indexer and sampler; plan 04 adds bounds,
//! chunker, writer, merge, progress and cache modules alongside them.

pub(crate) mod bounds;
pub(crate) mod chunker;
pub(crate) mod writer;
pub mod indexer;
pub mod progress;
pub mod sampler;

#[cfg(test)]
pub(crate) mod test_support;

pub use indexer::{index_chunk, sample_children_into, ChunkNode, IndexParams};
pub use progress::{CancelToken, Pass, Progress, ProgressFn};
pub use sampler::OccupancyGrid;
