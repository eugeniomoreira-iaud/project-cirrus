# cirrus-core Design: Out-of-Core Point Cloud Storage and Conversion

**Date:** 2026-09-03
**Status:** Implemented in round 01 (no plan file; code in `crates/cirrus-core`). Updated 2026-12-13.
**Sub-project:** 1 of 4 (cirrus-core → cirrus-render → cirrus-app → cirrus-ops/cirrus-py)

## 1. Context

Goal of the overall project: a CloudCompare alternative that handles multi-billion-point clouds on a laptop (16–32 GB RAM, RTX GPU, NVMe), with a Rust core, egui + wgpu UI, and Python bindings for extension.

Priorities in order: (A) smooth rendering of billions of points, (B) fast open and low RAM footprint, (C) fast processing ops. `cirrus-core` is the foundation for A and B: the on-disk multi-resolution octree, the reader that renderer and ops consume, and the converter that builds the octree from scanner and photogrammetry files.

Decisions already made:

- Rust core, Cargo workspace, one crate per sub-project.
- Multi-resolution octree on disk (Potree-style), each point stored exactly once.
- Potree 2.0 file format adopted as native v1 format.
- Input formats: LAS/LAZ, E57, PLY. Attributes: xyz, rgb, intensity; normals optional; extra scalars carried through.
- Target scale: > 2 billion points per dataset.

## 2. On-disk format

One directory per cloud, Potree 2.0 layout:

```
church.octree/
├── metadata.json     # bbox, offset (f64), scale, spacing, attribute schema, hierarchy params, source fingerprints
├── hierarchy.bin     # 22 bytes per node
└── octree.bin        # per-node contiguous point records, interleaved attributes
```

### 2.1 metadata.json

Potree 2.0 schema. Fields used by cirrus-core:

| Field | Meaning |
|---|---|
| `version` | `"2.0"` |
| `points` | total point count |
| `boundingBox.min/max` | cubic bbox in global f64 coordinates |
| `offset` | f64 × 3, subtracted from global coords before quantization |
| `scale` | f64 × 3, quantization step (default 0.001 m; finer if cube edge < 100 m) |
| `spacing` | root node sample spacing (default `cube_edge / 128`) |
| `hierarchy.firstChunkSize`, `hierarchy.stepSize` (5), `hierarchy.depth` | hierarchy chunking parameters |
| `encoding` | `"DEFAULT"` (uncompressed) in v1 |
| `attributes[]` | ordered list: `name`, `type`, `size`, `numElements`, `elementSize`, `min`, `max` |
| `sources[]` (extension) | per input file: path, size, mtime — used for cache validation |

`sources[]` is a cirrus-core extension; Potree ignores unknown fields.

### 2.2 hierarchy.bin

22 bytes per node, little-endian:

| Offset | Type | Field |
|---|---|---|
| 0 | u8 | type: 0 = normal, 1 = leaf, 2 = proxy |
| 1 | u8 | child mask (bit i = child i exists) |
| 2 | u32 | num_points |
| 6 | i64 | byte_offset into octree.bin (proxy: into hierarchy.bin) |
| 14 | i64 | byte_size |

Nodes are grouped in chunks of depth `stepSize`. A proxy node marks the root of a deeper chunk stored elsewhere in `hierarchy.bin`. Opening a cloud reads the first chunk only; deeper chunks load on demand.

### 2.3 octree.bin

Each node's points stored contiguously at `[byte_offset, byte_offset + byte_size)`. Records are interleaved in the attribute order listed in `metadata.json`.

Attribute encodings:

| Attribute | Storage | Notes |
|---|---|---|
| position | i32 × 3 | `(global - offset) / scale`, rounded |
| rgb | u16 × 3 | u8 sources scaled × 257 |
| intensity | u16 | |
| normal (optional) | f32 × 3 | |
| extras (optional) | f32 each | named scalar fields from source |

Missing attributes are absent from the schema, never zero-filled.

### 2.4 Sampling invariants

- Every point lives in exactly one node.
- Inner node at level `l` holds points passing a Poisson-disk-like grid test at spacing `spacing / 2^l`.
- Leaves hold the remainder after parents took their samples.
- Root bbox is a cube; children subdivide by halving each axis.

### 2.5 Cache policy

Converting `foo.laz` writes `foo.octree/` beside the source unless `-o` given. On open-by-source, cirrus-core reuses the existing octree if every entry in `sources[]` matches current file size and mtime; otherwise reconverts.

### 2.6 Rationale

