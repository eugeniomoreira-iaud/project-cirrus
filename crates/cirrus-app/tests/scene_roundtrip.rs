//! Saves a scene of tiny converted clouds, reopens it with fresh runtime keys,
//! and relinks a moved or replaced cache.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cirrus_app::classes::{ClassEntry, ClassTable};
use cirrus_app::edits::{EditLayer, EditStack, LayerState};
use cirrus_app::measurements::{MeasureKind, Measurement, MeasurementEndpoint};
use cirrus_app::open_jobs::{OpenJobEvent, OpenManager, OpenRequest, OpenResult};
use cirrus_app::scene::{into_cloud_state, CloudState, Scene};
use cirrus_app::scene_file::{
    open_from, restore_cloud, save_to, scene_from_file, snapshot, CloudDto, ProjectionDto,
};
use cirrus_core::edits::{
    LassoGeometry, Layer, LayerKind, LayerSpec, Members, PlaneGeometry, SelectOp,
};
use cirrus_core::Aabb;
use cirrus_render::{Camera, ClipBox, ColorMode, EdlSettings, Projection, RenderLimits};
use glam::{DQuat, DVec3};

fn write_ply(path: &Path, points: &[[f64; 3]]) {
    let mut text = format!(
        "ply\nformat ascii 1.0\nelement vertex {}\nproperty double x\nproperty double y\nproperty double z\nend_header\n",
        points.len()
    );
    for [x, y, z] in points {
        text.push_str(&format!("{x} {y} {z}\n"));
    }
    std::fs::write(path, text).unwrap();
}

fn open(manager: &mut OpenManager, request: OpenRequest) -> Result<OpenResult, String> {
    let job = manager.submit(request).map_err(|error| error.message)?;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        for event in manager.poll() {
            match event {
                OpenJobEvent::Ready { job: done, result } if done == job => return Ok(result),
                OpenJobEvent::Failed { job: done, error } if done == job => {
                    return Err(error.message)
                }
                _ => {}
            }
        }
        assert!(Instant::now() < deadline, "open timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Opens a cloud and drops its reader so its folder can be moved.
fn open_cloud(manager: &mut OpenManager, request: OpenRequest) -> Result<CloudState, String> {
    let (cloud, octree) = into_cloud_state(open(manager, request)?);
    drop(octree);
    manager.close_cloud(cloud.key);
    Ok(cloud)
}

fn convert(manager: &mut OpenManager, dir: &Path, name: &str, points: &[[f64; 3]]) -> CloudState {
    let input = dir.join(format!("{name}.ply"));
    write_ply(&input, points);
    let request = OpenRequest::Source {
        input,
        output: Some(dir.join("clouds").join(format!("{name}.octree"))),
    };
    open_cloud(manager, request).unwrap()
}

fn existing(path: impl Into<PathBuf>) -> OpenRequest {
    OpenRequest::Existing(path.into())
}

fn endpoint(cloud: &CloudState, local: DVec3) -> MeasurementEndpoint {
    MeasurementEndpoint {
        persistent_cloud_id: cloud.persistent_cloud_id,
        source_identity: cloud.source_identity.clone(),
        node_name: "r".to_owned(),
        record_index: 0,
        local_position: local,
        snap: None,
    }
}

fn new_scene() -> Scene {
    Scene {
        scene_clip: None,
        saved_boxes: Vec::new(),
        clouds: Vec::new(),
        camera: Camera::fit(Aabb::new([0.0; 3], [1.0; 3]), 1.0),
        limits: RenderLimits::default(),
        selected_clouds: Vec::new(),
        history: Default::default(),
        preview: None,
        revision: 0,
        saved_revision: 0,
        measurements: Vec::new(),
        last_cloud_id: 0,
        classes: ClassTable::default(),
        edits: Default::default(),
        pending_reloads: Vec::new(),
        selection: None,
        registrations: Vec::new(),
        reference: None,
        transform_steps: Vec::new(),
        sections: Vec::new(),
        section_dim: false,
        georeference: None,
        crs: None,
        views: Default::default(),
        analysis: Default::default(),
        tree: Default::default(),
        ground: None,
        shelved: Default::default(),
    }
}

fn saved<'a>(file: &'a [CloudDto], name: &str) -> &'a CloudDto {
    file.iter().find(|cloud| cloud.name == name).unwrap()
}

