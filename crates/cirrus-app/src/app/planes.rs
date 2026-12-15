//! Analyse → Detect planes: the dialog, the job, plane rows, outlines and
//! plane selections.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use cirrus_core::edits::{LayerKind, SelectOp};
use cirrus_core::planes::PlaneParams;
use cirrus_core::CancelToken;
use eframe::egui;
use glam::{DMat4, DVec2, DVec3};

use super::dialogs::{dialog_title, footer, DialogChoice, Footer};
use super::results_panel::ResultRow;
use super::{CirrusApp, JobStatus, PLANES_JOB};
use crate::analysis::{AnalysisRun, Coverage};
use crate::c2c_job::C2cSide;
use crate::handles::{pixel_of, segment_distance};
use crate::open_jobs::FileJob;
use crate::planes_job::{self, PlanesParams, PlanesSummary, PlanesWork, Scope};
use crate::{icons, theme};

/// Pixels within which a click picks a plane outline.
const OUTLINE_HIT: f64 = 6.0;

pub(super) struct PlanesDialog {
    pub open: bool,
    pub coverage: Coverage,
    /// m².
    pub min_area: f64,
    /// m.
    pub max_distance: f64,
    /// Degrees.
    pub tolerance: f64,
}

impl Default for PlanesDialog {
    fn default() -> Self {
        let p = PlaneParams::default();
        PlanesDialog {
            open: false,
            coverage: Coverage::VisiblePart,
            min_area: p.min_area,
            max_distance: p.max_distance,
            tolerance: p.normal_tolerance.to_degrees(),
        }
    }
}

pub(super) struct PlanesRun {
    pub job: FileJob<cirrus_core::Result<PlanesSummary>>,
    pub cancel: CancelToken,
    /// Per mille.
    pub done: Arc<AtomicU64>,
    pub work: Arc<PlanesWork>,
    pub created: i64,
}

