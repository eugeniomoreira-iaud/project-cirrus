//! Uniform hash grid over world points, shared by registration and filters.

use std::collections::HashMap;

pub(crate) type Grid = HashMap<[i64; 3], Vec<u32>>;

pub(crate) fn key(p: [f64; 3], cell: f64) -> [i64; 3] {
    p.map(|v| (v / cell).floor() as i64)
}

pub(crate) fn build_grid(points: &[[f64; 3]], cell: f64) -> Grid {
    let mut grid = Grid::new();
    for (i, &p) in points.iter().enumerate() {
        grid.entry(key(p, cell)).or_default().push(i as u32);
    }
    grid
}

/// Indices of the points in the 27 cells around `p`, which hold every point
/// within one `cell` of it.
pub(crate) fn around<'a>(
    grid: &'a Grid,
    cell: f64,
    p: [f64; 3],
) -> impl Iterator<Item = usize> + 'a {
    let c = key(p, cell);
    (-1..=1).flat_map(move |dx| {
        (-1..=1).flat_map(move |dy| {
            (-1..=1).flat_map(move |dz| {
                grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz])
                    .into_iter()
                    .flatten()
                    .map(|&j| j as usize)
            })
        })
    })
}

/// The point of `points` (on `grid`, cell at least `within`) nearest to `p`
/// and within `within`; ties go to the lower index.
pub(crate) fn nearest(
    grid: &Grid,
    cell: f64,
    points: &[[f64; 3]],
    p: [f64; 3],
    within: f64,
) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;
    for j in around(grid, cell, p) {
        let d = [
            p[0] - points[j][0],
            p[1] - points[j][1],
            p[2] - points[j][2],
        ];
        let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
        if d2 <= within * within && best.is_none_or(|(b, bj)| d2 < b || (d2 == b && j < bj)) {
            best = Some((d2, j));
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_breaks_ties_and_respects_within() {
        let points = [
            [0.0, 0.0, 0.05],
            [0.05, 0.0, 0.0],
            [0.0, 0.05, 0.0],
            [0.2, 0.0, 0.0],
        ];
        let grid = build_grid(&points, 0.1);
        let o = [0.0; 3];
        assert_eq!(nearest(&grid, 0.1, &points, o, 0.1), Some(0));
        assert_eq!(nearest(&grid, 0.1, &points, o, 0.04), None);
        assert_eq!(nearest(&grid, 0.1, &points, [0.19, 0.0, 0.0], 0.1), Some(3));
        let mut near: Vec<_> = around(&grid, 0.1, o).collect();
        near.sort_unstable();
        assert_eq!(near, [0, 1, 2]);
    }
}
