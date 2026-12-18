//! The Export LAS/LAZ dialog (design-system section 10), the export job's
//! events and the report commands.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use eframe::egui;
use egui_phosphor::regular as icons;
use nebula_core::export::{ExportField, ExportOptions, FieldSource};
use nebula_core::field::FieldFile;

use super::dialogs::{modal, DialogChoice, Footer};
use super::{DialogKind, JobStatus, NebulaApp, EXPORT_JOB};
use crate::analysis::{stale_text, stored_fields, Coverage, FieldRecord};
use crate::classes::ClassEntry;
use crate::export::{
    export_conflict, export_names, file_paths, report, ExportEvent, ExportJob, ExportRequest,
    ExportSource,
};
use crate::registration::DRAFT;
use crate::scene::{color_availability, Scene};
use crate::theme;

/// What the dialog exports; everything but `open` and `clouds` persists for
/// the session.
pub(super) struct ExportDialog {
    pub open: bool,
    /// Persistent IDs of the clouds to export.
    pub clouds: Vec<u64>,
    /// One file for all clouds instead of one per cloud.
    pub merged: bool,
    /// Point format 7 (RGB) instead of 6.
    pub rgb: bool,
    pub laz: bool,
    /// Scene names of the scalar fields to write as extra bytes.
    pub fields: BTreeSet<String>,
    /// Names the Scalar fields list has shown; a new one starts ticked.
    pub seen: BTreeSet<String>,
    pub report: bool,
    pub folder: Option<PathBuf>,
}

impl Default for ExportDialog {
    fn default() -> Self {
        Self {
            open: false,
            clouds: Vec::new(),
            merged: false,
            rgb: false,
            laz: false,
            fields: BTreeSet::new(),
            seen: BTreeSet::new(),
            report: true,
            folder: None,
        }
    }
}

impl ExportDialog {
    /// Ticks the names it has not listed before and forgets the ones in `names`
    /// no more.
    fn sync_fields<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        let names: BTreeSet<&str> = names.into_iter().collect();
        self.fields.retain(|name| names.contains(name.as_str()));
        self.seen.retain(|name| names.contains(name.as_str()));
        for name in names {
            if self.seen.insert(name.to_owned()) {
                self.fields.insert(name.to_owned());
            }
        }
    }

    /// Opens with the visible clouds checked and RGB on when any has colour;
    /// the folder is `default_folder` until one is chosen.
    pub fn open(&mut self, scene: &Scene, default_folder: Option<PathBuf>) {
        let visible = || scene.clouds.iter().filter(|cloud| scene.shown(cloud));
        self.clouds = visible().map(|cloud| cloud.persistent_cloud_id).collect();
        self.rgb = visible().any(|cloud| color_availability(&cloud.metadata.attributes).rgb);
        self.folder = self.folder.take().or(default_folder);
        self.open = true;
    }
}

/// `1 file`, `3 files`.
fn files_text(count: usize) -> String {
    format!("{count} file{}", if count == 1 { "" } else { "s" })
}

/// An upper bound for the size of a LAS file of `points` with `fields` scalar
/// fields: `45 MB`, `1.2 GB`.
fn size_text(points: u64, rgb: bool, fields: usize) -> String {
    // Point formats 7 and 6 take 36 and 30 bytes per point, plus one f32 per field.
    let record = if rgb { 36 } else { 30 } + 4 * fields;
    bytes_text(points as f64 * record as f64)
}

/// `45 MB`, `1.2 GB`.
pub(super) fn bytes_text(bytes: f64) -> String {
    let gb = f64::from(1u32 << 30);
    if bytes >= gb {
        format!("{:.1} GB", bytes / gb)
    } else {
        format!("{:.0} MB", bytes / (gb / 1024.0))
    }
}

/// Why cloud `id` cannot export `record`, before its file is looked at.
fn field_skip(scene: &Scene, record: &FieldRecord, id: u64) -> Option<&'static str> {
    if record.coverage == Coverage::VisiblePart {
        Some("preview only")
    } else if stale_text(scene, record, id).is_some() {
        Some("not current")
    } else {
        None
    }
}

