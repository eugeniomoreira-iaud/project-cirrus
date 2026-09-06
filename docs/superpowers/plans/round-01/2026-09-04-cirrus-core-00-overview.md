# cirrus-core Implementation Overview (shared contract for plans 01–04)

> **For agentic workers:** This file is the shared contract. Every plan 01–04 assumes it. Read it fully before executing any plan. Plans use superpowers:subagent-driven-development or superpowers:executing-plans.

**Spec:** `docs/superpowers/specs/round-01/2026-09-03-cirrus-core-design.md`

**Goal:** Implement `cirrus-core`: Potree 2.0 octree format types, memory-mapped reader, input sources (LAS/LAZ, E57, PLY), and the 4-pass out-of-core converter plus `cirrus-convert` CLI.

## Plans and execution order

| Plan | File | Depends on | Deliverable |
|---|---|---|---|
| 01 | `2026-09-04-cirrus-core-01-format-reader.md` | — | Cargo workspace, `Error`, `format/` types + (de)serialization, `RecordLayout`, `Quantizer`, `Octree` reader, PotreeConverter compat test (read direction), read benches |
| 02 | `2026-09-04-cirrus-core-02-sources.md` | 01 | `PointSource` trait, `PointBatch`, LAS/LAZ, E57, PLY readers, attribute intersection, synthetic fixture writers in `tests/common/` |
| 03 | `2026-09-04-cirrus-core-03-indexer.md` | 01 | In-memory chunk indexer + sampler (`convert/indexer.rs`, `convert/sampler.rs`), proptest invariants |
| 04 | `2026-09-04-cirrus-core-04-pipeline-cli.md` | 01, 02, 03 | Bounds pass, chunker, parallel indexing driver + writer thread, merge/finalize, progress/cancel, cache policy, `cirrus-convert` CLI, integration tests, convert bench, Potree viewer doc |

02 and 03 are independent; run them in parallel after 01.

## Global constraints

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

## Pinned dependencies (`crates/cirrus-core/Cargo.toml`)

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

Benches (plan 01 adds `[[bench]]` entries with `harness = false`).

## Crate layout (final)

```
crates/cirrus-core/
  Cargo.toml
  benches/read_node.rs  benches/hierarchy.rs  benches/convert.rs
  src/lib.rs
  src/error.rs
  src/format/mod.rs  metadata.rs  hierarchy.rs  node.rs  layout.rs
  src/reader/mod.rs  octree.rs  node_data.rs
  src/source/mod.rs  las.rs  e57.rs  ply.rs
  src/convert/mod.rs  bounds.rs  chunker.rs  indexer.rs  sampler.rs  writer.rs  merge.rs  progress.rs  cache.rs
  src/bin/cirrus-convert.rs
  tests/common/mod.rs          # synthetic fixture writers (LAS/LAZ/E57/PLY) + random cloud generator
  tests/format_roundtrip.rs    tests/reader.rs  tests/potree_compat.rs
  tests/sources.rs  tests/indexer_props.rs  tests/convert_roundtrip.rs  tests/convert_merge.rs  tests/convert_props.rs
scripts/fetch-potree-fixture.ps1  scripts/fetch-potree-fixture.sh
docs/potree-compat.md
BENCH.md
```

`lib.rs` re-exports: `pub use error::{Error, Result}; pub mod format; pub mod reader; pub mod source; pub mod convert; pub use reader::{Octree, NodeData, Descend}; pub use format::node::{Node, NodeId, Aabb};`

## Potree 2.0 format facts (verified against PotreeConverter `indexer.cpp` and Potree `OctreeLoader.js`)

### metadata.json — exact key set PotreeConverter writes

