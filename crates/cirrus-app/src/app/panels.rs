//! Menu bar, tool rail, scene and properties panels, status bar and the
//! view bar.

use cirrus_core::Aabb;
use cirrus_render::{CloudKey, ColorMode, Projection, RenderStats, ViewerEngine};
use eframe::egui::{self, Key, Modifiers, Popup};
use egui_phosphor::regular as icons;
use glam::DVec3;

use super::dialogs::RemoveTarget;
use super::fields::{scalar_controls, ScalarControls};
use super::menu_model::native_shortcut;
use super::{
    format_count, format_gb, format_points, CirrusApp, DialogKind, EdlSettings, Panel, Tool,
};
use crate::analysis::{histogram_range, stored_fields, HAG_CLAMP, HAG_FIELD};
use crate::cloud_tree::{DropAt, Folder, FolderId, NodeRef, TreeNode};
use crate::commands::{
    filter_commands, group_of, next_in_group, Command, MenuItem, RailGroup, DIAGNOSTICS, KEYED,
    MENUS, RAIL_GROUPS,
};
use crate::handles::TransformMode;
use crate::health::Health;
use crate::measurements::MeasureKind;
use crate::performance::{Choice, Performance, Tier, MIN_BUDGET};
use crate::scene::{
    color_availability, default_clip, move_pivot, ppm_text, rebuild_source, rebuilds_from_las,
    rotation_degrees, rotation_from_degrees, CloudState, ColorAvailability,
};
use crate::scene_file::CloudDto;
use crate::theme;

/// The centred scene title never grows past this many points.
const MAX_TITLE_WIDTH: f32 = 360.0;
/// Narrowest truncated scene name worth showing in the menu bar.
const MIN_TITLE_NAME_WIDTH: f32 = 40.0;
/// A rail flyout's outer width.
const FLYOUT_WIDTH: f32 = 220.0;
/// Each folder level indents the Clouds panel's rows by this much.
const TREE_INDENT: f32 = 14.0;

enum RowAction {
    Select,
    Toggle,
    Fit,
    Close,
    Rebuild,
    Reference,
    Clone,
    SplitByClass,
    SplitByRange,
    SplitBySource,
    Merge,
    Export,
}

enum FolderAction {
    Select(bool),
    Eye,
    Open,
    Name(String),
    Remove,
    RemoveClouds,
    Merge,
    Fit,
}

/// What the Clouds panel's rows asked for this frame.
#[derive(Default)]
struct TreeOut {
    visibility: Vec<(CloudKey, bool)>,
    action: Option<(CloudKey, RowAction)>,
    folder: Option<(FolderId, FolderAction)>,
    /// A missing cloud's ID, and whether to relink (else remove) it.
    missing: Option<(u64, bool)>,
    focus: bool,
    renaming: Option<(NodeRef, String)>,
    /// A cloud's new name, typed in its row.
    cloud_name: Option<(CloudKey, String)>,
    /// A dragged row released over a drop place.
    drop: Option<(NodeRef, DropAt)>,
}

/// Where a row dropped at height `y` over `rect` lands: the upper third
/// before it, the middle of a folder inside it, else after it, or, below an
/// open folder, before its `first_child`, where the line is drawn. `None` is
/// the space below the last row.
fn drop_at(
    node: Option<NodeRef>,
    first_child: Option<NodeRef>,
    rect: egui::Rect,
    y: f32,
) -> DropAt {
    let third = rect.height() / 3.0;
    match node {
        None => DropAt::End,
        Some(node) if y < rect.top() + third => DropAt::Before(node),
        Some(NodeRef::Folder(folder)) if y <= rect.bottom() - third => DropAt::Into(folder),
        Some(node) => first_child.map_or(DropAt::After(node), DropAt::Before),
    }
}

/// While a dragged row hovers `response`, marks where it would land and
/// records the drop on release.
fn drop_target(
    ui: &egui::Ui,
    response: &egui::Response,
    node: Option<NodeRef>,
    first_child: Option<NodeRef>,
    out: &mut TreeOut,
) {
    let dragged = response.dnd_hover_payload::<NodeRef>();
    let (Some(dragged), Some(pos)) = (
        dragged.filter(|dragged| Some(**dragged) != node),
        ui.ctx().pointer_hover_pos(),
    ) else {
        return;
    };
    let rect = response.rect;
    let to = drop_at(node, first_child, rect, pos.y);
    // Already there.
    if to == DropAt::Before(*dragged) {
        return;
    }
    let stroke = egui::Stroke::new(2.0_f32, theme::ACCENT);
    if let DropAt::Into(_) = to {
        ui.painter()
            .rect_stroke(rect, theme::ROW_RADIUS, stroke, egui::StrokeKind::Inside);
    } else {
        let y = if to == DropAt::End || Some(to) == node.map(DropAt::Before) {
            rect.top()
        } else {
            rect.bottom()
        };
        ui.painter().hline(rect.x_range(), y, stroke);
    }
    if let Some(node) = response.dnd_release_payload::<NodeRef>() {
        out.drop = Some((*node, to));
    }
}

impl CirrusApp {
    pub(super) fn set_tool(&mut self, tool: Tool) {
        if tool != self.tool {
            if self.tool == Tool::Clip {
                self.discard_clip_draft();
            }
            if self.tool == Tool::Render && !self.render_busy() {
                if let Some(engine) = self.engine.as_mut() {
                    engine.release_quality();
                }
            }
            // The applied section keeps clipping.
            self.section_edit.leave();
            // A pending clip or transform edit ends when the tool changes.
            self.scene.commit_preview();
            self.edit_cancelled = false;
            self.inspector.invalidate();
            self.measure.cancel();
            self.measure_missed = false;
            self.edit_tool.lasso.clear();
            self.edit_tool.picks.clear();
            self.edit_tool.message = None;
            self.tool = tool;
            self.tool_changed = true;
            if tool == Tool::Measure {
                self.panel_focus = Some(Panel::Measures);
            }
            if tool == Tool::Clip {
                self.clip_edit.target = self
                    .scene
                    .selected()
                    .map_or(crate::undo::ClipTarget::Scene, |cloud| {
                        crate::undo::ClipTarget::Cloud(cloud.key)
                    });
                self.begin_clip_draft(None);
            }
            if let (Tool::Section, Some(section)) = (tool, self.scene.applied_section()) {
                self.section_edit.kind = section.kind;
                self.section_edit.thickness = section.thickness;
            }
        }
        match tool {
            Tool::AlignPairs => self.start_align(),
            Tool::Register => self.start_register(),
            Tool::Georeference => self.start_georef(),
            _ => {}
        }
    }

    /// The viewport's right-click menu, in design order.
    pub(super) fn viewport_menu(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let pixel = self.context_pixel;
        for (label, command) in [
            ("Inspect point", Command::Tool(Tool::Inspect)),
            ("Measure from here", Command::Tool(Tool::Measure)),
            ("Clear selection", Command::ClearSelection),
        ] {
            // The command is Esc's layered cancel; this item only drops the pending selection.
            let state = match command {
                Command::ClearSelection if self.scene.selection.is_none() => {
                    Err("No pending selection")
                }
                _ => self.command_state(command),
            };
            let mut button = egui::Button::new(label);
            if let Some(text) = command.shortcut_text() {
                button = button.shortcut_text(egui::RichText::new(text).color(theme::INK_3));
            }
            let response = ui
                .add_enabled(state.is_ok(), button)
                .on_disabled_hover_text(state.err().unwrap_or_default());
            if response.clicked() {
                self.viewport_action(ctx, command, pixel);
                self.context_pixel = None;
                ui.close();
            }
        }
    }

    /// Runs a viewport menu item; the tool items request the point under the click.
    pub(super) fn viewport_action(
        &mut self,
        ctx: &egui::Context,
        command: Command,
        pixel: Option<[u32; 2]>,
    ) {
        match command {
            Command::ClearSelection => {
                self.clear_pending();
                return;
            }
            Command::Tool(Tool::Measure) => {
                self.run_command(ctx, command);
                // `set_tool` returns early when already measuring, so a pending endpoint stays.
                self.measure.cancel();
                self.measure_missed = false;
            }
            _ => self.run_command(ctx, command),
        }
        if let (Some(engine), Some(pixel)) = (self.engine.as_mut(), pixel) {
            self.inspector.request(engine, pixel);
        }
    }

    /// Delete and Backspace remove the selected clouds while the Clouds panel has focus.
    pub(super) fn clouds_keys(&mut self, ctx: &egui::Context, text_focus: bool, modal: bool) {
        let (press, escape) = ctx.input(|input| {
            (
                input
                    .pointer
                    .any_pressed()
                    .then(|| input.pointer.interact_pos()),
                input.key_pressed(Key::Escape),
            )
        });
        if escape || press.is_some_and(|pos| pos.is_none_or(|pos| !self.clouds_rect.contains(pos)))
        {
            self.clouds_focus = false;
        }
        // Delete stays here with nothing selected: it must not reach pending points.
        if !self.clouds_focus || text_focus || modal {
            return;
        }
        let delete = ctx.input_mut(|input| {
            input.modifiers.matches_exact(Modifiers::NONE)
                && (input.consume_key(Modifiers::NONE, Key::Delete)
                    || input.consume_key(Modifiers::NONE, Key::Backspace))
        });
        if delete {
            self.ask_remove(RemoveTarget {
                clouds: self.scene.selected_clouds.clone(),
                ..Default::default()
            });
        }
    }

