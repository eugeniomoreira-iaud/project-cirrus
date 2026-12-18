//! The Merge command and dialog: two or more clouds become one new cache,
//! written by a job (`merge_job`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use eframe::egui;
use egui_phosphor::regular as icons;
use nebula_core::export::FieldSource;
use nebula_core::Octree;
use nebula_render::CloudKey;

use super::dialogs::{modal, DialogChoice, Footer};
use super::export_dialog::bytes_text;
use super::{format_count, DialogKind, JobStatus, NebulaApp, MERGE_JOB};
use crate::analysis::{source_note, stored_field_id, stored_fields};
use crate::classes::FIRST_DELETION_INDEX;
use crate::cloud_tree::{DropAt, FolderId, NodeRef};
use crate::edits::remaining_bounds;
use crate::export::ExportSource;
use crate::merge_job::{estimate, merge_conflict, valid_name, MergeEvent, MergeJob, MergeRequest};
use crate::open_jobs::OpenRequest;
use crate::scene::{color_availability, CloudState};
use crate::theme;
use crate::undo::EditCommand;

/// What a merge needs to finish, fixed when it starts: the dialog may change
/// before the result is in.
pub(super) struct MergePlan {
    /// The scene it began in; a replaced scene numbers its clouds again.
    epoch: u64,
    /// The cache being written, `{folder}/{name}.octree`.
    pub(super) output: PathBuf,
    /// Persistent IDs of the merged clouds, in the Scene panel's order.
    originals: Vec<u64>,
    /// Show the **Source** field.
    source: bool,
}

/// What the dialog merges. The lines below are read from the clouds when it
/// opens, so the dialog never reads a field file while it draws.
#[derive(Default)]
pub(super) struct MergeDialog {
    pub open: bool,
    /// Persistent IDs of the clouds, in the Scene panel's order.
    pub clouds: Vec<u64>,
    pub name: String,
    pub folder: Option<PathBuf>,
    /// Add the **Source** field.
    pub source: bool,
    /// The clouds' names, in `clouds` order.
    pub names: Vec<String>,
    pub fields: Option<String>,
    /// The fields export would also leave out, one line each.
    pub left_out: Vec<String>,
    pub colour: Option<String>,
    /// Clouds with every point deleted.
    pub emptied: Vec<String>,
    pub estimate: String,
}

/// `a`, `a and b`, `a, b and c`.
fn list(names: &[String]) -> String {
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        Some((last, _)) => last.clone(),
        None => String::new(),
    }
}

/// `12 in all, 4 not in every cloud (no value there)`; `per_cloud` holds each
/// cloud's field names.
fn fields_line(per_cloud: &[Vec<String>]) -> Option<String> {
    let mut all: Vec<&String> = per_cloud.iter().flatten().collect();
    all.sort();
    all.dedup();
    if all.is_empty() {
        return None;
    }
    let partial = all
        .iter()
        .filter(|field| !per_cloud.iter().all(|cloud| cloud.contains(field)))
        .count();
    let mut line = format!("{} in all", all.len());
    if partial > 0 {
        let _ = write!(line, ", {partial} not in every cloud (no value there)");
    }
    Some(line)
}

/// `station 3 has none: its points are grey`.
fn colour_line(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [name] => Some(format!("{name} has none: its points are grey")),
        _ => Some(format!("{} have none: their points are grey", list(names))),
    }
}

/// `About 42 M points, about 1.3 GB`.
fn estimate_line(points: u64, bytes: u64) -> String {
    let points = if points >= 1_000_000 {
        format!("{:.0} M", points as f64 / 1e6)
    } else {
        format_count(points)
    };
    format!("About {points} points, about {}", bytes_text(bytes as f64))
}

impl NebulaApp {
    /// The clouds of `ids` that are open, in the Scene panel's order.
    fn merge_targets(&self, ids: &[u64]) -> Vec<u64> {
        let open = |id: u64| {
            self.scene.clouds.iter().any(|cloud| {
                cloud.persistent_cloud_id == id && self.octrees.contains_key(&cloud.key)
            })
        };
        (self.scene.tree.order().into_iter())
            .filter(|id| ids.contains(id) && open(*id))
            .collect()
    }

    /// The selected clouds Merge would take.
    pub(super) fn merge_selection(&self) -> Vec<u64> {
        let selected: Vec<u64> = (self.scene.selected_states().into_iter())
            .map(|cloud| cloud.persistent_cloud_id)
            .collect();
        self.merge_targets(&selected)
    }

