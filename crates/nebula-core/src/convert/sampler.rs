//! 128³ occupancy grid used to sample points from children into a parent node.

use crate::format::node::Aabb;

pub const GRID_SIZE: usize = 128;

const GRID_CELLS: usize = GRID_SIZE * GRID_SIZE * GRID_SIZE;
const GRID_WORDS: usize = GRID_CELLS / 64;

#[derive(Debug, Clone, Copy)]
pub(crate) struct GridConfig {
    resolution: usize,
    classification_scale: f64,
    words: usize,
    bytes: u64,
}

impl GridConfig {
    pub(crate) fn for_spacing(cube_edge: f64, spacing: f64, budget: u64) -> crate::Result<Self> {
        let ratio = cube_edge / spacing;
        let resolution = ratio.ceil().max(1.0);
        if !ratio.is_finite() || ratio < 0.0 || resolution > usize::MAX as f64 {
            return Err(crate::Error::OutOfMemory {
                needed: u64::MAX,
                budget,
            });
        }

        let resolution = resolution as u64;
        let cells = resolution
            .checked_mul(resolution)
            .and_then(|square| square.checked_mul(resolution))
            .ok_or(crate::Error::OutOfMemory {
                needed: u64::MAX,
                budget,
            })?;
        let words =
            cells
                .checked_add(63)
                .map(|value| value / 64)
                .ok_or(crate::Error::OutOfMemory {
                    needed: u64::MAX,
                    budget,
                })?;
        let bytes = words.checked_mul(8).ok_or(crate::Error::OutOfMemory {
            needed: u64::MAX,
            budget,
        })?;
        if bytes > budget {
            return Err(crate::Error::OutOfMemory {
                needed: bytes,
                budget,
            });
        }

        Ok(GridConfig {
            resolution: resolution as usize,
            classification_scale: ratio,
            words: usize::try_from(words).map_err(|_| crate::Error::OutOfMemory {
                needed: bytes,
                budget,
            })?,
            bytes,
        })
    }

    pub(crate) fn bytes(self) -> u64 {
        self.bytes
    }
}

impl Default for GridConfig {
    fn default() -> Self {
        GridConfig {
            resolution: GRID_SIZE,
            classification_scale: GRID_SIZE as f64,
            words: GRID_WORDS,
            bytes: (GRID_WORDS * std::mem::size_of::<u64>()) as u64,
        }
    }
}

#[derive(Debug)]
pub struct OccupancyGrid {
    bits: Vec<u64>,
    resolution: usize,
    classification_scale: f64,
}

impl OccupancyGrid {
    pub fn new() -> Self {
        Self::from_config(GridConfig::default())
    }

    pub(crate) fn from_config(config: GridConfig) -> Self {
        Self {
            bits: vec![0; config.words],
            resolution: config.resolution,
            classification_scale: config.classification_scale,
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
            let cell = (t * self.classification_scale).floor();
            let cell = if cell.is_finite() { cell } else { 0.0 };
            let cell = cell.clamp(0.0, (self.resolution - 1) as f64) as usize;
            index = index * self.resolution + cell;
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

    #[test]
    fn configured_grid_classifies_with_exact_unrounded_ratio() {
        let config = GridConfig::for_spacing(1.0, 0.3, 8).unwrap();
        assert_eq!(config.resolution, 4);
        let mut grid = OccupancyGrid::from_config(config);
        let bbox = unit_cube();

        assert!(grid.try_occupy(&bbox, [0.1, 0.1, 0.1]));
        assert!(!grid.try_occupy(&bbox, [0.26, 0.26, 0.26]));
    }

    #[test]
    fn configured_grid_rejects_allocation_beyond_budget() {
        let error = GridConfig::for_spacing(10.0, 0.001, 1_000_000).unwrap_err();
        assert!(matches!(
            error,
            crate::Error::OutOfMemory {
                needed,
                budget: 1_000_000
            } if needed > 1_000_000
        ));
    }
}
