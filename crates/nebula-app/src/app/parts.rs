//! A part: a cloud that shares another cloud's cache, limited to a point mask.

use std::path::PathBuf;
use std::sync::Arc;

use nebula_core::edits::{Layer, LayerSpec, Members};
use nebula_core::Octree;
use nebula_render::{CloudKey, ColorMode};

use super::NebulaApp;
use crate::analysis::{is_stored, Coverage, HAG_FIELD};
use crate::classes::FIRST_DELETION_INDEX;
use crate::cloud_tree::{DropAt, NodeRef};
use crate::edits::{EditLayer, LayerState};
use crate::open_jobs::{OpenErrorKind, OpenRequest, ProtectReason};
use crate::scene::{color_availability, CloudState, Part};
use crate::undo::EditCommand;

/// What a new part is made of.
pub(super) struct NewPart {
    pub source: CloudKey,
    pub name: String,
    /// Kept points in cache numbering; `None` keeps the source's points.
    pub mask: Option<Arc<Members>>,
    /// Edit layers to copy, their members in the source's numbering. Active
    /// and complete ones only: the caller filters them and refuses while
    /// edit jobs run.
    pub layers: Vec<(LayerSpec, Members)>,
    /// The `AddLayer` undo step the part joins (a split's deletion on the
    /// source); `None` makes the part an undo step of its own.
    pub join: Option<u64>,
}

impl NebulaApp {
    /// The caches read by parts that are open, shelved by undo, unresolved,
    /// still opening, or queued for a relinked folder; and the caches of open
    /// or shelved clouds with no source file, merged clouds.
    pub(super) fn protected_caches(&self) -> Vec<(PathBuf, ProtectReason)> {
        let open = self.scene.clouds.iter();
        let shelved = self.scene.shelved.values().map(|shelved| &shelved.cloud);
        // First: a merged cache stays unwritable once its parts are gone.
        let merged = (open.clone().chain(shelved.clone()))
            .filter(|cloud| cloud.metadata.sources.is_empty())
            .map(|cloud| cloud.output_path.clone());
        // A merge's cache still opening has no metadata yet.
        let merging =
            (self.merge_opens.keys()).filter_map(|job| match self.submitted_requests.get(job) {
                Some(OpenRequest::Existing(output)) => Some(output.clone()),
                _ => None,
            });
        // A running merge's output is listed nowhere else yet.
        let writing = (self.merge.is_some())
            .then(|| self.merge_plan.as_ref().map(|plan| plan.output.clone()))
            .flatten();
        let merged = merged
            .chain(merging)
            .chain(writing)
            .map(|path| (path, ProtectReason::Merged));
        let is_part = |id: u64| {
            (self.unresolved_clouds.iter()).any(|saved| saved.id == id && saved.part.is_some())
        };
        let unresolved = self
            .unresolved_clouds
            .iter()
            .filter(|saved| saved.part.is_some());
        let queued = (self.scene_queue.iter())
            .filter(|(id, _)| is_part(*id))
            .filter_map(|(_, relinked)| relinked.clone());
        // A split or clone not ready yet or waiting for the queue, or a saved
        // part on its way.
        let opening = (self.submitted_requests.iter())
            .filter(|(job, _)| {
                self.pending_parts.contains_key(job)
                    || self.scene_opens.get(job).is_some_and(|id| is_part(*id))
            })
            .map(|(_, request)| request)
            .chain(self.waiting_parts.iter().map(|(request, _)| request))
            .filter_map(|request| match request {
                OpenRequest::Part { output, .. } | OpenRequest::Existing(output) => {
                    Some(output.clone())
                }
                OpenRequest::Source { .. } => None,
            });
        let parts = open
            .chain(shelved)
            .filter(|cloud| cloud.part.is_some())
            .map(|cloud| cloud.output_path.clone())
            .chain(unresolved.map(|saved| PathBuf::from(&saved.output_path)))
            .chain(queued)
            .chain(opening)
            .map(|path| (path, ProtectReason::Parts));
        merged.chain(parts).collect()
    }

    /// After a save to `scene`, unresolved parts read their files in its
    /// folder, so a later save never copies an older folder's file over them.
    pub(super) fn adopt_saved_parts(&mut self, scene: &std::path::Path) {
        for saved in &mut self.unresolved_clouds {
            let id = saved.id;
            if let Some(file) = saved.part.as_mut().and_then(|part| part.file.as_mut()) {
                if let Some(path) = crate::scene_file::saved_part_file(scene, id) {
                    *file = path;
                }
            }
        }
    }