```json
{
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
    { "name": "position",  "description": "", "size": 12, "numElements": 3, "elementSize": 4, "type": "int32",
      "min": [500000.0, 4000000.0, 100.0], "max": [500200.0, 4000200.0, 300.0], "scale": [1,1,1], "offset": [0,0,0] },
    { "name": "rgb",       "description": "", "size": 6,  "numElements": 3, "elementSize": 2, "type": "uint16",
      "min": [0,0,0], "max": [65535,65535,65535], "scale": [1,1,1], "offset": [0,0,0] },
    { "name": "intensity", "description": "", "size": 2,  "numElements": 1, "elementSize": 2, "type": "uint16",
      "min": [0], "max": [65535], "scale": [1], "offset": [0] }
  ],
  "sources": [ { "path": "C:/data/church.laz", "size": 123456789, "mtime": 1756900000 } ]
}
```

- `type` strings: `int8 int16 int32 int64 uint8 uint16 uint32 uint64 float double undefined`.
- Attribute `scale`/`offset`/`histogram` are optional on read (PotreeConverter emits them; we emit `scale`/`offset` as 1/0 and omit `histogram`).
- `sources` is our extension (omit when empty). `mtime` = seconds since Unix epoch. `path` = absolute path with forward slashes.
- Position `min/max` are global f64 bbox of actual points (tight), while `boundingBox` is the cubic root bbox.
- Potree viewer decides 8-bit vs 16-bit RGB from the `rgb` attribute `max` → converter MUST track real min/max per attribute.

### hierarchy.bin

- 22-byte little-endian records: `u8 type (0 normal, 1 leaf, 2 proxy)`, `u8 child_mask`, `u32 num_points`, `i64 byte_offset`, `i64 byte_size`.
- **Chunking rule (PotreeConverter):** a chunk rooted at node `R` (level `r`) contains all nodes with level in `[r, r + stepSize]`, sorted breadth-first (by level, then by name lexicographically = child index order). Nodes at exactly level `r + stepSize` are written as **type 2 proxy** whose `byte_offset/byte_size` point at that node's own chunk inside `hierarchy.bin` (offset relative to file start). Proxies still carry their true `child_mask` and `num_points`. Leaves at level `r + stepSize` are proxies too (their chunk has one record).
- First chunk starts at offset 0 with the root, `firstChunkSize = nodes_in_first_chunk * 22`. `hierarchy.depth` = max node level.
- **Decoding a chunk (Potree `parseHierarchy`):** `nodes[0] = chunk root`; for `i` in order: apply record `i` to `nodes[i]`; if record type == 2 → do not enqueue children; else for `child_index` in 0..8 where `child_mask & (1<<child_index)`, append child to `nodes` (so children of a node are contiguous, in index order). When a proxy is expanded, the first record of its chunk is the node itself with real `byte_offset/byte_size` into `octree.bin`.
- Root at open = proxy at `(0, firstChunkSize)`.

### Child index / bbox (Potree `createChildAABB`)

`child_index = (x_bit << 2) | (y_bit << 1) | z_bit`, where bit set = upper half on that axis. Node name = `"r"` + child indices as digits (`"r0"`, `"r07"`, …).

### octree.bin

Per node contiguous records at `[byte_offset, byte_offset + byte_size)`, `byte_size = num_points * record_size`. Records are attributes interleaved in schema order. `position` is `i32×3`: `global = q * scale + offset`.

## Shared Rust interfaces (exact — later plans consume these)

### `error.rs`

```rust
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed octree at {path}: {detail}")]
    Format { path: PathBuf, detail: String },
    #[error("malformed input {file} at byte {offset}: {detail}")]
    Source { file: PathBuf, offset: u64, detail: String },   // LAS/LAZ: offset = point index (crate exposes no byte offset); E57/PLY: byte offset
    #[error("attribute '{name}': {detail}")]
    Attr { name: String, detail: String },
    #[error("cancelled")]
    Cancelled,
    #[error("out of memory: chunk needs {needed} bytes, budget is {budget} bytes")]
    OutOfMemory { needed: u64, budget: u64 },
}

pub type Result<T> = std::result::Result<T, Error>;
```

### `format/metadata.rs`

