//! Ground filter: a cloth simulation (CSF) over a terrain raster of the
//! cloud's lowest points, in the cloud's global (file) coordinates.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::convert::CancelToken;
use crate::edits::Members;
use crate::m3c2::core_level;
use crate::{Error, NodeData, Octree, Result};

/// Most grid nodes a cloth may have.
pub const MAX_CELLS: u64 = 16_000_000;
const MAX_ITERATIONS: u32 = 500;
const STOP: f64 = 0.005;
const BINS: usize = 48;
/// Fewest points one thread takes from a node.
const CHUNK: usize = 1 << 16;

type Eligible<'a> = &'a (dyn Fn(&str, &NodeData) -> Vec<bool> + Sync);

/// A regular height grid: node `(c, r)` is at `origin + (c, r) · cell`.
#[derive(Clone, Debug, PartialEq)]
pub struct Terrain {
    pub origin: [f64; 2],
    pub cell: f64,
    pub cols: usize,
    pub rows: usize,
    pub z: Vec<f32>,
}

impl Terrain {
    /// Bilinear height at (x, y); None outside the grid; exact at nodes.
    pub fn height(&self, x: f64, y: f64) -> Option<f64> {
        if self.cols < 2 || self.rows < 2 {
            return None;
        }
        let u = (x - self.origin[0]) / self.cell;
        let v = (y - self.origin[1]) / self.cell;
        if !(0.0..=(self.cols - 1) as f64).contains(&u)
            || !(0.0..=(self.rows - 1) as f64).contains(&v)
        {
            return None;
        }
        let c = (u as usize).min(self.cols - 2);
        let r = (v as usize).min(self.rows - 2);
        let (fu, fv) = (u - c as f64, v - r as f64);
        let at = |c: usize, r: usize| self.z[r * self.cols + c] as f64;
        let bottom = at(c, r) * (1.0 - fu) + at(c + 1, r) * fu;
        let top = at(c, r + 1) * (1.0 - fu) + at(c + 1, r + 1) * fu;
        Some(bottom * (1.0 - fv) + top * fv)
    }

    /// One line of JSON, `\n`, then the heights as little-endian f32.
    pub fn write(&self, path: &Path) -> Result<()> {
        let head = serde_json::json!({
            "origin": self.origin, "cell": self.cell, "cols": self.cols, "rows": self.rows,
        });
        let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
        writeln!(out, "{head}")?;
        for z in &self.z {
            out.write_all(&z.to_le_bytes())?;
        }
        Ok(out.flush()?)
    }

