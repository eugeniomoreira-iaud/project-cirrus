use std::collections::HashSet;
use std::path::Path;

use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode, NODE_RECORD_SIZE};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{
    Attribute, AttributeType, BoundingBox, HierarchyInfo, Metadata, Quantizer,
};
use cirrus_core::format::node::{Aabb, NodeType};
use cirrus_core::{Descend, Octree};

/// Shape of the synthetic tree: point count plus (child index, subtree) pairs.
struct NodeSpec {
    num_points: u32,
    children: Vec<(u8, NodeSpec)>,
}

fn leaf(num_points: u32) -> NodeSpec {
    NodeSpec {
        num_points,
        children: Vec::new(),
    }
}

/// root, 8 children, 4 grandchildren = 13 nodes, 364 points.
fn test_spec() -> NodeSpec {
    NodeSpec {
        num_points: 10,
        children: vec![
            (
                0,
                NodeSpec {
                    num_points: 20,
                    children: vec![(0, leaf(40)), (3, leaf(41))],
                },
            ),
            (1, leaf(21)),
            (2, leaf(22)),
            (3, leaf(23)),
            (4, leaf(24)),
            (5, leaf(25)),
            (6, leaf(26)),
            (
                7,
                NodeSpec {
                    num_points: 27,
                    children: vec![(2, leaf(42)), (6, leaf(43))],
                },
            ),
        ],
    }
}

fn count_points(spec: &NodeSpec) -> u64 {
    u64::from(spec.num_points)
        + spec
            .children
            .iter()
            .map(|(_, c)| count_points(c))
            .sum::<u64>()
}

/// Writes the records of one node into `data` and returns its `TreeNode`.
/// Point `k` of a node with `n` points sits at `min + size * (k + 0.5) / n`,
/// so every point is strictly inside the node box.
fn build_node(
    spec: &NodeSpec,
    bbox: Aabb,
    layout: &RecordLayout,
    quantizer: &Quantizer,
    data: &mut Vec<u8>,
) -> TreeNode {
    let byte_offset = data.len() as i64;
    let size = bbox.size();
    for k in 0..spec.num_points {
        let t = (f64::from(k) + 0.5) / f64::from(spec.num_points);
        let global = [
            bbox.min[0] + size[0] * t,
            bbox.min[1] + size[1] * t,
            bbox.min[2] + size[2] * t,
        ];
        layout.write_record(
            data,
            quantizer.quantize(global),
            Some([k as u16, 1, 2]),
            Some(k as u16),
            None,
            &[],
        );
    }
    let byte_size = data.len() as i64 - byte_offset;

    let mut node = TreeNode {
        num_points: spec.num_points,
        byte_offset,
        byte_size,
        children: Default::default(),
    };
    for (index, child) in &spec.children {
        node.children[*index as usize] = Some(Box::new(build_node(
            child,
            bbox.child(*index),
            layout,
            quantizer,
            data,
        )));
    }
    node
}

/// Writes a complete octree directory (metadata.json, hierarchy.bin, octree.bin).
fn write_test_octree(dir: &Path, step_size: u32) -> (Metadata, TreeNode) {
    std::fs::create_dir_all(dir).unwrap();

    let attributes = RecordLayout::standard_attributes(true, true, false, &[]);
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let offset = [1000.0, 2000.0, 3000.0];
    let quantizer = Quantizer {
        offset,
        scale: [0.001, 0.001, 0.001],
    };
    let bbox = Aabb::new([1000.0, 2000.0, 3000.0], [1064.0, 2064.0, 3064.0]);

    let spec = test_spec();
    let mut data = Vec::new();
    let tree = build_node(&spec, bbox, &layout, &quantizer, &mut data);
    let encoded = encode_hierarchy(&tree, step_size);

    std::fs::write(dir.join("octree.bin"), &data).unwrap();
    std::fs::write(dir.join("hierarchy.bin"), &encoded.bytes).unwrap();

    let metadata = Metadata {
        version: "2.0".to_string(),
        name: "test".to_string(),
        description: String::new(),
        points: count_points(&spec),
        projection: String::new(),
        hierarchy: HierarchyInfo {
            first_chunk_size: encoded.first_chunk_size,
            step_size,
            depth: encoded.depth,
        },
        offset,
        scale: [0.001, 0.001, 0.001],
        spacing: 0.5,
        bounding_box: BoundingBox {
            min: bbox.min,
            max: bbox.max,
        },
        encoding: "DEFAULT".to_string(),
        attributes,
        sources: Vec::new(),
    };
    metadata.write(&dir.join("metadata.json")).unwrap();
    (metadata, tree)
}

