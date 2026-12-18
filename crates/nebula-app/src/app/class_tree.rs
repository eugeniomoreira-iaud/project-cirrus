//! The class tree in the Scene panel: every class and every deleting edit as
//! a row with eye and export toggles, grouped under Classes and Deleted.

use eframe::egui;
use egui::containers::menu::{MenuConfig, SubMenuButton};
use egui_phosphor::regular as icons;
use nebula_core::edits::{LayerKind, SelectOp};

use super::dialogs::{modal, DialogChoice, Footer};
use super::{format_points, NebulaApp};
use crate::classes::{suggest_class, ClassEntry, ClassTable, FIRST_DELETION_INDEX};
use crate::commands::Command;
use crate::theme;

/// The create-class form: name, code and colour.
pub(super) struct ClassForm {
    name: String,
    code: u8,
    color: [u8; 3],
    /// Code and colour follow the name until the user edits one of them.
    follow: bool,
    /// Assign the pending selection to the new class.
    assign_after: bool,
    /// Focus the name field on the first frame.
    fresh: bool,
    error: Option<String>,
}

/// One context-menu item with an optional right-aligned shortcut hint.
fn item(ui: &mut egui::Ui, enabled: bool, label: &str, hint: Option<&str>) -> bool {
    let mut button = egui::Button::new(label);
    if let Some(hint) = hint {
        button = button.shortcut_text(egui::RichText::new(hint).color(crate::theme::INK_3));
    }
    ui.add_enabled(enabled, button).clicked()
}

/// A submenu holding an editor: a click inside it must not close the menu.
fn editor_menu(ui: &mut egui::Ui, label: &str, body: impl FnOnce(&mut egui::Ui)) {
    let config = MenuConfig::find(ui).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    SubMenuButton::new(label).config(config).ui(ui, body);
}

enum Action {
    Assign(u32),
    Remove(u32),
    Restore(u64),
    RestoreAll,
    SelectPoints(u32),
}

/// What a row's toggles did this frame.
#[derive(Default)]
struct RowOut {
    eye: bool,
    /// The eye was Alt-clicked.
    solo: bool,
    export: bool,
}

/// All on, all off, or `None` when mixed; no flags counts as off.
pub(super) fn group_state(flags: impl Iterator<Item = bool>) -> Option<bool> {
    let (mut any, mut all) = (false, true);
    for flag in flags {
        any |= flag;
        all &= flag;
    }
    (!any || all).then_some(any)
}

/// Shows `index` and hides every other entry of its group (classes or
/// deletion classes); the pending selection's entry is left alone.
pub(super) fn solo(classes: &mut ClassTable, index: u32) {
    let deletion = index >= FIRST_DELETION_INDEX;
    let group: Vec<u32> = classes
        .entries()
        .filter(|entry| (entry.index >= FIRST_DELETION_INDEX) == deletion && !entry.highlight)
        .map(|entry| entry.index)
        .collect();
    for other in group {
        if let Some(entry) = classes.entry_mut(other) {
            entry.visible = other == index;
        }
    }
}

/// `suggest_class`, with the form's error text when no code is free.
fn suggestion(name: &str, classes: &ClassTable) -> Result<(u8, [u8; 3]), String> {
    suggest_class(name, classes).ok_or_else(|| "No free class codes (64\u{2013}255).".to_owned())
}

/// The form's error when `name` repeats a class of code 0-255, ignoring case.
fn duplicate_name(name: &str, classes: &ClassTable) -> Option<String> {
    let name = name.trim().to_lowercase();
    classes
        .entries()
        .find(|entry| entry.index < FIRST_DELETION_INDEX && entry.name.to_lowercase() == name)
        .map(|entry| format!("{} already exists (code {}).", entry.name, entry.index))
}

/// An eye or export toggle; `None` draws the mixed state of a group row.
fn toggle(
    ui: &mut egui::Ui,
    state: Option<bool>,
    (on, off): (&str, &str),
    hint: &str,
) -> egui::Response {
    let text = match state {
        Some(true) => egui::RichText::new(on),
        Some(false) => egui::RichText::new(off).weak(),
        None => egui::RichText::new(icons::MINUS),
    }
    .size(crate::theme::ICON_CHROME);
    ui.add(egui::Button::new(text).frame(false))
        .on_hover_text(hint)
}

