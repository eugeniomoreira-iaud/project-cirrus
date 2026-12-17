//! Split by class or by range: the job that groups a cloud's eligible points.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use cirrus_core::edits::{group, ClassIndex, LayerSpec, Members};
use cirrus_core::field::FieldFile;
use cirrus_core::{CancelToken, NodeData, Octree};
use cirrus_render::CloudKey;
use eframe::egui;
use egui_phosphor::regular as icons;

use super::dialogs::{modal, DialogChoice, Footer};
use super::{format_count, CirrusApp};
use crate::analysis::{is_stored, stored_fields, Coverage, HAG_FIELD};
use crate::classes::{las_class_name, FIRST_DELETION_INDEX};
use crate::edits::{base_classes, LayerState};
use crate::open_jobs::FileJob;
use crate::scene::CloudState;
use crate::theme;

/// What a group run read; its result is stale once this no longer matches.
#[derive(Debug, PartialEq)]
pub(super) struct SplitInput {
    /// A rebuilt cache gets a new generation.
    pub key: CloudKey,
    /// Persistent cloud ID.
    pub cloud: u64,
    /// `EditStack::changes`: undo then redo restores `layers` but not this,
    /// and a moving camera does not change it.
    pub changes: u64,
    pub spec: LayerSpec,
    pub layers: Vec<(u64, LayerState, bool)>,
}

pub(super) struct GroupRun {
    pub job: FileJob<BTreeMap<u32, Members>>,
    pub cancel: CancelToken,
    /// Points per group so far.
    pub counts: Arc<Mutex<BTreeMap<u32, u64>>>,
    pub input: SplitInput,
}

/// A run nobody holds is cancelled: closing its dialog or restarting it.
impl Drop for GroupRun {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// The Split by class dialog.
pub(super) struct ClassSplit {
    pub source: CloudKey,
    pub run: GroupRun,
    /// The finished run's classes; `None` while it counts.
    pub groups: Option<BTreeMap<u32, Members>>,
    pub ticked: BTreeSet<u32>,
    pub error: Option<String>,
}

impl ClassSplit {
    /// Why Split cannot run yet.
    pub fn state(&self) -> Result<(), &'static str> {
        if self.error.is_some() {
            return Err("The count failed");
        }
        let Some(groups) = &self.groups else {
            return Err("Counting points…");
        };
        match groups.keys().filter(|c| self.ticked.contains(c)).count() {
            0 => Err("Tick a class"),
            n if n == groups.len() => Err("Leave one class unticked"),
            _ => Ok(()),
        }
    }
}

/// The Split by range dialog: Low and High, then the job.
pub(super) struct RangeSplit {
    pub source: CloudKey,
    /// The shown field's record ID; its path is read when Split is pressed.
    pub field: u64,
    pub field_name: String,
    pub low: f32,
    pub high: f32,
    /// Running since Split was pressed.
    pub run: Option<GroupRun>,
    pub message: Option<String>,
}

/// Group 0 for a point whose value of the field file at `path` lies from
/// `low` to `high`; no group for a deleted point, NaN, a node the file lacks
/// or a count that does not match. The file is opened once, in the job.
pub(super) fn by_range(
    octree: Arc<Octree>,
    path: PathBuf,
    low: f32,
    high: f32,
) -> impl Fn(&str, &NodeData, &[ClassIndex]) -> cirrus_core::Result<Vec<Option<u32>>>
       + Send
       + Sync
       + 'static {
    let file = OnceLock::new();
    move |node, _, classes| {
        let file = file
            .get_or_init(|| FieldFile::open(&path).map_err(|error| error.to_string()))
            .as_ref()
            .map_err(|error| {
                cirrus_core::Error::Invalid(format!("Cannot read the field file: {error}"))
            })?;
        let values = (file.values(node)?)
            .map(|values| octree.compact(node, values))
            .filter(|values| values.len() == classes.len())
            .unwrap_or_default();
        Ok(values
            .iter()
            .zip(classes)
            .map(|(&value, &class)| {
                (low <= value && value <= high && class < FIRST_DELETION_INDEX).then_some(0)
            })
            .collect())
    }
}

/// The name of the cache's Source attribute and the input names its
/// description lists, whatever the attribute is called.
pub(super) fn source_labels(cloud: &CloudState) -> Option<(String, Vec<String>)> {
    cloud.metadata.attributes.iter().find_map(|attribute| {
        let labels: Vec<String> = serde_json::from_str(&attribute.description).ok()?;
        (!labels.is_empty()).then(|| (attribute.name.clone(), labels))
    })
}

/// Group `n` for a point whose `attribute` value rounds to `n`; no group for
/// a deleted point, NaN or a node whose count does not match.
fn by_source(
    attribute: String,
) -> impl Fn(&str, &NodeData, &[ClassIndex]) -> cirrus_core::Result<Vec<Option<u32>>>
       + Send
       + Sync
       + 'static {
    move |_, data, classes| {
        let values = (data.extras.iter())
            .find(|(name, _)| *name == attribute)
            .map(|(_, values)| values.as_slice())
            .filter(|values| values.len() == classes.len())
            .unwrap_or_default();
        Ok(values
            .iter()
            .zip(classes)
            .map(|(&value, &class)| {
                // NaN and a negative value fail the comparison.
                (value >= 0.0 && class < FIRST_DELETION_INDEX).then(|| value.round() as u32)
            })
            .collect())
    }
}

/// Groups a point by its effective class; deleted points stay out.
fn by_class(
    _: &str,
    _: &NodeData,
    classes: &[ClassIndex],
) -> cirrus_core::Result<Vec<Option<u32>>> {
    Ok(classes
        .iter()
        .map(|&class| (class < FIRST_DELETION_INDEX).then_some(class))
        .collect())
}

/// Split by source: the run, and the input names its groups take.
pub(super) struct SourceSplit {
    run: GroupRun,
    labels: Vec<String>,
}

