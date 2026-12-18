//! Full-resolution LAS/LAZ export of converted octrees.

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use common::synth::{ground_scene, octree as synth_octree};
use common::{random_cloud, write_las, TestPoint};
use nebula_core::convert::{convert, ConvertOptions};
use nebula_core::edits::{Layer, LayerSpec, Members};
use nebula_core::export::{export_las, ExportCloud, ExportField, ExportOptions, FieldSource};
use nebula_core::field::{FieldHeader, FieldWriter};
use nebula_core::merge::{merge_clouds, MergeOptions};
use nebula_core::source::MergeInput;
use nebula_core::{Aabb, CancelToken, Error, NodeId, Octree};

fn cancel() -> CancelToken {
    Arc::new(AtomicBool::new(false))
}

/// Converts `points` with `spacing` into an octree.
fn fixture(points: &[TestPoint], spacing: f64) -> (tempfile::TempDir, Octree) {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("in.las");
    write_las(&input, points);
    let output = directory.path().join("out.octree");
    let options = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: Some(spacing),
        memory_budget: None,
        threads: Some(2),
        force: false,
        normals: Default::default(),
    };
    convert(&options, &|_| {}, &cancel()).unwrap();
    (directory, Octree::open(&output).unwrap())
}

fn cube(edge: f64) -> Aabb {
    Aabb::new([0.0; 3], [edge; 3])
}

/// 20 000 points in one octant of a 20 m cube, so the octree has several nodes.
fn multi_node(seed: u64) -> (tempfile::TempDir, Octree) {
    let mut points = random_cloud(20_000, seed, cube(10.0));
    points.push(TestPoint {
        xyz: [20.0; 3],
        ..points[0]
    });
    let (dir, octree) = fixture(&points, 4.0);
    assert!(nodes_in_order(&octree).len() > 1);
    (dir, octree)
}

fn translate(t: [f64; 3]) -> [[f64; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

fn cloud(octree: Octree, layers: Vec<Layer>) -> ExportCloud {
    let local_to_world = translate(octree.metadata().offset);
    ExportCloud {
        octree: Arc::new(octree),
        layers,
        local_to_world,
        fields: Vec::new(),
    }
}

fn all_classes(rgb: bool, laz: bool) -> ExportOptions {
    ExportOptions {
        classes: (0..=255).collect(),
        rgb,
        laz,
        fields: Vec::new(),
    }
}

fn nodes_in_order(octree: &Octree) -> Vec<NodeId> {
    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        nebula_core::Descend::Yes
    });
    ids
}

fn export(
    clouds: &[ExportCloud],
    path: &Path,
    options: &ExportOptions,
) -> nebula_core::Result<nebula_core::export::ExportSummary> {
    export_las(clouds, path, options, &cancel(), &|_, _| {})
}

fn read_data(path: &Path) -> (las::Header, las::PointData) {
    let mut reader = las::Reader::from_path(path).unwrap();
    let header = reader.header().clone();
    (header, reader.read_all().unwrap())
}

fn read_points(path: &Path) -> (las::Header, Vec<las::Point>) {
    let (header, data) = read_data(path);
    (header, data.points().map(|p| p.unwrap()).collect())
}

#[test]
fn read_positions_match_read_node() {
    let (_dir, octree) = fixture(&random_cloud(2_000, 1, cube(10.0)), 1.0);
    for id in nodes_in_order(&octree) {
        let data = octree.read_node(id).unwrap();
        let positions = octree.read_positions(id).unwrap();
        assert_eq!(positions.len(), data.len());
        for (q, local) in positions.iter().zip(&data.positions) {
            assert_eq!(octree.quantizer().dequantize_local(*q), *local);
        }
    }
}

