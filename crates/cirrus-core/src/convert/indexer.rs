//! In-memory octree for one chunk: split top-down, then sample bottom-up.
//!
//! Everything here is single-threaded and works in LOCAL coordinates
//! (relative to `metadata.offset`), which is what `Quantizer::dequantize_local`
//! produces.

use crate::convert::sampler::{GridConfig, OccupancyGrid};
use crate::format::layout::RecordLayout;
use crate::format::metadata::Quantizer;
use crate::format::node::Aabb;

#[derive(Debug, Clone, Copy)]
pub struct IndexParams {
    /// A node holding more than this many points splits into 8 children.
    pub max_leaf_points: usize,
    /// Hard recursion guard: coincident points would otherwise split forever.
    pub max_level: u32,
}

impl Default for IndexParams {
    fn default() -> Self {
        IndexParams {
            max_leaf_points: 10_000,
            max_level: 24,
        }
    }
}

#[derive(Debug)]
pub struct ChunkNode {
    pub level: u32,
    /// LOCAL coordinates (relative to `metadata.offset`); always a cube.
    pub bbox: Aabb,
    /// Interleaved records, `layout.record_size` bytes each.
    pub records: Vec<u8>,
    pub children: [Option<Box<ChunkNode>>; 8],
}

// Hand-written because `Aabb` does not implement `Default`.
impl Default for ChunkNode {
    fn default() -> Self {
        ChunkNode {
            level: 0,
            bbox: Aabb::new([0.0; 3], [0.0; 3]),
            records: Vec::new(),
            children: Default::default(),
        }
    }
}

impl ChunkNode {
    pub fn num_points(&self, layout: &RecordLayout) -> u32 {
        (self.records.len() / layout.record_size) as u32
    }

    pub fn is_leaf(&self) -> bool {
        self.children.iter().all(Option::is_none)
    }

    /// Pre-order: this node, then children in child-index order.
    pub fn for_each(&self, f: &mut dyn FnMut(&ChunkNode)) {
        f(self);
        for child in self.children.iter().flatten() {
            child.for_each(f);
        }
    }
}

/// Local f64 position of one record.
///
/// `dequantize_local` returns f32, so widening preserves the deliberately rounded
/// f32 local coordinate rather than the exact quantized value. For example,
/// `501 * 0.001 = 0.501`, while the widened f32 value is
/// `0.500999987125397`; geometric tolerances, rather than exact boundary
/// preservation, account for this rounding in grid and child classification.
fn local_pos(layout: &RecordLayout, quantizer: &Quantizer, record: &[u8]) -> [f64; 3] {
    let p = quantizer.dequantize_local(layout.position_of(record));
    [p[0] as f64, p[1] as f64, p[2] as f64]
}

/// Splits `node` into 8 children by counting sort on child index, recursively.
///
/// Nodes with at most `max_leaf_points` points, or already at `max_level`, stay
/// leaves. Scattering into a fresh buffer rather than permuting in place is the
/// simple choice: a true in-place permutation of variable-stride byte records
/// needs cycle-following with a scratch record and a visited bitmap, and buys
/// nothing here. A chunk root may contain millions of records, so the temporary
/// allocation is approximately `2 * record bytes + point count` for the source,
/// destination, and `child_of` scratch/data, excluding tree and allocator
/// overhead; the scratch is dropped before recursion.
fn split(node: &mut ChunkNode, layout: &RecordLayout, quantizer: &Quantizer, params: IndexParams) {
    let record_size = layout.record_size;
    let num_points = node.records.len() / record_size;
    if num_points <= params.max_leaf_points || node.level >= params.max_level {
        return;
    }

    // Pass 1: count records per child index, remembering each record's child.
    let mut counts = [0usize; 8];
    let mut child_of: Vec<u8> = Vec::with_capacity(num_points);
    for rec in node.records.chunks_exact(record_size) {
        let index = node.bbox.child_index_of(local_pos(layout, quantizer, rec));
        counts[index as usize] += 1;
        child_of.push(index);
    }

    // Pass 2: exclusive prefix sums → the first slot of each child.
    let mut offsets = [0usize; 8];
    let mut acc = 0usize;
    for (offset, count) in offsets.iter_mut().zip(counts.iter()) {
        *offset = acc;
        acc += *count;
    }

    // Pass 3: stable scatter into a fresh buffer.
    let mut sorted = vec![0u8; node.records.len()];
    let mut cursor = offsets;
    for (i, rec) in node.records.chunks_exact(record_size).enumerate() {
        let bucket = child_of[i] as usize;
        let slot = cursor[bucket];
        cursor[bucket] += 1;
        let dst = slot * record_size;
        sorted[dst..dst + record_size].copy_from_slice(rec);
    }

    // The parent keeps nothing; sampling gives it points back later.
    node.records = Vec::new();

    for (i, (&count, &offset)) in counts.iter().zip(offsets.iter()).enumerate() {
        if count == 0 {
            continue;
        }
        let start = offset * record_size;
        let end = start + count * record_size;
        let child = ChunkNode {
            level: node.level + 1,
            bbox: node.bbox.child(i as u8),
            records: sorted[start..end].to_vec(),
            children: Default::default(),
        };
        node.children[i] = Some(Box::new(child));
    }

    // Release full-node scratch storage before recursion. Otherwise every
    // ancestor keeps its scatter buffer alive and peak memory grows with depth.
    drop(sorted);
    drop(child_of);
    for child in node.children.iter_mut().flatten() {
        split(child, layout, quantizer, params);
    }
}