    /// Keyboard shortcuts other than Escape; the caller skips this while a modal
    /// is open. With `text_focus` only the palette and the sheet run, so text
    /// fields keep Ctrl A, Z, C, V and X.
    pub(super) fn handle_shortcuts(&mut self, ctx: &egui::Context, text_focus: bool) {
        // Exact modifiers: Shift+E, Alt+F or Shift+1 never fire E, F or 1.
        let pressed = |modifiers: Modifiers, key| {
            ctx.input_mut(|input| {
                input.modifiers.matches_exact(modifiers) && input.consume_key(modifiers, key)
            })
        };
        // Before KEYED, where Enter assigns the last class; unfinished vertices own it.
        if !text_focus && !self.measure.pending.is_empty() && pressed(Modifiers::NONE, Key::Enter) {
            self.measure_finish();
        }
        for &command in KEYED {
            if text_focus
                && !matches!(
                    command,
                    Command::CommandPalette | Command::KeyboardShortcuts
                )
            {
                continue;
            }
            if let Some(shortcut) = command.shortcut() {
                // The native menu owns its key equivalents.
                if self.native_menus && native_shortcut(command) == Some(shortcut) {
                    continue;
                }
                if pressed(shortcut.modifiers, shortcut.logical_key) {
                    match self.command_state(command) {
                        Ok(()) => self.run_command(ctx, command),
                        Err(reason) => self.edit_tool.message = Some(reason.to_owned()),
                    }
                }
            }
        }
        if text_focus {
            return;
        }
        // Shift plus a tool key runs the next member of that tool's group.
        for &(group, members) in RAIL_GROUPS {
            for &key in group.cycle_keys() {
                if pressed(Modifiers::SHIFT, key) {
                    let shown = self.rail_shown[&group];
                    let next = next_in_group(members, shown, |c| self.command_state(c).is_ok());
                    match self.command_state(next) {
                        Ok(()) => {
                            self.run_command(ctx, next);
                            if self.rail_shown.insert(group, next) != Some(next) {
                                self.layout_dirty = true;
                            }
                        }
                        // None is enabled: say why the member after the shown one is not.
                        Err(_) => {
                            let after = next_in_group(members, shown, |_| true);
                            let reason = self.command_state(after).err().unwrap_or_default();
                            self.edit_tool.message = Some(reason.to_owned());
                        }
                    }
                }
            }
        }
        if !self.native_menus && pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) {
            self.run_command(ctx, Command::Redo);
        }
        if pressed(Modifiers::NONE, Key::Backspace)
            && !(self.tool == Tool::Measure && self.measure.pop())
        {
            self.run_command(ctx, Command::DeleteSelection);
        }
        if matches!(self.tool, Tool::AlignPairs | Tool::Register)
            && pressed(Modifiers::NONE, Key::Tab)
        {
            // Tab also asked egui to move the keyboard focus; it cycles Show instead.
            ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
            if let Some(show) = self.session().map(|s| s.next_show()) {
                self.register_show(show);
            }
        }
    }

    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let menus: &[_] = if self.native_menus { &[] } else { MENUS };
        let bar = ui.max_rect();
        let mut menus_end = bar.left();
        let mut search_start = bar.right();
        ui.horizontal_centered(|ui| {
            ui.add_space(theme::MENU_BAR_PADDING);
            let widgets = &mut ui.style_mut().visuals.widgets;
            widgets.inactive.bg_stroke = egui::Stroke::NONE;
            widgets.inactive.weak_bg_fill = theme::NO_FILL;
            lockup(ui, theme::ICON_CHROME, false);
            ui.add_space(theme::MENU_GAP);
            for menu in menus {
                ui.menu_button(menu.title, |ui| {
                    theme::menu_items(ui);
                    for item in menu.items {
                        self.menu_item(ui, &ctx, item);
                    }
                });
            }
            menus_end = ui.cursor().left();
            let search = Command::CommandPalette;
            let key = search.shortcut_text().unwrap_or_default();
            let label = theme::icon_label(icons::MAGNIFYING_GLASS, "Search commands");
            let icon = icon_text(icons::MAGNIFYING_GLASS, theme::ICON_CHROME);
            let spacing = ui.spacing();
            let button_width = |text: egui::WidgetText| {
                let wrap = Some(egui::TextWrapMode::Extend);
                let galley = text.into_galley(ui, wrap, f32::INFINITY, egui::TextStyle::Button);
                galley.size().x + 2.0 * spacing.button_padding.x + spacing.item_spacing.x
            };
            let key_font = egui::FontId::monospace(theme::KBD_TEXT);
            let key_galley = ui
                .painter()
                .layout_no_wrap(key.to_owned(), key_font, theme::INK);
            let key_width = key_galley.size().x + theme::KBD_PADDING.sum().x;
            let room = ui.available_width() - theme::MENU_BAR_PADDING;
            // Narrow windows: the icon alone, then nothing (Ctrl K still
            // works), so search never runs over the menus.
            let compact = room < button_width(label.clone()) + key_width + spacing.item_spacing.x;
            let hidden = room < button_width(icon.clone().into());
            search_start = ui
                .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(theme::MENU_BAR_PADDING);
                    if hidden {
                        return ui.min_rect().left();
                    }
                    let response = if compact {
                        let response = ui
                            .add(egui::Button::new(icon))
                            .on_hover_text(format!("Search commands  {key}"));
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                "Search commands",
                            )
                        });
                        response
                    } else {
                        theme::kbd(ui, key);
                        ui.add(egui::Button::new(label))
                    };
                    if response.clicked() {
                        self.run_command(&ctx, search);
                    }
                    ui.min_rect().left()
                })
                .inner;
        });
        let name = self.scene_name();
        let clouds = self.scene.clouds.len();
        let suffix = format!(
            "· {clouds} {}",
            if clouds == 1 { "cloud" } else { "clouds" }
        );
        let dirty = self.scene.is_dirty();
        let font = egui::FontId::proportional(theme::CHROME_TEXT);
        let painter = ui.painter().clone();
        let width = |text: &str| {
            painter
                .layout_no_wrap(text.to_owned(), font.clone(), theme::INK)
                .size()
                .x
        };
        let gap = ui.spacing().item_spacing.x;
        let suffix_width = width(&suffix) + gap + if dirty { width("●") + gap } else { 0.0 };
        let (left, right) = (menus_end + gap, search_start - gap);
        let name_width = width(&name)
            .min(MAX_TITLE_WIDTH - suffix_width - gap)
            .min(right - left - suffix_width - gap);
        // No room between the menus and search: no title.
        if name_width < width(&name).min(MIN_TITLE_NAME_WIDTH) {
            return;
        }
        let total = name_width + gap + suffix_width;
        let rect = egui::Rect::from_center_size(bar.center(), egui::vec2(total, bar.height()));
        // Centred, unless that would run into the menus or search.
        let rect = rect.translate(egui::vec2((left - rect.left()).max(0.0), 0.0));
        let rect = rect.translate(egui::vec2((right - rect.right()).min(0.0), 0.0));
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                let shown = ui.add_sized(
                    [name_width, bar.height()],
                    egui::Label::new(egui::RichText::new(&name).color(theme::INK)).truncate(),
                );
                if name_width < width(&name) {
                    shown.on_hover_text(&name);
                }
                ui.label(egui::RichText::new(&suffix).color(theme::INK_3));
                if dirty {
                    ui.label(egui::RichText::new("●").color(theme::ACCENT_TEXT))
                        .on_hover_text("Unsaved changes");
                }
            },
        );
    }

    fn menu_item(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, item: &MenuItem) {
        match item {
            MenuItem::Command(command) => {
                let on = *command == Command::TogglePanelIcons && self.dock_icons;
                self.menu_command(ui, ctx, *command, on, None);
            }
            MenuItem::Panels => {
                for panel in super::Panel::MENU {
                    let command = Command::TogglePanel(panel);
                    let state = self.command_state(command);
                    let mut on = self.dock.find_tab(&panel).is_some();
                    let row =
                        egui::Checkbox::new(&mut on, theme::icon_label(panel.icon(), panel.name()));
                    let response = ui
                        .add_enabled(state.is_ok(), row)
                        .on_disabled_hover_text(state.err().unwrap_or_default());
                    if response.changed() {
                        self.run_command(ctx, command);
                    }
                }
            }
            MenuItem::Separator => {
                ui.separator();
            }
            MenuItem::Classes => {
                let enabled = self.scene.selection.is_some();
                let classes = self.class_choices();
                ui.add_enabled_ui(enabled, |ui| {
                    ui.menu_button("Assign to", |ui| {
                        theme::menu_items(ui);
                        for (index, name) in classes {
                            if ui.button(format!("{index} {name}")).clicked() {
                                self.run_command(ctx, Command::AssignClass(index));
                                ui.close();
                            }
                        }
                    });
                })
                .response
                .on_disabled_hover_text("Select points first");
            }
            MenuItem::ColorModes => {
                let current = self.scene.selected().map(|cloud| cloud.view.color);
                ui.menu_button("Color by", |ui| {
                    theme::menu_items(ui);
                    for mode in self.color_choices() {
                        let on = current.is_some_and(|c| {
                            std::mem::discriminant(&c) == std::mem::discriminant(&mode)
                        });
                        self.menu_command(ui, ctx, Command::ColorBy(mode), on, None);
                    }
                });
            }
            MenuItem::Filters => {
                for command in filter_commands() {
                    self.menu_command(ui, ctx, command, false, None);
                }
            }
            MenuItem::Diagnostics => {
                ui.menu_button("Diagnostics", |ui| {
                    theme::menu_items(ui);
                    for command in DIAGNOSTICS {
                        if command == Command::ToggleDebugMode {
                            let mut on = self.dev_log.is_some();
                            if ui.checkbox(&mut on, command.label()).changed() {
                                self.run_command(ctx, command);
                            }
                        } else {
                            self.menu_command(ui, ctx, command, false, None);
                        }
                    }
                });
            }
        }
    }

    /// One menu row: optional icon, label, right-aligned shortcut, the disabled reason on
    /// hover. True when it ran.
    fn menu_command(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        command: Command,
        on: bool,
        icon: Option<&str>,
    ) -> bool {
        let state = self.command_state(command);
        let label = command.label();
        let text = match icon {
            Some(icon) => theme::icon_label(icon, &label),
            None => label.clone().into(),
        };
        let mut button = egui::Button::new(text).selected(on);
        if let Some(text) = command.shortcut_text() {
            button = button.shortcut_text(egui::RichText::new(text).color(theme::INK_3));
        }
        let response = ui.add_enabled(state.is_ok(), button);
        // Screen readers and tests find the row by its label, not the icon glyph.
        if icon.is_some() {
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, state.is_ok(), &label)
            });
        }
        let clicked = response
            .on_disabled_hover_text(state.err().unwrap_or_default())
            .clicked();
        if clicked {
            self.run_command(ctx, command);
            ui.close();
        }
        clicked
    }

    /// One button per group; a group with more than one member has a flyout.
    pub(super) fn tool_rail(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let active = match self.tool {
            Tool::Transform => Command::TransformMode(self.handles.mode),
            Tool::Measure => Command::MeasureMode(self.measure.kind),
            tool => Command::Tool(tool),
        };
        let active_group = group_of(active);
        if let Some(group) = active_group {
            // A keyboard switch has no pointer release to trigger the save.
            if self.rail_shown.insert(group, active) != Some(active) {
                self.layout_dirty = true;
            }
        }
        egui::ScrollArea::vertical()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = theme::RAIL_GAP;
                ui.add_space(theme::RAIL_PADDING);
                for &(group, members) in RAIL_GROUPS {
                    if group == RailGroup::Filters {
                        ui.add_space(theme::RAIL_DIVIDER_GAP);
                        let y = ui.cursor().top();
                        let rect = ui.max_rect();
                        ui.painter().hline(
                            rect.x_range().shrink(theme::RAIL_PADDING),
                            y,
                            egui::Stroke::new(1.0_f32, theme::DIVIDER),
                        );
                        ui.add_space(theme::RAIL_DIVIDER_GAP + 1.0);
                    }
                    let selected = group.is_tool() && active_group == Some(group);
                    self.rail_button(ctx, ui, group, members, selected);
                }
            });
    }

    fn rail_button(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        group: RailGroup,
        members: &[Command],
        selected: bool,
    ) {
        let shown = self.rail_shown[&group];
        let name = shown.label();
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(theme::TOOL_BUTTON, theme::TOOL_BUTTON),
            egui::Sense::click(),
        );
        let state = self.command_state(shown);
        let fill = if selected {
            theme::SELECTED
        } else if response.hovered() && state.is_ok() {
            theme::HOVER
        } else {
            theme::NO_FILL
        };
        let ink = if selected {
            theme::ACCENT_TEXT
        } else if state.is_ok() {
            theme::INK_2
        } else {
            theme::MUTED
        };
        let painter = ui.painter();
        painter.rect_filled(rect, theme::BUTTON_RADIUS, fill);
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            shown.icon().unwrap_or_default(),
            egui::FontId::proportional(theme::ICON_RAIL),
            ink,
        );
        let flyout = members.len() > 1;
        if flyout {
            let corner = rect.max - egui::vec2(3.0, 3.0);
            let leg = theme::GROUP_TRIANGLE;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    corner,
                    corner - egui::vec2(0.0, leg),
                    corner - egui::vec2(leg, 0.0),
                ],
                ink,
                egui::Stroke::NONE,
            ));
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                theme::BUTTON_RADIUS,
                egui::Stroke::new(theme::FOCUS_RING, theme::ACCENT),
                egui::StrokeKind::Inside,
            );
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, state.is_ok(), &name)
        });
        let response = response.on_hover_text(command_tooltip(shown, state, members.len() - 1));
        if !flyout {
            if response.clicked() {
                self.run_command(ctx, shown);
            }
            return;
        }
        // A press held for `GROUP_HOLD` opens the flyout; the release that ends it runs nothing.
        // The press start is kept so the release frame still knows how long it was held.
        let press = response.id.with("press");
        let now = ctx.input(|input| input.time);
        let down = response.is_pointer_button_down_on();
        let kept = ctx.data_mut(|data| data.remove_temp::<f64>(press));
        let start = if down {
            ctx.input(|input| input.pointer.press_start_time())
        } else {
            kept
        };
        let held = start.is_some_and(|start| now - start >= theme::GROUP_HOLD);
        if let (true, Some(start)) = (down, start) {
            ctx.data_mut(|data| data.insert_temp(press, start));
            if !held {
                let left = theme::GROUP_HOLD - (now - start);
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
            }
        }
        let zone = egui::Rect::from_min_max(rect.max - egui::vec2(10.0, 10.0), rect.max);
        let in_zone = response
            .interact_pointer_pos()
            .is_some_and(|pos| zone.contains(pos));
        let clicked = response.clicked();
        let open =
            response.secondary_clicked() || (held && (down || clicked)) || (clicked && in_zone);
        if clicked && !held && !in_zone {
            self.run_command(ctx, shown);
        }
        let popup = Popup::from_response(&response)
            .open_memory(None)
            .align(egui::RectAlign::RIGHT_START)
            .gap(4.0)
            .width(FLYOUT_WIDTH)
            .style(egui::containers::menu::menu_style)
            .frame(theme::popover_frame());
        let id = popup.get_id();
        if open {
            Popup::open_id(ctx, id);
        }
        popup.show(|ui| {
            theme::menu_items(ui);
            ui.set_min_width(FLYOUT_WIDTH - 2.0 * theme::POPOVER_PADDING as f32 - 2.0);
            for &member in members {
                let row = ui.horizontal(|ui| {
                    // The dot column: the shown member's dot is painted once the row is laid out.
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                        if self.menu_command(ui, ctx, member, false, member.icon()) {
                            self.rail_shown.insert(group, member);
                        }
                    });
                });
                if member == shown {
                    let rect = row.response.rect;
                    let centre = egui::pos2(rect.left() + 3.0, rect.center().y);
                    ui.painter().circle_filled(centre, 3.0, theme::ACCENT);
                }
            }
        });
        // The click that opened the flyout must not also close it.
        if open {
            Popup::open_id(ctx, id);
        }
    }

    /// The active tool's name, hint and settings, 40 high under the menu bar.
    pub(super) fn options_bar(&mut self, ui: &mut egui::Ui) {
        let bottom = ui.clip_rect().bottom() - 0.5;
        ui.painter().hline(
            ui.clip_rect().x_range(),
            bottom,
            egui::Stroke::new(1.0_f32, theme::DIVIDER),
        );
        let mut retune = false;
        ui.horizontal_centered(|ui| {
            ui.add_space(theme::OPTIONS_BAR_LEAD);
            let command = Command::Tool(self.tool);
            ui.label(
                icon_text(command.icon().unwrap_or_default(), theme::ICON_CHROME)
                    .color(theme::INK_2),
            );
            ui.label(
                egui::RichText::new(command.label())
                    .size(theme::CHROME_TEXT)
                    .family(egui::FontFamily::Name(theme::SEMIBOLD.into()))
                    .color(theme::INK),
            );
            if self.tool == Tool::Register {
                self.step_bar(ui);
            }
            ui.label(
                egui::RichText::new(self.tool_hint())
                    .size(theme::CHROME_TEXT)
                    .color(theme::INK_3),
            );
            if self.tool == Tool::Transform {
                ui.separator();
                for mode in [TransformMode::Move, TransformMode::Rotate] {
                    let name = Command::TransformMode(mode).label();
                    ui.selectable_value(&mut self.handles.mode, mode, name);
                }
            }
            if self.tool == Tool::Measure {
                ui.separator();
                for kind in MeasureKind::ALL {
                    let command = Command::MeasureMode(kind);
                    if ui
                        .selectable_label(self.measure.kind == kind, command.label())
                        .clicked()
                    {
                        self.run_command(&ui.ctx().clone(), command);
                    }
                }
                ui.separator();
                use cirrus_core::snap::SnapMode;
                let name = |mode: Option<SnapMode>| match mode {
                    None => "Nearest point",
                    Some(SnapMode::Plane) => "Plane",
                    Some(SnapMode::Intersection) => "Plane intersection",
                };
                egui::ComboBox::from_label("Snap to")
                    .selected_text(name(self.measure.snap))
                    .show_ui(ui, |ui| {
                        for mode in [None, Some(SnapMode::Plane), Some(SnapMode::Intersection)] {
                            ui.selectable_value(&mut self.measure.snap, mode, name(mode));
                        }
                    });
                if self.measure.snap.is_some() {
                    ui.label("Radius");
                    theme::with_mono_numbers(ui, |ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.measure.radius)
                                .range(0.01..=1.0)
                                .speed(0.01)
                                .fixed_decimals(3),
                        )
                    });
                }
            }
            if self.tool == Tool::Section {
                self.section_options(ui);
            }
            if self.tool == Tool::Plane {
                ui.separator();
                ui.label(format!("{} of 3 points", self.edit_tool.picks.len()));
                ui.label("Thickness ±");
                let field = theme::with_mono_numbers(ui, |ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.edit_tool.tolerance)
                            .range(0.0001..=f64::MAX)
                            .speed(0.001),
                    )
                });
                retune = field.drag_stopped() || field.lost_focus();
            }
        });
        if retune {
            self.retune_plane();
        }
    }

    pub(super) fn scene_panel(&mut self, ui: &mut egui::Ui) {
        let mut cancel = None;
        // The export and the refine have their own status line and popover row.
        for (job, status) in self
            .jobs
            .iter()
            .filter(|(job, _)| **job < super::CLUTTER_JOB)
        {
            ui.add(egui::Label::new(&status.name).truncate())
                .on_hover_text(&status.message);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, true, icons::X, "Cancel opening").clicked() {
                        cancel = Some(*job);
                    }
                    ui.label(theme::mono(
                        match status.fraction {
                            Some(fraction) => format!("Converting · {:.0}%", fraction * 100.0),
                            None => "Opening · no estimate yet".to_owned(),
                        },
                        theme::COUNT_TEXT,
                    ))
                    .on_hover_text(&status.message);
                    progress_bar(ui, status.fraction);
                });
            });
        }
        if let Some(job) = cancel {
            self.cancel_job(job);
        }
        let mut out = TreeOut {
            renaming: self.renaming.take(),
            ..Default::default()
        };
        self.clouds_rect = ui.max_rect();
        self.tree_rows(ui, &self.scene.tree.roots, 0, &mut out);
        // The empty space below the last row drops at the end of the top level.
        let rest = egui::Rect::from_min_max(ui.cursor().min, ui.max_rect().max);
        let rest = ui.interact(rest, ui.id().with("tree end"), egui::Sense::hover());
        drop_target(ui, &rest, None, None, &mut out);
        self.renaming = out.renaming;
        if let Some((key, name)) = out.cloud_name {
            if let Some(cloud) = self.scene.clouds.iter_mut().find(|c| c.key == key) {
                cloud.name = name;
                self.scene.mark_dirty();
            }
        }
        if let Some((node, to)) = out.drop {
            self.drop_rows(node, to);
        }
        self.clouds_focus |= out.focus;
        match out.missing {
            Some((id, true)) => {
                let ctx = ui.ctx().clone();
                self.start_picker(&ctx, DialogKind::Relink { id });
            }
            Some((id, false)) => self.ask_remove(RemoveTarget {
                clouds: Vec::new(),
                unresolved: vec![id],
            }),
            None => {}
        }
        for (key, visible) in out.visibility {
            if let Err(error) = self.scene.set_visible(key, visible) {
                self.transient_error = Some(error);
            }
        }
        if let Some((id, action)) = out.folder {
            self.folder_action(ui.ctx(), id, action);
        }
        let Some((key, action)) = out.action else {
            return;
        };
        self.last_folder = None;
        match action {
            RowAction::Close => {
                return self.ask_remove(RemoveTarget {
                    clouds: vec![key],
                    unresolved: Vec::new(),
                })
            }
            RowAction::Toggle => return self.scene.toggle_selected(key),
            RowAction::Merge => {
                let ctx = ui.ctx().clone();
                return self.run_command(&ctx, Command::MergeClouds);
            }
            _ => self.scene.select_only(key),
        }
        match action {
            RowAction::Fit => {
                let ctx = ui.ctx().clone();
                self.run_command(&ctx, Command::FitSelected);
            }
            RowAction::Clone => {
                let ctx = ui.ctx().clone();
                self.run_command(&ctx, Command::CloneCloud);
            }
            RowAction::SplitByClass => {
                let ctx = ui.ctx().clone();
                self.run_command(&ctx, Command::SplitByClass);
            }
            RowAction::SplitByRange => self.open_range_split(),
            RowAction::SplitBySource => {
                let ctx = ui.ctx().clone();
                self.open_source_split(&ctx);
            }
            RowAction::Export => {
                let ctx = ui.ctx().clone();
                self.run_command(&ctx, Command::ExportLas);
                if let Some(id) = self.scene.selected().map(|c| c.persistent_cloud_id) {
                    self.export_dialog.clouds = vec![id];
                }
            }
            RowAction::Rebuild => self.rebuild_selected_cloud(),
            RowAction::Reference => {
                if let Some(id) = self.scene.selected().map(|c| c.persistent_cloud_id) {
                    self.scene.set_reference(id);
                }
            }
            RowAction::Select | RowAction::Toggle | RowAction::Close | RowAction::Merge => {}
        }
    }

    /// Draws `nodes` and, inside open folders, their children.
    fn tree_rows(&self, ui: &mut egui::Ui, nodes: &[TreeNode], depth: usize, out: &mut TreeOut) {
        let indent = depth as f32 * TREE_INDENT;
        for node in nodes {
            let node_ref = node.node_ref();
            // The drag sense sits under the row's own widgets, so their clicks
            // still work; `Ui::dnd_drag_source` would cover them.
            let row = ui
                .scope_builder(
                    egui::UiBuilder::new()
                        .id_salt(("tree row", node_ref))
                        .sense(egui::Sense::drag()),
                    |ui| {
                        // Selectable text would take the drag.
                        ui.style_mut().interaction.selectable_labels = false;
                        match node {
                            TreeNode::Cloud(id) => {
                                if let Some(cloud) = self
                                    .scene
                                    .clouds
                                    .iter()
                                    .find(|c| c.persistent_cloud_id == *id)
                                {
                                    self.cloud_row(ui, cloud, indent, out);
                                } else if let Some(saved) =
                                    self.unresolved_clouds.iter().find(|s| s.id == *id)
                                {
                                    self.unresolved_row(ui, saved, indent, out);
                                }
                            }
                            TreeNode::Folder(folder) => self.folder_row(ui, folder, indent, out),
                        }
                    },
                )
                .response;
            if row.dragged() {
                egui::DragAndDrop::set_payload(ui.ctx(), node_ref);
            }
            let first_child = match node {
                TreeNode::Folder(folder) if folder.open => {
                    folder.children.first().map(TreeNode::node_ref)
                }
                _ => None,
            };
            drop_target(ui, &row, Some(node_ref), first_child, out);
            if let TreeNode::Folder(folder) = node {
                if folder.open {
                    self.tree_rows(ui, &folder.children, depth + 1, out);
                }
            }
        }
    }

    /// Moves a dragged row; a refused move shows why.
    fn drop_rows(&mut self, node: NodeRef, to: DropAt) {
        match self.scene.tree.move_node(node, to) {
            Ok(()) => self.scene.mark_dirty(),
            Err(error) => self.transient_error = Some(error.to_owned()),
        }
    }

    fn cloud_row(&self, ui: &mut egui::Ui, cloud: &CloudState, indent: f32, out: &mut TreeOut) {
        let key = cloud.key;
        let selected = self.scene.is_selected(key);
        let visible = cloud.view.visible;
        let shown = self.scene.shown(cloud);
        let fill = if selected {
            theme::SELECTED
        } else {
            theme::NO_FILL
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(theme::ROW_RADIUS)
            .inner_margin(theme::ROW_MARGIN)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    let (icon, hint) = if visible {
                        (icons::EYE, "Hide")
                    } else {
                        (icons::EYE_SLASH, "Show")
                    };
                    if icon_button(ui, true, icon, hint).clicked() {
                        out.visibility.push((key, !visible));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.rect_contains_pointer(ui.max_rect()) {
                            let trash = icon_button(ui, true, icons::TRASH, "Remove from scene");
                            trash.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    "Remove from scene",
                                )
                            });
                            if trash.clicked() {
                                out.action = Some((key, RowAction::Close));
                            }
                        } else {
                            // Keeps the name's id, and so its open context menu,
                            // the same whether or not the trash is shown.
                            ui.skip_ahead_auto_ids(1);
                        }
                        let dim = if shown { theme::INK_3 } else { theme::MUTED };
                        ui.label(
                            theme::mono(format_points(cloud.metadata.points), theme::COUNT_TEXT)
                                .color(dim),
                        );
                        if let Some(part) = &cloud.part {
                            let tip =
                                format!("Part of {}, saved only in the scene", part.source_name);
                            let icon = ui.colored_label(dim, icons::PUZZLE_PIECE);
                            icon.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &tip)
                            });
                            icon.on_hover_text(tip);
                        }
                        if let Some(error) = self.cloud_errors.get(&key) {
                            ui.colored_label(ui.visuals().error_fg_color, icons::WARNING)
                                .on_hover_text(error);
                        } else if self.awaiting_first_draw.contains(&key) {
                            ui.small("Loading");
                        }
                        let changed = self
                            .scene
                            .measurements
                            .iter()
                            .flat_map(|measurement| &measurement.points)
                            .any(|end| {
                                end.persistent_cloud_id == cloud.persistent_cloud_id
                                    && !end
                                        .source_identity
                                        .same_content(&cloud.source_identity)
                            });
                        if changed {
                            ui.colored_label(ui.visuals().warn_fg_color, icons::LINK_BREAK)
                                .on_hover_text(
                                    "Source changed since its measurements were taken; they stay unavailable",
                                );
                        }
                        ui.with_layout(
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                let node = NodeRef::Cloud(cloud.persistent_cloud_id);
                                if let Some((_, name)) =
                                    out.renaming.as_mut().filter(|(at, _)| *at == node)
                                {
                                    let field = ui.add(
                                        egui::TextEdit::singleline(name)
                                            .desired_width(ui.available_width()),
                                    );
                                    if field.lost_focus() {
                                        let name = name.trim().to_owned();
                                        out.renaming = None;
                                        if !name.is_empty()
                                            && !ui.input(|input| input.key_pressed(Key::Escape))
                                        {
                                            out.cloud_name = Some((key, name));
                                        }
                                    } else {
                                        field.request_focus();
                                    }
                                    return;
                                }
                                let mut name = egui::RichText::new(&cloud.name)
                                    .color(if shown { theme::INK } else { theme::MUTED });
                                if selected {
                                    name = name.family(egui::FontFamily::Name(
                                        theme::SEMIBOLD.into(),
                                    ));
                                }
                                let row = ui
                                    .add(egui::Label::new(name).truncate().sense(egui::Sense::click()))
                                    .on_hover_text(format!(
                                        "{}\n{} points\n{}\nShift or Ctrl click adds or removes · double-click fits · right-click for more",
                                        cloud.name,
                                        cloud.metadata.points,
                                        cloud.output_path.display()
                                    ));
                                if row.double_clicked() && shown {
                                    out.action = Some((key, RowAction::Fit));
                                } else if row.clicked() {
                                    out.focus = true;
                                    let modifiers = super::click_modifiers(ui.ctx());
                                    let toggle = modifiers.shift || modifiers.command;
                                    out.action = Some((
                                        key,
                                        if toggle { RowAction::Toggle } else { RowAction::Select },
                                    ));
                                }
                                row.context_menu(|ui| {
                                    if ui
                                        .add_enabled(
                                            shown,
                                            egui::Button::new(theme::icon_label(
                                                icons::CORNERS_OUT,
                                                "Fit",
                                            ))
                                            .shortcut_text("F"),
                                        )
                                        .on_disabled_hover_text("Show the cloud to fit it")
                                        .clicked()
                                    {
                                        out.action = Some((key, RowAction::Fit));
                                    }
                                    if ui
                                        .button(theme::icon_label(icons::PENCIL_SIMPLE, "Rename"))
                                        .clicked()
                                    {
                                        out.renaming = Some((node, cloud.name.clone()));
                                    }
                                    let clone = self.clone_reason(cloud.persistent_cloud_id);
                                    if ui
                                        .add_enabled(
                                            clone.is_ok(),
                                            egui::Button::new(theme::icon_label(icons::COPY, "Clone")),
                                        )
                                        .on_disabled_hover_text(clone.err().unwrap_or_default())
                                        .clicked()
                                    {
                                        out.action = Some((key, RowAction::Clone));
                                    }
                                    let split = self.split_reason(cloud.persistent_cloud_id);
                                    if ui
                                        .add_enabled(
                                            split.is_ok(),
                                            egui::Button::new(theme::icon_label(
                                                icons::ARROWS_SPLIT,
                                                "Split by class…",
                                            )),
                                        )
                                        .on_disabled_hover_text(split.err().unwrap_or_default())
                                        .clicked()
                                    {
                                        out.action = Some((key, RowAction::SplitByClass));
                                    }
                                    if let Some((field, range)) =
                                        self.range_reason(cloud.persistent_cloud_id)
                                    {
                                        if ui
                                            .add_enabled(
                                                range.is_ok(),
                                                egui::Button::new(theme::icon_label(
                                                    icons::ARROWS_SPLIT,
                                                    &format!("Split by range of {field}…"),
                                                )),
                                            )
                                            .on_disabled_hover_text(range.err().unwrap_or_default())
                                            .clicked()
                                        {
                                            out.action = Some((key, RowAction::SplitByRange));
                                        }
                                    }
                                    if super::split_by::source_labels(cloud).is_some()
                                        && ui
                                            .add_enabled(
                                                split.is_ok(),
                                                egui::Button::new(theme::icon_label(
                                                    icons::ARROWS_SPLIT,
                                                    "Split by source",
                                                )),
                                            )
                                            .on_disabled_hover_text(split.err().unwrap_or_default())
                                            .clicked()
                                    {
                                        out.action = Some((key, RowAction::SplitBySource));
                                    }
                                    if selected && self.scene.selected_clouds.len() > 1 {
                                        let merge = self.command_state(Command::MergeClouds);
                                        if ui
                                            .add_enabled(
                                                merge.is_ok(),
                                                egui::Button::new(theme::icon_label(
                                                    icons::ARROWS_MERGE,
                                                    &format!(
                                                        "Merge {} clouds…",
                                                        self.scene.selected_clouds.len()
                                                    ),
                                                )),
                                            )
                                            .on_disabled_hover_text(merge.err().unwrap_or_default())
                                            .clicked()
                                        {
                                            out.action = Some((key, RowAction::Merge));
                                        }
                                    }
                                    if ui
                                        .button(theme::icon_label(icons::EXPORT, "Export…"))
                                        .clicked()
                                    {
                                        out.action = Some((key, RowAction::Export));
                                    }
                                    if ui
                                        .button(theme::icon_label(icons::EYE, "Show only this"))
                                        .clicked()
                                    {
                                        out.visibility.extend(
                                            self.scene
                                                .clouds
                                                .iter()
                                                .map(|other| (other.key, other.key == key)),
                                        );
                                    }
                                    if ui
                                        .add_enabled(
                                            visible,
                                            egui::Button::new(theme::icon_label(
                                                icons::EYE_SLASH,
                                                "Hide",
                                            )),
                                        )
                                        .clicked()
                                    {
                                        out.visibility.push((key, false));
                                    }
                                    let rebuild = rebuild_source(&cloud.metadata.sources);
                                    let hint = match &rebuild {
                                        Ok(_) => "Close every cloud using this cache and convert it again",
                                        Err(reason) => reason.as_str(),
                                    };
                                    if ui
                                        .add_enabled(
                                            rebuild.is_ok(),
                                            egui::Button::new(theme::icon_label(
                                                icons::ARROWS_CLOCKWISE,
                                                "Rebuild cache",
                                            )),
                                        )
                                        .on_hover_text(hint)
                                        .on_disabled_hover_text(hint)
                                        .clicked()
                                    {
                                        out.action = Some((key, RowAction::Rebuild));
                                    }
                                    if ui
                                        .add_enabled(
                                            self.scene.reference_id() != Some(cloud.persistent_cloud_id),
                                            egui::Button::new(theme::icon_label(
                                                icons::FLAG,
                                                "Use as reference",
                                            )),
                                        )
                                        .clicked()
                                    {
                                        out.action = Some((key, RowAction::Reference));
                                    }
                                    ui.separator();
                                    if ui
                                        .button(
                                            theme::icon_label(icons::X, "Remove from scene")
                                                .color(theme::ERROR),
                                        )
                                        .clicked()
                                    {
                                        out.action = Some((key, RowAction::Close));
                                    }
                                });
                            },
                        );
                    });
                });
            });
    }

    /// A saved cloud not open yet: queued, or missing with relink and remove.
    fn unresolved_row(&self, ui: &mut egui::Ui, saved: &CloudDto, indent: f32, out: &mut TreeOut) {
        // Still opening: its job row above shows progress.
        if self.scene_opens.values().any(|id| *id == saved.id) {
            return;
        }
        // Waiting for its turn to open: not missing yet.
        if self.scene_queue.iter().any(|(id, _)| *id == saved.id) {
            ui.horizontal(|ui| {
                ui.add_space(indent);
                ui.add(egui::Spinner::new());
                ui.label(&saved.name).on_hover_text(&saved.output_path);
                ui.small("Queued");
            });
            return;
        }
        theme::banner_frame(theme::WARNING_FILL, theme::WARNING)
            .outer_margin(egui::Margin {
                left: indent as i8,
                ..egui::Margin::ZERO
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let warning = |text: &str| egui::RichText::new(text).color(theme::WARNING);
                    ui.label(warning(icons::WARNING));
                    ui.label(warning(&format!("{} was moved or renamed", saved.name)))
                        .on_hover_text(&saved.output_path);
                });
                ui.label(
                    egui::RichText::new(
                        "Relink its .octree folder to keep its edits and measurements.",
                    )
                    .small()
                    .color(theme::INK_2),
                );
                ui.horizontal(|ui| {
                    if ui.button("Relink…").clicked() {
                        out.missing = Some((saved.id, true));
                    }
                    if ui
                        .button(egui::RichText::new("Remove from scene").color(theme::ERROR))
                        .on_hover_text("Also removes its measurements")
                        .clicked()
                    {
                        out.missing = Some((saved.id, false));
                    }
                });
            });
    }

    fn folder_row(&self, ui: &mut egui::Ui, folder: &Folder, indent: f32, out: &mut TreeOut) {
        let id = folder.id;
        let keys = self.folder_keys(id);
        let selected = if keys.is_empty() {
            self.last_folder == Some(id)
        } else {
            keys.iter().all(|key| self.scene.is_selected(*key))
        };
        let fill = if selected {
            theme::SELECTED
        } else {
            theme::NO_FILL
        };
        // The row background, under the name, arrow and eye: a double-click fits.
        let row = ui
            .scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| {
            egui::Frame::new()
                .fill(fill)
                .corner_radius(theme::ROW_RADIUS)
                .inner_margin(theme::ROW_MARGIN)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.add_space(indent);
                        let (arrow, hint) = if folder.open {
                            (icons::CARET_DOWN, "Collapse")
                        } else {
                            (icons::CARET_RIGHT, "Expand")
                        };
                        if icon_button(ui, true, arrow, hint).clicked() {
                            out.folder = Some((id, FolderAction::Open));
                        }
                        let (eye, hint) = if folder.visible {
                            (icons::EYE, "Hide folder")
                        } else {
                            (icons::EYE_SLASH, "Show folder")
                        };
                        let eye = icon_button(ui, true, eye, hint);
                        eye.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint)
                        });
                        if eye.clicked() {
                            out.folder = Some((id, FolderAction::Eye));
                        }
                        if let Some((_, name)) = out.renaming.as_mut().filter(|(at, _)| *at == NodeRef::Folder(id)) {
                            let field = ui.add(
                                egui::TextEdit::singleline(name).desired_width(ui.available_width()),
                            );
                            if field.lost_focus() {
                                let name = name.trim().to_owned();
                                out.renaming = None;
                                if !name.is_empty() && !ui.input(|input| input.key_pressed(Key::Escape)) {
                                    out.folder = Some((id, FolderAction::Name(name)));
                                }
                            } else {
                                field.request_focus();
                            }
                            return;
                        }
                        let mut name = egui::RichText::new(&folder.name).color(if folder.visible {
                            theme::INK
                        } else {
                            theme::MUTED
                        });
                        if selected {
                            name = name.family(egui::FontFamily::Name(theme::SEMIBOLD.into()));
                        }
                        let row = ui
                            .add(egui::Label::new(name).truncate().sense(egui::Sense::click()))
                            .on_hover_text(format!(
                                "{}\nClick selects its clouds · Shift or Ctrl click adds or removes · double-click renames · right-click for more",
                                folder.name
                            ));
                        if row.double_clicked() {
                            out.renaming = Some((NodeRef::Folder(id), folder.name.clone()));
                        } else if row.clicked() {
                            out.focus = true;
                            let modifiers = super::click_modifiers(ui.ctx());
                            out.folder = Some((id, FolderAction::Select(modifiers.shift || modifiers.command)));
                        }
                        row.context_menu(|ui| {
                            if ui
                                .button(theme::icon_label(icons::PENCIL_SIMPLE, "Rename"))
                                .clicked()
                            {
                                out.renaming = Some((NodeRef::Folder(id), folder.name.clone()));
                            }
                            if ui
                                .button(theme::icon_label(icons::FOLDER_MINUS, "Remove folder"))
                                .on_hover_text("Its contents move up one level")
                                .clicked()
                            {
                                out.folder = Some((id, FolderAction::Remove));
                            }
                            let merge = self.merge_folder_reason(id);
                            if ui
                                .add_enabled(
                                    merge.is_ok(),
                                    egui::Button::new(theme::icon_label(
                                        icons::ARROWS_MERGE,
                                        "Merge clouds in folder…",
                                    )),
                                )
                                .on_disabled_hover_text(merge.err().unwrap_or_default())
                                .clicked()
                            {
                                out.folder = Some((id, FolderAction::Merge));
                            }
                            ui.separator();
                            if ui
                                .button(
                                    theme::icon_label(icons::X, "Remove clouds in folder…")
                                        .color(theme::ERROR),
                                )
                                .clicked()
                            {
                                out.folder = Some((id, FolderAction::RemoveClouds));
                            }
                        });
                    });
                });
            })
            .response;
        if row.double_clicked() && selected {
            out.folder = Some((id, FolderAction::Fit));
        } else if row.clicked() {
            out.focus = true;
            let modifiers = super::click_modifiers(ui.ctx());
            out.folder = Some((
                id,
                FolderAction::Select(modifiers.shift || modifiers.command),
            ));
        }
    }

    /// The open clouds inside the folder, subfolders included, in tree order.
    fn folder_keys(&self, id: FolderId) -> Vec<CloudKey> {
        self.scene
            .tree
            .clouds_in(id)
            .into_iter()
            .filter_map(|cloud| {
                self.scene
                    .clouds
                    .iter()
                    .find(|c| c.persistent_cloud_id == cloud)
                    .map(|c| c.key)
            })
            .collect()
    }

    /// Folder operations mark the scene dirty; they are not undoable.
    fn folder_action(&mut self, ctx: &egui::Context, id: FolderId, action: FolderAction) {
        match action {
            FolderAction::Fit => return self.run_command(ctx, Command::FitSelected),
            FolderAction::Select(toggle) => {
                let keys = self.folder_keys(id);
                self.scene.select_clouds(&keys, toggle);
                self.last_folder = Some(id);
                return;
            }
            FolderAction::RemoveClouds => {
                let unresolved = self
                    .scene
                    .tree
                    .clouds_in(id)
                    .into_iter()
                    .filter(|cloud| self.unresolved_clouds.iter().any(|s| s.id == *cloud))
                    .collect();
                return self.ask_remove(RemoveTarget {
                    clouds: self.folder_keys(id),
                    unresolved,
                });
            }
            FolderAction::Merge => return self.merge_folder(id),
            FolderAction::Remove => self.scene.tree.remove_folder(id),
            FolderAction::Eye | FolderAction::Open | FolderAction::Name(_) => {
                let Some(folder) = self.scene.tree.folder_mut(id) else {
                    return;
                };
                match action {
                    FolderAction::Eye => folder.visible = !folder.visible,
                    FolderAction::Open => folder.open = !folder.open,
                    FolderAction::Name(name) => folder.name = name,
                    _ => {}
                }
            }
        }
        self.scene.mark_dirty();
    }

    /// The header's New folder: wraps the selected clouds, then edits its name.
    pub(super) fn new_folder(&mut self) {
        let selected: Vec<u64> = self
            .scene
            .selected_states()
            .iter()
            .map(|cloud| cloud.persistent_cloud_id)
            .collect();
        let mut containing = self.scene.tree.order();
        containing.retain(|id| selected.contains(id));
        let id = self.scene.tree.new_folder("New folder", &containing);
        self.scene.mark_dirty();
        self.renaming = Some((NodeRef::Folder(id), "New folder".to_owned()));
    }

    /// The selection's count and actions, shown in the floating bar.
    pub(super) fn selection_actions(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some((count, refining)) = self.selection_count() {
            ui.label(theme::mono(count, theme::CHROME_TEXT));
            if let (Some(refining), Some(id)) = (refining, self.scene.selection) {
                ui.label(egui::RichText::new(refining).color(theme::INK_3));
                let fraction = self.refining_percent(id) as f32 / 100.0;
                ui.allocate_ui(
                    egui::vec2(theme::SELECTION_PROGRESS_WIDTH, theme::PROGRESS_HEIGHT),
                    |ui| progress_bar(ui, Some(fraction)),
                );
            }
        }
        let last = self.edit_tool.last_class.and_then(|class| {
            self.scene
                .classes
                .entries()
                .find(|entry| entry.index == class)
                .map(|entry| entry.name.clone())
        });
        let mut command = None;
        let mut split = false;
        ui.horizontal(|ui| {
            if ui.button("Delete").on_hover_text("Delete  Del").clicked() {
                command = Some(Command::DeleteSelection);
            }
            if let Some(name) = last {
                if ui
                    .button(format!("Assign to {name}"))
                    .on_hover_text("Assign  Enter")
                    .clicked()
                {
                    command = Some(Command::AssignLastClass);
                }
            }
            ui.menu_button(format!("Assign to {}", icons::CARET_DOWN), |ui| {
                for entry in self
                    .scene
                    .classes
                    .entries()
                    .filter(|entry| entry.index < 256)
                {
                    if ui.button(&entry.name).clicked() {
                        command = Some(Command::AssignClass(entry.index));
                        ui.close();
                    }
                }
            });
            if ui.button("New class…").clicked() {
                command = Some(Command::NewClassFromSelection);
            }
            let state = self.split_state();
            if ui
                .add_enabled(state.is_ok(), egui::Button::new("Split"))
                .on_hover_text(
                    "Move the selected points into a new cloud on the same cache: they are \
                     deleted here and no file is written (Ctrl+Z undoes both)",
                )
                .on_disabled_hover_text(state.err().unwrap_or_default())
                .clicked()
            {
                split = true;
            }
            if ui.button("Clear").on_hover_text("Clear  Esc").clicked() {
                command = Some(Command::ClearSelection);
            }
        });
        if let Some(command) = command {
            self.run_command(&ctx, command);
        }
        if split {
            self.split_selection();
        }
    }

    /// The selection's actions floating above the view bar.
    pub(super) fn selection_bar(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        // While registering the pending selection is the region, not an edit.
        // The Select window carries the actions in the Lasso and Plane tools.
        if self.scene.selection.is_none()
            || matches!(self.tool, Tool::Register | Tool::Lasso | Tool::Plane)
        {
            return;
        }
        egui::Area::new(egui::Id::new("selection_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(viewport.center_bottom() - egui::vec2(0.0, theme::SELECTION_BAR_LIFT))
            .movable(false)
            .show(ctx, |ui| {
                theme::popover_frame().show(ui, |ui| self.selection_actions(ui));
            });
    }

    pub(super) fn inspector(&mut self, ui: &mut egui::Ui) {
        if let Some((count, refining)) = self.selection_count() {
            ui.label(theme::label_caps("Pending selection"));
            ui.label(theme::mono(count, theme::CHROME_TEXT));
            if let Some(refining) = refining {
                ui.label(egui::RichText::new(refining).color(theme::INK_3));
            }
            ui.label(
                egui::RichText::new("Not applied yet · survives orbit and tool switches")
                    .small()
                    .color(theme::INK_3),
            );
            ui.separator();
        }
        self.plane_fit_section(ui);
        let section = self
            .scene
            .applied_section()
            .or_else(|| {
                (self.tool == Tool::Section)
                    .then(|| self.scene.sections.last())
                    .flatten()
            })
            .cloned();
        if let Some(mut section) = section {
            let (id, thickness, points) = (section.id, section.thickness, section.points);
            let name = section.name.clone();
            let kind = match section.kind {
                crate::section::SectionKind::Horizontal => "horizontal",
                crate::section::SectionKind::Vertical => "vertical",
            };
            let points = points.map_or("—".to_owned(), |n| {
                format!("{} pts", super::format_count(n))
            });
            ui.label(theme::label_caps("Section"));
            ui.label(theme::mono(
                format!("{name} · {kind} · {thickness:.3} m · {points}"),
                theme::CHROME_TEXT,
            ));
            if ui.button("Look along section").clicked() {
                self.scene.look_along(id, self.viewport);
            }
            let (tolerance, min_length) = (section.tolerance, section.min_length);
            ui.horizontal(|ui| {
                ui.label("Tolerance");
                ui.add(
                    egui::DragValue::new(&mut section.tolerance)
                        .speed(0.001)
                        .range(0.001..=1.0)
                        .suffix(" m"),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Min length");
                ui.add(
                    egui::DragValue::new(&mut section.min_length)
                        .speed(0.001)
                        .range(0.0..=10.0)
                        .suffix(" m"),
                );
            });
            if (section.tolerance, section.min_length) != (tolerance, min_length) {
                self.scene.update_section(section);
            }
            let state = self.section_job_state();
            let fit = ui.add_enabled(state.is_ok(), egui::Button::new("Fit lines"));
            if let Err(reason) = state {
                fit.on_disabled_hover_text(reason);
            } else if fit.clicked() {
                self.start_fit_lines(ui.ctx(), id);
            }
            let export = Command::ExportSection;
            let state = self.command_state(export);
            let button = ui.add_enabled(state.is_ok(), egui::Button::new(export.label()));
            if let Err(reason) = state {
                button.on_disabled_hover_text(reason);
            } else if button.clicked() {
                self.run_command(ui.ctx(), export);
            }
            ui.separator();
        }
        let tool = self.tool;
        let open_with = |section| (self.tool_changed && tool == section).then_some(true);
        let (open_transform, open_clip) = (open_with(Tool::Transform), open_with(Tool::Clip));
        let Some(cloud) = self.scene.selected() else {
            let selected = self.scene.selected_states();
            if self.scene.clouds.is_empty() {
                ui.label("Open a cloud to view its properties");
            } else if selected.is_empty() {
                ui.label("Select a cloud to view its properties");
            } else {
                ui.label(
                    egui::RichText::new(format!("{} clouds selected", selected.len()))
                        .size(theme::NAME_TEXT)
                        .family(egui::FontFamily::Name(theme::SEMIBOLD.into()))
                        .color(theme::INK),
                );
                for cloud in selected {
                    ui.label(egui::RichText::new(&cloud.name).color(theme::INK_2));
                }
                ui.label(
                    egui::RichText::new(
                        "Move or rotate them together with the Transform tool (T). Select one cloud to edit its values.",
                    )
                    .small()
                    .color(theme::INK_3),
                );
            }
            return;
        };
        let key = cloud.key;

        ui.label(
            egui::RichText::new(&cloud.name)
                .size(theme::NAME_TEXT)
                .family(egui::FontFamily::Name(theme::SEMIBOLD.into()))
                .color(theme::INK),
        );
        if let Some(file) = rebuild_source(&cloud.metadata.sources)
            .ok()
            .and_then(|source| source.file_name().map(|f| f.to_string_lossy().into_owned()))
        {
            ui.label(egui::RichText::new(file).color(theme::INK_3));
        }
        egui::CollapsingHeader::new("Info")
            .default_open(true)
            .show(ui, |ui| {
                let [min, max] = crate::scene::extent(cloud);
                let spacing = format!("{:.3}", cloud.metadata.spacing);
                for (name, value) in [
                    ("Points", format_count(cloud.metadata.points)),
                    ("Min", format!("{min:.3?}")),
                    ("Max", format!("{max:.3?}")),
                    ("Spacing", spacing),
                ] {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(name);
                        ui.label(theme::mono(value, theme::CHROME_TEXT));
                    });
                }
                let attributes = cloud
                    .metadata
                    .attributes
                    .iter()
                    .map(|attribute| attribute.name.as_str())
                    .collect::<Vec<_>>();
                ui.small(format!("Attributes: {}", attributes.join(", ")));
                let cache = format!("Cache: {}", cloud.output_path.display());
                ui.add(egui::Label::new(egui::RichText::new(&cache).small()).truncate())
                    .on_hover_text(cache);
                match rebuild_source(&cloud.metadata.sources) {
                    Ok(source) => {
                        let text = format!("Rebuild source: {}", source.display());
                        ui.add(egui::Label::new(egui::RichText::new(&text).small()).truncate())
                            .on_hover_text(text);
                    }
                    Err(reason) => {
                        ui.small(reason);
                    }
                };
            });
        let speed = cloud.metadata.spacing.max(1e-3);
        let mut transform = cloud.view.transform;
        let (mut moved, mut turned, mut pivoted, mut scaled) = (
            (false, false),
            (false, false),
            (false, false),
            (false, false),
        );
        let mut reset_transform = false;
        egui::CollapsingHeader::new("Transform")
            .open(open_transform)
            .show(ui, |ui| {
                ui.small("Source units, degrees XYZ");
                // ponytail: Euler angles are re-derived from the quaternion each
                // frame, so editing one axis near Y = ±90° can jump orientation;
                // keep the Euler triple in UI state while a field is focused if
                // that matters.
                let mut degrees = rotation_degrees(transform.rotation);
                let mut pivot = transform.pivot;
                moved = edit_vec3(ui, "Move", &mut transform.translation, speed);
                turned = edit_vec3(ui, "Rotate", &mut degrees, 0.5);
                pivoted = edit_vec3(ui, "Pivot", &mut pivot, speed);
                if turned.0 {
                    transform.rotation = rotation_from_degrees(degrees);
                }
                if pivoted.0 {
                    transform = move_pivot(transform, pivot);
                }
                ui.horizontal(|ui| {
                    ui.label("Scale");
                    let response = theme::with_mono_numbers(ui, |ui| {
                        ui.add(
                            egui::DragValue::new(&mut transform.scale)
                                .speed(1e-4)
                                .fixed_decimals(7)
                                // Typing "0.98" passes through 0, which is invalid.
                                .update_while_editing(false),
                        )
                    });
                    scaled = (
                        response.changed(),
                        response.drag_stopped() || response.lost_focus(),
                    );
                    ui.label(
                        theme::mono(
                            format!("· {}", ppm_text(transform.scale)),
                            theme::CHROME_TEXT,
                        )
                        .color(theme::INK_3),
                    );
                });
                reset_transform = ui.button("Reset transform").clicked();
            });
        let Some(cloud) = self.scene.selected() else {
            return;
        };

        let mut clip = cloud.view.clip;
        let mut clipped = (false, false);
        egui::CollapsingHeader::new("Clip box")
            .open(open_clip)
            .show(ui, |ui| {
                let mut clipping = clip.is_some();
                let toggled = ui
                    .checkbox(&mut clipping, "Clip (cloud-local source units)")
                    .changed();
                if toggled {
                    clip = clipping.then(|| default_clip(&cloud.metadata));
                }
                clipped = (toggled, toggled);
                if let Some(clip) = &mut clip {
                    let mut min = DVec3::from_array(clip.bounds.min);
                    let mut max = DVec3::from_array(clip.bounds.max);
                    let low = edit_vec3(ui, "Min", &mut min, speed);
                    let high = edit_vec3(ui, "Max", &mut max, speed);
                    if low.0 {
                        min = min.min(max);
                    }
                    if high.0 {
                        max = max.max(min);
                    }
                    clipped = (clipped.0 || low.0 || high.0, clipped.1 || low.1 || high.1);
                    clip.bounds = Aabb::new(min.to_array(), max.to_array());
                }
            });

        let mut export_report = None;
        if let Some(record) = self
            .scene
            .registrations
            .iter()
            .find(|r| r.moving.id == cloud.persistent_cloud_id)
        {
            egui::CollapsingHeader::new("Registration")
                .default_open(true)
                .show(ui, |ui| {
                    ui.label(record.headline());
                    let unresolved: Vec<u64> =
                        self.unresolved_clouds.iter().map(|c| c.id).collect();
                    for note in record.notes(&self.scene, &unresolved) {
                        ui.label(egui::RichText::new(note).color(theme::WARNING));
                    }
                    if ui.link("Export report…").clicked() {
                        export_report = Some(record.id);
                    }
                });
        }
        if let Some(id) = export_report {
            self.start_picker(ui.ctx(), DialogKind::RegistrationReport { id });
        }

        let mut edits = Ok(());
        let finished = moved.1 || turned.1 || pivoted.1 || scaled.1 || clipped.1;
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.edit_cancelled =
                self.scene.preview.is_some() && !finished && self.handles.drag.is_none();
            self.scene.cancel_preview();
        } else if self.edit_cancelled {
            self.edit_cancelled = !finished;
        } else {
            if moved.0 || turned.0 || pivoted.0 || scaled.0 {
                edits = edits.and(self.scene.preview_transform(key, transform));
            }
            if clipped.0 {
                edits = edits.and(self.scene.preview_clip(key, clip));
            }
            if finished {
                self.scene.commit_preview();
            }
        }
        if reset_transform {
            edits = edits.and(self.scene.reset_transform(key));
        }
        if let Err(error) = edits {
            self.transient_error = Some(error);
        }
    }

    /// Measurements may span clouds, so this shows with or without a selection.
    pub(super) fn measurements_section(&mut self, ui: &mut egui::Ui) {
        let mut measure_action = None;
        {
            ui.small(
                "Measure tool (M): Distance, Polyline, Area or Height. Values in source units.",
            );
            for (index, measurement) in self.scene.measurements.iter().enumerate() {
                if self.scene.on_shelved(measurement) {
                    continue;
                }
                let points = measurement.world_points(&self.scene);
                ui.horizontal(|ui| {
                    let label = match &points {
                        Some(points) => {
                            crate::measurements::measure_row(index + 1, measurement.kind, points)
                        }
                        None => format!("#{} unavailable", index + 1),
                    };
                    if ui
                        .selectable_label(
                            self.selected_measurement == Some(measurement.id),
                            theme::mono(label, theme::CHROME_TEXT),
                        )
                        .on_hover_text("Highlight in the viewport")
                        .clicked()
                    {
                        measure_action = Some((index, measurement.id, false));
                    }
                    if icon_button(ui, true, icons::TRASH, "Delete measurement").clicked() {
                        measure_action = Some((index, measurement.id, true));
                    }
                });
                match &points {
                    Some(points) if measurement.kind == MeasureKind::Distance => {
                        ui.label(theme::mono(
                            crate::measurements::delta_text(points[1] - points[0]),
                            theme::COUNT_TEXT,
                        ));
                    }
                    Some(_) => {}
                    None => {
                        ui.small("A measured cloud is missing or its source changed.");
                    }
                }
                if measurement.points.iter().any(|end| end.snap.is_some()) {
                    let ends: Vec<&str> = measurement
                        .points
                        .iter()
                        .map(|end| crate::measurements::snap_text(end.snap))
                        .collect();
                    ui.small(format!("Snap: {}", ends.join(" · ")));
                }
            }
        }

        match measure_action {
            Some((index, _, true)) => {
                self.scene.delete_measurement(index);
                self.selected_measurement = None;
            }
            Some((_, id, false)) => {
                self.selected_measurement = (self.selected_measurement != Some(id)).then_some(id);
            }
            None => {}
        }
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui, status: &str) {
        ui.horizontal(|ui| {
            ui.label(status);
            // While a selection is pending only its own job shows, so Cancel
            // never drops a committed edit meant as "stop refining".
            let shown = self.edit_tool.progress.filter(|(id, ..)| {
                self.scene
                    .selection
                    .is_none_or(|selection| selection == *id)
            });
            if let Some((id, done, total)) = shown {
                ui.allocate_ui(
                    egui::vec2(theme::EDIT_PROGRESS_WIDTH, theme::PROGRESS_HEIGHT),
                    |ui| progress_bar(ui, Some(done as f32 / total.max(1) as f32)),
                );
                if ui.button("Cancel").clicked() {
                    // A pending selection stops silently; a committed edit
                    // is dropped through its Cancelled event.
                    if self.scene.selection == Some(id) {
                        self.clear_pending();
                    } else {
                        self.edit_jobs.cancel(id);
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let stats = self
                    .engine
                    .as_ref()
                    .map(ViewerEngine::stats)
                    .unwrap_or_default();
                let health = self.health_state;
                let badge = health_badge(ui, health);
                self.performance_popover(&badge, stats);
                ui.label(theme::mono(
                    self.health.p95_ms().map_or("-- fps".to_owned(), |_| {
                        format!("{:.0} fps", self.health.fps())
                    }),
                    theme::CHROME_TEXT,
                ));
                ui.label(theme::mono(
                    format!("{} pts", format_points(stats.visible_points)),
                    theme::CHROME_TEXT,
                ));
                if let Some(section) = self.scene.applied_section() {
                    ui.label(
                        theme::mono(format!("{} applied", section.name), theme::CHROME_TEXT)
                            .color(theme::PENDING),
                    );
                }
                self.activity_button(ui);
            });
        });
    }

    /// "1 job · 62%" button, shown only while jobs run; its popover lists them.
    fn activity_button(&mut self, ui: &mut egui::Ui) {
        let Some(first) = self.jobs.values().next() else {
            return;
        };
        let percent = first.fraction.map_or(0.0, |f| f * 100.0);
        let count = self.jobs.len();
        let label = format!(
            "{count} {} · {percent:.0}%",
            if count == 1 { "job" } else { "jobs" }
        );
        let response = ui.button(theme::mono(label, theme::CHROME_TEXT));
        let mut cancel = None;
        Popup::from_toggle_button_response(&response)
            .align(egui::RectAlign::TOP_END)
            .width(theme::POPOVER_WIDTH)
            .frame(theme::popover_frame())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.label(theme::label_caps("Activity"));
                for (id, job) in &self.jobs {
                    ui.horizontal(|ui| {
                        ui.label(&job.name).on_hover_text(&job.message);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, true, icons::X, "Cancel").clicked() {
                                cancel = Some(*id);
                            }
                            let waiting = if *id == super::EXPORT_JOB || *id == super::MERGE_JOB {
                                "Waiting"
                            } else if *id == super::SECTION_JOB {
                                "Working"
                            } else if *id == super::CLUTTER_JOB {
                                "Finding clutter"
                            } else {
                                "Opening"
                            };
                            ui.label(theme::mono(
                                job.fraction
                                    .map_or(waiting.to_owned(), |f| format!("{:.0}%", f * 100.0)),
                                theme::CHROME_TEXT,
                            ));
                        });
                    });
                    progress_bar(ui, job.fraction);
                }
            });
        if let Some(id) = cancel {
            self.cancel_job(id);
        }
    }

    /// Performance popover above the badge: load, memory, frame time and controls.
    fn performance_popover(&mut self, badge: &egui::Response, stats: RenderStats) {
        let limits = self.scene.limits;
        let total: u64 = self.scene.clouds.iter().map(|c| c.metadata.points).sum();
        Popup::from_toggle_button_response(badge)
            .align(egui::RectAlign::TOP_END)
            .width(theme::POPOVER_WIDTH)
            .frame(theme::popover_frame())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Performance").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let tier = self.performance.tier().name();
                        ui.label(match self.performance.choice {
                            Choice::Auto => format!("Auto · {tier}"),
                            Choice::Fixed(_) => tier.to_owned(),
                        });
                    });
                });
                let bars = [
                    (
                        "Points drawn",
                        format!(
                            "{} / {}",
                            format_points(stats.visible_points),
                            format_points(limits.point_budget)
                        ),
                        stats.visible_points,
                        limits.point_budget,
                    ),
                    (
                        "GPU memory",
                        format_gb(stats.gpu_bytes, limits.gpu_bytes),
                        stats.gpu_bytes,
                        limits.gpu_bytes,
                    ),
                    (
                        "CPU memory",
                        format_gb(stats.cpu_bytes, limits.cpu_bytes),
                        stats.cpu_bytes,
                        limits.cpu_bytes,
                    ),
                ];
                for (name, value, used, cap) in bars {
                    ui.horizontal(|ui| {
                        ui.label(name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(theme::mono(value, theme::CHROME_TEXT));
                        });
                    });
                    progress_bar(ui, Some(used as f32 / cap.max(1) as f32));
                }
                ui.horizontal(|ui| {
                    ui.label("Frame time p95");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let text = self
                            .health
                            .p95_ms()
                            .map_or("--".to_owned(), |ms| format!("{ms:.1} ms"));
                        ui.label(theme::mono(text, theme::CHROME_TEXT));
                    });
                });
                if self.performance.moving_cap() < self.performance.budget {
                    ui.small("Moving: detail lowered to keep 30 fps");
                }
                ui.separator();
                performance_controls(ui, &mut self.performance, total);
            });
    }

    /// Floating view controls at the bottom center of the viewport.
    pub(super) fn view_bar(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        let cloud = self.scene.selected().map(|cloud| {
            (
                cloud.key,
                cloud.name.clone(),
                cloud.view.color,
                cloud.view.point_size,
                color_availability(&cloud.metadata.attributes),
                rebuilds_from_las(&cloud.metadata.sources),
            )
        });
        let mut edited = cloud.as_ref().map(|c| (c.2, c.3));
        let display = egui::Area::new(egui::Id::new("view_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(viewport.center_bottom() - egui::vec2(0.0, theme::VIEWPORT_INSET))
            .movable(false)
            .show(ctx, |ui| {
                theme::view_bar_frame()
                    .show(ui, |ui| {
                        view_bar_style(ui);
                        ui.horizontal(|ui| {
                            let fit = Command::FitSelected;
                            let state = self.command_state(fit);
                            if view_bar_button(
                                ui,
                                state.is_ok(),
                                false,
                                fit.icon().unwrap_or_default(),
                                &command_tooltip(fit, state, 0),
                            )
                            .clicked()
                            {
                                self.run_command(ctx, fit);
                            }
                            let any_visible = self
                                .scene
                                .clouds
                                .iter()
                                .any(|cloud| self.scene.shown(cloud));
                            if view_bar_button(
                                ui,
                                any_visible,
                                false,
                                icons::CORNERS_OUT,
                                "Fit all  Shift F",
                            )
                            .clicked()
                            {
                                self.run_command(ctx, Command::FitAll);
                            }
                            let perspective =
                                self.scene.camera.projection == Projection::Perspective;
                            let projections = [
                                (perspective, icons::PERSPECTIVE, "Perspective  5"),
                                (!perspective, icons::SQUARE, "Orthographic  5"),
                            ];
                            for (active, icon, hint) in projections {
                                if view_bar_button(ui, true, active, icon, hint).clicked()
                                    && !active
                                {
                                    self.run_command(ctx, Command::ToggleProjection);
                                }
                            }
                            if view_bar_button(
                                ui,
                                true,
                                self.edl.enabled,
                                icons::CIRCLE_HALF,
                                "Eye-dome lighting  E",
                            )
                            .clicked()
                            {
                                self.run_command(ctx, Command::ToggleEdl);
                            }
                            view_bar_button(ui, true, false, icons::PALETTE, "Display")
                        })
                        .inner
                    })
                    .inner
            })
            .inner;
        let adaptive_before = self.performance.adaptive_points;
        let popup = Popup::from_toggle_button_response(&display);
        let open = popup.is_open();
        let selected_id = self
            .scene
            .selected()
            .map(|c| (c.key, c.persistent_cloud_id));
        let mut scalar = selected_id
            .zip(self.scene.selected())
            .map(|((key, id), cloud)| {
                let fields = self.scene.cloud_fields(id);
                let shown = self.scene.analysis.shown.get(&id).copied();
                let record = shown
                    .and_then(|s| fields.iter().find(|f| f.id == s.field))
                    .or(fields.first());
                let hag = shown.is_some_and(|s| s.field == HAG_FIELD);
                let stored =
                    shown.and_then(|s| stored_fields(cloud).into_iter().find(|f| f.0 == s.field));
                let controls = ScalarControls {
                    fields: self.scene.field_choices(cloud),
                    shown: shown.map(|s| s.field),
                    clamp: shown
                        .map_or(record.map_or([-0.1, 0.1], |f| f.clamp), |s| [s.low, s.high]),
                    range: match (record, stored) {
                        _ if hag => histogram_range(HAG_CLAMP),
                        (_, Some((_, _, clamp))) => histogram_range(clamp),
                        (record, None) => record.map_or([-0.2, 0.2], |f| histogram_range(f.clamp)),
                    },
                    bins: None,
                    ramp: shown.map_or_else(Default::default, |s| s.ramp),
                    hide_outside: shown.is_some_and(|s| s.hide_outside),
                };
                (key, id, controls)
            });
        if let (true, Some((key, _, controls))) = (open, scalar.as_mut()) {
            if controls.shown.is_some() {
                controls.bins = self.field_histogram(*key);
            }
        }
        let before = scalar
            .as_ref()
            .map(|(_, _, c)| (c.shown, c.clamp, c.ramp, c.hide_outside));
        popup
            .align(egui::RectAlign::TOP)
            .width(theme::POPOVER_WIDTH)
            .frame(theme::popover_frame())
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let title = cloud
                    .as_ref()
                    .map_or("Display".to_owned(), |c| format!("Display \u{b7} {}", c.1));
                ui.label(egui::RichText::new(title).strong());
                let selected = cloud
                    .as_ref()
                    .zip(edited.as_mut())
                    .map(|(c, (mode, size))| (mode, size, c.4, c.5));
                display_controls(
                    ui,
                    selected,
                    scalar.as_mut().map(|(_, _, c)| c),
                    &mut self.edl,
                    &mut self.performance.adaptive_points,
                );
            });
        let mut field_edit = false;
        if let (Some((_, id, controls)), Some((shown, clamp, ramp, hide))) = (&scalar, before) {
            if controls.shown != shown {
                field_edit = true;
                if let Some(field) = controls.shown {
                    if let Err(error) = self.scene.show_field(field) {
                        self.transient_error = Some(error);
                    }
                }
            } else if controls.clamp != clamp {
                self.scene
                    .set_clamp(*id, controls.clamp[0], controls.clamp[1]);
            } else if (controls.ramp, controls.hide_outside) != (ramp, hide) {
                self.scene
                    .set_ramp(*id, controls.ramp, controls.hide_outside);
            }
        }
        if self.performance.adaptive_points != adaptive_before {
            ctx.request_repaint();
        }
        if let (Some((key, _, mode, size, ..)), Some((new_mode, new_size))) = (&cloud, edited) {
            let mode_edit = if new_mode != *mode && !field_edit {
                self.scene.set_color_mode(new_mode)
            } else {
                Ok(())
            };
            let size_edit = if new_size != *size {
                self.scene.set_point_size(*key, new_size)
            } else {
                Ok(())
            };
            if let Err(error) = mode_edit.and(size_edit) {
                self.transient_error = Some(error);
            }
        }
    }
}

