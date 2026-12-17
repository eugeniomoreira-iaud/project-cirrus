use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use cirrus_core::edits::{
    group, plane_from_points, select, ClassIndex, ClipFrame, CloudClip, FilterSpec, LassoGeometry,
    LayerKind, LayerSpec, Members, PlaneGeometry, SelectOp,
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

fn lasso_kind(polygon: &[[f64; 2]], local_to_clip: [[f64; 4]; 4]) -> LayerKind {
    LayerKind::Lasso(LassoGeometry {
        polygon: polygon.to_vec(),
        local_to_clip,
        viewport: [100, 100],
    })
}

fn lasso(polygon: &[[f64; 2]], local_to_clip: [[f64; 4]; 4]) -> LayerSpec {
    LayerSpec {
        scene_clip: None,
        id: 1,
        ops: vec![SelectOp::Add(lasso_kind(polygon, local_to_clip))],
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
        &[],
        &source_classes,
        &|_| true,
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
    let mut clip = CloudClip {
        min: [-1.0; 3],
        max: [-0.25, 1.0, 1.0],
        keep_inside: true,
        yaw: 0.0,
    };
    spec.clip = Some(clip);
    assert_eq!(indices(&run(&fixture.octree, &spec), "r"), [0, 3, 6]);
    clip.keep_inside = false;
    spec.clip = Some(clip);
    assert_eq!(
        indices(&run(&fixture.octree, &spec), "r"),
        [1, 2, 4, 5, 7, 8]
    );
}

#[test]
fn selection_respects_a_turned_clip_box() {
    let fixture = octree(&grid(), &[]);
    let mut spec = lasso(&WHOLE, IDENTITY);
    let mut clip = CloudClip {
        min: [-0.75, -0.1, -1.0],
        max: [0.75, 0.1, 1.0],
        keep_inside: true,
        yaw: 0.0,
    };
    spec.clip = Some(clip);
    assert_eq!(indices(&run(&fixture.octree, &spec), "r"), [3, 4, 5]);
    clip.yaw = std::f64::consts::FRAC_PI_2;
    spec.clip = Some(clip);
    assert_eq!(indices(&run(&fixture.octree, &spec), "r"), [1, 4, 7]);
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
        &[],
        &deleted_centre,
        &|_| true,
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
        ops: vec![SelectOp::Add(LayerKind::Plane(plane))],
        ..lasso(&WHOLE, IDENTITY)
    };
    assert_eq!(indices(&run(&fixture.octree, &spec), "r"), [0, 1]);
}

#[test]
fn plane_bounds_clip_the_selection() {
    // Two coplanar 1 x 1 m patches on z = 0, 1 m apart in x.
    let patch = |x0: f64| -> Vec<[f64; 3]> {
        (0..5)
            .flat_map(|i| (0..5).map(move |j| [x0 + 0.25 * i as f64, -0.5 + 0.25 * j as f64, 0.0]))
            .collect()
    };
    let mut points = patch(-1.5);
    points.extend(patch(0.5));
    let fixture = octree(&points, &[]);
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let plane = |bounds| PlaneGeometry {
        point: [0.0; 3],
        normal: [0.0, 0.0, 1.0],
        tolerance: 0.005,
        bounds,
    };
    let spec = |plane| LayerSpec {
        ops: vec![SelectOp::Add(LayerKind::Plane(plane))],
        ..lasso(&WHOLE, IDENTITY)
    };
    let first = ClipFrame::oriented([-1.0, 0.0, 0.0], axes, [0.51, 0.51, 0.005]);
    let clipped = run(&fixture.octree, &spec(plane(Some(first))));
    assert_eq!(indices(&clipped, "r"), (0..25).collect::<Vec<u32>>());
    let both = run(&fixture.octree, &spec(plane(None)));
    assert_eq!(indices(&both, "r"), (0..50).collect::<Vec<u32>>());
}

#[test]
fn class_op_selects_only_that_effective_class() {
    // Every source code is 2; points 1 and 4 are reclassified to 6.
    let fixture = octree(&grid(), &[]);
    let effective = |_: &str, data: &NodeData| -> Vec<ClassIndex> {
        (0..data.positions.len())
            .map(|i| if i == 1 || i == 4 { 6 } else { 2 })
            .collect()
    };
    let run = |class, visible: &[ClassIndex]| {
        let spec = LayerSpec {
            ops: vec![SelectOp::Add(LayerKind::Class(class))],
            visible: visible.to_vec(),
            ..lasso(&WHOLE, IDENTITY)
        };
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let members = select(
            &fixture.octree,
            &spec,
            &[],
            &effective,
            &|_| true,
            &cancel,
            &|_, _| {},
            &|_, _, _| {},
        )
        .unwrap();
        indices(&members, "r")
    };
    assert_eq!(run(6, &[2, 6]), [1, 4]);
    assert_eq!(run(2, &[2, 6]), [0, 2, 3, 5, 6, 7, 8]);
    // A hidden class selects nothing.
    assert!(run(6, &[2]).is_empty());
}

#[test]
fn old_plane_layers_parse() {
    let json = r#"{"point":[1.0,2.0,3.0],"normal":[0.0,0.0,1.0],"tolerance":0.005}"#;
    let plane: PlaneGeometry = serde_json::from_str(json).unwrap();
    assert_eq!(plane.bounds, None);
    assert_eq!(serde_json::to_string(&plane).unwrap(), json);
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
fn node_filter_limits_the_visit() {
    let fixture = eight_children();
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let published = Mutex::new(Vec::new());
    let totals = Mutex::new(Vec::new());
    let members = select(
        &fixture.octree,
        &lasso(&WHOLE, IDENTITY),
        &[],
        &source_classes,
        &|node| node == "r3",
        &cancel,
        &|done, total| totals.lock().unwrap().push((done, total)),
        &|node, _, _| published.lock().unwrap().push(node.to_string()),
    )
    .unwrap();
    assert_eq!(published.into_inner().unwrap(), ["r3"]);
    assert_eq!(members.nodes().collect::<Vec<_>>(), ["r3"]);
    assert_eq!(totals.into_inner().unwrap(), [(2, 2)]);
}

fn ops_run(octree: &Octree, ops: Vec<SelectOp>) -> Vec<u32> {
    let spec = LayerSpec {
        ops,
        ..lasso(&WHOLE, IDENTITY)
    };
    indices(&run(octree, &spec), "r")
}

fn add(polygon: &[[f64; 2]]) -> SelectOp {
    SelectOp::Add(lasso_kind(polygon, IDENTITY))
}

#[test]
fn subtract_removes_from_the_selection() {
    let fixture = octree(&grid(), &[]);
    let ops = vec![
        add(&WHOLE),
        SelectOp::Subtract(lasso_kind(&CENTRE, IDENTITY)),
    ];
    assert_eq!(ops_run(&fixture.octree, ops), [0, 1, 2, 3, 5, 6, 7, 8]);
}

#[test]
fn invert_flips_the_set_so_far() {
    let fixture = octree(&grid(), &[]);
    let ops = vec![add(&CENTRE), SelectOp::Invert];
    assert_eq!(ops_run(&fixture.octree, ops), [0, 1, 2, 3, 5, 6, 7, 8]);
    let ops = vec![add(&CENTRE), SelectOp::Invert, add(&CENTRE)];
    assert_eq!(ops_run(&fixture.octree, ops), [0, 1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn invert_of_nothing_selects_eligible() {
    let fixture = octree(&grid(), &[]);
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let hidden_centre = |_: &str, data: &NodeData| {
        (0..data.len() as u32)
            .map(|index| if index == 4 { 300 } else { 2 })
            .collect::<Vec<ClassIndex>>()
    };
    let spec = LayerSpec {
        ops: vec![SelectOp::Invert],
        ..lasso(&WHOLE, IDENTITY)
    };
    let members = select(
        &fixture.octree,
        &spec,
        &[],
        &hidden_centre,
        &|_| true,
        &cancel,
        &|_, _| {},
        &|_, _, _| {},
    )
    .unwrap();
    assert_eq!(indices(&members, "r"), [0, 1, 2, 3, 5, 6, 7, 8]);
}

#[test]
fn cancel_stops_the_job() {
    let fixture = eight_children();
    let cancel: CancelToken = Arc::new(AtomicBool::new(true));
    let published = Mutex::new(0);
    let result = select(
        &fixture.octree,
        &lasso(&WHOLE, IDENTITY),
        &[],
        &source_classes,
        &|_| true,
        &cancel,
        &|_, _| {},
        &|_, _, _| *published.lock().unwrap() += 1,
    );
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(*published.lock().unwrap(), 0);
}

fn sor() -> FilterSpec {
    FilterSpec::StatisticalOutlier { k: 6, n: 1.0 }
}

fn filter_hits(indices: Vec<u32>) -> Vec<(FilterSpec, Arc<Members>)> {
    let mut members = Members::default();
    members.insert("r", 9, indices);
    vec![(sor(), Arc::new(members))]
}

fn run_with(
    octree: &Octree,
    ops: Vec<SelectOp>,
    hits: &[(FilterSpec, Arc<Members>)],
) -> Result<Members, Error> {
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let spec = LayerSpec {
        ops,
        ..lasso(&WHOLE, IDENTITY)
    };
    select(
        octree,
        &spec,
        hits,
        &source_classes,
        &|_| true,
        &cancel,
        &|_, _| {},
        &|_, _, _| {},
    )
}

#[test]
fn filter_op_folds_precomputed_hits() {
    let fixture = octree(&grid(), &[]);
    let hits = filter_hits(vec![0, 4]);
    let filter = || LayerKind::Filter(sor());
    let ran = |ops| indices(&run_with(&fixture.octree, ops, &hits).unwrap(), "r");
    assert_eq!(ran(vec![SelectOp::Add(filter())]), [0, 4]);
    assert_eq!(
        ran(vec![
            SelectOp::Add(filter()),
            SelectOp::Subtract(lasso_kind(&CENTRE, IDENTITY)),
        ]),
        [0]
    );
    assert_eq!(
        ran(vec![SelectOp::Add(filter()), SelectOp::Invert]),
        [1, 2, 3, 5, 6, 7, 8]
    );
}

#[test]
fn missing_filter_hits_fail() {
    let fixture = octree(&grid(), &[]);
    let ops = vec![SelectOp::Add(LayerKind::Filter(sor()))];
    assert!(matches!(
        run_with(&fixture.octree, ops, &[]),
        Err(Error::Invalid(_))
    ));
}

/// Groups by the sign of x: 0 left, 1 right, the middle column left out.
fn by_side(_: &str, data: &NodeData, _: &[ClassIndex]) -> cirrus_core::Result<Vec<Option<u32>>> {
    Ok(data
        .positions
        .iter()
        .map(|p| match p[0] {
            x if x < 0.0 => Some(0),
            x if x > 0.0 => Some(1),
            _ => None,
        })
        .collect())
}

fn run_group(
    octree: &Octree,
    spec: &LayerSpec,
    effective: &(dyn Fn(&str, &NodeData) -> Vec<ClassIndex> + Sync),
) -> (BTreeMap<u32, Members>, BTreeMap<u32, u64>) {
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let published = Mutex::new(BTreeMap::new());
    let groups = group(octree, spec, effective, &by_side, &cancel, &|counts| {
        let mut published = published.lock().unwrap();
        for (&group, &count) in counts {
            *published.entry(group).or_insert(0) += count;
        }
    })
    .unwrap();
    (groups, published.into_inner().unwrap())
}

#[test]
fn group_counts_eligible_points_by_key() {
    let fixture = octree(&grid(), &[grid()]);
    let (groups, published) = run_group(&fixture.octree, &lasso(&WHOLE, IDENTITY), &source_classes);
    for node in ["r", "r0"] {
        assert_eq!(indices(&groups[&0], node), [0, 3, 6]);
        assert_eq!(indices(&groups[&1], node), [2, 5, 8]);
    }
    assert_eq!(groups.len(), 2);
    assert_eq!(published, BTreeMap::from([(0, 6), (1, 6)]));
}

#[test]
fn group_leaves_hidden_and_clipped_points() {
    let fixture = octree(&grid(), &[]);
    // Point 0 is reclassified to a hidden class; the clip box keeps y < 0.25.
    let effective = |_: &str, data: &NodeData| -> Vec<ClassIndex> {
        (0..data.len())
            .map(|i| if i == 0 { 6 } else { 2 })
            .collect()
    };
    let spec = LayerSpec {
        clip: Some(CloudClip {
            min: [-1.0; 3],
            max: [1.0, 0.25, 1.0],
            keep_inside: true,
            yaw: 0.0,
        }),
        ..lasso(&WHOLE, IDENTITY)
    };
    let (groups, published) = run_group(&fixture.octree, &spec, &effective);
    assert_eq!(indices(&groups[&0], "r"), [3]);
    assert_eq!(indices(&groups[&1], "r"), [2, 5]);
    assert_eq!(published, BTreeMap::from([(0, 1), (1, 2)]));
}

#[test]
fn group_reads_a_masked_octree_in_its_own_numbering() {
    let mut fixture = octree(&grid(), &[]);
    let mut mask = Members::default();
    mask.insert("r", 9, vec![1, 3, 5, 7]);
    fixture.octree.apply_mask(Arc::new(mask)).unwrap();
    let (groups, _) = run_group(&fixture.octree, &lasso(&WHOLE, IDENTITY), &source_classes);
    // Kept points 1, 3, 5, 7 are x = 0, -0.5, 0.5, 0: part indices 1 and 2.
    assert_eq!(indices(&groups[&0], "r"), [1]);
    assert_eq!(indices(&groups[&1], "r"), [2]);
    let cache = groups[&1].lift(fixture.octree.mask().map(Arc::as_ref));
    assert_eq!(indices(&cache, "r"), [5]);
}
