//! In-memory octree for one chunk: split top-down, then sample bottom-up.
//!
//! Everything here is single-threaded and works in LOCAL coordinates
//! (relative to `metadata.offset`), which is what `Quantizer::dequantize_local`
//! produces.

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
/// `dequantize_local` returns f32; local magnitudes are bounded by the cube edge,
/// where the f32 ulp is far below the quantization step, so widening here never
/// moves a point across a cell or child boundary.
#[allow(dead_code)]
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
/// nothing here — peak memory is 2× the node (source plus destination, then
/// destination plus the children's copies), and a node is at most a few hundred
/// KiB while the chunk budget is measured in gigabytes.
#[allow(dead_code)]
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

#[cfg(test)]
mod tests {
    use super::*;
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
}
