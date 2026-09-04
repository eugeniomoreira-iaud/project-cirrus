# cirrus-core Plan 01: Workspace, Format Types, and Reader

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Shared contract:** `docs/superpowers/plans/2026-09-04-cirrus-core-00-overview.md` — authoritative for every type name, signature, format fact, and dependency version. Read it fully before starting.

**Spec:** `docs/superpowers/specs/2026-09-03-cirrus-core-design.md` (§2 on-disk format, §3 reader API, §5 errors, §6 testing).

**Goal:** Create the Cargo workspace and the `cirrus-core` crate up to a working, memory-mapped Potree 2.0 octree reader, with a PotreeConverter compatibility test in the read direction and criterion read benchmarks.

**Architecture:** `format/` holds pure, I/O-free types for the three on-disk artifacts (`metadata.json`, `hierarchy.bin`, `octree.bin`) plus the byte layout of one interleaved point record. `reader/` layers a lazily-expanding node table over those types: `metadata.json` and the first hierarchy chunk are read at `open`, deeper hierarchy chunks are read from a `Mutex<File>` on demand, and point records are sliced straight out of a `memmap2` mapping of `octree.bin`. Everything after `open` takes `&self`, so one handle is shared by renderer and rayon threads.

**Tech Stack:** Rust 2021 (rustc ≥ 1.85), `serde`/`serde_json`, `thiserror` 2, `memmap2` 0.9, `log` 0.4; dev: `tempfile` 3, `criterion` 0.7.

**Out of scope for this plan:** `source/` (plan 02), `convert/` (plans 03–04), the real `cirrus-convert` CLI (plan 04). This plan creates `src/source/mod.rs` and `src/convert/mod.rs` as empty documented modules and `src/bin/cirrus-convert.rs` as a placeholder `fn main() {}` so the manifest is valid; plans 02–04 only add files inside those modules.

## Global Constraints

Copied verbatim from the overview's "Global constraints". Every task's requirements implicitly include this section.

- **Toolchain: rustc/cargo ≥ 1.85** (`las` 0.11 is edition 2024). Machine currently has 1.83 → first step of plan 01 is `rustup update stable`. README "1.80+" becomes "1.85+".
- Workspace root `Cargo.toml`, crate at `crates/cirrus-core/`. Crate edition 2021, `rust-version = "1.85"`.
- `cargo clippy --all-targets -- -D warnings` clean; `cargo test` green after every task.
- Warnings go through `log` crate (`log::warn!`), never `println!`/`eprintln!` in library code.
- Conversion writes only into `<out>.octree.partial/`; rename to `<out>.octree/` is the last step.
- No point-level random access; node is the unit of I/O.
- Attribute missing in any input → dropped from whole cloud + `log::warn!`. Never zero-fill.
- Corrupt input → `Error::Source { file, offset, detail }`, fail fast.
- Commit after every task. Commit messages: Conventional Commits, subject ≤ 50 chars. Trailer:
  ```
  Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
  Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc
  ```
- Platform: Windows 11 primary (PowerShell); code must also build on Linux. Tests must not depend on shell.

**Commit command form.** Every commit step below is written for PowerShell 5.1, where `` `n `` inside a double-quoted string is a newline:

```powershell
git commit -m "<subject>" -m "Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

In bash use the same command with `$'Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>\nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc'` as the second `-m` argument. All `cargo` and `git add` commands are identical in both shells.

## File Structure

| File | Responsibility | Task |
|---|---|---|
| `Cargo.toml` (root) | virtual workspace manifest, `resolver = "2"` | 1 |
| `crates/cirrus-core/Cargo.toml` | crate manifest, pinned deps, bin + bench entries | 1, 9 |
| `crates/cirrus-core/src/lib.rs` | module declarations and public re-exports | 1, 2, 7 |
| `crates/cirrus-core/src/error.rs` | the single `Error` enum and `Result` alias | 1 |
| `crates/cirrus-core/src/format/mod.rs` | `format` module index | 1–5 |
| `crates/cirrus-core/src/format/node.rs` | `NodeId`, `NodeType`, `Aabb`, `Node` | 2 |
| `crates/cirrus-core/src/format/metadata.rs` | `metadata.json` types, `Quantizer`, `SourceFingerprint` | 3 |
| `crates/cirrus-core/src/format/hierarchy.rs` | `hierarchy.bin` records, `TreeNode`, `encode_hierarchy` | 4 |
| `crates/cirrus-core/src/format/layout.rs` | `RecordLayout`: byte layout of one point record | 5 |
| `crates/cirrus-core/src/reader/mod.rs` | `reader` module index and re-exports | 1, 6, 7 |
| `crates/cirrus-core/src/reader/node_data.rs` | `NodeData` + deinterleave | 6 |
| `crates/cirrus-core/src/reader/octree.rs` | `Octree`: open, node table, lazy proxy expansion, `read_node`, `traverse` | 7 |
| `crates/cirrus-core/src/source/mod.rs` | empty placeholder, filled by plan 02 | 1 |
| `crates/cirrus-core/src/convert/mod.rs` | empty placeholder, filled by plans 03–04 | 1 |
| `crates/cirrus-core/src/bin/cirrus-convert.rs` | placeholder `fn main() {}`, replaced by plan 04 | 1 |
| `crates/cirrus-core/tests/format_roundtrip.rs` | serde and hierarchy round-trip integration tests | 3, 4 |
| `crates/cirrus-core/tests/reader.rs` | synthetic octree on disk + reader behaviour tests | 7 |
| `crates/cirrus-core/tests/potree_compat.rs` | `#[ignore]` PotreeConverter fixture test | 8 |
| `crates/cirrus-core/benches/read_node.rs` | `read_node` throughput on a 50k-point node | 9 |
| `crates/cirrus-core/benches/hierarchy.rs` | proxy chunk expansion | 9 |
| `scripts/fetch-potree-fixture.ps1` / `.sh` | download + convert the compatibility fixture | 8 |
| `BENCH.md` | benchmark results table and definition-of-done targets | 9 |
| `README.md` | Rust version floor bumped to 1.85+ | 1 |

---

### Task 1: Toolchain and workspace scaffold

**Files:**
- Create: `Cargo.toml`
- Create: `crates/cirrus-core/Cargo.toml`
- Create: `crates/cirrus-core/src/lib.rs`
- Create: `crates/cirrus-core/src/error.rs`
- Create: `crates/cirrus-core/src/format/mod.rs`
- Create: `crates/cirrus-core/src/reader/mod.rs`
- Create: `crates/cirrus-core/src/source/mod.rs`
- Create: `crates/cirrus-core/src/convert/mod.rs`
- Create: `crates/cirrus-core/src/bin/cirrus-convert.rs`
- Modify: `README.md` (the line `Requires stable Rust (1.80+).`)

**Interfaces:**
- Consumes: nothing (first task in the repo).
- Produces: `cirrus_core::Error` (variants `Io`, `Format { path: PathBuf, detail: String }`, `Source { file: PathBuf, offset: u64, detail: String }`, `Attr { name: String, detail: String }`, `Cancelled`, `OutOfMemory { needed: u64, budget: u64 }`), `cirrus_core::Result<T>`, and the module skeleton `cirrus_core::{format, reader, source, convert}`.

- [x] **Step 1: Update the toolchain**

```powershell
rustup update stable
rustup default stable
rustc --version
```

Expected: `rustc 1.85.0` or newer. If the printed version is below 1.85, stop — `las` 0.11 (plan 02) is edition 2024 and will not compile.

- [x] **Step 2: Create the workspace manifest**

`Cargo.toml`:

```toml
[workspace]
members = ["crates/cirrus-core"]
resolver = "2"
```

- [x] **Step 3: Create the crate manifest**

`crates/cirrus-core/Cargo.toml`:

```toml
[package]
name = "cirrus-core"
version = "0.1.0"
edition = "2021"
rust-version = "1.85"

[dependencies]
las = { version = "0.11", features = ["laz"] }
e57 = "0.11"
memmap2 = "0.9"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
rayon = "1.10"
log = "0.4"
env_logger = "0.11"
clap = { version = "4.5", features = ["derive"] }
indicatif = "0.18"
sysinfo = "0.36"

[dev-dependencies]
proptest = "1.9"
criterion = "0.7"
tempfile = "3"

[[bin]]
name = "cirrus-convert"
path = "src/bin/cirrus-convert.rs"
```

- [x] **Step 4: Create the error type**

`crates/cirrus-core/src/error.rs`:

```rust
//! The single error type for the crate.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed octree at {path}: {detail}")]
    Format { path: PathBuf, detail: String },
    #[error("malformed input {file} at byte {offset}: {detail}")]
    Source { file: PathBuf, offset: u64, detail: String },
    #[error("attribute '{name}': {detail}")]
    Attr { name: String, detail: String },
    #[error("cancelled")]
    Cancelled,
    #[error("out of memory: chunk needs {needed} bytes, budget is {budget} bytes")]
    OutOfMemory { needed: u64, budget: u64 },
}

pub type Result<T> = std::result::Result<T, Error>;
```

- [x] **Step 5: Create the module skeleton**

`crates/cirrus-core/src/lib.rs`:

```rust
//! `cirrus-core`: Potree 2.0 octree format types, a memory-mapped reader,
//! input sources, and the out-of-core converter.

pub mod convert;
pub mod error;
pub mod format;
pub mod reader;
pub mod source;

pub use error::{Error, Result};
```

`crates/cirrus-core/src/format/mod.rs`:

```rust
//! Potree 2.0 on-disk format: metadata, hierarchy records, node geometry,
//! and the byte layout of one interleaved point record.
```

`crates/cirrus-core/src/reader/mod.rs`:

```rust
//! Memory-mapped reader over a Potree 2.0 octree directory.
```

`crates/cirrus-core/src/source/mod.rs`:

```rust
//! Input point sources (LAS/LAZ, E57, PLY).
//!
//! Filled by plans 02–04.
```

`crates/cirrus-core/src/convert/mod.rs`:

```rust
//! Out-of-core conversion pipeline.
//!
//! Filled by plans 02–04.
```

`crates/cirrus-core/src/bin/cirrus-convert.rs`:

```rust
//! Placeholder binary. The real CLI is implemented in plan 04.

fn main() {}
```

- [x] **Step 6: Bump the Rust version floor in the README**

In `README.md`, replace the line

```
Requires stable Rust (1.80+).
```

with

```
Requires stable Rust (1.85+).
```

- [x] **Step 7: Verify the workspace builds and is lint-clean**

```powershell
cargo build
cargo clippy --all-targets -- -D warnings
```

Expected: `cargo build` ends with `Finished dev profile [unoptimized + debuginfo] target(s)`; clippy prints no warnings and exits 0. (The first build downloads and compiles all pinned dependencies — several minutes.)

- [x] **Step 8: Commit**

```powershell
git add Cargo.toml crates/cirrus-core/Cargo.toml crates/cirrus-core/src README.md
git commit -m "chore: scaffold cargo workspace and crate" -m "Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

(`Cargo.lock` is not in `.gitignore`; if `git status` shows it, add it too — a lock file belongs in the repo for a binary-producing workspace.)

---

### Task 2: `format/node.rs` — node ids, boxes, node snapshot

**Files:**
- Create: `crates/cirrus-core/src/format/node.rs`
- Modify: `crates/cirrus-core/src/format/mod.rs`
- Modify: `crates/cirrus-core/src/lib.rs`

**Interfaces:**
- Consumes: nothing from earlier tasks.
- Produces:
  - `NodeId(pub u32)` — `Debug + Clone + Copy + PartialEq + Eq + Hash`.
  - `NodeType { Normal = 0, Leaf = 1, Proxy = 2 }` — `Debug + Clone + Copy + PartialEq + Eq`. **Deviation from the overview:** `NodeType` is *defined* here instead of in `hierarchy.rs`, because `Node` (task 2) needs it and `hierarchy.rs` does not exist until task 4. Task 4 adds `pub use super::node::NodeType;` to `hierarchy.rs`, so the path `cirrus_core::format::hierarchy::NodeType` named by the overview resolves exactly as specified.
  - `Aabb { pub min: [f64; 3], pub max: [f64; 3] }` with `new`, `size`, `center`, `contains`, `child(index: u8) -> Aabb`, `child_index_of(p: [f64; 3]) -> u8`, `union(&self, other: &Aabb) -> Aabb`, `cubed() -> Aabb`.
  - `Node { id: NodeId, parent: Option<NodeId>, level: u32, child_index: u8, bbox: Aabb, num_points: u32, child_mask: u8, node_type: NodeType, byte_offset: i64, byte_size: i64 }` — `Debug + Clone + Copy + PartialEq`.

- [x] **Step 1: Write the failing tests**

Create `crates/cirrus-core/src/format/node.rs` containing *only* this test module for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> Aabb {
        Aabb::new([0.0, 0.0, 0.0], [2.0, 2.0, 2.0])
    }

    #[test]
    fn child_bbox_uses_potree_bit_order() {
        // bit2 = x, bit1 = y, bit0 = z; a set bit means the upper half.
        let expected: [([f64; 3], [f64; 3]); 8] = [
            ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]), // 0: ---
            ([0.0, 0.0, 1.0], [1.0, 1.0, 2.0]), // 1: --z
            ([0.0, 1.0, 0.0], [1.0, 2.0, 1.0]), // 2: -y-
            ([0.0, 1.0, 1.0], [1.0, 2.0, 2.0]), // 3: -yz
            ([1.0, 0.0, 0.0], [2.0, 1.0, 1.0]), // 4: x--
            ([1.0, 0.0, 1.0], [2.0, 1.0, 2.0]), // 5: x-z
            ([1.0, 1.0, 0.0], [2.0, 2.0, 1.0]), // 6: xy-
            ([1.0, 1.0, 1.0], [2.0, 2.0, 2.0]), // 7: xyz
        ];
        for (index, (min, max)) in expected.iter().enumerate() {
            let child = root().child(index as u8);
            assert_eq!(child, Aabb::new(*min, *max), "child {index}");
        }
    }

    #[test]
    fn child_index_of_inverts_child() {
        for index in 0..8u8 {
            let child = root().child(index);
            assert_eq!(root().child_index_of(child.center()), index, "child {index}");
        }
    }

    #[test]
    fn child_index_of_puts_the_center_in_the_upper_child() {
        assert_eq!(root().child_index_of([1.0, 1.0, 1.0]), 7);
        assert_eq!(root().child_index_of([0.5, 0.5, 0.5]), 0);
        assert_eq!(root().child_index_of([1.5, 0.5, 1.5]), 5);
    }

    #[test]
    fn size_center_and_contains() {
        let b = Aabb::new([1.0, 2.0, 3.0], [4.0, 6.0, 9.0]);
        assert_eq!(b.size(), [3.0, 4.0, 6.0]);
        assert_eq!(b.center(), [2.5, 4.0, 6.0]);
        assert!(b.contains([1.0, 2.0, 3.0]));
        assert!(b.contains([4.0, 6.0, 9.0]));
        assert!(!b.contains([4.5, 4.0, 6.0]));
    }

    #[test]
    fn cubed_expands_a_flat_box_around_its_center() {
        let flat = Aabb::new([0.0, 0.0, 0.0], [10.0, 4.0, 0.0]);
        assert_eq!(flat.cubed(), Aabb::new([0.0, -3.0, -5.0], [10.0, 7.0, 5.0]));
        let cube = Aabb::new([0.0, 0.0, 0.0], [2.0, 2.0, 2.0]);
        assert_eq!(cube.cubed(), cube);
    }

    #[test]
    fn union_covers_both_boxes() {
        let a = Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        let b = Aabb::new([-1.0, 0.5, 2.0], [0.5, 3.0, 4.0]);
        assert_eq!(a.union(&b), Aabb::new([-1.0, 0.0, 0.0], [1.0, 3.0, 4.0]));
    }
}
```