const EYE: (&str, &str) = (icons::EYE, icons::EYE_SLASH);
const EXPORT: (&str, &str) = (icons::EXPORT, icons::EXPORT);

/// One row: eye | swatch | code | name | count | export. `menu` fills the
/// context menu of the name.
fn row(
    ui: &mut egui::Ui,
    entry: &ClassEntry,
    count: Option<u64>,
    hint: Option<&str>,
    last_used: bool,
    menu: impl FnOnce(&mut egui::Ui),
) -> RowOut {
    let mut out = RowOut::default();
    // `horizontal` bounds the row to one line; a bare right-to-left layout
    // takes the whole height left in the panel.
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            out.export = toggle(ui, Some(entry.export), EXPORT, "Export").clicked();
            if let Some(count) = count {
                ui.small(format_points(count))
                    .on_hover_text(count.to_string());
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let eye = toggle(
                    ui,
                    Some(entry.visible),
                    EYE,
                    "Visible (Alt-click: only this)",
                );
                out.eye = eye.clicked();
                out.solo = out.eye && ui.input(|input| input.modifiers.alt);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                let [r, g, b] = entry.color;
                ui.painter()
                    .rect_filled(rect, 2.0, egui::Color32::from_rgb(r, g, b));
                let code = entry
                    .code
                    .map_or(String::new(), |code| format!("{code:>3}"));
                ui.monospace(code);
                let mut name = ui.add(
                    egui::Label::new(&entry.name)
                        .truncate()
                        .sense(egui::Sense::click()),
                );
                if let Some(hint) = hint {
                    name = name.on_hover_text(hint);
                }
                name.context_menu(menu);
                if last_used {
                    ui.label(
                        egui::RichText::new("last used")
                            .size(crate::theme::COUNT_TEXT)
                            .color(crate::theme::INK_3),
                    );
                }
            });
        });
    });
    out
}

/// A collapsible group row with tri-state eye and export toggles, drawn only
/// when it has rows; returns the toggles' clicks and the title's response.
fn group<R>(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    toggles: Option<(Option<bool>, Option<bool>)>,
    default_open: bool,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> (RowOut, egui::Response) {
    let state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id(id),
        default_open,
    );
    let mut out = RowOut::default();
    let (_, head, _) = state
        .show_header(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some((_, export)) = toggles {
                    out.export = toggle(ui, export, EXPORT, "Export").clicked();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if let Some((eye, _)) = toggles {
                        out.eye = toggle(ui, eye, EYE, "Visible").clicked();
                    }
                    ui.add(
                        egui::Label::new(egui::RichText::new(title).strong())
                            .sense(egui::Sense::click()),
                    )
                })
                .inner
            })
            .inner
        })
        .body(body);
    (out, head.inner)
}

/// Class codes with points in any open cloud; a cloud without a
/// classification attribute is all code 0.
fn data_codes(clouds: &[crate::scene::CloudState]) -> Vec<u32> {
    let mut codes = Vec::new();
    for cloud in clouds {
        match cloud
            .metadata
            .attributes
            .iter()
            .find(|attribute| attribute.name == "classification")
        {
            Some(attribute) => codes.extend(
                (0..)
                    .zip(&attribute.histogram)
                    .filter(|(_, n)| **n > 0)
                    .map(|(code, _)| code),
            ),
            None => codes.push(0),
        }
    }
    codes
}

impl NebulaApp {
    /// Opens the create-class form; with `assign_after` the new class takes
    /// the pending selection.
    pub(super) fn open_class_form(&mut self, assign_after: bool) {
        let suggestion = suggestion("", &self.scene.classes);
        let error = suggestion.clone().err();
        let (code, color) = suggestion.unwrap_or((0, [170; 3]));
        self.class_form = Some(ClassForm {
            name: String::new(),
            code,
            color,
            follow: true,
            assign_after,
            fresh: true,
            error,
        });
    }

