//! Export orthophoto: the dialog with its preview, and the run that renders
//! tiles through the viewport's engine and writes them in the background.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_phosphor::regular as icons;
use glam::DVec3;
use nebula_core::{CancelToken, Error};
use nebula_render::{Camera, CloudView};

use crate::open_jobs::FileJob;
use crate::ortho::{
    clash_text, level_for, mm_text, ortho_cloud_views, ortho_conflict, ortho_files, ortho_report,
    render_tiles, report_folder, write_output, OrthoArea, OrthoFrame, OrthoRequest, OrthoStats,
    OrthoView, PixelRect, Raster, RENDER_TILE,
};
use crate::theme;

use super::dialogs::{modal, DialogChoice, Footer};
use super::{format_count, DialogKind, JobStatus, NebulaApp, ORTHO_JOB};

/// A tile not settled after this renders as it is.
const TILE_TIMEOUT: Duration = Duration::from_secs(60);

/// What Export orthophoto writes; everything but `open` and `saved` persists
/// for the session.
pub(super) struct OrthoDialog {
    pub open: bool,
    /// None for Top plan.
    pub view_section: Option<u64>,
    pub beyond: bool,
    pub area: OrthoArea,
    pub gsd_mm: f64,
    pub gaps: u32,
    pub split: bool,
    pub file: Option<PathBuf>,
    /// The user's camera and viewport from before the dialog opened.
    pub saved: Option<(Camera, [u32; 2])>,
}

impl Default for OrthoDialog {
    fn default() -> Self {
        Self {
            open: false,
            view_section: None,
            beyond: false,
            area: OrthoArea::Visible,
            gsd_mm: 2.0,
            gaps: 3,
            split: false,
            file: None,
            saved: None,
        }
    }
}

/// Covered pixels, fill time and write time of one output image.
type WriteResult = nebula_core::Result<(u64, Duration, Duration)>;

struct WriteJob {
    job: FileJob<WriteResult>,
    /// What it writes, kept once it succeeds.
    files: Vec<PathBuf>,
}

pub(super) struct OrthoRun {
    pub cancel: CancelToken,
    /// The current request first.
    pub(super) queue: VecDeque<OrthoRequest>,
    done: String,
    outputs: Vec<PixelRect>,
    next_output: usize,
    raster: Option<Raster>,
    tiles: Vec<PixelRect>,
    next_tile: usize,
    tile_start: Instant,
    rendered: usize,
    total: usize,
    write: Option<WriteJob>,
    stats: OrthoStats,
    created: Vec<PathBuf>,
}

impl OrthoRun {
    /// Checks the front request's files and creates its report folder.
    fn begin(&mut self) -> nebula_core::Result<()> {
        let request = self.queue.front().expect("a queued request");
        if let Some(path) = ortho_conflict(&ortho_files(request)) {
            return Err(Error::Invalid(clash_text(&path)));
        }
        if let Some(report) = &request.report {
            std::fs::create_dir(report)?;
            self.created.push(report.clone());
        }
        self.outputs = request.outputs();
        self.next_output = 0;
        self.rendered = 0;
        self.total = self.outputs.iter().map(|o| render_tiles(*o).len()).sum();
        self.stats = OrthoStats::default();
        Ok(())
    }