Add the module declaration to `crates/cirrus-core/src/format/mod.rs` (full file after the edit):

```rust
//! Potree 2.0 on-disk format: metadata, hierarchy records, node geometry,
//! and the byte layout of one interleaved point record.

pub mod node;
```

- [x] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --lib format::node`
Expected: FAIL to compile with `error[E0412]: cannot find type 'Aabb' in this scope` (repeated for each use).

- [x] **Step 3: Write the implementation**

Insert this above the `#[cfg(test)] mod tests` block in `crates/cirrus-core/src/format/node.rs`:

```rust
//! Node identity, axis-aligned boxes, and the per-node snapshot returned by the reader.

/// Index of a node inside `Octree`'s internal node table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

/// Kind of `hierarchy.bin` record.
///
/// Defined here rather than in `format::hierarchy` because `Node` needs it;
/// `format::hierarchy` re-exports it under the name the format documentation uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType {
    Normal = 0,
    Leaf = 1,
    Proxy = 2,
}

/// Axis-aligned bounding box in global f64 coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    pub fn new(min: [f64; 3], max: [f64; 3]) -> Self {
        Aabb { min, max }
    }

    pub fn size(&self) -> [f64; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }

    pub fn center(&self) -> [f64; 3] {
        [
            (self.min[0] + self.max[0]) * 0.5,
            (self.min[1] + self.max[1]) * 0.5,
            (self.min[2] + self.max[2]) * 0.5,
        ]
    }

    /// `min <= p <= max` on all axes.
    pub fn contains(&self, p: [f64; 3]) -> bool {
        (0..3).all(|i| p[i] >= self.min[i] && p[i] <= self.max[i])
    }

    /// Box of child `index`, using Potree's `createChildAABB` bit order:
    /// bit2 = x, bit1 = y, bit0 = z; a set bit selects the upper half of that axis.
    pub fn child(&self, index: u8) -> Aabb {
        let c = self.center();
        let mut min = self.min;
        let mut max = self.max;
        if index & 0b100 != 0 {
            min[0] = c[0];
        } else {
            max[0] = c[0];
        }
        if index & 0b010 != 0 {
            min[1] = c[1];
        } else {
            max[1] = c[1];
        }
        if index & 0b001 != 0 {
            min[2] = c[2];
        } else {
            max[2] = c[2];
        }
        Aabb { min, max }
    }

    /// Index of the child containing `p`. A coordinate equal to the center
    /// belongs to the upper child, matching the converter's binning rule.
    pub fn child_index_of(&self, p: [f64; 3]) -> u8 {
        let c = self.center();
        let mut index = 0u8;
        if p[0] >= c[0] {
            index |= 0b100;
        }
        if p[1] >= c[1] {
            index |= 0b010;
        }
        if p[2] >= c[2] {
            index |= 0b001;
        }
        index
    }

    pub fn union(&self, other: &Aabb) -> Aabb {
        let mut min = self.min;
        let mut max = self.max;
        for i in 0..3 {
            min[i] = min[i].min(other.min[i]);
            max[i] = max[i].max(other.max[i]);
        }
        Aabb { min, max }
    }

    /// Cube with edge equal to the largest extent, centered on the original center.
    pub fn cubed(&self) -> Aabb {
        let size = self.size();
        let half = size[0].max(size[1]).max(size[2]) * 0.5;
        let c = self.center();
        Aabb {
            min: [c[0] - half, c[1] - half, c[2] - half],
            max: [c[0] + half, c[1] + half, c[2] + half],
        }
    }
}

/// Snapshot of one node; cheap to copy. Obtained from `Octree::node`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub level: u32,
    /// Index of this node within its parent; 0 for the root.
    pub child_index: u8,
    /// Global f64 box.
    pub bbox: Aabb,
    pub num_points: u32,
    pub child_mask: u8,
    /// `Proxy` until expanded by `Octree::children`.
    pub node_type: NodeType,
    pub byte_offset: i64,
    pub byte_size: i64,
}
```

- [x] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --lib format::node`
Expected: PASS — `test result: ok. 6 passed; 0 failed`.

- [x] **Step 5: Re-export from the crate root**

`crates/cirrus-core/src/lib.rs` (full file after the edit):

```rust
//! `cirrus-core`: Potree 2.0 octree format types, a memory-mapped reader,
//! input sources, and the out-of-core converter.

pub mod convert;
pub mod error;
pub mod format;
pub mod reader;
pub mod source;

pub use error::{Error, Result};
pub use format::node::{Aabb, Node, NodeId};
```

- [x] **Step 6: Verify the crate is lint-clean**

```powershell
cargo clippy --all-targets -- -D warnings
```

Expected: no warnings, exit 0.

- [x] **Step 7: Commit**

```powershell
git add crates/cirrus-core/src/format crates/cirrus-core/src/lib.rs
git commit -m "feat: add Aabb, NodeId and Node types" -m "Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

### Task 3: `format/metadata.rs` — metadata.json, fingerprints, quantizer

**Files:**
- Create: `crates/cirrus-core/src/format/metadata.rs`
- Create: `crates/cirrus-core/tests/format_roundtrip.rs`
- Modify: `crates/cirrus-core/src/format/mod.rs`

