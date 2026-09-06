# cirrus-core Plan 03: In-Memory Chunk Indexer and Sampler

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Spec:** `docs/superpowers/specs/round-01/2026-09-03-cirrus-core-design.md` (§2.4, §4.4 steps 1–3, §6 unit + property items)
**Shared contract:** `docs/superpowers/plans/round-01/2026-09-04-cirrus-core-00-overview.md` — authoritative for every type name and signature used here.
**Depends on:** Plan 01 only (`Aabb`, `RecordLayout`, `Quantizer`, `Error`). Independent of Plan 02 — the two can run in parallel.

**Goal:** Build the pure in-memory, single-threaded octree indexer for one chunk: split nodes top-down by counting sort, then sample bottom-up with a 128³ occupancy grid so every point ends up in exactly one node.

**Architecture:** Two files. `convert/sampler.rs` owns `OccupancyGrid`, a 128³ bitset (32 768 `u64` words) reused across nodes; its cell edge equals the node's level spacing exactly. `convert/indexer.rs` owns `ChunkNode` (a plain owned tree holding raw interleaved record bytes), a private `split` that partitions a node's records into 8 children with a two-pass counting sort, and `sample_children_into` / `index_chunk` which walk the tree post-order lifting one point per grid cell from children into their parent. No I/O, no threads, no allocation beyond the record buffers.

**Tech Stack:** Rust 2021 (rustc ≥ 1.85), `proptest` 1.9 for the property test. No new dependencies.

## Global Constraints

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

---

## File Structure

| File | Responsibility |
|---|---|
| `crates/cirrus-core/src/convert/mod.rs` | Declares `sampler` and `indexer`, re-exports their public items. Plan 04 adds `bounds`, `chunker`, `writer`, `merge`, `progress`, `cache` to the same file. |
| `crates/cirrus-core/src/convert/sampler.rs` | `GRID_SIZE`, `OccupancyGrid` (128³ bitset, test-and-set) + unit tests. |
| `crates/cirrus-core/src/convert/indexer.rs` | `IndexParams`, `ChunkNode`, private `split`, `sample_children_into`, `index_chunk` + unit tests. |
| `crates/cirrus-core/tests/indexer_props.rs` | proptest invariants from spec §6 + determinism check. |
| `crates/cirrus-core/tests/convert_surface.rs` | Smoke test that plan 04 can reach the whole `convert::` surface from outside the crate. |
| `crates/cirrus-core/src/lib.rs` | Modify: `pub mod convert;` replaces plan 01's placeholder. |

## What plan 03 consumes from plan 01 (exact, do not re-derive)

Plan 01's `src/format/mod.rs` declares `pub mod hierarchy; pub mod layout; pub mod metadata; pub mod node;`. All paths below are module-qualified and work whether or not `format/mod.rs` also re-exports these names.

```rust
// crate::format::node
pub struct Aabb { pub min: [f64; 3], pub max: [f64; 3] }   // Debug + Clone + Copy + PartialEq
impl Aabb {
    pub fn new(min: [f64; 3], max: [f64; 3]) -> Self;
    pub fn size(&self) -> [f64; 3];
    pub fn center(&self) -> [f64; 3];
    pub fn contains(&self, p: [f64; 3]) -> bool;    // min <= p <= max on all axes
    pub fn child(&self, index: u8) -> Aabb;          // bit2 = x, bit1 = y, bit0 = z
    pub fn child_index_of(&self, p: [f64; 3]) -> u8; // p >= center on an axis → that axis' bit set
}

// crate::format::layout
pub struct RecordLayout { pub record_size: usize, pub position: usize, /* rgb, intensity, normal, extras */ }
impl RecordLayout {
    pub fn from_attributes(attrs: &[Attribute]) -> crate::Result<Self>;
    pub fn standard_attributes(rgb: bool, intensity: bool, normals: bool, extras: &[String]) -> Vec<Attribute>;
    pub fn position_of(&self, record: &[u8]) -> [i32; 3];
    pub fn write_record(&self, out: &mut Vec<u8>, pos: [i32; 3], rgb: Option<[u16; 3]>,
                        intensity: Option<u16>, normal: Option<[f32; 3]>, extras: &[f32]);
}

// crate::format::metadata
pub struct Quantizer { pub offset: [f64; 3], pub scale: [f64; 3] }
impl Quantizer {
    pub fn quantize(&self, p: [f64; 3]) -> [i32; 3];
    pub fn dequantize_local(&self, q: [i32; 3]) -> [f32; 3];
}
```

## Design notes an implementer must not rediscover

1. **Coordinates are local.** `ChunkNode::bbox` and every position handled in this plan are *local* — relative to `metadata.offset` — because that is what `Quantizer::dequantize_local` produces. Global coordinates never appear in this plan.
2. **`dequantize_local` returns `[f32; 3]`, everything else takes `[f64; 3]`.** One private helper (`local_pos`) does the widening in exactly one place. Local magnitudes are bounded by the cube edge (≤ 1000 m in practice), where f32 ulp is ~6e-5 m — an order of magnitude below the 1e-3 m quantization step, so the widened value never crosses a cell or child boundary that the quantized value did not already cross.
3. **A node's grid cell edge equals its level spacing exactly.** Cell edge = `node_edge / 128` and `node_edge = root_edge / 2^level`, so cell edge = `(root_edge / 128) / 2^level` = `spacing / 2^level`. That is why `try_occupy` takes the node's own bbox and no explicit spacing argument.
4. **Points can land marginally outside the root bbox.** `quantize` rounds, so a point at the cube's max face can quantize to `edge + scale/2`. That is why `try_occupy` clamps the cell index to `0..=127` instead of asserting, and why the property test's containment check carries a one-`scale` tolerance.
5. **Peak memory during a split is 2× the node.** See Task 2, Step 3.

## Two deliberate deviations from a literal reading of the spec

Read these before Task 3 — they change what the tests assert.

**(a) Spec §6 says "inner-node points pairwise ≥ 0.9 × level spacing apart". A first-come occupancy grid does not guarantee that.** Two points in *adjacent* cells can be arbitrarily close (both hugging the shared face). Only a true Poisson-disk sampler (distance check against a neighbourhood of accepted points) gives a pairwise distance bound, and the overview pins `OccupancyGrid` to a bare `Vec<u64>` bitset with a test-and-set `try_occupy` — it stores no positions, so it cannot do a distance check. The exact invariant the specified sampler provides is:

> **No two points held by the same node fall in the same cell of that node's 128³ grid.**

Tests assert that (it is what §2.4 "passing a Poisson-disk-like grid test at spacing / 2^l" actually means for this implementation), plus the true distance corollary: any two points of a node are either ≥ 0.9 × level spacing apart *or* in cells that touch. Upgrading `OccupancyGrid` to a real Poisson-disk sampler is a format-compatible change and belongs in a later plan if profiling of viewer quality demands it — it is out of scope here.

