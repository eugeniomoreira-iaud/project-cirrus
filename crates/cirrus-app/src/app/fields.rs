//! Scalar fields drawn from their files, and their legend.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cirrus_core::field::FieldFile;
use cirrus_render::{CloudKey, ScalarOverlay};
use eframe::egui;

use super::panels::view_bar_style;
use super::register_panel::ramp_bar;
use super::CirrusApp;
use crate::analysis::{clamp_text, histogram, histogram_range, stale_text, Coverage};
use crate::c2c_job::{C2cParams, C2cWork};
use crate::registration::mm;
use crate::theme;

type NodeValues = Arc<Mutex<HashMap<String, Arc<[f32]>>>>;

/// Height the residual legend takes at the same corner.
const RESIDUAL_LEGEND_HEIGHT: f32 = 90.0;

pub(super) struct FieldView {
    pub field: u64,
    /// Values of nodes read under this overlay, by node name; pruned to the
    /// loaded set every 250 ms by `sync_fields`.
    pub values: NodeValues,
    /// When `values` was last pruned.
    pub pruned: Option<Instant>,
    /// Loaded set it was built from, bins.
    pub histogram: Option<(Vec<String>, Vec<u32>)>,
    /// When the histogram was last checked for a changed loaded set.
    pub checked: Option<Instant>,
}

/// Display popover state for the selected cloud's scalar fields.
pub(super) struct ScalarControls {
    /// (id, name), newest first.
    pub fields: Vec<(u64, String)>,
    pub shown: Option<u64>,
    pub clamp: [f32; 2],
    /// `histogram_range` of the shown field.
    pub range: [f32; 2],
    pub bins: Option<Vec<u32>>,
}

const HISTOGRAM_HEIGHT: f32 = 48.0;
const HANDLE_GRAB: f32 = 8.0;

