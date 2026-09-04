//! Compile-time check that plan 04 can reach everything plan 03 produces.

use cirrus_core::convert::{
    index_chunk, sample_children_into, ChunkNode, IndexParams, OccupancyGrid,
};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::Quantizer;
use cirrus_core::Aabb;

#[test]
fn public_surface_is_reachable() {
    let params = IndexParams::default();
    assert_eq!(params.max_leaf_points, 10_000);
    assert_eq!(params.max_level, 24);
    assert!(ChunkNode::default().is_leaf());

    let attrs = RecordLayout::standard_attributes(false, false, false, &[]);
    let layout = RecordLayout::from_attributes(&attrs).expect("position-only layout");
    let quantizer = Quantizer {
        offset: [0.0; 3],
        scale: [0.001; 3],
    };

    let mut records = Vec::new();
    for i in 0..4 {
        let x = 0.1 * f64::from(i);
        let q = quantizer.quantize([x, x, x]);
        layout.write_record(&mut records, q, None, None, None, &[]);
    }

    let cube = Aabb::new([0.0; 3], [1.0; 3]);
    let mut root = index_chunk(records, cube, 0, &layout, &quantizer, params);
    assert_eq!(
        root.num_points(&layout),
        4,
        "4 points stay in one leaf root"
    );

    let mut grid = OccupancyGrid::new();
    sample_children_into(&mut root, &layout, &quantizer, &mut grid);
    assert_eq!(root.num_points(&layout), 4, "no children to sample from");
}
