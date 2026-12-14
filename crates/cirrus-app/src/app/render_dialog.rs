//! The Render still dialog (design-system section 10) and its progress modal.

use std::time::Duration;

use cirrus_render::quality::{check_output_size, Look, LookMode, StillSettings};
use eframe::egui;

use super::dialogs::{dialog_title, modal, DialogChoice, Footer};
use super::{CirrusApp, DialogKind};
use crate::commands::Command;
use crate::theme;

const PRESETS: [[u32; 2]; 2] = [[1920, 1080], [3840, 2160]];

pub(super) struct RenderDialog {
    pub open: bool,
    pub size: [u32; 2],
    pub samples: u32,
    pub detail: u32,
    pub mode: LookMode,
    pub point_size: f32,
    pub transparent: bool,
    /// The size combo shows Custom.
    pub custom: bool,
}

impl Default for RenderDialog {
    fn default() -> Self {
        Self {
            open: false,
            size: PRESETS[0],
            samples: 64,
            detail: 2,
            mode: LookMode::Solid,
            point_size: 1.0,
            transparent: false,
            custom: false,
        }
    }
}

impl RenderDialog {
    pub fn settings(&self, point_budget: u64) -> StillSettings {
        StillSettings {
            size: self.size,
            samples: self.samples,
            detail: self.detail,
            point_budget,
            load_timeout: Duration::from_secs(120),
            transparent: self.transparent,
        }
    }

    pub fn look(&self, background: [f32; 3]) -> Look {
        Look {
            point_size: self.point_size,
            mode: self.mode,
            background,
            ..Look::default()
        }
    }
}

impl CirrusApp {
    pub(super) fn render_dialog_ui(&mut self, ctx: &egui::Context) {
        if let Some(run) = &self.render_job {
            let status = run.status();
            let fraction = run.fraction();
            let mut cancel = false;
            egui::Modal::new(egui::Id::new("render_progress"))
                .frame(theme::dialog_frame())
                .backdrop_color(theme::BACKDROP)
                .show(ctx, |ui| {
                    ui.set_max_width(theme::DIALOG_NARROW - 2.0 * f32::from(theme::DIALOG_PADDING));
                    dialog_title(
                        ui,
                        Command::RenderStill.icon().unwrap_or_default(),
                        "Render still",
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
            }
            return;
        }
        if !self.render_dialog.open {
            return;
        }
        let max = self.render_state.as_ref().map_or(u32::MAX, |state| {
            state.device.limits().max_texture_dimension_2d
        });
        let dialog = &mut self.render_dialog;
        let primary_state = check_output_size(dialog.size, max);
        let error = primary_state.clone().err().unwrap_or_default();
        let choice = modal(
            ctx,
            "render_still",
            theme::DIALOG_NARROW,
            Command::RenderStill.icon().unwrap_or_default(),
            "Render still",
            Footer {
                note: None,
                secondary: &[],
                cancel: true,
                primary: "Render…",
                primary_state: primary_state
                    .as_ref()
                    .map(|_| ())
                    .map_err(|_| error.as_str()),
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                ui.label(theme::label_caps("Size"));
                let name = match (
                    dialog.custom,
                    PRESETS.iter().position(|p| *p == dialog.size),
                ) {
                    (false, Some(i)) => format!("{} × {}", PRESETS[i][0], PRESETS[i][1]),
                    _ => "Custom".to_owned(),
                };
                egui::ComboBox::from_id_salt("render_size")
                    .selected_text(name)
                    .show_ui(ui, |ui| {
                        for preset in PRESETS {
                            let label = format!("{} × {}", preset[0], preset[1]);
                            if ui
                                .selectable_label(!dialog.custom && dialog.size == preset, label)
                                .clicked()
                            {
                                dialog.size = preset;
                                dialog.custom = false;
                            }
                        }
                        if ui.selectable_label(dialog.custom, "Custom").clicked() {
                            dialog.custom = true;
                        }
                    });
                if dialog.custom {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut dialog.size[0]).range(1..=u32::MAX));
                        ui.label("×");
                        ui.add(egui::DragValue::new(&mut dialog.size[1]).range(1..=u32::MAX));
                    });
                }
                ui.label(theme::label_caps("Quality"));
                ui.horizontal(|ui| {
                    ui.label("Samples");
                    ui.add(egui::DragValue::new(&mut dialog.samples).range(1..=1024));
                    ui.label("Detail");
                    ui.add(egui::DragValue::new(&mut dialog.detail).range(1..=4));
                });
                ui.label(theme::label_caps("Look"));
                ui.radio_value(&mut dialog.mode, LookMode::Solid, "Solid");
                ui.radio_value(&mut dialog.mode, LookMode::SeeThrough, "See-through");
                ui.horizontal(|ui| {
                    ui.label("Point size");
                    ui.add(
                        egui::DragValue::new(&mut dialog.point_size)
                            .range(0.25..=8.0)
                            .speed(0.05),
                    );
                });
                ui.checkbox(&mut dialog.transparent, "Transparent background");
            },
        );
        match choice {
            Some(DialogChoice::Primary) => {
                self.render_dialog.open = false;
                self.start_picker(ctx, DialogKind::RenderStill);
            }
            Some(_) => self.render_dialog.open = false,
            None => {}
        }
    }

    /// The path the save picker returned: renders with the dialog's choices.
    pub(super) fn render_picked(&mut self, path: std::path::PathBuf) {
        let [r, g, b] = theme::viewport_clear().map(|c| c as f32);
        let budget = self.performance.tier().max_budget(self.performance.memory);
        let (look, settings) = (
            self.render_dialog.look([r, g, b]),
            self.render_dialog.settings(budget),
        );
        self.start_render(path, look, settings, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_dialog_builds_settings_and_look() {
        let dialog = RenderDialog::default();
        assert_eq!(
            dialog.settings(5_000_000),
            StillSettings {
                size: [1920, 1080],
                samples: 64,
                detail: 2,
                point_budget: 5_000_000,
                load_timeout: Duration::from_secs(120),
                transparent: false,
            }
        );
        assert_eq!(
            dialog.look([1.0; 3]),
            Look {
                background: [1.0; 3],
                ..Look::default()
            }
        );
    }
}
