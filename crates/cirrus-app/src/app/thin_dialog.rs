//! Edit → Thin overlaps: the dialog, the job and its pending selection.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use cirrus_core::edits::{FilterSpec, LayerKind, Members, SelectOp};
use cirrus_core::CancelToken;
use eframe::egui;
use glam::DVec4;

use super::dialogs::{dialog_title, footer, DialogChoice, Footer};
use super::{format_count, format_points, CirrusApp, JobStatus, THIN_JOB};
use crate::c2c_job::C2cSide;
use crate::open_jobs::FileJob;
use crate::scene::CloudState;
use crate::thin_job::{self, ThinParams, ThinSummary, ThinWork};
use crate::{icons, theme};

#[derive(Default)]
pub(super) struct ThinDialog {
    pub open: bool,
    /// Checked persistent cloud ids.
    pub against: Vec<u64>,
    /// Metres.
    pub voxel: f64,
}

pub(super) struct ThinRun {
    pub job: FileJob<cirrus_core::Result<(Members, ThinSummary)>>,
    pub cancel: CancelToken,
    /// Thinned points processed.
    pub done: Arc<AtomicU64>,
    pub work: Arc<ThinWork>,
    pub created: i64,
    total: u64,
}

/// The cloud's finest level spacing in world metres.
pub(super) fn finest_spacing(cloud: &CloudState) -> f64 {
    let m = &cloud.metadata;
    let to_world = crate::export::local_to_world(&cloud.view.transform, m.offset);
    m.level_spacing(m.hierarchy.depth) * DVec4::from_array(to_world[0]).truncate().length()
}