#[test]
fn untransformed_cloud_keeps_stored_integers() {
    let (dir, octree) = fixture(&random_cloud(2_000, 2, cube(10.0)), 1.0);
    let metadata = octree.metadata().clone();
    let clouds = [cloud(octree, Vec::new())];
    let path = dir.path().join("out.las");
    let summary = export(&clouds, &path, &all_classes(true, false)).unwrap();
    assert_eq!(summary.points, metadata.points);
    let (header, data) = read_data(&path);
    let points: Vec<las::Point> = data.points().map(|p| p.unwrap()).collect();
    let raws: Vec<[i32; 3]> = data
        .x_raw()
        .zip(data.y_raw())
        .zip(data.z_raw())
        .map(|((x, y), z)| [x, y, z])
        .collect();
    assert_eq!((header.version().major, header.version().minor), (1, 4));
    assert_eq!(header.point_format().to_u8().unwrap(), 7);
    let t = header.transforms();
    assert_eq!([t.x.scale, t.y.scale, t.z.scale], metadata.scale);
    assert_eq!([t.x.offset, t.y.offset, t.z.offset], metadata.offset);
    assert_eq!(points.len() as u64, metadata.points);

    let octree = &clouds[0].octree;
    let mut i = 0;
    for id in nodes_in_order(octree) {
        let data = octree.read_node(id).unwrap();
        for (k, q) in octree.read_positions(id).unwrap().iter().enumerate() {
            let p = &points[i];
            assert_eq!(raws[i], *q);
            let [r, g, b] = data.rgb.as_ref().unwrap()[k];
            let color = p.color.unwrap();
            assert_eq!([color.red, color.green, color.blue], [r, g, b]);
            assert_eq!(p.intensity, data.intensity.as_ref().unwrap()[k]);
            assert_eq!((p.return_number, p.number_of_returns), (1, 1));
            i += 1;
        }
    }
}

