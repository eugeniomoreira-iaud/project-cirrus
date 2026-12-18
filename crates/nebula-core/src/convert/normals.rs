//! PCA normals for the converter's normals pass: the eigenvector of the
//! smallest eigenvalue of each point's 16-point neighbourhood, searched over
//! the chunk's own points plus a halo from the neighbouring chunks.

use std::collections::HashMap;
use std::io::{BufReader, ErrorKind, Read, Write};
use std::path::Path;

use rayon::prelude::*;

use super::chunker::{cell_coords, cell_index, ChunkResult};
use super::memory::MemoryGate;
use super::progress::{check_cancel, CancelToken, Pass, ProgressFn, ProgressTracker};
use crate::edits::filter::{grid_by, k_nearest};
use crate::format::layout::RecordLayout;
use crate::format::metadata::Quantizer;
use crate::register::linalg::sym_eigen;
use crate::register::Vec3;
use crate::{Aabb, Result};

/// Neighbourhood size, the point itself included.
pub(crate) const NORMAL_K: usize = 16;

/// Scatter matrix (row-major) of `near` about its mean; `near` is non-empty.
fn covariance(near: &[Vec3]) -> [f64; 9] {
    let n = near.len() as f64;
    let mean = near
        .iter()
        .fold([0.0; 3], |m, p| [0, 1, 2].map(|a| m[a] + p[a] / n));
    let mut cov = [0.0; 9];
    for p in near {
        let d = [0, 1, 2].map(|a| p[a] - mean[a]);
        for (i, row) in cov.chunks_mut(3).enumerate() {
            for (j, x) in row.iter_mut().enumerate() {
                *x += d[i] * d[j];
            }
        }
    }
    cov
}

/// Eigenvalues of the neighbourhood covariance, descending; `[0; 3]` with
/// fewer than 3 points.
pub(crate) fn pca_eigenvalues(near: &[Vec3]) -> [f64; 3] {
    if near.len() < 3 {
        return [0.0; 3];
    }
    let (values, _) = sym_eigen(&covariance(near), 3);
    [2, 1, 0].map(|i| values[i].max(0.0))
}

/// (planarity, scatter) of descending eigenvalues; `None` when the largest is 0.
pub(crate) fn shape(eigen: [f64; 3]) -> Option<(f64, f64)> {
    (eigen[0] > 0.0).then(|| ((eigen[1] - eigen[2]) / eigen[0], eigen[2] / eigen[0]))
}

/// Unoriented unit normal (smallest-eigenvalue vector of the covariance of
/// `near`), or `[0.0; 3]` for fewer than 3 points or zero spread.
pub(crate) fn pca_normal(near: &[Vec3]) -> [f32; 3] {
    if near.len() < 3 {
        return [0.0; 3];
    }
    let cov = covariance(near);
    let (values, vectors) = sym_eigen(&cov, 3);
    if values.iter().sum::<f64>() <= 1e-18 {
        return [0.0; 3];
    }
    [vectors[0] as f32, vectors[1] as f32, vectors[2] as f32]
}

/// At most this many queries scan every point: cheaper than building a grid.
const SCAN_QUERIES: usize = 128;

/// `k_nearest` without a grid: the same hits in the same order.
fn scan_nearest(position: impl Fn(usize) -> Vec3, len: usize, i: usize) -> Vec<(f64, usize)> {
    let (p, k) = (position(i), NORMAL_K - 1);
    let mut best: Vec<(f64, usize)> = Vec::with_capacity(k + 1);
    for j in (0..len).filter(|&j| j != i) {
        let q = position(j);
        let d = (0..3)
            .map(|a| (p[a] - q[a]) * (p[a] - q[a]))
            .sum::<f64>()
            .sqrt();
        // Indices ascend, so an equal distance goes behind the ones held.
        if best.len() < k || d < best[k - 1].0 {
            best.insert(best.partition_point(|b| b.0 <= d), (d, j));
            best.truncate(k);
        }
    }
    best
}

