//! Analyse → Flatness and verticality: the job and the Inspector section.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;
use nebula_core::CancelToken;

use super::results_panel::ResultRow;
use super::{format_count, JobStatus, NebulaApp, FLAT_JOB};
use crate::c2c_job::C2cSide;
use crate::flatness_job::{self, FlatParams, FlatSummary, FlatWork};
use crate::open_jobs::FileJob;
use crate::registration::mm;
use crate::theme;

pub(super) struct FlatRun {
    pub job: FileJob<nebula_core::Result<FlatSummary>>,
    pub cancel: CancelToken,
    pub done: Arc<AtomicU64>,
    pub work: Arc<FlatWork>,
    pub created: i64,
    /// Run that a straightedge change replaces on success.
    pub replaces: Option<u64>,
}

impl NebulaApp {
    /// The pending selection's cloud, or the disabled hover; never copies members.
    pub(super) fn flat_reason(&self) -> Result<u64, &'static str> {
        if self.flat_run.is_some() {
            return Err("A plane fit is running");
        }
        let selection = self.scene.selection;
        let Some((cloud, _)) = selection.and_then(|id| self.scene.edits.spec(id)) else {
            return Err("Select points first");
        };
        let complete = selection
            .and_then(|id| self.scene.edits.count(id))
            .is_some_and(|(_, complete)| complete);
        if !complete {
            return Err("Wait for the selection to finish");
        }
        Ok(cloud)
    }

    /// The pending selection's work, or the disabled hover.
    pub(super) fn flat_work(&self) -> Result<FlatWork, String> {
        let id = self.flat_reason().map_err(str::to_owned)?;
        let gone = || "Select points first".to_owned();
        let cloud = self
            .scene
            .clouds
            .iter()
            .find(|cloud| cloud.persistent_cloud_id == id)
            .ok_or_else(gone)?;
        let octree = self.octrees.get(&cloud.key).ok_or_else(gone)?.clone();
        let edit = self
            .scene
            .selection
            .and_then(|id| self.scene.edits.get(id))
            .ok_or_else(gone)?;
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let dir = std::env::temp_dir().join("nebula-fields");
        Ok(FlatWork {
            params: FlatParams {
                cloud: id,
                straightedge: self.flat_straightedge,
                eye: self.scene.camera.origin().to_array(),
            },
            cloud: C2cSide::of(cloud, octree),
            keep: Arc::new(edit.layer.members),
            path: flatness_job::field_path(&dir, ms),
            georeferenced: self.scene.georeference.is_some(),
        })
    }

    pub(super) fn start_flat(
        &mut self,
        ctx: &egui::Context,
        work: FlatWork,
        replaces: Option<u64>,
    ) {
        if let Some(dir) = work.path.parent() {
            if let Err(error) = std::fs::create_dir_all(dir) {
                self.transient_error = Some(format!("Plane fit failed: {error}"));
                return;
            }
        }
        let name = format!("Plane fit · {}", work.cloud.name);
        let total = work.total();
        let work = Arc::new(work);
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicU64::new(0));
        let (job_work, token, counter) = (work.clone(), cancel.clone(), done.clone());
        let repaint = ctx.clone();
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || Ok(flatness_job::run(&job_work, &token, &counter)),
        ) {
            Ok(job) => {
                self.jobs.insert(
                    FLAT_JOB,
                    JobStatus {
                        name,
                        fraction: Some(0.0),
                        message: format!("0 of {} points", format_count(total)),
                    },
                );
                self.flat_run = Some(FlatRun {
                    job,
                    cancel,
                    done,
                    work,
                    created: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64),
                    replaces,
                });
                self.transient_error = None;
            }
            Err(error) => self.transient_error = Some(format!("Plane fit failed: {error}")),
        }
    }

    /// On Ok: add_run, remove `replaces`, select the run row, status line.
    pub(super) fn poll_flat_job(&mut self) {
        let Some(run) = self.flat_run.as_mut() else {
            return;
        };
        let Some(result) = run.job.poll() else {
            let (done, total) = (run.done.load(Ordering::Relaxed), run.work.total());
            let cancelling = run.cancel.load(Ordering::Relaxed);
            if let Some(status) = self.jobs.get_mut(&FLAT_JOB) {
                status.fraction = Some(done as f32 / total.max(1) as f32);
                if !cancelling {
                    status.message =
                        format!("{} of {} points", format_count(done), format_count(total));
                }
            }
            return;
        };
        let run = self.flat_run.take().expect("polled above");
        self.jobs.remove(&FLAT_JOB);
        let summary = match result {
            Ok(Ok(summary)) => summary,
            Ok(Err(nebula_core::Error::Cancelled)) => {
                self.edit_tool.message = Some("Plane fit cancelled.".to_owned());
                return;
            }
            Ok(Err(error)) => {
                self.transient_error = Some(format!("Plane fit failed: {error}"));
                return;
            }
            Err(error) => {
                self.transient_error = Some(format!("Plane fit failed: {error}"));
                return;
            }
        };
        let (record, field) = flatness_job::records(&run.work, &summary, run.created);
        let id = self.scene.add_run(record, vec![field]);
        if let Some(old) = run.replaces {
            self.scene.replace_run(id, old);
        }
        self.results_selected = vec![ResultRow::Analysis(id)];
        let f = &summary.flatness;
        self.edit_tool.message = Some(format!(
            "Plane fit done: RMS {} mm, tilt {:.2}° from {}.",
            mm(f.rms),
            f.tilt.to_degrees(),
            if f.wall { "vertical" } else { "level" }
        ));
    }

    /// Shown while the selected Results row is a Flatness run.
    pub(super) fn plane_fit_section(&mut self, ui: &mut egui::Ui) {
        let [ResultRow::Analysis(id)] = self.results_selected[..] else {
            return;
        };
        let analysis = &self.scene.analysis;
        let Some(run) = analysis.runs.iter().find(|r| r.id == id) else {
            return;
        };
        if run.kind != flatness_job::KIND {
            return;
        }
        let (Ok(summary), Ok(params)) = (
            serde_json::from_value::<FlatSummary>(run.summary.clone()),
            serde_json::from_value::<FlatParams>(run.params.clone()),
        ) else {
            return;
        };
        let field = analysis.fields.iter().find(|f| f.run == id);
        let (field, note) = (field.map(|f| f.id), field.and_then(|f| f.note.clone()));
        ui.label(theme::label_caps(&format!(
            "Plane fit · {} points",
            format_count(summary.flatness.points)
        )));
        for line in flatness_job::lines(&summary) {
            ui.label(line);
        }
        let reason = self.flat_reason();
        ui.horizontal(|ui| {
            ui.label("Straightedge");
            let mut length = self.flat_straightedge;
            let mut response = ui.add(
                egui::DragValue::new(&mut length)
                    .range(0.1..=100.0)
                    .speed(0.01)
                    .suffix(" m"),
            );
            if let Err(reason) = &reason {
                response = response.on_hover_text(*reason);
            }
            self.flat_straightedge = length;
            let commit = response.drag_stopped() || response.lost_focus();
            if commit && length != params.straightedge && reason == Ok(params.cloud) {
                match self.flat_work() {
                    Ok(mut work) => {
                        // The side stays as first commanded; a changed selection adds a run.
                        work.params.eye = params.eye;
                        let same = work.keep.point_count() == summary.flatness.points;
                        self.start_flat(ui.ctx(), work, same.then_some(id));
                    }
                    Err(reason) => self.transient_error = Some(reason),
                }
            }
        });
        if let Some(note) = note {
            ui.label(egui::RichText::new(note).small().color(theme::INK_3));
        }
        if ui.button("Colour by deviation").clicked() {
            if let Some(Err(error)) = field.map(|field| self.scene.show_field(field)) {
                self.transient_error = Some(error);
            }
        }
        if ui.button("Export report…").clicked() {
            self.start_picker(ui.ctx(), super::DialogKind::AnalysisReport { id });
        }
        ui.separator();
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use egui_kittest::kittest::Queryable;
    use nebula_core::edits::Members;
    use nebula_core::field::field_nodes;

    use super::*;
    use crate::app::tests::app_harness;
    use crate::test_support::lattice_cloud;

    type Harness = egui_kittest::Harness<'static, NebulaApp>;

    /// Cloud 1, a lattice on `z = 0.01 x`, open in the app; the work keeps all of `"r"`.
    fn floor(dir: &Path) -> (Harness, FlatWork) {
        let mut lattice = Vec::new();
        for i in 0..40 {
            for j in 0..40 {
                let (x, y) = (i as f64 * 0.05, j as f64 * 0.05);
                lattice.push([x, y, 0.01 * x]);
            }
        }
        let (cloud, octree) = lattice_cloud(dir, 1, &lattice);
        let n = field_nodes(&octree)
            .unwrap()
            .into_iter()
            .find(|(name, _)| name == "r")
            .unwrap()
            .1;
        let mut keep = Members::default();
        keep.insert("r", n, (0..n).collect());
        let work = FlatWork {
            params: FlatParams {
                cloud: 1,
                straightedge: 2.0,
                eye: [0.0, 0.0, 10.0],
            },
            cloud: C2cSide::of(&cloud, octree.clone()),
            keep: Arc::new(keep),
            path: dir.join("flat-1.field"),
            georeferenced: false,
        };
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.clouds.clear();
        app.octrees.insert(cloud.key, octree);
        app.scene.add_cloud(cloud).unwrap();
        harness.run();
        (harness, work)
    }

    fn finish(harness: &mut Harness) {
        let start = Instant::now();
        while harness.state().flat_run.is_some() {
            assert!(start.elapsed().as_secs() < 300, "plane fit did not finish");
            std::thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        harness.run();
    }

    #[test]
    fn flat_work_reasons() {
        let dir = tempfile::tempdir().unwrap();
        let (harness, _) = floor(dir.path());
        assert_eq!(
            harness.state().flat_work().err().as_deref(),
            Some("Select points first")
        );
    }

    #[test]
    fn command_disabled_without_selection() {
        let dir = tempfile::tempdir().unwrap();
        let (harness, _) = floor(dir.path());
        assert_eq!(
            harness
                .state()
                .command_state(crate::commands::Command::FlatnessVerticality),
            Err("Select points first")
        );
    }

    #[test]
    fn report_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let (mut harness, work) = floor(dir.path());
        let ctx = harness.ctx.clone();
        harness.state_mut().start_flat(&ctx, work, None);
        finish(&mut harness);
        let id = harness.state().scene.analysis.runs[0].id;
        let out = dir.path().join("report");
        std::fs::create_dir_all(&out).unwrap();
        harness.state_mut().save_analysis_report(id, &out);
        assert!(out.join("fit.csv").exists());
    }

    #[test]
    fn job_adds_a_run_and_selects_it() {
        let dir = tempfile::tempdir().unwrap();
        let (mut harness, work) = floor(dir.path());
        let ctx = harness.ctx.clone();
        harness.state_mut().start_flat(&ctx, work, None);
        finish(&mut harness);
        let app = harness.state();
        let runs = &app.scene.analysis.runs;
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].kind, "Flatness");
        assert_eq!(app.results_selected, [ResultRow::Analysis(runs[0].id)]);
        let message = app.edit_tool.message.clone().unwrap();
        assert!(
            message.starts_with("Plane fit done: RMS 0.0 mm, tilt 0.57° from level"),
            "{message}"
        );
        assert!(!app.jobs.contains_key(&FLAT_JOB));
        harness.get_by_label_contains("PLANE FIT · ");
        harness.get_by_label("Floor · tilt 0.57° from level");
        harness.get_by_label("Colour by deviation").click();
        harness.run();
        let analysis = &harness.state().scene.analysis;
        assert_eq!(analysis.shown[&1].field, analysis.fields[0].id);
    }

    #[test]
    fn cancelled_job_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (mut harness, work) = floor(dir.path());
        let job = FileJob::spawn(|| {}, || Ok(Err(nebula_core::Error::Cancelled))).unwrap();
        let app = harness.state_mut();
        app.flat_run = Some(FlatRun {
            job,
            cancel: Arc::new(AtomicBool::new(false)),
            done: Arc::new(AtomicU64::new(0)),
            work: Arc::new(work),
            created: 0,
            replaces: None,
        });
        app.jobs.insert(
            FLAT_JOB,
            JobStatus {
                name: String::new(),
                fraction: None,
                message: String::new(),
            },
        );
        finish(&mut harness);
        let app = harness.state();
        assert!(app.scene.analysis.runs.is_empty());
        assert!(!app.jobs.contains_key(&FLAT_JOB));
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Plane fit cancelled.")
        );
    }

    #[test]
    #[ignore]
    fn snapshot_plane_fit_inspector() {
        let dir = tempfile::tempdir().unwrap();
        let (mut harness, work) = floor(dir.path());
        let ctx = harness.ctx.clone();
        harness.state_mut().start_flat(&ctx, work, None);
        finish(&mut harness);
        harness.snapshot_options(
            "plane_fit_inspector",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn straightedge_change_needs_the_selection() {
        let dir = tempfile::tempdir().unwrap();
        let (mut harness, work) = floor(dir.path());
        let ctx = harness.ctx.clone();
        harness.state_mut().start_flat(&ctx, work, None);
        finish(&mut harness);
        let run = harness.state().scene.analysis.runs[0].id;
        harness
            .get_all_by_role(egui::accesskit::Role::SpinButton)
            .next()
            .unwrap()
            .click();
        harness.run();
        harness
            .get_all_by_role(egui::accesskit::Role::SpinButton)
            .next()
            .unwrap()
            .type_text("1.0");
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state().flat_straightedge, 1.0);
        assert!(harness.state().flat_run.is_none());
        harness
            .get_all_by_role(egui::accesskit::Role::SpinButton)
            .next()
            .unwrap()
            .hover();
        harness.run();
        harness.get_by_label("Select points first");
        let runs = &harness.state().scene.analysis.runs;
        assert_eq!(runs.iter().map(|r| r.id).collect::<Vec<_>>(), [run]);
    }
}
