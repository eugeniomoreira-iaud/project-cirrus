//! The command palette and the keyboard sheet (design-system section 7).

use eframe::egui;
use egui_phosphor::regular as icons;

use super::dialogs::{modal, Footer};
use super::NebulaApp;
use crate::commands::{filter_commands, sheet_rows, Command, MenuItem, DIAGNOSTICS, MENUS};
use crate::theme;
use nebula_render::ColorMode;

pub(super) struct PaletteEntry {
    pub command: Command,
    pub label: String,
    /// The shortcut, else the menu that holds the command.
    pub place: String,
}

#[derive(Default)]
pub(super) struct Palette {
    pub query: String,
    pub highlight: usize,
}

/// Char indices of the earliest subsequence of `label` that spells `query`, ignoring case.
pub(super) fn fuzzy_match(query: &str, label: &str) -> Option<Vec<usize>> {
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let mut wanted = query.chars().map(fold).peekable();
    let mut hits = Vec::new();
    for (index, c) in label.chars().enumerate() {
        if wanted.peek() == Some(&fold(c)) {
            hits.push(index);
            wanted.next();
        }
    }
    wanted.peek().is_none().then_some(hits)
}

/// Matching entries with their match indices: prefix matches first, then earlier and tighter
/// matches; ties keep the menu order.
pub(super) fn palette_results(query: &str, entries: &[PaletteEntry]) -> Vec<(usize, Vec<usize>)> {
    let mut found: Vec<_> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| Some((index, fuzzy_match(query, &entry.label)?)))
        .collect();
    found.sort_by_key(|(_, hits)| {
        let first = hits.first().copied().unwrap_or(0);
        let span = hits.last().map_or(0, |last| last - first);
        (first != 0, first, span)
    });
    found
}

impl NebulaApp {
    /// Assign-class choices, shared by the Edit menu and the palette.
    pub(super) fn class_choices(&self) -> Vec<(u32, String)> {
        self.scene
            .classes
            .entries()
            .filter(|entry| entry.index < 256)
            .map(|entry| (entry.index, entry.name.clone()))
            .collect()
    }

    /// Every color mode, shared by the View menu and the palette.
    pub(super) fn color_choices(&self) -> [ColorMode; 5] {
        let uniform = match self.scene.selected().map(|cloud| cloud.view.color) {
            Some(ColorMode::Uniform(color)) => color,
            _ => theme::UNIFORM_DEFAULT,
        };
        [
            ColorMode::Rgb,
            ColorMode::Intensity,
            ColorMode::Classification,
            ColorMode::Elevation,
            ColorMode::Uniform(uniform),
        ]
    }

    /// Every command the menus offer, with the dynamic menu items expanded.
    pub(super) fn palette_entries(&self) -> Vec<PaletteEntry> {
        let mut entries = Vec::new();
        for menu in MENUS {
            let mut add = |command: Command, label: String| {
                let place = command
                    .shortcut_text()
                    .map_or_else(|| menu.title.to_owned(), str::to_owned);
                entries.push(PaletteEntry {
                    command,
                    label,
                    place,
                });
            };
            for item in menu.items {
                match item {
                    MenuItem::Command(command) => add(*command, command.label()),
                    MenuItem::Separator => {}
                    MenuItem::Classes => {
                        for (index, name) in self.class_choices() {
                            add(
                                Command::AssignClass(index),
                                format!("Assign to {index} {name}"),
                            );
                        }
                    }
                    MenuItem::ColorModes => {
                        for mode in self.color_choices() {
                            let command = Command::ColorBy(mode);
                            add(command, format!("Color by {}", command.label()));
                        }
                    }
                    MenuItem::Filters => {
                        for command in filter_commands() {
                            add(command, command.label());
                        }
                    }
                    MenuItem::Diagnostics => {
                        for command in DIAGNOSTICS {
                            add(command, command.label());
                        }
                    }
                    MenuItem::Panels => {
                        for panel in super::Panel::MENU {
                            let verb = match self.dock.find_tab(&panel) {
                                Some(_) => "Hide",
                                None => "Show",
                            };
                            add(
                                Command::TogglePanel(panel),
                                format!("{verb} {} panel", panel.name()),
                            );
                        }
                    }
                }
            }
        }
        entries
    }