**(b) A child emptied by sampling is pruned only if it is itself a leaf.** The parent's grid is exactly 2× coarser than the child's (one parent cell covers 2³ child cells), so a sparse inner child whose own points happen to land in distinct, still-free parent cells can be emptied completely while it still owns children. Pruning it would orphan its subtree. So the rule is: **drop a child that has zero records *and* no children of its own; keep an emptied child that still has children** (it is written later with `num_points = 0` and a non-zero `child_mask`, which is valid in `hierarchy.bin`). The invariant that *does* hold — and is asserted in debug builds — is that a node always keeps ≥ 1 point at the moment it samples, because every child is non-empty at that moment and the first point offered to a freshly cleared grid always passes.

**(c) Minor:** the overview writes `#[derive(Debug, Default)] pub struct ChunkNode`. `Aabb` (plan 01) does not implement `Default`, so the derive would not compile. `ChunkNode` gets a hand-written `Default` impl instead — same public contract, no edit to plan 01's files.

---

## Task 1: Occupancy grid

**Files:**
- Create: `crates/cirrus-core/src/convert/sampler.rs`
- Create/Modify: `crates/cirrus-core/src/convert/mod.rs`
- Modify: `crates/cirrus-core/src/lib.rs`
- Test: `crates/cirrus-core/src/convert/sampler.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `crate::format::node::Aabb` — `Aabb::new`, `Aabb::size`.
- Produces: `pub const GRID_SIZE: usize = 128;`, `pub struct OccupancyGrid` with `new()`, `clear(&mut self)`, `try_occupy(&mut self, bbox: &Aabb, local_pos: [f64; 3]) -> bool`, and `impl Default`.

- [x] **Step 1: Wire the module in so the file compiles**

Plan 01 left `crates/cirrus-core/src/convert/mod.rs` as a placeholder. Overwrite it with exactly:

```rust
//! Converter passes.
//!
//! Plan 03 lands the in-memory indexer and sampler; plan 04 adds bounds,
//! chunker, writer, merge, progress and cache modules alongside them.

pub mod sampler;

pub use sampler::OccupancyGrid;
```

Then confirm `src/lib.rs` declares the module:

Run: `grep -n "pub mod convert;" crates/cirrus-core/src/lib.rs`
Expected: one line, e.g. `12:pub mod convert;`. If the grep prints nothing, add `pub mod convert;` to `src/lib.rs` directly after the `pub mod source;` line.

- [x] **Step 2: Write the failing tests**

Create `crates/cirrus-core/src/convert/sampler.rs` containing only the test module for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::node::Aabb;

    fn unit_cube() -> Aabb {
        Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])
    }

    #[test]
    fn grid_has_one_bit_per_cell() {
        assert_eq!(GRID_SIZE, 128);
        assert_eq!(GRID_WORDS, 32_768);
        assert_eq!(OccupancyGrid::new().bits.len(), GRID_WORDS);
    }

    #[test]
    fn first_point_in_a_cell_is_kept() {
        let mut grid = OccupancyGrid::new();
        assert!(grid.try_occupy(&unit_cube(), [0.5, 0.5, 0.5]));
    }

    #[test]
    fn second_point_in_the_same_cell_is_rejected() {
        let mut grid = OccupancyGrid::new();
        let bbox = unit_cube();
        // Cell edge is 1/128 = 0.0078125, so +0.001 stays inside cell 64.
        assert!(grid.try_occupy(&bbox, [0.5, 0.5, 0.5]));
        assert!(!grid.try_occupy(&bbox, [0.501, 0.501, 0.501]));
    }

    #[test]
    fn neighbouring_cells_are_kept() {
        let mut grid = OccupancyGrid::new();
        let bbox = unit_cube();
        let cell = 1.0 / GRID_SIZE as f64;
        assert!(grid.try_occupy(&bbox, [0.5, 0.5, 0.5]));
        assert!(grid.try_occupy(&bbox, [0.5 + cell, 0.5, 0.5]));
        assert!(grid.try_occupy(&bbox, [0.5, 0.5 + cell, 0.5]));
        assert!(grid.try_occupy(&bbox, [0.5, 0.5, 0.5 + cell]));
    }

    #[test]
    fn point_on_the_max_face_clamps_to_the_last_cell() {
        let mut grid = OccupancyGrid::new();
        let bbox = unit_cube();
        // t * 128 == 128.0 exactly; must clamp to 127 instead of panicking.
        assert!(grid.try_occupy(&bbox, [1.0, 1.0, 1.0]));
        // A point strictly inside cell 127 now collides with the clamped one.
        assert!(!grid.try_occupy(&bbox, [1.0 - 1e-9, 1.0 - 1e-9, 1.0 - 1e-9]));
    }

    #[test]
    fn clear_resets_the_grid() {
        let mut grid = OccupancyGrid::new();
        let bbox = unit_cube();
        assert!(grid.try_occupy(&bbox, [0.25, 0.25, 0.25]));
        assert!(!grid.try_occupy(&bbox, [0.25, 0.25, 0.25]));
        grid.clear();
        assert!(grid.try_occupy(&bbox, [0.25, 0.25, 0.25]));
    }
}
```

- [x] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --lib convert::sampler`
Expected: FAIL to compile, `error[E0425]: cannot find value `GRID_SIZE` in this scope` and `error[E0433]: failed to resolve: use of undeclared type `OccupancyGrid``.

- [x] **Step 4: Write the implementation**

Prepend to `crates/cirrus-core/src/convert/sampler.rs`, above the test module:

```rust
//! 128³ occupancy grid used to sample points from children into a parent node.

use crate::format::node::Aabb;

/// Cells per axis. A node's cell edge is `node_edge / GRID_SIZE`, which equals
/// that node's level spacing (`spacing / 2^level`) exactly.
pub const GRID_SIZE: usize = 128;

const GRID_CELLS: usize = GRID_SIZE * GRID_SIZE * GRID_SIZE;
const GRID_WORDS: usize = GRID_CELLS / 64;

/// 128³ occupancy bitset reused across nodes (32 768 words = 256 KiB).
#[derive(Debug)]
pub struct OccupancyGrid {
    bits: Vec<u64>,
}

impl OccupancyGrid {
    pub fn new() -> Self {
        OccupancyGrid {
            bits: vec![0u64; GRID_WORDS],
        }
    }

    pub fn clear(&mut self) {
        self.bits.fill(0);
    }

    /// Returns true (and marks the cell) if the cell for `local_pos` inside
    /// `bbox` was empty. Cell edge = node edge / 128 = level spacing.
    ///
    /// Quantization rounding can push a point marginally outside `bbox`, so the
    /// per-axis cell index is clamped to `0..=GRID_SIZE - 1` rather than asserted.
    pub fn try_occupy(&mut self, bbox: &Aabb, local_pos: [f64; 3]) -> bool {
        let size = bbox.size();
        let mut index = 0usize;
        for axis in 0..3 {
            let edge = size[axis];
            let t = if edge > 0.0 {
                (local_pos[axis] - bbox.min[axis]) / edge
            } else {
                0.0
            };
            let cell = (t * GRID_SIZE as f64).floor();
            let cell = if cell.is_finite() { cell } else { 0.0 };
            let cell = cell.clamp(0.0, (GRID_SIZE - 1) as f64) as usize;
            index = index * GRID_SIZE + cell;
        }
        let word = index / 64;
        let bit = 1u64 << (index % 64);
        if self.bits[word] & bit != 0 {
            false
        } else {
            self.bits[word] |= bit;
            true
        }
    }
}