fn set_hierarchy_record_byte_size(dir: &Path, index: usize, byte_size: i64) {
    let path = dir.join("hierarchy.bin");
    let mut bytes = std::fs::read(&path).unwrap();
    let start = index * NODE_RECORD_SIZE;
    bytes[start + 14..start + NODE_RECORD_SIZE].copy_from_slice(&byte_size.to_le_bytes());
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn octree_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Octree>();
}

#[test]
fn open_reads_metadata_and_the_first_chunk() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    let (metadata, _) = write_test_octree(&dir, 1);

    let octree = Octree::open(&dir).unwrap();
    assert_eq!(octree.metadata().points, 364);
    assert_eq!(octree.metadata(), &metadata);
    assert_eq!(octree.layout().record_size, 20);
    assert_eq!(octree.quantizer().offset, [1000.0, 2000.0, 3000.0]);

    let root = octree.node(octree.root());
    assert_eq!(root.num_points, 10);
    assert_eq!(root.level, 0);
    assert_eq!(root.parent, None);
    assert_eq!(root.child_mask, 0xFF);
    assert_eq!(root.node_type, NodeType::Normal);
    assert_eq!(octree.node_name(octree.root()), "r");
    // Root plus its 8 children (still proxies) are the only loaded nodes.
    assert_eq!(octree.node_count_loaded(), 9);
}

#[test]
fn children_have_potree_boxes_names_and_levels() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    let octree = Octree::open(&dir).unwrap();

    let root_bbox = octree.node(octree.root()).bbox;
    let children: Vec<_> = octree.children(octree.root()).collect();
    assert_eq!(children.len(), 8);
    for (index, id) in children.iter().enumerate() {
        let node = octree.node(*id);
        assert_eq!(node.child_index, index as u8);
        assert_eq!(node.level, 1);
        assert_eq!(node.parent, Some(octree.root()));
        assert_eq!(node.bbox, root_bbox.child(index as u8));
        assert_eq!(node.num_points, 20 + index as u32);
        assert_eq!(octree.node_name(*id), format!("r{index}"));
    }

    let grandchildren: Vec<_> = octree.children(children[0]).collect();
    assert_eq!(grandchildren.len(), 2);
    assert_eq!(octree.node_name(grandchildren[0]), "r00");
    assert_eq!(octree.node_name(grandchildren[1]), "r03");
    assert_eq!(
        octree.node(grandchildren[1]).bbox,
        root_bbox.child(0).child(3)
    );
    assert_eq!(octree.node(grandchildren[1]).level, 2);
}

#[test]
fn proxy_chunks_expand_only_when_children_are_asked_for() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    let octree = Octree::open(&dir).unwrap();

    assert_eq!(octree.node_count_loaded(), 9);
    let first_child = octree.children(octree.root()).next().unwrap();
    assert_eq!(octree.node(first_child).node_type, NodeType::Proxy);

    let grandchildren = octree.children(first_child).count();
    assert_eq!(grandchildren, 2);
    assert_eq!(octree.node_count_loaded(), 11, "two grandchildren appended");
    assert_eq!(octree.node(first_child).node_type, NodeType::Normal);

    // Expanding twice must not append the same children again.
    assert_eq!(octree.children(first_child).count(), 2);
    assert_eq!(octree.node_count_loaded(), 11);
}

#[test]
fn traverse_visits_every_node_exactly_once() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    let (_, tree) = write_test_octree(&dir, 1);
    let octree = Octree::open(&dir).unwrap();

    let mut names = Vec::new();
    octree.traverse(|node| {
        names.push(octree.node_name(node.id));
        Descend::Yes
    });

    assert_eq!(names.len(), tree.count_nodes());
    assert_eq!(names.len(), 13);
    let unique: HashSet<&String> = names.iter().collect();
    assert_eq!(unique.len(), names.len(), "duplicate visit in {names:?}");
    assert_eq!(names[0], "r", "pre-order starts at the root");
    assert_eq!(names[1], "r0");
    assert_eq!(names[2], "r00");
    assert_eq!(names[3], "r03");
    assert_eq!(names[4], "r1");
}

