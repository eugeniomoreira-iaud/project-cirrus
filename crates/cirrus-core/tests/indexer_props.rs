//! Spec §6 property-based invariants for the in-memory chunk indexer.
//!
//! Points are derived from a seed by a small xorshift rather than generated as
//! a proptest `Vec`: a 50 000-element strategy is slow to sample and hopeless to
//! shrink, while a seed shrinks to a small integer and reproduces exactly.

use std::collections::HashSet;

use cirrus_core::convert::sampler::GRID_SIZE;
use cirrus_core::convert::{index_chunk, ChunkNode, IndexParams};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::Quantizer;
use cirrus_core::Aabb;
use proptest::prelude::*; // brings in `ProptestConfig`
use proptest::test_runner::TestRunner;

const SCALE: f64 = 0.001;

/// xorshift64 — deterministic, dependency-free. Duplicated from the indexer's
/// unit tests on purpose: an integration test cannot see `#[cfg(test)]` items.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

struct Case {
    layout: RecordLayout,
    quantizer: Quantizer,
    local_cube: Aabb,
    records: Vec<u8>,
    expected: Vec<Vec<u8>>,
}

/// A random cube at a UTM-scale origin, filled with `n` uniform points, encoded
/// through the schema the converter actually writes (position + rgb + intensity).
fn make_case(seed: u64, n: usize, edge: f64, origin: [f64; 3]) -> Case {
    let cube = Aabb::new(
        origin,
        [origin[0] + edge, origin[1] + edge, origin[2] + edge],
    );
    let quantizer = Quantizer {
        offset: cube.min,
        scale: [SCALE; 3],
    };
    let attrs = RecordLayout::standard_attributes(true, true, false, &[]);
    let layout = RecordLayout::from_attributes(&attrs).expect("standard layout");

    let mut rng = Rng::new(seed);
    let mut records = Vec::with_capacity(n * layout.record_size);
    for i in 0..n {
        let p = [
            origin[0] + rng.next_unit() * edge,
            origin[1] + rng.next_unit() * edge,
            origin[2] + rng.next_unit() * edge,
        ];
        let q = quantizer.quantize(p);
        let i = i as u16;
        layout.write_record(
            &mut records,
            q,
            Some([i, i.wrapping_mul(3), i.wrapping_mul(5)]),
            Some(i.wrapping_mul(7)),
            None,
            &[],
        );
    }
    let expected = records
        .chunks_exact(layout.record_size)
        .map(ToOwned::to_owned)
        .collect();

    Case {
        layout,
        quantizer,
        // The indexer works in offset-relative coordinates.
        local_cube: Aabb::new([0.0, 0.0, 0.0], [edge, edge, edge]),
        records,
        expected,
    }
}

fn count_nodes(node: &ChunkNode) -> usize {
    1 + node
        .children
        .iter()
        .flatten()
        .map(|c| count_nodes(c))
        .sum::<usize>()
}

/// Same cell arithmetic as `OccupancyGrid::try_occupy`, recomputed independently.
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

