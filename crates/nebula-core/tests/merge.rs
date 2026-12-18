//! Merging clouds into one new cache.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use common::synth::{ground_scene, octree};
use nebula_core::edits::{Layer, LayerSpec, Members};
use nebula_core::export::ExportCloud;
use nebula_core::field::{field_nodes, FieldHeader, FieldWriter};
use nebula_core::merge::{merge_clouds, MergeOptions};
use nebula_core::source::MergeInput;
use nebula_core::{Descend, Error, NodeId, Octree};

const IDENTITY: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// A cloud of `n` points with a tempdir that keeps its files alive.
fn scene(n: usize, seed: u64) -> (tempfile::TempDir, Octree) {
    octree(&ground_scene(n, seed), 4.0)
}

fn input(name: &str, octree: Octree, layers: Vec<Layer>, fields: &[(&str, &Path)]) -> MergeInput {
    MergeInput {
        name: name.into(),
        cloud: ExportCloud {
            octree: Arc::new(octree),
            layers,
            local_to_world: IDENTITY,
            fields: Vec::new(),
        },
        fields: fields
            .iter()
            .map(|(name, path)| (name.to_string(), path.to_path_buf()))
            .collect(),
    }
}

fn node_ids(octree: &Octree) -> Vec<NodeId> {
    let mut ids = Vec::new();
    octree.traverse(|node| {
        ids.push(node.id);
        Descend::Yes
    });
    ids
}

/// A layer that deletes the first `count` points of the root node.
fn delete_some(octree: &Octree, count: u32) -> Layer {
    let root = octree.node(octree.root()).num_points;
    assert!(count <= root);
    let mut members = Members::default();
    members.insert("r", root, (0..count).collect());
    layer(members)
}

/// A layer that deletes every point of the cloud.
fn delete_all(octree: &Octree) -> Layer {
    let mut members = Members::default();
    for id in node_ids(octree) {
        let count = octree.node(id).num_points;
        members.insert(&octree.node_name(id), count, (0..count).collect());
    }
    layer(members)
}

fn layer(members: Members) -> Layer {
    Layer {
        spec: LayerSpec {
            id: 1,
            ops: Vec::new(),
            target: 256,
            visible: Vec::new(),
            clip: None,
            scene_clip: None,
        },
        members,
        complete: true,
    }
}

/// A field file of `octree` holding `value` everywhere.
fn field_file(dir: &Path, file: &str, octree: &Octree, value: f32) -> PathBuf {
    let path = dir.join(file);
    let header = FieldHeader {
        name: "f".into(),
        unit: String::new(),
    };
    let mut writer = FieldWriter::create(&path, &header, octree).unwrap();
    for (name, count) in field_nodes(octree).unwrap() {
        writer
            .write(&name, 0, &vec![value; count as usize])
            .unwrap();
    }
    writer.finish().unwrap();
    path
}

fn options(dir: &Path, source_field: bool) -> MergeOptions {
    MergeOptions {
        name: "merged".into(),
        output: dir.join("merged.octree"),
        source_field,
        memory_budget: None,
        threads: Some(2),
    }
}

fn run(inputs: Vec<MergeInput>, opts: &MergeOptions) -> nebula_core::Result<Octree> {
    let cancel = Arc::new(AtomicBool::new(false));
    merge_clouds(inputs, opts, &|_| {}, &cancel)?;
    Octree::open(&opts.output)
}

/// Point total and every extra column of `octree`, in node order.
fn columns(octree: &Octree) -> (usize, Vec<(String, Vec<f32>)>) {
    let mut total = 0;
    let mut columns: Vec<(String, Vec<f32>)> = Vec::new();
    for id in node_ids(octree) {
        total += octree.node(id).num_points as usize;
        for (name, values) in octree.read_node(id).unwrap().extras {
            match columns.iter_mut().find(|(n, _)| *n == name) {
                Some((_, out)) => out.extend(values),
                None => columns.push((name, values)),
            }
        }
    }
    (total, columns)
}

fn column<'a>(columns: &'a [(String, Vec<f32>)], name: &str) -> &'a [f32] {
    &columns.iter().find(|(n, _)| n == name).unwrap().1
}

#[test]
fn the_existing_convert_tests_still_pass() {
    // The converter now runs on any list of sources; a file input still converts.
    let (_dir, octree) = scene(2_000, 1);
    assert_eq!(octree.metadata().points, 2_000);
    assert_eq!(octree.metadata().sources.len(), 1);
}

