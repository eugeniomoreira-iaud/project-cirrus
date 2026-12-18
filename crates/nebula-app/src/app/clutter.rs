//! Analyse → Find clutter: the dialog, the command's state and the job.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;
use glam::DVec3;
use nebula_core::clutter::{ClutterObject, ClutterParams};
use nebula_core::edits::Members;
use nebula_core::segment::label_planes;
use nebula_core::{Aabb, CancelToken};

use super::dialogs::{dialog_title, footer, DialogChoice, Footer};
use super::panels::progress_bar;
use super::results_panel::ResultRow;
use super::{format_count, format_points, JobStatus, NebulaApp, CLUTTER_JOB};
use crate::analysis::AnalysisRun;
use crate::c2c_job::{field_path, C2cSide};
use crate::classes::suggest_class;
use crate::clutter_job::{self, ClutterOutcome, ClutterRequest, ClutterWork, ObjectRow};
use crate::open_jobs::FileJob;
use crate::planes_job::{self, PlanesParams};
use crate::{icons, theme};

/// The class the ticked objects are given.
const CLASS: &str = "Clutter";

/// A finished search, kept for review and Assign.
pub(super) struct ClutterFound {
    /// Persistent id of the cloud searched.
    pub cloud: u64,
    /// The cloud's local-to-world matrix and the edit stack's change count
    /// at the search; Assign refuses once either differs.
    pub at: [[f64; 4]; 4],
    pub edits: u64,
    /// The Clutter run's id.
    pub run: u64,
    /// Largest first, as `rows`.
    pub objects: Vec<ClutterObject>,
    pub rows: Vec<ObjectRow>,
    /// Whether each object is clutter.
    pub ticked: Vec<bool>,
    pub assigned: bool,
}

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
    pub found: Option<ClutterFound>,
}

pub(super) struct ClutterRun {
    pub job: FileJob<nebula_core::Result<ClutterOutcome>>,
    pub cancel: CancelToken,
    /// Points read.
    pub done: Arc<AtomicU64>,
    pub work: Arc<ClutterWork>,
    pub created: i64,
    /// The edit stack's change count at the start.
    pub edits: u64,
}