    /// Why `targets` cannot merge now.
    pub(super) fn merge_reason(&self, targets: &[u64]) -> Result<(), &'static str> {
        if targets.len() < 2 {
            Err("Select two or more clouds")
        } else if self.merge.is_some() {
            Err("A merge is running")
        } else if targets
            .iter()
            .any(|id| !self.scene.edits.incomplete(*id).is_empty())
        {
            Err("Wait for running edits")
        } else {
            Ok(())
        }
    }

    /// Why Merge clouds in folder `id` cannot run now.
    pub(super) fn merge_folder_reason(&self, id: FolderId) -> Result<(), &'static str> {
        self.merge_reason(&self.merge_targets(&self.scene.tree.clouds_in(id)))
    }

    /// Opens the dialog for the clouds in folder `id`, in tree order.
    pub(super) fn merge_folder(&mut self, id: FolderId) {
        match self.merge_folder_reason(id) {
            Ok(()) => self.open_merge(self.merge_targets(&self.scene.tree.clouds_in(id))),
            Err(reason) => self.transient_error = Some(reason.to_owned()),
        }
    }

    /// The sources of `ids`, in that order.
    fn merge_sources(&self, ids: &[u64]) -> Vec<ExportSource> {
        let mut sources = self.export_sources(Some(ids));
        sources.sort_by_key(|source| ids.iter().position(|id| *id == source.id));
        sources
    }

    /// Opens the dialog for `ids`, which `merge_targets` ordered.
    pub(super) fn open_merge(&mut self, ids: Vec<u64>) {
        let sources = self.merge_sources(&ids);
        let Some(first) = sources.first() else {
            return;
        };
        let folder = (self.scene.clouds.iter())
            .find(|cloud| cloud.persistent_cloud_id == first.id)
            .and_then(|cloud| cloud.output_path.parent())
            .map(Path::to_path_buf);
        let (name, mut left_out) = (first.name.clone(), Vec::new());
        let mut colourless = Vec::new();
        let mut emptied = Vec::new();
        for source in &sources {
            let skipped = self.cloud_fields(source.id).1;
            left_out.extend(
                (skipped.into_iter())
                    .map(|(name, reason)| format!("{name} — {}: {reason}", source.name)),
            );
            let cloud = self
                .scene
                .clouds
                .iter()
                .find(|cloud| cloud.persistent_cloud_id == source.id);
            if cloud.is_some_and(|cloud| !color_availability(&cloud.metadata.attributes).rgb) {
                colourless.push(source.name.clone());
            }
            // Only a cloud whose deletions could cover it is scanned.
            let deleted: u64 = (self.active_layers(source.id).iter())
                .filter(|(spec, _)| spec.target >= FIRST_DELETION_INDEX)
                .map(|(_, members)| members.point_count())
                .sum();
            let cancel = AtomicBool::new(false);
            if deleted >= source.octree.metadata().points
                && remaining_bounds(&self.scene.edits, source.id, &source.octree, &cancel).is_none()
            {
                emptied.push(source.name.clone());
            }
        }
        let (points, bytes) = estimate(&sources);
        // The "Source" field the dialog ticks by default: one f32 per point.
        let bytes = bytes + points * std::mem::size_of::<f32>() as u64;
        // Analysis fields, then the fields the cloud's cache stores.
        let per_cloud: Vec<Vec<String>> = sources
            .iter()
            .map(|source| {
                let analysis = (source.fields.iter())
                    .filter(|field| matches!(field.2, FieldSource::File(_)))
                    .map(|field| field.0.clone());
                let stored = (self.scene.clouds.iter())
                    .find(|cloud| cloud.persistent_cloud_id == source.id)
                    .into_iter()
                    .flat_map(|cloud| stored_fields(cloud).into_iter().map(|field| field.1));
                analysis.chain(stored).collect()
            })
            .collect();
        self.merge_dialog = MergeDialog {
            open: true,
            clouds: ids,
            name,
            folder,
            source: true,
            names: sources.iter().map(|source| source.name.clone()).collect(),
            fields: fields_line(&per_cloud),
            left_out,
            colour: colour_line(&colourless),
            emptied,
            estimate: estimate_line(points, bytes),
        };
    }

    pub(super) fn merge_dialog_ui(&mut self, ctx: &egui::Context) {
        if !self.merge_dialog.open {
            return;
        }
        if self.merge_targets(&self.merge_dialog.clouds).len() < 2 {
            self.merge_dialog.open = false;
            return;
        }
        let dialog = &self.merge_dialog;
        let folder = dialog.folder.as_deref();
        let problem = if dialog.name.is_empty() {
            None
        } else if !valid_name(folder.unwrap_or(Path::new("")), &dialog.name) {
            Some(format!("\"{}\" is not a valid name", dialog.name))
        } else {
            // ponytail: stats the targets every frame the dialog is open, as export does.
            folder
                .and_then(|folder| merge_conflict(folder, &dialog.name))
                .map(|path| {
                    let file = path.file_name().unwrap_or_default().to_string_lossy();
                    format!("{file} already exists there. Choose another name or folder.")
                })
        };
        let primary_state = if dialog.folder.is_none() {
            Err("Choose a folder")
        } else if dialog.name.is_empty() {
            Err("Enter a name")
        } else if problem.is_some() {
            Err("Fix the name")
        } else if dialog.emptied.len() == dialog.names.len() {
            Err("Nothing to merge")
        } else {
            Ok(())
        };
        let title = format!("Merge {} clouds", dialog.names.len());
        let can_choose = self.engine.is_some() && self.picker.is_none();
        let mut choose_folder = false;
        let dialog = &mut self.merge_dialog;
        let note = dialog.estimate.clone();
        let choice = modal(
            ctx,
            "merge_clouds",
            theme::DIALOG_WIDE,
            icons::ARROWS_MERGE,
            &title,
            Footer {
                note: Some(&note),
                secondary: &[],
                cancel: true,
                primary: "Merge",
                primary_state,
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                ui.label(theme::label_caps("Name"));
                ui.add(egui::TextEdit::singleline(&mut dialog.name).desired_width(f32::INFINITY));
                if let Some(problem) = &problem {
                    ui.colored_label(ui.visuals().error_fg_color, problem);
                }
                ui.horizontal(|ui| {
                    ui.label(theme::label_caps("Save to"));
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
                ui.checkbox(&mut dialog.source, "Add a \"Source\" scalar field");
                let numbered: Vec<String> = (dialog.names.iter().enumerate())
                    .map(|(index, name)| format!("{index} {name}"))
                    .collect();
                ui.label(
                    egui::RichText::new(numbered.join(" · "))
                        .size(theme::COUNT_TEXT)
                        .color(theme::INK_3),
                );
                if dialog.fields.is_some() || !dialog.left_out.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(theme::label_caps("Fields"));
                        let line = dialog.fields.as_deref().unwrap_or("none to carry over");
                        let response = ui.label(line);
                        if !dialog.left_out.is_empty() {
                            response.on_hover_text(format!(
                                "Left out, as export leaves them out:\n{}",
                                dialog.left_out.join("\n")
                            ));
                        }
                    });
                }
                if let Some(colour) = &dialog.colour {
                    ui.horizontal(|ui| {
                        ui.label(theme::label_caps("Colour"));
                        ui.label(colour);
                    });
                }
                if !dialog.emptied.is_empty() {
                    ui.label(format!(
                        "{}: every point is deleted, nothing is taken from there.",
                        list(&dialog.emptied)
                    ));
                }
            },
        );
        if choose_folder {
            self.start_picker(ctx, DialogKind::MergeFolder);
        }
        match choice {
            Some(DialogChoice::Primary) => self.start_merge(ctx),
            Some(_) => self.merge_dialog.open = false,
            None => {}
        }
    }

    /// Starts the merge the dialog describes and closes the dialog.
    fn start_merge(&mut self, ctx: &egui::Context) {
        let Some(folder) = self.merge_dialog.folder.clone() else {
            return;
        };
        let ids = self.merge_targets(&self.merge_dialog.clouds);
        if let Err(reason) = self.merge_reason(&ids) {
            self.transient_error = Some(format!("Merge failed: {reason}"));
            return;
        }
        let output = folder.join(format!("{}.octree", self.merge_dialog.name));
        let request = MergeRequest {
            sources: self.merge_sources(&ids),
            name: self.merge_dialog.name.clone(),
            folder,
            source_field: self.merge_dialog.source,
            memory_budget: self.open_manager.conversion_memory_budget,
            threads: self.open_manager.conversion_threads,
        };
        let plan = MergePlan {
            epoch: self.scene_epoch,
            output,
            originals: ids,
            source: self.merge_dialog.source,
        };
        let repaint = ctx.clone();
        match MergeJob::start(request, self.scene.edits.clone(), move || {
            repaint.request_repaint()
        }) {
            Ok(job) => {
                self.merge = Some(job);
                self.merge_plan = Some(plan);
                self.jobs.insert(
                    MERGE_JOB,
                    JobStatus {
                        name: "Merge clouds".to_owned(),
                        fraction: None,
                        message: "Merging".to_owned(),
                    },
                );
                self.merge_dialog.open = false;
                self.transient_error = None;
            }
            Err(error) => self.transient_error = Some(format!("Merge failed: {error}")),
        }
    }

    /// Applies the running merge's events to its job row and messages.
    pub(super) fn poll_merge(&mut self) {
        let Some(job) = self.merge.as_mut() else {
            return;
        };
        let mut ended = false;
        let mut output = None;
        for event in job.poll() {
            let status = self.jobs.get_mut(&MERGE_JOB);
            match event {
                MergeEvent::Waiting => {
                    if let Some(status) = status {
                        status.fraction = None;
                        status.message = "Merge waiting for edits".to_owned();
                    }
                }
                MergeEvent::Progress { done, total } => {
                    if let Some(status) = status {
                        status.fraction = Some((done as f64 / total.max(1) as f64) as f32);
                        status.message = "Merging".to_owned();
                    }
                }
                MergeEvent::Finished { output: path, .. } => {
                    output = Some(path);
                    ended = true;
                }
                MergeEvent::Failed(reason) => {
                    self.transient_error = Some(format!("Merge failed: {reason}"));
                    ended = true;
                }
                MergeEvent::Cancelled => {
                    self.edit_tool.message = Some("Merge cancelled.".to_owned());
                    ended = true;
                }
            }
        }
        if ended {
            self.jobs.remove(&MERGE_JOB);
            // The thread has sent its last event; dropping the job joins it.
            self.merge = None;
            let plan = self.merge_plan.take();
            if let (Some(output), Some(plan)) = (output, plan) {
                self.open_merged(output, plan);
            }
        }
    }

    /// Opens the merged cache; `finish_merge` adds it when it is ready.
    fn open_merged(&mut self, output: PathBuf, plan: MergePlan) {
        if plan.epoch != self.scene_epoch {
            self.transient_error = Some(not_added(&output));
            return;
        }
        let request = OpenRequest::Existing(output.clone());
        match self.open_manager.submit(request.clone()) {
            Ok(job) => {
                self.track(Ok(job), request);
                self.merge_opens.insert(job, plan);
            }
            Err(error) => {
                self.transient_error = Some(format!(
                    "Merged to {}, but it did not open: {}",
                    output.display(),
                    error.message
                ));
            }
        }
    }

    /// Adds the opened merged cloud after its first original that is still
    /// open, selected, and hides the originals, as one undo step.
    pub(super) fn finish_merge(&mut self, plan: MergePlan, cloud: CloudState, octree: Arc<Octree>) {
        let key = cloud.key;
        if plan.epoch != self.scene_epoch {
            self.transient_error = Some(not_added(&cloud.output_path));
            drop(octree);
            self.open_manager.close_cloud(key);
            return;
        }
        let open = |id: &u64| {
            self.scene
                .clouds
                .iter()
                .find(|c| c.persistent_cloud_id == *id)
        };
        let originals: Vec<&CloudState> = plan.originals.iter().filter_map(open).collect();
        let first = originals.first().map(|cloud| cloud.persistent_cloud_id);
        // A cloud the user hid stays as it is when undo shows the others.
        let hidden: Vec<CloudKey> = (originals.iter())
            .filter(|cloud| cloud.view.visible)
            .map(|cloud| cloud.key)
            .collect();
        // The attribute is `Source 2` when an input already had a `Source`.
        let source = (cloud.metadata.attributes.iter())
            .rfind(|attribute| source_note(attribute).is_some())
            .filter(|_| plan.source)
            .map(|attribute| stored_field_id(&attribute.name));
        if let Err(error) = self.scene.add_cloud(cloud) {
            self.transient_error = Some(error);
            self.open_manager.close_cloud(key);
            return;
        }
        let id = self
            .scene
            .clouds
            .last()
            .expect("just added")
            .persistent_cloud_id;
        if let Some(first) = first {
            // The original is in the tree, so the move cannot fail.
            let _ = (self.scene.tree)
                .move_node(NodeRef::Cloud(id), DropAt::After(NodeRef::Cloud(first)));
        }
        self.octrees.insert(key, Arc::clone(&octree));
        if let Some(engine) = &mut self.engine {
            engine.attach(key, octree);
            self.awaiting_first_draw.insert(key);
        }
        self.start_cloud_edits(key);
        if let Some(field) = source {
            let _ = self.scene.show_field(field);
        }
        for key in &hidden {
            let _ = self.scene.set_visible(*key, false);
        }
        let added = EditCommand::AddCloud { key };
        self.scene.history.push(if hidden.is_empty() {
            added
        } else {
            EditCommand::Group(vec![added, EditCommand::HideClouds { keys: hidden }])
        });
        self.edit_tool.message = Some("Merged. Originals are hidden · Ctrl Z".to_owned());
        self.forget_error_after_ready();
    }
}