impl Default for OccupancyGrid {
    fn default() -> Self {
        Self::new()
    }
}
```

The `for axis in 0..3` loop folds `ix * 128 * 128 + iy * 128 + iz` via Horner, which is the linear index the spec requires.

- [x] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --lib convert::sampler`
Expected: PASS — `test result: ok. 6 passed; 0 failed; 0 ignored`.

- [x] **Step 6: Lint**

Run: `cargo clippy --all-targets -- -D warnings`
Expected: `Finished` with no warnings emitted.

- [x] **Step 7: Commit**

```bash
git add crates/cirrus-core/src/convert/mod.rs crates/cirrus-core/src/convert/sampler.rs crates/cirrus-core/src/lib.rs
git commit -m "feat: add 128^3 occupancy grid sampler

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Task 2: `ChunkNode` and top-down split

**Files:**
- Create: `crates/cirrus-core/src/convert/indexer.rs`
- Modify: `crates/cirrus-core/src/convert/mod.rs`
- Test: `crates/cirrus-core/src/convert/indexer.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `Aabb::{new, child, child_index_of, contains}`, `RecordLayout::{record_size, from_attributes, standard_attributes, position_of, write_record}`, `Quantizer::{quantize, dequantize_local}`.
- Produces:
  - `pub struct IndexParams { pub max_leaf_points: usize, pub max_level: u32 }` + `Default` = `{ 10_000, 24 }`.
  - `pub struct ChunkNode { pub level: u32, pub bbox: Aabb, pub records: Vec<u8>, pub children: [Option<Box<ChunkNode>>; 8] }` + `Default`, `num_points(&self, &RecordLayout) -> u32`, `is_leaf(&self) -> bool`, `for_each(&self, &mut dyn FnMut(&ChunkNode))` (pre-order).
  - private `fn split(node: &mut ChunkNode, layout: &RecordLayout, quantizer: &Quantizer, params: IndexParams)`
  - private `fn local_pos(layout: &RecordLayout, quantizer: &Quantizer, record: &[u8]) -> [f64; 3]`

- [x] **Step 1: Declare the module**

Edit `crates/cirrus-core/src/convert/mod.rs` — add `pub mod indexer;` directly above `pub mod sampler;`. Leave the `pub use sampler::OccupancyGrid;` line alone; Task 5 finishes the re-export block.

- [x] **Step 2: Write the failing tests**

Create `crates/cirrus-core/src/convert/indexer.rs` containing only the test module for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::layout::RecordLayout;
    use crate::format::metadata::Quantizer;
    use crate::format::node::Aabb;

    /// xorshift64 — deterministic and dependency-free, so unit tests never
    /// depend on an RNG crate or on proptest.
    struct Rng(u64);

    impl Rng {
        fn new(seed: u64) -> Self {
            Rng(seed | 1) // xorshift needs a non-zero state
        }

        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        /// Uniform in [0, 1).
        fn next_unit(&mut self) -> f64 {
            (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn layout_pos_only() -> RecordLayout {
        let attrs = RecordLayout::standard_attributes(false, false, false, &[]);
        RecordLayout::from_attributes(&attrs).expect("position-only layout")
    }

    fn quantizer_mm() -> Quantizer {
        Quantizer {
            offset: [0.0; 3],
            scale: [0.001; 3],
        }
    }

    fn build_records(pts: &[[f64; 3]], layout: &RecordLayout, q: &Quantizer) -> Vec<u8> {
        let mut out = Vec::with_capacity(pts.len() * layout.record_size);
        for p in pts {
            layout.write_record(&mut out, q.quantize(*p), None, None, None, &[]);
        }
        out
    }

    fn random_points(seed: u64, n: usize) -> Vec<[f64; 3]> {
        let mut rng = Rng::new(seed);
        (0..n)
            .map(|_| [rng.next_unit(), rng.next_unit(), rng.next_unit()])
            .collect()
    }

    fn unit_cube() -> Aabb {
        Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])
    }

    fn root_of(records: Vec<u8>, bbox: Aabb) -> ChunkNode {
        ChunkNode {
            level: 0,
            bbox,
            records,
            children: Default::default(),
        }
    }

    #[test]
    fn split_partitions_all_records_into_children() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let params = IndexParams::default();
        let pts = random_points(0x2545_f491_4f6c_dd1d, 30_000);
        let mut root = root_of(build_records(&pts, &layout, &q), unit_cube());

        split(&mut root, &layout, &q, params);

        assert!(!root.is_leaf(), "30k points must split");
        assert!(
            root.records.is_empty(),
            "a split node hands all of its records to children"
        );

        let mut total = 0u32;
        let mut leaves = 0usize;
        root.for_each(&mut |node| {
            total += node.num_points(&layout);
            if node.is_leaf() {
                leaves += 1;
                assert!(
                    node.num_points(&layout) as usize <= params.max_leaf_points,
                    "leaf at level {} holds {} points",
                    node.level,
                    node.num_points(&layout)
                );
            }
            for rec in node.records.chunks_exact(layout.record_size) {
                let p = local_pos(&layout, &q, rec);
                assert!(
                    node.bbox.contains(p),
                    "record {p:?} outside node bbox {:?}",
                    node.bbox
                );
            }
        });
        assert_eq!(total, 30_000, "split must preserve every record");
        assert!(leaves >= 8, "expected at least the 8 first-level children");
    }

    #[test]
    fn identical_points_stop_at_max_level() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let params = IndexParams::default();
        let pts = vec![[0.25_f64, 0.25, 0.25]; 20_000];
        let mut root = root_of(build_records(&pts, &layout, &q), unit_cube());

        split(&mut root, &layout, &q, params);

        let mut deepest = 0u32;
        let mut total = 0u32;
        let mut deepest_points = 0u32;
        root.for_each(&mut |node| {
            total += node.num_points(&layout);
            if node.level > deepest {
                deepest = node.level;
                deepest_points = node.num_points(&layout);
            }
        });
        assert_eq!(total, 20_000, "no point lost while bottoming out");
        assert_eq!(deepest, params.max_level, "max_level must stop the recursion");
        assert_eq!(deepest_points, 20_000, "all points land in one deep leaf");
    }
}
```

- [x] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --lib convert::indexer`
Expected: FAIL to compile, `error[E0433]: failed to resolve: use of undeclared type `ChunkNode`` and `error[E0425]: cannot find function `split` in this scope`.

- [x] **Step 4: Write the implementation**