```rust
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    pub version: String,                 // "2.0"
    #[serde(default)] pub name: String,
    #[serde(default)] pub description: String,
    pub points: u64,
    #[serde(default)] pub projection: String,
    pub hierarchy: HierarchyInfo,
    pub offset: [f64; 3],
    pub scale: [f64; 3],
    pub spacing: f64,
    pub bounding_box: BoundingBox,
    pub encoding: String,                // "DEFAULT"
    pub attributes: Vec<Attribute>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceFingerprint>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyInfo { pub first_chunk_size: u64, pub step_size: u32, pub depth: u32 }

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BoundingBox { pub min: [f64; 3], pub max: [f64; 3] }

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttributeType { Int8, Int16, Int32, Int64, Uint8, Uint16, Uint32, Uint64, Float, Double, Undefined }
impl AttributeType { pub fn element_size(self) -> u32 { /* 1,2,4,8,1,2,4,8,4,8,1 */ } }

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attribute {
    pub name: String,
    #[serde(default)] pub description: String,
    pub size: u32,
    pub num_elements: u32,
    pub element_size: u32,
    #[serde(rename = "type")] pub attr_type: AttributeType,
    #[serde(default)] pub min: Vec<f64>,
    #[serde(default)] pub max: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub scale: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub offset: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub histogram: Vec<i64>,
}
impl Attribute {
    /// Standard attribute; size = num_elements * element_size; min/max empty (converter fills them); scale = 1s, offset = 0s.
    pub fn new(name: &str, attr_type: AttributeType, num_elements: u32) -> Self;
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SourceFingerprint { pub path: String, pub size: u64, pub mtime: i64 }
impl SourceFingerprint {
    pub fn of(path: &std::path::Path) -> crate::Result<Self>;   // canonicalize, forward slashes, size, mtime secs
    pub fn matches_disk(&self) -> bool;                         // false if file missing or size/mtime differ
}

impl Metadata {
    pub fn read(path: &std::path::Path) -> crate::Result<Self>;   // path = .../metadata.json; Error::Format on bad JSON
    pub fn write(&self, path: &std::path::Path) -> crate::Result<()>; // pretty JSON
    pub fn cube_edge(&self) -> f64;                                // bounding_box.max[0] - min[0]
    pub fn level_spacing(&self, level: u32) -> f64;                // spacing / 2^level
}

/// Quantization between global f64 and stored i32.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quantizer { pub offset: [f64; 3], pub scale: [f64; 3] }
impl Quantizer {
    pub fn from_metadata(m: &Metadata) -> Self;
    pub fn quantize(&self, p: [f64; 3]) -> [i32; 3];          // ((p - offset) / scale).round() as i32
    pub fn dequantize_local(&self, q: [i32; 3]) -> [f32; 3]; // (q as f64 * scale) as f32
    pub fn dequantize_global(&self, q: [i32; 3]) -> [f64; 3];// q as f64 * scale + offset
}
```

### `format/layout.rs`

```rust
/// Byte layout of one interleaved point record, derived from the attribute schema.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordLayout {
    pub record_size: usize,
    pub position: usize,                 // byte offset of int32×3 position (required attribute "position")
    pub rgb: Option<usize>,              // "rgb" uint16×3
    pub intensity: Option<usize>,        // "intensity" uint16
    pub normal: Option<usize>,           // "normal" float×3
    pub extras: Vec<(String, usize)>,    // any other attribute with type float, numElements 1
}
impl RecordLayout {
    /// Error::Attr if "position" missing or not int32×3; unknown attributes with other types are skipped (stride still counted).
    pub fn from_attributes(attrs: &[Attribute]) -> crate::Result<Self>;
    /// Builds the schema our converter writes: position, then rgb, intensity, normal, extras (in that order, only those enabled).
    pub fn standard_attributes(rgb: bool, intensity: bool, normals: bool, extras: &[String]) -> Vec<Attribute>;
    pub fn position_of(&self, record: &[u8]) -> [i32; 3];
    /// Appends one record to `out`. `extras.len()` must equal `self.extras.len()`.
    pub fn write_record(&self, out: &mut Vec<u8>, pos: [i32; 3], rgb: Option<[u16; 3]>, intensity: Option<u16>, normal: Option<[f32; 3]>, extras: &[f32]);
}
```

