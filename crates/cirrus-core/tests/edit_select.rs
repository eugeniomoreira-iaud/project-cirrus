use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cirrus_core::edits::{
    plane_from_points, select, ClassIndex, LassoGeometry, LayerKind, LayerSpec, Members,
};
use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{
    Attribute, AttributeType, BoundingBox, HierarchyInfo, Metadata, Quantizer,
};
use cirrus_core::{CancelToken, Error, NodeData, Octree};

struct Fixture {
    _directory: tempfile::TempDir,
    octree: Octree,
}

/// A classified octree: `root` points in `r`, then `children[i]` in `r{i}`.
fn octree(root: &[[f64; 3]], children: &[Vec<[f64; 3]>]) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("test.octree");
    std::fs::create_dir_all(&path).unwrap();
    let mut attributes = RecordLayout::standard_attributes(false, false, false, &[]);
    attributes.push(Attribute::new("classification", AttributeType::Uint8, 1));
    let layout = RecordLayout::from_attributes(&attributes).unwrap();
    let quantizer = Quantizer {
        offset: [0.0; 3],
        scale: [0.001; 3],
    };
    let mut data = Vec::new();
    let mut write = |points: &[[f64; 3]]| {
        let byte_offset = data.len() as i64;
        for point in points {
            let start = data.len();
            layout.write_record(&mut data, quantizer.quantize(*point), None, None, None, &[]);
            layout.set_classification(&mut data[start..], 2);
        }
        TreeNode {
            num_points: points.len() as u32,
            byte_offset,
            byte_size: data.len() as i64 - byte_offset,
            children: Default::default(),
        }
    };
    let mut tree = write(root);
    for (index, points) in children.iter().enumerate() {
        tree.children[index] = Some(Box::new(write(points)));
    }
    let hierarchy = encode_hierarchy(&tree, 8);
    std::fs::write(path.join("octree.bin"), &data).unwrap();
    std::fs::write(path.join("hierarchy.bin"), hierarchy.bytes).unwrap();
    let total = root.len() + children.iter().map(Vec::len).sum::<usize>();
    Metadata {
        version: "2.0".to_string(),
        name: "select-test".to_string(),
        description: String::new(),
        points: total as u64,
        projection: String::new(),
        hierarchy: HierarchyInfo {
            first_chunk_size: hierarchy.first_chunk_size,
            step_size: 8,
            depth: hierarchy.depth,
        },
        offset: [0.0; 3],
        scale: [0.001; 3],
        spacing: 0.5,
        bounding_box: BoundingBox {
            min: [-2.0; 3],
            max: [2.0; 3],
        },
        encoding: "DEFAULT".to_string(),
        attributes,
        sources: Vec::new(),
    }
    .write(&path.join("metadata.json"))
    .unwrap();
    Fixture {
        octree: Octree::open(&path).unwrap(),
        _directory: directory,
    }
}

/// Row-major 3×3 grid at z = 0: index `row * 3 + column`, x and y in −0.5, 0, 0.5.
fn grid() -> Vec<[f64; 3]> {
    let steps = [-0.5, 0.0, 0.5];
    steps
        .iter()
        .flat_map(|&y| steps.iter().map(move |&x| [x, y, 0.0]))
        .collect()
}

const IDENTITY: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Pixel square around the viewport centre; the grid's other points project
/// to 25 or 75 on a 100×100 viewport.
const CENTRE: [[f64; 2]; 4] = [[40.0, 40.0], [60.0, 40.0], [60.0, 60.0], [40.0, 60.0]];
const WHOLE: [[f64; 2]; 4] = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]];

fn lasso(polygon: &[[f64; 2]], local_to_clip: [[f64; 4]; 4]) -> LayerSpec {
    LayerSpec {
        id: 1,
        kind: LayerKind::Lasso(LassoGeometry {
            polygon: polygon.to_vec(),
            local_to_clip,
            viewport: [100, 100],
        }),
        target: 6,
        visible: vec![2],
        clip: None,
    }
}

fn source_classes(_: &str, data: &NodeData) -> Vec<ClassIndex> {
    data.classification
        .as_ref()
        .unwrap()
        .iter()
        .map(|&code| u32::from(code))
        .collect()
}

fn run(octree: &Octree, spec: &LayerSpec) -> Members {
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    select(
        octree,
        spec,
        &source_classes,
        &[],
        &cancel,
        &|_, _| {},
        &|_, _, _| {},
    )
    .unwrap()
}

fn indices(members: &Members, node: &str) -> Vec<u32> {
    members
        .get(node)
        .map(|node| node.iter().collect())
        .unwrap_or_default()
}