Prepend to `crates/cirrus-core/src/convert/indexer.rs`, above the test module:

```rust
//! In-memory octree for one chunk: split top-down, then sample bottom-up.
//!
//! Everything here is single-threaded and works in LOCAL coordinates
//! (relative to `metadata.offset`), which is what `Quantizer::dequantize_local`
//! produces.

use crate::format::layout::RecordLayout;
use crate::format::metadata::Quantizer;
use crate::format::node::Aabb;

#[derive(Debug, Clone, Copy)]
pub struct IndexParams {
    /// A node holding more than this many points splits into 8 children.
    pub max_leaf_points: usize,
    /// Hard recursion guard: coincident points would otherwise split forever.
    pub max_level: u32,
}

impl Default for IndexParams {
    fn default() -> Self {
        IndexParams {
            max_leaf_points: 10_000,
            max_level: 24,
        }
    }
}

#[derive(Debug)]
pub struct ChunkNode {
    pub level: u32,
    /// LOCAL coordinates (relative to `metadata.offset`); always a cube.
    pub bbox: Aabb,
    /// Interleaved records, `layout.record_size` bytes each.
    pub records: Vec<u8>,
    pub children: [Option<Box<ChunkNode>>; 8],
}

// Hand-written because `Aabb` does not implement `Default`.
impl Default for ChunkNode {
    fn default() -> Self {
        ChunkNode {
            level: 0,
            bbox: Aabb::new([0.0; 3], [0.0; 3]),
            records: Vec::new(),
            children: Default::default(),
        }
    }
}

impl ChunkNode {
    pub fn num_points(&self, layout: &RecordLayout) -> u32 {
        (self.records.len() / layout.record_size) as u32
    }

    pub fn is_leaf(&self) -> bool {
        self.children.iter().all(Option::is_none)
    }

    /// Pre-order: this node, then children in child-index order.
    pub fn for_each(&self, f: &mut dyn FnMut(&ChunkNode)) {
        f(self);
        for child in self.children.iter().flatten() {
            child.for_each(f);
        }
    }
}

/// Local f64 position of one record.
///
/// `dequantize_local` returns f32; local magnitudes are bounded by the cube edge,
/// where the f32 ulp is far below the quantization step, so widening here never
/// moves a point across a cell or child boundary.
fn local_pos(layout: &RecordLayout, quantizer: &Quantizer, record: &[u8]) -> [f64; 3] {
    let p = quantizer.dequantize_local(layout.position_of(record));
    [p[0] as f64, p[1] as f64, p[2] as f64]
}

/// Splits `node` into 8 children by counting sort on child index, recursively.
///
/// Nodes with at most `max_leaf_points` points, or already at `max_level`, stay
/// leaves. Scattering into a fresh buffer rather than permuting in place is the
/// simple choice: a true in-place permutation of variable-stride byte records
/// needs cycle-following with a scratch record and a visited bitmap, and buys
/// nothing here — peak memory is 2× the node (source plus destination, then
/// destination plus the children's copies), and a node is at most a few hundred
/// KiB while the chunk budget is measured in gigabytes.
fn split(node: &mut ChunkNode, layout: &RecordLayout, quantizer: &Quantizer, params: IndexParams) {
    let record_size = layout.record_size;
    let num_points = node.records.len() / record_size;
    if num_points <= params.max_leaf_points || node.level >= params.max_level {
        return;
    }

    // Pass 1: count records per child index, remembering each record's child.
    let mut counts = [0usize; 8];
    let mut child_of: Vec<u8> = Vec::with_capacity(num_points);
    for rec in node.records.chunks_exact(record_size) {
        let index = node.bbox.child_index_of(local_pos(layout, quantizer, rec));
        counts[index as usize] += 1;
        child_of.push(index);
    }

    // Pass 2: exclusive prefix sums → the first slot of each child.
    let mut offsets = [0usize; 8];
    let mut acc = 0usize;
    for (offset, count) in offsets.iter_mut().zip(counts.iter()) {
        *offset = acc;
        acc += *count;
    }

    // Pass 3: stable scatter into a fresh buffer.
    let mut sorted = vec![0u8; node.records.len()];
    let mut cursor = offsets;
    for (i, rec) in node.records.chunks_exact(record_size).enumerate() {
        let bucket = child_of[i] as usize;
        let slot = cursor[bucket];
        cursor[bucket] += 1;
        let dst = slot * record_size;
        sorted[dst..dst + record_size].copy_from_slice(rec);
    }

    // The parent keeps nothing; sampling gives it points back later.
    node.records = Vec::new();

    for (i, (&count, &offset)) in counts.iter().zip(offsets.iter()).enumerate() {
        if count == 0 {
            continue;
        }
        let start = offset * record_size;
        let end = start + count * record_size;
        let mut child = ChunkNode {
            level: node.level + 1,
            bbox: node.bbox.child(i as u8),
            records: sorted[start..end].to_vec(),
            children: Default::default(),
        };
        split(&mut child, layout, quantizer, params);
        node.children[i] = Some(Box::new(child));
    }
}
```

- [x] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --lib convert::indexer`
Expected: PASS — `test result: ok. 2 passed; 0 failed; 0 ignored`.

- [x] **Step 6: Lint**

Run: `cargo clippy --all-targets -- -D warnings`
Expected: `Finished` with no warnings emitted.

- [x] **Step 7: Commit**

```bash
git add crates/cirrus-core/src/convert/indexer.rs crates/cirrus-core/src/convert/mod.rs
git commit -m "feat: split chunk nodes by counting sort

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Task 3: Bottom-up sampling and `index_chunk`

**Files:**
- Modify: `crates/cirrus-core/src/convert/indexer.rs`
- Test: `crates/cirrus-core/src/convert/indexer.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: everything from Task 2 plus `crate::convert::sampler::{OccupancyGrid, GRID_SIZE}`.
- Produces:
  - `pub fn sample_children_into(parent: &mut ChunkNode, layout: &RecordLayout, quantizer: &Quantizer, grid: &mut OccupancyGrid)`
  - `pub fn index_chunk(records: Vec<u8>, bbox: Aabb, level: u32, layout: &RecordLayout, quantizer: &Quantizer, params: IndexParams) -> ChunkNode`
  - private `fn sample_post_order(...)`, private `fn prune_empty_leaf_children(node: &mut ChunkNode)`

- [ ] **Step 1: Write the failing tests**

Append these tests inside the existing `#[cfg(test)] mod tests` block in `crates/cirrus-core/src/convert/indexer.rs` (the helpers `Rng`, `layout_pos_only`, `quantizer_mm`, `build_records`, `random_points`, `unit_cube` from Task 2 are reused as-is). Move the first `use` line up next to the other `use` lines at the top of the test module; `OccupancyGrid` arrives through the existing `use super::*`.

