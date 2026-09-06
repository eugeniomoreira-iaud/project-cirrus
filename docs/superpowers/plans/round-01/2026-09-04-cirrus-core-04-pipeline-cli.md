# cirrus-core Plan 04: Converter Pipeline, Cache Policy, and CLI

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Depends on:** Plans 01, 02 and 03 complete and merged. Do not start before `cargo test -p cirrus-core` is green with those three plans in place.

**Goal:** Build the four-pass out-of-core converter (bounds → chunking → indexing → merge), its progress/cancel plumbing, the octree cache policy, and the `cirrus-convert` CLI, so that one or more LAS/LAZ/E57/PLY files become a Potree 2.0 `.octree` directory that our own reader and the Potree web viewer can open.

**Architecture:** Pass 1 unions source bounding boxes (streaming the file only when the header has none) and fixes `offset`/`scale`/`spacing`. Pass 2 streams every source in parallel and appends quantized records into `tmp/chunks/<cell>.bin` files on a `2^L` grid. Pass 3 indexes each chunk file in parallel under a memory gate, streaming node records to one serial writer thread that owns `octree.bin`. Pass 4 samples the retained chunk roots upward to the octree root, writes `hierarchy.bin` and `metadata.json`, deletes `tmp/`, and renames `<out>.octree.partial/` to `<out>.octree/`.

**Tech Stack:** Rust 2021 (rustc ≥ 1.85), `rayon` 1.10, `sysinfo` 0.36, `clap` 4.5 (derive), `indicatif` 0.18, `env_logger` 0.11, `log` 0.4, `criterion` 0.7, `tempfile` 3.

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

## Consumed interfaces (defined by plans 01–03 — do NOT redefine)

From **plan 01**: `crate::Error` (`Io`, `Format{path,detail}`, `Source{file,offset,detail}`, `Attr{name,detail}`, `Cancelled`, `OutOfMemory{needed,budget}`), `crate::Result<T>`, `format::metadata::{Metadata, HierarchyInfo, BoundingBox, Attribute, AttributeType, SourceFingerprint, Quantizer}`, `format::layout::RecordLayout`, `format::hierarchy::{TreeNode, encode_hierarchy, EncodedHierarchy}`, `format::node::Aabb`, `reader::Octree`.

From **plan 02**: `source::{PointSource, PointBatch, SourceInfo, AttributeSet, open_source}` and the integration fixture writers in `crates/cirrus-core/tests/common/mod.rs`: `TestPoint { xyz: [f64;3], rgb: [u16;3], intensity: u16 }`, `random_cloud(n, seed, bbox) -> Vec<TestPoint>`, `write_las`, `write_laz`, `write_e57(path, &pts, pose)`, `write_ply_binary`, `write_ply_ascii`.

From **plan 03**: `convert::indexer::{ChunkNode, IndexParams, index_chunk, sample_children_into}`, `convert::sampler::{OccupancyGrid, GRID_SIZE}`.

Exact signatures are in `docs/superpowers/plans/round-01/2026-09-04-cirrus-core-00-overview.md`. Read it before starting.

## File Structure

| File | Responsibility | Task |
|---|---|---|
| `crates/cirrus-core/src/convert/progress.rs` | `Pass`, `Progress`, `ProgressFn`, `CancelToken`, throttled `ProgressTracker`, `check_cancel` | 1 |
| `crates/cirrus-core/src/convert/test_support.rs` | `#[cfg(test)]`-only `MemSource`, `TestPt`, deterministic point generator shared by convert unit tests | 2 |
| `crates/cirrus-core/src/convert/bounds.rs` | Pass 1: bbox/count union, cube, `choose_scale`, `choose_spacing` | 2 |
| `crates/cirrus-core/src/convert/chunker.rs` | Pass 2: grid level, cell names, per-cell files and buffers, attribute stats | 3 |
| `crates/cirrus-core/src/convert/writer.rs` | Serial `octree.bin` writer thread + name → byte-range map | 4 |
| `crates/cirrus-core/src/convert/mod.rs` | Module wiring, `MemoryGate`, pass 3 driver, `ConvertOptions`, `ConvertReport`, `convert()` | 1, 5, 7 |
| `crates/cirrus-core/src/convert/merge.rs` | Pass 4: upper tree build + sample + write, graft, byte-range fill, `finalize` | 6 |
| `crates/cirrus-core/src/convert/cache.rs` | `octree_path_for`, `cache_is_valid`, `open_or_convert` | 8 |
| `crates/cirrus-core/src/bin/cirrus-convert.rs` | CLI: clap args, `parse_size`, indicatif bars, exit codes | 9 |
| `crates/cirrus-core/tests/convert_roundtrip.rs` | Per-format convert → read-back equality, cancel, `--force` | 7 |
| `crates/cirrus-core/tests/convert_merge.rs` | Multi-file merge with mismatched attributes + warning capture | 7 |
| `crates/cirrus-core/tests/cli.rs` | Binary smoke test through `std::process::Command` | 9 |
| `crates/cirrus-core/tests/potree_compat.rs` | (append) ignored cross-check against PotreeConverter output | 10 |
| `crates/cirrus-core/benches/convert.rs` | criterion convert throughput bench | 10 |
| `BENCH.md`, `docs/potree-compat.md` | Recorded numbers; Potree viewer procedure | 10 |

---

### Task 1: Progress reporting and cancellation

**Files:**
- Create: `crates/cirrus-core/src/convert/progress.rs`
- Modify: `crates/cirrus-core/src/convert/mod.rs` (add module declarations and re-exports)

**Interfaces:**
- Consumes: `crate::{Error, Result}` (plan 01).
- Produces:
  - `pub enum Pass { Bounds, Chunking, Indexing, Finalize }`
  - `pub struct Progress { pub pass: Pass, pub done: u64, pub total: u64, pub eta: Option<std::time::Duration> }`
  - `pub type ProgressFn<'a> = &'a (dyn Fn(Progress) + Sync);`
  - `pub type CancelToken = std::sync::Arc<std::sync::atomic::AtomicBool>;`
  - `pub(crate) struct ProgressTracker` with `new(pass: Pass, total: u64) -> Self` and `add(&self, n: u64, report: ProgressFn)`
  - `pub(crate) fn check_cancel(cancel: &CancelToken) -> crate::Result<()>`

- [ ] **Step 1: Write the failing test**

Create `crates/cirrus-core/src/convert/progress.rs` containing ONLY the test module for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn eta_is_elapsed_times_remaining_over_done() {
        // 10s spent on 25 of 100 → 75 remaining → 30s left.
        let eta = eta_of(Duration::from_secs(10), 25, 100).unwrap();
        assert!((eta.as_secs_f64() - 30.0).abs() < 1e-9, "eta = {eta:?}");
    }

    #[test]
    fn eta_is_none_before_any_progress() {
        assert!(eta_of(Duration::from_secs(3), 0, 100).is_none());
    }

    #[test]
    fn eta_is_zero_when_done_reaches_total() {
        assert_eq!(eta_of(Duration::from_secs(3), 100, 100).unwrap(), Duration::ZERO);
    }

    #[test]
    fn two_quick_adds_report_once() {
        let calls = AtomicUsize::new(0);
        let sink = |_p: Progress| { calls.fetch_add(1, Ordering::Relaxed); };
        let tracker = ProgressTracker::new(Pass::Chunking, 1_000);
        tracker.add(1, &sink);
        tracker.add(1, &sink);
        assert_eq!(calls.load(Ordering::Relaxed), 1, "second add within 200 ms must be throttled");
    }

    #[test]
    fn completion_always_reports() {
        let calls = AtomicUsize::new(0);
        let last = std::sync::Mutex::new(None::<Progress>);
        let sink = |p: Progress| {
            calls.fetch_add(1, Ordering::Relaxed);
            *last.lock().unwrap() = Some(p);
        };
        let tracker = ProgressTracker::new(Pass::Indexing, 3);
        tracker.add(1, &sink); // first add always reports
        tracker.add(1, &sink); // throttled
        tracker.add(1, &sink); // completion → reports
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        let p = last.lock().unwrap().unwrap();
        assert_eq!(p.pass, Pass::Indexing);
        assert_eq!((p.done, p.total), (3, 3));
    }

    #[test]
    fn check_cancel_returns_cancelled_when_set() {
        let token: CancelToken = Arc::new(AtomicBool::new(false));
        assert!(check_cancel(&token).is_ok());
        token.store(true, Ordering::Relaxed);
        assert!(matches!(check_cancel(&token), Err(crate::Error::Cancelled)));
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cirrus-core --lib convert::progress`
Expected: FAIL — `error[E0583]: file not found for module 'progress'` (module not declared yet) or, once declared, `error[E0425]: cannot find function 'eta_of' in this scope`.

- [ ] **Step 3: Declare the module**

In `crates/cirrus-core/src/convert/mod.rs`, add at the top (keep the existing `pub mod indexer;` / `pub mod sampler;` lines AND plan 03's re-exports `pub use indexer::{index_chunk, sample_children_into, ChunkNode, IndexParams};` / `pub use sampler::OccupancyGrid;` — later tasks and tests import them from `cirrus_core::convert`):

```rust
pub mod progress;

pub use progress::{CancelToken, Pass, Progress, ProgressFn};
```

- [ ] **Step 4: Write the implementation**

Prepend to `crates/cirrus-core/src/convert/progress.rs` (above the test module):

```rust
//! Progress reporting and cooperative cancellation for the converter.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Which converter pass a [`Progress`] event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    Bounds,
    Chunking,
    Indexing,
    Finalize,
}

/// One progress event. `done`/`total` are point counts, except in [`Pass::Bounds`]
/// where they count source files.
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub pass: Pass,
    pub done: u64,
    pub total: u64,
    pub eta: Option<Duration>,
}

/// Callback the converter invokes from arbitrary worker threads.
pub type ProgressFn<'a> = &'a (dyn Fn(Progress) + Sync);

/// Cooperative cancel flag, checked once per batch and once per chunk.
pub type CancelToken = Arc<AtomicBool>;

/// `elapsed * (total - done) / done`, or `None` before the first unit is done.
fn eta_of(elapsed: Duration, done: u64, total: u64) -> Option<Duration> {
    if done == 0 {
        return None;
    }
    let remaining = total.saturating_sub(done) as f64;
    Some(Duration::from_secs_f64(
        elapsed.as_secs_f64() * remaining / done as f64,
    ))
}

/// Counts completed units and forwards at most one report every 200 ms
/// (plus always the first one and always the completing one).
pub(crate) struct ProgressTracker {
    pass: Pass,
    total: u64,
    done: AtomicU64,
    started: Instant,
    last_report: Mutex<Instant>,
}

impl ProgressTracker {
    pub fn new(pass: Pass, total: u64) -> Self {
        let now = Instant::now();
        ProgressTracker {
            pass,
            total,
            done: AtomicU64::new(0),
            started: now,
            last_report: Mutex::new(now),
        }
    }

    /// Adds `n` completed units and reports if the throttle allows it.
    /// `n` must be > 0.
    pub fn add(&self, n: u64, report: ProgressFn) {
        let done = self.done.fetch_add(n, Ordering::Relaxed) + n;
        let now = Instant::now();
        let first = done == n;
        let complete = self.total > 0 && done >= self.total;
        {
            let mut last = self.last_report.lock().unwrap();
            if !first && !complete && now.duration_since(*last) < Duration::from_millis(200) {
                return;
            }
            *last = now;
        }
        report(Progress {
            pass: self.pass,
            done,
            total: self.total,
            eta: eta_of(now.duration_since(self.started), done, self.total),
        });
    }
}

/// `Err(Error::Cancelled)` once the token is set.
pub(crate) fn check_cancel(cancel: &CancelToken) -> crate::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(crate::Error::Cancelled)
    } else {
        Ok(())
    }
}
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p cirrus-core --lib convert::progress`
Expected: PASS — `test result: ok. 6 passed`.

- [ ] **Step 6: Lint**

Run: `cargo clippy --all-targets -- -D warnings`
Expected: no warnings. (`ProgressTracker`/`check_cancel` are `pub(crate)` and used only by tests at this point; if `dead_code` fires, that is expected to disappear in Task 2 — do NOT add `#[allow(dead_code)]` permanently; add it only if the lint blocks the commit, and delete it in Task 2.)

- [ ] **Step 7: Commit**

```bash
git add crates/cirrus-core/src/convert/progress.rs crates/cirrus-core/src/convert/mod.rs
git commit -m "feat(convert): progress tracker and cancel token"
```

Body trailer (required):
```
Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc
```

---

### Task 2: Pass 1 — bounds, scale and spacing

**Files:**
- Create: `crates/cirrus-core/src/convert/test_support.rs` (`#[cfg(test)]` only)
- Create: `crates/cirrus-core/src/convert/bounds.rs`
- Modify: `crates/cirrus-core/src/convert/mod.rs`

**Interfaces:**
- Consumes: `Aabb` (`new`, `size`, `union`, `cubed`), `Error::Source`, `PointSource::{info, read_batches}`, `SourceInfo { path, num_points, bbox, .. }`, `PointBatch { xyz, .. }`, `ProgressTracker`, `check_cancel`, `Pass`, `ProgressFn`, `CancelToken`.
- Produces:
  - `pub struct Bounds { pub cube: Aabb, pub tight: Aabb, pub total_points: u64 }`
  - `pub fn compute_bounds(sources: &mut [Box<dyn PointSource>], progress: ProgressFn, cancel: &CancelToken) -> crate::Result<Bounds>`
  - `pub fn choose_scale(edge: f64) -> [f64; 3]`
  - `pub fn choose_spacing(edge: f64, override_: Option<f64>) -> f64`
  - `#[cfg(test)] crate::convert::test_support::{TestPt, MemSource, random_points}` — used by Tasks 3 and 5.

- [ ] **Step 1: Write the shared test helper**

Create `crates/cirrus-core/src/convert/test_support.rs` (complete file; it is compiled only under `cfg(test)`):

```rust
//! Test-only helpers shared by the `convert` unit tests.

use crate::format::node::Aabb;
use crate::source::{PointBatch, PointSource, SourceInfo};
use std::path::PathBuf;

/// One synthetic point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TestPt {
    pub xyz: [f64; 3],
    pub rgb: [u16; 3],
    pub intensity: u16,
}

/// Deterministic points inside `bbox` from a 64-bit LCG (no rand dependency).
pub fn random_points(n: usize, seed: u64, bbox: Aabb) -> Vec<TestPt> {
    let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    let mut next = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 11) as f64) / ((1u64 << 53) as f64)
    };
    let size = bbox.size();
    (0..n)
        .map(|_| {
            let x = bbox.min[0] + next() * size[0];
            let y = bbox.min[1] + next() * size[1];
            let z = bbox.min[2] + next() * size[2];
            let r = (next() * 65535.0) as u16;
            let g = (next() * 65535.0) as u16;
            let b = (next() * 65535.0) as u16;
            let i = (next() * 65535.0) as u16;
            TestPt { xyz: [x, y, z], rgb: [r, g, b], intensity: i }
        })
        .collect()
}

/// A `PointSource` backed by pre-built batches in memory.
pub struct MemSource {
    info: SourceInfo,
    batches: Vec<PointBatch>,
}

impl MemSource {
    /// Builds a source from `pts`, split into batches of `batch_size`.
    /// When `with_bbox` is false the source reports `num_points: None` and
    /// `bbox: None`, forcing pass 1 to stream it (the PLY case).
    pub fn new(path: &str, pts: &[TestPt], batch_size: usize, with_bbox: bool) -> Self {
        let mut bbox: Option<Aabb> = None;
        for p in pts {
            let b = Aabb::new(p.xyz, p.xyz);
            bbox = Some(match bbox {
                Some(acc) => acc.union(&b),
                None => b,
            });
        }
        let batches = pts
            .chunks(batch_size.max(1))
            .map(|chunk| PointBatch {
                xyz: chunk.iter().map(|p| p.xyz).collect(),
                rgb: Some(chunk.iter().map(|p| p.rgb).collect()),
                intensity: Some(chunk.iter().map(|p| p.intensity).collect()),
                normals: None,
                extras: Vec::new(),
            })
            .collect();
        let info = SourceInfo {
            path: PathBuf::from(path),
            num_points: if with_bbox { Some(pts.len() as u64) } else { None },
            bbox: if with_bbox { bbox } else { None },
            has_rgb: true,
            has_intensity: true,
            has_normals: false,
            extras: Vec::new(),
        };
        MemSource { info, batches }
    }

    /// Number of times `read_batches` has produced a batch — not tracked; use
    /// `scanned()` on a wrapper if needed.
    pub fn batch_count(&self) -> usize {
        self.batches.len()
    }
}

impl PointSource for MemSource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn read_batches(
        &mut self,
        _batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> crate::Result<()>,
    ) -> crate::Result<()> {
        for b in &self.batches {
            f(b.clone())?;
        }
        Ok(())
    }
}
```

- [ ] **Step 2: Write the failing test**

