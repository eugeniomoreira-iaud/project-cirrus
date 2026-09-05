//! Converter passes.
//!
//! Plan 03 lands the in-memory indexer and sampler; plan 04 adds bounds,
//! chunker, writer, merge, progress and cache modules alongside them.

pub(crate) mod bounds;
pub mod cache;
pub(crate) mod chunker;
pub mod indexer;
pub(crate) mod merge;
pub mod progress;
pub mod sampler;
pub(crate) mod writer;

#[cfg(test)]
pub(crate) mod test_support;

pub use chunker::choose_chunk_level;
pub use indexer::{index_chunk, sample_children_into, ChunkNode, IndexParams};
pub use progress::{CancelToken, Pass, Progress, ProgressFn};
pub use sampler::OccupancyGrid;

use crate::convert::bounds::{choose_scale, choose_spacing, compute_bounds_with_batch_size};
use crate::convert::chunker::{chunk_sources, ChunkLimits, ChunkResult};
use crate::convert::merge::{
    build_upper_tree_with_grid, estimate_upper_tree_memory_with_grid, fill_ranges, finalize,
    graft_chunk_trees, sum_points, write_upper_tree,
};
use crate::convert::progress::{check_cancel, ProgressTracker};
use crate::convert::sampler::GridConfig;
use crate::convert::writer::OctreeWriter;
use crate::convert::writer::{write_node, WriteJob, WRITER_BUFFER_CAPACITY};
use crate::format::hierarchy::TreeNode;
use crate::format::layout::RecordLayout;
use crate::format::metadata::{BoundingBox, HierarchyInfo, Metadata, Quantizer, SourceFingerprint};
use crate::format::node::Aabb;
use crate::source::{open_source, AttributeSet, PointSource, SourceInfo};
use crate::{Error, Result};
use rayon::prelude::*;
use std::collections::HashMap;
use std::io::Read;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex};

/// Byte-range sentinel used until the writer map is applied in pass 4.
pub(crate) const UNSET: i64 = i64::MIN;

#[cfg(test)]
const OCCUPANCY_GRID_BYTES: u64 = (sampler::GRID_SIZE as u64).pow(3) / 8;

pub(crate) fn skeleton_node(num_points: u32) -> TreeNode {
    TreeNode {
        num_points,
        byte_offset: UNSET,
        byte_size: UNSET,
        children: Default::default(),
    }
}

/// Returns a node's local bbox by walking its octree-name digits.
pub(crate) fn node_bbox(cube_local: &Aabb, name: &str) -> Result<Aabb> {
    let mut bbox = *cube_local;
    for digit in name.chars().skip(1) {
        let child = digit
            .to_digit(10)
            .filter(|value| *value < 8)
            .ok_or_else(|| Error::Format {
                path: PathBuf::from(name),
                detail: format!("invalid node name digit '{digit}'"),
            })?;
        bbox = bbox.child(child as u8);
    }
    Ok(bbox)
}

#[derive(Debug, Default)]
struct MemoryState {
    used: u64,
    active: usize,
}

/// Admission gate for active chunk work and pass-3 data retained for pass 4.
#[derive(Debug)]
pub(crate) struct MemoryGate {
    budget: u64,
    state: Mutex<MemoryState>,
    cv: Condvar,
}

impl MemoryGate {
    pub fn new(budget: u64) -> Self {
        MemoryGate {
            budget,
            state: Mutex::new(MemoryState::default()),
            cv: Condvar::new(),
        }
    }

    /// Waits while active reservations can still release enough memory.
    /// Returns immediately once retained data makes the request impossible.
    pub fn acquire(&self, bytes: u64) -> Result<()> {
        if bytes > self.budget {
            return Err(Error::OutOfMemory {
                needed: bytes,
                budget: self.budget,
            });
        }

        let mut state = self.state.lock().unwrap();
        loop {
            let needed = state.used.saturating_add(bytes);
            if needed <= self.budget {
                state.used = needed;
                state.active += 1;
                return Ok(());
            }
            if state.active == 0 {
                return Err(Error::OutOfMemory {
                    needed,
                    budget: self.budget,
                });
            }
            state = self.cv.wait(state).unwrap();
        }
    }

    pub fn release(&self, bytes: u64) {
        let mut state = self.state.lock().unwrap();
        debug_assert!(state.active > 0);
        debug_assert!(state.used >= bytes);
        state.used = state.used.saturating_sub(bytes);
        state.active = state.active.saturating_sub(1);
        drop(state);
        self.cv.notify_all();
    }

    fn retain_permanently(&self, bytes: u64) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let needed = state.used.saturating_add(bytes);
        if needed > self.budget {
            return Err(Error::OutOfMemory {
                needed,
                budget: self.budget,
            });
        }
        state.used = needed;
        Ok(())
    }

    fn replace_active(&self, reserved: u64, retained: u64) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        debug_assert!(state.active > 0);
        debug_assert!(state.used >= reserved);
        state.used = state.used.saturating_sub(reserved).saturating_add(retained);
        state.active = state.active.saturating_sub(1);
        let result = if state.used > self.budget {
            Err(Error::OutOfMemory {
                needed: state.used,
                budget: self.budget,
            })
        } else {
            Ok(())
        };
        drop(state);
        self.cv.notify_all();
        result
    }

    fn acquire_reservation(self: &Arc<Self>, bytes: u64) -> Result<MemoryReservation> {
        self.acquire(bytes)?;
        Ok(MemoryReservation {
            gate: self.clone(),
            bytes,
            active: true,
        })
    }
}

/// Releases active bytes on every error and during unwinding.
struct MemoryReservation {
    gate: Arc<MemoryGate>,
    bytes: u64,
    active: bool,
}

impl MemoryReservation {
    fn retain(mut self, bytes: u64) -> Result<()> {
        let result = self.gate.replace_active(self.bytes, bytes);
        self.active = false;
        result
    }
}