#[test]
fn descend_no_stops_at_the_root() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    let octree = Octree::open(&dir).unwrap();

    let mut visited = 0;
    octree.traverse(|_| {
        visited += 1;
        Descend::No
    });
    assert_eq!(visited, 1);
}

#[test]
fn read_node_returns_every_point_inside_the_node_box() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    let octree = Octree::open(&dir).unwrap();

    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    assert_eq!(ids.len(), 13);

    let offset = octree.metadata().offset;
    let mut total = 0u64;
    for id in ids {
        let node = octree.node(id);
        let data = octree.read_node(id).unwrap();
        assert_eq!(
            data.len(),
            node.num_points as usize,
            "node {}",
            octree.node_name(id)
        );
        assert_eq!(data.rgb.as_ref().unwrap().len(), data.len());
        assert_eq!(data.intensity.as_ref().unwrap().len(), data.len());
        total += u64::from(node.num_points);

        for p in &data.positions {
            let global = [
                f64::from(p[0]) + offset[0],
                f64::from(p[1]) + offset[1],
                f64::from(p[2]) + offset[2],
            ];
            assert!(
                node.bbox.contains(global),
                "point {global:?} outside {:?} of node {}",
                node.bbox,
                octree.node_name(id)
            );
        }
    }
    assert_eq!(total, octree.metadata().points);
}

#[test]
fn missing_hierarchy_file_is_an_io_error() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    std::fs::remove_file(dir.join("hierarchy.bin")).unwrap();

    let err = Octree::open(&dir).unwrap_err();
    assert!(matches!(err, cirrus_core::Error::Io(_)), "got {err:?}");
}

#[test]
fn byte_size_not_a_multiple_of_the_record_size_is_a_format_error() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);

    // Widen the record schema behind the data's back: 20-byte records, 24-byte layout.
    let path = dir.join("metadata.json");
    let mut metadata = Metadata::read(&path).unwrap();
    metadata
        .attributes
        .push(Attribute::new("curvature", AttributeType::Float, 1));
    metadata.write(&path).unwrap();

    let octree = Octree::open(&dir).unwrap();
    assert_eq!(octree.layout().record_size, 24);
    let err = octree.read_node(octree.root()).unwrap_err();
    assert!(
        matches!(err, cirrus_core::Error::Format { .. }),
        "got {err:?}"
    );
}

#[test]
fn hierarchy_chunk_past_the_file_is_a_format_error() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);

    let path = dir.join("metadata.json");
    let mut metadata = Metadata::read(&path).unwrap();
    metadata.hierarchy.first_chunk_size =
        std::fs::metadata(dir.join("hierarchy.bin")).unwrap().len() + NODE_RECORD_SIZE as u64;
    metadata.write(&path).unwrap();

    let err = Octree::open(&dir).unwrap_err();
    assert!(
        matches!(err, cirrus_core::Error::Format { .. }),
        "got {err:?}"
    );
}

#[test]
fn proxy_chunk_past_the_file_is_a_format_error() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);

    let bytes = std::fs::read(dir.join("hierarchy.bin")).unwrap();
    let start = NODE_RECORD_SIZE;
    let byte_offset = i64::from_le_bytes(bytes[start + 6..start + 14].try_into().unwrap());
    let byte_size = bytes.len() as i64 - byte_offset + NODE_RECORD_SIZE as i64;
    set_hierarchy_record_byte_size(&dir, 1, byte_size);

    let octree = Octree::open(&dir).unwrap();
    let proxy = octree.children(octree.root()).next().unwrap();
    assert!(octree.try_children(proxy).is_err());

    // Legacy traversal logs the expansion failure and exposes no children.
    assert_eq!(octree.children(proxy).count(), 0);
    let err = octree.read_node(proxy).unwrap_err();
    assert!(
        matches!(err, cirrus_core::Error::Format { .. }),
        "got {err:?}"
    );
}

#[test]
fn node_byte_size_must_match_its_point_count() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    set_hierarchy_record_byte_size(&dir, 0, 20);

    let octree = Octree::open(&dir).unwrap();
    let err = octree.read_node(octree.root()).unwrap_err();
    assert!(
        matches!(err, cirrus_core::Error::Format { .. }),
        "got {err:?}"
    );
}

