//! The Render still progress modal and the picked-path hand-off.

use eframe::egui;

use super::dialogs::dialog_title;
use super::NebulaApp;
use crate::commands::Command;
use crate::theme;

impl NebulaApp {
    pub(super) fn render_dialog_ui(&mut self, ctx: &egui::Context) {
        let path = self
            .path_run
            .as_ref()
            .map(|run| (run.status(), run.fraction()));
        let still = self
            .render_job
            .as_ref()
            .map(|run| (run.status(), run.fraction()));
        if let Some((status, fraction)) = still.or(path.clone()) {
            let mut cancel = false;
            egui::Modal::new(egui::Id::new("render_progress"))
                .frame(theme::dialog_frame())
                .backdrop_color(theme::BACKDROP)
                .show(ctx, |ui| {
                    ui.set_max_width(theme::DIALOG_NARROW - 2.0 * f32::from(theme::DIALOG_PADDING));
                    dialog_title(
                        ui,
                        Command::RenderStill.icon().unwrap_or_default(),
                        if path.is_some() {
                            "Render path"
                        } else {
                            "Render still"
                        },
                    );
                    ui.label(status);
                    ui.add(egui::ProgressBar::new(fraction));
                    ui.add_space(theme::DIALOG_PADDING.into());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        cancel = ui.button("Cancel").clicked();
                    });
                });
            // Esc cancels; a stray backdrop click must not end a long render.
            if cancel || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.cancel_render();
                self.cancel_path();
            }
        }
    }

    /// The path the save picker returned: renders with the panel's look and settings.
    pub(super) fn render_picked(&mut self, path: std::path::PathBuf) {
        // Both draw through the one engine; a still would take the export's tile target.
        if self.ortho_run.is_some() {
            self.transient_error = Some("An orthophoto export is running".to_owned());
            return;
        }
        let budget = self.performance.tier().max_budget(self.performance.memory);
        let look = self.look.resolve(&self.auto_inputs());
        let settings = self
            .render_still
            .still(budget, self.performance.tier().shadow_map());
        let camera = super::preview::frame_camera(&self.scene.camera, self.viewport, settings.size);
        self.start_render(path, camera, look, settings, false);
    }
}