/// Lifts one point per grid cell out of `parent`'s children into `parent`.
///
/// Children are visited in child-index order; within a child, records are
/// visited in storage order — first come wins. Kept records MOVE (they are
/// removed from the child), so every point stays in exactly one node.
///
/// Also used by pass 4 to sample chunk roots upward, which is why it takes the
/// grid from the caller: one 256 KiB grid is reused for the whole tree.
/// Existing parent records seed the grid, so repeated calls do not lift a
/// conflicting child record into an occupied parent cell.
pub fn sample_children_into(
    parent: &mut ChunkNode,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    grid: &mut OccupancyGrid,
) {
    let record_size = layout.record_size;
    grid.clear();
    // Copied out so the loop below can borrow `parent.children` mutably.
    let bbox = parent.bbox;
    for rec in parent.records.chunks_exact(record_size) {
        let _ = grid.try_occupy(&bbox, local_pos(layout, quantizer, rec));
    }
    let mut kept: Vec<u8> = Vec::new();

    for child in parent.children.iter_mut().flatten() {
        let records = std::mem::take(&mut child.records);
        let mut rest: Vec<u8> = Vec::with_capacity(records.len());
        for rec in records.chunks_exact(record_size) {
            if grid.try_occupy(&bbox, local_pos(layout, quantizer, rec)) {
                kept.extend_from_slice(rec);
            } else {
                rest.extend_from_slice(rec);
            }
        }
        child.records = rest;
    }

    // Appending once after the loop is equivalent to appending per child —
    // children are visited in index order either way — and keeps the borrow of
    // `parent.children` and the borrow of `parent.records` disjoint.
    parent.records.extend_from_slice(&kept);
}

/// Drops children that sampling emptied *and* that have no children of their own.
///
/// An emptied child that still owns children must be kept: the parent's grid is
/// exactly 2× coarser than the child's (one parent cell covers 2³ child cells),
/// so all of a sparse inner child's points can be lifted at once. Dropping it
/// would orphan its subtree. Such a node is written with `num_points = 0` and a
/// non-zero `child_mask`, which `hierarchy.bin` allows.
fn prune_empty_leaf_children(node: &mut ChunkNode) {
    for slot in node.children.iter_mut() {
        let drop_it = match slot.as_ref() {
            Some(child) => child.records.is_empty() && child.is_leaf(),
            None => false,
        };
        if drop_it {
            *slot = None;
        }
    }
}

/// Post-order walk: sample every inner node only after its children are final.
fn sample_post_order(
    node: &mut ChunkNode,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    grid: &mut OccupancyGrid,
) {
    if node.is_leaf() {
        return;
    }
    for child in node.children.iter_mut().flatten() {
        sample_post_order(child, layout, quantizer, grid);
    }
    // Every child is non-empty at this point: `split` never creates an empty
    // child, and an inner child was just sampled, which always gives it at
    // least one point. So the first record offered to the freshly cleared grid
    // always passes and this node keeps >= 1 point.
    sample_children_into(node, layout, quantizer, grid);
    debug_assert!(
        !node.records.is_empty(),
        "inner node at level {} kept no points",
        node.level
    );
    prune_empty_leaf_children(node);
}