    /// Why cloud `id` cannot be cloned now: a copy would miss unfinished edits.
    pub(super) fn clone_reason(&self, id: u64) -> Result<(), &'static str> {
        if self.scene.edits.incomplete(id).is_empty() {
            Ok(())
        } else {
            Err("Wait for running edits")
        }
    }

    /// A new cloud with the selected one's points and applied edits.
    pub(super) fn clone_selected(&mut self) {
        let Some(source) = self.scene.selected() else {
            return;
        };
        let id = source.persistent_cloud_id;
        let (source, name) = (source.key, format!("{} copy", source.name));
        let layers = self.active_layers(id);
        // A new action; submit_parts keeps messages only within it.
        (self.transient_error, self.last_open_error) = (None, None);
        self.open_part(NewPart {
            source,
            name,
            mask: None,
            layers,
            join: None,
        });
    }

    /// Cloud `id`'s active layers, for a part to copy.
    pub(super) fn active_layers(&self, id: u64) -> Vec<(LayerSpec, Members)> {
        (self.scene.edits.layers().into_iter())
            .filter(|edit| edit.cloud == id && edit.state == LayerState::Active)
            .map(|edit| (edit.layer.spec, edit.layer.members))
            .collect()
    }

    /// Opens `new` as a cloud of its own; it arrives through the open jobs.
    pub(super) fn open_part(&mut self, mut new: NewPart) {
        let source = self.scene.clouds.iter().find(|c| c.key == new.source);
        let (Some(source), Some(octree)) = (source, self.octrees.get(&new.source)) else {
            self.transient_error = Some("That cloud is no longer open.".to_owned());
            return;
        };
        let inherited = octree.mask();
        // A point outside the source's mask never comes back.
        if let (Some(mask), Some(outer)) = (&mut new.mask, inherited) {
            *mask = Arc::new(mask.restrict(outer).lift(Some(outer)));
        }
        // Layers go through cache numbering into the new mask's.
        if let Some(mask) = &new.mask {
            for (_, members) in &mut new.layers {
                *members = members.lift(inherited.map(Arc::as_ref)).restrict(mask);
            }
            // A layer with no point in the part would leave an empty class.
            new.layers.retain(|(_, members)| members.point_count() > 0);
        }
        let request = OpenRequest::Part {
            output: source.output_path.clone(),
            mask: new.mask.clone().or_else(|| inherited.cloned()),
        };
        // Converted once: waiting parts are only submitted again.
        self.waiting_parts.push_back((request, new));
        self.submit_parts();
    }

    /// Submits the waiting parts, oldest first; a full queue keeps the rest
    /// for a later poll and never fails a part.
    pub(super) fn submit_parts(&mut self) {
        while let Some((request, new)) = self.waiting_parts.pop_front() {
            match self.open_manager.submit(request.clone()) {
                // Only a full queue; a stopped worker never frees room.
                Err(error) if error.kind == OpenErrorKind::BusyPath => {
                    self.waiting_parts.push_front((request, new));
                    return;
                }
                Err(error) => {
                    let why = error.message.clone();
                    self.track(Err(error), request);
                    self.split_failed(&new, &why);
                }
                Ok(job) => {
                    // An earlier part's "Split failed" outlives this submission.
                    let kept = (self.transient_error.take(), self.last_open_error.take());
                    self.track(Ok(job), request);
                    (self.transient_error, self.last_open_error) = kept;
                    if let Some(status) = self.jobs.get_mut(&job) {
                        status.name = new.name.clone();
                    }
                    self.pending_parts.insert(job, new);
                }
            }
        }
    }

    /// Says why a split's part did not open; its deletion stays committed.
    pub(super) fn split_failed(&mut self, new: &NewPart, why: &str) {
        if new.join.is_some() {
            self.transient_error = Some(format!(
                "Split failed: {why}. The points stay deleted; Ctrl+Z restores them."
            ));
        }
    }

    /// Adds the opened part after its source, with copies of what the source
    /// shows, as one undo step: its own, or joined to `new.join`.
    pub(super) fn finish_part(&mut self, new: NewPart, mut cloud: CloudState, octree: Arc<Octree>) {
        let key = cloud.key;
        let Some(source) = self.scene.clouds.iter().find(|c| c.key == new.source) else {
            self.transient_error =
                Some(format!("{} was not made: its source was closed.", new.name));
            self.open_manager.close_cloud(key);
            return;
        };
        let source_id = source.persistent_cloud_id;
        cloud.name = new.name;
        cloud.original_input = source.original_input.clone();
        cloud.part = Some(Part {
            source_name: source.name.clone(),
            mask: octree.mask().cloned(),
        });
        cloud.view = source.view.clone();
        cloud.view.key = key;
        let selected = self.scene.selected_clouds.clone();
        if let Err(error) = self.scene.add_cloud(cloud) {
            self.transient_error = Some(error);
            self.open_manager.close_cloud(key);
            return;
        }
        // Only an added cloud may join: closing a failed one would drop the
        // whole step, the source's deletion with it.
        let added = || EditCommand::AddCloud { key };
        let history = &mut self.scene.history;
        let shelve = match new.join {
            None => {
                history.push(added());
                false
            }
            Some(layer) if history.join(layer, added()) => false,
            // The step was undone meanwhile: the part waits shelved for redo.
            Some(layer) if history.join_redo(layer, added()) => true,
            // The step is gone: the part goes with it.
            Some(_) => {
                self.scene.remove_cloud(key);
                self.open_manager.close_cloud(key);
                return;
            }
        };
        let id = self
            .scene
            .clouds
            .last()
            .expect("just added")
            .persistent_cloud_id;
        // The source is in the tree, so the move cannot fail.
        let _ = self
            .scene
            .tree
            .move_node(NodeRef::Cloud(id), DropAt::After(NodeRef::Cloud(source_id)));
        self.copy_layers(id, new.layers);
        self.share_fields(source_id, id);
        self.octrees.insert(key, Arc::clone(&octree));
        if let Some(engine) = &mut self.engine {
            engine.attach(key, octree);
            self.awaiting_first_draw.insert(key);
        }
        self.start_cloud_edits(key);
        // Set up first: shelving keeps its tree place, layers and overlay.
        if shelve {
            self.scene.shelve(key);
            self.scene.selected_clouds = selected;
        }
        self.forget_error_after_ready();
    }

    /// Appends `layers` to cloud `id`, each under a new ID and, for a
    /// deletion, a deletion class of its own.
    fn copy_layers(&mut self, id: u64, layers: Vec<(LayerSpec, Members)>) {
        // A layer may target a class with no entry; a new class must not land on one.
        let taken = self.scene.edits.targets();
        for (next, (mut spec, members)) in (self.scene.edits.next_id()..).zip(layers) {
            let old = std::mem::replace(&mut spec.id, next);
            let classes = &mut self.scene.classes;
            if spec.target >= FIRST_DELETION_INDEX {
                let source = classes.entries().find(|e| e.index == spec.target).cloned();
                let mut skipped = Vec::new();
                let mut index = classes.add_deletion(format!("Deleted #{}", spec.id));
                while taken.contains(&index) {
                    skipped.push(index);
                    index = classes.add_deletion(format!("Deleted #{}", spec.id));
                }
                skipped.into_iter().for_each(|index| classes.remove(index));
                spec.target = index;
                if let Some(mut entry) = source {
                    if let Some(name) = entry.name.strip_suffix(&format!(" #{old}")) {
                        entry.name = format!("{name} #{}", spec.id);
                    }
                    entry.index = index;
                    *classes.entry_mut(index).expect("just added") = entry;
                }
            }
            self.scene.edits.add(EditLayer {
                cloud: id,
                layer: Layer {
                    spec,
                    members,
                    complete: true,
                },
                state: LayerState::Active,
            });
        }
    }

    /// Shows cloud `source`'s scalar fields on cloud `id` too, and the one it
    /// shows. Previews are numbered for their own cloud only and stay there.
    fn share_fields(&mut self, source: u64, id: u64) {
        let analysis = &mut self.scene.analysis;
        for field in &mut analysis.fields {
            if field.on(source) && field.coverage != Coverage::VisiblePart {
                field.shared.push(id);
            }
        }
        let shown = analysis.shown.get(&source).copied().filter(|shown| {
            shown.field == HAG_FIELD
                || is_stored(shown.field)
                || analysis
                    .fields
                    .iter()
                    .any(|f| f.id == shown.field && f.on(id))
        });
        if let Some(shown) = shown {
            analysis.shown.insert(id, shown);
        } else if let Some(cloud) = self.scene.clouds.last_mut() {
            if matches!(cloud.view.color, ColorMode::Scalar { .. }) {
                cloud.view.color = color_availability(&cloud.metadata.attributes).default_mode();
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use glam::DVec3;
    use nebula_core::edits::{LayerSpec, Members, SelectOp};
    use nebula_render::{CloudKey, ColorMode};

    use super::NewPart;
    use crate::app::tests::app_harness;
    use crate::app::NebulaApp;
    use crate::cloud_tree::FolderId;
    use crate::commands::Command;
    use crate::edits::LayerState;
    use crate::open_jobs::{OpenRequest, ProtectReason};
    use crate::scene::{default_clip, fitted, transformed_bounds};
    use crate::scene_file::TransformDto;
    use crate::test_support::registration_record;
    use crate::test_support::{analysis_run, field_record, lattice_cloud};
    use crate::transform_steps::{StepSource, TransformStep};
    use crate::undo::EditCommand;

    pub(in crate::app) type Harness = egui_kittest::Harness<'static, NebulaApp>;

    pub(in crate::app) fn members(indices: &[u32]) -> Members {
        let mut members = Members::default();
        assert!(members.insert("r", 8, indices.to_vec()));
        members
    }

    /// One cloud of eight points at x = 0..8, with a deletion of points 1
    /// and 6, a clip box, a moved transform and a shown field.
    pub(in crate::app) fn app_with_source(dir: &std::path::Path) -> Harness {
        let mut harness = app_harness();
        let app = harness.state_mut();
        let points: Vec<[f64; 3]> = (0..8).map(|i| [f64::from(i), 0.0, 0.0]).collect();
        let (mut cloud, octree) = lattice_cloud(dir, 100, &points);
        cloud.output_path = dir.join("cloud100.octree");
        cloud.original_input = dir.join("cloud100.ply");
        cloud.view.transform.translation = DVec3::new(0.0, 2.0, 0.0);
        cloud.view.clip = Some(default_clip(&cloud.metadata));
        cloud.view.point_size = 5.0;
        app.octrees.insert(cloud.key, octree);
        app.scene.add_cloud(cloud).unwrap();
        let target = app
            .scene
            .classes
            .add_deletion("Deleted — Plane #1".to_owned());
        let spec = LayerSpec {
            id: 1,
            ops: vec![SelectOp::Invert],
            target,
            visible: vec![0],
            clip: None,
            scene_clip: None,
        };
        let id = app.scene.clouds[0].persistent_cloud_id;
        app.scene.edits.push(id, spec);
        app.scene.edits.update(1, |layer| {
            layer.members = members(&[1, 6]);
            layer.complete = true;
        });
        app.scene.edits.set_state(1, LayerState::Active);
        let record = field_record(dir, 0, &app.scene.clouds[0], 0);
        app.scene.add_run(analysis_run(0, 0), vec![record]);
        let field = app.scene.analysis.fields[0].id;
        app.scene.show_field(field).unwrap();
        harness
    }

    /// Opens a part of the selected cloud keeping `mask` (cache numbering)
    /// with copies of its layers, and returns when it has arrived.
    pub(in crate::app) fn open(harness: &mut Harness, name: &str, mask: Option<&[u32]>) {
        start(harness, name, mask, None);
        wait(harness);
    }

    /// A measurement between two points of cloud `index`.
    fn measure(app: &mut NebulaApp, index: usize) {
        let point = nebula_render::PointRef {
            cloud: app.scene.clouds[index].key,
            node_name: "r".to_owned(),
            record_index: 0,
            local_position: DVec3::ZERO,
        };
        let end = crate::measurements::endpoint(&app.scene, &point).unwrap();
        app.scene.add_measurement(crate::measurements::Measurement {
            id: 0,
            kind: crate::measurements::MeasureKind::Distance,
            points: vec![end.clone(), end],
        });
    }

    fn start(harness: &mut Harness, name: &str, mask: Option<&[u32]>, join: Option<u64>) {
        let app = harness.state_mut();
        let source = app.scene.selected().unwrap();
        let (key, id) = (source.key, source.persistent_cloud_id);
        let layers = app
            .scene
            .edits
            .layers()
            .into_iter()
            .filter(|edit| edit.cloud == id && edit.state == LayerState::Active)
            .map(|edit| (edit.layer.spec, edit.layer.members))
            .collect();
        app.open_part(NewPart {
            source: key,
            name: name.to_owned(),
            mask: mask.map(|mask| Arc::new(members(mask))),
            layers,
            join,
        });
    }

    /// Returns when every part job has finished.
    pub(in crate::app) fn wait(harness: &mut Harness) {
        let start = Instant::now();
        while !harness.state().pending_parts.is_empty() || !harness.state().waiting_parts.is_empty()
        {
            assert!(harness.state().current_error().is_none());
            assert!(start.elapsed().as_secs() < 300, "part did not open");
            std::thread::sleep(Duration::from_millis(10));
            harness.state_mut().poll_open_jobs();
        }
    }

    pub(in crate::app) fn layer_members(
        app: &NebulaApp,
        cloud: usize,
    ) -> Vec<(LayerState, u32, Members)> {
        let id = app.scene.clouds[cloud].persistent_cloud_id;
        app.scene
            .edits
            .layers()
            .into_iter()
            .filter(|edit| edit.cloud == id)
            .map(|edit| (edit.state, edit.layer.spec.target, edit.layer.members))
            .collect()
    }

    #[test]
    fn a_part_copies_view_and_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let app = harness.state_mut();
        let id = app.scene.clouds[0].persistent_cloud_id;
        measure(app, 0);
        app.scene.transform_steps.push(TransformStep {
            cloud: id,
            transform: TransformDto::from(&app.scene.clouds[0].view.transform),
            source: StepSource::Initial,
            created: 0,
            rms: None,
        });
        let mut record = registration_record(false);
        record.moving.id = id;
        app.scene.add_registration(record);
        open(&mut harness, "split", Some(&[1, 3, 4, 6]));
        let app = harness.state();
        let [source, part] = &app.scene.clouds[..] else {
            panic!("two clouds");
        };
        assert_eq!(part.name, "split");
        assert_eq!(part.part.as_ref().unwrap().source_name, source.name);
        assert_eq!(part.original_input, source.original_input);
        assert_eq!(part.view.transform, source.view.transform);
        assert_eq!(part.view.clip, source.view.clip);
        assert_eq!(part.view.point_size, 5.0);
        assert_eq!(part.view.color, source.view.color);
        assert!(matches!(part.view.color, ColorMode::Scalar { .. }));
        assert_eq!(app.scene.selected_clouds, [part.key]);
        assert_eq!(
            app.scene.tree.order(),
            [source.persistent_cloud_id, part.persistent_cloud_id]
        );
        assert!(app.scene.analysis.fields[0].on(part.persistent_cloud_id));
        assert_eq!(
            app.scene.analysis.shown[&part.persistent_cloud_id],
            app.scene.analysis.shown[&source.persistent_cloud_id]
        );
        let new = part.persistent_cloud_id;
        assert_eq!(app.scene.measurements.len(), 1);
        let ends = &app.scene.measurements[0].points;
        assert!(ends.iter().all(|end| end.persistent_cloud_id != new));
        assert_eq!(app.scene.transform_steps.len(), 1);
        assert!(app.scene.steps(new).is_empty());
        assert_eq!(app.scene.registrations.len(), 1);
        assert_ne!(app.scene.registrations[0].moving.id, new);
        let copied = layer_members(app, 1);
        assert_eq!(copied.len(), 1);
        let (state, target, kept) = &copied[0];
        assert_eq!(*state, LayerState::Active);
        assert_ne!(*target, layer_members(app, 0)[0].1);
        assert!(app.scene.classes.entries().any(|e| e.index == *target));
        // Cache points 1 and 6 are the part's first and last of four.
        assert_eq!(kept.get("r").unwrap().iter().collect::<Vec<_>>(), [0, 3]);

        // A part of the part: back to cache numbering, then into the new one.
        open(&mut harness, "split 2", Some(&[4, 6]));
        let kept = layer_members(harness.state(), 2).remove(0).2;
        assert_eq!(kept.get("r").unwrap().iter().collect::<Vec<_>>(), [1]);
        // A clone of a part keeps its points and numbering.
        open(&mut harness, "split 2 copy", None);
        let app = harness.state();
        assert_eq!(app.scene.clouds.last().unwrap().metadata.points, 2);
        let kept = layer_members(app, 3).remove(0).2;
        assert_eq!(kept.get("r").unwrap().iter().collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn a_part_of_a_part_stays_inside_the_mask() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        open(&mut harness, "split", Some(&[1, 3, 4, 6]));
        open(&mut harness, "split 2", Some(&[1, 2, 3]));
        let app = harness.state();
        assert_eq!(app.scene.clouds[2].metadata.points, 2);
        // Source point 1, deleted, is the first of the two.
        let kept = layer_members(app, 2).remove(0).2;
        assert_eq!(kept.get("r").unwrap().iter().collect::<Vec<_>>(), [0]);
    }

    #[test]
    fn a_missing_deletion_class_still_gives_the_copy_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let app = harness.state_mut();
        let old = layer_members(app, 0)[0].1;
        app.scene.classes.remove(old);
        open(&mut harness, "split", Some(&[1, 3]));
        let app = harness.state();
        let target = layer_members(app, 1)[0].1;
        assert_ne!(target, old);
        assert!(app.scene.classes.entries().any(|e| e.index == target));
    }

    #[test]
    fn reset_transform_pivots_on_the_part() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        open(&mut harness, "split", Some(&[4, 5, 7]));
        let app = harness.state_mut();
        let key = app.scene.clouds[1].key;
        app.scene.reset_transform(key).unwrap();
        let part = &app.scene.clouds[1];
        let x = part.view.transform.pivot.x + part.metadata.offset[0];
        assert!((x - 5.5).abs() < 0.01, "{x}");
    }

    /// Runs Clone on the selected cloud and waits for it.
    pub(super) fn clone_selected(harness: &mut Harness) {
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        assert_eq!(app.command_state(Command::CloneCloud), Ok(()));
        app.run_command(&ctx, Command::CloneCloud);
        wait(harness);
    }

    #[test]
    fn clone_copies_edits_and_leaves_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let before = layer_members(harness.state(), 0);
        clone_selected(&mut harness);
        let app = harness.state();
        let [source, copy] = &app.scene.clouds[..] else {
            panic!("two clouds");
        };
        assert_eq!(copy.name, format!("{} copy", source.name));
        assert_eq!(copy.metadata.points, 8);
        assert!(copy.part.as_ref().unwrap().mask.is_none());
        assert_eq!(layer_members(app, 1)[0].2, before[0].2);
        assert_eq!(layer_members(app, 0), before);
        assert_eq!(app.scene.history.undo_len(), 1);
    }

    #[test]
    fn clone_of_a_part_keeps_its_mask() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        open(&mut harness, "split", Some(&[1, 3, 4, 6]));
        clone_selected(&mut harness);
        let app = harness.state();
        let copy = app.scene.clouds.last().unwrap();
        assert_eq!(copy.name, "split copy");
        assert_eq!(copy.metadata.points, 4);
        assert_eq!(
            app.octrees[&copy.key].mask(),
            Some(&Arc::new(members(&[1, 3, 4, 6])))
        );
        assert_eq!(layer_members(app, 2)[0].2, layer_members(app, 1)[0].2);
    }

    #[test]
    fn ctrl_z_removes_the_clone() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        clone_selected(&mut harness);
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.run_command(&ctx, Command::Undo);
        assert_eq!(app.scene.clouds.len(), 1);
        assert_eq!(layer_members(app, 0)[0].0, LayerState::Active);
        app.run_command(&ctx, Command::Redo);
        assert_eq!(app.scene.clouds.len(), 2);
    }

    #[test]
    fn clone_needs_one_cloud_with_settled_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let app = harness.state_mut();
        app.scene.edits.update(1, |layer| layer.complete = false);
        assert_eq!(
            app.command_state(Command::CloneCloud),
            Err("Wait for running edits")
        );
        app.scene.selected_clouds.clear();
        assert_eq!(
            app.command_state(Command::CloneCloud),
            Err("Select one cloud first")
        );
    }

    #[test]
    fn a_failed_add_keeps_the_split_undo() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let source = harness.state().scene.clouds[0].key;
        let deletion = EditCommand::AddLayer {
            key: source,
            layer_id: 1,
        };
        harness.state_mut().scene.history.push(deletion);
        start(&mut harness, "split", Some(&[1, 3]), Some(1));
        // No persistent cloud ID left, so the add fails.
        harness.state_mut().scene.last_cloud_id = u64::MAX;
        wait(&mut harness);
        let app = harness.state_mut();
        app.drain_detach_requests();
        assert_eq!(app.scene.clouds.len(), 1);
        assert_eq!(app.scene.history.undo_len(), 1);
    }

    #[test]
    fn restoring_on_the_part_leaves_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        open(&mut harness, "split", Some(&[1, 3]));
        let app = harness.state_mut();
        let id = app.scene.clouds[1].persistent_cloud_id;
        let layer = app.scene.edits.layers().into_iter().find(|e| e.cloud == id);
        app.scene.restore_edit(layer.unwrap().layer.spec.id);
        assert_ne!(layer_members(app, 1)[0].0, LayerState::Active);
        assert_eq!(layer_members(app, 0)[0].0, LayerState::Active);
    }

    #[test]
    fn part_counts_and_bounds_are_the_masks() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        open(&mut harness, "split", Some(&[2, 3, 5]));
        let app = harness.state_mut();
        app.scene.clouds[1].view.transform.translation = DVec3::ZERO;
        let part = &app.scene.clouds[1];
        assert_eq!(part.metadata.points, 3);
        let bounds = transformed_bounds(part);
        assert!((bounds.min[0] - 2.0).abs() < 0.01 && (bounds.max[0] - 5.0).abs() < 0.01);
        let clip = default_clip(&part.metadata).bounds;
        let offset = part.metadata.offset[0];
        assert!((clip.min[0] + offset - 2.0).abs() < 0.01);
        assert!((clip.max[0] + offset - 5.0).abs() < 0.01);
        let expected = fitted(&app.scene.camera, bounds, [800, 600]);
        app.scene.fit_selected([800, 600]);
        assert_eq!(app.scene.camera, expected);

        // A clone of a whole cloud has no mask and the source's extent.
        let source = app.scene.clouds[0].key;
        app.scene.select_only(source);
        open(&mut harness, "copy", None);
        let clouds = &harness.state().scene.clouds;
        let copy = clouds.last().unwrap();
        assert!(copy.part.as_ref().unwrap().mask.is_none());
        assert_eq!(transformed_bounds(copy), transformed_bounds(&clouds[0]));
    }

    /// The source and a part of it, both in a folder.
    fn source_and_part(dir: &std::path::Path) -> (Harness, CloudKey, u64, FolderId) {
        let mut harness = app_with_source(dir);
        open(&mut harness, "split", Some(&[1, 3, 4, 6]));
        let app = harness.state_mut();
        let ids = app.scene.tree.order();
        let folder = app.scene.tree.new_folder("F", &ids);
        let (key, id) = (
            app.scene.clouds[1].key,
            app.scene.clouds[1].persistent_cloud_id,
        );
        (harness, key, id, folder)
    }

    fn part_layers(app: &NebulaApp, id: u64) -> Vec<u64> {
        let layers = app.scene.edits.layers().into_iter();
        layers
            .filter(|edit| edit.cloud == id)
            .map(|edit| edit.layer.spec.id)
            .collect()
    }

    #[test]
    fn undo_redo_undo_of_add_cloud() {
        let dir = tempfile::tempdir().unwrap();
        let (mut harness, key, id, folder) = source_and_part(dir.path());
        let app = harness.state_mut();
        let layers = part_layers(app, id);
        assert_eq!(layers.len(), 1);
        let source = app.scene.clouds[0].key;
        for _ in 0..2 {
            app.undo();
            assert_eq!(app.scene.clouds.len(), 1);
            assert!(app.scene.shelved.contains_key(&key));
            assert_eq!(app.scene.selected_clouds, [source]);
            assert_eq!(
                app.scene.tree.clouds_in(folder),
                [app.scene.clouds[0].persistent_cloud_id]
            );
            // Kept open and attached, only out of the scene.
            assert!(app.octrees.contains_key(&key));
            assert_eq!(part_layers(app, id), layers);
            app.drain_detach_requests();
            assert!(app.scene.shelved.contains_key(&key));

            app.redo();
            assert!(app.scene.shelved.is_empty());
            let part = &app.scene.clouds[1];
            assert_eq!((part.key, part.persistent_cloud_id), (key, id));
            assert_eq!(app.scene.selected_clouds, [key]);
            assert_eq!(app.scene.tree.clouds_in(folder)[1], id);
            assert_eq!(part_layers(app, id), layers);
        }
    }

    #[test]
    fn open_and_shelved_parts_protect_their_cache() {
        let dir = tempfile::tempdir().unwrap();
        let (mut harness, key, _, _) = source_and_part(dir.path());
        let app = harness.state_mut();
        let cache = app.scene.clouds[1].output_path.clone();
        let parts = (cache.clone(), ProtectReason::Parts);
        assert_eq!(app.protected_caches(), std::slice::from_ref(&parts));
        app.undo();
        assert!(app.scene.shelved.contains_key(&key));
        assert_eq!(app.protected_caches(), [parts]);
        app.scene.restore_edit(1);
        app.drain_detach_requests();
        assert!(app.protected_caches().is_empty());
    }

    #[test]
    fn a_cloud_without_sources_protects_its_cache_as_merged() {
        let dir = tempfile::tempdir().unwrap();
        let (mut harness, key, _, _) = source_and_part(dir.path());
        let app = harness.state_mut();
        let source = app.scene.clouds[0].output_path.clone();
        let part = app.scene.clouds[1].output_path.clone();
        for cloud in &mut app.scene.clouds {
            cloud.metadata.sources.clear();
        }
        // Merged first, so its parts never turn the refusal into theirs.
        let merged = (source, ProtectReason::Merged);
        let parts = (part, ProtectReason::Parts);
        assert_eq!(app.protected_caches()[0], merged);
        assert!(app.protected_caches().contains(&parts));
        // Shelved by undo, it still counts.
        app.undo();
        assert!(app.scene.shelved.contains_key(&key));
        assert_eq!(app.protected_caches()[0], merged);
        app.scene.restore_edit(1);
        app.drain_detach_requests();
        assert_eq!(app.protected_caches(), [merged]);
    }

    #[test]
    fn a_part_still_opening_protects_its_cache() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        start(&mut harness, "part", Some(&[2]), None);
        let app = harness.state_mut();
        assert_eq!(app.pending_parts.len(), 1);
        // Rebuild refuses a protected cache (open_jobs tests); the source
        // here was not opened through the worker, so check the list itself.
        let cache = app.scene.clouds[0].output_path.clone();
        assert_eq!(app.protected_caches(), [(cache, ProtectReason::Parts)]);
        wait(&mut harness);
    }

    #[test]
    fn queued_and_opening_parts_protect_their_relinked_cache() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_harness();
        let app = harness.state_mut();
        let saved = |id, part| crate::scene_file::CloudDto {
            id,
            name: format!("cloud {id}"),
            original_input: String::new(),
            output_path: format!("C:/data/{id}.octree"),
            source_identity: crate::scene::SourceIdentity { files: Vec::new() },
            visible: true,
            point_size: 2.0,
            color: crate::scene_file::ColorDto::Rgb,
            transform: TransformDto {
                translation: [0.0; 3],
                pivot: [0.0; 3],
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                scale: 1.0,
            },
            clip: None,
            part,
        };
        let part = crate::scene_file::PartDto {
            file: None,
            source_name: "site".into(),
            mask: None,
        };
        app.unresolved_clouds = vec![saved(1, Some(part.clone())), saved(2, None)];
        let relinked = dir.path().join("moved.octree");
        app.scene_queue = [
            (1, Some(relinked.clone())),
            (2, Some(dir.path().join("plain.octree"))),
        ]
        .into();
        let parts = |path: PathBuf| (path, ProtectReason::Parts);
        assert!(app.protected_caches().contains(&parts(relinked)));
        let plain = parts(dir.path().join("plain.octree"));
        assert!(!app.protected_caches().contains(&plain));
        // In flight: the submitted request holds the relinked path.
        app.scene_queue.clear();
        let opening = dir.path().join("opening.octree");
        app.scene_opens.insert(7, 1);
        app.submitted_requests
            .insert(7, OpenRequest::Existing(opening.clone()));
        assert!(app.protected_caches().contains(&parts(opening)));
    }

    #[test]
    fn a_new_action_closes_the_shelved_cloud() {
        let dir = tempfile::tempdir().unwrap();
        let (mut harness, key, id, _) = source_and_part(dir.path());
        let app = harness.state_mut();
        app.undo();
        app.scene.restore_edit(1);
        app.drain_detach_requests();
        assert!(app.scene.shelved.is_empty());
        assert!(!app.octrees.contains_key(&key));
        assert!(part_layers(app, id).is_empty());
        assert!(!app.scene.history.can_redo());
    }

    #[test]
    fn closing_the_source_closes_its_shelved_split() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let source = harness.state().scene.clouds[0].key;
        let deletion = EditCommand::AddLayer {
            key: source,
            layer_id: 1,
        };
        harness.state_mut().scene.history.push(deletion);
        start(&mut harness, "split", Some(&[1, 3]), Some(1));
        wait(&mut harness);
        let app = harness.state_mut();
        let key = app.scene.clouds[1].key;
        app.undo();
        assert!(app.scene.shelved.contains_key(&key));
        app.open_manager.close_cloud(source);
        app.drain_detach_requests();
        app.drain_detach_requests();
        assert!(app.scene.clouds.is_empty() && app.scene.shelved.is_empty());
        assert!(!app.octrees.contains_key(&key));
    }

    #[test]
    fn a_shelved_cloud_is_not_saved_or_drawn() {
        let dir = tempfile::tempdir().unwrap();
        let (mut harness, key, id, _) = source_and_part(dir.path());
        let app = harness.state_mut();
        let part_class = app.scene.edits.get(part_layers(app, id)[0]).unwrap();
        let part_class = part_class.layer.spec.target;
        measure(app, 0);
        measure(app, 1);
        app.scene.set_reference(id);
        app.undo();
        assert_ne!(app.scene.reference_id(), Some(id));
        let hidden: Vec<bool> = (app.scene.measurements.iter())
            .map(|m| app.scene.on_shelved(m))
            .collect();
        assert_eq!(hidden, [false, true]);
        assert!(app.scene.cloud_views().iter().all(|view| view.key != key));
        let file = crate::scene_file::snapshot(
            &app.scene,
            &[],
            Default::default(),
            &Default::default(),
            &Default::default(),
        );
        assert!(file.clouds.iter().all(|cloud| cloud.id != id));
        assert_eq!(file.measurements.len(), 1);
        assert_eq!(file.reference, None);
        assert_eq!(crate::scene_file::validate(&file), Ok(()));
        assert!(file.layers.iter().all(|layer| layer.cloud_id != id));
        assert!(file.classes.iter().all(|class| class.index != part_class));
        assert!(!file.analysis.shown.contains_key(&id));
        assert!(file.analysis.fields.iter().all(|f| !f.shared.contains(&id)));
        assert!(!app.scene.tree.order().contains(&id));
    }

    #[test]
    fn a_split_part_joins_its_deletion_step() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let source = harness.state().scene.clouds[0].key;
        let deletion = EditCommand::AddLayer {
            key: source,
            layer_id: 1,
        };
        harness.state_mut().scene.history.push(deletion);
        start(&mut harness, "split", Some(&[1, 3]), Some(1));
        wait(&mut harness);
        let app = harness.state_mut();
        assert_eq!(app.scene.clouds.len(), 2);
        assert_eq!(app.scene.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.scene.clouds.len(), 1);
        assert_eq!(app.scene.edits.get(1).unwrap().state, LayerState::Undone);
        assert!(!app.scene.history.can_undo());
        app.redo();
        assert_eq!(app.scene.clouds.len(), 2);
        assert_eq!(app.scene.edits.get(1).unwrap().state, LayerState::Active);
    }

    #[test]
    fn a_part_whose_split_was_undone_waits_shelved_for_redo() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let source = harness.state().scene.clouds[0].key;
        let deletion = EditCommand::AddLayer {
            key: source,
            layer_id: 1,
        };
        harness.state_mut().scene.history.push(deletion);
        start(&mut harness, "split", Some(&[1, 3]), Some(1));
        harness.state_mut().undo();
        wait(&mut harness);
        let app = harness.state_mut();
        app.drain_detach_requests();
        assert_eq!(app.scene.clouds.len(), 1);
        assert_eq!(app.scene.shelved.len(), 1);
        assert_eq!(app.scene.selected_clouds, [source]);
        app.redo();
        assert_eq!(app.scene.clouds.len(), 2);
        assert_eq!(app.scene.edits.get(1).unwrap().state, LayerState::Active);
        assert_eq!(layer_members(app, 1).len(), 1);
    }

    #[test]
    fn a_part_whose_split_is_gone_is_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let source = harness.state().scene.clouds[0].key;
        let deletion = EditCommand::AddLayer {
            key: source,
            layer_id: 1,
        };
        harness.state_mut().scene.history.push(deletion);
        start(&mut harness, "split", Some(&[1, 3]), Some(1));
        let app = harness.state_mut();
        app.undo();
        // A new action clears redo, the split's step with it.
        app.scene.history.push(EditCommand::Clip {
            target: crate::undo::ClipTarget::Scene,
            before: None,
            after: None,
        });
        wait(&mut harness);
        let app = harness.state_mut();
        app.drain_detach_requests();
        assert_eq!(app.scene.clouds.len(), 1);
        assert!(app.scene.shelved.is_empty());
        assert_eq!(app.octrees.len(), 1);
        assert_eq!(app.scene.edits.layers().len(), 1);
        assert!(!app.scene.history.can_redo());
    }
}