/// Dark-bar button look: light text, `INK_2` hover, `INK_3` fill with a `SKY` icon when selected.
pub(super) fn view_bar_style(ui: &mut egui::Ui) {
    ui.spacing_mut().item_spacing.x = theme::RAIL_GAP;
    let visuals = ui.visuals_mut();
    let text = egui::Stroke::new(1.0_f32, theme::viewport_text());
    for (state, fill) in [
        (&mut visuals.widgets.inactive, theme::NO_FILL),
        (&mut visuals.widgets.hovered, theme::INK_2),
        (&mut visuals.widgets.active, theme::INK_3),
    ] {
        state.weak_bg_fill = fill;
        state.bg_stroke = egui::Stroke::NONE;
        state.fg_stroke = text;
        state.expansion = 0.0;
    }
    visuals.selection.bg_fill = theme::INK_3;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, theme::SKY);
}

/// Square icon button for the view bar; the tooltip names it and its shortcut.
fn view_bar_button(
    ui: &mut egui::Ui,
    enabled: bool,
    selected: bool,
    icon: &str,
    hint: &str,
) -> egui::Response {
    let button = egui::Button::selectable(selected, icon_text(icon, theme::ICON_CHROME))
        .min_size(egui::vec2(theme::TOOL_BUTTON, theme::TOOL_BUTTON))
        .corner_radius(theme::BUTTON_RADIUS);
    ui.add_enabled(enabled, button)
        .on_hover_text(hint)
        .on_disabled_hover_text(hint)
}

