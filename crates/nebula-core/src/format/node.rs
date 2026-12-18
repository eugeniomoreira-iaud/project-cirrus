//! Node identity, axis-aligned boxes, and the per-node snapshot returned by the reader.

/// Index of a node inside `Octree`'s internal node table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub u32);

/// Kind of `hierarchy.bin` record.
///
/// Defined here rather than in `format::hierarchy` because `Node` needs it;
/// `format::hierarchy` re-exports it under the name the format documentation uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType {
    Normal = 0,
    Leaf = 1,
    Proxy = 2,
}

/// Axis-aligned bounding box in global f64 coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    pub fn new(min: [f64; 3], max: [f64; 3]) -> Self {
        Aabb { min, max }
    }

    pub fn size(&self) -> [f64; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }

    pub fn center(&self) -> [f64; 3] {
        [
            (self.min[0] + self.max[0]) * 0.5,
            (self.min[1] + self.max[1]) * 0.5,
            (self.min[2] + self.max[2]) * 0.5,
        ]
    }

    /// `min <= p <= max` on all axes.
    pub fn contains(&self, p: [f64; 3]) -> bool {
        (0..3).all(|i| p[i] >= self.min[i] && p[i] <= self.max[i])
    }

    /// The boxes overlap or touch.
    pub fn intersects(&self, other: &Aabb) -> bool {
        (0..3).all(|i| self.min[i] <= other.max[i] && other.min[i] <= self.max[i])
    }

    /// Grown by `margin` on every side.
    pub fn expanded(&self, margin: f64) -> Aabb {
        Aabb {
            min: self.min.map(|v| v - margin),
            max: self.max.map(|v| v + margin),
        }
    }

    /// Box of child `index`, using Potree's `createChildAABB` bit order:
    /// bit2 = x, bit1 = y, bit0 = z; a set bit selects the upper half of that axis.
    pub fn child(&self, index: u8) -> Aabb {
        let c = self.center();
        let mut min = self.min;
        let mut max = self.max;
        if index & 0b100 != 0 {
            min[0] = c[0];
        } else {
            max[0] = c[0];
        }
        if index & 0b010 != 0 {
            min[1] = c[1];
        } else {
            max[1] = c[1];
        }
        if index & 0b001 != 0 {
            min[2] = c[2];
        } else {
            max[2] = c[2];
        }
        Aabb { min, max }
    }

    /// Index of the child containing `p`. A coordinate equal to the center
    /// belongs to the upper child, matching the converter's binning rule.
    pub fn child_index_of(&self, p: [f64; 3]) -> u8 {
        let c = self.center();
        let mut index = 0u8;
        if p[0] >= c[0] {
            index |= 0b100;
        }
        if p[1] >= c[1] {
            index |= 0b010;
        }
        if p[2] >= c[2] {
            index |= 0b001;
        }
        index
    }

    pub fn union(&self, other: &Aabb) -> Aabb {
        let mut min = self.min;
        let mut max = self.max;
        for i in 0..3 {
            min[i] = min[i].min(other.min[i]);
            max[i] = max[i].max(other.max[i]);
        }
        Aabb { min, max }
    }

    /// Cube with edge equal to the largest extent, centered on the original center.
    pub fn cubed(&self) -> Aabb {
        let size = self.size();
        let half = size[0].max(size[1]).max(size[2]) * 0.5;
        let c = self.center();
        Aabb {
            min: [c[0] - half, c[1] - half, c[2] - half],
            max: [c[0] + half, c[1] + half, c[2] + half],
        }
    }
}

/// Snapshot of one node; cheap to copy. Obtained from `Octree::node`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub level: u32,
    /// Index of this node within its parent; 0 for the root.
    pub child_index: u8,
    /// Global f64 box.
    pub bbox: Aabb,
    pub num_points: u32,
    pub child_mask: u8,
    /// `Proxy` until expanded by `Octree::children`.
    pub node_type: NodeType,
    pub byte_offset: i64,
    pub byte_size: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> Aabb {
        Aabb::new([0.0, 0.0, 0.0], [2.0, 2.0, 2.0])
    }

    #[test]
    fn child_bbox_uses_potree_bit_order() {
        // bit2 = x, bit1 = y, bit0 = z; a set bit means the upper half.
        let expected: [([f64; 3], [f64; 3]); 8] = [
            ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]), // 0: ---
            ([0.0, 0.0, 1.0], [1.0, 1.0, 2.0]), // 1: --z
            ([0.0, 1.0, 0.0], [1.0, 2.0, 1.0]), // 2: -y-
            ([0.0, 1.0, 1.0], [1.0, 2.0, 2.0]), // 3: -yz
            ([1.0, 0.0, 0.0], [2.0, 1.0, 1.0]), // 4: x--
            ([1.0, 0.0, 1.0], [2.0, 1.0, 2.0]), // 5: x-z
            ([1.0, 1.0, 0.0], [2.0, 2.0, 1.0]), // 6: xy-
            ([1.0, 1.0, 1.0], [2.0, 2.0, 2.0]), // 7: xyz
        ];
        for (index, (min, max)) in expected.iter().enumerate() {
            let child = root().child(index as u8);
            assert_eq!(child, Aabb::new(*min, *max), "child {index}");
        }
    }

    #[test]
    fn child_index_of_inverts_child() {
        for index in 0..8u8 {
            let child = root().child(index);
            assert_eq!(
                root().child_index_of(child.center()),
                index,
                "child {index}"
            );
        }
    }

    #[test]
    fn child_index_of_puts_the_center_in_the_upper_child() {
        assert_eq!(root().child_index_of([1.0, 1.0, 1.0]), 7);
        assert_eq!(root().child_index_of([0.5, 0.5, 0.5]), 0);
        assert_eq!(root().child_index_of([1.5, 0.5, 1.5]), 5);
    }

    #[test]
    fn size_center_and_contains() {
        let b = Aabb::new([1.0, 2.0, 3.0], [4.0, 6.0, 9.0]);
        assert_eq!(b.size(), [3.0, 4.0, 6.0]);
        assert_eq!(b.center(), [2.5, 4.0, 6.0]);
        assert!(b.contains([1.0, 2.0, 3.0]));
        assert!(b.contains([4.0, 6.0, 9.0]));
        assert!(!b.contains([4.5, 4.0, 6.0]));
    }

    #[test]
    fn cubed_expands_a_flat_box_around_its_center() {
        let flat = Aabb::new([0.0, 0.0, 0.0], [10.0, 4.0, 0.0]);
        assert_eq!(flat.cubed(), Aabb::new([0.0, -3.0, -5.0], [10.0, 7.0, 5.0]));
        let cube = Aabb::new([0.0, 0.0, 0.0], [2.0, 2.0, 2.0]);
        assert_eq!(cube.cubed(), cube);
    }

    #[test]
    fn union_covers_both_boxes() {
        let a = Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        let b = Aabb::new([-1.0, 0.5, 2.0], [0.5, 3.0, 4.0]);
        assert_eq!(a.union(&b), Aabb::new([-1.0, 0.0, 0.0], [1.0, 3.0, 4.0]));
    }
}
