# cirrus-core Plan 02: Point Sources (LAS/LAZ, E57, PLY) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Depends on:** Plan 01 (`2026-09-04-cirrus-core-01-format-reader.md`) must be complete and committed. This plan assumes the workspace and `crates/cirrus-core/` exist and that these items are available and compiling:

- `cirrus_core::Error` / `cirrus_core::Result` (all variants from `src/error.rs`)
- `cirrus_core::Aabb` (re-exported from `format::node`), with `Aabb::new`, `union`, `size`, `center`, `contains`
- `cirrus_core::format::metadata::Attribute`
- `cirrus_core::format::layout::RecordLayout::standard_attributes(rgb, intensity, normals, extras) -> Vec<Attribute>`
- `src/lib.rs` declaring `pub mod source;` with `src/source/mod.rs` present (possibly an empty placeholder)

**Shared contract:** `docs/superpowers/plans/round-01/2026-09-04-cirrus-core-00-overview.md` is authoritative for every type name, signature, format fact, dependency version, and the verified `las`/`e57` crate API notes. Read it fully before starting.

**Spec:** `docs/superpowers/specs/round-01/2026-09-03-cirrus-core-design.md` — §4.1 (source abstraction), §5 (errors), §6 (integration tests) are this plan's sections.

**Goal:** Implement `crates/cirrus-core/src/source/` — the `PointSource` trait, `PointBatch`, `SourceInfo`, `AttributeSet` intersection, readers for LAS/LAZ, E57 and PLY, the `open_source` extension dispatch — plus the shared synthetic fixture writers in `crates/cirrus-core/tests/common/mod.rs`.

**Architecture:** Every input format is normalised to `PointBatch` in global f64 coordinates with 16-bit colour and intensity. Readers own only a `SourceInfo` plus enough parsed header state to reopen the file, because `las::Reader` is not `Send` and because pass 1 (bounds) and pass 2 (chunking) each stream the same source. `AttributeSet::intersect` computes the attribute set common to every input; anything missing anywhere is dropped from the whole cloud with a `log::warn!` naming the offending file — never zero-filled. Fixtures are generated inside tests from a tiny deterministic PRNG so no binaries are committed.

**Tech Stack:** Rust 2021 (rustc ≥ 1.85), `las` 0.11 with the `laz` feature, `e57` 0.11, `log` 0.4, `tempfile` 3 (dev). PLY has no crate dependency — we write our own reader.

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
| `crates/cirrus-core/src/source/mod.rs` | `SourceInfo`, `PointBatch`, `PointSource` trait, `AttributeSet`, `open_source` dispatch, submodule declarations and re-exports |
| `crates/cirrus-core/src/source/las.rs` | `LasSource`, Extra Bytes VLR parser (`parse_extra_bytes_vlr`, `ExtraByteDescriptor`) |
| `crates/cirrus-core/src/source/e57.rs` | `E57Source`, per-scan pose application, posed-bounds union |
| `crates/cirrus-core/src/source/ply.rs` | `PlySource` — own PLY header parser, binary-LE fast path, ASCII slow path |
| `crates/cirrus-core/tests/common/mod.rs` | `TestPoint`, `random_cloud`, `write_las`, `write_laz`, `write_e57`, `write_e57_two_scans`, `write_ply_binary`, `write_ply_ascii`, `assert_same_points`, `bbox_of` |
| `crates/cirrus-core/tests/sources.rs` | Integration tests for all three readers plus the cross-format attribute-drop test |

### Module naming note (read before writing any code)

`src/source/las.rs` and `src/source/e57.rs` share names with the external crates `las` and `e57`. Under Rust 2018+ path resolution this is unambiguous, but only if you follow these two rules:

- **Inside `src/source/las.rs` and `src/source/e57.rs`**, a bare path `las::…` / `e57::…` resolves to the **external crate** (a module is not in scope under its own name inside itself). `use las::Reader;` and `use e57::E57Reader;` are correct there.
- **Inside `src/source/mod.rs`**, `use las::…` would also resolve to the external crate. To reach the sibling submodules you must write `self::las::…` / `self::e57::…`. This plan re-exports `LasSource`, `E57Source`, `PlySource` at the top of `mod.rs` via `pub use self::…` and then refers to them by their short names only.

---

## Task 1: Source abstraction — `SourceInfo`, `PointBatch`, `PointSource`, `AttributeSet`

**Files:**
- Create/replace: `crates/cirrus-core/src/source/mod.rs`
- Modify: `crates/cirrus-core/src/lib.rs` (only if `pub mod source;` is not already present)
- Test: unit tests inside `crates/cirrus-core/src/source/mod.rs`

**Interfaces:**
- Consumes: `crate::Error`, `crate::Result`, `crate::format::node::Aabb`, `crate::format::metadata::Attribute`, `crate::format::layout::RecordLayout::standard_attributes`.
- Produces:
  - `pub struct SourceInfo { pub path: PathBuf, pub num_points: Option<u64>, pub bbox: Option<Aabb>, pub has_rgb: bool, pub has_intensity: bool, pub has_normals: bool, pub extras: Vec<String> }`
  - `pub struct PointBatch { pub xyz: Vec<[f64; 3]>, pub rgb: Option<Vec<[u16; 3]>>, pub intensity: Option<Vec<u16>>, pub normals: Option<Vec<[f32; 3]>>, pub extras: Vec<(String, Vec<f32>)> }` with `len()` and `is_empty()`
  - `pub trait PointSource: Send { fn info(&self) -> &SourceInfo; fn read_batches(&mut self, batch_size: usize, f: &mut dyn FnMut(PointBatch) -> crate::Result<()>) -> crate::Result<()>; }`
  - `pub struct AttributeSet { pub rgb: bool, pub intensity: bool, pub normals: bool, pub extras: Vec<String> }` with `intersect(&[SourceInfo]) -> AttributeSet`, `to_attributes(&self) -> Vec<Attribute>`, `apply(&self, &mut PointBatch)`

**Note:** `open_source` is NOT in this task — it dispatches to types that do not exist yet. It lands in Task 6.

- [x] **Step 1: Confirm `lib.rs` declares the module**

Run: `cargo tree -p cirrus-core --depth 0` then open `crates/cirrus-core/src/lib.rs`. It must contain the line `pub mod source;`. If plan 01 left it out, add it so `lib.rs` matches the overview's re-export list:

```rust
mod error;

pub mod convert;
pub mod format;
pub mod reader;
pub mod source;

pub use error::{Error, Result};
pub use format::node::{Aabb, Node, NodeId};
pub use reader::{Descend, NodeData, Octree};
```

Do not otherwise edit `lib.rs`. If `crates/cirrus-core/src/source/mod.rs` exists as an empty placeholder, its whole contents are replaced in Step 3.

- [x] **Step 2: Write the failing tests**