**Interfaces:**
- Consumes: `crate::Result`, `crate::Error::Format` (task 1).
- Produces: `Metadata`, `HierarchyInfo`, `BoundingBox`, `AttributeType`, `Attribute`, `SourceFingerprint`, `Quantizer` with exactly the fields and signatures listed in the overview, plus two private helpers: `fn normalize_path(p: &std::path::Path) -> String` (canonical path with forward slashes, Windows `\\?\` prefix stripped) and `fn mtime_secs(meta: &std::fs::Metadata) -> i64`.

- [ ] **Step 1: Write the failing unit tests**

Create `crates/cirrus-core/src/format/metadata.rs` containing *only* this test module for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attribute_type_names_match_potree() {
        let cases = [
            (AttributeType::Int8, "int8", 1u32),
            (AttributeType::Int16, "int16", 2),
            (AttributeType::Int32, "int32", 4),
            (AttributeType::Int64, "int64", 8),
            (AttributeType::Uint8, "uint8", 1),
            (AttributeType::Uint16, "uint16", 2),
            (AttributeType::Uint32, "uint32", 4),
            (AttributeType::Uint64, "uint64", 8),
            (AttributeType::Float, "float", 4),
            (AttributeType::Double, "double", 8),
            (AttributeType::Undefined, "undefined", 1),
        ];
        for (ty, name, size) in cases {
            let json = serde_json::to_string(&ty).unwrap();
            assert_eq!(json, format!("\"{name}\""));
            assert_eq!(serde_json::from_str::<AttributeType>(&json).unwrap(), ty);
            assert_eq!(ty.element_size(), size, "{name}");
        }
    }

    #[test]
    fn attribute_new_fills_size_scale_and_offset() {
        let a = Attribute::new("rgb", AttributeType::Uint16, 3);
        assert_eq!(a.size, 6);
        assert_eq!(a.element_size, 2);
        assert_eq!(a.num_elements, 3);
        assert_eq!(a.scale, vec![1.0, 1.0, 1.0]);
        assert_eq!(a.offset, vec![0.0, 0.0, 0.0]);
        assert!(a.min.is_empty() && a.max.is_empty() && a.histogram.is_empty());
    }

    #[test]
    fn quantize_roundtrip_at_utm_scale() {
        let q = Quantizer {
            offset: [500000.0, 4000000.0, 100.0],
            scale: [0.001, 0.001, 0.001],
        };
        let p = [500123.456789, 4000987.654321, 187.5];
        let qi = q.quantize(p);
        assert_eq!(qi, [123457, 987654, 87500]);
        let g = q.dequantize_global(qi);
        for a in 0..3 {
            assert!((g[a] - p[a]).abs() <= 0.0005, "axis {a}: {} vs {}", g[a], p[a]);
        }
    }

    #[test]
    fn dequantize_local_f32_error_stays_under_one_centimeter() {
        // 1 km cube anchored at a UTM origin: local coordinates run 0..1000 m.
        let q = Quantizer {
            offset: [500000.0, 4000000.0, 100.0],
            scale: [0.001, 0.001, 0.001],
        };
        for i in 0..=1000 {
            let step = i as f64;
            let p = [500000.0 + step, 4000000.0 + step, 100.0 + step];
            let qi = q.quantize(p);
            let local = q.dequantize_local(qi);
            for a in 0..3 {
                let exact = qi[a] as f64 * q.scale[a];
                assert!(
                    (local[a] as f64 - exact).abs() <= 0.01,
                    "axis {a} at {step} m: f32 {} vs exact {exact}",
                    local[a]
                );
            }
        }
    }

    #[test]
    fn fingerprint_matches_then_detects_a_changed_file() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cloud.laz");
        std::fs::write(&path, b"hello").unwrap();

        let fp = SourceFingerprint::of(&path).unwrap();
        assert_eq!(fp.size, 5);
        assert!(!fp.path.contains('\\'), "path must use forward slashes: {}", fp.path);
        assert!(fp.path.ends_with("cloud.laz"));
        assert!(fp.matches_disk());

        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"!").unwrap();
        f.sync_all().unwrap();
        drop(f);

        assert!(!fp.matches_disk());
    }

    #[test]
    fn fingerprint_of_a_missing_file_does_not_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone.laz");
        std::fs::write(&path, b"x").unwrap();
        let fp = SourceFingerprint::of(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(!fp.matches_disk());
    }

    #[test]
    fn cube_edge_and_level_spacing() {
        let mut m = sample_metadata();
        m.bounding_box = BoundingBox {
            min: [0.0, 0.0, 0.0],
            max: [128.0, 128.0, 128.0],
        };
        m.spacing = 1.0;
        assert_eq!(m.cube_edge(), 128.0);
        assert_eq!(m.level_spacing(0), 1.0);
        assert_eq!(m.level_spacing(3), 0.125);
    }

    /// Minimal valid metadata used by the tests above.
    fn sample_metadata() -> Metadata {
        Metadata {
            version: "2.0".to_string(),
            name: "test".to_string(),
            description: String::new(),
            points: 0,
            projection: String::new(),
            hierarchy: HierarchyInfo { first_chunk_size: 22, step_size: 5, depth: 0 },
            offset: [0.0, 0.0, 0.0],
            scale: [0.001, 0.001, 0.001],
            spacing: 1.0,
            bounding_box: BoundingBox { min: [0.0, 0.0, 0.0], max: [1.0, 1.0, 1.0] },
            encoding: "DEFAULT".to_string(),
            attributes: vec![Attribute::new("position", AttributeType::Int32, 3)],
            sources: Vec::new(),
        }
    }
}
```

Add the module declaration to `crates/cirrus-core/src/format/mod.rs` (full file after the edit):

```rust
//! Potree 2.0 on-disk format: metadata, hierarchy records, node geometry,
//! and the byte layout of one interleaved point record.

pub mod metadata;
pub mod node;
```

- [ ] **Step 2: Write the failing integration tests**

Create `crates/cirrus-core/tests/format_roundtrip.rs`:

```rust
use cirrus_core::format::metadata::{
    Attribute, AttributeType, BoundingBox, HierarchyInfo, Metadata, SourceFingerprint,
};

fn full_metadata() -> Metadata {
    Metadata {
        version: "2.0".to_string(),
        name: "church".to_string(),
        description: String::new(),
        points: 1_234_567,
        projection: String::new(),
        hierarchy: HierarchyInfo { first_chunk_size: 13112, step_size: 5, depth: 9 },
        offset: [500000.0, 4000000.0, 100.0],
        scale: [0.001, 0.001, 0.001],
        spacing: 1.5625,
        bounding_box: BoundingBox {
            min: [500000.0, 4000000.0, 100.0],
            max: [500200.0, 4000200.0, 300.0],
        },
        encoding: "DEFAULT".to_string(),
        attributes: vec![
            Attribute::new("position", AttributeType::Int32, 3),
            Attribute::new("rgb", AttributeType::Uint16, 3),
            Attribute::new("intensity", AttributeType::Uint16, 1),
        ],
        sources: vec![SourceFingerprint {
            path: "C:/data/church.laz".to_string(),
            size: 123_456_789,
            mtime: 1_756_900_000,
        }],
    }
}

#[test]
fn metadata_serde_roundtrip_through_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.json");
    let m = full_metadata();
    m.write(&path).unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("boundingBox"), "keys must be camelCase: {text}");
    assert!(text.contains("firstChunkSize"));
    assert!(text.contains("numElements"));
    assert!(text.contains("int32"));

    let back = Metadata::read(&path).unwrap();
    assert_eq!(back, m);
}

#[test]
fn metadata_omits_empty_sources() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.json");
    let mut m = full_metadata();
    m.sources.clear();
    m.write(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("sources"), "empty sources must be omitted: {text}");
}

#[test]
fn reads_potree_converter_shaped_json() {
    let json = r#"{
      "version": "2.0",
      "name": "church",
      "description": "",
      "points": 1234567,
      "projection": "",
      "hierarchy": { "firstChunkSize": 13112, "stepSize": 5, "depth": 9 },
      "offset": [500000.0, 4000000.0, 100.0],
      "scale": [0.001, 0.001, 0.001],
      "spacing": 1.5625,
      "boundingBox": { "min": [500000.0, 4000000.0, 100.0], "max": [500200.0, 4000200.0, 300.0] },
      "encoding": "DEFAULT",
      "attributes": [
        { "name": "position", "description": "", "size": 12, "numElements": 3, "elementSize": 4, "type": "int32",
          "min": [500000.0, 4000000.0, 100.0], "max": [500200.0, 4000200.0, 300.0], "scale": [1,1,1], "offset": [0,0,0] },
        { "name": "rgb", "description": "", "size": 6, "numElements": 3, "elementSize": 2, "type": "uint16",
          "min": [0,0,0], "max": [65535,65535,65535], "scale": [1,1,1], "offset": [0,0,0], "histogram": [1,2,3] },
        { "name": "intensity", "description": "", "size": 2, "numElements": 1, "elementSize": 2, "type": "uint16",
          "min": [0], "max": [65535], "scale": [1], "offset": [0] }
      ],
      "unknownFutureKey": 42
    }"#;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.json");
    std::fs::write(&path, json).unwrap();

    let m = Metadata::read(&path).unwrap();
    assert_eq!(m.version, "2.0");
    assert_eq!(m.points, 1_234_567);
    assert_eq!(m.hierarchy.first_chunk_size, 13112);
    assert_eq!(m.hierarchy.step_size, 5);
    assert_eq!(m.hierarchy.depth, 9);
    assert_eq!(m.bounding_box.max, [500200.0, 4000200.0, 300.0]);
    assert_eq!(m.attributes.len(), 3);
    assert_eq!(m.attributes[0].attr_type, AttributeType::Int32);
    assert_eq!(m.attributes[0].min, vec![500000.0, 4000000.0, 100.0]);
    assert_eq!(m.attributes[1].histogram, vec![1, 2, 3]);
    assert!(m.sources.is_empty());
}

#[test]
fn reads_json_without_optional_fields() {
    let json = r#"{
      "version": "2.0",
      "points": 10,
      "hierarchy": { "firstChunkSize": 22, "stepSize": 5, "depth": 0 },
      "offset": [0.0, 0.0, 0.0],
      "scale": [0.001, 0.001, 0.001],
      "spacing": 1.0,
      "boundingBox": { "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 1.0] },
      "encoding": "DEFAULT",
      "attributes": [
        { "name": "position", "size": 12, "numElements": 3, "elementSize": 4, "type": "int32" }
      ]
    }"#;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.json");
    std::fs::write(&path, json).unwrap();

    let m = Metadata::read(&path).unwrap();
    assert_eq!(m.name, "");
    assert_eq!(m.description, "");
    assert_eq!(m.projection, "");
    assert!(m.sources.is_empty());
    assert!(m.attributes[0].min.is_empty());
    assert!(m.attributes[0].scale.is_empty());
}

#[test]
fn bad_json_is_a_format_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.json");
    std::fs::write(&path, "{ not json").unwrap();
    let err = Metadata::read(&path).unwrap_err();
    assert!(
        matches!(err, cirrus_core::Error::Format { .. }),
        "expected Error::Format, got {err:?}"
    );
}
```

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --lib format::metadata`
Expected: FAIL to compile with `error[E0412]: cannot find type 'AttributeType' in this scope`.

Run: `cargo test -p cirrus-core --test format_roundtrip`
Expected: FAIL to compile with `error[E0432]: unresolved imports 'cirrus_core::format::metadata::Attribute', ...`.

- [ ] **Step 4: Write the implementation**

Insert this above the `#[cfg(test)] mod tests` block in `crates/cirrus-core/src/format/metadata.rs`:

```rust
//! `metadata.json`: the Potree 2.0 schema plus our `sources` extension,
//! and the quantizer mapping global f64 coordinates to stored i32.

use std::path::Path;
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    /// Always `"2.0"`.
    pub version: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub points: u64,
    #[serde(default)]
    pub projection: String,
    pub hierarchy: HierarchyInfo,
    pub offset: [f64; 3],
    pub scale: [f64; 3],
    pub spacing: f64,
    pub bounding_box: BoundingBox,
    /// Always `"DEFAULT"` (uncompressed) in v1.
    pub encoding: String,
    pub attributes: Vec<Attribute>,
    /// cirrus-core extension: one fingerprint per input file, used for cache validation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceFingerprint>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyInfo {
    pub first_chunk_size: u64,
    pub step_size: u32,
    pub depth: u32,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BoundingBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttributeType {
    Int8,
    Int16,
    Int32,
    Int64,
    Uint8,
    Uint16,
    Uint32,
    Uint64,
    Float,
    Double,
    Undefined,
}

impl AttributeType {
    pub fn element_size(self) -> u32 {
        match self {
            AttributeType::Int8 | AttributeType::Uint8 | AttributeType::Undefined => 1,
            AttributeType::Int16 | AttributeType::Uint16 => 2,
            AttributeType::Int32 | AttributeType::Uint32 | AttributeType::Float => 4,
            AttributeType::Int64 | AttributeType::Uint64 | AttributeType::Double => 8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attribute {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub size: u32,
    pub num_elements: u32,
    pub element_size: u32,
    #[serde(rename = "type")]
    pub attr_type: AttributeType,
    #[serde(default)]
    pub min: Vec<f64>,
    #[serde(default)]
    pub max: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scale: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offset: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub histogram: Vec<i64>,
}

impl Attribute {
    /// Standard attribute: `size = num_elements * element_size`, empty `min`/`max`
    /// (the converter fills them), `scale` all ones, `offset` all zeros.
    pub fn new(name: &str, attr_type: AttributeType, num_elements: u32) -> Self {
        let element_size = attr_type.element_size();
        Attribute {
            name: name.to_string(),
            description: String::new(),
            size: num_elements * element_size,
            num_elements,
            element_size,
            attr_type,
            min: Vec::new(),
            max: Vec::new(),
            scale: vec![1.0; num_elements as usize],
            offset: vec![0.0; num_elements as usize],
            histogram: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SourceFingerprint {
    /// Absolute path with forward slashes.
    pub path: String,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub mtime: i64,
}

/// Canonical path as a string with forward slashes, without the Windows `\\?\` prefix.
fn normalize_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    match s.strip_prefix("//?/") {
        Some(rest) => rest.to_string(),
        None => s,
    }
}

fn mtime_secs(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl SourceFingerprint {
    pub fn of(path: &Path) -> crate::Result<Self> {
        let canonical = std::fs::canonicalize(path)?;
        let meta = std::fs::metadata(&canonical)?;
        Ok(SourceFingerprint {
            path: normalize_path(&canonical),
            size: meta.len(),
            mtime: mtime_secs(&meta),
        })
    }

    /// False if the file is missing or its size or mtime differs.
    pub fn matches_disk(&self) -> bool {
        match std::fs::metadata(Path::new(&self.path)) {
            Ok(meta) => meta.len() == self.size && mtime_secs(&meta) == self.mtime,
            Err(_) => false,
        }
    }
}

impl Metadata {
    /// `path` is `.../metadata.json`.
    pub fn read(path: &Path) -> crate::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        serde_json::from_str(&text).map_err(|e| crate::Error::Format {
            path: path.to_path_buf(),
            detail: format!("metadata.json: {e}"),
        })
    }

    /// Writes pretty JSON.
    pub fn write(&self, path: &Path) -> crate::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(|e| crate::Error::Format {
            path: path.to_path_buf(),
            detail: format!("serializing metadata: {e}"),
        })?;
        std::fs::write(path, text)?;
        Ok(())
    }

    /// Edge length of the cubic root box.
    pub fn cube_edge(&self) -> f64 {
        self.bounding_box.max[0] - self.bounding_box.min[0]
    }

    pub fn level_spacing(&self, level: u32) -> f64 {
        self.spacing / 2f64.powi(level as i32)
    }
}

/// Quantization between global f64 and stored i32.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quantizer {
    pub offset: [f64; 3],
    pub scale: [f64; 3],
}

impl Quantizer {
    pub fn from_metadata(m: &Metadata) -> Self {
        Quantizer { offset: m.offset, scale: m.scale }
    }

    pub fn quantize(&self, p: [f64; 3]) -> [i32; 3] {
        [
            ((p[0] - self.offset[0]) / self.scale[0]).round() as i32,
            ((p[1] - self.offset[1]) / self.scale[1]).round() as i32,
            ((p[2] - self.offset[2]) / self.scale[2]).round() as i32,
        ]
    }

    /// Local coordinates, relative to `Metadata::offset`.
    pub fn dequantize_local(&self, q: [i32; 3]) -> [f32; 3] {
        [
            (q[0] as f64 * self.scale[0]) as f32,
            (q[1] as f64 * self.scale[1]) as f32,
            (q[2] as f64 * self.scale[2]) as f32,
        ]
    }

    pub fn dequantize_global(&self, q: [i32; 3]) -> [f64; 3] {
        [
            q[0] as f64 * self.scale[0] + self.offset[0],
            q[1] as f64 * self.scale[1] + self.offset[1],
            q[2] as f64 * self.scale[2] + self.offset[2],
        ]
    }
}
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --lib format::metadata`
Expected: PASS — `test result: ok. 7 passed; 0 failed`.

Run: `cargo test -p cirrus-core --test format_roundtrip`
Expected: PASS — `test result: ok. 5 passed; 0 failed`.

- [ ] **Step 6: Verify the crate is lint-clean**

```powershell
cargo clippy --all-targets -- -D warnings
```

Expected: no warnings, exit 0.

- [ ] **Step 7: Commit**

```powershell
git add crates/cirrus-core/src/format crates/cirrus-core/tests/format_roundtrip.rs
git commit -m "feat: add metadata types and quantizer" -m "Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

### Task 4: `format/hierarchy.rs` — records, chunking, `encode_hierarchy`

**Files:**
- Create: `crates/cirrus-core/src/format/hierarchy.rs`
- Modify: `crates/cirrus-core/src/format/mod.rs`
- Modify: `crates/cirrus-core/tests/format_roundtrip.rs` (append the hierarchy tests)

**Interfaces:**
- Consumes: `crate::format::node::NodeType` (task 2), `crate::Result`, `crate::Error::Format` (task 1).
- Produces:
  - `pub const NODE_RECORD_SIZE: usize = 22;`
  - `pub use super::node::NodeType;` (so `format::hierarchy::NodeType` is the path the overview names).
  - `NodeRecord { node_type: NodeType, child_mask: u8, num_points: u32, byte_offset: i64, byte_size: i64 }` with `encode(&self) -> [u8; 22]` and `decode(&[u8; 22]) -> Result<Self>`.
  - `pub fn decode_chunk(bytes: &[u8]) -> Result<Vec<NodeRecord>>`.
  - `TreeNode { num_points: u32, byte_offset: i64, byte_size: i64, children: [Option<Box<TreeNode>>; 8] }` with `child_mask`, `is_leaf`, `depth`, `count_nodes`.
  - `EncodedHierarchy { bytes: Vec<u8>, first_chunk_size: u64, depth: u32 }` and `pub fn encode_hierarchy(root: &TreeNode, step_size: u32) -> EncodedHierarchy`.
  - Private helpers used by `encode_hierarchy`: `struct HChunk<'a> { root: &'a TreeNode, root_level: u32, entries: Vec<HEntry<'a>>, byte_offset: i64 }` and `struct HEntry<'a> { node: &'a TreeNode, proxy_chunk: Option<usize> }`.

**Chunking rule implemented here** (from the overview): a chunk rooted at node `R` at level `r` contains every node with level in `[r, r + step_size]`, breadth-first (by level, then child index). Nodes at exactly level `r + step_size` are written as type-2 proxies whose `byte_offset`/`byte_size` point at that node's own chunk inside `hierarchy.bin`; proxies keep their real `child_mask` and `num_points`. The first chunk starts at offset 0.

- [ ] **Step 1: Write the failing unit tests**

Create `crates/cirrus-core/src/format/hierarchy.rs` containing *only* this test module for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_roundtrip_for_all_three_types() {
        let cases = [
            NodeRecord {
                node_type: NodeType::Normal,
                child_mask: 0b1010_0001,
                num_points: 0,
                byte_offset: 0,
                byte_size: 0,
            },
            NodeRecord {
                node_type: NodeType::Leaf,
                child_mask: 0,
                num_points: 4_294_967_295,
                byte_offset: 5_000_000_000,
                byte_size: 1_234_567,
            },
            NodeRecord {
                node_type: NodeType::Proxy,
                child_mask: 0xFF,
                num_points: 10_000,
                byte_offset: 22,
                byte_size: 110,
            },
        ];
        for rec in cases {
            let bytes = rec.encode();
            assert_eq!(bytes.len(), NODE_RECORD_SIZE);
            assert_eq!(NodeRecord::decode(&bytes).unwrap(), rec);
        }
    }

    #[test]
    fn record_encodes_little_endian_in_the_documented_order() {
        let rec = NodeRecord {
            node_type: NodeType::Proxy,
            child_mask: 0x81,
            num_points: 0x0403_0201,
            byte_offset: 0x0807_0605,
            byte_size: 0x0C0B_0A09,
        };
        let bytes = rec.encode();
        assert_eq!(bytes[0], 2);
        assert_eq!(bytes[1], 0x81);
        assert_eq!(&bytes[2..6], &[0x01, 0x02, 0x03, 0x04]);
        assert_eq!(&bytes[6..14], &[0x05, 0x06, 0x07, 0x08, 0, 0, 0, 0]);
        assert_eq!(&bytes[14..22], &[0x09, 0x0A, 0x0B, 0x0C, 0, 0, 0, 0]);
    }

    #[test]
    fn unknown_record_type_is_a_format_error() {
        let mut bytes = [0u8; NODE_RECORD_SIZE];
        bytes[0] = 3;
        let err = NodeRecord::decode(&bytes).unwrap_err();
        assert!(matches!(err, crate::Error::Format { .. }), "got {err:?}");
    }

    #[test]
    fn decode_chunk_rejects_a_partial_record() {
        let bytes = vec![0u8; NODE_RECORD_SIZE + 3];
        let err = decode_chunk(&bytes).unwrap_err();
        assert!(matches!(err, crate::Error::Format { .. }), "got {err:?}");
        assert_eq!(decode_chunk(&[]).unwrap().len(), 0);
    }

    #[test]
    fn tree_node_shape_helpers() {
        let tree = three_level_tree();
        assert_eq!(tree.child_mask(), 0b0000_1001);
        assert!(!tree.is_leaf());
        assert_eq!(tree.depth(), 2);
        assert_eq!(tree.count_nodes(), 4);

        let leaf = TreeNode { num_points: 1, ..Default::default() };
        assert!(leaf.is_leaf());
        assert_eq!(leaf.depth(), 0);
        assert_eq!(leaf.count_nodes(), 1);
        assert_eq!(leaf.child_mask(), 0);
    }

    /// root (children 0 and 3) -> child 0 (child 5) -> grandchild.
    fn three_level_tree() -> TreeNode {
        let grandchild = TreeNode {
            num_points: 30,
            byte_offset: 3800,
            byte_size: 600,
            children: Default::default(),
        };
        let mut child0 = TreeNode {
            num_points: 50,
            byte_offset: 2000,
            byte_size: 1000,
            children: Default::default(),
        };
        child0.children[5] = Some(Box::new(grandchild));
        let child3 = TreeNode {
            num_points: 40,
            byte_offset: 3000,
            byte_size: 800,
            children: Default::default(),
        };
        let mut root = TreeNode {
            num_points: 100,
            byte_offset: 0,
            byte_size: 2000,
            children: Default::default(),
        };
        root.children[0] = Some(Box::new(child0));
        root.children[3] = Some(Box::new(child3));
        root
    }

    #[test]
    fn step_size_one_writes_one_chunk_per_level() {
        let tree = three_level_tree();
        let enc = encode_hierarchy(&tree, 1);

        // 4 real nodes + 3 proxies = 7 records.
        assert_eq!(enc.bytes.len(), 7 * NODE_RECORD_SIZE);
        assert_eq!(enc.first_chunk_size, 3 * NODE_RECORD_SIZE as u64);
        assert_eq!(enc.depth, 2);

        // First chunk: root, then proxies for children 0 and 3.
        let first = decode_chunk(&enc.bytes[..enc.first_chunk_size as usize]).unwrap();
        assert_eq!(first.len(), 3);
        assert_eq!(first[0].node_type, NodeType::Normal);
        assert_eq!(first[0].child_mask, 0b0000_1001);
        assert_eq!(first[0].num_points, 100);
        assert_eq!((first[0].byte_offset, first[0].byte_size), (0, 2000));

        assert_eq!(first[1].node_type, NodeType::Proxy);
        assert_eq!(first[1].child_mask, 0b0010_0000, "proxy keeps its real child mask");
        assert_eq!(first[1].num_points, 50);
        assert_eq!((first[1].byte_offset, first[1].byte_size), (66, 44));

        assert_eq!(first[2].node_type, NodeType::Proxy);
        assert_eq!(first[2].child_mask, 0);
        assert_eq!(first[2].num_points, 40);
        assert_eq!((first[2].byte_offset, first[2].byte_size), (110, 22));

        // Chunk of child 0: the node itself (with its octree.bin range), then a proxy.
        let c0 = decode_chunk(&enc.bytes[66..66 + 44]).unwrap();
        assert_eq!(c0.len(), 2);
        assert_eq!(c0[0].node_type, NodeType::Normal);
        assert_eq!(c0[0].child_mask, 0b0010_0000);
        assert_eq!((c0[0].byte_offset, c0[0].byte_size), (2000, 1000));
        assert_eq!(c0[1].node_type, NodeType::Proxy);
        assert_eq!((c0[1].byte_offset, c0[1].byte_size), (132, 22));

        // Chunk of child 3: a single leaf record.
        let c3 = decode_chunk(&enc.bytes[110..110 + 22]).unwrap();
        assert_eq!(c3.len(), 1);
        assert_eq!(c3[0].node_type, NodeType::Leaf);
        assert_eq!(c3[0].num_points, 40);
        assert_eq!((c3[0].byte_offset, c3[0].byte_size), (3000, 800));

        // Chunk of the grandchild.
        let g = decode_chunk(&enc.bytes[132..132 + 22]).unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].node_type, NodeType::Leaf);
        assert_eq!((g[0].byte_offset, g[0].byte_size), (3800, 600));
    }

    /// A chain of `levels + 1` nodes, each holding one child at index 0.
    fn chain(levels: u32) -> TreeNode {
        let mut node = TreeNode { num_points: 1, byte_offset: 0, byte_size: 20, ..Default::default() };
        for _ in 0..levels {
            let mut parent = TreeNode { num_points: 1, byte_offset: 0, byte_size: 20, ..Default::default() };
            parent.children[0] = Some(Box::new(node));
            node = parent;
        }
        node
    }

    #[test]
    fn step_size_five_puts_levels_zero_to_five_in_the_root_chunk() {
        let tree = chain(7);
        assert_eq!(tree.depth(), 7);
        assert_eq!(tree.count_nodes(), 8);

        let enc = encode_hierarchy(&tree, 5);
        assert_eq!(enc.depth, 7);
        // 8 real nodes + 1 proxy (the level-5 node) = 9 records.
        assert_eq!(enc.bytes.len(), 9 * NODE_RECORD_SIZE);
        assert_eq!(enc.first_chunk_size, 6 * NODE_RECORD_SIZE as u64);

        let first = decode_chunk(&enc.bytes[..enc.first_chunk_size as usize]).unwrap();
        assert_eq!(first.len(), 6, "levels 0..=5");
        for (level, rec) in first.iter().enumerate().take(5) {
            assert_eq!(rec.node_type, NodeType::Normal, "level {level}");
            assert_eq!(rec.child_mask, 1, "level {level}");
        }
        assert_eq!(first[5].node_type, NodeType::Proxy, "level 5 is a proxy");
        assert_eq!(first[5].child_mask, 1, "proxy keeps its child mask");
        assert_eq!((first[5].byte_offset, first[5].byte_size), (132, 66));

        let deep = decode_chunk(&enc.bytes[132..132 + 66]).unwrap();
        assert_eq!(deep.len(), 3, "levels 5..=7");
        assert_eq!(deep[0].node_type, NodeType::Normal);
        assert_eq!(deep[2].node_type, NodeType::Leaf);
    }
}
```

Add the module declaration to `crates/cirrus-core/src/format/mod.rs` (full file after the edit):

```rust
//! Potree 2.0 on-disk format: metadata, hierarchy records, node geometry,
//! and the byte layout of one interleaved point record.