```rust
    use crate::convert::sampler::GRID_SIZE;

    fn leaf(level: u32, bbox: Aabb, records: Vec<u8>) -> Box<ChunkNode> {
        Box::new(ChunkNode {
            level,
            bbox,
            records,
            children: Default::default(),
        })
    }

    fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
        let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    /// Same cell arithmetic as `OccupancyGrid::try_occupy`, recomputed here so
    /// the test does not trust the implementation it is checking.
    fn cell_of(bbox: &Aabb, p: [f64; 3]) -> [i64; 3] {
        let size = bbox.size();
        let mut cell = [0i64; 3];
        for (axis, slot) in cell.iter_mut().enumerate() {
            let t = (p[axis] - bbox.min[axis]) / size[axis];
            *slot = (t * GRID_SIZE as f64)
                .floor()
                .clamp(0.0, (GRID_SIZE - 1) as f64) as i64;
        }
        cell
    }

    #[test]
    fn sampling_lifts_one_point_and_prunes_the_emptied_child() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let bbox = unit_cube();
        // Both children hold one point at the same coordinate, so both map to
        // the same parent grid cell: the first wins, the second stays put.
        let pt = [[0.25_f64, 0.25, 0.25]];
        let mut parent = ChunkNode {
            level: 0,
            bbox,
            records: Vec::new(),
            children: Default::default(),
        };
        parent.children[0] = Some(leaf(1, bbox.child(0), build_records(&pt, &layout, &q)));
        parent.children[7] = Some(leaf(1, bbox.child(7), build_records(&pt, &layout, &q)));

        let mut grid = OccupancyGrid::new();
        sample_children_into(&mut parent, &layout, &q, &mut grid);

        assert_eq!(parent.num_points(&layout), 1, "parent keeps the first point");
        assert_eq!(parent.children[0].as_ref().unwrap().num_points(&layout), 0);
        assert_eq!(parent.children[7].as_ref().unwrap().num_points(&layout), 1);

        prune_empty_leaf_children(&mut parent);
        assert!(parent.children[0].is_none(), "emptied leaf child is removed");
        assert!(parent.children[7].is_some(), "child that kept a point stays");
    }

    #[test]
    fn an_emptied_child_that_still_has_children_is_kept() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let bbox = unit_cube();
        let mut parent = ChunkNode {
            level: 0,
            bbox,
            records: Vec::new(),
            children: Default::default(),
        };
        let mut mid = leaf(
            1,
            bbox.child(0),
            build_records(&[[0.1_f64, 0.1, 0.1]], &layout, &q),
        );
        mid.children[0] = Some(leaf(
            2,
            bbox.child(0).child(0),
            build_records(&[[0.05_f64, 0.05, 0.05]], &layout, &q),
        ));
        parent.children[0] = Some(mid);

        let mut grid = OccupancyGrid::new();
        sample_children_into(&mut parent, &layout, &q, &mut grid);
        prune_empty_leaf_children(&mut parent);

        assert_eq!(parent.num_points(&layout), 1, "the mid node's only point moved up");
        let mid = parent.children[0].as_ref().expect("emptied inner child must be kept");
        assert_eq!(mid.num_points(&layout), 0);
        assert!(mid.children[0].is_some(), "its subtree must not be orphaned");
    }

    #[test]
    fn index_chunk_holds_every_point_exactly_once() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let pts = random_points(0x9e37_79b9_7f4a_7c15, 30_000);
        let records = build_records(&pts, &layout, &q);

        let root = index_chunk(
            records,
            unit_cube(),
            0,
            &layout,
            &q,
            IndexParams::default(),
        );

        let mut got: Vec<[i32; 3]> = Vec::new();
        root.for_each(&mut |node| {
            for rec in node.records.chunks_exact(layout.record_size) {
                got.push(layout.position_of(rec));
            }
        });
        let mut want: Vec<[i32; 3]> = pts.iter().map(|p| q.quantize(*p)).collect();
        got.sort_unstable();
        want.sort_unstable();
        assert_eq!(got.len(), 30_000, "no point dropped or duplicated");
        assert_eq!(got, want, "tree holds exactly the input multiset");
    }

    #[test]
    fn index_chunk_leaves_no_empty_leaf_child() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let pts = random_points(0xdead_beef_0000_0001, 30_000);
        let records = build_records(&pts, &layout, &q);

        let root = index_chunk(
            records,
            unit_cube(),
            0,
            &layout,
            &q,
            IndexParams::default(),
        );

        root.for_each(&mut |node| {
            for child in node.children.iter().flatten() {
                assert!(
                    child.num_points(&layout) > 0 || !child.is_leaf(),
                    "empty leaf child at level {} should have been pruned",
                    child.level
                );
            }
        });
    }

    #[test]
    fn inner_node_points_respect_level_spacing() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let params = IndexParams {
            max_leaf_points: 500,
            max_level: 24,
        };
        let pts = random_points(0x0123_4567_89ab_cdef, 5_000);
        let records = build_records(&pts, &layout, &q);

        let root = index_chunk(records, unit_cube(), 0, &layout, &q, params);

        root.for_each(&mut |node| {
            if node.is_leaf() {
                return;
            }
            let spacing = node.bbox.size()[0] / GRID_SIZE as f64;
            let points: Vec<[f64; 3]> = node
                .records
                .chunks_exact(layout.record_size)
                .map(|rec| local_pos(&layout, &q, rec))
                .collect();
            let cells: Vec<[i64; 3]> = points.iter().map(|p| cell_of(&node.bbox, *p)).collect();

            for (i, a) in points.iter().enumerate() {
                for (j, b) in points.iter().enumerate().skip(i + 1) {
                    assert_ne!(
                        cells[i], cells[j],
                        "two inner-node points share grid cell {:?}",
                        cells[i]
                    );
                    let touching = (0..3).all(|axis| (cells[i][axis] - cells[j][axis]).abs() <= 1);
                    assert!(
                        touching || distance(*a, *b) >= 0.9 * spacing,
                        "non-adjacent cells only {} apart, spacing {spacing}",
                        distance(*a, *b)
                    );
                }
            }
        });
    }

    #[test]
    fn for_each_visits_every_node_once_in_pre_order() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let pts = random_points(0x5151_5151_5151_5151, 30_000);
        let records = build_records(&pts, &layout, &q);
        let root = index_chunk(
            records,
            unit_cube(),
            0,
            &layout,
            &q,
            IndexParams::default(),
        );

        fn expected_pre_order(node: &ChunkNode, out: &mut Vec<*const ChunkNode>) {
            out.push(node as *const ChunkNode);
            for child in node.children.iter().flatten() {
                expected_pre_order(child, out);
            }
        }

        let mut expected = Vec::new();
        expected_pre_order(&root, &mut expected);

        let mut visited: Vec<*const ChunkNode> = Vec::new();
        root.for_each(&mut |node| visited.push(node as *const ChunkNode));

        assert_eq!(visited.len(), expected.len(), "each node visited exactly once");
        assert_eq!(visited, expected, "for_each must be pre-order");
    }
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --lib convert::indexer`
Expected: FAIL to compile, `error[E0425]: cannot find function `sample_children_into` in this scope`, plus the same for `index_chunk` and `prune_empty_leaf_children`.