Append to `crates/cirrus-core/src/source/mod.rs` (the file may still be empty — the tests will not compile until Step 3, which is the point):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn info(path: &str, rgb: bool, extras: &[&str]) -> SourceInfo {
        SourceInfo {
            path: PathBuf::from(path),
            num_points: Some(1),
            bbox: None,
            has_rgb: rgb,
            has_intensity: true,
            has_normals: false,
            extras: extras.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn intersect_keeps_only_attributes_present_everywhere() {
        let infos = vec![
            info("a.las", true, &["curvature"]),
            info("b.ply", false, &["curvature"]),
            info("c.e57", true, &[]),
        ];
        let set = AttributeSet::intersect(&infos);
        assert_eq!(
            set,
            AttributeSet {
                rgb: false,
                intensity: true,
                normals: false,
                extras: Vec::new(),
            }
        );
    }

    #[test]
    fn apply_drops_vectors_outside_the_set() {
        let set = AttributeSet {
            rgb: false,
            intensity: true,
            normals: false,
            extras: Vec::new(),
        };
        let mut batch = PointBatch {
            xyz: vec![[1.0, 2.0, 3.0]],
            rgb: Some(vec![[10, 20, 30]]),
            intensity: Some(vec![7]),
            normals: Some(vec![[0.0, 0.0, 1.0]]),
            extras: vec![("curvature".to_string(), vec![0.5])],
        };
        set.apply(&mut batch);
        assert_eq!(batch.rgb, None);
        assert_eq!(batch.intensity, Some(vec![7]));
        assert_eq!(batch.normals, None);
        assert!(batch.extras.is_empty());
        assert_eq!(batch.len(), 1);
        assert!(!batch.is_empty());
    }

    #[test]
    fn intersect_of_empty_input_is_empty() {
        let set = AttributeSet::intersect(&[]);
        assert_eq!(
            set,
            AttributeSet {
                rgb: false,
                intensity: false,
                normals: false,
                extras: Vec::new(),
            }
        );
    }
}
```

- [x] **Step 3: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --lib source::`
Expected: FAIL to compile with `error[E0412]: cannot find type 'SourceInfo' in this scope` (and the same for `PointBatch`, `AttributeSet`, `PathBuf`).

- [x] **Step 4: Write the implementation**

Put this **above** the `#[cfg(test)] mod tests` block in `crates/cirrus-core/src/source/mod.rs`:

```rust
//! Input point sources. Every reader normalises to [`PointBatch`]: global f64
//! coordinates, 16-bit colour and intensity, f32 normals and f32 extra scalars.

use std::path::PathBuf;

use crate::format::layout::RecordLayout;
use crate::format::metadata::Attribute;
use crate::format::node::Aabb;

/// What a reader can tell us about a file before streaming it.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceInfo {
    pub path: PathBuf,
    /// LAS header count; E57 sum of scan records; PLY vertex count.
    pub num_points: Option<u64>,
    /// LAS header bounds; E57 union of posed scan bounds (`None` if any scan
    /// lacks bounds); always `None` for PLY, which has no bbox in its header.
    pub bbox: Option<Aabb>,
    pub has_rgb: bool,
    pub has_intensity: bool,
    pub has_normals: bool,
    /// Extra scalar names in source order.
    pub extras: Vec<String>,
}

/// One chunk of points in global coordinates.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PointBatch {
    pub xyz: Vec<[f64; 3]>,
    /// 8-bit sources are scaled by 257 so 255 maps to 65535.
    pub rgb: Option<Vec<[u16; 3]>>,
    pub intensity: Option<Vec<u16>>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub extras: Vec<(String, Vec<f32>)>,
}

impl PointBatch {
    pub fn len(&self) -> usize {
        self.xyz.len()
    }

    pub fn is_empty(&self) -> bool {
        self.xyz.is_empty()
    }
}

pub trait PointSource: Send {
    fn info(&self) -> &SourceInfo;

    /// Calls `f` with batches of at most `batch_size` points until end of file.
    /// `f` returning `Err` stops reading and propagates (used for cancellation).
    fn read_batches(
        &mut self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> crate::Result<()>,
    ) -> crate::Result<()>;
}

/// The attributes present in *every* source. Anything missing from any file is
/// dropped from the whole cloud, with a warning naming the file that lacks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributeSet {
    pub rgb: bool,
    pub intensity: bool,
    pub normals: bool,
    pub extras: Vec<String>,
}

impl AttributeSet {
    pub fn intersect(infos: &[SourceInfo]) -> AttributeSet {
        if infos.is_empty() {
            return AttributeSet {
                rgb: false,
                intensity: false,
                normals: false,
                extras: Vec::new(),
            };
        }

        let rgb = keep_flag(infos, "rgb", |i| i.has_rgb);
        let intensity = keep_flag(infos, "intensity", |i| i.has_intensity);
        let normals = keep_flag(infos, "normal", |i| i.has_normals);

        // Union of extra names in first-appearance order, then keep only those
        // every file has. A name appearing in a later file but not the first is
        // still reported, so no attribute is dropped silently.
        let mut seen: Vec<String> = Vec::new();
        for info in infos {
            for name in &info.extras {
                if !seen.iter().any(|s| s == name) {
                    seen.push(name.clone());
                }
            }
        }
        let mut extras = Vec::new();
        for name in seen {
            if keep_flag(infos, &name, |i| i.extras.iter().any(|e| *e == name)) {
                extras.push(name);
            }
        }

        AttributeSet {
            rgb,
            intensity,
            normals,
            extras,
        }
    }

    /// The Potree attribute schema our converter writes for this set.
    pub fn to_attributes(&self) -> Vec<Attribute> {
        RecordLayout::standard_attributes(self.rgb, self.intensity, self.normals, &self.extras)
    }

    /// Drops from `batch` anything not in the set, so the chunker never sees an
    /// attribute that is missing from some other input file.
    pub fn apply(&self, batch: &mut PointBatch) {
        if !self.rgb {
            batch.rgb = None;
        }
        if !self.intensity {
            batch.intensity = None;
        }
        if !self.normals {
            batch.normals = None;
        }
        batch
            .extras
            .retain(|(name, _)| self.extras.iter().any(|e| e == name));
    }
}

/// True if every source has the attribute. Otherwise warns once, naming the
/// first file that lacks it, and returns false.
fn keep_flag(infos: &[SourceInfo], name: &str, present: impl Fn(&SourceInfo) -> bool) -> bool {
    match infos.iter().find(|i| !present(i)) {
        Some(missing) => {
            log::warn!(
                "attribute '{}' is missing from {} — dropping '{}' from the whole cloud",
                name,
                missing.path.display(),
                name
            );
            false
        }
        None => true,
    }
}
```

The import is `PathBuf` only on purpose: `Path` is not needed until Task 6 adds `open_source`, and an unused import would fail `-D warnings`. Task 6 widens the line to `use std::path::{Path, PathBuf};`.

- [x] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --lib source::`
Expected: PASS — `test source::tests::intersect_keeps_only_attributes_present_everywhere ... ok`, `test source::tests::apply_drops_vectors_outside_the_set ... ok`, `test source::tests::intersect_of_empty_input_is_empty ... ok`; `test result: ok. 3 passed`.

- [x] **Step 6: Run clippy**

Run: `cargo clippy -p cirrus-core --all-targets -- -D warnings`
Expected: `Finished` with no warnings.

- [x] **Step 7: Commit**

```bash
git add crates/cirrus-core/src/source/mod.rs crates/cirrus-core/src/lib.rs
git commit -m "feat(source): add PointSource trait and types

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Task 2: Shared test fixture writers

**Files:**
- Create: `crates/cirrus-core/tests/common/mod.rs`
- Create: `crates/cirrus-core/tests/sources.rs`

**Interfaces:**
- Consumes: `cirrus_core::Aabb`; the `las` and `e57` crates (they are `[dependencies]` of the package, so integration tests link them).
- Produces, all `pub` in the `common` module:
  - `pub struct TestPoint { pub xyz: [f64; 3], pub rgb: [u16; 3], pub intensity: u16 }`
  - `pub fn random_cloud(n: usize, seed: u64, bbox: Aabb) -> Vec<TestPoint>`
  - `pub fn bbox_of(pts: &[TestPoint]) -> ([f64; 3], [f64; 3])`
  - `pub fn write_las(path: &Path, pts: &[TestPoint])`
  - `pub fn write_laz(path: &Path, pts: &[TestPoint])`
  - `pub fn write_e57(path: &Path, pts: &[TestPoint], pose: Option<e57::Transform>)`
  - `pub fn write_e57_two_scans(path: &Path, a: &[TestPoint], b: &[TestPoint])`
  - `pub fn write_ply_binary(path: &Path, pts: &[TestPoint])`
  - `pub fn write_ply_ascii(path: &Path, pts: &[TestPoint])`
  - `pub fn assert_same_points(a: &[[f64; 3]], b: &[[f64; 3]], tol: f64)`

**Colour convention:** `TestPoint::rgb` is 16-bit. LAS and PLY-`ushort` fixtures store it as-is. E57 and PLY-`uchar` fixtures store `rgb >> 8` as 8 bits, so a reader that applies the ×257 rule returns `((rgb >> 8) as u16) * 257`. Tests use that exact expression, never the original 16-bit value.

- [x] **Step 1: Write the fixture module**

Create `crates/cirrus-core/tests/common/mod.rs`:

```rust
//! Synthetic point-cloud fixture writers shared by the integration tests.
//! Each test binary uses a subset, so unused items are expected here.
#![allow(dead_code)]

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use cirrus_core::Aabb;
use e57::{E57Writer, Quaternion, Record, RecordValue, Transform};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TestPoint {
    pub xyz: [f64; 3],
    pub rgb: [u16; 3],
    pub intensity: u16,
}

/// xorshift64* — deterministic, dependency free, good enough for fixtures.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `[0, 1)` using the top 53 bits.
    fn next_unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub fn random_cloud(n: usize, seed: u64, bbox: Aabb) -> Vec<TestPoint> {
    let mut rng = Rng::new(seed);
    let size = bbox.size();
    let mut pts = Vec::with_capacity(n);
    for _ in 0..n {
        let xyz = [
            bbox.min[0] + rng.next_unit() * size[0],
            bbox.min[1] + rng.next_unit() * size[1],
            bbox.min[2] + rng.next_unit() * size[2],
        ];
        let rgb = [
            (rng.next_u64() & 0xFFFF) as u16,
            (rng.next_u64() & 0xFFFF) as u16,
            (rng.next_u64() & 0xFFFF) as u16,
        ];
        let intensity = (rng.next_u64() & 0xFFFF) as u16;
        pts.push(TestPoint {
            xyz,
            rgb,
            intensity,
        });
    }
    pts
}

pub fn bbox_of(pts: &[TestPoint]) -> ([f64; 3], [f64; 3]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in pts {
        for a in 0..3 {
            if p.xyz[a] < min[a] {
                min[a] = p.xyz[a];
            }
            if p.xyz[a] > max[a] {
                max[a] = p.xyz[a];
            }
        }
    }
    (min, max)
}

// ---------------------------------------------------------------- LAS / LAZ

pub fn write_las(path: &Path, pts: &[TestPoint]) {
    write_las_impl(path, pts, false);
}

pub fn write_laz(path: &Path, pts: &[TestPoint]) {
    write_las_impl(path, pts, true);
}

/// LAS 1.4, point format 2 (xyz + rgb + intensity), scale 0.001, offset at the
/// cloud's min corner so every quantized coordinate is a small positive i32.
fn write_las_impl(path: &Path, pts: &[TestPoint], compressed: bool) {
    let (min, _max) = bbox_of(pts);
    let mut builder = las::Builder::from((1, 4));
    builder.point_format = las::point::Format::new(2).expect("las point format 2");
    builder.point_format.is_compressed = compressed;
    builder.transforms = las::Vector {
        x: las::Transform {
            scale: 0.001,
            offset: min[0],
        },
        y: las::Transform {
            scale: 0.001,
            offset: min[1],
        },
        z: las::Transform {
            scale: 0.001,
            offset: min[2],
        },
    };
    let header = builder.into_header().expect("las header");
    let mut writer = las::Writer::from_path(path, header).expect("open las writer");
    for p in pts {
        let point = las::Point {
            x: p.xyz[0],
            y: p.xyz[1],
            z: p.xyz[2],
            intensity: p.intensity,
            color: Some(las::Color {
                red: p.rgb[0],
                green: p.rgb[1],
                blue: p.rgb[2],
            }),
            ..Default::default()
        };
        writer.write_point(point).expect("write las point");
    }
    writer.close().expect("close las writer");
}

// ---------------------------------------------------------------------- E57

/// One scan. When `pose` is given the points are written in *scanner-local*
/// coordinates (`p_local = q* (p_global - t) q`) so a reader with
/// `apply_pose(true)` reproduces the original global `pts`.
pub fn write_e57(path: &Path, pts: &[TestPoint], pose: Option<Transform>) {
    let mut writer = E57Writer::from_file(path, "cirrus-test-file").expect("open e57 writer");
    write_e57_scan(&mut writer, pts, pose, "cirrus-test-scan-0");
    writer.finalize().expect("finalize e57 file");
}

/// Two scans with identity poses, used to check that `num_points` sums records.
pub fn write_e57_two_scans(path: &Path, a: &[TestPoint], b: &[TestPoint]) {
    let mut writer = E57Writer::from_file(path, "cirrus-test-file").expect("open e57 writer");
    write_e57_scan(&mut writer, a, None, "cirrus-test-scan-0");
    write_e57_scan(&mut writer, b, None, "cirrus-test-scan-1");
    writer.finalize().expect("finalize e57 file");
}

fn write_e57_scan(
    writer: &mut E57Writer<File>,
    pts: &[TestPoint],
    pose: Option<Transform>,
    guid: &str,
) {
    // `add_point` validates values against the prototype index by index, so the
    // value order below must match this prototype order exactly.
    let prototype = vec![
        Record::CARTESIAN_X_F64,
        Record::CARTESIAN_Y_F64,
        Record::CARTESIAN_Z_F64,
        Record::COLOR_RED_U8,
        Record::COLOR_GREEN_U8,
        Record::COLOR_BLUE_U8,
        Record::INTENSITY_U16,
    ];
    let mut pcw = writer
        .add_pointcloud(guid, prototype)
        .expect("add e57 pointcloud");
    pcw.set_transform(pose.clone());
    for p in pts {
        let local = match &pose {
            Some(t) => inverse_pose(t, p.xyz),
            None => p.xyz,
        };
        pcw.add_point(vec![
            RecordValue::Double(local[0]),
            RecordValue::Double(local[1]),
            RecordValue::Double(local[2]),
            RecordValue::Integer((p.rgb[0] >> 8) as i64),
            RecordValue::Integer((p.rgb[1] >> 8) as i64),
            RecordValue::Integer((p.rgb[2] >> 8) as i64),
            RecordValue::Integer(p.intensity as i64),
        ])
        .expect("add e57 point");
    }
    pcw.finalize().expect("finalize e57 pointcloud");
}

/// Inverse of the E57 pose `p_global = q p_local q* + t`, i.e.
/// `p_local = q_conj (p_global - t) q_conj*` where `q_conj = (w, -x, -y, -z)`.
fn inverse_pose(t: &Transform, global: [f64; 3]) -> [f64; 3] {
    let d = [
        global[0] - t.translation.x,
        global[1] - t.translation.y,
        global[2] - t.translation.z,
    ];
    let conj = Quaternion {
        w: t.rotation.w,
        x: -t.rotation.x,
        y: -t.rotation.y,
        z: -t.rotation.z,
    };
    rotate(&conj, d)
}

/// `q v q*` for a unit quaternion, expanded as `v + w * u + qv × u` with
/// `u = 2 (qv × v)`.
fn rotate(q: &Quaternion, v: [f64; 3]) -> [f64; 3] {
    let (w, x, y, z) = (q.w, q.x, q.y, q.z);
    let ux = 2.0 * (y * v[2] - z * v[1]);
    let uy = 2.0 * (z * v[0] - x * v[2]);
    let uz = 2.0 * (x * v[1] - y * v[0]);
    [
        v[0] + w * ux + (y * uz - z * uy),
        v[1] + w * uy + (z * ux - x * uz),
        v[2] + w * uz + (x * uy - y * ux),
    ]
}

// ---------------------------------------------------------------------- PLY

/// Vertex properties are `double x/y/z`, `uchar red/green/blue`, `ushort
/// intensity`. A trailing `element face 0` with a list property proves that a
/// list-bearing element *after* the vertex element is tolerated and ignored.
fn ply_header(format_line: &str, n: usize) -> String {
    format!(
        "ply\n\
         format {format_line}\n\
         comment cirrus-core synthetic fixture\n\
         element vertex {n}\n\
         property double x\n\
         property double y\n\
         property double z\n\
         property uchar red\n\
         property uchar green\n\
         property uchar blue\n\
         property ushort intensity\n\
         element face 0\n\
         property list uchar int vertex_indices\n\
         end_header\n"
    )
}

pub fn write_ply_binary(path: &Path, pts: &[TestPoint]) {
    let file = File::create(path).expect("create ply file");
    let mut w = BufWriter::new(file);
    w.write_all(ply_header("binary_little_endian 1.0", pts.len()).as_bytes())
        .expect("write ply header");
    for p in pts {
        for v in p.xyz {
            w.write_all(&v.to_le_bytes()).expect("write ply xyz");
        }
        for c in p.rgb {
            w.write_all(&[(c >> 8) as u8]).expect("write ply rgb");
        }
        w.write_all(&p.intensity.to_le_bytes())
            .expect("write ply intensity");
    }
    w.flush().expect("flush ply file");
}

pub fn write_ply_ascii(path: &Path, pts: &[TestPoint]) {
    let file = File::create(path).expect("create ply file");
    let mut w = BufWriter::new(file);
    w.write_all(ply_header("ascii 1.0", pts.len()).as_bytes())
        .expect("write ply header");
    for p in pts {
        // Rust's f64 `Display` prints the shortest string that round-trips
        // exactly, and `str::parse::<f64>` is correctly rounded, so ASCII
        // coordinates survive the round trip bit for bit.
        writeln!(
            w,
            "{} {} {} {} {} {} {}",
            p.xyz[0],
            p.xyz[1],
            p.xyz[2],
            p.rgb[0] >> 8,
            p.rgb[1] >> 8,
            p.rgb[2] >> 8,
            p.intensity
        )
        .expect("write ply vertex line");
    }
    w.flush().expect("flush ply file");
}

// ------------------------------------------------------------- comparisons

/// Multiset comparison of two point lists: every point of `a` is matched to a
/// distinct point of `b` within `tol` on each axis.
///
/// A plain sort-then-zip is wrong here: with 10k random points and a 0.0005 m
/// tolerance, many pairs are closer than `tol` on one axis, so the two sorts
/// can order them differently and the comparison fails on correct data. Instead
/// we hash `b` into a grid of `2 * tol` cells and greedily claim a match from
/// the 27 neighbouring cells.
pub fn assert_same_points(a: &[[f64; 3]], b: &[[f64; 3]], tol: f64) {
    use std::collections::HashMap;

    assert_eq!(a.len(), b.len(), "point counts differ");
    let cell = (tol * 2.0).max(1e-6);
    let key = |p: &[f64; 3]| -> (i64, i64, i64) {
        (
            (p[0] / cell).floor() as i64,
            (p[1] / cell).floor() as i64,
            (p[2] / cell).floor() as i64,
        )
    };

    let mut grid: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (i, p) in b.iter().enumerate() {
        grid.entry(key(p)).or_default().push(i);
    }
    let mut used = vec![false; b.len()];

    for (ai, p) in a.iter().enumerate() {
        let (kx, ky, kz) = key(p);
        let mut found = None;
        'search: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(candidates) = grid.get(&(kx + dx, ky + dy, kz + dz)) else {
                        continue;
                    };
                    for &bi in candidates {
                        if used[bi] {
                            continue;
                        }
                        let q = &b[bi];
                        if (p[0] - q[0]).abs() <= tol
                            && (p[1] - q[1]).abs() <= tol
                            && (p[2] - q[2]).abs() <= tol
                        {
                            found = Some(bi);
                            break 'search;
                        }
                    }
                }
            }
        }
        match found {
            Some(bi) => used[bi] = true,
            None => panic!("no unmatched point within {tol} of a[{ai}] = {p:?}"),
        }
    }
}
```

- [x] **Step 2: Write the smoke test**

Create `crates/cirrus-core/tests/sources.rs`:

```rust
mod common;

use std::f64::consts::FRAC_1_SQRT_2;