pub mod hierarchy;
pub mod metadata;
pub mod node;
```

- [ ] **Step 2: Write the failing integration test**

Append to `crates/cirrus-core/tests/format_roundtrip.rs`:

```rust
use cirrus_core::format::hierarchy::{
    decode_chunk, encode_hierarchy, NodeType, TreeNode, NODE_RECORD_SIZE,
};

/// Perfect octree: `levels` levels below the root, every node holding all 8 children.
fn full_tree(levels: u32) -> TreeNode {
    let mut node = TreeNode { num_points: 7, byte_offset: 0, byte_size: 140, ..Default::default() };
    for _ in 0..levels {
        let mut parent = TreeNode { num_points: 7, byte_offset: 0, byte_size: 140, ..Default::default() };
        for slot in parent.children.iter_mut() {
            *slot = Some(Box::new(node.clone()));
        }
        node = parent;
    }
    node
}

#[test]
fn every_node_is_reachable_by_walking_the_chunks() {
    let tree = full_tree(3);
    let enc = encode_hierarchy(&tree, 2);
    assert_eq!(enc.depth, 3);

    // Walk chunks exactly as the reader does and count the nodes we see.
    let mut visited = 0usize;
    let mut proxies = 0usize;
    let mut queue = vec![(0usize, enc.first_chunk_size as usize)];
    while let Some((offset, size)) = queue.pop() {
        let records = decode_chunk(&enc.bytes[offset..offset + size]).unwrap();
        for (i, rec) in records.iter().enumerate() {
            if rec.node_type == NodeType::Proxy {
                proxies += 1;
                queue.push((rec.byte_offset as usize, rec.byte_size as usize));
                if i == 0 {
                    panic!("a chunk must never start with a proxy");
                }
            } else {
                visited += 1;
            }
        }
    }
    // Each proxy is re-emitted as the first record of its own chunk, so the
    // non-proxy records count every node exactly once.
    assert_eq!(visited, tree.count_nodes());
    assert_eq!(
        enc.bytes.len() / NODE_RECORD_SIZE,
        tree.count_nodes() + proxies
    );
}
```

- [ ] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --lib format::hierarchy`
Expected: FAIL to compile with `error[E0412]: cannot find type 'NodeRecord' in this scope`.

Run: `cargo test -p cirrus-core --test format_roundtrip`
Expected: FAIL to compile with `error[E0432]: unresolved import 'cirrus_core::format::hierarchy'`.

- [ ] **Step 4: Write the implementation**

Insert this above the `#[cfg(test)] mod tests` block in `crates/cirrus-core/src/format/hierarchy.rs`:

```rust
//! `hierarchy.bin`: 22-byte little-endian node records, grouped into chunks of
//! `stepSize` levels and linked by type-2 proxy records.

use std::collections::VecDeque;
use std::path::PathBuf;

pub use super::node::NodeType;

pub const NODE_RECORD_SIZE: usize = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeRecord {
    pub node_type: NodeType,
    pub child_mask: u8,
    pub num_points: u32,
    /// Into `octree.bin`, or into `hierarchy.bin` for a proxy.
    pub byte_offset: i64,
    pub byte_size: i64,
}

impl NodeRecord {
    pub fn encode(&self) -> [u8; NODE_RECORD_SIZE] {
        let mut out = [0u8; NODE_RECORD_SIZE];
        out[0] = self.node_type as u8;
        out[1] = self.child_mask;
        out[2..6].copy_from_slice(&self.num_points.to_le_bytes());
        out[6..14].copy_from_slice(&self.byte_offset.to_le_bytes());
        out[14..22].copy_from_slice(&self.byte_size.to_le_bytes());
        out
    }

    /// `Error::Format` if the type byte is greater than 2.
    pub fn decode(bytes: &[u8; NODE_RECORD_SIZE]) -> crate::Result<Self> {
        let node_type = match bytes[0] {
            0 => NodeType::Normal,
            1 => NodeType::Leaf,
            2 => NodeType::Proxy,
            other => {
                return Err(crate::Error::Format {
                    path: PathBuf::from("hierarchy.bin"),
                    detail: format!("unknown node type {other}"),
                })
            }
        };
        Ok(NodeRecord {
            node_type,
            child_mask: bytes[1],
            num_points: u32::from_le_bytes(bytes[2..6].try_into().unwrap()),
            byte_offset: i64::from_le_bytes(bytes[6..14].try_into().unwrap()),
            byte_size: i64::from_le_bytes(bytes[14..22].try_into().unwrap()),
        })
    }
}

/// Splits a chunk buffer into records. `Error::Format` if the length is not a
/// multiple of `NODE_RECORD_SIZE`.
pub fn decode_chunk(bytes: &[u8]) -> crate::Result<Vec<NodeRecord>> {
    if bytes.len() % NODE_RECORD_SIZE != 0 {
        return Err(crate::Error::Format {
            path: PathBuf::from("hierarchy.bin"),
            detail: format!(
                "chunk length {} is not a multiple of {NODE_RECORD_SIZE}",
                bytes.len()
            ),
        });
    }
    let mut out = Vec::with_capacity(bytes.len() / NODE_RECORD_SIZE);
    for record in bytes.chunks_exact(NODE_RECORD_SIZE) {
        let array: &[u8; NODE_RECORD_SIZE] = record.try_into().unwrap();
        out.push(NodeRecord::decode(array)?);
    }
    Ok(out)
}

/// Converter-side in-memory tree used to emit `hierarchy.bin`.
#[derive(Debug, Clone, Default)]
pub struct TreeNode {
    pub num_points: u32,
    pub byte_offset: i64,
    pub byte_size: i64,
    pub children: [Option<Box<TreeNode>>; 8],
}

impl TreeNode {
    pub fn child_mask(&self) -> u8 {
        let mut mask = 0u8;
        for (i, child) in self.children.iter().enumerate() {
            if child.is_some() {
                mask |= 1 << i;
            }
        }
        mask
    }

    pub fn is_leaf(&self) -> bool {
        self.children.iter().all(|c| c.is_none())
    }

    /// 0 for a single node.
    pub fn depth(&self) -> u32 {
        self.children
            .iter()
            .flatten()
            .map(|c| c.depth() + 1)
            .max()
            .unwrap_or(0)
    }

    pub fn count_nodes(&self) -> usize {
        1 + self
            .children
            .iter()
            .flatten()
            .map(|c| c.count_nodes())
            .sum::<usize>()
    }
}

pub struct EncodedHierarchy {
    pub bytes: Vec<u8>,
    pub first_chunk_size: u64,
    pub depth: u32,
}

/// One record slot inside a chunk. `proxy_chunk` is `Some(index)` when this
/// node sits at the chunk's bottom level and continues in its own chunk.
struct HEntry<'a> {
    node: &'a TreeNode,
    proxy_chunk: Option<usize>,
}

/// One chunk: the nodes of levels `[root_level, root_level + step]`.
struct HChunk<'a> {
    root: &'a TreeNode,
    root_level: u32,
    entries: Vec<HEntry<'a>>,
    byte_offset: i64,
}

/// Implements the PotreeConverter chunking rule (see the module docs).
pub fn encode_hierarchy(root: &TreeNode, step_size: u32) -> EncodedHierarchy {
    let step = step_size.max(1);

    let mut chunks: Vec<HChunk> = vec![HChunk {
        root,
        root_level: 0,
        entries: Vec::new(),
        byte_offset: 0,
    }];

    // Pass 1: lay out the records of every chunk, creating a new chunk for each proxy.
    let mut ci = 0usize;
    while ci < chunks.len() {
        let chunk_root = chunks[ci].root;
        let root_level = chunks[ci].root_level;
        let mut entries: Vec<HEntry> = Vec::new();
        let mut queue: VecDeque<(&TreeNode, u32)> = VecDeque::new();
        queue.push_back((chunk_root, root_level));
        while let Some((node, level)) = queue.pop_front() {
            if level == root_level + step {
                let chunk_index = chunks.len();
                chunks.push(HChunk {
                    root: node,
                    root_level: level,
                    entries: Vec::new(),
                    byte_offset: 0,
                });
                entries.push(HEntry { node, proxy_chunk: Some(chunk_index) });
            } else {
                entries.push(HEntry { node, proxy_chunk: None });
                for child in node.children.iter().flatten() {
                    queue.push_back((child, level + 1));
                }
            }
        }
        chunks[ci].entries = entries;
        ci += 1;
    }

    // Pass 2: assign byte offsets in chunk order; the first chunk starts at 0.
    let mut offset = 0i64;
    for chunk in chunks.iter_mut() {
        chunk.byte_offset = offset;
        offset += (chunk.entries.len() * NODE_RECORD_SIZE) as i64;
    }

    // Pass 3: emit.
    let mut bytes = Vec::with_capacity(offset as usize);
    for chunk in &chunks {
        for entry in &chunk.entries {
            let record = match entry.proxy_chunk {
                Some(index) => NodeRecord {
                    node_type: NodeType::Proxy,
                    child_mask: entry.node.child_mask(),
                    num_points: entry.node.num_points,
                    byte_offset: chunks[index].byte_offset,
                    byte_size: (chunks[index].entries.len() * NODE_RECORD_SIZE) as i64,
                },
                None => NodeRecord {
                    node_type: if entry.node.is_leaf() {
                        NodeType::Leaf
                    } else {
                        NodeType::Normal
                    },
                    child_mask: entry.node.child_mask(),
                    num_points: entry.node.num_points,
                    byte_offset: entry.node.byte_offset,
                    byte_size: entry.node.byte_size,
                },
            };
            bytes.extend_from_slice(&record.encode());
        }
    }

    EncodedHierarchy {
        bytes,
        first_chunk_size: (chunks[0].entries.len() * NODE_RECORD_SIZE) as u64,
        depth: root.depth(),
    }
}
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --lib format::hierarchy`
Expected: PASS — `test result: ok. 7 passed; 0 failed`.

Run: `cargo test -p cirrus-core --test format_roundtrip`
Expected: PASS — `test result: ok. 6 passed; 0 failed`.

- [ ] **Step 6: Verify the crate is lint-clean**

```powershell
cargo clippy --all-targets -- -D warnings
```

Expected: no warnings, exit 0.

- [ ] **Step 7: Commit**

```powershell
git add crates/cirrus-core/src/format crates/cirrus-core/tests/format_roundtrip.rs
git commit -m "feat: add hierarchy.bin encode and decode" -m "Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

### Task 5: `format/layout.rs` — byte layout of one point record

**Files:**
- Create: `crates/cirrus-core/src/format/layout.rs`
- Modify: `crates/cirrus-core/src/format/mod.rs`

**Interfaces:**
- Consumes: `crate::format::metadata::{Attribute, AttributeType}` (task 3), `crate::Error::Attr` (task 1).
- Produces: `RecordLayout { record_size: usize, position: usize, rgb: Option<usize>, intensity: Option<usize>, normal: Option<usize>, extras: Vec<(String, usize)> }` (`Debug + Clone + PartialEq`) with `from_attributes`, `standard_attributes`, `position_of`, `write_record` exactly as in the overview.

Recognition rules: `"position"` must be `int32` × 3 (otherwise `Error::Attr`); `"rgb"` is `uint16` × 3; `"intensity"` is `uint16` × 1; `"normal"` is `float` × 3. Any other attribute that is `float` × 1 becomes an extra; every other attribute is skipped but still advances the stride by its declared `size`.

- [ ] **Step 1: Write the failing tests**

Create `crates/cirrus-core/src/format/layout.rs` containing *only* this test module for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::metadata::{Attribute, AttributeType};

    #[test]
    fn standard_layout_offsets() {
        let attrs = RecordLayout::standard_attributes(true, true, false, &[]);
        assert_eq!(
            attrs.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["position", "rgb", "intensity"]
        );
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        assert_eq!(layout.record_size, 20);
        assert_eq!(layout.position, 0);
        assert_eq!(layout.rgb, Some(12));
        assert_eq!(layout.intensity, Some(18));
        assert_eq!(layout.normal, None);
        assert!(layout.extras.is_empty());
    }

    #[test]
    fn unknown_attribute_shifts_later_offsets_and_is_not_an_extra() {
        let attrs = vec![
            Attribute::new("position", AttributeType::Int32, 3),
            Attribute::new("rgb", AttributeType::Uint16, 3),
            Attribute::new("classification", AttributeType::Uint8, 1),
            Attribute::new("intensity", AttributeType::Uint16, 1),
        ];
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        assert_eq!(layout.record_size, 21);
        assert_eq!(layout.rgb, Some(12));
        assert_eq!(layout.intensity, Some(19), "shifted by the skipped uint8");
        assert!(
            layout.extras.is_empty(),
            "uint8 attributes are skipped, not carried as extras"
        );
    }

    #[test]
    fn float_scalars_become_extras() {
        let attrs = vec![
            Attribute::new("position", AttributeType::Int32, 3),
            Attribute::new("normal", AttributeType::Float, 3),
            Attribute::new("curvature", AttributeType::Float, 1),
            Attribute::new("gps-time", AttributeType::Double, 1),
            Attribute::new("deviation", AttributeType::Float, 1),
        ];
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        assert_eq!(layout.normal, Some(12));
        assert_eq!(
            layout.extras,
            vec![("curvature".to_string(), 24), ("deviation".to_string(), 36)]
        );
        assert_eq!(layout.record_size, 40);
    }

    #[test]
    fn missing_or_wrong_position_is_an_attr_error() {
        let no_position = vec![Attribute::new("rgb", AttributeType::Uint16, 3)];
        let err = RecordLayout::from_attributes(&no_position).unwrap_err();
        assert!(matches!(err, crate::Error::Attr { .. }), "got {err:?}");

        let wrong_type = vec![Attribute::new("position", AttributeType::Float, 3)];
        let err = RecordLayout::from_attributes(&wrong_type).unwrap_err();
        assert!(matches!(err, crate::Error::Attr { .. }), "got {err:?}");
    }

    #[test]
    fn write_record_then_position_of_roundtrip() {
        let attrs = RecordLayout::standard_attributes(true, true, true, &["curvature".to_string()]);
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        assert_eq!(layout.record_size, 12 + 6 + 2 + 12 + 4);

        let mut out = Vec::new();
        layout.write_record(
            &mut out,
            [-5, 7, 123_456],
            Some([1, 2, 3]),
            Some(4),
            Some([0.5, -0.5, 1.0]),
            &[2.25],
        );
        layout.write_record(&mut out, [1, 2, 3], None, None, None, &[0.0]);

        assert_eq!(out.len(), 2 * layout.record_size);
        assert_eq!(layout.position_of(&out[..layout.record_size]), [-5, 7, 123_456]);
        assert_eq!(layout.position_of(&out[layout.record_size..]), [1, 2, 3]);

        let rgb_at = layout.rgb.unwrap();
        assert_eq!(
            u16::from_le_bytes(out[rgb_at..rgb_at + 2].try_into().unwrap()),
            1
        );
        let extra_at = layout.extras[0].1;
        assert_eq!(
            f32::from_le_bytes(out[extra_at..extra_at + 4].try_into().unwrap()),
            2.25
        );
        // Attributes not supplied stay zeroed.
        let second = &out[layout.record_size..];
        assert_eq!(
            u16::from_le_bytes(second[rgb_at..rgb_at + 2].try_into().unwrap()),
            0
        );
    }
}
```

