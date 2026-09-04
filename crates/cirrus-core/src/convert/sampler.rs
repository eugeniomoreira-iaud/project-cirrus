//! 128³ occupancy grid used to sample points from children into a parent node.

use crate::format::node::Aabb;

pub const GRID_SIZE: usize = 128;

const GRID_CELLS: usize = GRID_SIZE * GRID_SIZE * GRID_SIZE;
const GRID_WORDS: usize = GRID_CELLS / 64;

#[derive(Debug)]
pub struct OccupancyGrid {
    bits: Vec<u64>,
}

impl OccupancyGrid {
    pub fn new() -> Self {
        Self {
            bits: vec![0; GRID_WORDS],
        }
    }

    pub fn clear(&mut self) {
        self.bits.fill(0);
    }

    pub fn try_occupy(&mut self, bbox: &Aabb, local_pos: [f64; 3]) -> bool {
        let size = bbox.size();
        let mut index = 0;
        for axis in 0..3 {
            let edge = size[axis];
            let t = if edge > 0.0 {
                (local_pos[axis] - bbox.min[axis]) / edge
            } else {
                0.0
            };
            let cell = (t * GRID_SIZE as f64).floor();
            let cell = if cell.is_finite() { cell } else { 0.0 };
            let cell = cell.clamp(0.0, (GRID_SIZE - 1) as f64) as usize;
            index = index * GRID_SIZE + cell;
        }
        let word = index / 64;
        let bit = 1u64 << (index % 64);
        if self.bits[word] & bit != 0 {
            false
        } else {
            self.bits[word] |= bit;
            true
        }
    }
}

impl Default for OccupancyGrid {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::node::Aabb;

    fn unit_cube() -> Aabb {
        Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])
    }

    #[test]
    fn grid_has_one_bit_per_cell() {
        assert_eq!(GRID_SIZE, 128);
        assert_eq!(GRID_WORDS, 32_768);
        assert_eq!(OccupancyGrid::new().bits.len(), GRID_WORDS);
    }

    #[test]
    fn first_point_in_a_cell_is_kept() {
        let mut grid = OccupancyGrid::new();
        assert!(grid.try_occupy(&unit_cube(), [0.5, 0.5, 0.5]));
    }

    #[test]
    fn second_point_in_the_same_cell_is_rejected() {
        let mut grid = OccupancyGrid::new();
        let bbox = unit_cube();
        assert!(grid.try_occupy(&bbox, [0.5, 0.5, 0.5]));
        assert!(!grid.try_occupy(&bbox, [0.501, 0.501, 0.501]));
    }

    #[test]
    fn neighbouring_cells_are_kept() {
        let mut grid = OccupancyGrid::new();
        let bbox = unit_cube();
        let cell = 1.0 / GRID_SIZE as f64;
        assert!(grid.try_occupy(&bbox, [0.5, 0.5, 0.5]));
        assert!(grid.try_occupy(&bbox, [0.5 + cell, 0.5, 0.5]));
        assert!(grid.try_occupy(&bbox, [0.5, 0.5 + cell, 0.5]));
        assert!(grid.try_occupy(&bbox, [0.5, 0.5, 0.5 + cell]));
    }

    #[test]
    fn point_on_the_max_face_clamps_to_the_last_cell() {
        let mut grid = OccupancyGrid::new();
        let bbox = unit_cube();
        assert!(grid.try_occupy(&bbox, [1.0, 1.0, 1.0]));
        assert!(!grid.try_occupy(&bbox, [1.0 - 1e-9, 1.0 - 1e-9, 1.0 - 1e-9]));
    }

    #[test]
    fn clear_resets_the_grid() {
        let mut grid = OccupancyGrid::new();
        let bbox = unit_cube();
        assert!(grid.try_occupy(&bbox, [0.25, 0.25, 0.25]));
        assert!(!grid.try_occupy(&bbox, [0.25, 0.25, 0.25]));
        grid.clear();
        assert!(grid.try_occupy(&bbox, [0.25, 0.25, 0.25]));
    }
}