Potree-compatible rather than a custom format because: PotreeConverter output tests the renderer (sub-project 2) before our converter is finished; Potree's web viewer opens our output for free; the format is proven at 10B+ points. Cost accepted: interleaved records need one deinterleave per node load (≤ 50k points, trivial). Columnar layout is a possible format v2 if profiling demands it. Brotli per-node compression deferred; NVMe read is cheaper than decode.

## 3. Reader API

### 3.1 Crate layout

```
cirrus-core/
  src/
    lib.rs
    error.rs
    format/     metadata.rs, hierarchy.rs, node.rs      # types + (de)serialization
    reader/     octree.rs, node_data.rs                 # open, traverse, read points
    source/     mod.rs (trait), las.rs, e57.rs, ply.rs  # input readers
    convert/    chunker.rs, indexer.rs, sampler.rs, writer.rs, progress.rs
  src/bin/cirrus-convert.rs
```

### 3.2 Public surface

```rust
pub struct Octree { /* metadata, hierarchy chunk cache (RwLock), memmap of octree.bin */ }

impl Octree {
    pub fn open(dir: &Path) -> Result<Self>;
    pub fn metadata(&self) -> &Metadata;
    pub fn root(&self) -> NodeId;
    pub fn node(&self, id: NodeId) -> &Node;          // bbox, level, num_points, child_mask, byte range
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId>;  // expands proxy chunk on demand
    pub fn read_node(&self, id: NodeId) -> Result<NodeData>;
    pub fn traverse(&self, visit: impl FnMut(&Node) -> Descend);       // DFS; Descend::{Yes, No}
}

pub struct NodeData {
    pub positions: Vec<[f32; 3]>,        // local: (i32 * scale), relative to metadata.offset
    pub rgb: Option<Vec<[u16; 3]>>,
    pub intensity: Option<Vec<u16>>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub extras: Vec<(String, Vec<f32>)>,
}
```

### 3.3 Properties

- `Octree` is `Send + Sync`; all reads take `&self`. Renderer loader threads and rayon ops share one handle.
- `octree.bin` is memory-mapped (`memmap2`). `read_node` touches only that node's byte range. The OS page cache is the only RAM cache in cirrus-core; VRAM/RAM caching policy belongs to the renderer.
- Positions are `f32` local plus `f64` offset in metadata. Consumers needing global coordinates add the offset in `f64`.
- `traverse` with `Descend` is the single primitive for LOD selection (descend if projected size > threshold), bbox queries (descend if bbox intersects), and full scans.
- No point-level random access. The node is the unit of I/O, matching disk and GPU granularity.

Out of scope for v1: in-place editing of an octree. Segment-and-save (sub-project 3) writes a new cloud through the converter path.

## 4. Converter pipeline

Input: one or more files (LAS/LAZ, E57, PLY) merged into one octree. Four passes, RAM bounded, parallel where I/O allows.

### 4.1 Source abstraction

```rust
pub trait PointSource: Send {
    fn info(&self) -> SourceInfo;   // point count (if known), bbox (if known), attribute schema
    fn read_batches(&mut self, batch_size: usize, f: &mut dyn FnMut(PointBatch)) -> Result<()>;
}

pub struct PointBatch {
    pub xyz: Vec<[f64; 3]>,
    pub rgb: Option<Vec<[u16; 3]>>,
    pub intensity: Option<Vec<u16>>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub extras: Vec<(String, Vec<f32>)>,
}
```

| Format | Crate | Notes |
|---|---|---|
| LAS/LAZ | `las` with `laz` feature | header gives count and bbox |
| E57 | `e57` | per-scan pose applied, output global coords; bbox from per-scan cartesian bounds |
| PLY | own reader | `binary_little_endian` fast path (Metashape, RealityCapture default); ASCII slow path; no bbox in header |

Attribute union across files: rgb u8 → u16 (× 257). If an attribute is missing in any input file, the attribute is dropped from the whole cloud with a logged warning. No silent zero-fill.

### 4.2 Pass 1 — bounds

Read headers. Scan the file if the header has no bbox (PLY). Cube the union bbox (equal edges, centered). `spacing = cube_edge / 128` unless `--spacing` given. `scale = 0.001` m, finer if cube edge < 100 m.

### 4.3 Pass 2 — chunking

Stream all sources concurrently (one thread per file under a rayon scope). Choose grid level `L` such that `8^L` cells at average fill give ≤ ~10M points per chunk. Each batch is binned into cells and appended to `tmp/chunks/r<cell>.bin` as quantized records in final layout. Per-cell buffered writers flush at 4 MB. Empty cells are never created, so sparse TLS datasets stay compact. RAM ≈ writer buffers + in-flight batches.

### 4.4 Pass 3 — indexing