### `format/hierarchy.rs`

```rust
pub const NODE_RECORD_SIZE: usize = 22;

// NodeType is DEFINED in format/node.rs (Node needs it) and re-exported here: `pub use super::node::NodeType;`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType { Normal = 0, Leaf = 1, Proxy = 2 }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeRecord { pub node_type: NodeType, pub child_mask: u8, pub num_points: u32, pub byte_offset: i64, pub byte_size: i64 }
impl NodeRecord {
    pub fn encode(&self) -> [u8; NODE_RECORD_SIZE];
    pub fn decode(bytes: &[u8; NODE_RECORD_SIZE]) -> crate::Result<Self>;  // Error::Format if type > 2
}
/// Splits a chunk buffer into records. Error::Format if len % 22 != 0.
pub fn decode_chunk(bytes: &[u8]) -> crate::Result<Vec<NodeRecord>>;

/// Converter-side in-memory tree used to emit hierarchy.bin.
#[derive(Debug, Clone, Default)]
pub struct TreeNode {
    pub num_points: u32,
    pub byte_offset: i64,
    pub byte_size: i64,
    pub children: [Option<Box<TreeNode>>; 8],
}
impl TreeNode {
    pub fn child_mask(&self) -> u8;
    pub fn is_leaf(&self) -> bool;
    pub fn depth(&self) -> u32;      // 0 for a single node
    pub fn count_nodes(&self) -> usize;
}

pub struct EncodedHierarchy { pub bytes: Vec<u8>, pub first_chunk_size: u64, pub depth: u32 }
/// Implements the PotreeConverter chunking rule described in the overview.
pub fn encode_hierarchy(root: &TreeNode, step_size: u32) -> EncodedHierarchy;
```

### `format/node.rs`

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb { pub min: [f64; 3], pub max: [f64; 3] }
impl Aabb {
    pub fn new(min: [f64; 3], max: [f64; 3]) -> Self;
    pub fn size(&self) -> [f64; 3];
    pub fn center(&self) -> [f64; 3];
    pub fn contains(&self, p: [f64; 3]) -> bool;       // min <= p <= max on all axes
    pub fn child(&self, index: u8) -> Aabb;             // Potree bit order: bit2=x, bit1=y, bit0=z
    pub fn child_index_of(&self, p: [f64; 3]) -> u8;    // which child contains p (p >= center → upper bit)
    pub fn union(&self, other: &Aabb) -> Aabb;
    pub fn cubed(&self) -> Aabb;                        // equal edges = max extent, centered on original center
}

/// Snapshot of one node; cheap to copy. Obtained from `Octree::node`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub level: u32,
    pub child_index: u8,          // 0 for root
    pub bbox: Aabb,               // global f64
    pub num_points: u32,
    pub child_mask: u8,
    pub node_type: NodeType,      // Proxy until expanded by `Octree::children`
    pub byte_offset: i64,
    pub byte_size: i64,
}
```

### `reader/`

```rust
pub enum Descend { Yes, No }

pub struct Octree { /* metadata, layout, quantizer, hierarchy file handle (Mutex<File>), RwLock<Vec<NodeSlot>>, Mmap of octree.bin */ }
impl Octree {
    pub fn open(dir: &std::path::Path) -> crate::Result<Self>;   // reads metadata.json, first hierarchy chunk, mmaps octree.bin
    pub fn metadata(&self) -> &Metadata;
    pub fn layout(&self) -> &RecordLayout;
    pub fn quantizer(&self) -> &Quantizer;
    pub fn root(&self) -> NodeId;                                 // NodeId(0)
    pub fn node(&self, id: NodeId) -> Node;                       // by value (RwLock inside)
    pub fn node_name(&self, id: NodeId) -> String;                // "r", "r0", "r07" — walks parents
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId>;   // expands proxy chunk on demand
    pub fn read_node(&self, id: NodeId) -> crate::Result<NodeData>;
    pub fn traverse(&self, visit: impl FnMut(&Node) -> Descend); // DFS from root, pre-order, children in index order
    pub fn node_count_loaded(&self) -> usize;
}
// Octree: Send + Sync (assert with a static test).