type CloudFields = (
    Vec<(String, String, FieldSource)>,
    Vec<(String, &'static str)>,
);

/// The fields of the chosen clouds.
#[derive(Default)]
struct FieldList {
    /// (name, how many chosen clouds have it), in order of first appearance.
    usable: Vec<(String, usize)>,
    /// (name, reason) of the fields no chosen cloud can export.
    skipped: Vec<(String, &'static str)>,
}

fn muted(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text)
        .size(theme::COUNT_TEXT)
        .color(theme::INK_3)
}

/// The Scalar fields list: a checkbox per field, `total` clouds chosen.
fn fields_list(ui: &mut egui::Ui, fields: &mut BTreeSet<String>, list: &FieldList, total: usize) {
    ui.label(theme::label_caps("Scalar fields"));
    if list.usable.is_empty() && list.skipped.is_empty() {
        ui.label(muted("No scalar fields"));
        return;
    }
    ui.horizontal(|ui| {
        if ui.button("All").clicked() {
            fields.extend(list.usable.iter().map(|field| field.0.clone()));
        }
        if ui.button("None").clicked() {
            fields.clear();
        }
    });
    let ticked: Vec<String> = (list.usable.iter())
        .filter(|field| fields.contains(&field.0))
        .map(|field| field.0.clone())
        .collect();
    let written = export_names(&ticked);
    egui::ScrollArea::vertical()
        .id_salt("export_fields")
        .max_height(theme::OPEN_LIST_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (name, clouds) in &list.usable {
                ui.horizontal(|ui| {
                    let mut on = fields.contains(name);
                    let response = ui.checkbox(&mut on, name);
                    if response.changed() {
                        if on {
                            fields.insert(name.clone());
                        } else {
                            fields.remove(name);
                        }
                    }
                    if *clouds < total {
                        ui.label(muted(format!("in {clouds} of {total} clouds")));
                    }
                    let at = ticked.iter().position(|t| t == name);
                    if let Some(at) = at.filter(|at| written[*at] != *name) {
                        response.on_hover_text(format!("Written as {}", written[at]));
                    }
                });
            }
            for (name, reason) in &list.skipped {
                ui.horizontal(|ui| {
                    ui.add_enabled(false, egui::Checkbox::new(&mut false, name));
                    ui.label(muted(*reason));
                });
            }
        });
}

fn swatch(ui: &mut egui::Ui, [r, g, b]: [u8; 3]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 2.0, egui::Color32::from_rgb(r, g, b));
}

