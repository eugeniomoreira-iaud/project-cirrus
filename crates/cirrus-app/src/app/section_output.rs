//! Section output: the section job that extracts slabs, fits their lines
//! and exports them, and the Export section dialog.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use eframe::egui;
use egui_phosphor::regular as icons;

use crate::open_jobs::FileJob;
use crate::ortho::{
    must_split, ortho_conflict, ortho_files, OrthoArea, OrthoFrame, OrthoRequest, OrthoView,
};
use crate::section_job::{
    run, section_conflict, section_files, slab_clouds, SectionExport, SectionWork,
};
use crate::theme;

use super::dialogs::{modal, DialogChoice, Footer};
use super::results_panel::ResultRow;
use super::{CirrusApp, DialogKind, JobStatus, SECTION_JOB};

/// What Export section writes; everything but `open` and `sections` persists
/// for the session.
pub(super) struct SectionExportDialog {
    pub open: bool,
    pub sections: Vec<u64>,
    pub points: bool,
    /// DXF point spacing, metres.
    pub spacing: f64,
    pub lines: bool,
    /// Also write each section as a PNG with a world file.
    pub png: bool,
    /// PNG resolution, millimetres per pixel.
    pub png_mm: f64,
    pub folder: Option<PathBuf>,
}

impl Default for SectionExportDialog {
    fn default() -> Self {
        Self {
            open: false,
            sections: Vec::new(),
            points: true,
            spacing: 0.01,
            lines: true,
            png: false,
            png_mm: 2.0,
            folder: None,
        }
    }
}

fn sections_text(count: usize) -> String {
    format!("{count} section{}", if count == 1 { "" } else { "s" })
}

impl CirrusApp {
    /// Section ids selected in Results, else the applied one.
    pub(super) fn export_section_targets(&self) -> Vec<u64> {
        let selected: Vec<u64> = self
            .results_selected
            .iter()
            .filter_map(|row| match row {
                ResultRow::Section(id) => Some(*id),
                _ => None,
            })
            .filter(|id| self.scene.sections.iter().any(|s| s.id == *id))
            .collect();
        if !selected.is_empty() {
            return selected;
        }
        self.scene
            .sections
            .iter()
            .filter(|s| s.applied)
            .map(|s| s.id)
            .collect()
    }

    /// Opens Export section on `sections`.
    pub(super) fn open_export_section(&mut self, sections: Vec<u64>) {
        let dialog = &mut self.section_export;
        dialog.sections = sections;
        if dialog.folder.is_none() {
            dialog.folder = self
                .scene_path
                .as_deref()
                .and_then(std::path::Path::parent)
                .map(PathBuf::from);
        }
        dialog.open = true;
    }

    /// One PNG request per section, in `sections` order; None when a section has
    /// nothing to export.
    fn section_pngs(
        &self,
        folder: &std::path::Path,
        sections: &[crate::section::Section],
    ) -> Option<Vec<OrthoRequest>> {
        let names: Vec<String> = sections.iter().map(|s| s.name.clone()).collect();
        let saved = (&self.scene.camera, self.viewport);
        section_files(folder, &names)
            .into_iter()
            .zip(sections)
            .map(|((dxf, _), section)| {
                let view = OrthoView::Section {
                    section: section.clone(),
                    beyond: false,
                };
                let gsd = self.section_export.png_mm / 1000.0;
                let frame = OrthoFrame::new(&self.scene, view, OrthoArea::Visible, gsd, saved)?;
                let [w, h] = frame.size_px();
                Some(OrthoRequest {
                    frame,
                    split: must_split(w, h),
                    gaps: 3,
                    png: dxf.with_extension("png"),
                    report: None,
                    crs: self.scene.crs,
                })
            })
            .collect()
    }