use cirrus_core::Aabb;
use common::{
    assert_same_points, bbox_of, random_cloud, write_e57, write_e57_two_scans, write_las,
    write_laz, write_ply_ascii, write_ply_binary, TestPoint,
};
use e57::{Quaternion, Transform, Translation};
use tempfile::TempDir;

fn test_bbox() -> Aabb {
    Aabb::new([100.0, 200.0, -5.0], [300.0, 400.0, 45.0])
}

fn assert_non_empty(path: &std::path::Path) {
    let len = std::fs::metadata(path)
        .unwrap_or_else(|e| panic!("{path:?} was not created: {e}"))
        .len();
    assert!(len > 0, "{path:?} is empty");
}

#[test]
fn every_fixture_writer_produces_a_non_empty_file() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(64, 7, test_bbox());
    let pose = Transform {
        rotation: Quaternion {
            w: 1.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        translation: Translation {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        },
    };

    let las = dir.path().join("a.las");
    write_las(&las, &pts);
    assert_non_empty(&las);

    let laz = dir.path().join("a.laz");
    write_laz(&laz, &pts);
    assert_non_empty(&laz);

    let e57 = dir.path().join("a.e57");
    write_e57(&e57, &pts, Some(pose));
    assert_non_empty(&e57);

    let two = dir.path().join("two.e57");
    write_e57_two_scans(&two, &pts, &pts);
    assert_non_empty(&two);

    let bin = dir.path().join("bin.ply");
    write_ply_binary(&bin, &pts);
    assert_non_empty(&bin);

    let ascii = dir.path().join("ascii.ply");
    write_ply_ascii(&ascii, &pts);
    assert_non_empty(&ascii);
}
```

The `assert_same_points`, `bbox_of`, `FRAC_1_SQRT_2` and `TestPoint` imports are unused until Tasks 3–5; add `#![allow(unused_imports)]` as the very first line of `tests/sources.rs` for now and delete it in Task 5, when every import is used.

- [x] **Step 3: Verify the test would fail without the fixtures**

Temporarily rename `crates/cirrus-core/tests/common/mod.rs` to `mod.rs.bak` and run:
`cargo test -p cirrus-core --test sources every_fixture_writer_produces_a_non_empty_file`
Expected: FAIL to compile with `error[E0583]: file not found for module 'common'`. Rename it back before Step 4.

- [x] **Step 4: Run the smoke test to verify it passes**

Run: `cargo test -p cirrus-core --test sources every_fixture_writer_produces_a_non_empty_file`
Expected: PASS — `test every_fixture_writer_produces_a_non_empty_file ... ok`; `test result: ok. 1 passed`.

- [x] **Step 5: Run clippy**

Run: `cargo clippy -p cirrus-core --all-targets -- -D warnings`
Expected: `Finished` with no warnings.

- [x] **Step 6: Commit**

```bash
git add crates/cirrus-core/tests/common/mod.rs crates/cirrus-core/tests/sources.rs
git commit -m "test(source): add synthetic fixture writers

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Task 3: `LasSource` — LAS/LAZ reader and Extra Bytes VLR parser

**Files:**
- Create: `crates/cirrus-core/src/source/las.rs`
- Modify: `crates/cirrus-core/src/source/mod.rs` (add the module declaration and re-export)
- Test: unit tests inside `crates/cirrus-core/src/source/las.rs`; integration tests in `crates/cirrus-core/tests/sources.rs`

**Interfaces:**
- Consumes: `super::{PointBatch, PointSource, SourceInfo}`, `crate::format::node::Aabb`, `crate::{Error, Result}`.
- Produces:
  - `pub struct LasSource` with `pub fn open(path: &Path) -> crate::Result<LasSource>`
  - `pub const EXTRA_BYTES_DESCRIPTOR_SIZE: usize = 192;`
  - `pub struct ExtraByteDescriptor { pub name: String, pub data_type: u8, pub size: usize, pub byte_offset: usize, pub scale: f64, pub value_offset: f64 }`
  - `pub fn parse_extra_bytes_vlr(vlrs: &[las::Vlr]) -> Vec<ExtraByteDescriptor>`

**Crate API facts used (verified in `las-0.11.1`):** `las::Reader::from_path`, `Reader::header() -> &Header`, `Reader::read_points(&mut self, n: u64) -> las::Result<PointData>` (returns a short or empty `PointData` at EOF, never an error), `PointData::is_empty()`, `PointData::len()`, `PointData::points() -> PointDataIter` yielding `las::Result<Point>`; `Header::number_of_points() -> u64`, `Header::bounds() -> Bounds` (by value; `Bounds { pub min: Vector<f64>, pub max: Vector<f64> }`, `Vector<T> { pub x, pub y, pub z }`), `Header::point_format() -> &Format` with **public field** `has_color: bool`, `Header::vlrs() -> &Vec<Vlr>`, `Header::evlrs() -> &Vec<Vlr>`; `Vlr { pub user_id: String, pub record_id: u16, pub description: String, pub data: Vec<u8> }`; `Point { pub x/y/z: f64, pub intensity: u16, pub color: Option<Color>, pub extra_bytes: Vec<u8>, .. }`, `Color { pub red, pub green, pub blue: u16 }`. **`las::Reader` is not `Send`** (its inner `Box<dyn ReadPoints>` carries no `+ Send`), so `LasSource` stores no reader and opens one inside `read_batches`.

**Extra Bytes VLR layout (LAS 1.4 spec, `user_id == "LASF_Spec"`, `record_id == 4`):** the payload is N x 192 bytes; each 192-byte descriptor is `reserved u8[2]` at 0, `data_type u8` at 2, `options u8` at 3, `name [u8; 32]` (NUL-terminated) at 4, `unused [u8; 4]` at 36, `no_data [u8; 24]` at 40, `min [u8; 24]` at 64, `max [u8; 24]` at 88, `scale [f64; 3]` at 112, `offset [f64; 3]` at 136, `description [u8; 32]` at 160. `options` bit 3 (`0x08`) = scale present, bit 4 (`0x10`) = offset present. Only element `[0]` of `scale`/`offset` is used. `data_type`: 1=u8, 2=i8, 3=u16, 4=i16, 5=u32, 6=i32, 7=u64, 8=i64, 9=f32, 10=f64. Type `0` means undocumented opaque bytes whose width the descriptor does not state, and anything above 10 is a deprecated array type; either makes the record stride unknowable, so **if any descriptor is unsupported we warn and expose no extras at all from this file** rather than mis-slicing every point.

- [x] **Step 1: Write the failing extra-bytes unit tests**

Create `crates/cirrus-core/src/source/las.rs` containing only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use las::Vlr;

    fn descriptor_vlr(descriptors: Vec<[u8; EXTRA_BYTES_DESCRIPTOR_SIZE]>) -> Vlr {
        let mut data = Vec::new();
        for d in descriptors {
            data.extend_from_slice(&d);
        }
        Vlr {
            user_id: "LASF_Spec".to_string(),
            record_id: 4,
            description: String::new(),
            data,
        }
    }

    #[test]
    fn parses_an_f32_extra_byte_descriptor() {
        let mut d = [0u8; EXTRA_BYTES_DESCRIPTOR_SIZE];
        d[2] = 9; // data_type = f32
        d[3] = 0; // options: neither scale nor offset present
        d[4..14].copy_from_slice(b"curvature\0");
        let vlrs = vec![descriptor_vlr(vec![d])];

        assert_eq!(
            parse_extra_bytes_vlr(&vlrs),
            vec![ExtraByteDescriptor {
                name: "curvature".to_string(),
                data_type: 9,
                size: 4,
                byte_offset: 0,
                scale: 1.0,
                value_offset: 0.0,
            }]
        );
    }

    #[test]
    fn applies_scale_and_offset_flags_and_stacks_byte_offsets() {
        let mut a = [0u8; EXTRA_BYTES_DESCRIPTOR_SIZE];
        a[2] = 3; // u16
        a[3] = 0x08 | 0x10; // scale and offset present
        a[4..12].copy_from_slice(b"deviate\0");
        a[112..120].copy_from_slice(&0.5f64.to_le_bytes());
        a[136..144].copy_from_slice(&(-3.0f64).to_le_bytes());

        let mut b = [0u8; EXTRA_BYTES_DESCRIPTOR_SIZE];
        b[2] = 10; // f64
        b[4..13].copy_from_slice(b"amplitude");

        let vlrs = vec![descriptor_vlr(vec![a, b])];
        let got = parse_extra_bytes_vlr(&vlrs);

        assert_eq!(got.len(), 2);
        assert_eq!(got[0].name, "deviate");
        assert_eq!(got[0].size, 2);
        assert_eq!(got[0].byte_offset, 0);
        assert_eq!(got[0].scale, 0.5);
        assert_eq!(got[0].value_offset, -3.0);
        assert_eq!(got[1].name, "amplitude");
        assert_eq!(got[1].size, 8);
        assert_eq!(got[1].byte_offset, 2);
        assert_eq!(got[1].scale, 1.0);
        assert_eq!(got[1].value_offset, 0.0);
    }

    #[test]
    fn one_unsupported_data_type_drops_every_extra() {
        let mut a = [0u8; EXTRA_BYTES_DESCRIPTOR_SIZE];
        a[2] = 9;
        a[4..8].copy_from_slice(b"ok\0\0");
        let mut b = [0u8; EXTRA_BYTES_DESCRIPTOR_SIZE];
        b[2] = 0; // undocumented opaque bytes: stride unknown
        b[4..10].copy_from_slice(b"blob\0\0");

        assert!(parse_extra_bytes_vlr(&[descriptor_vlr(vec![a, b])]).is_empty());
    }

    #[test]
    fn missing_vlr_yields_no_extras() {
        assert!(parse_extra_bytes_vlr(&[]).is_empty());
    }

    #[test]
    fn decodes_scaled_u16_extra_value() {
        let d = ExtraByteDescriptor {
            name: "deviate".to_string(),
            data_type: 3,
            size: 2,
            byte_offset: 1,
            scale: 0.5,
            value_offset: -3.0,
        };
        let bytes = [0u8, 0x00, 0x04]; // one padding byte, then u16 = 1024
        assert_eq!(extra_value(&d, &bytes), 1024.0 * 0.5 - 3.0);
    }
}
```

- [x] **Step 2: Run the unit tests to verify they fail**

Run: `cargo test -p cirrus-core --lib source::las::`
Expected: FAIL to compile with `error[E0433]: failed to resolve: use of undeclared crate or module 'source::las'` because the module is not declared yet. After Step 3 declares it, the error becomes `error[E0425]: cannot find function 'parse_extra_bytes_vlr' in this scope`.

- [x] **Step 3: Declare the module**

In `crates/cirrus-core/src/source/mod.rs`, immediately after the `use` block, add:

```rust
pub mod las;

pub use self::las::LasSource;
```

`self::` is required: a bare `use las::…` in this file resolves to the external `las` crate, not to this submodule.

- [x] **Step 4: Write the extra-bytes parser**

Put this at the top of `crates/cirrus-core/src/source/las.rs`, above the test module:

```rust
//! LAS / LAZ input. `las::Reader` is not `Send`, so [`LasSource`] keeps only the
//! parsed header state and opens a fresh reader inside `read_batches`.

use std::path::{Path, PathBuf};

use las::Reader;

use super::{PointBatch, PointSource, SourceInfo};
use crate::format::node::Aabb;
use crate::{Error, Result};

/// Every Extra Bytes descriptor in the `LASF_Spec` / record id 4 VLR is exactly
/// this long.
pub const EXTRA_BYTES_DESCRIPTOR_SIZE: usize = 192;

/// One extra scalar field carried in a LAS point's trailing bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtraByteDescriptor {
    pub name: String,
    /// LAS 1.4 code: 1=u8 2=i8 3=u16 4=i16 5=u32 6=i32 7=u64 8=i64 9=f32 10=f64.
    pub data_type: u8,
    /// Width of the field in the point record.
    pub size: usize,
    /// Offset of the field inside `las::Point::extra_bytes`.
    pub byte_offset: usize,
    /// 1.0 when the descriptor sets no scale.
    pub scale: f64,
    /// 0.0 when the descriptor sets no offset.
    pub value_offset: f64,
}

/// Parses the LAS 1.4 Extra Bytes VLR. Returns an empty vector when the VLR is
/// absent, mis-sized, or contains any data type we cannot size: a single
/// unsupported descriptor makes every later field's offset wrong, so the whole
/// file's extras are dropped with a warning rather than silently mis-decoded.
pub fn parse_extra_bytes_vlr(vlrs: &[las::Vlr]) -> Vec<ExtraByteDescriptor> {
    let Some(vlr) = vlrs
        .iter()
        .find(|v| v.user_id.trim_end_matches('\0') == "LASF_Spec" && v.record_id == 4)
    else {
        return Vec::new();
    };

    if vlr.data.is_empty() || vlr.data.len() % EXTRA_BYTES_DESCRIPTOR_SIZE != 0 {
        log::warn!(
            "Extra Bytes VLR payload is {} bytes, not a multiple of {}; ignoring extra attributes",
            vlr.data.len(),
            EXTRA_BYTES_DESCRIPTOR_SIZE
        );
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut byte_offset = 0usize;
    for raw in vlr.data.chunks_exact(EXTRA_BYTES_DESCRIPTOR_SIZE) {
        let data_type = raw[2];
        let options = raw[3];
        let Some(size) = extra_byte_size(data_type) else {
            log::warn!(
                "Extra Bytes descriptor '{}' has unsupported data_type {}; ignoring all extra attributes from this file",
                nul_terminated(&raw[4..36]),
                data_type
            );
            return Vec::new();
        };
        let scale = if options & 0x08 != 0 {
            f64::from_le_bytes(raw[112..120].try_into().expect("8 bytes"))
        } else {
            1.0
        };
        let value_offset = if options & 0x10 != 0 {
            f64::from_le_bytes(raw[136..144].try_into().expect("8 bytes"))
        } else {
            0.0
        };
        out.push(ExtraByteDescriptor {
            name: nul_terminated(&raw[4..36]),
            data_type,
            size,
            byte_offset,
            scale,
            value_offset,
        });
        byte_offset += size;
    }
    out
}

fn extra_byte_size(data_type: u8) -> Option<usize> {
    Some(match data_type {
        1 | 2 => 1,
        3 | 4 => 2,
        5 | 6 | 9 => 4,
        7 | 8 | 10 => 8,
        _ => return None,
    })
}

fn nul_terminated(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Reads one descriptor's field out of a point's extra bytes and applies the
/// descriptor's scale and offset. Callers must have checked the slice length.
fn extra_value(d: &ExtraByteDescriptor, bytes: &[u8]) -> f32 {
    let s = &bytes[d.byte_offset..d.byte_offset + d.size];
    let raw = match d.data_type {
        1 => s[0] as f64,
        2 => s[0] as i8 as f64,
        3 => u16::from_le_bytes(s.try_into().expect("2 bytes")) as f64,
        4 => i16::from_le_bytes(s.try_into().expect("2 bytes")) as f64,
        5 => u32::from_le_bytes(s.try_into().expect("4 bytes")) as f64,
        6 => i32::from_le_bytes(s.try_into().expect("4 bytes")) as f64,
        7 => u64::from_le_bytes(s.try_into().expect("8 bytes")) as f64,
        8 => i64::from_le_bytes(s.try_into().expect("8 bytes")) as f64,
        9 => f32::from_le_bytes(s.try_into().expect("4 bytes")) as f64,
        10 => f64::from_le_bytes(s.try_into().expect("8 bytes")),
        _ => unreachable!("parse_extra_bytes_vlr rejects other data types"),
    };
    (raw * d.scale + d.value_offset) as f32
}
```

