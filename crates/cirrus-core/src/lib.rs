//! `cirrus-core`: Potree 2.0 octree format types, a memory-mapped reader,
//! input sources, and the out-of-core converter.

pub mod c2c;
pub mod clutter;
pub mod contour;
pub mod convert;
pub mod edits;
pub mod error;
pub mod export;
pub mod features;
pub mod field;
pub mod format;
pub(crate) mod grid;
pub mod ground;
pub mod m3c2;
pub mod merge;
pub mod plane;
pub mod planes;
pub mod reader;
pub mod register;
pub mod section;
pub mod segment;
pub mod snap;
pub mod source;
pub mod thin;
pub mod vegetation;

pub use convert::{
    convert, CancelToken, ConvertOptions, ConvertReport, NormalsMode, Pass, Progress, ProgressFn,
};
pub use error::{Error, Result};
pub use format::node::{Aabb, Node, NodeId};
pub use reader::{Descend, NodeData, Octree};