    fn status(&self) -> JobStatus {
        let name = self.queue.front().map_or(String::new(), |r| {
            r.png
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        JobStatus {
            name: format!("Orthophoto · {name}"),
            fraction: Some(self.rendered as f32 / self.total.max(1) as f32),
            message: format!(
                "Tile {} of {}",
                (self.rendered + 1).min(self.total),
                self.total
            ),
        }
    }

    /// One frame of work after the viewport drew. `Some` when the run ends.
    fn step(
        &mut self,
        scene: &crate::scene::Scene,
        engine: Option<&nebula_render::ViewerEngine>,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
        repaint: &egui::Context,
    ) -> Option<nebula_core::Result<()>> {
        if let Some(write) = self.write.as_mut() {
            let result = write.job.poll()?;
            let write = self.write.take().expect("polled above");
            match result.map_err(Error::Invalid).and_then(|r| r) {
                Ok((covered, fill, written)) => {
                    self.stats.covered += covered;
                    self.stats.timings[1] += fill;
                    self.stats.timings[2] += written;
                    self.created.extend(write.files);
                }
                Err(error) => return Some(Err(error)),
            }
        }
        if self.cancel.load(Ordering::Relaxed) {
            return Some(Err(Error::Cancelled));
        }
        if self.raster.is_none() {
            if self.next_output == self.outputs.len() {
                let request = self.queue.pop_front().expect("a queued request");
                if let Some(folder) = &request.report {
                    let gsd = request.frame.gsd;
                    self.stats.levels = scene
                        .clouds
                        .iter()
                        .filter(|cloud| scene.shown(cloud))
                        .map(|cloud| {
                            let (level, spacing) = level_for(cloud.metadata.spacing, gsd);
                            (cloud.name.clone(), level, spacing)
                        })
                        .collect();
                    for (name, text) in ortho_report(&request, &self.stats).files() {
                        if let Err(error) = std::fs::write(folder.join(&name), text) {
                            return Some(Err(error.into()));
                        }
                    }
                }
                if self.queue.is_empty() {
                    return Some(Ok(()));
                }
                if let Err(error) = self.begin() {
                    return Some(Err(error));
                }
            }
            let out = self.outputs[self.next_output];
            self.raster = Some(Raster::new(out));
            self.tiles = render_tiles(out);
            self.next_tile = 0;
            self.tile_start = Instant::now();
            return None;
        }
        let (engine, render_state) = (engine?, render_state?);
        let timed_out = self.tile_start.elapsed() >= TILE_TIMEOUT;
        let settled = engine.detail_settled();
        if settled.is_none() && !timed_out {
            return None;
        }
        if settled != Some(false) {
            self.stats.reduced_tiles += 1;
        }
        let rgba = match engine.color_texture().map(|texture| {
            nebula_render::read_rgba(&render_state.device, &render_state.queue, texture)
        }) {
            Some(Ok(rgba)) if rgba.len() == (RENDER_TILE as usize).pow(2) * 4 => rgba,
            Some(Err(error)) => return Some(Err(Error::Invalid(error))),
            _ => return Some(Err(Error::Invalid("The tile target is missing".to_owned()))),
        };
        let raster = self.raster.as_mut().expect("checked above");
        raster.blit(self.tiles[self.next_tile], &rgba);
        self.stats.points += engine.stats().drawn_points;
        self.stats.timings[0] += self.tile_start.elapsed();
        self.next_tile += 1;
        self.rendered += 1;
        self.tile_start = Instant::now();
        if self.next_tile < self.tiles.len() {
            return None;
        }
        // The output image is complete: fill and write it in the background.
        let raster = self.raster.take().expect("checked above");
        let request = self.queue.front().expect("a queued request").clone();
        let rect = raster.rect;
        self.next_output += 1;
        let png = request.tile_png(rect);
        let coverage = request.tile_coverage(rect);
        let mut files = vec![png.clone(), png.with_extension("pgw")];
        files.extend(coverage.clone());
        let cancel = self.cancel.clone();
        let wake = repaint.clone();
        let job = FileJob::spawn(
            move || wake.request_repaint(),
            move || {
                let mut raster = raster;
                let start = Instant::now();
                let fill = raster
                    .fill_holes(request.gaps, &cancel)
                    .map(|()| start.elapsed());
                Ok(fill.and_then(|fill| {
                    let start = Instant::now();
                    let covered = write_output(
                        raster,
                        &request.frame,
                        &png,
                        0,
                        coverage.as_deref(),
                        &cancel,
                    )?;
                    Ok((covered, fill, start.elapsed()))
                }))
            },
        );
        match job {
            Ok(job) => {
                self.write = Some(WriteJob { job, files });
                None
            }
            Err(error) => Some(Err(Error::Invalid(error))),
        }
    }
}

impl NebulaApp {
    pub(super) fn open_export_ortho(&mut self) {
        self.ortho_dialog.saved = Some((self.scene.camera.clone(), self.viewport));
        self.ortho_dialog.open = true;
    }

    /// The frame the dialog describes, or None when it has nothing in it.
    fn dialog_frame(&self) -> Option<OrthoFrame> {
        let dialog = &self.ortho_dialog;
        let view = match dialog.view_section {
            None => OrthoView::Top,
            Some(id) => OrthoView::Section {
                section: self.scene.sections.iter().find(|s| s.id == id)?.clone(),
                beyond: dialog.beyond,
            },
        };
        let (camera, viewport) = dialog
            .saved
            .clone()
            .unwrap_or((self.scene.camera.clone(), self.viewport));
        OrthoFrame::new(
            &self.scene,
            view,
            dialog.area,
            dialog.gsd_mm / 1000.0,
            (&camera, viewport),
        )
    }

    pub(super) fn export_ortho_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.ortho_dialog.open {
            return;
        }
        let frame = self.dialog_frame();
        let dialog = &self.ortho_dialog;
        let request = frame
            .clone()
            .zip(dialog.file.clone())
            .map(|(frame, png)| OrthoRequest {
                frame,
                split: dialog.split,
                gaps: dialog.gaps,
                report: Some(report_folder(&png)),
                png,
                crs: self.scene.crs,
            });
        // ponytail: stats the targets every frame the dialog is open, as the section dialog does.
        let taken = request
            .as_ref()
            .and_then(|r| ortho_conflict(&ortho_files(r)))
            .map(|path| clash_text(&path));
        let primary_state = if dialog.file.is_none() {
            Err("Choose a file")
        } else if frame.is_none() {
            Err("Nothing to export in this area")
        } else if let Some(taken) = taken.as_deref() {
            Err(taken)
        } else {
            self.ortho_state()
        };
        let (size, pixels, forced) = match &frame {
            Some(frame) => {
                let a = frame.area;
                let [w, h] = frame.size_px();
                let forced = crate::ortho::must_split(w, h);
                let files = crate::ortho::output_tiles(w, h, dialog.split || forced).len();
                (
                    format!("{:.2} x {:.2} m", a[2] - a[0], a[3] - a[1]),
                    format!(
                        "{} x {} px · {files} file{} · about {} MB",
                        format_count(u64::from(w)),
                        format_count(u64::from(h)),
                        if files == 1 { "" } else { "s" },
                        format_count(about_mb(u64::from(w) * u64::from(h) * 3)),
                    ),
                    forced,
                )
            }
            None => (String::new(), String::new(), false),
        };
        let note = format!(
            "Points are read at the level whose spacing is {} mm or finer.",
            mm_text(dialog.gsd_mm / 2000.0)
        );
        let sections: Vec<(u64, String)> = self
            .scene
            .sections
            .iter()
            .map(|s| (s.id, s.name.clone()))
            .collect();
        let can_choose = self.picker.is_none();
        let mut choose_file = false;
        let dialog = &mut self.ortho_dialog;
        let choice = modal(
            ctx,
            "export_ortho",
            theme::DIALOG_WIDE,
            icons::IMAGE_SQUARE,
            "Export orthophoto",
            Footer {
                note: None,
                secondary: &[],
                cancel: true,
                primary: "Export orthophoto",
                primary_state,
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                ui.horizontal(|ui| {
                    ui.label("View");
                    if ui
                        .radio(dialog.view_section.is_none(), "Top plan")
                        .clicked()
                    {
                        dialog.view_section = None;
                    }
                    ui.add_enabled_ui(!sections.is_empty(), |ui| {
                        if ui.radio(dialog.view_section.is_some(), "Section").clicked() {
                            dialog.view_section = sections.first().map(|(id, _)| *id);
                        }
                        let current = sections
                            .iter()
                            .find(|(id, _)| Some(*id) == dialog.view_section)
                            .map_or("", |(_, name)| name.as_str());
                        egui::ComboBox::from_id_salt("ortho_section")
                            .selected_text(current)
                            .show_ui(ui, |ui| {
                                for (id, name) in &sections {
                                    ui.selectable_value(&mut dialog.view_section, Some(*id), name);
                                }
                            });
                    });
                });
                if dialog.view_section.is_some() {
                    ui.horizontal(|ui| {
                        ui.label("Section depth");
                        ui.radio_value(&mut dialog.beyond, false, "Slab only");
                        ui.radio_value(&mut dialog.beyond, true, "Beyond the plane");
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Area");
                    ui.radio_value(&mut dialog.area, OrthoArea::Visible, "Visible extent");
                    ui.radio_value(&mut dialog.area, OrthoArea::Current, "Current view");
                    ui.label(size);
                });
                ui.horizontal(|ui| {
                    ui.label("Resolution");
                    ui.add(
                        egui::DragValue::new(&mut dialog.gsd_mm)
                            .range(0.1..=1000.0)
                            .speed(0.1)
                            .suffix(" mm/px"),
                    );
                    ui.label(pixels);
                });
                ui.label(
                    egui::RichText::new(&note)
                        .size(theme::COUNT_TEXT)
                        .color(theme::INK_3),
                );
                ui.horizontal(|ui| {
                    ui.label("Gaps");
                    ui.label("Fill holes up to");
                    ui.add(egui::DragValue::new(&mut dialog.gaps).range(0..=64));
                    ui.label("px");
                });
                ui.horizontal(|ui| {
                    ui.label("Output");
                    let label = "Split into tiles of 8192 px";
                    if forced {
                        ui.add_enabled(false, egui::Checkbox::new(&mut true, label))
                            .on_disabled_hover_text("Above 200 Mpx the image is split into tiles");
                    } else {
                        ui.checkbox(&mut dialog.split, label);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("File");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        choose_file = ui
                            .add_enabled(can_choose, egui::Button::new("Choose…"))
                            .clicked();
                        match &dialog.file {
                            Some(file) => {
                                ui.add(egui::Label::new(file.display().to_string()).truncate());
                            }
                            None => {
                                ui.label(egui::RichText::new("No file chosen").color(theme::INK_3));
                            }
                        }
                    });
                });
            },
        );
        if choose_file {
            self.start_picker(ctx, DialogKind::OrthoFile);
        }
        let Some(choice) = choice else {
            return;
        };
        self.ortho_dialog.open = false;
        if let Some((camera, _)) = self.ortho_dialog.saved.take() {
            self.scene.camera = camera;
        }
        if let (DialogChoice::Primary, Some(request)) = (choice, request) {
            let done = format!("Exported orthophoto to {}.", request.png.display());
            self.start_ortho(vec![request], done);
        }
    }

    /// Err with the hover copy when no export may start.
    pub(super) fn ortho_state(&self) -> Result<(), &'static str> {
        if !self
            .scene
            .clouds
            .iter()
            .any(|cloud| self.scene.shown(cloud) && self.octrees.contains_key(&cloud.key))
        {
            return Err("Open a cloud first");
        }
        if self.ortho_run.is_some() {
            return Err("An orthophoto export is running");
        }
        Ok(())
    }

