//! The single error type for the crate.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed octree at {path}: {detail}")]
    Format { path: PathBuf, detail: String },
    #[error("malformed input {file} at byte {offset}: {detail}")]
    Source {
        file: PathBuf,
        offset: u64,
        detail: String,
    },
    #[error("attribute '{name}': {detail}")]
    Attr { name: String, detail: String },
    /// A user input that cannot be used; the text is shown as is.
    #[error("{0}")]
    Invalid(String),
    #[error("cancelled")]
    Cancelled,
    #[error("out of memory: chunk needs {needed} bytes, budget is {budget} bytes")]
    OutOfMemory { needed: u64, budget: u64 },
}

pub type Result<T> = std::result::Result<T, Error>;