/// Normals of the `todo` points of `owned` (in order), searching all of
/// `owned` and `halo`.
/// Also returns the indices of owned points whose 16th neighbour is farther
/// than their distance to a face of `cell` plus the halo's extent beyond it
/// (the halo is too thin).
pub(crate) fn estimate(
    owned: &[Vec3],
    halo: &[Vec3],
    cell: &Aabb,
    todo: &[usize],
) -> (Vec<[f32; 3]>, Vec<usize>) {
    let split = owned.len();
    let len = split + halo.len();
    let position = |j: usize| if j < split { owned[j] } else { halo[j - split] };
    // The halo's reach past the cell: the farthest halo point outside it.
    let reach = halo
        .iter()
        .map(|p| {
            (0..3)
                .map(|a| (cell.min[a] - p[a]).max(p[a] - cell.max[a]).max(0.0))
                .fold(0.0, f64::max)
        })
        .fold(0.0, f64::max);
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for j in 0..len {
        for (a, v) in position(j).into_iter().enumerate() {
            low[a] = low[a].min(v);
            high[a] = high[a].max(v);
        }
    }
    let edge = (0..3).map(|a| high[a] - low[a]).fold(0.0, f64::max);
    let grid = (todo.len() > SCAN_QUERIES).then(|| {
        let width = edge / (len as f64 / 4.0).cbrt();
        // A point alone, or all points equal, has no extent to cut into cells.
        let mut width = if width > 0.0 { width } else { 1.0 };
        let mut grid = grid_by(position, len, width);
        // A surface or a scanner's path fills little of its box: halve while
        // cells average over 2k points, to a floor coincident points cannot pass.
        while len > 2 * NORMAL_K * grid.len() && width > edge * 1e-6 && edge > 0.0 {
            width /= 2.0;
            grid = grid_by(position, len, width);
        }
        (grid, width)
    });
    let found: Vec<([f32; 3], bool)> = todo
        .par_iter()
        .with_min_len(if grid.is_some() { 64 } else { 1 })
        .map(|&i| {
            let p = owned[i];
            let others = match &grid {
                Some((grid, width)) => k_nearest(position, len, grid, *width, i, NORMAL_K - 1),
                None => scan_nearest(position, len, i),
            };
            let near: Vec<Vec3> = std::iter::once(p)
                .chain(others.iter().map(|&(_, j)| position(j)))
                .collect();
            let far = if others.len() < NORMAL_K - 1 {
                f64::INFINITY
            } else {
                others[NORMAL_K - 2].0
            };
            let face = (0..3)
                .map(|a| (p[a] - cell.min[a]).min(cell.max[a] - p[a]))
                .fold(f64::INFINITY, f64::min);
            (pca_normal(&near), far > face + reach)
        })
        .collect();
    let short = todo
        .iter()
        .zip(&found)
        .filter(|(_, (_, s))| *s)
        .map(|(&i, _)| i)
        .collect();
    (found.into_iter().map(|(n, _)| n).collect(), short)
}

/// Rewrites each chunk file's normal slots in place; progress in points.
pub(crate) fn normals_pass(
    chunks: &ChunkResult,
    cube_local: &Aabb,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    gate: &MemoryGate,
    cancel: &CancelToken,
    progress: ProgressFn,
) -> Result<()> {
    let total = chunks.cells.iter().map(|cell| cell.3).sum::<u64>();
    let tracker = ProgressTracker::new(Pass::Normals, total.max(1));
    let paths: HashMap<usize, &Path> = chunks
        .cells
        .iter()
        .map(|(index, _, path, _)| (*index, path.as_path()))
        .collect();
    // One chunk at a time, parallel inside `estimate`. A parallel loop here
    // deadlocks: a worker waiting on the inner loop steals another chunk and
    // blocks on the gate while still holding its own reservation.
    chunks.cells.iter().try_for_each(|cell| -> Result<()> {
        let (index, _, path, points) = cell;
        check_cancel(cancel)?;
        let file_bytes = super::validate_chunk_file(path, *points, layout.record_size)?;
        let need = (file_bytes as u64).saturating_add(points.saturating_mul(3 * 64));
        gate.acquire(need)?;
        let done = chunk_normals(
            *index,
            path,
            file_bytes,
            &paths,
            chunks.level,
            cube_local,
            layout,
            quantizer,
        );
        gate.release(need);
        done?;
        tracker.add(*points, progress);
        Ok(())
    })
}