impl CirrusApp {
    /// Starts Split by source on the selected cloud; its parts follow when
    /// the run ends.
    pub(super) fn open_source_split(&mut self, ctx: &egui::Context) {
        let Some(cloud) = self.scene.selected() else {
            return;
        };
        let Some((attribute, labels)) = source_labels(cloud) else {
            return;
        };
        match self.start_group(ctx, cloud.key, by_source(attribute)) {
            Ok(run) => self.source_split = Some(SourceSplit { run, labels }),
            Err(error) => self.transient_error = Some(error),
        }
    }

    /// Splits the cloud into one part per input once the run has ended.
    pub(super) fn poll_source_split(&mut self) {
        let Some(mut split) = self.source_split.take() else {
            return;
        };
        // A closed source drops the run, which cancels it.
        let Some(input) = self.split_input(split.run.input.key) else {
            return;
        };
        match split.run.job.poll() {
            None => self.source_split = Some(split),
            Some(Ok(_)) if split.run.input != input => {
                self.transient_error = Some("The cloud changed; split again.".to_owned());
            }
            Some(Ok(groups)) => {
                let groups = (groups.into_iter())
                    .filter_map(|(value, members)| {
                        Some((split.labels.get(value as usize)?.clone(), members))
                    })
                    .collect();
                self.split_groups(split.run.input.key, groups);
            }
            // Only a dropped run is cancelled, and it is never polled.
            Some(Err(error)) => self.transient_error = Some(error),
        }
    }

    pub(super) fn split_input(&self, key: CloudKey) -> Option<SplitInput> {
        let cloud = self
            .scene
            .clouds
            .iter()
            .find(|cloud| cloud.key == key)?
            .persistent_cloud_id;
        Some(SplitInput {
            key,
            cloud,
            changes: self.scene.edits.changes(),
            spec: self.scene.eligibility(key)?,
            layers: self.scene.edits.fingerprint(cloud, u64::MAX),
        })
    }

    /// Opens Split by class on the selected cloud and starts its count.
    pub(super) fn open_class_split(&mut self, ctx: &egui::Context) {
        let Some(source) = self.scene.selected().map(|cloud| cloud.key) else {
            return;
        };
        match self.start_group(ctx, source, by_class) {
            Ok(run) => {
                self.class_split = Some(ClassSplit {
                    source,
                    run,
                    groups: None,
                    ticked: BTreeSet::new(),
                    error: None,
                });
            }
            Err(error) => self.transient_error = Some(error),
        }
    }

