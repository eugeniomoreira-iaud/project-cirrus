//! The Filters dialogs and Help → Filters: parameters, declared science, Run.

use cirrus_core::edits::{
    default_filter, filter_info, FilterInfo, FilterSpec, LayerKind, FILTERS, HAG_RANGE, K_RANGE,
    MIN_NEIGHBOURS_RANGE, MIN_POINTS_RANGE, N_RANGE,
};
use eframe::egui;
use egui_phosphor::regular as icons;

use super::dialogs::{dialog_title, footer, DialogChoice, Footer};
use super::{op_for, CirrusApp, DialogKind, SelectMode};
use crate::theme;

#[derive(Default)]
pub(super) struct FilterDialog {
    /// Menu index of the open filter dialog.
    pub kind: Option<usize>,
    /// Parameters being edited, `None` with no cloud selected.
    spec: Option<FilterSpec>,
    /// The cloud `spec` was reset for.
    cloud: Option<cirrus_render::CloudKey>,
    /// Help → Filters is open.
    pub help: bool,
}

impl FilterDialog {
    /// Opens filter `kind`; its parameters reset to the cloud's defaults.
    pub fn open(&mut self, kind: usize) {
        self.kind = Some(kind);
        self.cloud = None;
    }
}

impl CirrusApp {
    pub(super) fn filter_dialogs(&mut self, ctx: &egui::Context) {
        let mut dialog = std::mem::take(&mut self.filter_dialog);
        if let Some(kind) = dialog.kind {
            let selected = self.scene.selected();
            let key = selected.map(|cloud| cloud.key);
            let defaults = selected.map(|cloud| default_filter(kind, &cloud.metadata));
            if dialog.cloud != key {
                dialog.cloud = key;
                dialog.spec = defaults.clone();
            }
            let edge = selected.map_or(1.0, |cloud| cloud.metadata.cube_edge());
            let mut run = None;
            let mut export_report = false;
            let has_ground = self.scene.ground.is_some();
            let has_vegetation = self.vegetation_last.is_some();
            // A singular model transform cannot map the cloud into the raster.
            let singular = matches!(kind, 4 | 5)
                && self
                    .scene
                    .ground
                    .as_ref()
                    .zip(selected)
                    .is_some_and(|(model, cloud)| model.to_ground(cloud).is_none());
            let stale = if matches!(kind, 4 | 5) {
                self.scene
                    .ground
                    .as_ref()
                    .and_then(|g| g.stale(&self.scene))
            } else {
                None
            };
            // Esc closes the window unless it only ends a text edit or a popup.
            let mut close = !self.modal_open()
                && !ctx.wants_keyboard_input()
                && !egui::Popup::is_any_open(ctx)
                && ctx.input(|input| input.key_pressed(egui::Key::Escape));
            let info = FILTERS[kind];
            egui::Window::new(info.name)
                .id(egui::Id::new("filter_dialog"))
                .frame(theme::dialog_frame())
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.set_max_width(
                        theme::DIALOG_WIDE - 2.0 * f32::from(theme::DIALOG_PADDING) - 2.0,
                    );
                    dialog_title(ui, icons::FUNNEL, info.name);
                    ui.label(info.description);
                    cards(ui, kind, info);
                    if let Some(spec) = &mut dialog.spec {
                        parameter_rows(ui, spec, edge);
                        if let Some(stale) = &stale {
                            ui.label(egui::RichText::new(stale).color(theme::WARNING));
                        }
                        if matches!(kind, 1 | 2) {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(
                                        "Length defaults follow this cloud's point spacing.",
                                    )
                                    .size(theme::COUNT_TEXT)
                                    .color(theme::INK_3),
                                );
                                if ui.link("Reset").clicked() {
                                    dialog.spec = defaults.clone();
                                }
                            });
                        }
                    }
                    references(ui, info);
                    if ui.link("Filters guide").clicked() {
                        dialog.help = true;
                    }
                    ui.add_space(theme::DIALOG_PADDING.into());
                    let primary = match kind {
                        2 => "Find small clusters",
                        3 => "Find ground",
                        4 => "Find points",
                        5 => "Find vegetation",
                        _ => "Find outliers",
                    };
                    let report = (kind == 3 && has_ground) || (kind == 5 && has_vegetation);
                    let note = "Result becomes a pending selection";
                    // The footer row has no room for the note beside a report button.
                    if report {
                        ui.label(
                            egui::RichText::new(note)
                                .size(theme::COUNT_TEXT)
                                .color(theme::INK_3),
                        );
                    }
                    match footer(
                        ui,
                        &Footer {
                            note: (!report).then_some(note),
                            secondary: if report { &["Export report…"] } else { &[] },
                            cancel: true,
                            primary,
                            primary_state: dialog
                                .spec
                                .as_ref()
                                .map(|_| ())
                                .ok_or("Select one cloud first")
                                .and(if singular {
                                    Err("Run Ground again")
                                } else {
                                    Ok(())
                                }),
                            primary_hint: Some("Shift adds, Alt subtracts"),
                            destructive: false,
                        },
                    ) {
                        Some(DialogChoice::Primary) => {
                            run = dialog
                                .spec
                                .clone()
                                .map(|spec| (spec, ui.input(|input| input.modifiers)));
                        }
                        Some(DialogChoice::Secondary(_)) => export_report = true,
                        Some(_) => close = true,
                        None => {}
                    }
                });
            if close {
                dialog.kind = None;
            }
            if run.is_some() && kind == 3 && self.ground_run.is_some() {
                self.edit_tool.message = Some("A ground job is already running.".to_owned());
                run = None;
            }
            if let Some((mut spec, modifiers)) = run {
                if let (Some(model), Some(cloud)) = (&self.scene.ground, self.scene.selected()) {
                    if let FilterSpec::HeightAboveGround {
                        model: id,
                        to_ground,
                        ..
                    }
                    | FilterSpec::Vegetation {
                        model: id,
                        to_ground,
                        ..
                    } = &mut spec
                    {
                        *id = model.created;
                        *to_ground = model.to_ground(cloud);
                    }
                }
                // Enter class: Low, Medium, High and All vegetation.
                let suggestion = match spec {
                    FilterSpec::Vegetation { high, .. } if high <= 0.5 => Some(3),
                    FilterSpec::Vegetation { high, .. } if high <= 2.0 => Some(4),
                    FilterSpec::Vegetation { .. } => Some(5),
                    _ => None,
                };
                let (op, replace) = op_for(
                    LayerKind::Filter(spec.clone()),
                    modifiers,
                    SelectMode::Replace,
                );
                self.select(op, replace);
                if let Some(code) = suggestion {
                    self.edit_tool.last_class = suggestion;
                    // A fresh scene has only class 0: add the standard class.
                    let table = &mut self.scene.classes;
                    if !table.entries().any(|entry| entry.index == code) {
                        let name = crate::classes::las_class_name(code as u8);
                        if let Some((code, color)) = crate::classes::suggest_class(&name, table) {
                            if table.add_class(&name, code, color).is_ok() {
                                self.scene.mark_dirty();
                            }
                        }
                    }
                }
                if kind == 3 {
                    self.start_ground_model(ctx, spec);
                } else if kind == 5 {
                    self.remember_vegetation(&spec);
                }
            }
            if export_report {
                let report = if kind == 5 {
                    DialogKind::VegetationReport
                } else {
                    DialogKind::GroundReport
                };
                self.start_picker(ctx, report);
            }
        }
        if dialog.help {
            egui::Window::new("Filters")
                .id(egui::Id::new("filters_help"))
                .open(&mut dialog.help)
                .default_width(420.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (index, info) in FILTERS.into_iter().enumerate() {
                            if index > 0 {
                                ui.separator();
                            }
                            ui.heading(info.name);
                            info_text(ui, info);
                        }
                    });
                });
        }
        self.filter_dialog = dialog;
    }
}

