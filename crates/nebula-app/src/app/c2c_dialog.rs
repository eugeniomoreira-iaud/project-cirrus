//! Analyse → Cloud-to-cloud distance: the dialog, the job and its report.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;
use nebula_core::m3c2::M3c2Params;
use nebula_core::CancelToken;

use super::dialogs::{dialog_title, footer, DialogChoice, Footer};
use super::export_dialog::bytes_text;
use super::results_panel::ResultRow;
use super::{format_count, JobStatus, NebulaApp, C2C_JOB};
use crate::analysis::Coverage;
use crate::c2c_job::{self, C2cOutcome, C2cParams, C2cSide, C2cWork};
use crate::open_jobs::FileJob;
use crate::registration::mm;
use crate::{icons, theme};

pub(super) struct C2cDialog {
    pub open: bool,
    /// Persistent cloud ids.
    pub compared: Option<u64>,
    pub reference: Option<u64>,
    /// Metres.
    pub cutoff: f64,
    /// Millimetres.
    pub tolerance: f64,
    pub coverage: Coverage,
    /// `Some` = M3C2, `None` = Nearest point; `max_depth` follows `cutoff`.
    pub m3c2: Option<M3c2Params>,
    /// The M3C2 values kept while Nearest point is chosen.
    pub m3c2_last: M3c2Params,
}

impl Default for C2cDialog {
    fn default() -> Self {
        C2cDialog {
            open: false,
            compared: None,
            reference: None,
            cutoff: 0.10,
            tolerance: 5.0,
            coverage: Coverage::WholeCloud,
            m3c2: None,
            m3c2_last: M3c2Params::default(),
        }
    }
}

pub(super) struct C2cRun {
    pub job: FileJob<nebula_core::Result<C2cOutcome>>,
    pub cancel: CancelToken,
    pub done: Arc<AtomicU64>,
    pub work: Arc<C2cWork>,
    pub created: i64,
    /// Run that Recompute replaces on success.
    pub replaces: Option<u64>,
    /// Points the progress counts to, measured once at start.
    total: u64,
}

impl NebulaApp {
    /// Opens the dialog: compared = the selected cloud, reference = the
    /// first other open cloud.
    pub(super) fn open_c2c_dialog(&mut self, m3c2: bool) {
        let compared = self
            .scene
            .selected()
            .or(self.scene.clouds.first())
            .map(|cloud| cloud.persistent_cloud_id);
        let dialog = &mut self.c2c_dialog;
        dialog.open = true;
        dialog.m3c2_last = dialog.m3c2.unwrap_or(dialog.m3c2_last);
        dialog.m3c2 = m3c2.then_some(dialog.m3c2_last);
        dialog.compared = compared;
        dialog.reference = self
            .scene
            .clouds
            .iter()
            .map(|cloud| cloud.persistent_cloud_id)
            .find(|id| Some(*id) != compared);
    }

    /// Why the dialog's choices cannot run, as the primary's hover.
    fn c2c_reason(&self, params: &C2cParams) -> Result<(), String> {
        if self.c2c_run.is_some() {
            return Err("A distance job is running".to_owned());
        }
        let open = |id| {
            self.scene
                .clouds
                .iter()
                .find(|cloud| cloud.persistent_cloud_id == id)
        };
        let (Some(compared), Some(_)) = (open(params.compared), open(params.reference)) else {
            return Err("Choose two different clouds".to_owned());
        };
        if params.compared == params.reference {
            return Err("Choose two different clouds".to_owned());
        }
        if params.coverage == Coverage::Selection {
            let on_compared = self
                .scene
                .selection
                .and_then(|id| self.scene.edits.spec(id))
                .is_some_and(|(cloud, _)| cloud == params.compared);
            if !on_compared {
                return Err(format!("Select points on {} first", compared.name));
            }
            let complete = self
                .scene
                .selection
                .and_then(|id| self.scene.edits.count(id))
                .is_some_and(|(_, complete)| complete);
            if !complete {
                return Err("Wait for the selection to finish".to_owned());
            }
        }
        let sizes = params
            .m3c2
            .is_some_and(|m| m.normal_scale <= 0.0 || m.diameter <= 0.0 || m.core_spacing <= 0.0);
        if sizes {
            return Err("Sizes must be positive".to_owned());
        }
        Ok(())
    }

