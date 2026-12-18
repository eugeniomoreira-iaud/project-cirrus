//! Analyse → Find clutter: the dialog, the command's state and the job.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use cirrus_core::clutter::ClutterParams;
use cirrus_core::segment::label_planes;
use cirrus_core::CancelToken;
use eframe::egui;

use super::dialogs::{dialog_title, footer, DialogChoice, Footer};
use super::panels::progress_bar;
use super::results_panel::ResultRow;
use super::{format_count, CirrusApp, JobStatus, CLUTTER_JOB};
use crate::analysis::AnalysisRun;
use crate::c2c_job::{field_path, C2cSide};
use crate::clutter_job::{self, ClutterOutcome, ClutterRequest, ClutterWork};
use crate::open_jobs::FileJob;
use crate::planes_job::{self, PlanesParams};
use crate::{icons, theme};

#[derive(Default)]
pub(super) struct ClutterDialog {
    pub open: bool,
    /// The Planes run whose planes are listed.
    pub run: Option<u64>,
    pub params: ClutterParams,
    /// One per plane of the run, in the run's order.
    pub ticked: Vec<bool>,
    /// Largest first: the plane's index in the run and its text.
    pub rows: Vec<(usize, String)>,
}

pub(super) struct ClutterRun {
    pub job: FileJob<cirrus_core::Result<ClutterOutcome>>,
    pub cancel: CancelToken,
    /// Points read.
    pub done: Arc<AtomicU64>,
    pub work: Arc<ClutterWork>,
    pub created: i64,
}

