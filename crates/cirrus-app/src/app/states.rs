//! Welcome and first-conversion cards over an empty viewport (design-system section 11).

use eframe::egui;
use egui_phosphor::regular as icons;

use super::panels::{icon_button, lockup, progress_bar};
use super::CirrusApp;
use crate::commands::Command;
use crate::theme;

/// Start and end (0 to 1) of the sliding segment of an indeterminate bar.
pub(super) fn indeterminate_span(time: f64) -> (f32, f32) {
    let start = (time / theme::INDETERMINATE_PERIOD).fract() as f32 * 0.7;
    (start, start + 0.3)
}

impl CirrusApp {
    /// The card centred in the viewport `area`: Welcome when nothing is open or
    /// loading, first-conversion progress while the first cloud builds its cache.
    pub(super) fn state_cards(&mut self, ctx: &egui::Context, area: egui::Rect) {
        if !self.scene.clouds.is_empty() {
            return;
        }
        let job = self.jobs.iter().next().map(|(id, status)| {
            (
                *id,
                status.name.clone(),
                status.fraction,
                status.message.clone(),
            )
        });
        let welcome = job.is_none()
            && self.unresolved_clouds.is_empty()
            && self.scene_load.is_none()
            && self.replacing.is_none();
        if job.is_none() && !welcome {
            return;
        }
        let mut cancel = None;
        let mut run = None;
        egui::Area::new(egui::Id::new("state_card"))
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(area.center())
            .movable(false)
            .show(ctx, |ui| {
                theme::popover_frame().show(ui, |ui| {
                    ui.set_width(theme::CARD_CONTENT_WIDTH);
                    match &job {
                        None => run = self.welcome_card(ui),
                        Some((id, name, fraction, message)) => {
                            if conversion_card(ui, name, *fraction, message) {
                                cancel = Some(*id);
                            }
                        }
                    }
                });
            });
        if let Some(job) = cancel {
            self.cancel_job(job);
        }
        if let Some(command) = run {
            self.run_command(ctx, command);
        }
    }

    fn welcome_card(&self, ui: &mut egui::Ui) -> Option<Command> {
        let mut run = None;
        ui.horizontal(|ui| lockup(ui, theme::ICON_EMPTY, true));
        ui.vertical_centered(|ui| {
            ui.heading("Drop scans here");
            ui.label(
                egui::RichText::new("LAS, LAZ, E57, PLY or a converted .octree folder")
                    .color(theme::INK_3),
            );
        });
        ui.columns(2, |columns| {
            for (column, command) in columns
                .iter_mut()
                .zip([Command::OpenCloud, Command::OpenScene])
            {
                let state = self.command_state(command);
                let button = egui::Button::new(command.label())
                    .min_size(egui::vec2(column.available_width(), 0.0));
                let response = column
                    .add_enabled(state.is_ok(), button)
                    .on_disabled_hover_text(state.err().unwrap_or_default());
                if response.clicked() {
                    run = Some(command);
                }
            }
        });
        run
    }
}

/// Progress for the first cloud's cache; true when Cancel was clicked.
fn conversion_card(ui: &mut egui::Ui, name: &str, fraction: Option<f32>, message: &str) -> bool {
    let mut cancel = false;
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("{name} · building cache"))
                        .size(theme::NAME_TEXT)
                        .family(egui::FontFamily::Name(theme::SEMIBOLD.into())),
                )
                .truncate(),
            );
        },
        |ui| cancel = icon_button(ui, true, icons::X, "Cancel opening").clicked(),
    );
    progress_bar(ui, fraction);
    ui.add(egui::Label::new(egui::RichText::new(message).small().color(theme::INK_3)).truncate());
    ui.label(
        egui::RichText::new("The cloud appears when its cache is ready.")
            .small()
            .color(theme::INK_3),
    );
    cancel
}

#[cfg(test)]
mod tests {
    use super::indeterminate_span;

    #[test]
    fn indeterminate_span_sweeps() {
        assert_eq!(indeterminate_span(0.0), (0.0, 0.3));
        let near =
            |(a, b): (f32, f32), (c, d): (f32, f32)| (a - c).abs() < 1e-6 && (b - d).abs() < 1e-6;
        assert!(near(indeterminate_span(0.6), (0.35, 0.65)));
        assert!(near(indeterminate_span(1.2), (0.0, 0.3)));
    }
}
