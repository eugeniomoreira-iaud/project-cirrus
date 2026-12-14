//! The platform-neutral menu model: `MENUS` with its dynamic entries expanded and the
//! enabled and checked state resolved, for a native menu bar to mirror.

// Nothing consumes the model until the macOS menu bar lands; Task 3 removes this.
#![allow(dead_code)]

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
                rows: menu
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
                    .collect(),
            })
            .collect()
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
}