#[cfg(test)]
pub(super) mod scene_tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant, SystemTime};

    use nebula_core::Octree;

    use super::tests::{app_with_source, clone_selected, members, open, Harness};
    use crate::app::tests::app_harness;
    use crate::app::{saved_request, NebulaApp};
    use crate::edits::LayerState;
    use crate::open_jobs::OpenJobEvent;
    use crate::scene::{into_cloud_state, CloudState};
    use crate::scene_file::{
        open_from, restore_cloud, save_to, scene_from_file, snapshot, SceneFileV1,
    };
    use crate::test_support::write_field;

    /// The source with a part keeping points 1, 3, 4 and 6, saved to
    /// `site.cirrus-scene` in `dir`; returns the part's ID.
    fn saved_part(dir: &Path, close_source: bool) -> (Harness, u64) {
        let mut harness = app_with_source(dir);
        let app = harness.state();
        let octree = &app.octrees[&app.scene.clouds[0].key];
        write_field(&app.scene.analysis.fields[0], octree, |_, point| {
            point as f32
        });
        open(&mut harness, "part", Some(&[1, 3, 4, 6]));
        let app = harness.state_mut();
        let id = app.scene.clouds[1].persistent_cloud_id;
        if close_source {
            let source = app.scene.clouds[0].key;
            app.open_manager.close_cloud(source);
            app.drain_detach_requests();
            app.drain_detach_requests();
            assert_eq!(app.scene.clouds.len(), 1);
        }
        save(app, &dir.join("site.cirrus-scene"), &[]);
        (harness, id)
    }

    pub(in crate::app) fn save(
        app: &NebulaApp,
        path: &Path,
        unresolved: &[crate::scene_file::CloudDto],
    ) {
        let file = snapshot(
            &app.scene,
            unresolved,
            Default::default(),
            &Default::default(),
            &Default::default(),
        );
        save_to(path, file).unwrap();
    }

    fn part_file(dir: &Path, scene: &str, id: u64) -> PathBuf {
        dir.join(format!("{scene}.cirrus-edits"))
            .join(format!("{id}.part"))
    }

    /// Opens saved cloud `index` of `file` as the app would.
    pub(in crate::app) fn open_saved(
        app: &mut NebulaApp,
        file: &SceneFileV1,
        index: usize,
    ) -> (CloudState, Arc<Octree>) {
        let saved = &file.clouds[index];
        let request = saved_request(saved, PathBuf::from(&saved.output_path)).unwrap();
        let job = app.open_manager.submit(request).unwrap();
        let start = Instant::now();
        loop {
            for event in app.open_manager.poll() {
                match event {
                    OpenJobEvent::Ready { job: done, result } if done == job => {
                        return into_cloud_state(result);
                    }
                    OpenJobEvent::Failed { error, .. } => panic!("{}", error.message),
                    _ => {}
                }
            }
            assert!(start.elapsed().as_secs() < 300, "cloud did not open");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Loads `path` into `app` and opens its saved clouds; without a GPU
    /// they come back unresolved. Returns the IDs sent to the open worker.
    fn load(app: &mut NebulaApp, path: &Path) -> Vec<u64> {
        let file = open_from(path).unwrap();
        app.scene = scene_from_file(&file);
        app.scene_queue = file.clouds.iter().map(|cloud| (cloud.id, None)).collect();
        app.unresolved_clouds = file.clouds;
        app.submit_scene_clouds();
        let submitted = app.scene_opens.values().copied().collect();
        let start = Instant::now();
        while !app.scene_opens.is_empty() {
            assert!(start.elapsed().as_secs() < 300, "clouds did not open");
            std::thread::sleep(Duration::from_millis(10));
            app.poll_open_jobs();
        }
        submitted
    }

    #[test]
    fn clone_of_a_whole_cloud_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        clone_selected(&mut harness);
        let path = dir.path().join("site.cirrus-scene");
        save(harness.state_mut(), &path, &[]);
        let file = open_from(&path).unwrap();
        assert!(file.layer_errors.is_empty(), "{:?}", file.layer_errors);
        let (cloud, _) = open_saved(harness.state_mut(), &file, 1);
        assert_eq!(cloud.metadata.points, 8);
    }

    #[test]
    fn part_round_trips_with_its_field_and_layers() {
        let dir = tempfile::tempdir().unwrap();
        // Its source closed before saving, the part still opens.
        let (mut harness, id) = saved_part(dir.path(), true);
        assert!(part_file(dir.path(), "site", id).is_file());
        let file = open_from(&dir.path().join("site.cirrus-scene")).unwrap();
        assert_eq!(file.version, 5);
        let saved = file.clouds[0].part.as_ref().unwrap();
        assert_eq!(saved.mask, Some(Arc::new(members(&[1, 3, 4, 6]))));
        let (cloud, octree) = open_saved(harness.state_mut(), &file, 0);
        assert_eq!(octree.mask(), saved.mask.as_ref());
        assert_eq!(cloud.metadata.points, 4);
        let mut scene = scene_from_file(&file);
        assert!(restore_cloud(&mut scene, cloud, &file.clouds[0]));
        let part = &scene.clouds[0];
        assert_eq!(part.part.as_ref().unwrap().mask, saved.mask);
        assert_eq!(part.part.as_ref().unwrap().source_name, "cloud 100");
        // The source's deletion of points 1 and 6, in the part's numbering.
        let layers = scene.edits.layers();
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].cloud, id);
        assert_eq!(layers[0].state, LayerState::Active);
        let mut expected = nebula_core::edits::Members::default();
        expected.insert("r", 4, vec![0, 3]);
        assert_eq!(layers[0].layer.members, expected);
        let field = &scene.analysis.fields[0];
        assert!(field.on(id));
        assert!(field.path.contains("site.cirrus-edits"), "{}", field.path);
        assert!(Path::new(&field.path).is_file());
    }

    #[test]
    fn missing_mask_stays_unresolved_and_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (_, id) = saved_part(dir.path(), false);
        let scene = dir.path().join("site.cirrus-scene");
        let mask = part_file(dir.path(), "site", id);
        std::fs::write(&mask, b"not a part").unwrap();
        let mut harness = app_harness();
        let app = harness.state_mut();
        let submitted = load(app, &scene);
        assert!(app.unresolved_clouds.iter().any(|cloud| cloud.id == id));
        // It never went to the open worker.
        assert!(!submitted.contains(&id));
        // Saving keeps its entry and its file as they are.
        let unresolved = app.unresolved_clouds.clone();
        save(app, &scene, &unresolved);
        assert_eq!(std::fs::read(&mask).unwrap(), b"not a part");
        let file = open_from(&scene).unwrap();
        assert!(file
            .clouds
            .iter()
            .any(|cloud| cloud.id == id && cloud.part.is_some()));
        assert!(file.layer_errors.iter().any(|e| e.contains("part file")));
        // Relink says why the part stays closed.
        let cache = unresolved.iter().find(|cloud| cloud.id == id).unwrap();
        app.relink(id, Path::new(&cache.output_path.clone()));
        let error = app.transient_error.clone().unwrap_or_default();
        assert!(error.contains("part file could not be read"), "{error}");
        assert!(!app.scene_opens.values().any(|open| *open == id));
        // A missing file is kept as an entry too.
        std::fs::remove_file(&mask).unwrap();
        save(app, &scene, &unresolved);
        let file = open_from(&scene).unwrap();
        assert!(file
            .clouds
            .iter()
            .any(|cloud| cloud.id == id && cloud.part.is_some()));
    }

    #[test]
    fn changed_cache_does_not_open_a_part() {
        let dir = tempfile::tempdir().unwrap();
        let (_, id) = saved_part(dir.path(), false);
        let octree = dir.path().join("cloud100.octree").join("octree.bin");
        let file = std::fs::File::options().write(true).open(&octree).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000))
            .unwrap();
        drop(file);
        let mut harness = app_harness();
        let app = harness.state_mut();
        load(app, &dir.path().join("site.cirrus-scene"));
        assert!(app.scene.clouds.is_empty());
        assert!(app.octrees.is_empty());
        assert!(app.unresolved_clouds.iter().any(|cloud| cloud.id == id));
        let error = app.current_error().unwrap();
        assert!(error.contains("its cache changed"), "{error}");
    }

    #[test]
    fn save_as_copies_an_unresolved_part() {
        let dir = tempfile::tempdir().unwrap();
        let (_, id) = saved_part(dir.path(), false);
        let mut file = open_from(&dir.path().join("site.cirrus-scene")).unwrap();
        // Unresolved: its points are not in memory.
        for cloud in &mut file.clouds {
            if let Some(part) = &mut cloud.part {
                part.mask = None;
            }
        }
        let other = dir.path().join("elsewhere");
        std::fs::create_dir(&other).unwrap();
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.scene = scene_from_file(&file);
        save(app, &other.join("copy.cirrus-scene"), &file.clouds);
        assert_eq!(
            std::fs::read(part_file(&other, "copy", id)).unwrap(),
            std::fs::read(part_file(dir.path(), "site", id)).unwrap()
        );
        // Later saves copy from the new folder, not the old one.
        app.unresolved_clouds = file.clouds.clone();
        app.adopt_saved_parts(&other.join("copy.cirrus-scene"));
        let saved = app.unresolved_clouds.iter().find(|cloud| cloud.id == id);
        let saved = saved.unwrap().part.as_ref().unwrap().file.clone().unwrap();
        let expected = std::fs::canonicalize(part_file(&other, "copy", id)).unwrap();
        assert_eq!(std::fs::canonicalize(saved).unwrap(), expected);
        let copy = open_from(&other.join("copy.cirrus-scene")).unwrap();
        let part = copy.clouds.iter().find(|cloud| cloud.id == id).unwrap();
        assert_eq!(
            part.part.as_ref().unwrap().mask,
            Some(Arc::new(members(&[1, 3, 4, 6])))
        );
    }

    #[test]
    fn save_as_of_a_missing_part_file_leaves_no_stale_one() {
        let dir = tempfile::tempdir().unwrap();
        let (_, id) = saved_part(dir.path(), false);
        let mut file = open_from(&dir.path().join("site.cirrus-scene")).unwrap();
        for cloud in &mut file.clouds {
            if let Some(part) = &mut cloud.part {
                part.mask = None;
            }
        }
        std::fs::remove_file(part_file(dir.path(), "site", id)).unwrap();
        let other = dir.path().join("elsewhere");
        let stale = part_file(&other, "copy", id);
        std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
        std::fs::write(&stale, b"stale").unwrap();
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.scene = scene_from_file(&file);
        save(app, &other.join("copy.cirrus-scene"), &file.clouds);
        assert!(!stale.exists(), "a stale part file would show wrong points");
        // Nothing was written, so nothing is adopted.
        app.unresolved_clouds = file.clouds.clone();
        let before = app.unresolved_clouds.clone();
        app.adopt_saved_parts(&other.join("copy.cirrus-scene"));
        assert_eq!(
            format!("{:?}", app.unresolved_clouds),
            format!("{before:?}")
        );
    }

    #[test]
    fn relinking_one_cloud_of_a_cache_relinks_its_parts() {
        let dir = tempfile::tempdir().unwrap();
        let (_, id) = saved_part(dir.path(), false);
        let file = open_from(&dir.path().join("site.cirrus-scene")).unwrap();
        let source = file.clouds.iter().find(|c| c.id != id).unwrap().id;
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.unresolved_clouds = file.clouds;
        app.relink(source, &dir.path().join("cloud100.octree"));
        let mut opening = app.scene_opens.values().copied().collect::<Vec<_>>();
        opening.sort_unstable();
        assert_eq!(
            opening,
            [source.min(id), source.max(id)],
            "transient={:?} last={:?} queue={:?} unresolved={:?}",
            app.transient_error,
            app.last_open_error,
            app.scene_queue,
            app.unresolved_clouds
        );
    }
}
