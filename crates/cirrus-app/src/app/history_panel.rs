//! The Inspector's History section, the cloud matrix dialog and the history
//! CSV export.

use std::path::Path;

use cirrus_render::{CloudKey, Transform};
use eframe::egui;
use egui_phosphor::regular as icons;
use glam::DMat4;

use super::dialogs::dialog_title;
use super::{CirrusApp, DialogKind};
use crate::registration::{mm, utc_date_time};
use crate::theme;
use crate::transform_steps::{
    change, cloud_matrix, matrix_text, parse_matrix, steps_csv, StepSource,
};

/// The open matrix dialog: 16 text cells, row-major.
pub(super) struct MatrixDialog {
    pub cloud: u64,
    pub cells: [String; 16],
    pub on_top: bool,
    pub error: Option<String>,
}

impl MatrixDialog {
    fn new(cloud: u64, matrix: DMat4) -> Self {
        Self {
            cloud,
            cells: cells(matrix),
            on_top: false,
            error: None,
        }
    }

    fn parse(&self) -> Result<DMat4, String> {
        parse_matrix(&self.cells.join(" "))
    }
}

fn cells(matrix: DMat4) -> [String; 16] {
    std::array::from_fn(|i| format!("{}", matrix.col(i % 4)[i / 4]))
}

enum Act {
    Select(usize),
    Copy(DMat4),
    Revert(usize),
    Inverse(usize),
    Matrix,
    Export,
}

impl CirrusApp {
    /// One row per history step, the selected step's matrix and its actions.
    pub(super) fn history_section(&mut self, ui: &mut egui::Ui, key: CloudKey) {
        let Some(cloud) = self.scene.clouds.iter().find(|c| c.key == key) else {
            return;
        };
        let (id, name, offset) = (
            cloud.persistent_cloud_id,
            cloud.name.clone(),
            cloud.metadata.offset,
        );
        let steps = self.scene.steps(id);
        let count = steps.len();
        let rows: Vec<String> = steps
            .iter()
            .enumerate()
            .map(|(i, step)| {
                let mut row = format!(
                    "{}  {} · {}",
                    i + 1,
                    step.source.label(),
                    utc_date_time(step.created)
                );
                if let Some(rms) = step.rms {
                    row += &format!(" · RMS {} mm", mm(rms));
                }
                row
            })
            .collect();
        let selected = self
            .history_row
            .filter(|&(cloud, index)| cloud == id && index < count)
            .map(|(_, index)| index);
        let matrix = selected.map(|i| cloud_matrix(&Transform::from(&steps[i].transform), offset));
        let mut act = None;
        egui::CollapsingHeader::new("History")
            .default_open(false)
            .show(ui, |ui| {
                if rows.is_empty() {
                    ui.label(egui::RichText::new("No transform changes yet").color(theme::INK_3));
                }
                for (i, row) in rows.iter().enumerate() {
                    let colour = if i + 1 == count {
                        theme::INK
                    } else {
                        theme::INK_2
                    };
                    let text = theme::mono(row, theme::CHROME_TEXT).color(colour);
                    if ui.selectable_label(selected == Some(i), text).clicked() {
                        act = Some(Act::Select(i));
                    }
                }
                if let (Some(index), Some(matrix)) = (selected, matrix) {
                    egui::Grid::new("history_matrix").show(ui, |ui| {
                        for row in 0..4 {
                            for col in 0..4 {
                                let places = if col == 3 { 3 } else { 6 };
                                let text = format!("{:.*}", places, matrix.col(col)[row]);
                                ui.label(theme::mono(text, theme::CHROME_TEXT));
                            }
                            ui.end_row();
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Copy").clicked() {
                            act = Some(Act::Copy(matrix));
                        }
                        let current = index + 1 == count;
                        let revert = ui
                            .add_enabled(!current, egui::Button::new("Revert to here"))
                            .on_disabled_hover_text("This is the current step");
                        let revert = revert.on_hover_text(format!(
                            "Moves {name} back to this step and drops the later steps. Ctrl Z restores them."
                        ));
                        if revert.clicked() {
                            act = Some(Act::Revert(index));
                        }
                        let unmoved = change(&steps, index, offset).abs_diff_eq(DMat4::IDENTITY, 1e-12);
                        if ui
                            .add_enabled(!unmoved, egui::Button::new("Apply inverse"))
                            .on_disabled_hover_text("This step changed nothing, so it has no inverse to apply.")
                            .on_hover_text("Applies the inverse of this step's change on top of the current matrix, as a new step.")
                            .clicked()
                        {
                            act = Some(Act::Inverse(index));
                        }
                    });
                }
                ui.horizontal(|ui| {
                    if ui.button("Matrix…").clicked() {
                        act = Some(Act::Matrix);
                    }
                    if ui.button("Export CSV…").clicked() {
                        act = Some(Act::Export);
                    }
                });
            });
        let Some(act) = act else {
            return;
        };
        match act {
            Act::Select(i) => self.history_row = Some((id, i)),
            Act::Copy(matrix) => {
                ui.ctx().copy_text(matrix_text(matrix));
                self.edit_tool.message = Some("Matrix copied".to_owned());
            }
            Act::Revert(i) => match self.scene.revert_transform(key, i) {
                Ok(true) => {
                    self.edit_tool.message = Some(format!(
                        "Reverted {name} to step {}. Ctrl Z undoes it.",
                        i + 1
                    ));
                }
                Ok(false) => {}
                Err(error) => self.transient_error = Some(error),
            },
            Act::Inverse(i) => {
                if let Err(error) = self.apply_inverse(key, i) {
                    self.transient_error = Some(error);
                }
            }
            Act::Matrix => {
                if let Ok(matrix) = self.current_matrix(key) {
                    self.matrix = Some(MatrixDialog::new(id, matrix));
                }
            }
            Act::Export => self.start_picker(ui.ctx(), DialogKind::TransformHistory { cloud: id }),
        }
    }