- [ ] **Step 3: Write the implementation**

Add to `crates/cirrus-core/src/convert/indexer.rs`. Extend the imports at the top of the file:

```rust
use crate::convert::sampler::OccupancyGrid;
```

Then append below `split`:

```rust
/// Lifts one point per grid cell out of `parent`'s children into `parent`.
///
/// Children are visited in child-index order; within a child, records are
/// visited in storage order — first come wins. Kept records MOVE (they are
/// removed from the child), so every point stays in exactly one node.
///
/// Also used by pass 4 to sample chunk roots upward, which is why it takes the
/// grid from the caller: one 256 KiB grid is reused for the whole tree.
pub fn sample_children_into(
    parent: &mut ChunkNode,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    grid: &mut OccupancyGrid,
) {
    let record_size = layout.record_size;
    grid.clear();
    // Copied out so the loop below can borrow `parent.children` mutably.
    let bbox = parent.bbox;
    let mut kept: Vec<u8> = Vec::new();

    for child in parent.children.iter_mut().flatten() {
        let records = std::mem::take(&mut child.records);
        let mut rest: Vec<u8> = Vec::with_capacity(records.len());
        for rec in records.chunks_exact(record_size) {
            if grid.try_occupy(&bbox, local_pos(layout, quantizer, rec)) {
                kept.extend_from_slice(rec);
            } else {
                rest.extend_from_slice(rec);
            }
        }
        child.records = rest;
    }

    // Appending once after the loop is equivalent to appending per child —
    // children are visited in index order either way — and keeps the borrow of
    // `parent.children` and the borrow of `parent.records` disjoint.
    parent.records.extend_from_slice(&kept);
}

/// Drops children that sampling emptied *and* that have no children of their own.
///
/// An emptied child that still owns children must be kept: the parent's grid is
/// exactly 2× coarser than the child's (one parent cell covers 2³ child cells),
/// so all of a sparse inner child's points can be lifted at once. Dropping it
/// would orphan its subtree. Such a node is written with `num_points = 0` and a
/// non-zero `child_mask`, which `hierarchy.bin` allows.
fn prune_empty_leaf_children(node: &mut ChunkNode) {
    for slot in node.children.iter_mut() {
        let drop_it = match slot.as_ref() {
            Some(child) => child.records.is_empty() && child.is_leaf(),
            None => false,
        };
        if drop_it {
            *slot = None;
        }
    }
}

/// Post-order walk: sample every inner node only after its children are final.
fn sample_post_order(
    node: &mut ChunkNode,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    grid: &mut OccupancyGrid,
) {
    if node.is_leaf() {
        return;
    }
    for child in node.children.iter_mut().flatten() {
        sample_post_order(child, layout, quantizer, grid);
    }
    // Every child is non-empty at this point: `split` never creates an empty
    // child, and an inner child was just sampled, which always gives it at
    // least one point. So the first record offered to the freshly cleared grid
    // always passes and this node keeps >= 1 point.
    sample_children_into(node, layout, quantizer, grid);
    debug_assert!(
        !node.records.is_empty(),
        "inner node at level {} kept no points",
        node.level
    );
    prune_empty_leaf_children(node);
}

/// Builds the local octree for one chunk.
///
/// Splits nodes above `max_leaf_points` top-down (counting sort by child index),
/// then samples bottom-up with an `OccupancyGrid` (first come wins; kept points
/// move to the parent). `bbox` and the records' positions are LOCAL coordinates;
/// `level` is the chunk root's level in the global octree.
pub fn index_chunk(
    records: Vec<u8>,
    bbox: Aabb,
    level: u32,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    params: IndexParams,
) -> ChunkNode {
    let mut root = ChunkNode {
        level,
        bbox,
        records,
        children: Default::default(),
    };
    split(&mut root, layout, quantizer, params);
    let mut grid = OccupancyGrid::new();
    sample_post_order(&mut root, layout, quantizer, &mut grid);
    root
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --lib convert::indexer`
Expected: PASS — `test result: ok. 8 passed; 0 failed; 0 ignored`.

- [ ] **Step 5: Run the whole crate and lint**

Run: `cargo test -p cirrus-core`
Expected: all suites green, `test result: ok.` for each.

Run: `cargo clippy --all-targets -- -D warnings`
Expected: `Finished` with no warnings emitted.

- [ ] **Step 6: Commit**

```bash
git add crates/cirrus-core/src/convert/indexer.rs
git commit -m "feat: sample chunk children bottom-up

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Task 4: Property-based invariants

**Files:**
- Create: `crates/cirrus-core/tests/indexer_props.rs`
- Modify: `crates/cirrus-core/src/convert/mod.rs` (re-exports the test needs)

**Interfaces:**
- Consumes: `cirrus_core::convert::{index_chunk, ChunkNode, IndexParams}`, `cirrus_core::convert::sampler::GRID_SIZE`, `cirrus_core::format::layout::RecordLayout`, `cirrus_core::format::metadata::Quantizer`, `cirrus_core::Aabb`.
- Produces: nothing consumed by later plans.

`proptest = "1.9"` is already in `[dev-dependencies]` (see the overview's pinned Cargo.toml) — do not add it again.

- [ ] **Step 1: Add the re-exports the test needs**

Edit `crates/cirrus-core/src/convert/mod.rs` so the `pub use` block reads:

```rust
pub use indexer::{index_chunk, sample_children_into, ChunkNode, IndexParams};
pub use sampler::OccupancyGrid;
```

- [ ] **Step 2: Write the property test**

Create `crates/cirrus-core/tests/indexer_props.rs`:

```rust
//! Spec §6 property-based invariants for the in-memory chunk indexer.
//!
//! Points are derived from a seed by a small xorshift rather than generated as
//! a proptest `Vec`: a 50 000-element strategy is slow to sample and hopeless to
//! shrink, while a seed shrinks to a small integer and reproduces exactly.

use std::collections::HashSet;

use cirrus_core::convert::sampler::GRID_SIZE;
use cirrus_core::convert::{index_chunk, ChunkNode, IndexParams};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::Quantizer;
use cirrus_core::Aabb;
use proptest::prelude::*; // brings in `ProptestConfig`
use proptest::test_runner::TestRunner;

const SCALE: f64 = 0.001;

/// xorshift64 — deterministic, dependency-free. Duplicated from the indexer's
/// unit tests on purpose: an integration test cannot see `#[cfg(test)]` items.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

struct Case {
    layout: RecordLayout,
    quantizer: Quantizer,
    local_cube: Aabb,
    records: Vec<u8>,
    expected: Vec<[i32; 3]>,
}