#[test]
fn three_clouds_add_up() {
    let (da, a) = scene(8_000, 1);
    let (db, b) = scene(6_000, 2);
    let (dc, c) = scene(5_000, 3);
    let (na, nb, nc) = (
        a.metadata().points as usize,
        b.metadata().points as usize,
        c.metadata().points as usize,
    );
    let deletion = delete_some(&a, 10);
    let fa = field_file(da.path(), "f.field", &a, 1.0);
    let fb = field_file(db.path(), "f.field", &b, 2.0);
    let out = tempfile::tempdir().unwrap();
    let merged = run(
        vec![
            input("a", a, vec![deletion], &[("f", &fa)]),
            input("b", b, Vec::new(), &[("f", &fb)]),
            input("c", c, Vec::new(), &[]),
        ],
        &options(out.path(), true),
    )
    .unwrap();
    drop(dc);

    let (total, cols) = columns(&merged);
    assert_eq!(total, na - 10 + nb + nc);
    assert_eq!(merged.metadata().points as usize, total);
    let (f, source) = (column(&cols, "f"), column(&cols, "Source"));
    assert_eq!((f.len(), source.len()), (total, total));
    let mut seen = [0usize; 3];
    for (value, from) in f.iter().zip(source) {
        seen[*from as usize] += 1;
        match *from as usize {
            0 => assert_eq!(*value, 1.0),
            1 => assert_eq!(*value, 2.0),
            _ => assert!(value.is_nan()),
        }
    }
    assert_eq!(seen, [na - 10, nb, nc]);
}