    /// The cloud's current matrix and the facts `set_matrix` needs.
    fn current_matrix(&self, key: CloudKey) -> Result<DMat4, String> {
        let cloud = self
            .scene
            .clouds
            .iter()
            .find(|c| c.key == key)
            .ok_or("That cloud is closed.")?;
        Ok(cloud_matrix(&cloud.view.transform, cloud.metadata.offset))
    }

    /// Gives the cloud `matrix`, keeping its pivot, as a history step.
    fn set_matrix(
        &mut self,
        key: CloudKey,
        matrix: DMat4,
        source: StepSource,
    ) -> Result<(), String> {
        let cloud = self
            .scene
            .clouds
            .iter()
            .find(|c| c.key == key)
            .ok_or("That cloud is closed.")?;
        let transform = crate::transform_steps::transform_for(
            matrix,
            cloud.view.transform.pivot,
            cloud.metadata.offset,
        )?;
        self.scene.set_transform_as(key, transform, source, None)
    }

    /// Applies the inverse of step `index`'s change on top of the current
    /// matrix as a new step.
    pub(super) fn apply_inverse(&mut self, key: CloudKey, index: usize) -> Result<(), String> {
        let cloud = self
            .scene
            .clouds
            .iter()
            .find(|c| c.key == key)
            .ok_or("That cloud is closed.")?;
        let offset = cloud.metadata.offset;
        let delta = change(&self.scene.steps(cloud.persistent_cloud_id), index, offset);
        let matrix = delta.inverse() * self.current_matrix(key)?;
        self.set_matrix(key, matrix, StepSource::Inverse(index as u32 + 1))
    }