fn not_added(output: &Path) -> String {
    format!(
        "Merged to {}, but the scene changed: the cloud was not added.",
        output.display()
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use egui_kittest::kittest::{NodeT, Queryable};
    use nebula_core::edits::{LayerSpec, Members, SelectOp};
    use nebula_core::format::layout::RecordLayout;
    use nebula_core::format::metadata::{Attribute, AttributeType};
    use nebula_render::ColorMode;

    use super::*;
    use crate::analysis::stored_field_id;
    use crate::app::parts::tests::Harness;
    use crate::app::tests::app_harness;
    use crate::commands::Command;
    use crate::edits::LayerState;
    use crate::open_jobs::ProtectReason;
    use crate::test_support::{analysis_run, field_record, lattice_cloud, write_field};

    /// `count` clouds of four points each, all selected, caches in `dir`.
    fn merge_app(dir: &Path, count: u64) -> Harness {
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        for id in 0..count {
            let points: Vec<[f64; 3]> = (0..4)
                .map(|i| [f64::from(i) + 10.0 * id as f64, 0.0, 0.0])
                .collect();
            let (mut cloud, octree) = lattice_cloud(dir, 100 + id, &points);
            cloud.output_path = dir.join(format!("cloud{}.octree", 100 + id));
            app.octrees.insert(cloud.key, octree);
            app.scene.add_cloud(cloud).unwrap();
        }
        app.scene.selected_clouds = app.scene.clouds.iter().map(|cloud| cloud.key).collect();
        harness.run();
        harness
    }

    fn open_dialog(harness: &mut Harness) {
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        assert_eq!(app.command_state(Command::MergeClouds), Ok(()));
        app.run_command(&ctx, Command::MergeClouds);
        harness.run();
    }

    fn merge_disabled(harness: &Harness) -> bool {
        harness.get_by_label("Merge").accesskit_node().is_disabled()
    }

    #[test]
    fn merge_needs_two_clouds() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        let app = harness.state_mut();
        assert_eq!(app.command_state(Command::MergeClouds), Ok(()));
        app.scene.selected_clouds.truncate(1);
        assert_eq!(
            app.command_state(Command::MergeClouds),
            Err("Select two or more clouds")
        );
        app.scene.selected_clouds.clear();
        assert_eq!(
            app.command_state(Command::MergeClouds),
            Err("Select two or more clouds")
        );
    }

    #[test]
    fn merge_waits_for_running_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        let app = harness.state_mut();
        let id = app.scene.clouds[1].persistent_cloud_id;
        let target = app.scene.classes.add_deletion("Deleted".to_owned());
        let spec = LayerSpec {
            id: 1,
            ops: vec![SelectOp::Invert],
            target,
            visible: vec![0],
            clip: None,
            scene_clip: None,
        };
        app.scene.edits.push(id, spec);
        app.scene.edits.set_state(1, LayerState::Active);
        assert_eq!(
            app.command_state(Command::MergeClouds),
            Err("Wait for running edits")
        );
    }

    #[test]
    fn the_dialog_fills_name_and_folder_from_the_first_cloud() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 3);
        open_dialog(&mut harness);
        let app = harness.state();
        let dialog = &app.merge_dialog;
        assert!(dialog.open && dialog.source);
        assert_eq!(dialog.name, "cloud 100");
        assert_eq!(dialog.folder.as_deref(), Some(dir.path()));
        assert_eq!(dialog.names, ["cloud 100", "cloud 101", "cloud 102"]);
        harness.get_by_label("Merge 3 clouds");
        harness.get_by_label("Add a \"Source\" scalar field");
        harness.get_by_label("0 cloud 100 · 1 cloud 101 · 2 cloud 102");
        harness.get_by_label_contains("About 12 points, about");
        assert!(!merge_disabled(&harness));
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(!harness.state().merge_dialog.open);
    }

    #[test]
    fn fields_line_counts_fields_missing_from_some_clouds() {
        let names = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let clouds = [names(&["a", "b"]), names(&["a"]), names(&["a", "c"])];
        assert_eq!(
            fields_line(&clouds).as_deref(),
            Some("3 in all, 2 not in every cloud (no value there)")
        );
        assert_eq!(
            fields_line(&[names(&["a"]), names(&["a"])]).as_deref(),
            Some("1 in all")
        );
        assert_eq!(fields_line(&[names(&[]), names(&[])]), None);

        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        let app = harness.state_mut();
        let record = field_record(dir.path(), 0, &app.scene.clouds[0], 0);
        write_field(&record, &app.octrees[&app.scene.clouds[0].key], |_, _| 0.5);
        app.scene.add_run(analysis_run(0, 0), vec![record]);
        open_dialog(&mut harness);
        let line = "1 in all, 1 not in every cloud (no value there)";
        assert_eq!(harness.state().merge_dialog.fields.as_deref(), Some(line));
        harness.get_by_label(line);
    }

    #[test]
    fn colour_line_names_clouds_without_colour() {
        let name = |n: &str| vec![n.to_owned()];
        assert_eq!(
            colour_line(&name("station 3")).as_deref(),
            Some("station 3 has none: its points are grey")
        );
        let two = ["a".to_owned(), "b".to_owned()];
        assert_eq!(
            colour_line(&two).as_deref(),
            Some("a and b have none: their points are grey")
        );
        assert_eq!(colour_line(&[]), None);

        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        let app = harness.state_mut();
        let rgb = RecordLayout::standard_attributes(true, false, false, &[])
            .into_iter()
            .find(|attribute| attribute.name == "rgb")
            .unwrap();
        app.scene.clouds[0].metadata.attributes.push(rgb);
        open_dialog(&mut harness);
        let line = "cloud 101 has none: its points are grey";
        assert_eq!(harness.state().merge_dialog.colour.as_deref(), Some(line));
        harness.get_by_label(line);
    }

    #[test]
    fn the_estimate_reads_in_millions() {
        assert_eq!(
            estimate_line(42_000_000, 1_395_864_371),
            "About 42 M points, about 1.3 GB"
        );
        assert_eq!(estimate_line(12_345, 0), "About 12,345 points, about 0 MB");
    }

    #[test]
    fn an_existing_octree_disables_merge_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        open_dialog(&mut harness);
        std::fs::create_dir(dir.path().join("taken.octree")).unwrap();
        std::fs::create_dir(dir.path().join("half.octree.partial")).unwrap();
        for (name, file) in [("taken", "taken.octree"), ("half", "half.octree.partial")] {
            harness.state_mut().merge_dialog.name = name.to_owned();
            harness.run();
            harness.get_by_label(&format!(
                "{file} already exists there. Choose another name or folder."
            ));
            assert!(merge_disabled(&harness));
        }
        harness.state_mut().merge_dialog.name = "fresh".to_owned();
        harness.run();
        assert!(!merge_disabled(&harness));
    }

    #[test]
    fn an_invalid_file_name_disables_merge() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        open_dialog(&mut harness);
        harness.state_mut().merge_dialog.name = "a/b".to_owned();
        harness.run();
        harness.get_by_label("\"a/b\" is not a valid name");
        assert!(merge_disabled(&harness));
        harness.state_mut().merge_dialog.name = String::new();
        harness.run();
        assert!(merge_disabled(&harness));
    }

    #[test]
    fn a_folder_merges_its_clouds_in_tree_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 3);
        let app = harness.state_mut();
        let ids: Vec<u64> = app
            .scene
            .clouds
            .iter()
            .map(|c| c.persistent_cloud_id)
            .collect();
        let folder = app.scene.tree.new_folder("Station", &[ids[2], ids[0]]);
        let lonely = app.scene.tree.new_folder("Alone", &[ids[1]]);
        assert_eq!(
            app.merge_folder_reason(lonely),
            Err("Select two or more clouds")
        );
        assert_eq!(app.merge_folder_reason(folder), Ok(()));
        app.merge_folder(folder);
        let dialog = &app.merge_dialog;
        assert!(dialog.open);
        assert_eq!(dialog.clouds, [ids[2], ids[0]]);
        assert_eq!(dialog.names, ["cloud 102", "cloud 100"]);
        assert_eq!(dialog.name, "cloud 102");
    }

    #[test]
    fn a_running_merge_blocks_another() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        open_dialog(&mut harness);
        let ctx = harness.ctx.clone();
        harness.state_mut().start_merge(&ctx);
        let app = harness.state();
        assert!(app.merge.is_some() && !app.merge_dialog.open);
        assert_eq!(
            app.command_state(Command::MergeClouds),
            Err("A merge is running")
        );
    }

    #[test]
    fn the_job_row_cancels_the_merge() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        open_dialog(&mut harness);
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.start_merge(&ctx);
        assert_eq!(app.jobs[&MERGE_JOB].name, "Merge clouds");
        app.cancel_job(MERGE_JOB);
        assert_eq!(app.jobs[&MERGE_JOB].message, "Cancelling merge");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while harness.state().merge.is_some() {
            assert!(std::time::Instant::now() < deadline, "merge did not end");
            std::thread::sleep(std::time::Duration::from_millis(5));
            harness.state_mut().poll_merge();
        }
        assert!(!harness.state().jobs.contains_key(&MERGE_JOB));
        assert_eq!(harness.state().current_error(), None);
    }

    #[test]
    fn the_merge_button_writes_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        open_dialog(&mut harness);
        harness.get_by_label("Merge").click();
        harness.step();
        assert!(!harness.state().merge_dialog.open);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while harness.state().merge.is_some() || !harness.state().merge_opens.is_empty() {
            assert!(std::time::Instant::now() < deadline, "merge did not end");
            std::thread::sleep(std::time::Duration::from_millis(5));
            harness.step();
        }
        assert!(dir
            .path()
            .join("cloud 100.octree")
            .join("metadata.json")
            .exists());
    }

    #[test]
    fn a_cloud_with_every_point_deleted_is_noted_in_the_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 3);
        let app = harness.state_mut();
        let id = app.scene.clouds[1].persistent_cloud_id;
        let target = app.scene.classes.add_deletion("Deleted".to_owned());
        let spec = LayerSpec {
            id: 1,
            ops: vec![SelectOp::Invert],
            target,
            visible: vec![0],
            clip: None,
            scene_clip: None,
        };
        app.scene.edits.push(id, spec);
        app.scene.edits.update(1, |layer| {
            let mut members = Members::default();
            assert!(members.insert("r", 4, vec![0, 1, 2, 3]));
            layer.members = members;
            layer.complete = true;
        });
        app.scene.edits.set_state(1, LayerState::Active);
        open_dialog(&mut harness);
        assert_eq!(harness.state().merge_dialog.emptied, ["cloud 101"]);
        harness.get_by_label("cloud 101: every point is deleted, nothing is taken from there.");
        assert!(!merge_disabled(&harness));
    }

    /// Starts the merge of the app's clouds from the dialog.
    fn start(harness: &mut Harness) {
        open_dialog(harness);
        let ctx = harness.ctx.clone();
        harness.state_mut().start_merge(&ctx);
    }

    /// Polls until the merge is over and its result is in or refused.
    fn wait(harness: &mut Harness) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while harness.state().merge.is_some() || !harness.state().merge_opens.is_empty() {
            assert!(Instant::now() < deadline, "merge did not end");
            std::thread::sleep(Duration::from_millis(5));
            let app = harness.state_mut();
            app.poll_merge();
            app.poll_open_jobs();
        }
    }

    fn merged_app(dir: &Path) -> Harness {
        let mut harness = merge_app(dir, 2);
        start(&mut harness);
        wait(&mut harness);
        harness
    }

    #[test]
    fn a_finished_merge_adds_the_cloud_and_hides_the_originals() {
        let dir = tempfile::tempdir().unwrap();
        let harness = merged_app(dir.path());
        let app = harness.state();
        let [first, second, merged] = &app.scene.clouds[..] else {
            panic!("three clouds");
        };
        assert!(!first.view.visible && !second.view.visible && merged.view.visible);
        assert_eq!(
            (merged.name.as_str(), merged.metadata.points),
            ("cloud 100", 8)
        );
        assert!(merged.metadata.sources.is_empty());
        assert_eq!(app.scene.selected_clouds, [merged.key]);
        // Next to the first original.
        let ids = [first, merged, second].map(|cloud| cloud.persistent_cloud_id);
        assert_eq!(app.scene.tree.order(), ids);
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Merged. Originals are hidden · Ctrl Z")
        );
        assert_eq!(app.scene.history.undo_len(), 1);
        assert!(app.merge.is_none() && !app.jobs.contains_key(&MERGE_JOB));
        assert_eq!(app.current_error(), None);
    }

    #[test]
    fn ctrl_z_removes_the_merged_cloud_and_shows_the_originals() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merged_app(dir.path());
        let app = harness.state_mut();
        let key = app.scene.clouds[2].key;
        let shown = |app: &NebulaApp, count: usize| {
            assert_eq!(app.scene.clouds.len(), count);
            app.scene
                .clouds
                .iter()
                .map(|cloud| cloud.view.visible)
                .collect::<Vec<_>>()
        };
        for _ in 0..2 {
            app.undo();
            assert_eq!(shown(app, 2), [true, true]);
            assert!(app.scene.shelved.contains_key(&key));
            assert!(dir
                .path()
                .join("cloud 100.octree")
                .join("metadata.json")
                .exists());
            app.redo();
            assert_eq!(shown(app, 3), [false, false, true]);
            assert_eq!(app.scene.selected_clouds, [key]);
        }
    }

    #[test]
    fn a_closed_original_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        start(&mut harness);
        let app = harness.state_mut();
        let first = app.scene.clouds[0].key;
        app.scene.remove_cloud(first);
        wait(&mut harness);
        let app = harness.state_mut();
        let [second_cloud, merged] = &app.scene.clouds[..] else {
            panic!("two clouds");
        };
        assert!(!second_cloud.view.visible && merged.view.visible);
        assert_eq!(
            app.scene.tree.order(),
            [second_cloud.persistent_cloud_id, merged.persistent_cloud_id]
        );
        app.undo();
        assert_eq!(app.scene.clouds.len(), 1);
        assert!(app.scene.clouds[0].view.visible);
    }

    #[test]
    fn a_merged_cloud_arrives_alone_when_every_original_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        start(&mut harness);
        let app = harness.state_mut();
        let keys: Vec<_> = app.scene.clouds.iter().map(|cloud| cloud.key).collect();
        for key in keys {
            app.scene.remove_cloud(key);
        }
        wait(&mut harness);
        let app = harness.state_mut();
        assert_eq!(app.scene.clouds.len(), 1);
        assert!(app.scene.clouds[0].view.visible);
        assert_eq!(app.scene.history.undo_len(), 1);
        app.undo();
        assert!(app.scene.clouds.is_empty());
    }

    #[test]
    fn a_failed_merge_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        let app = harness.state_mut();
        // Every point deleted: the merge has nothing to write.
        for (index, layer) in [(0, 1), (1, 2)] {
            let id = app.scene.clouds[index].persistent_cloud_id;
            let target = app.scene.classes.add_deletion(format!("Deleted {layer}"));
            let spec = LayerSpec {
                id: layer,
                ops: vec![SelectOp::Invert],
                target,
                visible: vec![0],
                clip: None,
                scene_clip: None,
            };
            app.scene.edits.push(id, spec);
            app.scene.edits.update(layer, |edit| {
                let mut members = Members::default();
                assert!(members.insert("r", 4, vec![0, 1, 2, 3]));
                edit.members = members;
                edit.complete = true;
            });
            app.scene.edits.set_state(layer, LayerState::Active);
        }
        let selected = app.scene.selected_clouds.clone();
        start(&mut harness);
        wait(&mut harness);
        let app = harness.state();
        let error = app.current_error().unwrap();
        assert!(error.starts_with("Merge failed: ") && error.contains("Nothing to merge"));
        assert_eq!(app.scene.clouds.len(), 2);
        assert!(app.scene.clouds.iter().all(|cloud| cloud.view.visible));
        assert_eq!(app.scene.selected_clouds, selected);
        assert_eq!(app.scene.history.undo_len(), 0);
        assert!(!app.jobs.contains_key(&MERGE_JOB) && app.merge_opens.is_empty());
        assert!(!dir.path().join("cloud 100.octree").exists());
    }

    #[test]
    fn the_merged_cloud_shows_source_when_ticked() {
        let source = |ticked: bool| {
            let dir = tempfile::tempdir().unwrap();
            let mut harness = merge_app(dir.path(), 2);
            open_dialog(&mut harness);
            harness.state_mut().merge_dialog.source = ticked;
            let ctx = harness.ctx.clone();
            harness.state_mut().start_merge(&ctx);
            wait(&mut harness);
            let app = harness.state();
            let merged = &app.scene.clouds[2];
            (
                app.scene
                    .analysis
                    .shown
                    .get(&merged.persistent_cloud_id)
                    .map(|s| s.field),
                matches!(merged.view.color, ColorMode::Scalar { .. }),
                merged
                    .metadata
                    .attributes
                    .iter()
                    .any(|a| a.name == "Source"),
            )
        };
        assert_eq!(source(true), (Some(stored_field_id("Source")), true, true));
        assert_eq!(source(false), (None, false, false));
    }

    #[test]
    fn merged_cloud_is_a_protected_cache() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        start(&mut harness);
        let output = dir.path().join("cloud 100.octree");
        let merged = (output, ProtectReason::Merged);
        // While it opens, then once it is in the scene.
        let deadline = Instant::now() + Duration::from_secs(60);
        while harness.state().merge.is_some() {
            assert!(Instant::now() < deadline, "merge did not end");
            std::thread::sleep(Duration::from_millis(5));
            harness.state_mut().poll_merge();
        }
        assert!(!harness.state().merge_opens.is_empty());
        assert_eq!(harness.state().protected_caches(), [merged]);
        wait(&mut harness);
        let app = harness.state();
        let path = app.scene.clouds[2].output_path.clone();
        assert_eq!(app.protected_caches(), [(path, ProtectReason::Merged)]);
    }

    #[test]
    fn a_running_merges_output_is_a_protected_cache() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        start(&mut harness);
        // Listed nowhere else: the merged cloud is not in the scene yet.
        let output = dir.path().join("cloud 100.octree");
        assert!(harness.state().merge.is_some());
        assert_eq!(
            harness.state().protected_caches(),
            [(output, ProtectReason::Merged)]
        );
        wait(&mut harness);
    }

    #[test]
    fn a_stored_field_counts_in_the_dialogs_fields_line() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        let app = harness.state_mut();
        let stored = Attribute::new("Source", AttributeType::Float, 1);
        app.scene.clouds[0].metadata.attributes.push(stored);
        open_dialog(&mut harness);
        let line = "1 in all, 1 not in every cloud (no value there)";
        assert_eq!(harness.state().merge_dialog.fields.as_deref(), Some(line));
    }

    #[test]
    fn a_replaced_scene_never_gets_the_merged_cloud() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merge_app(dir.path(), 2);
        // While the merge runs.
        start(&mut harness);
        harness.state_mut().scene_epoch += 1;
        wait(&mut harness);
        let app = harness.state_mut();
        assert_eq!(app.scene.clouds.len(), 2);
        assert!(app.scene.clouds.iter().all(|cloud| cloud.view.visible));
        let error = app.current_error().unwrap();
        assert!(error.contains("the scene changed") && error.contains("cloud 100.octree"));

        // While its result opens.
        app.transient_error = None;
        app.merge_dialog.name = "second".to_owned();
        let ctx = harness.ctx.clone();
        harness.state_mut().start_merge(&ctx);
        let deadline = Instant::now() + Duration::from_secs(60);
        while harness.state().merge.is_some() {
            assert!(Instant::now() < deadline, "merge did not end");
            std::thread::sleep(Duration::from_millis(5));
            harness.state_mut().poll_merge();
        }
        harness.state_mut().scene_epoch += 1;
        wait(&mut harness);
        let app = harness.state();
        assert_eq!(app.scene.clouds.len(), 2);
        assert!(app.current_error().unwrap().contains("the scene changed"));
    }
}