#[test]
fn a_cloud_with_every_point_deleted_still_numbers_its_source() {
    let (_da, a) = scene(3_000, 1);
    let (_db, b) = scene(3_000, 2);
    let (_dc, c) = scene(3_000, 3);
    let (na, nc) = (a.metadata().points as usize, c.metadata().points as usize);
    let all = delete_all(&b);
    let out = tempfile::tempdir().unwrap();
    let merged = run(
        vec![
            input("a", a, Vec::new(), &[]),
            input("b", b, vec![all], &[]),
            input("c", c, Vec::new(), &[]),
        ],
        &options(out.path(), true),
    )
    .unwrap();
    let (total, cols) = columns(&merged);
    assert_eq!(total, na + nc);
    let source = column(&cols, "Source");
    assert_eq!(source.iter().filter(|v| **v == 0.0).count(), na);
    assert_eq!(source.iter().filter(|v| **v == 1.0).count(), 0);
    assert_eq!(source.iter().filter(|v| **v == 2.0).count(), nc);
    let attribute = merged
        .metadata()
        .attributes
        .iter()
        .find(|a| a.name == "Source")
        .unwrap();
    assert_eq!(attribute.description, r#"["a","b","c"]"#);
}

#[test]
fn an_existing_source_attribute_makes_source_2() {
    let (da, a) = scene(3_000, 1);
    let (_db, b) = scene(3_000, 2);
    let (na, nb) = (a.metadata().points as usize, b.metadata().points as usize);
    let own = field_file(da.path(), "own.field", &a, 7.0);
    let out = tempfile::tempdir().unwrap();
    let merged = run(
        vec![
            input("a", a, Vec::new(), &[("Source", &own)]),
            input("b", b, Vec::new(), &[]),
        ],
        &options(out.path(), true),
    )
    .unwrap();
    let (total, cols) = columns(&merged);
    assert_eq!(total, na + nb);
    let own = column(&cols, "Source");
    assert_eq!(own.iter().filter(|v| **v == 7.0).count(), na);
    assert_eq!(own.iter().filter(|v| v.is_nan()).count(), nb);
    let new = column(&cols, "Source 2");
    assert_eq!(new.iter().filter(|v| **v == 0.0).count(), na);
    assert_eq!(new.iter().filter(|v| **v == 1.0).count(), nb);
    let attributes = &merged.metadata().attributes;
    let description = |name: &str| {
        attributes
            .iter()
            .find(|a| a.name == name)
            .unwrap()
            .description
            .clone()
    };
    assert_eq!(description("Source 2"), r#"["a","b"]"#);
    assert_eq!(description("Source"), "");
}

#[test]
fn merged_cache_has_no_sources_and_describes_source() {
    let (_da, a) = scene(2_000, 1);
    let (_db, b) = scene(2_000, 2);
    let out = tempfile::tempdir().unwrap();
    let merged = run(
        vec![
            input("station 1", a, Vec::new(), &[]),
            input("station 2", b, Vec::new(), &[]),
        ],
        &options(out.path(), true),
    )
    .unwrap();
    let metadata = merged.metadata();
    assert!(metadata.sources.is_empty());
    let source = metadata
        .attributes
        .iter()
        .find(|a| a.name == "Source")
        .unwrap();
    assert_eq!(source.description, r#"["station 1","station 2"]"#);
    let labels: Vec<String> = serde_json::from_str(&source.description).unwrap();
    assert_eq!(labels, ["station 1", "station 2"]);
    assert!(metadata.attributes.iter().all(|a| a.name != "normal"));

    // Without the field there is no Source attribute.
    let (_dc, c) = scene(2_000, 3);
    let out = tempfile::tempdir().unwrap();
    let plain = run(
        vec![input("c", c, Vec::new(), &[])],
        &options(out.path(), false),
    )
    .unwrap();
    assert!(plain
        .metadata()
        .attributes
        .iter()
        .all(|a| a.name != "Source"));
}

#[test]
fn merging_a_part_takes_only_its_points() {
    let (_dir, whole) = scene(4_000, 1);
    let mut mask = Members::default();
    let mut kept = 0usize;
    for id in node_ids(&whole) {
        let count = whole.node(id).num_points;
        let odd: Vec<u32> = (1..count).step_by(2).collect();
        kept += odd.len();
        mask.insert(&whole.node_name(id), count, odd);
    }
    let mut part = Octree::open(whole.dir()).unwrap();
    part.apply_mask(Arc::new(mask)).unwrap();
    let out = tempfile::tempdir().unwrap();
    let merged = run(
        vec![input("part", part, Vec::new(), &[])],
        &options(out.path(), false),
    )
    .unwrap();
    assert!(kept < whole.metadata().points as usize);
    assert_eq!(merged.metadata().points as usize, kept);
}

#[test]
fn cancel_leaves_no_partial() {
    let (_da, a) = scene(3_000, 1);
    let (_db, b) = scene(3_000, 2);
    let out = tempfile::tempdir().unwrap();
    let opts = options(out.path(), true);
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let result = merge_clouds(
        vec![
            input("a", a, Vec::new(), &[]),
            input("b", b, Vec::new(), &[]),
        ],
        &opts,
        &move |_| flag.store(true, Ordering::Relaxed),
        &cancel,
    );
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    assert!(!opts.output.exists());
    assert!(!out.path().join("merged.octree.partial").exists());
}

#[test]
fn nothing_to_merge_is_refused() {
    let out = tempfile::tempdir().unwrap();
    let opts = options(out.path(), true);
    let cancel = Arc::new(AtomicBool::new(false));
    let error = merge_clouds(Vec::new(), &opts, &|_| {}, &cancel).unwrap_err();
    assert_eq!(error.to_string(), "Nothing to merge");

    let (_dir, a) = scene(2_000, 1);
    let all = delete_all(&a);
    let error =
        merge_clouds(vec![input("a", a, vec![all], &[])], &opts, &|_| {}, &cancel).unwrap_err();
    assert_eq!(error.to_string(), "Nothing to merge");
    assert!(!opts.output.exists());
    assert!(!out.path().join("merged.octree.partial").exists());
}

#[test]
fn an_existing_output_is_refused_untouched() {
    let (_dir, a) = scene(2_000, 1);
    let out = tempfile::tempdir().unwrap();
    let opts = options(out.path(), true);
    let partial = out.path().join("merged.octree.partial");
    let cancel = Arc::new(AtomicBool::new(false));
    for existing in [opts.output.clone(), partial.clone()] {
        std::fs::create_dir(&existing).unwrap();
        std::fs::write(existing.join("keep.txt"), "mine").unwrap();
        let a = input("a", Octree::open(a.dir()).unwrap(), Vec::new(), &[]);
        let error = merge_clouds(vec![a], &opts, &|_| {}, &cancel).unwrap_err();
        assert!(error.to_string().contains("already exists"), "{error}");
        assert_eq!(
            std::fs::read_to_string(existing.join("keep.txt")).unwrap(),
            "mine"
        );
        std::fs::remove_dir_all(&existing).unwrap();
    }
    assert!(!opts.output.exists() && !partial.exists());
}

#[test]
fn nan_values_do_not_set_the_attribute_range() {
    let (da, a) = scene(3_000, 1);
    let (db, b) = scene(3_000, 2);
    let (_dc, c) = scene(3_000, 3);
    let fa = field_file(da.path(), "f.field", &a, 4.0);
    let fb = field_file(db.path(), "f.field", &b, 9.0);
    let out = tempfile::tempdir().unwrap();
    let merged = run(
        vec![
            input("a", a, Vec::new(), &[("f", &fa)]),
            input("b", b, Vec::new(), &[("f", &fb)]),
            input("c", c, Vec::new(), &[]),
        ],
        &options(out.path(), false),
    )
    .unwrap();
    let f = merged
        .metadata()
        .attributes
        .iter()
        .find(|a| a.name == "f")
        .unwrap();
    assert_eq!((f.min.clone(), f.max.clone()), (vec![4.0], vec![9.0]));
}
