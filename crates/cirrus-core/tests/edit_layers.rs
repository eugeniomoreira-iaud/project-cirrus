use cirrus_core::edits::{
    merge_classes, read_layer, write_layer, CloudClip, FilterSpec, LassoGeometry, Layer, LayerKind,
    LayerSpec, Members, NodeMembers, SelectOp,
};

fn lasso_layer(id: u64, target: u32, nodes: &[(&str, u32, Vec<u32>)]) -> Layer {
    let mut members = Members::default();
    for (name, points, indices) in nodes {
        members.insert(name, *points, indices.clone());
    }
    Layer {
        spec: LayerSpec {
            scene_clip: None,
            id,
            ops: vec![
                SelectOp::Add(LayerKind::Lasso(LassoGeometry {
                    polygon: vec![[0.0, 0.0], [10.0, 0.0], [5.0, 8.0]],
                    local_to_clip: [
                        [1.0, 0.0, 0.0, 0.0],
                        [0.0, 1.0, 0.0, 0.0],
                        [0.0, 0.0, 1.0, 0.0],
                        [0.25, -3.5, 0.0, 1.0],
                    ],
                    viewport: [1920, 1080],
                })),
                SelectOp::Invert,
            ],
            target,
            visible: vec![2, 6],
            clip: Some(CloudClip {
                min: [-1.0, -2.0, -3.0],
                max: [1.0, 2.0, 3.0],
                keep_inside: true,
                yaw: 0.0,
            }),
        },
        members,
        complete: false,
    }
}

#[test]
fn members_pick_the_smaller_encoding() {
    let mut members = Members::default();
    members.insert("r0", 1_000, vec![999, 4, 500, 4]);
    let dense = (0..900).rev().collect::<Vec<u32>>();
    members.insert("r1", 1_000, dense.clone());

    let sparse = members.get("r0").unwrap();
    assert!(matches!(sparse, NodeMembers::List(_)));
    assert_eq!(sparse.iter().collect::<Vec<_>>(), [4, 500, 999]);
    assert!(sparse.contains(500) && !sparse.contains(501));

    let full = members.get("r1").unwrap();
    assert!(matches!(full, NodeMembers::Bitmap(_)));
    assert_eq!(
        full.iter().collect::<Vec<_>>(),
        (0..900).collect::<Vec<_>>()
    );
    assert!(full.contains(899) && !full.contains(900));

    assert_eq!(members.point_count(), 903);
    assert_eq!(members.nodes().collect::<Vec<_>>(), ["r0", "r1"]);
    assert!(members.get("r2").is_none());
}

#[test]
fn layer_round_trips_through_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("7.layer");
    let layer = lasso_layer(
        7,
        300,
        &[("r0", 1_000, vec![1, 2, 3]), ("r07", 64, (0..60).collect())],
    );

    write_layer(&path, &layer).unwrap();
    assert_eq!(read_layer(&path).unwrap(), layer);

    let bytes = std::fs::read(&path).unwrap();
    for cut in [0, 4, 12, bytes.len() / 2, bytes.len() - 1] {
        std::fs::write(&path, &bytes[..cut]).unwrap();
        assert!(read_layer(&path).is_err(), "truncated at {cut}");
    }
    let mut wrong = bytes.clone();
    wrong[0] = b'X';
    std::fs::write(&path, wrong).unwrap();
    assert!(read_layer(&path).is_err(), "wrong magic");
    let mut old = bytes;
    old[..8].copy_from_slice(b"CIRLYR01");
    std::fs::write(&path, old).unwrap();
    assert!(read_layer(&path).is_err(), "old version");
}

#[test]
fn merge_takes_the_last_containing_layer() {
    let a = lasso_layer(1, 300, &[("r0", 3, vec![0, 1])]);
    let b = lasso_layer(2, 6, &[("r0", 3, vec![1])]);

    assert_eq!(merge_classes(&[2, 2, 2], "r0", &[&a, &b]), [300, 6, 2]);
    assert_eq!(merge_classes(&[2, 2, 2], "r0", &[&b]), [2, 6, 2]);
}

#[test]
fn merge_ignores_other_nodes() {
    let layer = lasso_layer(1, 300, &[("r0", 3, vec![0, 1, 2])]);

    assert_eq!(merge_classes(&[2, 5, 9], "r1", &[&layer]), [2, 5, 9]);
}

#[test]
fn filter_layer_round_trips() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("8.layer");
    let mut layer = lasso_layer(8, 301, &[("r0", 10, vec![1, 2])]);
    layer.spec.ops = [
        FilterSpec::StatisticalOutlier { k: 6, n: 1.0 },
        FilterSpec::RadiusOutlier {
            radius: 0.5,
            min_neighbours: 4,
        },
        FilterSpec::SmallCluster {
            voxel: 0.25,
            min_points: 50,
        },
    ]
    .into_iter()
    .map(|filter| SelectOp::Add(LayerKind::Filter(filter)))
    .collect();

    write_layer(&path, &layer).unwrap();
    assert_eq!(read_layer(&path).unwrap(), layer);
}
