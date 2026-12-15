//! Contour lines traced on a [`Terrain`] raster: marching squares per cell,
//! segments chained into polylines by the grid edge they cross.

use crate::ground::Terrain;
use rayon::prelude::*;
use std::collections::HashMap;

/// One contour polyline in file coordinates; `z == level` on every vertex.
/// A closed polyline does not repeat its first vertex.
#[derive(Clone, Debug, PartialEq)]
pub struct Contour {
    pub level: f64,
    pub index: bool,
    pub closed: bool,
    pub points: Vec<[f64; 3]>,
}

/// Raster min and max, for the `auto` range.
pub fn z_range(terrain: &Terrain) -> [f64; 2] {
    let mut r = [f64::INFINITY, f64::NEG_INFINITY];
    for &z in terrain.z.iter().filter(|z| z.is_finite()) {
        r = [r[0].min(z as f64), r[1].max(z as f64)];
    }
    r
}

struct Seg {
    k: i64,
    /// Grid-edge keys at the two ends.
    e: [u64; 2],
    p: [[f64; 2]; 2],
}

const NONE: u32 = u32::MAX;

/// Levels `k · interval` in world z inside `range` (world z too); index
/// contours when `k % index_every == 0`. The terrain is in file coordinates,
/// where world z = file z + `z_shift`, so a level sits at `k · interval -
/// z_shift` and the contour points carry that file z.
pub fn contours(
    terrain: &Terrain,
    interval: f64,
    index_every: u32,
    range: [f64; 2],
    z_shift: f64,
) -> Vec<Contour> {
    let (cols, rows) = (terrain.cols, terrain.rows);
    if cols < 2
        || rows < 2
        || interval <= 0.0
        || !interval.is_finite()
        || !range[0].is_finite()
        || !range[1].is_finite()
        || range[0] > range[1]
    {
        return Vec::new();
    }
    // Tolerance so a bound that is a multiple of the interval keeps its level.
    let kmin = (range[0] / interval - 1e-9).ceil() as i64;
    let kmax = (range[1] / interval + 1e-9).floor() as i64;
    let mut segs: Vec<Seg> = (0..rows - 1)
        .into_par_iter()
        .flat_map_iter(|r| {
            let mut out = Vec::new();
            for c in 0..cols - 1 {
                cell(terrain, c, r, interval, z_shift, kmin, kmax, &mut out);
            }
            out
        })
        .collect();
    segs.par_sort_unstable_by_key(|s| s.k);
    let mut groups = Vec::new();
    let mut i = 0;
    while i < segs.len() {
        let j = i + segs[i..].partition_point(|s| s.k == segs[i].k);
        groups.push(&segs[i..j]);
        i = j;
    }
    let index_every = index_every.max(1) as i64;
    groups
        .par_iter()
        .flat_map_iter(|g| {
            let k = g[0].k;
            let (level, index) = (
                k as f64 * interval - z_shift,
                k.rem_euclid(index_every) == 0,
            );
            chain(g)
                .into_iter()
                .map(move |(pts, closed)| Contour {
                    level,
                    index,
                    closed,
                    points: pts.into_iter().map(|p| [p[0], p[1], level]).collect(),
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn cell(
    t: &Terrain,
    c: usize,
    r: usize,
    interval: f64,
    z_shift: f64,
    kmin: i64,
    kmax: i64,
    out: &mut Vec<Seg>,
) {
    let n = t.cols;
    let i = r * n + c;
    // Corners around the cell: a (c,r), b (c+1,r), cc (c+1,r+1), d (c,r+1).
    let z = [t.z[i], t.z[i + 1], t.z[i + n + 1], t.z[i + n]].map(f64::from);
    if z.iter().any(|v| !v.is_finite()) {
        return;
    }
    let lo = z.iter().cloned().fold(f64::INFINITY, f64::min);
    let hi = z.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let mean = z.iter().sum::<f64>() / 4.0;
    // Edge `e` joins corner e and e+1: key (cell of its first node, kind).
    let nodes = [(c, r), (c + 1, r), (c + 1, r + 1), (c, r + 1)];
    let edge = |e: usize| -> (u64, [(usize, usize); 2]) {
        let (n0, n1) = (nodes[e], nodes[(e + 1) % 4]);
        let (f, s) = if (n0.1, n0.0) <= (n1.1, n1.0) {
            (n0, n1)
        } else {
            (n1, n0)
        };
        let kind = u64::from(f.0 == s.0); // 1 = vertical
        (((f.1 * n + f.0) as u64) * 2 + kind, [f, s])
    };
    let mut k = (((lo + z_shift) / interval).floor() as i64).max(kmin - 1);
    while (k as f64) * interval - z_shift <= lo {
        k += 1;
    }
    k = k.max(kmin);
    while k <= kmax && (k as f64) * interval - z_shift <= hi {
        let level = k as f64 * interval - z_shift;
        let above = z.map(|v| v >= level);
        let cross = |e: usize| above[e] != above[(e + 1) % 4];
        let point = |e: usize| -> (u64, [f64; 2]) {
            let (key, [f, s]) = edge(e);
            let at = |p: (usize, usize)| t.z[p.1 * n + p.0] as f64;
            let (a, b) = (at(f), at(s));
            let u = (level - a) / (b - a);
            let x = t.origin[0] + (f.0 as f64 + u * (s.0 as f64 - f.0 as f64)) * t.cell;
            let y = t.origin[1] + (f.1 as f64 + u * (s.1 as f64 - f.1 as f64)) * t.cell;
            (key, [x, y])
        };
        let mut push = |e0: usize, e1: usize| {
            let (k0, p0) = point(e0);
            let (k1, p1) = point(e1);
            out.push(Seg {
                k,
                e: [k0, k1],
                p: [p0, p1],
            });
        };
        let crossing: Vec<usize> = (0..4).filter(|&e| cross(e)).collect();
        if crossing.len() == 2 {
            push(crossing[0], crossing[1]);
        } else if crossing.len() == 4 {
            // Saddle: mean at/above the level cuts off the below corners,
            // otherwise the above corners. Corner q lies between edges q-1, q.
            let cut = mean >= level;
            for (q, &up) in above.iter().enumerate() {
                if up != cut {
                    push((q + 3) % 4, q);
                }
            }
        }
        k += 1;
    }
}

/// Chains one level's segments; returns (points, closed).
fn chain(segs: &[Seg]) -> Vec<(Vec<[f64; 2]>, bool)> {
    let mut at: HashMap<u64, [u32; 2]> = HashMap::with_capacity(segs.len() * 2);
    for (i, s) in segs.iter().enumerate() {
        for key in s.e {
            let slot = at.entry(key).or_insert([NONE; 2]);
            slot[usize::from(slot[0] != NONE)] = i as u32;
        }
    }
    let mut seen = vec![false; segs.len()];
    let mut out = Vec::new();
    // Open lines first (start at an edge used once), then closed loops.
    let mut starts: Vec<(usize, usize)> = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        for end in 0..2 {
            if at[&s.e[end]][1] == NONE {
                starts.push((i, end));
            }
        }
    }
    starts.extend((0..segs.len()).map(|i| (i, 0)));
    for (i, end) in starts {
        if seen[i] {
            continue;
        }
        let (mut cur, mut from) = (i, end);
        let mut pts = vec![segs[i].p[from]];
        let closed = loop {
            seen[cur] = true;
            let to = 1 - from;
            pts.push(segs[cur].p[to]);
            let [a, b] = at[&segs[cur].e[to]];
            let next = if a as usize == cur { b } else { a };
            if next == NONE {
                break false;
            }
            let next = next as usize;
            if seen[next] {
                break true;
            }
            from = usize::from(segs[next].e[1] == segs[cur].e[to]);
            cur = next;
        };
        pts.dedup();
        if closed {
            pts.pop();
            while pts.len() > 1 && pts[0] == pts[pts.len() - 1] {
                pts.pop();
            }
        }
        if pts.len() >= if closed { 3 } else { 2 } {
            out.push((pts, closed));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raster(cols: usize, rows: usize, cell: f64, f: impl Fn(f64, f64) -> f64) -> Terrain {
        let mut z = Vec::with_capacity(cols * rows);
        for r in 0..rows {
            for c in 0..cols {
                z.push(f(c as f64 * cell, r as f64 * cell) as f32);
            }
        }
        Terrain {
            origin: [0.0, 0.0],
            cell,
            cols,
            rows,
            z,
        }
    }

    fn cone() -> Terrain {
        raster(101, 101, 0.5, |x, y| {
            20.0 - ((x - 25.0).powi(2) + (y - 25.0).powi(2)).sqrt()
        })
    }

    #[test]
    fn cone_gives_closed_concentric_contours() {
        let cs = contours(&cone(), 1.0, 5, [12.5, 19.5], 0.0);
        assert_eq!(cs.len(), 7);
        for (i, c) in cs.iter().enumerate() {
            let level = 13.0 + i as f64;
            assert_eq!(c.level, level);
            assert!(c.closed);
            assert_eq!(c.index, level == 15.0);
            for p in &c.points {
                let d = ((p[0] - 25.0).powi(2) + (p[1] - 25.0).powi(2)).sqrt();
                assert!((d - (20.0 - level)).abs() < 0.05, "{d} at level {level}");
            }
        }
    }

    #[test]
    fn every_vertex_is_on_the_raster_at_its_level() {
        let wave = raster(60, 60, 0.2, |x, y| x.sin() * y.cos());
        for t in [cone(), wave] {
            let r = z_range(&t);
            let cs = contours(&t, 0.1, 5, r, 0.0);
            assert!(!cs.is_empty());
            for c in &cs {
                for p in &c.points {
                    let h = t.height(p[0], p[1]).expect("inside raster");
                    assert!((h - c.level).abs() < 0.001, "{h} vs {}", c.level);
                    assert_eq!(p[2], c.level);
                }
            }
        }
    }

    fn pair(z: [f32; 4]) -> Vec<Contour> {
        let t = Terrain {
            origin: [0.0, 0.0],
            cell: 1.0,
            cols: 2,
            rows: 2,
            z: z.to_vec(),
        };
        contours(&t, 0.5, 5, [0.5, 0.5], 0.0)
    }

    fn ends(c: &Contour) -> Vec<[f64; 2]> {
        let mut e: Vec<[f64; 2]> = c.points.iter().map(|p| [p[0], p[1]]).collect();
        e.sort_by(|a, b| a.partial_cmp(b).unwrap());
        e
    }

    #[test]
    fn saddle_cells_follow_the_cell_mean() {
        // Nodes row-major: (0,0) (1,0) (0,1) (1,1); above corners are (1,0), (0,1).
        // Mean >= level: each below corner is cut off by its own segment.
        for z in [[0.0, 1.0, 1.0, 0.0], [0.0, 1.0, 1.0, 0.2]] {
            let cs = pair(z);
            assert_eq!(cs.len(), 2);
            let near_origin = cs.iter().find(|c| ends(c)[0] == [0.0, 0.5]).unwrap();
            assert_eq!(ends(near_origin), vec![[0.0, 0.5], [0.5, 0.0]]);
            assert_eq!(
                cs.iter()
                    .filter(|c| c.points.iter().all(|p| p[0] > 0.0 && p[1] > 0.0))
                    .count(),
                1
            );
        }
        // Mean below: each above corner is cut off instead.
        let cs = pair([0.0, 0.9, 0.9, 0.0]);
        assert_eq!(cs.len(), 2);
        let b = cs
            .iter()
            .find(|c| c.points.iter().any(|p| p[0] > 0.5 && p[1] < 0.5))
            .unwrap();
        let [p0, p1] = [b.points[0], b.points[1]];
        let want = [[0.5 / 0.9, 0.0], [1.0, 1.0 - 0.5 / 0.9]];
        for w in want {
            assert!([p0, p1]
                .iter()
                .any(|p| (p[0] - w[0]).abs() < 1e-6 && (p[1] - w[1]).abs() < 1e-6));
        }
    }

    #[test]
    fn range_bounds_are_tolerant_and_bad_input_is_empty() {
        let t = cone();
        // 0.1 * 3 != 0.3 in floating point; the level at the bound must stay.
        let cs = contours(&t, 0.1, 5, [12.3, 12.3], 0.0);
        assert_eq!(cs.len(), 1);
        for range in [[f64::NAN, 15.0], [12.0, f64::INFINITY], [15.0, 12.0]] {
            assert!(contours(&t, 1.0, 5, range, 0.0).is_empty());
        }
        assert!(contours(&t, f64::NAN, 5, [12.0, 15.0], 0.0).is_empty());
    }

    #[test]
    fn plateau_at_a_level_gives_one_outline() {
        let t = raster(20, 20, 1.0, |x, y| {
            if (5.0..=12.0).contains(&x) && (5.0..=12.0).contains(&y) {
                10.0
            } else {
                9.0
            }
        });
        for level in [10.0, 9.5] {
            let cs = contours(&t, 0.5, 5, [level, level], 0.0);
            assert_eq!(cs.len(), 1, "level {level}");
            let c = &cs[0];
            assert!(c.closed);
            let n = c.points.len();
            for i in 0..n {
                assert_ne!(c.points[i], c.points[(i + 1) % n], "level {level}");
            }
        }
    }

    #[test]
    fn tilted_plane_gives_open_lines() {
        let t = raster(41, 31, 0.5, |x, _| 0.1 * x);
        let cs = contours(&t, 0.25, 5, z_range(&t), 0.0);
        assert!(!cs.is_empty());
        for c in &cs {
            assert!(!c.closed);
            assert!(c
                .points
                .iter()
                .all(|p| (p[0] - c.points[0][0]).abs() < 1e-9));
            let ys: Vec<f64> = [c.points[0][1], c.points[c.points.len() - 1][1]].to_vec();
            assert!(ys.contains(&0.0) && ys.contains(&15.0));
        }
    }

    #[test]
    #[ignore]
    fn sixteen_million_cells_under_a_second() {
        let t = raster(4000, 4000, 1.0, |x, y| {
            20.0 - 0.01 * ((x - 2000.0).powi(2) + (y - 2000.0).powi(2)).sqrt()
        });
        let r = z_range(&t);
        let start = std::time::Instant::now();
        let cs = contours(&t, 0.5, 5, r, 0.0);
        let dt = start.elapsed();
        eprintln!("contours: {} in {dt:?}", cs.len());
        assert!(dt.as_secs_f64() < 1.0, "{dt:?}");
    }
}