/// Estimates one chunk's normals with a halo from its 26 neighbours and
/// writes them over the chunk file's normal slots.
#[allow(clippy::too_many_arguments)]
fn chunk_normals(
    index: usize,
    path: &Path,
    file_bytes: usize,
    paths: &HashMap<usize, &Path>,
    level: u32,
    cube_local: &Aabb,
    layout: &RecordLayout,
    quantizer: &Quantizer,
) -> Result<()> {
    let Some(normal_at) = layout.normal else {
        return Ok(());
    };
    let position = |record: &[u8]| -> Vec3 {
        let q = layout.position_of(record);
        [0, 1, 2].map(|a| q[a] as f64 * quantizer.scale[a])
    };
    let edge = cube_local.size()[0] / (1u64 << level) as f64;
    let (cx, cy, cz) = cell_coords(index, level);
    let coords = [cx, cy, cz].map(i64::from);
    let cell = Aabb::new(
        [0, 1, 2].map(|a| cube_local.min[a] + coords[a] as f64 * edge),
        [0, 1, 2].map(|a| cube_local.min[a] + (coords[a] + 1) as f64 * edge),
    );
    // A face with no chunk beyond it is the cloud's edge: no halo can help
    // there, so `estimate` searches as if the cell went on forever.
    let mut search = Aabb::new([f64::NEG_INFINITY; 3], [f64::INFINITY; 3]);
    let mut neighbours = Vec::new();
    let per_axis = 1i64 << level;
    for d in (0..27).map(|i| [i / 9 - 1, i / 3 % 3 - 1, i % 3 - 1]) {
        let c = [0, 1, 2].map(|a| coords[a] + d[a]);
        if d == [0; 3] || c.iter().any(|v| !(0..per_axis).contains(v)) {
            continue;
        }
        let index = cell_index(c[0] as u32, c[1] as u32, c[2] as u32, level);
        let Some(neighbour) = paths.get(&index) else {
            continue;
        };
        neighbours.push(*neighbour);
        for a in 0..3 {
            if d[a] < 0 {
                search.min[a] = cell.min[a];
            } else if d[a] > 0 {
                search.max[a] = cell.max[a];
            }
        }
    }

    let mut records = super::read_chunk_exact(path, file_bytes)?;
    let owned: Vec<Vec3> = records
        .chunks_exact(layout.record_size)
        .map(position)
        .collect();
    let cap = 2 * owned.len();
    let mut margin = edge / 64.0;
    let mut normals = vec![[0.0; 3]; owned.len()];
    let mut todo: Vec<usize> = (0..owned.len()).collect();
    loop {
        let halo = read_halo(
            &neighbours,
            &cell,
            margin,
            cap,
            layout.record_size,
            position,
        )?;
        let full = halo.len() >= cap;
        if full && margin > edge / 64.0 {
            // ponytail: a halo over the cap keeps the last complete one.
            break;
        }
        // Only the short points can change with a wider halo.
        let (found, short) = estimate(&owned, &halo, &search, &todo);
        for (&i, normal) in todo.iter().zip(found) {
            normals[i] = normal;
        }
        if short.is_empty() || full || margin >= edge / 4.0 {
            break;
        }
        todo = short;
        margin *= 2.0;
    }

    for (record, normal) in records.chunks_exact_mut(layout.record_size).zip(&normals) {
        for (a, value) in normal.iter().enumerate() {
            let at = normal_at + 4 * a;
            record[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    // Overwrite without truncating: neighbours may be reading this file for
    // their halos, and every position stays byte-identical.
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .write_all(&records)?;
    Ok(())
}

/// Points of `files` within `margin` of `cell`, at most `cap` of them.
fn read_halo(
    files: &[&Path],
    cell: &Aabb,
    margin: f64,
    cap: usize,
    record_size: usize,
    position: impl Fn(&[u8]) -> Vec3,
) -> Result<Vec<Vec3>> {
    let mut halo = Vec::new();
    let mut record = vec![0u8; record_size];
    for path in files {
        let mut file = BufReader::new(std::fs::File::open(path)?);
        loop {
            match file.read_exact(&mut record) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
            let p = position(&record);
            if (0..3).all(|a| p[a] >= cell.min[a] - margin && p[a] <= cell.max[a] + margin) {
                if halo.len() == cap {
                    return Ok(halo);
                }
                halo.push(p);
            }
        }
    }
    Ok(halo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn features(pts: &[Vec3]) -> (f64, f64) {
        shape(pca_eigenvalues(pts)).unwrap()
    }

    #[test]
    fn eigen_features_separate_plane_line_blob() {
        let mut r = lcg(7);
        let plane: Vec<Vec3> = (0..16)
            .map(|i| {
                [
                    (i % 4) as f64 * 0.5,
                    (i / 4) as f64 * 0.5,
                    (r() - 0.5) * 0.01,
                ]
            })
            .collect();
        let (pl, sc) = features(&plane);
        assert!(pl > 0.9 && sc < 0.01, "plane {pl} {sc}");
        let line: Vec<Vec3> = (0..16)
            .map(|_| [r() * 2.0, (r() - 0.5) * 0.01, (r() - 0.5) * 0.01])
            .collect();
        let (pl, sc) = features(&line);
        assert!(pl < 0.1 && sc < 0.01, "line {pl} {sc}");
        let blob: Vec<Vec3> = (0..16)
            .map(|_| {
                let mut g = || (0..12).map(|_| r()).sum::<f64>() - 6.0;
                [g(), g(), g()]
            })
            .collect();
        let (pl, sc) = features(&blob);
        assert!(sc > 0.2 && pl < 0.3, "blob {pl} {sc}");
        assert_eq!(pca_eigenvalues(&plane[..2]), [0.0; 3]);
        assert!(shape([0.0; 3]).is_none());
    }

    fn lcg(seed: u64) -> impl FnMut() -> f64 {
        let mut state = seed;
        move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn all(len: usize) -> Vec<usize> {
        (0..len).collect()
    }

    fn dot(n: [f32; 3], v: [f64; 3]) -> f64 {
        (0..3).map(|a| n[a] as f64 * v[a]).sum()
    }

    fn unit(v: [f64; 3]) -> [f64; 3] {
        let l = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        v.map(|x| x / l)
    }

    fn plane_points() -> Vec<Vec3> {
        let mut r = lcg(1);
        (0..100)
            .map(|_| {
                let (x, y) = (r(), r());
                [x, y, 0.3 * x + 0.1 * y + (r() - 0.5) * 0.002]
            })
            .collect()
    }

    #[test]
    fn pca_normal_of_a_plane() {
        let n = pca_normal(&plane_points());
        assert!(dot(n, unit([-0.3, -0.1, 1.0])).abs() > 0.999, "{n:?}");
        assert_eq!(pca_normal(&[[0.0; 3], [1.0, 0.0, 0.0]]), [0.0; 3]);
        assert_eq!(pca_normal(&[[0.37, 0.11, 0.2]; 100]), [0.0; 3]);
    }

    #[test]
    fn pca_normal_of_an_edge() {
        let mut pts = Vec::new();
        for i in 0..=50 {
            for j in 0..=50 {
                let (a, b) = (i as f64 * 0.01, j as f64 * 0.01);
                pts.push([a, b, 0.0]); // floor, x >= 0
                pts.push([0.0, b, a]); // wall, z >= 0
            }
        }
        let cell = Aabb::new([-1.0; 3], [1.0; 3]);
        let (normals, _) = estimate(&pts, &[], &cell, &all(pts.len()));
        for (p, n) in pts.iter().zip(&normals) {
            let len = dot(*n, [n[0] as f64, n[1] as f64, n[2] as f64]).sqrt();
            assert!(len == 0.0 || (len - 1.0).abs() < 1e-5, "{n:?}");
            if (p[1] - 0.25).abs() < 1e-9 && (p[0] - 0.1).abs() < 1e-9 && p[2] == 0.0 {
                assert!(dot(*n, [0.0, 0.0, 1.0]).abs() > 0.99, "floor {n:?}");
            }
            if (p[1] - 0.25).abs() < 1e-9 && (p[2] - 0.1).abs() < 1e-9 && p[0] == 0.0 {
                assert!(dot(*n, [1.0, 0.0, 0.0]).abs() > 0.99, "wall {n:?}");
            }
        }
    }

    #[test]
    fn normals_are_not_oriented() {
        let pts = plane_points();
        let cell = Aabb::new([-1.0; 3], [2.0; 3]);
        let (normals, _) = estimate(&pts, &[], &cell, &all(pts.len()));
        let width = 0.1;
        let grid = grid_by(|j| pts[j], pts.len(), width);
        for (i, n) in normals.iter().enumerate() {
            let near: Vec<Vec3> = std::iter::once(pts[i])
                .chain(
                    k_nearest(|j| pts[j], pts.len(), &grid, width, i, NORMAL_K - 1)
                        .into_iter()
                        .map(|(_, j)| pts[j]),
                )
                .collect();
            assert_eq!(*n, pca_normal(&near));
        }
    }

    #[test]
    fn halo_matches_the_whole_cloud() {
        let mut r = lcg(7);
        let all: Vec<Vec3> = (0..20_000)
            .map(|_| [r() * 2.0 - 1.0, r() - 0.5, 0.0])
            .collect();
        let (left, right): (Vec<Vec3>, Vec<Vec3>) = all.iter().partition(|p| p[0] < 0.0);
        let cell = Aabb::new([-10.0; 3], [0.0, 10.0, 10.0]);
        let whole = Aabb::new([-10.0; 3], [10.0; 3]);
        let (want, _) = estimate(&all, &[], &whole, &self::all(all.len()));
        let want: Vec<[f32; 3]> = all
            .iter()
            .zip(&want)
            .filter(|(p, _)| p[0] < 0.0)
            .map(|(_, n)| *n)
            .collect();

        let halo: Vec<Vec3> = right.iter().copied().filter(|p| p[0] < 0.1).collect();
        let (got, short) = estimate(&left, &halo, &cell, &self::all(left.len()));
        assert!(short.is_empty(), "{}", short.len());
        for (g, w) in got.iter().zip(&want) {
            for a in 0..3 {
                assert!((g[a] - w[a]).abs() < 1e-6, "{g:?} {w:?}");
            }
        }

        // No halo: exactly the points nearer the face than their 16th neighbour.
        let (_, short) = estimate(&left, &[], &cell, &self::all(left.len()));
        let grid = grid_by(|j| left[j], left.len(), 0.05);
        let expect: Vec<usize> = (0..left.len())
            .filter(|&i| {
                let d = k_nearest(|j| left[j], left.len(), &grid, 0.05, i, NORMAL_K - 1);
                d[NORMAL_K - 2].0 > -left[i][0]
            })
            .collect();
        assert!(!expect.is_empty());
        assert_eq!(short, expect);
    }

    /// Fails instead of hanging when `work` stalls.
    fn within_five_minutes<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(work()));
        rx.recv_timeout(std::time::Duration::from_secs(300))
            .expect("stalled or panicked")
    }

    #[test]
    fn dense_clump_with_far_outliers_is_fast_and_exact() {
        // A SLAM chunk in small: almost every point in one patch of a wide box,
        // some of them exact duplicates.
        let mut r = lcg(3);
        let mut pts: Vec<Vec3> = (0..200_000)
            .map(|_| [r(), r(), (r() * 8.0).floor() / 1000.0])
            .collect();
        pts.extend_from_within(..100);
        pts.extend([[1e3, 0.0, 0.0], [0.0, 1e3, 0.0], [0.0, 0.0, 1e3]]);
        pts.extend([[0.5; 3]; 40]);
        let shared = pts.clone();
        let normals = within_five_minutes(move || {
            let cell = Aabb::new([f64::NEG_INFINITY; 3], [f64::INFINITY; 3]);
            estimate(&shared, &[], &cell, &all(shared.len())).0
        });
        // A retry's few points take the scan, not the grid: same normals.
        let few: Vec<usize> = (200_000..pts.len()).collect();
        let cell = Aabb::new([f64::NEG_INFINITY; 3], [f64::INFINITY; 3]);
        assert!(few.len() > SCAN_QUERIES);
        for few in few.chunks(SCAN_QUERIES) {
            for (&i, n) in few.iter().zip(estimate(&pts, &[], &cell, few).0) {
                assert_eq!(n, normals[i], "point {i}");
            }
        }
        for i in (0..pts.len()).step_by(9973).chain(200_098..200_106) {
            let mut others: Vec<(f64, usize)> = (0..pts.len())
                .filter(|&j| j != i)
                .map(|j| {
                    let d2: f64 = (0..3).map(|a| (pts[i][a] - pts[j][a]).powi(2)).sum();
                    (d2.sqrt(), j)
                })
                .collect();
            others.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let near: Vec<Vec3> = std::iter::once(pts[i])
                .chain(others[..NORMAL_K - 1].iter().map(|&(_, j)| pts[j]))
                .collect();
            assert_eq!(normals[i], pca_normal(&near), "point {i}");
        }
    }

    #[test]
    fn normals_pass_with_room_for_one_chunk_finishes() {
        use crate::convert::chunker::AttrStats;
        let dir = tempfile::tempdir().unwrap();
        let layout = RecordLayout {
            record_size: 24,
            position: 0,
            rgb: None,
            intensity: None,
            normal: Some(12),
            classification: None,
            extras: Vec::new(),
        };
        let per_cell = 3000usize;
        let mut r = lcg(5);
        let cells: Vec<_> = (0..8)
            .map(|index| {
                let (x, y, z) = cell_coords(index, 1);
                let mut bytes = Vec::new();
                for _ in 0..per_cell {
                    for c in [x, y, z] {
                        bytes.extend((((c as f64 + r()) * 1000.0) as i32).to_le_bytes());
                    }
                    bytes.extend([0; 12]);
                }
                let path = dir.path().join(format!("r{index}.bin"));
                std::fs::write(&path, bytes).unwrap();
                (index, format!("r{index}"), path, per_cell as u64)
            })
            .collect();
        let chunks = ChunkResult {
            level: 1,
            cells,
            stats: AttrStats::new(0),
            observed_points: 8 * per_cell as u64,
        };
        let quantizer = Quantizer {
            offset: [0.0; 3],
            scale: [0.001; 3],
        };
        let budget = (per_cell * (24 + 3 * 64) * 3 / 2) as u64;
        within_five_minutes(move || {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(4)
                .build()
                .unwrap();
            for _ in 0..20 {
                pool.install(|| {
                    normals_pass(
                        &chunks,
                        &Aabb::new([0.0; 3], [2.0; 3]),
                        &layout,
                        &quantizer,
                        &MemoryGate::new(budget),
                        &CancelToken::default(),
                        &|_| {},
                    )
                })
                .unwrap();
            }
            drop(dir);
        });
    }
}