    /// The work for the dialog's choices, or the primary's hover reason.
    pub(super) fn c2c_work(&self, params: C2cParams) -> Result<C2cWork, String> {
        self.c2c_reason(&params)?;
        let side = |id| {
            let cloud = self
                .scene
                .clouds
                .iter()
                .find(|cloud| cloud.persistent_cloud_id == id)?;
            let octree = self.octrees.get(&cloud.key)?.clone();
            Some((cloud.key, C2cSide::of(cloud, octree)))
        };
        let (Some((compared_key, compared)), Some((reference_key, reference))) =
            (side(params.compared), side(params.reference))
        else {
            return Err("Choose two different clouds".to_owned());
        };
        let keep = (params.coverage == Coverage::Selection)
            .then(|| self.scene.selection.and_then(|id| self.scene.edits.get(id)))
            .flatten()
            .map(|edit| Arc::new(edit.layer.members));
        let (loaded, path) = if params.coverage == Coverage::VisiblePart {
            let loaded = |key| {
                self.engine
                    .as_ref()
                    .map_or_else(Vec::new, |engine| engine.loaded_nodes(key))
            };
            (Some((loaded(compared_key), loaded(reference_key))), None)
        } else {
            let dir = std::env::temp_dir().join("cirrus-fields");
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64);
            (None, Some(c2c_job::field_path(&dir, params.kind(), ms)))
        };
        Ok(C2cWork {
            params,
            compared,
            reference,
            keep,
            loaded,
            path,
        })
    }

    pub(super) fn start_c2c(&mut self, ctx: &egui::Context, work: C2cWork, replaces: Option<u64>) {
        if let Some(dir) = work.path.as_deref().and_then(Path::parent) {
            if let Err(error) = std::fs::create_dir_all(dir) {
                self.transient_error = Some(format!("Distance job failed: {error}"));
                return;
            }
        }
        let name = format!(
            "{} · {} to {}",
            work.params.kind(),
            work.compared.name,
            work.reference.name
        );
        let total = work.total();
        let work = Arc::new(work);
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicU64::new(0));
        let (job_work, token, counter) = (work.clone(), cancel.clone(), done.clone());
        let repaint = ctx.clone();
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || Ok(c2c_job::run(&job_work, &token, &counter)),
        ) {
            Ok(job) => {
                self.jobs.insert(
                    C2C_JOB,
                    JobStatus {
                        name,
                        fraction: Some(0.0),
                        message: format!("0 of {} points", format_count(total)),
                    },
                );
                self.c2c_run = Some(C2cRun {
                    job,
                    cancel,
                    done,
                    work,
                    created: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64),
                    replaces,
                    total,
                });
                self.transient_error = None;
            }
            Err(error) => self.transient_error = Some(format!("Distance job failed: {error}")),
        }
    }

    /// Each frame: JobStatus fraction from `done`/`total`; on Ok add_run,
    /// show_field, select the run row and open Charts, status line.
    pub(super) fn poll_c2c_job(&mut self) {
        let Some(run) = self.c2c_run.as_mut() else {
            return;
        };
        let Some(result) = run.job.poll() else {
            let done = run.done.load(Ordering::Relaxed);
            let cancelling = run.cancel.load(Ordering::Relaxed);
            if let Some(status) = self.jobs.get_mut(&C2C_JOB) {
                status.fraction = Some(done as f32 / run.total.max(1) as f32);
                if !cancelling {
                    status.message = format!(
                        "{} of {} points",
                        format_count(done),
                        format_count(run.total)
                    );
                }
            }
            return;
        };
        let run = self.c2c_run.take().expect("polled above");
        self.jobs.remove(&C2C_JOB);
        let outcome = match result {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(nebula_core::Error::Cancelled)) => {
                self.edit_tool.message = Some("Distance job cancelled.".to_owned());
                return;
            }
            Ok(Err(error)) => {
                self.transient_error = Some(format!("Distance job failed: {error}"));
                return;
            }
            Err(error) => {
                self.transient_error = Some(format!("Distance job failed: {error}"));
                return;
            }
        };
        let (record, field) = c2c_job::records(&run.work, &outcome, run.created);
        self.scene.drop_previews(run.work.params.compared);
        let id = self.scene.add_run(record, vec![field]);
        if let Some(old) = run.replaces {
            self.scene.replace_run(id, old);
        }
        let field = self.scene.analysis.fields.iter().find(|f| f.run == id);
        let fields = &self.scene.analysis.fields;
        self.field_previews
            .retain(|field, _| fields.iter().any(|f| f.id == *field));
        if let Some(field) = field.map(|f| f.id) {
            if let Some(preview) = outcome.preview {
                self.field_previews.insert(field, Arc::new(preview));
            }
            // The compared cloud may have closed meanwhile; the run stays.
            let _ = self.scene.show_field(field);
        }
        self.results_selected = vec![ResultRow::Analysis(id)];
        self.charts = Some(String::new());
        let (s, p) = (&outcome.summary, &run.work.params);
        self.edit_tool.message = Some(if p.m3c2.is_some() {
            format!(
                "M3C2 done: {:.1} % significant, LoD95 {} mm.",
                s.significant * 100.0,
                mm(s.lod_median)
            )
        } else {
            format!(
                "C2C done: RMS {} mm, {:.1} % within ±{} mm.",
                mm(s.rms),
                s.within * 100.0,
                mm(p.tolerance)
            )
        });
    }

    pub(super) fn save_analysis_report(&mut self, id: u64, folder: &Path) {
        let report = self
            .scene
            .analysis
            .runs
            .iter()
            .find(|run| run.id == id)
            .and_then(|run| {
                c2c_job::report(run)
                    .or_else(|| crate::flatness_job::report(run))
                    .or_else(|| crate::planes_job::report(run))
                    .or_else(|| crate::thin_job::report(run))
                    .or_else(|| crate::features_job::report(run))
                    .or_else(|| crate::clutter_job::report(run))
            });
        let Some(report) = report else {
            self.transient_error = Some(format!(
                "Report not saved: analysis run #{id} no longer exists."
            ));
            return;
        };
        if let Err(error) = report.write(folder) {
            self.transient_error = Some(format!("Report not saved: {error}"));
            return;
        }
        let cores = self
            .scene
            .analysis
            .fields
            .iter()
            .find(|field| field.run == id && !field.path.is_empty())
            .map(|field| c2c_job::cores_path(Path::new(&field.path)))
            .filter(|cores| cores.is_file());
        if let Some(cores) = cores {
            if let Err(error) = std::fs::copy(&cores, folder.join("core_points.csv")) {
                self.transient_error = Some(format!("Report not saved: {error}"));
            }
        }
    }

    pub(super) fn c2c_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.c2c_dialog.open {
            return;
        }
        let dialog = &self.c2c_dialog;
        let params = match (dialog.compared, dialog.reference) {
            (Some(compared), Some(reference)) => Some(C2cParams {
                compared,
                reference,
                cutoff: dialog.cutoff,
                tolerance: dialog.tolerance / 1000.0,
                coverage: dialog.coverage,
                m3c2: dialog.m3c2.map(|m| M3c2Params {
                    max_depth: dialog.cutoff,
                    ..m
                }),
            }),
            _ => None,
        };
        let state = params.as_ref().map_or_else(
            || Err("Choose two different clouds".to_owned()),
            |params| self.c2c_reason(params),
        );
        let clouds: Vec<(u64, String, u64)> = self
            .scene
            .clouds
            .iter()
            .map(|c| (c.persistent_cloud_id, c.name.clone(), c.metadata.points))
            .collect();
        let points = clouds
            .iter()
            .find(|(id, ..)| Some(*id) == dialog.compared)
            .map_or(0, |(.., points)| *points);
        let cost = if dialog.coverage == Coverage::VisiblePart {
            "Preview of loaded nodes, not saved".to_owned()
        } else {
            // One f32 per compared point.
            format!("Writes {}", bytes_text(points as f64 * 4.0))
        };
        // Esc closes the window unless it only ends a text edit or a popup.
        let mut close = !self.modal_open()
            && !ctx.wants_keyboard_input()
            && !self.popup_open(ctx)
            && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let mut compute = false;
        let dialog = &mut self.c2c_dialog;
        let title = if dialog.m3c2.is_some() {
            "M3C2 distance"
        } else {
            "Cloud-to-cloud distance"
        };
        egui::Window::new(title)
            .id(egui::Id::new("c2c_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                dialog_title(ui, icons::CLOUD_DISTANCE, title);
                let name = |id: Option<u64>| {
                    clouds
                        .iter()
                        .find(|(c, ..)| Some(*c) == id)
                        .map_or(String::new(), |(_, name, _)| name.clone())
                };
                egui::Grid::new("c2c_parameters").show(ui, |ui| {
                    for (label, chosen) in [
                        ("Compared", &mut dialog.compared),
                        ("Reference", &mut dialog.reference),
                    ] {
                        ui.label(label);
                        egui::ComboBox::from_id_salt(("c2c", label))
                            .selected_text(name(*chosen))
                            .show_ui(ui, |ui| {
                                for (id, name, _) in &clouds {
                                    ui.selectable_value(chosen, Some(*id), name);
                                }
                            });
                        ui.end_row();
                    }
                    ui.label("");
                    if ui.button("Swap").clicked() {
                        std::mem::swap(&mut dialog.compared, &mut dialog.reference);
                    }
                    ui.end_row();
                    ui.label("Method");
                    let mut m3c2 = dialog.m3c2.is_some();
                    egui::ComboBox::from_id_salt("c2c_method")
                        .selected_text(if m3c2 { "M3C2" } else { "Nearest point" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut m3c2, false, "Nearest point");
                            ui.selectable_value(&mut m3c2, true, "M3C2");
                        });
                    match (m3c2, dialog.m3c2) {
                        (true, None) => dialog.m3c2 = Some(dialog.m3c2_last),
                        (false, Some(last)) => {
                            dialog.m3c2_last = last;
                            dialog.m3c2 = None;
                        }
                        _ => {}
                    }
                    ui.end_row();
                    ui.label(if m3c2 { "Max depth" } else { "Cutoff" });
                    ui.add(
                        egui::DragValue::new(&mut dialog.cutoff)
                            .range(0.001..=100.0)
                            .speed(0.001)
                            .fixed_decimals(3),
                    );
                    ui.label("m");
                    ui.end_row();
                    if let Some(m) = dialog.m3c2.as_mut() {
                        for (label, value) in [
                            ("Normal scale", &mut m.normal_scale),
                            ("Cylinder diameter", &mut m.diameter),
                            ("Core spacing", &mut m.core_spacing),
                        ] {
                            ui.label(label);
                            ui.add(
                                egui::DragValue::new(value)
                                    .range(0.0..=100.0)
                                    .speed(0.001)
                                    .fixed_decimals(3),
                            );
                            ui.label("m");
                            ui.end_row();
                        }
                        ui.label("Registration error");
                        let mut error = m.registration_error * 1000.0;
                        ui.add(
                            egui::DragValue::new(&mut error)
                                .range(0.0..=10_000.0)
                                .speed(0.1)
                                .fixed_decimals(1),
                        );
                        m.registration_error = error / 1000.0;
                        ui.label("mm");
                        ui.end_row();
                    } else {
                        ui.label("Tolerance");
                        ui.add(
                            egui::DragValue::new(&mut dialog.tolerance)
                                .range(0.1..=10_000.0)
                                .speed(0.1)
                                .fixed_decimals(1),
                        );
                        ui.label("mm");
                        ui.end_row();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Applies to");
                    for coverage in [
                        Coverage::VisiblePart,
                        Coverage::Selection,
                        Coverage::WholeCloud,
                    ] {
                        ui.radio_value(&mut dialog.coverage, coverage, coverage.label());
                    }
                });
                ui.label(
                    egui::RichText::new(&cost)
                        .size(theme::COUNT_TEXT)
                        .color(theme::INK_3),
                );
                ui.add_space(theme::DIALOG_PADDING.into());
                match footer(
                    ui,
                    &Footer {
                        note: Some("Result becomes a scalar field"),
                        secondary: &[],
                        cancel: true,
                        primary: "Compute distances",
                        primary_state: state.as_ref().map(|_| ()).map_err(String::as_str),
                        primary_hint: None,
                        destructive: false,
                    },
                ) {
                    Some(DialogChoice::Primary) => compute = true,
                    Some(_) => close = true,
                    None => {}
                }
            });
        if close {
            self.c2c_dialog.open = false;
        }
        if let (true, Some(params)) = (compute, params) {
            match self.c2c_work(params) {
                Ok(work) => self.start_c2c(ctx, work, None),
                Err(reason) => self.transient_error = Some(reason),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use egui_kittest::kittest::{NodeT, Queryable};
    use glam::DVec3;

    use super::*;
    use crate::app::tests::app_harness;
    use crate::commands::Command;
    use crate::test_support::{corner_lattice, lattice_cloud};

    type Harness = egui_kittest::Harness<'static, NebulaApp>;

    /// Clouds 1 and 2 on the corner lattice, cloud 1 raised 0.01 m and selected.
    fn two_clouds(dir: &Path) -> Harness {
        open_dialog(dir, Command::CloudToCloud, &corner_lattice())
    }

    fn open_dialog(dir: &Path, command: Command, lattice: &[[f64; 3]]) -> Harness {
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.clouds.clear();
        for id in [1, 2] {
            let (mut cloud, octree) = lattice_cloud(dir, id, lattice);
            if id == 1 {
                cloud.view.transform.translation += DVec3::new(0.0, 0.0, 0.01);
            }
            app.octrees.insert(cloud.key, octree);
            app.scene.add_cloud(cloud).unwrap();
        }
        let key = app.scene.clouds[0].key;
        app.scene.select_only(key);
        harness.run();
        let ctx = harness.ctx.clone();
        harness.state_mut().run_command(&ctx, command);
        harness.run();
        harness
    }

    fn hover_reason(harness: &mut Harness, reason: &str) {
        let button = harness.get_by_label("Compute distances");
        assert!(button.accesskit_node().is_disabled());
        button.hover();
        harness.run();
        harness.get_by_label(reason);
    }

    #[test]
    fn dialog_defaults_and_states() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two_clouds(dir.path());
        harness.get_by_value("0.100");
        harness.get_by_value("5.0");
        let dialog = &harness.state().c2c_dialog;
        assert_eq!((dialog.compared, dialog.reference), (Some(1), Some(2)));
        assert_eq!(dialog.coverage, Coverage::WholeCloud);
        assert!(harness
            .get_by_label("Whole cloud")
            .accesskit_node()
            .toggled()
            .is_some_and(|t| t == egui::accesskit::Toggled::True));
        harness.get_by_label_contains("Writes ");
        harness.get_by_label("Result becomes a scalar field");
        assert!(!harness
            .get_by_label("Compute distances")
            .accesskit_node()
            .is_disabled());

        harness.state_mut().c2c_dialog.reference = Some(1);
        harness.run();
        hover_reason(&mut harness, "Choose two different clouds");

        harness.state_mut().c2c_dialog.reference = Some(2);
        harness.get_by_label("Selection").click();
        harness.run();
        hover_reason(&mut harness, "Select points on cloud 1 first");

        harness.get_by_label("Visible part").click();
        harness.run();
        harness.get_by_label("Preview of loaded nodes, not saved");
    }

    #[test]
    #[ignore]
    fn snapshot_c2c_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two_clouds(dir.path());
        harness.snapshot_options(
            "c2c_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_m3c2_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = m3c2_harness(dir.path());
        harness.snapshot_options(
            "m3c2_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn whole_cloud_job_adds_a_run_and_shows_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two_clouds(dir.path());
        harness.get_by_label("Compute distances").click();
        harness.step();
        assert!(harness.state().c2c_run.is_some());
        let start = Instant::now();
        while harness.state().c2c_run.is_some() {
            assert!(
                start.elapsed().as_secs() < 300,
                "distance job did not finish"
            );
            std::thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        let app = harness.state();
        let analysis = &app.scene.analysis;
        assert_eq!(analysis.runs.len(), 1);
        assert_eq!(analysis.fields.len(), 1);
        let (run, field) = (&analysis.runs[0], &analysis.fields[0]);
        assert!(Path::new(&field.path).is_file(), "{}", field.path);
        assert_eq!(analysis.shown[&1].field, field.id);
        assert_eq!(app.results_selected, [ResultRow::Analysis(run.id)]);
        assert!(app.charts.is_some());
        let message = app.edit_tool.message.clone().unwrap();
        assert!(message.starts_with("C2C done: RMS 10.0 mm"), "{message}");
        assert!(!app.jobs.contains_key(&C2C_JOB));
        let _ = std::fs::remove_file(&field.path);
        let at = harness
            .state()
            .dock
            .find_tab(&crate::app::Panel::Results)
            .unwrap();
        harness.state_mut().dock.set_active_tab(at);
        harness.run();
        harness.get_by_label("C2C · cloud 1 to cloud 2");
        harness.get_by_label("RMS 10.0 mm");
    }

    #[test]
    fn visible_part_preview_replaces_the_last() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two_clouds(dir.path());
        let run_once = |harness: &mut Harness, coverage| {
            let app = harness.state_mut();
            let params = C2cParams {
                compared: 1,
                reference: 2,
                cutoff: 0.1,
                tolerance: 0.005,
                coverage,
                m3c2: None,
            };
            let mut work = app.c2c_work(params).unwrap();
            if coverage == Coverage::VisiblePart {
                // The lattice fits the root node.
                let names = |c: &C2cSide| vec![c.octree.node_name(c.octree.root())];
                work.loaded = Some((names(&work.compared), names(&work.reference)));
            }
            let ctx = harness.ctx.clone();
            harness.state_mut().start_c2c(&ctx, work, None);
            let start = Instant::now();
            while harness.state().c2c_run.is_some() {
                assert!(start.elapsed().as_secs() < 300, "job did not finish");
                std::thread::sleep(Duration::from_millis(10));
                harness.state_mut().poll_c2c_job();
            }
        };
        run_once(&mut harness, Coverage::VisiblePart);
        run_once(&mut harness, Coverage::VisiblePart);
        let app = harness.state();
        let analysis = &app.scene.analysis;
        assert_eq!((analysis.runs.len(), analysis.fields.len()), (1, 1));
        let field = &analysis.fields[0];
        assert_eq!(field.path, "");
        assert_eq!(app.field_previews.keys().collect::<Vec<_>>(), [&field.id]);
        run_once(&mut harness, Coverage::WholeCloud);
        let app = harness.state();
        assert!(app
            .scene
            .analysis
            .fields
            .iter()
            .all(|f| f.coverage == Coverage::WholeCloud));
        assert!(app.field_previews.is_empty());
        for field in &app.scene.analysis.fields {
            let _ = std::fs::remove_file(&field.path);
        }
    }

    /// Starts `work` and polls until the job ends.
    fn finish(harness: &mut Harness, work: C2cWork, replaces: Option<u64>) {
        let ctx = harness.ctx.clone();
        harness.state_mut().start_c2c(&ctx, work, replaces);
        let start = Instant::now();
        while harness.state().c2c_run.is_some() {
            assert!(start.elapsed().as_secs() < 300, "job did not finish");
            std::thread::sleep(Duration::from_millis(10));
            harness.state_mut().poll_c2c_job();
        }
    }

    fn whole_cloud() -> C2cParams {
        C2cParams {
            compared: 1,
            reference: 2,
            cutoff: 0.1,
            tolerance: 0.005,
            coverage: Coverage::WholeCloud,
            m3c2: None,
        }
    }

    #[test]
    fn recompute_reruns_a_stale_c2c() {
        use crate::app::results_panel::row_text;
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two_clouds(dir.path());
        let work = harness.state().c2c_work(whole_cloud()).unwrap();
        finish(&mut harness, work, None);
        let app = harness.state_mut();
        let (old_run, old_field) = {
            let analysis = &app.scene.analysis;
            (analysis.runs[0].id, analysis.fields[0].clone())
        };
        app.scene.clouds[0].view.transform.translation += DVec3::new(0.0, 0.0, 0.01);
        let row = ResultRow::Analysis(old_run);
        assert_eq!(row_text(&app.scene, row).unwrap().1, "Not current");
        let work = app.recompute_state(old_run).unwrap();
        finish(&mut harness, work, Some(old_run));
        let app = harness.state_mut();
        let analysis = &app.scene.analysis;
        assert_eq!((analysis.runs.len(), analysis.fields.len()), (1, 1));
        let (run, field) = (analysis.runs[0].id, analysis.fields[0].clone());
        assert_ne!(run, old_run);
        assert_ne!(field.id, old_field.id);
        let row = ResultRow::Analysis(run);
        assert_eq!(row_text(&app.scene, row).unwrap().1, "RMS 20.0 mm");
        assert!(app.scene.undo());
        let mut runs: Vec<u64> = app.scene.analysis.runs.iter().map(|r| r.id).collect();
        runs.sort();
        assert_eq!(runs, [old_run, run]);
        for path in [old_field.path, field.path] {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Compared and reference on one flat 1 cm lattice over 1 m², z = 0;
    /// cloud 1 raised 0.01 m.
    fn flat_lattice() -> Vec<[f64; 3]> {
        let steps = || (0..100).map(|i| (f64::from(i) + 0.5) * 0.01);
        steps()
            .flat_map(|x| steps().map(move |y| [x, y, 0.0]))
            .collect()
    }

    fn m3c2_harness(dir: &Path) -> Harness {
        open_dialog(dir, Command::M3c2, &flat_lattice())
    }

    #[test]
    fn m3c2_dialog_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = m3c2_harness(dir.path());
        assert!(harness.query_all_by_label("M3C2 distance").count() > 0);
        harness.get_by_label("Method");
        harness.get_by_value("M3C2");
        harness.get_by_label("Max depth");
        // Max depth and Cylinder diameter both read 0.100.
        assert_eq!(harness.query_all_by_value("0.100").count(), 2);
        for value in ["0.200", "0.050", "0.0"] {
            harness.get_by_value(value);
        }
        for label in ["Normal scale", "Cylinder diameter", "Core spacing"] {
            harness.get_by_label(label);
        }
        harness.get_by_label("Registration error");
        assert!(harness.query_by_label("Tolerance").is_none());

        harness.get_by_value("M3C2").click();
        harness.run();
        harness.get_by_label("Nearest point").click();
        harness.run();
        harness.get_by_label("Cutoff");
        harness.get_by_label("Tolerance");
        assert!(
            harness
                .query_all_by_label("Cloud-to-cloud distance")
                .count()
                > 0
        );

        harness.state_mut().c2c_dialog.m3c2 = Some(M3c2Params {
            core_spacing: 0.0,
            ..M3c2Params::default()
        });
        harness.run();
        hover_reason(&mut harness, "Sizes must be positive");
    }

    #[test]
    fn m3c2_job_adds_a_run_and_shows_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = m3c2_harness(dir.path());
        harness.get_by_label("Compute distances").click();
        harness.step();
        assert!(harness.state().c2c_run.is_some());
        let start = Instant::now();
        while harness.state().c2c_run.is_some() {
            assert!(start.elapsed().as_secs() < 300, "job did not finish");
            std::thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        let app = harness.state();
        let analysis = &app.scene.analysis;
        assert_eq!((analysis.runs.len(), analysis.fields.len()), (1, 1));
        let (run, field) = (&analysis.runs[0], &analysis.fields[0]);
        assert_eq!(run.kind, "M3C2");
        assert!(field.lod.is_some());
        let message = app.edit_tool.message.clone().unwrap();
        assert!(
            message.starts_with("M3C2 done: 100.0 % significant"),
            "{message}"
        );
        let cores = c2c_job::cores_path(Path::new(&field.path));
        for path in [Path::new(&field.path), &cores] {
            let _ = std::fs::remove_file(path);
        }
        let at = harness
            .state()
            .dock
            .find_tab(&crate::app::Panel::Results)
            .unwrap();
        harness.state_mut().dock.set_active_tab(at);
        harness.run();
        harness.get_by_label("M3C2 · cloud 1 to cloud 2");
        assert!(
            crate::c2c_job::charts(&harness.state().scene.analysis.runs[0])
                .is_some_and(|charts| charts.iter().any(|c| c.title == "M3C2 distance"))
        );
    }

    #[test]
    fn recompute_reruns_a_stale_m3c2() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = m3c2_harness(dir.path());
        let params = C2cParams {
            m3c2: Some(M3c2Params::default()),
            ..whole_cloud()
        };
        let work = harness.state().c2c_work(params).unwrap();
        finish(&mut harness, work, None);
        let app = harness.state_mut();
        let old_run = app.scene.analysis.runs[0].id;
        app.scene.clouds[0].view.transform.translation += DVec3::new(0.0, 0.0, 0.01);
        let work = app.recompute_state(old_run).unwrap();
        assert!(work.params.m3c2.is_some());
        finish(&mut harness, work, Some(old_run));
        let analysis = &harness.state().scene.analysis;
        assert_eq!(analysis.runs.len(), 1);
        assert_ne!(analysis.runs[0].id, old_run);
        assert_eq!(analysis.runs[0].kind, "M3C2");
        for field in &analysis.fields {
            let _ = std::fs::remove_file(&field.path);
            let _ = std::fs::remove_file(c2c_job::cores_path(Path::new(&field.path)));
        }
    }

    #[test]
    fn recompute_states() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two_clouds(dir.path());
        let work = harness.state().c2c_work(whole_cloud()).unwrap();
        finish(&mut harness, work, None);
        let app = harness.state_mut();
        let id = app.scene.analysis.runs[0].id;
        let _ = std::fs::remove_file(&app.scene.analysis.fields[0].path);
        assert!(app.recompute_state(id).is_ok());

        let run = &mut app.scene.analysis.runs[0];
        let params = run.params.clone();
        run.params = serde_json::to_value(C2cParams {
            coverage: Coverage::Selection,
            m3c2: None,
            ..whole_cloud()
        })
        .unwrap();
        app.scene.clouds[0].view.transform.translation += DVec3::new(0.0, 0.0, 0.01);
        assert_eq!(
            app.recompute_state(id).err().as_deref(),
            Some("Select points on cloud 1 first")
        );

        let run = &mut app.scene.analysis.runs[0];
        run.params = params;
        run.kind = "Test".to_owned();
        assert_eq!(
            app.recompute_state(id).err().as_deref(),
            Some("Recompute is not available for Test yet")
        );

        app.scene.analysis.runs[0].kind = "C2C".to_owned();
        let key = app.scene.clouds[1].key;
        app.scene.remove_cloud(key);
        assert_eq!(
            app.recompute_state(id).err().as_deref(),
            Some("Open cloud 2 first")
        );
    }

    fn fake_run(app: &NebulaApp, job: FileJob<nebula_core::Result<C2cOutcome>>) -> C2cRun {
        let params = C2cParams {
            compared: 1,
            reference: 2,
            cutoff: 0.1,
            tolerance: 0.005,
            coverage: Coverage::WholeCloud,
            m3c2: None,
        };
        C2cRun {
            job,
            cancel: Arc::new(AtomicBool::new(false)),
            done: Arc::new(AtomicU64::new(0)),
            work: Arc::new(app.c2c_work(params).unwrap()),
            created: 0,
            replaces: None,
            total: 1,
        }
    }

    #[test]
    fn cancelled_job_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two_clouds(dir.path());
        let job = FileJob::spawn(|| {}, || Ok(Err(nebula_core::Error::Cancelled))).unwrap();
        let cancelled = fake_run(harness.state(), job);
        let app = harness.state_mut();
        app.c2c_run = Some(cancelled);
        app.jobs.insert(
            C2C_JOB,
            JobStatus {
                name: String::new(),
                fraction: None,
                message: String::new(),
            },
        );
        let start = Instant::now();
        while harness.state().c2c_run.is_some() {
            assert!(start.elapsed().as_secs() < 300);
            std::thread::sleep(Duration::from_millis(10));
            harness.state_mut().poll_c2c_job();
        }
        let app = harness.state();
        assert!(app.scene.analysis.runs.is_empty());
        assert!(!app.jobs.contains_key(&C2C_JOB));
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Distance job cancelled.")
        );

        // A job that never finishes on its own until the test ends.
        let (sender, receiver) = std::sync::mpsc::channel::<()>();
        let job = FileJob::spawn(
            || {},
            move || {
                let _ = receiver.recv();
                Ok(Err(nebula_core::Error::Cancelled))
            },
        )
        .unwrap();
        let running = fake_run(harness.state(), job);
        let token = running.cancel.clone();
        let app = harness.state_mut();
        app.c2c_run = Some(running);
        app.jobs.insert(
            C2C_JOB,
            JobStatus {
                name: String::new(),
                fraction: None,
                message: String::new(),
            },
        );
        app.cancel_job(C2C_JOB);
        assert!(token.load(Ordering::Relaxed));
        assert_eq!(app.jobs[&C2C_JOB].message, "Cancelling distance job");
        app.poll_c2c_job();
        assert_eq!(app.jobs[&C2C_JOB].message, "Cancelling distance job");
        drop(sender);
    }
}