#[test]
fn transform_is_applied() {
    let (dir, octree) = fixture(&random_cloud(2_000, 3, cube(10.0)), 1.0);
    let metadata = octree.metadata().clone();
    let t = [
        metadata.offset[0] + 100.0,
        metadata.offset[1] + 200.0,
        metadata.offset[2] + 5.0,
    ];
    // translate(t) * rotate_z(90 degrees), column-major.
    let m = [
        [0.0, 1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [t[0], t[1], t[2], 1.0],
    ];
    let mut c = cloud(octree, Vec::new());
    c.local_to_world = m;
    let path = dir.path().join("out.las");
    export(std::slice::from_ref(&c), &path, &all_classes(true, false)).unwrap();
    let (_, points) = read_points(&path);

    let mut i = 0;
    for id in nodes_in_order(&c.octree) {
        for q in c.octree.read_positions(id).unwrap() {
            let local = [0, 1, 2].map(|a| f64::from(q[a]) * metadata.scale[a]);
            let expected = [-local[1] + t[0], local[0] + t[1], local[2] + t[2]];
            let p = &points[i];
            for (got, want) in [p.x, p.y, p.z].iter().zip(expected) {
                assert!((got - want).abs() <= metadata.scale[0] / 2.0 + 1e-9);
            }
            i += 1;
        }
    }
    assert_eq!(i, points.len());
}

#[test]
fn merged_clouds_use_the_finest_scale() {
    let (dir, fine) = fixture(&random_cloud(1_000, 4, cube(10.0)), 1.0);
    let (_dir2, coarse) = fixture(&random_cloud(1_000, 5, cube(200.0)), 20.0);
    assert!(fine.metadata().scale[0] < coarse.metadata().scale[0]);
    let first_offset = fine.metadata().offset;
    let fine_scale = fine.metadata().scale;
    let clouds = [cloud(fine, Vec::new()), cloud(coarse, Vec::new())];
    let total: u64 = clouds.iter().map(|c| c.octree.metadata().points).sum();
    let path = dir.path().join("out.las");
    let summary = export(&clouds, &path, &all_classes(true, false)).unwrap();
    assert_eq!(summary.points, total);
    let (header, points) = read_points(&path);
    let t = header.transforms();
    assert_eq!([t.x.scale, t.y.scale, t.z.scale], fine_scale);
    assert_eq!([t.x.offset, t.y.offset, t.z.offset], first_offset);
    assert_eq!(points.len() as u64, total);
}

/// `translate(offset) * scale(s)`, column-major.
fn scaled(offset: [f64; 3], s: f64) -> [[f64; 4]; 4] {
    let mut m = translate(offset);
    for (axis, column) in m.iter_mut().take(3).enumerate() {
        column[axis] = s;
    }
    m
}

#[test]
fn scaled_clouds_round_trip_within_the_step() {
    for s in [0.98, 1.02] {
        let (dir, octree) = fixture(&random_cloud(2_000, 7, cube(10.0)), 1.0);
        let metadata = octree.metadata().clone();
        let mut c = cloud(octree, Vec::new());
        c.local_to_world = scaled(metadata.offset, s);
        let path = dir.path().join("out.las");
        let summary = export(std::slice::from_ref(&c), &path, &all_classes(true, false)).unwrap();
        let (header, points) = read_points(&path);
        let t = header.transforms();
        let step = [t.x.scale, t.y.scale, t.z.scale];
        for axis in 0..3 {
            let want = metadata.scale[axis] * s;
            assert!((step[axis] - want).abs() <= 1e-15 * want);
            assert_eq!(summary.scale[axis], step[axis]);
        }
        assert_eq!(points.len() as u64, metadata.points);

        let mut i = 0;
        for id in nodes_in_order(&c.octree) {
            for q in c.octree.read_positions(id).unwrap() {
                let p = &points[i];
                for (axis, got) in [p.x, p.y, p.z].into_iter().enumerate() {
                    let want =
                        metadata.offset[axis] + s * f64::from(q[axis]) * metadata.scale[axis];
                    assert!((got - want).abs() <= step[axis] / 2.0 + 1e-9);
                }
                i += 1;
            }
        }
        assert_eq!(i, points.len());
    }
}

#[test]
fn merged_scale_takes_the_finest_scaled_step() {
    let (dir, octree) = fixture(&random_cloud(1_000, 8, cube(10.0)), 1.0);
    let metadata = octree.metadata().clone();
    let octree = Arc::new(octree);
    let clouds = [0.5, 1.0].map(|s| ExportCloud {
        octree: octree.clone(),
        layers: Vec::new(),
        local_to_world: scaled(metadata.offset, s),
        fields: Vec::new(),
    });
    let path = dir.path().join("out.las");
    let summary = export(&clouds, &path, &all_classes(true, false)).unwrap();
    let (header, _) = read_points(&path);
    let t = header.transforms();
    let want = metadata.scale.map(|step| step * 0.5);
    assert_eq!([t.x.scale, t.y.scale, t.z.scale], want);
    assert_eq!(summary.scale, want);
}

#[test]
fn pdrf6_and_laz_round_trip() {
    let (dir, octree) = fixture(&random_cloud(2_000, 6, cube(10.0)), 1.0);
    let total = octree.metadata().points;
    let clouds = [cloud(octree, Vec::new())];
    let path = dir.path().join("out.laz");
    export(&clouds, &path, &all_classes(false, true)).unwrap();
    let (header, points) = read_points(&path);
    assert_eq!(header.point_format().to_u8().unwrap(), 6);
    assert!(header.point_format().is_compressed);
    assert!(points.iter().all(|p| p.color.is_none()));
    assert_eq!(points.len() as u64, total);
}

#[test]
fn layers_set_classes_and_unexported_classes_are_dropped() {
    let (dir, octree) = multi_node(7);
    let root = octree.node(octree.root()).num_points;
    assert!(u64::from(root) < octree.metadata().points);
    let mut members = Members::default();
    members.insert("r", root, (0..root).collect());
    let layer = Layer {
        spec: LayerSpec {
            id: 1,
            ops: Vec::new(),
            target: 6,
            visible: Vec::new(),
            clip: None,
            scene_clip: None,
        },
        members,
        complete: true,
    };
    let total = octree.metadata().points;
    let clouds = [cloud(octree, vec![layer])];
    let path = dir.path().join("out.las");

    let options = ExportOptions {
        classes: vec![6],
        ..all_classes(true, false)
    };
    export(&clouds, &path, &options).unwrap();
    let (_, points) = read_points(&path);
    assert_eq!(points.len(), root as usize);
    assert!(points.iter().all(|p| u8::from(p.classification) == 6));
    std::fs::remove_file(&path).unwrap();

    let options = ExportOptions {
        classes: vec![0],
        ..all_classes(true, false)
    };
    export(&clouds, &path, &options).unwrap();
    let (_, points) = read_points(&path);
    assert_eq!(points.len() as u64, total - u64::from(root));
    assert!(points.iter().all(|p| u8::from(p.classification) == 0));
}

#[test]
fn cancel_removes_the_partial_file() {
    let (dir, octree) = multi_node(8);
    let clouds = [cloud(octree, Vec::new())];
    let path = dir.path().join("out.las");
    let part = dir.path().join("out.las.part");
    let token = cancel();
    let seen_part = AtomicBool::new(false);
    let result = export_las(
        &clouds,
        &path,
        &all_classes(true, false),
        &token,
        &|_, _| {
            seen_part.store(part.exists(), Ordering::Relaxed);
            token.store(true, Ordering::Relaxed);
        },
    );
    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(
        seen_part.load(Ordering::Relaxed),
        "a .part existed before the cancel"
    );
    assert!(!path.exists());
    assert!(!part.exists());
}

#[test]
fn existing_target_is_never_replaced() {
    let (dir, octree) = multi_node(10);
    let clouds = [cloud(octree, Vec::new())];
    let path = dir.path().join("out.las");
    let part = dir.path().join("out.las.part");
    let result = export_las(
        &clouds,
        &path,
        &all_classes(true, false),
        &cancel(),
        // Someone creates the target while the export runs.
        &|_, _| std::fs::write(&path, b"mine").unwrap(),
    );
    assert!(matches!(result, Err(Error::Invalid(_))));
    assert_eq!(std::fs::read(&path).unwrap(), b"mine");
    assert!(!part.exists());
}

#[test]
fn existing_part_is_never_touched() {
    let (dir, octree) = multi_node(11);
    let clouds = [cloud(octree, Vec::new())];
    let path = dir.path().join("out.las");
    let part = dir.path().join("out.las.part");
    std::fs::write(&part, b"mine").unwrap();
    let result = export(&clouds, &path, &all_classes(true, false));
    assert!(matches!(result, Err(Error::Io(_))));
    assert_eq!(std::fs::read(&part).unwrap(), b"mine");
    assert!(!path.exists());
}

#[test]
fn progress_reaches_the_total() {
    let (dir, octree) = multi_node(9);
    let total = octree.metadata().points;
    let clouds = [cloud(octree, Vec::new())];
    let calls = Mutex::new(Vec::new());
    export_las(
        &clouds,
        &dir.path().join("out.las"),
        &all_classes(true, false),
        &cancel(),
        &|done, total| calls.lock().unwrap().push((done, total)),
    )
    .unwrap();
    let calls = calls.into_inner().unwrap();
    assert!(calls.len() > 1);
    assert_eq!(*calls.last().unwrap(), (total, total));
}

/// A complete layer over the root node's `range`, classing it as `target`.
fn root_layer(id: u64, target: u32, root: u32, range: std::ops::Range<u32>) -> Layer {
    let mut members = Members::default();
    members.insert("r", root, range.collect());
    Layer {
        spec: LayerSpec {
            id,
            ops: Vec::new(),
            target,
            visible: Vec::new(),
            clip: None,
            scene_clip: None,
        },
        members,
        complete: true,
    }
}

#[test]
fn deleted_points_are_withheld_with_their_kept_code() {
    let (dir, octree) = multi_node(10);
    let root = octree.node(octree.root()).num_points;
    assert!(root >= 15);
    let total = octree.metadata().points;
    let clouds = [cloud(
        octree,
        vec![
            root_layer(1, 6, root, 0..10),
            root_layer(2, 256, root, 5..15),
        ],
    )];
    let path = dir.path().join("out.las");

    let options = ExportOptions {
        classes: vec![0, 6, 256],
        ..all_classes(true, false)
    };
    export(&clouds, &path, &options).unwrap();
    let (_, points) = read_points(&path);
    assert_eq!(points.len() as u64, total);
    // The root is written first.
    for (i, p) in points.iter().enumerate() {
        let deleted = (5..15).contains(&i);
        assert_eq!(p.is_withheld, deleted, "point {i}");
        let code = if i < 10 { 6 } else { 0 };
        assert_eq!(u8::from(p.classification), code, "point {i}");
    }
    std::fs::remove_file(&path).unwrap();

    let options = ExportOptions {
        classes: vec![0, 6],
        ..all_classes(true, false)
    };
    export(&clouds, &path, &options).unwrap();
    let (_, points) = read_points(&path);
    assert_eq!(points.len() as u64, total - 10);
    assert!(points.iter().all(|p| !p.is_withheld));
}

#[test]
fn code_12_becomes_overlap() {
    let (dir, octree) = multi_node(11);
    let root = octree.node(octree.root()).num_points;
    let clouds = [cloud(octree, vec![root_layer(1, 12, root, 0..root)])];
    let path = dir.path().join("out.las");
    let options = ExportOptions {
        classes: vec![12],
        ..all_classes(true, false)
    };
    export(&clouds, &path, &options).unwrap();
    let (_, points) = read_points(&path);
    assert_eq!(points.len(), root as usize);
    assert!(points
        .iter()
        .all(|p| p.is_overlap && p.classification == las::point::Classification::Unclassified));
}

#[test]
fn nothing_exported_writes_an_empty_file() {
    let (dir, octree) = fixture(&random_cloud(2_000, 12, cube(10.0)), 1.0);
    let clouds = [cloud(octree, Vec::new())];
    let path = dir.path().join("out.las");
    let options = ExportOptions {
        classes: Vec::new(),
        ..all_classes(true, false)
    };
    let summary = export(&clouds, &path, &options).unwrap();
    assert_eq!(summary.points, 0);
    assert_eq!(read_points(&path).1.len(), 0);
}

#[test]
fn field_nodes_follow_export_order() {
    let (_dir, octree) = multi_node(1);
    let expected: Vec<(String, u32)> = nodes_in_order(&octree)
        .into_iter()
        .filter(|id| octree.node(*id).num_points > 0)
        .map(|id| (octree.node_name(id), octree.node(id).num_points))
        .collect();
    let got = nebula_core::field::field_nodes(&octree).unwrap();
    assert_eq!(got, expected);
    let total: u64 = got.iter().map(|(_, n)| u64::from(*n)).sum();
    assert_eq!(total, octree.metadata().points);
}

#[test]
fn scalar_fields_round_trip_bit_exact() {
    use nebula_core::field::field_nodes;
    use nebula_core::source::las::parse_extra_bytes_vlr;

    let (dir, a) = multi_node(11);
    let (_dir_b, b) = multi_node(12);
    let root = a.node(a.root()).num_points;
    assert!(root >= 15);
    // Field `d` for A only: i * 1e-3 per point, NaN first in node 1, -0.0 first in node 2.
    let nodes = field_nodes(&a).unwrap();
    assert!(nodes.len() > 2);
    let path = dir.path().join("d.field");
    let header = FieldHeader {
        name: "d".into(),
        unit: "m".into(),
    };
    let mut writer = FieldWriter::create(&path, &header, &a).unwrap();
    // The values the export must write, in visiting order, class 2 (root 5..10) dropped.
    let mut expected = Vec::new();
    let mut i = 0u32;
    for (n, (name, count)) in nodes.iter().enumerate() {
        let mut values: Vec<f32> = (0..*count).map(|p| (i + p) as f32 * 1e-3).collect();
        i += count;
        match n {
            1 => values[0] = f32::NAN,
            2 => values[0] = -0.0,
            _ => {}
        }
        writer.write(name, 0, &values).unwrap();
        expected.extend(
            values
                .iter()
                .enumerate()
                .filter(|(p, _)| n != 0 || !(5..10).contains(p))
                .map(|(_, v)| v.to_bits()),
        );
    }
    writer.finish().unwrap();
    let a_points = expected.len();
    let mut cloud_a = cloud(a, vec![root_layer(1, 2, root, 5..10)]);
    cloud_a.fields = vec![Some(FieldSource::File(path))];
    let cloud_b = cloud(b, Vec::new());
    let b_points = cloud_b.octree.metadata().points as usize;
    expected.extend(std::iter::repeat_n(f32::NAN.to_bits(), b_points));
    let clouds = [cloud_a, cloud_b];

    for laz in [false, true] {
        let out = dir.path().join(if laz { "m.laz" } else { "m.las" });
        let options = ExportOptions {
            classes: (0..=255).filter(|c| *c != 2).collect(),
            fields: vec![ExportField {
                name: "d".into(),
                description: "run".into(),
            }],
            ..all_classes(false, laz)
        };
        export(&clouds, &out, &options).unwrap();
        let (header, points) = read_points(&out);
        let descriptors = parse_extra_bytes_vlr(header.vlrs());
        assert_eq!(descriptors.len(), 1);
        assert_eq!(
            (descriptors[0].name.as_str(), descriptors[0].data_type),
            ("d", 9)
        );
        let vlr = header
            .vlrs()
            .iter()
            .find(|v| v.record_id == 4)
            .expect("extra bytes vlr");
        assert_eq!(vlr.data[3] & 1, 1);
        assert_eq!(vlr.data[40..48], f64::NAN.to_le_bytes());
        assert_eq!(points.len(), expected.len());
        assert!(points.len() > a_points);
        let got: Vec<u32> = points
            .iter()
            .map(|p| u32::from_le_bytes(p.extra_bytes[..4].try_into().unwrap()))
            .collect();
        assert_eq!(got, expected, "laz = {laz}");
    }
}

/// A field file of `octree` holding each point's own global x.
fn x_field(path: &Path, octree: &Octree) {
    let header = FieldHeader {
        name: "f".into(),
        unit: String::new(),
    };
    let mut writer = FieldWriter::create(path, &header, octree).unwrap();
    // The traversal `field_nodes` follows.
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        stack.extend(octree.try_children(id).unwrap().into_iter().rev());
        if octree.node(id).num_points > 0 {
            let x: Vec<f32> = octree
                .read_positions(id)
                .unwrap()
                .into_iter()
                .map(|q| octree.quantizer().dequantize_global(q)[0] as f32)
                .collect();
            writer.write(&octree.node_name(id), 0, &x).unwrap();
        }
    }
    writer.finish().unwrap();
}