#[test]
fn lasso_selects_points_inside_the_polygon() {
    let fixture = octree(&grid(), &[]);
    let members = run(&fixture.octree, &lasso(&CENTRE, IDENTITY));
    assert_eq!(indices(&members, "r"), [4]);
}

#[test]
fn lasso_skips_points_behind_the_camera() {
    let fixture = octree(&[[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]], &[]);
    // w = z: both points land on the centre pixel, the second from behind.
    let mut behind = IDENTITY;
    behind[2] = [0.0, 0.0, 1.0, 1.0];
    behind[3] = [0.0, 0.0, 0.0, 0.0];
    let members = run(&fixture.octree, &lasso(&CENTRE, behind));
    assert_eq!(indices(&members, "r"), [0]);
}

#[test]
fn selection_respects_clip_box() {
    let fixture = octree(&grid(), &[]);
    let mut spec = lasso(&WHOLE, IDENTITY);
    spec.clip = Some(([-1.0; 3], [-0.25, 1.0, 1.0], true));
    assert_eq!(indices(&run(&fixture.octree, &spec), "r"), [0, 3, 6]);
    spec.clip = Some(([-1.0; 3], [-0.25, 1.0, 1.0], false));
    assert_eq!(
        indices(&run(&fixture.octree, &spec), "r"),
        [1, 2, 4, 5, 7, 8]
    );
}

#[test]
fn selection_skips_hidden_and_deleted_points() {
    let fixture = octree(&grid(), &[]);
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let deleted_centre = |_: &str, data: &NodeData| {
        (0..data.len() as u32)
            .map(|index| if index == 4 { 300 } else { 2 })
            .collect::<Vec<ClassIndex>>()
    };
    let members = select(
        &fixture.octree,
        &lasso(&WHOLE, IDENTITY),
        &deleted_centre,
        &[],
        &cancel,
        &|_, _| {},
        &|_, _, _| {},
    )
    .unwrap();
    assert_eq!(indices(&members, "r"), [0, 1, 2, 3, 5, 6, 7, 8]);
}

#[test]
fn plane_selects_the_slab() {
    let fixture = octree(&[[0.0, 0.0, 0.0], [0.3, 0.2, 0.004], [0.0, 0.0, 0.02]], &[]);
    let plane = plane_from_points([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.005).unwrap();
    assert!((plane.normal[2].abs() - 1.0).abs() < 1e-12);
    let spec = LayerSpec {
        kind: LayerKind::Plane(plane),
        ..lasso(&WHOLE, IDENTITY)
    };
    assert_eq!(indices(&run(&fixture.octree, &spec), "r"), [0, 1]);
}

#[test]
fn collinear_points_are_rejected() {
    let error = plane_from_points([0.0; 3], [1.0; 3], [2.0; 3], 0.1).unwrap_err();
    assert_eq!(error.to_string(), "The three points are in a line.");
}

#[test]
fn moved_cloud_keeps_members() {
    let fixture = octree(&grid(), &[]);
    let before = run(&fixture.octree, &lasso(&CENTRE, IDENTITY));
    // The cloud moved +0.5 in x: local x = −0.5 now projects to the centre.
    let mut moved = IDENTITY;
    moved[3] = [0.5, 0.0, 0.0, 1.0];
    let after = run(&fixture.octree, &lasso(&CENTRE, moved));
    assert_eq!(indices(&before, "r"), [4]);
    assert_eq!(indices(&after, "r"), [3]);
}

fn eight_children() -> Fixture {
    let children = (0..8)
        .map(|index| vec![[f64::from(index) * 0.1, 0.0, 0.0]; 2])
        .collect::<Vec<_>>();
    octree(&grid(), &children)
}

#[test]
fn loaded_nodes_publish_first() {
    let fixture = eight_children();
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let published = Mutex::new(Vec::new());
    let members = select(
        &fixture.octree,
        &lasso(&WHOLE, IDENTITY),
        &source_classes,
        &["r3".to_string()],
        &cancel,
        &|_, _| {},
        &|node, _, _| published.lock().unwrap().push(node.to_string()),
    )
    .unwrap();
    let published = published.into_inner().unwrap();
    assert_eq!(published[0], "r3");
    assert_eq!(published.len(), 9);
    assert_eq!(members.point_count(), 9 + 16);
}

#[test]
fn cancel_stops_the_job() {
    let fixture = eight_children();
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let published = Mutex::new(0);
    let result = select(
        &fixture.octree,
        &lasso(&WHOLE, IDENTITY),
        &source_classes,
        &["r".to_string()],
        &cancel,
        &|_, _| {},
        &|_, _, _| {
            *published.lock().unwrap() += 1;
            cancel.store(true, Ordering::Release);
        },
    );
    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(*published.lock().unwrap() < 9);
}