fn check_invariants(seed: u64, n: usize, edge: f64, origin: [f64; 3]) -> Result<(), TestCaseError> {
    let case = make_case(seed, n, edge, origin);
    let layout = &case.layout;
    let quantizer = &case.quantizer;
    let record_size = layout.record_size;

    let root = index_chunk(
        case.records,
        case.local_cube,
        0,
        layout,
        quantizer,
        IndexParams::default(),
    );

    // Positions and attributes are compared as complete records, while the
    // dequantized positions are used for the independent geometric checks.
    let mut got: Vec<Vec<u8>> = Vec::with_capacity(n);
    let mut visited = 0usize;
    let mut failure: Option<String> = None;

    root.for_each(&mut |node| {
        visited += 1;
        let mut cells: HashSet<[i64; 3]> = HashSet::with_capacity(node.records.len() / record_size);
        for rec in node.records.chunks_exact(record_size) {
            let q = layout.position_of(rec);
            got.push(rec.to_vec());

            // 3. every point inside its node's bbox, tolerating one quantization step
            let p = quantizer.dequantize_local(q);
            let p = [p[0] as f64, p[1] as f64, p[2] as f64];
            let outside = (0..3).any(|axis| {
                p[axis] < node.bbox.min[axis] - SCALE || p[axis] > node.bbox.max[axis] + SCALE
            });
            if outside {
                failure.get_or_insert(format!(
                    "point {p:?} outside node bbox {:?} at level {}",
                    node.bbox, node.level
                ));
            }

            // 4. one point per 128^3 cell in an inner node (see plan deviation (a))
            if !node.is_leaf() && !cells.insert(cell_of(&node.bbox, p)) {
                failure.get_or_insert(format!(
                    "two points share a grid cell in the inner node at level {}",
                    node.level
                ));
            }
        }
    });

    prop_assert!(failure.is_none(), "{}", failure.unwrap_or_default());

    // 1. total point count preserved, 2. every point in exactly one node
    prop_assert_eq!(got.len(), n, "point count changed");
    let mut want = case.expected;
    got.sort_unstable();
    want.sort_unstable();
    prop_assert_eq!(got, want, "tree is not the input record multiset");

    // 5. pre-order for_each visits every node exactly once
    prop_assert_eq!(visited, count_nodes(&root), "for_each node count mismatch");

    Ok(())
}

/// Byte fingerprint of the whole tree: level, record bytes and child slots.
fn fingerprint(node: &ChunkNode, out: &mut Vec<u8>) {
    out.extend_from_slice(&node.level.to_le_bytes());
    out.extend_from_slice(&(node.records.len() as u64).to_le_bytes());
    out.extend_from_slice(&node.records);
    for (i, child) in node.children.iter().enumerate() {
        if let Some(child) = child {
            out.push(i as u8);
            fingerprint(child, out);
        }
    }
    out.push(0xff);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 16, ..ProptestConfig::default() })]

    #[test]
    fn index_chunk_holds_the_spec_invariants(
        seed in any::<u64>(),
        n in 1_000usize..=50_000,
        edge in 1.0f64..1000.0,
        ox in -1.0e6f64..1.0e6,
        oy in -1.0e6f64..1.0e6,
        oz in -1.0e6f64..1.0e6,
    ) {
        check_invariants(seed, n, edge, [ox, oy, oz])?;
    }

    #[test]
    fn index_chunk_is_deterministic(
        seed in any::<u64>(),
        n in 1_000usize..=20_000,
        edge in 1.0f64..1000.0,
    ) {
        let origin = [500_000.0, 4_000_000.0, 100.0];
        let params = IndexParams::default();

        let a = make_case(seed, n, edge, origin);
        let tree_a = index_chunk(a.records, a.local_cube, 0, &a.layout, &a.quantizer, params);
        let b = make_case(seed, n, edge, origin);
        let tree_b = index_chunk(b.records, b.local_cube, 0, &b.layout, &b.quantizer, params);

        let mut fa = Vec::new();
        let mut fb = Vec::new();
        fingerprint(&tree_a, &mut fa);
        fingerprint(&tree_b, &mut fb);
        prop_assert!(fa == fb, "same input produced different trees");
    }
}

/// Manual sweep: `cargo test -p cirrus-core --release --test indexer_props -- --ignored`
#[test]
#[ignore = "1M points per case; run manually"]
fn index_chunk_holds_the_spec_invariants_at_one_million() {
    let mut runner = TestRunner::new(ProptestConfig {
        cases: 2,
        ..ProptestConfig::default()
    });
    runner
        .run(&(any::<u64>(), 1.0f64..1000.0), |(seed, edge)| {
            check_invariants(seed, 1_000_000, edge, [500_000.0, 4_000_000.0, 100.0])
        })
        .expect("1M-point invariants");
}