/// A merged cache of two scenes whose extra attribute `f` is each point's global x.
fn stored_x() -> (tempfile::TempDir, std::path::PathBuf) {
    let out = tempfile::tempdir().unwrap();
    let inputs = [1, 2].map(|seed| {
        let (dir, octree) = synth_octree(&ground_scene(20_000, seed), 1.0);
        let field = dir.path().join("f.field");
        x_field(&field, &octree);
        let to_world = translate(octree.metadata().offset);
        let input = MergeInput {
            name: format!("scene {seed}"),
            cloud: ExportCloud {
                octree: Arc::new(octree),
                layers: Vec::new(),
                local_to_world: to_world,
                fields: Vec::new(),
            },
            fields: vec![("f".to_string(), field)],
        };
        (dir, input)
    });
    let options = MergeOptions {
        name: "merged".into(),
        output: out.path().join("merged.octree"),
        source_field: false,
        memory_budget: None,
        threads: Some(2),
    };
    let (_dirs, inputs): (Vec<_>, Vec<_>) = inputs.into_iter().unzip();
    merge_clouds(inputs, &options, &|_| {}, &cancel()).unwrap();
    (out, options.output)
}

fn stored_options(name: &str) -> ExportOptions {
    ExportOptions {
        fields: vec![ExportField {
            name: name.into(),
            description: String::new(),
        }],
        ..all_classes(false, false)
    }
}