impl Drop for MemoryReservation {
    fn drop(&mut self) {
        if self.active {
            self.gate.release(self.bytes);
        }
    }
}

/// Pass-3 output. Root record allocations remain live until pass 4.
#[derive(Debug)]
pub(crate) struct ChunkTrees {
    pub skeletons: HashMap<String, TreeNode>,
    pub roots: HashMap<String, ChunkNode>,
    /// Conservative bytes still live after pass 3, including the writer buffer,
    /// writer-map estimate, roots, skeletons, and map-growth headroom.
    pub retained_bytes: u64,
}

#[derive(Debug, Default, Clone, Copy)]
struct WriterUsage {
    entries: u64,
    name_capacity: u64,
}

impl WriterUsage {
    fn add(&mut self, name_capacity: usize) {
        self.entries = self.entries.saturating_add(1);
        self.name_capacity = self.name_capacity.saturating_add(name_capacity as u64);
    }
}

#[derive(Default)]
struct Pass3Output {
    skeletons: HashMap<String, TreeNode>,
    roots: HashMap<String, ChunkNode>,
    writer_usage: WriterUsage,
    root_record_capacity: u64,
    skeleton_heap_bytes: u64,
    key_capacity: u64,
    retained_bytes: u64,
}

impl Pass3Output {
    fn retained_bytes(&self) -> u64 {
        let mut bytes = hash_map_bytes(&self.skeletons).saturating_add(hash_map_bytes(&self.roots));
        bytes = bytes
            .saturating_add(self.key_capacity)
            .saturating_add(self.root_record_capacity)
            .saturating_add(self.skeleton_heap_bytes);

        let writer_entry_bytes = (size_of::<String>() + size_of::<(i64, i64)>() + 1) as u64;
        bytes
            .saturating_add(
                hash_map_bucket_bound(self.writer_usage.entries)
                    .saturating_mul(writer_entry_bytes)
                    .saturating_mul(3),
            )
            .saturating_add(self.writer_usage.name_capacity)
    }

    fn add_writer_usage(&mut self, usage: WriterUsage) {
        self.writer_usage.entries = self.writer_usage.entries.saturating_add(usage.entries);
        self.writer_usage.name_capacity = self
            .writer_usage
            .name_capacity
            .saturating_add(usage.name_capacity);
    }

    fn insert_chunk(
        &mut self,
        name: &str,
        skeleton: TreeNode,
        root: ChunkNode,
        writer_usage: WriterUsage,
    ) -> u64 {
        self.add_writer_usage(writer_usage);
        self.root_record_capacity = self
            .root_record_capacity
            .saturating_add(root.records.capacity() as u64);
        self.skeleton_heap_bytes = self.skeleton_heap_bytes.saturating_add(
            (skeleton.count_nodes() as u64)
                .saturating_sub(1)
                .saturating_mul(size_of::<TreeNode>() as u64),
        );
        let skeleton_name = name.to_string();
        let root_name = name.to_string();
        self.key_capacity = self
            .key_capacity
            .saturating_add(skeleton_name.capacity() as u64)
            .saturating_add(root_name.capacity() as u64);
        self.skeletons.insert(skeleton_name, skeleton);
        self.roots.insert(root_name, root);
        self.retained_delta()
    }

    fn retained_delta(&mut self) -> u64 {
        let current = self.retained_bytes();
        let delta = current.saturating_sub(self.retained_bytes);
        self.retained_bytes = current;
        delta
    }
}

fn hash_map_bytes<K, V>(map: &HashMap<K, V>) -> u64 {
    // Three current tables stay charged. This persistent headroom covers the
    // old table plus a doubled replacement during hashbrown growth.
    hash_map_bucket_bound_from_capacity(map.capacity() as u64)
        .saturating_mul((size_of::<K>() + size_of::<V>() + 1) as u64)
        .saturating_mul(3)
}

fn hash_map_bucket_bound_from_capacity(capacity: u64) -> u64 {
    if capacity == 0 {
        return 0;
    }
    capacity
        .saturating_add(1)
        .max(4)
        .checked_next_power_of_two()
        .unwrap_or(u64::MAX)
}

fn hash_map_bucket_bound(entries: u64) -> u64 {
    if entries == 0 {
        return 0;
    }
    let buckets_needed = entries.saturating_mul(8).saturating_add(6) / 7;
    buckets_needed
        .max(4)
        .checked_next_power_of_two()
        .unwrap_or(u64::MAX)
}

fn max_chunk_nodes(points: u64, level: u32) -> u64 {
    let params = IndexParams::default();
    if points <= params.max_leaf_points as u64 {
        return 1;
    }
    let remaining_levels = params.max_level.saturating_sub(level) as u64;
    let point_visits = points.saturating_mul(remaining_levels);
    let denominator = params.max_leaf_points as u64 + 1;
    let inner_nodes = point_visits.saturating_add(denominator - 1) / denominator;
    1u64.saturating_add(inner_nodes.saturating_mul(8))
}

/// Conservative peak for one chunk, excluding the separately charged writer
/// buffer. It scales with the actual record stride and only this chunk's bytes.
#[cfg(test)]
fn estimate_chunk_memory(points: usize, file_bytes: usize, level: u32) -> u64 {
    estimate_chunk_memory_with_grid(points, file_bytes, level, OCCUPANCY_GRID_BYTES)
}