`rayon::par_iter` over chunks, concurrency capped by memory budget (`--memory`, default 60% of physical RAM, estimating 32 B per point in flight). Per chunk:

1. Load chunk into memory.
2. Build local octree top-down: any node with more than `max_leaf_points` (10 000) splits into 8 children. Counting-sort based, in place.
3. Sample bottom-up: for each inner node, keep points from children that pass a 128³ occupancy-grid test at `spacing / 2^level` (first come wins). Kept points move to the parent; no duplicates. Leaves keep the remainder.
4. Serialize node records and send to a single writer thread over a channel; the writer appends to `octree.bin` and returns `(byte_offset, byte_size)`. Hierarchy entries are kept in memory.

### 4.5 Pass 4 — merge and finalize

Chunk roots are nodes at level `L`. Sample upward `L → 0` with the same rule, single-threaded (small). Write `hierarchy.bin` with proxy chunking (`stepSize = 5`), then `metadata.json` with attributes, spacing, and source fingerprints. Delete `tmp/`. Rename `out.octree.partial/` to `out.octree/` atomically.

### 4.6 Progress and cancellation

`ConvertProgress` callback reports pass, points done / total, and ETA. The CLI renders a progress bar; the app (sub-project 3) reuses the same callback. A cancel token (`Arc<AtomicBool>`) is checked per batch and per chunk; cancellation returns `Error::Cancelled` and leaves the partial directory.

### 4.7 CLI

```
cirrus-convert <input>... -o <out.octree> [--spacing <m>] [--memory <size>] [--threads <n>] [--force]
```

`--force` deletes a stale `.partial` directory or existing output.

### 4.8 Performance targets

8-core laptop, NVMe: ≥ 3M points/s for LAS, ≥ 1.5M points/s for LAZ (decode-bound). 2B points in roughly 10–20 minutes.

## 5. Error handling

Single `cirrus_core::Error` enum via `thiserror`:

| Variant | When |
|---|---|
| `Io` | filesystem failure, wraps `std::io::Error` |
| `Format { path, detail }` | malformed octree directory or file |
| `Source { file, offset, detail }` | malformed input point or header |
| `Attr { name, detail }` | attribute schema conflict |
| `Cancelled` | cancel token set |
| `OutOfMemory` | memory budget cannot fit a single chunk |

Rules:

- Corrupt input fails fast with file and byte offset. No silent skipping of points.
- Conversion writes only to `out.octree.partial/`. A failed run never leaves a half-valid `.octree`.
- Warnings (dropped attribute, PLY ASCII slow path) go through the `log` crate, never stdout.

## 6. Testing

**Unit**

- `hierarchy.bin` encode/decode round-trip, including proxy chunks.
- `metadata.json` serde round-trip.
- Quantize/dequantize precision at UTM-scale coordinates with 0.001 m scale.
- Sampler keeps exactly one copy of each point.
- `child_mask` consistent with actual children.

**Property-based (proptest)** — random clouds of 1k–1M points, convert, then assert:

- total point count preserved;
- every point in exactly one node;
- every point inside its node's bbox;
- inner-node points pairwise ≥ 0.9 × level spacing apart;
- `traverse` visits every node exactly once.

**Integration**

- Synthetic LAS, LAZ, E57, PLY fixtures generated inside tests (no large binaries committed). Convert each, read back, compare xyz/rgb/intensity bit-exact within quantization.
- Multi-file merge with mismatched attributes drops the attribute and logs a warning.

**Compatibility**

- One small public dataset (~1M points) converted by PotreeConverter 2.0, fetched by script and gitignored. Our reader opens it; total and per-node point counts match.
- Our output opens in the Potree web viewer. Manual check, procedure documented in `docs/`.

**Benchmarks (criterion)**

- Convert 10M synthetic points.
- `read_node` throughput.
- Hierarchy chunk expansion.

Results recorded in `BENCH.md`; regression gate added once numbers stabilize.

## 7. Definition of done

1. `cirrus-convert` converts a 2B-point multi-file input on a 32 GB laptop without running out of memory.
2. Reader opens the result in under 50 ms; `read_node` of a 50k-point node takes under 2 ms from page cache.
3. All tests green; `cargo clippy -D warnings` clean.
4. Potree compatibility fixture passes in both directions.

## 8. Out of scope for this sub-project

- Rendering, GPU upload, VRAM caching (cirrus-render).
- UI, tools, multi-cloud scene (cirrus-app).
- Processing ops, Python bindings (cirrus-ops, cirrus-py).
- Brotli compression, columnar format v2, in-place octree editing, resumable conversion.