fn extra_of(point: &las::Point) -> f32 {
    f32::from_le_bytes(point.extra_bytes[..4].try_into().unwrap())
}

/// Every written point carries its own x, `shift` metres east of where it was stored.
fn assert_follows(points: &[las::Point], shift: f64) {
    assert!(!points.is_empty());
    for (i, p) in points.iter().enumerate() {
        let want = f64::from(extra_of(p)) + shift;
        assert!((p.x - want).abs() < 0.01, "point {i}: {} vs {want}", p.x);
    }
}

#[test]
fn a_stored_field_is_written_as_an_extra_byte() {
    let (dir, cache) = stored_x();
    let octree = Octree::open(&cache).unwrap();
    assert!(nodes_in_order(&octree).len() > 1);
    let total = octree.metadata().points;
    let mut c = cloud(octree, Vec::new());
    c.fields = vec![Some(FieldSource::Extra("f".into()))];
    let path = dir.path().join("out.las");
    export(&[c], &path, &stored_options("f")).unwrap();
    let (header, points) = read_points(&path);
    assert_eq!(header.point_format().extra_bytes, 4);
    assert_eq!(points.len() as u64, total);
    assert_follows(&points, 0.0);
}

#[test]
fn a_stored_field_follows_its_point_in_a_part() {
    let (dir, cache) = stored_x();
    let full = Octree::open(&cache).unwrap();
    let mut mask = Members::default();
    for id in nodes_in_order(&full) {
        let count = full.node(id).num_points;
        mask.insert(&full.node_name(id), count, (1..count).step_by(2).collect());
    }
    let kept = mask.point_count();
    assert!(kept > 0 && kept < full.metadata().points);
    let mut part = Octree::open(&cache).unwrap();
    part.apply_mask(Arc::new(mask)).unwrap();
    let mut c = cloud(part, Vec::new());
    c.fields = vec![Some(FieldSource::Extra("f".into()))];
    let path = dir.path().join("part.las");
    export(&[c], &path, &stored_options("f")).unwrap();
    let (_, points) = read_points(&path);
    assert_eq!(points.len() as u64, kept);
    assert_follows(&points, 0.0);
}

