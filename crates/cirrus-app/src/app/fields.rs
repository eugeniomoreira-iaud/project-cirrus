//! Scalar fields drawn from their files, and their legend.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use cirrus_core::field::FieldFile;
use cirrus_render::{CloudKey, ScalarOverlay};
use eframe::egui;

use super::panels::view_bar_style;
use super::register_panel::ramp_bar;
use super::CirrusApp;
use crate::analysis::{clamp_text, stale_text};
use crate::registration::mm;
use crate::theme;

type NodeValues = Arc<Mutex<HashMap<String, Arc<[f32]>>>>;

/// Height the residual legend takes at the same corner.
const RESIDUAL_LEGEND_HEIGHT: f32 = 90.0;

// `values` and `histogram` are read by the histogram panel.
#[allow(dead_code)]
pub(super) struct FieldView {
    pub field: u64,
    /// Values of nodes read under this overlay, by node name; pruned to the
    /// loaded set when the histogram is rebuilt.
    pub values: NodeValues,
    /// Loaded set it was built from, bins.
    pub histogram: Option<(Vec<String>, Vec<u32>)>,
}

/// Reads the node's values from `file` and keeps a copy in `values`. A
/// missing file, unknown node or a count other than `data.positions.len()`
/// gives all-NaN (grey), never None (raw intensity).
pub(super) fn field_overlay(file: Option<Arc<FieldFile>>, values: NodeValues) -> ScalarOverlay {
    Arc::new(move |name, data| {
        let count = data.positions.len();
        let read = file
            .as_ref()
            .and_then(|file| file.values(name).ok().flatten())
            .filter(|read| read.len() == count);
        let read: Arc<[f32]> = read.map_or_else(|| vec![f32::NAN; count].into(), Into::into);
        if let Ok(mut values) = values.lock() {
            values.insert(name.to_owned(), read.clone());
        }
        Some(read.to_vec())
    })
}

impl CirrusApp {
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
            let file = record.and_then(|record| match FieldFile::open(Path::new(&record.path)) {
                Ok(file) => Some(Arc::new(file)),
                Err(_) => {
                    self.edit_tool.message =
                        Some(format!("Scalar field file missing: {}", record.name));
                    None
                }
            });
            let values = NodeValues::default();
            if let Some(engine) = &mut self.engine {
                engine.set_scalar_overlay(key, Some(field_overlay(file, values.clone())));
                engine.reload_nodes(key, &engine.loaded_nodes(key));
            }
            self.fields_shown.insert(
                key,
                FieldView {
                    field,
                    values,
                    histogram: None,
                },
            );
        }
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
        let overlay = field_overlay(Some(file.clone()), values.clone());
        let expected: Vec<f32> = (0..count).map(|p| p as f32).collect();
        assert_eq!(overlay(&name, &data), Some(expected.clone()));
        assert_eq!(&*values.lock().unwrap()[&name], &expected[..]);

        let all_nan = |read: Option<Vec<f32>>, len: usize| {
            let read = read.expect("never raw intensity");
            assert_eq!(read.len(), len);
            assert!(read.iter().all(|v| v.is_nan()));
        };
        let none = field_overlay(None, NodeValues::default());
        all_nan(none(&name, &data), count);
        let overlay = field_overlay(Some(file), NodeValues::default());
        let mut short = data.clone();
        short.positions.pop();
        all_nan(overlay(&name, &short), count - 1);
        all_nan(overlay("r999", &data), count);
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
    fn legend_lists_field_and_staleness() {
        let mut harness = crate::app::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        let mut record = field_record(Path::new("missing"), 0, &app.scene.clouds[0], 0);
        record.name = "C2C to Scan 1".into();
        record.lod = Some(0.0042);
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
            format!("Not current: {moved} moved since"),
            "LoD95 4.2 mm".to_owned(),
        ] {
            harness.get_by_label(&label);
        }
    }
}