Add the module declaration to `crates/cirrus-core/src/format/mod.rs` (full file after the edit):

```rust
//! Potree 2.0 on-disk format: metadata, hierarchy records, node geometry,
//! and the byte layout of one interleaved point record.

pub mod hierarchy;
pub mod layout;
pub mod metadata;
pub mod node;
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --lib format::layout`
Expected: FAIL to compile with `error[E0433]: failed to resolve: use of undeclared type 'RecordLayout'`.

- [ ] **Step 3: Write the implementation**

Insert this above the `#[cfg(test)] mod tests` block in `crates/cirrus-core/src/format/layout.rs`:

```rust
//! Byte layout of one interleaved point record, derived from the attribute schema.

use crate::format::metadata::{Attribute, AttributeType};

#[derive(Debug, Clone, PartialEq)]
pub struct RecordLayout {
    pub record_size: usize,
    /// Byte offset of the int32x3 position (the required attribute "position").
    pub position: usize,
    /// "rgb", uint16x3.
    pub rgb: Option<usize>,
    /// "intensity", uint16.
    pub intensity: Option<usize>,
    /// "normal", floatx3.
    pub normal: Option<usize>,
    /// Any other attribute of type float with numElements 1.
    pub extras: Vec<(String, usize)>,
}

impl RecordLayout {
    /// `Error::Attr` if "position" is missing or is not int32x3. Attributes we do
    /// not understand are skipped; their declared `size` still advances the stride.
    pub fn from_attributes(attrs: &[Attribute]) -> crate::Result<Self> {
        let mut offset = 0usize;
        let mut position = None;
        let mut rgb = None;
        let mut intensity = None;
        let mut normal = None;
        let mut extras = Vec::new();

        for a in attrs {
            match a.name.as_str() {
                "position" => {
                    if a.attr_type != AttributeType::Int32 || a.num_elements != 3 {
                        return Err(crate::Error::Attr {
                            name: "position".to_string(),
                            detail: format!(
                                "expected int32 x 3, found {:?} x {}",
                                a.attr_type, a.num_elements
                            ),
                        });
                    }
                    position = Some(offset);
                }
                "rgb" if a.attr_type == AttributeType::Uint16 && a.num_elements == 3 => {
                    rgb = Some(offset);
                }
                "intensity" if a.attr_type == AttributeType::Uint16 && a.num_elements == 1 => {
                    intensity = Some(offset);
                }
                "normal" if a.attr_type == AttributeType::Float && a.num_elements == 3 => {
                    normal = Some(offset);
                }
                _ => {
                    if a.attr_type == AttributeType::Float && a.num_elements == 1 {
                        extras.push((a.name.clone(), offset));
                    }
                }
            }
            offset += a.size as usize;
        }

        let position = position.ok_or_else(|| crate::Error::Attr {
            name: "position".to_string(),
            detail: "attribute schema has no position".to_string(),
        })?;

        Ok(RecordLayout {
            record_size: offset,
            position,
            rgb,
            intensity,
            normal,
            extras,
        })
    }

    /// The schema our converter writes: position, then rgb, intensity, normal,
    /// extras, in that order, keeping only those enabled.
    pub fn standard_attributes(
        rgb: bool,
        intensity: bool,
        normals: bool,
        extras: &[String],
    ) -> Vec<Attribute> {
        let mut attrs = vec![Attribute::new("position", AttributeType::Int32, 3)];
        if rgb {
            attrs.push(Attribute::new("rgb", AttributeType::Uint16, 3));
        }
        if intensity {
            attrs.push(Attribute::new("intensity", AttributeType::Uint16, 1));
        }
        if normals {
            attrs.push(Attribute::new("normal", AttributeType::Float, 3));
        }
        for name in extras {
            attrs.push(Attribute::new(name, AttributeType::Float, 1));
        }
        attrs
    }

    pub fn position_of(&self, record: &[u8]) -> [i32; 3] {
        let o = self.position;
        [
            i32::from_le_bytes(record[o..o + 4].try_into().unwrap()),
            i32::from_le_bytes(record[o + 4..o + 8].try_into().unwrap()),
            i32::from_le_bytes(record[o + 8..o + 12].try_into().unwrap()),
        ]
    }

    /// Appends one record to `out`. `extras.len()` must equal `self.extras.len()`.
    /// Attributes present in the layout but passed as `None` are left zeroed.
    pub fn write_record(
        &self,
        out: &mut Vec<u8>,
        pos: [i32; 3],
        rgb: Option<[u16; 3]>,
        intensity: Option<u16>,
        normal: Option<[f32; 3]>,
        extras: &[f32],
    ) {
        debug_assert_eq!(extras.len(), self.extras.len(), "extras count mismatch");
        let start = out.len();
        out.resize(start + self.record_size, 0);
        let record = &mut out[start..];

        let o = self.position;
        record[o..o + 4].copy_from_slice(&pos[0].to_le_bytes());
        record[o + 4..o + 8].copy_from_slice(&pos[1].to_le_bytes());
        record[o + 8..o + 12].copy_from_slice(&pos[2].to_le_bytes());

        if let (Some(o), Some(c)) = (self.rgb, rgb) {
            record[o..o + 2].copy_from_slice(&c[0].to_le_bytes());
            record[o + 2..o + 4].copy_from_slice(&c[1].to_le_bytes());
            record[o + 4..o + 6].copy_from_slice(&c[2].to_le_bytes());
        }
        if let (Some(o), Some(i)) = (self.intensity, intensity) {
            record[o..o + 2].copy_from_slice(&i.to_le_bytes());
        }
        if let (Some(o), Some(n)) = (self.normal, normal) {
            record[o..o + 4].copy_from_slice(&n[0].to_le_bytes());
            record[o + 4..o + 8].copy_from_slice(&n[1].to_le_bytes());
            record[o + 8..o + 12].copy_from_slice(&n[2].to_le_bytes());
        }
        for ((_, o), value) in self.extras.iter().zip(extras) {
            record[*o..*o + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --lib format::layout`
Expected: PASS — `test result: ok. 5 passed; 0 failed`.

- [ ] **Step 5: Verify the whole crate is green and lint-clean**

```powershell
cargo test -p cirrus-core
cargo clippy --all-targets -- -D warnings
```

Expected: all test binaries report `ok`; clippy prints no warnings.

- [ ] **Step 6: Commit**

```powershell
git add crates/cirrus-core/src/format
git commit -m "feat: add point record layout" -m "Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

### Task 6: `reader/node_data.rs` — deinterleave one node

**Files:**
- Create: `crates/cirrus-core/src/reader/node_data.rs`
- Modify: `crates/cirrus-core/src/reader/mod.rs`

**Interfaces:**
- Consumes: `crate::format::layout::RecordLayout` (task 5), `crate::format::metadata::Quantizer` (task 3).
- Produces: `NodeData { positions: Vec<[f32; 3]>, rgb: Option<Vec<[u16; 3]>>, intensity: Option<Vec<u16>>, normals: Option<Vec<[f32; 3]>>, extras: Vec<(String, Vec<f32>)> }` with `len`, `is_empty`, and `decode(bytes: &[u8], layout: &RecordLayout, quantizer: &Quantizer) -> NodeData`. Derives `Debug + Clone + Default + PartialEq` (the overview lists no derives; `Default` is needed by `Octree::read_node` for empty nodes, the rest are for tests).
- Positions are **local**: `q * scale`, relative to `Metadata::offset`.

- [ ] **Step 1: Write the failing tests**

Create `crates/cirrus-core/src/reader/node_data.rs` containing *only* this test module for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::layout::RecordLayout;
    use crate::format::metadata::Quantizer;

    fn quantizer() -> Quantizer {
        Quantizer {
            offset: [500000.0, 4000000.0, 100.0],
            scale: [0.001, 0.001, 0.001],
        }
    }

    #[test]
    fn decode_deinterleaves_every_attribute() {
        let attrs =
            RecordLayout::standard_attributes(true, true, false, &["curvature".to_string()]);
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        let q = quantizer();

        let points: [([f64; 3], [u16; 3], u16, f32); 3] = [
            ([500000.0, 4000000.0, 100.0], [10, 20, 30], 40, 0.5),
            ([500001.5, 4000002.25, 103.125], [11, 21, 31], 41, -1.25),
            ([500123.456, 4000987.654, 187.5], [12, 22, 32], 42, 2.0),
        ];

        let mut bytes = Vec::new();
        for (xyz, rgb, intensity, curvature) in points {
            layout.write_record(
                &mut bytes,
                q.quantize(xyz),
                Some(rgb),
                Some(intensity),
                None,
                &[curvature],
            );
        }
        assert_eq!(bytes.len(), 3 * layout.record_size);

        let data = NodeData::decode(&bytes, &layout, &q);
        assert_eq!(data.len(), 3);
        assert!(!data.is_empty());
        assert!(data.normals.is_none(), "normal is not in the schema");
        assert_eq!(data.extras.len(), 1);
        assert_eq!(data.extras[0].0, "curvature");

        for (i, (xyz, rgb, intensity, curvature)) in points.iter().enumerate() {
            assert_eq!(data.positions[i], q.dequantize_local(q.quantize(*xyz)));
            for a in 0..3 {
                let global = data.positions[i][a] as f64 + q.offset[a];
                assert!(
                    (global - xyz[a]).abs() <= 0.01,
                    "point {i} axis {a}: {global} vs {}",
                    xyz[a]
                );
            }
            assert_eq!(data.rgb.as_ref().unwrap()[i], *rgb);
            assert_eq!(data.intensity.as_ref().unwrap()[i], *intensity);
            assert_eq!(data.extras[0].1[i], *curvature);
        }
    }

    #[test]
    fn decode_keeps_normals_when_the_schema_has_them() {
        let attrs = RecordLayout::standard_attributes(false, false, true, &[]);
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        let q = quantizer();
        let mut bytes = Vec::new();
        layout.write_record(&mut bytes, [1, 2, 3], None, None, Some([0.0, 1.0, -1.0]), &[]);

        let data = NodeData::decode(&bytes, &layout, &q);
        assert_eq!(data.len(), 1);
        assert!(data.rgb.is_none());
        assert!(data.intensity.is_none());
        assert_eq!(data.normals.unwrap()[0], [0.0, 1.0, -1.0]);
    }

    #[test]
    fn decode_of_an_empty_slice_yields_no_points() {
        let attrs = RecordLayout::standard_attributes(true, true, false, &[]);
        let layout = RecordLayout::from_attributes(&attrs).unwrap();
        let data = NodeData::decode(&[], &layout, &quantizer());
        assert_eq!(data.len(), 0);
        assert!(data.is_empty());
        assert_eq!(data.rgb, Some(Vec::new()));
    }
}
```

`crates/cirrus-core/src/reader/mod.rs` (full file after the edit):

```rust
//! Memory-mapped reader over a Potree 2.0 octree directory.

pub mod node_data;

pub use node_data::NodeData;
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --lib reader::node_data`
Expected: FAIL to compile with `error[E0433]: failed to resolve: use of undeclared type 'NodeData'`.

- [ ] **Step 3: Write the implementation**

Insert this above the `#[cfg(test)] mod tests` block in `crates/cirrus-core/src/reader/node_data.rs`:

```rust
//! Deinterleaved point attributes for one node.

use crate::format::layout::RecordLayout;
use crate::format::metadata::Quantizer;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeData {
    /// Local coordinates: `q * scale`, relative to `Metadata::offset`.
    pub positions: Vec<[f32; 3]>,
    pub rgb: Option<Vec<[u16; 3]>>,
    pub intensity: Option<Vec<u16>>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub extras: Vec<(String, Vec<f32>)>,
}

impl NodeData {
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Splits `bytes` into records of `layout.record_size` and deinterleaves them.
    /// Trailing bytes that do not form a whole record are ignored; `Octree::read_node`
    /// rejects such a node before calling this.
    pub fn decode(bytes: &[u8], layout: &RecordLayout, quantizer: &Quantizer) -> NodeData {
        if layout.record_size == 0 {
            return NodeData::default();
        }
        let count = bytes.len() / layout.record_size;

        let mut positions = Vec::with_capacity(count);
        let mut rgb = layout.rgb.map(|_| Vec::with_capacity(count));
        let mut intensity = layout.intensity.map(|_| Vec::with_capacity(count));
        let mut normals = layout.normal.map(|_| Vec::with_capacity(count));
        let mut extras: Vec<(String, Vec<f32>)> = layout
            .extras
            .iter()
            .map(|(name, _)| (name.clone(), Vec::with_capacity(count)))
            .collect();

        for record in bytes.chunks_exact(layout.record_size) {
            positions.push(quantizer.dequantize_local(layout.position_of(record)));

            if let (Some(o), Some(out)) = (layout.rgb, rgb.as_mut()) {
                out.push([
                    u16::from_le_bytes(record[o..o + 2].try_into().unwrap()),
                    u16::from_le_bytes(record[o + 2..o + 4].try_into().unwrap()),
                    u16::from_le_bytes(record[o + 4..o + 6].try_into().unwrap()),
                ]);
            }
            if let (Some(o), Some(out)) = (layout.intensity, intensity.as_mut()) {
                out.push(u16::from_le_bytes(record[o..o + 2].try_into().unwrap()));
            }
            if let (Some(o), Some(out)) = (layout.normal, normals.as_mut()) {
                out.push([
                    f32::from_le_bytes(record[o..o + 4].try_into().unwrap()),
                    f32::from_le_bytes(record[o + 4..o + 8].try_into().unwrap()),
                    f32::from_le_bytes(record[o + 8..o + 12].try_into().unwrap()),
                ]);
            }
            for ((_, o), (_, out)) in layout.extras.iter().zip(extras.iter_mut()) {
                out.push(f32::from_le_bytes(record[*o..*o + 4].try_into().unwrap()));
            }
        }

        NodeData {
            positions,
            rgb,
            intensity,
            normals,
            extras,
        }
    }
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --lib reader::node_data`
Expected: PASS — `test result: ok. 3 passed; 0 failed`.