/// `Field` chooser, `Low` / `High` and the histogram with draggable clamp
/// handles. Dragging writes `clamp` every frame; the caller applies it.
pub(super) fn scalar_controls(ui: &mut egui::Ui, controls: &mut ScalarControls) {
    let name = controls
        .fields
        .iter()
        .find(|(id, _)| Some(*id) == controls.shown)
        .map_or("", |(_, name)| name.as_str());
    egui::ComboBox::from_label("Field")
        .selected_text(name)
        .show_ui(ui, |ui| {
            for (id, name) in &controls.fields {
                ui.selectable_value(&mut controls.shown, Some(*id), name);
            }
        });
    let [low, high] = controls.clamp;
    let speed = (high - low) / 200.0;
    ui.scope(|ui| {
        ui.style_mut().drag_value_text_style = egui::TextStyle::Monospace;
        let [low, high] = &mut controls.clamp;
        for (label, value) in [("Low", low), ("High", high)] {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.add(egui::DragValue::new(value).speed(speed).fixed_decimals(3));
            });
        }
    });
    let size = egui::vec2(theme::POPOVER_WIDTH - 24.0, HISTOGRAM_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let [start, end] = controls.range;
    let span = end - start;
    if let Some(bins) = &controls.bins {
        let peak = bins.iter().copied().max().unwrap_or(0).max(1) as f32;
        let step = rect.width() / bins.len() as f32;
        for (index, count) in bins.iter().enumerate() {
            let left = rect.left() + index as f32 * step;
            let top = rect.bottom() - rect.height() * *count as f32 / peak;
            let bar = egui::Rect::from_min_max(
                egui::pos2(left, top),
                egui::pos2(left + step, rect.bottom()),
            );
            ui.painter().rect_filled(bar, 0.0, theme::INK_3);
        }
    }
    for side in 0..2 {
        let x = rect.left() + (controls.clamp[side] - start) / span * rect.width();
        let grab = egui::Rect::from_center_size(
            egui::pos2(x, rect.center().y),
            egui::vec2(HANDLE_GRAB, rect.height()),
        );
        let response = ui
            .interact(
                grab,
                ui.id().with(("clamp_handle", side)),
                egui::Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let mut x = x;
        if let (true, Some(pointer)) = (response.dragged(), response.interact_pointer_pos()) {
            let value = start + (pointer.x - rect.left()) / rect.width() * span;
            let mut clamp = controls.clamp;
            clamp[side] = value;
            if clamp[0] < clamp[1] {
                controls.clamp = clamp;
                x = pointer.x;
            }
        }
        ui.painter()
            .vline(x, rect.y_range(), egui::Stroke::new(2.0_f32, theme::ACCENT));
    }
}

pub(super) type PreviewValues = Arc<HashMap<String, Arc<[f32]>>>;

/// Where an overlay's values come from.
pub(super) enum FieldSource {
    File(Option<Arc<FieldFile>>),
    Memory(PreviewValues),
}

/// Reads the node's values from `source` and keeps a copy in `values`. A
/// missing file or node and a count other than `data.positions.len()` give
/// all-NaN (grey), never None (raw intensity).
pub(super) fn field_overlay(source: FieldSource, values: NodeValues) -> ScalarOverlay {
    Arc::new(move |name, data| {
        let count = data.positions.len();
        let read: Option<Arc<[f32]>> = match &source {
            FieldSource::File(file) => file
                .as_ref()
                .and_then(|file| file.values(name).ok().flatten())
                .map(Into::into),
            FieldSource::Memory(nodes) => nodes.get(name).cloned(),
        };
        let read = read
            .filter(|read| read.len() == count)
            .unwrap_or_else(|| vec![f32::NAN; count].into());
        if let Ok(mut values) = values.lock() {
            values.insert(name.to_owned(), read.clone());
        }
        Some(read.to_vec())
    })
}

/// Drops values of nodes no longer loaded.
fn prune_values(values: &NodeValues, loaded: &[String]) {
    let loaded: HashSet<&String> = loaded.iter().collect();
    if let Ok(mut values) = values.lock() {
        values.retain(|name, _| loaded.contains(name));
    }
}

impl CirrusApp {
    /// The rerun's work from the run's params: kind "C2C" only; both clouds
    /// open (`Open <name> first`); Selection needs a complete pending
    /// selection on the compared cloud (`Select points on <name> first`);
    /// no job running. Other kinds: `Recompute is not available for <kind> yet`.
    pub(super) fn recompute_state(&self, run: u64) -> Result<C2cWork, String> {
        let analysis = &self.scene.analysis;
        let record = analysis
            .runs
            .iter()
            .find(|r| r.id == run)
            .ok_or("No such analysis run.")?;
        if !matches!(record.kind.as_str(), "C2C" | "M3C2") {
            return Err(format!(
                "Recompute is not available for {} yet",
                record.kind
            ));
        }
        let params: C2cParams =
            serde_json::from_value(record.params.clone()).map_err(|e| e.to_string())?;
        let field = analysis.fields.iter().find(|f| f.run == run);
        for side in field
            .into_iter()
            .flat_map(|f| [Some(&f.cloud), f.reference.as_ref()])
        {
            let open = |id| {
                self.scene
                    .clouds
                    .iter()
                    .any(|c| c.persistent_cloud_id == id)
            };
            if let Some(side) = side.filter(|side| !open(side.id)) {
                return Err(format!("Open {} first", side.name));
            }
        }
        self.c2c_work(params)
    }

    /// Installs, swaps or removes overlays so every open cloud with a
    /// `shown` entry draws its field; skips the cloud registration's
    /// residual map holds (`residual_shown`) and reinstalls once it is
    /// released. Each change: `set_scalar_overlay` then `reload_nodes(loaded)`.
    pub(super) fn sync_fields(&mut self) {
        let residual = self.residual_shown.map(|(key, _)| key);
        let wanted: HashMap<CloudKey, u64> = self
            .scene
            .clouds
            .iter()
            .filter(|cloud| Some(cloud.key) != residual)
            .filter_map(|cloud| {
                let shown = self.scene.analysis.shown.get(&cloud.persistent_cloud_id)?;
                Some((cloud.key, shown.field))
            })
            .collect();
        let stale: Vec<CloudKey> = self
            .fields_shown
            .iter()
            .filter(|(key, view)| wanted.get(key) != Some(&view.field))
            .map(|(key, _)| *key)
            .collect();
        for key in stale {
            self.fields_shown.remove(&key);
            // A swap installs its new overlay below, with one reload.
            let open = self.scene.clouds.iter().any(|cloud| cloud.key == key);
            if let (Some(engine), true, false) = (
                &mut self.engine,
                open && Some(key) != residual,
                wanted.contains_key(&key),
            ) {
                engine.set_scalar_overlay(key, None);
                engine.reload_nodes(key, &engine.loaded_nodes(key));
            }
        }
        for (key, field) in wanted {
            if self.fields_shown.contains_key(&key) {
                continue;
            }
            let record = self
                .scene
                .analysis
                .fields
                .iter()
                .find(|record| record.id == field);
            let source = match record {
                Some(record) if record.coverage == Coverage::VisiblePart => FieldSource::Memory(
                    self.field_previews.get(&field).cloned().unwrap_or_default(),
                ),
                _ => FieldSource::File(record.and_then(|record| {
                    match FieldFile::open(Path::new(&record.path)) {
                        Ok(file) => Some(Arc::new(file)),
                        Err(_) => {
                            self.edit_tool.message =
                                Some(format!("Scalar field file missing: {}", record.name));
                            None
                        }
                    }
                })),
            };
            let values = NodeValues::default();
            if let Some(engine) = &mut self.engine {
                engine.set_scalar_overlay(key, Some(field_overlay(source, values.clone())));
                engine.reload_nodes(key, &engine.loaded_nodes(key));
            }
            self.fields_shown.insert(
                key,
                FieldView {
                    field,
                    values,
                    pruned: None,
                    histogram: None,
                    checked: None,
                },
            );
        }
        if let Some(engine) = &self.engine {
            for (key, view) in &mut self.fields_shown {
                if view
                    .pruned
                    .is_some_and(|at| at.elapsed() < Duration::from_millis(250))
                {
                    continue;
                }
                view.pruned = Some(Instant::now());
                let loaded = engine.loaded_nodes(*key);
                prune_values(&view.values, &loaded);
            }
        }
    }

    /// Bins of the cloud's shown field over its loaded nodes. Rebuilt when
    /// the loaded set changed, checked at most every 250 ms.
    pub(super) fn field_histogram(&mut self, cloud: CloudKey) -> Option<Vec<u32>> {
        let view = self.fields_shown.get_mut(&cloud)?;
        let cached = |view: &FieldView| view.histogram.as_ref().map(|(_, bins)| bins.clone());
        if view
            .checked
            .is_some_and(|at| at.elapsed() < Duration::from_millis(250))
        {
            return cached(view);
        }
        view.checked = Some(Instant::now());
        let mut loaded = self.engine.as_ref()?.loaded_nodes(cloud);
        loaded.sort();
        if view
            .histogram
            .as_ref()
            .is_some_and(|(set, _)| *set == loaded)
        {
            return cached(view);
        }
        let record = self
            .scene
            .analysis
            .fields
            .iter()
            .find(|record| record.id == view.field)?;
        // ponytail: rescans loaded values; per-node bins if it shows in frame time.
        let mut values = view.values.lock().ok()?;
        values.retain(|name, _| loaded.binary_search(name).is_ok());
        let bins = histogram(
            values.values().flat_map(|node| node.iter().copied()),
            histogram_range(record.clamp),
        );
        drop(values);
        view.histogram = Some((loaded, bins.clone()));
        Some(bins)
    }

    /// The selected cloud's legend at the viewport's bottom left (above the
    /// residual legend when both show): name, ramp, clamp, grey line,
    /// stale line, LoD line.
    pub(super) fn field_legend(&self, ctx: &egui::Context, viewport: egui::Rect) {
        let Some(cloud) = self.scene.selected() else {
            return;
        };
        let Some(view) = self.fields_shown.get(&cloud.key) else {
            return;
        };
        let (Some(shown), Some(record)) = (
            self.scene.analysis.shown.get(&cloud.persistent_cloud_id),
            self.scene
                .analysis
                .fields
                .iter()
                .find(|record| record.id == view.field),
        ) else {
            return;
        };
        let lift = if self.residual_shown.is_some() {
            RESIDUAL_LEGEND_HEIGHT
        } else {
            0.0
        };
        egui::Area::new(egui::Id::new("field_legend"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(
                viewport.left_bottom()
                    + egui::vec2(theme::VIEWPORT_INSET, -theme::VIEWPORT_INSET - lift),
            )
            .movable(false)
            .show(ctx, |ui| {
                theme::view_bar_frame().show(ui, |ui| {
                    view_bar_style(ui);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&record.name).color(theme::viewport_text()));
                        ramp_bar(ui);
                        let range = clamp_text(shown.low, shown.high, &record.unit);
                        ui.label(
                            theme::mono(range, theme::CHROME_TEXT).color(theme::viewport_text()),
                        );
                        ui.horizontal(|ui| {
                            let side = egui::Vec2::splat(10.0);
                            let (swatch, _) = ui.allocate_exact_size(side, egui::Sense::hover());
                            ui.painter().rect_filled(swatch, 0.0, theme::NO_MATCH);
                            ui.label(
                                egui::RichText::new("grey: no value or beyond the range")
                                    .color(theme::viewport_text()),
                            );
                        });
                        if let Some(note) = &record.note {
                            ui.label(egui::RichText::new(note).color(theme::viewport_text()));
                        }
                        if let Some(text) = stale_text(&self.scene, record) {
                            ui.label(egui::RichText::new(text).color(theme::WARNING));
                        }
                        if let Some(lod) = record.lod {
                            ui.label(
                                egui::RichText::new(format!("LoD95 {} mm", mm(lod)))
                                    .color(theme::viewport_text()),
                            );
                        }
                    });
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::scene::tests::two_cloud_scene;
    use crate::test_support::{analysis_run, field_record, lattice_cloud, write_field};

    #[test]
    fn overlay_reads_nodes_and_greys_mismatches() {
        let dir = tempfile::tempdir().unwrap();
        let points: Vec<[f64; 3]> = (0..8).map(|i| [i as f64, 0.0, 0.0]).collect();
        let (cloud, octree) = lattice_cloud(dir.path(), 1, &points);
        let record = field_record(dir.path(), 1, &cloud, 0);
        write_field(&record, &octree, |_, point| point as f32);
        let root = octree.root();
        let (name, data) = (octree.node_name(root), octree.read_node(root).unwrap());
        let count = data.positions.len();
        let file = Arc::new(FieldFile::open(Path::new(&record.path)).unwrap());

        let values = NodeValues::default();
        let overlay = field_overlay(FieldSource::File(Some(file.clone())), values.clone());
        let expected: Vec<f32> = (0..count).map(|p| p as f32).collect();
        assert_eq!(overlay(&name, &data), Some(expected.clone()));
        assert_eq!(&*values.lock().unwrap()[&name], &expected[..]);

        let all_nan = |read: Option<Vec<f32>>, len: usize| {
            let read = read.expect("never raw intensity");
            assert_eq!(read.len(), len);
            assert!(read.iter().all(|v| v.is_nan()));
        };
        let none = field_overlay(FieldSource::File(None), NodeValues::default());
        all_nan(none(&name, &data), count);
        let overlay = field_overlay(FieldSource::File(Some(file)), NodeValues::default());
        let mut short = data.clone();
        short.positions.pop();
        all_nan(overlay(&name, &short), count - 1);
        all_nan(overlay("r999", &data), count);
    }

    #[test]
    fn overlay_reads_memory_values() {
        let dir = tempfile::tempdir().unwrap();
        let points: Vec<[f64; 3]> = (0..8).map(|i| [i as f64, 0.0, 0.0]).collect();
        let (_, octree) = lattice_cloud(dir.path(), 1, &points);
        let root = octree.root();
        let (name, data) = (octree.node_name(root), octree.read_node(root).unwrap());
        let count = data.positions.len();
        let mut nodes = HashMap::new();
        let given: Arc<[f32]> = (0..count).map(|p| p as f32).collect::<Vec<_>>().into();
        nodes.insert(name.clone(), given.clone());
        let overlay = field_overlay(FieldSource::Memory(Arc::new(nodes)), NodeValues::default());
        assert_eq!(overlay(&name, &data), Some(given.to_vec()));
        let all_nan = |read: Option<Vec<f32>>, len: usize| {
            let read = read.unwrap();
            assert_eq!(read.len(), len);
            assert!(read.iter().all(|v| v.is_nan()));
        };
        all_nan(overlay("r999", &data), count);
        let mut short = data.clone();
        short.positions.pop();
        all_nan(overlay(&name, &short), count - 1);
    }

    #[test]
    fn handle_drag_moves_the_clamp() {
        let mut controls = ScalarControls {
            fields: vec![(1, "F".into())],
            shown: Some(1),
            clamp: [-0.1, 0.1],
            range: [-0.2, 0.2],
            bins: None,
        };
        let rect = std::cell::Cell::new(egui::Rect::NOTHING);
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            scalar_controls(ui, &mut controls);
            rect.set(ui.min_rect());
        });
        harness.run();
        // Histogram rect: last allocated block above the bottom of the ui.
        let width = theme::POPOVER_WIDTH - 24.0;
        let rect = rect.get();
        let bottom = rect.bottom();
        let (left, centre) = (rect.left(), bottom - HISTOGRAM_HEIGHT / 2.0);
        let high = egui::pos2(left + width * 0.75, centre);
        harness.drag_at(high);
        harness.run();
        harness.hover_at(egui::pos2(left + width * 0.5, centre));
        harness.run();
        harness.drop_at(egui::pos2(left + width * 0.5, centre));
        harness.run();
        drop(harness);
        assert!(
            (controls.clamp[1] - 0.0).abs() < 1e-3,
            "{:?}",
            controls.clamp
        );
    }

    #[test]
    fn sync_installs_and_removes() {
        let mut harness = crate::app::tests::app_harness();
        let app = harness.state_mut();
        app.scene = two_cloud_scene();
        let record = field_record(Path::new("missing"), 0, &app.scene.clouds[0], 0);
        app.scene.add_run(analysis_run(0, 0), vec![record]);
        let field = app.scene.analysis.fields[0].id;
        let key = app.scene.clouds[0].key;
        app.scene.selected_clouds = vec![key];
        app.scene.show_field(field).unwrap();
        app.sync_fields();
        assert_eq!(app.fields_shown[&key].field, field);
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Scalar field file missing: Test field")
        );
        app.scene.analysis.shown.clear();
        app.sync_fields();
        assert!(app.fields_shown.is_empty());
        app.scene.show_field(field).unwrap();
        app.residual_shown = Some((key, cirrus_core::register::Similarity::IDENTITY));
        app.sync_fields();
        assert!(app.fields_shown.is_empty());
    }

    #[test]
    fn prune_keeps_only_loaded_nodes() {
        let values = NodeValues::default();
        for name in ["r", "r0"] {
            values
                .lock()
                .unwrap()
                .insert(name.to_owned(), vec![1.0].into());
        }
        prune_values(&values, &["r0".to_owned()]);
        let kept: Vec<String> = values.lock().unwrap().keys().cloned().collect();
        assert_eq!(kept, ["r0"]);
    }

    #[test]
    fn legend_lists_field_and_staleness() {
        let mut harness = crate::app::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        let mut record = field_record(Path::new("missing"), 0, &app.scene.clouds[0], 0);
        record.name = "C2C to Scan 1".into();
        record.lod = Some(0.0042);
        record.note = Some("unsigned (no normals in Scan 1)".into());
        app.scene.add_run(analysis_run(0, 0), vec![record]);
        let field = app.scene.analysis.fields[0].id;
        let key = app.scene.clouds[0].key;
        app.scene.selected_clouds = vec![key];
        app.scene.show_field(field).unwrap();
        app.scene.clouds[0].view.transform.translation.x += 0.5;
        let moved = app.scene.clouds[0].name.clone();
        harness.run();
        for label in [
            "C2C to Scan 1".to_owned(),
            "\u{2212}0.100 … +0.100 m".to_owned(),
            "grey: no value or beyond the range".to_owned(),
            "unsigned (no normals in Scan 1)".to_owned(),
            format!("Not current: {moved} moved since"),
            "LoD95 4.2 mm".to_owned(),
        ] {
            harness.get_by_label(&label);
        }
    }
}
