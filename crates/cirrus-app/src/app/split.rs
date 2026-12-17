//! Split: the pending selection becomes a part of its cloud.
//!
//! The selection is committed as a deletion on its cloud and the same points
//! open as a part on the cloud's cache: one undo step, no file written.

use std::sync::Arc;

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
        let taken = |name: &str| {
            (self
                .scene
                .clouds
                .iter()
                .chain(self.scene.shelved.values().map(|s| &s.cloud)))
            .any(|cloud| cloud.name == name)
                || self.pending_parts.values().any(|part| part.name == name)
        };
        let name = (1..)
            .map(|n| format!("{} split {n}", source.name))
            .find(|name| !taken(name))
            .expect("some number is free");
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
        self.open_part(NewPart {
            source: key,
            name,
            mask: Some(mask),
            layers,
            join: Some(layer),
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cirrus_core::edits::{Members, SelectOp};

    use crate::app::parts::tests::{app_with_source, layer_members, members, wait, Harness};
    use crate::app::CirrusApp;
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
    fn kept(app: &CirrusApp, index: usize) -> usize {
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