fn estimate_chunk_memory_with_grid(
    points: usize,
    file_bytes: usize,
    level: u32,
    occupancy_grid_bytes: u64,
) -> u64 {
    let params = IndexParams::default();
    let remaining_levels = params.max_level.saturating_sub(level) as u64;
    let raw = file_bytes as u64;

    // Split peaks at source + scatter + one child byte per point. Sampling can
    // retain source-sized `rest` capacities at every level while parent and
    // `kept` vectors grow. Two record copies per remaining level plus five
    // chunk-sized buffers conservatively cover those live capacities.
    let record_vectors = raw.saturating_mul(
        remaining_levels
            .saturating_add(1)
            .saturating_mul(2)
            .saturating_add(5),
    );
    let scratch = points as u64;
    let nodes = max_chunk_nodes(points as u64, level);
    let structures = nodes.saturating_mul((size_of::<ChunkNode>() + size_of::<TreeNode>()) as u64);
    let max_name = params.max_level as u64 + 1;
    let writer_entry_bytes = (size_of::<String>() + size_of::<(i64, i64)>() + 1) as u64;
    let writer_and_names = hash_map_bucket_bound(nodes)
        .saturating_mul(writer_entry_bytes)
        .saturating_mul(2)
        .saturating_add(nodes.saturating_mul(max_name));
    let output_maps = 4u64.saturating_mul(
        (size_of::<String>()
            + size_of::<TreeNode>()
            + size_of::<String>()
            + size_of::<ChunkNode>()
            + 2) as u64,
    );

    record_vectors
        .saturating_add(scratch)
        .saturating_add(occupancy_grid_bytes)
        .saturating_add(structures)
        .saturating_add(writer_and_names)
        .saturating_add(output_maps)
}