- [x] **Step 5: Run the unit tests to verify they pass**

Run: `cargo test -p cirrus-core --lib source::las::`
Expected: PASS — `parses_an_f32_extra_byte_descriptor ... ok`, `applies_scale_and_offset_flags_and_stacks_byte_offsets ... ok`, `one_unsupported_data_type_drops_every_extra ... ok`, `missing_vlr_yields_no_extras ... ok`, `decodes_scaled_u16_extra_value ... ok`; `test result: ok. 5 passed`.

- [x] **Step 6: Write the failing reader integration tests**

Append to `crates/cirrus-core/tests/sources.rs`:

```rust
use cirrus_core::source::{LasSource, PointBatch, PointSource};
use cirrus_core::Error;

fn drain(src: &mut dyn PointSource, batch_size: usize) -> (Vec<PointBatch>, usize) {
    let mut batches = Vec::new();
    src.read_batches(batch_size, &mut |b| {
        batches.push(b);
        Ok(())
    })
    .expect("read_batches");
    let total = batches.iter().map(|b| b.len()).sum();
    (batches, total)
}

fn flatten(batches: &[PointBatch]) -> (Vec<[f64; 3]>, Vec<[u16; 3]>, Vec<u16>) {
    let mut xyz = Vec::new();
    let mut rgb = Vec::new();
    let mut intensity = Vec::new();
    for b in batches {
        xyz.extend_from_slice(&b.xyz);
        rgb.extend_from_slice(b.rgb.as_ref().expect("rgb present"));
        intensity.extend_from_slice(b.intensity.as_ref().expect("intensity present"));
    }
    (xyz, rgb, intensity)
}

fn check_las_like(path: &std::path::Path, pts: &[TestPoint]) {
    let mut src = LasSource::open(path).expect("open las source");

    let info = src.info().clone();
    assert_eq!(info.num_points, Some(pts.len() as u64));
    assert!(info.has_rgb);
    assert!(info.has_intensity);
    assert!(!info.has_normals);
    assert!(info.extras.is_empty());

    // The LAS header stores bounds as dequantized min/max, so they agree with
    // the true cloud bbox to within half a 0.001 m quantization step.
    let (min, max) = bbox_of(pts);
    let bbox = info.bbox.expect("las header carries bounds");
    for a in 0..3 {
        assert!((bbox.min[a] - min[a]).abs() <= 0.0005, "bbox min axis {a}");
        assert!((bbox.max[a] - max[a]).abs() <= 0.0005, "bbox max axis {a}");
    }

    let (batches, total) = drain(&mut src, 4096);
    assert_eq!(total, pts.len());

    let (xyz, rgb, intensity) = flatten(&batches);
    let expected_xyz: Vec<[f64; 3]> = pts.iter().map(|p| p.xyz).collect();
    assert_same_points(&expected_xyz, &xyz, 0.0005);

    // LAS readers preserve file order, so colour and intensity compare by index.
    for (i, p) in pts.iter().enumerate() {
        assert_eq!(rgb[i], p.rgb, "rgb at {i}");
        assert_eq!(intensity[i], p.intensity, "intensity at {i}");
    }
}

#[test]
fn las_round_trips_ten_thousand_points() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 11, test_bbox());
    let path = dir.path().join("cloud.las");
    write_las(&path, &pts);
    check_las_like(&path, &pts);
}

#[test]
fn laz_round_trips_ten_thousand_points() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 12, test_bbox());
    let path = dir.path().join("cloud.laz");
    write_laz(&path, &pts);
    check_las_like(&path, &pts);
}

#[test]
fn las_batches_are_capped_at_batch_size() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 13, test_bbox());
    let path = dir.path().join("cloud.las");
    write_las(&path, &pts);

    let mut src = LasSource::open(&path).expect("open las source");
    let (batches, total) = drain(&mut src, 3000);
    let sizes: Vec<usize> = batches.iter().map(|b| b.len()).collect();
    assert_eq!(sizes, vec![3000, 3000, 3000, 1000]);
    assert_eq!(total, 10_000);
}

#[test]
fn las_callback_error_stops_reading_and_propagates() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 14, test_bbox());
    let path = dir.path().join("cloud.las");
    write_las(&path, &pts);

    let mut src = LasSource::open(&path).expect("open las source");
    let mut seen = 0usize;
    let err = src
        .read_batches(3000, &mut |_batch| {
            seen += 1;
            Err(Error::Cancelled)
        })
        .expect_err("callback error must propagate");

    assert!(matches!(err, Error::Cancelled), "got {err:?}");
    assert_eq!(seen, 1, "reading must stop after the first callback error");
}
```

- [x] **Step 7: Run the integration tests to verify they fail**

Run: `cargo test -p cirrus-core --test sources las`
Expected: FAIL to compile with `error[E0432]: unresolved import 'cirrus_core::source::LasSource'`.

- [x] **Step 8: Implement `LasSource`**

Append to `crates/cirrus-core/src/source/las.rs`, above the test module:

```rust
/// A LAS or LAZ file. Holds no open handle: a reader is created per stream.
pub struct LasSource {
    info: SourceInfo,
    descriptors: Vec<ExtraByteDescriptor>,
    /// Total width of all extra fields, used to validate each point's tail.
    extra_stride: usize,
}

impl LasSource {
    pub fn open(path: &Path) -> Result<LasSource> {
        let reader = Reader::from_path(path).map_err(|e| source_error(path, 0, &e))?;
        let header = reader.header();

        let bounds = header.bounds();
        let bbox = Aabb::new(
            [bounds.min.x, bounds.min.y, bounds.min.z],
            [bounds.max.x, bounds.max.y, bounds.max.z],
        );

        let mut vlrs: Vec<las::Vlr> = header.vlrs().clone();
        vlrs.extend(header.evlrs().iter().cloned());
        let descriptors = parse_extra_bytes_vlr(&vlrs);
        let extra_stride = descriptors.iter().map(|d| d.size).sum();

        let info = SourceInfo {
            path: path.to_path_buf(),
            num_points: Some(header.number_of_points()),
            bbox: Some(bbox),
            has_rgb: header.point_format().has_color,
            // Intensity is a mandatory field in every LAS point format.
            has_intensity: true,
            has_normals: false,
            extras: descriptors.iter().map(|d| d.name.clone()).collect(),
        };

        Ok(LasSource {
            info,
            descriptors,
            extra_stride,
        })
    }

    fn new_batch(&self, cap: usize) -> PointBatch {
        PointBatch {
            xyz: Vec::with_capacity(cap),
            rgb: if self.info.has_rgb {
                Some(Vec::with_capacity(cap))
            } else {
                None
            },
            intensity: Some(Vec::with_capacity(cap)),
            normals: None,
            extras: self
                .descriptors
                .iter()
                .map(|d| (d.name.clone(), Vec::with_capacity(cap)))
                .collect(),
        }
    }
}

impl PointSource for LasSource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn read_batches(
        &mut self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> Result<()>,
    ) -> Result<()> {
        let path = self.info.path.clone();
        let batch_size = batch_size.max(1);
        let mut reader = Reader::from_path(&path).map_err(|e| source_error(&path, 0, &e))?;
        // `las` exposes no byte offsets, so `Error::Source::offset` carries the
        // index of the failing point instead of a byte position.
        let mut point_index: u64 = 0;

        loop {
            let data = reader
                .read_points(batch_size as u64)
                .map_err(|e| source_error(&path, point_index, &e))?;
            if data.is_empty() {
                break;
            }

            let mut batch = self.new_batch(data.len());
            for point in data.points() {
                let point = point.map_err(|e| source_error(&path, point_index, &e))?;

                batch.xyz.push([point.x, point.y, point.z]);
                if let Some(rgb) = batch.rgb.as_mut() {
                    // LAS colours are already 16-bit; no x257 scaling here.
                    let c = point.color.unwrap_or(las::Color {
                        red: 0,
                        green: 0,
                        blue: 0,
                    });
                    rgb.push([c.red, c.green, c.blue]);
                }
                if let Some(intensity) = batch.intensity.as_mut() {
                    intensity.push(point.intensity);
                }
                if !self.descriptors.is_empty() {
                    if point.extra_bytes.len() < self.extra_stride {
                        return Err(Error::Source {
                            file: path.clone(),
                            offset: point_index,
                            detail: format!(
                                "point carries {} extra bytes but the Extra Bytes VLR describes {}",
                                point.extra_bytes.len(),
                                self.extra_stride
                            ),
                        });
                    }
                    for (i, d) in self.descriptors.iter().enumerate() {
                        batch.extras[i].1.push(extra_value(d, &point.extra_bytes));
                    }
                }
                point_index += 1;
            }

            f(batch)?;
        }

        Ok(())
    }
}

fn source_error(path: &Path, offset: u64, e: &las::Error) -> Error {
    Error::Source {
        file: PathBuf::from(path),
        offset,
        detail: e.to_string(),
    }
}
```

LAS point format 2 always stores a colour, so `point.color` is `Some` whenever `has_color` is true; the `unwrap_or` exists only so a malformed file cannot panic.

- [x] **Step 9: Run all LAS tests to verify they pass**

Run: `cargo test -p cirrus-core --test sources las` then `cargo test -p cirrus-core --lib source::las::`
Expected: PASS — `las_round_trips_ten_thousand_points ... ok`, `las_batches_are_capped_at_batch_size ... ok`, `las_callback_error_stops_reading_and_propagates ... ok`, `laz_round_trips_ten_thousand_points ... ok` (4 passed), then `test result: ok. 5 passed` for the unit tests.

- [x] **Step 10: Run clippy**

Run: `cargo clippy -p cirrus-core --all-targets -- -D warnings`
Expected: `Finished` with no warnings.

- [x] **Step 11: Commit**

```bash
git add crates/cirrus-core/src/source/las.rs crates/cirrus-core/src/source/mod.rs crates/cirrus-core/tests/sources.rs
git commit -m "feat(source): add LAS/LAZ point source

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Task 4: `E57Source` — per-scan pose, posed bounds union

**Files:**
- Create: `crates/cirrus-core/src/source/e57.rs`
- Modify: `crates/cirrus-core/src/source/mod.rs` (module declaration and re-export)
- Test: integration tests in `crates/cirrus-core/tests/sources.rs`

**Interfaces:**
- Consumes: `super::{PointBatch, PointSource, SourceInfo}`, `crate::format::node::Aabb`, `crate::{Error, Result}`.
- Produces: `pub struct E57Source` with `pub fn open(path: &Path) -> crate::Result<E57Source>`.

**Crate API facts used (verified in `e57-0.11.13`):** `e57::E57Reader::from_file(path) -> e57::Result<E57Reader<BufReader<File>>>`; `reader.pointclouds() -> Vec<PointCloud>` (an owned clone, so it does not borrow the reader); `reader.pointcloud_simple(&PointCloud) -> e57::Result<PointCloudReaderSimple<'_, T>>` takes **`&mut self`**. `PointCloud` is `#[non_exhaustive]` with public fields `records: u64`, `cartesian_bounds: Option<CartesianBounds>`, `transform: Option<Transform>`, and methods `has_color() -> bool`, `has_intensity() -> bool`. `CartesianBounds { pub x_min/x_max/y_min/y_max/z_min/z_max: Option<f64> }`. `Transform { pub rotation: Quaternion, pub translation: Translation }`, `Quaternion { pub w, x, y, z: f64 }`, `Translation { pub x, y, z: f64 }`. The simple reader's setters `apply_pose`, `intensity_to_color`, `normalize_color`, `normalize_intensity` all take `&mut self` and **return `()`** — they are not chainable, call them on separate lines. It iterates `e57::Result<Point>` with `Point { pub cartesian: CartesianCoordinate, pub color: Option<Color>, pub intensity: Option<f32>, .. }`, `CartesianCoordinate::{Valid { x, y, z }, Direction { .. }, Invalid }`, `Color { pub red, green, blue: f32 }`. There is **no normal** concept in the crate, so `has_normals` is always false and `extras` is always empty. With `normalize_color(true)` a `COLOR_*_U8` channel comes back as `v_u8 / 255.0`, and with `normalize_intensity(true)` an `INTENSITY_U16` field comes back as `v_u16 / 65535.0`.