/// A random cube at a UTM-scale origin, filled with `n` uniform points, encoded
/// through the schema the converter actually writes (position + rgb + intensity).
fn make_case(seed: u64, n: usize, edge: f64, origin: [f64; 3]) -> Case {
    let cube = Aabb::new(
        origin,
        [origin[0] + edge, origin[1] + edge, origin[2] + edge],
    );
    let quantizer = Quantizer {
        offset: cube.min,
        scale: [SCALE; 3],
    };
    let attrs = RecordLayout::standard_attributes(true, true, false, &[]);
    let layout = RecordLayout::from_attributes(&attrs).expect("standard layout");

    let mut rng = Rng::new(seed);
    let mut records = Vec::with_capacity(n * layout.record_size);
    let mut expected = Vec::with_capacity(n);
    for _ in 0..n {
        let p = [
            origin[0] + rng.next_unit() * edge,
            origin[1] + rng.next_unit() * edge,
            origin[2] + rng.next_unit() * edge,
        ];
        let q = quantizer.quantize(p);
        expected.push(q);
        layout.write_record(&mut records, q, Some([1, 2, 3]), Some(4), None, &[]);
    }

    Case {
        layout,
        quantizer,
        // The indexer works in offset-relative coordinates.
        local_cube: Aabb::new([0.0, 0.0, 0.0], [edge, edge, edge]),
        records,
        expected,
    }
}

fn count_nodes(node: &ChunkNode) -> usize {
    1 + node
        .children
        .iter()
        .flatten()
        .map(|c| count_nodes(c))
        .sum::<usize>()
}

/// Same cell arithmetic as `OccupancyGrid::try_occupy`, recomputed independently.
fn cell_of(bbox: &Aabb, p: [f64; 3]) -> [i64; 3] {
    let size = bbox.size();
    let mut cell = [0i64; 3];
    for (axis, slot) in cell.iter_mut().enumerate() {
        let t = (p[axis] - bbox.min[axis]) / size[axis];
        *slot = (t * GRID_SIZE as f64)
            .floor()
            .clamp(0.0, (GRID_SIZE - 1) as f64) as i64;
    }
    cell
}

fn check_invariants(seed: u64, n: usize, edge: f64, origin: [f64; 3]) -> Result<(), TestCaseError> {
    let case = make_case(seed, n, edge, origin);
    let layout = &case.layout;
    let quantizer = &case.quantizer;
    let record_size = layout.record_size;

    let root = index_chunk(
        case.records,
        case.local_cube,
        0,
        layout,
        quantizer,
        IndexParams::default(),
    );

    // Positions are exact i32 triples, so quantized comparison is bit-exact and
    // the f32 round-trip only enters the geometric checks below.
    let mut got: Vec<[i32; 3]> = Vec::with_capacity(n);
    let mut visited = 0usize;
    let mut failure: Option<String> = None;

    root.for_each(&mut |node| {
        visited += 1;
        let mut cells: HashSet<[i64; 3]> = HashSet::with_capacity(node.records.len() / record_size);
        for rec in node.records.chunks_exact(record_size) {
            let q = layout.position_of(rec);
            got.push(q);

            // 3. every point inside its node's bbox, tolerating one quantization step
            let p = quantizer.dequantize_local(q);
            let p = [p[0] as f64, p[1] as f64, p[2] as f64];
            let outside = (0..3).any(|axis| {
                p[axis] < node.bbox.min[axis] - SCALE || p[axis] > node.bbox.max[axis] + SCALE
            });
            if outside {
                failure.get_or_insert(format!(
                    "point {p:?} outside node bbox {:?} at level {}",
                    node.bbox, node.level
                ));
            }

            // 4. one point per 128^3 cell in an inner node (see plan deviation (a))
            if !node.is_leaf() && !cells.insert(cell_of(&node.bbox, p)) {
                failure.get_or_insert(format!(
                    "two points share a grid cell in the inner node at level {}",
                    node.level
                ));
            }
        }
    });

    prop_assert!(failure.is_none(), "{}", failure.unwrap_or_default());

    // 1. total point count preserved, 2. every point in exactly one node
    prop_assert_eq!(got.len(), n, "point count changed");
    let mut got = got;
    let mut want = case.expected;
    got.sort_unstable();
    want.sort_unstable();
    prop_assert_eq!(got, want, "tree is not the input multiset");

    // 5. pre-order for_each visits every node exactly once
    prop_assert_eq!(visited, count_nodes(&root), "for_each node count mismatch");

    Ok(())
}

/// Byte fingerprint of the whole tree: level, record bytes and child slots.
fn fingerprint(node: &ChunkNode, out: &mut Vec<u8>) {
    out.extend_from_slice(&node.level.to_le_bytes());
    out.extend_from_slice(&(node.records.len() as u64).to_le_bytes());
    out.extend_from_slice(&node.records);
    for (i, child) in node.children.iter().enumerate() {
        if let Some(child) = child {
            out.push(i as u8);
            fingerprint(child, out);
        }
    }
    out.push(0xff);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 16, ..ProptestConfig::default() })]

    #[test]
    fn index_chunk_holds_the_spec_invariants(
        seed in any::<u64>(),
        n in 1_000usize..=50_000,
        edge in 1.0f64..1000.0,
        ox in -1.0e6f64..1.0e6,
        oy in -1.0e6f64..1.0e6,
        oz in -1.0e6f64..1.0e6,
    ) {
        check_invariants(seed, n, edge, [ox, oy, oz])?;
    }

    #[test]
    fn index_chunk_is_deterministic(
        seed in any::<u64>(),
        n in 1_000usize..=20_000,
        edge in 1.0f64..1000.0,
    ) {
        let origin = [500_000.0, 4_000_000.0, 100.0];
        let params = IndexParams::default();

        let a = make_case(seed, n, edge, origin);
        let tree_a = index_chunk(a.records, a.local_cube, 0, &a.layout, &a.quantizer, params);
        let b = make_case(seed, n, edge, origin);
        let tree_b = index_chunk(b.records, b.local_cube, 0, &b.layout, &b.quantizer, params);

        let mut fa = Vec::new();
        let mut fb = Vec::new();
        fingerprint(&tree_a, &mut fa);
        fingerprint(&tree_b, &mut fb);
        prop_assert!(fa == fb, "same input produced different trees");
    }
}