    /// The Ctrl K palette: a search field over the matching commands.
    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) {
        if self.palette.is_none() {
            return;
        }
        let entries = self.palette_entries();
        let states: Vec<_> = entries
            .iter()
            .map(|entry| self.command_state(entry.command))
            .collect();
        // Another dialog over the palette keeps the focus it has.
        let alone = self.unsaved_prompt.is_none()
            && self.class_form.is_none()
            && self.open_dialog.is_none()
            && !self.shortcut_sheet;
        let Some(palette) = &mut self.palette else {
            return;
        };
        let mut results = Vec::new();
        let mut picked = None;
        let id = egui::Id::new("command_palette");
        let response = egui::Modal::new(id)
            .area(
                egui::Modal::default_area(id)
                    .anchor(egui::Align2::CENTER_TOP, [0.0, theme::PALETTE_TOP]),
            )
            .frame(theme::dialog_frame())
            .backdrop_color(theme::BACKDROP)
            .show(ctx, |ui| {
                ui.set_width(theme::PALETTE_WIDTH - 2.0 * f32::from(theme::DIALOG_PADDING) - 2.0);
                let (up, down) = ui.input_mut(|input| {
                    (
                        input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                        input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                    )
                });
                let moved = up || down;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(icons::MAGNIFYING_GLASS).size(theme::ICON_CHROME));
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut palette.query)
                            .hint_text("Search commands")
                            .frame(false)
                            .desired_width(f32::INFINITY),
                    );
                    // Enter makes the field let go; keep typing possible after a refusal.
                    if alone {
                        field.request_focus();
                    }
                    if field.changed() {
                        palette.highlight = 0;
                    }
                });
                ui.separator();
                results = palette_results(&palette.query, &entries);
                let last = results.len().saturating_sub(1);
                if up {
                    palette.highlight = palette.highlight.saturating_sub(1);
                }
                if down {
                    palette.highlight += 1;
                }
                palette.highlight = palette.highlight.min(last);
                if results.is_empty() {
                    ui.label(egui::RichText::new("No matching commands").color(theme::INK_3));
                }
                egui::ScrollArea::vertical()
                    .max_height(theme::PALETTE_LIST_HEIGHT)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (row, (index, hits)) in results.iter().enumerate() {
                            let entry = &entries[*index];
                            let state = states[*index];
                            let clicked =
                                result_row(ui, entry, hits, state, row == palette.highlight, moved);
                            if clicked {
                                picked = Some(*index);
                            }
                        }
                    });
            });
        if response.is_top_modal
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            picked = results.get(palette.highlight).map(|(index, _)| *index);
        }
        let close = response.should_close();
        match picked {
            Some(index) => match states[index] {
                Ok(()) => {
                    self.palette = None;
                    self.run_command(ctx, entries[index].command);
                }
                Err(reason) => self.edit_tool.message = Some(reason.to_owned()),
            },
            None if close => self.palette = None,
            None => {}
        }
    }

    /// The keyboard sheet: every command with a key, from the registry.
    pub(super) fn shortcut_sheet_ui(&mut self, ctx: &egui::Context) {
        if !self.shortcut_sheet {
            return;
        }
        let choice = modal(
            ctx,
            "keyboard_sheet",
            theme::DIALOG_WIDE,
            icons::KEYBOARD,
            "Keyboard shortcuts",
            Footer {
                note: None,
                secondary: &[],
                cancel: false,
                primary: "Done",
                primary_state: Ok(()),
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                egui::ScrollArea::vertical()
                    .max_height(theme::SHEET_HEIGHT)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (label, key) in sheet_rows() {
                            ui.horizontal(|ui| {
                                ui.add(egui::Label::new(label).selectable(false));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| theme::kbd(ui, key),
                                );
                            });
                        }
                    });
            },
        );
        if choice.is_some() {
            self.shortcut_sheet = false;
        }
    }
}