#[test]
fn scenes_round_trip_relink_and_keep_missing_clouds() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("clouds")).unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    let mut manager = OpenManager::new();
    let mut scene = Scene {
        limits: RenderLimits {
            point_budget: 123_456,
            ..RenderLimits::default()
        },
        ..new_scene()
    };
    for (name, points) in [
        ("a", &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]][..]),
        ("b", &[[5.0, 5.0, 5.0], [6.0, 5.0, 5.0]][..]),
    ] {
        let mut cloud = convert(&mut manager, dir.path(), name, points);
        cloud.name = name.to_owned();
        scene.add_cloud(cloud).unwrap();
    }
    let (a, b) = (scene.clouds[0].key, scene.clouds[1].key);
    let mut moved = scene.clouds[0].view.transform;
    moved.translation = DVec3::new(10.0, -2.0, 0.5);
    moved.rotation = DQuat::from_rotation_z(0.7);
    moved.pivot = DVec3::new(0.25, 0.0, 0.0);
    moved.scale = 1.02;
    scene.set_transform(a, moved).unwrap();
    let clip = ClipBox {
        yaw: 0.0,
        active: true,
        shown: true,
        bounds: Aabb::new([-1.0; 3], [0.5, 1.0, 1.0]),
        keep_inside: false,
        fade: 1.0,
    };
    scene.set_clip(b, Some(clip)).unwrap();
    scene.set_visible(b, false).unwrap();
    scene.set_point_size(b, 7.5).unwrap();
    scene.select_only(a);
    scene
        .set_color_mode(ColorMode::Uniform([0.2, 0.4, 0.6]))
        .unwrap();
    // A hidden class, a recoloured class and an unused user class.
    scene.classes.register_histogram(&[1, 1, 1]);
    let mut entries: Vec<ClassEntry> = scene.classes.entries().cloned().collect();
    entries[1].visible = false;
    entries[2].color = [1, 2, 3];
    entries.push(ClassEntry {
        index: 70,
        code: Some(70),
        name: "Rubble".to_owned(),
        color: [9, 8, 7],
        visible: true,
        export: false,
        user: true,
        highlight: false,
    });
    scene.classes = ClassTable::from_entries(entries);
    scene.camera.yaw = 0.3;
    scene.camera.pitch = -0.2;
    scene.camera.projection = Projection::Orthographic;
    scene.add_measurement(Measurement {
        id: 0,
        kind: MeasureKind::Distance,
        points: vec![
            endpoint(&scene.clouds[0], DVec3::ZERO),
            endpoint(&scene.clouds[1], DVec3::X),
        ],
    });
    scene.add_measurement(Measurement {
        id: 0,
        kind: MeasureKind::Height,
        points: vec![
            endpoint(&scene.clouds[0], DVec3::new(0.0, 0.0, 2.0)),
            endpoint(&scene.clouds[1], DVec3::ZERO),
        ],
    });
    let height = scene.measurements[1].world_points(&scene).unwrap();
    let distance = scene.measurements[0].world_distance(&scene).unwrap();
    // A finished lasso on a and a plane on b whose job never finished.
    let layer = |id: u64, kind: LayerKind, complete: bool| {
        let mut members = Members::default();
        members.insert("r", 2, vec![1]);
        Layer {
            spec: LayerSpec {
                scene_clip: None,
                id,
                ops: vec![SelectOp::Add(kind)],
                target: 6,
                visible: vec![0, 2],
                clip: None,
            },
            members,
            complete,
        }
    };
    let lasso = LayerKind::Lasso(LassoGeometry {
        polygon: vec![[0.0, 0.0], [9.0, 0.0], [0.0, 9.0]],
        local_to_clip: [[0.5; 4]; 4],
        viewport: [64, 48],
    });
    let plane = LayerKind::Plane(PlaneGeometry {
        point: [0.0; 3],
        normal: [0.0, 0.0, 1.0],
        tolerance: 0.1,
        bounds: None,
    });
    let (id_a, id_b) = (
        scene.clouds[0].persistent_cloud_id,
        scene.clouds[1].persistent_cloud_id,
    );
    scene.edits = EditStack::from_layers(vec![
        EditLayer {
            cloud: id_a,
            layer: layer(1, lasso, true),
            state: LayerState::Active,
        },
        EditLayer {
            cloud: id_b,
            layer: layer(2, plane.clone(), false),
            state: LayerState::Active,
        },
    ]);
    let edl = EdlSettings {
        enabled: false,
        strength: 2.5,
        radius: 2.0,
    };

    let look = cirrus_app::looks::LookDto {
        mode: cirrus_app::looks::LookModeDto::SeeThrough,
        opacity: None,
        ..Default::default()
    };
    let still = cirrus_app::looks::RenderSettingsDto::default();
    let before = snapshot(&scene, &[], edl, &look, &still);
    assert_eq!(before.look.as_ref(), Some(&look));
    let revision = scene.revision;
    let path = dir.path().join("scenes").join("site.cirrus-scene");
    save_to(&path, before.clone()).unwrap();
    // A save records the revision it captured; a later edit stays dirty.
    scene.saved_revision = revision;
    assert!(!scene.is_dirty());
    scene.set_point_size(a, 3.0).unwrap();
    assert!(scene.is_dirty());

    let json = std::fs::read_to_string(&path).unwrap();
    assert!(json.contains(r#""version": 5"#), "{json}");
    let edits = dir.path().join("scenes").join("site.cirrus-edits");
    let mut layer_files = std::fs::read_dir(&edits)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    layer_files.sort();
    assert_eq!(layer_files, ["1.layer", "2.layer"]);
    assert!(
        json.contains(r#""output_path": "../clouds/a.octree""#),
        "{json}"
    );
    assert!(
        json.contains(r#""path": "../clouds/b.octree/octree.bin""#),
        "{json}"
    );
    let file = open_from(&path).unwrap();
    assert_eq!(file, before);
    assert_eq!(file.camera.projection, ProjectionDto::Orthographic);
    assert_eq!(file.limits.point_budget, 123_456);

    // Reopen with fresh runtime keys; saved IDs, settings and measurements return.
    let mut reopened = scene_from_file(&file);
    assert_eq!(reopened.camera.yaw, 0.3);
    assert_eq!(reopened.limits.point_budget, 123_456);
    assert_eq!(reopened.classes, scene.classes);
    assert_eq!(reopened.edits.layers().len(), 2);
    assert!(reopened.edits.incomplete(id_a).is_empty());
    let resubmit = reopened.edits.incomplete(id_b);
    assert_eq!(resubmit.len(), 1);
    assert_eq!(resubmit[0].ops, [SelectOp::Add(plane)]);
    assert_eq!(reopened.edits.effective(id_a, "r", &[2, 2]), [2, 6]);
    for cloud in &file.clouds {
        let state = open_cloud(&mut manager, existing(&cloud.output_path)).unwrap();
        assert!(state.key != a && state.key != b);
        // Path case (Windows) and recorded identity paths never make it dirty.
        let mut record = cloud.clone();
        if cfg!(windows) {
            record.output_path = record.output_path.to_uppercase();
        }
        for file in &mut record.source_identity.files {
            file.path = file.path.replace("/clouds/", "/elsewhere/");
        }
        assert!(restore_cloud(&mut reopened, state, &record));
    }
    assert!(!reopened.is_dirty());
    assert_eq!(reopened.clouds[0].view.transform.scale, 1.02);
    assert_eq!(file.look.as_ref(), Some(&look));
    let (kept_look, kept_still) = (
        file.look.clone().unwrap(),
        file.render_still.clone().unwrap(),
    );
    assert_eq!(
        snapshot(&reopened, &[], edl, &kept_look, &kept_still),
        before
    );
    let restored = reopened.measurements[0].world_distance(&reopened).unwrap();
    assert!((restored - distance).abs() < 1e-9);
    assert_eq!(reopened.measurements[1].kind, MeasureKind::Height);
    assert_eq!(
        reopened.measurements[1].world_points(&reopened).unwrap(),
        height
    );
    let added = convert(&mut manager, dir.path(), "c", &[[0.0; 3]]);
    reopened.add_cloud(added).unwrap();
    assert_eq!(reopened.clouds[2].persistent_cloud_id, 3);
    // Closing a cloud generation drops the measurements on it.
    reopened.remove_cloud(reopened.clouds[0].key);
    assert!(reopened.measurements.is_empty());

    // Move b's folder: it fails to open, stays unresolved and survives saves.
    std::fs::rename(
        dir.path().join("clouds").join("b.octree"),
        dir.path().join("moved.octree"),
    )
    .unwrap();
    let mut partial = scene_from_file(&file);
    let saved_a = saved(&file.clouds, "a");
    let saved_b = saved(&file.clouds, "b");
    let state = open_cloud(&mut manager, existing(&saved_a.output_path)).unwrap();
    restore_cloud(&mut partial, state, saved_a);
    assert!(open_cloud(&mut manager, existing(&saved_b.output_path)).is_err());
    let unresolved = vec![saved_b.clone()];
    let kept = snapshot(
        &partial,
        &unresolved,
        edl,
        &Default::default(),
        &Default::default(),
    );
    assert!(kept.clouds.contains(saved_b));
    assert_eq!(kept.measurements, before.measurements);
    assert!(partial.measurements[0].world_distance(&partial).is_none());
    let resaved = dir.path().join("scenes").join("partial.cirrus-scene");
    save_to(&resaved, kept).unwrap();
    assert!(open_from(&resaved).unwrap().clouds.contains(saved_b));

    // Relinking the moved, unchanged folder restores the measurement.
    let mut relinked = scene_from_file(&file);
    let state = open_cloud(&mut manager, existing(&saved_a.output_path)).unwrap();
    restore_cloud(&mut relinked, state, saved_a);
    let moved = open_cloud(&mut manager, existing(dir.path().join("moved.octree"))).unwrap();
    assert!(restore_cloud(&mut relinked, moved, saved_b));
    assert!(relinked.is_dirty(), "the new location must be saved");
    let relinked_distance = relinked.measurements[0].world_distance(&relinked).unwrap();
    assert!((relinked_distance - distance).abs() < 1e-9);

    // A different dataset opens with the saved settings but never rebinds.
    let mut mismatched = scene_from_file(&file);
    let state = open_cloud(&mut manager, existing(&saved_a.output_path)).unwrap();
    restore_cloud(&mut mismatched, state, saved_a);
    let other = open_cloud(
        &mut manager,
        existing(dir.path().join("clouds").join("c.octree")),
    );
    assert!(!restore_cloud(&mut mismatched, other.unwrap(), saved_b));
    assert_eq!(
        mismatched.edits.disable_changed(saved_b.id),
        ["Layer 2 disabled: source changed."]
    );
    assert_eq!(mismatched.edits.effective(id_b, "r", &[2, 2]), [2, 2]);
    assert!(mismatched.edits.incomplete(id_b).is_empty());
    let disabled = snapshot(
        &mismatched,
        &[],
        edl,
        &Default::default(),
        &Default::default(),
    );
    assert!(!disabled.layers[1].enabled && disabled.layers[0].enabled);
    assert_eq!(mismatched.clouds[1].view.point_size, 7.5);
    assert!(mismatched.measurements[0]
        .world_distance(&mismatched)
        .is_none());

    // Version 1 files have no class table and open with the standard one;
    // later versions are refused.
    let mut v1: serde_json::Value = serde_json::from_str(&json).unwrap();
    v1.as_object_mut().unwrap().remove("layers");
    v1["version"] = 2.into();
    let v2_path = dir.path().join("scenes").join("v2.cirrus-scene");
    std::fs::write(&v2_path, serde_json::to_vec(&v1).unwrap()).unwrap();
    assert!(scene_from_file(&open_from(&v2_path).unwrap())
        .edits
        .layers()
        .is_empty());
    v1["version"] = 1.into();
    v1.as_object_mut().unwrap().remove("classes");
    let v1_path = dir.path().join("scenes").join("v1.cirrus-scene");
    std::fs::write(&v1_path, serde_json::to_vec(&v1).unwrap()).unwrap();
    let old = open_from(&v1_path).unwrap();
    assert_eq!(scene_from_file(&old).classes, ClassTable::default());
    v1["version"] = 6.into();
    std::fs::write(&v1_path, serde_json::to_vec(&v1).unwrap()).unwrap();
    assert!(open_from(&v1_path).unwrap_err().contains("version 6"));
}

fn plane() -> LayerKind {
    LayerKind::Plane(PlaneGeometry {
        point: [0.0; 3],
        normal: [0.0, 0.0, 1.0],
        tolerance: 0.1,
        bounds: None,
    })
}

#[test]
fn unresolved_cloud_keeps_its_folder_slot() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("clouds")).unwrap();
    let mut manager = OpenManager::new();
    let mut scene = new_scene();
    for name in ["a", "b"] {
        let cloud = convert(&mut manager, dir.path(), name, &[[0.0; 3]]);
        scene.add_cloud(cloud).unwrap();
    }
    let id_b = scene.clouds[1].persistent_cloud_id;
    scene.tree.new_folder("Nave", &[id_b]);
    let edl = EdlSettings::default();
    let path = dir.path().join("site.cirrus-scene");
    save_to(
        &path,
        snapshot(&scene, &[], edl, &Default::default(), &Default::default()),
    )
    .unwrap();
    let file = open_from(&path).unwrap();

    // b's octree moves away; it stays unresolved inside its folder.
    std::fs::rename(
        dir.path().join("clouds").join("b.octree"),
        dir.path().join("moved.octree"),
    )
    .unwrap();
    let mut reopened = scene_from_file(&file);
    let saved_a = saved(&file.clouds, "a");
    let saved_b = saved(&file.clouds, "b");
    let state = open_cloud(&mut manager, existing(&saved_a.output_path)).unwrap();
    restore_cloud(&mut reopened, state, saved_a);
    assert!(open_cloud(&mut manager, existing(&saved_b.output_path)).is_err());
    let kept = snapshot(
        &reopened,
        std::slice::from_ref(saved_b),
        edl,
        &Default::default(),
        &Default::default(),
    );
    assert_eq!(kept.tree, file.tree);
    assert_eq!(reopened.tree.roots, scene.tree.roots);
}

#[test]
fn pending_selection_is_not_saved() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("clouds")).unwrap();
    let mut manager = OpenManager::new();
    let mut scene = new_scene();
    scene
        .add_cloud(convert(&mut manager, dir.path(), "a", &[[0.0; 3]]))
        .unwrap();
    let key = scene.clouds[0].key;
    let save = |scene: &Scene| {
        let file = snapshot(
            scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        let path = dir.path().join("site.cirrus-scene");
        save_to(&path, file).unwrap();
        open_from(&path).unwrap()
    };
    for op in [plane(), LayerKind::Class(2)] {
        scene.select(key, SelectOp::Add(op), true).unwrap();
        let file = save(&scene);
        assert!(file.layers.is_empty() && file.layer_data.is_empty());
        assert!(file.classes.iter().all(|entry| entry.name != "Selection"));
    }
    // Committed, the Class selection is saved and reloads with its op.
    scene.commit_selection(None).unwrap();
    let reopened = scene_from_file(&save(&scene));
    let layers = reopened.edits.layers();
    assert_eq!(layers.len(), 1);
    assert_eq!(
        layers[0].layer.spec.ops,
        [SelectOp::Add(LayerKind::Class(2))]
    );
}