    /// Queues requests; starts the run when idle.
    pub(super) fn start_ortho(&mut self, requests: Vec<OrthoRequest>, done: String) {
        if let Some(run) = &mut self.ortho_run {
            run.queue.extend(requests);
            return;
        }
        if requests.is_empty() {
            return;
        }
        let mut run = OrthoRun {
            cancel: Arc::new(AtomicBool::new(false)),
            queue: requests.into(),
            done,
            outputs: Vec::new(),
            next_output: 0,
            raster: None,
            tiles: Vec::new(),
            next_tile: 0,
            tile_start: Instant::now(),
            rendered: 0,
            total: 0,
            write: None,
            stats: OrthoStats::default(),
            created: Vec::new(),
        };
        match run.begin() {
            Ok(()) => {
                self.jobs.insert(ORTHO_JOB, run.status());
                self.ortho_run = Some(run);
                self.transient_error = None;
            }
            Err(error) => {
                remove_all(&run.created);
                self.transient_error = Some(format!("Orthophoto export failed: {error}"));
            }
        }
    }

    /// The dialog's preview (camera, cloud views and outline), or the
    /// running export's cloud views. None when neither is on.
    pub(super) fn ortho_preview(&mut self) -> Option<(Vec<CloudView>, Vec<[DVec3; 2]>)> {
        if let Some(run) = &self.ortho_run {
            let view = &run.queue.front()?.frame.view;
            return Some((ortho_cloud_views(&self.scene, view), Vec::new()));
        }
        if !self.ortho_dialog.open {
            return None;
        }
        let frame = self.dialog_frame()?;
        let bounds = self.scene.all_bounds()?;
        let aspect = f64::from(self.viewport[0]) / f64::from(self.viewport[1].max(1));
        self.scene.camera = frame.preview_camera(aspect, bounds);
        Some((ortho_cloud_views(&self.scene, &frame.view), frame.outline()))
    }