#[test]
fn a_stored_field_of_a_cloud_with_a_transform_and_deleted_points() {
    let (dir, cache) = stored_x();
    let octree = Octree::open(&cache).unwrap();
    let root = octree.node(octree.root()).num_points;
    assert!(root >= 10);
    let total = octree.metadata().points;
    let o = octree.metadata().offset;
    let mut c = cloud(octree, vec![root_layer(1, 256, root, 0..10)]);
    c.local_to_world = translate([o[0] + 100.0, o[1] + 200.0, o[2] + 5.0]);
    c.fields = vec![Some(FieldSource::Extra("f".into()))];
    let path = dir.path().join("out.las");
    export(&[c], &path, &stored_options("f")).unwrap();
    let (_, points) = read_points(&path);
    assert_eq!(points.len() as u64, total - 10);
    assert_follows(&points, 100.0);
}

#[test]
fn a_cloud_without_the_field_writes_nan() {
    let (dir, cache) = stored_x();
    // Another name in a cache that has extras, then a cache with none.
    let other = Octree::open(&cache).unwrap();
    let (_plain_dir, plain) = fixture(&random_cloud(2_000, 13, cube(10.0)), 1.0);
    for (i, octree) in [other, plain].into_iter().enumerate() {
        let total = octree.metadata().points;
        let mut c = cloud(octree, Vec::new());
        c.fields = vec![Some(FieldSource::Extra("g".into()))];
        let path = dir.path().join(format!("out{i}.las"));
        export(&[c], &path, &stored_options("g")).unwrap();
        let (_, points) = read_points(&path);
        assert_eq!(points.len() as u64, total);
        assert!(points.iter().all(|p| extra_of(p).is_nan()), "cache {i}");
    }
}