#[test]
fn hierarchy_chunk_record_count_must_match_its_bfs_shape() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);

    let path = dir.join("metadata.json");
    let mut metadata = Metadata::read(&path).unwrap();
    metadata.hierarchy.first_chunk_size += NODE_RECORD_SIZE as u64;
    metadata.write(&path).unwrap();

    let err = Octree::open(&dir).unwrap_err();
    assert!(
        matches!(err, cirrus_core::Error::Format { .. }),
        "got {err:?}"
    );
}

#[test]
fn simultaneous_proxy_expansion_keeps_child_order_and_count_stable() {
    use std::sync::{Arc, Barrier};

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);
    let octree = Arc::new(Octree::open(&dir).unwrap());
    let proxy = octree.children(octree.root()).next().unwrap();
    let barrier = Arc::new(Barrier::new(3));

    let workers: Vec<_> = (0..2)
        .map(|_| {
            let octree = Arc::clone(&octree);
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                octree.children(proxy).collect::<Vec<_>>()
            })
        })
        .collect();
    barrier.wait();

    let expected = vec!["r00".to_string(), "r03".to_string()];
    for worker in workers {
        let names = worker
            .join()
            .unwrap()
            .into_iter()
            .map(|id| octree.node_name(id))
            .collect::<Vec<_>>();
        assert_eq!(names, expected);
    }
    assert_eq!(octree.node_count_loaded(), 11);
}

#[test]
fn proxy_chunk_root_must_not_be_a_proxy_record() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);

    let path = dir.join("hierarchy.bin");
    let mut bytes = std::fs::read(&path).unwrap();
    let first_chunk = NODE_RECORD_SIZE * 2;
    let leaf_chunk_offset =
        i64::from_le_bytes(bytes[first_chunk + 6..first_chunk + 14].try_into().unwrap()) as usize;
    bytes[leaf_chunk_offset] = 2;
    std::fs::write(path, bytes).unwrap();

    let octree = Octree::open(&dir).unwrap();
    let leaf_proxy = octree.children(octree.root()).nth(1).unwrap();
    let before = octree.node(leaf_proxy);
    let count_before = octree.node_count_loaded();
    assert!(octree.try_children(leaf_proxy).is_err());
    assert_eq!(octree.children(leaf_proxy).count(), 0);
    let err = octree.read_node(leaf_proxy).unwrap_err();
    assert!(
        matches!(err, cirrus_core::Error::Format { .. }),
        "got {err:?}"
    );
    assert_eq!(octree.node(leaf_proxy), before);
    assert_eq!(octree.node_count_loaded(), count_before);
}

#[test]
fn proxy_chunk_root_point_count_must_match_without_mutation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("test.octree");
    write_test_octree(&dir, 1);

    let path = dir.join("hierarchy.bin");
    let mut bytes = std::fs::read(&path).unwrap();
    let proxy_offset = i64::from_le_bytes(
        bytes[NODE_RECORD_SIZE + 6..NODE_RECORD_SIZE + 14]
            .try_into()
            .unwrap(),
    ) as usize;
    bytes[proxy_offset + 2..proxy_offset + 6].copy_from_slice(&999u32.to_le_bytes());
    std::fs::write(path, bytes).unwrap();

    let octree = Octree::open(&dir).unwrap();
    let proxy = octree.children(octree.root()).next().unwrap();
    let before = octree.node(proxy);
    let count_before = octree.node_count_loaded();
    assert!(octree.try_children(proxy).is_err());
    assert_eq!(octree.children(proxy).count(), 0);
    let err = octree.read_node(proxy).unwrap_err();
    assert!(
        matches!(err, cirrus_core::Error::Format { .. }),
        "got {err:?}"
    );
    assert_eq!(octree.node(proxy), before);
    assert_eq!(octree.node_count_loaded(), count_before);
}

#[test]
fn open_rejects_unsupported_version_and_encoding() {
    for (field, value) in [("version", "1.8"), ("encoding", "BROTLI")] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("test.octree");
        write_test_octree(&dir, 1);

        let path = dir.join("metadata.json");
        let mut metadata = Metadata::read(&path).unwrap();
        match field {
            "version" => metadata.version = value.to_string(),
            "encoding" => metadata.encoding = value.to_string(),
            _ => unreachable!(),
        }
        metadata.write(&path).unwrap();

        let err = Octree::open(&dir).unwrap_err();
        assert!(
            matches!(err, cirrus_core::Error::Format { .. }),
            "{field}: {err:?}"
        );
    }
}