fn chunk_metadata_bytes(chunks: &ChunkResult) -> u64 {
    let cell_storage =
        (chunks.cells.capacity() as u64)
            .saturating_mul(size_of::<(usize, String, PathBuf, u64)>() as u64);
    let names_and_paths = chunks.cells.iter().fold(0u64, |bytes, cell| {
        bytes
            .saturating_add(cell.1.capacity() as u64)
            .saturating_add((cell.2.as_os_str().len() as u64).saturating_mul(2))
    });
    let borrowed_worklist = (chunks.cells.len() as u64)
        .saturating_mul(size_of::<&(usize, String, PathBuf, u64)>() as u64)
        .saturating_mul(2);
    cell_storage
        .saturating_add(names_and_paths)
        .saturating_add(borrowed_worklist)
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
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
    index_chunks_with_grid(
        chunks,
        cube_local,
        layout,
        quantizer,
        GridConfig::default(),
        tx,
        budget,
        progress,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
fn index_chunks_with_grid(
    chunks: &ChunkResult,
    cube_local: &Aabb,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    grid_config: GridConfig,
    tx: &SyncSender<WriteJob>,
    budget: u64,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<ChunkTrees> {
    check_cancel(cancel)?;
    if layout.record_size == 0 {
        return Err(Error::Format {
            path: PathBuf::from("tmp/chunks"),
            detail: "chunk record stride is zero".to_string(),
        });
    }

    let total = chunks
        .cells
        .iter()
        .fold(0u64, |sum, cell| sum.saturating_add(cell.3));
    let tracker = ProgressTracker::new(Pass::Indexing, total.max(1));
    let gate = Arc::new(MemoryGate::new(budget));
    gate.retain_permanently(WRITER_BUFFER_CAPACITY as u64)?;
    gate.retain_permanently(chunk_metadata_bytes(chunks))?;
    let mut cells: Vec<_> = chunks.cells.iter().collect();
    cells.sort_unstable_by_key(|cell| std::cmp::Reverse(cell.3));
    let output = Mutex::new(Pass3Output::default());

    cells.par_iter().try_for_each(|cell| -> Result<()> {
        let (_cell, name, path, points) = *cell;
        check_cancel(cancel)?;
        let file_bytes = validate_chunk_file(path, *points, layout.record_size)?;
        let points_usize = usize::try_from(*points).map_err(|_| Error::Format {
            path: path.clone(),
            detail: format!("chunk point count {points} does not fit usize"),
        })?;
        let need = estimate_chunk_memory_with_grid(
            points_usize,
            file_bytes,
            chunks.level,
            grid_config.bytes(),
        );
        let reservation = gate.acquire_reservation(need)?;
        check_cancel(cancel)?;

        let mut writer_usage = WriterUsage::default();
        let indexed = index_one_chunk(
            name,
            path,
            file_bytes,
            cube_local,
            chunks.level,
            layout,
            quantizer,
            grid_config,
            tx,
            &mut writer_usage,
        );

        match indexed {
            Ok((skeleton, root)) => {
                let delta = {
                    let mut output = output.lock().unwrap();
                    output.insert_chunk(name, skeleton, root, writer_usage)
                };
                reservation.retain(delta)?;
                std::fs::remove_file(path)?;
            }
            Err(error) => {
                let delta = retain_writer_usage(&output, writer_usage);
                reservation.retain(delta)?;
                return Err(error);
            }
        }

        tracker.add(*points, progress);
        check_cancel(cancel)?;
        Ok(())
    })?;

    let output = output.into_inner().unwrap();
    Ok(ChunkTrees {
        skeletons: output.skeletons,
        roots: output.roots,
        retained_bytes: output
            .retained_bytes
            .saturating_add(WRITER_BUFFER_CAPACITY as u64),
    })
}

fn retain_writer_usage(output: &Mutex<Pass3Output>, usage: WriterUsage) -> u64 {
    let mut output = output.lock().unwrap();
    output.add_writer_usage(usage);
    output.retained_delta()
}

fn validate_chunk_file(path: &Path, points: u64, record_size: usize) -> Result<usize> {
    let expected = points
        .checked_mul(record_size as u64)
        .ok_or_else(|| Error::Format {
            path: path.to_path_buf(),
            detail: format!("chunk byte count overflows: {points} records x {record_size} bytes"),
        })?;
    let actual = std::fs::metadata(path)?.len();
    if actual != expected {
        return Err(Error::Format {
            path: path.to_path_buf(),
            detail: format!(
                "chunk has {actual} bytes; expected {expected} for {points} records x {record_size} bytes"
            ),
        });
    }
    usize::try_from(expected).map_err(|_| Error::Format {
        path: path.to_path_buf(),
        detail: format!("chunk byte count {expected} does not fit usize"),
    })
}

#[allow(clippy::too_many_arguments)]
fn index_one_chunk(
    name: &str,
    path: &Path,
    file_bytes: usize,
    cube_local: &Aabb,
    level: u32,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    grid_config: GridConfig,
    tx: &SyncSender<WriteJob>,
    writer_usage: &mut WriterUsage,
) -> Result<(TreeNode, ChunkNode)> {
    let records = read_chunk_exact(path, file_bytes)?;
    let bbox = node_bbox(cube_local, name)?;
    let mut node = indexer::index_chunk_with_grid(
        records,
        bbox,
        level,
        layout,
        quantizer,
        IndexParams::default(),
        grid_config,
    );

    let mut skeleton = skeleton_node(0);
    let mut node_name = String::from(name);
    for index in 0..8 {
        if let Some(child) = node.children[index].as_mut() {
            node_name.push((b'0' + index as u8) as char);
            skeleton.children[index] = Some(Box::new(emit_subtree(
                child,
                &mut node_name,
                layout,
                tx,
                writer_usage,
            )?));
            node_name.pop();
        }
    }

    let root = ChunkNode {
        level: node.level,
        bbox: node.bbox,
        records: std::mem::take(&mut node.records),
        children: Default::default(),
    };
    Ok((skeleton, root))
}

fn read_chunk_exact(path: &Path, expected: usize) -> Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    // Boxed-slice round trip gives the input vector an exact, observable
    // capacity instead of relying on `read_to_end` growth behavior.
    let mut records = vec![0u8; expected].into_boxed_slice().into_vec();
    file.read_exact(&mut records)
        .map_err(|error| Error::Format {
            path: path.to_path_buf(),
            detail: format!("chunk changed while reading: {error}"),
        })?;
    let mut extra = [0u8; 1];
    if file.read(&mut extra)? != 0 {
        return Err(Error::Format {
            path: path.to_path_buf(),
            detail: format!("chunk grew beyond expected {expected} bytes while reading"),
        });
    }
    debug_assert_eq!(records.capacity(), expected);
    Ok(records)
}

fn emit_subtree(
    node: &mut ChunkNode,
    name: &mut String,
    layout: &RecordLayout,
    tx: &SyncSender<WriteJob>,
    writer_usage: &mut WriterUsage,
) -> Result<TreeNode> {
    let num_points = node.num_points(layout);
    let bytes = std::mem::take(&mut node.records);
    let write_name = name.clone();
    let name_capacity = write_name.capacity();
    write_node(tx, write_name, bytes)?;
    writer_usage.add(name_capacity);

    let mut tree = skeleton_node(num_points);
    for index in 0..8 {
        if let Some(child) = node.children[index].as_mut() {
            name.push((b'0' + index as u8) as char);
            tree.children[index] = Some(Box::new(emit_subtree(
                child,
                name,
                layout,
                tx,
                writer_usage,
            )?));
            name.pop();
        }
    }
    Ok(tree)
}

/// Hierarchy chunking depth written to `hierarchy.bin`.
const STEP_SIZE: u32 = 5;

/// Inputs and resource limits for one conversion.
#[derive(Debug, Clone)]
pub struct ConvertOptions {
    pub inputs: Vec<PathBuf>,
    pub output: PathBuf,
    pub spacing: Option<f64>,
    pub memory_budget: Option<u64>,
    pub threads: Option<usize>,
    pub force: bool,
}

/// Summary of a published octree.
#[derive(Debug, Clone)]
pub struct ConvertReport {
    pub points: u64,
    pub nodes: u64,
    pub depth: u32,
    pub output: PathBuf,
}

fn partial_dir_of(output: &Path) -> PathBuf {
    let mut path = output.as_os_str().to_os_string();
    path.push(".partial");
    PathBuf::from(path)
}

fn default_memory_budget() -> u64 {
    let system = sysinfo::System::new_all();
    ((system.total_memory() as f64) * 0.6) as u64
}

fn option_error(path: &Path, detail: impl Into<String>) -> Error {
    Error::Format {
        path: path.to_path_buf(),
        detail: detail.into(),
    }
}

fn resolved_path(path: &Path) -> std::io::Result<PathBuf> {
    if path.exists() {
        return std::fs::canonicalize(path);
    }
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = std::fs::canonicalize(parent)?;
    match path.file_name() {
        Some(name) => Ok(parent.join(name)),
        None => Ok(parent),
    }
}

fn paths_overlap(first: &Path, second: &Path) -> bool {
    first.starts_with(second) || second.starts_with(first)
}

fn validate_options(opts: &ConvertOptions) -> Result<(PathBuf, u64)> {
    if opts.inputs.is_empty() {
        return Err(Error::Source {
            file: PathBuf::new(),
            offset: 0,
            detail: "no input files given".to_string(),
        });
    }
    if opts.output.extension().and_then(|value| value.to_str()) != Some("octree") {
        return Err(option_error(
            &opts.output,
            "output path must end with .octree",
        ));
    }
    if matches!(opts.threads, Some(0)) {
        return Err(option_error(
            &opts.output,
            "thread count must be greater than zero",
        ));
    }
    if let Some(spacing) = opts.spacing {
        if !spacing.is_finite() || spacing <= 0.0 {
            return Err(option_error(
                &opts.output,
                "spacing must be finite and greater than zero",
            ));
        }
    }
    let budget = opts.memory_budget.unwrap_or_else(default_memory_budget);
    if budget == 0 {
        return Err(Error::OutOfMemory { needed: 1, budget });
    }

    let output = resolved_path(&opts.output)?;
    let partial = resolved_path(&partial_dir_of(&opts.output))?;
    if paths_overlap(&output, &partial) {
        return Err(option_error(
            &opts.output,
            "output and partial paths resolve to overlapping locations",
        ));
    }
    for input in &opts.inputs {
        if !input.is_file() {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("input file not found: {}", input.display()),
            )));
        }
        let input = std::fs::canonicalize(input)?;
        if input.starts_with(&output) || input.starts_with(&partial) {
            return Err(option_error(
                &opts.output,
                format!("input {} is inside converter output", input.display()),
            ));
        }
    }
    Ok((partial, budget))
}