    /// The modal create-class dialog while one is open; applies it on the primary.
    pub(super) fn class_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.class_form.take() else {
            return;
        };
        let classes = &self.scene.classes;
        let taken = duplicate_name(&form.name, classes).or_else(|| {
            classes
                .clone()
                .add_class(form.name.trim(), form.code, form.color)
                .err()
        });
        let before = (form.name.clone(), form.code, form.color);
        let reason = if form.name.trim().is_empty() {
            Some("Enter a name".to_owned())
        } else {
            taken.clone()
        };
        let choice = modal(
            ctx,
            "new_class",
            theme::DIALOG_NARROW,
            icons::PLUS,
            "New class",
            Footer {
                note: None,
                secondary: &[],
                cancel: true,
                primary: if form.assign_after {
                    "Create and assign"
                } else {
                    "Create class"
                },
                primary_state: reason.as_deref().map_or(Ok(()), Err),
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                egui::Grid::new("new_class_fields")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label("Name");
                        let name = ui.add(egui::TextEdit::singleline(&mut form.name));
                        if std::mem::take(&mut form.fresh) {
                            name.request_focus();
                        }
                        if name.changed() && form.follow {
                            match suggestion(&form.name, classes) {
                                Ok((code, color)) => {
                                    (form.code, form.color, form.error) = (code, color, None);
                                }
                                Err(error) => form.error = Some(error),
                            }
                        }
                        ui.end_row();
                        ui.label("Code");
                        ui.horizontal(|ui| {
                            let code = ui.add(egui::DragValue::new(&mut form.code).range(0..=255));
                            ui.label(
                                egui::RichText::new("ASPRS standard code")
                                    .size(theme::COUNT_TEXT)
                                    .color(theme::INK_3),
                            );
                            if code.changed() {
                                form.follow = false;
                                form.error = None;
                            }
                        });
                        ui.end_row();
                        ui.label("Colour");
                        if ui.color_edit_button_srgb(&mut form.color).changed() {
                            form.follow = false;
                            form.error = None;
                        }
                        ui.end_row();
                    });
                if let Some(error) = form.error.clone().or(taken) {
                    ui.colored_label(ui.visuals().warn_fg_color, error);
                }
            },
        );
        // The footer was drawn from the form as it was; show the edit's effect next frame.
        if before != (form.name.clone(), form.code, form.color) {
            ctx.request_repaint();
        }
        match choice {
            Some(DialogChoice::Primary) => {
                let added = self
                    .scene
                    .classes
                    .add_class(form.name.trim(), form.code, form.color);
                match added {
                    Ok(()) => {
                        self.scene.mark_dirty();
                        if form.assign_after {
                            self.commit_pending(Some(u32::from(form.code)));
                        }
                    }
                    Err(error) => {
                        form.error = Some(error);
                        self.class_form = Some(form);
                    }
                }
            }
            Some(_) => {}
            None => self.class_form = Some(form),
        }
    }

    /// The class tree under the cloud list; shown with or without a cloud.
    pub(super) fn class_tree(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.separator();
        let mut open_form = false;
        ui.horizontal(|ui| {
            ui.label(crate::theme::label_caps("Classes"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                open_form = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(icons::PLUS).size(crate::theme::ICON_CHROME),
                        )
                        .frame(false),
                    )
                    .on_hover_text("New class")
                    .clicked();
            });
        });
        if open_form {
            self.open_class_form(false);
        }

        let mut classes = self.scene.classes.clone();
        let class_rows: Vec<u32> = classes
            .entries()
            .filter(|entry| entry.index < FIRST_DELETION_INDEX)
            .map(|entry| entry.index)
            .collect();
        let deletions: Vec<_> = self
            .scene
            .edits
            .deletions()
            .into_iter()
            .filter(|(_, index, _)| classes.entries().any(|entry| entry.index == *index))
            .collect();
        let deleted_rows: Vec<u32> = deletions.iter().map(|(_, index, _)| *index).collect();
        let targets = self.scene.edits.targets();
        let in_data = data_codes(&self.scene.clouds);
        let can_assign = self.command_state(Command::AssignClass(0)).is_ok();
        let one_cloud = self.scene.selected().is_some();
        let mut action = None;

        let state = |classes: &ClassTable, rows: &[u32], flag: fn(&ClassEntry) -> bool| {
            group_state(
                classes
                    .entries()
                    .filter(|entry| rows.contains(&entry.index))
                    .map(flag),
            )
        };
        let states = (
            state(&classes, &class_rows, |entry| entry.visible),
            state(&classes, &class_rows, |entry| entry.export),
        );
        let (head, _) = group(
            ui,
            "class_group",
            "Classes",
            (!class_rows.is_empty()).then_some(states),
            true,
            |ui| {
                for index in &class_rows {
                    let Some(entry) = classes
                        .entries()
                        .find(|entry| entry.index == *index)
                        .cloned()
                    else {
                        continue;
                    };
                    let removable = classes.removable(*index, &targets, &in_data);
                    let last_used = Some(*index) == self.edit_tool.last_class;
                    let out = row(ui, &entry, None, None, last_used, |ui| {
                        if item(ui, can_assign, "Assign selection here", None) {
                            action = Some(Action::Assign(*index));
                        }
                        // A Class op would replace the drawn region's ops.
                        let blocked = if self.tool == super::Tool::Register {
                            Some("The selection is the registration region")
                        } else if !entry.visible {
                            Some("Show the class first")
                        } else {
                            (!one_cloud).then_some("Select one cloud first")
                        };
                        if ui
                            .add_enabled(blocked.is_none(), egui::Button::new("Select points"))
                            .on_disabled_hover_text(blocked.unwrap_or_default())
                            .clicked()
                        {
                            action = Some(Action::SelectPoints(*index));
                        }
                        if item(ui, true, "Show only this", Some("Alt click")) {
                            solo(&mut classes, *index);
                        }
                        editor_menu(ui, "Rename\u{2026}", |ui| {
                            if let Some(entry) = classes.entry_mut(*index) {
                                ui.text_edit_singleline(&mut entry.name);
                            }
                        });
                        editor_menu(ui, "Recolour\u{2026}", |ui| {
                            if let Some(entry) = classes.entry_mut(*index) {
                                let [r, g, b] = entry.color;
                                let mut color = egui::Color32::from_rgb(r, g, b);
                                if egui::color_picker::color_picker_color32(
                                    ui,
                                    &mut color,
                                    egui::color_picker::Alpha::Opaque,
                                ) {
                                    entry.color = [color.r(), color.g(), color.b()];
                                }
                            }
                        });
                        if ui
                            .add_enabled(
                                removable,
                                egui::Button::new(
                                    egui::RichText::new("Remove class").color(crate::theme::ERROR),
                                ),
                            )
                            .on_disabled_hover_text(
                                "Only a user class no edit targets and no cloud contains",
                            )
                            .clicked()
                        {
                            action = Some(Action::Remove(*index));
                        }
                    });
                    if out.solo {
                        solo(&mut classes, *index);
                    } else if let Some(entry) = classes.entry_mut(*index) {
                        entry.visible ^= out.eye;
                        entry.export ^= out.export;
                    }
                }
            },
        );
        set_group(&mut classes, &class_rows, &head, states);

        let states = (
            state(&classes, &deleted_rows, |entry| entry.visible),
            state(&classes, &deleted_rows, |entry| entry.export),
        );
        if !deletions.is_empty() {
            let title_text = format!(
                "Deleted · {} layer{}",
                deletions.len(),
                if deletions.len() == 1 { "" } else { "s" }
            );
            let (head, title) = group(
                ui,
                "deleted_group",
                &title_text,
                Some(states),
                false,
                |ui| {
                    for (layer, index, count) in &deletions {
                        let Some(entry) = classes
                            .entries()
                            .find(|entry| entry.index == *index)
                            .cloned()
                        else {
                            continue;
                        };
                        let out = row(
                            ui,
                            &entry,
                            Some(*count),
                            Some(
                                "Points this edit removed; later edits may have reclassified some.",
                            ),
                            false,
                            |ui| {
                                if item(ui, true, "Show", None) {
                                    if let Some(entry) = classes.entry_mut(*index) {
                                        entry.visible = true;
                                    }
                                }
                                if item(ui, true, "Restore to source class", None) {
                                    action = Some(Action::Restore(*layer));
                                }
                                if item(ui, !deletions.is_empty(), "Restore all deleted", None) {
                                    action = Some(Action::RestoreAll);
                                }
                            },
                        );
                        if out.solo {
                            solo(&mut classes, *index);
                        } else if let Some(entry) = classes.entry_mut(*index) {
                            entry.visible ^= out.eye;
                            entry.export ^= out.export;
                        }
                    }
                },
            );
            set_group(&mut classes, &deleted_rows, &head, states);
            title.context_menu(|ui| {
                if ui.button("Restore all").clicked() {
                    action = Some(Action::RestoreAll);
                }
            });
        }

        if classes != self.scene.classes {
            self.scene.classes = classes;
            self.scene.mark_dirty();
        }
        match action {
            Some(Action::Assign(index)) => {
                self.run_command(&ctx, Command::AssignClass(index));
            }
            Some(Action::Remove(index)) => {
                self.scene.classes.remove(index);
                self.scene.mark_dirty();
            }
            Some(Action::Restore(layer)) => self.restore(&[layer]),
            Some(Action::RestoreAll) => self.run_command(&ctx, Command::RestoreAllDeleted),
            Some(Action::SelectPoints(index)) => {
                self.select(SelectOp::Add(LayerKind::Class(index)), true);
            }
            None => {}
        }
    }

    /// Restores edits; a pending selection restarts because the eligible
    /// points changed.
    pub(super) fn restore(&mut self, layers: &[u64]) {
        for layer in layers {
            self.scene.restore_edit(*layer);
        }
        self.refresh_pending();
    }
}

