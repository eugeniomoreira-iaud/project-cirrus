//! Export contours: interval, index lines and range of the ground model's
//! contour lines, written as a DXF.

use std::path::Path;

use cirrus_core::contour::Contour;
use cirrus_core::ground::Terrain;
use eframe::egui;
use egui_phosphor::regular as icons;

use super::dialogs::{dialog_title, footer, DialogChoice, Footer};
use super::{format_count, CirrusApp, DialogKind};
use crate::ground::{too_many_levels, world_contours, world_z_range, write_contours, GroundModel};
use crate::theme;

/// Above this many vertices the viewport does not draw the contours.
pub(crate) const MAX_DRAWN_VERTICES: usize = 200_000;

type Settings = (f64, u32, Option<[f64; 2]>);

#[derive(Default)]
pub(crate) struct ContoursDialog {
    pub open: bool,
    /// The model's `(created, path)` the cache was read for.
    key: Option<(i64, String)>,
    /// The terrain and its world-space contours, `Err` when the raster is unreadable.
    pub(crate) cache: Option<Result<(Terrain, Vec<Contour>), String>>,
    /// The settings `cache` holds contours for.
    used: Option<Settings>,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        format_count(n as u64),
        if n == 1 { one } else { many }
    )
}

impl ContoursDialog {
    /// Reads the raster and traces the contours again when the model or the
    /// settings differ from what the cache holds.
    pub(crate) fn refresh(&mut self, model: &GroundModel) {
        let key = (model.created, model.path.clone());
        if self.key.as_ref() != Some(&key) {
            self.cache = Some(
                Terrain::read(Path::new(&model.path))
                    .map(|terrain| (terrain, Vec::new()))
                    .map_err(|e| e.to_string()),
            );
            self.key = Some(key);
            self.used = None;
        }
        let s = &model.contours;
        let settings: Settings = (s.interval, s.index_every, s.range);
        if self.used != Some(settings) {
            if let Some(Ok((terrain, contours))) = &mut self.cache {
                *contours = world_contours(model, terrain);
            }
            self.used = Some(settings);
        }
    }

    /// The contours to draw: none when there are too many vertices.
    pub(crate) fn drawn(&self) -> &[Contour] {
        match &self.cache {
            Some(Ok((_, contours))) if self.vertices() <= MAX_DRAWN_VERTICES => contours,
            _ => &[],
        }
    }

    pub(crate) fn vertices(&self) -> usize {
        match &self.cache {
            Some(Ok((_, contours))) => contours.iter().map(|c| c.points.len()).sum(),
            _ => 0,
        }
    }
}

impl CirrusApp {
    pub(super) fn contours_dialog_ui(&mut self, ctx: &egui::Context) {
        let mut dialog = std::mem::take(&mut self.contours_dialog);
        if self.scene.ground.is_none() {
            dialog = Default::default();
        } else if dialog.open {
            self.contours_window(ctx, &mut dialog);
        }
        self.contours_dialog = dialog;
    }

