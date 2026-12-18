//! An octree read as a point source: transform, layers, mask and fields applied.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::synth::{ground_scene, octree, octree_normals};
use nebula_core::edits::{Layer, LayerSpec, Members};
use nebula_core::export::ExportCloud;
use nebula_core::field::{field_nodes, FieldFile, FieldHeader, FieldWriter};
use nebula_core::source::{
    octree_info, AttributeSet, MergeInput, OctreeSource, PointBatch, PointSource, SourceInfo,
};
use nebula_core::{convert, ConvertOptions, Descend, Octree};

type Matrix = [[f64; 4]; 4];

const IDENTITY: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn input(
    octree: Octree,
    layers: Vec<Layer>,
    m: Matrix,
    fields: Vec<(String, PathBuf)>,
) -> MergeInput {
    MergeInput {
        name: "a".into(),
        cloud: ExportCloud {
            octree: Arc::new(octree),
            layers,
            local_to_world: m,
            fields: Vec::new(),
        },
        fields,
    }
}

fn set_of(inputs: &[&MergeInput]) -> AttributeSet {
    let infos: Vec<SourceInfo> = inputs.iter().map(|i| octree_info(i)).collect();
    AttributeSet::union(&infos)
}

/// Every point of `input`, as `read_batches` yields them, in small batches.
fn read_all(input: MergeInput, set: &AttributeSet, source: Option<(String, f32)>) -> PointBatch {
    let mut source = OctreeSource::new(input, set, source).unwrap();
    let mut all = PointBatch::default();
    source
        .read_batches(1000, &mut |batch| {
            assert!(batch.len() <= 1000);
            all.xyz.extend(batch.xyz);
            if let Some(src) = batch.rgb {
                all.rgb.get_or_insert_with(Vec::new).extend(src);
            }
            if let Some(src) = batch.intensity {
                all.intensity.get_or_insert_with(Vec::new).extend(src);
            }
            if let Some(src) = batch.normals {
                all.normals.get_or_insert_with(Vec::new).extend(src);
            }
            if let Some(src) = batch.classification {
                all.classification.get_or_insert_with(Vec::new).extend(src);
            }
            for (name, values) in batch.extras {
                match all.extras.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, out)) => out.extend(values),
                    None => all.extras.push((name, values)),
                }
            }
            Ok(())
        })
        .unwrap();
    all
}

fn scene() -> (tempfile::TempDir, Octree) {
    octree(&ground_scene(40_000, 1), 4.0)
}

fn node_ids(octree: &Octree) -> Vec<nebula_core::NodeId> {
    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    ids
}

