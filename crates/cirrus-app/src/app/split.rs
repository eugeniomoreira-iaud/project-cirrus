//! Split: the pending selection becomes a cloud of its own.
//!
//! The selection is committed as a deletion on its cloud (one undo step),
//! its points are written to a LAS file next to the cloud's source through
//! the export job, and that file is converted and opened as a new cloud.

use std::path::{Path, PathBuf};

use cirrus_core::export::ExportOptions;
use eframe::egui;

use super::{CirrusApp, JobStatus, EXPORT_JOB};
use crate::export::{ExportJob, ExportRequest};

/// `{name} split {n}.las` in `folder`, with the first `n` not taken.
pub(crate) fn split_path(folder: &Path, name: &str) -> PathBuf {
    (1..)
        .map(|n| folder.join(format!("{name} split {n}.las")))
        .find(|path| !path.exists())
        .expect("some number is free")
}

impl CirrusApp {
    /// Why Split cannot run now, if it cannot.
    pub(super) fn split_state(&self) -> Result<(), &'static str> {
        if self.scene.selection.is_none() {
            Err("Select points first")
        } else if self.export.is_some() {
            Err("Wait for the running export or split")
        } else {
            Ok(())
        }
    }

    /// Splits the pending selection off its cloud.
    pub(super) fn split_selection(&mut self, ctx: &egui::Context) {
        if let Err(reason) = self.split_state() {
            self.transient_error = Some(reason.to_owned());
            return;
        }
        let Some(cloud) = self.scene.selected() else {
            return;
        };
        let (id, name, rgb) = (
            cloud.persistent_cloud_id,
            cloud.name.clone(),
            crate::scene::color_availability(&cloud.metadata.attributes).rgb,
        );
        let folder = cloud
            .original_input
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let path = split_path(&folder, &name);
        let Some(layer) = self.commit_pending(None) else {
            return;
        };
        let Some(target) = self
            .scene
            .edits
            .get(layer)
            .map(|edit| edit.layer.spec.target)
        else {
            return;
        };
        let file = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if let Some(entry) = self.scene.classes.entry_mut(target) {
            entry.name = format!("Split off — {file}");
        }
        let request = ExportRequest {
            sources: self.export_sources(Some(&[id])),
            files: vec![path.clone()],
            options: ExportOptions {
                classes: vec![target],
                rgb,
                laz: false,
                fields: Vec::new(),
            },
            skipped: Vec::new(),
            report: false,
            classes: self.scene.classes.clone(),
        };
        let repaint = ctx.clone();
        match ExportJob::start(request, self.scene.edits.clone(), move || {
            repaint.request_repaint()
        }) {
            Ok(job) => {
                self.export = Some(job);
                self.split_open = Some(path);
                self.jobs.insert(
                    EXPORT_JOB,
                    JobStatus {
                        name: format!("Split {file}"),
                        fraction: None,
                        message: "Writing the split points".to_owned(),
                    },
                );
            }
            Err(error) => {
                self.transient_error = Some(format!(
                    "Split failed: {error}. The points stay deleted; Ctrl+Z restores them."
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use cirrus_core::edits::SelectOp;
    use las::Reader;

    use super::split_path;
    use crate::app::tests::app_harness;
    use crate::open_jobs::OpenRequest;

    #[test]
    fn split_writes_the_selection_opens_it_and_deletes_it_here() {
        let mut harness = app_harness();
        let folder = tempfile::tempdir().unwrap();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        let key = app.scene.clouds[0].key;
        app.scene.clouds[0].original_input = folder.path().join("nave.las");
        app.scene.clouds[0].name = "nave".to_owned();
        let tree = folder.path().join("nave.octree");
        // Root r at x 0.1, r0 at 0.2, r1 at 0.3.
        crate::test_support::write_test_tree(&tree, None, 2);
        app.octrees.insert(
            key,
            std::sync::Arc::new(cirrus_core::Octree::open(&tree).unwrap()),
        );
        app.scene.selected_clouds = vec![key];
        let spec = app.scene.select(key, SelectOp::Invert, true).unwrap();
        app.scene.edits.update(spec.id, |layer| {
            layer.members.insert("r0", 1, vec![0]);
            layer.complete = true;
        });
        assert!(app.split_state().is_ok());
        app.split_selection(&ctx);
        let deadline = Instant::now() + Duration::from_secs(300);
        while app.export.is_some() {
            assert!(Instant::now() < deadline, "split never ended");
            app.poll_export();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(app.transient_error, None);
        let path = folder.path().join("nave split 1.las");
        let points = Reader::from_path(&path)
            .unwrap()
            .read_all()
            .unwrap()
            .x()
            .collect::<Vec<_>>();
        assert_eq!(points.len(), 1);
        // r0's point, written in world coordinates.
        let cloud = &app.scene.clouds[0];
        let world = cloud.view.transform.local_to_world(
            glam::DVec3::new(0.2, 0.5, 0.5),
            glam::DVec3::from_array(cloud.metadata.offset),
        );
        assert!((points[0] - world.x).abs() < 1e-6, "{points:?} {world}");
        assert!(app
            .submitted_requests
            .values()
            .any(|request| matches!(request, OpenRequest::Source { input, .. } if *input == path)));
        let id = app.scene.clouds[0].persistent_cloud_id;
        assert!(app.scene.edits.effective(id, "r0", &[0])[0] >= 256);
        assert_eq!(app.scene.selection, None);
    }

    #[test]
    fn split_path_never_takes_an_existing_file() {
        let folder = tempfile::tempdir().unwrap();
        let first = split_path(folder.path(), "nave");
        assert_eq!(first.file_name().unwrap(), "nave split 1.las");
        std::fs::write(&first, b"").unwrap();
        assert_eq!(
            split_path(folder.path(), "nave").file_name().unwrap(),
            "nave split 2.las"
        );
    }
}