pub struct NodeData {
    pub positions: Vec<[f32; 3]>,        // local: q * scale, relative to metadata.offset
    pub rgb: Option<Vec<[u16; 3]>>,
    pub intensity: Option<Vec<u16>>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub extras: Vec<(String, Vec<f32>)>,
}
impl NodeData {
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn decode(bytes: &[u8], layout: &RecordLayout, quantizer: &Quantizer) -> NodeData;  // deinterleave
}
```

Internal storage for `Octree`: `nodes: RwLock<Vec<NodeSlot>>` where `NodeSlot { node: Node, first_child: u32 }` (children of one node are contiguous, k-th set bit of `child_mask` → `first_child + k`). `children()` copies `first_child` and `child_mask` under a read lock (after expanding under a write lock if `node_type == Proxy`) and returns an iterator over the computed ids, so no lock is held by the iterator. Expanding a proxy: read `[byte_offset, byte_offset+byte_size)` from `hierarchy.bin`, decode records, apply record 0 to the proxy node itself (type, byte range), then breadth-first append children as described in the format facts.

### `source/mod.rs`

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct SourceInfo {
    pub path: std::path::PathBuf,
    pub num_points: Option<u64>,     // LAS header count; E57 sum of scan records; PLY vertex count
    pub bbox: Option<Aabb>,          // LAS header bounds; E57 union of posed scan bounds (None if any scan lacks bounds); PLY None
    pub has_rgb: bool,
    pub has_intensity: bool,
    pub has_normals: bool,
    pub extras: Vec<String>,         // extra scalar names, source order
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PointBatch {
    pub xyz: Vec<[f64; 3]>,              // global coordinates
    pub rgb: Option<Vec<[u16; 3]>>,      // u8 sources scaled ×257
    pub intensity: Option<Vec<u16>>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub extras: Vec<(String, Vec<f32>)>,
}
impl PointBatch { pub fn len(&self) -> usize; pub fn is_empty(&self) -> bool; }

pub trait PointSource: Send {
    fn info(&self) -> &SourceInfo;
    /// Calls `f` with batches of at most `batch_size` points until end of file. `f` returning Err stops early (used for cancellation).
    fn read_batches(&mut self, batch_size: usize, f: &mut dyn FnMut(PointBatch) -> crate::Result<()>) -> crate::Result<()>;
}

/// Dispatch on extension (case-insensitive): las, laz → LasSource; e57 → E57Source; ply → PlySource. Else Error::Source.
pub fn open_source(path: &std::path::Path) -> crate::Result<Box<dyn PointSource>>;

/// Attributes present in every source. Logs `warn!` for each attribute dropped, naming the file that lacks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributeSet { pub rgb: bool, pub intensity: bool, pub normals: bool, pub extras: Vec<String> }
impl AttributeSet {
    pub fn intersect(infos: &[SourceInfo]) -> AttributeSet;
    pub fn to_attributes(&self) -> Vec<Attribute>;   // RecordLayout::standard_attributes(self.rgb, self.intensity, self.normals, &self.extras)
    /// Drops from `batch` anything not in the set (so chunker never sees a missing attribute).
    pub fn apply(&self, batch: &mut PointBatch);
}
```

