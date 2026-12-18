use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

use cirrus_core::format::hierarchy::{encode_hierarchy, TreeNode};
use cirrus_core::format::layout::RecordLayout;
use cirrus_core::format::metadata::{
    BoundingBox, HierarchyInfo, Metadata, Quantizer, SourceFingerprint,
};
use cirrus_core::plane::Plane;
use cirrus_core::planes::{DetectedPlane, PlaneParams};
use cirrus_core::register::{
    refine_points, solve_pairs, CloudPoints, Pair, PairOptions, Params, Setup, Similarity, Which,
};
use cirrus_core::{convert, Aabb, ConvertOptions, Octree};
use cirrus_render::{CloudKey, CloudView, ColorMode, Transform};

use cirrus_core::field::{field_nodes, FieldHeader, FieldWriter};

use crate::analysis::{AnalysisRun, Coverage, FieldCloud, FieldRecord};
use crate::c2c_job::C2cSide;
use crate::planes_job::{self, PlanesParams, PlanesSummary};
use crate::registration::{PickRef, RecordCloud, RegistrationRecord};
use crate::scene::tests::two_cloud_scene;
use crate::scene::{default_pivot, CloudState, SourceIdentity};
use crate::scene_file::TransformDto;

pub fn write_test_octree(path: &Path, original_source: Option<&Path>) {
    write_test_tree(path, original_source, 0);
}