    /// Before viewport::show: engine settings and the tile view, or None.
    pub(super) fn ortho_render_view(&mut self) -> Option<(Camera, [u32; 2])> {
        let run = self.ortho_run.as_ref()?;
        let engine = self.engine.as_mut()?;
        engine.set_point_budget(self.performance.max_budget(u64::MAX));
        engine.set_refine_floor(0.5);
        engine.set_draw_cap(u64::MAX);
        engine.set_adaptive_points(true);
        engine.set_transparent_background(true);
        run.raster.as_ref()?;
        let tile = *run.tiles.get(run.next_tile)?;
        let camera = run
            .queue
            .front()?
            .frame
            .tile_camera(tile, self.scene.all_bounds()?);
        Some((camera, [RENDER_TILE; 2]))
    }

    /// After viewport::show: reads a settled tile back, advances, writes, finishes.
    pub(super) fn advance_ortho(&mut self, ctx: &egui::Context) {
        let Some(mut run) = self.ortho_run.take() else {
            return;
        };
        ctx.request_repaint();
        let ended = run.step(
            &self.scene,
            self.engine.as_ref(),
            self.render_state.as_ref(),
            ctx,
        );
        let Some(result) = ended else {
            self.jobs.insert(ORTHO_JOB, run.status());
            self.ortho_run = Some(run);
            return;
        };
        self.jobs.remove(&ORTHO_JOB);
        if let Some(engine) = &mut self.engine {
            engine.set_point_budget(self.scene.limits.point_budget);
            engine.set_refine_floor(0.0);
            engine.set_transparent_background(false);
        }
        match result {
            Ok(()) => self.edit_tool.message = Some(run.done),
            Err(error) => {
                remove_all(&run.created);
                if matches!(error, Error::Cancelled) {
                    self.edit_tool.message = Some("Orthophoto export cancelled.".to_owned());
                } else {
                    self.transient_error = Some(format!("Orthophoto export failed: {error}"));
                }
            }
        }
    }
}