/// A command's tooltip: "Name  Key", then the reason it is disabled, then for a group button
/// how many more members its flyout holds.
pub(super) fn command_tooltip(command: Command, state: Result<(), &str>, more: usize) -> String {
    let mut text = command.label();
    // Move and Rotate have no key of their own; T starts the Transform tool.
    let keyed = match command {
        Command::TransformMode(_) => Command::Tool(Tool::Transform),
        Command::MeasureMode(_) => Command::Tool(Tool::Measure),
        command => command,
    };
    if let Some(key) = keyed.shortcut_text() {
        text = format!("{text}  {key}");
    }
    if let Err(reason) = state {
        text = format!("{text}\n{reason}");
    }
    if more > 0 {
        text = format!("{text}\nHold or right-click for {more} more");
    }
    text
}

fn icon_text(icon: &str, size: f32) -> egui::RichText {
    egui::RichText::new(icon).size(size)
}

/// Icon-only button; the tooltip names it and its shortcut.
pub(super) fn icon_button(
    ui: &mut egui::Ui,
    enabled: bool,
    icon: &str,
    hint: &str,
) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(icon_text(icon, theme::ICON_CHROME)),
    )
    .on_hover_text(hint)
    .on_disabled_hover_text(hint)
}

pub(super) fn toggle_projection(projection: &mut Projection) {
    *projection = match projection {
        Projection::Perspective => Projection::Orthographic,
        Projection::Orthographic => Projection::Perspective,
    };
}