/// The 12 edges of the box `min`..`max`; `dashed` cuts each into pieces and
/// keeps every other one.
fn box_edges(min: [f64; 3], max: [f64; 3], dashed: bool) -> Vec<[DVec3; 2]> {
    let (lo, hi) = (DVec3::from_array(min), DVec3::from_array(max));
    let corner = |i: usize| {
        let pick = |bit: usize, a: f64, b: f64| if i & bit == 0 { a } else { b };
        DVec3::new(
            pick(1, lo.x, hi.x),
            pick(2, lo.y, hi.y),
            pick(4, lo.z, hi.z),
        )
    };
    let mut edges = Vec::new();
    for i in 0..8 {
        for bit in [1, 2, 4] {
            if i & bit != 0 {
                continue;
            }
            let [a, b] = [corner(i), corner(i | bit)];
            if !dashed {
                edges.push([a, b]);
                continue;
            }
            // About 0.1 m a dash and gap, at most 16 dashes.
            let n = ((a.distance(b) / 0.1).round() as usize).clamp(1, 16);
            let at = |k: usize| a.lerp(b, k as f64 / (2 * n + 1) as f64);
            edges.extend((0..=n).map(|k| [at(2 * k), at(2 * k + 1)]));
        }
    }
    edges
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

impl NebulaApp {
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
            scene_clip: (self.scene.scene_clip.filter(|clip| clip.active)).map(|clip| {
                clip.frame(
                    (cloud.view.transform)
                        .local_to_world_matrix(DVec3::from_array(cloud.metadata.offset)),
                )
            }),
            path: Default::default(),
        })
    }

    pub(super) fn start_clutter(&mut self, ctx: &egui::Context, mut work: ClutterWork) {
        let dir = std::env::temp_dir().join("nebula-fields");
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
                    edits: self.scene.edits.changes(),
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

    /// Why a search of `cloud` made at `at` with `edits` changes counted can
    /// no longer be used: its points are those of the cloud as it was.
    fn clutter_stale(
        &self,
        cloud: u64,
        at: &[[f64; 4]; 4],
        edits: u64,
    ) -> Result<(), &'static str> {
        let cloud = (self.scene.clouds.iter())
            .find(|c| c.persistent_cloud_id == cloud)
            .ok_or("The cloud is no longer open")?;
        if !clutter_job::placed(cloud, at) {
            return Err("The cloud moved since the search: find clutter again");
        }
        if self.scene.edits.changes() != edits {
            return Err("The edits changed since the search: find clutter again");
        }
        Ok(())
    }

    /// Why Assign cannot run now, if it cannot.
    pub(super) fn clutter_assign_state(&self) -> Result<(), &'static str> {
        let found = (self.clutter_dialog.found.as_ref()).ok_or("Find clutter first")?;
        self.clutter_stale(found.cloud, &found.at, found.edits)?;
        if found.assigned {
            return Err("Already assigned");
        }
        if !found.ticked.contains(&true) {
            return Err("Tick at least one object");
        }
        Ok(())
    }

    /// The class Clutter: the one of that name (case ignored), else a new one.
    fn clutter_class(&mut self) -> Option<u32> {
        let classes = &mut self.scene.classes;
        let named =
            |e: &&crate::classes::ClassEntry| e.index < 256 && e.name.eq_ignore_ascii_case(CLASS);
        if let Some(entry) = classes.entries().find(named) {
            return Some(entry.index);
        }
        let (code, color) = suggest_class(CLASS, classes)?;
        classes.add_class(CLASS, code, color).expect("code is free");
        self.scene.mark_dirty();
        Some(u32::from(code))
    }

    /// Gives the ticked objects to the class Clutter as one undo step.
    pub(super) fn assign_clutter(&mut self) {
        if let Err(reason) = self.clutter_assign_state() {
            self.transient_error = Some(reason.to_owned());
            return;
        }
        let found = self.clutter_dialog.found.as_ref().expect("checked above");
        let mut members = Members::default();
        let (mut objects, mut points) = (0, 0);
        for object in found
            .objects
            .iter()
            .zip(&found.ticked)
            .filter(|(_, on)| **on)
        {
            members.extend(&object.0.members);
            objects += 1;
            points += object.0.points;
        }
        let cloud = found.cloud;
        let key = (self.scene.clouds.iter())
            .find(|c| c.persistent_cloud_id == cloud)
            .expect("checked above")
            .key;
        let Some(class) = self.clutter_class() else {
            self.transient_error = Some("No free class code".to_owned());
            return;
        };
        self.scene.add_class_assignment(key, class, members);
        self.apply_reloads();
        let edits = self.scene.edits.changes();
        if let Some(found) = self.clutter_dialog.found.as_mut() {
            found.assigned = true;
            found.edits = edits;
        }
        self.edit_tool.message = Some(format!(
            "Assigned {objects} object{} ({} points) to {CLASS}.",
            if objects == 1 { "" } else { "s" },
            format_points(points)
        ));
    }

    /// Boxes of the listed objects, as `plane_guides` gives plane outlines:
    /// solid when ticked, dashed when not. None once the cloud moved.
    pub(super) fn object_guides(&self) -> Vec<(u64, u32, Vec<[DVec3; 2]>)> {
        let dialog = &self.clutter_dialog;
        let Some(found) = dialog.found.as_ref().filter(|_| dialog.open) else {
            return Vec::new();
        };
        let cloud = (self.scene.clouds.iter()).find(|c| c.persistent_cloud_id == found.cloud);
        if !cloud.is_some_and(|cloud| clutter_job::placed(cloud, &found.at)) {
            return Vec::new();
        }
        (found.rows.iter().zip(&found.ticked))
            .enumerate()
            .map(|(i, (row, &on))| (found.run, i as u32, box_edges(row.min, row.max, !on)))
            .collect()
    }

    /// Fits the camera on object `index`.
    fn frame_object(&mut self, index: usize) {
        let Some(row) = (self.clutter_dialog.found.as_ref()).and_then(|f| f.rows.get(index)) else {
            return;
        };
        let bounds = Aabb::new(row.min, row.max);
        self.scene.fit(bounds, self.viewport);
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
            Ok(Err(nebula_core::Error::Cancelled)) => {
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
        let request = &run.work.request;
        // Its members would be Assigned to points that are no longer there.
        if let Err(reason) = self.clutter_stale(request.cloud, &request.local_to_world, run.edits) {
            discard(&run.work.path);
            self.transient_error = Some(reason.to_owned());
            return;
        }
        let (record, field) = clutter_job::records(&run.work, &outcome.summary, run.created);
        let count = outcome.summary.objects.len();
        let id = self.scene.add_run(record, vec![field]);
        self.clutter_dialog.found = Some(ClutterFound {
            cloud: request.cloud,
            at: request.local_to_world,
            edits: run.edits,
            run: id,
            objects: outcome.objects,
            rows: outcome.summary.objects,
            ticked: vec![true; count],
            assigned: false,
        });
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
        let (mut find, mut cancel, mut assign) = (false, false, false);
        let mut frame = None;
        let assign_state = self.clutter_assign_state();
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
                if let Some(found) = dialog.found.as_mut() {
                    ui.add_space(theme::DIALOG_PADDING.into());
                    ui.label(theme::label_caps("Objects"));
                    egui::ScrollArea::vertical()
                        .id_salt("clutter_objects")
                        .max_height(220.0)
                        .show(ui, |ui| {
                            for (i, row) in found.rows.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut found.ticked[i], CLASS);
                                    let text = format!(
                                        "Object {} · {} points · {:.2} m",
                                        i + 1,
                                        format_count(row.points),
                                        row.height
                                    );
                                    let label = egui::Button::new(text).frame(false);
                                    if ui.add(label).clicked() {
                                        frame = Some(i);
                                    }
                                });
                            }
                        });
                    assign = ui
                        .add_enabled(assign_state.is_ok(), egui::Button::new("Assign"))
                        .on_disabled_hover_text(assign_state.err().unwrap_or_default())
                        .clicked();
                }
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
        // The window grows when results arrive; without a second frame the footer stays clipped until input.
        if let Some(found) = &self.clutter_dialog.found {
            let key = egui::Id::new(("clutter_relayout", found.run));
            if ctx.data_mut(|d| d.get_temp::<bool>(key).is_none()) {
                ctx.data_mut(|d| d.insert_temp(key, true));
                ctx.request_repaint();
            }
        }
        if cancel {
            self.cancel_job(CLUTTER_JOB);
        }
        if let Some(index) = frame {
            self.frame_object(index);
        }
        if assign {
            self.assign_clutter();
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
    use crate::app::tests::app_harness;
    use crate::commands::Command;
    use crate::edits::LayerState;
    use crate::test_support::{lattice_cloud, room, room_planes_run};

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
        let names = nebula_core::segment::Label::ALL.map(|l| l.name());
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

    /// Cloud 1 holding `room` (floor, a box of 245 points and one of 75),
    /// its Planes run recorded (floor and a wall), the dialog closed.
    fn roomed(dir: &Path) -> Harness {
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.clouds.clear();
        let (cloud, octree) = lattice_cloud(dir, 1, &room());
        app.octrees.insert(cloud.key, octree.clone());
        let side = C2cSide::of(&cloud, octree);
        app.scene.add_cloud(cloud).unwrap();
        let key = app.scene.clouds[0].key;
        app.scene.select_only(key);
        app.scene.add_run(room_planes_run(&side), Vec::new());
        harness.run();
        harness
    }

    /// Starts a search of `roomed` with clusters of 0.1 m and 50 points.
    fn begin(harness: &mut Harness) -> std::path::PathBuf {
        open_dialog(harness);
        harness.state_mut().clutter_dialog.params = ClutterParams {
            cluster_distance: 0.1,
            min_points: 50,
            ..ClutterParams::default()
        };
        let work = harness.state().clutter_work().unwrap();
        let ctx = harness.ctx.clone();
        harness.state_mut().start_clutter(&ctx, work);
        let app = harness.state();
        app.clutter_run.as_ref().unwrap().work.path.clone()
    }

    /// `roomed` searched: objects of 245 and 75 points.
    fn found(dir: &Path) -> Harness {
        let mut harness = roomed(dir);
        begin(&mut harness);
        wait_for_the_run(&mut harness);
        harness
    }

    fn clutter_class(app: &NebulaApp) -> Option<u32> {
        let named = |e: &&crate::classes::ClassEntry| e.name.eq_ignore_ascii_case("Clutter");
        app.scene.classes.entries().find(named).map(|e| e.index)
    }

    /// Points of the one layer, its target class and whether it is active.
    fn assignment(app: &NebulaApp) -> (u64, u32, bool) {
        let layers = app.scene.edits.layers();
        assert_eq!(layers.len(), 1);
        let layer = &layers[0];
        assert!(layer.layer.complete && layer.layer.spec.ops.is_empty());
        (
            layer.layer.members.point_count(),
            layer.layer.spec.target,
            layer.state == LayerState::Active,
        )
    }

    fn object_boxes(harness: &Harness) -> Vec<egui_kittest::Node<'_>> {
        harness
            .get_all_by_label("Clutter")
            .filter(|n| n.accesskit_node().role() == Role::CheckBox)
            .collect()
    }

    #[test]
    #[ignore]
    fn snapshot_clutter_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        harness.snapshot_options(
            "clutter_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn objects_are_listed_largest_first() {
        let dir = tempfile::tempdir().unwrap();
        let harness = found(dir.path());
        let found = harness.state().clutter_dialog.found.as_ref().unwrap();
        let points: Vec<u64> = found.rows.iter().map(|r| r.points).collect();
        assert_eq!(points, [245, 75]);
        assert_eq!(found.ticked, [true, true]);
        assert_eq!(found.objects.len(), 2);
        let run = harness.state().scene.analysis.runs.last().unwrap();
        assert_eq!(found.run, run.id);
        harness.get_by_label_contains("Object 1 · 245 points · 0.25 m");
        harness.get_by_label_contains("Object 2 · 75 points · 0.15 m");
        let boxes = object_boxes(&harness);
        assert_eq!(boxes.len(), 2);
        assert!(boxes.iter().all(|b| b.accesskit_node().toggled().is_some()));
        assert_eq!(harness.state().clutter_assign_state(), Ok(()));
    }

    #[test]
    fn unticking_an_object_keeps_it_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        object_boxes(&harness)[1].click();
        harness.run();
        let ticked = &harness
            .state()
            .clutter_dialog
            .found
            .as_ref()
            .unwrap()
            .ticked;
        assert_eq!(ticked, &[true, false]);
        harness.get_by_label("Assign").click();
        harness.run();
        let app = harness.state();
        assert_eq!(assignment(app).0, 245);
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Assigned 1 object (245 points) to Clutter.")
        );
        // Nothing ticked: nothing to assign.
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        harness
            .state_mut()
            .clutter_dialog
            .found
            .as_mut()
            .unwrap()
            .ticked = vec![false; 2];
        assert_eq!(
            harness.state().clutter_assign_state(),
            Err("Tick at least one object")
        );
    }

    #[test]
    fn assign_creates_the_class_and_is_one_undo_step() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        let app = harness.state_mut();
        assert_eq!(clutter_class(app), None);
        let before = app.scene.history.undo_len();
        app.assign_clutter();
        let class = clutter_class(app).expect("the class is created");
        let entry = app.scene.classes.entries().find(|e| e.index == class);
        let entry = entry.unwrap();
        assert!(entry.name == "Clutter" && entry.user && entry.code.is_some());
        assert_eq!(assignment(app), (320, class, true));
        assert_eq!(app.scene.history.undo_len(), before + 1);
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Assigned 2 objects (320 points) to Clutter.")
        );
        app.undo();
        assert_eq!(app.scene.history.undo_len(), before);
        assert_eq!(assignment(app), (320, class, false));
    }

    #[test]
    fn assign_reuses_an_existing_clutter_class() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        let app = harness.state_mut();
        app.scene
            .classes
            .add_class("clutter", 70, [1, 2, 3])
            .unwrap();
        let classes = app.scene.classes.entries().count();
        app.assign_clutter();
        assert_eq!(assignment(app), (320, 70, true));
        assert_eq!(app.scene.classes.entries().count(), classes);
    }

    #[test]
    fn redo_restores_the_assignment() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        let app = harness.state_mut();
        app.assign_clutter();
        let class = clutter_class(app).unwrap();
        app.undo();
        assert_eq!(assignment(app), (320, class, false));
        app.redo();
        assert_eq!(assignment(app), (320, class, true));
        assert!(!app.scene.history.can_redo());
    }

    /// Points of an export of the app's cloud, its LAS read back: the count
    /// of each LAS code in the file.
    fn exported(app: &NebulaApp, dir: &Path, name: &str) -> std::collections::BTreeMap<u8, u64> {
        use crate::export::{ExportEvent, ExportJob, ExportRequest};
        let request = ExportRequest {
            sources: app.export_sources(None),
            files: vec![dir.join(name)],
            options: nebula_core::export::ExportOptions {
                classes: (app.scene.classes.entries())
                    .filter(|e| e.export)
                    .map(|e| e.index)
                    .collect(),
                rgb: false,
                laz: false,
                fields: Vec::new(),
            },
            field_names: Vec::new(),
            skipped: Vec::new(),
            report: false,
            classes: app.scene.classes.clone(),
        };
        let mut job = ExportJob::start(request, app.scene.edits.clone(), || {}).unwrap();
        let start = Instant::now();
        loop {
            for event in job.poll() {
                match event {
                    ExportEvent::Finished { .. } => {
                        let mut reader = las::Reader::from_path(dir.join(name)).unwrap();
                        let mut counts = std::collections::BTreeMap::new();
                        for code in reader.read_all().unwrap().classification() {
                            *counts.entry(code).or_default() += 1;
                        }
                        return counts;
                    }
                    ExportEvent::Failed(error) => panic!("{error}"),
                    _ => {}
                }
            }
            assert!(start.elapsed().as_secs() < 60, "export did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn unticking_the_class_in_export_leaves_those_points_out() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        let app = harness.state_mut();
        app.assign_clutter();
        let class = clutter_class(app).unwrap();
        let code = u8::try_from(class).unwrap();
        let all = exported(app, out.path(), "all.las");
        assert_eq!(all.get(&code), Some(&320));
        assert_eq!(all.values().sum::<u64>(), 2001);
        app.scene.classes.entry_mut(class).unwrap().export = false;
        let left = exported(app, out.path(), "left.las");
        assert_eq!(left.get(&code), None);
        assert_eq!(left.values().sum::<u64>(), 1681);
    }

    #[test]
    fn object_outlines_are_twelve_edges() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        let app = harness.state_mut();
        let run = app.clutter_dialog.found.as_ref().unwrap().run;
        let rows = app.clutter_dialog.found.as_ref().unwrap().rows.clone();
        let length = |lines: &[[DVec3; 2]]| lines.iter().map(|[a, b]| a.distance(*b)).sum::<f64>();
        let guides = app.object_guides();
        assert_eq!(guides.len(), 2);
        for (i, (id, index, lines)) in guides.iter().enumerate() {
            assert_eq!((*id, *index as usize), (run, i));
            assert_eq!(lines.len(), 12);
            let size = DVec3::from_array(rows[i].max) - DVec3::from_array(rows[i].min);
            assert!((length(lines) - 4.0 * (size.x + size.y + size.z)).abs() < 1e-9);
            let (lo, hi) = (
                DVec3::from_array(rows[i].min),
                DVec3::from_array(rows[i].max),
            );
            for end in lines.iter().flatten() {
                assert!(end.cmpge(lo - 1e-9).all() && end.cmple(hi + 1e-9).all());
            }
        }
        // Unticked: the same edges in dashes.
        app.clutter_dialog.found.as_mut().unwrap().ticked[1] = false;
        let guides = app.object_guides();
        assert_eq!(guides[0].2.len(), 12);
        let dashes = &guides[1].2;
        assert!(dashes.len() > 12);
        let size = DVec3::from_array(rows[1].max) - DVec3::from_array(rows[1].min);
        let whole = 4.0 * (size.x + size.y + size.z);
        assert!(length(dashes) < whole * 0.9 && length(dashes) > whole * 0.3);
        // Nothing is outlined once the dialog is closed or the cloud moved.
        app.scene.clouds[0].view.transform.translation.x += 1.0;
        assert!(app.object_guides().is_empty());
        app.scene.clouds[0].view.transform.translation.x -= 1.0;
        assert_eq!(app.object_guides().len(), 2);
        app.clutter_dialog.open = false;
        assert!(app.object_guides().is_empty());
    }

    #[test]
    fn clicking_an_object_frames_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        harness.state_mut().viewport = [800, 600];
        let before = harness.state().scene.camera.clone();
        harness.get_by_label_contains("Object 2 ·").click();
        harness.run();
        let after = &harness.state().scene.camera;
        assert_ne!(*after, before);
        // The box of object 2 is the framed centre.
        let rows = &harness.state().clutter_dialog.found.as_ref().unwrap().rows;
        let mid = (DVec3::from_array(rows[1].min) + DVec3::from_array(rows[1].max)) / 2.0;
        assert!(
            after.target.distance(mid) < 1e-6,
            "{:?} {mid:?}",
            after.target
        );
    }

    #[test]
    fn a_moved_cloud_discards_the_result() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = roomed(dir.path());
        let path = begin(&mut harness);
        harness.state_mut().scene.clouds[0]
            .view
            .transform
            .translation
            .x += 1.0;
        wait_for_the_run(&mut harness);
        let app = harness.state();
        assert_eq!(app.scene.analysis.runs.len(), 1);
        assert!(app.scene.analysis.fields.is_empty());
        assert!(app.clutter_dialog.found.is_none());
        assert!(!path.exists(), "field file left behind");
        let error = app.transient_error.as_deref().unwrap();
        assert!(error.contains("moved"), "{error}");
    }

    #[test]
    fn edits_during_the_search_discard_the_result() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = roomed(dir.path());
        let path = begin(&mut harness);
        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        app.scene
            .select(key, nebula_core::edits::SelectOp::Invert, true)
            .unwrap();
        wait_for_the_run(&mut harness);
        let app = harness.state();
        assert_eq!(app.scene.analysis.runs.len(), 1);
        assert!(app.clutter_dialog.found.is_none());
        assert!(!path.exists(), "field file left behind");
        assert!(app.transient_error.as_deref().unwrap().contains("edits"));
    }

    #[test]
    fn assign_refuses_a_stale_result() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        let app = harness.state_mut();
        // The cloud moved since the search.
        app.scene.clouds[0].view.transform.translation.x += 1.0;
        let state = app.clutter_assign_state();
        assert!(state.unwrap_err().contains("moved"), "{state:?}");
        app.assign_clutter();
        assert!(app.scene.edits.layers().is_empty());
        assert_eq!(clutter_class(app), None);
        app.scene.clouds[0].view.transform.translation.x -= 1.0;
        assert_eq!(app.clutter_assign_state(), Ok(()));
        // An edit since the search.
        let key = app.scene.clouds[0].key;
        app.scene
            .select(key, nebula_core::edits::SelectOp::Invert, true)
            .unwrap();
        let state = app.clutter_assign_state();
        assert!(state.unwrap_err().contains("edits"), "{state:?}");
        // The cloud is gone.
        app.scene.clouds.clear();
        assert!(app.clutter_assign_state().is_err());
    }

    #[test]
    fn the_scene_clip_box_limits_the_search() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = roomed(dir.path());
        // Keeps the box of 245 points; the one of 75 lies outside.
        harness.state_mut().scene.scene_clip = Some(nebula_render::ClipBox::new(
            Aabb::new([-0.1, -0.1, -1.0], [1.3, 2.1, 1.0]),
            true,
        ));
        begin(&mut harness);
        wait_for_the_run(&mut harness);
        let found = harness.state().clutter_dialog.found.as_ref().unwrap();
        let points: Vec<u64> = found.rows.iter().map(|r| r.points).collect();
        assert_eq!(points, [245]);
    }

    #[test]
    fn the_assign_hover_after_an_undo_says_to_find_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        let app = harness.state_mut();
        app.assign_clutter();
        app.undo();
        let state = app.clutter_assign_state();
        assert!(
            state.unwrap_err().contains("find clutter again"),
            "{state:?}"
        );
    }

    #[test]
    fn assign_runs_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = found(dir.path());
        let app = harness.state_mut();
        app.assign_clutter();
        assert_eq!(app.clutter_assign_state(), Err("Already assigned"));
        app.assign_clutter();
        assert_eq!(app.scene.edits.layers().len(), 1);
        assert_eq!(app.scene.history.undo_len(), 1);
    }
}