**Pose maths.** An E57 scan's points are stored in scanner-local coordinates; the global point is `p' = q p q* + t` for the scan's `Transform { rotation: q, translation: t }`. For a unit quaternion `q = (w, qv)` this expands to `p' = p + w u + qv x u` with `u = 2 (qv x p)`, which is what `rotate` below implements. The same formula maps each of the 8 corners of a scan's `cartesian_bounds` box into the global frame; the union of those 8 posed corners over all scans is the file bbox. Any scan missing `cartesian_bounds`, or with any of its six bounds `None`, makes the whole file's bbox `None` (spec §4.1: "bbox from per-scan cartesian bounds").

- [x] **Step 1: Write the failing integration tests**

Append to `crates/cirrus-core/tests/sources.rs`:

```rust
use cirrus_core::source::E57Source;

fn z90_pose() -> Transform {
    // 90 degrees about +z, then translate. w = cos(45deg), z = sin(45deg).
    Transform {
        rotation: Quaternion {
            w: FRAC_1_SQRT_2,
            x: 0.0,
            y: 0.0,
            z: FRAC_1_SQRT_2,
        },
        translation: Translation {
            x: 10.0,
            y: -5.0,
            z: 2.5,
        },
    }
}

#[test]
fn e57_applies_the_scan_pose_and_round_trips_attributes() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 21, test_bbox());
    let path = dir.path().join("cloud.e57");
    write_e57(&path, &pts, Some(z90_pose()));

    let mut src = E57Source::open(&path).expect("open e57 source");
    let info = src.info().clone();
    assert_eq!(info.num_points, Some(10_000));
    assert!(info.has_rgb);
    assert!(info.has_intensity);
    assert!(!info.has_normals);
    assert!(info.extras.is_empty());

    let (batches, total) = drain(&mut src, 4096);
    assert_eq!(total, 10_000);

    let (xyz, rgb, intensity) = flatten(&batches);
    let expected_xyz: Vec<[f64; 3]> = pts.iter().map(|p| p.xyz).collect();
    assert_same_points(&expected_xyz, &xyz, 1e-6);

    // The fixture stores 8-bit colour (rgb >> 8); the reader applies the x257
    // rule, so 255 maps to 65535. Intensity is stored and read as full u16.
    for (i, p) in pts.iter().enumerate() {
        let expected = [
            (p.rgb[0] >> 8) * 257,
            (p.rgb[1] >> 8) * 257,
            (p.rgb[2] >> 8) * 257,
        ];
        assert_eq!(rgb[i], expected, "rgb at {i}");
        assert_eq!(intensity[i], p.intensity, "intensity at {i}");
    }

    // Bounds come from the scan's local cartesian_bounds box with all 8 corners
    // posed, so the posed box must contain every global point.
    let bbox = info.bbox.expect("e57 scan carries cartesian bounds");
    for p in &pts {
        assert!(
            bbox.contains(p.xyz),
            "posed bbox {bbox:?} does not contain {:?}",
            p.xyz
        );
    }
}

#[test]
fn e57_num_points_sums_every_scan() {
    let dir = TempDir::new().expect("temp dir");
    let a = random_cloud(400, 22, test_bbox());
    let b = random_cloud(600, 23, test_bbox());
    let path = dir.path().join("two.e57");
    write_e57_two_scans(&path, &a, &b);

    let mut src = E57Source::open(&path).expect("open e57 source");
    assert_eq!(src.info().num_points, Some(1000));

    let (_, total) = drain(&mut src, 256);
    assert_eq!(total, 1000);
}
```

- [x] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --test sources e57_`
Expected: FAIL to compile with `error[E0432]: unresolved import 'cirrus_core::source::E57Source'`.

- [x] **Step 3: Declare the module**

In `crates/cirrus-core/src/source/mod.rs`, extend the module block added in Task 3:

```rust
pub mod e57;
pub mod las;

pub use self::e57::E57Source;
pub use self::las::LasSource;
```

- [x] **Step 4: Implement `E57Source`**

Create `crates/cirrus-core/src/source/e57.rs`:

```rust
//! E57 input. Every scan's pose is applied so batches leave in global
//! coordinates, and the file bbox is the union of the posed per-scan bounds.
//!
//! Note on paths: inside this file a bare `e57::…` resolves to the external
//! crate, not to this module.

use std::path::{Path, PathBuf};

use e57::{CartesianCoordinate, E57Reader, PointCloud, Quaternion, Transform};

use super::{PointBatch, PointSource, SourceInfo};
use crate::format::node::Aabb;
use crate::{Error, Result};

pub struct E57Source {
    info: SourceInfo,
}

impl E57Source {
    pub fn open(path: &Path) -> Result<E57Source> {
        let reader = E57Reader::from_file(path).map_err(|e| source_error(path, &e))?;
        let pointclouds = reader.pointclouds();
        if pointclouds.is_empty() {
            return Err(Error::Source {
                file: path.to_path_buf(),
                offset: 0,
                detail: "E57 file contains no point clouds".to_string(),
            });
        }

        let info = SourceInfo {
            path: path.to_path_buf(),
            num_points: Some(pointclouds.iter().map(|pc| pc.records).sum()),
            bbox: posed_bounds(&pointclouds),
            has_rgb: pointclouds.iter().all(|pc| pc.has_color()),
            has_intensity: pointclouds.iter().all(|pc| pc.has_intensity()),
            // E57 has no normal record and no user-defined scalar we map.
            has_normals: false,
            extras: Vec::new(),
        };

        Ok(E57Source { info })
    }

    fn new_batch(&self, cap: usize) -> PointBatch {
        PointBatch {
            xyz: Vec::with_capacity(cap),
            rgb: if self.info.has_rgb {
                Some(Vec::with_capacity(cap))
            } else {
                None
            },
            intensity: if self.info.has_intensity {
                Some(Vec::with_capacity(cap))
            } else {
                None
            },
            normals: None,
            extras: Vec::new(),
        }
    }
}

impl PointSource for E57Source {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn read_batches(
        &mut self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> Result<()>,
    ) -> Result<()> {
        let path = self.info.path.clone();
        let batch_size = batch_size.max(1);
        let mut reader = E57Reader::from_file(&path).map_err(|e| source_error(&path, &e))?;
        let pointclouds = reader.pointclouds();

        for (scan, pc) in pointclouds.iter().enumerate() {
            let mut points = reader
                .pointcloud_simple(pc)
                .map_err(|e| source_error(&path, &e))?;
            // Setters return (), so they cannot be chained.
            points.apply_pose(true);
            points.intensity_to_color(false);
            points.normalize_color(true);
            points.normalize_intensity(true);

            let mut batch = self.new_batch(batch_size);
            let mut index: u64 = 0;
            let mut skipped: u64 = 0;

            for item in points {
                let point = item.map_err(|e| Error::Source {
                    file: path.clone(),
                    offset: index,
                    detail: e.to_string(),
                })?;
                index += 1;

                let CartesianCoordinate::Valid { x, y, z } = point.cartesian else {
                    // `Invalid` and `Direction` are scanner no-returns: the beam
                    // left the scanner and hit nothing within range. They are a
                    // normal part of a structured scan, not file corruption, so
                    // they are dropped and counted rather than raised as errors.
                    skipped += 1;
                    continue;
                };

                batch.xyz.push([x, y, z]);
                if let Some(rgb) = batch.rgb.as_mut() {
                    let c = point.color.as_ref();
                    rgb.push([
                        unit_to_u16(c.map_or(0.0, |c| c.red)),
                        unit_to_u16(c.map_or(0.0, |c| c.green)),
                        unit_to_u16(c.map_or(0.0, |c| c.blue)),
                    ]);
                }
                if let Some(intensity) = batch.intensity.as_mut() {
                    intensity.push(unit_to_u16(point.intensity.unwrap_or(0.0)));
                }

                if batch.len() >= batch_size {
                    let full = std::mem::replace(&mut batch, self.new_batch(batch_size));
                    f(full)?;
                }
            }

            if !batch.is_empty() {
                f(batch)?;
            }
            if skipped > 0 {
                log::warn!(
                    "{}: scan {} dropped {} points with no valid cartesian coordinate",
                    path.display(),
                    scan,
                    skipped
                );
            }
        }

        Ok(())
    }
}

/// Reader output for a normalized colour or intensity channel is f32 in 0..=1.
fn unit_to_u16(v: f32) -> u16 {
    (f64::from(v.clamp(0.0, 1.0)) * 65535.0).round() as u16
}

/// Union of every scan's `cartesian_bounds` box with all 8 corners mapped into
/// the global frame by the scan pose. `None` if any scan lacks a full box.
fn posed_bounds(pointclouds: &[PointCloud]) -> Option<Aabb> {
    let mut acc: Option<Aabb> = None;
    for pc in pointclouds {
        let b = pc.cartesian_bounds.as_ref()?;
        let (x0, x1) = (b.x_min?, b.x_max?);
        let (y0, y1) = (b.y_min?, b.y_max?);
        let (z0, z1) = (b.z_min?, b.z_max?);
        for corner in 0..8u8 {
            let local = [
                if corner & 4 != 0 { x1 } else { x0 },
                if corner & 2 != 0 { y1 } else { y0 },
                if corner & 1 != 0 { z1 } else { z0 },
            ];
            let p = apply_pose(pc.transform.as_ref(), local);
            let point_box = Aabb::new(p, p);
            acc = Some(match acc {
                Some(a) => a.union(&point_box),
                None => point_box,
            });
        }
    }
    acc
}

/// `p' = q p q* + t`.
fn apply_pose(transform: Option<&Transform>, p: [f64; 3]) -> [f64; 3] {
    let Some(t) = transform else {
        return p;
    };
    let r = rotate(&t.rotation, p);
    [
        r[0] + t.translation.x,
        r[1] + t.translation.y,
        r[2] + t.translation.z,
    ]
}

/// `q v q*` for a unit quaternion `q = (w, qv)`, expanded as
/// `v + w * u + qv x u` with `u = 2 (qv x v)`.
fn rotate(q: &Quaternion, v: [f64; 3]) -> [f64; 3] {
    let (w, x, y, z) = (q.w, q.x, q.y, q.z);
    let ux = 2.0 * (y * v[2] - z * v[1]);
    let uy = 2.0 * (z * v[0] - x * v[2]);
    let uz = 2.0 * (x * v[1] - y * v[0]);
    [
        v[0] + w * ux + (y * uz - z * uy),
        v[1] + w * uy + (z * ux - x * uz),
        v[2] + w * uz + (x * uy - y * ux),
    ]
}

fn source_error(path: &Path, e: &e57::Error) -> Error {
    Error::Source {
        file: PathBuf::from(path),
        offset: 0,
        detail: e.to_string(),
    }
}
```

Borrow note for Step 4: `reader.pointclouds()` returns an owned `Vec`, so iterating it does not borrow `reader`; `points` (which holds `&mut reader`) is moved into the `for` loop and dropped at the end of each scan iteration, which is why the next `pointcloud_simple` call compiles.

- [x] **Step 5: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --test sources e57_`
Expected: PASS — `e57_applies_the_scan_pose_and_round_trips_attributes ... ok`, `e57_num_points_sums_every_scan ... ok`; `test result: ok. 2 passed`.

- [x] **Step 6: Run clippy**

Run: `cargo clippy -p cirrus-core --all-targets -- -D warnings`
Expected: `Finished` with no warnings.

- [x] **Step 7: Commit**

```bash
git add crates/cirrus-core/src/source/e57.rs crates/cirrus-core/src/source/mod.rs crates/cirrus-core/tests/sources.rs
git commit -m "feat(source): add E57 point source

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Task 5: `PlySource` — own PLY reader (binary little-endian fast path, ASCII slow path)

**Files:**
- Create: `crates/cirrus-core/src/source/ply.rs`
- Modify: `crates/cirrus-core/src/source/mod.rs` (module declaration and re-export)
- Modify: `crates/cirrus-core/tests/sources.rs` (remove the temporary `#![allow(unused_imports)]` added in Task 2)
- Test: integration tests in `crates/cirrus-core/tests/sources.rs`

**Interfaces:**
- Consumes: `super::{PointBatch, PointSource, SourceInfo}`, `crate::{Error, Result}`.
- Produces: `pub struct PlySource` with `pub fn open(path: &Path) -> crate::Result<PlySource>`.

**Reader contract:**

- Header: first line `ply`; `format binary_little_endian 1.0` or `format ascii 1.0`; `format binary_big_endian …` is rejected with `Error::Source` detail `"big-endian PLY not supported"`; `comment` and `obj_info` lines skipped; `element <name> <count>`; `property <type> <name>`; `property list <count_type> <item_type> <name>`; terminated by `end_header`.
- Scalar type table (both spellings accepted): `char`/`int8`, `uchar`/`uint8`, `short`/`int16`, `ushort`/`uint16`, `int`/`int32`, `uint`/`uint32`, `float`/`float32`, `double`/`float64`.
- Vertex property mapping, case-insensitive on the property name: `x y z` (required, any numeric type, widened to f64); `red green blue` or `r g b` or `diffuse_red diffuse_green diffuse_blue` -> rgb; `intensity` or `scalar_intensity` -> intensity; `nx ny nz` -> normals; every other **scalar** property -> an extra, as f32, in source order. Colour and intensity conversion by source type: 8-bit x257, 16-bit as-is, float treated as 0..1 and x65535, any other integer clamped to 0..=65535. rgb and normals are only exposed when all three components are present; an incomplete triple is warned about and ignored.
- List properties on the vertex element are read and discarded.
- Elements **before** `vertex`: in a binary file, skipped by `count x record_size` bytes if all their properties are scalar, otherwise `Error::Source` `"list element before vertex unsupported"`; in ASCII, skipped by `count` lines (lists are fine there, one line per record). Elements **after** `vertex` are ignored entirely.
- ASCII files log `warn!("{}: ASCII PLY, slow path", path)` once, at open.
- A running `u64` byte offset is tracked from byte 0 so any truncation or parse failure reports the exact position in `Error::Source::offset`.
- Binary reads go through a `BufReader` with a 1 MiB buffer, pulling `record_size x batch_size` bytes per batch when the vertex record is fixed size.
- `info`: `num_points = Some(vertex count)`, `bbox = None` (a PLY header carries no bounds).