    pub fn read(path: &Path) -> Result<Terrain> {
        let bad = |detail: &str| Error::Format {
            path: path.to_path_buf(),
            detail: detail.into(),
        };
        let bytes = std::fs::read(path)?;
        let end = bytes
            .iter()
            .position(|&b| b == b'\n')
            .ok_or_else(|| bad("no header"))?;
        let head: serde_json::Value =
            serde_json::from_slice(&bytes[..end]).map_err(|e| bad(&e.to_string()))?;
        let num = |k: &str| head[k].as_f64().ok_or_else(|| bad(k));
        let (cols, rows) = (num("cols")? as usize, num("rows")? as usize);
        let origin = [head["origin"][0].as_f64(), head["origin"][1].as_f64()];
        let (Some(ox), Some(oy)) = (origin[0], origin[1]) else {
            return Err(bad("origin"));
        };
        let body = &bytes[end + 1..];
        if body.len() as u64 != cols as u64 * rows as u64 * 4 {
            return Err(bad("heights have the wrong size"));
        }
        let z = body
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        Ok(Terrain {
            origin: [ox, oy],
            cell: num("cell")?,
            cols,
            rows,
            z,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClothStats {
    pub cols: usize,
    pub rows: usize,
    pub iterations: u32,
    pub level: u32,
    pub level_spacing: f64,
    pub sample_points: u64,
    pub sample_ground: u64,
    /// 48 bins of height over the cloth, `max distance / 4` wide from
    /// `-2 · max distance`; outliers clamp into the end bins.
    pub residuals: Vec<u64>,
    pub raster_seconds: f64,
    pub cloth_seconds: f64,
}

/// Grid nodes of a `w` by `h` extent at `cell`, saturating.
fn node_count(w: f64, h: f64, cell: f64) -> (u64, u64, u64) {
    let nodes = |len: f64| (len / cell).ceil() as u64 + 1;
    let (cols, rows) = (nodes(w), nodes(h));
    (cols, rows, cols.saturating_mul(rows))
}

/// Smallest cell (rounded up to 0.01 m) that keeps the grid within `MAX_CELLS`.
fn smallest_cell(w: f64, h: f64) -> f64 {
    let m = MAX_CELLS as f64;
    let t = (-(w + h) + ((w + h).powi(2) + 4.0 * w * h * (m - 1.0)).sqrt()) / (2.0 * w * h);
    let mut cell = ((1.0 / t) / 0.01 - 1e-9).ceil() * 0.01;
    while node_count(w, h, cell).2 > MAX_CELLS {
        cell += 0.01;
    }
    cell
}

/// Runs the cloth simulation on the eligible points of the octree's coarse
/// levels (`cell / 4` spacing); `rigidness` is 1 (steep) to 3 (flat).
/// `progress` counts raster-pass sample points of all depth `<= L` points.
pub fn cloth(
    octree: &Octree,
    rigidness: u32,
    cell: f64,
    max_distance: f64,
    eligible: Eligible,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<(Terrain, ClothStats)> {
    let params = (rigidness, cell, max_distance);
    simulate(octree, params, true, eligible, cancel, progress)
}

/// [`cloth`]; without `measure` the second read of the sample points is
/// skipped and `sample_ground` and `residuals` stay zero.
pub(crate) fn simulate(
    octree: &Octree,
    (rigidness, cell, max_distance): (u32, f64, f64),
    measure: bool,
    eligible: Eligible,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<(Terrain, ClothStats)> {
    if !(1..=3).contains(&rigidness) || cell <= 0.0 || max_distance <= 0.0 {
        return Err(Error::Invalid(format!(
            "ground parameters out of range: rigidness {rigidness}, cell {cell}, max distance {max_distance}"
        )));
    }
    let m = octree.metadata();
    let (min, max) = (m.bounding_box.min, m.bounding_box.max);
    let (w, h) = (max[0] - min[0], max[1] - min[1]);
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return Err(Error::Invalid(
            "The cloud has no extent in plan to build a cloth over.".into(),
        ));
    }
    let (cols, rows, cells) = node_count(w, h, cell);
    if cells > MAX_CELLS {
        return Err(Error::Invalid(format!(
            "The cloth would have {cells} cells, more than 16 M. Use a cloth cell of at least {:.2} m.",
            smallest_cell(w, h)
        )));
    }
    let (cols, rows) = (cols as usize, rows as usize);
    let level = core_level(octree, cell / 4.0)?;
    let mut nodes = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        if octree.node(id).num_points > 0 {
            nodes.push(id);
        }
        if (octree.node_name(id).len() as u32) <= level {
            stack.extend(octree.try_children(id)?);
        }
    }
    let total: u64 = nodes
        .iter()
        .map(|&id| octree.node(id).num_points as u64)
        .sum();
    let offset = m.offset;
    let (origin, n) = ([min[0], min[1]], cols * rows);
    let terrain_of = |z: Vec<f32>| Terrain {
        origin,
        cell,
        cols,
        rows,
        z,
    };

    // Raster pass: lowest eligible z per nearest grid node.
    let start = Instant::now();
    // Local z (f32) keeps this array 4 B per cell; the offset is added back at the end.
    let lowest = Mutex::new(vec![f32::NAN; n]);
    let done = AtomicU64::new(0);
    let sample_points = AtomicU64::new(0);
    nodes.par_iter().try_for_each(|&id| -> Result<()> {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let data = octree.read_node(id)?;
        let keep = eligible(&octree.node_name(id), &data);
        // A node can hold millions of points: split inside it too.
        let hits: Vec<(usize, f32)> = (0..data.len())
            .into_par_iter()
            .with_min_len(CHUNK)
            .filter(|&i| keep[i])
            .map(|i| {
                let p = data.positions[i];
                let c = (((p[0] as f64 + offset[0] - origin[0]) / cell)
                    .round()
                    .max(0.0) as usize)
                    .min(cols - 1);
                let r = (((p[1] as f64 + offset[1] - origin[1]) / cell)
                    .round()
                    .max(0.0) as usize)
                    .min(rows - 1);
                (r * cols + c, p[2])
            })
            .collect();
        sample_points.fetch_add(hits.len() as u64, Ordering::Relaxed);
        let mut lowest = lowest.lock().unwrap_or_else(|e| e.into_inner());
        for (i, z) in hits {
            if lowest[i].is_nan() || z < lowest[i] {
                lowest[i] = z;
            }
        }
        drop(lowest);
        let seen = done.fetch_add(data.len() as u64, Ordering::AcqRel) + data.len() as u64;
        progress(seen, total);
        Ok(())
    })?;
    let raster_seconds = start.elapsed().as_secs_f64();
    let mut s = lowest.into_inner().unwrap();

    // Cloth on inverted heights, relative to the highest sample so f32 keeps
    // its precision whatever the global z. `s` becomes height above the lowest
    // inverted sample (NaN: no sample); a settled node is marked by INFINITY.
    let start = Instant::now();
    let zmax = s
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(f32::NEG_INFINITY, f32::max);
    if zmax == f32::NEG_INFINITY {
        return Err(Error::Invalid(
            "No eligible points to build the cloth.".into(),
        ));
    }
    s.par_iter_mut().for_each(|v| *v = zmax - *v);
    let top = s
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(0.0, f32::max)
        + 1.0;
    // Three height buffers: current, previous and a spare; the step runs in
    // place over `p`, rigidness ping-pongs between `p` and `spare`.
    let (mut h, mut p, mut spare) = (vec![top; n], vec![top; n], vec![0.0f32; n]);
    let mut iterations = 0;
    while iterations < MAX_ITERATIONS {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        iterations += 1;
        p.par_iter_mut()
            .zip(h.par_iter())
            .zip(s.par_iter_mut())
            .for_each(|((p, &h), s)| {
                if *s == f32::INFINITY {
                    *p = h;
                    return;
                }
                let v = (h + 0.99 * (h - *p) - 0.2 * 0.65 * 0.65).max(0.0);
                if v <= *s {
                    *p = *s;
                    *s = f32::INFINITY;
                } else {
                    *p = v;
                }
            });
        let mut in_p = true;
        for _ in 0..rigidness {
            if in_p {
                smooth(&p, &mut spare, &s, cols, rows);
            } else {
                smooth(&spare, &mut p, &s, cols, rows);
            }
            in_p = !in_p;
        }
        let next = if in_p { &p } else { &spare };
        let moved = (0..n)
            .into_par_iter()
            .filter(|&i| s[i] != f32::INFINITY)
            .map(|i| (next[i] - h[i]).abs() as f64)
            .reduce(|| 0.0, f64::max);
        if in_p {
            std::mem::swap(&mut h, &mut p);
        } else {
            std::mem::swap(&mut h, &mut spare);
            std::mem::swap(&mut spare, &mut p);
        }
        if moved < STOP {
            break;
        }
    }
    let base = offset[2] + zmax as f64;
    let terrain = terrain_of(h.iter().map(|&v| (base - v as f64) as f32).collect());
    let cloth_seconds = start.elapsed().as_secs_f64();

    // Second pass: height of the sample points over the settled cloth.
    let width = max_distance / 4.0;
    let bins = Mutex::new(vec![0u64; BINS]);
    let ground = AtomicU64::new(0);
    let measured: &[_] = if measure { &nodes } else { &[] };
    measured.par_iter().try_for_each(|&id| -> Result<()> {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let data = octree.read_node(id)?;
        let keep = eligible(&octree.node_name(id), &data);
        let mut local = vec![0u64; BINS];
        let mut near = 0;
        for (p, _) in data.positions.iter().zip(&keep).filter(|(_, &k)| k) {
            let (x, y) = (p[0] as f64 + offset[0], p[1] as f64 + offset[1]);
            let Some(t) = terrain.height(x, y) else {
                continue;
            };
            let over = p[2] as f64 + offset[2] - t;
            near += (over.abs() <= max_distance) as u64;
            let bin = ((over + 2.0 * max_distance) / width)
                .floor()
                .clamp(0.0, (BINS - 1) as f64);
            local[bin as usize] += 1;
        }
        ground.fetch_add(near, Ordering::Relaxed);
        let mut bins = bins.lock().unwrap_or_else(|e| e.into_inner());
        bins.iter_mut().zip(local).for_each(|(b, l)| *b += l);
        Ok(())
    })?;
    let stats = ClothStats {
        cols,
        rows,
        iterations,
        level,
        level_spacing: m.level_spacing(level),
        sample_points: sample_points.into_inner(),
        sample_ground: ground.into_inner(),
        residuals: bins.into_inner().unwrap(),
        raster_seconds,
        cloth_seconds,
    };
    Ok((terrain, stats))
}

/// One rigidness pass: each unsettled node moves half way to the mean of its
/// neighbours; settled nodes (`s` INFINITY) keep their height.
fn smooth(src: &[f32], dst: &mut [f32], s: &[f32], cols: usize, rows: usize) {
    dst.par_chunks_mut(cols).enumerate().for_each(|(r, row)| {
        for (c, out) in row.iter_mut().enumerate() {
            let i = r * cols + c;
            if s[i] == f32::INFINITY {
                *out = src[i];
                continue;
            }
            let (mut sum, mut k) = (0.0, 0.0);
            let mut add = |j: usize| {
                sum += src[j] - src[i];
                k += 1.0;
            };
            if c > 0 {
                add(i - 1);
            }
            if c + 1 < cols {
                add(i + 1);
            }
            if r > 0 {
                add(i - cols);
            }
            if r + 1 < rows {
                add(i + cols);
            }
            *out = src[i] + 0.5 * sum / k;
        }
    });
}

static TERRAINS: LazyLock<Mutex<HashMap<i64, Arc<Terrain>>>> = LazyLock::new(Default::default);

/// Registers (or with `None` drops) the terrain of ground model `model`.
/// ponytail: process-wide map; thread terrains through EditJobs if a
/// second scene ever runs in one process.
pub fn set_terrain(model: i64, terrain: Option<Arc<Terrain>>) {
    let mut map = TERRAINS.lock().unwrap_or_else(|e| e.into_inner());
    match terrain {
        Some(t) => map.insert(model, t),
        None => map.remove(&model),
    };
}

pub fn terrain(model: i64) -> Option<Arc<Terrain>> {
    TERRAINS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&model)
        .cloned()
}

/// Cloud local to ground file frame; `None` = the ground model's own cloud
/// (local + offset). `Some` = `inverse(file_to_world) · local_to_world(transform,
/// offset)`, column-major `m[col][row]` with the translation in `m[3]`,
/// applied to local positions.
pub type ToGround = Option<[[f64; 4]; 4]>;

/// Local position `p` of a cloud of offset `offset` in the ground file frame.
pub(crate) fn ground_point(offset: [f64; 3], to_ground: &ToGround, p: [f64; 3]) -> [f64; 3] {
    match to_ground {
        None => [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]],
        Some(m) => {
            std::array::from_fn(|r| m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r])
        }
    }
}

/// The points of `octree` whose height above `terrain` is within `range`
/// (inclusive); points outside the raster are never members. `progress`
/// counts points read.
pub fn hag_members(
    octree: &Octree,
    terrain: &Terrain,
    to_ground: ToGround,
    range: [f64; 2],
    eligible: Eligible,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<Members> {
    let offset = octree.metadata().offset;
    member_nodes(octree, eligible, cancel, progress, |p| {
        let g = ground_point(offset, &to_ground, p.map(f64::from));
        terrain
            .height(g[0], g[1])
            .is_some_and(|t| (range[0]..=range[1]).contains(&(g[2] - t)))
    })
}

/// The points of `octree` within `max_distance` of `terrain`, eligible
/// points only, at full resolution. `progress` counts points read.
pub fn ground_members(
    octree: &Octree,
    terrain: &Terrain,
    max_distance: f64,
    eligible: Eligible,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<Members> {
    let offset = octree.metadata().offset;
    member_nodes(octree, eligible, cancel, progress, |p| {
        terrain
            .height(p[0] as f64 + offset[0], p[1] as f64 + offset[1])
            .is_some_and(|t| (p[2] as f64 + offset[2] - t).abs() <= max_distance)
    })
}

/// Eligible points of every node for which `hit(local position)` holds.
fn member_nodes(
    octree: &Octree,
    eligible: Eligible,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
    hit: impl Fn([f32; 3]) -> bool + Sync,
) -> Result<Members> {
    let mut nodes = Vec::new();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        if octree.node(id).num_points > 0 {
            nodes.push(id);
        }
        stack.extend(octree.try_children(id)?);
    }
    let total = octree.metadata().points;
    let done = AtomicU64::new(0);
    let hits = nodes
        .par_iter()
        .map(|&id| {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let data = octree.read_node(id)?;
            let keep = eligible(&octree.node_name(id), &data);
            let found: Vec<u32> = (0..data.len())
                .into_par_iter()
                .with_min_len(CHUNK)
                .filter(|&i| keep[i] && hit(data.positions[i]))
                .map(|i| i as u32)
                .collect();
            let seen = done.fetch_add(data.len() as u64, Ordering::AcqRel) + data.len() as u64;
            progress(seen, total);
            Ok((octree.node_name(id), octree.node(id).num_points, found))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut members = Members::default();
    for (name, points, found) in hits {
        members.insert(&name, points, found);
    }
    Ok(members)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Terrain {
        Terrain {
            origin: [10.0, 20.0],
            cell: 2.0,
            cols: 2,
            rows: 2,
            z: vec![0.0, 1.0, 2.0, 3.0],
        }
    }

    #[test]
    fn height_is_bilinear_and_none_outside() {
        let t = grid();
        assert_eq!(t.height(11.0, 21.0), Some(1.5));
        assert_eq!(t.height(10.0, 20.0), Some(0.0));
        assert_eq!(t.height(12.0, 22.0), Some(3.0));
        assert_eq!(t.height(12.001, 21.0), None);
        assert_eq!(t.height(9.9, 21.0), None);
    }

    #[test]
    fn raster_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("g.raster");
        grid().write(&path).unwrap();
        assert_eq!(Terrain::read(&path).unwrap(), grid());
    }
}
