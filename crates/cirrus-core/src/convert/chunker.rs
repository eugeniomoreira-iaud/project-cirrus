//! Pass 2: bin every input point into a `2^level` grid of temporary files.

#[cfg(test)]
use crate::convert::progress::Progress;
use crate::convert::progress::{check_cancel, CancelToken, Pass, ProgressFn, ProgressTracker};
use crate::format::layout::RecordLayout;
use crate::format::metadata::{Attribute, Quantizer};
use crate::format::node::Aabb;
use crate::source::{AttributeSet, PointSource};
use crate::{Error, Result};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

const MAX_CHUNK_POINTS: u64 = 10_000_000;
const CELL_FLUSH_BYTES: usize = 4 * 1024 * 1024;
const INITIAL_CELL_CAPACITY: usize = 4 * 1024;
const DEFAULT_BATCH_SIZE: usize = 1_000_000;
const DEFAULT_BUFFER_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ChunkLimits {
    pub(crate) batch_size: usize,
    pub(crate) buffer_bytes: usize,
}

impl Default for ChunkLimits {
    fn default() -> Self {
        ChunkLimits {
            batch_size: DEFAULT_BATCH_SIZE,
            buffer_bytes: DEFAULT_BUFFER_BYTES,
        }
    }
}

/// Deepest chunk grid: 32^3 cells.
pub const MAX_CHUNK_LEVEL: u32 = 5;

/// Smallest level in `0..=MAX_CHUNK_LEVEL` whose estimated cell population is
/// at most 10M.
pub fn choose_chunk_level(total_points: u64) -> u32 {
    let mut level = 0u32;
    let mut capacity = MAX_CHUNK_POINTS;
    while total_points > capacity && level < MAX_CHUNK_LEVEL {
        level += 1;
        capacity = capacity.saturating_mul(8);
    }
    level
}

/// Potree node name of a grid cell, with coarsest bits first.
pub fn cell_name(cx: u32, cy: u32, cz: u32, level: u32) -> String {
    let mut name = String::with_capacity(level as usize + 1);
    name.push('r');
    for bit in (0..level).rev() {
        let digit = (((cx >> bit) & 1) << 2) | (((cy >> bit) & 1) << 1) | ((cz >> bit) & 1);
        name.push((b'0' + digit as u8) as char);
    }
    name
}

/// Linear index of a grid cell.
pub fn cell_index(cx: u32, cy: u32, cz: u32, level: u32) -> usize {
    let cells_per_axis = 1usize << level;
    ((cx as usize * cells_per_axis) + cy as usize) * cells_per_axis + cz as usize
}

pub(crate) fn cell_coords(index: usize, level: u32) -> (u32, u32, u32) {
    let cells_per_axis = 1usize << level;
    let cz = index % cells_per_axis;
    let cy = (index / cells_per_axis) % cells_per_axis;
    let cx = index / (cells_per_axis * cells_per_axis);
    (cx as u32, cy as u32, cz as u32)
}

/// Lazily created chunk files, serialized independently per grid cell.
pub struct ChunkFiles {
    dir: PathBuf,
    level: u32,
    record_size: usize,
    locks: Vec<Mutex<()>>,
    counts: Vec<AtomicU64>,
}

impl ChunkFiles {
    pub fn new(dir: &Path, level: u32, record_size: usize) -> Self {
        let cells = 8usize.pow(level);
        ChunkFiles {
            dir: dir.to_path_buf(),
            level,
            record_size,
            locks: (0..cells).map(|_| Mutex::new(())).collect(),
            counts: (0..cells).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    pub fn path_of(&self, cell: usize) -> PathBuf {
        let (cx, cy, cz) = cell_coords(cell, self.level);
        self.dir
            .join(format!("{}.bin", cell_name(cx, cy, cz, self.level)))
    }

    /// Opens, appends, and closes under the cell lock, so handles do not grow
    /// with the number of visited cells.
    pub fn append(&self, cell: usize, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let _guard = self.locks[cell].lock().unwrap();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path_of(cell))?;
        file.write_all(bytes)?;
        drop(file);
        self.counts[cell].fetch_add((bytes.len() / self.record_size) as u64, Ordering::Relaxed);
        Ok(())
    }

    pub fn points(&self, cell: usize) -> u64 {
        self.counts[cell].load(Ordering::Relaxed)
    }

    pub fn finish(self) -> Vec<(usize, String, PathBuf, u64)> {
        let mut cells = Vec::new();
        for cell in 0..self.locks.len() {
            let points = self.points(cell);
            if points == 0 {
                continue;
            }
            let (cx, cy, cz) = cell_coords(cell, self.level);
            cells.push((
                cell,
                cell_name(cx, cy, cz, self.level),
                self.path_of(cell),
                points,
            ));
        }
        cells
    }
}

/// One worker's per-cell buffers with an actual allocation-capacity limit.
pub struct CellBuffers {
    bufs: Vec<Vec<u8>>,
    capacity: usize,
    capacity_limit: usize,
}

impl CellBuffers {
    pub fn new(level: u32, capacity_limit: usize) -> Self {
        CellBuffers {
            bufs: vec![Vec::new(); 8usize.pow(level)],
            capacity: 0,
            capacity_limit,
        }
    }