/// Builds the local octree for one chunk.
///
/// Splits nodes above `max_leaf_points` top-down (counting sort by child index),
/// then samples bottom-up with an `OccupancyGrid` (first come wins; kept points
/// move to the parent). `bbox` and the records' positions are LOCAL coordinates;
/// `level` is the chunk root's level in the global octree.
pub fn index_chunk(
    records: Vec<u8>,
    bbox: Aabb,
    level: u32,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    params: IndexParams,
) -> ChunkNode {
    index_chunk_with_grid(
        records,
        bbox,
        level,
        layout,
        quantizer,
        params,
        GridConfig::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn index_chunk_with_grid(
    records: Vec<u8>,
    bbox: Aabb,
    level: u32,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    params: IndexParams,
    grid_config: GridConfig,
) -> ChunkNode {
    let mut root = ChunkNode {
        level,
        bbox,
        records,
        children: Default::default(),
    };
    split(&mut root, layout, quantizer, params);
    let mut grid = OccupancyGrid::from_config(grid_config);
    sample_post_order(&mut root, layout, quantizer, &mut grid);
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::sampler::GRID_SIZE;
    use crate::format::layout::RecordLayout;
    use crate::format::metadata::Quantizer;
    use crate::format::node::Aabb;

    /// xorshift64 — deterministic and dependency-free, so unit tests never
    /// depend on an RNG crate or on proptest.
    struct Rng(u64);

    impl Rng {
        fn new(seed: u64) -> Self {
            Rng(seed | 1) // xorshift needs a non-zero state
        }

        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        /// Uniform in [0, 1).
        fn next_unit(&mut self) -> f64 {
            (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    fn layout_pos_only() -> RecordLayout {
        let attrs = RecordLayout::standard_attributes(false, false, false, &[]);
        RecordLayout::from_attributes(&attrs).expect("position-only layout")
    }

    fn quantizer_mm() -> Quantizer {
        Quantizer {
            offset: [0.0; 3],
            scale: [0.001; 3],
        }
    }

    fn build_records(pts: &[[f64; 3]], layout: &RecordLayout, q: &Quantizer) -> Vec<u8> {
        let mut out = Vec::with_capacity(pts.len() * layout.record_size);
        for p in pts {
            layout.write_record(&mut out, q.quantize(*p), None, None, None, &[]);
        }
        out
    }

    fn random_points(seed: u64, n: usize) -> Vec<[f64; 3]> {
        let mut rng = Rng::new(seed);
        (0..n)
            .map(|_| [rng.next_unit(), rng.next_unit(), rng.next_unit()])
            .collect()
    }

    fn unit_cube() -> Aabb {
        Aabb::new([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])
    }

    fn root_of(records: Vec<u8>, bbox: Aabb) -> ChunkNode {
        ChunkNode {
            level: 0,
            bbox,
            records,
            children: Default::default(),
        }
    }

    fn leaf(level: u32, bbox: Aabb, records: Vec<u8>) -> Box<ChunkNode> {
        Box::new(ChunkNode {
            level,
            bbox,
            records,
            children: Default::default(),
        })
    }

    fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
        let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    /// Same cell arithmetic as `OccupancyGrid::try_occupy`, recomputed here so
    /// the test does not trust the implementation it is checking.
    fn cell_of(bbox: &Aabb, p: [f64; 3]) -> [i64; 3] {
        let size = bbox.size();
        let mut cell = [0i64; 3];
        for (axis, slot) in cell.iter_mut().enumerate() {
            let t = (p[axis] - bbox.min[axis]) / size[axis];
            *slot = (t * GRID_SIZE as f64)
                .floor()
                .clamp(0.0, (GRID_SIZE - 1) as f64) as i64;
        }
        cell
    }

    #[test]
    fn split_partitions_all_records_into_children() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let params = IndexParams::default();
        let pts = random_points(0x2545_f491_4f6c_dd1d, 30_000);
        let mut root = root_of(build_records(&pts, &layout, &q), unit_cube());

        split(&mut root, &layout, &q, params);

        assert!(!root.is_leaf(), "30k points must split");
        assert!(
            root.records.is_empty(),
            "a split node hands all of its records to children"
        );

        let mut total = 0u32;
        let mut leaves = 0usize;
        root.for_each(&mut |node| {
            total += node.num_points(&layout);
            if node.is_leaf() {
                leaves += 1;
                assert!(
                    node.num_points(&layout) as usize <= params.max_leaf_points,
                    "leaf at level {} holds {} points",
                    node.level,
                    node.num_points(&layout)
                );
            }
            for rec in node.records.chunks_exact(layout.record_size) {
                let p = local_pos(&layout, &q, rec);
                assert!(
                    node.bbox.contains(p),
                    "record {p:?} outside node bbox {:?}",
                    node.bbox
                );
            }
        });
        assert_eq!(total, 30_000, "split must preserve every record");
        assert!(leaves >= 8, "expected at least the 8 first-level children");
    }

    #[test]
    fn identical_points_stop_at_max_level() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let params = IndexParams::default();
        let pts = vec![[0.25_f64, 0.25, 0.25]; 20_000];
        let mut root = root_of(build_records(&pts, &layout, &q), unit_cube());

        split(&mut root, &layout, &q, params);

        let mut deepest = 0u32;
        let mut total = 0u32;
        let mut deepest_points = 0u32;
        root.for_each(&mut |node| {
            total += node.num_points(&layout);
            if node.level > deepest {
                deepest = node.level;
                deepest_points = node.num_points(&layout);
            }
        });
        assert_eq!(total, 20_000, "no point lost while bottoming out");
        assert_eq!(
            deepest, params.max_level,
            "max_level must stop the recursion"
        );
        assert_eq!(deepest_points, 20_000, "all points land in one deep leaf");
    }

    #[test]
    fn sampling_lifts_one_point_and_prunes_the_emptied_child() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let bbox = unit_cube();
        // Both children hold one point at the same coordinate, so both map to
        // the same parent grid cell: the first wins, the second stays put.
        let pt = [[0.25_f64, 0.25, 0.25]];
        let mut parent = ChunkNode {
            level: 0,
            bbox,
            records: Vec::new(),
            children: Default::default(),
        };
        parent.children[0] = Some(leaf(1, bbox.child(0), build_records(&pt, &layout, &q)));
        parent.children[7] = Some(leaf(1, bbox.child(7), build_records(&pt, &layout, &q)));

        let mut grid = OccupancyGrid::new();
        sample_children_into(&mut parent, &layout, &q, &mut grid);

        assert_eq!(
            parent.num_points(&layout),
            1,
            "parent keeps the first point"
        );
        assert_eq!(parent.children[0].as_ref().unwrap().num_points(&layout), 0);
        assert_eq!(parent.children[7].as_ref().unwrap().num_points(&layout), 1);

        prune_empty_leaf_children(&mut parent);
        assert!(
            parent.children[0].is_none(),
            "emptied leaf child is removed"
        );
        assert!(
            parent.children[7].is_some(),
            "child that kept a point stays"
        );
    }

    #[test]
    fn an_emptied_child_that_still_has_children_is_kept() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let bbox = unit_cube();
        let mut parent = ChunkNode {
            level: 0,
            bbox,
            records: Vec::new(),
            children: Default::default(),
        };
        let mut mid = leaf(
            1,
            bbox.child(0),
            build_records(&[[0.1_f64, 0.1, 0.1]], &layout, &q),
        );
        mid.children[0] = Some(leaf(
            2,
            bbox.child(0).child(0),
            build_records(&[[0.05_f64, 0.05, 0.05]], &layout, &q),
        ));
        parent.children[0] = Some(mid);

        let mut grid = OccupancyGrid::new();
        sample_children_into(&mut parent, &layout, &q, &mut grid);
        prune_empty_leaf_children(&mut parent);

        assert_eq!(
            parent.num_points(&layout),
            1,
            "the mid node's only point moved up"
        );
        let mid = parent.children[0]
            .as_ref()
            .expect("emptied inner child must be kept");
        assert_eq!(mid.num_points(&layout), 0);
        assert!(
            mid.children[0].is_some(),
            "its subtree must not be orphaned"
        );
    }

    #[test]
    fn repeated_sampling_respects_cells_already_held_by_the_parent() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let bbox = unit_cube();
        let mut parent = ChunkNode {
            level: 0,
            bbox,
            records: build_records(&[[0.25_f64, 0.25, 0.25]], &layout, &q),
            children: Default::default(),
        };
        parent.children[0] = Some(leaf(
            1,
            bbox.child(0),
            build_records(
                &[[0.251_f64, 0.251, 0.251], [0.5_f64, 0.5, 0.5]],
                &layout,
                &q,
            ),
        ));

        let mut grid = OccupancyGrid::new();
        sample_children_into(&mut parent, &layout, &q, &mut grid);

        assert_eq!(parent.num_points(&layout), 2);
        assert_eq!(parent.children[0].as_ref().unwrap().num_points(&layout), 1);
        let cells: Vec<[i64; 3]> = parent
            .records
            .chunks_exact(layout.record_size)
            .map(|record| cell_of(&bbox, local_pos(&layout, &q, record)))
            .collect();
        assert_ne!(
            cells[0], cells[1],
            "parent must hold at most one point per cell"
        );

        sample_children_into(&mut parent, &layout, &q, &mut grid);

        assert_eq!(parent.num_points(&layout), 2, "repeated sampling is stable");
        assert_eq!(parent.children[0].as_ref().unwrap().num_points(&layout), 1);
    }

    #[test]
    fn index_chunk_holds_every_point_exactly_once() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let pts = random_points(0x9e37_79b9_7f4a_7c15, 30_000);
        let records = build_records(&pts, &layout, &q);

        let root = index_chunk(records, unit_cube(), 0, &layout, &q, IndexParams::default());

        let mut got: Vec<[i32; 3]> = Vec::new();
        root.for_each(&mut |node| {
            for rec in node.records.chunks_exact(layout.record_size) {
                got.push(layout.position_of(rec));
            }
        });
        let mut want: Vec<[i32; 3]> = pts.iter().map(|p| q.quantize(*p)).collect();
        got.sort_unstable();
        want.sort_unstable();
        assert_eq!(got.len(), 30_000, "no point dropped or duplicated");
        assert_eq!(got, want, "tree holds exactly the input multiset");
    }

    #[test]
    fn index_chunk_leaves_no_empty_leaf_child() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let pts = random_points(0xdead_beef_0000_0001, 30_000);
        let records = build_records(&pts, &layout, &q);

        let root = index_chunk(records, unit_cube(), 0, &layout, &q, IndexParams::default());

        root.for_each(&mut |node| {
            for child in node.children.iter().flatten() {
                assert!(
                    child.num_points(&layout) > 0 || !child.is_leaf(),
                    "empty leaf child at level {} should have been pruned",
                    child.level
                );
            }
        });
    }

    #[test]
    fn inner_node_points_respect_level_spacing() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let params = IndexParams {
            max_leaf_points: 500,
            max_level: 24,
        };
        let pts = random_points(0x0123_4567_89ab_cdef, 5_000);
        let records = build_records(&pts, &layout, &q);

        let root = index_chunk(records, unit_cube(), 0, &layout, &q, params);

        root.for_each(&mut |node| {
            if node.is_leaf() {
                return;
            }
            let spacing = node.bbox.size()[0] / GRID_SIZE as f64;
            let points: Vec<[f64; 3]> = node
                .records
                .chunks_exact(layout.record_size)
                .map(|rec| local_pos(&layout, &q, rec))
                .collect();
            let cells: Vec<[i64; 3]> = points.iter().map(|p| cell_of(&node.bbox, *p)).collect();

            for (i, a) in points.iter().enumerate() {
                for (j, b) in points.iter().enumerate().skip(i + 1) {
                    assert_ne!(
                        cells[i], cells[j],
                        "two inner-node points share grid cell {:?}",
                        cells[i]
                    );
                    let touching = (0..3).all(|axis| (cells[i][axis] - cells[j][axis]).abs() <= 1);
                    assert!(
                        touching || distance(*a, *b) >= 0.9 * spacing,
                        "non-adjacent cells only {} apart, spacing {spacing}",
                        distance(*a, *b)
                    );
                }
            }
        });
    }

    #[test]
    fn for_each_visits_every_node_once_in_pre_order() {
        let layout = layout_pos_only();
        let q = quantizer_mm();
        let pts = random_points(0x5151_5151_5151_5151, 30_000);
        let records = build_records(&pts, &layout, &q);
        let root = index_chunk(records, unit_cube(), 0, &layout, &q, IndexParams::default());

        fn expected_pre_order(node: &ChunkNode, out: &mut Vec<*const ChunkNode>) {
            out.push(node as *const ChunkNode);
            for child in node.children.iter().flatten() {
                expected_pre_order(child, out);
            }
        }

        let mut expected = Vec::new();
        expected_pre_order(&root, &mut expected);

        let mut visited: Vec<*const ChunkNode> = Vec::new();
        root.for_each(&mut |node| visited.push(node as *const ChunkNode));

        assert_eq!(
            visited.len(),
            expected.len(),
            "each node visited exactly once"
        );
        assert_eq!(visited, expected, "for_each must be pre-order");
    }
}
