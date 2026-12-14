//! The platform-neutral menu model: `MENUS` with its dynamic entries expanded and the
//! enabled and checked state resolved, for a native menu bar to mirror.

// Only the macOS menu bar consumes the model; elsewhere it is built and tested but unused.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use eframe::egui;

use super::CirrusApp;
use crate::commands::{filter_commands, Command, MenuItem, DIAGNOSTICS, MENUS};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuRow {
    Item {
        command: Command,
        label: String,
        enabled: bool,
        checked: Option<bool>,
        shortcut: Option<egui::KeyboardShortcut>,
    },
    Submenu {
        title: String,
        enabled: bool,
        rows: Vec<MenuRow>,
    },
    Separator,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuModel {
    pub title: &'static str,
    pub rows: Vec<MenuRow>,
}

/// The native key equivalent: Command shortcuts only; Redo is Cmd Shift Z.
pub(crate) fn native_shortcut(command: Command) -> Option<egui::KeyboardShortcut> {
    if command == Command::Redo {
        return Some(egui::KeyboardShortcut::new(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::Z,
        ));
    }
    command.shortcut().filter(|s| s.modifiers.command)
}

impl CirrusApp {
    pub(super) fn menu_model(&self) -> Vec<MenuModel> {
        MENUS
            .iter()
            .map(|menu| MenuModel {
                title: menu.title,
                rows: {
                    let mut rows: Vec<_> = menu
                        .items
                        .iter()
                        .flat_map(|item| self.menu_rows(item))
                        // Quit moves to the macOS app menu.
                        .filter(|row| {
                            !matches!(
                                row,
                                MenuRow::Item {
                                    command: Command::Quit,
                                    ..
                                }
                            )
                        })
                        .collect();
                    // Never end a menu on a separator (Quit's old neighbour).
                    if matches!(rows.last(), Some(MenuRow::Separator)) {
                        rows.pop();
                    }
                    rows
                },
            })
            .collect()
    }

    /// Runs a native menu click under the shortcut rules.
    pub(super) fn native_menu_event(&mut self, ctx: &egui::Context, command: Command) {
        let sheet = matches!(
            command,
            Command::CommandPalette | Command::KeyboardShortcuts
        );
        if self.modal_open() && !sheet {
            return;
        }
        // A text field owns the edit keys: hand it the equivalent next frame. Any other
        // click runs as usual, since a native click looks the same as a key equivalent.
        if ctx.wants_keyboard_input()
            && matches!(command, Command::Undo | Command::Redo | Command::SelectAll)
        {
            if let Some(shortcut) = native_shortcut(command) {
                for pressed in [true, false] {
                    self.pending_keys.push(egui::Event::Key {
                        key: shortcut.logical_key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: shortcut.modifiers,
                    });
                }
                ctx.request_repaint();
            }
            return;
        }
        match self.command_state(command) {
            Ok(()) => self.run_command(ctx, command),
            Err(reason) => self.edit_tool.message = Some(reason.to_owned()),
        }
    }

    fn menu_item_row(&self, command: Command, label: String, checked: Option<bool>) -> MenuRow {
        // A modal dialog leaves only the palette and the shortcut sheet live.
        let live = !self.modal_open()
            || matches!(
                command,
                Command::CommandPalette | Command::KeyboardShortcuts
            );
        MenuRow::Item {
            command,
            label,
            enabled: live && self.command_state(command).is_ok(),
            checked,
            shortcut: native_shortcut(command),
        }
    }

    fn menu_rows(&self, item: &MenuItem) -> Vec<MenuRow> {
        let plain = |command: Command| self.menu_item_row(command, command.label(), None);
        let submenu = |title: &str, enabled: bool, rows| MenuRow::Submenu {
            title: title.into(),
            enabled: enabled && !self.modal_open(),
            rows,
        };
        match item {
            MenuItem::Command(command) => {
                let checked = (*command == Command::TogglePanelIcons).then_some(self.dock_icons);
                vec![self.menu_item_row(*command, command.label(), checked)]
            }
            MenuItem::Separator => vec![MenuRow::Separator],
            MenuItem::Panels => super::Panel::MENU
                .into_iter()
                .map(|panel| {
                    let on = self.dock.find_tab(&panel).is_some();
                    self.menu_item_row(Command::TogglePanel(panel), panel.name().into(), Some(on))
                })
                .collect(),
            MenuItem::Classes => {
                let rows = self
                    .class_choices()
                    .into_iter()
                    .map(|(index, name)| {
                        self.menu_item_row(
                            Command::AssignClass(index),
                            format!("{index} {name}"),
                            None,
                        )
                    })
                    .collect();
                vec![submenu("Assign to", self.scene.selection.is_some(), rows)]
            }
            MenuItem::ColorModes => {
                let current = self.scene.selected().map(|cloud| cloud.view.color);
                let rows = self
                    .color_choices()
                    .into_iter()
                    .map(|mode| {
                        let on = current.is_some_and(|c| {
                            std::mem::discriminant(&c) == std::mem::discriminant(&mode)
                        });
                        let command = Command::ColorBy(mode);
                        self.menu_item_row(command, command.label(), Some(on))
                    })
                    .collect();
                vec![submenu("Color by", true, rows)]
            }
            MenuItem::Filters => filter_commands().map(plain).collect(),
            MenuItem::Diagnostics => {
                let rows = DIAGNOSTICS
                    .into_iter()
                    .map(|command| {
                        let checked =
                            (command == Command::ToggleDebugMode).then_some(self.dev_log.is_some());
                        self.menu_item_row(command, command.label(), checked)
                    })
                    .collect();
                vec![submenu("Diagnostics", true, rows)]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Panel;
    use crate::app::Tool;
    use crate::scene::tests::two_cloud_scene;
    use egui_kittest::kittest::Queryable;

    fn app() -> egui_kittest::Harness<'static, CirrusApp> {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        harness.run();
        harness
    }

    /// Every `Item` in the rows, submenus flattened.
    fn items(rows: &[MenuRow]) -> Vec<&MenuRow> {
        rows.iter()
            .flat_map(|row| match row {
                MenuRow::Submenu { rows, .. } => items(rows),
                MenuRow::Item { .. } => vec![row],
                MenuRow::Separator => vec![],
            })
            .collect()
    }

    fn checked_of(model: &[MenuModel], wanted: Command) -> Option<Option<bool>> {
        model.iter().find_map(|menu| {
            items(&menu.rows).into_iter().find_map(|row| match row {
                MenuRow::Item {
                    command, checked, ..
                } if *command == wanted => Some(*checked),
                _ => None,
            })
        })
    }

    #[test]
    fn model_mirrors_menus_without_quit() {
        let harness = app();
        let model = harness.state().menu_model();
        let titles: Vec<_> = model.iter().map(|m| m.title).collect();
        assert_eq!(titles, MENUS.iter().map(|m| m.title).collect::<Vec<_>>());
        let labels: Vec<_> = items(&model[0].rows)
            .into_iter()
            .map(|row| match row {
                MenuRow::Item { label, .. } => label.clone(),
                _ => unreachable!(),
            })
            .collect();
        let want: Vec<_> = MENUS[0]
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Command(c) if *c != Command::Quit => Some(c.label()),
                _ => None,
            })
            .collect();
        assert_eq!(labels, want);
        assert!(!labels.contains(&"Quit".to_string()));
        assert!(!matches!(model[0].rows.last(), Some(MenuRow::Separator)));
    }

    #[test]
    fn modal_disables_all_but_palette_and_sheet() {
        let mut harness = app();
        harness.state_mut().open_dialog = Some(Default::default());
        let model = harness.state().menu_model();
        let mut live = vec![];
        for menu in &model {
            for row in items(&menu.rows) {
                if let MenuRow::Item {
                    command,
                    enabled: true,
                    ..
                } = row
                {
                    live.push(*command);
                }
            }
        }
        assert!(
            live.iter()
                .all(|c| matches!(c, Command::CommandPalette | Command::KeyboardShortcuts)),
            "{live:?}"
        );
    }

    #[test]
    fn color_mode_and_panels_are_ticked() {
        let mut harness = app();
        let key = harness.state().scene.clouds[0].key;
        harness.state_mut().scene.select_only(key);
        let app = harness.state();
        let model = app.menu_model();
        let selected = app.scene.selected().expect("a selected cloud").view.color;
        for mode in app.color_choices() {
            let on = std::mem::discriminant(&mode) == std::mem::discriminant(&selected);
            assert_eq!(checked_of(&model, Command::ColorBy(mode)), Some(Some(on)));
        }
        assert_eq!(
            checked_of(&model, Command::TogglePanel(Panel::History)),
            Some(Some(true))
        );
    }

    #[test]
    fn assign_submenu_lists_every_class_and_a_new_one() {
        let mut harness = app();
        let assign = |app: &CirrusApp| -> usize {
            let model = app.menu_model();
            model
                .iter()
                .flat_map(|m| &m.rows)
                .find_map(|row| match row {
                    MenuRow::Submenu { title, rows, .. } if title == "Assign to" => {
                        Some(rows.len())
                    }
                    _ => None,
                })
                .expect("an Assign to submenu")
        };
        let before = harness.state().class_choices().len();
        assert_eq!(assign(harness.state()), before);
        harness
            .state_mut()
            .scene
            .classes
            .add_class("Test", 200, [1, 2, 3])
            .expect("a free code");
        assert_eq!(assign(harness.state()), before + 1);
    }

    #[test]
    fn native_shortcuts_are_command_keys_only() {
        assert_eq!(native_shortcut(Command::FitAll), None);
        assert_eq!(native_shortcut(Command::Tool(Tool::Clip)), None);
        assert_eq!(
            native_shortcut(Command::OpenCloud),
            Some(egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND,
                egui::Key::O
            ))
        );
        assert_eq!(
            native_shortcut(Command::Redo),
            Some(egui::KeyboardShortcut::new(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::Z
            ))
        );
    }

    /// A cloud selected, the Inspector's Scale field focused and one undoable edit made.
    fn text_focus_app() -> egui_kittest::Harness<'static, CirrusApp> {
        let mut harness = app();
        let key = harness.state().scene.clouds[0].key;
        let app = harness.state_mut();
        app.scene.select_only(key);
        let mut moved = app.scene.clouds[0].view.transform;
        moved.scale = 2.0;
        app.scene.set_transform(key, moved).expect("an edit");
        harness.key_press(egui::Key::T);
        harness.run();
        harness.get_by_value("2.0000000").scroll_to_me();
        harness.run();
        harness.get_by_value("2.0000000").click();
        harness.run();
        assert!(harness.ctx.wants_keyboard_input(), "a text field has focus");
        harness
    }

    #[test]
    fn menu_titles_hide_with_native_menus() {
        let mut harness = app();
        harness.get_by_label("File");
        harness.state_mut().native_menus = true;
        harness.run();
        assert!(harness.query_by_label("File").is_none());
        harness.get_by_label_contains("Search commands");
    }

    #[test]
    fn native_undo_in_a_text_field_reaches_the_field() {
        let mut harness = text_focus_app();
        let before = harness.state().scene.history.undo_len();
        let ctx = harness.ctx.clone();
        harness.state_mut().native_menu_event(&ctx, Command::Undo);
        // The scene edit stays; the key waits for the next frame's input.
        assert_eq!(harness.state().scene.history.undo_len(), before);
        assert_eq!(harness.state().pending_keys.len(), 2);
        // The harness does not call `raw_input_hook`, so drain through it by hand.
        let mut raw = egui::RawInput::default();
        eframe::App::raw_input_hook(harness.state_mut(), &ctx, &mut raw);
        assert!(harness.state().pending_keys.is_empty());
        assert!(matches!(
            raw.events.as_slice(),
            [
                egui::Event::Key {
                    key: egui::Key::Z,
                    pressed: true,
                    modifiers,
                    ..
                },
                egui::Event::Key {
                    key: egui::Key::Z,
                    pressed: false,
                    ..
                },
            ] if modifiers.command
        ));
        harness.input_mut().events.extend(raw.events);
        harness.run();
        assert_eq!(harness.state().scene.history.undo_len(), before);
    }

    #[test]
    fn native_clicks_run_while_a_text_field_has_focus() {
        let mut harness = text_focus_app();
        harness.state_mut().native_menus = true;
        let ctx = harness.ctx.clone();
        assert!(!harness.state().dock_icons);
        harness
            .state_mut()
            .native_menu_event(&ctx, Command::TogglePanelIcons);
        assert!(harness.state().dock_icons);
        assert!(harness.state().pending_keys.is_empty());
    }

    #[test]
    fn native_events_do_nothing_behind_a_modal() {
        let mut harness = app();
        let key = harness.state().scene.clouds[0].key;
        harness.state_mut().scene.select_only(key);
        harness.state_mut().open_dialog = Some(Default::default());
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .native_menu_event(&ctx, Command::SelectAll);
        assert_eq!(harness.state().scene.selection, None);
        harness
            .state_mut()
            .native_menu_event(&ctx, Command::CommandPalette);
        assert!(harness.state().palette.is_some());
    }

    #[test]
    fn command_keys_skip_egui_with_native_menus() {
        let mut harness = app();
        let key = harness.state().scene.clouds[0].key;
        harness.state_mut().scene.select_only(key);
        harness.state_mut().native_menus = true;
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run();
        assert_eq!(harness.state().scene.selection, None);
        // Plain keys still run in egui.
        harness.state_mut().scene.camera.distance *= 3.0;
        let camera = format!("{:?}", harness.state().scene.camera);
        harness.key_press(egui::Key::F);
        harness.run();
        assert_ne!(format!("{:?}", harness.state().scene.camera), camera);
        // Without native menus Cmd A selects.
        harness.state_mut().native_menus = false;
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run();
        assert!(harness.state().scene.selection.is_some());
    }
}
