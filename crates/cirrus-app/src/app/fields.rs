//! Scalar fields drawn from their files, and their legend.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cirrus_core::field::FieldFile;
use cirrus_core::Octree;
use cirrus_render::{CloudKey, ScalarOverlay, ScalarRamp};
use eframe::egui;

use super::panels::view_bar_style;
use super::register_panel::ramp_bar;
use super::CirrusApp;
use crate::analysis::{
    clamp_text, histogram, histogram_range, is_stored, source_note, stale_text, stored_fields,
    Coverage, HAG_FIELD,
};
use crate::c2c_job::{C2cParams, C2cWork};
use crate::registration::mm;
use crate::theme;

/// Ground model id and the cloud's local-to-raster matrix (`None`: singular) a HAG overlay was built from.
pub(super) type HagKey = (i64, Option<[[f64; 4]; 4]>);

type NodeValues = Arc<Mutex<HashMap<String, Arc<[f32]>>>>;

/// Height the residual legend takes at the same corner.
const RESIDUAL_LEGEND_HEIGHT: f32 = 90.0;

pub(super) struct FieldView {
    pub field: u64,
    pub hag: Option<HagKey>,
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
    pub ramp: ScalarRamp,
    pub hide_outside: bool,
}

const HISTOGRAM_HEIGHT: f32 = 48.0;
const HANDLE_GRAB: f32 = 8.0;
/// Three rows; a taller list pushes the popover off the default window.
const FIELD_LIST_HEIGHT: f32 = 90.0;