- [ ] **Step 5: Verify the crate is lint-clean**

```powershell
cargo clippy --all-targets -- -D warnings
```

Expected: no warnings, exit 0.

- [ ] **Step 6: Commit**

```powershell
git add crates/cirrus-core/src/reader
git commit -m "feat: add node data deinterleave" -m "Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

### Task 7: `reader/octree.rs` — open, lazy hierarchy, read, traverse

**Files:**
- Create: `crates/cirrus-core/src/reader/octree.rs`
- Create: `crates/cirrus-core/tests/reader.rs`
- Modify: `crates/cirrus-core/src/reader/mod.rs`
- Modify: `crates/cirrus-core/src/lib.rs`

**Interfaces:**
- Consumes: `format::metadata::{Metadata, Quantizer}`, `format::layout::RecordLayout`, `format::hierarchy::{decode_chunk, NodeRecord, NODE_RECORD_SIZE}`, `format::node::{Aabb, Node, NodeId, NodeType}`, `reader::node_data::NodeData`.
- Produces:
  - `pub enum Descend { Yes, No }` (derives `Debug + Clone + Copy + PartialEq + Eq` so `traverse` and tests can compare it).
  - `pub struct Octree` with `open(dir: &Path) -> Result<Self>`, `metadata() -> &Metadata`, `layout() -> &RecordLayout`, `quantizer() -> &Quantizer`, `root() -> NodeId`, `node(id) -> Node`, `node_name(id) -> String`, `children(id) -> impl Iterator<Item = NodeId>`, `read_node(id) -> Result<NodeData>`, `traverse(visit: impl FnMut(&Node) -> Descend)`, `node_count_loaded() -> usize`.
  - Private: `struct NodeSlot { node: Node, first_child: u32 }`, `fn expand_chunk(nodes: &mut Vec<NodeSlot>, start: usize, records: &[NodeRecord])`, `Octree::ensure_expanded(&self, id: NodeId) -> crate::Result<()>`.
- Storage: `nodes: RwLock<Vec<NodeSlot>>` (children of one node are contiguous — the k-th set bit of `child_mask` is `first_child + k`), `hierarchy: Mutex<File>`, `data: Mmap` over `octree.bin`.

- [ ] **Step 1: Write the failing integration tests**

Create `crates/cirrus-core/tests/reader.rs`. `write_test_octree` is the only way to get an octree on disk until plan 04 exists, so it is spelled out in full here and uses nothing but `format/` APIs.

```rust
use std::collections::HashSet;
use std::path::Path;

use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{
    Attribute, AttributeType, BoundingBox, HierarchyInfo, Metadata, Quantizer,
};
use cirrus_core::format::node::{Aabb, NodeType};
use cirrus_core::{Descend, Octree};

/// Shape of the synthetic tree: point count plus (child index, subtree) pairs.
struct NodeSpec {
    num_points: u32,
    children: Vec<(u8, NodeSpec)>,
}

fn leaf(num_points: u32) -> NodeSpec {
    NodeSpec { num_points, children: Vec::new() }
}

/// root, 8 children, 4 grandchildren = 13 nodes, 364 points.
fn test_spec() -> NodeSpec {
    NodeSpec {
        num_points: 10,
        children: vec![
            (0, NodeSpec { num_points: 20, children: vec![(0, leaf(40)), (3, leaf(41))] }),
            (1, leaf(21)),
            (2, leaf(22)),
            (3, leaf(23)),
            (4, leaf(24)),
            (5, leaf(25)),
            (6, leaf(26)),
            (7, NodeSpec { num_points: 27, children: vec![(2, leaf(42)), (6, leaf(43))] }),
        ],
    }
}

fn count_points(spec: &NodeSpec) -> u64 {
    u64::from(spec.num_points) + spec.children.iter().map(|(_, c)| count_points(c)).sum::<u64>()
}

/// Writes the records of one node into `data` and returns its `TreeNode`.
/// Point `k` of a node with `n` points sits at `min + size * (k + 0.5) / n`,
/// so every point is strictly inside the node box.
fn build_node(
    spec: &NodeSpec,
    bbox: Aabb,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    data: &mut Vec<u8>,
) -> TreeNode {
    let byte_offset = data.len() as i64;
    let size = bbox.size();
    for k in 0..spec.num_points {
        let t = (f64::from(k) + 0.5) / f64::from(spec.num_points);
        let global = [
            bbox.min[0] + size[0] * t,
            bbox.min[1] + size[1] * t,
            bbox.min[2] + size[2] * t,
        ];
        layout.write_record(
            data,
            quantizer.quantize(global),
            Some([k as u16, 1, 2]),
            Some(k as u16),
            None,
            &[],
        );
    }
    let byte_size = data.len() as i64 - byte_offset;

    let mut node = TreeNode {
        num_points: spec.num_points,
        byte_offset,
        byte_size,
        children: Default::default(),
    };
    for (index, child) in &spec.children {
        node.children[*index as usize] = Some(Box::new(build_node(
            child,
            bbox.child(*index),
            layout,
            quantizer,
            data,
        )));
    }
    node
}

/// Writes a complete octree directory (metadata.json, hierarchy.bin, octree.bin).
fn write_test_octree(dir: &Path, step_size: u32) -> (Metadata, TreeNode) {
    std::fs::create_dir_all(dir).unwrap();

    let attributes = RecordLayout::standard_attributes(true, true, false, &[]);
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let offset = [1000.0, 2000.0, 3000.0];
    let quantizer = Quantizer { offset, scale: [0.001, 0.001, 0.001] };
    let bbox = Aabb::new([1000.0, 2000.0, 3000.0], [1064.0, 2064.0, 3064.0]);

    let spec = test_spec();
    let mut data = Vec::new();
    let tree = build_node(&spec, bbox, &layout, &quantizer, &mut data);
    let encoded = encode_hierarchy(&tree, step_size);

    std::fs::write(dir.join("octree.bin"), &data).unwrap();
    std::fs::write(dir.join("hierarchy.bin"), &encoded.bytes).unwrap();

    let metadata = Metadata {
        version: "2.0".to_string(),
        name: "test".to_string(),
        description: String::new(),
        points: count_points(&spec),
        projection: String::new(),
        hierarchy: HierarchyInfo {
            first_chunk_size: encoded.first_chunk_size,
            step_size,
            depth: encoded.depth,
        },
        offset,
        scale: [0.001, 0.001, 0.001],
        spacing: 0.5,
        bounding_box: BoundingBox { min: bbox.min, max: bbox.max },
        encoding: "DEFAULT".to_string(),
        attributes,
        sources: Vec::new(),
    };
    metadata.write(&dir.join("metadata.json")).unwrap();
    (metadata, tree)
}

#[test]
fn octree_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Octree>();
}

#[test]
fn open_reads_metadata_and_the_first_chunk() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    let (metadata, _) = write_test_octree(&dir, 1);

    let octree = Octree::open(&dir).unwrap();
    assert_eq!(octree.metadata().points, 364);
    assert_eq!(octree.metadata(), &metadata);
    assert_eq!(octree.layout().record_size, 20);
    assert_eq!(octree.quantizer().offset, [1000.0, 2000.0, 3000.0]);

    let root = octree.node(octree.root());
    assert_eq!(root.num_points, 10);
    assert_eq!(root.level, 0);
    assert_eq!(root.parent, None);
    assert_eq!(root.child_mask, 0xFF);
    assert_eq!(root.node_type, NodeType::Normal);
    assert_eq!(octree.node_name(octree.root()), "r");
    // Root plus its 8 children (still proxies) are the only loaded nodes.
    assert_eq!(octree.node_count_loaded(), 9);
}

#[test]
fn children_have_potree_boxes_names_and_levels() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    let octree = Octree::open(&dir).unwrap();

    let root_bbox = octree.node(octree.root()).bbox;
    let children: Vec<_> = octree.children(octree.root()).collect();
    assert_eq!(children.len(), 8);
    for (index, id) in children.iter().enumerate() {
        let node = octree.node(*id);
        assert_eq!(node.child_index, index as u8);
        assert_eq!(node.level, 1);
        assert_eq!(node.parent, Some(octree.root()));
        assert_eq!(node.bbox, root_bbox.child(index as u8));
        assert_eq!(node.num_points, 20 + index as u32);
        assert_eq!(octree.node_name(*id), format!("r{index}"));
    }

    let grandchildren: Vec<_> = octree.children(children[0]).collect();
    assert_eq!(grandchildren.len(), 2);
    assert_eq!(octree.node_name(grandchildren[0]), "r00");
    assert_eq!(octree.node_name(grandchildren[1]), "r03");
    assert_eq!(octree.node(grandchildren[1]).bbox, root_bbox.child(0).child(3));
    assert_eq!(octree.node(grandchildren[1]).level, 2);
}

#[test]
fn proxy_chunks_expand_only_when_children_are_asked_for() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    let octree = Octree::open(&dir).unwrap();

    assert_eq!(octree.node_count_loaded(), 9);
    let first_child = octree.children(octree.root()).next().unwrap();
    assert_eq!(octree.node(first_child).node_type, NodeType::Proxy);

    let grandchildren = octree.children(first_child).count();
    assert_eq!(grandchildren, 2);
    assert_eq!(octree.node_count_loaded(), 11, "two grandchildren appended");
    assert_eq!(octree.node(first_child).node_type, NodeType::Normal);

    // Expanding twice must not append the same children again.
    assert_eq!(octree.children(first_child).count(), 2);
    assert_eq!(octree.node_count_loaded(), 11);
}

#[test]
fn traverse_visits_every_node_exactly_once() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    let (_, tree) = write_test_octree(&dir, 1);
    let octree = Octree::open(&dir).unwrap();

    let mut names = Vec::new();
    octree.traverse(|node| {
        names.push(octree.node_name(node.id));
        Descend::Yes
    });

    assert_eq!(names.len(), tree.count_nodes());
    assert_eq!(names.len(), 13);
    let unique: HashSet<&String> = names.iter().collect();
    assert_eq!(unique.len(), names.len(), "duplicate visit in {names:?}");
    assert_eq!(names[0], "r", "pre-order starts at the root");
    assert_eq!(names[1], "r0");
    assert_eq!(names[2], "r00");
    assert_eq!(names[3], "r03");
    assert_eq!(names[4], "r1");
}

#[test]
fn descend_no_stops_at_the_root() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    let octree = Octree::open(&dir).unwrap();

    let mut visited = 0;
    octree.traverse(|_| {
        visited += 1;
        Descend::No
    });
    assert_eq!(visited, 1);
}

#[test]
fn read_node_returns_every_point_inside_the_node_box() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    let octree = Octree::open(&dir).unwrap();

    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    assert_eq!(ids.len(), 13);

    let offset = octree.metadata().offset;
    let mut total = 0u64;
    for id in ids {
        let node = octree.node(id);
        let data = octree.read_node(id).unwrap();
        assert_eq!(data.len(), node.num_points as usize, "node {}", octree.node_name(id));
        assert_eq!(data.rgb.as_ref().unwrap().len(), data.len());
        assert_eq!(data.intensity.as_ref().unwrap().len(), data.len());
        total += u64::from(node.num_points);

        for p in &data.positions {
            let global = [
                f64::from(p[0]) + offset[0],
                f64::from(p[1]) + offset[1],
                f64::from(p[2]) + offset[2],
            ];
            assert!(
                node.bbox.contains(global),
                "point {global:?} outside {:?} of node {}",
                node.bbox,
                octree.node_name(id)
            );
        }
    }
    assert_eq!(total, octree.metadata().points);
}

#[test]
fn missing_hierarchy_file_is_an_io_error() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    std::fs::remove_file(dir.join("hierarchy.bin")).unwrap();

    let err = Octree::open(&dir).unwrap_err();
    assert!(matches!(err, cirrus_core::Error::Io(_)), "got {err:?}");
}

#[test]
fn byte_size_not_a_multiple_of_the_record_size_is_a_format_error() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);

    // Widen the record schema behind the data's back: 20-byte records, 24-byte layout.
    let path = dir.join("metadata.json");
    let mut metadata = Metadata::read(&path).unwrap();
    metadata
        .attributes
        .push(Attribute::new("curvature", AttributeType::Float, 1));
    metadata.write(&path).unwrap();

    let octree = Octree::open(&dir).unwrap();
    assert_eq!(octree.layout().record_size, 24);
    let err = octree.read_node(octree.root()).unwrap_err();
    assert!(matches!(err, cirrus_core::Error::Format { .. }), "got {err:?}");
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --test reader`
Expected: FAIL to compile with `error[E0432]: unresolved imports 'cirrus_core::Descend', 'cirrus_core::Octree'`.

- [ ] **Step 3: Write the reader**

Create `crates/cirrus-core/src/reader/octree.rs`:

```rust
//! The octree handle: metadata, a lazily expanded node table, and a memory map
//! of `octree.bin`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use memmap2::Mmap;

use crate::format::hierarchy::{decode_chunk, NodeRecord, NODE_RECORD_SIZE};
use crate::format::layout::RecordLayout;
use crate::format::metadata::{Metadata, Quantizer};
use crate::format::node::{Aabb, Node, NodeId, NodeType};
use crate::reader::node_data::NodeData;

/// Result of visiting a node during `Octree::traverse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Descend {
    Yes,
    No,
}

/// One entry of the node table. Children of a node are contiguous: the k-th set
/// bit of `node.child_mask` is the node at `first_child + k`.
#[derive(Debug, Clone, Copy)]
struct NodeSlot {
    node: Node,
    first_child: u32,
}

pub struct Octree {
    dir: PathBuf,
    metadata: Metadata,
    layout: RecordLayout,
    quantizer: Quantizer,
    hierarchy: Mutex<File>,
    nodes: RwLock<Vec<NodeSlot>>,
    data: Mmap,
}

/// Compile-time proof that one handle can be shared by renderer and rayon threads.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Octree>();
};

/// Applies a decoded hierarchy chunk to the node table, starting at `start`
/// (the chunk root, already present in `nodes`). Record 0 applies to the chunk
/// root itself; children are appended breadth-first, exactly like Potree's
/// `parseHierarchy`, so record `i` always describes the `i`-th appended node.
fn expand_chunk(nodes: &mut Vec<NodeSlot>, start: usize, records: &[NodeRecord]) {
    let mut order: Vec<usize> = Vec::with_capacity(records.len());
    order.push(start);

    let mut i = 0usize;
    while i < order.len() && i < records.len() {
        let record = records[i];
        let index = order[i];

        {
            let slot = &mut nodes[index];
            slot.node.node_type = record.node_type;
            slot.node.child_mask = record.child_mask;
            slot.node.num_points = record.num_points;
            slot.node.byte_offset = record.byte_offset;
            slot.node.byte_size = record.byte_size;
        }

        // A proxy's children live in its own chunk; do not create them here.
        if record.node_type != NodeType::Proxy && record.child_mask != 0 {
            let parent = nodes[index].node;
            nodes[index].first_child = nodes.len() as u32;
            for child_index in 0..8u8 {
                if record.child_mask & (1 << child_index) == 0 {
                    continue;
                }
                let child = Node {
                    id: NodeId(nodes.len() as u32),
                    parent: Some(parent.id),
                    level: parent.level + 1,
                    child_index,
                    bbox: parent.bbox.child(child_index),
                    num_points: 0,
                    child_mask: 0,
                    node_type: NodeType::Proxy,
                    byte_offset: 0,
                    byte_size: 0,
                };
                order.push(nodes.len());
                nodes.push(NodeSlot { node: child, first_child: 0 });
            }
        }
        i += 1;
    }
}