/// Description, what the filter removes and misses, and its citations.
fn info_text(ui: &mut egui::Ui, info: &FilterInfo) {
    ui.label(info.description);
    ui.label(egui::RichText::new("Removes").strong());
    ui.label(info.removes);
    ui.label(egui::RichText::new("Misses").strong());
    ui.label(info.misses);
    references(ui, info);
}

/// The Removes and Misses cards side by side, both as tall as the taller one.
/// The height is measured one frame and applied the next.
fn cards(ui: &mut egui::Ui, kind: usize, info: &FilterInfo) {
    let id = egui::Id::new(("filter_card_height", kind));
    let height = ui.data(|data| data.get_temp(id)).unwrap_or(0.0);
    let mut natural = 0.0_f32;
    ui.columns(2, |columns| {
        natural = card(&mut columns[0], "Removes", info.removes, height).max(card(
            &mut columns[1],
            "Misses",
            info.misses,
            height,
        ));
    });
    if natural != height {
        ui.data_mut(|data| data.insert_temp(id, natural));
        ui.ctx().request_repaint();
    }
}

/// What a filter removes or misses, as a bordered card at least `min_height` tall;
/// returns the height its text needs.
fn card(ui: &mut egui::Ui, title: &str, text: &str, min_height: f32) -> f32 {
    theme::popover_frame()
        .show(ui, |ui| {
            // `columns` justifies its children, which spreads wrapped words apart.
            let natural = ui
                .with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(theme::label_caps(title));
                    ui.label(text);
                    ui.min_rect().height()
                })
                .inner;
            ui.add_space((min_height - natural).max(0.0));
            natural
        })
        .inner
}