/// A one-point root with `children` one-point children `r0`, `r1`, …; node
/// `i` in that order holds the point (0.1 i + 0.1, 0.5, 0.5).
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
    for index in 0..=children {
        layout.write_record(
            &mut data,
            quantizer.quantize([0.1 * index as f64 + 0.1, 0.5, 0.5]),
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

/// A record of `cloud` (its current transform) with clamp [-0.1, 0.1], unit
/// "m", coverage WholeCloud, path `dir/<id>.field` (not written).
pub fn field_record(dir: &Path, id: u64, cloud: &CloudState, created: i64) -> FieldRecord {
    FieldRecord {
        id,
        name: "Test field".to_owned(),
        unit: "m".to_owned(),
        run: 0,
        coverage: Coverage::WholeCloud,
        cloud: FieldCloud {
            id: cloud.persistent_cloud_id,
            name: cloud.name.clone(),
            transform: TransformDto::from(&cloud.view.transform),
        },
        reference: None,
        clamp: [-0.1, 0.1],
        lod: None,
        path: dir
            .join(format!("{id}.field"))
            .to_string_lossy()
            .replace('\\', "/"),
        created,
        note: None,
        shared: Vec::new(),
    }
}

/// Writes `record.path` for `octree` with value `value(node_index, point_index)`.
pub fn write_field(record: &FieldRecord, octree: &Octree, value: impl Fn(usize, usize) -> f32) {
    let nodes = field_nodes(octree).unwrap();
    let header = FieldHeader {
        name: record.name.clone(),
        unit: record.unit.clone(),
    };
    let mut writer = FieldWriter::create(Path::new(&record.path), &header, octree).unwrap();
    for (index, (name, count)) in nodes.iter().enumerate() {
        let values: Vec<f32> = (0..*count as usize).map(|p| value(index, p)).collect();
        writer.write(name, 0, &values).unwrap();
    }
    writer.finish().unwrap();
}

pub fn analysis_run(id: u64, created: i64) -> AnalysisRun {
    AnalysisRun {
        id,
        created,
        kind: "Test".to_owned(),
        title: "Test · Cloud 1".to_owned(),
        metric: "RMS 1.0 mm".to_owned(),
        params: serde_json::Value::Null,
        summary: serde_json::Value::Null,
    }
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

/// The lattice step of `corner_lattice`, metres.
const H: f64 = 0.05;

/// A room corner (floor and two walls) on a 0.05 m lattice, offset off the
/// sampling cell edges.
pub fn corner_lattice() -> Vec<[f64; 3]> {
    let steps = |len: f64| -> Vec<f64> {
        (0..(len / H).round() as usize)
            .map(|i| (i as f64 + 0.37) * H)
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
    lattice
}

/// The plan 10 room slice: a 4 x 3 m room whose walls stop 0.10 m short of
/// each corner, a door in the bottom wall, a point every 2 mm, at z 0.95,
/// 1.0 and 1.05. Five wall pieces.
pub fn room_slice() -> Vec<[f64; 3]> {
    let walls = [
        ([0.1, 0.0], [1.5, 0.0]),
        ([2.4, 0.0], [3.9, 0.0]),
        ([0.1, 3.0], [3.9, 3.0]),
        ([0.0, 0.1], [0.0, 2.9]),
        ([4.0, 0.1], [4.0, 2.9]),
    ];
    let mut points = Vec::new();
    for (from, to) in walls {
        let length: f64 = (to[0] - from[0]) + (to[1] - from[1]);
        for k in 0..=(length / 0.002).round() as usize {
            let t = k as f64 * 0.002 / length;
            for z in [0.95, 1.0, 1.05] {
                points.push([
                    from[0] + (to[0] - from[0]) * t,
                    from[1] + (to[1] - from[1]) * t,
                    z,
                ]);
            }
        }
    }
    points
}

/// The 0.4 degree, (0.03, -0.02) m offset the moving lattice sits at.
pub fn lattice_offset() -> Similarity {
    let half = 0.2_f64.to_radians();
    Similarity {
        rotation: [0.0, 0.0, half.sin(), half.cos()],
        translation: [0.03, -0.02, 0.0],
        scale: 1.0,
    }
}

/// Writes `points` as an ASCII PLY in `dir`, converts it with default spacing
/// and opens it as cloud `id` at the identity transform.
pub fn lattice_cloud(dir: &Path, id: u64, points: &[[f64; 3]]) -> (CloudState, Arc<Octree>) {
    let mut ply = format!(
        "ply\nformat ascii 1.0\nelement vertex {}\nproperty double x\nproperty double y\nproperty double z\nend_header\n",
        points.len()
    );
    for p in points {
        writeln!(ply, "{} {} {}", p[0], p[1], p[2]).unwrap();
    }
    let input = dir.join(format!("cloud{id}.ply"));
    std::fs::write(&input, ply).unwrap();
    let output = dir.join(format!("cloud{id}.octree"));
    let options = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: Some(1),
        force: false,
        normals: Default::default(),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    convert(&options, &|_| {}, &cancel).unwrap();
    let octree = Octree::open(&output).unwrap();
    let metadata = octree.metadata().clone();
    let key = CloudKey { id, generation: 0 };
    let cloud = CloudState {
        key,
        name: format!("cloud {id}"),
        original_input: PathBuf::new(),
        output_path: PathBuf::new(),
        source_identity: SourceIdentity { files: Vec::new() },
        persistent_cloud_id: id,
        view: CloudView {
            scene_clip: None,
            section_clip: None,
            section_dim: false,
            key,
            visible: true,
            transform: Transform::identity(default_pivot(&metadata)),
            clip: None,
            color: ColorMode::Elevation,
            point_size: 2.0,
            fade: 1.0,
            color_from: None,
            pane: None,
        },
        metadata,
        part: None,
    };
    (cloud, Arc::new(octree))
}

fn build_record(refine: bool) -> RegistrationRecord {
    let mut lattice = corner_lattice();
    // A far wall: three planes through one point say nothing about scale.
    let far: Vec<[f64; 3]> = lattice
        .iter()
        .filter(|p| p[0] == 0.0)
        .map(|p| [4.0, p[1], p[2]])
        .collect();
    lattice.extend(far);
    let off = lattice_offset();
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
        spacing: H,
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

/// Points of the box `lo` to `hi` on a 0.05 m lattice.
fn block(lo: [f64; 3], hi: [f64; 3]) -> Vec<[f64; 3]> {
    let n = |k: usize| ((hi[k] - lo[k]) / 0.05).round() as usize + 1;
    let mut points = Vec::new();
    for i in 0..n(0) {
        for j in 0..n(1) {
            for k in 0..n(2) {
                let at = |a: usize, s: usize| lo[a] + s as f64 * 0.05;
                points.push([at(0, i), at(1, j), at(2, k)]);
            }
        }
    }
    points
}

/// A 2 m square floor (1681 points), a box of 245 points and one of 75
/// standing on it, 0.4 m apart.
pub fn room() -> Vec<[f64; 3]> {
    let mut points = block([0.0, 0.0, 0.0], [2.0, 2.0, 0.0]);
    points.extend(block([0.8, 0.8, 0.05], [1.1, 1.1, 0.25]));
    points.extend(block([1.5, 0.2, 0.05], [1.7, 0.4, 0.15]));
    points
}

fn detected(
    centre: [f64; 3],
    normal: [f64; 3],
    axes: [[f64; 3]; 2],
    half: [f64; 2],
) -> DetectedPlane {
    DetectedPlane {
        plane: Plane {
            centre,
            normal,
            axes,
            ..Plane::default()
        },
        hull: Vec::new(),
        box_centre: centre,
        half: [half[0], half[1], 0.0],
        area: 4.0 * half[0] * half[1],
    }
}

/// A Planes run of cloud 1 with the floor of `room` (0) and a wall at x = 2 (1).
pub fn room_planes_run(side: &C2cSide) -> AnalysisRun {
    let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    let params = PlanesParams {
        cloud: 1,
        params: PlaneParams::default(),
        coverage: Coverage::VisiblePart,
        eye: [0.0; 3],
        local_to_world: side.local_to_world,
    };
    let summary = PlanesSummary {
        planes: vec![
            detected([1.0, 1.0, 0.0], z, [x, y], [1.0, 1.0]),
            detected([2.0, 1.0, 1.0], x, [y, z], [1.0, 1.0]),
        ],
        ..Default::default()
    };
    AnalysisRun {
        id: 3,
        created: 0,
        kind: planes_job::KIND.to_owned(),
        title: format!("Planes · {} · Visible part", side.name),
        metric: "2 found".to_owned(),
        params: serde_json::to_value(params).unwrap(),
        summary: serde_json::to_value(summary).unwrap(),
    }
}