/// Removes files and folders an export created.
fn remove_all(paths: &[PathBuf]) {
    for path in paths {
        let _ = if path.is_dir() {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        };
    }
}

/// Megabytes rounded to two significant figures.
fn about_mb(bytes: u64) -> u64 {
    let mb = (bytes as f64 / 1e6).max(1.0);
    let step = 10f64.powi((mb.log10().floor() as i32 - 1).max(0));
    ((mb / step).round() * step) as u64
}

#[cfg(test)]
mod tests {
    use crate::app::tests::app_harness;
    use crate::app::{NebulaApp, ORTHO_JOB};
    use crate::commands::Command;
    use crate::ortho::{report_folder, OrthoArea, OrthoFrame, OrthoRequest, OrthoView};
    use crate::section::Section;
    use crate::test_support::{lattice_cloud, room_slice};
    use eframe::egui;
    use egui_kittest::kittest::{NodeT, Queryable};
    use glam::DVec3;

    /// The lattice room as the only cloud, with a horizontal section at 1 m.
    fn room_harness(dir: &std::path::Path) -> egui_kittest::Harness<'static, NebulaApp> {
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.clouds.clear();
        let (cloud, octree) = lattice_cloud(dir, 1, &room_slice());
        app.octrees.insert(cloud.key, octree);
        app.scene.add_cloud(cloud).unwrap();
        let section = Section::horizontal(DVec3::new(2.0, 1.5, 1.0), 0.2);
        app.scene.add_sections(vec![section], false);
        harness.run();
        harness
    }

    fn open(harness: &mut egui_kittest::Harness<'static, NebulaApp>) {
        let ctx = harness.ctx.clone();
        harness.state_mut().run_command(&ctx, Command::ExportOrtho);
        harness.run();
    }

    fn top_request(app: &NebulaApp, out: &std::path::Path, view: OrthoView) -> OrthoRequest {
        let saved = (&app.scene.camera, [800, 600]);
        let frame = OrthoFrame::new(&app.scene, view, OrthoArea::Visible, 0.01, saved).unwrap();
        let png = out.join("plan.png");
        OrthoRequest {
            frame,
            split: false,
            gaps: 3,
            report: Some(report_folder(&png)),
            png,
            crs: None,
        }
    }

    #[test]
    #[ignore]
    fn snapshot_export_ortho_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        harness.state_mut().ortho_dialog.file =
            Some(std::path::PathBuf::from("C:/Cirrus/plan.png"));
        open(&mut harness);
        harness.snapshot_options(
            "export_ortho_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn export_ortho_needs_a_cloud_and_a_file() {
        let harness = app_harness();
        assert_eq!(
            harness.state().command_state(Command::ExportOrtho),
            Err("Open a cloud first")
        );
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        open(&mut harness);
        harness
            .get_all_by_label("Export orthophoto")
            .last()
            .unwrap()
            .hover();
        harness.run();
        harness.get_by_label("Choose a file");
    }

    #[test]
    fn dialog_shows_the_size_and_forces_split() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        harness.state_mut().ortho_dialog.gsd_mm = 0.1;
        open(&mut harness);
        let line = harness.get_by_label_contains(" px · ");
        let text = line.accesskit_node().value().unwrap_or_default();
        let files: u32 = text
            .split(" · ")
            .nth(1)
            .and_then(|s| s.split(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap();
        assert!(files > 1, "{text}");
        assert!(
            text.contains(" files · about ") && text.ends_with(" MB"),
            "{text}"
        );
        let split = harness.get_by_label("Split into tiles of 8192 px");
        assert!(split.accesskit_node().is_disabled());
        assert_eq!(
            split.accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True)
        );
    }

    #[test]
    fn cancel_restores_the_camera() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let before = format!("{:?}", harness.state().scene.camera);
        open(&mut harness);
        harness.get_by_label("Section").click();
        harness.run();
        assert_ne!(format!("{:?}", harness.state().scene.camera), before);
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(!harness.state().ortho_dialog.open);
        assert_eq!(format!("{:?}", harness.state().scene.camera), before);
    }

    #[test]
    fn removed_section_keeps_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let out = tempfile::tempdir().unwrap();
        let app = harness.state_mut();
        let section = app.scene.sections[0].clone();
        let view = OrthoView::Section {
            section: section.clone(),
            beyond: false,
        };
        let request = top_request(app, out.path(), view.clone());
        app.start_ortho(vec![request], String::new());
        app.scene.remove_section(section.id);
        // The run repaints every frame while it waits.
        harness.step();
        harness.step();
        let run = harness.state().ortho_run.as_ref().expect("the run waits");
        assert_eq!(run.queue.front().unwrap().frame.view, view);
    }

    #[test]
    fn renders_wait_for_the_orthophoto() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let out = tempfile::tempdir().unwrap();
        let app = harness.state_mut();
        let request = top_request(app, out.path(), OrthoView::Top);
        app.start_ortho(vec![request], String::new());
        let busy = Some("An orthophoto export is running");
        app.render_picked(out.path().join("still.png"));
        assert_eq!(app.transient_error.take().as_deref(), busy);
        app.start_path_render(out.path().to_owned(), "flight".to_owned(), false);
        assert_eq!(app.transient_error.as_deref(), busy);
    }

    #[test]
    fn cancel_leaves_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let out = tempfile::tempdir().unwrap();
        let app = harness.state_mut();
        let request = top_request(app, out.path(), OrthoView::Top);
        app.start_ortho(vec![request], String::new());
        assert!(app.jobs.contains_key(&ORTHO_JOB));
        assert!(out.path().join("plan-report").is_dir());
        app.cancel_job(ORTHO_JOB);
        harness.run();
        let app = harness.state();
        assert!(app.ortho_run.is_none());
        assert!(!app.jobs.contains_key(&ORTHO_JOB));
        assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Orthophoto export cancelled.")
        );
    }
}