/// Manual sweep: `cargo test -p cirrus-core --test indexer_props -- --ignored`
#[test]
#[ignore = "1M points per case; run manually"]
fn index_chunk_holds_the_spec_invariants_at_one_million() {
    let mut runner = TestRunner::new(ProptestConfig {
        cases: 2,
        ..ProptestConfig::default()
    });
    runner
        .run(&(any::<u64>(), 1.0f64..1000.0), |(seed, edge)| {
            check_invariants(seed, 1_000_000, edge, [500_000.0, 4_000_000.0, 100.0])
        })
        .expect("1M-point invariants");
}
```

- [ ] **Step 3: Run the property test**

Run: `cargo test -p cirrus-core --test indexer_props`
Expected: PASS — `test result: ok. 2 passed; 0 failed; 1 ignored`.

- [ ] **Step 4: Prove the test has teeth**

The properties describe code that already exists, so a green first run proves nothing on its own. Break the sampler on purpose: in `sample_children_into`, inside the `if grid.try_occupy(...)` branch, add `rest.extend_from_slice(rec);` after the `kept.extend_from_slice(rec);` line, so a lifted point is also left behind.

Run: `cargo test -p cirrus-core --test indexer_props`
Expected: FAIL — `index_chunk_holds_the_spec_invariants` panics with `point count changed` (a `left == right` assertion showing more points than the input).

Now revert that one line.

Run: `cargo test -p cirrus-core --test indexer_props`
Expected: PASS — `test result: ok. 2 passed; 0 failed; 1 ignored`.

- [ ] **Step 5: Run the ignored 1M sweep once**

Run: `cargo test -p cirrus-core --release --test indexer_props -- --ignored`
Expected: PASS — `test result: ok. 1 passed; 0 failed; 2 filtered out`. Takes roughly a minute; `--release` matters because the checks are O(n) with hashing.

- [ ] **Step 6: Lint**

Run: `cargo clippy --all-targets -- -D warnings`
Expected: `Finished` with no warnings emitted.

- [ ] **Step 7: Commit**

```bash
git add crates/cirrus-core/tests/indexer_props.rs crates/cirrus-core/src/convert/mod.rs
git commit -m "test: proptest indexer invariants

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Task 5: Wire-up and quality gate

**Files:**
- Modify: `crates/cirrus-core/src/convert/mod.rs`
- Modify: `crates/cirrus-core/src/lib.rs`
- Test: `crates/cirrus-core/tests/convert_surface.rs` (create)

**Interfaces:**
- Produces the surface plan 04 imports: `cirrus_core::convert::{ChunkNode, IndexParams, OccupancyGrid, index_chunk, sample_children_into}`.

- [ ] **Step 1: Finalise `convert/mod.rs`**

Overwrite `crates/cirrus-core/src/convert/mod.rs` with exactly:

```rust
//! Converter passes.
//!
//! Plan 03 lands the in-memory indexer and sampler; plan 04 adds bounds,
//! chunker, writer, merge, progress and cache modules alongside them.

pub mod indexer;
pub mod sampler;

pub use indexer::{index_chunk, sample_children_into, ChunkNode, IndexParams};
pub use sampler::OccupancyGrid;
```

- [ ] **Step 2: Confirm `lib.rs` exposes the module**

Run: `grep -n "pub mod convert;" crates/cirrus-core/src/lib.rs`
Expected: exactly one match. If there is none, add `pub mod convert;` after the `pub mod source;` line. If plan 01 left a stub such as `pub mod convert { }` or a `src/convert.rs` file, delete the stub — `src/convert/mod.rs` is the module now.

- [ ] **Step 3: Verify the public surface compiles from outside the crate**

Add this file, `crates/cirrus-core/tests/convert_surface.rs`:

```rust
//! Compile-time check that plan 04 can reach everything plan 03 produces.

use cirrus_core::convert::{
    index_chunk, sample_children_into, ChunkNode, IndexParams, OccupancyGrid,
};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::Quantizer;
use cirrus_core::Aabb;

#[test]
fn public_surface_is_reachable() {
    let params = IndexParams::default();
    assert_eq!(params.max_leaf_points, 10_000);
    assert_eq!(params.max_level, 24);
    assert!(ChunkNode::default().is_leaf());

    let attrs = RecordLayout::standard_attributes(false, false, false, &[]);
    let layout = RecordLayout::from_attributes(&attrs).expect("position-only layout");
    let quantizer = Quantizer {
        offset: [0.0; 3],
        scale: [0.001; 3],
    };

    let mut records = Vec::new();
    for i in 0..4 {
        let x = 0.1 * f64::from(i);
        let q = quantizer.quantize([x, x, x]);
        layout.write_record(&mut records, q, None, None, None, &[]);
    }

    let cube = Aabb::new([0.0; 3], [1.0; 3]);
    let mut root = index_chunk(records, cube, 0, &layout, &quantizer, params);
    assert_eq!(root.num_points(&layout), 4, "4 points stay in one leaf root");

    let mut grid = OccupancyGrid::new();
    sample_children_into(&mut root, &layout, &quantizer, &mut grid);
    assert_eq!(root.num_points(&layout), 4, "no children to sample from");
}
```

- [ ] **Step 4: Run the full suite**

Run: `cargo test -p cirrus-core`
Expected: every suite green — `test result: ok.` for the lib target and for each integration test, including `indexer_props` (`ok. 2 passed; 0 failed; 1 ignored`) and `convert_surface` (`ok. 1 passed`).

Run: `cargo test -p cirrus-core --lib convert::`
Expected: PASS — `test result: ok. 14 passed; 0 failed` (6 sampler + 8 indexer).

- [ ] **Step 5: Lint**

Run: `cargo clippy --all-targets -- -D warnings`
Expected: `Finished` with no warnings emitted.

- [ ] **Step 6: Commit**

```bash
git add crates/cirrus-core/src/convert/mod.rs crates/cirrus-core/src/lib.rs crates/cirrus-core/tests/convert_surface.rs
git commit -m "chore: export convert indexer and sampler

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Spec coverage

| Spec item | Where |
|---|---|
| §2.4 every point lives in exactly one node | Task 3 `index_chunk_holds_every_point_exactly_once`; Task 4 invariants 1–2 |
| §2.4 inner node at level `l` holds points passing a grid test at `spacing / 2^l` | Task 1 `try_occupy` (cell edge = node edge / 128); Task 3 `inner_node_points_respect_level_spacing`; Task 4 invariant 4 |
| §2.4 leaves hold the remainder | Task 3 `sample_children_into` moves kept records out of the child, leaves the rest |
| §2.4 children subdivide by halving each axis | `Aabb::child` (plan 01), used by `split` |
| §4.4 step 1 load chunk into memory | `index_chunk(records: Vec<u8>, ...)` takes the loaded buffer |
| §4.4 step 2 split above `max_leaf_points` (10 000), counting sort | Task 2 `split`, `IndexParams::default()` |
| §4.4 step 3 sample bottom-up, first come wins, kept points move up | Task 3 `sample_post_order` + `sample_children_into` |
| §4.4 step 4 serialize and write | Plan 04 — out of scope here |
| §6 unit "sampler keeps exactly one copy of each point" | Task 3 `index_chunk_holds_every_point_exactly_once` (sorted multiset equality) |
| §6 unit "`child_mask` consistent with actual children" | Task 3 `index_chunk_leaves_no_empty_leaf_child` + `prune_empty_leaf_children` |
| §6 property total count preserved | Task 4 invariant 1 |
| §6 property every point in exactly one node | Task 4 invariant 2 |
| §6 property every point inside its node's bbox | Task 4 invariant 3 |
| §6 property inner-node spacing | Task 4 invariant 4 — see deviation (a) |
| §6 property traverse visits every node exactly once | Task 4 invariant 5 (`for_each`; `Octree::traverse` is plan 01's) |