impl CirrusApp {
    /// The command's state.
    pub(super) fn planes_reason(&self) -> Result<(), &'static str> {
        if self.planes_run.is_some() {
            return Err("A plane detection is running");
        }
        if self.scene.clouds.is_empty() {
            return Err("Open a cloud first");
        }
        Ok(())
    }

    /// Whether the selected cloud holds a complete pending selection.
    fn selection_on(&self, cloud: u64) -> (bool, bool) {
        let selection = self.scene.selection;
        let on = selection
            .and_then(|id| self.scene.edits.spec(id))
            .is_some_and(|(c, _)| c == cloud);
        let complete = selection
            .and_then(|id| self.scene.edits.count(id))
            .is_some_and(|(_, complete)| complete);
        (on, on && complete)
    }

    pub(super) fn open_planes_dialog(&mut self) {
        let complete = self
            .scene
            .selected()
            .is_some_and(|cloud| self.selection_on(cloud.persistent_cloud_id).1);
        self.planes_dialog.open = true;
        self.planes_dialog.coverage = if complete {
            Coverage::Selection
        } else {
            Coverage::VisiblePart
        };
    }

    /// The dialog's work, or the primary's disabled hover.
    pub(super) fn planes_work(&self) -> Result<PlanesWork, String> {
        if self.planes_run.is_some() {
            return Err("A plane detection is running".to_owned());
        }
        let first = || "Select a cloud first".to_owned();
        let cloud = self.scene.selected().ok_or_else(first)?;
        let octree = self.octrees.get(&cloud.key).ok_or_else(first)?.clone();
        let d = &self.planes_dialog;
        let id = cloud.persistent_cloud_id;
        let scope = match d.coverage {
            Coverage::Selection => {
                let (on, complete) = self.selection_on(id);
                if !on {
                    return Err(format!("Select points on {} first", cloud.name));
                }
                if !complete {
                    return Err("Wait for the selection to finish".to_owned());
                }
                let edit = self.scene.selection.and_then(|s| self.scene.edits.get(s));
                Scope::Members(Arc::new(edit.ok_or_else(first)?.layer.members))
            }
            Coverage::ClipBox => {
                let m = cloud
                    .view
                    .transform
                    .local_to_world_matrix(DVec3::from_array(cloud.metadata.offset));
                let frames: Vec<_> = (cloud.view.clip.filter(|c| c.active))
                    .map(|c| c.frame(DMat4::IDENTITY))
                    .into_iter()
                    .chain(
                        self.scene
                            .scene_clip
                            .filter(|c| c.active)
                            .map(|c| c.frame(m)),
                    )
                    .collect();
                if frames.is_empty() {
                    return Err("Set a clip box first".to_owned());
                }
                Scope::Clip(frames)
            }
            Coverage::VisiblePart | Coverage::WholeCloud => Scope::Loaded(
                self.engine
                    .as_ref()
                    .map_or_else(Vec::new, |engine| engine.loaded_nodes(cloud.key)),
            ),
        };
        if d.min_area <= 0.0 || d.max_distance <= 0.0 || d.tolerance <= 0.0 {
            return Err("Sizes must be positive".to_owned());
        }
        let side = C2cSide::of(cloud, octree);
        Ok(PlanesWork {
            params: PlanesParams {
                cloud: id,
                params: PlaneParams {
                    min_area: d.min_area,
                    max_distance: d.max_distance,
                    normal_tolerance: d.tolerance.to_radians(),
                },
                coverage: d.coverage,
                eye: self.scene.camera.origin().to_array(),
                local_to_world: side.local_to_world,
            },
            cloud: side,
            scope,
            georeferenced: self.scene.georeference.is_some(),
        })
    }

    pub(super) fn start_planes(&mut self, ctx: &egui::Context, work: PlanesWork) {
        let name = format!("Detect planes · {}", work.cloud.name);
        let work = Arc::new(work);
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicU64::new(0));
        let (job_work, token, counter) = (work.clone(), cancel.clone(), done.clone());
        let repaint = ctx.clone();
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || Ok(planes_job::run(&job_work, &token, &counter)),
        ) {
            Ok(job) => {
                self.jobs.insert(
                    PLANES_JOB,
                    JobStatus {
                        name,
                        fraction: Some(0.0),
                        message: "0 %".to_owned(),
                    },
                );
                self.planes_run = Some(PlanesRun {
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
            Err(error) => self.transient_error = Some(format!("Plane detection failed: {error}")),
        }
    }

    /// On Ok: add_run, select the run row, status line.
    pub(super) fn poll_planes_job(&mut self) {
        let Some(run) = self.planes_run.as_mut() else {
            return;
        };
        let Some(result) = run.job.poll() else {
            let done = run.done.load(Ordering::Relaxed).min(1000);
            let cancelling = run.cancel.load(Ordering::Relaxed);
            if let Some(status) = self.jobs.get_mut(&PLANES_JOB) {
                status.fraction = Some(done as f32 / 1000.0);
                if !cancelling {
                    status.message = format!("{} %", done / 10);
                }
            }
            return;
        };
        let run = self.planes_run.take().expect("polled above");
        self.jobs.remove(&PLANES_JOB);
        let summary = match result {
            Ok(Ok(summary)) => summary,
            Ok(Err(cirrus_core::Error::Cancelled)) => {
                self.edit_tool.message = Some("Plane detection cancelled.".to_owned());
                return;
            }
            Ok(Err(error)) => {
                self.transient_error = Some(format!("Plane detection failed: {error}"));
                return;
            }
            Err(error) => {
                self.transient_error = Some(format!("Plane detection failed: {error}"));
                return;
            }
        };
        let record = planes_job::record(&run.work, &summary, run.created);
        let id = self.scene.add_run(record, Vec::new());
        self.results_selected = vec![ResultRow::Analysis(id)];
        self.edit_tool.message = Some(format!("Planes done: {} found.", summary.planes.len()));
    }

    /// The Planes run whose row or one of its plane rows is selected.
    pub(super) fn shown_planes_run(&self) -> Option<&AnalysisRun> {
        self.results_selected.iter().find_map(|row| match *row {
            ResultRow::Analysis(id) | ResultRow::Plane(id, _) => self
                .scene
                .analysis
                .runs
                .iter()
                .find(|run| run.id == id && run.kind == planes_job::KIND),
            _ => None,
        })
    }

    /// `rows` with the shown Planes run's plane rows after it.
    pub(super) fn with_plane_rows(&self, rows: Vec<ResultRow>) -> Vec<ResultRow> {
        let Some(run) = self.shown_planes_run() else {
            return rows;
        };
        let (id, count) = (run.id, planes_job::plane_count(run) as u32);
        rows.into_iter()
            .flat_map(|row| {
                let planes = (row == ResultRow::Analysis(id)).then_some(0..count);
                std::iter::once(row).chain(
                    planes
                        .into_iter()
                        .flatten()
                        .map(move |i| ResultRow::Plane(id, i)),
                )
            })
            .collect()
    }

    /// Pending selection `Add(Plane)` of plane `index` on the run's cloud
    /// (select_only that cloud first); Err when the cloud is closed.
    pub(super) fn select_plane(&mut self, run: u64, index: u32) -> Result<(), String> {
        let gone = || "Cloud not open".to_owned();
        let record = self.scene.analysis.runs.iter().find(|r| r.id == run);
        let params: PlanesParams = record
            .and_then(|r| serde_json::from_value(r.params.clone()).ok())
            .ok_or_else(gone)?;
        let plane = record
            .and_then(|r| planes_job::plane_selection(r, index as usize))
            .ok_or_else(gone)?;
        let key = self
            .scene
            .clouds
            .iter()
            .find(|c| c.persistent_cloud_id == params.cloud)
            .ok_or_else(gone)?
            .key;
        self.scene.select_only(key);
        let spec = self
            .scene
            .select(key, SelectOp::Add(LayerKind::Plane(plane)), true)?;
        self.restart_selection(spec);
        self.edit_tool.message = None;
        Ok(())
    }

    /// Outlines of the Planes run whose row or plane rows are selected.
    pub(super) fn plane_guides(&self) -> Vec<(u64, u32, Vec<[DVec3; 2]>)> {
        let Some(run) = self.shown_planes_run() else {
            return Vec::new();
        };
        let Ok(params) = serde_json::from_value::<PlanesParams>(run.params.clone()) else {
            return Vec::new();
        };
        let Some(cloud) = self
            .scene
            .clouds
            .iter()
            .find(|c| c.persistent_cloud_id == params.cloud)
        else {
            return Vec::new();
        };
        let now = crate::export::local_to_world(&cloud.view.transform, cloud.metadata.offset);
        planes_job::outlines(run, &now)
            .into_iter()
            .enumerate()
            .map(|(i, segments)| (run.id, i as u32, segments))
            .collect()
    }

    /// The plane whose outline passes within 6 px of `pixel`, nearest first.
    pub(super) fn plane_at(&self, pixel: DVec2, viewport: [u32; 2]) -> Option<(u64, u32)> {
        let camera = &self.scene.camera;
        self.plane_guides()
            .into_iter()
            .flat_map(|(run, index, segments)| {
                segments.into_iter().filter_map(move |[a, b]| {
                    let a = pixel_of(camera, viewport, a)?;
                    let b = pixel_of(camera, viewport, b)?;
                    Some((segment_distance(pixel, [a, b]), run, index))
                })
            })
            .filter(|(d, ..)| *d <= OUTLINE_HIT)
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(_, run, index)| (run, index))
    }

    pub(super) fn planes_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.planes_dialog.open {
            return;
        }
        let state = self.planes_work().map(|_| ());
        let name = self
            .scene
            .selected()
            .map_or_else(String::new, |cloud| cloud.name.clone());
        // Esc closes the window unless it only ends a text edit or a popup.
        let mut close = !self.modal_open()
            && !ctx.wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let mut detect = false;
        let dialog = &mut self.planes_dialog;
        egui::Window::new("Detect planes")
            .id(egui::Id::new("planes_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                dialog_title(ui, icons::POLYGON, "Detect planes");
                egui::Grid::new("planes_parameters").show(ui, |ui| {
                    ui.label("Cloud");
                    ui.label(&name);
                    ui.end_row();
                    for (label, value, decimals, unit) in [
                        ("Min area", &mut dialog.min_area, 2, "m²"),
                        ("Max distance", &mut dialog.max_distance, 3, "m"),
                        ("Normal tolerance", &mut dialog.tolerance, 0, "°"),
                    ] {
                        ui.label(label);
                        ui.add(
                            egui::DragValue::new(value)
                                .range(0.0..=1000.0)
                                .speed(0.001)
                                .fixed_decimals(decimals),
                        );
                        ui.label(unit);
                        ui.end_row();
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Applies to");
                    for coverage in [
                        Coverage::Selection,
                        Coverage::ClipBox,
                        Coverage::VisiblePart,
                    ] {
                        ui.radio_value(&mut dialog.coverage, coverage, coverage.label());
                    }
                });
                ui.add_space(theme::DIALOG_PADDING.into());
                match footer(
                    ui,
                    &Footer {
                        note: None,
                        secondary: &[],
                        cancel: true,
                        primary: "Detect planes",
                        primary_state: state.as_ref().map(|_| ()).map_err(String::as_str),
                        primary_hint: None,
                        destructive: false,
                    },
                ) {
                    Some(DialogChoice::Primary) => detect = true,
                    Some(_) => close = true,
                    None => {}
                }
            });
        if detect {
            match self.planes_work() {
                Ok(work) => {
                    self.start_planes(ctx, work);
                    close = true;
                }
                Err(reason) => self.transient_error = Some(reason),
            }
        }
        if close {
            self.planes_dialog.open = false;
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use cirrus_core::field::field_nodes;
    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::*;
    use crate::app::tests::app_harness;
    use crate::commands::Command;
    use crate::test_support::{corner_lattice, lattice_cloud};

    pub(in crate::app) type Harness = egui_kittest::Harness<'static, CirrusApp>;

    /// Cloud 1 on the corner lattice, open and selected, the dialog open.
    pub(in crate::app) fn corner(dir: &Path) -> Harness {
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.clouds.clear();
        let (cloud, octree) = lattice_cloud(dir, 1, &corner_lattice());
        app.octrees.insert(cloud.key, octree);
        app.scene.add_cloud(cloud).unwrap();
        let key = app.scene.clouds[0].key;
        app.scene.select_only(key);
        harness.run();
        let ctx = harness.ctx.clone();
        harness.state_mut().run_command(&ctx, Command::DetectPlanes);
        harness.run();
        harness
    }

    fn primary(harness: &Harness) -> egui_kittest::Node<'_> {
        harness
            .get_all_by_label("Detect planes")
            .find(|n| n.accesskit_node().role() == Role::Button)
            .unwrap()
    }

    fn radio<'a>(harness: &'a Harness, label: &'a str) -> egui_kittest::Node<'a> {
        harness
            .get_all_by_label(label)
            .find(|n| n.accesskit_node().role() == Role::RadioButton)
            .unwrap()
    }

    fn hover_reason(harness: &mut Harness, reason: &str) {
        let button = primary(harness);
        assert!(button.accesskit_node().is_disabled());
        button.hover();
        harness.run();
        harness.get_by_label(reason);
    }

    /// Runs detection over every node (headless has no loaded nodes).
    pub(in crate::app) fn detect(harness: &mut Harness) -> u64 {
        let mut work = harness.state().planes_work().unwrap();
        let names = field_nodes(&work.cloud.octree)
            .unwrap()
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        work.scope = Scope::Loaded(names);
        let ctx = harness.ctx.clone();
        harness.state_mut().start_planes(&ctx, work);
        let start = Instant::now();
        while harness.state().planes_run.is_some() {
            assert!(start.elapsed().as_secs() < 60, "detection did not finish");
            std::thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        harness.run();
        harness.state().scene.analysis.runs[0].id
    }

    fn floor(harness: &Harness, run: u64) -> u32 {
        let app = harness.state();
        let run = app
            .scene
            .analysis
            .runs
            .iter()
            .find(|r| r.id == run)
            .unwrap();
        (0..3)
            .find(|&i| planes_job::plane_selection(run, i).is_some_and(|g| g.normal[2].abs() > 0.9))
            .unwrap() as u32
    }

    fn show_results(harness: &mut Harness) {
        let at = harness
            .state()
            .dock
            .find_tab(&crate::app::Panel::Results)
            .unwrap();
        harness.state_mut().dock.set_active_tab(at);
        harness.run();
    }

    #[test]
    #[ignore]
    fn snapshot_detect_planes_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        harness.snapshot_options(
            "detect_planes_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn detect_dialog_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        assert!(harness.get_all_by_label("Detect planes").count() >= 2);
        harness.get_by_value("1.00");
        harness.get_by_value("0.010");
        harness.get_by_value("10");
        assert_eq!(
            harness.state().planes_dialog.coverage,
            Coverage::VisiblePart
        );
        assert!(!primary(&harness).accesskit_node().is_disabled());
        radio(&harness, "Clip box").click();
        harness.run();
        hover_reason(&mut harness, "Set a clip box first");
        radio(&harness, "Visible part").click();
        harness.state_mut().planes_dialog.min_area = 0.0;
        harness.run();
        hover_reason(&mut harness, "Sizes must be positive");
    }

    #[test]
    fn job_adds_a_run_and_plane_rows() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        let run = detect(&mut harness);
        let app = harness.state();
        assert_eq!(app.scene.analysis.runs.len(), 1);
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Planes done: 3 found.")
        );
        assert_eq!(app.results_selected, [ResultRow::Analysis(run)]);
        assert_eq!(app.plane_guides().len(), 3);
        assert!(!app.jobs.contains_key(&PLANES_JOB));
        show_results(&mut harness);
        harness.get_by_label("Planes · cloud 1 · Visible part");
        assert_eq!(
            harness
                .get_all_by_label_contains("Plane ")
                .filter(|n| n.accesskit_node().role() == Role::Button)
                .count(),
            3
        );
        assert_eq!(
            harness
                .state()
                .with_plane_rows(vec![ResultRow::Analysis(run)]),
            [
                ResultRow::Analysis(run),
                ResultRow::Plane(run, 0),
                ResultRow::Plane(run, 1),
                ResultRow::Plane(run, 2)
            ]
        );
    }

    #[test]
    fn plane_row_click_selects_the_plane() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        let run = detect(&mut harness);
        let index = floor(&harness, run);
        show_results(&mut harness);
        let title = {
            let app = harness.state();
            let record = &app.scene.analysis.runs[0];
            planes_job::plane_text(record, index as usize).unwrap().0
        };
        harness.get_by_label(&title).click();
        // The selection job repaints until it finishes; `run` would give up.
        harness.step();
        let app = harness.state();
        assert_eq!(app.results_selected, [ResultRow::Plane(run, index)]);
        let id = app.scene.selection.unwrap();
        let (_, spec) = app.scene.edits.spec(id).unwrap();
        let [SelectOp::Add(LayerKind::Plane(g))] = &spec.ops[..] else {
            panic!("{:?}", spec.ops);
        };
        assert!(g.bounds.is_some());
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
        assert_eq!(harness.state().scene.edits.count(id).unwrap().0, 6_400);
    }

    #[test]
    fn outline_click_selects_the_plane() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        let run = detect(&mut harness);
        let index = floor(&harness, run);
        let app = harness.state();
        let viewport = [800, 600];
        let guides = app.plane_guides();
        let [a, b] = guides[index as usize].2[0];
        let pixel = pixel_of(&app.scene.camera, viewport, (a + b) / 2.0).unwrap();
        assert_eq!(app.plane_at(pixel, viewport), Some((run, index)));
        let far = (0..viewport[0])
            .step_by(10)
            .flat_map(|x| (0..viewport[1]).step_by(10).map(move |y| (x, y)))
            .map(|(x, y)| DVec2::new(x as f64, y as f64))
            .find(|p| {
                guides.iter().flat_map(|g| &g.2).all(|[a, b]| {
                    let a = pixel_of(&app.scene.camera, viewport, *a);
                    let b = pixel_of(&app.scene.camera, viewport, *b);
                    match (a, b) {
                        (Some(a), Some(b)) => segment_distance(*p, [a, b]) > 50.0,
                        _ => true,
                    }
                })
            })
            .unwrap();
        assert_eq!(app.plane_at(far, viewport), None);
    }

    #[test]
    fn planes_survive_save_and_reopen() {
        use crate::scene_file::{open_from, restore_cloud, save_to, scene_from_file, snapshot};
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        let run = detect(&mut harness);
        harness.state_mut().scene.tree =
            crate::cloud_tree::CloudTree::from_roots(vec![crate::cloud_tree::TreeNode::Cloud(1)]);
        let app = harness.state();
        let before = app.scene.analysis.runs[0].clone();
        let guides = app.plane_guides();
        let path = dir.path().join("scene.cirrus-scene");
        let mut file = snapshot(
            &app.scene,
            &[],
            Default::default(),
            &Default::default(),
            &Default::default(),
        );
        for cloud in &mut file.clouds {
            cloud.original_input = "scan.las".to_owned();
            cloud.output_path = "scan.octree".to_owned();
        }
        save_to(&path, file).unwrap();
        let cloud = harness.state_mut().scene.clouds.remove(0);
        let file = open_from(&path).unwrap();
        let mut scene = scene_from_file(&file);
        restore_cloud(&mut scene, cloud, &file.clouds[0]);
        let app = harness.state_mut();
        app.scene = scene;
        app.results_selected = vec![ResultRow::Analysis(run)];
        let after = &app.scene.analysis.runs[0];
        assert_eq!(
            (&after.params, &after.summary),
            (&before.params, &before.summary)
        );
        assert_eq!(app.with_plane_rows(vec![ResultRow::Analysis(run)]).len(), 4);
        assert_eq!(app.plane_guides(), guides);
    }

    #[test]
    fn run_finished_before_scene_replace_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        let work = harness.state().planes_work().unwrap();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.start_planes(&ctx, work);
        // Finished, but not yet polled, when the new scene takes over.
        let job = FileJob::spawn(|| {}, || Ok(Ok(PlanesSummary::default()))).unwrap();
        app.planes_run.as_mut().unwrap().job = job;
        app.scene.clouds.clear();
        app.replacing = Some((
            crate::scene_file::tests::empty_scene_file(),
            std::path::PathBuf::from("x.cirrus"),
            Instant::now(),
        ));
        app.finish_scene_replace(&ctx);
        assert!(app.replacing.is_none());
        std::thread::sleep(Duration::from_millis(50));
        app.poll_planes_job();
        assert!(app.planes_run.is_none());
        assert!(!app.jobs.contains_key(&PLANES_JOB));
        assert!(app.scene.analysis.runs.is_empty());
    }

    #[test]
    fn cancelled_job_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        let work = harness.state().planes_work().unwrap();
        let ctx = harness.ctx.clone();
        harness.state_mut().start_planes(&ctx, work);
        let job = FileJob::spawn(|| {}, || Ok(Err(cirrus_core::Error::Cancelled))).unwrap();
        harness.state_mut().planes_run.as_mut().unwrap().job = job;
        harness.state_mut().cancel_job(PLANES_JOB);
        let start = Instant::now();
        while harness.state().planes_run.is_some() {
            assert!(start.elapsed().as_secs() < 10, "detection did not stop");
            std::thread::sleep(Duration::from_millis(10));
            harness.step();
        }
        let app = harness.state();
        assert!(app.scene.analysis.runs.is_empty());
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Plane detection cancelled.")
        );
    }
}
