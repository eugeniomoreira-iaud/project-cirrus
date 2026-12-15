//! Analyse → Segment planes: labels a Planes run's planes Wall, Floor,
//! Ceiling or Roof and selects a label into its class.

use cirrus_core::edits::{LayerKind, SelectOp};
use cirrus_core::segment::{label_planes, Label};
use cirrus_core::Aabb;
use eframe::egui;

use super::dialogs::{dialog_title, footer, DialogChoice, Footer};
use super::{format_count, CirrusApp};
use crate::classes::suggest_class;
use crate::planes_job::{self, table, PlanesParams};
use crate::report::{Block, Cell, OperationReport};
use crate::{icons, theme};

#[derive(Default)]
pub(super) struct SegmentDialog {
    pub open: bool,
    pub run: Option<u64>,
    /// One label per plane of the run.
    pub labels: Vec<Label>,
    /// `label_planes` time, for the report.
    pub seconds: f64,
}

/// Colour of a new label class.
fn color(label: Label) -> [u8; 3] {
    match label {
        Label::Wall => [214, 160, 96],
        Label::Floor => [120, 144, 156],
        Label::Ceiling => [176, 190, 197],
        Label::Roof => [198, 40, 40],
    }
}

impl CirrusApp {
    /// The run to label: the shown Planes run, else the last one with planes.
    fn segment_run(&self) -> Option<&crate::analysis::AnalysisRun> {
        let has_planes = |r: &&crate::analysis::AnalysisRun| planes_job::plane_count(r) > 0;
        self.shown_planes_run().filter(has_planes).or_else(|| {
            self.scene
                .analysis
                .runs
                .iter()
                .rev()
                .find(|r| has_planes(r))
        })
    }