impl NebulaApp {
    pub(super) fn export_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.export_dialog.open {
            return;
        }
        // (ID, name, points) of the clouds that can export.
        let listed: Vec<(u64, String, u64)> = self
            .scene
            .clouds
            .iter()
            .filter(|cloud| self.octrees.contains_key(&cloud.key))
            .map(|cloud| {
                (
                    cloud.persistent_cloud_id,
                    cloud.name.clone(),
                    cloud.metadata.points,
                )
            })
            .collect();
        let chosen_ids: Vec<u64> = (listed.iter())
            .map(|(id, ..)| *id)
            .filter(|id| self.export_dialog.clouds.contains(id))
            .collect();
        // shortcut: opens each field file every frame the dialog is open; cache the
        // list by (clouds, fields) if a slow disk ever stalls the dialog.
        let list = self.field_list(&chosen_ids);
        // Ticks outlive a cloud's being unchosen; only a name no cloud has is dropped.
        let every_id: Vec<u64> = listed.iter().map(|(id, ..)| *id).collect();
        let every = self.field_list(&every_id);
        self.export_dialog
            .sync_fields(every.usable.iter().map(|field| field.0.as_str()));
        let dialog = &self.export_dialog;
        let chosen: Vec<&(u64, String, u64)> = listed
            .iter()
            .filter(|(id, ..)| dialog.clouds.contains(id))
            .collect();
        let files = if dialog.merged {
            chosen.len().min(1)
        } else {
            chosen.len()
        };
        let names: Vec<String> = match (dialog.merged, chosen.is_empty()) {
            (_, true) => Vec::new(),
            (true, false) => vec![self.scene_name()],
            (false, false) => chosen.iter().map(|cloud| cloud.1.clone()).collect(),
        };
        // ponytail: stats the targets every frame the dialog is open; cache them
        // by (folder, names) if a slow network share ever stalls the dialog.
        let taken = dialog
            .folder
            .as_deref()
            .and_then(|folder| {
                export_conflict(&file_paths(folder, &names, dialog.laz), dialog.report)
            })
            .map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{name} already exists there. Choose another folder.")
            });
        let primary_state = if dialog.folder.is_none() {
            Err("Choose a folder")
        } else if chosen.is_empty() {
            Err("Pick at least one cloud")
        } else if !self.scene.classes.entries().any(|entry| entry.export) {
            Err("Check at least one class")
        } else {
            taken.as_deref().map_or(Ok(()), Err)
        };
        let points: u64 = chosen.iter().map(|cloud| cloud.2).sum();
        let ticked = (list.usable.iter())
            .filter(|field| dialog.fields.contains(&field.0))
            .count();
        let note = if dialog.laz {
            files_text(files)
        } else {
            format!(
                "{} · up to {}",
                files_text(files),
                size_text(points, dialog.rgb, ticked)
            )
        };
        let primary = format!("Export {}", files_text(files));
        let classes: Vec<ClassEntry> = self.scene.classes.entries().cloned().collect();
        let header = format!("Clouds · {} of {}", chosen.len(), listed.len());
        let can_choose = self.engine.is_some() && self.picker.is_none();
        let (mut choose_folder, mut classes_changed) = (false, false);
        let dialog = &mut self.export_dialog;
        let table = &mut self.scene.classes;
        let choice = modal(
            ctx,
            "export_las",
            theme::DIALOG_WIDE,
            icons::EXPORT,
            "Export LAS/LAZ",
            Footer {
                note: Some(&note),
                secondary: &[],
                cancel: true,
                primary: &primary,
                primary_state,
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                egui::CollapsingHeader::new(header).show(ui, |ui| {
                    for (id, name, _) in &listed {
                        let mut on = dialog.clouds.contains(id);
                        if ui.checkbox(&mut on, name).changed() {
                            dialog.clouds.retain(|cloud| cloud != id);
                            if on {
                                dialog.clouds.push(*id);
                            }
                        }
                    }
                });
                ui.label(theme::label_caps("Files"));
                ui.radio_value(&mut dialog.merged, false, "One per cloud");
                ui.radio_value(&mut dialog.merged, true, "Merged");
                ui.label(theme::label_caps("Format"));
                ui.radio_value(&mut dialog.rgb, true, "LAS 1.4 PDRF 7 (RGB)");
                ui.radio_value(&mut dialog.rgb, false, "LAS 1.4 PDRF 6");
                ui.checkbox(&mut dialog.laz, "LAZ (compressed)");
                fields_list(ui, &mut dialog.fields, &list, chosen.len());
                ui.label(theme::label_caps("Classes to include"));
                egui::ScrollArea::vertical()
                    .max_height(theme::OPEN_LIST_HEIGHT)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for entry in &classes {
                            ui.horizontal(|ui| {
                                let mut on = entry.export;
                                if ui.checkbox(&mut on, "").changed() {
                                    if let Some(live) = table.entry_mut(entry.index) {
                                        live.export = on;
                                        classes_changed = true;
                                    }
                                }
                                swatch(ui, entry.color);
                                ui.monospace(
                                    entry
                                        .code
                                        .map_or(String::new(), |code| format!("{code:>3}")),
                                );
                                ui.label(&entry.name);
                            });
                        }
                    });
                ui.label(
                    egui::RichText::new(
                        "Deleted points are left out unless checked; checked ones carry the withheld flag.",
                    )
                    .size(theme::COUNT_TEXT)
                    .color(theme::INK_3),
                );
                ui.checkbox(&mut dialog.report, "Processing report");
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
        if classes_changed {
            self.scene.mark_dirty();
        }
        if choose_folder {
            self.start_picker(ctx, DialogKind::ExportFolder);
        }
        match choice {
            Some(DialogChoice::Primary) => self.start_export(ctx),
            Some(_) => self.export_dialog.open = false,
            None => {}
        }
    }

    /// The scene's clouds with an octree, or only those in `ids`, in scene order.
    pub(super) fn export_sources(&self, ids: Option<&[u64]>) -> Vec<ExportSource> {
        self.scene
            .clouds
            .iter()
            .filter(|cloud| ids.is_none_or(|ids| ids.contains(&cloud.persistent_cloud_id)))
            .filter_map(|cloud| {
                Some(ExportSource {
                    id: cloud.persistent_cloud_id,
                    name: cloud.name.clone(),
                    octree: self.octrees.get(&cloud.key)?.clone(),
                    octree_path: cloud.output_path.clone(),
                    identity: cloud.source_identity.clone(),
                    transform: cloud.view.transform,
                    offset: cloud.metadata.offset,
                    fields: self.cloud_fields(cloud.persistent_cloud_id).0,
                    registration: self
                        .scene
                        .registrations
                        .iter()
                        .find(|record| record.moving.id == cloud.persistent_cloud_id)
                        .filter(|record| record.is_current(&cloud.view.transform))
                        .map(|record| record.source_line()),
                })
            })
            .collect()
    }

    /// The Scalar fields of the clouds `chosen` (IDs).
    fn field_list(&self, chosen: &[u64]) -> FieldList {
        let mut list = FieldList::default();
        let mut skipped = Vec::new();
        for id in chosen {
            let (usable, left_out) = self.cloud_fields(*id);
            for (field, ..) in usable {
                match list.usable.iter_mut().find(|known| known.0 == field) {
                    Some(known) => known.1 += 1,
                    None => list.usable.push((field, 1)),
                }
            }
            skipped.extend(left_out);
        }
        for (name, reason) in skipped {
            let known = |field: &(String, _)| field.0 == name;
            if !list.usable.iter().any(known) && !list.skipped.iter().any(|f| f.0 == name) {
                list.skipped.push((name, reason));
            }
        }
        list
    }

    /// (usable fields, skipped (name, reason)) of cloud `id`; a field is (name, run
    /// title or "stored in the cache", source): run fields oldest first, then
    /// stored fields whose name no run field has.
    pub(super) fn cloud_fields(&self, id: u64) -> CloudFields {
        let (mut usable, mut skipped) = (Vec::new(), Vec::new());
        for record in self.scene.analysis.fields.iter().filter(|r| r.on(id)) {
            let reason = field_skip(&self.scene, record, id).or_else(|| {
                FieldFile::open(Path::new(&record.path))
                    .is_err()
                    .then_some("file missing")
            });
            match reason {
                Some(reason) => skipped.push((record.name.clone(), reason)),
                None => {
                    let title = self
                        .scene
                        .analysis
                        .runs
                        .iter()
                        .find(|run| run.id == record.run)
                        .map_or_else(|| record.name.clone(), |run| run.title.clone());
                    let path = PathBuf::from(&record.path);
                    usable.push((record.name.clone(), title, FieldSource::File(path)));
                }
            }
        }
        let stored = (self.scene.clouds.iter())
            .find(|c| c.persistent_cloud_id == id)
            .into_iter()
            .flat_map(stored_fields);
        for (_, name, _) in stored {
            if !usable.iter().any(|field| field.0 == name) {
                let source = FieldSource::Extra(name.clone());
                usable.push((name, "stored in the cache".to_owned(), source));
            }
        }
        (usable, skipped)
    }

    /// Starts the export the dialog describes and closes the dialog.
    fn start_export(&mut self, ctx: &egui::Context) {
        let dialog = &self.export_dialog;
        let Some(folder) = dialog.folder.clone() else {
            return;
        };
        let sources = self.export_sources(Some(&dialog.clouds));
        let names: Vec<String> = if dialog.merged {
            vec![self.scene_name()]
        } else {
            sources.iter().map(|source| source.name.clone()).collect()
        };
        // (scene name, description) of each written field.
        let (mut listed, mut skipped) = (Vec::<(String, String)>::new(), Vec::new());
        for source in &sources {
            for (name, title, _) in &source.fields {
                if dialog.fields.contains(name) && !listed.iter().any(|field| field.0 == *name) {
                    listed.push((name.clone(), title.clone()));
                }
            }
            let left_out = self.cloud_fields(source.id).1;
            skipped.extend(
                (left_out.into_iter())
                    // A field no chosen cloud could export was never listed as
                    // usable, so it is left out of `seen`; only an unticked one is not reported.
                    .filter(|(name, _)| !dialog.seen.contains(name) || dialog.fields.contains(name))
                    .map(|(name, reason)| format!("{name} — {}: {reason}", source.name)),
            );
        }
        let field_names: Vec<String> = listed.iter().map(|field| field.0.clone()).collect();
        let fields = (export_names(&field_names).into_iter().zip(listed))
            .map(|(name, (_, description))| ExportField { name, description })
            .collect();
        let request = ExportRequest {
            files: file_paths(&folder, &names, dialog.laz),
            options: ExportOptions {
                classes: self
                    .scene
                    .classes
                    .entries()
                    .filter(|entry| entry.export)
                    .map(|entry| entry.index)
                    .collect(),
                rgb: dialog.rgb,
                laz: dialog.laz,
                fields,
            },
            field_names,
            skipped,
            report: dialog.report,
            classes: self.scene.classes.clone(),
            sources,
        };
        let repaint = ctx.clone();
        match ExportJob::start(request, self.scene.edits.clone(), move || {
            repaint.request_repaint()
        }) {
            Ok(job) => {
                self.export = Some(job);
                self.jobs.insert(
                    EXPORT_JOB,
                    JobStatus {
                        name: "Export LAS".to_owned(),
                        fraction: None,
                        message: "Exporting".to_owned(),
                    },
                );
                self.export_dialog.open = false;
                self.transient_error = None;
            }
            Err(error) => self.transient_error = Some(format!("Export failed: {error}")),
        }
    }

    /// Applies the running export's events to its job row, status and messages.
    pub(super) fn poll_export(&mut self) {
        let Some(job) = self.export.as_mut() else {
            return;
        };
        let mut ended = false;
        for event in job.poll() {
            let status = self.jobs.get_mut(&EXPORT_JOB);
            match event {
                ExportEvent::Waiting => {
                    if let Some(status) = status {
                        status.fraction = None;
                        status.message = "Export waiting for edits".to_owned();
                    }
                }
                ExportEvent::Progress { done, total } => {
                    if let Some(status) = status {
                        status.fraction = Some((done as f64 / total.max(1) as f64) as f32);
                        status.message = "Exporting".to_owned();
                    }
                }
                ExportEvent::Finished { points, files } => {
                    self.edit_tool.message = Some(format!(
                        "Exported {points} points to {}.",
                        files_text(files)
                    ));
                    ended = true;
                }
                ExportEvent::Failed(reason) => {
                    self.transient_error = Some(format!("Export failed: {reason}"));
                    ended = true;
                }
                ExportEvent::Cancelled => {
                    self.edit_tool.message = Some("Export cancelled.".to_owned());
                    ended = true;
                }
            }
        }
        if ended {
            self.jobs.remove(&EXPORT_JOB);
            // The thread has sent its last event; dropping the job joins it.
            self.export = None;
        }
    }

    /// Writes the processing report of every cloud and edit in the scene to `path`.
    pub(super) fn save_report(&mut self, path: &Path) {
        let sources = self.export_sources(None);
        let sources: Vec<&ExportSource> = sources.iter().collect();
        let text = report(
            &self.scene_name(),
            &sources,
            &self.scene.edits.layers(),
            &self.scene.classes,
            None,
        );
        let text = match crate::report::crs_row(self.scene.crs) {
            Some((key, value)) => text.replacen(
                "\n\n## Sources",
                &format!("\n\n- {key}: {value}\n\n## Sources"),
                1,
            ),
            None => text,
        };
        if let Err(error) = std::fs::write(path, text) {
            self.transient_error = Some(format!("Report not saved: {error}"));
        }
    }

    /// Writes the registration report of record `id` into `folder`; `DRAFT`
    /// is what the open session would apply now.
    pub(super) fn save_registration_report(&mut self, id: u64, folder: &Path) {
        let record = if id == DRAFT {
            self.register
                .as_ref()
                .ok_or_else(|| "the registration session has ended.".to_owned())
                .and_then(|session| session.record(&self.scene))
        } else {
            self.scene
                .registrations
                .iter()
                .find(|r| r.id == id)
                .cloned()
                .ok_or_else(|| format!("registration #{id} no longer exists."))
        };
        let record = match record {
            Ok(record) => record,
            Err(reason) => {
                self.transient_error = Some(format!("Report not saved: {reason}"));
                return;
            }
        };
        let mut report = crate::registration::report(&record);
        report
            .metadata
            .extend(crate::report::crs_row(self.scene.crs));
        if let Err(error) = report.write(folder) {
            self.transient_error = Some(format!("Report not saved: {error}"));
        }
    }

    pub(super) fn save_ground_report(&mut self, folder: &Path) {
        let Some(model) = &self.scene.ground else {
            self.transient_error =
                Some("Report not saved: the ground model no longer exists.".to_owned());
            return;
        };
        let mut report = model.report();
        report
            .metadata
            .extend(crate::report::crs_row(self.scene.crs));
        if let Err(error) = report.write(folder) {
            self.transient_error = Some(format!("Report not saved: {error}"));
        }
    }

    pub(super) fn save_georef_report(&mut self, folder: &Path) {
        let Some(record) = &self.scene.georeference else {
            self.transient_error =
                Some("Report not saved: the georeference no longer exists.".to_owned());
            return;
        };
        if let Err(error) = crate::georef::report(record, self.scene.crs).write(folder) {
            self.transient_error = Some(format!("Report not saved: {error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::*;
    use crate::app::tests::app_harness;
    use crate::test_support::{analysis_run, field_record, write_field, write_test_tree};
    use nebula_core::format::metadata::{Attribute, AttributeType};

    #[test]
    fn the_size_estimate_counts_each_ticked_field() {
        let mib = 1u64 << 20;
        assert_eq!(size_text(mib, false, 0), "30 MB");
        assert_eq!(size_text(mib, true, 0), "36 MB");
        assert_eq!(size_text(mib, true, 15), "96 MB");
    }

    /// Cloud 1 stores `Roughness` and `Test field`; a run's field `Test field`
    /// (run title "Test · Cloud 1") sits on it when `with_run`.
    fn stored_scene(
        with_run: bool,
    ) -> (egui_kittest::Harness<'static, NebulaApp>, tempfile::TempDir) {
        let mut harness = app_harness();
        let dir = tempfile::tempdir().unwrap();
        let app = harness.state_mut();
        app.scene = crate::scene::tests::two_cloud_scene();
        for name in ["Roughness", "Test field"] {
            let attribute = Attribute::new(name, AttributeType::Float, 1);
            app.scene.clouds[0].metadata.attributes.push(attribute);
        }
        if with_run {
            write_test_tree(&dir.path().join("tree"), None, 0);
            let octree = nebula_core::Octree::open(&dir.path().join("tree")).unwrap();
            let mut record = field_record(dir.path(), 1, &app.scene.clouds[0], 0);
            record.run = 1;
            write_field(&record, &octree, |_, _| 1.0);
            app.scene.analysis.runs.push(analysis_run(1, 0));
            app.scene.analysis.fields.push(record);
        }
        (harness, dir)
    }

    #[test]
    fn stored_fields_join_the_run_fields() {
        let (harness, _dir) = stored_scene(false);
        let (fields, skipped) = harness.state().cloud_fields(1);
        let described = |name: &str| fields.iter().find(|f| f.0 == name).unwrap().clone();
        assert!(skipped.is_empty());
        assert_eq!(fields.len(), 2);
        assert_eq!(
            described("Roughness"),
            (
                "Roughness".to_owned(),
                "stored in the cache".to_owned(),
                FieldSource::Extra("Roughness".to_owned())
            )
        );
        // The other cloud stores nothing.
        assert!(harness.state().cloud_fields(2).0.is_empty());
    }

    #[test]
    fn a_run_field_wins_over_a_stored_field_of_the_same_name() {
        let (harness, _dir) = stored_scene(true);
        let (fields, _) = harness.state().cloud_fields(1);
        let path = PathBuf::from(&harness.state().scene.analysis.fields[0].path);
        let names: Vec<&str> = fields.iter().map(|f| f.0.as_str()).collect();
        // Run fields first, then the stored one the run does not have.
        assert_eq!(names, ["Test field", "Roughness"]);
        assert_eq!(
            fields[0],
            (
                "Test field".to_owned(),
                "Test · Cloud 1".to_owned(),
                FieldSource::File(path)
            )
        );
    }

    type Harness = egui_kittest::Harness<'static, NebulaApp>;

    /// `stored_scene` with an octree per cloud, the classes to export and the
    /// Export dialog open.
    fn dialog_scene(with_run: bool) -> (Harness, tempfile::TempDir) {
        let (mut harness, dir) = stored_scene(with_run);
        let app = harness.state_mut();
        app.startup_error = None;
        let mut histogram = vec![0; 256];
        histogram[0] = 1;
        app.scene.classes.register_histogram(&histogram);
        for (index, cloud) in app.scene.clouds.iter().enumerate() {
            let path = dir.path().join(format!("export{index}"));
            write_test_tree(&path, None, 0);
            let octree = nebula_core::Octree::open(&path).unwrap();
            app.octrees.insert(cloud.key, std::sync::Arc::new(octree));
        }
        app.export_dialog.open(&app.scene, None);
        harness.run();
        (harness, dir)
    }

    /// Exports the dialog's clouds into a new folder.
    fn run_export(harness: &mut Harness) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        harness.state_mut().export_dialog.folder = Some(folder.path().to_path_buf());
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.step();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
        while harness.state().jobs.contains_key(&EXPORT_JOB) {
            assert!(
                std::time::Instant::now() < deadline,
                "export did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
            harness.step();
        }
        folder
    }

    /// (written field names, extra bytes per point) of `cloud 1.las` in `folder`.
    fn written_fields(folder: &Path) -> (Vec<String>, u16) {
        let reader = las::Reader::from_path(folder.join("cloud 1.las")).unwrap();
        let header = reader.header();
        let vlr = header.vlrs().iter().find(|vlr| vlr.record_id == 4);
        let names = vlr.map_or_else(Vec::new, |vlr| {
            (vlr.data.chunks(192))
                .map(|record| {
                    String::from_utf8_lossy(&record[4..36])
                        .trim_end_matches('\0')
                        .to_owned()
                })
                .collect()
        });
        (names, header.point_format().extra_bytes)
    }

    fn ticked(harness: &Harness) -> Vec<String> {
        harness
            .state()
            .export_dialog
            .fields
            .iter()
            .cloned()
            .collect()
    }

    #[test]
    fn the_list_shows_every_field_of_the_chosen_clouds() {
        let (harness, _dir) = dialog_scene(false);
        harness.get_by_label("SCALAR FIELDS");
        harness.get_by_label("Roughness");
        harness.get_by_label("Test field");
        assert_eq!(ticked(&harness), ["Roughness", "Test field"]);
    }

    #[test]
    fn no_scalar_fields_says_so() {
        let (mut harness, _dir) = dialog_scene(false);
        harness.state_mut().scene.clouds[0]
            .metadata
            .attributes
            .clear();
        harness.run();
        harness.get_by_label("No scalar fields");
        assert!(harness.query_by_label("All").is_none());
    }

    #[test]
    fn a_field_in_some_clouds_says_so() {
        let (harness, _dir) = dialog_scene(false);
        // Only cloud 1 stores them.
        assert_eq!(harness.query_all_by_label("in 1 of 2 clouds").count(), 2);
    }

    #[test]
    fn all_and_none_set_every_tick() {
        let (mut harness, _dir) = dialog_scene(false);
        harness.get_by_label("None").click();
        harness.run();
        assert!(ticked(&harness).is_empty());
        harness.get_by_label("Roughness").click();
        harness.run();
        assert_eq!(ticked(&harness), ["Roughness"]);
        harness.get_by_label("All").click();
        harness.run();
        assert_eq!(ticked(&harness), ["Roughness", "Test field"]);
    }

    #[test]
    fn a_new_field_is_ticked_and_an_unticked_one_stays_off() {
        let mut dialog = ExportDialog::default();
        dialog.sync_fields(["a", "b"]);
        dialog.fields.remove("a");
        dialog.sync_fields(["a", "b", "c"]);
        assert_eq!(
            dialog.fields,
            BTreeSet::from(["b".to_owned(), "c".to_owned()])
        );
        // A name that no longer exists is dropped.
        dialog.sync_fields(["b"]);
        assert_eq!(dialog.fields, BTreeSet::from(["b".to_owned()]));
    }

    #[test]
    fn an_unticked_field_is_not_exported() {
        let (mut harness, _dir) = dialog_scene(false);
        harness.get_by_label("Roughness").click();
        harness.run();
        let folder = run_export(&mut harness);
        assert_eq!(
            written_fields(folder.path()),
            (vec!["Test field".to_owned()], 4)
        );
    }

    #[test]
    fn no_fields_means_no_extra_bytes() {
        let (mut harness, _dir) = dialog_scene(false);
        harness.get_by_label("None").click();
        harness.run();
        let folder = run_export(&mut harness);
        assert_eq!(written_fields(folder.path()), (Vec::new(), 0));
    }

    #[test]
    fn a_skipped_field_is_greyed_with_its_reason() {
        let (mut harness, _dir) = dialog_scene(true);
        let record = &mut harness.state_mut().scene.analysis.fields[0];
        record.name = "Partial".to_owned();
        record.coverage = Coverage::VisiblePart;
        harness.run();
        assert!(harness
            .get_by_label("Partial")
            .accesskit_node()
            .is_disabled());
        harness.get_by_label("preview only");
        assert!(!harness.state().export_dialog.fields.contains("Partial"));
        assert!(!harness
            .get_by_label("Roughness")
            .accesskit_node()
            .is_disabled());
    }

    #[test]
    fn a_field_skipped_in_every_chosen_cloud_is_in_the_report() {
        let (mut harness, _dir) = dialog_scene(true);
        let record = &mut harness.state_mut().scene.analysis.fields[0];
        record.name = "Partial".to_owned();
        record.coverage = Coverage::VisiblePart;
        harness.run();
        let folder = run_export(&mut harness);
        let report = std::fs::read_to_string(folder.path().join("cloud 1.report.md")).unwrap();
        assert!(
            report.contains("Partial — cloud 1: preview only"),
            "{report}"
        );
    }

    #[test]
    fn unchoosing_a_cloud_keeps_its_ticks() {
        let (mut harness, _dir) = dialog_scene(false);
        harness.state_mut().export_dialog.fields.remove("Roughness");
        harness.state_mut().export_dialog.clouds = vec![2];
        harness.run();
        harness.state_mut().export_dialog.clouds = vec![1, 2];
        harness.run();
        // Still unticked, and "Test field" is still ticked.
        assert_eq!(ticked(&harness), ["Test field"]);
    }
}
