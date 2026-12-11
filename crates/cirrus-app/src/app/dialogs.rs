//! Dialog frame, footer and the dialogs built on them (design-system section 10).

use eframe::egui;
use egui_phosphor::regular as icons;

use super::{CirrusApp, Proceed, UnsavedChoice};
use crate::theme;

#[derive(Debug, PartialEq)]
pub(super) enum DialogChoice {
    Primary,
    Cancel,
    Secondary(usize),
}

/// A dialog's buttons, left to right: note, secondary actions, Cancel, primary.
pub(super) struct Footer<'a> {
    pub note: Option<&'a str>,
    pub secondary: &'a [&'a str],
    pub cancel: bool,
    pub primary: &'a str,
    /// `Err(reason)` disables the primary and shows the reason on hover.
    pub primary_state: Result<(), &'a str>,
}

pub(super) fn dialog_title(ui: &mut egui::Ui, icon: &str, title: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(icon).size(theme::ICON_CHROME));
        ui.heading(title);
    });
}

fn footer_focus_id(dialog: &str) -> egui::Id {
    egui::Id::new(("dialog_footer_focus", dialog))
}

/// Draws the footer of `dialog`; also records whether one of its buttons has keyboard focus.
pub(super) fn footer(ui: &mut egui::Ui, dialog: &str, footer: &Footer) -> Option<DialogChoice> {
    let mut choice = None;
    let mut focused = false;
    let mut pick = |response: egui::Response, pick| {
        focused |= response.has_focus();
        if response.clicked() {
            choice = Some(pick);
        }
    };
    ui.horizontal(|ui| {
        if let Some(note) = footer.note {
            ui.label(
                egui::RichText::new(note)
                    .size(theme::COUNT_TEXT)
                    .color(theme::INK_3),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let primary = ui
                .add_enabled(
                    footer.primary_state.is_ok(),
                    theme::primary_button(footer.primary),
                )
                .on_disabled_hover_text(footer.primary_state.err().unwrap_or_default());
            pick(primary, DialogChoice::Primary);
            if footer.cancel {
                pick(ui.button("Cancel"), DialogChoice::Cancel);
            }
            for (index, label) in footer.secondary.iter().enumerate().rev() {
                pick(ui.button(*label), DialogChoice::Secondary(index));
            }
        });
    });
    ui.data_mut(|data| data.insert_temp(footer_focus_id(dialog), focused));
    choice
}

/// A modal with the dialog frame, a title, `body` and `footer`. Enter picks the
/// primary when it is enabled, the topmost modal has the keys and no button has
/// focus (a focused button already takes Enter); Esc and a backdrop click cancel.
pub(super) fn modal(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    icon: &str,
    title: &str,
    footer_row: Footer,
    body: impl FnOnce(&mut egui::Ui),
) -> Option<DialogChoice> {
    let mut choice = None;
    let response = egui::Modal::new(egui::Id::new(id))
        .frame(theme::dialog_frame())
        .backdrop_color(theme::BACKDROP)
        .show(ctx, |ui| {
            // Frame padding and the 1 px border each side.
            ui.set_max_width(width - 2.0 * f32::from(theme::DIALOG_PADDING) - 2.0);
            dialog_title(ui, icon, title);
            body(ui);
            ui.add_space(theme::DIALOG_PADDING.into());
            choice = footer(ui, id, &footer_row);
        });
    let button_focused = ctx
        .data(|data| data.get_temp(footer_focus_id(id)))
        .unwrap_or(false);
    if choice.is_none()
        && response.is_top_modal
        && footer_row.primary_state.is_ok()
        && !button_focused
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
    {
        choice = Some(DialogChoice::Primary);
    }
    if choice.is_none() && response.should_close() {
        choice = Some(DialogChoice::Cancel);
    }
    choice
}

impl CirrusApp {
    /// Don’t save / Cancel / Save before closing or replacing a dirty scene.
    pub(super) fn unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.unsaved_prompt else {
            return;
        };
        let loss = match action {
            Proceed::Close => {
                "If you don’t save, your changes to this scene are lost when Cirrus closes."
            }
            Proceed::OpenScene | Proceed::ReplaceScene => {
                "If you don’t save, your changes to this scene are lost when the other scene opens."
            }
        };
        let choice = modal(
            ctx,
            "unsaved_changes",
            theme::DIALOG_NARROW,
            icons::FLOPPY_DISK,
            &format!("Save changes to {}?", self.scene_name()),
            Footer {
                note: None,
                secondary: &["Don’t save"],
                cancel: true,
                primary: "Save",
                primary_state: Ok(()),
            },
            |ui| {
                ui.label(loss);
                ui.label(
                    egui::RichText::new("Point data on disk is never changed.")
                        .size(theme::COUNT_TEXT)
                        .color(theme::INK_3),
                );
            },
        );
        if let Some(choice) = choice {
            self.unsaved_prompt = None;
            let choice = match choice {
                DialogChoice::Primary => UnsavedChoice::Save,
                DialogChoice::Cancel => UnsavedChoice::Cancel,
                DialogChoice::Secondary(_) => UnsavedChoice::Discard,
            };
            self.proceed(ctx, action, Some(choice));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app_harness;
    use super::super::{Proceed, Tool};
    use eframe::egui;
    use egui_kittest::kittest::Queryable;

    fn open_prompt() -> egui_kittest::Harness<'static, crate::app::CirrusApp> {
        let mut harness = app_harness();
        harness.state_mut().unsaved_prompt = Some(Proceed::OpenScene);
        harness.run();
        harness
    }

    #[test]
    fn unsaved_footer_order() {
        let harness = open_prompt();
        let left = |label| harness.get_by_label(label).rect().left();
        assert!(left("Don’t save") < left("Cancel"));
        assert!(left("Cancel") < left("Save"));
    }

    #[test]
    fn enter_runs_the_primary_button() {
        let mut harness = open_prompt();
        harness.key_press(egui::Key::Enter);
        harness.run();
        let app = harness.state();
        // A clean scene saves nothing and goes on; the harness has no engine, so no picker starts.
        assert_eq!(app.unsaved_prompt, None);
        assert_eq!(app.open_approved, Some(app.scene.revision));
    }

    #[test]
    fn modal_blocks_shortcuts() {
        let mut harness = open_prompt();
        harness.key_press(egui::Key::L);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Navigate);
        assert_eq!(harness.state().unsaved_prompt, Some(Proceed::OpenScene));
    }

    #[test]
    fn escape_cancels_only_the_dialog() {
        let mut harness = app_harness();
        harness.state_mut().tool = Tool::Lasso;
        harness.state_mut().unsaved_prompt = Some(Proceed::OpenScene);
        harness.run();
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().unsaved_prompt, None);
        assert_eq!(harness.state().tool, Tool::Lasso);
    }

    #[test]
    #[ignore]
    fn snapshot_unsaved_changes() {
        let mut harness = open_prompt();
        harness.state_mut().unsaved_prompt = Some(Proceed::Close);
        harness.run();
        harness.snapshot_options(
            "unsaved_changes",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_filter_dialog() {
        let mut harness = app_harness();
        harness.state_mut().filter_dialog.open(0);
        harness.run();
        harness.snapshot_options(
            "filter_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }
}