#[test]
fn unreadable_layer_file_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = new_scene();
    let layer = |id| EditLayer {
        cloud: 1,
        layer: Layer {
            spec: LayerSpec {
                scene_clip: None,
                id,
                ops: vec![SelectOp::Add(plane())],
                target: 6,
                visible: vec![2],
                clip: None,
            },
            members: Members::default(),
            complete: true,
        },
        state: LayerState::Active,
    };
    scene.edits = EditStack::from_layers(vec![layer(1), layer(2)]);
    let path = dir.path().join("site.cirrus-scene");
    save_to(
        &path,
        snapshot(
            &scene,
            &[],
            EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        ),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("site.cirrus-edits").join("2.layer"),
        b"CIRLYR01 from a development build",
    )
    .unwrap();

    let file = open_from(&path).unwrap();
    assert_eq!(file.layers.len(), 1);
    assert_eq!(file.layers[0].id, 1);
    assert_eq!(file.layer_data.len(), 1);
    assert_eq!(file.layer_errors.len(), 1);
    assert!(
        file.layer_errors[0].starts_with("Layer 2 could not be read: "),
        "{:?}",
        file.layer_errors
    );
}

/// Writes `.shots/contours/scene.cirrus-scene`: a synthetic terrain with two
/// buildings, its ground model and shown contours, for the real-app check
/// `cargo run -p cirrus-app -- --open-scene .shots/contours/scene.cirrus-scene --screenshot .shots/contours.png`.
#[test]
#[ignore]
fn make_contour_scene() {
    use cirrus_app::ground::{run_job, GroundModel, JobInput};
    use cirrus_core::edits::FilterSpec;

    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.shots/contours");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Terrain 100 x 100 m, 40 % buildings 12 x 16 m with roofs at +6 m.
    let terrain = |x: f64, y: f64| 0.8 * (x / 18.0).sin() * (y / 23.0).cos() + 0.03 * x;
    let mut s = 12_345u64;
    let mut next = || {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (s >> 11) as f64 / (1u64 << 53) as f64
    };
    let points: Vec<[f64; 3]> = (0..400_000)
        .map(|i| {
            let (x, y) = (next() * 100.0, next() * 100.0);
            let (bx, by) = if i % 5 < 2 {
                (20.0, 20.0)
            } else {
                (60.0, 55.0)
            };
            if i % 5 < 4 {
                [x, y, terrain(x, y)]
            } else {
                let (x, y) = (bx + next() * 12.0, by + next() * 16.0);
                [x, y, terrain(bx + 6.0, by + 8.0) + 6.0]
            }
        })
        .collect();
    let mut manager = OpenManager::new();
    let input = dir.join("terrain.ply");
    write_ply(&input, &points);
    let request = OpenRequest::Source {
        input,
        output: Some(dir.join("terrain.octree")),
    };
    let (mut cloud, octree) = into_cloud_state(open(&mut manager, request).unwrap());
    cloud.name = "Terrain".to_owned();
    let offset = DVec3::from_array(cloud.metadata.offset);
    let file_to_world = (cloud.view.transform.local_to_world_matrix(offset)
        * glam::DMat4::from_translation(-offset))
    .to_cols_array_2d();
    let id = cloud.persistent_cloud_id;
    let mut scene = new_scene();
    scene.add_cloud(cloud).unwrap();
    let spec = FilterSpec::Ground {
        rigidness: 2,
        cell: 1.0,
        max_distance: 0.3,
    };
    let path = dir.join("ground.raster");
    let job = JobInput {
        octree,
        stack: scene.edits.clone(),
        cloud: id,
        visible: scene.visible_classes().into_iter().collect(),
        clip: None,
        scene_clip: None,
        until: None,
        spec: spec.clone(),
        path: path.clone(),
    };
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stats = run_job(&job, &cancel, &|_, _| {}).unwrap();
    let mut model = GroundModel {
        created: 0,
        cloud: id,
        cloud_name: "Terrain".to_owned(),
        file_to_world,
        spec,
        stats,
        path: path.to_string_lossy().into_owned(),
        contours: Default::default(),
    };
    model.contours.shown = true;
    scene.ground = Some(model);
    scene.fit_all([1600, 1000]);
    let file = snapshot(
        &scene,
        &[],
        EdlSettings::default(),
        &Default::default(),
        &Default::default(),
    );
    save_to(&dir.join("scene.cirrus-scene"), file).unwrap();
}