    /// The Split by class dialog: a checkbox per class, counts filling in.
    pub(super) fn class_split_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut split) = self.class_split.take() else {
            return;
        };
        // A closed source drops the dialog, which cancels its run.
        let Some(input) = self.split_input(split.source) else {
            return;
        };
        if input != split.run.input {
            match self.start_group(ctx, split.source, by_class) {
                Ok(run) => (split.run, split.groups, split.error) = (run, None, None),
                Err(error) => {
                    self.transient_error = Some(error);
                    return;
                }
            }
        } else if split.groups.is_none() && split.error.is_none() {
            match split.run.job.poll() {
                Some(Ok(groups)) => {
                    // A class the cloud no longer has cannot stay ticked.
                    split.ticked.retain(|class| groups.contains_key(class));
                    split.groups = Some(groups);
                }
                // Only a dropped run is cancelled, and it is never polled.
                Some(Err(error)) => split.error = Some(error),
                None => {}
            }
        }
        let name_of = |class: u32| {
            (self.scene.classes.entries())
                .find(|entry| entry.index == class)
                .map_or_else(|| las_class_name(class as u8), |entry| entry.name.clone())
        };
        let counts = split.run.counts.lock().unwrap_or_else(|p| p.into_inner());
        let rows: Vec<(u32, String)> = (counts.iter())
            .filter(|(_, count)| **count > 0)
            .map(|(&class, &count)| {
                (
                    class,
                    format!("{}  {}", name_of(class), format_count(count)),
                )
            })
            .collect();
        drop(counts);
        if split.groups.is_none() && split.error.is_none() {
            // The counts fill in; the job wakes the UI only when it ends.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let source = self.scene.clouds.iter().find(|c| c.key == split.source);
        let source_name = source.map(|cloud| cloud.name.clone()).unwrap_or_default();
        let state = split.state();
        let choice = modal(
            ctx,
            "split_by_class",
            theme::DIALOG_NARROW,
            icons::ARROWS_SPLIT,
            &format!("Split {source_name} by class"),
            Footer {
                note: None,
                secondary: &[],
                cancel: true,
                primary: "Split",
                primary_state: state,
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                ui.label("Each ticked class moves into a part of its own.");
                egui::ScrollArea::vertical()
                    .max_height(theme::OPEN_LIST_HEIGHT)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (class, label) in &rows {
                            let mut ticked = split.ticked.contains(class);
                            if ui.checkbox(&mut ticked, label).changed() {
                                if ticked {
                                    split.ticked.insert(*class);
                                } else {
                                    split.ticked.remove(class);
                                }
                            }
                        }
                    });
                if let Some(error) = &split.error {
                    ui.colored_label(theme::ERROR, error);
                } else if split.groups.is_none() {
                    ui.label("Counting points…");
                }
                ui.label(
                    egui::RichText::new("Hidden classes and clipped points stay in the source.")
                        .size(theme::COUNT_TEXT)
                        .color(theme::INK_3),
                );
            },
        );
        match choice {
            None => self.class_split = Some(split),
            Some(DialogChoice::Primary) => {
                let groups = (split.groups.take().unwrap_or_default().into_iter())
                    .filter(|(class, _)| split.ticked.contains(class))
                    .map(|(class, members)| (format!("{source_name} {}", name_of(class)), members))
                    .collect();
                self.split_groups(split.source, groups);
            }
            Some(_) => {}
        }
    }

    /// The name of the field cloud `id` shows, and why the cloud cannot be
    /// split by range of it now; `None` when it shows no field.
    pub(super) fn range_reason(&self, id: u64) -> Option<(String, Result<(), &'static str>)> {
        let shown = self.scene.analysis.shown.get(&id)?;
        let record = (self.scene.analysis.fields.iter()).find(|f| f.id == shown.field);
        let name = match record {
            Some(record) => record.name.clone(),
            None if shown.field == HAG_FIELD => "Height above ground".to_owned(),
            None if is_stored(shown.field) => {
                let cloud = self
                    .scene
                    .clouds
                    .iter()
                    .find(|c| c.persistent_cloud_id == id)?;
                (stored_fields(cloud).into_iter())
                    .find(|f| f.0 == shown.field)?
                    .1
            }
            None => return None,
        };
        // Height above ground and previews have no file to read.
        let state = match record {
            Some(record) if record.coverage != Coverage::VisiblePart => self.split_reason(id),
            _ => Err("Only a field saved to a file can split a cloud"),
        };
        Some((name, state))
    }

    /// Opens Split by range on the selected cloud's shown field.
    pub(super) fn open_range_split(&mut self) {
        let Some(cloud) = self.scene.selected() else {
            return;
        };
        let (source, id) = (cloud.key, cloud.persistent_cloud_id);
        let Some((field_name, state)) = self.range_reason(id) else {
            return;
        };
        if let Err(reason) = state {
            self.transient_error = Some(reason.to_owned());
            return;
        }
        let shown = self.scene.analysis.shown[&id];
        self.range_split = Some(RangeSplit {
            source,
            field: shown.field,
            field_name,
            low: shown.low,
            high: shown.high,
            run: None,
            message: None,
        });
    }

    /// The Split by range dialog: Low and High, then progress while it runs.
    pub(super) fn range_split_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut split) = self.range_split.take() else {
            return;
        };
        // A closed source drops the dialog, which cancels its run.
        let Some(input) = self.split_input(split.source) else {
            return;
        };
        let source = self.scene.clouds.iter().find(|c| c.key == split.source);
        let source_name = source.map(|cloud| cloud.name.clone()).unwrap_or_default();
        if let Some(result) = split.run.as_mut().and_then(|run| run.job.poll()) {
            let run = split.run.take().expect("just polled");
            match result {
                Ok(_) if run.input != input => {
                    split.message = Some("The cloud changed; split again.".to_owned());
                }
                Ok(mut groups) => match groups.remove(&0) {
                    Some(members) => {
                        let name = format!("{source_name} {} range", split.field_name);
                        return self.split_groups(split.source, vec![(name, members)]);
                    }
                    None => split.message = Some("No shown point lies in the range".to_owned()),
                },
                // Only a dropped run is cancelled, and it is never polled.
                Err(error) => split.message = Some(error),
            }
        }
        let progress = split.run.as_ref().map(|run| {
            let counts = run.counts.lock().unwrap_or_else(|p| p.into_inner());
            counts.get(&0).copied().unwrap_or(0)
        });
        if progress.is_some() {
            // The count fills in; the job wakes the UI only when it ends.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let state = if progress.is_some() {
            Err("Splitting…")
        } else if split.low > split.high {
            Err("Low is above High")
        } else {
            Ok(())
        };
        let speed = f64::from((split.high - split.low).abs().max(1e-3)) / 100.0;
        let choice = modal(
            ctx,
            "split_by_range",
            theme::DIALOG_NARROW,
            icons::ARROWS_SPLIT,
            &format!("Split {source_name} by range of {}", split.field_name),
            Footer {
                note: None,
                secondary: &[],
                cancel: true,
                primary: "Split",
                primary_state: state,
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                ui.label("The points from Low to High move into a part of their own.");
                ui.add_enabled_ui(progress.is_none(), |ui| {
                    egui::Grid::new("split_range_grid").show(ui, |ui| {
                        for (label, value) in [("Low", &mut split.low), ("High", &mut split.high)] {
                            ui.label(label);
                            ui.add(egui::DragValue::new(value).speed(speed).max_decimals(3));
                            ui.end_row();
                        }
                    });
                });
                if let Some(count) = progress {
                    ui.label(format!(
                        "Splitting…  {} points in range",
                        format_count(count)
                    ));
                } else if let Some(message) = &split.message {
                    ui.colored_label(theme::ERROR, message);
                }
                ui.label(
                    egui::RichText::new("Points with no value stay in the source.")
                        .size(theme::COUNT_TEXT)
                        .color(theme::INK_3),
                );
            },
        );
        match choice {
            None => self.range_split = Some(split),
            Some(DialogChoice::Primary) => {
                split.message = None;
                let record = (self.scene.analysis.fields.iter()).find(|f| f.id == split.field);
                let octree = self.octrees.get(&split.source).cloned();
                match (record, octree) {
                    (Some(record), Some(octree)) => {
                        let key =
                            by_range(octree, PathBuf::from(&record.path), split.low, split.high);
                        match self.start_group(ctx, split.source, key) {
                            Ok(run) => split.run = Some(run),
                            Err(error) => split.message = Some(error),
                        }
                    }
                    _ => split.message = Some("The field is no longer open".to_owned()),
                }
                self.range_split = Some(split);
            }
            // Cancel drops the run, which cancels it.
            Some(_) => {}
        }
    }

    /// Groups the eligible points of cloud `key` by `key_of` off the UI
    /// thread; the members are in the cloud's own numbering.
    pub(super) fn start_group(
        &self,
        ctx: &egui::Context,
        key: CloudKey,
        key_of: impl Fn(&str, &NodeData, &[ClassIndex]) -> cirrus_core::Result<Vec<Option<u32>>>
            + Send
            + Sync
            + 'static,
    ) -> Result<GroupRun, String> {
        let input = self.split_input(key).ok_or("Cloud not open")?;
        let octree = self.octrees.get(&key).cloned().ok_or("Cloud not loaded")?;
        let stack = self.scene.edits.clone();
        let until = self.scene.selection;
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let counts = Arc::new(Mutex::new(BTreeMap::new()));
        let (cloud, spec, token, sink) = (
            input.cloud,
            input.spec.clone(),
            cancel.clone(),
            counts.clone(),
        );
        let repaint = ctx.clone();
        let job = FileJob::spawn(
            move || repaint.request_repaint(),
            move || {
                // As the edit jobs do: the live stack, below the pending selection.
                let effective = |node: &str, data: &NodeData| {
                    stack.merged(cloud, node, &base_classes(data), until)
                };
                let publish = |node: &BTreeMap<u32, u64>| {
                    let mut counts = sink.lock().unwrap_or_else(|p| p.into_inner());
                    for (&group, &count) in node {
                        *counts.entry(group).or_insert(0) += count;
                    }
                };
                group(&octree, &spec, &effective, &key_of, &token, &publish)
                    .map_err(|error| error.to_string())
            },
        )?;
        Ok(GroupRun {
            job,
            cancel,
            counts,
            input,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use cirrus_core::edits::{LayerSpec, Members};
    use cirrus_core::field::FieldFile;
    use cirrus_core::{NodeData, Octree};
    use eframe::egui;

    use super::{by_range, source_labels};
    use crate::analysis::{Coverage, Shown, HAG_FIELD};
    use crate::app::parts::scene_tests::{open_saved, save};
    use crate::app::parts::tests::{app_with_source, members, open, wait, Harness};
    use crate::app::split::tests::{kept, total};
    use crate::app::tests::app_harness;
    use crate::app::CirrusApp;
    use crate::classes::FIRST_DELETION_INDEX;
    use crate::commands::Command;
    use crate::edits::LayerState;
    use crate::test_support::{lattice_cloud, write_field};
    use crate::undo::EditCommand;

    #[test]
    fn group_run_leaves_deleted_points_out() {
        let dir = tempfile::tempdir().unwrap();
        let harness = app_with_source(dir.path());
        let app = harness.state();
        let key = app.scene.clouds[0].key;
        let mut run = app
            .start_group(&harness.ctx, key, |_, _, classes| {
                Ok(classes
                    .iter()
                    .map(|&class| (class < FIRST_DELETION_INDEX).then_some(class))
                    .collect())
            })
            .unwrap();
        let start = Instant::now();
        let groups = loop {
            if let Some(result) = run.job.poll() {
                break result.unwrap();
            }
            assert!(start.elapsed().as_secs() < 300, "group run did not finish");
            std::thread::sleep(Duration::from_millis(10));
        };
        // Points 1 and 6 of the eight are deleted.
        let total: u64 = groups.values().map(|members| members.point_count()).sum();
        assert_eq!(total, 6);
        let counts = run.counts.lock().unwrap().values().sum::<u64>();
        assert_eq!(counts, 6);
        assert_eq!(Some(&run.input), app.split_input(key).as_ref());
        assert!(!run.cancel.load(Ordering::Relaxed));
    }

    /// The source with class 2 (Ground) on points 3 and 4 and class 5 (High
    /// Vegetation) on point 5; class 0 keeps points 0, 2 and 7, and points 1
    /// and 6 are deleted.
    fn with_classes(dir: &Path) -> Harness {
        let mut harness = app_with_source(dir);
        let app = harness.state_mut();
        let mut histogram = vec![0; 256];
        (histogram[2], histogram[5]) = (1, 1);
        app.scene.classes.register_histogram(&histogram);
        let cloud = app.scene.clouds[0].persistent_cloud_id;
        for (id, target, points) in [(2, 2, &[3, 4][..]), (3, 5, &[5])] {
            let spec = LayerSpec {
                id,
                ops: Vec::new(),
                target,
                visible: vec![0],
                clip: None,
                scene_clip: None,
            };
            app.scene.edits.push(cloud, spec);
            app.scene.edits.update(id, |layer| {
                layer.members = members(points);
                layer.complete = true;
            });
            app.scene.edits.set_state(id, LayerState::Active);
        }
        harness
    }

    /// Opens Split by class on the selected cloud and waits for the count.
    fn count(harness: &mut Harness) {
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        assert_eq!(app.command_state(Command::SplitByClass), Ok(()));
        app.run_command(&ctx, Command::SplitByClass);
        finish(harness);
    }

    fn finish(harness: &mut Harness) {
        let start = Instant::now();
        loop {
            harness.run_ok();
            let split = harness.state().class_split.as_ref().expect("dialog open");
            if split.groups.is_some() {
                return;
            }
            assert!(start.elapsed().as_secs() < 300, "count did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The listed classes with their counts.
    fn listed(app: &CirrusApp) -> Vec<(u32, u64)> {
        let split = app.class_split.as_ref().unwrap();
        let counts = split.run.counts.lock().unwrap().clone();
        counts.into_iter().collect()
    }

    fn tick(harness: &mut Harness, classes: &[u32]) {
        let split = harness.state_mut().class_split.as_mut().unwrap();
        split.ticked = classes.iter().copied().collect();
    }

    /// Ticks `classes`, presses Split and waits for the parts.
    fn split(harness: &mut Harness, classes: &[u32]) {
        tick(harness, classes);
        harness.key_press(egui::Key::Enter);
        harness.run_ok();
        wait(harness);
    }

    fn names(app: &CirrusApp) -> Vec<String> {
        let mut names: Vec<_> = (app.scene.clouds.iter()).map(|c| c.name.clone()).collect();
        names.sort();
        names
    }

    #[test]
    fn split_by_class_of_two_classes_adds_up() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_classes(dir.path());
        let before = kept(harness.state(), 0);
        count(&mut harness);
        assert_eq!(listed(harness.state()), [(0, 3), (2, 2), (5, 1)]);
        split(&mut harness, &[2, 5]);
        let app = harness.state_mut();
        assert!(app.class_split.is_none());
        assert_eq!(
            names(app),
            ["cloud 100", "cloud 100 Ground", "cloud 100 High Vegetation"]
        );
        assert_eq!(kept(app, 0), 3);
        assert_eq!(total(app), before);
        assert_eq!(app.scene.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.scene.clouds.len(), 1);
        assert_eq!(kept(app, 0), before);
        assert!(!app.scene.history.can_undo());
    }

    #[test]
    fn one_class_stays_unticked() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_classes(dir.path());
        let state = |harness: &Harness| harness.state().class_split.as_ref().unwrap().state();
        harness.state_mut().scene.selected_clouds.clear();
        let app = harness.state();
        let no_cloud = app.command_state(Command::SplitByClass);
        assert_eq!(no_cloud, Err("Select one cloud first"));
        let key = app.scene.clouds[0].key;
        harness.state_mut().scene.select_only(key);
        count(&mut harness);
        assert_eq!(state(&harness), Err("Tick a class"));
        tick(&mut harness, &[0, 2, 5]);
        assert_eq!(state(&harness), Err("Leave one class unticked"));
        harness.key_press(egui::Key::Enter);
        harness.run_ok();
        let app = harness.state();
        assert!(app.class_split.is_some());
        assert_eq!(app.scene.clouds.len(), 1);
        assert!(app.pending_parts.is_empty() && app.waiting_parts.is_empty());
        tick(&mut harness, &[0, 5]);
        assert_eq!(state(&harness), Ok(()));
    }

    #[test]
    fn split_by_class_refuses_a_pending_selection() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_classes(dir.path());
        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        app.scene
            .select(key, cirrus_core::edits::SelectOp::Invert, true)
            .unwrap();
        let state = app.command_state(Command::SplitByClass);
        assert_eq!(state, Err("Clear the selection first"));
    }

    #[test]
    fn hidden_and_clipped_points_stay_in_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_classes(dir.path());
        let before = kept(harness.state(), 0);
        let app = harness.state_mut();
        app.scene.classes.entry_mut(5).unwrap().visible = false;
        // The cloud's clip box leaves out point 7, at x = 7.
        let clip = app.scene.clouds[0].view.clip.as_mut().unwrap();
        clip.bounds.max[0] = clip.bounds.min[0] + 6.5;
        count(&mut harness);
        assert_eq!(listed(harness.state()), [(0, 2), (2, 2)]);
        split(&mut harness, &[0]);
        let app = harness.state();
        let part = &app.scene.clouds[1];
        assert_eq!(part.name, "cloud 100 Never classified");
        assert_eq!(
            app.octrees[&part.key].mask(),
            Some(&Arc::new(members(&[0, 2])))
        );
        assert_eq!(kept(app, 0), 4);
        assert_eq!(total(app), before);
    }

    #[test]
    fn deletion_classes_are_not_listed() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_classes(dir.path());
        let app = harness.state_mut();
        let target = app.scene.edits.get(1).unwrap().layer.spec.target;
        app.scene.classes.entry_mut(target).unwrap().visible = true;
        count(&mut harness);
        assert_eq!(listed(harness.state()), [(0, 3), (2, 2), (5, 1)]);
        split(&mut harness, &[0]);
        let app = harness.state();
        let part = &app.scene.clouds[1];
        assert_eq!(
            app.octrees[&part.key].mask(),
            Some(&Arc::new(members(&[0, 2, 7])))
        );
    }

    #[test]
    fn a_changed_cloud_restarts_the_count() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_classes(dir.path());
        count(&mut harness);
        let cancel = |harness: &Harness| {
            let split = harness.state().class_split.as_ref().unwrap();
            split.run.cancel.clone()
        };
        let first = cancel(&harness);
        tick(&mut harness, &[2, 5]);
        // Frames alone change nothing, nor does a moving camera (a timeline
        // playing under the dialog marks the scene changed each frame).
        for _ in 0..5 {
            let app = harness.state_mut();
            app.scene.camera.yaw += 0.1;
            app.scene.mark_dirty();
            harness.run_ok();
        }
        assert!(!first.load(Ordering::Relaxed));
        harness
            .state_mut()
            .scene
            .classes
            .entry_mut(5)
            .unwrap()
            .visible = false;
        harness.run_ok();
        assert!(first.load(Ordering::Relaxed), "the old run is cancelled");
        finish(&mut harness);
        assert_eq!(listed(harness.state()), [(0, 3), (2, 2)]);
        // A ticked class the new count no longer has is unticked.
        let split = harness.state().class_split.as_ref().unwrap();
        assert_eq!(split.ticked, [2].into());

        // Undo then redo leaves the same layer states, but nodes read in
        // between saw the layer undone.
        let second = cancel(&harness);
        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        let input = app.split_input(key).unwrap();
        assert_eq!(input.key, key);
        let step = EditCommand::AddLayer { key, layer_id: 2 };
        app.scene.history.push(step);
        app.undo();
        app.redo();
        assert_ne!(app.split_input(key), Some(input));
        harness.run_ok();
        assert!(second.load(Ordering::Relaxed));

        // Closing the dialog cancels its run.
        finish(&mut harness);
        let third = cancel(&harness);
        harness.key_press(egui::Key::Escape);
        harness.run_ok();
        assert!(harness.state().class_split.is_none());
        assert!(third.load(Ordering::Relaxed));
    }

    #[test]
    fn class_parts_survive_save_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_classes(dir.path());
        count(&mut harness);
        split(&mut harness, &[2]);
        let path = dir.path().join("site.cirrus-scene");
        save(harness.state(), &path, &[]);
        let file = crate::scene_file::open_from(&path).unwrap();
        assert!(file.layer_errors.is_empty(), "{:?}", file.layer_errors);
        let index = (file.clouds.iter())
            .position(|cloud| cloud.name == "cloud 100 Ground")
            .unwrap();
        let (cloud, octree) = open_saved(harness.state_mut(), &file, index);
        assert_eq!(cloud.metadata.points, 2);
        assert_eq!(octree.mask(), Some(&Arc::new(members(&[3, 4]))));
        // The source's split deletion comes back with its class.
        let scene = crate::scene_file::scene_from_file(&file);
        let source = harness.state().scene.clouds[0].persistent_cloud_id;
        let deletion = (scene.edits.layers().into_iter())
            .filter(|edit| edit.cloud == source && edit.state == LayerState::Active)
            .filter(|edit| edit.layer.spec.target >= FIRST_DELETION_INDEX)
            .find(|edit| edit.layer.members == members(&[3, 4]))
            .expect("the split deletion");
        let class = (scene.classes.entries())
            .find(|entry| entry.index == deletion.layer.spec.target)
            .unwrap();
        assert_eq!(class.name, "Split off — cloud 100 Ground");
    }

    #[test]
    fn a_new_split_or_clone_clears_an_old_message() {
        let old = || crate::open_jobs::OpenError {
            cloud: None,
            kind: crate::open_jobs::OpenErrorKind::Worker,
            message: "old open error".to_owned(),
            retryable: false,
        };
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_classes(dir.path());
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.transient_error = Some("old".to_owned());
        app.last_open_error = Some(old());
        app.run_command(&ctx, Command::CloneCloud);
        assert_eq!(app.current_error(), None);
        wait(&mut harness);
        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        app.transient_error = Some("old".to_owned());
        app.last_open_error = Some(old());
        app.split_groups(key, vec![("A".to_owned(), members(&[0]))]);
        assert_eq!(app.current_error(), None);
        wait(&mut harness);
        // And a split of the selection.
        let app = harness.state_mut();
        let spec = app
            .scene
            .select(key, cirrus_core::edits::SelectOp::Invert, true)
            .unwrap();
        app.scene.edits.update(spec.id, |layer| {
            layer.members = members(&[2]);
            layer.complete = true;
        });
        app.transient_error = Some("old".to_owned());
        app.last_open_error = Some(old());
        app.split_selection();
        assert_eq!(app.current_error(), None);
        wait(&mut harness);
    }

    /// The source with its shown field written as `value(point)`.
    fn with_field(dir: &Path, value: impl Fn(usize) -> f32) -> Harness {
        let harness = app_with_source(dir);
        let app = harness.state();
        let octree = &app.octrees[&app.scene.clouds[0].key];
        write_field(&app.scene.analysis.fields[0], octree, |_, point| {
            value(point)
        });
        harness
    }

    /// Opens Split by range on the selected cloud.
    fn open_range(harness: &mut Harness) {
        let app = harness.state_mut();
        let id = app.scene.selected().unwrap().persistent_cloud_id;
        assert_eq!(app.range_reason(id).map(|(_, state)| state), Some(Ok(())));
        app.open_range_split();
        // A modal takes Enter once it has been shown.
        harness.run_ok();
        assert!(harness.state().range_split.is_some());
    }

    /// Sets Low and High, presses Split and runs frames until the job is done.
    fn split_range(harness: &mut Harness, low: f32, high: f32) {
        let split = harness.state_mut().range_split.as_mut().unwrap();
        (split.low, split.high) = (low, high);
        harness.key_press(egui::Key::Enter);
        let start = Instant::now();
        loop {
            harness.run_ok();
            let running = (harness.state().range_split.as_ref()).is_some_and(|s| s.run.is_some());
            if !running {
                break;
            }
            assert!(
                start.elapsed().as_secs() < 300,
                "range split did not finish"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        wait(harness);
    }

    /// The field's values of cloud `index`'s points, in its own numbering.
    fn values(app: &CirrusApp, index: usize) -> Vec<f32> {
        let file = FieldFile::open(Path::new(&app.scene.analysis.fields[0].path)).unwrap();
        let octree = &app.octrees[&app.scene.clouds[index].key];
        octree.compact("r", file.values("r").unwrap().unwrap())
    }

    #[test]
    fn split_by_range_keeps_only_values_inside() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_field(dir.path(), |point| match point {
            5 => f32::NAN,
            point => point as f32,
        });
        let before = kept(harness.state(), 0);
        open_range(&mut harness);
        let app = harness.state();
        let shown = app.scene.analysis.shown[&app.scene.clouds[0].persistent_cloud_id];
        let split = app.range_split.as_ref().unwrap();
        assert_eq!((split.low, split.high), (shown.low, shown.high));
        split_range(&mut harness, 2.0, 5.0);
        let app = harness.state_mut();
        assert!(app.range_split.is_none());
        assert_eq!(app.current_error(), None);
        let part = &app.scene.clouds[1];
        assert_eq!(part.name, "cloud 100 Test field range");
        assert_eq!(
            app.octrees[&part.key].mask(),
            Some(&Arc::new(members(&[2, 3, 4])))
        );
        // Acceptance: nothing outside Low to High and no NaN in the part.
        assert!((values(app, 1).iter()).all(|v| (2.0..=5.0).contains(v)));
        assert_eq!(kept(app, 0) + kept(app, 1), before);
        assert_eq!(app.scene.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.scene.clouds.len(), 1);
        assert_eq!(kept(app, 0), before);
    }

    #[test]
    fn points_without_a_value_stay_in_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_field(dir.path(), |point| match point {
            0 | 2 | 3 => 1.0,
            _ => f32::NAN,
        });
        open_range(&mut harness);
        split_range(&mut harness, f32::MIN, f32::MAX);
        let app = harness.state();
        let part = &app.scene.clouds[1];
        assert_eq!(
            app.octrees[&part.key].mask(),
            Some(&Arc::new(members(&[0, 2, 3])))
        );
        // Points 4, 5 and 7 have no value.
        assert_eq!(kept(app, 0), 3);

        // A file whose node count does not match gives no value either.
        let other = tempfile::tempdir().unwrap();
        let (_, short) = lattice_cloud(other.path(), 200, &[[0.0; 3]; 5]);
        let path = other.path().join("short.field");
        let mut record = app.scene.analysis.fields[0].clone();
        record.path = path.to_string_lossy().into_owned();
        write_field(&record, &short, |_, _| 1.0);
        let octree = app.octrees[&app.scene.clouds[0].key].clone();
        let key = by_range(octree, path, f32::MIN, f32::MAX);
        let keys = key("r", &NodeData::default(), &[0; 8]).unwrap();
        assert!(keys.iter().all(Option::is_none), "{keys:?}");
    }

    #[test]
    fn range_of_a_part_reads_cache_numbered_values() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_field(dir.path(), |point| point as f32);
        open(&mut harness, "part", Some(&[1, 3, 4, 6]));
        let app = harness.state_mut();
        let (part, key) = (
            app.scene.clouds[1].persistent_cloud_id,
            app.scene.clouds[1].key,
        );
        assert!(app.scene.analysis.shown.contains_key(&part));
        app.scene.select_only(key);
        open_range(&mut harness);
        // Part points 1 and 2 hold cache points 3 and 4.
        split_range(&mut harness, 2.5, 4.5);
        let app = harness.state();
        assert_eq!(app.current_error(), None);
        let piece = &app.scene.clouds[2];
        assert_eq!(piece.name, "part Test field range");
        assert_eq!(
            app.octrees[&piece.key].mask(),
            Some(&Arc::new(members(&[3, 4])))
        );
        assert_eq!(values(app, 2), [3.0, 4.0]);
    }

    #[test]
    fn a_shown_deleted_point_in_range_stays_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_field(dir.path(), |point| point as f32);
        open_range(&mut harness);
        // The cloud changes while the job runs: its result is not used.
        let app = harness.state_mut();
        let split = app.range_split.as_mut().unwrap();
        (split.low, split.high) = (0.0, 4.0);
        // One frame, Enter down only: Split starts the job, nothing polls it.
        harness.event(egui::Event::Key {
            key: egui::Key::Enter,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
            repeat: false,
            physical_key: None,
        });
        harness.step();
        let app = harness.state_mut();
        assert!(app.range_split.as_ref().unwrap().run.is_some());
        let target = app.scene.edits.get(1).unwrap().layer.spec.target;
        app.scene.classes.entry_mut(target).unwrap().visible = true;
        let start = Instant::now();
        while harness.state().range_split.as_ref().unwrap().run.is_some() {
            assert!(
                start.elapsed().as_secs() < 300,
                "range split did not finish"
            );
            std::thread::sleep(Duration::from_millis(10));
            harness.run_ok();
        }
        let app = harness.state();
        let split = app.range_split.as_ref().unwrap();
        assert_eq!(
            split.message.as_deref(),
            Some("The cloud changed; split again.")
        );
        assert_eq!(app.scene.clouds.len(), 1);
        // Split again: points 1 and 6 are shown but stay deleted.
        split_range(&mut harness, 0.0, 4.0);
        let app = harness.state();
        let part = &app.scene.clouds[1];
        assert_eq!(
            app.octrees[&part.key].mask(),
            Some(&Arc::new(members(&[0, 2, 3, 4])))
        );
    }

    #[test]
    fn range_is_disabled_without_a_field_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        let app = harness.state_mut();
        let id = app.scene.clouds[0].persistent_cloud_id;
        let state = |app: &CirrusApp| {
            app.range_reason(id)
                .map(|(name, state)| (name, state.is_ok()))
        };
        assert_eq!(state(app), Some(("Test field".to_owned(), true)));
        // A preview lives in memory only.
        app.scene.analysis.fields[0].coverage = Coverage::VisiblePart;
        assert_eq!(state(app), Some(("Test field".to_owned(), false)));
        app.open_range_split();
        assert!(app.range_split.is_none());
        // Height above ground is computed, not read from a file.
        let shown = Shown::new(HAG_FIELD, 0.0, 1.0);
        app.scene.analysis.shown.insert(id, shown);
        assert_eq!(state(app), Some(("Height above ground".to_owned(), false)));
        app.scene.analysis.shown.remove(&id);
        assert_eq!(state(app), None);
    }

    /// Cloud "merged": the lines "station 1" and "station 2", eight points
    /// each, with their Source field.
    fn merged_app(dir: &Path) -> Harness {
        let line =
            |x: f64| -> Vec<[f64; 3]> { (0..8).map(|i| [x + f64::from(i), 0.0, 0.0]).collect() };
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let input = |name: &str, octree: Arc<Octree>| cirrus_core::source::MergeInput {
            name: name.to_owned(),
            cloud: cirrus_core::export::ExportCloud {
                octree,
                layers: Vec::new(),
                local_to_world: identity,
                fields: Vec::new(),
            },
            fields: Vec::new(),
        };
        let (_, a) = lattice_cloud(dir, 1, &line(0.0));
        let (_, b) = lattice_cloud(dir, 2, &line(20.0));
        let output = dir.join("merged.octree");
        let options = cirrus_core::merge::MergeOptions {
            name: "merged".into(),
            output: output.clone(),
            source_field: true,
            memory_budget: None,
            threads: Some(1),
        };
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let inputs = vec![input("station 1", a), input("station 2", b)];
        cirrus_core::merge::merge_clouds(inputs, &options, &|_| {}, &cancel).unwrap();
        let octree = Arc::new(Octree::open(&output).unwrap());
        let (mut cloud, _) = lattice_cloud(dir, 100, &line(0.0));
        cloud.name = "merged".to_owned();
        cloud.metadata = octree.metadata().clone();
        // A cache with no source file opens with its own metadata as input.
        cloud.original_input = output.join("metadata.json");
        cloud.output_path = output;
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.octrees.insert(cloud.key, octree);
        app.scene.add_cloud(cloud).unwrap();
        harness
    }

    /// The cache points of the merged cloud's node "r" per Source value.
    fn by_value(app: &CirrusApp) -> [Vec<u32>; 2] {
        let octree = &app.octrees[&app.scene.clouds[0].key];
        let data = octree.read_node(octree.root()).unwrap();
        assert_eq!(octree.node_name(octree.root()), "r");
        let values = &(data.extras.iter().find(|(name, _)| name == "Source"))
            .unwrap()
            .1;
        assert_eq!(values.len(), 16);
        [0.0, 1.0].map(|value| (0..16).filter(|&i| values[i as usize] == value).collect())
    }

    /// Node "r" of the merged cache holds 16 points.
    fn members16(indices: &[u32]) -> Members {
        let mut members = Members::default();
        assert!(members.insert("r", 16, indices.to_vec()));
        members
    }

    /// Splits the selected cloud by source and waits for the parts.
    fn split_source(harness: &mut Harness) {
        let ctx = harness.ctx.clone();
        harness.state_mut().open_source_split(&ctx);
        let start = Instant::now();
        while harness.state().source_split.is_some() {
            harness.step();
            assert!(start.elapsed().as_secs() < 300, "split did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
        wait(harness);
    }

    fn index(app: &CirrusApp, name: &str) -> usize {
        (app.scene.clouds.iter().position(|c| c.name == name)).unwrap()
    }

    #[test]
    fn split_by_source_gives_one_part_per_input() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merged_app(dir.path());
        assert_eq!(kept(harness.state(), 0), 16);
        let [first, second] = by_value(harness.state());
        split_source(&mut harness);
        let app = harness.state_mut();
        assert_eq!(app.current_error(), None);
        assert_eq!(names(app), ["merged", "station 1", "station 2"]);
        for (name, indices) in [("station 1", first), ("station 2", second)] {
            let part = &app.scene.clouds[index(app, name)];
            assert_eq!(part.metadata.points, 8);
            let mask = Some(Arc::new(members16(&indices)));
            assert_eq!(app.octrees[&part.key].mask(), mask.as_ref());
            assert_eq!(kept(app, index(app, name)), 8);
        }
        // The source keeps what it did not move: here nothing.
        assert_eq!(kept(app, 0), 0);
        assert_eq!(total(app), 16);
        assert_eq!(app.scene.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.scene.clouds.len(), 1);
        assert_eq!(kept(app, 0), 16);
        assert!(!app.scene.history.can_undo());
    }

    #[test]
    fn split_by_source_of_a_part_reads_cache_numbered_values() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merged_app(dir.path());
        let [first, second] = by_value(harness.state());
        // Two points of station 1 and one of station 2.
        let chosen = [first[1], first[3], second[2]];
        let mut sorted = chosen.to_vec();
        sorted.sort_unstable();
        let app = harness.state_mut();
        let source = app.scene.clouds[0].key;
        app.open_part(crate::app::parts::NewPart {
            source,
            name: "part".to_owned(),
            mask: Some(Arc::new(members16(&sorted))),
            layers: Vec::new(),
            join: None,
        });
        wait(&mut harness);
        let app = harness.state_mut();
        let key = app.scene.clouds[1].key;
        app.scene.select_only(key);
        assert!(source_labels(&app.scene.clouds[1]).is_some());
        split_source(&mut harness);
        let app = harness.state();
        assert_eq!(app.current_error(), None);
        let (one, two) = (index(app, "station 1"), index(app, "station 2"));
        let mask = |at: usize| app.octrees[&app.scene.clouds[at].key].mask().cloned();
        assert_eq!(mask(one), Some(Arc::new(members16(&[first[1], first[3]]))));
        assert_eq!(mask(two), Some(Arc::new(members16(&[second[2]]))));
        assert_eq!((kept(app, one), kept(app, two), kept(app, 1)), (2, 1, 0));
    }

    #[test]
    fn the_entry_is_absent_without_a_source_field() {
        let dir = tempfile::tempdir().unwrap();
        let harness = app_with_source(dir.path());
        assert_eq!(source_labels(&harness.state().scene.clouds[0]), None);
        let dir = tempfile::tempdir().unwrap();
        let harness = merged_app(dir.path());
        let labels = source_labels(&harness.state().scene.clouds[0]);
        let names = ["station 1".to_owned(), "station 2".to_owned()];
        assert_eq!(labels, Some(("Source".to_owned(), names.to_vec())));
    }

    #[test]
    fn a_name_that_is_taken_gets_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merged_app(dir.path());
        let app = harness.state_mut();
        let line: Vec<[f64; 3]> = (0..8).map(|i| [f64::from(i), 0.0, 0.0]).collect();
        let (mut other, octree) = lattice_cloud(dir.path(), 300, &line);
        other.name = "station 1".to_owned();
        app.octrees.insert(other.key, octree);
        app.scene.add_cloud(other).unwrap();
        let key = app.scene.clouds[0].key;
        app.scene.select_only(key);
        split_source(&mut harness);
        let app = harness.state();
        assert_eq!(app.current_error(), None);
        assert_eq!(
            names(app),
            ["merged", "station 1", "station 1 2", "station 2"]
        );
    }

    #[test]
    fn split_by_source_refuses_a_pending_selection() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merged_app(dir.path());
        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        let select = cirrus_core::edits::SelectOp::Invert;
        app.scene.select(key, select, true).unwrap();
        split_source(&mut harness);
        let app = harness.state();
        let error = app.transient_error.as_deref();
        assert_eq!(error, Some("Clear the selection first"));
        assert_eq!(app.scene.clouds.len(), 1);
    }

    #[test]
    fn source_parts_survive_save_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = merged_app(dir.path());
        let [_, second] = by_value(harness.state());
        split_source(&mut harness);
        let path = dir.path().join("site.cirrus-scene");
        save(harness.state(), &path, &[]);
        let file = crate::scene_file::open_from(&path).unwrap();
        assert!(file.layer_errors.is_empty(), "{:?}", file.layer_errors);
        let at = (file.clouds.iter())
            .position(|cloud| cloud.name == "station 2")
            .unwrap();
        let (cloud, octree) = open_saved(harness.state_mut(), &file, at);
        assert_eq!(cloud.metadata.points, 8);
        assert_eq!(octree.mask(), Some(&Arc::new(members16(&second))));
    }

    #[test]
    fn range_part_keeps_its_field_after_save_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = with_field(dir.path(), |point| point as f32);
        open_range(&mut harness);
        split_range(&mut harness, 2.0, 4.0);
        let path = dir.path().join("site.cirrus-scene");
        save(harness.state(), &path, &[]);
        let file = crate::scene_file::open_from(&path).unwrap();
        assert!(file.layer_errors.is_empty(), "{:?}", file.layer_errors);
        let index = (file.clouds.iter())
            .position(|cloud| cloud.name == "cloud 100 Test field range")
            .unwrap();
        let id = file.clouds[index].id;
        let (cloud, octree) = open_saved(harness.state_mut(), &file, index);
        assert_eq!(cloud.metadata.points, 3);
        let scene = crate::scene_file::scene_from_file(&file);
        let field = &scene.analysis.fields[0];
        assert!(field.on(id));
        assert!(scene.analysis.shown.contains_key(&id));
        let values = FieldFile::open(Path::new(&field.path)).unwrap();
        let values = octree.compact("r", values.values("r").unwrap().unwrap());
        assert_eq!(values, [2.0, 3.0, 4.0]);
    }
}
