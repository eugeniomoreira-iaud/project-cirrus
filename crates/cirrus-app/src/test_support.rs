use std::path::Path;

use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{
    BoundingBox, HierarchyInfo, Metadata, Quantizer, SourceFingerprint,
};
use cirrus_core::Aabb;

pub fn write_test_octree(path: &Path, original_source: Option<&Path>) {
    write_test_tree(path, original_source, 0);
}

/// A one-point root with `children` one-point children `r0`, `r1`, ….
pub fn write_test_tree(path: &Path, original_source: Option<&Path>, children: usize) {
    std::fs::create_dir_all(path).unwrap();
    let attributes = RecordLayout::standard_attributes(true, true, false, &[]);
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let bounds = Aabb::new([0.0; 3], [1.0; 3]);
    let quantizer = Quantizer {
        offset: [0.0; 3],
        scale: [0.001; 3],
    };
    let mut data = Vec::new();
    for _ in 0..=children {
        layout.write_record(
            &mut data,
            quantizer.quantize([0.5; 3]),
            Some([1, 2, 3]),
            Some(4),
            None,
            &[],
        );
    }
    let size = data.len() as i64 / (children as i64 + 1);
    let node = |index: usize| TreeNode {
        num_points: 1,
        byte_offset: index as i64 * size,
        byte_size: size,
        children: Default::default(),
    };
    let mut tree = node(0);
    for (index, child) in tree.children.iter_mut().take(children).enumerate() {
        *child = Some(Box::new(node(index + 1)));
    }
    let hierarchy = encode_hierarchy(&tree, 5);
    std::fs::write(path.join("octree.bin"), data).unwrap();
    std::fs::write(path.join("hierarchy.bin"), hierarchy.bytes).unwrap();
    let sources = original_source
        .map(SourceFingerprint::of)
        .transpose()
        .unwrap()
        .into_iter()
        .collect();
    Metadata {
        version: "2.0".to_owned(),
        name: "app-test".to_owned(),
        description: String::new(),
        points: children as u64 + 1,
        projection: String::new(),
        hierarchy: HierarchyInfo {
            first_chunk_size: hierarchy.first_chunk_size,
            step_size: 5,
            depth: hierarchy.depth,
        },
        offset: [0.0; 3],
        scale: [0.001; 3],
        spacing: 0.5,
        bounding_box: BoundingBox {
            min: bounds.min,
            max: bounds.max,
        },
        encoding: "DEFAULT".to_owned(),
        attributes,
        sources,
    }
    .write(&path.join("metadata.json"))
    .unwrap();
}

pub fn write_test_ply(path: &Path) {
    std::fs::write(
        path,
        b"ply\nformat ascii 1.0\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nproperty ushort intensity\nend_header\n0 0 0 1 2 3 4\n",
    )
    .unwrap();
}