#[test]
fn a_merged_cloud_keeps_its_fields_through_save_and_reopen() {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    use cirrus_app::analysis::stored_field_id;
    use cirrus_core::export::ExportCloud;
    use cirrus_core::field::{field_nodes, FieldHeader, FieldWriter};
    use cirrus_core::merge::{merge_clouds, MergeOptions};
    use cirrus_core::source::MergeInput;

    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("clouds")).unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    let mut manager = OpenManager::new();
    let identity = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut inputs = Vec::new();
    for (name, x, value) in [("a", 0.0, 1.5_f32), ("b", 5.0, 2.5)] {
        let input = dir.path().join(format!("{name}.ply"));
        write_ply(&input, &[[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0]]);
        let output = dir.path().join("clouds").join(format!("{name}.octree"));
        let request = OpenRequest::Source {
            input,
            output: Some(output),
        };
        let octree = open(&mut manager, request).unwrap().octree;
        let field = dir.path().join(format!("{name}.field"));
        let header = FieldHeader {
            name: "f".into(),
            unit: String::new(),
        };
        let mut writer = FieldWriter::create(&field, &header, &octree).unwrap();
        for (node, count) in field_nodes(&octree).unwrap() {
            writer
                .write(&node, 0, &vec![value; count as usize])
                .unwrap();
        }
        writer.finish().unwrap();
        inputs.push(MergeInput {
            name: name.into(),
            cloud: ExportCloud {
                octree,
                layers: Vec::new(),
                local_to_world: identity,
                fields: Vec::new(),
            },
            fields: vec![("f".into(), field)],
        });
    }
    let output = dir.path().join("clouds").join("ab.octree");
    let options = MergeOptions {
        name: "ab".into(),
        output: output.clone(),
        source_field: true,
        memory_budget: None,
        threads: Some(2),
    };
    merge_clouds(inputs, &options, &|_| {}, &Arc::new(AtomicBool::new(false))).unwrap();

    // The merged cache opened alone has its fields and no source file.
    let merged = open_cloud(&mut manager, existing(&output)).unwrap();
    assert!(merged.metadata.sources.is_empty());
    assert_eq!(merged.metadata.points, 4);
    let mut scene = new_scene();
    scene.add_cloud(merged).unwrap();
    let mut names: Vec<String> = (scene.field_choices(&scene.clouds[0]).into_iter())
        .map(|(_, name)| name)
        .collect();
    names.sort();
    assert_eq!(names, ["Source", "f"]);
    scene.show_field(stored_field_id("Source")).unwrap();

    let edl = EdlSettings::default();
    let path = dir.path().join("scenes").join("merged.cirrus-scene");
    let before = snapshot(&scene, &[], edl, &Default::default(), &Default::default());
    save_to(&path, before).unwrap();
    let file = open_from(&path).unwrap();
    let mut reopened = scene_from_file(&file);
    let state = open_cloud(&mut manager, existing(&file.clouds[0].output_path)).unwrap();
    assert!(restore_cloud(&mut reopened, state, &file.clouds[0]));
    assert!(!reopened.is_dirty());
    let id = reopened.clouds[0].persistent_cloud_id;
    assert_eq!(
        reopened.analysis.shown[&id].field,
        stored_field_id("Source")
    );
    assert!(matches!(
        reopened.clouds[0].view.color,
        ColorMode::Scalar { .. }
    ));
    let stored = reopened.field_choices(&reopened.clouds[0]).len();
    assert_eq!(stored, 2);
}

