//! Analyse → Geometric features: the dialog and the job.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use cirrus_core::features::Feature;
use cirrus_core::CancelToken;
use eframe::egui;

use super::dialogs::{dialog_title, footer, DialogChoice, Footer};
use super::results_panel::ResultRow;
use super::thin_dialog::finest_spacing;
use super::{format_count, CirrusApp, JobStatus, FEATURES_JOB};
use crate::c2c_job::C2cSide;
use crate::features_job::{self, FeatParams, FeatSummary, FeatWork};
use crate::open_jobs::FileJob;
use crate::scene::CloudState;
use crate::{icons, theme};

/// Above this many estimated neighbours per point the dialog warns.
const NEIGHBOURS_WARN: f64 = 500.0;

pub(super) struct FeaturesDialog {
    pub open: bool,
    /// Scene metres.
    pub radius: f64,
    pub wanted: Vec<Feature>,
}

impl Default for FeaturesDialog {
    fn default() -> Self {
        FeaturesDialog {
            open: false,
            radius: 0.05,
            wanted: Feature::ALL.to_vec(),
        }
    }
}

pub(super) struct FeatRun {
    pub job: FileJob<cirrus_core::Result<FeatSummary>>,
    pub cancel: CancelToken,
    pub done: Arc<AtomicU64>,
    pub work: Arc<FeatWork>,
    pub created: i64,
}

/// 12 finest level spacings in scene metres, to the centimetre, at least 1 cm:
/// some 30 to 100 neighbours on a real scan.
fn default_radius(cloud: &CloudState) -> f64 {
    ((12.0 * finest_spacing(cloud) * 100.0).round() / 100.0).max(0.01)
}

/// `π · (radius / spacing)² / 10`, spacing the finest level spacing in scene
/// metres.
fn estimated_neighbours(cloud: &CloudState, radius: f64) -> f64 {
    // shortcut: the /10 is calibrated on one SLAM cloud (6.4 real at 4.7
    // spacings, 44 at 11.8); recalibrate on other scanners.
    std::f64::consts::PI * (radius / finest_spacing(cloud)).powi(2) / 10.0
}