Create `crates/cirrus-core/src/convert/bounds.rs` with ONLY this test module for now:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::test_support::{random_points, MemSource};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    fn noop(_p: Progress) {}

    #[test]
    fn unions_header_bbox_and_scans_headerless_source() {
        let a = random_points(1_000, 1, Aabb::new([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]));
        let b = random_points(500, 2, Aabb::new([20.0, 0.0, 0.0], [30.0, 4.0, 2.0]));
        let mut sources: Vec<Box<dyn PointSource>> = vec![
            Box::new(MemSource::new("a.las", &a, 256, true)),   // header bbox
            Box::new(MemSource::new("b.ply", &b, 256, false)),  // must be scanned
        ];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let bounds = compute_bounds(&mut sources, &noop, &cancel).unwrap();

        assert_eq!(bounds.total_points, 1_500);
        // tight must cover both clouds
        let all = a.iter().chain(b.iter());
        for p in all {
            assert!(bounds.tight.contains(p.xyz), "point {:?} outside tight bbox", p.xyz);
        }
        assert!(bounds.tight.min[0] < 1.0 && bounds.tight.max[0] > 29.0);
    }

    #[test]
    fn cube_is_cubic_and_centered_on_tight() {
        let p = random_points(200, 3, Aabb::new([0.0, 0.0, 0.0], [100.0, 10.0, 1.0]));
        let mut sources: Vec<Box<dyn PointSource>> = vec![Box::new(MemSource::new("a.las", &p, 64, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let b = compute_bounds(&mut sources, &noop, &cancel).unwrap();
        let s = b.cube.size();
        assert!((s[0] - s[1]).abs() < 1e-9 && (s[1] - s[2]).abs() < 1e-9, "cube not cubic: {s:?}");
        for axis in 0..3 {
            let tc = 0.5 * (b.tight.min[axis] + b.tight.max[axis]);
            let cc = 0.5 * (b.cube.min[axis] + b.cube.max[axis]);
            assert!((tc - cc).abs() < 1e-9, "axis {axis} not centered");
            assert!(b.cube.min[axis] <= b.tight.min[axis] + 1e-9);
            assert!(b.cube.max[axis] >= b.tight.max[axis] - 1e-9);
        }
    }

    #[test]
    fn scale_is_finer_below_100_m() {
        assert_eq!(choose_scale(50.0), [0.0001; 3]);
        assert_eq!(choose_scale(500.0), [0.001; 3]);
        assert_eq!(choose_scale(100.0), [0.001; 3]);
    }

    #[test]
    fn spacing_is_edge_over_128_unless_overridden() {
        assert!((choose_spacing(256.0, None) - 2.0).abs() < 1e-12);
        assert!((choose_spacing(256.0, Some(0.5)) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn empty_input_set_is_an_error() {
        let mut sources: Vec<Box<dyn PointSource>> = Vec::new();
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        assert!(matches!(compute_bounds(&mut sources, &noop, &cancel), Err(crate::Error::Source { .. })));
    }

    #[test]
    fn zero_points_is_an_error() {
        let mut sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("empty.ply", &[], 64, false))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        assert!(matches!(compute_bounds(&mut sources, &noop, &cancel), Err(crate::Error::Source { .. })));
    }

    #[test]
    fn cancel_before_call_returns_cancelled() {
        let p = random_points(100, 4, Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]));
        let mut sources: Vec<Box<dyn PointSource>> = vec![Box::new(MemSource::new("a.las", &p, 16, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(true));
        assert!(matches!(compute_bounds(&mut sources, &noop, &cancel), Err(crate::Error::Cancelled)));
    }

    #[test]
    fn progress_reports_once_per_source() {
        let p = random_points(100, 5, Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]));
        let calls = AtomicUsize::new(0);
        let sink = |pr: Progress| {
            assert_eq!(pr.pass, Pass::Bounds);
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let mut sources: Vec<Box<dyn PointSource>> = vec![
            Box::new(MemSource::new("a.las", &p, 16, true)),
            Box::new(MemSource::new("b.las", &p, 16, true)),
        ];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        compute_bounds(&mut sources, &sink, &cancel).unwrap();
        // first add always reports, last add completes → 2 reports for 2 sources
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }
}
```

- [ ] **Step 3: Declare the modules**

In `crates/cirrus-core/src/convert/mod.rs` add:

```rust
pub(crate) mod bounds;
#[cfg(test)]
pub(crate) mod test_support;
```

- [ ] **Step 4: Run test to verify it fails**

Run: `cargo test -p cirrus-core --lib convert::bounds`
Expected: FAIL — `error[E0425]: cannot find function 'compute_bounds' in this scope` (and the same for `choose_scale`, `choose_spacing`, `Bounds`).

- [ ] **Step 5: Write the implementation**

Prepend to `crates/cirrus-core/src/convert/bounds.rs`:

```rust
//! Pass 1: bounding box, point total, and the derived quantization constants.

use crate::convert::progress::{check_cancel, CancelToken, Pass, Progress, ProgressFn, ProgressTracker};
use crate::format::node::Aabb;
use crate::source::PointSource;
use crate::{Error, Result};
use std::path::PathBuf;

/// Result of pass 1.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    /// Cubic root bbox (global f64) — becomes `metadata.boundingBox`.
    pub cube: Aabb,
    /// Tight bbox of the actual points — becomes the `position` attribute min/max.
    pub tight: Aabb,
    pub total_points: u64,
}

/// Unions the bounding boxes of all sources, streaming any source whose header
/// carries neither a bbox nor a point count (PLY).
pub fn compute_bounds(
    sources: &mut [Box<dyn PointSource>],
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<Bounds> {
    if sources.is_empty() {
        return Err(Error::Source {
            file: PathBuf::new(),
            offset: 0,
            detail: "no input files given".to_string(),
        });
    }

    let tracker = ProgressTracker::new(Pass::Bounds, sources.len() as u64);
    let mut tight: Option<Aabb> = None;
    let mut total: u64 = 0;

    for source in sources.iter_mut() {
        check_cancel(cancel)?;
        let (num_points, bbox, path) = {
            let info = source.info();
            (info.num_points, info.bbox, info.path.clone())
        };

        match (num_points, bbox) {
            (Some(n), Some(b)) => {
                total += n;
                tight = Some(match tight {
                    Some(acc) => acc.union(&b),
                    None => b,
                });
            }
            _ => {
                // Header has no usable bbox/count: stream the file once.
                let mut scanned: Option<Aabb> = None;
                let mut count: u64 = 0;
                source.read_batches(1_000_000, &mut |batch| {
                    check_cancel(cancel)?;
                    for p in &batch.xyz {
                        let b = Aabb::new(*p, *p);
                        scanned = Some(match scanned {
                            Some(acc) => acc.union(&b),
                            None => b,
                        });
                    }
                    count += batch.len() as u64;
                    Ok(())
                })?;
                log::debug!("scanned {} for bounds: {} points", path.display(), count);
                total += count;
                if let Some(b) = scanned {
                    tight = Some(match tight {
                        Some(acc) => acc.union(&b),
                        None => b,
                    });
                }
            }
        }
        tracker.add(1, progress);
    }

    let tight = match (tight, total) {
        (Some(b), n) if n > 0 => b,
        _ => {
            return Err(Error::Source {
                file: sources[0].info().path.clone(),
                offset: 0,
                detail: "inputs contain no points".to_string(),
            })
        }
    };

    Ok(Bounds { cube: tight.cubed(), tight, total_points: total })
}

/// Quantization step: 0.1 mm below a 100 m cube edge, 1 mm above.
pub fn choose_scale(edge: f64) -> [f64; 3] {
    let s = if edge < 100.0 { 0.0001 } else { 0.001 };
    [s, s, s]
}

/// Root sample spacing: `edge / 128` unless the user passed `--spacing`.
pub fn choose_spacing(edge: f64, override_: Option<f64>) -> f64 {
    override_.unwrap_or(edge / 128.0)
}
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo test -p cirrus-core --lib convert::bounds`
Expected: PASS — `test result: ok. 8 passed`.

- [ ] **Step 7: Lint and full test run**

Run: `cargo clippy --all-targets -- -D warnings && cargo test -p cirrus-core`
Expected: clippy clean, all tests pass.

- [ ] **Step 8: Commit**

```bash
git add crates/cirrus-core/src/convert/bounds.rs crates/cirrus-core/src/convert/test_support.rs crates/cirrus-core/src/convert/mod.rs
git commit -m "feat(convert): pass 1 bounds, scale and spacing"
```

With the standard trailer.

---

### Task 3: Pass 2 — chunking sources into a grid of temp files

**Files:**
- Create: `crates/cirrus-core/src/convert/chunker.rs`
- Modify: `crates/cirrus-core/src/convert/mod.rs`

**Interfaces:**
- Consumes: `Aabb`, `Attribute`, `RecordLayout { record_size, rgb, intensity, normal, extras, write_record }`, `Quantizer { quantize, dequantize_local }`, `PointSource`, `PointBatch`, `AttributeSet::apply`, `ProgressTracker`, `check_cancel`, `Error::Attr`.
- Produces:
  - `pub fn choose_chunk_level(total_points: u64) -> u32`
  - `pub fn cell_name(cx: u32, cy: u32, cz: u32, level: u32) -> String`
  - `pub fn cell_index(cx: u32, cy: u32, cz: u32, level: u32) -> usize`
  - `pub struct ChunkFiles` (`new`, `append`, `points`, `path_of`, `finish`)
  - `pub struct CellBuffers` (`new`, `push`, `flush_all`)
  - `pub struct AttrStats` (`new`, `add_position`, `add_rgb`, `add_intensity`, `add_extra`, `merge`, `apply_to`)
  - `pub struct ChunkResult { pub level: u32, pub cells: Vec<(usize, String, PathBuf, u64)>, pub stats: AttrStats }`
  - `pub fn chunk_sources(sources: Vec<Box<dyn PointSource>>, attrs: &AttributeSet, layout: &RecordLayout, quantizer: &Quantizer, cube: &Aabb, total_points: u64, level: u32, tmp_dir: &Path, progress: ProgressFn, cancel: &CancelToken) -> crate::Result<ChunkResult>`

**Cell numbering (used by every later task):** `n = 1 << level` cells per axis; `cell_index(cx, cy, cz, level) = ((cx * n) + cy) * n + cz`; the file for a cell is `tmp_dir/<cell_name(cx,cy,cz,level)>.bin`.

- [ ] **Step 1: Write the failing test**

Create `crates/cirrus-core/src/convert/chunker.rs` with ONLY this test module:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::test_support::{random_points, MemSource, TestPt};
    use crate::source::AttributeSet;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn noop(_p: Progress) {}

    fn setup() -> (AttributeSet, Vec<Attribute>, RecordLayout, Quantizer, Aabb) {
        let attrs = AttributeSet { rgb: true, intensity: true, normals: false, extras: Vec::new() };
        let attributes = attrs.to_attributes();
        let layout = RecordLayout::from_attributes(&attributes).unwrap();
        let cube = Aabb::new([0.0, 0.0, 0.0], [200.0, 200.0, 200.0]);
        let quantizer = Quantizer { offset: cube.min, scale: [0.001, 0.001, 0.001] };
        (attrs, attributes, layout, quantizer, cube)
    }

    #[test]
    fn chunk_level_is_smallest_level_under_ten_million() {
        assert_eq!(choose_chunk_level(1_000), 0);
        assert_eq!(choose_chunk_level(10_000_000), 0);
        assert_eq!(choose_chunk_level(10_000_001), 1);
        assert_eq!(choose_chunk_level(80_000_001), 2);
        assert_eq!(choose_chunk_level(u64::MAX), 5); // clamped
    }

    #[test]
    fn cell_names_follow_potree_digit_order() {
        assert_eq!(cell_name(0, 0, 0, 0), "r");
        assert_eq!(cell_name(1, 0, 1, 1), "r5");
        assert_eq!(cell_name(3, 2, 1, 2), "r65");
        assert_eq!(cell_name(0, 0, 0, 2), "r00");
    }

    #[test]
    fn chunks_all_points_into_non_empty_cells_only() {
        let dir = tempfile::tempdir().unwrap();
        let (attrs, attributes, layout, quantizer, cube) = setup();
        let pts = random_points(100_000, 7, Aabb::new([1.0, 1.0, 1.0], [199.0, 199.0, 60.0]));
        let sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("a.las", &pts, 8_192, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));

        let res = chunk_sources(
            sources, &attrs, &layout, &quantizer, &cube, 100_000, 2,
            dir.path(), &noop, &cancel,
        )
        .unwrap();

        assert_eq!(res.level, 2);
        // 4^3 = 64 possible cells; only occupied ones exist on disk.
        assert!(res.cells.len() <= 64 && !res.cells.is_empty());
        let on_disk: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(on_disk.len(), res.cells.len(), "empty cells must not create files");

        let mut total_bytes = 0u64;
        let mut total_points = 0u64;
        for (_idx, name, path, points) in &res.cells {
            let len = std::fs::metadata(path).unwrap().len();
            assert_eq!(len as usize % layout.record_size, 0);
            assert_eq!(len / layout.record_size as u64, *points, "count mismatch for {name}");
            total_bytes += len;
            total_points += points;
        }
        assert_eq!(total_points, 100_000);
        assert_eq!(total_bytes, 100_000 * layout.record_size as u64);

        // stats land on the schema
        let mut attributes = attributes;
        res.stats.apply_to(&mut attributes);
        let pos = attributes.iter().find(|a| a.name == "position").unwrap();
        let min_x = pts.iter().map(|p| p.xyz[0]).fold(f64::INFINITY, f64::min);
        let max_x = pts.iter().map(|p| p.xyz[0]).fold(f64::NEG_INFINITY, f64::max);
        assert!((pos.min[0] - min_x).abs() < 1e-9 && (pos.max[0] - max_x).abs() < 1e-9);
        let rgb = attributes.iter().find(|a| a.name == "rgb").unwrap();
        assert_eq!(rgb.max[0] as u16, pts.iter().map(|p| p.rgb[0]).max().unwrap());
        let inten = attributes.iter().find(|a| a.name == "intensity").unwrap();
        assert_eq!(inten.max[0] as u16, pts.iter().map(|p| p.intensity).max().unwrap());
    }

    #[test]
    fn points_land_in_the_cell_that_contains_them() {
        let dir = tempfile::tempdir().unwrap();
        let (attrs, _attributes, layout, quantizer, cube) = setup();
        let pts: Vec<TestPt> = [
            [10.0, 10.0, 10.0],    // cell (0,0,0) -> "r0"
            [190.0, 10.0, 190.0],  // cell (1,0,1) -> "r5"
            [190.0, 190.0, 190.0], // cell (1,1,1) -> "r7"
        ]
        .iter()
        .map(|p| TestPt { xyz: *p, rgb: [1, 2, 3], intensity: 4 })
        .collect();
        let sources: Vec<Box<dyn PointSource>> = vec![Box::new(MemSource::new("a.las", &pts, 8, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let res = chunk_sources(
            sources, &attrs, &layout, &quantizer, &cube, 3, 1, dir.path(), &noop, &cancel,
        )
        .unwrap();
        let mut names: Vec<String> = res.cells.iter().map(|c| c.1.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["r0".to_string(), "r5".to_string(), "r7".to_string()]);
    }

    #[test]
    fn max_face_points_clamp_into_the_last_cell() {
        let dir = tempfile::tempdir().unwrap();
        let (attrs, _attributes, layout, quantizer, cube) = setup();
        let pts = vec![TestPt { xyz: [200.0, 200.0, 200.0], rgb: [0, 0, 0], intensity: 0 }];
        let sources: Vec<Box<dyn PointSource>> = vec![Box::new(MemSource::new("a.las", &pts, 8, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let res = chunk_sources(
            sources, &attrs, &layout, &quantizer, &cube, 1, 1, dir.path(), &noop, &cancel,
        )
        .unwrap();
        assert_eq!(res.cells.len(), 1);
        assert_eq!(res.cells[0].1, "r7");
    }

    #[test]
    fn cancel_stops_chunking_without_panic() {
        let dir = tempfile::tempdir().unwrap();
        let (attrs, _attributes, layout, quantizer, cube) = setup();
        let pts = random_points(50_000, 9, Aabb::new([1.0, 1.0, 1.0], [199.0, 199.0, 199.0]));
        let sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("a.las", &pts, 1_000, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let sink = move |_p: Progress| flag.store(true, Ordering::Relaxed);
        let err = chunk_sources(
            sources, &attrs, &layout, &quantizer, &cube, 50_000, 1,
            dir.path(), &sink, &cancel,
        )
        .unwrap_err();
        assert!(matches!(err, crate::Error::Cancelled), "got {err:?}");
    }
}
```

- [ ] **Step 2: Declare the module**

In `crates/cirrus-core/src/convert/mod.rs` add:

```rust
pub(crate) mod chunker;
```

- [ ] **Step 3: Run test to verify it fails**

Run: `cargo test -p cirrus-core --lib convert::chunker`
Expected: FAIL — `error[E0425]: cannot find function 'choose_chunk_level' in this scope` and friends.

- [ ] **Step 4: Write the implementation**

Prepend to `crates/cirrus-core/src/convert/chunker.rs`:

```rust
//! Pass 2: bin every input point into a `2^level` grid of temporary files.

use crate::convert::progress::{
    check_cancel, CancelToken, Pass, Progress, ProgressFn, ProgressTracker,
};
use crate::format::layout::RecordLayout;
use crate::format::metadata::{Attribute, Quantizer};
use crate::format::node::Aabb;
use crate::source::{AttributeSet, PointSource};
use crate::{Error, Result};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Max points we want in one chunk (drives the grid level).
const MAX_CHUNK_POINTS: u64 = 10_000_000;
/// Per-cell buffer flush threshold.
const CELL_FLUSH_BYTES: usize = 4 * 1024 * 1024;
/// Per-worker total buffer cap: with 8^5 cells the 4 MiB per-cell threshold
/// alone could hold 128 GiB, so one worker also flushes everything once its
/// staged bytes exceed this.
const THREAD_BUFFER_CAP: usize = 256 * 1024 * 1024;

/// Smallest `L` in `0..=5` with `total_points / 8^L <= 10_000_000`.
pub fn choose_chunk_level(total_points: u64) -> u32 {
    let mut level = 0u32;
    let mut per = total_points;
    while per > MAX_CHUNK_POINTS && level < 5 {
        level += 1;
        per /= 8;
    }
    level
}

/// Potree node name of a grid cell: `"r"` then one octal digit per level,
/// coarsest bit first, `x` in bit 2, `y` in bit 1, `z` in bit 0.
pub fn cell_name(cx: u32, cy: u32, cz: u32, level: u32) -> String {
    let mut s = String::with_capacity(level as usize + 1);
    s.push('r');
    for i in 0..level {
        let shift = level - 1 - i;
        let d = (((cx >> shift) & 1) << 2) | (((cy >> shift) & 1) << 1) | ((cz >> shift) & 1);
        s.push((b'0' + d as u8) as char);
    }
    s
}

/// Linear index of a grid cell.
pub fn cell_index(cx: u32, cy: u32, cz: u32, level: u32) -> usize {
    let n = 1usize << level;
    ((cx as usize * n) + cy as usize) * n + cz as usize
}

fn cell_coords(index: usize, level: u32) -> (u32, u32, u32) {
    let n = 1usize << level;
    let cz = index % n;
    let cy = (index / n) % n;
    let cx = index / (n * n);
    (cx as u32, cy as u32, cz as u32)
}

/// Lazily-created append handles, one per grid cell. `Sync`: every worker
/// appends through the same instance.
pub struct ChunkFiles {
    dir: PathBuf,
    level: u32,
    record_size: usize,
    files: Vec<Mutex<Option<File>>>,
    /// Points appended per cell.
    counts: Vec<AtomicU64>,
}

impl ChunkFiles {
    pub fn new(dir: &Path, level: u32, record_size: usize) -> Self {
        let cells = 8usize.pow(level);
        ChunkFiles {
            dir: dir.to_path_buf(),
            level,
            record_size,
            files: (0..cells).map(|_| Mutex::new(None)).collect(),
            counts: (0..cells).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    pub fn path_of(&self, cell: usize) -> PathBuf {
        let (cx, cy, cz) = cell_coords(cell, self.level);
        self.dir
            .join(format!("{}.bin", cell_name(cx, cy, cz, self.level)))
    }

    /// Appends whole records to a cell file, creating it on first use.
    pub fn append(&self, cell: usize, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        {
            let mut slot = self.files[cell].lock().unwrap();
            if slot.is_none() {
                let f = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(self.path_of(cell))?;
                *slot = Some(f);
            }
            slot.as_mut().unwrap().write_all(bytes)?;
        }
        self.counts[cell].fetch_add((bytes.len() / self.record_size) as u64, Ordering::Relaxed);
        Ok(())
    }

    pub fn points(&self, cell: usize) -> u64 {
        self.counts[cell].load(Ordering::Relaxed)
    }

    /// Closes every open handle and lists the non-empty cells.
    pub fn finish(self) -> Vec<(usize, String, PathBuf, u64)> {
        let mut out = Vec::new();
        for cell in 0..self.files.len() {
            let points = self.points(cell);
            if points == 0 {
                continue;
            }
            let (cx, cy, cz) = cell_coords(cell, self.level);
            out.push((
                cell,
                cell_name(cx, cy, cz, self.level),
                self.path_of(cell),
                points,
            ));
        }
        drop(self.files); // closes the handles
        out
    }
}

/// One worker's per-cell staging buffers.
pub struct CellBuffers {
    bufs: Vec<Vec<u8>>,
    total: usize,
}

impl CellBuffers {
    pub fn new(level: u32) -> Self {
        CellBuffers {
            bufs: vec![Vec::new(); 8usize.pow(level)],
            total: 0,
        }
    }

    /// Stages one record, flushing that cell at 4 MiB and everything at the
    /// per-worker cap.
    pub fn push(&mut self, files: &ChunkFiles, cell: usize, record: &[u8]) -> Result<()> {
        self.bufs[cell].extend_from_slice(record);
        self.total += record.len();
        if self.bufs[cell].len() >= CELL_FLUSH_BYTES {
            files.append(cell, &self.bufs[cell])?;
            self.total -= self.bufs[cell].len();
            self.bufs[cell].clear();
        }
        if self.total >= THREAD_BUFFER_CAP {
            self.flush_all(files)?;
        }
        Ok(())
    }

    pub fn flush_all(&mut self, files: &ChunkFiles) -> Result<()> {
        for cell in 0..self.bufs.len() {
            if !self.bufs[cell].is_empty() {
                files.append(cell, &self.bufs[cell])?;
                self.bufs[cell].clear();
            }
        }
        self.total = 0;
        Ok(())
    }
}

/// Real per-attribute ranges. Needed because the Potree viewer picks 8- vs
/// 16-bit RGB from the `rgb` attribute max.
#[derive(Debug, Clone, PartialEq)]
pub struct AttrStats {
    pub position_min: [f64; 3],
    pub position_max: [f64; 3],
    pub rgb_min: [u16; 3],
    pub rgb_max: [u16; 3],
    pub intensity_min: u16,
    pub intensity_max: u16,
    pub extras_min: Vec<f32>,
    pub extras_max: Vec<f32>,
    seen_rgb: bool,
    seen_intensity: bool,
}

impl AttrStats {
    pub fn new(num_extras: usize) -> Self {
        AttrStats {
            position_min: [f64::INFINITY; 3],
            position_max: [f64::NEG_INFINITY; 3],
            rgb_min: [u16::MAX; 3],
            rgb_max: [0; 3],
            intensity_min: u16::MAX,
            intensity_max: 0,
            extras_min: vec![f32::INFINITY; num_extras],
            extras_max: vec![f32::NEG_INFINITY; num_extras],
            seen_rgb: false,
            seen_intensity: false,
        }
    }

    pub fn add_position(&mut self, p: [f64; 3]) {
        for a in 0..3 {
            self.position_min[a] = self.position_min[a].min(p[a]);
            self.position_max[a] = self.position_max[a].max(p[a]);
        }
    }

    pub fn add_rgb(&mut self, c: [u16; 3]) {
        self.seen_rgb = true;
        for a in 0..3 {
            self.rgb_min[a] = self.rgb_min[a].min(c[a]);
            self.rgb_max[a] = self.rgb_max[a].max(c[a]);
        }
    }

    pub fn add_intensity(&mut self, i: u16) {
        self.seen_intensity = true;
        self.intensity_min = self.intensity_min.min(i);
        self.intensity_max = self.intensity_max.max(i);
    }

    pub fn add_extra(&mut self, index: usize, v: f32) {
        self.extras_min[index] = self.extras_min[index].min(v);
        self.extras_max[index] = self.extras_max[index].max(v);
    }

    pub fn merge(&mut self, other: &AttrStats) {
        for a in 0..3 {
            self.position_min[a] = self.position_min[a].min(other.position_min[a]);
            self.position_max[a] = self.position_max[a].max(other.position_max[a]);
            self.rgb_min[a] = self.rgb_min[a].min(other.rgb_min[a]);
            self.rgb_max[a] = self.rgb_max[a].max(other.rgb_max[a]);
        }
        self.intensity_min = self.intensity_min.min(other.intensity_min);
        self.intensity_max = self.intensity_max.max(other.intensity_max);
        let n = self.extras_min.len().min(other.extras_min.len());
        for i in 0..n {
            self.extras_min[i] = self.extras_min[i].min(other.extras_min[i]);
            self.extras_max[i] = self.extras_max[i].max(other.extras_max[i]);
        }
        self.seen_rgb |= other.seen_rgb;
        self.seen_intensity |= other.seen_intensity;
    }

    /// Fills `min`/`max` on every attribute of the output schema. Attributes
    /// are matched by name; anything non-standard is taken as the next extra,
    /// in schema order (the same order `RecordLayout::extras` uses).
    pub fn apply_to(&self, attrs: &mut [Attribute]) {
        let mut extra = 0usize;
        for a in attrs.iter_mut() {
            match a.name.as_str() {
                "position" => {
                    a.min = self.position_min.to_vec();
                    a.max = self.position_max.to_vec();
                }
                "rgb" if self.seen_rgb => {
                    a.min = self.rgb_min.iter().map(|v| *v as f64).collect();
                    a.max = self.rgb_max.iter().map(|v| *v as f64).collect();
                }
                "intensity" if self.seen_intensity => {
                    a.min = vec![self.intensity_min as f64];
                    a.max = vec![self.intensity_max as f64];
                }
                "normal" => {
                    a.min = vec![-1.0; 3];
                    a.max = vec![1.0; 3];
                }
                _ => {
                    if extra < self.extras_min.len() && self.extras_min[extra].is_finite() {
                        a.min = vec![self.extras_min[extra] as f64];
                        a.max = vec![self.extras_max[extra] as f64];
                    }
                    extra += 1;
                }
            }
        }
    }
}

/// What pass 2 hands to pass 3.
#[derive(Debug, Clone)]
pub struct ChunkResult {
    pub level: u32,
    /// `(cell index, node name, file path, point count)` for non-empty cells.
    pub cells: Vec<(usize, String, PathBuf, u64)>,
    pub stats: AttrStats,
}

/// Streams every source (one rayon task per file) into `tmp_dir`.
#[allow(clippy::too_many_arguments)]
pub fn chunk_sources(
    sources: Vec<Box<dyn PointSource>>,
    attrs: &AttributeSet,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    cube: &Aabb,
    total_points: u64,
    level: u32,
    tmp_dir: &Path,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<ChunkResult> {
    std::fs::create_dir_all(tmp_dir)?;
    let files = ChunkFiles::new(tmp_dir, level, layout.record_size);
    let tracker = ProgressTracker::new(Pass::Chunking, total_points.max(1));
    let stats_all = Mutex::new(AttrStats::new(layout.extras.len()));
    let first_error: Mutex<Option<Error>> = Mutex::new(None);

    rayon::scope(|scope| {
        for mut source in sources {
            let files = &files;
            let tracker = &tracker;
            let stats_all = &stats_all;
            let first_error = &first_error;
            scope.spawn(move |_| {
                let outcome = chunk_one(
                    source.as_mut(),
                    attrs,
                    layout,
                    quantizer,
                    cube,
                    level,
                    files,
                    tracker,
                    progress,
                    cancel,
                );
                match outcome {
                    Ok(stats) => stats_all.lock().unwrap().merge(&stats),
                    Err(e) => {
                        let mut slot = first_error.lock().unwrap();
                        if slot.is_none() {
                            *slot = Some(e);
                        }
                    }
                }
            });
        }
    });

    if let Some(e) = first_error.into_inner().unwrap() {
        return Err(e);
    }

    Ok(ChunkResult {
        level,
        cells: files.finish(),
        stats: stats_all.into_inner().unwrap(),
    })
}

#[allow(clippy::too_many_arguments)]
fn chunk_one(
    source: &mut dyn PointSource,
    attrs: &AttributeSet,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    cube: &Aabb,
    level: u32,
    files: &ChunkFiles,
    tracker: &ProgressTracker,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<AttrStats> {
    let path = source.info().path.clone();
    let cells_per_axis = 1u32 << level;
    let cell_edge = cube.size()[0] / cells_per_axis as f64;
    let mut buffers = CellBuffers::new(level);
    let mut stats = AttrStats::new(layout.extras.len());
    let mut scratch: Vec<u8> = Vec::with_capacity(layout.record_size);
    let mut extra_values: Vec<f32> = vec![0.0; layout.extras.len()];

    source.read_batches(1_000_000, &mut |mut batch| {
        check_cancel(cancel)?;
        attrs.apply(&mut batch);
        let count = batch.len();
        if count == 0 {
            return Ok(());
        }

        // Presence must match the schema; AttributeSet::apply can only drop.
        if layout.rgb.is_some() && batch.rgb.is_none() {
            return Err(Error::Attr {
                name: "rgb".into(),
                detail: format!("missing in {}", path.display()),
            });
        }
        if layout.intensity.is_some() && batch.intensity.is_none() {
            return Err(Error::Attr {
                name: "intensity".into(),
                detail: format!("missing in {}", path.display()),
            });
        }
        if layout.normal.is_some() && batch.normals.is_none() {
            return Err(Error::Attr {
                name: "normal".into(),
                detail: format!("missing in {}", path.display()),
            });
        }
        let extra_map: Vec<usize> = layout
            .extras
            .iter()
            .map(|(name, _)| {
                batch
                    .extras
                    .iter()
                    .position(|(bn, _)| bn == name)
                    .ok_or_else(|| Error::Attr {
                        name: name.clone(),
                        detail: format!("missing in {}", path.display()),
                    })
            })
            .collect::<Result<Vec<_>>>()?;

        for i in 0..count {
            let global = batch.xyz[i];
            let q = quantizer.quantize(global);
            let local = quantizer.dequantize_local(q);
            let mut coord = [0u32; 3];
            for a in 0..3 {
                let c = (local[a] as f64 / cell_edge).floor();
                coord[a] = c.clamp(0.0, (cells_per_axis - 1) as f64) as u32;
            }
            let cell = cell_index(coord[0], coord[1], coord[2], level);

            let rgb = batch.rgb.as_ref().map(|v| v[i]);
            let intensity = batch.intensity.as_ref().map(|v| v[i]);
            let normal = batch.normals.as_ref().map(|v| v[i]);
            for (k, src) in extra_map.iter().enumerate() {
                extra_values[k] = batch.extras[*src].1[i];
            }

            scratch.clear();
            layout.write_record(&mut scratch, q, rgb, intensity, normal, &extra_values);
            buffers.push(files, cell, &scratch)?;

            stats.add_position(global);
            if let Some(c) = rgb {
                stats.add_rgb(c);
            }
            if let Some(v) = intensity {
                stats.add_intensity(v);
            }
            for (k, v) in extra_values.iter().enumerate() {
                stats.add_extra(k, *v);
            }
        }

        tracker.add(count as u64, progress);
        Ok(())
    })?;

    buffers.flush_all(files)?;
    Ok(stats)
}
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p cirrus-core --lib convert::chunker`
Expected: PASS — `test result: ok. 6 passed`.

- [ ] **Step 6: Lint and full test run**

Run: `cargo clippy --all-targets -- -D warnings && cargo test -p cirrus-core`
Expected: clippy clean, all tests pass.

- [ ] **Step 7: Commit**

```bash
git add crates/cirrus-core/src/convert/chunker.rs crates/cirrus-core/src/convert/mod.rs
git commit -m "feat(convert): pass 2 grid chunker"
```

With the standard trailer.

---

### Task 4: Serial `octree.bin` writer thread

**Files:**
- Create: `crates/cirrus-core/src/convert/writer.rs`
- Modify: `crates/cirrus-core/src/convert/mod.rs`

**Interfaces:**
- Consumes: `crate::{Error, Result}`.
- Produces:
  - `pub struct WriteJob { pub name: String, pub bytes: Vec<u8> }`
  - `pub struct OctreeWriter` with `new(dir: &Path) -> crate::Result<Self>`, `sender(&self) -> std::sync::mpsc::SyncSender<WriteJob>`, `finish(self) -> crate::Result<std::collections::HashMap<String, (i64, i64)>>`

- [ ] **Step 1: Write the failing test**

Create `crates/cirrus-core/src/convert/writer.rs` with ONLY this test module:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_jobs_from_several_threads_contiguously() {
        let dir = tempfile::tempdir().unwrap();
        let writer = OctreeWriter::new(dir.path()).unwrap();

        let tx1 = writer.sender();
        let tx2 = writer.sender();
        let h1 = std::thread::spawn(move || {
            tx1.send(WriteJob { name: "r0".into(), bytes: vec![1u8; 10] }).unwrap();
            tx1.send(WriteJob { name: "r1".into(), bytes: vec![2u8; 20] }).unwrap();
        });
        let h2 = std::thread::spawn(move || {
            tx2.send(WriteJob { name: "r2".into(), bytes: vec![3u8; 30] }).unwrap();
        });
        h1.join().unwrap();
        h2.join().unwrap();

        let map = writer.finish().unwrap();
        assert_eq!(map.len(), 3);
        for name in ["r0", "r1", "r2"] {
            assert!(map.contains_key(name), "missing {name}");
        }

        let mut ranges: Vec<(i64, i64)> = map.values().copied().collect();
        ranges.sort();
        let mut expected_offset = 0i64;
        for (offset, len) in &ranges {
            assert_eq!(*offset, expected_offset, "ranges must be contiguous");
            expected_offset += len;
        }
        let file_len = std::fs::metadata(dir.path().join("octree.bin")).unwrap().len();
        assert_eq!(file_len, 60);
        assert_eq!(expected_offset, 60);
    }

    #[test]
    fn zero_length_job_still_gets_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let writer = OctreeWriter::new(dir.path()).unwrap();
        let tx = writer.sender();
        tx.send(WriteJob { name: "r".into(), bytes: vec![7u8; 4] }).unwrap();
        tx.send(WriteJob { name: "r0".into(), bytes: Vec::new() }).unwrap();
        drop(tx);
        let map = writer.finish().unwrap();
        assert_eq!(map["r"], (0, 4));
        assert_eq!(map["r0"], (4, 0));
    }
}
```

- [ ] **Step 2: Declare the module**

In `crates/cirrus-core/src/convert/mod.rs` add:

```rust
pub(crate) mod writer;
```

- [ ] **Step 3: Run test to verify it fails**

Run: `cargo test -p cirrus-core --lib convert::writer`
Expected: FAIL — `error[E0433]: failed to resolve: use of undeclared type 'OctreeWriter'`.

- [ ] **Step 4: Write the implementation**

Prepend to `crates/cirrus-core/src/convert/writer.rs`:

```rust
//! The single thread that owns `octree.bin`. Every node is appended once, in
//! arrival order, and its byte range is remembered by node name.

use crate::{Error, Result};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::thread::JoinHandle;

/// One node's serialized records.
pub struct WriteJob {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Owns the writer thread; clone [`OctreeWriter::sender`] per rayon worker.
pub struct OctreeWriter {
    tx: SyncSender<WriteJob>,
    handle: JoinHandle<Result<HashMap<String, (i64, i64)>>>,
}

impl OctreeWriter {
    /// Creates `<dir>/octree.bin` and starts the writer thread.
    pub fn new(dir: &Path) -> Result<Self> {
        let file = File::create(dir.join("octree.bin"))?;
        let (tx, rx) = sync_channel::<WriteJob>(64);
        let handle = std::thread::spawn(move || -> Result<HashMap<String, (i64, i64)>> {
            let mut out = BufWriter::with_capacity(8 * 1024 * 1024, file);
            let mut map: HashMap<String, (i64, i64)> = HashMap::new();
            let mut offset: i64 = 0;
            for job in rx {
                let len = job.bytes.len() as i64;
                if len > 0 {
                    out.write_all(&job.bytes)?;
                }
                map.insert(job.name, (offset, len));
                offset += len;
            }
            out.flush()?;
            Ok(map)
        });
        Ok(OctreeWriter { tx, handle })
    }

    pub fn sender(&self) -> SyncSender<WriteJob> {
        self.tx.clone()
    }

    /// Drops the writer's own sender, waits for the thread, and returns the
    /// `name -> (byte_offset, byte_size)` map. Every cloned sender must already
    /// be dropped or this blocks.
    pub fn finish(self) -> Result<HashMap<String, (i64, i64)>> {
        drop(self.tx);
        self.handle
            .join()
            .map_err(|_| Error::Io(std::io::Error::other("octree.bin writer thread panicked")))?
    }
}
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p cirrus-core --lib convert::writer`
Expected: PASS — `test result: ok. 2 passed`.

- [ ] **Step 6: Lint**

Run: `cargo clippy --all-targets -- -D warnings`
Expected: no warnings.

- [ ] **Step 7: Commit**

```bash
git add crates/cirrus-core/src/convert/writer.rs crates/cirrus-core/src/convert/mod.rs
git commit -m "feat(convert): serial octree.bin writer thread"
```

With the standard trailer.

---

### Task 5: Pass 3 — memory-gated parallel chunk indexing

**Files:**
- Modify: `crates/cirrus-core/src/convert/mod.rs` (add `MemoryGate`, `ChunkTrees`, `index_chunks` and helpers + unit tests)

**Interfaces:**
- Consumes: `ChunkResult`, `WriteJob`, `OctreeWriter`, `index_chunk`, `IndexParams`, `ChunkNode { level, bbox, records, children, num_points }`, `TreeNode`, `Aabb::child`, `check_cancel`, `ProgressTracker`, `Error::{OutOfMemory, Format, Io}`.
- Produces:
  - `pub(crate) const UNSET: i64 = i64::MIN;`
  - `pub(crate) fn skeleton_node(num_points: u32) -> TreeNode`
  - `pub(crate) fn node_bbox(cube_local: &Aabb, name: &str) -> crate::Result<Aabb>`
  - `pub(crate) struct MemoryGate` (`new`, `acquire`, `release`)
  - `pub(crate) struct ChunkTrees { pub skeletons: HashMap<String, TreeNode>, pub roots: HashMap<String, ChunkNode> }`
  - `fn index_chunks(chunks: &ChunkResult, cube_local: &Aabb, layout: &RecordLayout, quantizer: &Quantizer, tx: &SyncSender<WriteJob>, budget: u64, progress: ProgressFn, cancel: &CancelToken) -> crate::Result<ChunkTrees>`

**Design notes for the implementer:**
- Node names are globally unique: pass 3 writes every node *below* a chunk root (names longer than the chunk name), pass 4 writes levels `0..=L` (names of length ≤ `L+1`). One writer map covers both, so byte ranges are filled by name at the very end.
- A chunk root's records are NOT written here: pass 4 still moves some of its points up to its parent, so its final records are only known after pass 4.
- `TreeNode` byte ranges start at the `UNSET` sentinel so a missed fill is a loud test failure, not a silently wrong `0`.

- [ ] **Step 1: Write the failing test**

Append this test module to `crates/cirrus-core/src/convert/mod.rs`:

```rust
#[cfg(test)]
mod pass3_tests {
    use super::*;
    use crate::convert::chunker::chunk_sources;
    use crate::convert::progress::Progress;
    use crate::convert::test_support::{random_points, MemSource};
    use crate::convert::writer::OctreeWriter;
    use crate::format::metadata::Quantizer;
    use crate::format::node::Aabb;
    use crate::source::{AttributeSet, PointSource};
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    fn noop(_p: Progress) {}

    struct Fixture {
        _dir: tempfile::TempDir,
        chunks: crate::convert::chunker::ChunkResult,
        layout: RecordLayout,
        quantizer: Quantizer,
        cube_local: Aabb,
        out: std::path::PathBuf,
    }

    fn chunked(n: usize, level: u32) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("tmp/chunks");
        std::fs::create_dir_all(&tmp).unwrap();
        let attrs = AttributeSet { rgb: true, intensity: true, normals: false, extras: Vec::new() };
        let attributes = attrs.to_attributes();
        let layout = RecordLayout::from_attributes(&attributes).unwrap();
        let cube = Aabb::new([0.0, 0.0, 0.0], [200.0, 200.0, 200.0]);
        let quantizer = Quantizer { offset: cube.min, scale: [0.001, 0.001, 0.001] };
        let pts = random_points(n, 11, Aabb::new([0.5, 0.5, 0.5], [199.5, 199.5, 199.5]));
        let sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("a.las", &pts, 16_384, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let chunks = chunk_sources(
            sources, &attrs, &layout, &quantizer, &cube, n as u64, level, &tmp, &noop, &cancel,
        )
        .unwrap();
        let out = dir.path().to_path_buf();
        Fixture { _dir: dir, chunks, layout, quantizer, cube_local: Aabb::new([0.0, 0.0, 0.0], [200.0, 200.0, 200.0]), out }
    }

    #[test]
    fn node_bbox_walks_the_name_digits() {
        let cube = Aabb::new([0.0, 0.0, 0.0], [8.0, 8.0, 8.0]);
        assert_eq!(node_bbox(&cube, "r").unwrap(), cube);
        let r0 = node_bbox(&cube, "r0").unwrap();
        assert_eq!(r0, Aabb::new([0.0, 0.0, 0.0], [4.0, 4.0, 4.0]));
        let r7 = node_bbox(&cube, "r7").unwrap();
        assert_eq!(r7, Aabb::new([4.0, 4.0, 4.0], [8.0, 8.0, 8.0]));
        assert!(node_bbox(&cube, "rx").is_err());
    }

    #[test]
    fn indexes_every_chunk_and_keeps_all_points() {
        let f = chunked(200_000, 1);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let writer = OctreeWriter::new(&f.out).unwrap();
        let tx = writer.sender();
        let trees = index_chunks(
            &f.chunks, &f.cube_local, &f.layout, &f.quantizer, &tx,
            8 * 1024 * 1024 * 1024, &noop, &cancel,
        )
        .unwrap();
        drop(tx);
        let map = writer.finish().unwrap();

        assert_eq!(trees.skeletons.len(), f.chunks.cells.len());
        assert_eq!(trees.roots.len(), f.chunks.cells.len());

        // points in written descendants + points retained in chunk roots == input
        let written: u64 = trees
            .skeletons
            .values()
            .map(|t| t.children.iter().flatten().map(|c| sum_tree_points(c)).sum::<u64>())
            .sum();
        let retained: u64 = trees
            .roots
            .values()
            .map(|n| n.num_points(&f.layout) as u64)
            .sum();
        assert_eq!(written + retained, 200_000);

        // every written node has bytes in octree.bin
        let bytes_written: i64 = map.values().map(|(_, len)| *len).sum();
        assert_eq!(bytes_written as u64, written * f.layout.record_size as u64);

        // chunk files are gone
        for (_, _, path, _) in &f.chunks.cells {
            assert!(!path.exists(), "{} was not deleted", path.display());
        }
    }

    #[test]
    fn memory_budget_smaller_than_one_chunk_is_an_error() {
        let f = chunked(20_000, 1);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let writer = OctreeWriter::new(&f.out).unwrap();
        let tx = writer.sender();
        let err = index_chunks(
            &f.chunks, &f.cube_local, &f.layout, &f.quantizer, &tx, 1, &noop, &cancel,
        )
        .unwrap_err();
        drop(tx);
        let _ = writer.finish();
        assert!(matches!(err, crate::Error::OutOfMemory { budget: 1, .. }), "got {err:?}");
    }

    #[test]
    fn memory_gate_blocks_then_admits() {
        let gate = MemoryGate::new(100);
        gate.acquire(60).unwrap();
        let g = std::sync::Arc::new(gate);
        let g2 = g.clone();
        let h = std::thread::spawn(move || {
            g2.acquire(60).unwrap(); // must wait for the release below
            g2.release(60);
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        g.release(60);
        h.join().unwrap();
    }

    fn sum_tree_points(t: &TreeNode) -> u64 {
        t.num_points as u64 + t.children.iter().flatten().map(|c| sum_tree_points(c)).sum::<u64>()
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p cirrus-core --lib convert::pass3_tests`
Expected: FAIL — `error[E0425]: cannot find function 'index_chunks' in this scope` (also `node_bbox`, `MemoryGate`).

- [ ] **Step 3: Write the implementation**

Add to `crates/cirrus-core/src/convert/mod.rs` (above the test module), keeping the module declarations from Tasks 1–4:

```rust
use crate::convert::chunker::ChunkResult;
use crate::convert::indexer::{index_chunk, ChunkNode, IndexParams};
use crate::convert::progress::{check_cancel, CancelToken, Pass, ProgressFn, ProgressTracker};
use crate::convert::writer::WriteJob;
use crate::format::hierarchy::TreeNode;
use crate::format::layout::RecordLayout;
use crate::format::metadata::Quantizer;
use crate::format::node::Aabb;
use crate::{Error, Result};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::sync::{Condvar, Mutex};

/// Byte-range sentinel: every skeleton node must be resolved against the
/// writer map before `hierarchy.bin` is encoded.
pub(crate) const UNSET: i64 = i64::MIN;

/// 32 bytes in flight per point, per the memory model in the spec.
const BYTES_PER_POINT_IN_FLIGHT: u64 = 32;

pub(crate) fn skeleton_node(num_points: u32) -> TreeNode {
    TreeNode {
        num_points,
        byte_offset: UNSET,
        byte_size: UNSET,
        children: Default::default(),
    }
}

/// Local bbox of a node, walking its name digits down from the local cube.
pub(crate) fn node_bbox(cube_local: &Aabb, name: &str) -> Result<Aabb> {
    let mut bbox = *cube_local;
    for c in name.chars().skip(1) {
        let d = c.to_digit(10).filter(|d| *d < 8).ok_or_else(|| Error::Format {
            path: PathBuf::from(name),
            detail: format!("invalid node name digit '{c}'"),
        })?;
        bbox = bbox.child(d as u8);
    }
    Ok(bbox)
}

/// Admission control so that concurrently indexed chunks stay inside the
/// memory budget.
pub(crate) struct MemoryGate {
    budget: u64,
    used: Mutex<u64>,
    cv: Condvar,
}

impl MemoryGate {
    pub fn new(budget: u64) -> Self {
        MemoryGate { budget: budget.max(1), used: Mutex::new(0), cv: Condvar::new() }
    }

    /// Blocks until `bytes` fit. A chunk larger than the whole budget can never
    /// fit and fails immediately.
    pub fn acquire(&self, bytes: u64) -> Result<()> {
        if bytes > self.budget {
            return Err(Error::OutOfMemory { needed: bytes, budget: self.budget });
        }
        let mut used = self.used.lock().unwrap();
        while *used + bytes > self.budget {
            used = self.cv.wait(used).unwrap();
        }
        *used += bytes;
        Ok(())
    }

    pub fn release(&self, bytes: u64) {
        let mut used = self.used.lock().unwrap();
        *used = used.saturating_sub(bytes);
        drop(used);
        self.cv.notify_all();
    }
}

/// Pass 3 output.
pub(crate) struct ChunkTrees {
    /// Per chunk name: hierarchy skeleton of everything BELOW the chunk root
    /// (the root entry itself carries no counts; pass 4 fills it).
    pub skeletons: HashMap<String, TreeNode>,
    /// Per chunk name: the chunk root's records, children stripped.
    pub roots: HashMap<String, ChunkNode>,
}

#[allow(clippy::too_many_arguments)]
fn index_chunks(
    chunks: &ChunkResult,
    cube_local: &Aabb,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    tx: &SyncSender<WriteJob>,
    budget: u64,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<ChunkTrees> {
    // Biggest chunks first: they dominate wall time and peak memory.
    let mut cells = chunks.cells.clone();
    cells.sort_by(|a, b| b.3.cmp(&a.3));

    let total: u64 = cells.iter().map(|c| c.3).sum();
    let tracker = ProgressTracker::new(Pass::Indexing, total.max(1));
    let gate = MemoryGate::new(budget);
    let skeletons: Mutex<HashMap<String, TreeNode>> = Mutex::new(HashMap::new());
    let roots: Mutex<HashMap<String, ChunkNode>> = Mutex::new(HashMap::new());

    cells
        .par_iter()
        .try_for_each(|(_cell, name, path, points)| -> Result<()> {
            check_cancel(cancel)?;
            let need = points.saturating_mul(BYTES_PER_POINT_IN_FLIGHT);
            gate.acquire(need)?;
            let outcome = index_one_chunk(
                name, path, cube_local, chunks.level, layout, quantizer, tx, &skeletons, &roots,
            );
            gate.release(need);
            outcome?;
            tracker.add(*points, progress);
            Ok(())
        })?;

    Ok(ChunkTrees {
        skeletons: skeletons.into_inner().unwrap(),
        roots: roots.into_inner().unwrap(),
    })
}

#[allow(clippy::too_many_arguments)]
fn index_one_chunk(
    name: &str,
    path: &Path,
    cube_local: &Aabb,
    level: u32,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    tx: &SyncSender<WriteJob>,
    skeletons: &Mutex<HashMap<String, TreeNode>>,
    roots: &Mutex<HashMap<String, ChunkNode>>,
) -> Result<()> {
    let records = std::fs::read(path)?;
    let bbox = node_bbox(cube_local, name)?;
    let mut node = index_chunk(records, bbox, level, layout, quantizer, IndexParams::default());

    // Everything below the chunk root goes to octree.bin now.
    let mut skeleton = skeleton_node(0);
    let mut node_name = String::from(name);
    for i in 0..8usize {
        if node.children[i].is_some() {
            node_name.push((b'0' + i as u8) as char);
            let child = node.children[i].as_mut().unwrap();
            skeleton.children[i] = Some(Box::new(emit_subtree(child, &mut node_name, layout, tx)?));
            node_name.pop();
        }
    }

    // The chunk root itself is written by pass 4, after it has donated points
    // to its parent.
    let root = ChunkNode {
        level: node.level,
        bbox: node.bbox,
        records: std::mem::take(&mut node.records),
        children: Default::default(),
    };
    roots.lock().unwrap().insert(name.to_string(), root);
    skeletons.lock().unwrap().insert(name.to_string(), skeleton);
    std::fs::remove_file(path)?;
    Ok(())
}

/// Sends one node and all of its descendants to the writer, returning the
/// matching (byte-range-less) hierarchy skeleton.
fn emit_subtree(
    node: &mut ChunkNode,
    name: &mut String,
    layout: &RecordLayout,
    tx: &SyncSender<WriteJob>,
) -> Result<TreeNode> {
    let num_points = node.num_points(layout);
    let bytes = std::mem::take(&mut node.records);
    tx.send(WriteJob { name: name.clone(), bytes })
        .map_err(|_| Error::Io(std::io::Error::other("octree.bin writer thread stopped")))?;

    let mut tree = skeleton_node(num_points);
    for i in 0..8usize {
        if node.children[i].is_some() {
            name.push((b'0' + i as u8) as char);
            let child = node.children[i].as_mut().unwrap();
            tree.children[i] = Some(Box::new(emit_subtree(child, name, layout, tx)?));
            name.pop();
        }
    }
    Ok(tree)
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p cirrus-core --lib convert::pass3_tests`
Expected: PASS — `test result: ok. 4 passed`.

- [ ] **Step 5: Lint and full test run**

Run: `cargo clippy --all-targets -- -D warnings && cargo test -p cirrus-core`
Expected: clippy clean, all tests pass.

- [ ] **Step 6: Commit**

```bash
git add crates/cirrus-core/src/convert/mod.rs
git commit -m "feat(convert): pass 3 memory-gated indexing"
```

With the standard trailer.

---

### Task 6: Pass 4 — upper tree, hierarchy and finalize

**Files:**
- Create: `crates/cirrus-core/src/convert/merge.rs`
- Modify: `crates/cirrus-core/src/convert/mod.rs` (declare the module)

**Interfaces:**
- Consumes: `ChunkNode`, `sample_children_into`, `OccupancyGrid`, `TreeNode`, `encode_hierarchy`, `EncodedHierarchy { bytes, first_chunk_size, depth }`, `Metadata`, `HierarchyInfo`, `WriteJob`, `skeleton_node`, `UNSET`, `Aabb::child`.
- Produces:
  - `pub fn build_upper_tree(cube_local: &Aabb, level: u32, roots: HashMap<String, ChunkNode>, layout: &RecordLayout, quantizer: &Quantizer) -> ChunkNode`
  - `pub fn write_upper_tree(root: &ChunkNode, layout: &RecordLayout, tx: &SyncSender<WriteJob>) -> crate::Result<TreeNode>`
  - `pub fn graft_chunk_trees(tree: &mut TreeNode, skeletons: HashMap<String, TreeNode>) -> crate::Result<()>`
  - `pub fn fill_ranges(tree: &mut TreeNode, map: &HashMap<String, (i64, i64)>) -> crate::Result<()>`
  - `pub fn sum_points(node: &TreeNode) -> u64`
  - `pub fn finalize(partial_dir: &Path, out_dir: &Path, metadata: Metadata, tree: &TreeNode, step_size: u32) -> crate::Result<()>`

**Why children of different chunk roots never collide in one grid cell:** the parent's 128³ occupancy grid splits into eight disjoint 64³ blocks, one per child octant, so `sample_children_into` effectively de-duplicates *within* each child. The test below asserts exactly that.

- [ ] **Step 1: Write the failing test**

Create `crates/cirrus-core/src/convert/merge.rs` with ONLY this test module:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::writer::OctreeWriter;
    use crate::format::metadata::{Attribute, AttributeType, BoundingBox, HierarchyInfo};
    use crate::source::AttributeSet;

    fn layout_and_quantizer() -> (Vec<Attribute>, RecordLayout, Quantizer) {
        let attrs = AttributeSet { rgb: false, intensity: false, normals: false, extras: Vec::new() };
        let attributes = attrs.to_attributes();
        let layout = RecordLayout::from_attributes(&attributes).unwrap();
        let quantizer = Quantizer { offset: [0.0, 0.0, 0.0], scale: [0.001, 0.001, 0.001] };
        (attributes, layout, quantizer)
    }

    fn chunk_with(points: &[[f64; 3]], bbox: Aabb, level: u32, layout: &RecordLayout, q: &Quantizer) -> ChunkNode {
        let mut records = Vec::new();
        for p in points {
            layout.write_record(&mut records, q.quantize(*p), None, None, None, &[]);
        }
        ChunkNode { level, bbox, records, children: Default::default() }
    }

    #[test]
    fn parent_takes_one_point_per_occupied_grid_cell() {
        let (_attributes, layout, q) = layout_and_quantizer();
        let cube = Aabb::new([0.0, 0.0, 0.0], [128.0, 128.0, 128.0]);
        // Parent grid cell edge = 128 / 128 = 1.0 m.
        // r0 = [0,64)^3, r7 = [64,128)^3.
        let r0 = chunk_with(
            &[[0.1, 0.1, 0.1], [0.2, 0.2, 0.2], [0.3, 0.3, 0.3], [10.5, 0.1, 0.1]],
            cube.child(0), 1, &layout, &q,
        );
        let r7 = chunk_with(
            &[[64.1, 64.1, 64.1], [64.4, 64.4, 64.4]],
            cube.child(7), 1, &layout, &q,
        );
        let mut roots = HashMap::new();
        roots.insert("r0".to_string(), r0);
        roots.insert("r7".to_string(), r7);

        let root = build_upper_tree(&cube, 1, roots, &layout, &q);
        // 2 distinct cells in r0 + 1 in r7
        assert_eq!(root.num_points(&layout), 3);
        assert_eq!(root.children[0].as_ref().unwrap().num_points(&layout), 2);
        assert_eq!(root.children[7].as_ref().unwrap().num_points(&layout), 1);
        // no duplication: 3 + 2 + 1 == 6 original points
        assert_eq!(
            root.num_points(&layout)
                + root.children[0].as_ref().unwrap().num_points(&layout)
                + root.children[7].as_ref().unwrap().num_points(&layout),
            6
        );
    }

    #[test]
    fn writing_the_upper_tree_fills_every_byte_range() {
        let dir = tempfile::tempdir().unwrap();
        let (_attributes, layout, q) = layout_and_quantizer();
        let cube = Aabb::new([0.0, 0.0, 0.0], [128.0, 128.0, 128.0]);
        let mut roots = HashMap::new();
        roots.insert("r0".to_string(), chunk_with(&[[1.0, 1.0, 1.0], [2.0, 2.0, 2.0]], cube.child(0), 1, &layout, &q));
        roots.insert("r7".to_string(), chunk_with(&[[100.0, 100.0, 100.0]], cube.child(7), 1, &layout, &q));
        let root = build_upper_tree(&cube, 1, roots, &layout, &q);

        let writer = OctreeWriter::new(dir.path()).unwrap();
        let tx = writer.sender();
        let mut tree = write_upper_tree(&root, &layout, &tx).unwrap();
        drop(tx);
        let map = writer.finish().unwrap();

        // before filling: sentinels everywhere
        assert_eq!(tree.byte_offset, UNSET);
        fill_ranges(&mut tree, &map).unwrap();
        assert_no_sentinels(&tree);
        assert_eq!(sum_points(&tree), 3);
    }

    #[test]
    fn grafting_attaches_pass3_subtrees_under_chunk_roots() {
        let (_attributes, layout, q) = layout_and_quantizer();
        let cube = Aabb::new([0.0, 0.0, 0.0], [128.0, 128.0, 128.0]);
        let mut roots = HashMap::new();
        roots.insert("r0".to_string(), chunk_with(&[[1.0, 1.0, 1.0]], cube.child(0), 1, &layout, &q));
        let root = build_upper_tree(&cube, 1, roots, &layout, &q);
        let (tx, rx) = std::sync::mpsc::sync_channel(64);
        let mut tree = write_upper_tree(&root, &layout, &tx).unwrap();
        drop(tx);
        let _drain: Vec<_> = rx.into_iter().collect();

        let mut skeleton = crate::convert::skeleton_node(0);
        skeleton.children[3] = Some(Box::new(crate::convert::skeleton_node(42)));
        let mut skeletons = HashMap::new();
        skeletons.insert("r0".to_string(), skeleton);
        graft_chunk_trees(&mut tree, skeletons).unwrap();

        let r0 = tree.children[0].as_ref().unwrap();
        assert_eq!(r0.children[3].as_ref().unwrap().num_points, 42);
    }

    #[test]
    fn finalize_removes_tmp_and_renames_partial() {
        let dir = tempfile::tempdir().unwrap();
        let partial = dir.path().join("cloud.octree.partial");
        let out = dir.path().join("cloud.octree");
        std::fs::create_dir_all(partial.join("tmp/chunks")).unwrap();
        std::fs::write(partial.join("octree.bin"), b"xx").unwrap();
        std::fs::write(partial.join("tmp/chunks/r0.bin"), b"leftover").unwrap();

        let (attributes, _layout, _q) = layout_and_quantizer();
        let mut tree = crate::convert::skeleton_node(7);
        tree.byte_offset = 0;
        tree.byte_size = 2;
        let metadata = Metadata {
            version: "2.0".into(),
            name: "cloud".into(),
            description: String::new(),
            points: 0,
            projection: String::new(),
            hierarchy: HierarchyInfo { first_chunk_size: 0, step_size: 5, depth: 0 },
            offset: [0.0; 3],
            scale: [0.001; 3],
            spacing: 1.0,
            bounding_box: BoundingBox { min: [0.0; 3], max: [128.0; 3] },
            encoding: "DEFAULT".into(),
            attributes,
            sources: Vec::new(),
        };
        finalize(&partial, &out, metadata, &tree, 5).unwrap();

        assert!(!partial.exists(), "partial dir must be gone");
        assert!(out.is_dir());
        assert!(!out.join("tmp").exists(), "tmp/ must be deleted");
        assert!(out.join("hierarchy.bin").is_file());
        let m = Metadata::read(&out.join("metadata.json")).unwrap();
        assert_eq!(m.points, 7);
        assert_eq!(m.hierarchy.step_size, 5);
        assert!(m.hierarchy.first_chunk_size > 0);
    }

    fn assert_no_sentinels(node: &TreeNode) {
        assert_ne!(node.byte_offset, UNSET, "unresolved byte_offset");
        assert_ne!(node.byte_size, UNSET, "unresolved byte_size");
        for c in node.children.iter().flatten() {
            assert_no_sentinels(c);
        }
    }

    // silence the unused import warning when AttributeType is not needed
    #[allow(dead_code)]
    fn _uses(_t: AttributeType) {}
}
```

- [ ] **Step 2: Declare the module**

In `crates/cirrus-core/src/convert/mod.rs` add:

```rust
pub(crate) mod merge;
```

- [ ] **Step 3: Run test to verify it fails**

Run: `cargo test -p cirrus-core --lib convert::merge`
Expected: FAIL — `error[E0425]: cannot find function 'build_upper_tree' in this scope`.

- [ ] **Step 4: Write the implementation**

Prepend to `crates/cirrus-core/src/convert/merge.rs`:

```rust
//! Pass 4: sample the retained chunk roots up to the octree root, write the
//! upper levels, then emit `hierarchy.bin` + `metadata.json` and publish the
//! directory.

use crate::convert::indexer::{sample_children_into, ChunkNode};
use crate::convert::sampler::OccupancyGrid;
use crate::convert::writer::WriteJob;
use crate::convert::{skeleton_node, UNSET};
use crate::format::hierarchy::{encode_hierarchy, TreeNode};
use crate::format::layout::RecordLayout;
use crate::format::metadata::{HierarchyInfo, Metadata, Quantizer};
use crate::format::node::Aabb;
use crate::{Error, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;

/// Rebuilds levels `0..=level` around the retained chunk roots and samples
/// bottom-up with the same occupancy rule the chunk indexer used.
pub fn build_upper_tree(
    cube_local: &Aabb,
    level: u32,
    roots: HashMap<String, ChunkNode>,
    layout: &RecordLayout,
    quantizer: &Quantizer,
) -> ChunkNode {
    let mut root = ChunkNode {
        level: 0,
        bbox: *cube_local,
        records: Vec::new(),
        children: Default::default(),
    };

    for (name, mut chunk) in roots {
        let digits: Vec<u8> = name.bytes().skip(1).map(|b| b - b'0').collect();
        debug_assert_eq!(digits.len() as u32, level, "chunk name {name} does not match level");
        if digits.is_empty() {
            // level 0: the single chunk root IS the octree root
            root = chunk;
            continue;
        }
        let mut cur = &mut root;
        for (i, &d) in digits.iter().enumerate() {
            let child_level = i as u32 + 1;
            let child_bbox = cur.bbox.child(d);
            if i + 1 == digits.len() {
                chunk.level = child_level;
                chunk.bbox = child_bbox;
                cur.children[d as usize] = Some(Box::new(chunk));
                break;
            }
            if cur.children[d as usize].is_none() {
                cur.children[d as usize] = Some(Box::new(ChunkNode {
                    level: child_level,
                    bbox: child_bbox,
                    records: Vec::new(),
                    children: Default::default(),
                }));
            }
            cur = cur.children[d as usize].as_mut().unwrap();
        }
    }

    let mut grid = OccupancyGrid::new();
    sample_up(&mut root, layout, quantizer, &mut grid);
    root
}

fn sample_up(
    node: &mut ChunkNode,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    grid: &mut OccupancyGrid,
) {
    for child in node.children.iter_mut().flatten() {
        sample_up(child, layout, quantizer, grid);
    }
    if !node.is_leaf() {
        grid.clear();
        sample_children_into(node, layout, quantizer, grid);
    }
}

/// Sends every node of the upper tree ("r", "r0", …) to the writer and returns
/// the matching hierarchy skeleton with sentinel byte ranges.
pub fn write_upper_tree(
    root: &ChunkNode,
    layout: &RecordLayout,
    tx: &SyncSender<WriteJob>,
) -> Result<TreeNode> {
    let mut name = String::from("r");
    emit_upper(root, &mut name, layout, tx)
}

fn emit_upper(
    node: &ChunkNode,
    name: &mut String,
    layout: &RecordLayout,
    tx: &SyncSender<WriteJob>,
) -> Result<TreeNode> {
    tx.send(WriteJob { name: name.clone(), bytes: node.records.clone() })
        .map_err(|_| Error::Io(std::io::Error::other("octree.bin writer thread stopped")))?;
    let mut tree = skeleton_node(node.num_points(layout));
    for i in 0..8usize {
        if let Some(child) = node.children[i].as_ref() {
            name.push((b'0' + i as u8) as char);
            tree.children[i] = Some(Box::new(emit_upper(child, name, layout, tx)?));
            name.pop();
        }
    }
    Ok(tree)
}

/// Hangs each pass-3 subtree under its chunk root in the upper tree. The chunk
/// root's own counts and byte range come from pass 4 and are preserved.
pub fn graft_chunk_trees(tree: &mut TreeNode, skeletons: HashMap<String, TreeNode>) -> Result<()> {
    for (name, skeleton) in skeletons {
        let mut cur = &mut *tree;
        for b in name.bytes().skip(1) {
            let d = (b - b'0') as usize;
            cur = cur.children.get_mut(d).and_then(|c| c.as_mut()).ok_or_else(|| Error::Format {
                path: PathBuf::from(&name),
                detail: "chunk root missing from the upper tree".to_string(),
            })?;
        }
        cur.children = skeleton.children;
    }
    Ok(())
}

/// Resolves every skeleton node's byte range from the writer map, by name.
pub fn fill_ranges(tree: &mut TreeNode, map: &HashMap<String, (i64, i64)>) -> Result<()> {
    let mut name = String::from("r");
    fill_rec(tree, &mut name, map)
}

fn fill_rec(node: &mut TreeNode, name: &mut String, map: &HashMap<String, (i64, i64)>) -> Result<()> {
    let (offset, size) = *map.get(name.as_str()).ok_or_else(|| Error::Format {
        path: PathBuf::from(name.as_str()),
        detail: format!("node {name} was never written to octree.bin"),
    })?;
    node.byte_offset = offset;
    node.byte_size = size;
    debug_assert_ne!(node.byte_offset, UNSET);
    for i in 0..8usize {
        if node.children[i].is_some() {
            name.push((b'0' + i as u8) as char);
            let child = node.children[i].as_mut().unwrap();
            fill_rec(child, name, map)?;
            name.pop();
        }
    }
    Ok(())
}

/// Total points in a hierarchy skeleton.
pub fn sum_points(node: &TreeNode) -> u64 {
    node.num_points as u64
        + node
            .children
            .iter()
            .flatten()
            .map(|c| sum_points(c))
            .sum::<u64>()
}

/// Writes `hierarchy.bin` and `metadata.json`, deletes `tmp/`, and renames the
/// partial directory onto the final one.
pub fn finalize(
    partial_dir: &Path,
    out_dir: &Path,
    mut metadata: Metadata,
    tree: &TreeNode,
    step_size: u32,
) -> Result<()> {
    let encoded = encode_hierarchy(tree, step_size);
    std::fs::write(partial_dir.join("hierarchy.bin"), &encoded.bytes)?;
    metadata.hierarchy = HierarchyInfo {
        first_chunk_size: encoded.first_chunk_size,
        step_size,
        depth: encoded.depth,
    };
    metadata.points = sum_points(tree);
    metadata.write(&partial_dir.join("metadata.json"))?;

    let tmp = partial_dir.join("tmp");
    if tmp.exists() {
        std::fs::remove_dir_all(&tmp)?;
    }
    std::fs::rename(partial_dir, out_dir)?;
    Ok(())
}
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p cirrus-core --lib convert::merge`
Expected: PASS — `test result: ok. 4 passed`.

- [ ] **Step 6: Lint and full test run**

Run: `cargo clippy --all-targets -- -D warnings && cargo test -p cirrus-core`
Expected: clippy clean, all tests pass.

- [ ] **Step 7: Commit**

```bash
git add crates/cirrus-core/src/convert/merge.rs crates/cirrus-core/src/convert/mod.rs
git commit -m "feat(convert): pass 4 merge and finalize"
```

With the standard trailer.

---

### Task 7: `convert()` orchestration and integration tests

**Files:**
- Modify: `crates/cirrus-core/src/convert/mod.rs` (add `ConvertOptions`, `ConvertReport`, `convert`)
- Create: `crates/cirrus-core/tests/convert_roundtrip.rs`
- Create: `crates/cirrus-core/tests/convert_merge.rs`
- Create: `crates/cirrus-core/tests/convert_props.rs`

**Interfaces:**
- Consumes: everything from Tasks 1–6, plus `open_source`, `AttributeSet::{intersect, to_attributes}`, `SourceFingerprint::of`, `RecordLayout::from_attributes`, `Metadata`, `BoundingBox`, `HierarchyInfo`, `Octree::open`, `sysinfo::System`.
- Produces:
  - `pub struct ConvertOptions { pub inputs: Vec<PathBuf>, pub output: PathBuf, pub spacing: Option<f64>, pub memory_budget: Option<u64>, pub threads: Option<usize>, pub force: bool }`
  - `pub struct ConvertReport { pub points: u64, pub nodes: u64, pub depth: u32, pub output: PathBuf }`
  - `pub fn convert(opts: &ConvertOptions, progress: ProgressFn, cancel: &CancelToken) -> crate::Result<ConvertReport>`

**Partial-directory rule (spec §5):** every failure — including `Cancelled` — leaves `<output>.partial/` on disk and never creates `<output>/`. `convert` therefore does no cleanup on the error path.

- [ ] **Step 1: Write the failing integration test (round trip)**

Create `crates/cirrus-core/tests/convert_roundtrip.rs`:

```rust
//! End-to-end: fixture file -> convert() -> Octree::open() -> compare points.

#[allow(dead_code)]
mod common;

use cirrus_core::convert::{convert, CancelToken, ConvertOptions, Pass, Progress};
use cirrus_core::format::metadata::Quantizer;
use cirrus_core::{Descend, Octree};
use common::{random_cloud, write_e57, write_las, write_laz, write_ply_ascii, write_ply_binary, TestPoint};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const UTM_MIN: [f64; 3] = [500_000.0, 4_000_000.0, 100.0];
const EDGE: f64 = 200.0;

fn cloud(n: usize, seed: u64) -> Vec<TestPoint> {
    let bbox = cirrus_core::format::node::Aabb::new(
        UTM_MIN,
        [UTM_MIN[0] + EDGE, UTM_MIN[1] + EDGE, UTM_MIN[2] + EDGE],
    );
    random_cloud(n, seed, bbox)
}

fn noop(_p: Progress) {}

fn run_convert(dir: &Path, input: &Path) -> PathBuf {
    let output = dir.join("out.octree");
    let opts = ConvertOptions {
        inputs: vec![input.to_path_buf()],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: Some(2),
        force: false,
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let report = convert(&opts, &noop, &cancel).expect("conversion failed");
    assert_eq!(report.output, output);
    output
}

/// Every point in the octree, keyed by its quantized position.
fn collect(octree: &Octree) -> HashMap<[i32; 3], Vec<([u16; 3], u16)>> {
    let q = *octree.quantizer();
    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    let mut map: HashMap<[i32; 3], Vec<([u16; 3], u16)>> = HashMap::new();
    for id in ids {
        let node = octree.node(id);
        let data = octree.read_node(id).unwrap();
        assert_eq!(
            data.len() as u32,
            node.num_points,
            "node {} count mismatch",
            octree.node_name(id)
        );
        for i in 0..data.len() {
            let local = data.positions[i];
            let global = [
                local[0] as f64 + q.offset[0],
                local[1] as f64 + q.offset[1],
                local[2] as f64 + q.offset[2],
            ];
            let key = q.quantize(global);
            let rgb = data.rgb.as_ref().map(|v| v[i]).unwrap_or([0, 0, 0]);
            let inten = data.intensity.as_ref().map(|v| v[i]).unwrap_or(0);
            map.entry(key).or_default().push((rgb, inten));
        }
    }
    map
}

/// `exact_colors` is false for E57 and PLY, whose fixture writers store 8-bit
/// channels (round trip is exact only in the high byte).
fn assert_roundtrip(input: &Path, pts: &[TestPoint], exact_colors: bool) {
    let dir = input.parent().unwrap();
    let output = run_convert(dir, input);
    let octree = Octree::open(&output).unwrap();
    let meta = octree.metadata().clone();
    assert_eq!(meta.points, pts.len() as u64);
    assert_eq!(meta.version, "2.0");
    assert_eq!(meta.encoding, "DEFAULT");
    assert!(meta.sources[0].matches_disk(), "source fingerprint is stale");

    let q = Quantizer::from_metadata(&meta);

    // Spec §6: `traverse` visits every node exactly once, on a real on-disk octree
    // (proxy chunks expand on demand during the walk).
    let mut seen = std::collections::HashSet::new();
    let mut sum = 0u64;
    octree.traverse(|n| {
        assert!(seen.insert(n.id), "traverse visited {} twice", octree.node_name(n.id));
        sum += n.num_points as u64;
        Descend::Yes
    });
    assert_eq!(seen.len(), octree.node_count_loaded(), "traverse skipped a loaded node");
    assert_eq!(sum, meta.points, "hierarchy point counts do not sum to metadata.points");

    let found = collect(&octree);
    let total: usize = found.values().map(|v| v.len()).sum();
    assert_eq!(total, pts.len(), "point count changed");

    for p in pts {
        let key = q.quantize(p.xyz);
        let bucket = found.get(&key).unwrap_or_else(|| panic!("missing point {:?}", p.xyz));
        // position tolerance: half a quantization step
        let back = q.dequantize_global(key);
        for a in 0..3 {
            assert!(
                (back[a] - p.xyz[a]).abs() <= meta.scale[a] / 2.0 + 1e-6,
                "position drift on axis {a}: {} vs {}",
                back[a],
                p.xyz[a]
            );
        }
        let hit = bucket.iter().any(|(rgb, inten)| {
            if exact_colors {
                *rgb == p.rgb && *inten == p.intensity
            } else {
                rgb[0] >> 8 == p.rgb[0] >> 8
                    && rgb[1] >> 8 == p.rgb[1] >> 8
                    && rgb[2] >> 8 == p.rgb[2] >> 8
                    && (*inten as i32 - p.intensity as i32).abs() <= 257
            }
        });
        assert!(hit, "attributes lost for point {:?}", p.xyz);
    }

    // Inner-node sampling invariant, spot-checked on the root: every root point
    // occupies its own cell of the 128^3 grid at root spacing.
    let root = octree.root();
    let data = octree.read_node(root).unwrap();
    let spacing = meta.spacing;
    let mut cells = std::collections::HashSet::new();
    for p in &data.positions {
        let cell = [
            (p[0] as f64 / spacing).floor() as i64,
            (p[1] as f64 / spacing).floor() as i64,
            (p[2] as f64 / spacing).floor() as i64,
        ];
        assert!(cells.insert(cell), "two root points share a grid cell at spacing {spacing}");
    }
}

#[test]
fn las_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let pts = cloud(50_000, 1);
    let path = dir.path().join("in.las");
    write_las(&path, &pts);
    assert_roundtrip(&path, &pts, true);
}

#[test]
fn laz_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let pts = cloud(50_000, 2);
    let path = dir.path().join("in.laz");
    write_laz(&path, &pts);
    assert_roundtrip(&path, &pts, true);
}

#[test]
fn e57_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let pts = cloud(50_000, 3);
    let path = dir.path().join("in.e57");
    write_e57(&path, &pts, None);
    assert_roundtrip(&path, &pts, false);
}

#[test]
fn binary_ply_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let pts = cloud(50_000, 4);
    let path = dir.path().join("in.ply");
    write_ply_binary(&path, &pts);
    assert_roundtrip(&path, &pts, false);
}

#[test]
fn ascii_ply_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let pts = cloud(50_000, 5);
    let path = dir.path().join("in_ascii.ply");
    write_ply_ascii(&path, &pts);
    assert_roundtrip(&path, &pts, false);
}

#[test]
fn cancelling_during_chunking_leaves_the_partial_dir() {
    let dir = tempfile::tempdir().unwrap();
    let pts = cloud(50_000, 6);
    let input = dir.path().join("in.las");
    write_las(&input, &pts);
    let output = dir.path().join("out.octree");

    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let sink = move |p: Progress| {
        if p.pass == Pass::Chunking {
            flag.store(true, Ordering::Relaxed);
        }
    };
    let opts = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: Some(2),
        force: false,
    };
    let err = convert(&opts, &sink, &cancel).unwrap_err();
    assert!(matches!(err, cirrus_core::Error::Cancelled), "got {err:?}");
    assert!(dir.path().join("out.octree.partial").is_dir(), "partial dir must remain");
    assert!(!output.exists(), "no half-valid .octree may appear");
}

#[test]
fn force_replaces_an_existing_output() {
    let dir = tempfile::tempdir().unwrap();
    let pts = cloud(20_000, 7);
    let input = dir.path().join("in.las");
    write_las(&input, &pts);
    let output = dir.path().join("out.octree");

    let mut opts = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: Some(2),
        force: false,
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    convert(&opts, &noop, &cancel).unwrap();
    // stale marker that must disappear
    std::fs::write(output.join("STALE"), b"x").unwrap();

    let err = convert(&opts, &noop, &cancel).unwrap_err();
    assert!(
        matches!(&err, cirrus_core::Error::Io(e) if e.kind() == std::io::ErrorKind::AlreadyExists),
        "got {err:?}"
    );

    opts.force = true;
    convert(&opts, &noop, &cancel).unwrap();
    assert!(!output.join("STALE").exists(), "--force must replace the directory");
    assert_eq!(Octree::open(&output).unwrap().metadata().points, 20_000);
}
```

- [ ] **Step 2: Run it to verify it fails**

Run: `cargo test -p cirrus-core --test convert_roundtrip`
Expected: FAIL — `error[E0432]: unresolved import 'cirrus_core::convert::convert'` / `ConvertOptions`.

- [ ] **Step 3: Implement `convert()`**

Add to `crates/cirrus-core/src/convert/mod.rs` (after the Task 5 code; `use` lines merge with the ones already there):

```rust
pub use crate::convert::chunker::choose_chunk_level;

use crate::convert::bounds::{choose_scale, choose_spacing, compute_bounds};
use crate::convert::chunker::chunk_sources;
use crate::convert::merge::{build_upper_tree, fill_ranges, finalize, graft_chunk_trees, sum_points, write_upper_tree};
use crate::convert::writer::OctreeWriter;
use crate::format::metadata::{BoundingBox, HierarchyInfo, Metadata, SourceFingerprint};
use crate::source::{open_source, AttributeSet, PointSource, SourceInfo};

/// Hierarchy chunking depth we write (PotreeConverter default).
const STEP_SIZE: u32 = 5;

/// Everything the converter needs; the CLI is a thin wrapper over this.
#[derive(Debug, Clone)]
pub struct ConvertOptions {
    pub inputs: Vec<PathBuf>,
    /// Must end in `.octree`.
    pub output: PathBuf,
    pub spacing: Option<f64>,
    /// Bytes. Defaults to 60% of physical RAM.
    pub memory_budget: Option<u64>,
    pub threads: Option<usize>,
    pub force: bool,
}

#[derive(Debug, Clone)]
pub struct ConvertReport {
    pub points: u64,
    pub nodes: u64,
    pub depth: u32,
    pub output: PathBuf,
}

/// `<output>` with `.partial` appended (NOT an extension replacement).
fn partial_dir_of(output: &Path) -> PathBuf {
    let mut s = output.as_os_str().to_os_string();
    s.push(".partial");
    PathBuf::from(s)
}

fn default_memory_budget() -> u64 {
    let sys = sysinfo::System::new_all();
    let total = sys.total_memory();
    ((total as f64) * 0.6) as u64
}

/// Converts one or more point files into a Potree 2.0 octree directory.
///
/// On any error — including [`crate::Error::Cancelled`] — the partial
/// directory is left on disk and no `.octree` directory is produced.
pub fn convert(
    opts: &ConvertOptions,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<ConvertReport> {
    if opts.inputs.is_empty() {
        return Err(Error::Source {
            file: PathBuf::new(),
            offset: 0,
            detail: "no input files given".to_string(),
        });
    }
    for input in &opts.inputs {
        if !input.is_file() {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("input file not found: {}", input.display()),
            )));
        }
    }
    if opts.output.extension().and_then(|e| e.to_str()) != Some("octree") {
        return Err(Error::Format {
            path: opts.output.clone(),
            detail: "output path must end with .octree".to_string(),
        });
    }

    let partial = partial_dir_of(&opts.output);
    if partial.exists() || opts.output.exists() {
        if opts.force {
            if partial.exists() {
                std::fs::remove_dir_all(&partial)?;
            }
            if opts.output.exists() {
                std::fs::remove_dir_all(&opts.output)?;
            }
        } else {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!(
                    "{} already exists (pass --force to replace it)",
                    if opts.output.exists() { opts.output.display() } else { partial.display() }
                ),
            )));
        }
    }
    let chunks_dir = partial.join("tmp").join("chunks");
    std::fs::create_dir_all(&chunks_dir)?;

    if let Some(threads) = opts.threads {
        // Ignore the error: the global pool can only be built once per process.
        let _ = rayon::ThreadPoolBuilder::new().num_threads(threads).build_global();
    }

    // --- open sources and settle the schema -------------------------------
    let mut sources: Vec<Box<dyn PointSource>> = opts
        .inputs
        .iter()
        .map(|p| open_source(p))
        .collect::<Result<Vec<_>>>()?;
    let infos: Vec<SourceInfo> = sources.iter().map(|s| s.info().clone()).collect();
    let attrs = AttributeSet::intersect(&infos);
    let mut attributes = attrs.to_attributes();
    let layout = RecordLayout::from_attributes(&attributes)?;

    // --- pass 1: bounds ---------------------------------------------------
    check_cancel(cancel)?;
    let bounds = compute_bounds(&mut sources, progress, cancel)?;
    let edge = bounds.cube.size()[0];
    let quantizer = Quantizer { offset: bounds.cube.min, scale: choose_scale(edge) };
    let spacing = choose_spacing(edge, opts.spacing);
    let cube_local = Aabb::new([0.0, 0.0, 0.0], [edge, edge, edge]);

    // --- pass 2: chunking -------------------------------------------------
    check_cancel(cancel)?;
    let level = choose_chunk_level(bounds.total_points);
    let chunks = chunk_sources(
        sources,
        &attrs,
        &layout,
        &quantizer,
        &bounds.cube,
        bounds.total_points,
        level,
        &chunks_dir,
        progress,
        cancel,
    )?;

    // --- pass 3: indexing -------------------------------------------------
    check_cancel(cancel)?;
    let budget = opts.memory_budget.unwrap_or_else(default_memory_budget);
    let writer = OctreeWriter::new(&partial)?;
    let tx = writer.sender();
    let trees = index_chunks(
        &chunks, &cube_local, &layout, &quantizer, &tx, budget, progress, cancel,
    )?;

    // --- pass 4: merge, hierarchy, metadata -------------------------------
    check_cancel(cancel)?;
    let upper = build_upper_tree(&cube_local, level, trees.roots, &layout, &quantizer);
    let mut tree = write_upper_tree(&upper, &layout, &tx)?;
    drop(tx);
    let ranges = writer.finish()?;
    graft_chunk_trees(&mut tree, trees.skeletons)?;
    fill_ranges(&mut tree, &ranges)?;

    let tracker = ProgressTracker::new(Pass::Finalize, 1);
    chunks.stats.apply_to(&mut attributes);
    // The tight bbox from pass 1 is authoritative for the position range.
    if let Some(position) = attributes.iter_mut().find(|a| a.name == "position") {
        position.min = bounds.tight.min.to_vec();
        position.max = bounds.tight.max.to_vec();
    }
    let fingerprints = opts
        .inputs
        .iter()
        .map(|p| SourceFingerprint::of(p))
        .collect::<Result<Vec<_>>>()?;
    let name = opts
        .output
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("cloud")
        .to_string();

    let metadata = Metadata {
        version: "2.0".to_string(),
        name,
        description: String::new(),
        points: 0, // finalize() fills this from the tree
        projection: String::new(),
        hierarchy: HierarchyInfo { first_chunk_size: 0, step_size: STEP_SIZE, depth: 0 },
        offset: quantizer.offset,
        scale: quantizer.scale,
        spacing,
        bounding_box: BoundingBox { min: bounds.cube.min, max: bounds.cube.max },
        encoding: "DEFAULT".to_string(),
        attributes,
        sources: fingerprints,
    };

    let points = sum_points(&tree);
    let nodes = tree.count_nodes() as u64;
    let depth = tree.depth();
    finalize(&partial, &opts.output, metadata, &tree, STEP_SIZE)?;
    tracker.add(1, progress);

    Ok(ConvertReport { points, nodes, depth, output: opts.output.clone() })
}
```

Also extend the `lib.rs` re-export line so the CLI and tests can reach the API:

```rust
pub use convert::{convert, CancelToken, ConvertOptions, ConvertReport, Pass, Progress, ProgressFn};
```

- [ ] **Step 4: Run the round-trip tests**

Run: `cargo test -p cirrus-core --test convert_roundtrip`
Expected: PASS — `test result: ok. 7 passed`. (E57 and PLY take a few seconds each.)

- [ ] **Step 5: Write the failing merge test**

Create `crates/cirrus-core/tests/convert_merge.rs`:

```rust
//! Two files with different attribute sets: the intersection wins and the
//! dropped attribute is warned about.

#[allow(dead_code)]
mod common;

use cirrus_core::convert::{convert, CancelToken, ConvertOptions, Progress};
use cirrus_core::Octree;
use common::{random_cloud, write_las};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};

// --- warning capture ------------------------------------------------------

static LINES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

struct CaptureLogger;

impl log::Log for CaptureLogger {
    fn enabled(&self, _m: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        if record.level() <= log::Level::Warn {
            LINES
                .get_or_init(Default::default)
                .lock()
                .unwrap()
                .push(record.args().to_string());
        }
    }
    fn flush(&self) {}
}

fn init_capture() {
    let _ = log::set_boxed_logger(Box::new(CaptureLogger));
    log::set_max_level(log::LevelFilter::Warn);
}

fn warnings() -> Vec<String> {
    LINES.get_or_init(Default::default).lock().unwrap().clone()
}

// --- a PLY with intensity but no colour ----------------------------------

fn write_ply_no_rgb(path: &Path, pts: &[common::TestPoint]) -> std::io::Result<()> {
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    writeln!(f, "ply")?;
    writeln!(f, "format ascii 1.0")?;
    writeln!(f, "element vertex {}", pts.len())?;
    writeln!(f, "property float64 x")?;
    writeln!(f, "property float64 y")?;
    writeln!(f, "property float64 z")?;
    writeln!(f, "property ushort intensity")?;
    writeln!(f, "end_header")?;
    for p in pts {
        writeln!(f, "{} {} {} {}", p.xyz[0], p.xyz[1], p.xyz[2], p.intensity)?;
    }
    f.flush()
}

#[test]
fn merging_drops_the_attribute_missing_from_one_input() {
    init_capture();
    let dir = tempfile::tempdir().unwrap();
    let bbox = cirrus_core::format::node::Aabb::new(
        [500_000.0, 4_000_000.0, 100.0],
        [500_200.0, 4_000_200.0, 300.0],
    );
    let a = random_cloud(20_000, 21, bbox);
    let b = random_cloud(10_000, 22, bbox);
    let las = dir.path().join("with_rgb.las");
    let ply = dir.path().join("no_rgb.ply");
    write_las(&las, &a);
    write_ply_no_rgb(&ply, &b).unwrap();

    let output = dir.path().join("merged.octree");
    let opts = ConvertOptions {
        inputs: vec![las, ply],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: Some(2),
        force: false,
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let report = convert(&opts, &(|_p: Progress| {}), &cancel).unwrap();
    assert_eq!(report.points, 30_000);

    let octree = Octree::open(&output).unwrap();
    let meta = octree.metadata();
    assert_eq!(meta.points, 30_000);
    let names: Vec<&str> = meta.attributes.iter().map(|a| a.name.as_str()).collect();
    assert!(!names.contains(&"rgb"), "rgb must be dropped, got {names:?}");
    assert!(names.contains(&"intensity"), "intensity must survive, got {names:?}");
    assert!(names.contains(&"position"));

    let warned = warnings().iter().any(|w| w.contains("rgb"));
    assert!(warned, "a warning naming rgb must be logged, got {:?}", warnings());
}
```

- [ ] **Step 6: Run it to verify it fails, then passes**

Run: `cargo test -p cirrus-core --test convert_merge`
Expected first run: FAIL — either a compile error (if `convert` is not exported yet) or the `rgb must be dropped` assertion. After Step 3 is in place it must PASS — `test result: ok. 1 passed`.

If the warning assertion fails, the fix belongs in `AttributeSet::intersect` (plan 02), not here: it must `log::warn!` naming both the attribute and the file that lacks it.

- [ ] **Step 7: Property-based full-pipeline test (spec §6)**

Plan 03's proptest covers `index_chunk` in memory only. This one runs random clouds through the whole pipeline (chunk → index → merge → write → reopen) and asserts the spec's properties on the on-disk result. Create `crates/cirrus-core/tests/convert_props.rs`:

```rust
mod common;

use cirrus_core::convert::{convert, CancelToken, ConvertOptions, Progress};
use cirrus_core::{Aabb, Descend, Octree};
use common::{random_cloud, write_ply_binary};
use proptest::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn check_convert(n: usize, seed: u64, edge: f64, origin: [f64; 3]) {
    let bbox = Aabb::new(origin, [origin[0] + edge, origin[1] + edge, origin[2] + edge]);
    let pts = random_cloud(n, seed, bbox);
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("cloud.ply");
    write_ply_binary(&input, &pts);
    let output = dir.path().join("cloud.octree");
    let opts = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: Some(2),
        force: false,
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let report = convert(&opts, &(|_p: Progress| {}), &cancel).unwrap();
    assert_eq!(report.points, n as u64, "report.points");

    let octree = Octree::open(&output).unwrap();
    let meta = octree.metadata().clone();
    let q = *octree.quantizer();
    assert_eq!(meta.points, n as u64, "metadata.points");

    // Expected multiset of quantized positions.
    let mut expected: HashMap<[i32; 3], usize> = HashMap::new();
    for p in &pts {
        *expected.entry(q.quantize(p.xyz)).or_default() += 1;
    }

    // traverse visits every node exactly once.
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    octree.traverse(|node| {
        assert!(seen.insert(node.id), "node visited twice");
        ids.push(node.id);
        Descend::Yes
    });
    assert_eq!(seen.len(), octree.node_count_loaded(), "traverse skipped a node");

    // Every point in exactly one node, inside that node's bbox.
    let mut found: HashMap<[i32; 3], usize> = HashMap::new();
    let mut total = 0usize;
    for id in ids {
        let node = octree.node(id);
        let data = octree.read_node(id).unwrap();
        assert_eq!(data.len() as u32, node.num_points, "num_points vs read_node");
        total += data.len();
        let tol = meta.scale[0];
        for p in &data.positions {
            let global = [
                p[0] as f64 + q.offset[0],
                p[1] as f64 + q.offset[1],
                p[2] as f64 + q.offset[2],
            ];
            for a in 0..3 {
                assert!(
                    global[a] >= node.bbox.min[a] - tol && global[a] <= node.bbox.max[a] + tol,
                    "point {global:?} outside node {} bbox {:?}",
                    octree.node_name(id),
                    node.bbox
                );
            }
            *found.entry(q.quantize(global)).or_default() += 1;
        }
    }
    assert_eq!(total, n, "total points across nodes");
    assert_eq!(found, expected, "each point must appear in exactly one node");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 6, .. ProptestConfig::default() })]
    #[test]
    fn convert_preserves_every_point(
        n in 1_000usize..100_000,
        seed in any::<u64>(),
        edge in 1.0f64..1000.0,
        ox in -1.0e6f64..1.0e6,
        oy in -1.0e6f64..1.0e6,
        oz in -1.0e3f64..1.0e3,
    ) {
        check_convert(n, seed, edge, [ox, oy, oz]);
    }
}
```

Why `q.quantize(global)` on the decoded f32 gives the original key: the largest cube is 1000 m at scale 0.001, and f32 resolves 1000 m to about 6e-5 m, well under half a quantization step, so rounding recovers the stored integer. (For edges under 100 m the scale is 0.0001 and the f32 error is about 6e-6 m — same margin.)

Run: `cargo test -p cirrus-core --test convert_props`
Expected: PASS — `test result: ok. 1 passed` (6 cases, roughly 10–30 s). If it fails, proptest prints the minimal failing `(n, seed, edge, ox, oy, oz)`; reproduce with a plain `#[test]` calling `check_convert` with those values before touching the converter.

- [ ] **Step 8: Lint and full test run**

Run: `cargo clippy --all-targets -- -D warnings && cargo test -p cirrus-core`
Expected: clippy clean, all tests pass.

- [ ] **Step 9: Commit**

```bash
git add crates/cirrus-core/src/convert/mod.rs crates/cirrus-core/src/lib.rs crates/cirrus-core/tests/convert_roundtrip.rs crates/cirrus-core/tests/convert_merge.rs crates/cirrus-core/tests/convert_props.rs
git commit -m "feat(convert): end-to-end convert() pipeline"
```

With the standard trailer.

---

### Task 8: Cache policy

**Files:**
- Create: `crates/cirrus-core/src/convert/cache.rs`
- Modify: `crates/cirrus-core/src/convert/mod.rs`

**Interfaces:**
- Consumes: `Metadata::read`, `SourceFingerprint::matches_disk`, `Octree::open`, `convert`, `ConvertOptions`.
- Produces:
  - `pub fn octree_path_for(source: &Path) -> PathBuf`
  - `pub fn cache_is_valid(octree_dir: &Path) -> bool`
  - `pub fn open_or_convert(source: &Path, opts: Option<ConvertOptions>, progress: ProgressFn, cancel: &CancelToken) -> crate::Result<Octree>`

- [ ] **Step 1: Write the failing test**

Create `crates/cirrus-core/src/convert/cache.rs` with ONLY this test module:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::Progress;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn octree_path_sits_beside_the_source() {
        let p = octree_path_for(Path::new("C:/data/church.laz"));
        assert_eq!(p, PathBuf::from("C:/data/church.octree"));
        let p = octree_path_for(Path::new("/data/scan.e57"));
        assert_eq!(p, PathBuf::from("/data/scan.octree"));
    }

    #[test]
    fn missing_directory_is_not_a_valid_cache() {
        assert!(!cache_is_valid(Path::new("does/not/exist.octree")));
    }

    #[test]
    fn reuses_the_cache_and_reconverts_after_the_source_changes() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let bbox = crate::format::node::Aabb::new([0.0, 0.0, 0.0], [50.0, 50.0, 50.0]);
        let pts = crate::convert::test_support::random_points(5_000, 31, bbox);
        let src = dir.path().join("cloud.las");
        write_test_las(&src, &pts);

        let calls = AtomicUsize::new(0);
        let sink = |_p: Progress| {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));

        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        assert_eq!(octree.metadata().points, 5_000);
        let after_first = calls.load(Ordering::Relaxed);
        assert!(after_first > 0, "the first call must convert");
        drop(octree);

        // second call: cache hit, no progress at all
        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        assert_eq!(octree.metadata().points, 5_000);
        assert_eq!(calls.load(Ordering::Relaxed), after_first, "cache hit must not convert");
        drop(octree);

        // touch the source: size changes → fingerprint mismatch → reconvert
        {
            let mut f = std::fs::OpenOptions::new().append(true).open(&src).unwrap();
            f.write_all(&[0u8]).unwrap();
        }
        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        assert!(calls.load(Ordering::Relaxed) > after_first, "stale cache must reconvert");
        assert_eq!(octree.metadata().points, 5_000);
    }

    /// Minimal LAS 1.4 point-format-2 writer, so this unit test needs no
    /// integration fixture module.
    fn write_test_las(path: &Path, pts: &[crate::convert::test_support::TestPt]) {
        use las::{Builder, Color, Point, Writer};
        let mut builder = Builder::from((1, 4));
        builder.point_format = las::point::Format::new(2).unwrap();
        let header = builder.into_header().unwrap();
        let mut writer = Writer::from_path(path, header).unwrap();
        for p in pts {
            writer
                .write_point(Point {
                    x: p.xyz[0],
                    y: p.xyz[1],
                    z: p.xyz[2],
                    intensity: p.intensity,
                    color: Some(Color { red: p.rgb[0], green: p.rgb[1], blue: p.rgb[2] }),
                    ..Default::default()
                })
                .unwrap();
        }
        writer.close().unwrap();
    }
}
```

- [ ] **Step 2: Declare the module**

In `crates/cirrus-core/src/convert/mod.rs` add:

```rust
pub mod cache;
```

- [ ] **Step 3: Run test to verify it fails**

Run: `cargo test -p cirrus-core --lib convert::cache`
Expected: FAIL — `error[E0425]: cannot find function 'octree_path_for' in this scope`.

- [ ] **Step 4: Write the implementation**

Prepend to `crates/cirrus-core/src/convert/cache.rs`:

```rust
//! Cache policy (spec §2.5): converting `foo.laz` produces `foo.octree/`
//! beside it, and that directory is reused while every recorded source still
//! matches its size and mtime on disk.

use crate::convert::progress::{CancelToken, ProgressFn};
use crate::convert::{convert, ConvertOptions};
use crate::format::metadata::Metadata;
use crate::reader::Octree;
use crate::Result;
use std::path::{Path, PathBuf};

/// `foo.laz` → `foo.octree`, in the same directory.
pub fn octree_path_for(source: &Path) -> PathBuf {
    let mut path = source.to_path_buf();
    path.set_extension("octree");
    path
}

/// True when the directory is a readable octree whose recorded sources all
/// still match the files on disk.
pub fn cache_is_valid(octree_dir: &Path) -> bool {
    let metadata = match Metadata::read(&octree_dir.join("metadata.json")) {
        Ok(m) => m,
        Err(_) => return false,
    };
    !metadata.sources.is_empty() && metadata.sources.iter().all(|s| s.matches_disk())
}

/// Opens the octree for `source`, converting first when there is no valid
/// cache. With `opts: None` the default is a single-input conversion writing
/// [`octree_path_for`] with `force: true`, because the only directory it can
/// overwrite is a cache entry that has already been judged stale.
pub fn open_or_convert(
    source: &Path,
    opts: Option<ConvertOptions>,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<Octree> {
    let opts = opts.unwrap_or_else(|| ConvertOptions {
        inputs: vec![source.to_path_buf()],
        output: octree_path_for(source),
        spacing: None,
        memory_budget: None,
        threads: None,
        force: true,
    });

    if opts.output.is_dir() && cache_is_valid(&opts.output) {
        log::debug!("cache hit: {}", opts.output.display());
        return Octree::open(&opts.output);
    }
    convert(&opts, progress, cancel)?;
    Octree::open(&opts.output)
}
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo test -p cirrus-core --lib convert::cache`
Expected: PASS — `test result: ok. 3 passed`.

- [ ] **Step 6: Lint and full test run**

Run: `cargo clippy --all-targets -- -D warnings && cargo test -p cirrus-core`
Expected: clippy clean, all tests pass.

- [ ] **Step 7: Commit**

```bash
git add crates/cirrus-core/src/convert/cache.rs crates/cirrus-core/src/convert/mod.rs
git commit -m "feat(convert): octree cache policy"
```

With the standard trailer.

---

### Task 9: `cirrus-convert` CLI

**Files:**
- Create: `crates/cirrus-core/src/bin/cirrus-convert.rs`
- Create: `crates/cirrus-core/tests/cli.rs`

**Interfaces:**
- Consumes: `cirrus_core::convert::{convert, ConvertOptions, ConvertReport, CancelToken, Pass, Progress}`.
- Produces: the `cirrus-convert` binary (already declared in `Cargo.toml` by plan 01) and `fn parse_size(&str) -> Result<u64, String>`.

**Ctrl-C:** deliberately no handler. Ctrl-C kills the process; the `<out>.octree.partial/` directory stays behind and a later run with `--force` replaces it. This matches spec §4.6/§5 (a cancelled run leaves the partial directory) and keeps the binary dependency-free. Document it in the CLI `--help` text.

- [ ] **Step 1: Write the failing test**

Create `crates/cirrus-core/tests/cli.rs`:

```rust
//! Smoke test of the built binary.

#[allow(dead_code)]
mod common;

use common::{random_cloud, write_las};
use std::process::Command;

#[test]
fn converts_a_las_file_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    let bbox = cirrus_core::format::node::Aabb::new(
        [500_000.0, 4_000_000.0, 100.0],
        [500_100.0, 4_000_100.0, 200.0],
    );
    let pts = random_cloud(20_000, 41, bbox);
    let input = dir.path().join("fixture.las");
    write_las(&input, &pts);
    let output = dir.path().join("out.octree");

    let status = Command::new(env!("CARGO_BIN_EXE_cirrus-convert"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--threads")
        .arg("2")
        .status()
        .expect("failed to run cirrus-convert");
    assert!(status.success(), "exit status {status:?}");

    assert!(output.is_dir());
    let octree = cirrus_core::Octree::open(&output).unwrap();
    assert_eq!(octree.metadata().points, 20_000);

    // second run without --force must fail
    let status = Command::new(env!("CARGO_BIN_EXE_cirrus-convert"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1), "existing output must be an error");

    // ... and succeed with --force
    let status = Command::new(env!("CARGO_BIN_EXE_cirrus-convert"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--force")
        .status()
        .unwrap();
    assert!(status.success());
}
```

- [ ] **Step 2: Run it to verify it fails**

Run: `cargo test -p cirrus-core --test cli`
Expected: FAIL — the binary does not compile yet: `error: couldn't read src/bin/cirrus-convert.rs`.

- [ ] **Step 3: Write the binary**

Create `crates/cirrus-core/src/bin/cirrus-convert.rs`:

```rust
//! `cirrus-convert` — build a Potree 2.0 octree from LAS/LAZ/E57/PLY files.

use cirrus_core::convert::{convert, CancelToken, ConvertOptions, Pass, Progress};
use clap::Parser;
use indicatif::{ProgressBar, ProgressStyle};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

#[derive(Parser, Debug)]
#[command(
    name = "cirrus-convert",
    version,
    about = "Convert point clouds (LAS/LAZ/E57/PLY) into a Potree 2.0 octree",
    long_about = "Convert point clouds (LAS/LAZ/E57/PLY) into a Potree 2.0 octree.\n\n\
                  Output is written to <out>.octree.partial/ and renamed on success. \
                  Interrupting the run (Ctrl-C) leaves that partial directory behind; \
                  re-run with --force to replace it."
)]
struct Args {
    /// Input point cloud files.
    #[arg(required = true)]
    inputs: Vec<PathBuf>,

    /// Output octree directory; must end with .octree
    #[arg(short = 'o', long = "output")]
    output: PathBuf,

    /// Root node point spacing in metres (default: cube edge / 128)
    #[arg(long)]
    spacing: Option<f64>,

    /// Memory budget, e.g. 512M, 8G, or a plain byte count (default: 60% of RAM)
    #[arg(long, value_parser = parse_size)]
    memory: Option<u64>,

    /// Worker threads (default: one per core)
    #[arg(long)]
    threads: Option<usize>,

    /// Replace an existing output or leftover .partial directory
    #[arg(long)]
    force: bool,
}

/// Parses `512M`, `8G`, `4k`, `12345` (bytes). Suffixes are binary multiples.
fn parse_size(s: &str) -> Result<u64, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("empty size".to_string());
    }
    let (digits, multiplier) = match t.chars().last().unwrap() {
        c if c.eq_ignore_ascii_case(&'k') => (&t[..t.len() - 1], 1024u64),
        c if c.eq_ignore_ascii_case(&'m') => (&t[..t.len() - 1], 1024 * 1024),
        c if c.eq_ignore_ascii_case(&'g') => (&t[..t.len() - 1], 1024 * 1024 * 1024),
        _ => (t, 1),
    };
    let n: u64 = digits
        .trim()
        .parse()
        .map_err(|e| format!("invalid size '{s}': {e}"))?;
    n.checked_mul(multiplier)
        .ok_or_else(|| format!("size '{s}' overflows u64"))
}

fn bar_for(pass: Pass, total: u64) -> ProgressBar {
    let bar = ProgressBar::new(total);
    let label = match pass {
        Pass::Bounds => "bounds  ",
        Pass::Chunking => "chunking",
        Pass::Indexing => "indexing",
        Pass::Finalize => "finalize",
    };
    bar.set_style(
        ProgressStyle::with_template(
            "{prefix} [{bar:40}] {pos}/{len} {msg}",
        )
        .unwrap()
        .progress_chars("=> "),
    );
    bar.set_prefix(label);
    bar
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args = Args::parse();

    let opts = ConvertOptions {
        inputs: args.inputs,
        output: args.output,
        spacing: args.spacing,
        memory_budget: args.memory,
        threads: args.threads,
        force: args.force,
    };

    // One bar at a time; a new pass finishes the previous bar.
    let current: Mutex<Option<(Pass, ProgressBar)>> = Mutex::new(None);
    let render = |p: Progress| {
        let mut slot = current.lock().unwrap();
        let fresh = match slot.as_ref() {
            Some((pass, _)) => *pass != p.pass,
            None => true,
        };
        if fresh {
            if let Some((_, old)) = slot.take() {
                old.finish();
            }
            *slot = Some((p.pass, bar_for(p.pass, p.total)));
        }
        let (_, bar) = slot.as_ref().unwrap();
        bar.set_length(p.total);
        bar.set_position(p.done);
        bar.set_message(match p.eta {
            Some(eta) => format!("eta {}s", eta.as_secs()),
            None => String::new(),
        });
    };

    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let result = convert(&opts, &render, &cancel);
    if let Some((_, bar)) = current.lock().unwrap().take() {
        bar.finish_and_clear();
    }

    match result {
        Ok(report) => {
            println!(
                "{} points, {} nodes, depth {} -> {}",
                report.points,
                report.nodes,
                report.depth,
                report.output.display()
            );
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_size;

    #[test]
    fn parses_plain_bytes_and_binary_suffixes() {
        assert_eq!(parse_size("12345").unwrap(), 12_345);
        assert_eq!(parse_size("512M").unwrap(), 512 * 1024 * 1024);
        assert_eq!(parse_size("8G").unwrap(), 8 * 1024 * 1024 * 1024);
        assert_eq!(parse_size("4k").unwrap(), 4096);
        assert_eq!(parse_size(" 16g ").unwrap(), 16 * 1024 * 1024 * 1024);
    }

    #[test]
    fn rejects_nonsense() {
        assert!(parse_size("").is_err());
        assert!(parse_size("abc").is_err());
        assert!(parse_size("1.5G").is_err());
        assert!(parse_size("99999999999999999999G").is_err());
    }
}
```

- [ ] **Step 4: Run the CLI unit tests**

Run: `cargo test -p cirrus-core --bin cirrus-convert`
Expected: PASS — `test result: ok. 2 passed`.

- [ ] **Step 5: Run the CLI integration test**

Run: `cargo test -p cirrus-core --test cli`
Expected: PASS — `test result: ok. 1 passed`.

- [ ] **Step 6: Try it by hand**

Run: `cargo run -p cirrus-core --bin cirrus-convert -- --help`
Expected: usage text listing `<INPUTS>...`, `-o`, `--spacing`, `--memory`, `--threads`, `--force`, and the Ctrl-C note.

- [ ] **Step 7: Lint and full test run**

Run: `cargo clippy --all-targets -- -D warnings && cargo test -p cirrus-core`
Expected: clippy clean, all tests pass.

- [ ] **Step 8: Commit**

```bash
git add crates/cirrus-core/src/bin/cirrus-convert.rs crates/cirrus-core/tests/cli.rs
git commit -m "feat(cli): cirrus-convert command line tool"
```

With the standard trailer.

---

### Task 10: Convert benchmark, Potree compatibility docs, done criteria

**Files:**
- Create: `crates/cirrus-core/benches/convert.rs`
- Modify: `crates/cirrus-core/Cargo.toml` (add the bench target)
- Modify: `crates/cirrus-core/tests/potree_compat.rs` (append one ignored test)
- Create: `docs/potree-compat.md`
- Modify: `BENCH.md`

**Interfaces:**
- Consumes: `convert`, `ConvertOptions`, `Octree::open`, `Metadata::read`.
- Produces: `cargo bench --bench convert`, `cargo test --test potree_compat -- --ignored`, and the documentation the definition of done refers to.

- [ ] **Step 1: Add the bench target**

In `crates/cirrus-core/Cargo.toml`, next to the plan-01 bench entries:

```toml
[[bench]]
name = "convert"
harness = false
```

- [ ] **Step 2: Write the benchmark**

Create `crates/cirrus-core/benches/convert.rs`:

```rust
//! Convert throughput on 10M synthetic points.
//!
//! Benches cannot see test-only helpers, so the fixture is a binary PLY
//! written once into a temp directory by this file.

use cirrus_core::convert::{convert, CancelToken, ConvertOptions, Progress};
use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

const POINTS: usize = 10_000_000;

/// binary_little_endian PLY: float64 x/y/z, uchar red/green/blue.
fn write_fixture(path: &Path) {
    let mut f = std::io::BufWriter::with_capacity(8 << 20, std::fs::File::create(path).unwrap());
    write!(
        f,
        "ply\nformat binary_little_endian 1.0\nelement vertex {POINTS}\n\
         property float64 x\nproperty float64 y\nproperty float64 z\n\
         property uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n"
    )
    .unwrap();
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / ((1u64 << 53) as f64)
    };
    for _ in 0..POINTS {
        let x = 500_000.0 + next() * 200.0;
        let y = 4_000_000.0 + next() * 200.0;
        let z = 100.0 + next() * 200.0;
        f.write_all(&x.to_le_bytes()).unwrap();
        f.write_all(&y.to_le_bytes()).unwrap();
        f.write_all(&z.to_le_bytes()).unwrap();
        f.write_all(&[(next() * 255.0) as u8, (next() * 255.0) as u8, (next() * 255.0) as u8])
            .unwrap();
    }
    f.flush().unwrap();
}

fn bench_convert(c: &mut Criterion) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bench.ply");
    write_fixture(&input);
    let output = dir.path().join("bench.octree");

    let opts = ConvertOptions {
        inputs: vec![input],
        output,
        spacing: None,
        memory_budget: None,
        threads: None,
        force: true, // each iteration replaces the previous output
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let sink = |_p: Progress| {};

    let mut group = c.benchmark_group("convert");
    group.sample_size(10);
    group.warm_up_time(Duration::from_secs(1));
    group.measurement_time(Duration::from_secs(120));
    group.throughput(Throughput::Elements(POINTS as u64));
    group.bench_function("ply_10m", |b| {
        b.iter(|| {
            convert(&opts, &sink, &cancel).unwrap();
        })
    });
    group.finish();
}

criterion_group!(benches, bench_convert);
criterion_main!(benches);
```

- [ ] **Step 3: Run the benchmark**

Run: `cargo bench -p cirrus-core --bench convert`
Expected: criterion prints a `convert/ply_10m` line with a time and a `thrpt: [... Melem/s]` figure. Record the throughput number — you need it in Step 6.

- [ ] **Step 4: Write the automated Potree cross-check**

Append to `crates/cirrus-core/tests/potree_compat.rs`:

```rust
/// Convert the same file PotreeConverter converted and compare the headline
/// numbers. Requires `scripts/fetch-potree-fixture.{ps1,sh}` to have run.
#[test]
#[ignore]
fn our_converter_matches_potreeconverter() {
    use cirrus_core::convert::{convert, CancelToken, ConvertOptions, Progress};
    use cirrus_core::format::metadata::Metadata;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    // Fixture lives at the REPO ROOT (`<repo>/tests/fixtures/external/`), same as plan 01's
    // `tests/potree_compat.rs`; integration tests run with cwd = crate dir, so resolve from the manifest.
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/external");
    let input = fixtures.join("lion_takanawa.copc.laz");
    let reference = fixtures.join("lion.octree");
    assert!(
        input.is_file() && reference.is_dir(),
        "run scripts/fetch-potree-fixture first"
    );

    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("lion_ours.octree");
    let opts = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: None,
        force: true,
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    convert(&opts, &(|_p: Progress| {}), &cancel).unwrap();

    let ours = Metadata::read(&output.join("metadata.json")).unwrap();
    let theirs = Metadata::read(&reference.join("metadata.json")).unwrap();

    assert_eq!(ours.points, theirs.points, "total point count must match");
    for a in 0..3 {
        assert!(
            (ours.bounding_box.min[a] - theirs.bounding_box.min[a]).abs() < 1e-6,
            "root bbox min axis {a}: {} vs {}",
            ours.bounding_box.min[a],
            theirs.bounding_box.min[a]
        );
        assert!(
            (ours.bounding_box.max[a] - theirs.bounding_box.max[a]).abs() < 1e-6,
            "root bbox max axis {a}: {} vs {}",
            ours.bounding_box.max[a],
            theirs.bounding_box.max[a]
        );
    }
}
```

- [ ] **Step 5: Run the compatibility check**

Run:
```bash
pwsh -File scripts/fetch-potree-fixture.ps1
cargo test -p cirrus-core --test potree_compat -- --ignored
```
Expected: PASS — both the plan-01 read-direction test and `our_converter_matches_potreeconverter`.

If the bbox assertion fails, compare `cubed()` rounding: PotreeConverter cubes the union bbox the same way, so a mismatch is a real bug in `Aabb::cubed` or in pass 1, not a tolerance problem.

- [ ] **Step 6: Fill in `BENCH.md`**

Replace the results table in `BENCH.md` with the numbers you just measured (machine details matter — record them):

```markdown
# Benchmarks

Machine: <CPU model>, <core count> cores, <RAM> GB, <disk model / NVMe>, Windows 11, rustc <version>.
Command: `cargo bench -p cirrus-core`

| Bench | Metric | Result |
|---|---|---|
| `read_node/50k` | time per node read from page cache | <criterion mean> |
| `hierarchy/expand_chunk` | time per proxy chunk expansion | <criterion mean> |
| `convert/ply_10m` | throughput converting 10M binary-PLY points | <criterion thrpt> Melem/s |

Targets (spec §4.8): ≥ 3M points/s for LAS, ≥ 1.5M points/s for LAZ, root open < 50 ms,
`read_node` of a 50k-point node < 2 ms.
```

Fill every `<...>` from the criterion output — no placeholders may remain in the committed file.

- [ ] **Step 7: Write `docs/potree-compat.md`**

Create `docs/potree-compat.md`:

````markdown
# Potree compatibility

cirrus-core writes the Potree 2.0 format, so any `.octree` directory we produce
opens in the Potree web viewer, and any directory PotreeConverter 2.x produces
opens in our reader. Both directions are checked.

## 1. Viewing our output in the Potree web viewer (manual)

1. Clone and build the viewer once:
   ```bash
   git clone https://github.com/potree/potree.git
   cd potree
   npm install
   npm start           # serves http://localhost:1234
   ```
2. Convert a cloud and copy the result into the viewer's data directory:
   ```bash
   cargo run -p cirrus-core --bin cirrus-convert -- church.laz -o church.octree
   cp -r church.octree potree/pointclouds/
   ```
3. Create `potree/examples/cirrus.html`:
   ```html
   <!DOCTYPE html>
   <html>
     <head>
       <meta charset="utf-8" />
       <link rel="stylesheet" href="../build/potree/potree.css" />
       <link rel="stylesheet" href="../libs/jquery-ui/jquery-ui.min.css" />
     </head>
     <body>
       <div class="potree_container" style="position: absolute; width: 100%; height: 100%">
         <div id="potree_render_area"></div>
       </div>
       <script src="../libs/jquery/jquery-3.1.1.min.js"></script>
       <script src="../libs/three.js/build/three.min.js"></script>
       <script src="../build/potree/potree.js"></script>
       <script>
         const viewer = new Potree.Viewer(document.getElementById("potree_render_area"));
         viewer.setEDLEnabled(true);
         viewer.setPointBudget(2_000_000);
         Potree.loadPointCloud("../pointclouds/church.octree/metadata.json", "church", e => {
           viewer.scene.addPointCloud(e.pointcloud);
           e.pointcloud.material.size = 1;
           e.pointcloud.material.pointSizeType = Potree.PointSizeType.ADAPTIVE;
           viewer.fitToScreen();
         });
       </script>
     </body>
   </html>
   ```
4. Open `http://localhost:1234/examples/cirrus.html`.

What to check:
- the cloud appears at the right scale and position (offset/scale handling);
- colours look right — if everything is black or blown out, the `rgb`
  attribute `max` in `metadata.json` is wrong (the viewer picks 8- vs 16-bit
  from it);
- zooming in loads deeper levels without holes (hierarchy proxies resolve);
- the point count in the sidebar matches `metadata.json`'s `points`.

## 2. Reading PotreeConverter output (automated)

```bash
# Windows
pwsh -File scripts/fetch-potree-fixture.ps1
# Linux/macOS
./scripts/fetch-potree-fixture.sh

cargo test -p cirrus-core --test potree_compat -- --ignored
```

The script downloads `lion_takanawa.copc.laz` and a PotreeConverter release
into `tests/fixtures/external/` (gitignored) and runs PotreeConverter on it.
The ignored tests then assert that

- our reader opens `lion.octree` and its per-node point counts sum to
  `metadata.points`, and
- our converter, run on the same input, produces the same total point count
  and the same root bounding box (within 1e-6).

Both are `#[ignore]` because they need the downloaded fixture; CI runs them
only in the job that fetches it.
````

- [ ] **Step 8: Definition-of-done checklist**

Run each command and record the result in the PR description:

| Spec §7 item | Command | Pass criterion |
|---|---|---|
| 3. All tests green | `cargo test -p cirrus-core` | every suite `ok`, 0 failed |
| 3. Clippy clean | `cargo clippy --all-targets -- -D warnings` | no output |
| 4. Potree compat both directions | `cargo test -p cirrus-core --test potree_compat -- --ignored` | 2 passed |
| 2. Reader speed | `cargo bench -p cirrus-core --bench read_node` | 50k-point node < 2 ms |
| — Convert throughput | `cargo bench -p cirrus-core --bench convert` | recorded in `BENCH.md` |
| 1. 2B points on 32 GB | manual run, recipe below | completes, RSS stays under the budget |

Manual 2B-point run (spec §7.1, targets from §4.8):

```bash
cargo build --release -p cirrus-core
./target/release/cirrus-convert \
    D:/data/city/*.laz \
    -o D:/data/city.octree \
    --memory 19G \
    --threads 8
```

`--memory 19G` is ~60% of 32 GB — the same value the default would pick; pass it
explicitly so the run is reproducible. Watch peak RSS in Task Manager: it must
stay near the budget, not above it. Expected wall time from §4.8: 3M points/s
for LAS and 1.5M points/s for LAZ, i.e. roughly 10–20 minutes for 2B points.
Record the actual throughput and peak RSS in `BENCH.md` under a
"2B-point acceptance run" heading.

- [ ] **Step 9: Commit**

```bash
git add crates/cirrus-core/benches/convert.rs crates/cirrus-core/Cargo.toml crates/cirrus-core/tests/potree_compat.rs docs/potree-compat.md BENCH.md
git commit -m "docs: convert bench, potree compat, done criteria"
```

With the standard trailer.

---

## Self-review record

Checked after writing, against the spec and the overview:

- **§2.5 cache policy** → Task 8 (`octree_path_for`, `cache_is_valid`, `open_or_convert`, reconvert-on-touch test).
- **§4.2 pass 1** → Task 2 (header bbox, PLY scan, cube, `scale` rule, `spacing` rule).
- **§4.3 pass 2** → Task 3 (rayon scope per source, grid level, 4 MiB cell flush, no empty cells, quantized records in final layout).
- **§4.4 pass 3 incl. step 4 and the memory budget** → Task 5 (`par_iter`, `MemoryGate` at 32 B/point with the 60%-of-RAM default resolved in Task 7, chunk load, `index_chunk`, records streamed to the single writer thread of Task 4, hierarchy kept in memory).
- **§4.5 pass 4** → Task 6 (`build_upper_tree` samples `L → 0` single-threaded, `hierarchy.bin` with `stepSize = 5`, `metadata.json` with attributes/spacing/fingerprints, `tmp/` deleted, atomic rename).
- **§4.6 progress and cancel** → Task 1 (pass, done/total, ETA; `Arc<AtomicBool>` checked per batch in Task 3 and per chunk in Task 5) and Task 9 (bars).
- **§4.7 CLI** → Task 9, exact flag set.
- **§4.8 targets** → Task 10 (bench + the 2B-point recipe with the expected throughput).
- **§5 partial-dir rule** → Task 7 (`convert` never cleans up on the error path; `cancelling_during_chunking_leaves_the_partial_dir` asserts both halves) and Task 6 (rename is the last step).
- **§6 integration** → Task 7 (five formats round-tripped, merge test with a dropped attribute and a captured warning); **compatibility** → Task 10; **benchmarks** → Task 10.
- **§7 definition of done** → Task 10 Step 8 table.

Type consistency: `Pass`/`Progress`/`ProgressFn`/`CancelToken`/`ConvertOptions`/`ConvertReport`/`convert`/`octree_path_for`/`cache_is_valid`/`open_or_convert` match the overview verbatim. Plan 01–03 names used exactly as published: `Error::{Io, Format, Source, Attr, Cancelled, OutOfMemory}`, `Aabb::{new, size, child, union, cubed, contains}`, `Quantizer::{quantize, dequantize_local, dequantize_global, from_metadata}`, `RecordLayout::{record_size, rgb, intensity, normal, extras, write_record, from_attributes}`, `TreeNode::{num_points, byte_offset, byte_size, children, count_nodes, depth}`, `encode_hierarchy`, `Metadata::{read, write}`, `SourceFingerprint::{of, matches_disk}`, `PointSource::{info, read_batches}`, `AttributeSet::{intersect, to_attributes, apply}`, `open_source`, `ChunkNode::{level, bbox, records, children, num_points, is_leaf}`, `index_chunk`, `IndexParams::default`, `sample_children_into`, `OccupancyGrid::{new, clear}`, `Octree::{open, metadata, quantizer, root, node, node_name, read_node, traverse}`.

## Execution Handoff

Plan complete. Two execution options:

1. **Subagent-Driven (recommended)** — a fresh subagent per task, review between tasks.
2. **Inline Execution** — `superpowers:executing-plans`, batch execution with checkpoints.