fn layer(target: u32, root: u32, count: u32) -> Layer {
    let mut members = Members::default();
    members.insert("r", root, (0..count).collect());
    Layer {
        spec: LayerSpec {
            id: 1,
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

/// A field file of `octree` with `value(node index in traversal, point index)`.
fn field_file(dir: &Path, file: &str, octree: &Octree, value: impl Fn(u32) -> f32) -> PathBuf {
    let path = dir.join(file);
    let header = FieldHeader {
        name: "f".into(),
        unit: String::new(),
    };
    let mut writer = FieldWriter::create(&path, &header, octree).unwrap();
    for (name, count) in field_nodes(octree).unwrap() {
        let values: Vec<f32> = (0..count).map(&value).collect();
        writer.write(&name, 0, &values).unwrap();
    }
    writer.finish().unwrap();
    path
}

#[test]
fn world_positions_match_the_transform() {
    let (_dir, octree) = scene();
    let step = octree.metadata().scale;
    // translate * rotate_z(90 degrees) * scale(2), column-major.
    let m = [
        [0.0, 2.0, 0.0, 0.0],
        [-2.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 2.0, 0.0],
        [100.0, 200.0, 5.0, 1.0],
    ];
    let mut expected = Vec::new();
    for id in node_ids(&octree) {
        for q in octree.read_positions(id).unwrap() {
            let l = [0, 1, 2].map(|a| f64::from(q[a]) * step[a]);
            expected.push([-2.0 * l[1] + 100.0, 2.0 * l[0] + 200.0, 2.0 * l[2] + 5.0]);
        }
    }
    let input = input(octree, Vec::new(), m, Vec::new());
    let set = set_of(&[&input]);
    let batch = read_all(input, &set, None);
    assert_eq!(batch.xyz.len(), expected.len());
    for (got, want) in batch.xyz.iter().zip(&expected) {
        for a in 0..3 {
            assert!((got[a] - want[a]).abs() < 1e-9, "{got:?} != {want:?}");
        }
    }
}

#[test]
fn deleted_points_are_left_out() {
    let (_dir, octree) = scene();
    let total = octree.metadata().points as usize;
    let root = octree.node(octree.root()).num_points;
    assert!(
        root >= 10 && (root as usize) < total,
        "root {root} total {total}"
    );
    let input = input(octree, vec![layer(256, root, 10)], IDENTITY, Vec::new());
    let set = set_of(&[&input]);
    let batch = read_all(input, &set, None);
    assert_eq!(batch.len(), total - 10);
    // A deleted point does not count as a class either.
    assert_eq!(batch.classification.unwrap().len(), total - 10);
}

#[test]
fn effective_class_after_a_layer() {
    let (_dir, octree) = scene();
    let total = octree.metadata().points as usize;
    let root = octree.node(octree.root()).num_points;
    let input = input(octree, vec![layer(6, root, 10)], IDENTITY, Vec::new());
    let set = set_of(&[&input]);
    assert!(set.classification);
    let classes = read_all(input, &set, None).classification.unwrap();
    assert_eq!(classes.len(), total);
    assert!(classes[..10].iter().all(|&c| c == 6));
    assert!(classes[10..].iter().all(|&c| c == 0));
}

#[test]
fn normals_rotate_and_stay_unit() {
    let (_dir, octree) = octree_normals(&ground_scene(3_000, 2), 1.0);
    // rotate_z(90 degrees) * scale(3): (x, y, z) -> (-y, x, z) before scaling.
    let m = [
        [0.0, 3.0, 0.0, 0.0],
        [-3.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 3.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut stored = Vec::new();
    for id in node_ids(&octree) {
        stored.extend(octree.read_node(id).unwrap().normals.unwrap());
    }
    let input = input(octree, Vec::new(), m, Vec::new());
    let set = set_of(&[&input]);
    assert!(set.normals);
    let normals = read_all(input, &set, None).normals.unwrap();
    assert_eq!(normals.len(), stored.len());
    let mut unit = 0;
    for (got, n) in normals.iter().zip(&stored) {
        let want = [-n[1], n[0], n[2]];
        let len = got.iter().map(|c| c * c).sum::<f32>().sqrt();
        if want.iter().any(|c| *c != 0.0) {
            assert!((len - 1.0).abs() < 1e-5);
            unit += 1;
        }
        for a in 0..3 {
            assert!((got[a] - want[a]).abs() < 1e-5, "{got:?} != {want:?}");
        }
    }
    assert!(unit > 0);
}

/// A cloud of x, y, z only: no colour, intensity, normal or class.
fn bare(dir: &Path) -> Octree {
    let mut ply = String::from(
        "ply\nformat ascii 1.0\nelement vertex 50\nproperty double x\nproperty double y\n\
         property double z\nend_header\n",
    );
    for i in 0..50 {
        ply += &format!("{} {} 0\n", f64::from(i) * 0.1, f64::from(i % 7));
    }
    std::fs::write(dir.join("b.ply"), ply).unwrap();
    let options = ConvertOptions {
        inputs: vec![dir.join("b.ply")],
        output: dir.join("b.octree"),
        spacing: None,
        memory_budget: None,
        threads: Some(1),
        force: false,
        normals: Default::default(),
    };
    convert(&options, &|_| {}, &Default::default()).unwrap();
    Octree::open(&options.output).unwrap()
}

#[test]
fn a_missing_attribute_is_filled_by_the_union() {
    let (dir_a, rich) = octree_normals(&ground_scene(1_000, 3), 1.0);
    let field = field_file(dir_a.path(), "f.field", &rich, |i| i as f32);
    let a = input(rich, Vec::new(), IDENTITY, vec![("f".into(), field)]);
    let dir_b = tempfile::tempdir().unwrap();
    let b = input(bare(dir_b.path()), Vec::new(), IDENTITY, Vec::new());
    let info = octree_info(&b);
    assert!(!info.has_rgb && !info.has_intensity && !info.has_normals);

    let set = set_of(&[&a, &b]);
    assert!(set.rgb && set.intensity && set.normals);
    assert_eq!(set.extras, ["f"]);
    let batch = read_all(b, &set, None);
    assert_eq!(batch.len(), 50);
    assert!(batch.rgb.unwrap().iter().all(|c| *c == [32768; 3]));
    assert!(batch.intensity.unwrap().iter().all(|v| *v == 0));
    assert!(batch.normals.unwrap().iter().all(|n| *n == [0.0; 3]));
    assert_eq!(batch.extras.len(), 1);
    assert!(batch.extras[0].1.iter().all(|v| v.is_nan()));
}

#[test]
fn a_field_value_follows_its_point_in_a_masked_octree() {
    let (dir, whole) = scene();
    let field = field_file(dir.path(), "f.field", &whole, |i| i as f32);
    // The odd records of every node.
    let mut mask = Members::default();
    let mut expected = Vec::new();
    let step = whole.metadata().scale;
    for id in node_ids(&whole) {
        let positions = whole.read_positions(id).unwrap();
        let odd: Vec<u32> = (1..positions.len() as u32).step_by(2).collect();
        for &i in &odd {
            let q = positions[i as usize];
            let want = [0, 1, 2].map(|a| f64::from(q[a]) * step[a] + whole.metadata().offset[a]);
            expected.push((want, i as f32));
        }
        mask.insert(&whole.node_name(id), positions.len() as u32, odd);
    }
    let mut masked = Octree::open(whole.dir()).unwrap();
    masked.apply_mask(Arc::new(mask)).unwrap();
    let mut m = IDENTITY;
    let [x, y, z] = masked.metadata().offset;
    m[3] = [x, y, z, 1.0];
    let input = input(masked, Vec::new(), m, vec![("f".into(), field)]);
    let set = set_of(&[&input]);
    assert_eq!(octree_info(&input).num_points, Some(expected.len() as u64));
    let batch = read_all(input, &set, None);
    assert_eq!(batch.len(), expected.len());
    let values = &batch.extras[0].1;
    for (k, (want, value)) in expected.iter().enumerate() {
        for a in 0..3 {
            assert!((batch.xyz[k][a] - want[a]).abs() < 1e-9);
        }
        assert_eq!(values[k], *value);
    }
}

#[test]
fn the_newest_field_of_a_name_wins() {
    let (dir, octree) = scene();
    let old = field_file(dir.path(), "old.field", &octree, |_| 1.0);
    let new = field_file(dir.path(), "new.field", &octree, |_| 2.0);
    assert!(FieldFile::open(&old).is_ok());
    let input = input(
        octree,
        Vec::new(),
        IDENTITY,
        vec![("f".into(), old), ("f".into(), new)],
    );
    let set = set_of(&[&input]);
    assert_eq!(set.extras, ["f"]);
    let batch = read_all(input, &set, Some(("Source".into(), 3.0)));
    assert!(batch.extras[0].1.iter().all(|v| *v == 2.0));
}

#[test]
fn union_keeps_every_extra_in_order() {
    let info = |extras: &[&str], rgb: bool, class: bool| SourceInfo {
        path: PathBuf::from("x"),
        num_points: Some(1),
        bbox: None,
        has_rgb: rgb,
        has_intensity: false,
        has_normals: false,
        has_classification: class,
        extras: extras.iter().map(|s| s.to_string()).collect(),
    };
    let set = AttributeSet::union(&[
        info(&["a", "b"], false, false),
        info(&["c", "a"], true, false),
        info(&["d"], false, true),
    ]);
    assert_eq!(set.extras, ["a", "b", "c", "d"]);
    assert!(set.rgb && set.classification && !set.intensity && !set.normals);
}