/// `Field` chooser, `Low` / `High`, `Ramp`, `Hide outside range` and the
/// histogram, in the ramp's colours, with draggable clamp handles. Dragging
/// writes `clamp` every frame; the caller applies it. Inline lists, never
/// combo boxes: a combo's popup would replace the Display popover's popup.
pub(super) fn scalar_controls(ui: &mut egui::Ui, controls: &mut ScalarControls) {
    ui.label("Field");
    egui::ScrollArea::vertical()
        .id_salt("scalar_fields")
        .max_height(FIELD_LIST_HEIGHT)
        // A popover gives no height of its own, so the default 64 px would win.
        .min_scrolled_height(FIELD_LIST_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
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
    ui.label("Ramp");
    ui.horizontal_wrapped(|ui| {
        for ramp in ScalarRamp::ALL {
            ui.selectable_value(&mut controls.ramp, ramp, ramp.name());
        }
    });
    ui.checkbox(&mut controls.hide_outside, "Hide outside range");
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
            // A bin's centre value, coloured as the viewport colours it.
            let value = start + (index as f32 + 0.5) / bins.len() as f32 * span;
            let colour = if (low..=high).contains(&value) {
                theme::ramp_colour(controls.ramp, (value - low) / (high - low) * 2.0 - 1.0)
            } else {
                theme::INK_3
            };
            ui.painter().rect_filled(bar, 0.0, colour);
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
    /// In the cache's numbering.
    File(Option<Arc<FieldFile>>),
    Memory(PreviewValues),
    /// The extra attribute of this name, read from the node itself.
    Extra(String),
}

/// Reads the node's values from `source`, reduced to `octree`'s mask, and keeps a copy in `values`. A
/// missing file or node and a count other than `data.positions.len()` give
/// all-NaN (grey), never None (raw intensity).
pub(super) fn field_overlay(
    source: FieldSource,
    octree: Option<Arc<Octree>>,
    values: NodeValues,
) -> ScalarOverlay {
    Arc::new(move |name, data| {
        let count = data.positions.len();
        let read: Option<Arc<[f32]>> = match &source {
            FieldSource::File(file) => file
                .as_ref()
                .and_then(|file| file.values(name).ok().flatten())
                .map(Into::into),
            FieldSource::Memory(nodes) => nodes.get(name).cloned(),
            FieldSource::Extra(attribute) => data
                .extras
                .iter()
                .find(|(extra, _)| extra == attribute)
                .map(|(_, values)| values.as_slice().into()),
        };
        // A masked cloud keeps only its own points of cache-numbered values.
        let read = match (&octree, read) {
            (Some(octree), Some(read)) if octree.mask().is_some() => {
                Some(octree.compact(name, read.to_vec()).into())
            }
            (_, read) => read,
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

/// Height above `terrain` per point: local positions mapped by `to` into the
/// raster's frame, `z - height`; NaN outside the raster, without a terrain or
/// when the matrix is NaN. Keeps a copy in `values` like `field_overlay`.
pub(super) fn hag_overlay(
    terrain: Option<Arc<cirrus_core::ground::Terrain>>,
    to: [[f64; 4]; 4],
    values: NodeValues,
) -> ScalarOverlay {
    Arc::new(move |name, data| {
        let hag: Arc<[f32]> = data
            .positions
            .iter()
            .map(|p| {
                let g: [f64; 3] = std::array::from_fn(|r| {
                    to[0][r] * f64::from(p[0])
                        + to[1][r] * f64::from(p[1])
                        + to[2][r] * f64::from(p[2])
                        + to[3][r]
                });
                terrain
                    .as_ref()
                    .and_then(|t| t.height(g[0], g[1]))
                    .map_or(f32::NAN, |h| (g[2] - h) as f32)
            })
            .collect();
        if let Ok(mut values) = values.lock() {
            values.insert(name.to_owned(), hag.clone());
        }
        Some(hag.to_vec())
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
        let ground = self.scene.ground.as_ref();
        let wanted: HashMap<CloudKey, (u64, Option<HagKey>)> = self
            .scene
            .clouds
            .iter()
            .filter(|cloud| Some(cloud.key) != residual)
            .filter_map(|cloud| {
                let shown = self.scene.analysis.shown.get(&cloud.persistent_cloud_id)?;
                // A stored field whose attribute is gone from the cache shows nothing.
                if is_stored(shown.field)
                    && !stored_fields(cloud).iter().any(|f| f.0 == shown.field)
                {
                    return None;
                }
                if shown.field != HAG_FIELD {
                    return Some((cloud.key, (shown.field, None)));
                }
                // Saved as shown without a model: not shown.
                let model = ground?;
                Some((
                    cloud.key,
                    (HAG_FIELD, Some((model.created, model.to_ground(cloud)))),
                ))
            })
            .collect();
        let stale: Vec<CloudKey> = self
            .fields_shown
            .iter()
            .filter(|(key, view)| wanted.get(key) != Some(&(view.field, view.hag)))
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
        for (key, (field, hag)) in wanted {
            if self.fields_shown.contains_key(&key) {
                continue;
            }
            if let Some((model, to)) = hag {
                let values = NodeValues::default();
                let terrain = cirrus_core::ground::terrain(model);
                let to = to.unwrap_or([[f64::NAN; 4]; 4]);
                if let Some(engine) = &mut self.engine {
                    engine.set_scalar_overlay(key, Some(hag_overlay(terrain, to, values.clone())));
                    engine.reload_nodes(key, &engine.loaded_nodes(key));
                }
                self.fields_shown.insert(
                    key,
                    FieldView {
                        field,
                        hag,
                        values,
                        pruned: None,
                        histogram: None,
                        checked: None,
                    },
                );
                continue;
            }
            let record = self
                .scene
                .analysis
                .fields
                .iter()
                .find(|record| record.id == field);
            let stored = (self.scene.clouds.iter())
                .filter(|cloud| cloud.key == key)
                .flat_map(stored_fields)
                .find(|f| f.0 == field);
            let source = match record {
                _ if stored.is_some() => {
                    FieldSource::Extra(stored.map(|f| f.1).unwrap_or_default())
                }
                Some(record) if record.coverage == Coverage::VisiblePart => {
                    // Preview values are in the numbering of the cloud they were
                    // computed on: a part's fit no other cloud.
                    let foreign_part = self.scene.clouds.iter().any(|owner| {
                        owner.persistent_cloud_id == record.cloud.id
                            && owner.key != key
                            && self
                                .octrees
                                .get(&owner.key)
                                .is_some_and(|o| o.mask().is_some())
                    });
                    let preview = self.field_previews.get(&field).filter(|_| !foreign_part);
                    FieldSource::Memory(preview.cloned().unwrap_or_default())
                }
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
                // A node's own extras are already reduced to a part's mask.
                let octree = (self.octrees.get(&key).cloned())
                    .filter(|_| !matches!(source, FieldSource::Extra(_)));
                engine.set_scalar_overlay(key, Some(field_overlay(source, octree, values.clone())));
                engine.reload_nodes(key, &engine.loaded_nodes(key));
            }
            self.fields_shown.insert(
                key,
                FieldView {
                    field,
                    hag: None,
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
        let record = (self.scene.analysis.fields.iter()).find(|record| record.id == view.field);
        let stored = (self.scene.clouds.iter())
            .filter(|c| c.key == cloud)
            .flat_map(stored_fields)
            .find(|f| f.0 == view.field);
        let clamp = record.map(|record| record.clamp).or(stored.map(|f| f.2))?;
        // ponytail: rescans loaded values; per-node bins if it shows in frame time.
        let mut values = view.values.lock().ok()?;
        values.retain(|name, _| loaded.binary_search(name).is_ok());
        let bins = histogram(
            values.values().flat_map(|node| node.iter().copied()),
            histogram_range(clamp),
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
        let Some(shown) = self.scene.analysis.shown.get(&cloud.persistent_cloud_id) else {
            return;
        };
        let record = self
            .scene
            .analysis
            .fields
            .iter()
            .find(|record| record.id == view.field);
        let stored = (stored_fields(cloud).into_iter()).find(|f| f.0 == view.field);
        let (name, unit) = match (record, &stored) {
            (Some(record), _) => (record.name.as_str(), record.unit.as_str()),
            (None, _) if view.field == HAG_FIELD => ("Height above ground", "m"),
            (None, Some((_, name, _))) => (name.as_str(), ""),
            (None, None) => return,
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
                        ui.label(egui::RichText::new(name).color(theme::viewport_text()));
                        ramp_bar(ui, shown.ramp);
                        let range = clamp_text(shown.low, shown.high, unit);
                        ui.label(
                            theme::mono(range, theme::CHROME_TEXT).color(theme::viewport_text()),
                        );
                        if shown.hide_outside {
                            ui.label(
                                egui::RichText::new("hidden: no value or beyond the range")
                                    .color(theme::viewport_text()),
                            );
                        } else {
                            ui.horizontal(|ui| {
                                let side = egui::Vec2::splat(10.0);
                                let (swatch, _) =
                                    ui.allocate_exact_size(side, egui::Sense::hover());
                                ui.painter().rect_filled(swatch, 0.0, theme::NO_MATCH);
                                ui.label(
                                    egui::RichText::new("grey: no value or beyond the range")
                                        .color(theme::viewport_text()),
                                );
                            });
                        }
                        let attribute = stored.as_ref().and_then(|(_, name, _)| {
                            cloud.metadata.attributes.iter().find(|a| a.name == *name)
                        });
                        let note = (record.and_then(|record| record.note.clone()))
                            .or(attribute.and_then(source_note));
                        if let Some(note) = note {
                            ui.label(egui::RichText::new(note).color(theme::viewport_text()));
                        }
                        let stale = match record {
                            Some(record) => {
                                stale_text(&self.scene, record, cloud.persistent_cloud_id)
                            }
                            None if stored.is_some() => None,
                            None => self
                                .scene
                                .ground
                                .as_ref()
                                .and_then(|g| g.stale(&self.scene)),
                        };
                        if let Some(text) = stale {
                            ui.label(egui::RichText::new(text).color(theme::WARNING));
                        }
                        if let Some(lod) = record.and_then(|record| record.lod) {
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
    use crate::analysis::stored_field_id;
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
        let overlay = field_overlay(FieldSource::File(Some(file.clone())), None, values.clone());
        let expected: Vec<f32> = (0..count).map(|p| p as f32).collect();
        assert_eq!(overlay(&name, &data), Some(expected.clone()));
        assert_eq!(&*values.lock().unwrap()[&name], &expected[..]);

        let all_nan = |read: Option<Vec<f32>>, len: usize| {
            let read = read.expect("never raw intensity");
            assert_eq!(read.len(), len);
            assert!(read.iter().all(|v| v.is_nan()));
        };
        let none = field_overlay(FieldSource::File(None), None, NodeValues::default());
        all_nan(none(&name, &data), count);
        let overlay = field_overlay(FieldSource::File(Some(file)), None, NodeValues::default());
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
        let overlay = field_overlay(
            FieldSource::Memory(Arc::new(nodes)),
            None,
            NodeValues::default(),
        );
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
            ramp: ScalarRamp::BlueRed,
            hide_outside: false,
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
    fn field_written_on_a_part_reads_back_on_part_and_source() {
        let dir = tempfile::tempdir().unwrap();
        let points: Vec<[f64; 3]> = (0..8).map(|i| [i as f64, 0.0, 0.0]).collect();
        let (_, source) = lattice_cloud(dir.path(), 1, &points);
        let mut part = cirrus_core::Octree::open(&dir.path().join("cloud1.octree")).unwrap();
        let count = source.node(source.root()).num_points;
        let mut mask = cirrus_core::edits::Members::default();
        assert!(mask.insert("r", count, vec![1, 3, 4]));
        part.apply_mask(Arc::new(mask)).unwrap();
        let part = Arc::new(part);
        let path = dir.path().join("a.field");
        let header = cirrus_core::field::FieldHeader {
            name: "F".to_owned(),
            unit: "m".to_owned(),
        };
        let mut writer = cirrus_core::field::FieldWriter::create(&path, &header, &part).unwrap();
        assert!(
            writer.write("r", 2, &[1.0, 2.0]).is_err(),
            "past the part's end"
        );
        writer.write("r", 0, &[10.0]).unwrap();
        writer.write("r", 1, &[30.0, 40.0]).unwrap();
        writer.finish().unwrap();
        let file = Arc::new(FieldFile::open(&path).unwrap());
        let whole = file.values("r").unwrap().unwrap();
        assert_eq!(whole.len(), count as usize);
        assert_eq!([whole[1], whole[3], whole[4]], [10.0, 30.0, 40.0]);
        assert_eq!(whole.iter().filter(|v| v.is_nan()).count(), whole.len() - 3);
        let data = part.read_node(part.root()).unwrap();
        let drawn = field_overlay(
            FieldSource::File(Some(file)),
            Some(part),
            NodeValues::default(),
        )("r", &data);
        assert_eq!(drawn.unwrap(), [10.0, 30.0, 40.0]);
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

    fn flat_terrain(z: f32) -> cirrus_core::ground::Terrain {
        cirrus_core::ground::Terrain {
            origin: [0.0, 0.0],
            cell: 1.0,
            cols: 3,
            rows: 3,
            z: vec![z; 9],
        }
    }

    const IDENTITY: [[f64; 4]; 4] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    #[test]
    fn hag_overlay_matches_the_filter() {
        let overlay = hag_overlay(
            Some(Arc::new(flat_terrain(1.0))),
            IDENTITY,
            NodeValues::default(),
        );
        let data = cirrus_core::reader::NodeData {
            positions: vec![[1.0, 1.0, 3.5], [1.5, 0.5, 0.0], [9.0, 1.0, 3.0]],
            ..Default::default()
        };
        let values = overlay("r", &data).unwrap();
        assert_eq!(values[..2], [2.5, -1.0]);
        assert!(values[2].is_nan());
    }

    fn app_with_ground() -> egui_kittest::Harness<'static, CirrusApp> {
        let mut harness = crate::app::tests::app_harness();
        let app = harness.state_mut();
        app.scene = two_cloud_scene();
        let key = app.scene.clouds[0].key;
        app.scene.selected_clouds = vec![key];
        harness
    }

    fn set_model(app: &mut CirrusApp, created: i64, z: f32) {
        let mut model = crate::ground::tests::model();
        model.created = created;
        cirrus_core::ground::set_terrain(created, Some(Arc::new(flat_terrain(z))));
        app.scene.ground = Some(model);
    }

    #[test]
    fn hag_field_is_offered_with_a_model() {
        let mut harness = app_with_ground();
        let app = harness.state_mut();
        assert_eq!(
            app.scene.show_field(HAG_FIELD),
            Err("Run Ground first".into())
        );
        set_model(app, 1_900_000_101, 0.0);
        app.scene.show_field(HAG_FIELD).unwrap();
        assert_eq!(app.scene.analysis.shown[&1].field, HAG_FIELD);
        assert_eq!(app.scene.analysis.shown[&1].low, -10.0);
        // Never a stored or exported record.
        assert!(app.scene.analysis.fields.is_empty());
    }

    #[test]
    fn hag_field_follows_the_model() {
        let mut harness = app_with_ground();
        let app = harness.state_mut();
        set_model(app, 1_900_000_102, 0.0);
        app.scene.show_field(HAG_FIELD).unwrap();
        app.sync_fields();
        let key = app.scene.clouds[0].key;
        assert_eq!(app.fields_shown[&key].hag.unwrap().0, 1_900_000_102);
        set_model(app, 1_900_000_103, 1.0);
        app.sync_fields();
        assert_eq!(app.fields_shown[&key].hag.unwrap().0, 1_900_000_103);
        // Saved as shown, then no model: not shown.
        app.scene.ground = None;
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
        harness
            .state_mut()
            .scene
            .set_ramp(1, ScalarRamp::Viridis, true);
        harness.run();
        harness.get_by_label("hidden: no value or beyond the range");
    }

    /// A cache of two lattice clouds merged with a **Source** field.
    fn merged_cloud(dir: &Path) -> (crate::scene::CloudState, Arc<Octree>) {
        let line = |x: f64| -> Vec<[f64; 3]> { (0..8).map(|i| [x + i as f64, 0.0, 0.0]).collect() };
        let input = |name: &str, octree: Arc<Octree>| cirrus_core::source::MergeInput {
            name: name.to_owned(),
            cloud: cirrus_core::export::ExportCloud {
                octree,
                layers: Vec::new(),
                local_to_world: IDENTITY,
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
        cirrus_core::merge::merge_clouds(
            vec![input("station 1", a), input("station 2", b)],
            &options,
            &|_| {},
            &cancel,
        )
        .unwrap();
        let octree = Arc::new(Octree::open(&output).unwrap());
        let (mut cloud, _) = lattice_cloud(dir, 3, &line(40.0));
        cloud.metadata = octree.metadata().clone();
        (cloud, octree)
    }

    /// A cloud with `cloud`'s cache metadata, on a lattice file numbered `id`.
    fn like(dir: &Path, cloud: &crate::scene::CloudState, id: u64) -> crate::scene::CloudState {
        let (mut like, _) = lattice_cloud(dir, id, &[[0.0; 3], [1.0; 3]]);
        like.metadata = cloud.metadata.clone();
        like
    }

    #[test]
    fn display_lists_a_caches_extra_attributes() {
        let dir = tempfile::tempdir().unwrap();
        let (cloud, _) = merged_cloud(dir.path());
        let id = stored_field_id("Source");
        assert!(is_stored(id) && id != HAG_FIELD);
        assert_eq!(
            stored_fields(&cloud),
            [(id, "Source".to_owned(), [0.0, 1.0])]
        );
        let mut scene = two_cloud_scene();
        scene.clouds[0] = cloud;
        let chooser = scene.field_choices(&scene.clouds[0]);
        assert_eq!(chooser, [(id, "Source".to_owned())]);
        scene.selected_clouds = vec![scene.clouds[0].key];
        scene.show_field(id).unwrap();
        let shown = scene.analysis.shown[&scene.clouds[0].persistent_cloud_id];
        assert_eq!((shown.field, shown.low, shown.high), (id, 0.0, 1.0));
    }

    #[test]
    fn a_stored_field_colours_by_its_values() {
        let dir = tempfile::tempdir().unwrap();
        let (cloud, octree) = merged_cloud(dir.path());
        let root = octree.root();
        let (name, data) = (octree.node_name(root), octree.read_node(root).unwrap());
        let expected = &data.extras.iter().find(|(n, _)| n == "Source").unwrap().1;
        assert!(expected.contains(&1.0) && expected.contains(&0.0));
        let values = NodeValues::default();
        let overlay = field_overlay(FieldSource::Extra("Source".into()), None, values.clone());
        assert_eq!(overlay(&name, &data).as_ref(), Some(expected));
        assert_eq!(&*values.lock().unwrap()[&name], &expected[..]);

        let mut harness = crate::app::tests::app_harness();
        let app = harness.state_mut();
        app.scene = two_cloud_scene();
        app.scene.clouds[0] = cloud;
        let key = app.scene.clouds[0].key;
        app.scene.selected_clouds = vec![key];
        app.scene.show_field(stored_field_id("Source")).unwrap();
        app.sync_fields();
        assert_eq!(app.fields_shown[&key].field, stored_field_id("Source"));
    }

    #[test]
    fn nan_values_are_grey_in_a_stored_field() {
        let data = cirrus_core::reader::NodeData {
            positions: vec![[0.0; 3]; 3],
            extras: vec![("F".into(), vec![f32::NAN, 1.0, 2.0])],
            ..Default::default()
        };
        let overlay = field_overlay(FieldSource::Extra("F".into()), None, NodeValues::default());
        let read = overlay("r", &data).unwrap();
        assert!(read[0].is_nan());
        assert_eq!(read[1..], [1.0, 2.0]);
        // No such attribute: all grey, never raw intensity.
        let other = field_overlay(FieldSource::Extra("G".into()), None, NodeValues::default());
        assert!(other("r", &data).unwrap().iter().all(|v| v.is_nan()));
    }

    #[test]
    fn a_shown_stored_field_survives_save_and_reopen() {
        use crate::scene_file::{restore_cloud, scene_from_file, snapshot};
        let dir = tempfile::tempdir().unwrap();
        let (cloud, _) = merged_cloud(dir.path());
        let id = stored_field_id("Source");
        let mut scene = two_cloud_scene();
        scene.clouds[0] = like(dir.path(), &cloud, 10);
        scene.selected_clouds = vec![scene.clouds[0].key];
        scene.show_field(id).unwrap();
        let persistent = scene.clouds[0].persistent_cloud_id;
        let file = snapshot(
            &scene,
            &[],
            cirrus_render::EdlSettings::default(),
            &Default::default(),
            &Default::default(),
        );
        assert_eq!(file.analysis.shown[&persistent].field, id);
        let saved = file.clouds.iter().find(|c| c.id == persistent).unwrap();
        let scalar = |scene: &crate::scene::Scene| {
            matches!(
                scene.clouds.last().unwrap().view.color,
                cirrus_render::ColorMode::Scalar { .. }
            )
        };
        let mut reopened = scene_from_file(&file);
        let mut again = like(dir.path(), &cloud, 11);
        again.view.color = cirrus_render::ColorMode::Elevation;
        restore_cloud(&mut reopened, again, saved);
        assert_eq!(reopened.analysis.shown[&persistent].field, id);
        assert!(scalar(&reopened));

        // The attribute is gone from the cache: no field, like a missing record.
        let mut gone = like(dir.path(), &cloud, 12);
        gone.metadata.attributes.retain(|a| a.name != "Source");
        gone.view.color = cirrus_render::ColorMode::Elevation;
        let mut reopened = scene_from_file(&file);
        restore_cloud(&mut reopened, gone, saved);
        assert!(!reopened.analysis.shown.contains_key(&persistent));
        assert!(!scalar(&reopened));
    }

    #[test]
    fn a_part_lists_the_fields_of_its_cache() {
        let dir = tempfile::tempdir().unwrap();
        let (cloud, _) = merged_cloud(dir.path());
        let mut part = like(dir.path(), &cloud, 13);
        part.part = Some(crate::scene::Part {
            source_name: cloud.name.clone(),
            mask: None,
        });
        assert_eq!(stored_fields(&part), stored_fields(&cloud));
        assert_eq!(stored_fields(&part).len(), 1);
    }

    #[test]
    fn the_source_note_names_the_values() {
        let dir = tempfile::tempdir().unwrap();
        let (cloud, _) = merged_cloud(dir.path());
        let attribute = cloud
            .metadata
            .attributes
            .iter()
            .find(|a| a.name == "Source")
            .unwrap();
        assert_eq!(
            source_note(attribute).as_deref(),
            Some("0 station 1 \u{b7} 1 station 2")
        );
        let mut plain = attribute.clone();
        plain.description = "a scanner extra byte".into();
        assert_eq!(source_note(&plain), None);
    }

    #[test]
    fn an_las_with_extra_bytes_lists_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut descriptor = [0u8; cirrus_core::source::las::EXTRA_BYTES_DESCRIPTOR_SIZE];
        descriptor[2] = 9;
        descriptor[4..14].copy_from_slice(b"curvature\0");
        let mut builder = las::Builder::from((1, 4));
        builder.point_format = las::point::Format::new(0).unwrap();
        builder.point_format.extra_bytes = 4;
        builder.vlrs.push(las::Vlr {
            user_id: "LASF_Spec".into(),
            record_id: 4,
            description: String::new(),
            data: descriptor.to_vec(),
        });
        let path = dir.path().join("a.las");
        let mut writer = las::Writer::from_path(&path, builder.into_header().unwrap()).unwrap();
        for i in 0..8u8 {
            let point = las::Point {
                x: f64::from(i),
                y: 0.0,
                z: 0.0,
                extra_bytes: (0.5 + f32::from(i)).to_le_bytes().to_vec(),
                ..Default::default()
            };
            writer.write_point(point).unwrap();
        }
        writer.close().unwrap();
        let output = dir.path().join("a.octree");
        let options = cirrus_core::ConvertOptions {
            inputs: vec![path],
            output: output.clone(),
            spacing: None,
            memory_budget: None,
            threads: Some(1),
            force: false,
            normals: Default::default(),
        };
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        cirrus_core::convert(&options, &|_| {}, &cancel).unwrap();
        let (mut cloud, _) = lattice_cloud(dir.path(), 1, &[[0.0; 3], [1.0; 3]]);
        cloud.metadata = Octree::open(&output).unwrap().metadata().clone();
        assert_eq!(
            stored_fields(&cloud),
            [(
                stored_field_id("curvature"),
                "curvature".to_owned(),
                [0.5, 7.5]
            )]
        );
    }
}