Notes on crate APIs (verified in registry sources):
- `las` 0.11: `las::Reader::from_path`, `reader.header().number_of_points() -> u64`, `header.bounds() -> Bounds { min: Vector<f64>, max: Vector<f64> }`, `header.point_format().has_color` (public **field**), `header.point_format().extra_bytes: u16`, `reader.read_points(n) -> Result<PointData>`, `PointData::points() -> impl Iterator<Item = Result<Point>>`, `Point { x, y, z: f64, intensity: u16, color: Option<Color{red,green,blue: u16}>, extra_bytes: Vec<u8>, .. }`. **`las::Reader` is not `Send`**: `LasSource` stores only `SourceInfo` and opens the `Reader` inside `read_batches`. Writer for fixtures: `Builder::from((1, 4))`, `builder.point_format = Format::new(2)?`, `builder.point_format.is_compressed = true` for LAZ, `builder.transforms` for scale/offset, `Writer::from_path(path, header)`, `write_point`, `close`. Extra-bytes VLR (`user_id == "LASF_Spec"`, `record_id == 4`) is NOT parsed by the crate — plan 02 parses it (192 bytes per descriptor).
- `e57` 0.11: `E57Reader::from_file`, `reader.pointclouds() -> Vec<PointCloud>` with `records: u64`, `cartesian_bounds: Option<CartesianBounds{x_min..z_max: Option<f64>}>`, `transform: Option<Transform{rotation: Quaternion{w,x,y,z}, translation: Translation{x,y,z}}>`, `has_color()`, `has_intensity()`; `reader.pointcloud_simple(&pc)?` yields `Result<Point>` with `cartesian: CartesianCoordinate::{Valid{x,y,z}, Direction{..}, Invalid}`, `color: Option<Color{red,green,blue: f32 in 0..1}>`, `intensity: Option<f32 in 0..1>`. Setters: `apply_pose(true)` (default), `intensity_to_color(false)`, `normalize_color(true)`, `normalize_intensity(true)`. Writer: `E57Writer::from_file(path, guid)`, `add_pointcloud(guid, prototype: Vec<Record>)` with `Record::CARTESIAN_X_F64` etc., `Record::COLOR_RED_U8`…, `Record::INTENSITY_U16`, `pcw.set_transform(Some(Transform{..}))`, `pcw.add_point(vec![RecordValue::Double(x), .., RecordValue::Integer(r), .., RecordValue::Integer(i)])`, `pcw.finalize()`, `writer.finalize()`.
- `memmap2` 0.9: `unsafe { memmap2::Mmap::map(&file)? }`.
- `sysinfo` 0.36: `sysinfo::System::new_all().total_memory()` → bytes.

### `convert/` (plans 03 and 04)

```rust
// convert/sampler.rs (plan 03)
pub const GRID_SIZE: usize = 128;
/// 128³ occupancy bitset reused across nodes.
pub struct OccupancyGrid { bits: Vec<u64> }
impl OccupancyGrid {
    pub fn new() -> Self;
    pub fn clear(&mut self);
    /// Returns true (and marks) if the cell for `local_pos` inside `bbox` was empty. Cell edge = node edge / 128 = level spacing.
    pub fn try_occupy(&mut self, bbox: &Aabb, local_pos: [f64; 3]) -> bool;
}

// convert/indexer.rs (plan 03)
#[derive(Debug, Clone, Copy)]
pub struct IndexParams { pub max_leaf_points: usize /* 10_000 */, pub max_level: u32 /* 24: split guard */ }
impl Default for IndexParams { .. }

#[derive(Debug)]   // no Default: Aabb has none
pub struct ChunkNode {
    pub level: u32,
    pub bbox: Aabb,                     // LOCAL coordinates (relative to metadata.offset), cube
    pub records: Vec<u8>,               // interleaved records, layout.record_size each
    pub children: [Option<Box<ChunkNode>>; 8],
}
impl ChunkNode {
    pub fn num_points(&self, layout: &RecordLayout) -> u32;
    pub fn is_leaf(&self) -> bool;
    pub fn for_each(&self, f: &mut dyn FnMut(&ChunkNode));   // pre-order
}
/// Builds the local octree for one chunk: splits nodes > max_leaf_points top-down (counting sort by child index),
/// then samples bottom-up with `OccupancyGrid` (first come wins; kept points MOVE to parent).
pub fn index_chunk(records: Vec<u8>, bbox: Aabb, level: u32, layout: &RecordLayout, quantizer: &Quantizer, params: IndexParams) -> ChunkNode;
/// Same bottom-up sampling step for one parent whose children already hold their final sample sets. Used by pass 4.
pub fn sample_children_into(parent: &mut ChunkNode, layout: &RecordLayout, quantizer: &Quantizer, grid: &mut OccupancyGrid);

// convert/progress.rs (plan 04)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass { Bounds, Chunking, Indexing, Finalize }
#[derive(Debug, Clone, Copy)]
pub struct Progress { pub pass: Pass, pub done: u64, pub total: u64, pub eta: Option<std::time::Duration> }
pub type ProgressFn<'a> = &'a (dyn Fn(Progress) + Sync);
pub type CancelToken = std::sync::Arc<std::sync::atomic::AtomicBool>;

// convert/mod.rs (plan 04)
#[derive(Debug, Clone)]
pub struct ConvertOptions {
    pub inputs: Vec<std::path::PathBuf>,
    pub output: std::path::PathBuf,          // ".../name.octree"
    pub spacing: Option<f64>,
    pub memory_budget: Option<u64>,          // bytes; default 60% of physical RAM
    pub threads: Option<usize>,
    pub force: bool,
}
#[derive(Debug, Clone)]
pub struct ConvertReport { pub points: u64, pub nodes: u64, pub depth: u32, pub output: std::path::PathBuf }
pub fn convert(opts: &ConvertOptions, progress: ProgressFn, cancel: &CancelToken) -> crate::Result<ConvertReport>;

// convert/cache.rs (plan 04)
pub fn octree_path_for(source: &std::path::Path) -> std::path::PathBuf;   // foo.laz → foo.octree (same dir)
pub fn cache_is_valid(octree_dir: &std::path::Path) -> bool;               // metadata.sources non-empty and all matches_disk()
pub fn open_or_convert(source: &std::path::Path, opts: Option<ConvertOptions>, progress: ProgressFn, cancel: &CancelToken) -> crate::Result<Octree>;
```