    pub(super) fn export_section_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.section_export.open {
            return;
        }
        let sections: Vec<_> = self
            .scene
            .sections
            .iter()
            .filter(|s| self.section_export.sections.contains(&s.id))
            .cloned()
            .collect();
        let names: Vec<String> = sections.iter().map(|s| s.name.clone()).collect();
        let dialog = &self.section_export;
        // ponytail: stats the targets every frame the dialog is open, as the LAS dialog does.
        let taken = dialog
            .folder
            .as_deref()
            .and_then(|folder| section_conflict(&section_files(folder, &names)))
            .map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{name} already exists there. Choose another folder.")
            });
        let pngs = match (dialog.png, dialog.folder.as_deref()) {
            (true, Some(folder)) => Some(self.section_pngs(folder, &sections)),
            _ => None,
        };
        let taken = taken.or_else(|| {
            let files: Vec<_> = pngs
                .iter()
                .flatten()
                .flatten()
                .flat_map(ortho_files)
                .collect();
            ortho_conflict(&files).map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{name} already exists there. Choose another folder.")
            })
        });
        let job_state = self.section_job_state();
        let primary_state = if dialog.folder.is_none() {
            Err("Choose a folder")
        } else if !dialog.points && !dialog.lines {
            Err("Check points or fitted lines")
        } else if sections.is_empty() {
            Err("Select or apply a section")
        } else if let Some(taken) = taken.as_deref() {
            Err(taken)
        } else if matches!(pngs, Some(None)) {
            Err("Nothing to export in this area")
        } else if dialog.png && self.ortho_run.is_some() {
            Err("An orthophoto export is running")
        } else {
            job_state
        };
        let primary = format!("Export {}", sections_text(sections.len()));
        let label = match names.as_slice() {
            [name] => name.clone(),
            _ => sections_text(names.len()),
        };
        let can_choose = self.engine.is_some() && self.picker.is_none();
        let mut choose_folder = false;
        let dialog = &mut self.section_export;
        let choice = modal(
            ctx,
            "export_section",
            theme::DIALOG_WIDE,
            icons::BLUEPRINT,
            "Export section",
            Footer {
                note: None,
                secondary: &[],
                cancel: true,
                primary: &primary,
                primary_state,
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                ui.horizontal(|ui| {
                    ui.label("Sections");
                    ui.label(label);
                });
                ui.horizontal(|ui| {
                    ui.label("DXF");
                    ui.checkbox(&mut dialog.points, "Points, one per");
                    ui.add(
                        egui::DragValue::new(&mut dialog.spacing)
                            .range(0.001..=1.0)
                            .speed(0.001)
                            .suffix(" m"),
                    );
                    ui.checkbox(&mut dialog.lines, "Fitted lines");
                });
                ui.horizontal(|ui| {
                    ui.label("PNG");
                    ui.checkbox(&mut dialog.png, "Orthophoto, one per");
                    ui.add(
                        egui::DragValue::new(&mut dialog.png_mm)
                            .range(0.1..=100.0)
                            .speed(0.1)
                            .suffix(" mm/px"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Folder");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        choose_folder = ui
                            .add_enabled(can_choose, egui::Button::new("Choose…"))
                            .clicked();
                        match &dialog.folder {
                            Some(folder) => {
                                ui.add(egui::Label::new(folder.display().to_string()).truncate());
                            }
                            None => {
                                ui.label(
                                    egui::RichText::new("No folder chosen").color(theme::INK_3),
                                );
                            }
                        }
                    });
                });
            },
        );
        if choose_folder {
            self.start_picker(ctx, DialogKind::SectionFolder);
        }
        match choice {
            Some(DialogChoice::Primary) => {
                self.section_export.open = false;
                let pngs = pngs.flatten().unwrap_or_default();
                self.start_export_section(ctx, sections, pngs);
            }
            Some(_) => self.section_export.open = false,
            None => {}
        }
    }

    /// Starts the export the dialog describes on `sections`.
    fn start_export_section(
        &mut self,
        ctx: &egui::Context,
        sections: Vec<crate::section::Section>,
        pngs: Vec<OrthoRequest>,
    ) {
        self.section_pngs = pngs;
        let dialog = &self.section_export;
        let Some(folder) = dialog.folder.clone() else {
            return;
        };
        let export = SectionExport {
            folder: folder.clone(),
            spacing: dialog.spacing,
            points: dialog.points,
            lines: dialog.lines,
            crs: self.scene.crs,
        };
        let name = match sections.as_slice() {
            [section] => format!("{} · extracting", section.name),
            _ => format!("{} · exporting", sections_text(sections.len())),
        };
        let done = format!(
            "Exported {} to {}.",
            sections_text(sections.len()),
            folder.display()
        );
        let work = sections
            .into_iter()
            .map(|section| {
                let (clouds, names) = slab_clouds(&self.scene, &self.octrees, &section);
                SectionWork {
                    fit: export.lines && section.lines.is_empty(),
                    section,
                    clouds,
                    names,
                }
            })
            .collect();
        self.start_section_job(ctx, work, Some(export), name, Some(done));
    }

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
        self.start_section_job(ctx, work, None, name, None);
    }

    /// Runs `work` in the background under `SECTION_JOB`; `done` replaces the
    /// fit message when it succeeds.
    fn start_section_job(
        &mut self,
        ctx: &egui::Context,
        work: Vec<SectionWork>,
        export: Option<SectionExport>,
        name: String,
        done: Option<String>,
    ) {
        if self.section_job_state().is_err() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let token = cancel.clone();
        let repaint = ctx.clone();
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || Ok(run(work, export.as_ref(), &token)),
        ) {
            Ok(job) => {
                self.section_job = Some((job, cancel, done));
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
        let Some(result) = self.section_job.as_mut().and_then(|(job, ..)| job.poll()) else {
            return;
        };
        let done = self.section_job.take().and_then(|(.., done)| done);
        self.jobs.remove(&SECTION_JOB);
        let outcomes = match result {
            Ok(Ok(outcomes)) => outcomes,
            Ok(Err(cirrus_core::Error::Cancelled)) => {
                self.section_pngs.clear();
                self.edit_tool.message = Some("Section job cancelled.".to_owned());
                return;
            }
            Ok(Err(error)) => {
                self.section_pngs.clear();
                self.transient_error = Some(format!("Section job failed: {error}"));
                return;
            }
            Err(error) => {
                self.section_pngs.clear();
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
        if let Some(done) = done {
            self.edit_tool.message = Some(done.clone());
            let pngs = std::mem::take(&mut self.section_pngs);
            self.start_ortho(pngs, done);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::dock::Panel;
    use crate::app::tests::app_harness;
    use crate::app::{CirrusApp, SECTION_JOB};
    use crate::commands::Command;
    use crate::section::Section;
    use crate::test_support::{lattice_cloud, room_slice};
    use eframe::egui;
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
            assert!(
                start.elapsed().as_secs() < 300,
                "section job did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
            harness.run();
        }
    }

    #[test]
    fn fit_lines_from_the_inspector_stores_lines() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        harness.get_by_label("Fit lines").click();
        // One frame: a finished job would be polled away by the next.
        harness.step();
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
    fn export_section_needs_a_section() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let app = harness.state_mut();
        assert_eq!(app.command_state(Command::ExportSection), Ok(()));
        app.scene.apply_section(None);
        assert_eq!(
            app.command_state(Command::ExportSection),
            Err("Select or apply a section")
        );
    }

    #[test]
    fn ctrl_click_multi_selects_sections() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let app = harness.state_mut();
        app.scene.apply_section(None);
        let section = Section::horizontal(DVec3::new(2.0, 1.5, 1.0), 0.2);
        app.scene
            .add_sections(vec![section.clone(), section], false);
        let at = app.dock.find_tab(&Panel::Results).expect("a Results tab");
        app.dock.set_active_tab(at);
        harness.run();
        harness.get_by_label_contains("Section 1 ·").click();
        harness.run();
        for name in ["Section 2 ·", "Section 3 ·"] {
            harness
                .get_by_label_contains(name)
                .click_modifiers(egui::Modifiers::COMMAND);
            harness.run();
        }
        let app = harness.state();
        let ids: Vec<u64> = app.scene.sections.iter().map(|s| s.id).collect();
        assert_eq!(app.export_section_targets(), ids);
        let applied: Vec<bool> = app.scene.sections.iter().map(|s| s.applied).collect();
        assert_eq!(applied, [true, false, false]);
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::ExportSection);
        harness.run();
        harness.get_by_label("3 sections");
        harness.get_by_label("Export 3 sections");
    }

    #[test]
    fn export_dialog_names_the_clash() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let out = tempfile::tempdir().unwrap();
        std::fs::write(out.path().join("Section 1.dxf"), "").unwrap();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.section_export.folder = Some(out.path().to_owned());
        app.run_command(&ctx, Command::ExportSection);
        harness.run();
        harness.get_by_label("Export 1 section").hover();
        harness.run();
        harness.get_by_label_contains("Section 1.dxf already exists there.");
    }

    #[test]
    fn png_row_checks_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let out = tempfile::tempdir().unwrap();
        std::fs::write(out.path().join("Section 1.png"), "").unwrap();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.section_export.folder = Some(out.path().to_owned());
        app.section_export.png = true;
        app.run_command(&ctx, Command::ExportSection);
        harness.run();
        harness.get_by_label("Export 1 section").hover();
        harness.run();
        harness.get_by_label_contains("Section 1.png already exists there.");
    }

    #[test]
    fn section_job_queues_the_png() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let out = tempfile::tempdir().unwrap();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.section_export.folder = Some(out.path().to_owned());
        app.section_export.png = true;
        app.run_command(&ctx, Command::ExportSection);
        harness.run();
        harness.get_by_label("Export 1 section").click();
        // `run` panics once the png run repaints every frame.
        harness.step();
        while harness.state().ortho_run.is_none() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            harness.step();
        }
        let run = harness.state().ortho_run.as_ref().expect("the png waits");
        let request = run.queue.front().unwrap();
        assert_eq!(request.png, out.path().join("Section 1.png"));
        assert!(matches!(
            request.frame.view,
            crate::ortho::OrthoView::Section { beyond: false, .. }
        ));
    }

    #[test]
    #[ignore]
    fn snapshot_export_section_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = room_harness(dir.path());
        let app = harness.state_mut();
        let section = Section::horizontal(DVec3::new(2.0, 1.5, 1.0), 0.2);
        app.scene
            .add_sections(vec![section.clone(), section], false);
        let ids: Vec<u64> = app.scene.sections.iter().map(|s| s.id).collect();
        app.section_export.folder = Some(std::path::PathBuf::from("C:/Cirrus/sections"));
        app.open_export_section(ids);
        harness.run();
        harness.snapshot_options(
            "export_section_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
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