#[test]
fn a_saved_scene_keeps_the_class_and_the_assignment() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("clouds")).unwrap();
    let mut manager = OpenManager::new();
    let mut scene = new_scene();
    scene
        .add_cloud(convert(
            &mut manager,
            dir.path(),
            "a",
            &[[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
        ))
        .unwrap();
    let (key, id) = (scene.clouds[0].key, scene.clouds[0].persistent_cloud_id);
    scene.classes.add_class("Clutter", 70, [9, 8, 7]).unwrap();
    let mut members = Members::default();
    members.insert("r", 3, vec![0, 2]);
    let layer = scene
        .add_class_assignment(key, 70, members.clone())
        .expect("the cloud is open");
    // One undo step that disables the layer and redoes it.
    assert!(scene.history.can_undo());
    assert_eq!(scene.edits.effective(id, "r", &[0, 0, 0]), [70, 0, 70]);
    assert!(scene.undo());
    assert!(!scene.history.can_undo());
    assert_eq!(scene.edits.effective(id, "r", &[0, 0, 0]), [0, 0, 0]);
    assert!(scene.redo());
    let path = dir.path().join("site.cirrus-scene");
    let file = snapshot(
        &scene,
        &[],
        EdlSettings::default(),
        &Default::default(),
        &Default::default(),
    );
    save_to(&path, file).unwrap();

    let reopened = scene_from_file(&open_from(&path).unwrap());
    let clutter = reopened.classes.entries().find(|e| e.name == "Clutter");
    let clutter = clutter.unwrap();
    assert_eq!((clutter.index, clutter.color), (70, [9, 8, 7]));
    let layers = reopened.edits.layers();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].layer.spec.id, layer);
    assert_eq!(layers[0].layer.spec.target, 70);
    assert!(layers[0].layer.complete && layers[0].layer.spec.ops.is_empty());
    assert_eq!(layers[0].layer.members, members);
    assert_eq!(reopened.edits.effective(id, "r", &[0, 0, 0]), [70, 0, 70]);
}