impl CirrusApp {
    /// The command's state.
    pub(super) fn features_reason(&self) -> Result<(), &'static str> {
        if self.features_run.is_some() {
            return Err("Geometric features are running");
        }
        if self.scene.selected().is_none() {
            return Err("Select a cloud first");
        }
        Ok(())
    }

    fn has_intensity(&self, cloud: &CloudState) -> bool {
        (self.octrees.get(&cloud.key)).is_some_and(|o| o.layout().intensity.is_some())
    }

    pub(super) fn open_features_dialog(&mut self) {
        if let Some(cloud) = self.scene.selected() {
            self.features_dialog.radius = default_radius(cloud);
        }
        self.features_dialog.open = true;
    }

    /// The dialog's work without field paths, or the primary's disabled hover.
    pub(super) fn features_work(&self) -> Result<FeatWork, String> {
        self.features_reason().map_err(str::to_owned)?;
        let first = || "Select a cloud first".to_owned();
        let cloud = self.scene.selected().ok_or_else(first)?;
        let octree = self.octrees.get(&cloud.key).ok_or_else(first)?.clone();
        let d = &self.features_dialog;
        if !(d.radius.is_finite() && d.radius > 0.0) {
            return Err("Radius must be positive".to_owned());
        }
        let intensity = self.has_intensity(cloud);
        let features: Vec<Feature> = Feature::ALL
            .into_iter()
            .filter(|f| d.wanted.contains(f))
            .filter(|&f| intensity || f != Feature::IntensityAnomaly)
            .collect();
        if features.is_empty() {
            return Err("Tick a feature".to_owned());
        }
        Ok(FeatWork {
            params: FeatParams {
                cloud: cloud.persistent_cloud_id,
                radius: d.radius,
                features,
                eye: self.scene.camera.origin().to_array(),
            },
            cloud: C2cSide::of(cloud, octree),
            stack: self.scene.edits.clone(),
            visible: self.scene.visible_classes().into_iter().collect(),
            clip: (cloud.view.clip)
                .filter(|clip| clip.active)
                .map(|clip| clip.cloud_clip()),
            paths: Vec::new(),
        })
    }

    pub(super) fn start_features(&mut self, ctx: &egui::Context, mut work: FeatWork) {
        let dir = std::env::temp_dir().join("cirrus-fields");
        if let Err(error) = std::fs::create_dir_all(&dir) {
            self.transient_error = Some(format!("Geometric features failed: {error}"));
            return;
        }
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        work.paths = features_job::field_paths(&dir, ms, work.params.features.len());
        let name = format!("Geometric features · {}", work.cloud.name);
        let total = work.total();
        let work = Arc::new(work);
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicU64::new(0));
        let (job_work, token, counter) = (work.clone(), cancel.clone(), done.clone());
        let repaint = ctx.clone();
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || Ok(features_job::run(&job_work, &token, &counter)),
        ) {
            Ok(job) => {
                self.jobs.insert(
                    FEATURES_JOB,
                    JobStatus {
                        name,
                        fraction: Some(0.0),
                        message: format!("0 of {} points", format_count(total)),
                    },
                );
                self.features_run = Some(FeatRun {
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
                self.transient_error = Some(format!("Geometric features failed: {error}"))
            }
        }
    }

    /// On Ok: add_run, show its first field, select the run row, status line.
    pub(super) fn poll_features_job(&mut self) {
        let Some(run) = self.features_run.as_mut() else {
            return;
        };
        let Some(result) = run.job.poll() else {
            let (done, total) = (run.done.load(Ordering::Relaxed), run.work.total());
            let cancelling = run.cancel.load(Ordering::Relaxed);
            if let Some(status) = self.jobs.get_mut(&FEATURES_JOB) {
                status.fraction = Some(done as f32 / total.max(1) as f32);
                if !cancelling {
                    status.message =
                        format!("{} of {} points", format_count(done), format_count(total));
                }
            }
            return;
        };
        let run = self.features_run.take().expect("polled above");
        self.jobs.remove(&FEATURES_JOB);
        let summary = match result {
            Ok(Ok(summary)) => summary,
            Ok(Err(cirrus_core::Error::Cancelled)) => {
                self.edit_tool.message = Some("Geometric features cancelled.".to_owned());
                return;
            }
            Ok(Err(error)) => {
                self.transient_error = Some(format!("Geometric features failed: {error}"));
                return;
            }
            Err(error) => {
                self.transient_error = Some(format!("Geometric features failed: {error}"));
                return;
            }
        };
        let (record, fields) = features_job::records(&run.work, &summary, run.created);
        let count = fields.len();
        let id = self.scene.add_run(record, fields);
        self.results_selected = vec![ResultRow::Analysis(id)];
        let first = (self.scene.analysis.fields.iter()).find(|f| f.run == id);
        if let Some(Err(error)) = first.map(|f| f.id).map(|f| self.scene.show_field(f)) {
            self.transient_error = Some(error);
        }
        self.edit_tool.message = Some(format!(
            "Geometric features done: {count} fields, {:.0} neighbours per point.",
            summary.mean_neighbours()
        ));
    }

    pub(super) fn features_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.features_dialog.open {
            return;
        }
        let state = self.features_work().map(|_| ());
        let cloud = self.scene.selected();
        let name = cloud.map_or_else(String::new, |c| c.name.clone());
        let intensity = cloud.is_some_and(|c| self.has_intensity(c));
        let estimate = cloud.map(|c| estimated_neighbours(c, self.features_dialog.radius));
        // Esc closes the window unless it only ends a text edit or a popup.
        let mut close = !self.modal_open()
            && !ctx.wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let mut start = false;
        let dialog = &mut self.features_dialog;
        egui::Window::new("Geometric features")
            .id(egui::Id::new("features_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                dialog_title(ui, icons::SHAPES, "Geometric features");
                egui::Grid::new("features_parameters").show(ui, |ui| {
                    ui.label("Cloud");
                    ui.label(&name);
                    ui.end_row();
                    ui.label("Radius");
                    ui.add(
                        egui::DragValue::new(&mut dialog.radius)
                            .range(0.001..=100.0)
                            .speed(0.001)
                            .fixed_decimals(3)
                            .suffix(" m"),
                    );
                    ui.end_row();
                    if let Some(n) = estimate {
                        ui.label("");
                        let text = format!("≈ {} neighbours per point", format_count(n as u64));
                        if n > NEIGHBOURS_WARN {
                            ui.colored_label(theme::WARNING, format!("{text}: slow"));
                        } else {
                            ui.label(egui::RichText::new(text).small().color(theme::INK_3));
                        }
                        ui.end_row();
                    }
                });
                ui.add_space(theme::DIALOG_PADDING.into());
                ui.columns(3, |columns| {
                    for (i, feature) in Feature::ALL.into_iter().enumerate() {
                        let ui = &mut columns[i * 3 / Feature::ALL.len()];
                        let enabled = intensity || feature != Feature::IntensityAnomaly;
                        let mut checked = enabled && dialog.wanted.contains(&feature);
                        let response = ui.add_enabled(
                            enabled,
                            egui::Checkbox::new(&mut checked, feature.name()),
                        );
                        if !enabled {
                            response.on_disabled_hover_text("No intensity in this cloud");
                        } else if response.changed() {
                            dialog.wanted.retain(|&f| f != feature);
                            if checked {
                                dialog.wanted.push(feature);
                            }
                        }
                    }
                });
                ui.add_space(theme::DIALOG_PADDING.into());
                match footer(
                    ui,
                    &Footer {
                        note: None,
                        secondary: &[],
                        cancel: true,
                        primary: "Run",
                        primary_state: state.as_ref().map(|_| ()).map_err(String::as_str),
                        primary_hint: None,
                        destructive: false,
                    },
                ) {
                    Some(DialogChoice::Primary) => start = true,
                    Some(_) => close = true,
                    None => {}
                }
            });
        if start {
            match self.features_work() {
                Ok(work) => {
                    self.start_features(ctx, work);
                    close = true;
                }
                Err(reason) => self.transient_error = Some(reason),
            }
        }
        if close {
            self.features_dialog.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::*;
    use crate::app::tests::app_harness;
    use crate::commands::Command;
    use crate::features_job::tests::floor;
    use crate::test_support::lattice_cloud;

    type Harness = egui_kittest::Harness<'static, CirrusApp>;

    /// Cloud 1, the floor lattice, selected; the dialog open.
    fn open(dir: &Path) -> Harness {
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.clouds.clear();
        let (cloud, octree) = lattice_cloud(dir, 1, &floor());
        app.octrees.insert(cloud.key, octree);
        let key = cloud.key;
        app.scene.add_cloud(cloud).unwrap();
        app.scene.select_only(key);
        harness.run();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::GeometricFeatures);
        harness.run();
        harness
    }

    fn finish(harness: &mut Harness) {
        let start = Instant::now();
        while harness.state().features_run.is_some() {
            assert!(start.elapsed().as_secs() < 30, "features did not finish");
            std::thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        harness.run();
    }

    fn checkbox<'a>(harness: &'a Harness, name: &'a str) -> egui_kittest::Node<'a> {
        harness
            .get_all_by_label(name)
            .find(|n| n.accesskit_node().role() == Role::CheckBox)
            .unwrap()
    }

    #[test]
    fn dialog_defaults_and_intensity_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let harness = open(dir.path());
        let app = harness.state();
        assert!(app.features_dialog.open);
        let cloud = app.scene.selected().unwrap();
        assert_eq!(app.features_dialog.radius, default_radius(cloud));
        // 12 spacings: some 45 neighbours, as measured on a SLAM scan.
        let n = estimated_neighbours(cloud, 12.0 * finest_spacing(cloud));
        assert!((n - 45.2).abs() < 0.1, "{n}");
        assert!(app.features_dialog.radius >= 0.01);
        assert!(checkbox(&harness, "Intensity anomaly")
            .accesskit_node()
            .is_disabled());
        assert!(!checkbox(&harness, "Planarity")
            .accesskit_node()
            .is_disabled());
        harness.get_by_label_contains("neighbours per point");
        let work = app.features_work().unwrap();
        assert_eq!(work.params.features.len(), 14);
        assert!(!work.params.features.contains(&Feature::IntensityAnomaly));
    }

    #[test]
    fn untick_all_disables_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = open(dir.path());
        harness.state_mut().features_dialog.wanted.clear();
        harness.run();
        assert_eq!(
            harness.state().features_work().err().as_deref(),
            Some("Tick a feature")
        );
    }

    #[test]
    fn job_adds_a_run_with_one_field_per_feature() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = open(dir.path());
        harness.state_mut().features_dialog.radius = 0.12;
        harness.run();
        let eye = harness.state().scene.camera.origin().to_array();
        harness
            .get_all_by_label("Run")
            .find(|n| n.accesskit_node().role() == Role::Button)
            .unwrap()
            .click();
        harness.step();
        finish(&mut harness);
        let app = harness.state();
        assert!(!app.features_dialog.open);
        assert!(!app.jobs.contains_key(&FEATURES_JOB));
        let runs = &app.scene.analysis.runs;
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].kind, features_job::KIND);
        let params: FeatParams = serde_json::from_value(runs[0].params.clone()).unwrap();
        assert_eq!(params.eye, eye);
        assert_eq!(app.results_selected, [ResultRow::Analysis(runs[0].id)]);
        let fields = &app.scene.analysis.fields;
        assert_eq!(fields.len(), 14);
        assert!(fields.iter().all(|f| Path::new(&f.path).is_file()));
        assert_eq!(app.scene.analysis.shown[&1].field, fields[0].id);
        let message = app.edit_tool.message.clone().unwrap();
        assert!(
            message.starts_with("Geometric features done: 14 fields"),
            "{message}"
        );
        let out = dir.path().join("report");
        std::fs::create_dir_all(&out).unwrap();
        let id = runs[0].id;
        harness.state_mut().save_analysis_report(id, &out);
        assert!(out.join("fields.csv").exists());
    }

    #[test]
    fn field_chooser_lists_every_feature() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = open(dir.path());
        harness.state_mut().features_dialog.radius = 0.12;
        let work = harness.state().features_work().unwrap();
        let ctx = harness.ctx.clone();
        harness.state_mut().start_features(&ctx, work);
        finish(&mut harness);
        let ids: Vec<u64> = (harness.state().scene.analysis.fields.iter())
            .map(|f| f.id)
            .collect();
        let last = *ids.last().unwrap();
        harness.state_mut().scene.show_field(last).unwrap();
        harness.run();
        assert_eq!(harness.state().scene.analysis.shown[&1].field, last);
        let names: Vec<String> = (harness.state().scene.analysis.fields.iter())
            .map(|f| f.name.clone())
            .collect();
        assert_eq!(names.len(), 14);
        assert!(names.contains(&"Point spacing (r=0.12 m)".to_owned()));
    }

    #[test]
    fn cancelled_job_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = open(dir.path());
        let work = harness.state().features_work().unwrap();
        let job = FileJob::spawn(|| {}, || Ok(Err(cirrus_core::Error::Cancelled))).unwrap();
        let app = harness.state_mut();
        app.features_run = Some(FeatRun {
            job,
            cancel: Arc::new(AtomicBool::new(false)),
            done: Arc::new(AtomicU64::new(0)),
            work: Arc::new(work),
            created: 0,
        });
        finish(&mut harness);
        let app = harness.state();
        assert!(app.scene.analysis.runs.is_empty());
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Geometric features cancelled.")
        );
    }
}