/// Best effort: the field file of a run whose result is dropped.
fn discard(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// A Planes run of the cloud `cloud`.
fn planes_on(run: &AnalysisRun, cloud: u64) -> bool {
    run.kind == planes_job::KIND
        && serde_json::from_value::<PlanesParams>(run.params.clone())
            .is_ok_and(|params| params.cloud == cloud)
}

impl CirrusApp {
    /// The Planes run to search: the shown one, else the last, with planes
    /// and on the selected cloud.
    pub(super) fn clutter_source(&self) -> Option<&AnalysisRun> {
        let cloud = self.scene.selected()?.persistent_cloud_id;
        let usable = |run: &&AnalysisRun| planes_on(run, cloud) && planes_job::plane_count(run) > 0;
        self.shown_planes_run()
            .filter(usable)
            .or_else(|| self.scene.analysis.runs.iter().rev().find(|r| usable(r)))
    }

    /// Why the finder cannot run on `run` now, if it cannot.
    pub(super) fn clutter_reason(&self, run: Option<&AnalysisRun>) -> Result<(), &'static str> {
        if self.clutter_run.is_some() {
            return Err("A clutter search is running");
        }
        // The stack is copied for the job; a running edit would be missed.
        if self.edit_jobs.is_busy() {
            return Err("Wait for running edits");
        }
        let cloud = self.scene.selected().ok_or("Select a cloud first")?;
        let run = run
            .filter(|run| planes_on(run, cloud.persistent_cloud_id))
            .ok_or("Run Detect planes first")?;
        if !clutter_job::planes_current(run, cloud) {
            return Err("Planes are not current: run Detect planes again");
        }
        Ok(())
    }

    pub(super) fn open_clutter_dialog(&mut self) {
        let Some(run) = self.clutter_source() else {
            return;
        };
        let id = run.id;
        let planes = planes_job::summary(run)
            .map(|s| s.planes)
            .unwrap_or_default();
        let labels = label_planes(&planes);
        let mut rows: Vec<(usize, String)> = (0..planes.len())
            .map(|i| {
                let text = format!(
                    "Plane {} · {} · {:.1} m²",
                    i + 1,
                    labels[i].name(),
                    planes[i].area
                );
                (i, text)
            })
            .collect();
        rows.sort_by(|a, b| planes[b.0].area.total_cmp(&planes[a.0].area));
        let dialog = &mut self.clutter_dialog;
        dialog.open = true;
        dialog.run = Some(id);
        dialog.ticked = vec![true; planes.len()];
        dialog.rows = rows;
    }

    /// The dialog's Planes run.
    fn clutter_dialog_run(&self) -> Option<&AnalysisRun> {
        let id = self.clutter_dialog.run?;
        self.scene.analysis.runs.iter().find(|r| r.id == id)
    }

    /// What the primary needs, without building the work.
    fn clutter_ready(&self) -> Result<(), &'static str> {
        self.clutter_reason(self.clutter_dialog_run())?;
        let d = &self.clutter_dialog;
        if !d.ticked.contains(&true) {
            return Err("Tick at least one plane");
        }
        let p = &d.params;
        let sizes = [p.tolerance, p.margin, p.cluster_distance];
        if sizes.iter().any(|v| !(v.is_finite() && *v > 0.0)) || p.min_points == 0 {
            return Err("Sizes must be positive");
        }
        Ok(())
    }

    /// The dialog's work without a field path.
    pub(super) fn clutter_work(&self) -> Result<ClutterWork, String> {
        self.clutter_ready().map_err(str::to_owned)?;
        let first = || "Select a cloud first".to_owned();
        let cloud = self.scene.selected().ok_or_else(first)?;
        let octree = self.octrees.get(&cloud.key).ok_or_else(first)?.clone();
        let run = self.clutter_dialog_run().ok_or("Run Detect planes first")?;
        let d = &self.clutter_dialog;
        let ticked: Vec<usize> = (0..d.ticked.len()).filter(|&i| d.ticked[i]).collect();
        let planes = clutter_job::structure(run, &ticked).ok_or("Run Detect planes first")?;
        let side = C2cSide::of(cloud, octree);
        Ok(ClutterWork {
            request: ClutterRequest {
                cloud: cloud.persistent_cloud_id,
                planes: ticked,
                params: d.params,
                run: run.id,
                local_to_world: side.local_to_world,
            },
            cloud: side,
            planes,
            stack: self.scene.edits.clone(),
            visible: self.scene.visible_classes().into_iter().collect(),
            clip: (cloud.view.clip)
                .filter(|clip| clip.active)
                .map(|clip| clip.cloud_clip()),
            path: Default::default(),
        })
    }

    pub(super) fn start_clutter(&mut self, ctx: &egui::Context, mut work: ClutterWork) {
        let dir = std::env::temp_dir().join("cirrus-fields");
        if let Err(error) = std::fs::create_dir_all(&dir) {
            self.transient_error = Some(format!("Clutter search failed: {error}"));
            return;
        }
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        work.path = field_path(&dir, "clutter", ms);
        let name = format!("Find clutter · {}", work.cloud.name);
        let total = work.total();
        let work = Arc::new(work);
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicU64::new(0));
        let (job_work, token, counter) = (work.clone(), cancel.clone(), done.clone());
        let repaint = ctx.clone();
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || {
                let result = clutter_job::run(&job_work, &token, &counter);
                // A run dropped while it wrote leaves its finished file here.
                if token.load(Ordering::Acquire) {
                    discard(&job_work.path);
                }
                Ok(result)
            },
        ) {
            Ok(job) => {
                self.jobs.insert(
                    CLUTTER_JOB,
                    JobStatus {
                        name,
                        fraction: Some(0.0),
                        message: format!("0 of {} points", format_count(total)),
                    },
                );
                self.clutter_run = Some(ClutterRun {
                    job,
                    cancel,
                    done,
                    work,
                    created: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64),
                });
                self.transient_error = None;
            }
            Err(error) => {
                discard(&work.path);
                self.transient_error = Some(format!("Clutter search failed: {error}"));
            }
        }
    }

    /// Cancels the running search and drops its result and field file.
    pub(super) fn drop_clutter_run(&mut self) {
        if let Some(run) = self.clutter_run.take() {
            run.cancel.store(true, Ordering::Relaxed);
            discard(&run.work.path);
            self.jobs.remove(&CLUTTER_JOB);
        }
    }

    /// On Ok: add_run with the `Object` field, select the run row, status line.
    pub(super) fn poll_clutter(&mut self) {
        let Some(run) = self.clutter_run.as_mut() else {
            return;
        };
        let Some(result) = run.job.poll() else {
            let (done, total) = (run.done.load(Ordering::Relaxed), run.work.total());
            let cancelling = run.cancel.load(Ordering::Relaxed);
            if let Some(status) = self.jobs.get_mut(&CLUTTER_JOB) {
                status.fraction = Some(done as f32 / total.max(1) as f32);
                if !cancelling {
                    status.message =
                        format!("{} of {} points", format_count(done), format_count(total));
                }
            }
            return;
        };
        let run = self.clutter_run.take().expect("polled above");
        self.jobs.remove(&CLUTTER_JOB);
        let outcome = match result {
            // Cancel changes nothing, even when the job ended before seeing it.
            _ if run.cancel.load(Ordering::Relaxed) => {
                discard(&run.work.path);
                self.edit_tool.message = Some("Clutter search cancelled.".to_owned());
                return;
            }
            Ok(Ok(outcome)) => outcome,
            Ok(Err(cirrus_core::Error::Cancelled)) => {
                discard(&run.work.path);
                self.edit_tool.message = Some("Clutter search cancelled.".to_owned());
                return;
            }
            Ok(Err(error)) => {
                discard(&run.work.path);
                self.transient_error = Some(format!("Clutter search failed: {error}"));
                return;
            }
            Err(error) => {
                discard(&run.work.path);
                self.transient_error = Some(format!("Clutter search failed: {error}"));
                return;
            }
        };
        let (record, field) = clutter_job::records(&run.work, &outcome.summary, run.created);
        let count = outcome.summary.objects.len();
        let id = self.scene.add_run(record, vec![field]);
        self.results_selected = vec![ResultRow::Analysis(id)];
        self.edit_tool.message = Some(format!(
            "Clutter found: {count} object{}.",
            if count == 1 { "" } else { "s" }
        ));
    }

    pub(super) fn clutter_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.clutter_dialog.open {
            return;
        }
        let state = self.clutter_ready();
        let name = self
            .scene
            .selected()
            .map_or_else(String::new, |cloud| cloud.name.clone());
        let progress = self
            .clutter_run
            .as_ref()
            .map(|run| run.done.load(Ordering::Relaxed) as f32 / run.work.total().max(1) as f32);
        // Esc closes the window unless it only ends a text edit or a popup.
        let mut close = !self.modal_open()
            && !ctx.wants_keyboard_input()
            && !self.popup_open(ctx)
            && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let (mut find, mut cancel) = (false, false);
        let dialog = &mut self.clutter_dialog;
        egui::Window::new("Find clutter")
            .id(egui::Id::new("clutter_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                dialog_title(ui, icons::BROOM, "Find clutter");
                egui::Grid::new("clutter_parameters").show(ui, |ui| {
                    ui.label("Cloud");
                    ui.label(&name);
                    ui.end_row();
                    let p = &mut dialog.params;
                    for (label, value) in [
                        ("Tolerance", &mut p.tolerance),
                        ("Plane margin", &mut p.margin),
                        ("Cluster distance", &mut p.cluster_distance),
                    ] {
                        ui.label(label);
                        ui.add(
                            egui::DragValue::new(value)
                                .range(0.001..=100.0)
                                .speed(0.001)
                                .fixed_decimals(3)
                                .suffix(" m"),
                        );
                        ui.end_row();
                    }
                    ui.label("Min points");
                    ui.add(egui::DragValue::new(&mut p.min_points).range(1..=100_000_000));
                    ui.end_row();
                });
                ui.add_space(theme::DIALOG_PADDING.into());
                ui.label(theme::label_caps("Structure planes"));
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for (index, text) in &dialog.rows {
                            ui.checkbox(&mut dialog.ticked[*index], text);
                        }
                    });
                ui.add_space(theme::DIALOG_PADDING.into());
                if let Some(fraction) = progress {
                    ui.horizontal(|ui| {
                        cancel = ui.button("Cancel").clicked();
                        progress_bar(ui, Some(fraction));
                    });
                    ui.add_space(theme::DIALOG_PADDING.into());
                }
                match footer(
                    ui,
                    &Footer {
                        note: None,
                        secondary: &[],
                        cancel: progress.is_none(),
                        primary: "Find",
                        primary_state: state,
                        primary_hint: None,
                        destructive: false,
                    },
                ) {
                    Some(DialogChoice::Primary) => find = true,
                    Some(_) => close = true,
                    None => {}
                }
            });
        if cancel {
            self.cancel_job(CLUTTER_JOB);
        }
        if find {
            match self.clutter_work() {
                Ok(work) => self.start_clutter(ctx, work),
                Err(reason) => self.transient_error = Some(reason),
            }
        }
        if close {
            self.clutter_dialog.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::*;
    use crate::app::planes::tests::{corner, detect, Harness};
    use crate::commands::Command;

    /// Cloud 1 on the corner lattice with its Planes run (floor and two
    /// walls), the Detect planes dialog closed.
    fn planned(dir: &Path) -> Harness {
        let mut harness = corner(dir);
        detect(&mut harness);
        harness.state_mut().planes_dialog.open = false;
        harness.run();
        harness
    }

    fn open_dialog(harness: &mut Harness) {
        let ctx = harness.ctx.clone();
        harness.state_mut().run_command(&ctx, Command::FindClutter);
        harness.run();
    }

    fn find_button<'a>(harness: &'a Harness) -> egui_kittest::Node<'a> {
        harness
            .get_all_by_label("Find")
            .find(|n| n.accesskit_node().role() == Role::Button)
            .unwrap()
    }

    fn wait_for_the_run(harness: &mut Harness) {
        let start = Instant::now();
        while harness.state().clutter_run.is_some() {
            assert!(start.elapsed().as_secs() < 60, "search did not finish");
            std::thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        harness.run();
    }

    fn start(harness: &mut Harness) -> std::path::PathBuf {
        open_dialog(harness);
        let work = harness.state().clutter_work().unwrap();
        let ctx = harness.ctx.clone();
        harness.state_mut().start_clutter(&ctx, work);
        harness
            .state()
            .clutter_run
            .as_ref()
            .unwrap()
            .work
            .path
            .clone()
    }

    #[test]
    fn the_command_needs_a_planes_run() {
        let dir = tempfile::tempdir().unwrap();
        let harness = corner(dir.path());
        assert_eq!(
            harness.state().command_state(Command::FindClutter),
            Err("Run Detect planes first")
        );
        let dir = tempfile::tempdir().unwrap();
        let harness = planned(dir.path());
        assert_eq!(harness.state().command_state(Command::FindClutter), Ok(()));
    }

    #[test]
    fn a_moved_cloud_refuses_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = planned(dir.path());
        harness.state_mut().scene.clouds[0]
            .view
            .transform
            .translation
            .x += 1.0;
        assert_eq!(
            harness.state().command_state(Command::FindClutter),
            Err("Planes are not current: run Detect planes again")
        );
    }

    #[test]
    fn the_dialog_lists_planes_with_labels_ticked() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = planned(dir.path());
        open_dialog(&mut harness);
        let dialog = &harness.state().clutter_dialog;
        assert!(dialog.open);
        assert_eq!(dialog.ticked, [true; 3]);
        assert_eq!(dialog.rows.len(), 3);
        assert_eq!(dialog.params, ClutterParams::default());
        let boxes = harness
            .get_all_by_label_contains("Plane ")
            .filter(|n| n.accesskit_node().role() == Role::CheckBox)
            .count();
        assert_eq!(boxes, 3);
        let names = cirrus_core::segment::Label::ALL.map(|l| l.name());
        for (_, text) in &harness.state().clutter_dialog.rows {
            assert!(names.iter().any(|n| text.contains(n)), "{text}");
            harness.get_by_label(text);
        }
        assert!(harness
            .state()
            .clutter_dialog
            .rows
            .iter()
            .any(|r| r.1.contains("Wall")));
        assert!(!find_button(&harness).accesskit_node().is_disabled());
    }

    #[test]
    fn find_is_disabled_without_a_ticked_plane() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = planned(dir.path());
        open_dialog(&mut harness);
        harness.state_mut().clutter_dialog.ticked = vec![false; 3];
        harness.run();
        let button = find_button(&harness);
        assert!(button.accesskit_node().is_disabled());
        button.hover();
        harness.run();
        harness.get_by_label("Tick at least one plane");
    }

    #[test]
    fn find_runs_and_adds_a_results_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = planned(dir.path());
        open_dialog(&mut harness);
        find_button(&harness).click();
        harness.step();
        assert!(harness.state().jobs.contains_key(&CLUTTER_JOB));
        wait_for_the_run(&mut harness);
        let app = harness.state();
        assert!(!app.jobs.contains_key(&CLUTTER_JOB));
        let run = app.scene.analysis.runs.last().unwrap();
        assert_eq!(run.kind, "Clutter");
        assert_eq!(app.results_selected, [ResultRow::Analysis(run.id)]);
        let field = app.scene.analysis.fields.iter().find(|f| f.run == run.id);
        let field = field.unwrap();
        assert_eq!(field.name, "Object");
        assert!(std::path::Path::new(&field.path).exists());
        // The dialog stays open for the next search.
        assert!(app.clutter_dialog.open);
        std::fs::remove_file(&field.path).unwrap();
    }

    #[test]
    fn cancel_stops_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = planned(dir.path());
        let path = start(&mut harness);
        harness.state_mut().cancel_job(CLUTTER_JOB);
        assert_eq!(
            harness.state().jobs[&CLUTTER_JOB].message,
            "Cancelling clutter finder"
        );
        wait_for_the_run(&mut harness);
        let app = harness.state();
        assert_eq!(app.scene.analysis.runs.len(), 1);
        assert!(app.scene.analysis.fields.is_empty());
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Clutter search cancelled.")
        );
        assert!(!path.exists());
    }

    #[test]
    fn a_replaced_scene_cancels_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = planned(dir.path());
        let path = start(&mut harness);
        // Finished, its file written, but not yet polled.
        let wait = Instant::now();
        while !path.exists() {
            assert!(wait.elapsed().as_secs() < 60, "search did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.scene.clouds.clear();
        app.replacing = Some((
            crate::scene_file::tests::empty_scene_file(),
            std::path::PathBuf::from("x.cirrus"),
            Instant::now(),
        ));
        app.finish_scene_replace(&ctx);
        assert!(app.clutter_run.is_none());
        assert!(!app.jobs.contains_key(&CLUTTER_JOB));
        assert!(app.scene.analysis.runs.is_empty());
        assert!(!path.exists(), "field file left behind");
    }
}
