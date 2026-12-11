//! The Filters dialogs and Help → Filters: parameters, declared science, Run.

use cirrus_core::edits::{
    default_filter, filter_info, FilterInfo, FilterSpec, LayerKind, FILTERS, K_RANGE,
    MIN_NEIGHBOURS_RANGE, MIN_POINTS_RANGE, N_RANGE,
};
use eframe::egui;
use egui_phosphor::regular as icons;

use super::{op_for, CirrusApp, SelectMode};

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
            if dialog.cloud != key {
                dialog.cloud = key;
                dialog.spec = selected.map(|cloud| default_filter(kind, &cloud.metadata));
            }
            let edge = selected.map_or(1.0, |cloud| cloud.metadata.cube_edge());
            let mut open = true;
            let mut run = None;
            egui::Window::new(FILTERS[kind].name)
                .id(egui::Id::new("filter_dialog"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.set_max_width(380.0);
                    info_text(ui, FILTERS[kind]);
                    if let Some(spec) = &mut dialog.spec {
                        ui.separator();
                        parameter_rows(ui, spec, edge);
                    }
                    ui.separator();
                    let enabled = dialog.spec.is_some();
                    if !enabled {
                        ui.weak("Select a cloud to edit.");
                    }
                    let response = ui
                        .add_enabled(enabled, egui::Button::new(format!("{} Run", icons::PLAY)))
                        .on_hover_text("Shift adds to the selection, Alt subtracts")
                        .on_disabled_hover_text("Select a cloud to edit.");
                    if response.clicked() {
                        run = dialog
                            .spec
                            .clone()
                            .map(|spec| (spec, ui.input(|input| input.modifiers)));
                    }
                });
            if !open {
                dialog.kind = None;
            }
            if let Some((spec, modifiers)) = run {
                let (op, replace) = op_for(LayerKind::Filter(spec), modifiers, SelectMode::Replace);
                self.select(op, replace);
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
    ui.label(egui::RichText::new("References").strong());
    for citation in info.citations {
        ui.label(format!(
            "{}, \"{}\", {}, {}.",
            citation.authors, citation.title, citation.venue, citation.year
        ));
        ui.hyperlink(citation.link);
    }
}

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
        let mut row = |index: usize, widget: egui::DragValue<'_>| {
            let help = params[index].help;
            ui.label(params[index].name).on_hover_text(help);
            ui.add(widget).on_hover_text(help);
            ui.label(params[index].unit);
            ui.end_row();
        };
        match spec {
            FilterSpec::StatisticalOutlier { k, n } => {
                row(0, egui::DragValue::new(k).range(K_RANGE));
                row(1, egui::DragValue::new(n).range(N_RANGE).speed(0.05));
            }
            FilterSpec::RadiusOutlier {
                radius,
                min_neighbours,
            } => {
                row(0, length(radius));
                row(
                    1,
                    egui::DragValue::new(min_neighbours).range(MIN_NEIGHBOURS_RANGE),
                );
            }
            FilterSpec::SmallCluster { voxel, min_points } => {
                row(0, length(voxel));
                row(1, egui::DragValue::new(min_points).range(MIN_POINTS_RANGE));
            }
        }
    });
}
