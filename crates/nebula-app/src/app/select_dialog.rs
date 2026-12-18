//! The Select window of the Lasso and Plane tools: one session that switches
//! shape and mode, lists the steps so far and finishes the selection.

use eframe::egui;
use egui_phosphor::regular as icons;
use nebula_core::edits::{LayerKind, SelectOp};

use super::dialogs::dialog_title;
use super::{NebulaApp, SelectMode, Tool};
use crate::commands::Command;
use crate::theme;

/// "Add lasso", "Subtract plane", "Invert": one line per selection step.
fn step_label(op: &SelectOp) -> String {
    let shape = |kind: &LayerKind| match kind {
        LayerKind::Lasso(_) => "lasso",
        LayerKind::Plane(_) => "plane",
        LayerKind::Filter(_) => "filter",
        LayerKind::Class(_) => "class",
    };
    match op {
        SelectOp::Add(kind) => format!("Add {}", shape(kind)),
        SelectOp::Subtract(kind) => format!("Subtract {}", shape(kind)),
        SelectOp::Invert => "Invert".to_owned(),
    }
}

impl NebulaApp {
    /// The non-modal "Select" window, open while the Lasso or Plane tool is.
    pub(super) fn select_dialog(&mut self, ctx: &egui::Context) {
        if !matches!(self.tool, Tool::Lasso | Tool::Plane) {
            return;
        }
        let name = self.scene.selected().map(|cloud| cloud.name.clone());
        let steps: Vec<String> = self
            .scene
            .selection
            .and_then(|id| self.scene.edits.spec(id))
            .map(|(_, spec)| spec.ops.iter().map(step_label).collect())
            .unwrap_or_default();
        let (undo_state, invert_state) = (
            self.command_state(Command::Undo),
            self.command_state(Command::InvertSelection),
        );
        let mut tool = self.tool;
        let (mut undo, mut invert) = (false, false);
        let mut window = egui::Window::new("Select");
        // Headless runs have no viewport rect yet.
        if self.viewport_rect.is_finite() {
            window = window.default_pos(self.viewport_rect.right_top() + egui::vec2(-12.0, 12.0));
        }
        window
            .id(egui::Id::new("select_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::RIGHT_TOP)
            .show(ctx, |ui| {
                dialog_title(ui, icons::LASSO, "Select");
                let Some(name) = name else {
                    ui.label(egui::RichText::new("Select one cloud to edit.").color(theme::INK_3));
                    return;
                };
                ui.label(
                    egui::RichText::new(format!(
                        "{name}. Combine shapes, then delete or assign the points."
                    ))
                    .color(theme::INK_3),
                );
                egui::Grid::new("select_options")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label("Shape");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut tool, Tool::Lasso, "Lasso");
                            ui.selectable_value(&mut tool, Tool::Plane, "Plane");
                        });
                        ui.end_row();
                        ui.label("Mode");
                        ui.horizontal(|ui| {
                            for (mode, label) in [
                                (SelectMode::Replace, "Replace"),
                                (SelectMode::Add, "Add (Shift)"),
                                (SelectMode::Subtract, "Subtract (Alt)"),
                            ] {
                                ui.selectable_value(&mut self.edit_tool.select_mode, mode, label);
                            }
                        });
                        ui.end_row();
                    });
                if !steps.is_empty() {
                    ui.add_space(theme::DIALOG_PADDING.into());
                    ui.label(theme::label_caps("Steps"));
                    for (index, step) in steps.iter().enumerate() {
                        ui.label(format!("{}  {step}", index + 1));
                    }
                }
                ui.horizontal(|ui| {
                    undo = ui
                        .add_enabled(undo_state.is_ok(), egui::Button::new("Undo"))
                        .on_hover_text(format!(
                            "Undo the last step  {}",
                            Command::Undo.shortcut_text().unwrap_or_default()
                        ))
                        .clicked();
                    invert = ui
                        .add_enabled(
                            invert_state.is_ok(),
                            egui::Button::new(format!("{} Invert", icons::SELECTION_INVERSE)),
                        )
                        .on_hover_text(format!(
                            "Invert  {}",
                            Command::InvertSelection.shortcut_text().unwrap_or_default()
                        ))
                        .on_disabled_hover_text(invert_state.err().unwrap_or_default())
                        .clicked();
                });
                if self.scene.selection.is_some() {
                    ui.separator();
                    self.selection_actions(ui);
                }
            });
        if tool != self.tool {
            self.set_tool(tool);
        }
        if undo {
            self.run_command(ctx, Command::Undo);
        } else if invert {
            self.run_command(ctx, Command::InvertSelection);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::tests::app_harness;
    use crate::app::{SelectMode, Tool};
    use egui_kittest::kittest::Queryable;

    #[test]
    fn select_window_switches_the_shape_and_keeps_the_mode() {
        let mut harness = app_harness();
        {
            let app = harness.state_mut();
            app.scene = crate::scene::tests::two_cloud_scene();
            app.scene.selected_clouds = vec![app.scene.clouds[0].key];
            app.set_tool(Tool::Lasso);
        }
        harness.run();
        harness.get_by_label("Subtract (Alt)").click();
        harness.run();
        harness.get_by_label("Plane").click();
        harness.run();
        let app = harness.state();
        assert_eq!(app.tool, Tool::Plane);
        assert_eq!(app.edit_tool.select_mode, SelectMode::Subtract);
    }

    #[test]
    fn a_plane_in_subtract_mode_subtracts_with_its_own_thickness() {
        use glam::DVec3;
        use nebula_core::edits::{LayerKind, SelectOp};
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.selected_clouds = vec![app.scene.clouds[0].key];
        app.set_tool(Tool::Plane);
        app.edit_tool.tolerance = 0.5;
        app.edit_tool.picks = vec![DVec3::ZERO, DVec3::X, DVec3::Y];
        app.apply_plane();
        app.edit_tool.select_mode = SelectMode::Subtract;
        app.edit_tool.tolerance = 0.1;
        app.edit_tool.picks = vec![DVec3::ZERO, DVec3::X, DVec3::Z];
        app.apply_plane();
        let id = app.scene.selection.unwrap();
        let (_, spec) = app.scene.edits.spec(id).unwrap();
        match &spec.ops[..] {
            [SelectOp::Add(LayerKind::Plane(first)), SelectOp::Subtract(LayerKind::Plane(second))] =>
            {
                assert!((first.tolerance - 0.5).abs() < 1e-12);
                assert!((second.tolerance - 0.1).abs() < 1e-12);
            }
            ops => panic!("{ops:?}"),
        }
    }

    #[test]
    #[ignore]
    fn snapshot_select_dialog() {
        let mut harness = app_harness();
        {
            let app = harness.state_mut();
            app.scene = crate::scene::tests::two_cloud_scene();
            app.scene.selected_clouds = vec![app.scene.clouds[0].key];
            app.set_tool(Tool::Plane);
        }
        harness.run();
        harness.snapshot_options(
            "select_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }
}