- [x] **Step 1: Write the failing integration tests**

Append to `crates/cirrus-core/tests/sources.rs`:

```rust
use cirrus_core::source::PlySource;
use std::io::Write as _;

fn check_ply(path: &std::path::Path, pts: &[TestPoint], xyz_tol: f64) {
    let mut src = PlySource::open(path).expect("open ply source");
    let info = src.info().clone();
    assert_eq!(info.num_points, Some(pts.len() as u64));
    assert_eq!(info.bbox, None, "a PLY header carries no bounds");
    assert!(info.has_rgb);
    assert!(info.has_intensity);
    assert!(!info.has_normals);
    assert!(info.extras.is_empty());

    let (batches, total) = drain(&mut src, 4096);
    assert_eq!(total, pts.len());

    let (xyz, rgb, intensity) = flatten(&batches);
    let expected_xyz: Vec<[f64; 3]> = pts.iter().map(|p| p.xyz).collect();
    assert_same_points(&expected_xyz, &xyz, xyz_tol);

    for (i, p) in pts.iter().enumerate() {
        let expected = [
            (p.rgb[0] >> 8) * 257,
            (p.rgb[1] >> 8) * 257,
            (p.rgb[2] >> 8) * 257,
        ];
        assert_eq!(rgb[i], expected, "rgb at {i}");
        assert_eq!(intensity[i], p.intensity, "intensity at {i}");
    }
}

#[test]
fn ply_binary_round_trips_ten_thousand_points() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 31, test_bbox());
    let path = dir.path().join("cloud.ply");
    write_ply_binary(&path, &pts);
    // `double x/y/z` in binary is a bit-exact round trip.
    check_ply(&path, &pts, 0.0);
}

#[test]
fn ply_ascii_round_trips_ten_thousand_points() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 32, test_bbox());
    let path = dir.path().join("cloud.ply");
    write_ply_ascii(&path, &pts);
    // Rust prints the shortest round-tripping decimal and parses it correctly
    // rounded, so ASCII doubles are bit-exact too.
    check_ply(&path, &pts, 0.0);
}

#[test]
fn ply_maps_unknown_scalar_properties_to_extras() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("curv.ply");
    let n = 256usize;

    let mut file = std::fs::File::create(&path).expect("create ply");
    let header = format!(
        "ply\n\
         format binary_little_endian 1.0\n\
         element vertex {n}\n\
         property float x\n\
         property float y\n\
         property float z\n\
         property float curvature\n\
         end_header\n"
    );
    file.write_all(header.as_bytes()).expect("write header");
    for i in 0..n {
        // Values chosen to be exactly representable as f32.
        for v in [i as f32, (i * 2) as f32, (i * 3) as f32, i as f32 * 0.25] {
            file.write_all(&v.to_le_bytes()).expect("write value");
        }
    }
    drop(file);

    let mut src = PlySource::open(&path).expect("open ply source");
    assert_eq!(src.info().num_points, Some(n as u64));
    assert!(!src.info().has_rgb);
    assert!(!src.info().has_intensity);
    assert_eq!(src.info().extras, vec!["curvature".to_string()]);

    let (batches, total) = drain(&mut src, 100);
    assert_eq!(total, n);

    let mut xyz = Vec::new();
    let mut curvature = Vec::new();
    for b in &batches {
        assert_eq!(b.extras.len(), 1);
        assert_eq!(b.extras[0].0, "curvature");
        xyz.extend_from_slice(&b.xyz);
        curvature.extend_from_slice(&b.extras[0].1);
    }
    for i in 0..n {
        assert_eq!(xyz[i], [i as f64, (i * 2) as f64, (i * 3) as f64], "xyz at {i}");
        assert_eq!(curvature[i], i as f32 * 0.25, "curvature at {i}");
    }
}

#[test]
fn ply_truncated_binary_data_reports_the_file_length() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(10_000, 33, test_bbox());
    let path = dir.path().join("cut.ply");
    write_ply_binary(&path, &pts);

    let full_len = std::fs::metadata(&path).expect("metadata").len();
    let truncated_len = full_len - 5;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("reopen ply");
    file.set_len(truncated_len).expect("truncate ply");
    drop(file);

    let mut src = PlySource::open(&path).expect("open ply source");
    let err = src
        .read_batches(4096, &mut |_| Ok(()))
        .expect_err("truncated data must fail");

    match err {
        Error::Source {
            file,
            offset,
            detail,
        } => {
            assert_eq!(file, path);
            assert_eq!(offset, truncated_len, "offset must be the file length");
            assert!(detail.contains("truncated"), "detail was {detail:?}");
        }
        other => panic!("expected Error::Source, got {other:?}"),
    }
}

#[test]
fn ply_big_endian_is_rejected() {
    let dir = TempDir::new().expect("temp dir");
    let path = dir.path().join("be.ply");
    std::fs::write(
        &path,
        b"ply\nformat binary_big_endian 1.0\nelement vertex 1\n\
          property float x\nproperty float y\nproperty float z\nend_header\n",
    )
    .expect("write ply");

    let err = PlySource::open(&path).expect_err("big-endian must be rejected");
    match err {
        Error::Source { detail, .. } => {
            assert_eq!(detail, "big-endian PLY not supported");
        }
        other => panic!("expected Error::Source, got {other:?}"),
    }
}
```

- [x] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p cirrus-core --test sources ply_`
Expected: FAIL to compile with `error[E0432]: unresolved import 'cirrus_core::source::PlySource'`.

- [x] **Step 3: Declare the module**

In `crates/cirrus-core/src/source/mod.rs`, complete the module block:

```rust
pub mod e57;
pub mod las;
pub mod ply;

pub use self::e57::E57Source;
pub use self::las::LasSource;
pub use self::ply::PlySource;
```

- [x] **Step 4: Write the PLY header parser and types**

Create `crates/cirrus-core/src/source/ply.rs` with this first half:

```rust
//! PLY input. We parse PLY ourselves: `binary_little_endian` is the fast path
//! (Metashape and RealityCapture default), ASCII is a warned slow path, and
//! `binary_big_endian` is rejected. A PLY header carries no bounds, so
//! `SourceInfo::bbox` is always `None` and pass 1 must scan the file.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::{PointBatch, PointSource, SourceInfo};
use crate::{Error, Result};

