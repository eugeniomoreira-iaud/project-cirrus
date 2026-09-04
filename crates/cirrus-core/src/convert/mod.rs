//! Converter passes.
//!
//! Plan 03 lands the in-memory indexer and sampler; plan 04 adds the remaining
//! conversion pipeline modules.

pub mod indexer;
pub mod sampler;

pub use indexer::{index_chunk, sample_children_into, ChunkNode, IndexParams};
pub use sampler::OccupancyGrid;