/// 4 px track with an accent fill; `None` slides a `SKY` segment along it.
pub(super) fn progress_bar(ui: &mut egui::Ui, fraction: Option<f32>) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), theme::PROGRESS_HEIGHT),
        egui::Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, theme::PROGRESS_RADIUS, theme::DIVIDER);
    let (span, color) = match fraction {
        Some(fraction) => ((0.0, fraction.clamp(0.0, 1.0)), theme::ACCENT),
        None => {
            ui.ctx().request_repaint();
            (
                super::states::indeterminate_span(ui.input(|i| i.time)),
                theme::SKY,
            )
        }
    };
    let x = |t: f32| rect.left() + rect.width() * t;
    let fill = egui::Rect::from_x_y_ranges(x(span.0)..=x(span.1), rect.y_range());
    ui.painter()
        .rect_filled(fill, theme::PROGRESS_RADIUS, color);
}

/// The mark and the "Cirrus" wordmark; `centered` pads the row to centre it.
pub(super) fn lockup(ui: &mut egui::Ui, icon: f32, centered: bool) {
    let word = egui::RichText::new("Cirrus")
        .family(egui::FontFamily::Name(theme::SLAB.into()))
        .size(theme::WORDMARK_TEXT)
        .color(theme::INK);
    if centered {
        let font = egui::FontId::new(
            theme::WORDMARK_TEXT,
            egui::FontFamily::Name(theme::SLAB.into()),
        );
        let text = ui
            .painter()
            .layout_no_wrap("Cirrus".to_owned(), font, theme::INK);
        let width = icon + ui.spacing().item_spacing.x + text.size().x;
        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
    }
    ui.add(egui::Image::new((
        theme::mark_texture(ui.ctx()).id(),
        egui::vec2(icon, icon),
    )));
    ui.label(word);
}