fn chunk_limits(
    budget: u64,
    source_count: usize,
    infos: &[SourceInfo],
    layout: &RecordLayout,
) -> ChunkLimits {
    let mut limits = ChunkLimits::default();
    let per_source = budget / source_count.max(1) as u64;
    let half = per_source / 2;
    limits.buffer_bytes = limits
        .buffer_bytes
        .min(usize::try_from(half).unwrap_or(usize::MAX))
        .max(layout.record_size);

    // PointBatch owns global f64 xyz plus every attribute decoded by its source;
    // AttributeSet::apply drops non-intersection attributes only afterward.
    // Reader decoder buffers, compression state, Rayon stacks, allocator
    // bookkeeping, file objects, and OS buffers are outside this model.
    let normalized_point_bytes = infos
        .iter()
        .map(|info| {
            24u64
                .saturating_add(if info.has_rgb { 6 } else { 0 })
                .saturating_add(if info.has_intensity { 2 } else { 0 })
                .saturating_add(if info.has_normals { 12 } else { 0 })
                .saturating_add((info.extras.len() as u64).saturating_mul(4))
        })
        .max()
        .unwrap_or(24);
    let batch_points = half / normalized_point_bytes.max(1);
    limits.batch_size = limits
        .batch_size
        .min(usize::try_from(batch_points).unwrap_or(usize::MAX))
        .max(1);
    limits
}

fn prepare_output(opts: &ConvertOptions, partial: &Path) -> Result<PathBuf> {
    if partial.exists() || opts.output.exists() {
        if !opts.force {
            let existing = if opts.output.exists() {
                &opts.output
            } else {
                partial
            };
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!(
                    "{} already exists (pass --force to replace it)",
                    existing.display()
                ),
            )));
        }
        remove_existing(partial)?;
    }
    let chunks_dir = partial.join("tmp").join("chunks");
    std::fs::create_dir_all(&chunks_dir)?;
    Ok(chunks_dir)
}

fn remove_existing(path: &Path) -> Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