    fn contours_window(&mut self, ctx: &egui::Context, dialog: &mut ContoursDialog) {
        let model = self.scene.ground.as_ref().expect("checked by the caller");
        dialog.refresh(model);
        let auto = match &dialog.cache {
            Some(Ok((terrain, _))) => world_z_range(model, terrain),
            _ => [0.0, 0.0],
        };
        let mut edited = model.contours.clone();
        let levels_capped = matches!(&dialog.cache, Some(Ok((t, _))) if too_many_levels(model, t));
        let (count, vertices) = match &dialog.cache {
            Some(Ok((_, c))) => (c.len(), dialog.vertices()),
            _ => (0, 0),
        };
        let note = match &dialog.cache {
            Some(Err(error)) => format!("Raster unreadable: {error}"),
            _ if levels_capped => "Too many levels; raise the interval".to_owned(),
            _ if vertices > MAX_DRAWN_VERTICES => {
                "Too many vertices to draw; raise the interval".to_owned()
            }
            _ => format!(
                "{} · {}",
                plural(count, "contour", "contours"),
                plural(vertices, "vertex", "vertices")
            ),
        };
        let state = if dialog.cache.as_ref().is_some_and(Result::is_err) {
            Err("The ground raster could not be read")
        } else if levels_capped {
            Err("Too many levels; raise the interval")
        } else if edited.interval > 0.0 {
            Ok(())
        } else {
            Err("Interval must be positive")
        };
        let mut close = !self.modal_open()
            && !ctx.wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let mut export = false;
        egui::Window::new("Export contours")
            .id(egui::Id::new("contours_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_max_width(theme::DIALOG_WIDE - 2.0 * f32::from(theme::DIALOG_PADDING) - 2.0);
                dialog_title(ui, icons::MOUNTAINS, "Export contours");
                egui::Grid::new("contour_parameters").show(ui, |ui| {
                    ui.label("Interval");
                    ui.add(
                        egui::DragValue::new(&mut edited.interval)
                            .range(0.001..=1000.0)
                            .speed(0.01),
                    );
                    ui.label("m");
                    ui.end_row();
                    ui.label("Index every");
                    ui.add(egui::DragValue::new(&mut edited.index_every).range(1..=1000));
                    ui.label("th");
                    ui.end_row();
                    ui.label("Range");
                    let mut range = edited.range.unwrap_or(auto);
                    ui.horizontal(|ui| {
                        let lo = ui.add(egui::DragValue::new(&mut range[0]).speed(0.1));
                        let hi = ui.add(egui::DragValue::new(&mut range[1]).speed(0.1));
                        if lo.changed() || hi.changed() {
                            edited.range = Some(range);
                        }
                        if ui.link("Auto").clicked() {
                            edited.range = None;
                        }
                    });
                    ui.label("m");
                    ui.end_row();
                });
                ui.checkbox(&mut edited.shown, "Show in viewport");
                ui.add_space(theme::DIALOG_PADDING.into());
                match footer(
                    ui,
                    &Footer {
                        note: Some(&note),
                        secondary: &[],
                        cancel: true,
                        primary: "Export…",
                        primary_state: state,
                        primary_hint: None,
                        destructive: false,
                    },
                ) {
                    Some(DialogChoice::Primary) => export = true,
                    Some(_) => close = true,
                    None => {}
                }
            });
        if close {
            dialog.open = false;
        }
        if let Some(model) = &mut self.scene.ground {
            if model.contours != edited {
                model.contours = edited;
                self.scene.mark_dirty();
            }
        }
        if export {
            self.start_picker(ctx, DialogKind::ContoursDxf);
        }
    }

    /// Whether the viewport draws contours now (dialog open or `Show in
    /// viewport` ticked); builds the cache when it is missing or stale.
    pub(super) fn prepare_contours(&mut self) -> bool {
        let Some(model) = &self.scene.ground else {
            return false;
        };
        let draw = self.contours_dialog.open || model.contours.shown;
        if draw {
            self.contours_dialog.refresh(model);
        }
        draw
    }