impl Octree {
    /// Reads `metadata.json` and the first hierarchy chunk, and memory-maps `octree.bin`.
    pub fn open(dir: &Path) -> crate::Result<Self> {
        let metadata = Metadata::read(&dir.join("metadata.json"))?;
        let layout = RecordLayout::from_attributes(&metadata.attributes)?;
        let quantizer = Quantizer::from_metadata(&metadata);

        let hierarchy_path = dir.join("hierarchy.bin");
        let first_chunk_size = metadata.hierarchy.first_chunk_size as usize;
        if first_chunk_size == 0 || first_chunk_size % NODE_RECORD_SIZE != 0 {
            return Err(crate::Error::Format {
                path: hierarchy_path,
                detail: format!(
                    "firstChunkSize {first_chunk_size} is not a positive multiple of {NODE_RECORD_SIZE}"
                ),
            });
        }
        let mut hierarchy_file = File::open(&hierarchy_path)?;
        let mut buffer = vec![0u8; first_chunk_size];
        hierarchy_file.read_exact(&mut buffer)?;
        let records = decode_chunk(&buffer)?;

        let data_file = File::open(dir.join("octree.bin"))?;
        // Safety: the mapping is read-only and the file is not modified while open.
        let data = unsafe { Mmap::map(&data_file)? };

        let root = Node {
            id: NodeId(0),
            parent: None,
            level: 0,
            child_index: 0,
            bbox: Aabb::new(metadata.bounding_box.min, metadata.bounding_box.max),
            num_points: 0,
            child_mask: 0,
            node_type: NodeType::Proxy,
            byte_offset: 0,
            byte_size: 0,
        };
        let mut nodes = vec![NodeSlot { node: root, first_child: 0 }];
        expand_chunk(&mut nodes, 0, &records);

        Ok(Octree {
            dir: dir.to_path_buf(),
            metadata,
            layout,
            quantizer,
            hierarchy: Mutex::new(hierarchy_file),
            nodes: RwLock::new(nodes),
            data,
        })
    }

    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    pub fn layout(&self) -> &RecordLayout {
        &self.layout
    }