    pub(super) fn segment_reason(&self) -> Result<(), &'static str> {
        self.segment_run().map(|_| ()).ok_or("Detect planes first")
    }

    pub(super) fn open_segment_dialog(&mut self) {
        let Some(run) = self.segment_run() else {
            return;
        };
        let id = run.id;
        let planes = planes_job::summary(run)
            .map(|s| s.planes)
            .unwrap_or_default();
        let start = std::time::Instant::now();
        let labels = label_planes(&planes);
        self.segment_dialog = SegmentDialog {
            open: true,
            run: Some(id),
            labels,
            seconds: start.elapsed().as_secs_f64(),
        };
    }

    fn existing_class(&self, label: Label) -> Option<u32> {
        self.scene
            .classes
            .entries()
            .find(|e| e.index < 256 && e.name.eq_ignore_ascii_case(label.name()))
            .map(|e| e.index)
    }

    /// Class index of `label`'s class, created on first use; the caller has
    /// checked that a code is free.
    pub(super) fn label_class(&mut self, label: Label) -> u32 {
        if let Some(index) = self.existing_class(label) {
            return index;
        }
        let name = label.name();
        let classes = &mut self.scene.classes;
        let (code, _) = suggest_class(name, classes).expect("a free class code");
        classes
            .add_class(name, code, color(label))
            .expect("code is free");
        self.scene.mark_dirty();
        u32::from(code)
    }

    /// Pending selection of the dialog's `label` planes on the run's cloud.
    pub(super) fn select_label(&mut self, label: Label) -> Result<usize, String> {
        let gone = || "Cloud not open".to_owned();
        let run = self.segment_dialog.run.ok_or_else(gone)?;
        let record = self
            .scene
            .analysis
            .runs
            .iter()
            .find(|r| r.id == run)
            .ok_or_else(gone)?;
        let params: PlanesParams =
            serde_json::from_value(record.params.clone()).map_err(|_| gone())?;
        let planes: Vec<_> = (0..self.segment_dialog.labels.len())
            .filter(|&i| self.segment_dialog.labels[i] == label)
            .filter_map(|i| planes_job::plane_selection(record, i))
            .collect();
        let key = self
            .scene
            .clouds
            .iter()
            .find(|c| c.persistent_cloud_id == params.cloud)
            .ok_or_else(gone)?
            .key;
        let count = planes.len();
        if count == 0 {
            return Err(format!("No {} planes", label.name()));
        }
        if self.existing_class(label).is_none()
            && suggest_class(label.name(), &self.scene.classes).is_none()
        {
            return Err("No free class code".to_owned());
        }
        self.scene.select_only(key);
        let mut last = None;
        for (i, plane) in planes.into_iter().enumerate() {
            last = Some(
                self.scene
                    .select(key, SelectOp::Add(LayerKind::Plane(plane)), i == 0)?,
            );
        }
        self.restart_selection(last.expect("count > 0"));
        let class = self.label_class(label);
        self.edit_tool.last_class = Some(class);
        self.edit_tool.message = Some(format!("Selected {count} {} planes.", label.name()));
        Ok(count)
    }

    /// Fits the camera on plane `index` of the dialog's run.
    fn frame_plane(&mut self, index: usize) {
        let Some(record) = self
            .scene
            .analysis
            .runs
            .iter()
            .find(|r| Some(r.id) == self.segment_dialog.run)
        else {
            return;
        };
        let Ok(params) = serde_json::from_value::<PlanesParams>(record.params.clone()) else {
            return;
        };
        let Some(cloud) = self
            .scene
            .clouds
            .iter()
            .find(|c| c.persistent_cloud_id == params.cloud)
        else {
            return;
        };
        let now = crate::export::local_to_world(&cloud.view.transform, cloud.metadata.offset);
        let outline = planes_job::outlines(record, &now).into_iter().nth(index);
        let (mut min, mut max) = ([f64::MAX; 3], [f64::MIN; 3]);
        for point in outline.into_iter().flatten().flatten() {
            for k in 0..3 {
                min[k] = min[k].min(point[k]);
                max[k] = max[k].max(point[k]);
            }
        }
        if min[0] <= max[0] {
            self.scene.fit(Aabb::new(min, max), self.viewport);
        }
    }

    /// The report of the dialog's labels; `None` without its run.
    pub(super) fn segment_report(&self) -> Option<OperationReport> {
        let dialog = &self.segment_dialog;
        let run = self
            .scene
            .analysis
            .runs
            .iter()
            .find(|r| Some(r.id) == dialog.run)?;
        let (_, summary, cloud) = planes_job::parts(run)?;
        let planes = &summary.planes;
        let text = |s: &str| Cell::Text(s.to_owned());
        let labels = Label::ALL
            .into_iter()
            .map(|label| {
                let of: Vec<_> = (0..planes.len())
                    .filter(|&i| dialog.labels.get(i) == Some(&label))
                    .collect();
                vec![
                    text(label.name()),
                    Cell::Num(of.len() as f64),
                    Cell::Num(of.iter().map(|&i| planes[i].plane.count).sum::<u64>() as f64),
                    Cell::Num(of.iter().map(|&i| planes[i].area).sum()),
                ]
            })
            .collect();
        let rows = planes
            .iter()
            .enumerate()
            .map(|(i, p)| {
                vec![
                    Cell::Num((i + 1) as f64),
                    text(dialog.labels.get(i).map_or("", |l| l.name())),
                    Cell::Num(p.area),
                    Cell::Num(cirrus_core::segment::tilt(p)),
                    Cell::Num(p.plane.centre[2]),
                    Cell::Num(p.plane.count as f64),
                ]
            })
            .collect();
        let metadata = [
            ("Planes run", run.title.as_str()),
            (
                "Rules",
                "wall over 80°, roof 10–80° or nothing above, ceiling 1.8 m or more over the level below",
            ),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .to_vec();
        Some(OperationReport {
            title: format!("Segment planes · {cloud}"),
            metadata,
            blocks: vec![
                Block::Table(table(
                    "Labels",
                    "labels",
                    &["label", "planes", "points", "area_m2"],
                    labels,
                )),
                Block::Table(table(
                    "Planes",
                    "planes",
                    &["plane", "label", "area_m2", "tilt_deg", "z", "inliers"],
                    rows,
                )),
                Block::Table(table(
                    "Timings",
                    "timings",
                    &["phase", "seconds"],
                    vec![vec![text("segment"), Cell::Num(dialog.seconds)]],
                )),
            ],
        })
    }

    pub(super) fn save_segment_report(&mut self, folder: &std::path::Path) {
        let result = self
            .segment_report()
            .ok_or_else(|| "the Planes run no longer exists".to_owned())
            .and_then(|report| report.write(folder));
        if let Err(error) = result {
            self.transient_error = Some(format!("Report not saved: {error}"));
        }
    }

    pub(super) fn segment_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.segment_dialog.open {
            return;
        }
        let planes = self
            .segment_dialog
            .run
            .and_then(|id| self.scene.analysis.runs.iter().find(|r| r.id == id))
            .and_then(planes_job::summary)
            .map(|s| s.planes);
        let Some(planes) = planes.filter(|p| p.len() == self.segment_dialog.labels.len()) else {
            self.segment_dialog.open = false;
            return;
        };
        let mut close = !self.modal_open()
            && !ctx.wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let (mut select, mut frame, mut export) = (None, None, false);
        let labels = &mut self.segment_dialog.labels;
        let mut order: Vec<usize> = (0..planes.len()).collect();
        order.sort_by(|&a, &b| planes[b].area.total_cmp(&planes[a].area));
        egui::Window::new("Segment planes")
            .id(egui::Id::new("segment_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                dialog_title(
                    ui,
                    icons::BUILDINGS,
                    &format!("Segment planes · {} planes", planes.len()),
                );
                egui::Grid::new("segment_labels").show(ui, |ui| {
                    for label in Label::ALL {
                        let of: Vec<_> =
                            (0..planes.len()).filter(|&i| labels[i] == label).collect();
                        let points: u64 = of.iter().map(|&i| planes[i].plane.count).sum();
                        ui.label(label.name());
                        ui.label(format!(
                            "{} planes · {} points",
                            of.len(),
                            format_count(points)
                        ));
                        let button = ui
                            .add_enabled(!of.is_empty(), egui::Button::new("Select"))
                            .on_disabled_hover_text(format!("No {} planes", label.name()));
                        if button.clicked() {
                            select = Some(label);
                        }
                        ui.end_row();
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        for &i in &order {
                            ui.horizontal(|ui| {
                                let title = format!("Plane {} · {:.2} m²", i + 1, planes[i].area);
                                if ui.add(egui::Button::new(title).frame(false)).clicked() {
                                    frame = Some(i);
                                }
                                egui::ComboBox::from_id_salt(("segment_label", i))
                                    .selected_text(labels[i].name())
                                    .show_ui(ui, |ui| {
                                        for label in Label::ALL {
                                            ui.selectable_value(
                                                &mut labels[i],
                                                label,
                                                label.name(),
                                            );
                                        }
                                    });
                            });
                        }
                    });
                ui.add_space(theme::DIALOG_PADDING.into());
                let footer_row = Footer {
                    note: None,
                    secondary: &["Export report…"],
                    cancel: false,
                    primary: "Close",
                    primary_state: Ok(()),
                    primary_hint: None,
                    destructive: false,
                };
                match footer(ui, &footer_row) {
                    Some(DialogChoice::Primary) => close = true,
                    Some(DialogChoice::Secondary(_)) => export = true,
                    _ => {}
                }
            });
        if let Some(label) = select {
            if let Err(error) = self.select_label(label) {
                self.transient_error = Some(error);
            }
        }
        if let Some(i) = frame {
            self.frame_plane(i);
        }
        if export {
            self.start_picker(ctx, super::DialogKind::SegmentReport);
        }
        if close {
            self.segment_dialog.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use egui_kittest::kittest::{NodeT, Queryable};

    use super::*;
    use crate::app::planes::tests::{corner, detect, Harness};

    fn opened(dir: &std::path::Path) -> Harness {
        let mut harness = corner(dir);
        detect(&mut harness);
        harness.state_mut().open_segment_dialog();
        harness
    }

    #[test]
    fn opens_on_the_latest_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        assert_eq!(harness.state().segment_reason(), Err("Detect planes first"));
        detect(&mut harness);
        let app = harness.state_mut();
        assert_eq!(app.segment_reason(), Ok(()));
        app.open_segment_dialog();
        let mut labels = app.segment_dialog.labels.clone();
        labels.sort_by_key(|l| l.name());
        assert_eq!(labels, [Label::Roof, Label::Wall, Label::Wall]);
    }

    #[test]
    fn select_wall_makes_two_plane_ops() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        assert_eq!(harness.state_mut().select_label(Label::Wall), Ok(2));
        let app = harness.state();
        let id = app.scene.selection.unwrap();
        let (_, spec) = app.scene.edits.spec(id).unwrap();
        assert_eq!(spec.ops.len(), 2);
        assert!(spec
            .ops
            .iter()
            .all(|op| matches!(op, SelectOp::Add(LayerKind::Plane(_)))));
        let class = app.scene.classes.entries().find(|e| e.name == "Wall");
        assert_eq!(class.map(|e| e.index), Some(64));
        assert_eq!(app.edit_tool.last_class, Some(64));
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Selected 2 Wall planes.")
        );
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
        assert!(harness.state().scene.edits.count(id).unwrap().0 > 0);
    }

    #[test]
    fn select_reuses_the_class() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        let app = harness.state_mut();
        app.scene.classes.add_class("wall", 70, [1, 2, 3]).unwrap();
        app.select_label(Label::Wall).unwrap();
        app.select_label(Label::Wall).unwrap();
        let walls = |app: &CirrusApp| {
            app.scene
                .classes
                .entries()
                .filter(|e| e.name.eq_ignore_ascii_case("wall"))
                .count()
        };
        assert_eq!(walls(app), 1);
        assert_eq!(app.edit_tool.last_class, Some(70));
    }

    #[test]
    fn report_tables() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        let app = harness.state_mut();
        let roof = app
            .segment_dialog
            .labels
            .iter()
            .position(|&l| l == Label::Roof)
            .unwrap();
        app.segment_dialog.labels[roof] = Label::Floor;
        let out = dir.path().join("report");
        std::fs::create_dir(&out).unwrap();
        app.save_segment_report(&out);
        assert!(app.transient_error.is_none());
        let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap();
        assert_eq!(read("labels.csv").lines().count(), 5);
        let planes = read("planes.csv");
        assert_eq!(planes.lines().count(), 4);
        assert!(planes
            .lines()
            .next()
            .unwrap()
            .starts_with("plane,label,area_m2,tilt_deg,z,inliers"));
        assert!(planes.contains(",Floor,"));
        assert_eq!(read("timings.csv").lines().count(), 2);
        let report = app.segment_report().unwrap();
        let keys: Vec<_> = report.metadata.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["Planes run", "Rules"]);
    }

    #[test]
    fn closed_cloud_selects_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        let app = harness.state_mut();
        app.scene.clouds.clear();
        let before = app.scene.classes.entries().count();
        assert_eq!(
            app.select_label(Label::Wall),
            Err("Cloud not open".to_owned())
        );
        assert!(app.scene.selection.is_none());
        assert_eq!(app.scene.classes.entries().count(), before);
    }

    fn open_window(harness: &mut Harness) {
        harness.run();
    }

    /// The dialog's Select buttons in label order (a toolbar one comes first).
    fn selects(harness: &Harness) -> Vec<egui_kittest::Node<'_>> {
        let all: Vec<_> = harness.get_all_by_label("Select").collect();
        all.into_iter().rev().take(4).rev().collect()
    }

    #[test]
    fn menu_opens_the_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = corner(dir.path());
        detect(&mut harness);
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, crate::commands::Command::SegmentPlanes);
        open_window(&mut harness);
        harness.get_by_label("Segment planes · 3 planes");
        let wall = harness.get_all_by_label_contains("2 planes · ").count();
        assert_eq!(wall, 1);
        let floor = harness
            .state()
            .segment_dialog
            .labels
            .contains(&Label::Floor);
        assert!(!floor);
        let select = selects(&harness).swap_remove(1);
        assert!(select.accesskit_node().is_disabled());
        select.hover();
        harness.run();
        harness.get_by_label("No Floor planes");
    }

    #[test]
    fn combo_moves_a_plane() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        let roof = harness
            .state()
            .segment_dialog
            .labels
            .iter()
            .position(|&l| l == Label::Roof)
            .unwrap();
        harness.state_mut().segment_dialog.labels[roof] = Label::Floor;
        harness.run();
        assert_eq!(harness.get_all_by_label_contains("1 planes · ").count(), 1);
        let roof_select = selects(&harness).swap_remove(3);
        assert!(roof_select.accesskit_node().is_disabled());
    }

    #[test]
    fn plane_row_frames_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        harness.run();
        let before = harness.state().scene.camera.target;
        let title = {
            let app = harness.state();
            let area = planes_job::summary(&app.scene.analysis.runs[0])
                .unwrap()
                .planes[0]
                .area;
            format!("Plane 1 · {area:.2} m²")
        };
        let first = harness
            .get_all_by_label_contains("Plane ")
            .find(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
            .unwrap();
        let _ = title;
        first.click();
        harness.run();
        let app = harness.state();
        assert_ne!(app.scene.camera.target, before);
        let now = crate::export::local_to_world(
            &app.scene.clouds[0].view.transform,
            app.scene.clouds[0].metadata.offset,
        );
        let outline = planes_job::outlines(&app.scene.analysis.runs[0], &now);
        let mut hits = 0;
        for segments in outline {
            let [a, b] = segments[0];
            let mid = (a + b) * 0.5;
            let px = crate::handles::pixel_of(&app.scene.camera, app.viewport, mid);
            let [w, h] = app.viewport.map(f64::from);
            hits += px.is_some_and(|p| (0.0..=w).contains(&p.x) && (0.0..=h).contains(&p.y)) as u32;
        }
        assert!(hits >= 1);
    }

    #[test]
    fn scene_replace_closes_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.scene.clouds.clear();
        app.replacing = Some((
            crate::scene_file::tests::empty_scene_file(),
            std::path::PathBuf::from("x.cirrus"),
            Instant::now(),
        ));
        app.finish_scene_replace(&ctx);
        assert!(!app.segment_dialog.open);
    }

    #[test]
    fn no_free_class_code_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        let app = harness.state_mut();
        for code in 64..=255u8 {
            let _ = app
                .scene
                .classes
                .add_class(&format!("c{code}"), code, [1, 2, 3]);
        }
        assert_eq!(
            app.select_label(Label::Wall),
            Err("No free class code".to_owned())
        );
        assert!(app.scene.selection.is_none());
    }

    #[test]
    #[ignore]
    fn snapshot_segment_planes_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = opened(dir.path());
        harness.state_mut().planes_dialog.open = false;
        harness.run();
        harness.snapshot_options(
            "segment_planes_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }
}