#[test]
fn an_extra_byte_of_a_converted_las_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut descriptor = [0u8; nebula_core::source::las::EXTRA_BYTES_DESCRIPTOR_SIZE];
    descriptor[2] = 9;
    descriptor[4..14].copy_from_slice(b"curvature\0");
    let mut builder = las::Builder::from((1, 4));
    builder.point_format = las::point::Format::new(0).unwrap();
    builder.point_format.extra_bytes = 4;
    builder.vlrs.push(las::Vlr {
        user_id: "LASF_Spec".into(),
        record_id: 4,
        description: String::new(),
        data: descriptor.to_vec(),
    });
    let input = dir.path().join("in.las");
    let mut writer = las::Writer::from_path(&input, builder.into_header().unwrap()).unwrap();
    for i in 0..8u8 {
        writer
            .write_point(las::Point {
                x: f64::from(i),
                extra_bytes: (0.5 + f32::from(i)).to_le_bytes().to_vec(),
                ..Default::default()
            })
            .unwrap();
    }
    writer.close().unwrap();
    let output = dir.path().join("out.octree");
    let options = ConvertOptions {
        inputs: vec![input],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: Some(1),
        force: false,
        normals: Default::default(),
    };
    convert(&options, &|_| {}, &cancel()).unwrap();

    let mut c = cloud(Octree::open(&output).unwrap(), Vec::new());
    c.fields = vec![Some(FieldSource::Extra("curvature".into()))];
    let path = dir.path().join("back.las");
    export(&[c], &path, &stored_options("curvature")).unwrap();
    let (_, points) = read_points(&path);
    assert_eq!(points.len(), 8);
    for p in &points {
        assert_eq!(extra_of(p), 0.5 + p.x.round() as f32, "x {}", p.x);
    }
}