    pub fn quantizer(&self) -> &Quantizer {
        &self.quantizer
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    pub fn node(&self, id: NodeId) -> Node {
        self.nodes.read().unwrap()[id.0 as usize].node
    }

    /// `"r"`, `"r0"`, `"r07"` — walks the parent chain.
    pub fn node_name(&self, id: NodeId) -> String {
        let nodes = self.nodes.read().unwrap();
        let mut digits = Vec::new();
        let mut current = id;
        while let Some(parent) = nodes[current.0 as usize].node.parent {
            digits.push(nodes[current.0 as usize].node.child_index);
            current = parent;
        }
        let mut name = String::with_capacity(digits.len() + 1);
        name.push('r');
        for &digit in digits.iter().rev() {
            name.push((b'0' + digit) as char);
        }
        name
    }

    pub fn node_count_loaded(&self) -> usize {
        self.nodes.read().unwrap().len()
    }

    /// Reads and applies this node's hierarchy chunk if it is still a proxy.
    fn ensure_expanded(&self, id: NodeId) -> crate::Result<()> {
        let (byte_offset, byte_size) = {
            let nodes = self.nodes.read().unwrap();
            let node = nodes[id.0 as usize].node;
            if node.node_type != NodeType::Proxy {
                return Ok(());
            }
            (node.byte_offset, node.byte_size)
        };

        if byte_offset < 0 || byte_size <= 0 || byte_size % NODE_RECORD_SIZE as i64 != 0 {
            return Err(crate::Error::Format {
                path: self.dir.join("hierarchy.bin"),
                detail: format!(
                    "proxy chunk at {byte_offset} of size {byte_size} is not a positive multiple of {NODE_RECORD_SIZE}"
                ),
            });
        }

        let mut buffer = vec![0u8; byte_size as usize];
        {
            let mut file = self.hierarchy.lock().unwrap();
            file.seek(SeekFrom::Start(byte_offset as u64))?;
            file.read_exact(&mut buffer)?;
        }
        let records = decode_chunk(&buffer)?;

        let mut nodes = self.nodes.write().unwrap();
        // Another thread may have expanded this node while we were reading.
        if nodes[id.0 as usize].node.node_type != NodeType::Proxy {
            return Ok(());
        }
        expand_chunk(&mut nodes, id.0 as usize, &records);
        Ok(())
    }

    /// Children in child-index order, expanding this node's hierarchy chunk on demand.
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> {
        if let Err(e) = self.ensure_expanded(id) {
            log::warn!("cannot expand hierarchy chunk of node {}: {e}", id.0);
        }
        let (child_mask, first_child) = {
            let nodes = self.nodes.read().unwrap();
            let slot = nodes[id.0 as usize];
            if slot.node.node_type == NodeType::Proxy {
                (0, 0)
            } else {
                (slot.node.child_mask, slot.first_child)
            }
        };
        (0..8u8)
            .filter(move |i| child_mask & (1 << i) != 0)
            .enumerate()
            .map(move |(k, _)| NodeId(first_child + k as u32))
    }

    /// Slices this node's records out of the memory map and deinterleaves them.
    pub fn read_node(&self, id: NodeId) -> crate::Result<NodeData> {
        self.ensure_expanded(id)?;
        let node = self.node(id);

        if node.byte_offset < 0 || node.byte_size < 0 {
            return Err(crate::Error::Format {
                path: self.dir.join("octree.bin"),
                detail: format!(
                    "node {} has a negative byte range ({}, {})",
                    id.0, node.byte_offset, node.byte_size
                ),
            });
        }
        if node.byte_size == 0 {
            return Ok(NodeData::default());
        }
        if node.byte_size as usize % self.layout.record_size != 0 {
            return Err(crate::Error::Format {
                path: self.dir.join("octree.bin"),
                detail: format!(
                    "node {} byte_size {} is not a multiple of the record size {}",
                    id.0, node.byte_size, self.layout.record_size
                ),
            });
        }
        let start = node.byte_offset as usize;
        let end = start + node.byte_size as usize;
        if end > self.data.len() {
            return Err(crate::Error::Format {
                path: self.dir.join("octree.bin"),
                detail: format!(
                    "node {} range {start}..{end} exceeds the file length {}",
                    id.0,
                    self.data.len()
                ),
            });
        }

        Ok(NodeData::decode(
            &self.data[start..end],
            &self.layout,
            &self.quantizer,
        ))
    }

    /// Depth-first, pre-order, children in index order. Returning `Descend::No`
    /// skips the visited node's subtree.
    pub fn traverse(&self, mut visit: impl FnMut(&Node) -> Descend) {
        let mut stack = vec![self.root()];
        while let Some(id) = stack.pop() {
            let node = self.node(id);
            if visit(&node) == Descend::Yes {
                let children: Vec<NodeId> = self.children(id).collect();
                for child in children.into_iter().rev() {
                    stack.push(child);
                }
            }
        }
    }
}
```

- [ ] **Step 4: Export the reader**

`crates/cirrus-core/src/reader/mod.rs` (full file after the edit):

```rust
//! Memory-mapped reader over a Potree 2.0 octree directory.

pub mod node_data;
pub mod octree;

pub use node_data::NodeData;
pub use octree::{Descend, Octree};
```

`crates/cirrus-core/src/lib.rs` (full file after the edit):

```rust
//! `cirrus-core`: Potree 2.0 octree format types, a memory-mapped reader,
//! input sources, and the out-of-core converter.

pub mod convert;
pub mod error;
pub mod format;
pub mod reader;
pub mod source;

pub use error::{Error, Result};
pub use format::node::{Aabb, Node, NodeId};
pub use reader::{Descend, NodeData, Octree};
```

- [ ] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --test reader`
Expected: PASS — `test result: ok. 9 passed; 0 failed`.

- [ ] **Step 6: Verify the whole crate is green and lint-clean**

```powershell
cargo test -p cirrus-core
cargo clippy --all-targets -- -D warnings
```

Expected: every test binary reports `ok`; clippy prints no warnings.

- [ ] **Step 7: Commit**

```powershell
git add crates/cirrus-core/src crates/cirrus-core/tests/reader.rs
git commit -m "feat: add memory-mapped octree reader" -m "Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

### Task 8: PotreeConverter compatibility fixture (read direction)

**Files:**
- Create: `scripts/fetch-potree-fixture.ps1`
- Create: `scripts/fetch-potree-fixture.sh`
- Create: `crates/cirrus-core/tests/potree_compat.rs`
- Verify (do not edit): `.gitignore`

**Interfaces:**
- Consumes: `Octree::open`, `metadata()`, `traverse`, `node`, `node_name`, `read_node`, `layout()` (task 7).
- Produces: a gitignored fixture at **repo-root** `tests/fixtures/external/lion.octree` and an `#[ignore]` test that reads it.

**Fixture location.** The existing `.gitignore` line is `/tests/fixtures/external/`, and the leading slash anchors it at the repository root — it does **not** cover `crates/cirrus-core/tests/`. So the scripts write to the repo-root `tests/fixtures/external/` and the test resolves that path from `CARGO_MANIFEST_DIR`. Do not add a second ignore rule.

**Why this test earns its place:** PotreeConverter emits attributes we do not model (`intensity` we do, but also `returnNumber`, `numberOfReturns`, `classification`, `scanAngleRank`, `userData`, `pointSourceId`, `gps-time`). Reading its output exercises the "unknown attribute is skipped but still advances the stride" path of `RecordLayout::from_attributes` against real bytes.

- [ ] **Step 1: Verify the ignore rule already covers the fixture**

```powershell
git check-ignore -v tests/fixtures/external/lion.octree/metadata.json
```

Expected: `.gitignore:8:/tests/fixtures/external/	tests/fixtures/external/lion.octree/metadata.json` (the line number may differ). If the command prints nothing, stop and report it — do not add a duplicate rule without checking why.

- [ ] **Step 2: Write the PowerShell fetch script**

Create `scripts/fetch-potree-fixture.ps1`:

```powershell
#requires -Version 5.1
<#
    Downloads the Potree compatibility fixture and converts it with
    PotreeConverter 2.1.3 into tests/fixtures/external/lion.octree.
    Everything it writes is gitignored. Re-running skips work already done.
#>
$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$external = Join-Path $repoRoot "tests\fixtures\external"
New-Item -ItemType Directory -Force -Path $external | Out-Null

$lazUrl = "https://raw.githubusercontent.com/potree/potree/develop/pointclouds/lion_takanawa.copc.laz"
$laz = Join-Path $external "lion_takanawa.copc.laz"
if (Test-Path $laz) {
    Write-Host "point cloud already downloaded"
} else {
    Write-Host "downloading lion_takanawa.copc.laz"
    Invoke-WebRequest -Uri $lazUrl -OutFile $laz
}

$zipUrl = "https://github.com/potree/PotreeConverter/releases/download/2.1.3/PotreeConverter_2.1.3_x64_windows.zip"
$zip = Join-Path $external "PotreeConverter_2.1.3_x64_windows.zip"
if (Test-Path $zip) {
    Write-Host "PotreeConverter archive already downloaded"
} else {
    Write-Host "downloading PotreeConverter 2.1.3"
    Invoke-WebRequest -Uri $zipUrl -OutFile $zip
}

$toolDir = Join-Path $external "PotreeConverter_2.1.3_x64_windows"
if (-not (Test-Path $toolDir)) {
    Write-Host "unpacking PotreeConverter"
    Expand-Archive -Path $zip -DestinationPath $toolDir -Force
}

$exe = Get-ChildItem -Path $toolDir -Filter "PotreeConverter.exe" -Recurse | Select-Object -First 1
if (-not $exe) {
    throw "PotreeConverter.exe not found under $toolDir"
}

$out = Join-Path $external "lion.octree"
if (Test-Path (Join-Path $out "metadata.json")) {
    Write-Host "fixture already converted: $out"
    exit 0
}
Write-Host "converting fixture with $($exe.FullName)"
& $exe.FullName $laz -o $out
if ($LASTEXITCODE -ne 0) {
    throw "PotreeConverter failed with exit code $LASTEXITCODE"
}
Write-Host "fixture ready: $out"
Write-Host "run: cargo test -p cirrus-core --test potree_compat -- --ignored"
```

- [ ] **Step 3: Write the shell fetch script**

Create `scripts/fetch-potree-fixture.sh`:

```bash
#!/usr/bin/env bash
# Downloads the Potree compatibility fixture and converts it with
# PotreeConverter 2.1.2 (the last Linux release) into
# tests/fixtures/external/lion.octree. Everything it writes is gitignored.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
external="$repo_root/tests/fixtures/external"
mkdir -p "$external"

laz_url="https://raw.githubusercontent.com/potree/potree/develop/pointclouds/lion_takanawa.copc.laz"
laz="$external/lion_takanawa.copc.laz"
if [ -f "$laz" ]; then
    echo "point cloud already downloaded"
else
    echo "downloading lion_takanawa.copc.laz"
    curl -L --fail -o "$laz" "$laz_url"
fi

zip_url="https://github.com/potree/PotreeConverter/releases/download/2.1.2/PotreeConverter_2.1.2_x64_linux.zip"
zip="$external/PotreeConverter_2.1.2_x64_linux.zip"
if [ -f "$zip" ]; then
    echo "PotreeConverter archive already downloaded"
else
    echo "downloading PotreeConverter 2.1.2"
    curl -L --fail -o "$zip" "$zip_url"
fi

tool_dir="$external/PotreeConverter_2.1.2_x64_linux"
if [ ! -d "$tool_dir" ]; then
    echo "unpacking PotreeConverter"
    unzip -q -o "$zip" -d "$tool_dir"
fi

exe="$(find "$tool_dir" -type f -name PotreeConverter | head -n 1)"
if [ -z "$exe" ]; then
    echo "PotreeConverter binary not found under $tool_dir" >&2
    exit 1
fi
chmod +x "$exe"

out="$external/lion.octree"
if [ -f "$out/metadata.json" ]; then
    echo "fixture already converted: $out"
    exit 0
fi
echo "converting fixture with $exe"
"$exe" "$laz" -o "$out"
echo "fixture ready: $out"
echo "run: cargo test -p cirrus-core --test potree_compat -- --ignored"
```

- [ ] **Step 4: Write the compatibility test**

Create `crates/cirrus-core/tests/potree_compat.rs`:

```rust
//! Reads a real PotreeConverter 2.1.x octree.
//!
//! Ignored by default: run `scripts/fetch-potree-fixture.ps1` (Windows) or
//! `scripts/fetch-potree-fixture.sh` (Linux) first, then
//! `cargo test -p cirrus-core --test potree_compat -- --ignored`.

use std::path::{Path, PathBuf};

use cirrus_core::{Descend, Octree};

fn fixture_dir() -> PathBuf {
    // crates/cirrus-core -> repo root -> tests/fixtures/external
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/external/lion.octree")
}

#[test]
#[ignore = "needs the PotreeConverter fixture; see scripts/fetch-potree-fixture.*"]
fn reads_a_potree_converter_octree() {
    let dir = fixture_dir();
    if !dir.join("metadata.json").exists() {
        panic!(
            "fixture missing at {}: run scripts/fetch-potree-fixture.ps1 (Windows) or \
             scripts/fetch-potree-fixture.sh (Linux) first",
            dir.display()
        );
    }

    let octree = Octree::open(&dir).expect("open the PotreeConverter fixture");
    let metadata = octree.metadata().clone();
    assert_eq!(metadata.version, "2.0");
    assert!(metadata.points > 0);

    // PotreeConverter emits attributes we do not model (returnNumber,
    // classification, gps-time, ...). They must be skipped without breaking
    // the stride, and rgb must still be found.
    let layout = octree.layout().clone();
    assert!(layout.rgb.is_some(), "fixture is expected to carry rgb");
    assert_eq!(layout.position, 0);
    assert!(
        layout.record_size > 12 + 6,
        "record size {} suggests attributes were dropped from the stride",
        layout.record_size
    );

    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    assert!(ids.len() > 1, "fixture should have more than one node");

    let scale = metadata.scale;
    let offset = metadata.offset;
    let mut total = 0u64;
    for id in ids {
        let node = octree.node(id);
        total += u64::from(node.num_points);

        let data = octree.read_node(id).expect("read node");
        assert_eq!(
            data.len(),
            node.num_points as usize,
            "node {} point count",
            octree.node_name(id)
        );
        assert!(
            data.rgb.as_ref().is_some_and(|c| c.len() == data.len()),
            "node {} is missing rgb",
            octree.node_name(id)
        );

        for p in &data.positions {
            let global = [
                f64::from(p[0]) + offset[0],
                f64::from(p[1]) + offset[1],
                f64::from(p[2]) + offset[2],
            ];
            for a in 0..3 {
                assert!(
                    global[a] >= node.bbox.min[a] - scale[a]
                        && global[a] <= node.bbox.max[a] + scale[a],
                    "node {} point {global:?} outside {:?} on axis {a}",
                    octree.node_name(id),
                    node.bbox
                );
            }
        }
    }

    assert_eq!(
        total, metadata.points,
        "sum of node point counts must equal metadata.points"
    );
}
```

- [ ] **Step 5: Confirm the test is skipped without the fixture**

Run: `cargo test -p cirrus-core --test potree_compat`
Expected: PASS with `test result: ok. 0 passed; 0 failed; 1 ignored`.

- [ ] **Step 6: Fetch the fixture and run the test**

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-potree-fixture.ps1
cargo test -p cirrus-core --test potree_compat -- --ignored
```

Expected: the script prints `fixture ready: ...\tests\fixtures\external\lion.octree`, then the test reports `test result: ok. 1 passed; 0 failed`.

(On Linux: `bash scripts/fetch-potree-fixture.sh` then the same cargo command.)

- [ ] **Step 7: Confirm nothing from the fixture is staged**

```powershell
git status --short
```

Expected: only `scripts/` and `crates/cirrus-core/tests/potree_compat.rs` appear; nothing under `tests/fixtures/external/`.

- [ ] **Step 8: Commit**

```powershell
git add scripts/fetch-potree-fixture.ps1 scripts/fetch-potree-fixture.sh crates/cirrus-core/tests/potree_compat.rs
git commit -m "test: add PotreeConverter compat fixture" -m "Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

### Task 9: Read benchmarks and BENCH.md

**Files:**
- Create: `crates/cirrus-core/benches/read_node.rs`
- Create: `crates/cirrus-core/benches/hierarchy.rs`
- Create: `BENCH.md`
- Modify: `crates/cirrus-core/Cargo.toml` (append the `[[bench]]` entries)

**Interfaces:**
- Consumes: `format/` writers and `Octree` (tasks 2–7).
- Produces: two criterion benchmarks. Benches cannot import test helpers, so each file carries its own complete octree writer.

- [ ] **Step 1: Declare the benches**

Append to `crates/cirrus-core/Cargo.toml`:

```toml
[[bench]]
name = "read_node"
harness = false

[[bench]]
name = "hierarchy"
harness = false
```

- [ ] **Step 2: Write the `read_node` benchmark**

Create `crates/cirrus-core/benches/read_node.rs`:

```rust
//! `read_node` throughput on a 50k-point node from the page cache.
//! Definition of done (spec 7.2): under 2 ms.

use std::hint::black_box;
use std::path::Path;

use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{BoundingBox, HierarchyInfo, Metadata, Quantizer};
use cirrus_core::format::node::Aabb;
use cirrus_core::Octree;
use criterion::{criterion_group, criterion_main, Criterion};

/// Writes a single-node octree holding `num_points` points spread through a 64 m cube.
fn write_single_node_octree(dir: &Path, num_points: u32) {
    std::fs::create_dir_all(dir).unwrap();

    let attributes = RecordLayout::standard_attributes(true, true, false, &[]);
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let offset = [1000.0, 2000.0, 3000.0];
    let quantizer = Quantizer { offset, scale: [0.001, 0.001, 0.001] };
    let bbox = Aabb::new([1000.0, 2000.0, 3000.0], [1064.0, 2064.0, 3064.0]);
    let size = bbox.size();

    let mut data = Vec::with_capacity(num_points as usize * layout.record_size);
    for k in 0..num_points {
        let t = (f64::from(k) + 0.5) / f64::from(num_points);
        let global = [
            bbox.min[0] + size[0] * t,
            bbox.min[1] + size[1] * t,
            bbox.min[2] + size[2] * t,
        ];
        layout.write_record(
            &mut data,
            quantizer.quantize(global),
            Some([k as u16, 1, 2]),
            Some(k as u16),
            None,
            &[],
        );
    }

    let tree = TreeNode {
        num_points,
        byte_offset: 0,
        byte_size: data.len() as i64,
        children: Default::default(),
    };
    let encoded = encode_hierarchy(&tree, 5);

    std::fs::write(dir.join("octree.bin"), &data).unwrap();
    std::fs::write(dir.join("hierarchy.bin"), &encoded.bytes).unwrap();

    let metadata = Metadata {
        version: "2.0".to_string(),
        name: "bench".to_string(),
        description: String::new(),
        points: u64::from(num_points),
        projection: String::new(),
        hierarchy: HierarchyInfo {
            first_chunk_size: encoded.first_chunk_size,
            step_size: 5,
            depth: encoded.depth,
        },
        offset,
        scale: [0.001, 0.001, 0.001],
        spacing: 0.5,
        bounding_box: BoundingBox { min: bbox.min, max: bbox.max },
        encoding: "DEFAULT".to_string(),
        attributes,
        sources: Vec::new(),
    };
    metadata.write(&dir.join("metadata.json")).unwrap();
}

fn bench_read_node(c: &mut Criterion) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bench.octree");
    write_single_node_octree(&dir, 50_000);

    let octree = Octree::open(&dir).unwrap();
    let root = octree.root();
    // Warm the page cache so we measure decode, not the first fault.
    assert_eq!(octree.read_node(root).unwrap().len(), 50_000);

    c.bench_function("read_node_50k", |b| {
        b.iter(|| {
            let data = octree.read_node(black_box(root)).unwrap();
            black_box(data.len())
        })
    });
}

fn bench_open(c: &mut Criterion) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bench.octree");
    write_single_node_octree(&dir, 50_000);

    c.bench_function("open_single_node", |b| {
        b.iter(|| {
            let octree = Octree::open(black_box(&dir)).unwrap();
            black_box(octree.node_count_loaded())
        })
    });
}

criterion_group!(benches, bench_read_node, bench_open);
criterion_main!(benches);
```

- [ ] **Step 3: Write the hierarchy expansion benchmark**

Create `crates/cirrus-core/benches/hierarchy.rs`:

```rust
//! Cost of expanding proxy chunks: `children()` over a freshly opened octree
//! whose every level-1 node is a proxy (stepSize 1).

use std::hint::black_box;
use std::path::Path;

use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{BoundingBox, HierarchyInfo, Metadata, Quantizer};
use cirrus_core::format::node::Aabb;
use cirrus_core::Octree;
use criterion::{criterion_group, criterion_main, BatchSize, Criterion};

const POINTS_PER_NODE: u32 = 100;

/// Appends `n` points spread through `bbox` and returns their `(byte_offset, byte_size)`.
fn append_points(
    data: &mut Vec<u8>,
    bbox: Aabb,
    n: u32,
    layout: &RecordLayout,
    quantizer: &Quantizer,
) -> (i64, i64) {
    let byte_offset = data.len() as i64;
    let size = bbox.size();
    for k in 0..n {
        let t = (f64::from(k) + 0.5) / f64::from(n);
        let global = [
            bbox.min[0] + size[0] * t,
            bbox.min[1] + size[1] * t,
            bbox.min[2] + size[2] * t,
        ];
        layout.write_record(
            data,
            quantizer.quantize(global),
            Some([k as u16, 1, 2]),
            Some(k as u16),
            None,
            &[],
        );
    }
    (byte_offset, data.len() as i64 - byte_offset)
}

/// Writes a 3-level full octree (1 + 8 + 64 nodes) with `stepSize` 1, so every
/// level-1 node is a proxy that `children()` has to read from hierarchy.bin.
fn write_full_octree(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();

    let attributes = RecordLayout::standard_attributes(true, true, false, &[]);
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let offset = [1000.0, 2000.0, 3000.0];
    let quantizer = Quantizer { offset, scale: [0.001, 0.001, 0.001] };
    let bbox = Aabb::new([1000.0, 2000.0, 3000.0], [1064.0, 2064.0, 3064.0]);

    let mut data = Vec::new();
    let (root_offset, root_size) =
        append_points(&mut data, bbox, POINTS_PER_NODE, &layout, &quantizer);
    let mut root = TreeNode {
        num_points: POINTS_PER_NODE,
        byte_offset: root_offset,
        byte_size: root_size,
        children: Default::default(),
    };

    for ci in 0..8u8 {
        let child_box = bbox.child(ci);
        let (child_offset, child_size) =
            append_points(&mut data, child_box, POINTS_PER_NODE, &layout, &quantizer);
        let mut child = TreeNode {
            num_points: POINTS_PER_NODE,
            byte_offset: child_offset,
            byte_size: child_size,
            children: Default::default(),
        };
        for gi in 0..8u8 {
            let (g_offset, g_size) = append_points(
                &mut data,
                child_box.child(gi),
                POINTS_PER_NODE,
                &layout,
                &quantizer,
            );
            child.children[gi as usize] = Some(Box::new(TreeNode {
                num_points: POINTS_PER_NODE,
                byte_offset: g_offset,
                byte_size: g_size,
                children: Default::default(),
            }));
        }
        root.children[ci as usize] = Some(Box::new(child));
    }

    let encoded = encode_hierarchy(&root, 1);
    std::fs::write(dir.join("octree.bin"), &data).unwrap();
    std::fs::write(dir.join("hierarchy.bin"), &encoded.bytes).unwrap();

    let metadata = Metadata {
        version: "2.0".to_string(),
        name: "bench".to_string(),
        description: String::new(),
        points: u64::from(POINTS_PER_NODE) * 73,
        projection: String::new(),
        hierarchy: HierarchyInfo {
            first_chunk_size: encoded.first_chunk_size,
            step_size: 1,
            depth: encoded.depth,
        },
        offset,
        scale: [0.001, 0.001, 0.001],
        spacing: 0.5,
        bounding_box: BoundingBox { min: bbox.min, max: bbox.max },
        encoding: "DEFAULT".to_string(),
        attributes,
        sources: Vec::new(),
    };
    metadata.write(&dir.join("metadata.json")).unwrap();
}

fn bench_expand_proxy_chunks(c: &mut Criterion) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bench.octree");
    write_full_octree(&dir);

    c.bench_function("expand_8_proxy_chunks", |b| {
        b.iter_batched(
            // Setup is untimed: a fresh handle whose level-1 nodes are proxies.
            || Octree::open(&dir).unwrap(),
            |octree| {
                let mut seen = 0usize;
                for child in octree.children(octree.root()) {
                    seen += octree.children(child).count();
                }
                assert_eq!(seen, 64);
                black_box(seen)
            },
            BatchSize::SmallInput,
        )
    });
}

criterion_group!(benches, bench_expand_proxy_chunks);
criterion_main!(benches);
```

- [ ] **Step 4: Verify the benches compile and are lint-clean**

```powershell
cargo bench -p cirrus-core --no-run
cargo clippy --all-targets -- -D warnings
```

Expected: both benchmark binaries build; clippy prints no warnings.

- [ ] **Step 5: Create BENCH.md**

Create `BENCH.md`:

````markdown
# Benchmarks

Criterion benchmarks for `cirrus-core`. Run them with:

```
cargo bench -p cirrus-core
```

HTML reports land in `target/criterion/`. Numbers below are the criterion mean;
fill a new row after each run rather than overwriting history.

## Definition of done (spec §7)

| Target | Value |
|---|---|
| `Octree::open` | < 50 ms |
| `read_node` of a 50k-point node (page cache warm) | < 2 ms |
| Convert throughput, LAS | >= 3M points/s (plan 04) |
| Convert throughput, LAZ | >= 1.5M points/s (plan 04) |

## Results

| Date | Machine | Bench | Mean | Target | Pass |
|---|---|---|---|---|---|
| _to fill after `cargo bench`_ | | `read_node_50k` | | < 2 ms | |
| _to fill after `cargo bench`_ | | `open_single_node` | | < 50 ms | |
| _to fill after `cargo bench`_ | | `expand_8_proxy_chunks` | | — (baseline) | |

`expand_8_proxy_chunks` has no target yet; it is recorded as the baseline for
the hierarchy-expansion regression gate, which is added once the numbers
stabilise (spec §6).

Benches added by later plans: `convert.rs` (10M synthetic points, plan 04).
````

- [ ] **Step 6: Run the benchmarks and record the numbers**

```powershell
cargo bench -p cirrus-core
```

Expected: criterion prints one block per benchmark, e.g. `read_node_50k    time:   [1.23 ms 1.25 ms 1.28 ms]`. Copy the three means into the `## Results` table in `BENCH.md`, filling the date, machine, and a `yes`/`no` in the Pass column against the target. If `read_node_50k` exceeds 2 ms or `open_single_node` exceeds 50 ms, record the number anyway and report it — do not tune the code inside this task.

- [ ] **Step 7: Final verification of the whole plan**

```powershell
cargo test -p cirrus-core
cargo clippy --all-targets -- -D warnings
```

Expected: `format_roundtrip`, `reader`, and the unit tests all report `ok`; `potree_compat` reports `1 ignored`; clippy prints no warnings.

- [ ] **Step 8: Commit**

```powershell
git add crates/cirrus-core/Cargo.toml crates/cirrus-core/benches BENCH.md
git commit -m "bench: add read_node and hierarchy benches" -m "Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>`nClaude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Deviations from the overview and spec

Recorded here so plans 02–04 can rely on them.

1. **`NodeType` lives in `format/node.rs`**, not `format/hierarchy.rs` (task 2). `Node` needs it and `node.rs` is written first; `hierarchy.rs` re-exports it with `pub use super::node::NodeType;`, so the path `format::hierarchy::NodeType` named by the overview still resolves.
2. **`Octree::node` returns `Node` by value** (overview) rather than `&Node` (spec §3.2). The node table lives behind an `RwLock`, so no reference can outlive the guard. `Node` is `Copy`.
3. **`Descend` and `NodeData` carry derives** the overview does not list (`Descend`: `Debug + Clone + Copy + PartialEq + Eq`; `NodeData`: `Debug + Clone + Default + PartialEq`). `traverse` compares `Descend`, and `read_node` returns `NodeData::default()` for an empty node.
4. **`children()` swallows expansion errors** with `log::warn!` and yields nothing, because the overview's signature returns `impl Iterator`, not `Result`. `read_node` calls the same private `ensure_expanded` and *does* return the error, so no corruption is silently ignored on the path that matters.
5. **The compatibility fixture lives at repo-root `tests/fixtures/external/`**, not under `crates/cirrus-core/tests/`, because the existing `.gitignore` rule `/tests/fixtures/external/` is anchored at the repository root. Adding a crate-local copy of the rule was explicitly avoided.
6. **`RecordLayout::from_attributes` advances the stride by the attribute's declared `size` field**, not by `num_elements * element_size`. For everything our converter writes the two are equal; trusting the file's own stride is what keeps unknown PotreeConverter attributes aligned.