/// Health shape (circle and tick, triangle, octagon and cross) plus its word.
fn health_badge(ui: &mut egui::Ui, health: Health) -> egui::Response {
    let (color, word, tip) = match health {
        Health::Ok => (theme::OK, "OK", "Performance: good"),
        Health::Slow => (theme::WARNING, "Slow", "Performance: slow"),
        Health::MemoryLow => (theme::ERROR, "Memory low", "Performance: memory low"),
    };
    let galley = ui.painter().layout_no_wrap(
        word.to_owned(),
        egui::FontId::proportional(theme::CHROME_TEXT),
        color,
    );
    let size = theme::BADGE_SIZE;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(size + 4.0 + galley.size().x, size + 8.0),
        egui::Sense::click(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Performance indicator")
    });
    let painter = ui.painter();
    let shape = egui::Rect::from_min_size(
        egui::pos2(rect.left(), rect.center().y - size / 2.0),
        egui::vec2(size, size),
    );
    let (c, r) = (shape.center(), size / 2.0);
    let stroke = egui::Stroke::new(1.5_f32, color);
    let at = |x: f32, y: f32| c + egui::vec2(x, y) * r;
    match health {
        Health::Ok => {
            painter.circle_stroke(c, r, stroke);
            painter.add(egui::Shape::line(
                vec![at(-0.5, 0.0), at(-0.1, 0.45), at(0.55, -0.4)],
                stroke,
            ));
        }
        Health::Slow => {
            painter.add(egui::Shape::closed_line(
                vec![at(0.0, -1.0), at(1.0, 0.85), at(-1.0, 0.85)],
                stroke,
            ));
        }
        Health::MemoryLow => {
            let octagon = (0..8)
                .map(|i| {
                    let a = (i as f32 + 0.5) * std::f32::consts::TAU / 8.0;
                    at(a.cos(), a.sin())
                })
                .collect();
            painter.add(egui::Shape::closed_line(octagon, stroke));
            painter.line_segment([at(-0.4, -0.4), at(0.4, 0.4)], stroke);
            painter.line_segment([at(-0.4, 0.4), at(0.4, -0.4)], stroke);
        }
    }
    painter.galley(
        egui::pos2(shape.right() + 4.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    response.on_hover_text(tip)
}

fn performance_controls(ui: &mut egui::Ui, performance: &mut Performance, total_points: u64) {
    // Inline buttons: a combo box's popup would replace this popover's popup.
    let auto = performance.auto_label();
    ui.horizontal(|ui| {
        ui.selectable_value(&mut performance.choice, Choice::Auto, "Auto")
            .on_hover_text(auto);
        for tier in Tier::ALL {
            ui.selectable_value(&mut performance.choice, Choice::Fixed(tier), tier.name());
        }
    });
    if performance.pending.is_some() {
        ui.small("Memory limits apply after the scene is closed or reopened");
    }
    let max = performance.max_budget(total_points);
    ui.scope(|ui| {
        ui.style_mut().drag_value_text_style = egui::TextStyle::Monospace;
        ui.add(
            egui::Slider::new(&mut performance.budget, MIN_BUDGET..=max)
                .logarithmic(true)
                .text("Point budget"),
        )
    })
    .inner
    .on_hover_text(
        "Points loaded and drawn while the view rests. Higher budgets refine \
         further when you stop moving. The maximum is what GPU memory holds, \
         up to every point of the open clouds.",
    );
    ui.small(format!(
        "While moving: {} pts (auto, aims for 30 fps)",
        format_points(performance.moving_cap())
    ));
}

/// Color mode, point size, adaptive size and eye-dome settings. `cloud` is the
/// selected cloud's color mode, point size, availability and LAS-source flag.
fn display_controls(
    ui: &mut egui::Ui,
    cloud: Option<(&mut ColorMode, &mut f32, ColorAvailability, bool)>,
    mut scalar: Option<&mut ScalarControls>,
    edl: &mut EdlSettings,
    adaptive: &mut bool,
) {
    let selected = cloud.is_some();
    let mut none = (ColorMode::Rgb, 2.0);
    let (color, size, availability, las_source) = match cloud {
        Some((color, size, availability, las_source)) => (color, size, availability, las_source),
        None => (
            &mut none.0,
            &mut none.1,
            ColorAvailability::default(),
            false,
        ),
    };
    if !selected {
        ui.small("Select one cloud first");
    }
    let uniform = match *color {
        ColorMode::Uniform(color) => color,
        _ => theme::UNIFORM_DEFAULT,
    };
    let width = (ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0;
    egui::Grid::new("color_modes")
        .num_columns(3)
        .min_col_width(width)
        .show(ui, |ui| {
            let modes = [
                (ColorMode::Rgb, "RGB", availability.rgb),
                (ColorMode::Intensity, "Intensity", availability.intensity),
                (ColorMode::Classification, "Class", true),
                (ColorMode::Elevation, "Elevation", true),
            ];
            for (index, (mode, name, available)) in modes.into_iter().enumerate() {
                let button =
                    egui::Button::selectable(*color == mode, name).min_size(egui::vec2(width, 0.0));
                if ui.add_enabled(selected && available, button).clicked() {
                    *color = mode;
                }
                if index == 2 {
                    ui.end_row();
                }
            }
            let is_uniform = matches!(color, ColorMode::Uniform(_));
            let button =
                egui::Button::selectable(is_uniform, "Uniform").min_size(egui::vec2(width, 0.0));
            if ui.add_enabled(selected, button).clicked() {
                *color = ColorMode::Uniform(uniform);
            }
            let is_scalar = matches!(color, ColorMode::Scalar { .. });
            let button =
                egui::Button::selectable(is_scalar, "Scalar").min_size(egui::vec2(width, 0.0));
            let has_fields = scalar.as_ref().is_some_and(|s| !s.fields.is_empty());
            let response = ui.add_enabled(selected && has_fields, button);
            if response.clicked() {
                if let Some(scalar) = scalar.as_deref_mut() {
                    scalar.shown.get_or_insert(scalar.fields[0].0);
                    *color = ColorMode::Scalar {
                        low: scalar.clamp[0],
                        high: scalar.clamp[1],
                        ramp: scalar.ramp,
                        hide_outside: scalar.hide_outside,
                    };
                }
            }
            if selected {
                response.on_disabled_hover_text("No scalar fields: run an Analyse command");
            }
        });
    if let (Some(scalar), true) = (scalar, matches!(*color, ColorMode::Scalar { .. })) {
        if scalar.shown.is_some() {
            scalar_controls(ui, scalar);
        }
    }
    // Inline: a colour button's popup would replace this popover's popup.
    if selected && matches!(*color, ColorMode::Uniform(_)) {
        let mut hsva = egui::ecolor::Hsva::from_srgb(uniform.map(|c| (c * 255.0).round() as u8));
        if egui::color_picker::color_picker_hsva_2d(
            ui,
            &mut hsva,
            egui::color_picker::Alpha::Opaque,
        ) {
            *color = ColorMode::Uniform(hsva.to_srgb().map(|c| f32::from(c) / 255.0));
        }
    }
    if selected {
        if availability.rgb_all_zero {
            ui.small("RGB disabled: this cloud's recorded RGB range is all zero.");
        } else if !availability.rgb {
            ui.small("RGB disabled: this cloud has no RGB attribute.");
        }
        if !availability.intensity {
            ui.small("Intensity disabled: this cloud has no intensity attribute.");
        }
        if !availability.classification {
            ui.small(if las_source {
                "Class shows only classes assigned here. Rebuild cache to import the LAS classification."
            } else {
                "Class shows only classes assigned here; the source has none."
            });
        }
    }
    ui.scope(|ui| {
        ui.style_mut().drag_value_text_style = egui::TextStyle::Monospace;
        ui.add_enabled(
            selected,
            egui::Slider::new(size, 1.0..=20.0)
                .step_by(0.25)
                .text("Point size"),
        )
        .on_disabled_hover_text("Select one cloud first")
    });
    ui.checkbox(adaptive, "Adaptive size")
        .on_hover_text("Size follows point spacing and zoom; the slider sets the minimum.");
    ui.separator();
    let hint = "Turn on eye-dome lighting  E";
    ui.style_mut().drag_value_text_style = egui::TextStyle::Monospace;
    ui.add_enabled(
        edl.enabled,
        egui::Slider::new(&mut edl.strength, 0.0..=5.0).text("EDL strength"),
    )
    .on_disabled_hover_text(hint);
    ui.add_enabled(
        edl.enabled,
        egui::Slider::new(&mut edl.radius, 1.0..=3.0).text("EDL radius (px)"),
    )
    .on_disabled_hover_text(hint);
}

/// Three numeric fields on one row. Returns whether a value changed and
/// whether an edit finished (drag release, Enter or focus loss).
fn edit_vec3(ui: &mut egui::Ui, label: &str, value: &mut DVec3, speed: f64) -> (bool, bool) {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut edit = (false, false);
        for axis in 0..3 {
            let response = theme::with_mono_numbers(ui, |ui| {
                ui.add(egui::DragValue::new(&mut value[axis]).speed(speed))
            });
            edit.0 |= response.changed();
            edit.1 |= response.drag_stopped() || response.lost_focus();
        }
        edit
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use cirrus_render::ScalarRamp;
    use egui_kittest::kittest::{NodeT, Queryable};

    #[test]
    fn measures_rows_name_their_kind() {
        use crate::measurements::{endpoint, Measurement};
        let mut harness = super::super::tests::app_harness();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        for (kind, n) in [(MeasureKind::Polyline, 3), (MeasureKind::Height, 2)] {
            let points = (0..n)
                .map(|i| {
                    let point = cirrus_render::PointRef {
                        cloud: app.scene.clouds[0].key,
                        node_name: "r0".to_owned(),
                        record_index: i,
                        local_position: DVec3::new(i as f64, 0.0, 0.0),
                    };
                    endpoint(&app.scene, &point).unwrap()
                })
                .collect();
            app.scene.add_measurement(Measurement {
                id: 0,
                kind,
                points,
            });
        }
        app.run_command(&ctx, Command::Tool(Tool::Measure));
        harness.run();
        harness.get_by_label_contains("· 2 legs");
        harness.get_by_label_contains("#2 Δz ");
        assert!(harness.query_by_label_contains("Δx").is_none());
    }

    #[test]
    fn measure_options_offer_snap() {
        use crate::measurements::{endpoint, Measurement};
        use cirrus_core::snap::SnapKind;
        let mut harness = super::super::tests::app_harness();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        let points = (0..2)
            .map(|i| {
                let point = cirrus_render::PointRef {
                    cloud: app.scene.clouds[0].key,
                    node_name: "r0".to_owned(),
                    record_index: i,
                    local_position: DVec3::new(i as f64, 0.0, 0.0),
                };
                endpoint(&app.scene, &point).unwrap()
            })
            .collect::<Vec<_>>();
        let mut points = points;
        points[0].snap = Some(SnapKind::Corner);
        app.scene.add_measurement(Measurement {
            id: 0,
            kind: MeasureKind::Distance,
            points,
        });
        app.run_command(&ctx, Command::Tool(Tool::Measure));
        harness.run();
        harness.get_by_value("Nearest point").click();
        harness.run();
        harness.get_by_label("Plane intersection").click();
        harness.run();
        harness.get_by_label("Radius");
        harness.get_by_value("0.250");
        harness.get_by_label("Snap: corner of 3 planes · nearest point");
    }

    #[test]
    #[ignore]
    fn snapshot_measure_snap_options() {
        let mut harness = super::super::tests::app_harness();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.run_command(&ctx, Command::Tool(Tool::Measure));
        harness.run();
        harness.get_by_value("Nearest point").click();
        harness.run();
        harness.get_by_label("Plane intersection").click();
        harness.run();
        harness.snapshot_options(
            "measure_snap_options",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn display_controls_without_cloud() {
        let mut edl = EdlSettings {
            enabled: false,
            strength: 1.0,
            radius: 1.0,
        };
        let mut adaptive = true;
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            display_controls(ui, None, None, &mut edl, &mut adaptive);
        });
        harness.run();
        harness.get_by_label("Select one cloud first");
        assert!(harness.get_by_label("RGB").accesskit_node().is_disabled());
        assert!(harness
            .get_by_role_and_label(egui::accesskit::Role::Slider, "Point size")
            .accesskit_node()
            .is_disabled());
        assert!(!harness
            .get_by_label("Adaptive size")
            .accesskit_node()
            .is_disabled());
    }

    fn scalar_controls_for(fields: &[(u64, &str)]) -> ScalarControls {
        ScalarControls {
            fields: fields
                .iter()
                .map(|(id, name)| (*id, (*name).into()))
                .collect(),
            shown: None,
            clamp: [-0.1, 0.1],
            range: [-0.2, 0.2],
            bins: None,
            ramp: ScalarRamp::BlueRed,
            hide_outside: false,
        }
    }

    #[test]
    fn scalar_entry_greys_without_fields() {
        let (mut mode, mut size) = (ColorMode::Rgb, 2.0);
        let (mut edl, mut adaptive) = (EdlSettings::default(), true);
        let mut controls = scalar_controls_for(&[]);
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            let cloud = Some((&mut mode, &mut size, ColorAvailability::default(), false));
            display_controls(ui, cloud, Some(&mut controls), &mut edl, &mut adaptive);
        });
        harness.run();
        let scalar = harness.get_by_label("Scalar");
        assert!(scalar.accesskit_node().is_disabled());
        scalar.hover();
        harness.run();
        harness.get_by_label("No scalar fields: run an Analyse command");
    }

    #[test]
    fn scalar_entry_chooser_and_clamp() {
        let (mut mode, mut size) = (ColorMode::Rgb, 2.0);
        let (mut edl, mut adaptive) = (EdlSettings::default(), true);
        let mut controls = scalar_controls_for(&[(7, "Newer"), (3, "Older")]);
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            let cloud = Some((&mut mode, &mut size, ColorAvailability::default(), false));
            display_controls(ui, cloud, Some(&mut controls), &mut edl, &mut adaptive);
        });
        harness.run();
        harness.get_by_label("Scalar").click();
        harness.run();
        harness.get_by_label("Older");
        let high = harness
            .get_all_by_role(egui::accesskit::Role::SpinButton)
            .nth(1)
            .unwrap();
        high.click();
        harness.run();
        harness
            .get_all_by_role(egui::accesskit::Role::SpinButton)
            .nth(1)
            .unwrap()
            .type_text("0.05");
        harness.key_press(egui::Key::Enter);
        harness.run();
        harness.get_by_label("Viridis").click();
        harness.run();
        harness.get_by_label("Hide outside range").click();
        harness.run();
        drop(harness);
        assert_eq!(controls.shown, Some(7));
        assert!(matches!(mode, ColorMode::Scalar { .. }));
        assert_eq!(controls.clamp[1], 0.05);
        assert_eq!(controls.ramp, ScalarRamp::Viridis);
        assert!(controls.hide_outside);
    }

    #[test]
    fn field_chooser_takes_one_run_of_every_feature() {
        use cirrus_core::features::Feature;
        let names: Vec<String> = Feature::ALL
            .iter()
            .map(|&f| crate::features_job::field_name(f, 0.05))
            .collect();
        let fields: Vec<(u64, &str)> = (1..).zip(names.iter().map(String::as_str)).collect();
        let (mut mode, mut size) = (ColorMode::Rgb, 2.0);
        let (mut edl, mut adaptive) = (EdlSettings::default(), true);
        let mut controls = scalar_controls_for(&fields);
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            let cloud = Some((&mut mode, &mut size, ColorAvailability::default(), false));
            display_controls(ui, cloud, Some(&mut controls), &mut edl, &mut adaptive);
        });
        harness.run();
        harness.get_by_label("Scalar").click();
        harness.run();
        for name in &names {
            harness.get_by_label(name);
        }
        harness
            .get_by_label("Point spacing (r=0.05 m)")
            .scroll_to_me();
        harness.run();
        harness.get_by_label("Point spacing (r=0.05 m)").click();
        harness.run();
        drop(harness);
        assert_eq!(controls.shown, Some(15));
    }

    #[test]
    #[ignore]
    fn snapshot_display_scalar() {
        let mut mode = ColorMode::Scalar {
            low: -0.05,
            high: 0.1,
            ramp: ScalarRamp::BlueRed,
            hide_outside: false,
        };
        let (mut size, mut edl, mut adaptive) = (2.0, EdlSettings::default(), true);
        let mut controls = scalar_controls_for(&[(7, "C2C to Scan 1"), (3, "C2C to Scan 2")]);
        controls.shown = Some(7);
        controls.clamp = [-0.05, 0.1];
        controls.bins = Some(
            (0..64u32)
                .map(|bin| 10 + 400 / (1 + bin.abs_diff(28).pow(2)))
                .collect(),
        );
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(300.0, 560.0))
            .build_ui(|ui| {
                let cloud = Some((&mut mode, &mut size, ColorAvailability::default(), false));
                display_controls(ui, cloud, Some(&mut controls), &mut edl, &mut adaptive);
            });
        harness.run();
        harness.snapshot_options(
            "display_scalar",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn display_popover_changes_field_and_ramp() {
        // The view bar needs an engine, so its popover is rebuilt here the same way.
        let mut mode = ColorMode::Scalar {
            low: -0.1,
            high: 0.1,
            ramp: ScalarRamp::BlueRed,
            hide_outside: false,
        };
        let (mut size, mut edl, mut adaptive) = (2.0, EdlSettings::default(), true);
        let mut controls = scalar_controls_for(&[(7, "First field"), (3, "Second field")]);
        controls.shown = Some(7);
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            let button = ui.button("Display");
            Popup::from_toggle_button_response(&button)
                .width(theme::POPOVER_WIDTH)
                .frame(theme::popover_frame())
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.label("Popover");
                    let cloud = Some((&mut mode, &mut size, ColorAvailability::default(), false));
                    display_controls(ui, cloud, Some(&mut controls), &mut edl, &mut adaptive);
                });
        });
        harness.run();
        harness.get_by_label("Display").click();
        harness.run();
        harness.get_by_label("Second field").click();
        harness.run();
        harness.get_by_label("Viridis").click();
        harness.run();
        // The popover stays open through both changes.
        harness.get_by_label("Popover");
        drop(harness);
        assert_eq!(controls.shown, Some(3));
        assert_eq!(controls.ramp, ScalarRamp::Viridis);
    }

    #[test]
    fn menu_bar_never_overlaps_at_small_widths() {
        // 800 is the default launch width; 640 leaves no room for the search icon.
        for (width, needs_search) in [(800.0, true), (640.0, false)] {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 630.0))
                .with_theme(egui::Theme::Light)
                .build_eframe(|cc| crate::app::CirrusApp::new(cc));
            harness.state_mut().startup_error = None;
            harness.run();
            let in_bar = |label: &str| {
                harness
                    .query_all_by_label_contains(label)
                    .map(|node| node.rect())
                    .find(|rect| rect.center().y < theme::MENU_BAR_HEIGHT)
            };
            let help = in_bar("Help").unwrap();
            let search = in_bar("Search commands");
            assert!(search.is_some() || !needs_search, "{width}");
            let search = search.map_or(width, |search| search.left());
            assert!(help.right() <= search, "{width}: {help:?} {search}");
            for title in ["Untitled scene", "· 0 clouds"] {
                if let Some(title) = in_bar(title) {
                    assert!(help.right() <= title.left(), "{width}: {help:?} {title:?}");
                    assert!(title.right() <= search, "{width}: {title:?} {search}");
                }
            }
        }
    }

    #[test]
    fn uniform_colour_picker_is_inline() {
        let height = |mut mode: ColorMode| {
            let mut height = 0.0;
            let (mut size, mut edl, mut adaptive) = (2.0, EdlSettings::default(), true);
            let mut harness = egui_kittest::Harness::new_ui(|ui| {
                let cloud = Some((&mut mode, &mut size, ColorAvailability::default(), false));
                display_controls(ui, cloud, None, &mut edl, &mut adaptive);
                height = ui.min_rect().height();
            });
            harness.run();
            drop(harness);
            height
        };
        assert!(height(ColorMode::Uniform([0.5; 3])) > height(ColorMode::Rgb) + 80.0);
    }

    #[test]
    fn view_bar_buttons_fill_the_view_bar_height() {
        let mut height = 0.0;
        let mut harness = egui_kittest::Harness::new_ui(|ui| {
            height = theme::view_bar_frame()
                .show(ui, |ui| {
                    view_bar_style(ui);
                    ui.horizontal(|ui| view_bar_button(ui, true, false, icons::PALETTE, "Display"))
                })
                .response
                .rect
                .height();
        });
        harness.run();
        drop(harness);
        assert_eq!(height, theme::VIEW_BAR_HEIGHT);
    }

    #[test]
    fn shift_and_ctrl_click_rows_select_several_clouds() {
        use egui::Modifiers;
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        let keys: Vec<_> = app.scene.clouds.iter().map(|cloud| cloud.key).collect();
        harness.run();
        // The scene row comes before any Inspector label with the same name.
        let click = |harness: &mut egui_kittest::Harness<'_, crate::app::CirrusApp>,
                     name: &str,
                     modifiers: Modifiers| {
            harness
                .get_all_by_label(name)
                .next()
                .unwrap()
                .click_modifiers(modifiers);
            harness.run();
        };
        click(&mut harness, "cloud 1", Modifiers::NONE);
        assert_eq!(harness.state().scene.selected_clouds, [keys[0]]);
        click(&mut harness, "cloud 2", Modifiers::SHIFT);
        assert_eq!(harness.state().scene.selected_clouds, keys);
        harness.get_by_label("2 clouds selected");
        click(&mut harness, "cloud 1", Modifiers::COMMAND);
        assert_eq!(harness.state().scene.selected_clouds, [keys[1]]);
        assert_eq!(harness.get_all_by_label("cloud 2").count(), 2);
        click(&mut harness, "cloud 1", Modifiers::NONE);
        assert_eq!(harness.state().scene.selected_clouds, [keys[0]]);
        harness.state_mut().scene.clear_cloud_selection();
        harness.run();
        harness.get_by_label("Select a cloud to view its properties");
    }

    #[test]
    fn inspector_shows_the_applied_section() {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        let section =
            crate::section::Section::vertical(glam::DVec3::ZERO, glam::DVec3::X, 0.05).unwrap();
        app.scene.add_sections(vec![section], true);
        harness.run();
        harness.get_by_label_contains("Section 1 · vertical · 0.050 m · —");
        harness.get_by_label("Look along section");
    }

    #[test]
    fn inspector_shows_scale_and_ppm() {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        let key = app.scene.clouds[0].key;
        app.scene.selected_clouds = vec![key];
        let mut transform = app.scene.clouds[0].view.transform;
        transform.scale = 1.0127;
        app.scene.set_transform(key, transform).unwrap();
        harness.key_press(egui::Key::T);
        harness.run();
        harness.get_by_label("· +12,700 ppm");
    }

    #[test]
    fn typing_a_scale_applies_on_enter_without_an_error() {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        let key = app.scene.clouds[0].key;
        app.scene.selected_clouds = vec![key];
        harness.key_press(egui::Key::T);
        harness.run();
        // Below the fold of the Inspector leaf.
        harness.get_by_value("1.0000000").scroll_to_me();
        harness.run();
        harness.get_by_value("1.0000000").click();
        harness.run();
        for typed in ["0", ".", "9", "8"] {
            harness.event(egui::Event::Text(typed.into()));
            harness.run();
        }
        harness.key_press(egui::Key::Enter);
        harness.run();
        let app = harness.state();
        assert_eq!(app.transient_error, None);
        assert_eq!(app.scene.clouds[0].view.transform.scale, 0.98);
    }

    type AppHarness = egui_kittest::Harness<'static, crate::app::CirrusApp>;

    fn rail_harness(clouds: bool) -> AppHarness {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        if clouds {
            app.scene = crate::scene::tests::two_cloud_scene();
        }
        harness.run();
        harness
    }

    fn rail_button(harness: &AppHarness, name: &str) -> egui::Rect {
        harness
            .get_by_role_and_label(egui::accesskit::Role::Button, name)
            .rect()
    }

    fn pointer(harness: &AppHarness, pos: egui::Pos2, pressed: bool) {
        harness.event(egui::Event::PointerMoved(pos));
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }

    fn flyout_open(harness: &AppHarness) -> bool {
        Popup::is_any_open(&harness.ctx)
    }

    #[test]
    fn right_click_opens_the_select_flyout() {
        use crate::commands::RailGroup;
        let mut harness = rail_harness(false);
        harness.get_by_label("Lasso select").click_secondary();
        harness.run();
        assert_eq!(harness.get_all_by_label("Lasso select").count(), 2);
        harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "Plane")
            .click();
        harness.run();
        let app = harness.state();
        assert_eq!(app.tool, Tool::Plane);
        assert_eq!(
            app.rail_shown[&RailGroup::Select],
            Command::Tool(Tool::Plane)
        );
        assert!(!flyout_open(&harness));
        rail_button(&harness, "Plane");
        assert!(harness.query_by_label("Lasso select").is_none());
    }

    #[test]
    fn corner_click_opens_the_flyout() {
        let mut harness = rail_harness(false);
        let corner = rail_button(&harness, "Lasso select").max - egui::vec2(3.0, 3.0);
        pointer(&harness, corner, true);
        pointer(&harness, corner, false);
        harness.run();
        assert!(flyout_open(&harness));
        harness.get_by_role_and_label(egui::accesskit::Role::Button, "Plane");
        assert_eq!(harness.state().tool, Tool::Navigate);
    }

    #[test]
    fn holding_a_group_opens_the_flyout_without_running() {
        let mut harness = rail_harness(true);
        let export = "Export LAS/LAZ…";
        let centre = rail_button(&harness, export).center();
        pointer(&harness, centre, true);
        harness.step();
        harness.step();
        pointer(&harness, centre, false);
        harness.run();
        assert!(flyout_open(&harness));
        harness.get_by_role_and_label(egui::accesskit::Role::Button, "Export processing report…");
        assert!(!harness.state().export_dialog.open);
        // A plain click still runs the shown member.
        harness.key_press(Key::Escape);
        harness.run();
        harness.get_by_label(export).click();
        harness.run();
        assert!(harness.state().export_dialog.open);
    }

    #[test]
    fn disabled_shown_member_still_opens_the_flyout() {
        let mut harness = rail_harness(true);
        let assign = "Assign last class";
        harness.get_by_label(assign).click();
        harness.run();
        assert!(!flyout_open(&harness));
        assert_eq!(harness.state().edit_tool.message, None);
        harness.get_by_label(assign).click_secondary();
        harness.run();
        assert!(flyout_open(&harness));
        harness.get_by_role_and_label(egui::accesskit::Role::Button, "Restore all deleted");
    }

    #[test]
    fn shift_l_cycles_select() {
        let mut harness = rail_harness(false);
        harness.key_press(Key::L);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Lasso);
        harness.key_press_modifiers(Modifiers::SHIFT, Key::L);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Plane);
        harness.key_press_modifiers(Modifiers::SHIFT, Key::L);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Lasso);

        let mut harness = rail_harness(true);
        harness.key_press_modifiers(Modifiers::SHIFT, Key::R);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Register);
    }

    #[test]
    fn shift_m_cycles_measure_modes() {
        use crate::measurements::MeasureKind;
        let mut harness = rail_harness(false);
        for kind in [
            MeasureKind::Polyline,
            MeasureKind::Area,
            MeasureKind::Height,
        ] {
            harness.key_press_modifiers(Modifiers::SHIFT, Key::M);
            harness.run();
            assert_eq!(harness.state().tool, Tool::Measure);
            assert_eq!(harness.state().measure.kind, kind);
        }
        harness.key_press_modifiers(Modifiers::SHIFT, Key::M);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Inspect);
    }

    #[test]
    fn shift_cycling_ignores_text_fields() {
        use crate::commands::RailGroup;
        // The palette is modal, so its search box would skip every shortcut anyway; the
        // Inspector's Scale field is a text field with the shortcuts live.
        let mut harness = rail_harness(true);
        let key = harness.state().scene.clouds[0].key;
        harness.state_mut().scene.selected_clouds = vec![key];
        harness.key_press(Key::T);
        harness.run();
        harness.get_by_value("1.0000000").scroll_to_me();
        harness.run();
        harness.get_by_value("1.0000000").click();
        harness.run();
        assert!(
            harness.ctx.wants_keyboard_input(),
            "the Scale field has focus"
        );
        let shown = harness.state().rail_shown.clone();
        harness.key_press_modifiers(Modifiers::SHIFT, Key::L);
        harness.event(egui::Event::Text("L".into()));
        harness.run();
        let app = harness.state();
        assert_eq!(app.tool, Tool::Transform);
        assert_eq!(app.rail_shown, shown);
        assert_eq!(
            app.rail_shown[&RailGroup::Select],
            Command::Tool(Tool::Lasso)
        );
        assert_eq!(app.edit_tool.message, None);
    }

    #[test]
    fn a_cloud_menu_stays_open_when_the_pointer_leaves_the_row() {
        let mut harness = rail_harness(true);
        harness
            .get_all_by_label("cloud 1")
            .next()
            .unwrap()
            .click_secondary();
        harness.run();
        let item = harness
            .get_by_label_contains("Show only this")
            .rect()
            .center();
        harness.event(egui::Event::PointerMoved(item));
        harness.run();
        harness.get_by_label_contains("Show only this");
    }

    #[test]
    fn a_part_row_says_it_lives_in_the_scene() {
        let mut harness = rail_harness(true);
        harness.state_mut().scene.clouds[0].part = Some(crate::scene::Part {
            source_name: "site".into(),
            mask: None,
        });
        harness.run();
        let tip = "Part of site, saved only in the scene";
        assert_eq!(harness.get_all_by_label(tip).count(), 1);
        harness
            .get_all_by_label("cloud 1")
            .next()
            .unwrap()
            .click_secondary();
        harness.run();
        harness.get_by_label_contains("Export…").click();
        harness.run();
        let app = harness.state();
        assert!(app.export_dialog.open);
        assert_eq!(
            app.export_dialog.clouds,
            [app.scene.clouds[0].persistent_cloud_id]
        );
    }

    #[test]
    fn a_cloud_renames_from_its_menu() {
        let mut harness = rail_harness(true);
        let rename = |harness: &mut AppHarness| {
            harness
                .get_all_by_label("cloud 1")
                .next()
                .unwrap()
                .click_secondary();
            harness.run();
            harness.get_by_label_contains("Rename").click();
            harness.run();
        };
        rename(&mut harness);
        harness.event(egui::Event::Text(" north".into()));
        harness.key_press(Key::Enter);
        harness.run();
        let app = harness.state();
        assert_eq!(app.scene.clouds[0].name, "cloud 1 north");
        assert_eq!(app.renaming, None);
        assert!(app.scene.is_dirty());
        // Escape keeps the name.
        let mut harness = rail_harness(true);
        rename(&mut harness);
        harness.event(egui::Event::Text("x".into()));
        harness.key_press(Key::Escape);
        harness.run();
        let app = harness.state();
        assert_eq!(app.scene.clouds[0].name, "cloud 1");
        assert!(!app.scene.is_dirty());
    }

    #[test]
    fn delete_after_a_row_click_asks_to_remove_clouds() {
        let mut harness = rail_harness(true);
        let key = harness.state().scene.clouds[0].key;
        harness.get_all_by_label("cloud 1").next().unwrap().click();
        harness.run();
        harness.key_press(Key::Delete);
        harness.run();
        let app = harness.state();
        let prompt = app.remove_prompt.as_ref().expect("remove prompt");
        assert_eq!(prompt.clouds, [key]);
        assert!(app.scene.edits.deletions().is_empty());
    }

    #[test]
    fn backspace_works_like_delete_in_the_panel() {
        let mut harness = rail_harness(true);
        harness.get_all_by_label("cloud 1").next().unwrap().click();
        harness.run();
        harness.key_press(Key::Backspace);
        harness.run();
        assert!(harness.state().remove_prompt.is_some());
    }

    #[test]
    fn a_viewport_click_returns_delete_to_points() {
        let mut harness = rail_harness(true);
        harness.get_all_by_label("cloud 1").next().unwrap().click();
        harness.run();
        assert!(harness.state().clouds_focus);
        let viewport = harness.ctx.content_rect().center();
        assert!(!harness.state().clouds_rect.contains(viewport));
        pointer(&harness, viewport, true);
        harness.run();
        pointer(&harness, viewport, false);
        harness.run();
        assert!(!harness.state().clouds_focus);
        harness.key_press(Key::Delete);
        harness.run();
        assert_eq!(harness.state().remove_prompt, None);
    }

    #[test]
    fn escape_clears_panel_focus() {
        let mut harness = rail_harness(true);
        harness.get_all_by_label("cloud 1").next().unwrap().click();
        harness.run();
        assert!(harness.state().clouds_focus);
        harness.key_press(Key::Escape);
        harness.run();
        assert!(!harness.state().clouds_focus);
        harness.key_press(Key::Delete);
        harness.run();
        assert_eq!(harness.state().remove_prompt, None);
    }

    #[test]
    fn delete_with_panel_focus_and_no_selection_does_nothing() {
        let mut harness = rail_harness(true);
        harness.get_all_by_label("cloud 1").next().unwrap().click();
        harness.run();
        harness.state_mut().scene.selected_clouds.clear();
        for key in [Key::Delete, Key::Backspace] {
            harness.key_press(key);
            harness.run();
        }
        let app = harness.state();
        assert!(app.clouds_focus);
        assert_eq!(app.remove_prompt, None);
        // The points shortcut never ran: it would say "Select points first".
        assert_eq!(app.edit_tool.message, None);
    }

    #[test]
    fn removing_a_saved_cloud_that_opened_meanwhile_closes_it() {
        let mut harness = rail_harness(true);
        // Cloud 2 was unresolved when the dialog opened and has loaded since.
        harness.state_mut().apply_remove(RemoveTarget {
            clouds: Vec::new(),
            unresolved: vec![2],
        });
        harness.run();
        let app = harness.state();
        let ids: Vec<_> = app
            .scene
            .clouds
            .iter()
            .map(|c| c.persistent_cloud_id)
            .collect();
        assert_eq!(ids, [1]);
        assert_eq!(app.scene.tree.order(), [1]);
    }

    fn folder(app: &crate::app::CirrusApp, id: FolderId) -> &crate::cloud_tree::Folder {
        app.scene.tree.folder(id).expect("folder")
    }

    #[test]
    fn new_folder_wraps_the_selected_clouds() {
        let mut harness = rail_harness(true);
        let key = harness.state().scene.clouds[1].key;
        harness.state_mut().scene.selected_clouds = vec![key];
        harness.get_by_label("New folder").click();
        harness.run();
        let app = harness.state();
        let Some(TreeNode::Folder(created)) = app.scene.tree.roots.get(1) else {
            panic!("a folder where cloud 2 was: {:?}", app.scene.tree.roots);
        };
        assert_eq!(created.name, "New folder");
        assert_eq!(created.children, [TreeNode::Cloud(2)]);
        assert_eq!(
            app.renaming,
            Some((NodeRef::Folder(created.id), "New folder".to_owned()))
        );
        assert!(app.scene.is_dirty());
        assert!(harness
            .query_all_by_value("New folder")
            .any(|node| node.is_focused()));
    }

    #[test]
    fn clicking_a_folder_selects_its_clouds() {
        let mut harness = rail_harness(true);
        let keys: Vec<_> = harness.state().scene.clouds.iter().map(|c| c.key).collect();
        harness.state_mut().scene.tree.new_folder("Pair", &[1, 2]);
        harness.run();
        harness.get_by_label("Pair").click();
        harness.run();
        assert_eq!(harness.state().scene.selected_clouds, keys);
        assert!(harness.state().clouds_focus);
        harness.get_all_by_label("cloud 1").next().unwrap().click();
        harness.run();
        assert_eq!(harness.state().scene.selected_clouds, [keys[0]]);
        harness
            .get_by_label("Pair")
            .click_modifiers(Modifiers::SHIFT);
        harness.run();
        assert_eq!(harness.state().scene.selected_clouds, keys);
        harness
            .get_all_by_label("cloud 2")
            .next()
            .unwrap()
            .click_modifiers(Modifiers::SHIFT);
        harness.run();
        assert_eq!(harness.state().scene.selected_clouds, [keys[0]]);
        harness
            .get_by_label("Pair")
            .click_modifiers(Modifiers::SHIFT);
        harness.run();
        assert_eq!(harness.state().scene.selected_clouds, keys);
        harness.get_all_by_label("cloud 1").next().unwrap().click();
        harness.run();
        harness
            .get_by_label("Pair")
            .click_modifiers(Modifiers::COMMAND);
        harness.run();
        harness
            .get_by_label("Pair")
            .click_modifiers(Modifiers::COMMAND);
        harness.run();
        assert!(harness.state().scene.selected_clouds.is_empty());
    }

    #[test]
    fn folder_eye_hides_its_clouds_but_not_their_eyes() {
        let mut harness = rail_harness(true);
        harness.state_mut().scene.tree.new_folder("Pair", &[1]);
        harness.run();
        harness.get_by_label("Hide folder").click();
        harness.run();
        let scene = &harness.state().scene;
        assert!(scene.clouds[0].view.visible);
        assert!(!scene.shown(&scene.clouds[0]));
        assert!(scene.shown(&scene.clouds[1]));
        assert!(scene.is_dirty());
        harness.get_by_label("Show folder").click();
        harness.run();
        let scene = &harness.state().scene;
        assert!(scene.shown(&scene.clouds[0]));
    }

    #[test]
    fn rename_commits_on_enter_and_escape_cancels() {
        let mut harness = rail_harness(true);
        let id = harness.state_mut().scene.tree.new_folder("Pair", &[1, 2]);
        harness.run();
        // The harness runs one frame per queued event; a double-click needs both in one frame.
        let name = harness.get_by_label("Pair");
        name.hover();
        let pos = name.rect().center();
        harness.run();
        for pressed in [true, false, true, false] {
            harness.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        harness.run();
        assert_eq!(
            harness.state().renaming,
            Some((NodeRef::Folder(id), "Pair".to_owned()))
        );
        harness.event(egui::Event::Text(" 2".into()));
        harness.key_press(Key::Enter);
        harness.run();
        let app = harness.state();
        assert_eq!(folder(app, id).name, "Pair 2");
        assert_eq!(app.renaming, None);
        assert!(app.scene.is_dirty());
        harness.get_by_label("Pair 2").click_secondary();
        harness.run();
        harness.get_by_label_contains("Rename").click();
        harness.run();
        harness.event(egui::Event::Text("x".into()));
        harness.key_press(Key::Escape);
        harness.run();
        let app = harness.state();
        assert_eq!(folder(app, id).name, "Pair 2");
        assert_eq!(app.renaming, None);
    }

    #[test]
    fn double_clicking_a_selected_folder_row_fits_its_clouds() {
        let mut harness = rail_harness(true);
        let id = harness.state_mut().scene.tree.new_folder("Pair", &[1, 2]);
        harness.run();
        let name = harness.get_by_label("Pair").rect();
        // Right of the name, inside the row.
        let pos = egui::pos2(name.right() + 40.0, name.center().y);
        let click = |harness: &mut AppHarness, count: usize| {
            harness.event(egui::Event::PointerMoved(pos));
            harness.run();
            for _ in 0..count {
                for pressed in [true, false] {
                    harness.input_mut().events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
            }
            harness.run();
        };
        click(&mut harness, 1);
        let keys: Vec<_> = harness.state().scene.clouds.iter().map(|c| c.key).collect();
        assert_eq!(harness.state().scene.selected_clouds, keys);
        let before = harness.state().scene.camera.clone();
        click(&mut harness, 2);
        let app = harness.state();
        assert_ne!(app.scene.camera.target, before.target);
        assert_eq!(app.renaming, None);
        assert_eq!(folder(app, id).name, "Pair");
    }

    #[test]
    fn dropping_into_a_folder_moves_the_cloud() {
        use crate::cloud_tree::{DropAt, NodeRef};
        let mut harness = rail_harness(true);
        let id = harness.state_mut().scene.tree.new_folder("Pair", &[1]);
        harness.run();
        harness
            .state_mut()
            .drop_rows(NodeRef::Cloud(2), DropAt::Into(id));
        let app = harness.state();
        assert_eq!(app.scene.tree.roots.len(), 1);
        assert_eq!(
            folder(app, id).children,
            [TreeNode::Cloud(1), TreeNode::Cloud(2)]
        );
        assert!(app.scene.is_dirty());
        assert_eq!(app.transient_error, None);
    }

    #[test]
    fn dropping_a_folder_into_its_child_is_refused_with_a_message() {
        use crate::cloud_tree::{DropAt, NodeRef};
        let mut harness = rail_harness(true);
        let tree = &mut harness.state_mut().scene.tree;
        let inner = tree.new_folder("Inner", &[2]);
        let outer = tree.new_folder("Outer", &[1]);
        tree.move_node(NodeRef::Folder(inner), DropAt::Into(outer))
            .unwrap();
        let before = tree.clone();
        harness
            .state_mut()
            .drop_rows(NodeRef::Folder(outer), DropAt::Into(inner));
        let app = harness.state();
        assert_eq!(app.scene.tree, before);
        assert_eq!(
            app.transient_error.as_deref(),
            Some("A folder cannot go inside itself")
        );
    }

    #[test]
    fn dropping_below_an_open_folder_lands_in_its_first_place() {
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 30.0));
        let folder = NodeRef::Folder(FolderId(0));
        let first = NodeRef::Cloud(1);
        assert_eq!(
            drop_at(Some(folder), Some(first), rect, 25.0),
            DropAt::Before(first)
        );
        assert_eq!(
            drop_at(Some(folder), None, rect, 25.0),
            DropAt::After(folder)
        );
        assert_eq!(
            drop_at(Some(folder), Some(first), rect, 15.0),
            DropAt::Into(FolderId(0))
        );
        assert_eq!(
            drop_at(Some(folder), Some(first), rect, 5.0),
            DropAt::Before(folder)
        );
    }

    #[test]
    fn dragging_a_cloud_onto_a_folder_row_moves_it_inside() {
        let mut harness = rail_harness(true);
        let id = harness.state_mut().scene.tree.new_folder("Pair", &[1]);
        harness.run();
        let from = harness
            .get_all_by_label("cloud 2")
            .next()
            .unwrap()
            .rect()
            .center();
        let to = harness.get_by_label("Pair").rect().center();
        harness.event(egui::Event::PointerMoved(from));
        harness.run();
        harness.event(egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        });
        harness.run();
        for pos in [from + egui::vec2(0.0, -10.0), to, to] {
            harness.event(egui::Event::PointerMoved(pos));
            harness.run();
        }
        harness.event(egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        harness.run();
        let app = harness.state();
        assert_eq!(
            folder(app, id).children,
            [TreeNode::Cloud(1), TreeNode::Cloud(2)]
        );
        assert!(app.scene.is_dirty());
    }

    #[test]
    fn the_scene_menus_offer_merge() {
        use egui_kittest::kittest::NodeT;
        let mut harness = rail_harness(true);
        let app = harness.state_mut();
        let keys: Vec<_> = app.scene.clouds.iter().map(|c| c.key).collect();
        app.scene.tree.new_folder("Outer", &[1, 2]);
        app.scene.selected_clouds = keys;
        harness.run();
        harness.get_by_label("Outer").click_secondary();
        harness.run();
        // The test clouds have no octree, so Merge waits for two that have.
        let merge = harness.get_by_label_contains("Merge clouds in folder…");
        assert!(merge.accesskit_node().is_disabled());
        harness.key_press(egui::Key::Escape);
        harness.run();
        harness
            .get_all_by_label("cloud 1")
            .next()
            .unwrap()
            .click_secondary();
        harness.run();
        harness.get_by_label_contains("Merge 2 clouds…");
    }

    #[test]
    fn remove_clouds_in_folder_asks_for_all_of_them() {
        use crate::cloud_tree::{DropAt, NodeRef};
        use crate::scene::SourceIdentity;
        use crate::scene_file::{CloudDto, ColorDto, TransformDto};
        let mut harness = rail_harness(true);
        let keys: Vec<_> = harness.state().scene.clouds.iter().map(|c| c.key).collect();
        let app = harness.state_mut();
        app.unresolved_clouds.push(CloudDto {
            id: 3,
            name: "north".into(),
            original_input: "C:/data/north.las".into(),
            output_path: "C:/data/north.octree".into(),
            source_identity: SourceIdentity { files: Vec::new() },
            visible: true,
            point_size: 2.0,
            color: ColorDto::Rgb,
            transform: TransformDto {
                translation: [0.0; 3],
                pivot: [0.0; 3],
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                scale: 1.0,
            },
            clip: None,
            part: None,
        });
        let tree = &mut app.scene.tree;
        tree.insert(3);
        let inner = tree.new_folder("Inner", &[2]);
        let outer = tree.new_folder("Outer", &[1, 3]);
        tree.move_node(NodeRef::Folder(inner), DropAt::Into(outer))
            .unwrap();
        harness.run();
        // The missing cloud keeps its slot inside the folder.
        harness.get_by_label("north was moved or renamed");
        harness.get_by_label("Outer").click_secondary();
        harness.run();
        harness
            .get_by_label_contains("Remove clouds in folder…")
            .click();
        harness.run();
        let app = harness.state();
        assert_eq!(
            app.remove_prompt,
            Some(RemoveTarget {
                clouds: keys,
                unresolved: vec![3],
            })
        );
        assert!(app.scene.tree.folder(outer).is_some());
    }

    #[test]
    #[ignore]
    fn snapshot_clouds_panel_with_folders() {
        let mut harness = rail_harness(true);
        let app = harness.state_mut();
        for id in 3..=5 {
            app.scene
                .clouds
                .push(crate::scene::tests::cloud(id, -1.0, 1.0, Vec::new()));
        }
        let tree = &mut app.scene.tree;
        tree.insert(3);
        tree.insert(4);
        tree.insert(5);
        let building = tree.new_folder("Building A", &[1, 4]);
        let floor = tree.new_folder("Floor 1", &[2]);
        tree.move_node(NodeRef::Folder(floor), DropAt::Into(building))
            .unwrap();
        let survey = tree.new_folder("Site survey", &[3]);
        tree.folder_mut(survey).unwrap().visible = false;
        harness.set_size(egui::vec2(1440.0, 1300.0));
        harness.run();
        harness.snapshot_options(
            "clouds_folders",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_rail_groups() {
        use crate::commands::RailGroup;
        let mut harness = rail_harness(false);
        let shown = &mut harness.state_mut().rail_shown;
        shown.insert(RailGroup::Register, Command::Tool(Tool::Register));
        harness.run();
        harness.snapshot_options(
            "rail_groups",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn rail_tooltip_keeps_name_and_reason() {
        let mut harness = rail_harness(false);
        let assign = Command::AssignLastClass;
        harness.get_by_label(&assign.label()).hover();
        harness.run();
        let tip = command_tooltip(assign, Err("Select points first"), 1);
        assert_eq!(
            tip,
            "Assign last class  Enter\nSelect points first\nHold or right-click for 1 more"
        );
        harness.get_by_label(&tip);
        let lasso = Command::Tool(Tool::Lasso);
        harness.get_by_label(&lasso.label()).hover();
        harness.run();
        let tip = command_tooltip(lasso, Ok(()), 1);
        assert_eq!(tip, "Lasso select  L\nHold or right-click for 1 more");
        harness.get_by_label(&tip);
    }

    #[test]
    fn transform_mode_tooltip_shows_the_transform_key() {
        let tip = command_tooltip(Command::TransformMode(TransformMode::Move), Ok(()), 1);
        assert_eq!(tip, "Move  T\nHold or right-click for 1 more");
    }
}