## Converter numeric rules (shared)

- Cube bbox: union of source bboxes, then `cubed()`. `offset = cube.min`. `scale = if edge < 100.0 { 0.0001 } else { 0.001 }` on all three axes. `spacing = edge / 128` unless `--spacing`.
- Chunk grid level `L`: smallest `L` with `total_points / 8^L <= 10_000_000`, clamped to `0..=5`. Cell name for cell `(cx, cy, cz)` at level `L`: `"r"` + for `i in 0..L`: digit `((cx >> (L-1-i)) & 1) << 2 | ((cy >> (L-1-i)) & 1) << 1 | ((cz >> (L-1-i)) & 1)`. Chunk file: `<out>.octree.partial/tmp/chunks/<name>.bin`.
- Level spacing `spacing / 2^level`; a node's 128³ grid cell edge equals its level spacing exactly.
- Memory estimate per chunk in flight: `32 bytes × points`. Budget default `0.6 × total_memory`. A chunk whose estimate exceeds the budget → `Error::OutOfMemory`.
- Chunk root nodes (level `L`) keep their records in memory after pass 3; pass 4 samples them upward `L → 0`, then writes levels `0..=L` to `octree.bin`.
- Point ordering inside a node is arbitrary. Tests compare as multisets (sort by quantized position).

## Test fixture strategy

- `tests/common/mod.rs` (plan 02) provides: `random_cloud(n, seed, bbox) -> Vec<TestPoint>`, `write_las(path, &pts)`, `write_laz(path, &pts)`, `write_e57(path, &pts, pose)`, `write_ply_binary(path, &pts)`, `write_ply_ascii(path, &pts)`. `TestPoint { xyz: [f64;3], rgb: [u16;3], intensity: u16 }`.
- Potree compat (plan 01): `scripts/fetch-potree-fixture.{ps1,sh}` downloads `https://raw.githubusercontent.com/potree/potree/develop/pointclouds/lion_takanawa.copc.laz` (2.7 MB) and `https://github.com/potree/PotreeConverter/releases/download/2.1.3/PotreeConverter_2.1.3_x64_windows.zip` (Linux: `2.1.2` `_x64_linux.zip`) into `tests/fixtures/external/`, unzips, runs `PotreeConverter lion_takanawa.copc.laz -o tests/fixtures/external/lion.octree`. Test `tests/potree_compat.rs` is `#[ignore]` and run with `cargo test --test potree_compat -- --ignored` after the script.