const READ_BUF: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScalarType {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl ScalarType {
    fn parse(s: &str) -> Option<ScalarType> {
        Some(match s {
            "char" | "int8" => ScalarType::I8,
            "uchar" | "uint8" => ScalarType::U8,
            "short" | "int16" => ScalarType::I16,
            "ushort" | "uint16" => ScalarType::U16,
            "int" | "int32" => ScalarType::I32,
            "uint" | "uint32" => ScalarType::U32,
            "float" | "float32" => ScalarType::F32,
            "double" | "float64" => ScalarType::F64,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            ScalarType::I8 | ScalarType::U8 => 1,
            ScalarType::I16 | ScalarType::U16 => 2,
            ScalarType::I32 | ScalarType::U32 | ScalarType::F32 => 4,
            ScalarType::F64 => 8,
        }
    }

    /// Widens any PLY scalar to f64. `b` must be at least `self.size()` long.
    fn read_le(self, b: &[u8]) -> f64 {
        match self {
            ScalarType::I8 => b[0] as i8 as f64,
            ScalarType::U8 => f64::from(b[0]),
            ScalarType::I16 => f64::from(i16::from_le_bytes([b[0], b[1]])),
            ScalarType::U16 => f64::from(u16::from_le_bytes([b[0], b[1]])),
            ScalarType::I32 => f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            ScalarType::U32 => f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            ScalarType::F32 => f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            ScalarType::F64 => f64::from_le_bytes([
                b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
            ]),
        }
    }
}

#[derive(Debug, Clone)]
enum Property {
    Scalar {
        name: String,
        ty: ScalarType,
    },
    List {
        count_ty: ScalarType,
        item_ty: ScalarType,
    },
}

#[derive(Debug, Clone)]
struct Element {
    name: String,
    count: u64,
    props: Vec<Property>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlyFormat {
    Ascii,
    BinaryLe,
}

/// What one vertex property contributes to a [`PointBatch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    X,
    Y,
    Z,
    R,
    G,
    B,
    Intensity,
    Nx,
    Ny,
    Nz,
    Extra(usize),
    Skip,
}

#[derive(Debug, Clone)]
struct PlyHeader {
    format: PlyFormat,
    elements: Vec<Element>,
    vertex: usize,
    /// One entry per vertex property, parallel to `elements[vertex].props`.
    roles: Vec<Field>,
    extra_names: Vec<String>,
    /// Byte offset of each vertex property inside the packed scalar record.
    /// List properties get `usize::MAX`; they are never read from the record.
    prop_offsets: Vec<usize>,
    /// Sum of the scalar property widths. Because list data is skipped and
    /// never stored, this offset table is constant even when lists are present.
    scalar_record_size: usize,
    vertex_has_list: bool,
    /// Binary: bytes of pre-vertex element data to skip after the header.
    pre_vertex_bytes: u64,
    /// ASCII: lines of pre-vertex element data to skip after the header.
    pre_vertex_lines: u64,
    /// Byte offset just past the `end_header` line.
    data_start: u64,
}

fn bad(path: &Path, offset: u64, detail: impl Into<String>) -> Error {
    Error::Source {
        file: PathBuf::from(path),
        offset,
        detail: detail.into(),
    }
}

/// Reads one line, advancing `offset` by the bytes consumed.
fn next_line(
    path: &Path,
    rdr: &mut BufReader<File>,
    offset: &mut u64,
    line: &mut String,
) -> Result<()> {
    line.clear();
    let n = rdr.read_line(line).map_err(Error::Io)?;
    if n == 0 {
        return Err(bad(path, *offset, "unexpected end of file"));
    }
    *offset += n as u64;
    Ok(())
}

fn parse_header(path: &Path, rdr: &mut BufReader<File>) -> Result<PlyHeader> {
    let mut offset: u64 = 0;
    let mut line = String::new();

    next_line(path, rdr, &mut offset, &mut line)?;
    if line.trim() != "ply" {
        return Err(bad(path, 0, "missing 'ply' magic"));
    }

    let mut format: Option<PlyFormat> = None;
    let mut elements: Vec<Element> = Vec::new();

    loop {
        let line_start = offset;
        next_line(path, rdr, &mut offset, &mut line)?;
        let mut it = line.split_whitespace();
        let Some(keyword) = it.next() else {
            continue;
        };
        match keyword {
            "comment" | "obj_info" => {}
            "format" => {
                let kind = it.next().unwrap_or("");
                let version = it.next().unwrap_or("");
                format = Some(match (kind, version) {
                    ("binary_little_endian", "1.0") => PlyFormat::BinaryLe,
                    ("ascii", "1.0") => PlyFormat::Ascii,
                    ("binary_big_endian", _) => {
                        return Err(bad(path, line_start, "big-endian PLY not supported"))
                    }
                    _ => {
                        return Err(bad(
                            path,
                            line_start,
                            format!("unsupported PLY format '{kind} {version}'"),
                        ))
                    }
                });
            }
            "element" => {
                let name = it.next().unwrap_or("").to_string();
                let count = it
                    .next()
                    .unwrap_or("")
                    .parse::<u64>()
                    .map_err(|_| bad(path, line_start, "invalid element count"))?;
                elements.push(Element {
                    name,
                    count,
                    props: Vec::new(),
                });
            }
            "property" => {
                let Some(element) = elements.last_mut() else {
                    return Err(bad(path, line_start, "property before any element"));
                };
                let first = it.next().unwrap_or("");
                if first == "list" {
                    let count_ty = ScalarType::parse(it.next().unwrap_or(""))
                        .ok_or_else(|| bad(path, line_start, "invalid list count type"))?;
                    let item_ty = ScalarType::parse(it.next().unwrap_or(""))
                        .ok_or_else(|| bad(path, line_start, "invalid list item type"))?;
                    element.props.push(Property::List { count_ty, item_ty });
                } else {
                    let ty = ScalarType::parse(first).ok_or_else(|| {
                        bad(path, line_start, format!("unsupported property type '{first}'"))
                    })?;
                    let name = it.next().unwrap_or("").to_string();
                    element.props.push(Property::Scalar { name, ty });
                }
            }
            "end_header" => break,
            other => {
                return Err(bad(
                    path,
                    line_start,
                    format!("unexpected header keyword '{other}'"),
                ))
            }
        }
    }

    let format = format.ok_or_else(|| bad(path, 0, "missing PLY format line"))?;
    let data_start = offset;
    let vertex = elements
        .iter()
        .position(|e| e.name == "vertex")
        .ok_or_else(|| bad(path, 0, "no 'vertex' element"))?;

    // Everything before the vertex element has to be stepped over.
    let mut pre_vertex_bytes: u64 = 0;
    let mut pre_vertex_lines: u64 = 0;
    for element in &elements[..vertex] {
        pre_vertex_lines += element.count;
        if format == PlyFormat::BinaryLe {
            let mut size = 0usize;
            for p in &element.props {
                match p {
                    Property::Scalar { ty, .. } => size += ty.size(),
                    Property::List { .. } => {
                        return Err(bad(path, 0, "list element before vertex unsupported"))
                    }
                }
            }
            pre_vertex_bytes += element.count * size as u64;
        }
    }

    let (roles, extra_names) = map_vertex_properties(&elements[vertex].props);

    let mut prop_offsets = Vec::with_capacity(elements[vertex].props.len());
    let mut scalar_record_size = 0usize;
    let mut vertex_has_list = false;
    for p in &elements[vertex].props {
        match p {
            Property::Scalar { ty, .. } => {
                prop_offsets.push(scalar_record_size);
                scalar_record_size += ty.size();
            }
            Property::List { .. } => {
                prop_offsets.push(usize::MAX);
                vertex_has_list = true;
            }
        }
    }

    if !roles.contains(&Field::X) || !roles.contains(&Field::Y) || !roles.contains(&Field::Z) {
        return Err(bad(path, 0, "vertex element lacks x, y or z"));
    }

    Ok(PlyHeader {
        format,
        elements,
        vertex,
        roles,
        extra_names,
        prop_offsets,
        scalar_record_size,
        vertex_has_list,
        pre_vertex_bytes,
        pre_vertex_lines,
        data_start,
    })
}

/// Assigns each vertex property its role. Unknown scalars become extras in
/// source order; list properties are skipped.
fn map_vertex_properties(props: &[Property]) -> (Vec<Field>, Vec<String>) {
    let mut roles = vec![Field::Skip; props.len()];
    let mut extra_names: Vec<String> = Vec::new();

    for (i, p) in props.iter().enumerate() {
        let Property::Scalar { name, .. } = p else {
            continue;
        };
        roles[i] = match name.to_ascii_lowercase().as_str() {
            "x" => Field::X,
            "y" => Field::Y,
            "z" => Field::Z,
            "red" | "r" | "diffuse_red" => Field::R,
            "green" | "g" | "diffuse_green" => Field::G,
            "blue" | "b" | "diffuse_blue" => Field::B,
            "intensity" | "scalar_intensity" => Field::Intensity,
            "nx" => Field::Nx,
            "ny" => Field::Ny,
            "nz" => Field::Nz,
            _ => {
                extra_names.push(name.clone());
                Field::Extra(extra_names.len() - 1)
            }
        };
    }

    // A partial colour or normal triple is unusable, so drop it entirely.
    drop_incomplete_triple(&mut roles, [Field::R, Field::G, Field::B], "colour");
    drop_incomplete_triple(&mut roles, [Field::Nx, Field::Ny, Field::Nz], "normal");

    (roles, extra_names)
}

fn drop_incomplete_triple(roles: &mut [Field], triple: [Field; 3], what: &str) {
    let present = triple.iter().filter(|f| roles.contains(f)).count();
    if present == 0 || present == 3 {
        return;
    }
    log::warn!("PLY vertex element has an incomplete {what} triple; ignoring it");
    for role in roles.iter_mut() {
        if triple.contains(role) {
            *role = Field::Skip;
        }
    }
}

/// PLY colour and intensity conventions: 8-bit x257, 16-bit as-is, float
/// treated as 0..1, any other integer clamped into u16.
fn to_u16(ty: ScalarType, v: f64) -> u16 {
    match ty {
        ScalarType::U8 | ScalarType::I8 => (v.clamp(0.0, 255.0) as u16) * 257,
        ScalarType::F32 | ScalarType::F64 => (v.clamp(0.0, 1.0) * 65535.0).round() as u16,
        _ => v.clamp(0.0, 65535.0) as u16,
    }
}
```

- [x] **Step 5: Write the batch readers**

Append the second half to `crates/cirrus-core/src/source/ply.rs`:

```rust
pub struct PlySource {
    path: PathBuf,
    info: SourceInfo,
    header: PlyHeader,
}

impl PlySource {
    pub fn open(path: &Path) -> Result<PlySource> {
        let file = File::open(path).map_err(Error::Io)?;
        let mut rdr = BufReader::with_capacity(READ_BUF, file);
        let header = parse_header(path, &mut rdr)?;

        if header.format == PlyFormat::Ascii {
            log::warn!("{}: ASCII PLY, slow path", path.display());
        }

        let info = SourceInfo {
            path: path.to_path_buf(),
            num_points: Some(header.elements[header.vertex].count),
            // A PLY header has no bounds; pass 1 scans the file instead.
            bbox: None,
            has_rgb: header.roles.contains(&Field::R),
            has_intensity: header.roles.contains(&Field::Intensity),
            has_normals: header.roles.contains(&Field::Nx),
            extras: header.extra_names.clone(),
        };

        Ok(PlySource {
            path: path.to_path_buf(),
            info,
            header,
        })
    }

    fn new_batch(&self, cap: usize) -> PointBatch {
        PointBatch {
            xyz: Vec::with_capacity(cap),
            rgb: if self.info.has_rgb {
                Some(Vec::with_capacity(cap))
            } else {
                None
            },
            intensity: if self.info.has_intensity {
                Some(Vec::with_capacity(cap))
            } else {
                None
            },
            normals: if self.info.has_normals {
                Some(Vec::with_capacity(cap))
            } else {
                None
            },
            extras: self
                .info
                .extras
                .iter()
                .map(|n| (n.clone(), Vec::with_capacity(cap)))
                .collect(),
        }
    }

    fn read_binary(
        &self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> Result<()>,
    ) -> Result<()> {
        let h = &self.header;
        let record = h.scalar_record_size;
        let total = h.elements[h.vertex].count;

        let file = File::open(&self.path).map_err(Error::Io)?;
        let mut rdr = BufReader::with_capacity(READ_BUF, file);
        let mut offset = h.data_start + h.pre_vertex_bytes;
        rdr.seek(SeekFrom::Start(offset)).map_err(Error::Io)?;

        let mut buf = vec![0u8; record * batch_size];
        let mut done: u64 = 0;
        while done < total {
            let n = ((total - done) as usize).min(batch_size);
            let want = n * record;

            if h.vertex_has_list {
                for i in 0..n {
                    self.read_list_record(
                        &mut rdr,
                        &mut buf[i * record..(i + 1) * record],
                        &mut offset,
                    )?;
                }
            } else {
                let got = read_up_to(&mut rdr, &mut buf[..want])?;
                if got < want {
                    return Err(bad(
                        &self.path,
                        offset + got as u64,
                        format!("truncated PLY vertex data: wanted {want} bytes, read {got}"),
                    ));
                }
                offset += want as u64;
            }

            let mut batch = self.new_batch(n);
            for i in 0..n {
                self.decode_record(&buf[i * record..(i + 1) * record], &mut batch);
            }
            f(batch)?;
            done += n as u64;
        }
        Ok(())
    }

    /// Reads one variable-size vertex record: scalars land at their fixed
    /// offsets in `record`, list payloads are counted and skipped.
    fn read_list_record(
        &self,
        rdr: &mut BufReader<File>,
        record: &mut [u8],
        offset: &mut u64,
    ) -> Result<()> {
        let h = &self.header;
        for (i, p) in h.elements[h.vertex].props.iter().enumerate() {
            match p {
                Property::Scalar { ty, .. } => {
                    let at = h.prop_offsets[i];
                    let size = ty.size();
                    self.read_exact_at(rdr, &mut record[at..at + size], offset)?;
                }
                Property::List { count_ty, item_ty } => {
                    let mut head = [0u8; 8];
                    let cs = count_ty.size();
                    self.read_exact_at(rdr, &mut head[..cs], offset)?;
                    let count = count_ty.read_le(&head[..cs]);
                    if !(0.0..=f64::from(u32::MAX)).contains(&count) {
                        return Err(bad(&self.path, *offset, "invalid PLY list count"));
                    }
                    let skip = count as u64 * item_ty.size() as u64;
                    rdr.seek(SeekFrom::Current(skip as i64)).map_err(Error::Io)?;
                    *offset += skip;
                }
            }
        }
        Ok(())
    }

    fn read_exact_at(
        &self,
        rdr: &mut BufReader<File>,
        buf: &mut [u8],
        offset: &mut u64,
    ) -> Result<()> {
        let got = read_up_to(rdr, buf)?;
        if got < buf.len() {
            return Err(bad(
                &self.path,
                *offset + got as u64,
                "truncated PLY vertex data",
            ));
        }
        *offset += buf.len() as u64;
        Ok(())
    }

    fn decode_record(&self, record: &[u8], batch: &mut PointBatch) {
        let h = &self.header;
        let mut xyz = [0f64; 3];
        let mut rgb = [0u16; 3];
        let mut normal = [0f32; 3];
        let mut intensity = 0u16;
        let mut extras = vec![0f32; h.extra_names.len()];

        for (i, p) in h.elements[h.vertex].props.iter().enumerate() {
            let Property::Scalar { ty, .. } = p else {
                continue;
            };
            if h.roles[i] == Field::Skip {
                continue;
            }
            let at = h.prop_offsets[i];
            let v = ty.read_le(&record[at..at + ty.size()]);
            assign(h.roles[i], *ty, v, &mut xyz, &mut rgb, &mut intensity, &mut normal, &mut extras);
        }

        push_point(batch, xyz, rgb, intensity, normal, &extras);
    }

    fn read_ascii(
        &self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> Result<()>,
    ) -> Result<()> {
        let h = &self.header;
        let total = h.elements[h.vertex].count;

        let file = File::open(&self.path).map_err(Error::Io)?;
        let mut rdr = BufReader::with_capacity(READ_BUF, file);
        let mut offset = h.data_start;
        rdr.seek(SeekFrom::Start(offset)).map_err(Error::Io)?;

        let mut line = String::new();
        for _ in 0..h.pre_vertex_lines {
            next_line(&self.path, &mut rdr, &mut offset, &mut line)?;
        }

        let mut done: u64 = 0;
        while done < total {
            let n = ((total - done) as usize).min(batch_size);
            let mut batch = self.new_batch(n);
            for _ in 0..n {
                let line_start = offset;
                next_line(&self.path, &mut rdr, &mut offset, &mut line)?;
                let mut tokens = line.split_whitespace();

                let mut xyz = [0f64; 3];
                let mut rgb = [0u16; 3];
                let mut normal = [0f32; 3];
                let mut intensity = 0u16;
                let mut extras = vec![0f32; h.extra_names.len()];

                for (i, p) in h.elements[h.vertex].props.iter().enumerate() {
                    match p {
                        Property::Scalar { ty, .. } => {
                            let v = parse_token(tokens.next(), &self.path, line_start)?;
                            assign(
                                h.roles[i],
                                *ty,
                                v,
                                &mut xyz,
                                &mut rgb,
                                &mut intensity,
                                &mut normal,
                                &mut extras,
                            );
                        }
                        Property::List { .. } => {
                            let count = parse_token(tokens.next(), &self.path, line_start)?;
                            if !(0.0..=f64::from(u32::MAX)).contains(&count) {
                                return Err(bad(&self.path, line_start, "invalid PLY list count"));
                            }
                            for _ in 0..count as u64 {
                                parse_token(tokens.next(), &self.path, line_start)?;
                            }
                        }
                    }
                }

                push_point(&mut batch, xyz, rgb, intensity, normal, &extras);
            }
            f(batch)?;
            done += n as u64;
        }
        Ok(())
    }
}

impl PointSource for PlySource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }

    fn read_batches(
        &mut self,
        batch_size: usize,
        f: &mut dyn FnMut(PointBatch) -> Result<()>,
    ) -> Result<()> {
        let batch_size = batch_size.max(1);
        match self.header.format {
            PlyFormat::BinaryLe => self.read_binary(batch_size, f),
            PlyFormat::Ascii => self.read_ascii(batch_size, f),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn assign(
    role: Field,
    ty: ScalarType,
    v: f64,
    xyz: &mut [f64; 3],
    rgb: &mut [u16; 3],
    intensity: &mut u16,
    normal: &mut [f32; 3],
    extras: &mut [f32],
) {
    match role {
        Field::X => xyz[0] = v,
        Field::Y => xyz[1] = v,
        Field::Z => xyz[2] = v,
        Field::R => rgb[0] = to_u16(ty, v),
        Field::G => rgb[1] = to_u16(ty, v),
        Field::B => rgb[2] = to_u16(ty, v),
        Field::Intensity => *intensity = to_u16(ty, v),
        Field::Nx => normal[0] = v as f32,
        Field::Ny => normal[1] = v as f32,
        Field::Nz => normal[2] = v as f32,
        Field::Extra(k) => extras[k] = v as f32,
        Field::Skip => {}
    }
}

fn push_point(
    batch: &mut PointBatch,
    xyz: [f64; 3],
    rgb: [u16; 3],
    intensity: u16,
    normal: [f32; 3],
    extras: &[f32],
) {
    batch.xyz.push(xyz);
    if let Some(dst) = batch.rgb.as_mut() {
        dst.push(rgb);
    }
    if let Some(dst) = batch.intensity.as_mut() {
        dst.push(intensity);
    }
    if let Some(dst) = batch.normals.as_mut() {
        dst.push(normal);
    }
    for (k, (_, values)) in batch.extras.iter_mut().enumerate() {
        values.push(extras[k]);
    }
}

/// Fills `buf` as far as the reader allows and returns how many bytes landed.
/// Unlike `read_exact` this reports the short count, which is what the
/// truncation error needs.
fn read_up_to(rdr: &mut impl Read, buf: &mut [u8]) -> Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match rdr.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(Error::Io(e)),
        }
    }
    Ok(filled)
}