impl CirrusApp {
    /// The command's state.
    pub(super) fn thin_reason(&self) -> Result<(), &'static str> {
        if self.thin_run.is_some() {
            return Err("Overlap thinning is running");
        }
        if self.scene.clouds.len() < 2 {
            return Err("Open two clouds first");
        }
        Ok(())
    }

    /// Against = every other shown cloud; voxel = the finest spacing among
    /// the thinned and checked clouds.
    pub(super) fn open_thin_dialog(&mut self) {
        let thinned = self.scene.selected().map(|c| c.persistent_cloud_id);
        let against: Vec<u64> = (self.scene.clouds.iter())
            .filter(|c| Some(c.persistent_cloud_id) != thinned && self.scene.shown(c))
            .map(|c| c.persistent_cloud_id)
            .collect();
        let voxel = (self.scene.clouds.iter())
            .filter(|c| {
                Some(c.persistent_cloud_id) == thinned || against.contains(&c.persistent_cloud_id)
            })
            .map(finest_spacing)
            .fold(f64::INFINITY, f64::min);
        self.thin_dialog = ThinDialog {
            open: true,
            against,
            voxel: if voxel.is_finite() { voxel } else { 0.01 },
        };
    }

    /// The dialog's work, or the primary's disabled hover.
    pub(super) fn thin_work(&self) -> Result<ThinWork, String> {
        if self.thin_run.is_some() {
            return Err("Overlap thinning is running".to_owned());
        }
        let first = || "Select a cloud first".to_owned();
        let cloud = self.scene.selected().ok_or_else(first)?;
        let side = |c: &CloudState| Some(C2cSide::of(c, self.octrees.get(&c.key)?.clone()));
        let thinned = side(cloud).ok_or_else(first)?;
        let d = &self.thin_dialog;
        let id = cloud.persistent_cloud_id;
        let at = |c: &CloudState| c.persistent_cloud_id;
        let chosen: Vec<&CloudState> = (self.scene.clouds.iter())
            .filter(|c| at(c) != id && d.against.contains(&at(c)))
            .collect();
        let others: Vec<C2cSide> = chosen.iter().filter_map(|c| side(c)).collect();
        if others.is_empty() {
            return Err("Choose another cloud to compare".to_owned());
        }
        if !(d.voxel.is_finite() && d.voxel > 0.0) {
            return Err("Voxel size must be positive".to_owned());
        }
        let index = |key| self.scene.clouds.iter().position(|c| c.key == key);
        let before = chosen
            .iter()
            .filter(|c| index(c.key) < index(cloud.key))
            .count();
        Ok(ThinWork {
            params: ThinParams {
                cloud: id,
                against: others.iter().map(|o| o.id).collect(),
                voxel: d.voxel,
            },
            thinned,
            others,
            before,
        })
    }

    pub(super) fn start_thin(&mut self, ctx: &egui::Context, work: ThinWork) {
        let name = format!("Thin overlaps · {}", work.thinned.name);
        let total = work.thinned.octree.metadata().points;
        let work = Arc::new(work);
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicU64::new(0));
        let (job_work, token, counter) = (work.clone(), cancel.clone(), done.clone());
        let repaint = ctx.clone();
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || Ok(thin_job::run(&job_work, &token, &counter)),
        ) {
            Ok(job) => {
                self.jobs.insert(
                    THIN_JOB,
                    JobStatus {
                        name,
                        fraction: Some(0.0),
                        message: format!("0 of {} points", format_count(total)),
                    },
                );
                self.thin_run = Some(ThinRun {
                    job,
                    cancel,
                    done,
                    work,
                    created: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64),
                    total,
                });
                self.transient_error = None;
            }
            Err(error) => self.transient_error = Some(format!("Overlap thinning failed: {error}")),
        }
    }

    /// On Ok: add_run, seed the hits, pending selection of the overlap
    /// filter on the thinned cloud, status line.
    pub(super) fn poll_thin_job(&mut self) {
        let Some(run) = self.thin_run.as_mut() else {
            return;
        };
        let Some(result) = run.job.poll() else {
            let done = run.done.load(Ordering::Relaxed);
            let cancelling = run.cancel.load(Ordering::Relaxed);
            if let Some(status) = self.jobs.get_mut(&THIN_JOB) {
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
        let run = self.thin_run.take().expect("polled above");
        self.jobs.remove(&THIN_JOB);
        let (members, summary) = match result {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(cirrus_core::Error::Cancelled)) => {
                self.edit_tool.message = Some("Overlap thinning cancelled.".to_owned());
                return;
            }
            Ok(Err(error)) => {
                self.transient_error = Some(format!("Overlap thinning failed: {error}"));
                return;
            }
            Err(error) => {
                self.transient_error = Some(format!("Overlap thinning failed: {error}"));
                return;
            }
        };
        let record = thin_job::record(&run.work, &summary, run.created);
        let id = self.scene.add_run(record, Vec::new());
        let cloud = run.work.params.cloud;
        let Some(key) = (self.scene.clouds.iter())
            .find(|c| c.persistent_cloud_id == cloud)
            .map(|c| c.key)
        else {
            self.transient_error = Some("Overlap thinning failed: Cloud not open".to_owned());
            return;
        };
        let spec = FilterSpec::Overlap {
            voxel: run.work.params.voxel,
            run: id,
        };
        self.edit_jobs
            .seed_hits(cloud, spec.clone(), Arc::new(members));
        self.scene.select_only(key);
        match (self.scene).select(key, SelectOp::Add(LayerKind::Filter(spec)), true) {
            Ok(layer) => self.restart_selection(layer),
            Err(error) => {
                self.transient_error = Some(error);
                return;
            }
        }
        self.edit_tool.message = Some(format!(
            "Selected {} points in overlaps ({:.0} %)",
            format_points(summary.selected),
            thin_job::share(&summary)
        ));
    }

    pub(super) fn thin_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.thin_dialog.open {
            return;
        }
        let state = self.thin_work().map(|_| ());
        let thinned = self.scene.selected().map(|c| c.persistent_cloud_id);
        let name = self
            .scene
            .selected()
            .map_or_else(String::new, |cloud| cloud.name.clone());
        let others: Vec<(u64, String)> = (self.scene.clouds.iter())
            .filter(|c| Some(c.persistent_cloud_id) != thinned)
            .map(|c| (c.persistent_cloud_id, c.name.clone()))
            .collect();
        // Esc closes the window unless it only ends a text edit or a popup.
        let mut close = !self.modal_open()
            && !ctx.wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let mut start = false;
        let dialog = &mut self.thin_dialog;
        egui::Window::new("Thin overlaps")
            .id(egui::Id::new("thin_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                dialog_title(ui, icons::INTERSECT, "Thin overlaps");
                egui::Grid::new("thin_parameters").show(ui, |ui| {
                    ui.label("Thin");
                    ui.label(&name);
                    ui.end_row();
                    ui.label("Against");
                    ui.vertical(|ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                        for (id, name) in &others {
                            let mut checked = dialog.against.contains(id);
                            if ui.checkbox(&mut checked, name).changed() {
                                dialog.against.retain(|a| a != id);
                                if checked {
                                    dialog.against.push(*id);
                                }
                            }
                        }
                    });
                    ui.end_row();
                    ui.label("Voxel size");
                    let mut mm = dialog.voxel * 1000.0;
                    let drag = egui::DragValue::new(&mut mm)
                        .range(0.0..=10_000.0)
                        .speed(0.1)
                        .fixed_decimals(1);
                    if ui.add(drag).changed() {
                        dialog.voxel = mm / 1000.0;
                    }
                    ui.label("mm");
                    ui.end_row();
                });
                ui.add_space(theme::DIALOG_PADDING.into());
                match footer(
                    ui,
                    &Footer {
                        note: None,
                        secondary: &[],
                        cancel: true,
                        primary: "Select overlaps",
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
            match self.thin_work() {
                Ok(work) => {
                    self.start_thin(ctx, work);
                    close = true;
                }
                Err(reason) => self.transient_error = Some(reason),
            }
        }
        if close {
            self.thin_dialog.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT, Queryable};
    use glam::{DMat4, DVec3};

    use super::*;
    use crate::app::tests::app_harness;
    use crate::commands::Command;
    use crate::test_support::lattice_cloud;

    type Harness = egui_kittest::Harness<'static, CirrusApp>;

    /// A `step` lattice over `[from, from + 2]²` on z = 0.
    fn square(from: f64, step: f64) -> Vec<[f64; 3]> {
        let n = (2.0 / step).round() as usize;
        let at = |i: usize| from + (i as f64 + 0.5) * step;
        (0..n)
            .flat_map(|i| (0..n).map(move |j| [at(i), at(j), 0.0]))
            .collect()
    }

    /// Cloud 1 (2 cm over [0, 2]²) and cloud 2 (4 cm over [1, 3]²), cloud 2
    /// selected, the dialog open.
    fn two(dir: &Path) -> Harness {
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.clouds.clear();
        for (id, points) in [(1, square(0.0, 0.02)), (2, square(1.0, 0.04))] {
            let (cloud, octree) = lattice_cloud(dir, id, &points);
            app.octrees.insert(cloud.key, octree);
            app.scene.add_cloud(cloud).unwrap();
        }
        let key = app.scene.clouds[1].key;
        app.scene.select_only(key);
        harness.run();
        let ctx = harness.ctx.clone();
        harness.state_mut().run_command(&ctx, Command::ThinOverlaps);
        harness.run();
        harness
    }

    fn primary(harness: &Harness) -> egui_kittest::Node<'_> {
        harness
            .get_all_by_label("Select overlaps")
            .find(|n| n.accesskit_node().role() == Role::Button)
            .unwrap()
    }

    /// Runs the dialog's work to the end.
    fn thin(harness: &mut Harness, voxel: f64) -> u64 {
        harness.state_mut().thin_dialog.voxel = voxel;
        let work = harness.state().thin_work().unwrap();
        let ctx = harness.ctx.clone();
        harness.state_mut().start_thin(&ctx, work);
        let start = Instant::now();
        while harness.state().thin_run.is_some() {
            assert!(start.elapsed().as_secs() < 60, "thinning did not finish");
            std::thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        harness.run();
        harness.state().scene.analysis.runs[0].id
    }

    #[test]
    #[ignore]
    fn snapshot_thin_overlaps_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two(dir.path());
        harness.snapshot_options(
            "thin_overlaps_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn thin_dialog_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two(dir.path());
        let app = harness.state();
        assert_eq!(app.thin_dialog.against, [1]);
        let voxel = app
            .scene
            .clouds
            .iter()
            .map(finest_spacing)
            .fold(f64::INFINITY, f64::min);
        assert_eq!(app.thin_dialog.voxel, voxel);
        assert!(harness.get_all_by_label("Thin overlaps").count() >= 1);
        // The Thin row: one more `cloud 2` than the Scene panel shows.
        let named = |h: &Harness| h.get_all_by_label("cloud 2").count();
        let open = named(&harness);
        harness.get_by_value(&format!("{:.1}", voxel * 1000.0));
        let checkbox = harness
            .get_all_by_label("cloud 1")
            .find(|n| n.accesskit_node().role() == Role::CheckBox)
            .unwrap();
        assert!(!primary(&harness).accesskit_node().is_disabled());
        checkbox.click();
        harness.run();
        let button = primary(&harness);
        assert!(button.accesskit_node().is_disabled());
        button.hover();
        harness.run();
        harness.get_by_label("Choose another cloud to compare");
        harness.state_mut().thin_dialog.open = false;
        harness.run();
        assert_eq!(named(&harness) + 1, open);
    }

    #[test]
    fn thin_job_selects_and_records() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two(dir.path());
        let run = thin(&mut harness, 0.1);
        let app = harness.state();
        let record = &app.scene.analysis.runs[0];
        assert_eq!(record.kind, "Thin");
        assert_eq!(record.title, "Thin overlaps · cloud 2");
        assert!(record.metric.ends_with("% selected"), "{}", record.metric);
        let summary: ThinSummary = serde_json::from_value(record.summary.clone()).unwrap();
        assert!(summary.selected > 0);
        let message = app.edit_tool.message.clone().unwrap();
        assert!(message.starts_with("Selected "), "{message}");
        assert!(message.contains(" points in overlaps ("), "{message}");
        assert!(!app.jobs.contains_key(&THIN_JOB));
        let id = app.scene.selection.unwrap();
        let start = Instant::now();
        while !harness
            .state()
            .scene
            .edits
            .count(id)
            .is_some_and(|(_, complete)| complete)
        {
            assert!(start.elapsed().as_secs() < 30, "selection did not finish");
            std::thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        let app = harness.state_mut();
        let (count, _) = app.scene.edits.count(id).unwrap();
        assert_eq!(count, summary.selected);
        let cloud = &app.scene.clouds[1];
        let octree = &app.octrees[&cloud.key];
        let to_world = DMat4::from_cols_array_2d(&crate::export::local_to_world(
            &cloud.view.transform,
            cloud.metadata.offset,
        ));
        let members = app.scene.edits.get(id).unwrap().layer.members;
        let mut stack = vec![octree.root()];
        while let Some(node) = stack.pop() {
            if let Some(m) = members.get(&octree.node_name(node)) {
                let data = octree.read_node(node).unwrap();
                for i in m.iter() {
                    let p = data.positions[i as usize].map(f64::from);
                    let w = to_world.transform_point3(DVec3::from_array(p));
                    assert!(
                        (0.9..=2.1).contains(&w.x) && (0.9..=2.1).contains(&w.y),
                        "{w:?}"
                    );
                }
            }
            stack.extend(octree.try_children(node).unwrap());
        }
        let layer = app.scene.commit_selection(None).unwrap();
        let target = app.scene.edits.get(layer).unwrap().layer.spec.target;
        assert_eq!(
            app.scene.classes.entry_mut(target).unwrap().name,
            format!("Deleted — Overlap thinning #{layer}")
        );
        assert!(run > 0);
    }

    #[test]
    fn thin_report_lists_counts() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = two(dir.path());
        thin(&mut harness, 0.1);
        let report = thin_job::report(&harness.state().scene.analysis.runs[0]).unwrap();
        assert_eq!(report.title, "Thin overlaps · cloud 2");
        assert!(report.metadata.iter().any(|(k, _)| k == "Voxel size"));
        let files = report.files();
        let counts = &files.iter().find(|(n, _)| n == "counts.csv").unwrap().1;
        let rows: Vec<&str> = counts.lines().collect();
        assert_eq!(rows[0], "cloud,points_yielded");
        assert!(rows[1].starts_with("cloud 1,"), "{rows:?}");
        assert!(rows[2].starts_with("total,"), "{rows:?}");
        assert!(files.iter().any(|(n, _)| n == "timings.csv"));
        assert!(thin_job::report(&crate::test_support::analysis_run(1, 0)).is_none());
    }
}