    pub fn push(&mut self, files: &ChunkFiles, cell: usize, record: &[u8]) -> Result<()> {
        if record.is_empty() {
            return Ok(());
        }

        let mut needed =
            self.bufs[cell]
                .len()
                .checked_add(record.len())
                .ok_or(Error::OutOfMemory {
                    needed: u64::MAX,
                    budget: self.capacity_limit as u64,
                })?;

        if needed >= CELL_FLUSH_BYTES || record.len() > self.capacity_limit {
            self.flush_cell(files, cell)?;
            files.append(cell, record)?;
            return Ok(());
        }

        if needed > self.capacity_limit.min(CELL_FLUSH_BYTES) {
            self.flush_all(files)?;
            needed = record.len();
        }

        let mut target_capacity = self.target_capacity(cell, needed);
        let mut growth = target_capacity.saturating_sub(self.bufs[cell].capacity());
        if self.capacity.saturating_add(growth) > self.capacity_limit {
            self.flush_all(files)?;
            target_capacity = self.target_capacity(cell, record.len());
            growth = target_capacity;
        }

        if growth > 0 {
            let before = self.bufs[cell].capacity();
            let additional = target_capacity - self.bufs[cell].len();
            self.bufs[cell].reserve_exact(additional);
            self.capacity += self.bufs[cell].capacity() - before;
        }

        if self.capacity > self.capacity_limit {
            self.flush_all(files)?;
            files.append(cell, record)?;
            return Ok(());
        }

        self.bufs[cell].extend_from_slice(record);
        Ok(())
    }

    fn target_capacity(&self, cell: usize, needed: usize) -> usize {
        let maximum = self.capacity_limit.min(CELL_FLUSH_BYTES);
        let current = self.bufs[cell].capacity();
        if current >= needed {
            return current;
        }
        if current == 0 {
            needed.max(INITIAL_CELL_CAPACITY.min(maximum))
        } else {
            current
                .checked_mul(2)
                .unwrap_or(maximum)
                .max(needed)
                .min(maximum)
        }
    }

    fn flush_cell(&mut self, files: &ChunkFiles, cell: usize) -> Result<()> {
        if !self.bufs[cell].is_empty() {
            files.append(cell, &self.bufs[cell])?;
        }
        let released = std::mem::take(&mut self.bufs[cell]).capacity();
        self.capacity -= released;
        Ok(())
    }