/// A scene with `ids` as layers, saved to `path`; the layers are the only edits.
fn save_layers(path: &Path, ids: &[u64]) {
    let mut scene = new_scene();
    scene.edits = EditStack::from_layers(
        ids.iter()
            .map(|&id| EditLayer {
                cloud: 1,
                layer: Layer {
                    spec: LayerSpec {
                        scene_clip: None,
                        id,
                        ops: vec![SelectOp::Add(plane())],
                        target: 6,
                        visible: vec![2],
                        clip: None,
                    },
                    members: Members::default(),
                    complete: true,
                },
                state: LayerState::Active,
            })
            .collect(),
    );
    let file = snapshot(
        &scene,
        &[],
        EdlSettings::default(),
        &Default::default(),
        &Default::default(),
    );
    save_to(path, file).unwrap();
}

fn names(dir: &Path) -> Vec<String> {
    let mut names = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[test]
fn legacy_scene_loads_its_legacy_edits() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("a.cirrus-scene");
    save_layers(&old, &[1, 2]);
    let file = open_from(&old).unwrap();
    assert_eq!(file.layer_data.len(), 2);
    assert!(file.layer_errors.is_empty(), "{:?}", file.layer_errors);
}

#[test]
fn legacy_scene_saves_under_the_new_names() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("a.cirrus-scene");
    save_layers(&old, &[1, 2]);
    let old_scene = std::fs::read(&old).unwrap();
    let old_edits = dir.path().join("a.cirrus-edits");
    let old_files = names(&old_edits);

    let file = open_from(&old).unwrap();
    let new = dir.path().join("a.nebula-scene");
    save_to(&new, file).unwrap();

    assert_eq!(
        names(&dir.path().join("a.nebula-edits")),
        ["1.layer", "2.layer"]
    );
    let reopened = open_from(&new).unwrap();
    assert_eq!(reopened.layer_data.len(), 2);
    assert_eq!(std::fs::read(&old).unwrap(), old_scene);
    assert_eq!(names(&old_edits), old_files);
}

#[test]
fn legacy_edits_are_the_fallback_of_a_new_scene() {
    let dir = tempfile::tempdir().unwrap();
    save_layers(&dir.path().join("a.cirrus-scene"), &[1, 2]);
    let new = dir.path().join("a.nebula-scene");
    save_layers(&new, &[1]);
    // New edits win: breaking them shows up as an error.
    std::fs::write(
        dir.path().join("a.nebula-edits").join("1.layer"),
        b"CIRLYR01 broken",
    )
    .unwrap();
    assert_eq!(open_from(&new).unwrap().layer_errors.len(), 1);
    // Without them the old folder answers.
    std::fs::remove_dir_all(dir.path().join("a.nebula-edits")).unwrap();
    let file = open_from(&new).unwrap();
    assert_eq!(file.layer_data.len(), 1);
    assert!(file.layer_errors.is_empty(), "{:?}", file.layer_errors);
}
