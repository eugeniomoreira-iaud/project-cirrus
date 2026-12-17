//! Converter passes.
//!
//! Plan 03 lands the in-memory indexer and sampler; plan 04 adds bounds,
//! chunker, writer, merge, progress and cache modules alongside them.

pub(crate) mod bounds;
pub mod cache;
pub(crate) mod chunker;
pub mod indexer;
mod memory;
pub(crate) mod merge;
pub(crate) mod normals;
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
use crate::convert::chunker::{chunk_sources, ChunkLimits, ChunkResult, MAX_CHUNK_LEVEL};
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
use memory::MemoryGate;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};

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

/// Memory the indexing pass reserves for the biggest chunk, plus what it
/// holds for the whole pass.
fn largest_chunk_memory(chunks: &ChunkResult, record_size: usize, grid_bytes: u64) -> u64 {
    let largest = chunks.cells.iter().map(|cell| cell.3).max().unwrap_or(0);
    estimate_chunk_memory_with_grid(
        largest as usize,
        (largest as usize).saturating_mul(record_size),
        chunks.level,
        grid_bytes,
    )
    .saturating_add(WRITER_BUFFER_CAPACITY as u64)
    .saturating_add(chunk_metadata_bytes(chunks))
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
    /// Whether to estimate a PCA normal per point.
    pub normals: NormalsMode,
}

/// When the converter estimates normals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NormalsMode {
    /// Keep source normals if every input has them; estimate none.
    #[default]
    Off,
    /// Keep source normals if every input has them, else estimate them all.
    Estimate,
    /// Estimate normals even when the sources have them.
    Recompute,
}

/// Summary of a published octree.
#[derive(Debug, Clone)]
pub struct ConvertReport {
    pub points: u64,
    pub nodes: u64,
    pub depth: u32,
    pub output: PathBuf,
}

pub(crate) fn partial_dir_of(output: &Path) -> PathBuf {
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
                .saturating_add(if info.has_classification { 1 } else { 0 })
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

pub(crate) fn remove_existing(path: &Path) -> Result<()> {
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
    let (_, budget) = validate_options(opts)?;
    let pool = build_pool(opts.threads)?;
    let opts = ConvertOptions {
        memory_budget: Some(budget),
        ..opts.clone()
    };
    pool.install(|| {
        let open = || {
            opts.inputs
                .iter()
                .map(|path| open_source(path))
                .collect::<Result<Vec<_>>>()
        };
        let infos: Vec<SourceInfo> = open()?.iter().map(|source| source.info().clone()).collect();
        let fingerprints = opts
            .inputs
            .iter()
            .map(|path| SourceFingerprint::of(path))
            .collect::<Result<Vec<_>>>()?;
        convert_sources(
            &opts,
            &open,
            AttributeSet::intersect(&infos),
            fingerprints,
            &BTreeMap::new(),
            progress,
            cancel,
        )
    })
}

pub(crate) fn build_pool(threads: Option<usize>) -> Result<rayon::ThreadPool> {
    let mut builder = rayon::ThreadPoolBuilder::new();
    if let Some(threads) = threads {
        builder = builder.num_threads(threads);
    }
    builder
        .build()
        .map_err(|error| Error::Io(std::io::Error::other(error)))
}

/// Converts whatever `open` yields (called again for a deeper chunk level)
/// with `attrs` as the written attributes. `descriptions` are copied onto the
/// written attributes by name. Runs on the current rayon pool.
pub(crate) fn convert_sources(
    opts: &ConvertOptions,
    open: &(dyn Fn() -> Result<Vec<Box<dyn PointSource>>> + Sync),
    mut attrs: AttributeSet,
    fingerprints: Vec<SourceFingerprint>,
    descriptions: &BTreeMap<String, String>,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<ConvertReport> {
    let partial = partial_dir_of(&opts.output);
    let partial = partial.as_path();
    let budget = opts.memory_budget.unwrap_or_else(default_memory_budget);
    let chunks_dir = prepare_output(opts, partial)?;
    check_cancel(cancel)?;
    let mut sources = open()?;
    let infos: Vec<SourceInfo> = sources.iter().map(|source| source.info().clone()).collect();
    let estimate_normals = match opts.normals {
        NormalsMode::Off => false,
        NormalsMode::Estimate => !attrs.normals,
        NormalsMode::Recompute => true,
    };
    attrs.normals |= estimate_normals;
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

    let cube_local = Aabb::new([0.0; 3], [edge; 3]);
    let mut level = choose_chunk_level(bounds.total_points);
    let mut chunks = chunk_sources(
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
    // The level above assumes points fill the cube. A surface such as a drone
    // capture packs them into a few cells, and one chunk can then need more
    // than the budget to index. Bin the inputs again one level deeper until
    // the biggest chunk fits.
    // ponytail: each retry re-reads the inputs; a counting pass would pick
    // the level up front if retries ever show up as slow.
    while level < MAX_CHUNK_LEVEL
        && largest_chunk_memory(&chunks, layout.record_size, grid_config.bytes()) > budget
    {
        remove_existing(&chunks_dir)?;
        level += 1;
        chunks = chunk_sources(
            open()?,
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
    }

    if estimate_normals {
        normals::normals_pass(
            &chunks,
            &cube_local,
            &layout,
            &quantizer,
            &MemoryGate::new(budget),
            cancel,
            progress,
        )?;
        chunks.stats.set_estimated_normals();
    }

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
    for attribute in &mut attributes {
        if let Some(description) = descriptions.get(&attribute.name) {
            attribute.description = description.clone();
        }
    }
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
mod pass3_tests;