    pub fn flush_all(&mut self, files: &ChunkFiles) -> Result<()> {
        for cell in 0..self.bufs.len() {
            self.flush_cell(files, cell)?;
        }
        debug_assert_eq!(self.capacity, 0);
        Ok(())
    }
}

/// Observed extrema for every output attribute.
#[derive(Debug, Clone, PartialEq)]
pub struct AttrStats {
    pub position_min: [f64; 3],
    pub position_max: [f64; 3],
    pub rgb_min: [u16; 3],
    pub rgb_max: [u16; 3],
    pub intensity_min: u16,
    pub intensity_max: u16,
    pub normal_min: [f32; 3],
    pub normal_max: [f32; 3],
    pub extras_min: Vec<f32>,
    pub extras_max: Vec<f32>,
    /// Point count per ASPRS class code.
    pub class_histogram: Vec<i64>,
    seen_rgb: bool,
    seen_intensity: bool,
    seen_normal: bool,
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
            normal_min: [f32::INFINITY; 3],
            normal_max: [f32::NEG_INFINITY; 3],
            extras_min: vec![f32::INFINITY; num_extras],
            extras_max: vec![f32::NEG_INFINITY; num_extras],
            class_histogram: vec![0; 256],
            seen_rgb: false,
            seen_intensity: false,
            seen_normal: false,
        }
    }

    /// Estimated normals report the nominal range instead of their own.
    pub fn set_estimated_normals(&mut self) {
        self.seen_normal = true;
        self.normal_min = [-1.0; 3];
        self.normal_max = [1.0; 3];
    }

    pub fn add_position(&mut self, position: [f64; 3]) {
        for (axis, value) in position.into_iter().enumerate() {
            self.position_min[axis] = self.position_min[axis].min(value);
            self.position_max[axis] = self.position_max[axis].max(value);
        }
    }

    pub fn add_rgb(&mut self, rgb: [u16; 3]) {
        self.seen_rgb = true;
        for (axis, value) in rgb.into_iter().enumerate() {
            self.rgb_min[axis] = self.rgb_min[axis].min(value);
            self.rgb_max[axis] = self.rgb_max[axis].max(value);
        }
    }

    pub fn add_intensity(&mut self, intensity: u16) {
        self.seen_intensity = true;
        self.intensity_min = self.intensity_min.min(intensity);
        self.intensity_max = self.intensity_max.max(intensity);
    }

    pub fn add_normal(&mut self, normal: [f32; 3]) {
        self.seen_normal = true;
        for (axis, value) in normal.into_iter().enumerate() {
            self.normal_min[axis] = self.normal_min[axis].min(value);
            self.normal_max[axis] = self.normal_max[axis].max(value);
        }
    }

    pub fn add_classification(&mut self, code: u8) {
        self.class_histogram[code as usize] += 1;
    }

    pub fn add_extra(&mut self, index: usize, value: f32) {
        self.extras_min[index] = self.extras_min[index].min(value);
        self.extras_max[index] = self.extras_max[index].max(value);
    }

    pub fn merge(&mut self, other: &AttrStats) {
        for axis in 0..3 {
            self.position_min[axis] = self.position_min[axis].min(other.position_min[axis]);
            self.position_max[axis] = self.position_max[axis].max(other.position_max[axis]);
            self.rgb_min[axis] = self.rgb_min[axis].min(other.rgb_min[axis]);
            self.rgb_max[axis] = self.rgb_max[axis].max(other.rgb_max[axis]);
            self.normal_min[axis] = self.normal_min[axis].min(other.normal_min[axis]);
            self.normal_max[axis] = self.normal_max[axis].max(other.normal_max[axis]);
        }
        self.intensity_min = self.intensity_min.min(other.intensity_min);
        self.intensity_max = self.intensity_max.max(other.intensity_max);
        for index in 0..self.extras_min.len().min(other.extras_min.len()) {
            self.extras_min[index] = self.extras_min[index].min(other.extras_min[index]);
            self.extras_max[index] = self.extras_max[index].max(other.extras_max[index]);
        }
        for (bin, count) in self.class_histogram.iter_mut().zip(&other.class_histogram) {
            *bin += count;
        }
        self.seen_rgb |= other.seen_rgb;
        self.seen_intensity |= other.seen_intensity;
        self.seen_normal |= other.seen_normal;
    }

    pub fn apply_to(&self, attrs: &mut [Attribute]) {
        let mut extra = 0usize;
        for attribute in attrs {
            match attribute.name.as_str() {
                "position" => {
                    attribute.min = self.position_min.to_vec();
                    attribute.max = self.position_max.to_vec();
                }
                "rgb" => {
                    if self.seen_rgb {
                        attribute.min = self.rgb_min.iter().map(|value| *value as f64).collect();
                        attribute.max = self.rgb_max.iter().map(|value| *value as f64).collect();
                    }
                }
                "intensity" => {
                    if self.seen_intensity {
                        attribute.min = vec![self.intensity_min as f64];
                        attribute.max = vec![self.intensity_max as f64];
                    }
                }
                "normal" => {
                    if self.seen_normal {
                        attribute.min = self.normal_min.iter().map(|value| *value as f64).collect();
                        attribute.max = self.normal_max.iter().map(|value| *value as f64).collect();
                    }
                }
                "classification" => {
                    let mut codes =
                        (0..=255u8).filter(|code| self.class_histogram[*code as usize] > 0);
                    if let Some(first) = codes.next() {
                        attribute.min = vec![first as f64];
                        attribute.max = vec![codes.next_back().unwrap_or(first) as f64];
                    }
                    attribute.histogram = self.class_histogram.clone();
                }
                _ => {
                    if extra < self.extras_min.len() && self.extras_min[extra].is_finite() {
                        attribute.min = vec![self.extras_min[extra] as f64];
                        attribute.max = vec![self.extras_max[extra] as f64];
                    }
                    extra += 1;
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChunkResult {
    pub level: u32,
    pub cells: Vec<(usize, String, PathBuf, u64)>,
    pub stats: AttrStats,
    pub observed_points: u64,
}

#[allow(clippy::too_many_arguments)]
pub fn chunk_sources(
    sources: Vec<Box<dyn PointSource>>,
    attrs: &AttributeSet,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    cube: &Aabb,
    total_points: u64,
    level: u32,
    limits: ChunkLimits,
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
                    limits,
                    files,
                    tracker,
                    progress,
                    cancel,
                );
                match outcome {
                    Ok(stats) => stats_all.lock().unwrap().merge(&stats),
                    Err(error) => {
                        let mut slot = first_error.lock().unwrap();
                        if slot.is_none() {
                            *slot = Some(error);
                        }
                    }
                }
            });
        }
    });

    if let Some(error) = first_error.into_inner().unwrap() {
        return Err(error);
    }

    let cells = files.finish();
    let observed_points = cells
        .iter()
        .try_fold(0u64, |total, cell| total.checked_add(cell.3))
        .ok_or_else(|| Error::Format {
            path: tmp_dir.to_path_buf(),
            detail: "observed point count overflows u64".to_string(),
        })?;
    Ok(ChunkResult {
        level,
        cells,
        stats: stats_all.into_inner().unwrap(),
        observed_points,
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
    limits: ChunkLimits,
    files: &ChunkFiles,
    tracker: &ProgressTracker,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<AttrStats> {
    let path = source.info().path.clone();
    let cells_per_axis = 1u32 << level;
    let cell_edge = cube.size()[0] / cells_per_axis as f64;
    let mut buffers = CellBuffers::new(level, limits.buffer_bytes);
    let mut stats = AttrStats::new(layout.extras.len());
    let mut scratch = Vec::with_capacity(layout.record_size);
    let mut extra_values = vec![0.0; layout.extras.len()];

    source.read_batches(limits.batch_size, &mut |mut batch| {
        check_cancel(cancel)?;
        attrs.apply(&mut batch);
        let count = batch.len();
        if count == 0 {
            return Ok(());
        }

        if layout.rgb.is_some() && batch.rgb.is_none() {
            return Err(Error::Attr {
                name: "rgb".to_string(),
                detail: format!("missing in {}", path.display()),
            });
        }
        if layout.intensity.is_some() && batch.intensity.is_none() {
            return Err(Error::Attr {
                name: "intensity".to_string(),
                detail: format!("missing in {}", path.display()),
            });
        }
        // A layout gains `normal` without the sources having it only when the
        // normals pass estimates them; their slots stay zero until then.
        let extra_map: Vec<usize> = layout
            .extras
            .iter()
            .map(|(name, _)| {
                batch
                    .extras
                    .iter()
                    .position(|(batch_name, _)| batch_name == name)
                    .ok_or_else(|| Error::Attr {
                        name: name.clone(),
                        detail: format!("missing in {}", path.display()),
                    })
            })
            .collect::<Result<Vec<_>>>()?;

        for index in 0..count {
            let global = batch.xyz[index];
            let quantized = quantizer.quantize(global);
            let local = quantizer.dequantize_local(quantized);
            let mut coords = [0u32; 3];
            for axis in 0..3 {
                let coord = (local[axis] as f64 / cell_edge).floor();
                coords[axis] = coord.clamp(0.0, (cells_per_axis - 1) as f64) as u32;
            }
            let cell = cell_index(coords[0], coords[1], coords[2], level);

            let rgb = batch.rgb.as_ref().map(|values| values[index]);
            let intensity = batch.intensity.as_ref().map(|values| values[index]);
            let normal = batch.normals.as_ref().map(|values| values[index]);
            let class = layout.classification.map(|_| {
                batch
                    .classification
                    .as_ref()
                    .map_or(0, |values| values[index])
            });
            for (extra, source_extra) in extra_map.iter().enumerate() {
                extra_values[extra] = batch.extras[*source_extra].1[index];
            }

            scratch.clear();
            layout.write_record(
                &mut scratch,
                quantized,
                rgb,
                intensity,
                normal,
                &extra_values,
            );
            if let Some(code) = class {
                layout.set_classification(&mut scratch, code);
            }
            buffers.push(files, cell, &scratch)?;

            stats.add_position(global);
            if let Some(value) = rgb {
                stats.add_rgb(value);
            }
            if let Some(value) = intensity {
                stats.add_intensity(value);
            }
            if let Some(value) = normal {
                stats.add_normal(value);
            }
            if let Some(code) = class {
                stats.add_classification(code);
            }
            for (extra, value) in extra_values.iter().enumerate() {
                stats.add_extra(extra, *value);
            }
        }

        tracker.add(count as u64, progress);
        Ok(())
    })?;

    buffers.flush_all(files)?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::test_support::{random_points, MemSource, TestPt};
    use crate::source::{AttributeSet, PointBatch, SourceInfo};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn noop(_p: Progress) {}

    fn setup() -> (AttributeSet, Vec<Attribute>, RecordLayout, Quantizer, Aabb) {
        let attrs = AttributeSet {
            rgb: true,
            intensity: true,
            normals: false,
            classification: false,
            extras: Vec::new(),
        };
        let attributes = attrs.to_attributes();
        let layout = RecordLayout::from_attributes(&attributes).unwrap();
        let cube = Aabb::new([0.0, 0.0, 0.0], [200.0, 200.0, 200.0]);
        let quantizer = Quantizer {
            offset: cube.min,
            scale: [0.001, 0.001, 0.001],
        };
        (attrs, attributes, layout, quantizer, cube)
    }

    fn default_limits() -> ChunkLimits {
        ChunkLimits::default()
    }

    struct BatchSource {
        info: SourceInfo,
        batch: PointBatch,
    }

    impl PointSource for BatchSource {
        fn info(&self) -> &SourceInfo {
            &self.info
        }

        fn read_batches(
            &mut self,
            _batch_size: usize,
            callback: &mut dyn FnMut(PointBatch) -> crate::Result<()>,
        ) -> crate::Result<()> {
            callback(self.batch.clone())
        }
    }

    #[test]
    fn chunk_level_is_smallest_level_under_ten_million() {
        assert_eq!(choose_chunk_level(1_000), 0);
        assert_eq!(choose_chunk_level(10_000_000), 0);
        assert_eq!(choose_chunk_level(10_000_001), 1);
        assert_eq!(choose_chunk_level(80_000_000), 1);
        assert_eq!(choose_chunk_level(80_000_001), 2);
        assert_eq!(choose_chunk_level(u64::MAX), 5);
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
            sources,
            &attrs,
            &layout,
            &quantizer,
            &cube,
            100_000,
            2,
            default_limits(),
            dir.path(),
            &noop,
            &cancel,
        )
        .unwrap();

        assert_eq!(res.level, 2);
        assert!(res.cells.len() <= 64 && !res.cells.is_empty());
        let on_disk: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(
            on_disk.len(),
            res.cells.len(),
            "empty cells must not create files"
        );

        let mut total_bytes = 0u64;
        let mut total_points = 0u64;
        for (_idx, name, path, points) in &res.cells {
            let len = std::fs::metadata(path).unwrap().len();
            assert_eq!(len as usize % layout.record_size, 0);
            assert_eq!(
                len / layout.record_size as u64,
                *points,
                "count mismatch for {name}"
            );
            total_bytes += len;
            total_points += points;
        }
        assert_eq!(total_points, 100_000);
        assert_eq!(total_bytes, 100_000 * layout.record_size as u64);

        let mut attributes = attributes;
        res.stats.apply_to(&mut attributes);
        let pos = attributes.iter().find(|a| a.name == "position").unwrap();
        let min_x = pts.iter().map(|p| p.xyz[0]).fold(f64::INFINITY, f64::min);
        let max_x = pts
            .iter()
            .map(|p| p.xyz[0])
            .fold(f64::NEG_INFINITY, f64::max);
        assert!((pos.min[0] - min_x).abs() < 1e-9 && (pos.max[0] - max_x).abs() < 1e-9);
        let rgb = attributes.iter().find(|a| a.name == "rgb").unwrap();
        assert_eq!(
            rgb.max[0] as u16,
            pts.iter().map(|p| p.rgb[0]).max().unwrap()
        );
        let inten = attributes.iter().find(|a| a.name == "intensity").unwrap();
        assert_eq!(
            inten.max[0] as u16,
            pts.iter().map(|p| p.intensity).max().unwrap()
        );
    }

    #[test]
    fn points_land_in_the_cell_that_contains_them() {
        let dir = tempfile::tempdir().unwrap();
        let (attrs, _attributes, layout, quantizer, cube) = setup();
        let pts: Vec<TestPt> = [
            [10.0, 10.0, 10.0],
            [190.0, 10.0, 190.0],
            [190.0, 190.0, 190.0],
        ]
        .iter()
        .map(|p| TestPt {
            xyz: *p,
            rgb: [1, 2, 3],
            intensity: 4,
        })
        .collect();
        let sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("a.las", &pts, 8, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let res = chunk_sources(
            sources,
            &attrs,
            &layout,
            &quantizer,
            &cube,
            3,
            1,
            default_limits(),
            dir.path(),
            &noop,
            &cancel,
        )
        .unwrap();
        let mut names: Vec<String> = res.cells.iter().map(|c| c.1.clone()).collect();
        names.sort();
        assert_eq!(
            names,
            vec!["r0".to_string(), "r5".to_string(), "r7".to_string()]
        );
    }

    #[test]
    fn max_face_points_clamp_into_the_last_cell() {
        let dir = tempfile::tempdir().unwrap();
        let (attrs, _attributes, layout, quantizer, cube) = setup();
        let pts = vec![TestPt {
            xyz: [200.0, 200.0, 200.0],
            rgb: [0, 0, 0],
            intensity: 0,
        }];
        let sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("a.las", &pts, 8, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let res = chunk_sources(
            sources,
            &attrs,
            &layout,
            &quantizer,
            &cube,
            1,
            1,
            default_limits(),
            dir.path(),
            &noop,
            &cancel,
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
            sources,
            &attrs,
            &layout,
            &quantizer,
            &cube,
            50_000,
            1,
            default_limits(),
            dir.path(),
            &sink,
            &cancel,
        )
        .unwrap_err();
        assert!(matches!(err, crate::Error::Cancelled), "got {err:?}");
    }

    #[test]
    fn observed_count_comes_from_streamed_points() {
        let dir = tempfile::tempdir().unwrap();
        let (attrs, _attributes, layout, quantizer, cube) = setup();
        let pts = vec![
            TestPt {
                xyz: [1.0, 1.0, 1.0],
                rgb: [1, 2, 3],
                intensity: 4,
            },
            TestPt {
                xyz: [2.0, 2.0, 2.0],
                rgb: [5, 6, 7],
                intensity: 8,
            },
            TestPt {
                xyz: [3.0, 3.0, 3.0],
                rgb: [9, 10, 11],
                intensity: 12,
            },
        ];
        let sources: Vec<Box<dyn PointSource>> =
            vec![Box::new(MemSource::new("wrong-header.las", &pts, 8, true))];
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));

        let result = chunk_sources(
            sources,
            &attrs,
            &layout,
            &quantizer,
            &cube,
            99,
            0,
            default_limits(),
            dir.path(),
            &noop,
            &cancel,
        )
        .unwrap();

        assert_eq!(result.observed_points, 3);
    }

    #[test]
    fn normal_stats_use_observed_extrema() {
        let dir = tempfile::tempdir().unwrap();
        let attrs = AttributeSet {
            rgb: false,
            intensity: false,
            normals: true,
            classification: false,
            extras: Vec::new(),
        };
        let mut attributes = attrs.to_attributes();
        let layout = RecordLayout::from_attributes(&attributes).unwrap();
        let cube = Aabb::new([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let quantizer = Quantizer {
            offset: cube.min,
            scale: [0.001; 3],
        };
        let source = BatchSource {
            info: SourceInfo {
                path: PathBuf::from("normals.ply"),
                num_points: Some(2),
                bbox: Some(cube),
                has_rgb: false,
                has_intensity: false,
                has_normals: true,
                has_classification: false,
                extras: Vec::new(),
            },
            batch: PointBatch {
                xyz: vec![[1.0, 1.0, 1.0], [2.0, 2.0, 2.0]],
                normals: Some(vec![[-0.75, 0.5, 0.125], [0.25, -0.5, 0.875]]),
                classification: None,
                ..PointBatch::default()
            },
        };
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));

        let result = chunk_sources(
            vec![Box::new(source)],
            &attrs,
            &layout,
            &quantizer,
            &cube,
            2,
            0,
            default_limits(),
            dir.path(),
            &noop,
            &cancel,
        )
        .unwrap();

        result.stats.apply_to(&mut attributes);

        let normal = attributes.iter().find(|a| a.name == "normal").unwrap();
        assert_eq!(normal.min, vec![-0.75, -0.5, 0.125]);
        assert_eq!(normal.max, vec![0.25, 0.5, 0.875]);
    }

    #[test]
    fn flush_releases_cell_capacity_and_respects_total_capacity_limit() {
        let dir = tempfile::tempdir().unwrap();
        let files = ChunkFiles::new(dir.path(), 1, 1);
        let mut buffers = CellBuffers::new(1, 8);

        buffers.push(&files, 0, &[1; 6]).unwrap();
        assert!(buffers.bufs[0].capacity() >= 6);
        buffers.push(&files, 1, &[2; 6]).unwrap();

        assert_eq!(buffers.bufs[0].capacity(), 0);
        assert!(buffers.bufs.iter().map(Vec::capacity).sum::<usize>() <= 8);
        buffers.flush_all(&files).unwrap();
        assert_eq!(buffers.bufs.iter().map(Vec::capacity).sum::<usize>(), 0);
    }

    #[test]
    fn small_records_reuse_geometrically_grown_capacity() {
        let dir = tempfile::tempdir().unwrap();
        let files = ChunkFiles::new(dir.path(), 0, 1);
        let mut buffers = CellBuffers::new(0, 8 * 1024);

        let mut previous_capacity = 0;
        let mut capacity_changes = 0;
        for _ in 0..1_000 {
            buffers.push(&files, 0, &[2; 20]).unwrap();
            let capacity = buffers.bufs[0].capacity();
            if capacity != previous_capacity {
                previous_capacity = capacity;
                capacity_changes += 1;
            }
        }

        assert!(
            capacity_changes < 12,
            "capacity changed {capacity_changes} times"
        );
        assert!(buffers.bufs[0].capacity() <= 8 * 1024);
    }

    #[test]
    fn one_cell_flushes_before_its_capacity_would_exceed_the_total_limit() {
        let dir = tempfile::tempdir().unwrap();
        let files = ChunkFiles::new(dir.path(), 0, 1);
        let mut buffers = CellBuffers::new(0, 8);

        buffers.push(&files, 0, &[1; 6]).unwrap();
        buffers.push(&files, 0, &[2; 6]).unwrap();

        assert_eq!(files.points(0), 6);
        assert!(buffers.bufs[0].capacity() <= 8);
        buffers.flush_all(&files).unwrap();
        assert_eq!(files.points(0), 12);
    }

    #[test]
    fn four_mib_cell_flush_releases_its_capacity() {
        let dir = tempfile::tempdir().unwrap();
        let files = ChunkFiles::new(dir.path(), 0, 1);
        let mut buffers = CellBuffers::new(0, 8 * 1024 * 1024);

        buffers.push(&files, 0, &vec![7; 4 * 1024 * 1024]).unwrap();

        assert_eq!(files.points(0), 4 * 1024 * 1024);
        assert_eq!(buffers.bufs[0].capacity(), 0);
    }

    #[test]
    fn append_closes_the_cell_file_after_each_flush() {
        let dir = tempfile::tempdir().unwrap();
        let files = ChunkFiles::new(dir.path(), 0, 1);
        files.append(0, &[1, 2, 3]).unwrap();

        std::fs::remove_file(files.path_of(0)).unwrap();
    }
}