/// One result row; the matched chars are semibold. True when clicked.
fn result_row(
    ui: &mut egui::Ui,
    entry: &PaletteEntry,
    hits: &[usize],
    state: Result<(), &str>,
    highlighted: bool,
    scroll: bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), theme::PALETTE_ROW_HEIGHT),
        egui::Sense::click(),
    );
    if highlighted || response.hovered() {
        let fill = if highlighted {
            theme::SELECTED
        } else {
            theme::HOVER
        };
        ui.painter().rect_filled(rect, theme::ROW_RADIUS, fill);
    }
    if highlighted && scroll {
        response.scroll_to_me(None);
    }
    let color = if state.is_ok() {
        theme::INK
    } else {
        theme::MUTED
    };
    let mut job = egui::text::LayoutJob::default();
    for (index, c) in entry.label.chars().enumerate() {
        let family = if hits.contains(&index) {
            egui::FontFamily::Name(theme::SEMIBOLD.into())
        } else {
            egui::FontFamily::Proportional
        };
        job.append(
            &c.to_string(),
            0.0,
            egui::TextFormat::simple(egui::FontId::new(theme::NAME_TEXT, family), color),
        );
    }
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(theme::PALETTE_ROW_PADDING, 0.0)))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    if entry.command.shortcut_text().is_some() {
        theme::kbd(&mut row, &entry.place);
    } else {
        row.label(
            egui::RichText::new(&entry.place)
                .size(theme::COUNT_TEXT)
                .color(theme::INK_3),
        );
    }
    row.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.add(egui::Label::new(job).truncate().selectable(false));
    });
    if let Err(reason) = state {
        response.on_hover_text(reason).clicked()
    } else {
        response.clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app_harness;
    use super::*;
    use crate::commands::COMMAND_KEY;
    use eframe::egui::Key;

    fn entry(label: &str) -> PaletteEntry {
        PaletteEntry {
            command: Command::Undo,
            label: label.to_owned(),
            place: String::new(),
        }
    }

    #[test]
    fn fuzzy_match_finds_subsequences() {
        assert_eq!(fuzzy_match("fa", "Fit all"), Some(vec![0, 4]));
        assert_eq!(fuzzy_match("FIT", "Fit selected"), Some(vec![0, 1, 2]));
        assert_eq!(fuzzy_match("xz", "Fit all"), None);
        assert_eq!(fuzzy_match("", "Undo"), Some(vec![]));
    }

    #[test]
    fn palette_ranks_prefix_first() {
        let entries = [
            entry("Reset clip box"),
            entry("Clip box"),
            entry("Filters guide…"),
        ];
        let order: Vec<usize> = palette_results("clip", &entries)
            .into_iter()
            .map(|(index, _)| index)
            .collect();
        assert_eq!(order, [1, 0]);
    }

    #[test]
    fn palette_lists_every_menu_command() {
        let harness = app_harness();
        let entries = harness.state().palette_entries();
        for item in MENUS.iter().flat_map(|menu| menu.items) {
            if let MenuItem::Command(command) = item {
                assert!(
                    entries.iter().any(|entry| entry.command == *command),
                    "{command:?}"
                );
            }
        }
    }

    #[test]
    fn palette_expands_dynamic_menu_items() {
        let mut harness = app_harness();
        harness
            .state_mut()
            .scene
            .classes
            .add_class("Pylon", 64, [1, 2, 3])
            .unwrap();
        let app = harness.state();
        let entries = app.palette_entries();
        let has = |command: Command, label: &str| {
            entries.iter().any(|entry| {
                std::mem::discriminant(&entry.command) == std::mem::discriminant(&command)
                    && entry.label == label
            })
        };
        let classes = app.class_choices();
        assert!(!classes.is_empty());
        for (index, name) in classes {
            assert!(has(
                Command::AssignClass(index),
                &format!("Assign to {index} {name}")
            ));
        }
        for mode in app.color_choices() {
            let command = Command::ColorBy(mode);
            assert!(has(command, &format!("Color by {}", command.label())));
        }
        for command in filter_commands().chain(DIAGNOSTICS) {
            assert!(has(command, &command.label()));
        }
        // Assign entries sit under their menu, shortcut-less commands too.
        let rgb = entries.iter().find(|e| e.label == "Color by RGB").unwrap();
        assert_eq!(rgb.place, "View");
        let undo = entries.iter().find(|e| e.label == "Undo").unwrap();
        assert_eq!(undo.place, format!("{COMMAND_KEY} Z"));
    }

    #[test]
    fn palette_shows_and_hides_panels() {
        let mut harness = app_harness();
        let has = |app: &NebulaApp, label: &str| {
            app.palette_entries()
                .iter()
                .any(|entry| entry.label == label && entry.place == "Window")
        };
        assert!(has(harness.state(), "Hide History panel"));
        assert!(!has(harness.state(), "Show History panel"));
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.run_command(&ctx, Command::TogglePanel(super::super::Panel::History));
        assert!(has(app, "Show History panel"));
        assert!(!has(app, "Hide History panel"));
    }

    #[test]
    fn disabled_palette_entry_explains() {
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::CommandPalette);
        harness.run();
        harness.state_mut().palette.as_mut().unwrap().query = "Undo".to_owned();
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        let app = harness.state();
        assert!(app.palette.is_some());
        assert_eq!(app.edit_tool.message.as_deref(), Some("Nothing to undo"));
    }

    #[test]
    fn palette_runs_an_enabled_entry() {
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::CommandPalette);
        harness.run();
        harness.state_mut().palette.as_mut().unwrap().query = "keyboard sh".to_owned();
        harness.run();
        harness.key_press(Key::Enter);
        harness.run();
        assert!(harness.state().palette.is_none());
        assert!(harness.state().shortcut_sheet);
    }

    #[test]
    fn palette_opens_from_a_text_field() {
        // Ctrl K and Ctrl / bypass the text-focus gate; other keys, Ctrl Z and Ctrl A too, do not.
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        let press = |harness: &mut egui_kittest::Harness<'_, crate::app::NebulaApp>,
                     modifiers: egui::Modifiers,
                     key: Key,
                     text_focus: bool| {
            let mut raw = egui::RawInput {
                modifiers,
                ..Default::default()
            };
            raw.events.push(egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            });
            let _ = ctx.run(raw, |ctx| {
                harness.state_mut().handle_shortcuts(ctx, text_focus)
            });
        };
        press(&mut harness, egui::Modifiers::NONE, Key::L, true);
        assert_eq!(harness.state().tool, crate::app::Tool::Navigate);
        // Undo refuses with a message when it runs; in a text field it must not run.
        for key in [Key::Z, Key::A] {
            press(&mut harness, egui::Modifiers::COMMAND, key, true);
            assert_eq!(harness.state().edit_tool.message, None, "{key:?}");
        }
        press(&mut harness, egui::Modifiers::COMMAND, Key::Z, false);
        assert!(harness.state().edit_tool.message.is_some());
        press(&mut harness, egui::Modifiers::COMMAND, Key::Slash, true);
        assert!(harness.state().shortcut_sheet);
        assert!(harness.state().palette.is_none());
        press(&mut harness, egui::Modifiers::COMMAND, Key::K, true);
        assert!(harness.state().palette.is_some());
    }

    #[test]
    fn escape_closes_the_palette() {
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::CommandPalette);
        harness.run();
        harness.key_press(Key::Escape);
        harness.run();
        assert!(harness.state().palette.is_none());
    }

    #[test]
    fn keyboard_sheet_closes_on_done() {
        use egui_kittest::kittest::Queryable;
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::KeyboardShortcuts);
        harness.run();
        // The list's height settles one frame after the first.
        harness.step();
        harness.get_by_label("Done").click();
        harness.run();
        assert!(!harness.state().shortcut_sheet);
    }

    #[test]
    fn palette_keeps_out_of_a_dialog_over_it() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        harness.state_mut().open_class_form(false);
        harness.run();
        harness
            .state_mut()
            .run_command(&ctx, Command::CommandPalette);
        harness.run();
        let focused: Vec<f32> = harness
            .get_all_by_role(egui::accesskit::Role::TextInput)
            .filter(|node| node.accesskit_node().is_focused())
            .map(|node| node.rect().top())
            .collect();
        // Only a field in the dialog may hold focus, not the palette's, which sits higher.
        assert!(
            focused.iter().all(|top| *top > theme::PALETTE_TOP + 100.0),
            "{focused:?}"
        );
    }

    #[test]
    fn keyboard_sheet_closes_on_escape() {
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::KeyboardShortcuts);
        harness.run();
        harness.key_press(Key::Escape);
        harness.run();
        assert!(!harness.state().shortcut_sheet);
    }

    #[test]
    fn typing_and_arrows_drive_the_highlight() {
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::CommandPalette);
        harness.run();
        harness.key_press(Key::ArrowDown);
        harness.run();
        assert_eq!(harness.state().palette.as_ref().unwrap().highlight, 1);
        harness.event(egui::Event::Text("fi".to_owned()));
        harness.run();
        let palette = harness.state().palette.as_ref().unwrap();
        assert_eq!(palette.query, "fi");
        assert_eq!(palette.highlight, 0);
    }
}