fn references(ui: &mut egui::Ui, info: &FilterInfo) {
    ui.label(egui::RichText::new("References").strong());
    for citation in info.citations {
        ui.label(format!(
            "{}, \"{}\", {}, {}.",
            citation.authors, citation.title, citation.venue, citation.year
        ));
        ui.hyperlink(citation.link);
    }
}

/// Vegetation bands as (name, HAG from, HAG to); 1000 m stands for infinity.
const BANDS: [(&str, f64, f64); 4] = [
    ("Low", 0.2, 0.5),
    ("Medium", 0.5, 2.0),
    ("High", 2.0, 1000.0),
    ("All", 0.2, 1000.0),
];

/// One DragValue row per parameter, clamped to the limits `run_filter`
/// enforces; lengths are in scene units up to the cloud's edge.
fn parameter_rows(ui: &mut egui::Ui, spec: &mut FilterSpec, edge: f64) {
    let params = filter_info(spec).parameters;
    let length = |value| {
        egui::DragValue::new(value)
            .range(edge * 1e-6..=edge)
            .speed(edge * 1e-4)
    };
    egui::Grid::new("filter_parameters").show(ui, |ui| {
        let row = |ui: &mut egui::Ui, index: usize, widget: egui::DragValue<'_>| {
            let help = params[index].help;
            ui.label(params[index].name).on_hover_text(help);
            ui.add(widget).on_hover_text(help);
            ui.label(params[index].unit);
            ui.end_row();
        };
        match spec {
            FilterSpec::StatisticalOutlier { k, n } => {
                row(ui, 0, egui::DragValue::new(k).range(K_RANGE));
                row(ui, 1, egui::DragValue::new(n).range(N_RANGE).speed(0.05));
            }
            FilterSpec::RadiusOutlier {
                radius,
                min_neighbours,
            } => {
                row(ui, 0, length(radius));
                row(
                    ui,
                    1,
                    egui::DragValue::new(min_neighbours).range(MIN_NEIGHBOURS_RANGE),
                );
            }
            FilterSpec::SmallCluster { voxel, min_points } => {
                row(ui, 0, length(voxel));
                row(
                    ui,
                    1,
                    egui::DragValue::new(min_points).range(MIN_POINTS_RANGE),
                );
            }
            FilterSpec::Ground {
                rigidness,
                cell,
                max_distance,
            } => {
                let terrain = ["Steep", "Gentle slope", "Flat"];
                let help = params[0].help;
                ui.label("Terrain").on_hover_text(help);
                egui::ComboBox::from_id_salt("ground_terrain")
                    .selected_text(terrain[(*rigidness).clamp(1, 3) as usize - 1])
                    .show_ui(ui, |ui| {
                        for value in [3, 2, 1] {
                            ui.selectable_value(rigidness, value, terrain[value as usize - 1]);
                        }
                    })
                    .response
                    .on_hover_text(help);
                ui.label(params[0].unit);
                ui.end_row();
                row(
                    ui,
                    1,
                    egui::DragValue::new(cell).range(0.05..=5.0).speed(0.01),
                );
                row(
                    ui,
                    2,
                    egui::DragValue::new(max_distance)
                        .range(0.01..=2.0)
                        .speed(0.01),
                );
            }
            FilterSpec::HeightAboveGround { low, high, .. } => {
                row(
                    ui,
                    0,
                    egui::DragValue::new(low).range(HAG_RANGE).speed(0.05),
                );
                row(
                    ui,
                    1,
                    egui::DragValue::new(high).range(HAG_RANGE).speed(0.05),
                );
            }
            FilterSpec::Vegetation {
                low,
                high,
                scatter_over,
                planarity_under,
                ..
            } => {
                let help = params[0].help;
                ui.label("Band").on_hover_text(help);
                let current = BANDS
                    .iter()
                    .find(|b| (b.1, b.2) == (*low, *high))
                    .map_or("Custom", |b| b.0);
                egui::ComboBox::from_id_salt("vegetation_band")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for (name, from, to) in BANDS {
                            if ui.selectable_label(current == name, name).clicked() {
                                (*low, *high) = (from, to);
                            }
                        }
                    })
                    .response
                    .on_hover_text(help);
                ui.end_row();
                ui.label("HAG").on_hover_text(help);
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(low).range(HAG_RANGE).speed(0.05));
                    ui.label("to");
                    ui.add(
                        egui::DragValue::new(high)
                            .range(HAG_RANGE)
                            .speed(0.05)
                            .custom_formatter(|v, _| {
                                if v >= 1000.0 {
                                    "∞".to_owned()
                                } else {
                                    format!("{v:.2}")
                                }
                            })
                            .custom_parser(|s| {
                                if s.trim() == "∞" {
                                    Some(1000.0)
                                } else {
                                    s.trim().parse().ok()
                                }
                            }),
                    );
                    ui.label("m");
                });
                ui.end_row();
                row(
                    ui,
                    2,
                    egui::DragValue::new(scatter_over)
                        .range(0.0..=1.0)
                        .speed(0.01),
                );
                row(
                    ui,
                    3,
                    egui::DragValue::new(planarity_under)
                        .range(0.0..=1.0)
                        .speed(0.01),
                );
            }
            FilterSpec::Overlap { voxel, .. } => row(ui, 0, length(voxel)),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::tests::app_harness;
    use eframe::egui;
    use egui_kittest::kittest::{NodeT, Queryable};

    #[test]
    fn filter_dialog_footer() {
        let mut harness = app_harness();
        harness.state_mut().filter_dialog.open(0);
        harness.run();
        harness.get_by_label("Result becomes a pending selection");
        assert!(harness
            .get_by_label("Find outliers")
            .accesskit_node()
            .is_disabled());
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().filter_dialog.kind, None);
    }

    #[test]
    fn ground_dialog_shows_terrain_and_find_ground() {
        let mut harness = app_harness();
        let _dir = super::super::ground_job::tests::app_with_cloud(&mut harness);
        harness.state_mut().filter_dialog.open(3);
        harness.run();
        harness.get_by_value("Gentle slope");
        for label in ["Terrain", "Cloth cell", "Max distance", "Find ground"] {
            harness.get_by_label(label);
        }
    }

    #[test]
    fn ground_dialog_offers_report_with_a_model() {
        let mut harness = app_harness();
        harness.state_mut().filter_dialog.open(3);
        harness.run();
        assert!(harness.query_by_label("Export report…").is_none());
        harness.state_mut().scene.ground = Some(crate::ground::tests::model());
        harness.run();
        harness.get_by_label("Export report…");
    }

    #[test]
    fn footer_note_clears_the_report_button() {
        let mut harness = app_harness();
        harness.state_mut().filter_dialog.open(3);
        harness.state_mut().scene.ground = Some(crate::ground::tests::model());
        harness.run();
        let note = harness.get_by_label("Result becomes a pending selection");
        let report = harness.get_by_label("Export report…");
        assert!(!note.rect().intersects(report.rect()));
    }

    /// A ground model on the harness's cloud with a flat raster at z 0.
    fn ground_model(
        harness: &mut egui_kittest::Harness<'static, super::CirrusApp>,
        dir: &std::path::Path,
        written: bool,
    ) {
        use cirrus_core::ground::Terrain;
        let terrain = Terrain {
            origin: [0.0, 0.0],
            cell: 1.0,
            cols: 25,
            rows: 25,
            z: vec![0.0; 625],
        };
        let path = dir.join("g.raster");
        if written {
            terrain.write(&path).unwrap();
        }
        let app = harness.state_mut();
        let mut model = crate::ground::tests::model();
        static NEXT: std::sync::atomic::AtomicI64 =
            std::sync::atomic::AtomicI64::new(1_800_000_000);
        model.created = NEXT.fetch_add(10, std::sync::atomic::Ordering::Relaxed);
        model.file_to_world = crate::ground::file_to_world(&app.scene.clouds[0]);
        model.path = path.to_string_lossy().into_owned();
        app.scene.ground = Some(model);
        app.sync_terrain();
    }

    #[test]
    fn hag_and_vegetation_need_a_ground_model() {
        use crate::commands::Command;
        let mut harness = app_harness();
        let dir = super::super::ground_job::tests::app_with_cloud(&mut harness);
        for kind in [4, 5] {
            assert_eq!(
                harness.state().command_state(Command::Filter(kind)),
                Err("Run Ground first")
            );
        }
        ground_model(&mut harness, dir.path(), true);
        assert_eq!(harness.state().command_state(Command::Filter(4)), Ok(()));
        // The raster file is missing: nothing registered, still disabled.
        std::fs::remove_file(dir.path().join("g.raster")).unwrap();
        harness.state_mut().scene.ground.as_mut().unwrap().created += 1;
        harness.state_mut().sync_terrain();
        assert_eq!(
            harness.state().command_state(Command::Filter(5)),
            Err("Run Ground first")
        );
    }

    #[test]
    fn singular_ground_transform_refuses_hag() {
        let mut harness = app_harness();
        let dir = super::super::ground_job::tests::app_with_cloud(&mut harness);
        ground_model(&mut harness, dir.path(), true);
        harness.state_mut().filter_dialog.open(4);
        harness.run();
        assert!(!harness
            .get_by_label("Find points")
            .accesskit_node()
            .is_disabled());
        harness
            .state_mut()
            .scene
            .ground
            .as_mut()
            .unwrap()
            .file_to_world = [[0.0; 4]; 4];
        harness.run();
        assert!(harness
            .get_by_label("Find points")
            .accesskit_node()
            .is_disabled());
    }

    #[test]
    fn terrain_is_registered_on_open() {
        let mut harness = app_harness();
        let dir = super::super::ground_job::tests::app_with_cloud(&mut harness);
        ground_model(&mut harness, dir.path(), true);
        let id = harness.state().scene.ground.as_ref().unwrap().created;
        assert!(cirrus_core::ground::terrain(id).is_some());
        harness.state_mut().scene.ground = None;
        harness.state_mut().sync_terrain();
        assert!(cirrus_core::ground::terrain(id).is_none());
    }

    #[test]
    fn vegetation_dialog_bands_set_the_range() {
        let mut harness = app_harness();
        let dir = super::super::ground_job::tests::app_with_cloud(&mut harness);
        ground_model(&mut harness, dir.path(), true);
        harness.state_mut().filter_dialog.open(5);
        harness.run();
        for (from, band, range) in [("All", "Low", (0.2, 0.5)), ("Low", "High", (2.0, 1000.0))] {
            harness.get_by_value(from).click();
            harness.run();
            harness.get_by_label(band).click();
            harness.run();
            match harness.state().filter_dialog.spec {
                Some(cirrus_core::edits::FilterSpec::Vegetation { low, high, .. }) => {
                    assert_eq!((low, high), range)
                }
                _ => panic!("no vegetation spec"),
            }
        }
        harness.get_by_value("∞");
    }

    #[test]
    fn stale_model_warns() {
        let mut harness = app_harness();
        let dir = super::super::ground_job::tests::app_with_cloud(&mut harness);
        ground_model(&mut harness, dir.path(), true);
        harness.state_mut().filter_dialog.open(4);
        harness.run();
        assert!(harness
            .query_by_label_contains("older than cloud")
            .is_none());
        harness
            .state_mut()
            .scene
            .ground
            .as_mut()
            .unwrap()
            .file_to_world[3][0] += 1.0;
        harness.run();
        harness.get_by_label("Ground model is older than cloud Scan 1; run Ground again");
    }

    #[test]
    fn vegetation_run_suggests_its_class() {
        let mut harness = app_harness();
        let dir = super::super::ground_job::tests::app_with_cloud(&mut harness);
        ground_model(&mut harness, dir.path(), true);
        harness.state_mut().filter_dialog.open(5);
        harness.run();
        harness.get_by_label("Find vegetation").click();
        // The edit job's worker keeps requesting repaints; run() would exceed max_steps.
        harness.run_steps(5);
        assert_eq!(harness.state().edit_tool.last_class, Some(5));
        let classes = &harness.state().scene.classes;
        let high = classes.entries().find(|entry| entry.index == 5);
        assert_eq!(
            high.map(|e| e.name.as_str()),
            Some(crate::classes::las_class_name(5).as_str())
        );
    }
}