/// Converts one or more supported point files into a Potree 2.0 octree.
///
/// Once conversion creates `<output>.partial`, every error leaves it in place.
/// Publication is the final rename.
pub fn convert(
    opts: &ConvertOptions,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<ConvertReport> {
    let (partial, budget) = validate_options(opts)?;
    let mut builder = rayon::ThreadPoolBuilder::new();
    if let Some(threads) = opts.threads {
        builder = builder.num_threads(threads);
    }
    let pool = builder
        .build()
        .map_err(|error| Error::Io(std::io::Error::other(error)))?;
    pool.install(|| convert_in_pool(opts, &partial, budget, progress, cancel))
}

fn convert_in_pool(
    opts: &ConvertOptions,
    partial: &Path,
    budget: u64,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<ConvertReport> {
    let chunks_dir = prepare_output(opts, partial)?;
    check_cancel(cancel)?;
    let mut sources: Vec<Box<dyn PointSource>> = opts
        .inputs
        .iter()
        .map(|path| open_source(path))
        .collect::<Result<Vec<_>>>()?;
    let infos: Vec<SourceInfo> = sources.iter().map(|source| source.info().clone()).collect();
    let attrs = AttributeSet::intersect(&infos);
    let mut attributes = attrs.to_attributes();
    let layout = RecordLayout::from_attributes(&attributes)?;

    let limits = chunk_limits(budget, sources.len(), &infos, &layout);
    let bounds = compute_bounds_with_batch_size(&mut sources, limits.batch_size, progress, cancel)?;
    check_cancel(cancel)?;
    let edge = bounds.cube.size()[0];
    if !edge.is_finite() || edge < 0.0 {
        return Err(option_error(
            &opts.output,
            "input bounds do not form a finite cube",
        ));
    }
    let quantizer = Quantizer {
        offset: bounds.cube.min,
        scale: choose_scale(edge),
    };
    for axis in 0..3 {
        let span = (bounds.tight.max[axis] - quantizer.offset[axis]) / quantizer.scale[axis];
        if !span.is_finite() || span.round() > i32::MAX as f64 {
            return Err(option_error(
                &opts.output,
                format!("position range on axis {axis} does not fit i32 quantization"),
            ));
        }
    }
    let spacing = choose_spacing(edge, opts.spacing);
    let grid_config = if edge == 0.0 && opts.spacing.is_none() {
        GridConfig::default()
    } else {
        GridConfig::for_spacing(edge, spacing, budget)?
    };
    let minimum = (WRITER_BUFFER_CAPACITY as u64).saturating_add(grid_config.bytes());
    if minimum > budget {
        return Err(Error::OutOfMemory {
            needed: minimum,
            budget,
        });
    }
    let fingerprints = opts
        .inputs
        .iter()
        .map(|path| SourceFingerprint::of(path))
        .collect::<Result<Vec<_>>>()?;

    let cube_local = Aabb::new([0.0; 3], [edge; 3]);
    let level = choose_chunk_level(bounds.total_points);
    let chunks = chunk_sources(
        sources,
        &attrs,
        &layout,
        &quantizer,
        &bounds.cube,
        bounds.total_points,
        level,
        limits,
        &chunks_dir,
        progress,
        cancel,
    )?;
    check_cancel(cancel)?;

    let writer = OctreeWriter::new(partial)?;
    let tx = writer.sender();
    let pipeline = (|| -> Result<(TreeNode, HashMap<String, TreeNode>)> {
        let trees = index_chunks_with_grid(
            &chunks,
            &cube_local,
            &layout,
            &quantizer,
            grid_config,
            &tx,
            budget,
            progress,
            cancel,
        )?;
        check_cancel(cancel)?;
        let merge_bytes =
            estimate_upper_tree_memory_with_grid(&trees.roots, level, grid_config.bytes());
        let needed = trees.retained_bytes.saturating_add(merge_bytes);
        if needed > budget {
            return Err(Error::OutOfMemory { needed, budget });
        }
        let upper = build_upper_tree_with_grid(
            &cube_local,
            level,
            trees.roots,
            &layout,
            &quantizer,
            grid_config,
        );
        let tree = write_upper_tree(upper, &layout, &tx)?;
        check_cancel(cancel)?;
        Ok((tree, trees.skeletons))
    })();
    drop(tx);
    let writer_result = writer.finish();
    let (mut tree, skeletons) = match pipeline {
        Ok(value) => value,
        Err(error) => {
            let _ = writer_result;
            return Err(error);
        }
    };
    let ranges = writer_result?;
    graft_chunk_trees(&mut tree, skeletons)?;
    fill_ranges(&mut tree, &ranges)?;

    chunks.stats.apply_to(&mut attributes);
    let points = sum_points(&tree);
    if points != chunks.observed_points {
        return Err(option_error(
            &opts.output,
            format!(
                "hierarchy contains {points} points but chunking streamed {}",
                chunks.observed_points
            ),
        ));
    }
    let nodes = tree.count_nodes() as u64;
    let depth = tree.depth();
    let name = opts
        .output
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("cloud")
        .to_string();
    let metadata = Metadata {
        version: "2.0".to_string(),
        name,
        description: String::new(),
        points: 0,
        projection: String::new(),
        hierarchy: HierarchyInfo {
            first_chunk_size: 0,
            step_size: STEP_SIZE,
            depth: 0,
        },
        offset: quantizer.offset,
        scale: quantizer.scale,
        spacing,
        bounding_box: BoundingBox {
            min: bounds.cube.min,
            max: bounds.cube.max,
        },
        encoding: "DEFAULT".to_string(),
        attributes,
        sources: fingerprints,
    };

    check_cancel(cancel)?;
    ProgressTracker::new(Pass::Finalize, 1).add(1, progress);
    check_cancel(cancel)?;
    finalize(
        partial,
        &opts.output,
        metadata,
        &tree,
        STEP_SIZE,
        opts.force,
    )?;
    Ok(ConvertReport {
        points,
        nodes,
        depth,
        output: opts.output.clone(),
    })
}

#[cfg(test)]
mod pass3_tests {
    use super::*;
    use crate::convert::chunker::{chunk_sources, AttrStats, ChunkLimits, ChunkResult};
    use crate::convert::progress::Progress;

    use crate::convert::test_support::{random_points, MemSource};
    use crate::convert::writer::{OctreeWriter, WRITER_BUFFER_CAPACITY};
    use crate::format::hierarchy::TreeNode;
    use crate::format::layout::RecordLayout;
    use crate::format::metadata::Quantizer;
    use crate::format::node::Aabb;
    use crate::source::{AttributeSet, PointSource};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    #[test]
    fn output_and_partial_paths_must_not_contain_each_other() {
        let output = Path::new("root/cloud.octree");
        let nested = output.join("staging");
        let sibling = Path::new("root/cloud.octree.partial");

        assert!(paths_overlap(output, &nested));
        assert!(paths_overlap(&nested, output));
        assert!(paths_overlap(output, output));
        assert!(!paths_overlap(output, sibling));
    }

    fn noop(_progress: Progress) {}

    struct Fixture {
        _dir: tempfile::TempDir,
        chunks: ChunkResult,
        layout: RecordLayout,
        quantizer: Quantizer,
        cube_local: Aabb,
        out: PathBuf,
    }

    fn chunked(n: usize, level: u32) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("tmp/chunks");
        std::fs::create_dir_all(&tmp).unwrap();
        let attrs = AttributeSet {
            rgb: true,
            intensity: true,
            normals: false,
            extras: Vec::new(),
        };
        let attributes = attrs.to_attributes();
        let layout = RecordLayout::from_attributes(&attributes).unwrap();
        let cube = Aabb::new([0.0, 0.0, 0.0], [200.0, 200.0, 200.0]);
        let quantizer = Quantizer {
            offset: cube.min,
            scale: [0.001, 0.001, 0.001],
        };
        let points = random_points(n, 11, Aabb::new([0.5, 0.5, 0.5], [199.5, 199.5, 199.5]));
        let sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("a.las", &points, 16_384, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let chunks = chunk_sources(
            sources,
            &attrs,
            &layout,
            &quantizer,
            &cube,
            n as u64,
            level,
            ChunkLimits::default(),
            &tmp,
            &noop,
            &cancel,
        )
        .unwrap();
        let out = dir.path().to_path_buf();
        Fixture {
            _dir: dir,
            chunks,
            layout,
            quantizer,
            cube_local: cube,
            out,
        }
    }

    fn manual_chunk(points: usize, record_size: usize) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("tmp/chunks");
        std::fs::create_dir_all(&tmp).unwrap();
        let path = tmp.join("r.bin");
        let layout = RecordLayout {
            record_size,
            position: 0,
            rgb: None,
            intensity: None,
            normal: None,
            extras: Vec::new(),
        };
        let quantizer = Quantizer {
            offset: [0.0; 3],
            scale: [0.001; 3],
        };
        let mut records = Vec::with_capacity(points * record_size);
        for index in 0..points {
            let value = (index % 100_000) as i32;
            layout.write_record(&mut records, [value; 3], None, None, None, &[]);
        }
        std::fs::write(&path, records).unwrap();
        let chunks = ChunkResult {
            level: 0,
            cells: vec![(0, "r".to_string(), path, points as u64)],
            stats: AttrStats::new(0),
            observed_points: points as u64,
        };
        let out = dir.path().to_path_buf();
        Fixture {
            _dir: dir,
            chunks,
            layout,
            quantizer,
            cube_local: Aabb::new([0.0; 3], [200.0; 3]),
            out,
        }
    }

    #[test]
    fn node_bbox_walks_name_digits() {
        let cube = Aabb::new([0.0, 0.0, 0.0], [8.0, 8.0, 8.0]);
        assert_eq!(node_bbox(&cube, "r").unwrap(), cube);
        assert_eq!(
            node_bbox(&cube, "r0").unwrap(),
            Aabb::new([0.0, 0.0, 0.0], [4.0, 4.0, 4.0])
        );
        assert_eq!(
            node_bbox(&cube, "r7").unwrap(),
            Aabb::new([4.0, 4.0, 4.0], [8.0, 8.0, 8.0])
        );
        assert!(node_bbox(&cube, "rx").is_err());
    }

    #[test]
    fn indexes_every_chunk_and_preserves_all_points() {
        let input_points = 200_000u64;
        let fixture = chunked(input_points as usize, 1);
        let stride = fixture.layout.record_size;
        let mut expected_records: Vec<Vec<u8>> = fixture
            .chunks
            .cells
            .iter()
            .flat_map(|(_, _, path, _)| std::fs::read(path).unwrap())
            .collect::<Vec<_>>()
            .chunks_exact(stride)
            .map(<[u8]>::to_vec)
            .collect();
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let writer = OctreeWriter::new(&fixture.out).unwrap();
        let tx = writer.sender();
        let trees = index_chunks(
            &fixture.chunks,
            &fixture.cube_local,
            &fixture.layout,
            &fixture.quantizer,
            &tx,
            8 * 1024 * 1024 * 1024,
            &noop,
            &cancel,
        )
        .unwrap();
        drop(tx);
        let map = writer.finish().unwrap();

        let octree_bytes = std::fs::read(fixture.out.join("octree.bin")).unwrap();
        let mut actual_records: Vec<Vec<u8>> = octree_bytes
            .chunks_exact(stride)
            .map(<[u8]>::to_vec)
            .chain(
                trees
                    .roots
                    .values()
                    .flat_map(|root| root.records.chunks_exact(stride))
                    .map(<[u8]>::to_vec),
            )
            .collect();
        expected_records.sort_unstable();
        actual_records.sort_unstable();
        assert_eq!(actual_records, expected_records, "record multiset changed");

        assert_eq!(trees.skeletons.len(), fixture.chunks.cells.len());
        assert_eq!(trees.roots.len(), fixture.chunks.cells.len());
        assert!(
            trees
                .skeletons
                .values()
                .any(|tree| tree.children.iter().any(Option::is_some)),
            "fixture must produce written descendants"
        );
        assert!(!map.is_empty(), "descendant writer map must not be empty");
        for (_, name, _, _) in &fixture.chunks.cells {
            assert!(
                !map.contains_key(name),
                "chunk root {name} must stay unwritten"
            );
        }
        for tree in trees.skeletons.values() {
            for child in tree.children.iter().flatten() {
                assert_ranges_unset(child);
            }
        }
        let root_capacity: u64 = trees
            .roots
            .values()
            .map(|root| root.records.capacity() as u64)
            .sum();
        assert!(
            trees.retained_bytes >= WRITER_BUFFER_CAPACITY as u64 + root_capacity,
            "retained accounting must include writer buffer and root Vec capacities"
        );
        let written: u64 = trees
            .skeletons
            .values()
            .map(|tree| {
                tree.children
                    .iter()
                    .flatten()
                    .map(|child| sum_tree_points(child))
                    .sum::<u64>()
            })
            .sum();
        let retained: u64 = trees
            .roots
            .values()
            .map(|node| node.num_points(&fixture.layout) as u64)
            .sum();
        let stride = fixture.layout.record_size as i64;
        let emitted: u64 = map
            .values()
            .map(|(_, len)| {
                assert_eq!(len % stride, 0, "writer range must hold whole records");
                (len / stride) as u64
            })
            .sum();
        assert_eq!(written, emitted, "skeleton counts must match writer ranges");
        assert_eq!(emitted + retained, input_points);
        for (_, _, path, _) in &fixture.chunks.cells {
            assert!(!path.exists(), "{} was not deleted", path.display());
        }
    }

    #[test]
    fn chunk_larger_than_available_budget_is_an_error() {
        let fixture = manual_chunk(20_000, 12);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let writer = OctreeWriter::new(&fixture.out).unwrap();
        let tx = writer.sender();
        let err = index_chunks(
            &fixture.chunks,
            &fixture.cube_local,
            &fixture.layout,
            &fixture.quantizer,
            &tx,
            1,
            &noop,
            &cancel,
        )
        .unwrap_err();
        drop(tx);
        writer.finish().unwrap();
        assert!(matches!(err, crate::Error::OutOfMemory { budget: 1, .. }));
    }

    #[test]
    fn wide_record_stride_changes_admission() {
        let fixture = manual_chunk(20_000, 128);
        let file_bytes = 20_000 * 128;
        let narrow = estimate_chunk_memory(20_000, 20_000 * 12, 0);
        let budget = WRITER_BUFFER_CAPACITY as u64 + narrow;
        assert!(estimate_chunk_memory(20_000, file_bytes, 0) > narrow);

        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let writer = OctreeWriter::new(&fixture.out).unwrap();
        let tx = writer.sender();
        let err = index_chunks(
            &fixture.chunks,
            &fixture.cube_local,
            &fixture.layout,
            &fixture.quantizer,
            &tx,
            budget,
            &noop,
            &cancel,
        )
        .unwrap_err();
        drop(tx);
        writer.finish().unwrap();
        assert!(matches!(err, crate::Error::OutOfMemory { .. }));
    }

    #[test]
    fn configured_grid_bytes_are_fully_charged() {
        let default = estimate_chunk_memory_with_grid(20_000, 240_000, 0, 262_144);
        let configured = estimate_chunk_memory_with_grid(20_000, 240_000, 0, 2_097_152);

        assert_eq!(configured - default, 2_097_152 - 262_144);
    }

    #[test]
    fn chunk_batch_limit_uses_widest_original_source_schema() {
        let output_attributes = RecordLayout::standard_attributes(false, false, false, &[]);
        let layout = RecordLayout::from_attributes(&output_attributes).unwrap();
        let infos = vec![SourceInfo {
            path: PathBuf::from("wide.ply"),
            num_points: Some(1),
            bbox: None,
            has_rgb: true,
            has_intensity: true,
            has_normals: true,
            extras: vec!["a".into(), "b".into(), "c".into(), "d".into()],
        }];

        let limits = chunk_limits(500, 1, &infos, &layout);

        assert_eq!(limits.batch_size, 4);
    }

    #[test]
    fn many_small_chunks_charge_metadata_before_file_work() {
        let mut fixture = manual_chunk(1, 12);
        let dir = fixture._dir.path().to_path_buf();
        fixture.chunks.cells = (0..256)
            .map(|index| {
                (
                    index,
                    format!("r{index:08}"),
                    dir.join(format!("missing-{index:08}.bin")),
                    1,
                )
            })
            .collect();
        fixture.chunks.observed_points = 256;
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let writer = OctreeWriter::new(&fixture.out).unwrap();
        let tx = writer.sender();
        let budget = WRITER_BUFFER_CAPACITY as u64 + 1024;

        let err = index_chunks(
            &fixture.chunks,
            &fixture.cube_local,
            &fixture.layout,
            &fixture.quantizer,
            &tx,
            budget,
            &noop,
            &cancel,
        )
        .unwrap_err();
        drop(tx);
        writer.finish().unwrap();
        assert!(
            matches!(err, crate::Error::OutOfMemory { .. }),
            "got {err:?}"
        );
    }

    #[test]
    fn malformed_chunk_size_wins_over_budget_error() {
        let mut fixture = manual_chunk(1, 12);
        fixture.chunks.cells[0].3 = 2;
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let writer = OctreeWriter::new(&fixture.out).unwrap();
        let tx = writer.sender();
        let budget = WRITER_BUFFER_CAPACITY as u64 + 128 * 1024;
        let err = index_chunks(
            &fixture.chunks,
            &fixture.cube_local,
            &fixture.layout,
            &fixture.quantizer,
            &tx,
            budget,
            &noop,
            &cancel,
        )
        .unwrap_err();
        drop(tx);
        writer.finish().unwrap();
        assert!(matches!(err, crate::Error::Format { .. }));
        assert!(fixture.chunks.cells[0].2.exists());
    }

    #[test]
    fn writer_failure_preserves_chunk_file() {
        let fixture = manual_chunk(20_000, 12);
        let (tx, rx) = mpsc::sync_channel(1);
        drop(rx);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let err = index_chunks(
            &fixture.chunks,
            &fixture.cube_local,
            &fixture.layout,
            &fixture.quantizer,
            &tx,
            8 * 1024 * 1024 * 1024,
            &noop,
            &cancel,
        )
        .unwrap_err();
        assert!(matches!(err, crate::Error::Io(_)));
        assert!(fixture.chunks.cells[0].2.exists());
    }

    #[test]
    fn cancellation_set_by_progress_callback_is_observed() {
        let fixture = manual_chunk(1, 12);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let callback_cancel = cancel.clone();
        let progress = move |_progress: Progress| {
            callback_cancel.store(true, Ordering::Relaxed);
        };
        let writer = OctreeWriter::new(&fixture.out).unwrap();
        let tx = writer.sender();
        let err = index_chunks(
            &fixture.chunks,
            &fixture.cube_local,
            &fixture.layout,
            &fixture.quantizer,
            &tx,
            8 * 1024 * 1024 * 1024,
            &progress,
            &cancel,
        )
        .unwrap_err();
        drop(tx);
        writer.finish().unwrap();
        assert!(matches!(err, crate::Error::Cancelled));
    }

    #[test]
    fn memory_gate_blocks_until_active_reservation_releases() {
        let gate = Arc::new(MemoryGate::new(100));
        gate.acquire(60).unwrap();
        let worker_gate = gate.clone();
        let (started_tx, started_rx) = mpsc::channel();
        let (admitted_tx, admitted_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            worker_gate.acquire(60).unwrap();
            admitted_tx.send(()).unwrap();
            worker_gate.release(60);
        });

        started_rx.recv().unwrap();
        assert!(matches!(
            admitted_rx.recv_timeout(Duration::from_millis(50)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        gate.release(60);
        admitted_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn retained_reservation_makes_impossible_request_fail() {
        let gate = Arc::new(MemoryGate::new(100));
        gate.acquire_reservation(70).unwrap().retain(70).unwrap();
        let err = gate.acquire(40).unwrap_err();
        assert!(matches!(
            err,
            crate::Error::OutOfMemory {
                needed: 110,
                budget: 100
            }
        ));
    }

    #[test]
    fn reservation_drop_releases_after_unwind() {
        let gate = Arc::new(MemoryGate::new(100));
        let panic_gate = gate.clone();
        let result = std::panic::catch_unwind(move || {
            let _reservation = panic_gate.acquire_reservation(100).unwrap();
            panic!("test unwind");
        });
        assert!(result.is_err());
        gate.acquire(100).unwrap();
        gate.release(100);
    }

    fn sum_tree_points(tree: &TreeNode) -> u64 {
        tree.num_points as u64
            + tree
                .children
                .iter()
                .flatten()
                .map(|child| sum_tree_points(child))
                .sum::<u64>()
    }

    fn assert_ranges_unset(tree: &TreeNode) {
        assert_eq!(tree.byte_offset, UNSET);
        assert_eq!(tree.byte_size, UNSET);
        for child in tree.children.iter().flatten() {
            assert_ranges_unset(child);
        }
    }
}
