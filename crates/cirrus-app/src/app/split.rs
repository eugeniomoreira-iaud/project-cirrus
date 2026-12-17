//! Split: the pending selection becomes a part of its cloud.
//!
//! The selection is committed as a deletion on its cloud and the same points
//! open as a part on the cloud's cache: one undo step, no file written.

use std::sync::Arc;

use cirrus_core::edits::Members;
use cirrus_render::CloudKey;

use super::parts::NewPart;
use super::CirrusApp;
use crate::classes::FIRST_DELETION_INDEX;

impl CirrusApp {
    /// Why Split cannot run now, if it cannot.
    pub(super) fn split_state(&self) -> Result<(), &'static str> {
        let Some(edit) = self.scene.selection.and_then(|id| self.scene.edits.get(id)) else {
            return Err("Select points first");
        };
        // Copied layers and the mask would miss what a running job adds.
        if !edit.layer.complete {
            return Err("Wait for running edits");
        }
        if edit.layer.members.point_count() == 0 {
            return Err("Select points first");
        }
        self.clone_reason(edit.cloud)
    }

    /// Splits the pending selection off its cloud.
    pub(super) fn split_selection(&mut self) {
        if let Err(reason) = self.split_state() {
            self.transient_error = Some(reason.to_owned());
            return;
        }
        let Some(edit) = self.scene.selection.and_then(|id| self.scene.edits.get(id)) else {
            return;
        };
        let source = self
            .scene
            .clouds
            .iter()
            .find(|c| c.persistent_cloud_id == edit.cloud);
        let (Some(source), Some(octree)) = (source, source.and_then(|c| self.octrees.get(&c.key)))
        else {
            self.transient_error = Some("That cloud is no longer open.".to_owned());
            return;
        };
        let name = self.free_name((1..).map(|n| format!("{} split {n}", source.name)));
        let layers = self.active_layers(edit.cloud);
        // A shown deletion class lets the selection hold deleted points.
        let selected = (layers.iter())
            .filter(|(spec, _)| spec.target >= FIRST_DELETION_INDEX)
            .fold(edit.layer.members.clone(), |kept, (_, deleted)| {
                kept.subtract(deleted)
            });
        if selected.point_count() == 0 {
            self.transient_error = Some("Select points first".to_owned());
            return;
        }
        // Taken before the deletion, so the part's copies do not hide its points.
        let mask = Arc::new(selected.lift(octree.mask().map(Arc::as_ref)));
        let key = source.key;
        let Some(layer) = self.commit_pending(None) else {
            return;
        };
        let target = self
            .scene
            .edits
            .get(layer)
            .map(|edit| edit.layer.spec.target);
        if let Some(entry) = target.and_then(|target| self.scene.classes.entry_mut(target)) {
            entry.name = format!("Split off — {name}");
        }
        // A new action; submit_parts keeps messages only within it.
        (self.transient_error, self.last_open_error) = (None, None);
        self.open_part(NewPart {
            source: key,
            name,
            mask: Some(mask),
            layers,
            join: Some(layer),
        });
    }

    /// Why cloud `id` cannot be split by class or range now.
    pub(super) fn split_reason(&self, id: u64) -> Result<(), &'static str> {
        if self.scene.selection.is_some() {
            return Err("Clear the selection first");
        }
        self.clone_reason(id)
    }

    /// The first of `candidates` no open, shelved or pending cloud is named;
    /// a batch leaves its earlier names out of `candidates` itself.
    pub(super) fn free_name(&self, mut candidates: impl Iterator<Item = String>) -> String {
        let shelved = self.scene.shelved.values().map(|s| &s.cloud);
        let clouds = self.scene.clouds.iter().chain(shelved).map(|c| &c.name);
        let pending = self.pending_parts.values();
        let parts = pending.chain(self.waiting_parts.iter().map(|(_, part)| part));
        let taken: Vec<&String> = clouds.chain(parts.map(|part| &part.name)).collect();
        candidates
            .find(|name| !taken.contains(&name))
            .expect("some candidate is free")
    }

    /// Moves each `(name, members)` group of cloud `source`, in its own
    /// numbering, into a part of its own: one undo step for them all.
    pub(super) fn split_groups(&mut self, source: CloudKey, groups: Vec<(String, Members)>) {
        let cloud = self.scene.clouds.iter().find(|c| c.key == source);
        let Some(id) = cloud.map(|c| c.persistent_cloud_id) else {
            self.transient_error = Some("That cloud is no longer open.".to_owned());
            return;
        };
        if let Err(reason) = self.split_reason(id) {
            self.transient_error = Some(reason.to_owned());
            return;
        }
        let Some(octree) = self.octrees.get(&source) else {
            self.transient_error = Some("That cloud is no longer open.".to_owned());
            return;
        };
        // Taken before the deletion, so the parts' copies do not hide their points.
        let layers = self.active_layers(id);
        let mut chosen: Vec<String> = Vec::new();
        let mut parts = Vec::new();
        for (base, members) in &groups {
            let candidates = std::iter::once(base.clone())
                .chain((2..).map(|n| format!("{base} {n}")))
                .filter(|name| !chosen.contains(name));
            let name = self.free_name(candidates);
            chosen.push(name.clone());
            parts.push((name, Arc::new(members.lift(octree.mask().map(Arc::as_ref)))));
        }
        let deletions = (chosen.into_iter())
            .zip(groups)
            .map(|(name, (_, members))| (name, members))
            .collect();
        let ids = self.scene.add_split_deletions(source, deletions);
        self.apply_reloads();
        // A new action; submit_parts keeps messages only within it.
        (self.transient_error, self.last_open_error) = (None, None);
        for ((name, mask), layer) in parts.into_iter().zip(ids) {
            self.open_part(NewPart {
                source,
                name,
                mask: Some(mask),
                layers: layers.clone(),
                join: Some(layer),
            });
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Arc;

    use cirrus_core::edits::{Members, SelectOp};

    use crate::app::parts::tests::{app_with_source, layer_members, members, wait, Harness};
    use crate::app::{CirrusApp, Proceed, UnsavedChoice};
    use crate::edits::LayerState;
    use crate::open_jobs::OpenRequest;

    /// Makes `indices` of node "r", which holds `points`, the pending
    /// selection on cloud `index`.
    fn select(harness: &mut Harness, index: usize, points: u32, indices: &[u32]) -> u64 {
        let app = harness.state_mut();
        let key = app.scene.clouds[index].key;
        let spec = app.scene.select(key, SelectOp::Invert, true).unwrap();
        app.scene.edits.update(spec.id, |layer| {
            let mut kept = Members::default();
            assert!(kept.insert("r", points, indices.to_vec()));
            layer.members = kept;
            layer.complete = true;
        });
        spec.id
    }

    fn split(harness: &mut Harness) {
        let app = harness.state_mut();
        assert_eq!(app.split_state(), Ok(()));
        app.split_selection();
        wait(harness);
    }

    /// Points of cloud `index` no layer deletes.
    pub(in crate::app) fn kept(app: &CirrusApp, index: usize) -> usize {
        let cloud = &app.scene.clouds[index];
        let codes = vec![0; cloud.metadata.points as usize];
        let classes = app
            .scene
            .edits
            .effective(cloud.persistent_cloud_id, "r", &codes);
        classes.iter().filter(|class| **class < 256).count()
    }

    #[test]
    fn split_writes_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let files = || std::fs::read_dir(dir.path()).unwrap().count();
        let before = files();
        select(&mut harness, 0, 8, &[2, 3]);
        split(&mut harness);
        let app = harness.state();
        assert_eq!(files(), before);
        assert!(app.export.is_none());
        let requests = app.submitted_requests.values();
        assert!(!requests
            .into_iter()
            .any(|request| matches!(request, OpenRequest::Source { .. })));
        let [source, part] = &app.scene.clouds[..] else {
            panic!("two clouds");
        };
        assert_eq!(part.name, format!("{} split 1", source.name));
        assert_eq!(part.metadata.points, 2);
        assert_eq!(
            app.octrees[&part.key].mask(),
            Some(&Arc::new(members(&[2, 3])))
        );
        let deletion = layer_members(app, 0)[1].1;
        let class = app.scene.classes.entries().find(|e| e.index == deletion);
        assert_eq!(class.unwrap().name, format!("Split off — {}", part.name));
        // The source's deletion holds none of the part's points, so it is
        // not copied, and neither is the split's own.
        assert!(layer_members(app, 1).is_empty());
        assert_eq!(app.scene.selected_clouds, [part.key]);

        let name = format!("{} split 2", source.name);
        select(&mut harness, 0, 8, &[4]);
        split(&mut harness);
        assert_eq!(harness.state().scene.clouds[2].name, name);
    }

    #[test]
    fn split_then_undo_restores_counts() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let before = kept(harness.state(), 0);
        select(&mut harness, 0, 8, &[2, 3, 4]);
        split(&mut harness);
        let app = harness.state_mut();
        assert_eq!(app.scene.history.undo_len(), 1);
        assert_eq!(kept(app, 0), before - 3);
        app.undo();
        assert_eq!(app.scene.clouds.len(), 1);
        assert_eq!(kept(app, 0), before);
        assert!(!app.scene.history.can_undo());
        app.redo();
        assert_eq!(app.scene.clouds.len(), 2);
        assert_eq!(kept(app, 0), before - 3);
        assert_eq!(app.scene.clouds[1].metadata.points, 3);
    }

    #[test]
    fn split_of_a_split_keeps_the_right_points() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        select(&mut harness, 0, 8, &[2, 3, 4, 5]);
        split(&mut harness);
        // Part points 1 and 3 are cache points 3 and 5.
        select(&mut harness, 1, 4, &[1, 3]);
        split(&mut harness);
        let app = harness.state();
        let part = &app.scene.clouds[2];
        assert_eq!(part.metadata.points, 2);
        assert_eq!(
            app.octrees[&part.key].mask(),
            Some(&Arc::new(members(&[3, 5])))
        );
        // Neither the first part's split nor an empty copy.
        assert!(layer_members(app, 2).is_empty());
        assert_eq!(kept(app, 1), 2);
    }

    #[test]
    fn split_waits_for_running_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        assert_eq!(harness.state().split_state(), Err("Select points first"));
        let selection = select(&mut harness, 0, 8, &[2, 3]);
        let app = harness.state_mut();
        app.scene.edits.update(1, |layer| layer.complete = false);
        assert_eq!(app.split_state(), Err("Wait for running edits"));
        app.scene.edits.update(1, |layer| layer.complete = true);
        app.scene
            .edits
            .update(selection, |layer| layer.complete = false);
        assert_eq!(app.split_state(), Err("Wait for running edits"));
        app.split_selection();
        assert_eq!(app.scene.clouds.len(), 1);
        assert!(app.pending_parts.is_empty());
    }

    #[test]
    fn removing_a_split_part_keeps_the_source_deletion_undo() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let deletion = select(&mut harness, 0, 8, &[2, 3]);
        split(&mut harness);
        let app = harness.state_mut();
        let part = app.scene.clouds[1].key;
        app.open_manager.close_cloud(part);
        app.drain_detach_requests();
        app.drain_detach_requests();
        assert_eq!(app.scene.clouds.len(), 1);
        app.undo();
        let state = app.scene.edits.get(deletion).unwrap().state;
        assert_eq!(state, LayerState::Undone);
        app.redo();
        assert_eq!(app.scene.clouds.len(), 1);
        let state = app.scene.edits.get(deletion).unwrap().state;
        assert_eq!(state, LayerState::Active);
    }

    #[test]
    fn an_empty_selection_does_not_split() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let selection = select(&mut harness, 0, 8, &[2]);
        let app = harness.state_mut();
        (app.scene.edits).update(selection, |layer| layer.members = Members::default());
        assert_eq!(app.split_state(), Err("Select points first"));
    }

    #[test]
    fn a_split_leaves_deleted_points_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        // The source's deletion of points 1 and 6 is shown.
        let app = harness.state_mut();
        let target = app.scene.edits.get(1).unwrap().layer.spec.target;
        app.scene.classes.entry_mut(target).unwrap().visible = true;
        select(&mut harness, 0, 8, &[1, 2]);
        split(&mut harness);
        let app = harness.state();
        let part = &app.scene.clouds[1];
        assert_eq!(part.metadata.points, 1);
        assert_eq!(
            app.octrees[&part.key].mask(),
            Some(&Arc::new(members(&[2])))
        );
    }

    #[test]
    fn a_failed_split_says_the_points_stay_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        // Node "r" holds 8 points, not 9: the part's mask does not fit.
        let deletion = select(&mut harness, 0, 9, &[2]);
        harness.state_mut().split_selection();
        let start = std::time::Instant::now();
        while !harness.state().pending_parts.is_empty() {
            assert!(start.elapsed().as_secs() < 300, "part job did not end");
            std::thread::sleep(std::time::Duration::from_millis(10));
            harness.state_mut().poll_open_jobs();
        }
        let app = harness.state();
        assert_eq!(app.scene.clouds.len(), 1);
        let error = app.current_error().unwrap();
        assert!(error.starts_with("Split failed: "), "{error}");
        assert!(error.ends_with(". The points stay deleted; Ctrl+Z restores them."));
        let state = app.scene.edits.get(deletion).unwrap().state;
        assert_eq!(state, LayerState::Active);
    }

    #[test]
    fn a_new_part_asks_to_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let app = harness.state_mut();
        app.scene.saved_revision = app.scene.revision;
        app.clone_selected();
        wait(&mut harness);
        let app = harness.state();
        assert_eq!(app.scene.clouds.len(), 2);
        let step = crate::app::unsaved_step(app.scene.is_dirty(), None);
        assert_eq!(step, crate::app::UnsavedStep::Ask);
    }

    /// Splits cloud 0 into one part per group of node "r" (8 points).
    fn split_into(harness: &mut Harness, groups: &[(&str, &[u32])]) {
        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        let groups = (groups.iter())
            .map(|(name, indices)| ((*name).to_owned(), members(indices)))
            .collect();
        app.split_groups(key, groups);
    }

    /// Kept points over every open cloud.
    pub(in crate::app) fn total(app: &CirrusApp) -> usize {
        (0..app.scene.clouds.len()).map(|i| kept(app, i)).sum()
    }

    /// Polls until no part waits or opens, errors allowed.
    fn settle(harness: &mut Harness) {
        let start = std::time::Instant::now();
        while !harness.state().pending_parts.is_empty() || !harness.state().waiting_parts.is_empty()
        {
            assert!(start.elapsed().as_secs() < 300, "parts did not open");
            std::thread::sleep(std::time::Duration::from_millis(10));
            harness.state_mut().poll_open_jobs();
        }
    }

    #[test]
    fn two_parts_are_one_undo_step() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let before = kept(harness.state(), 0);
        split_into(&mut harness, &[("A", &[2, 3]), ("B", &[4])]);
        wait(&mut harness);
        let app = harness.state_mut();
        assert_eq!(app.scene.history.undo_len(), 1);
        let split = |app: &CirrusApp| {
            assert_eq!(app.scene.clouds.len(), 3);
            assert_eq!(kept(app, 0), before - 3);
            assert_eq!(total(app), before);
        };
        let whole = |app: &CirrusApp| {
            assert_eq!(app.scene.clouds.len(), 1);
            assert_eq!(kept(app, 0), before);
            assert!(!app.scene.history.can_undo());
        };
        split(app);
        app.undo();
        whole(app);
        app.redo();
        split(app);
        app.undo();
        whole(app);
    }

    #[test]
    fn two_classes_of_one_name_get_two_names() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        split_into(
            &mut harness,
            &[("A", &[2]), ("A", &[3]), ("cloud 100", &[4])],
        );
        wait(&mut harness);
        let app = harness.state();
        let mut names: Vec<_> = (app.scene.clouds[1..].iter())
            .map(|c| c.name.clone())
            .collect();
        names.sort();
        assert_eq!(names, ["A", "A 2", "cloud 100 2"]);
        for name in names {
            let class = format!("Split off — {name}");
            assert!(app.scene.classes.entries().any(|e| e.name == class));
        }
    }

    #[test]
    fn groups_of_a_part_map_to_cache_numbering() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        select(&mut harness, 0, 8, &[2, 3, 4, 5]);
        split(&mut harness);
        // Part points 1 and 3 are cache points 3 and 5.
        let app = harness.state_mut();
        let part = app.scene.clouds[1].key;
        let mut group = Members::default();
        assert!(group.insert("r", 4, vec![1, 3]));
        app.split_groups(part, vec![("P".to_owned(), group)]);
        wait(&mut harness);
        let app = harness.state();
        let new = &app.scene.clouds[2];
        assert_eq!(
            app.octrees[&new.key].mask(),
            Some(&Arc::new(members(&[3, 5])))
        );
        assert_eq!(kept(app, 1), 2);
        assert_eq!(kept(app, 2), 2);
    }

    #[test]
    fn split_groups_refuses_a_pending_selection() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        select(&mut harness, 0, 8, &[2]);
        split_into(&mut harness, &[("A", &[3])]);
        let app = harness.state();
        let error = app.transient_error.as_deref();
        assert_eq!(error, Some("Clear the selection first"));
        assert!(app.pending_parts.is_empty() && app.waiting_parts.is_empty());
        assert_eq!(app.scene.edits.layers().len(), 2);
        assert_eq!(app.scene.history.undo_len(), 0);
    }

    #[test]
    fn split_groups_waits_for_running_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        harness
            .state_mut()
            .scene
            .edits
            .update(1, |layer| layer.complete = false);
        split_into(&mut harness, &[("A", &[3])]);
        let app = harness.state();
        let error = app.transient_error.as_deref();
        assert_eq!(error, Some("Wait for running edits"));
        assert!(app.pending_parts.is_empty() && app.waiting_parts.is_empty());
        assert_eq!(app.scene.edits.layers().len(), 1);
        assert_eq!(app.scene.history.undo_len(), 0);
    }

    #[test]
    fn one_failed_part_keeps_the_others_and_one_ctrl_z_restores_all() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let before = kept(harness.state(), 0);
        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        // Node "r" holds 8 points, not 9: this part's mask does not fit.
        let mut bad = Members::default();
        assert!(bad.insert("r", 9, vec![5]));
        let groups = vec![
            ("A".to_owned(), members(&[2])),
            ("bad".to_owned(), bad),
            ("C".to_owned(), members(&[3])),
        ];
        app.split_groups(key, groups);
        settle(&mut harness);
        let app = harness.state_mut();
        assert_eq!(app.scene.clouds.len(), 3);
        let error = app.current_error().unwrap();
        assert!(error.starts_with("Split failed: "), "{error}");
        app.undo();
        app.drain_detach_requests();
        assert_eq!(app.scene.clouds.len(), 1);
        assert_eq!(kept(app, 0), before);
        assert!(!app.scene.history.can_undo());
    }

    #[test]
    fn more_parts_than_the_open_queue_all_arrive() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let before = kept(harness.state(), 0);
        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        // Twice the queue's 32, so some must wait however fast the worker is.
        let groups = (0..64)
            .map(|n| (format!("P{n}"), members(&[[0, 2, 3, 4, 5, 7][n % 6]])))
            .collect();
        app.split_groups(key, groups);
        assert!(!app.waiting_parts.is_empty());
        wait(&mut harness);
        let app = harness.state_mut();
        assert!(app.waiting_parts.is_empty());
        assert_eq!(app.scene.clouds.len(), 65);
        assert_eq!(app.scene.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.scene.clouds.len(), 1);
        assert_eq!(kept(app, 0), before);
    }

    #[test]
    fn saving_waits_for_the_split_to_finish() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        split_into(&mut harness, &[("A", &[2])]);
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        assert!(!app.pending_parts.is_empty() || !app.waiting_parts.is_empty());
        app.scene_path = Some(dir.path().join("scene.cirrus"));
        // The save the unsaved-changes prompt offers neither saves nor closes.
        app.proceed(&ctx, Proceed::Close, Some(UnsavedChoice::Save));
        let error = app.transient_error.as_deref();
        assert_eq!(error, Some("Wait for the split to finish"));
        assert!(app.scene_save.is_none() && app.after_save.is_none());
        assert!(app.shutdown.is_none());
    }

    #[test]
    fn a_stopped_open_worker_fails_the_parts() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        harness.state_mut().open_manager.shutdown();
        split_into(&mut harness, &[("A", &[2])]);
        let app = harness.state();
        assert!(app.waiting_parts.is_empty() && app.pending_parts.is_empty());
        let error = app.current_error().unwrap();
        assert!(error.starts_with("Split failed: "), "{error}");
    }

    #[test]
    fn a_failed_part_keeps_its_message_while_others_are_submitted() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        // Node "r" holds 8 points, not 9: the first part fails while the
        // rest still wait for room in the open queue.
        let mut bad = Members::default();
        assert!(bad.insert("r", 9, vec![5]));
        let groups = std::iter::once(("bad".to_owned(), bad))
            .chain((0..63).map(|n| (format!("P{n}"), members(&[[0, 2, 3, 4, 5, 7][n % 6]]))))
            .collect();
        app.split_groups(key, groups);
        settle(&mut harness);
        let error = harness.state().current_error().unwrap_or_default();
        assert!(error.starts_with("Split failed: "), "{error}");
    }

    /// Undo before the parts arrive, then redo before or after they do: every
    /// point ends in the source or in a part, for Split and for groups.
    #[test]
    fn undo_then_redo_while_opening_loses_no_point() {
        for redo_first in [false, true] {
            for groups in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let mut harness = app_with_source(dir.path());
                let before = kept(harness.state(), 0);
                if groups {
                    split_into(&mut harness, &[("A", &[2, 3]), ("B", &[4])]);
                } else {
                    select(&mut harness, 0, 8, &[2, 3, 4]);
                    harness.state_mut().split_selection();
                }
                let parts = if groups { 2 } else { 1 };
                let app = harness.state_mut();
                app.undo();
                if redo_first {
                    app.redo();
                }
                wait(&mut harness);
                let app = harness.state_mut();
                app.drain_detach_requests();
                if !redo_first {
                    assert_eq!(app.scene.clouds.len(), 1);
                    assert_eq!(app.scene.shelved.len(), parts);
                    assert_eq!(kept(app, 0), before);
                    app.redo();
                }
                let case = (redo_first, groups);
                assert_eq!(app.scene.clouds.len(), 1 + parts, "{case:?}");
                assert_eq!(kept(app, 0), before - 3, "{case:?}");
                assert_eq!(total(app), before, "{case:?}");
                app.undo();
                assert_eq!(app.scene.clouds.len(), 1, "{case:?}");
                assert_eq!(kept(app, 0), before, "{case:?}");
            }
        }
    }

    /// Times a split of half of one million points; run with `--ignored
    /// --nocapture` to see the seconds.
    #[test]
    #[ignore = "slow: converts one million points"]
    fn split_of_a_million_points_is_timed() {
        let dir = tempfile::tempdir().unwrap();
        let points: Vec<[f64; 3]> = (0..1_000_000u32)
            .map(|i| [f64::from(i % 1000), f64::from(i / 1000), f64::from(i % 7)])
            .collect();
        let (mut cloud, octree) = crate::test_support::lattice_cloud(dir.path(), 1, &points);
        cloud.output_path = dir.path().join("cloud1.octree");
        let mut selection = Members::default();
        octree.traverse(|node| {
            let indices = (0..node.num_points).step_by(2).collect();
            assert!(selection.insert(&octree.node_name(node.id), node.num_points, indices));
            cirrus_core::Descend::Yes
        });
        let mut harness = crate::app::tests::app_harness();
        let app = harness.state_mut();
        let key = cloud.key;
        app.octrees.insert(key, octree);
        app.scene.add_cloud(cloud).unwrap();
        let spec = app.scene.select(key, SelectOp::Invert, true).unwrap();
        let wanted = selection.point_count();
        app.scene.edits.update(spec.id, |layer| {
            layer.members = selection;
            layer.complete = true;
        });
        let start = std::time::Instant::now();
        split(&mut harness);
        let seconds = start.elapsed().as_secs_f64();
        eprintln!("split of {wanted} of 1000000 points: {seconds:.3} s");
        assert_eq!(harness.state().scene.clouds[1].metadata.points, wanted);
    }
}