/// Applies a group row's toggle clicks to its member rows.
fn set_group(
    classes: &mut ClassTable,
    rows: &[u32],
    out: &RowOut,
    (eye, export): (Option<bool>, Option<bool>),
) {
    for index in rows {
        if let Some(entry) = classes.entry_mut(*index) {
            if out.eye {
                entry.visible = eye != Some(true);
            }
            if out.export {
                entry.export = export != Some(true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(index: u32, visible: bool) -> ClassEntry {
        ClassEntry {
            index,
            code: u8::try_from(index).ok(),
            name: index.to_string(),
            color: [0; 3],
            visible,
            export: true,
            user: false,
            highlight: false,
        }
    }

    #[test]
    fn suggestion_errors_when_no_code_is_free() {
        assert!(suggestion("", &ClassTable::default()).is_ok());
        let mut classes = ClassTable::default();
        classes.register_histogram(&[1; 256]);
        assert_eq!(
            suggestion("", &classes),
            Err("No free class codes (64\u{2013}255).".to_owned())
        );
    }

    #[test]
    fn duplicate_name_is_refused() {
        let mut classes = ClassTable::from_entries([entry(256, true)]);
        classes.register_histogram(&[0, 0, 1]);
        assert_eq!(
            duplicate_name(" ground ", &classes),
            Some("Ground already exists (code 2).".to_owned())
        );
        assert_eq!(duplicate_name("Facade", &classes), None);
        // Deletion classes are not user names.
        assert_eq!(duplicate_name("256", &classes), None);
    }

    #[test]
    fn group_state_is_tri_state() {
        assert_eq!(group_state([true, true].into_iter()), Some(true));
        assert_eq!(group_state([false, false].into_iter()), Some(false));
        assert_eq!(group_state([true, false].into_iter()), None);
        assert_eq!(group_state([].into_iter()), Some(false));
    }

    #[test]
    fn solo_hides_the_rest_of_its_group_only() {
        let mut classes =
            ClassTable::from_entries([entry(2, false), entry(6, true), entry(256, true)]);
        solo(&mut classes, 2);
        let visible: Vec<_> = classes.entries().map(|entry| entry.visible).collect();
        assert_eq!(visible, [true, false, true]);
    }
}

#[cfg(test)]
mod dialog_tests {
    use super::super::parts::tests::{app_with_source, Harness};
    use super::super::tests::app_harness;
    use super::NebulaApp;
    use egui_kittest::kittest::{NodeT, Queryable};
    use nebula_core::edits::{LayerKind, SelectOp};

    /// A one-cloud app with its class row's context menu open.
    fn class_menu(prepare: impl FnOnce(&mut NebulaApp)) -> (Harness, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = app_with_source(dir.path());
        harness.state_mut().startup_error = None;
        prepare(harness.state_mut());
        harness.run();
        harness.get_by_label("Never classified").click_secondary();
        harness.run();
        (harness, dir)
    }

    #[test]
    fn select_points_starts_a_pending_selection_of_the_class() {
        let (mut harness, _dir) = class_menu(|_| {});
        harness.get_by_label("Select points").click();
        harness.step();
        let app = harness.state();
        let id = app.scene.selection.expect("a pending selection");
        let (cloud, spec) = app.scene.edits.spec(id).unwrap();
        assert_eq!(cloud, app.scene.clouds[0].persistent_cloud_id);
        assert_eq!(spec.ops, [SelectOp::Add(LayerKind::Class(0))]);
        assert!(app.edit_jobs.is_busy());
    }

    #[test]
    fn select_points_is_disabled_on_a_hidden_class() {
        let hide: fn(&mut NebulaApp) =
            |app| app.scene.classes.entry_mut(0).unwrap().visible = false;
        // Without exactly one selected cloud it is disabled too.
        let no_cloud: fn(&mut NebulaApp) = |app| app.scene.selected_clouds.clear();
        // Registering, the selection is the region a Class op would replace.
        let register: fn(&mut NebulaApp) = |app| app.tool = super::super::Tool::Register;
        for prepare in [hide, no_cloud, register] {
            let (harness, _dir) = class_menu(prepare);
            assert!(harness
                .get_by_label("Select points")
                .accesskit_node()
                .is_disabled());
        }
    }

    #[test]
    fn new_class_dialog_names_its_action() {
        for (assign, label) in [(true, "Create and assign"), (false, "Create class")] {
            let mut harness = app_harness();
            harness.state_mut().open_class_form(assign);
            harness.run();
            harness.get_by_label(label);
        }
    }

    #[test]
    fn disabled_primary_ignores_enter() {
        let mut harness = app_harness();
        harness.state_mut().open_class_form(false);
        harness.run();
        harness.key_press(eframe::egui::Key::Enter);
        harness.run();
        assert!(harness.state().class_form.is_some());
    }

    #[test]
    fn enter_in_the_name_field_creates_the_class() {
        let mut harness = app_harness();
        harness.state_mut().open_class_form(false);
        harness.run();
        harness.event(eframe::egui::Event::Text("Pylon".to_owned()));
        harness.run();
        harness.key_press(eframe::egui::Key::Enter);
        harness.run();
        let app = harness.state();
        assert!(app.class_form.is_none());
        assert!(app
            .scene
            .classes
            .entries()
            .any(|entry| entry.name == "Pylon"));
    }

    #[test]
    fn rename_field_takes_a_mouse_click() {
        use egui_kittest::kittest::by;
        let mut harness = app_harness();
        let classes = &mut harness.state_mut().scene.classes;
        classes.add_class("Pylon", 64, [1, 2, 3]).unwrap();
        harness.run();
        harness.get_by_label("Pylon").click_secondary();
        harness.run();
        harness.get_by_label_contains("Rename").hover();
        harness.run();
        let field = by()
            .role(eframe::egui::accesskit::Role::TextInput)
            .value("Pylon");
        harness.get(field).click();
        harness.run();
        harness.event(eframe::egui::Event::Text("s".to_owned()));
        harness.run();
        assert!(harness
            .state()
            .scene
            .classes
            .entries()
            .any(|entry| entry.code == Some(64) && entry.name.contains('s')));
    }

    #[test]
    fn typing_a_name_enables_the_primary() {
        let mut harness = app_harness();
        harness.state_mut().open_class_form(false);
        harness.run();
        assert!(harness
            .get_by_label("Create class")
            .accesskit_node()
            .is_disabled());
        harness.event(eframe::egui::Event::Text("Pylon".to_owned()));
        harness.run();
        assert!(!harness
            .get_by_label("Create class")
            .accesskit_node()
            .is_disabled());
    }
}
