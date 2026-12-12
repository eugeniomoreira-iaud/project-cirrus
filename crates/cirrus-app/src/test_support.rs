use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{
    BoundingBox, HierarchyInfo, Metadata, Quantizer, SourceFingerprint,
};
use cirrus_core::register::{
    refine_points, solve_pairs, CloudPoints, Pair, PairOptions, Params, Setup, Similarity, Which,
};
use cirrus_core::Aabb;

use crate::registration::{PickRef, RecordCloud, RegistrationRecord};
use crate::scene::tests::two_cloud_scene;
use crate::scene_file::TransformDto;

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

/// Moving cloud 2 registered to cloud 1 of `two_cloud_scene()`, record 4, on
/// 12 Dec 2026 14:03 UTC: a room corner (floor and two walls) seen 0.4 degrees
/// and (0.03, -0.02) m off, with two of four picks 3 mm and 2 mm off. With `refine`, the
/// refined result is applied; without, Refine was skipped.
pub fn registration_record(refine: bool) -> RegistrationRecord {
    static REFINED: OnceLock<RegistrationRecord> = OnceLock::new();
    if refine {
        REFINED.get_or_init(|| build_record(true)).clone()
    } else {
        build_record(false)
    }
}

fn build_record(refine: bool) -> RegistrationRecord {
    // A 0.05 m lattice, offset off the sampling cell edges.
    let h = 0.05;
    let steps = |len: f64| -> Vec<f64> {
        (0..(len / h).round() as usize)
            .map(|i| (i as f64 + 0.37) * h)
            .collect()
    };
    let mut lattice = Vec::new();
    for a in steps(4.0) {
        for b in steps(4.0) {
            lattice.push([a, b, 0.0]);
        }
        for z in steps(2.5) {
            lattice.extend([[0.0, a, z], [a, 0.0, z]]);
        }
    }
    let half = 0.2_f64.to_radians();
    let off = Similarity {
        rotation: [0.0, 0.0, half.sin(), half.cos()],
        translation: [0.03, -0.02, 0.0],
        scale: 1.0,
    };
    let pairs = [
        ([3.5, 0.5, 0.0], [0.003, 0.0, 0.0]),
        ([0.5, 3.5, 0.0], [0.0; 3]),
        ([0.0, 2.0, 2.0], [0.0, -0.002, 0.0]),
        ([2.0, 0.0, 2.0], [0.0; 3]),
    ]
    .map(|(target, error)| {
        let moving = off.apply(target);
        Pair {
            moving: std::array::from_fn(|k| moving[k] + error[k]),
            target,
            sigma_moving: 0.002,
            sigma_target: 0.002,
        }
    })
    .to_vec();
    let start = solve_pairs(
        &pairs,
        PairOptions {
            keep_vertical: true,
            ..Default::default()
        },
    )
    .unwrap();
    let setup = Setup {
        region: Default::default(),
        pairs,
        start,
        params: Params {
            levels: 2,
            estimate_scale: true,
            keep_vertical: true,
            ..Default::default()
        },
    };
    let cloud = |points: Vec<[f64; 3]>| CloudPoints {
        local_to_world: Similarity::IDENTITY.matrix(),
        spacing: h,
        levels_read: 1,
        points,
    };
    let refinement = refine.then(|| {
        let moving = cloud(lattice.iter().map(|&p| off.apply(p)).collect());
        let cancel = Arc::new(AtomicBool::new(false));
        let (refinement, _) =
            refine_points(&moving, &cloud(lattice.clone()), &setup, &cancel, &|_| {}).unwrap();
        // The reports need iterations and a scale report: densify the lattice if not.
        assert!(!refinement.log.is_empty() && refinement.scale.is_some());
        refinement
    });
    let scene = two_cloud_scene();
    let pick = |node: &str, record, local| PickRef {
        node: node.to_owned(),
        record,
        local,
    };
    RegistrationRecord {
        id: 4,
        created: 1_797_033_600 + 14 * 3600 + 3 * 60,
        software: "0.1.0".to_owned(),
        moving: RecordCloud::of(&scene.clouds[1]),
        target: RecordCloud::of(&scene.clouds[0]),
        picks: setup
            .pairs
            .iter()
            .zip(0..)
            .map(|(pair, record)| {
                [
                    pick("r0", record, pair.moving),
                    pick("r1", record, pair.target),
                ]
            })
            .collect(),
        applied: refinement.as_ref().map_or(Which::Pairs, |r| r.offered),
        refinement,
        setup,
        result: TransformDto::from(&scene.clouds[1].view.transform),
    }
}