    /// Applies the dialog's matrix; the dialog closes, or shows the refusal.
    pub(super) fn apply_matrix(&mut self) -> Result<(), String> {
        let dialog = self.matrix.as_ref().ok_or("No matrix dialog is open.")?;
        let (id, on_top, parsed) = (dialog.cloud, dialog.on_top, dialog.parse());
        let result = (|| {
            let cloud = self
                .scene
                .clouds
                .iter()
                .find(|c| c.persistent_cloud_id == id)
                .ok_or("That cloud is closed.")?;
            let (key, name) = (cloud.key, cloud.name.clone());
            let mut matrix = parsed?;
            if on_top {
                matrix *= self.current_matrix(key)?;
            }
            self.set_matrix(key, matrix, StepSource::Matrix)?;
            Ok::<_, String>(name)
        })();
        match result {
            Ok(name) => {
                self.matrix = None;
                self.edit_tool.message =
                    Some(format!("Applied the matrix to {name}. Ctrl Z undoes it."));
                Ok(())
            }
            Err(error) => {
                if let Some(dialog) = &mut self.matrix {
                    dialog.error = Some(error.clone());
                }
                Err(error)
            }
        }
    }

    /// The non-modal "Cloud matrix" window; closes when its cloud is gone.
    pub(super) fn matrix_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.matrix.take() else {
            return;
        };
        let Some(name) = self
            .scene
            .clouds
            .iter()
            .find(|c| c.persistent_cloud_id == dialog.cloud)
            .map(|c| c.name.clone())
        else {
            return;
        };
        // Esc closes the window unless it only ends a text edit or a popup.
        let mut close = !self.modal_open()
            && !ctx.wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let (mut apply, mut invert, mut copy) = (false, false, false);
        egui::Window::new("Cloud matrix")
            .id(egui::Id::new("matrix_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                dialog_title(ui, icons::GRID_FOUR, "Cloud matrix");
                ui.label(
                    egui::RichText::new(format!(
                        "{name}: source coordinates to scene coordinates"
                    ))
                    .color(theme::INK_3),
                );
                ui.label("Type values or paste a 4×4 matrix into any cell.");
                let (mut edited, mut focused) = (false, false);
                egui::Grid::new("matrix_cells").show(ui, |ui| {
                    for (i, cell) in dialog.cells.iter_mut().enumerate() {
                        let edit = egui::TextEdit::singleline(cell)
                            .font(egui::FontId::monospace(theme::CHROME_TEXT));
                        let response = ui.add_sized([96.0, 22.0], edit);
                        edited |= response.changed();
                        focused |= response.has_focus();
                        if i % 4 == 3 {
                            ui.end_row();
                        }
                    }
                });
                if edited {
                    dialog.error = None;
                }
                // A whole matrix pasted into a cell fills the grid, whatever
                // the cell held before; a paste elsewhere is not ours.
                let pasted = ui.input(|input| {
                    input.events.iter().find_map(|event| match event {
                        egui::Event::Paste(text) => parse_matrix(text).ok(),
                        _ => None,
                    })
                });
                if let Some(matrix) = pasted.filter(|_| focused) {
                    dialog.cells = cells(matrix);
                }
                ui.checkbox(&mut dialog.on_top, "Apply on top of the current matrix")
                    .on_hover_text("As CloudCompare's Apply transformation: the new matrix is this one times the current one.");
                if let Some(error) = &dialog.error {
                    ui.label(egui::RichText::new(error).color(theme::WARNING));
                }
                ui.add_space(theme::DIALOG_PADDING.into());
                ui.horizontal(|ui| {
                    invert = ui.button("Invert").clicked();
                    copy = ui.button("Copy").clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        apply = ui.button("Apply").clicked();
                        close |= ui.button("Cancel").clicked();
                    });
                });
            });
        if close {
            return;
        }
        if invert || copy {
            match dialog.parse() {
                Ok(matrix) if invert => dialog.cells = cells(matrix.inverse()),
                Ok(matrix) => {
                    ctx.copy_text(matrix_text(matrix));
                    self.edit_tool.message = Some("Matrix copied".to_owned());
                }
                Err(error) => dialog.error = Some(error),
            }
        }
        self.matrix = Some(dialog);
        if apply {
            let _ = self.apply_matrix();
        }
    }

    /// Writes the cloud's history as CSV and reports it.
    pub(super) fn save_transform_history(&mut self, cloud: u64, path: &Path) {
        let Some(csv) = self
            .scene
            .clouds
            .iter()
            .find(|c| c.persistent_cloud_id == cloud)
            .map(|c| steps_csv(&self.scene.steps(cloud), c.metadata.offset))
        else {
            self.edit_tool.message = Some("History not saved: that cloud is closed.".to_owned());
            return;
        };
        self.edit_tool.message = Some(match std::fs::write(path, csv) {
            Ok(()) => format!("Saved {}", path.display()),
            Err(error) => format!("History not saved: {error}"),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::two_cloud_scene;
    use egui_kittest::kittest::{NodeT, Queryable};
    use egui_kittest::Harness;
    use glam::DVec3;

    fn harness() -> Harness<'static, CirrusApp> {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        app.scene.selected_clouds = vec![app.scene.clouds[1].key];
        harness.run();
        harness
    }

    fn key(harness: &Harness<'static, CirrusApp>) -> CloudKey {
        harness.state().scene.clouds[1].key
    }

    fn translate(harness: &mut Harness<'static, CirrusApp>, v: DVec3, source: StepSource) {
        let key = key(harness);
        let scene = &mut harness.state_mut().scene;
        let mut transform = scene.clouds[1].view.transform;
        transform.translation = v;
        scene
            .set_transform_as(key, transform, source, None)
            .unwrap();
        harness.run();
    }

    fn translation(harness: &Harness<'static, CirrusApp>) -> DVec3 {
        harness.state().scene.clouds[1].view.transform.translation
    }

    fn open_history(harness: &mut Harness<'static, CirrusApp>) {
        harness.get_by_label("History").click();
        harness.run();
    }

    fn sources(harness: &Harness<'static, CirrusApp>) -> Vec<StepSource> {
        harness
            .state()
            .scene
            .steps(2)
            .iter()
            .map(|s| s.source)
            .collect()
    }

    #[test]
    fn history_lists_steps_and_reverts() {
        let mut harness = harness();
        translate(&mut harness, DVec3::X, StepSource::Transform);
        let key = key(&harness);
        let scene = &mut harness.state_mut().scene;
        let mut transform = scene.clouds[1].view.transform;
        transform.translation = DVec3::new(1.0, 2.0, 0.0);
        scene
            .set_transform_as(key, transform, StepSource::Pairs, Some(0.0041))
            .unwrap();
        harness.run();
        open_history(&mut harness);
        for label in [
            "1  Start · ",
            "2  Transform · ",
            "3  Pairs · ",
            " · RMS 4.1 mm",
        ] {
            harness.get_by_label_contains(label);
        }
        harness.get_by_label_contains("2  Transform · ").click();
        harness.run();
        harness.get_all_by_label("1.000").next().unwrap();
        harness.get_by_label("Revert to here").click();
        harness.run();
        assert!((translation(&harness) - DVec3::X).abs().max_element() < 1e-9);
        assert_eq!(harness.state().scene.steps(2).len(), 2);
        assert_eq!(
            harness.state().edit_tool.message.as_deref(),
            Some("Reverted cloud 2 to step 2. Ctrl Z undoes it.")
        );
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        harness.run();
        assert_eq!(harness.state().scene.steps(2).len(), 3);
        harness.get_by_label_contains("3  Pairs · ").click();
        harness.run();
        assert!(harness
            .get_by_label("Revert to here")
            .accesskit_node()
            .is_disabled());
    }

    #[test]
    fn apply_inverse_adds_a_step() {
        let mut harness = harness();
        translate(&mut harness, DVec3::X, StepSource::Transform);
        translate(
            &mut harness,
            DVec3::new(1.0, 2.0, 0.0),
            StepSource::Transform,
        );
        open_history(&mut harness);
        harness.get_by_label_contains("2  Transform · ").click();
        harness.run();
        harness.get_by_label("Apply inverse").click();
        harness.run();
        assert!(
            (translation(&harness) - DVec3::new(0.0, 2.0, 0.0))
                .abs()
                .max_element()
                < 1e-9
        );
        assert_eq!(sources(&harness).last(), Some(&StepSource::Inverse(2)));
        harness.get_by_label_contains("4  Inverse of 2");
    }

    #[test]
    fn matrix_dialog_pastes_applies_and_refuses() {
        let mut harness = harness();
        open_history(&mut harness);
        harness.get_by_label("Matrix…").click();
        harness.run();
        let cell = |harness: &Harness<'static, CirrusApp>, i: usize| {
            harness.state().matrix.as_ref().unwrap().cells[i].clone()
        };
        assert_eq!(cell(&harness, 0), "1");
        assert!(harness.state().scene.steps(2).is_empty());
        // A paste with no cell focused is ignored.
        harness.event(egui::Event::Paste(
            "1 0 0 5\n0 1 0 5\n0 0 1 5\n0 0 0 1\n".into(),
        ));
        harness.run();
        assert_eq!(cell(&harness, 3), "0");
        harness
            .get_all_by_role(egui::accesskit::Role::TextInput)
            .next()
            .unwrap()
            .click();
        harness.run();
        harness.event(egui::Event::Paste(
            "1 0 0 10\n0 1 0 20\n0 0 1 30\n0 0 0 1\n".into(),
        ));
        harness.run();
        assert_eq!(cell(&harness, 0), "1");
        assert_eq!(cell(&harness, 3), "10");
        harness.get_by_label("Apply").click();
        harness.run();
        let m = cloud_matrix(&harness.state().scene.clouds[1].view.transform, [1.0; 3]);
        assert!(
            (m.w_axis.truncate() - DVec3::new(10.0, 20.0, 30.0))
                .abs()
                .max_element()
                < 1e-6
        );
        assert_eq!(sources(&harness).last(), Some(&StepSource::Matrix));
        assert!(harness.state().matrix.is_none());

        harness.get_by_label("Matrix…").click();
        harness.run();
        harness.state_mut().matrix.as_mut().unwrap().cells[1] = "0.2".into();
        harness.run();
        harness.get_by_label("Apply").click();
        harness.run();
        harness.get_by_label(
            "The matrix must be a rotation with one uniform scale (no shear, no mirror).",
        );
        assert_eq!(sources(&harness).last(), Some(&StepSource::Matrix));
        assert_eq!(harness.state().scene.steps(2).len(), 2);

        harness.state_mut().matrix.as_mut().unwrap().cells =
            cells(DMat4::from_translation(DVec3::X));
        harness.state_mut().matrix.as_mut().unwrap().on_top = true;
        harness.run();
        harness.get_by_label("Apply").click();
        harness.run();
        let m = cloud_matrix(&harness.state().scene.clouds[1].view.transform, [1.0; 3]);
        assert!(
            (m.w_axis.truncate() - DVec3::new(11.0, 20.0, 30.0))
                .abs()
                .max_element()
                < 1e-6
        );
    }

    #[test]
    fn export_writes_the_history_csv() {
        let mut harness = harness();
        translate(&mut harness, DVec3::X, StepSource::Transform);
        let path = std::env::temp_dir().join("cirrus-history-test.csv");
        harness.state_mut().save_transform_history(2, &path);
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(text.starts_with("step,source,created_utc,rms_m,m00,"));
        assert_eq!(text.lines().count(), 3);
        assert!(harness
            .state()
            .edit_tool
            .message
            .as_deref()
            .unwrap()
            .starts_with("Saved "));
    }

    fn snapshot_options() -> egui_kittest::SnapshotOptions {
        egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300)
    }

    #[test]
    #[ignore]
    fn snapshot_history_section() {
        let mut harness = harness();
        translate(&mut harness, DVec3::X, StepSource::Transform);
        translate(
            &mut harness,
            DVec3::new(1.0, 2.0, 0.0),
            StepSource::Transform,
        );
        for step in &mut harness.state_mut().scene.transform_steps {
            step.created = 0;
        }
        open_history(&mut harness);
        harness.get_by_label_contains("2  Transform · ").click();
        harness.run();
        harness.snapshot_options("history_section", &snapshot_options());
    }

    #[test]
    #[ignore]
    fn snapshot_matrix_dialog() {
        let mut harness = harness();
        open_history(&mut harness);
        harness.get_by_label("Matrix…").click();
        harness.run();
        harness.snapshot_options("matrix_dialog", &snapshot_options());
    }
}