    pub(super) fn save_contours(&mut self, path: &Path) {
        let (Some(model), Some(Ok((_, contours)))) =
            (&self.scene.ground, &self.contours_dialog.cache)
        else {
            self.transient_error =
                Some("Contours not saved: the ground model no longer exists.".to_owned());
            return;
        };
        match write_contours(path, model, contours, self.scene.crs) {
            Ok(()) => {
                self.edit_tool.message =
                    Some(format!("Contours saved: {} contours.", contours.len()));
            }
            Err(error) => self.transient_error = Some(format!("Contours not saved: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app_harness;
    use crate::ground::tests::model;
    use cirrus_core::ground::Terrain;
    use egui_kittest::kittest::{NodeT, Queryable};

    fn raster(dir: &std::path::Path) -> String {
        cone(dir, 5)
    }

    fn cone(dir: &std::path::Path, n: usize) -> String {
        let c = (n / 2) as f32;
        let z = (0..n * n)
            .map(|i| c + 1.0 - ((i % n) as f32 - c).abs().max(((i / n) as f32 - c).abs()))
            .collect();
        let path = dir.join("ground.raster");
        Terrain {
            origin: [0.0, 0.0],
            cell: 1.0,
            cols: n,
            rows: n,
            z,
        }
        .write(&path)
        .unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn dialog_shows_fields_and_counts() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_harness();
        let mut m = model();
        m.path = raster(dir.path());
        m.file_to_world = glam::DMat4::IDENTITY.to_cols_array_2d();
        harness.state_mut().scene.ground = Some(m);
        harness.state_mut().contours_dialog.open = true;
        harness.run();
        for label in ["Interval", "Index every", "Show in viewport", "Export…"] {
            harness.get_by_label(label);
        }
        harness.get_by_label_contains(" vertices");
    }

    #[test]
    fn too_many_levels_disable_export() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_ground(dir.path());
        let m = harness.state_mut().scene.ground.as_mut().unwrap();
        m.contours.interval = 0.001;
        m.contours.range = Some([0.0, 3.0]);
        harness.state_mut().contours_dialog.open = true;
        harness.run();
        harness.get_by_label_contains("Too many levels");
        assert!(harness
            .get_by_label("Export…")
            .accesskit_node()
            .is_disabled());
    }

    #[test]
    fn removing_the_ground_frees_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_ground(dir.path());
        harness
            .state_mut()
            .scene
            .ground
            .as_mut()
            .unwrap()
            .contours
            .shown = true;
        assert!(harness.state_mut().prepare_contours());
        harness.state_mut().scene.ground = None;
        harness.run();
        assert!(harness.state().contours_dialog.cache.is_none());
    }

    fn app_with_ground(
        dir: &std::path::Path,
    ) -> egui_kittest::Harness<'static, crate::app::CirrusApp> {
        let mut harness = app_harness();
        let mut m = model();
        m.path = raster(dir);
        m.file_to_world = glam::DMat4::IDENTITY.to_cols_array_2d();
        m.contours.interval = 1.0;
        harness.state_mut().scene.ground = Some(m);
        harness
    }

    #[test]
    #[ignore]
    fn contours_dialog() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_ground(dir.path());
        harness.state_mut().startup_error = None;
        harness.state_mut().contours_dialog.open = true;
        harness.run();
        harness.snapshot_options(
            "contours_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn contours_are_drawn_when_shown() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_ground(dir.path());
        let app = harness.state_mut();
        assert!(!app.prepare_contours());
        app.scene.ground.as_mut().unwrap().contours.shown = true;
        assert!(app.prepare_contours());
        assert!(!app.contours_dialog.drawn().is_empty());
        app.scene.ground.as_mut().unwrap().contours.shown = false;
        app.contours_dialog.open = true;
        assert!(app.prepare_contours());
        app.contours_dialog.open = false;
        assert!(!app.prepare_contours());
    }

    #[test]
    fn too_many_vertices_are_not_drawn() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_ground(dir.path());
        let app = harness.state_mut();
        let model = app.scene.ground.as_mut().unwrap();
        model.contours.shown = true;
        // 1,500 levels on a 200 x 200 cone: far above the vertex cap.
        model.path = cone(dir.path(), 200);
        model.contours.interval = 0.1;
        model.contours.range = Some([0.0, 150.0]);
        assert!(app.prepare_contours());
        assert!(app.contours_dialog.drawn().is_empty());
        assert!(app.contours_dialog.vertices() > super::MAX_DRAWN_VERTICES);
    }

    #[test]
    fn missing_raster_disables_export() {
        let mut harness = app_harness();
        let mut m = model();
        m.path = "no/such/raster".into();
        harness.state_mut().scene.ground = Some(m);
        harness.state_mut().contours_dialog.open = true;
        harness.run();
        harness.get_by_label_contains("Raster unreadable");
        assert!(harness
            .get_by_label("Export…")
            .accesskit_node()
            .is_disabled());
    }

    #[test]
    fn export_contours_needs_a_ground_model() {
        let mut harness = app_harness();
        let state = harness.state();
        assert_eq!(
            state.command_state(crate::commands::Command::ExportContours),
            Err("Run Ground first")
        );
        harness.state_mut().scene.ground = Some(model());
        assert_eq!(
            harness
                .state()
                .command_state(crate::commands::Command::ExportContours),
            Ok(())
        );
    }
}