fn parse_token(token: Option<&str>, path: &Path, offset: u64) -> Result<f64> {
    let token = token.ok_or_else(|| bad(path, offset, "too few values on PLY vertex line"))?;
    token
        .parse::<f64>()
        .map_err(|_| bad(path, offset, format!("invalid PLY number '{token}'")))
}
```

- [x] **Step 6: Drop the temporary allow in the test file**

Delete the `#![allow(unused_imports)]` line added at the top of `crates/cirrus-core/tests/sources.rs` in Task 2 — every import is now used.

- [x] **Step 7: Run the tests to verify they pass**

Run: `cargo test -p cirrus-core --test sources ply_`
Expected: PASS — `ply_binary_round_trips_ten_thousand_points ... ok`, `ply_ascii_round_trips_ten_thousand_points ... ok`, `ply_maps_unknown_scalar_properties_to_extras ... ok`, `ply_truncated_binary_data_reports_the_file_length ... ok`, `ply_big_endian_is_rejected ... ok`; `test result: ok. 5 passed`.

- [x] **Step 8: Run the whole suite and clippy**

Run: `cargo test -p cirrus-core` then `cargo clippy -p cirrus-core --all-targets -- -D warnings`
Expected: every test green; clippy `Finished` with no warnings.

- [x] **Step 9: Commit**

```bash
git add crates/cirrus-core/src/source/ply.rs crates/cirrus-core/src/source/mod.rs crates/cirrus-core/tests/sources.rs
git commit -m "feat(source): add PLY point source

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Task 6: `open_source` extension dispatch

**Files:**
- Modify: `crates/cirrus-core/src/source/mod.rs`
- Test: unit test in `crates/cirrus-core/src/source/mod.rs`; integration test in `crates/cirrus-core/tests/sources.rs`

**Interfaces:**
- Consumes: `LasSource::open`, `E57Source::open`, `PlySource::open` from Tasks 3–5.
- Produces: `pub fn open_source(path: &std::path::Path) -> crate::Result<Box<dyn PointSource>>`.

- [x] **Step 1: Write the failing unit test**

Add to the `mod tests` block in `crates/cirrus-core/src/source/mod.rs`:

```rust
    #[test]
    fn open_source_rejects_an_unknown_extension() {
        let err = open_source(Path::new("foo.xyz")).expect_err("xyz is not a point format");
        match err {
            crate::Error::Source {
                file,
                offset,
                detail,
            } => {
                assert_eq!(file, PathBuf::from("foo.xyz"));
                assert_eq!(offset, 0);
                assert_eq!(detail, "unsupported extension");
            }
            other => panic!("expected Error::Source, got {other:?}"),
        }
    }

    #[test]
    fn open_source_rejects_a_missing_extension() {
        let err = open_source(Path::new("noext")).expect_err("no extension is not a point format");
        assert!(matches!(err, crate::Error::Source { .. }));
    }
```

- [x] **Step 2: Write the failing integration test**

Append to `crates/cirrus-core/tests/sources.rs`:

```rust
use cirrus_core::source::open_source;

#[test]
fn open_source_dispatches_on_the_file_extension() {
    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(128, 51, test_bbox());

    let las_path = dir.path().join("cloud.LAS"); // upper case: matching is case-insensitive
    write_las(&las_path, &pts);
    let laz_path = dir.path().join("cloud.laz");
    write_laz(&laz_path, &pts);
    let e57_path = dir.path().join("cloud.e57");
    write_e57(&e57_path, &pts, None);
    let ply_path = dir.path().join("cloud.ply");
    write_ply_binary(&ply_path, &pts);

    for path in [&las_path, &laz_path, &e57_path, &ply_path] {
        let mut src = open_source(path).unwrap_or_else(|e| panic!("open {path:?}: {e}"));
        assert_eq!(src.info().num_points, Some(128), "num_points for {path:?}");
        let (_, total) = drain(src.as_mut(), 64);
        assert_eq!(total, 128, "streamed points for {path:?}");
    }
}
```

- [x] **Step 3: Run both tests to verify they fail**

Run: `cargo test -p cirrus-core --lib source::tests::open_source` then `cargo test -p cirrus-core --test sources open_source_dispatches`
Expected: both FAIL to compile with `error[E0425]: cannot find function 'open_source' in this scope` and `error[E0432]: unresolved import 'cirrus_core::source::open_source'`.

- [x] **Step 4: Implement the dispatch**

In `crates/cirrus-core/src/source/mod.rs`, widen the `std::path` import that Task 1 left as `PathBuf` only:

```rust
use std::path::{Path, PathBuf};
```

and add this function after the `AttributeSet` impl:

```rust
/// Opens a point source by file extension, case-insensitively: `las`/`laz` ->
/// [`LasSource`], `e57` -> [`E57Source`], `ply` -> [`PlySource`].
pub fn open_source(path: &Path) -> crate::Result<Box<dyn PointSource>> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    match extension.as_str() {
        "las" | "laz" => Ok(Box::new(LasSource::open(path)?)),
        "e57" => Ok(Box::new(E57Source::open(path)?)),
        "ply" => Ok(Box::new(PlySource::open(path)?)),
        _ => Err(crate::Error::Source {
            file: path.to_path_buf(),
            offset: 0,
            detail: "unsupported extension".to_string(),
        }),
    }
}
```

`LasSource`, `E57Source` and `PlySource` are the `pub use self::…` re-exports at the top of this file, so no `self::` prefix is needed here.

- [x] **Step 5: Run both tests to verify they pass**

Run: `cargo test -p cirrus-core --lib source::tests::open_source` then `cargo test -p cirrus-core --test sources open_source_dispatches`
Expected: PASS — `open_source_rejects_an_unknown_extension ... ok`, `open_source_rejects_a_missing_extension ... ok`, `open_source_dispatches_on_the_file_extension ... ok`.

- [x] **Step 6: Run clippy**

Run: `cargo clippy -p cirrus-core --all-targets -- -D warnings`
Expected: `Finished` with no warnings.

- [x] **Step 7: Commit**

```bash
git add crates/cirrus-core/src/source/mod.rs crates/cirrus-core/tests/sources.rs
git commit -m "feat(source): add open_source dispatch

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Task 7: Cross-format attribute intersection with a captured warning

Spec §6 requires an integration test proving that "multi-file merge with mismatched attributes drops the attribute and logs a warning". This task writes real LAS, E57 and PLY fixtures, intersects their `SourceInfo`s, and asserts both the dropped flag and the warning text.

**Files:**
- Modify: `crates/cirrus-core/tests/sources.rs`

**Interfaces:**
- Consumes: `cirrus_core::source::{open_source, AttributeSet, SourceInfo}`; the `log` crate (a `[dependencies]` entry of the package, so integration tests link it).
- Produces: nothing — this is the last task.

- [x] **Step 1: Write the failing test**

Append to `crates/cirrus-core/tests/sources.rs`:

```rust
use cirrus_core::source::{AttributeSet, SourceInfo};
use std::sync::{Mutex, Once, OnceLock};

static CAPTURED: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
static LOGGER_INIT: Once = Once::new();

fn captured() -> &'static Mutex<Vec<String>> {
    CAPTURED.get_or_init(|| Mutex::new(Vec::new()))
}

struct CaptureLogger;

impl log::Log for CaptureLogger {
    fn enabled(&self, _metadata: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        captured()
            .lock()
            .expect("capture mutex")
            .push(record.args().to_string());
    }

    fn flush(&self) {}
}

/// `log` allows one logger per process, so install it exactly once.
fn install_capture_logger() {
    LOGGER_INIT.call_once(|| {
        log::set_boxed_logger(Box::new(CaptureLogger)).expect("install capture logger");
        log::set_max_level(log::LevelFilter::Warn);
    });
}

/// A PLY with position and intensity but no colour.
fn write_ply_without_colour(path: &std::path::Path, pts: &[TestPoint]) {
    let mut file = std::fs::File::create(path).expect("create ply");
    let header = format!(
        "ply\n\
         format binary_little_endian 1.0\n\
         element vertex {}\n\
         property double x\n\
         property double y\n\
         property double z\n\
         property ushort intensity\n\
         end_header\n",
        pts.len()
    );
    file.write_all(header.as_bytes()).expect("write header");
    for p in pts {
        for v in p.xyz {
            file.write_all(&v.to_le_bytes()).expect("write xyz");
        }
        file.write_all(&p.intensity.to_le_bytes())
            .expect("write intensity");
    }
}

#[test]
fn a_missing_attribute_is_dropped_across_formats_and_warned_about() {
    install_capture_logger();

    let dir = TempDir::new().expect("temp dir");
    let pts = random_cloud(256, 61, test_bbox());

    let las_path = dir.path().join("with_rgb.las");
    write_las(&las_path, &pts);
    let e57_path = dir.path().join("with_rgb.e57");
    write_e57(&e57_path, &pts, None);
    let ply_path = dir.path().join("without_rgb.ply");
    write_ply_without_colour(&ply_path, &pts);

    let infos: Vec<SourceInfo> = [&las_path, &e57_path, &ply_path]
        .into_iter()
        .map(|p| {
            open_source(p)
                .unwrap_or_else(|e| panic!("open {p:?}: {e}"))
                .info()
                .clone()
        })
        .collect();

    assert!(infos[0].has_rgb, "LAS format 2 carries colour");
    assert!(infos[1].has_rgb, "E57 fixture carries colour");
    assert!(!infos[2].has_rgb, "PLY fixture has no colour");
    assert!(infos.iter().all(|i| i.has_intensity));

    let set = AttributeSet::intersect(&infos);
    assert!(!set.rgb, "rgb must be dropped because the PLY lacks it");
    assert!(set.intensity, "intensity is present in all three files");
    assert!(!set.normals);
    assert!(set.extras.is_empty());

    // Tests in this binary share one global logger and run in parallel, so
    // match on the unique temp path rather than clearing the buffer.
    let needle = ply_path.display().to_string();
    let hits: Vec<String> = captured()
        .lock()
        .expect("capture mutex")
        .iter()
        .filter(|m| m.contains(&needle) && m.contains("rgb"))
        .cloned()
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "expected exactly one rgb warning naming the PLY file, got {hits:?}"
    );
}
```

- [x] **Step 2: Run the test to verify it fails**

Run: `cargo test -p cirrus-core --test sources a_missing_attribute_is_dropped`
Expected: FAIL to compile with `error[E0432]: unresolved import 'cirrus_core::source::AttributeSet'` if the import line is missing, otherwise FAIL at runtime with `assertion 'left == right' failed: expected exactly one rgb warning naming the PLY file, got []` when the warning does not name the file.

- [x] **Step 3: Confirm no production change is needed**

`AttributeSet::intersect` from Task 1 already warns through `keep_flag`, naming the first file that lacks the attribute. Because the PLY is the only file without colour, that is the PLY path. If the assertion fails, fix `keep_flag` — do not weaken the assertion.

- [x] **Step 4: Run the test to verify it passes**

Run: `cargo test -p cirrus-core --test sources a_missing_attribute_is_dropped`
Expected: PASS — `a_missing_attribute_is_dropped_across_formats_and_warned_about ... ok`; `test result: ok. 1 passed`.

- [x] **Step 5: Run the whole crate suite and clippy**

Run: `cargo test -p cirrus-core` then `cargo clippy -p cirrus-core --all-targets -- -D warnings`
Expected: all unit tests and all `tests/sources.rs` tests green (17 integration tests: 1 fixture smoke, 4 LAS/LAZ, 2 E57, 5 PLY, 1 dispatch, 1 attribute drop, plus the helpers' assertions); clippy `Finished` with no warnings.

- [x] **Step 6: Commit**

```bash
git add crates/cirrus-core/tests/sources.rs
git commit -m "test(source): assert cross-format attr drop

Co-Authored-By: Claude Fable 5.1 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_012jCETNwasCmaeLaCD466fc"
```

---

## Spec coverage for this plan

| Spec requirement | Where it is satisfied |
|---|---|
| §4.1 `PointSource` trait, `PointBatch` | Task 1 |
| §4.1 LAS/LAZ — header gives count and bbox | Task 3 (`LasSource::open` reads `number_of_points` and `bounds`; verified in `check_las_like`) |
| §4.1 E57 — per-scan pose applied, output global coords | Task 4 (`apply_pose(true)`; verified by `e57_applies_the_scan_pose_and_round_trips_attributes`) |
| §4.1 E57 — bbox from per-scan cartesian bounds | Task 4 (`posed_bounds`; verified by the `bbox.contains` loop) |
| §4.1 PLY — binary LE fast path, ASCII slow path, no bbox | Task 5 (`read_binary`, `read_ascii` + slow-path warning; `bbox: None` asserted in `check_ply`) |
| §4.1 attribute union, rgb u8 -> u16 x257 | Task 1 (`AttributeSet::intersect`), Tasks 4–5 (x257 in E57 and PLY 8-bit paths); LAS colour is already 16-bit |
| §4.1 missing attribute dropped cloud-wide with a warning, never zero-filled | Task 1 (`keep_flag`, `apply`), Task 7 (end-to-end assertion on the warning text) |
| §5 corrupt input -> `Error::Source { file, offset, detail }`, fail fast | Task 3 (point index as offset, documented), Task 5 (byte offset; truncation test asserts the exact offset), Tasks 4–6 (`Error::Source` on every reader/dispatch failure) |
| §5 warnings via `log`, never stdout | Every `log::warn!` call site; no `println!` anywhere in `src/source/` |
| §6 synthetic LAS, LAZ, E57, PLY fixtures generated inside tests | Task 2 (`tests/common/mod.rs`, no committed binaries) |
| §6 read back, compare xyz/rgb/intensity | Tasks 3–5 round-trip tests |
| §6 multi-file merge with mismatched attributes drops it and logs | Task 7 |

Cancellation (§4.6) is exercised here only for LAS (`las_callback_error_stops_reading_and_propagates`); the E57 and PLY readers propagate the callback's `Err` through the same `f(batch)?` shape, and the pipeline-level cancel token is plan 04's responsibility.
