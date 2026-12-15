//! Section output: the section job that extracts slabs and fits their lines.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use eframe::egui;

use crate::open_jobs::FileJob;
use crate::section_job::{run, slab_clouds, SectionWork};

use super::{CirrusApp, JobStatus, SECTION_JOB};

impl CirrusApp {
    /// Err with the hover copy when no job may start.
    pub(super) fn section_job_state(&self) -> Result<(), &'static str> {
        let shown: Vec<_> = self
            .scene
            .clouds
            .iter()
            .filter(|cloud| self.scene.shown(cloud) && self.octrees.contains_key(&cloud.key))
            .collect();
        if shown.is_empty() {
            return Err("Open a cloud first");
        }
        if self.section_job.is_some() {
            return Err("A section job is running");
        }
        if shown.iter().any(|cloud| {
            !self
                .scene
                .edits
                .incomplete(cloud.persistent_cloud_id)
                .is_empty()
        }) {
            return Err("Wait for edits to finish");
        }
        Ok(())
    }

    /// Extracts section `id` and fits lines to it in the background.
    pub(super) fn start_fit_lines(&mut self, ctx: &egui::Context, id: u64) {
        if self.section_job_state().is_err() {
            return;
        }
        let Some(section) = self.scene.sections.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        let name = format!("{} · extracting", section.name);
        let (clouds, names) = slab_clouds(&self.scene, &self.octrees, &section);
        let work = vec![SectionWork {
            section,
            clouds,
            names,
            fit: true,
        }];
        let cancel = Arc::new(AtomicBool::new(false));
        let token = cancel.clone();
        let repaint = ctx.clone();
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || Ok(run(work, &token)),
        ) {
            Ok(job) => {
                self.section_job = Some((job, cancel));
                self.jobs.insert(
                    SECTION_JOB,
                    JobStatus {
                        name,
                        fraction: None,
                        message: "Extracting".to_owned(),
                    },
                );
                self.transient_error = None;
            }
            Err(error) => self.transient_error = Some(format!("Section job failed: {error}")),
        }
    }

    /// Stores a finished section job's counts and lines on the sections that still exist.
    pub(super) fn poll_section_job(&mut self) {
        let Some(result) = self.section_job.as_mut().and_then(|(job, _)| job.poll()) else {
            return;
        };
        self.section_job = None;
        self.jobs.remove(&SECTION_JOB);
        let outcomes = match result {
            Ok(Ok(outcomes)) => outcomes,
            Ok(Err(cirrus_core::Error::Cancelled)) => {
                self.edit_tool.message = Some("Section job cancelled.".to_owned());
                return;
            }
            Ok(Err(error)) => {
                self.transient_error = Some(format!("Section job failed: {error}"));
                return;
            }
            Err(error) => {
                self.transient_error = Some(format!("Section job failed: {error}"));
                return;
            }
        };
        for outcome in outcomes {
            // A section removed while the job ran stays removed.
            let Some(section) = self.scene.sections.iter().find(|s| s.id == outcome.id) else {
                continue;
            };
            let mut section = section.clone();
            section.points = Some(outcome.points);
            if let Some(lines) = outcome.lines {
                self.edit_tool.message = Some(match lines.len() {
                    0 => format!("No lines found on {}.", section.name),
                    n => format!("Fitted {n} lines on {}.", section.name),
                });
                section.lines = lines;
            }
            self.scene.update_section(section);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::tests::app_harness;
    use crate::app::{CirrusApp, SECTION_JOB};
    use crate::section::Section;
    use crate::test_support::{lattice_cloud, room_slice};
    use egui_kittest::kittest::Queryable;
    use glam::DVec3;

    /// The lattice room as the only cloud, with an applied horizontal section at 1 m.
    fn room_harness(dir: &std::path::Path) -> egui_kittest::Harness<'static, CirrusApp> {
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.clouds.clear();
        let (cloud, octree) = lattice_cloud(dir, 1, &room_slice());
        app.octrees.insert(cloud.key, octree);
        app.scene.add_cloud(cloud).unwrap();
        let section = Section::horizontal(DVec3::new(2.0, 1.5, 1.0), 0.2);
        app.scene.add_sections(vec![section], true);
        harness.run();
        harness
    }

    fn finish(harness: &mut egui_kittest::Harness<'static, CirrusApp>) {
        let start = std::time::Instant::now();
        while harness.state().jobs.contains_key(&SECTION_JOB) {
            assert!(start.elapsed().as_secs() < 30, "section job did not finish");
            std::thread::sleep(std::time::Duration::from_millis(10));
            harness.run();
        }
    }

    #[test]
    fn fit_lines_from_the_inspector_stores_lines() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        harness.get_by_label("Fit lines").click();
        harness.run();
        assert!(harness.state().jobs.contains_key(&SECTION_JOB));
        finish(&mut harness);
        let app = harness.state();
        let total: u64 = app.octrees.values().map(|o| o.metadata().points).sum();
        let section = &app.scene.sections[0];
        assert_eq!(section.lines.len(), 5);
        assert_eq!(section.points, Some(total));
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Fitted 5 lines on Section 1.")
        );
        let row = super::super::results_panel::ResultRow::Section(section.id);
        let (_, metric) = super::super::results_panel::row_text(&app.scene, row).unwrap();
        assert_eq!(metric, format!("{} pts", crate::app::format_count(total)));
    }

    #[test]
    fn removing_a_section_mid_job_drops_its_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        let id = app.scene.sections[0].id;
        app.start_fit_lines(&ctx, id);
        assert!(app.jobs.contains_key(&SECTION_JOB));
        app.scene.remove_section(id);
        finish(&mut harness);
        assert!(harness.state().scene.sections.is_empty());
    }

    #[test]
    fn fit_lines_waits_for_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let app = harness.state_mut();
        assert_eq!(app.section_job_state(), Ok(()));
        let cloud = app.scene.clouds[0].persistent_cloud_id;
        let spec = cirrus_core::edits::LayerSpec {
            id: 1,
            ops: Vec::new(),
            target: 2,
            visible: Vec::new(),
            clip: None,
            scene_clip: None,
        };
        // An applied layer whose selection job has not finished.
        app.scene.edits.push(cloud, spec);
        app.scene
            .edits
            .set_state(1, crate::edits::LayerState::Active);
        assert_eq!(app.section_job_state(), Err("Wait for edits to finish"));
    }
}
