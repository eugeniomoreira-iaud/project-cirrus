//! Menu bar, tool rail, scene and properties panels, status bar and the
//! viewport pill.

use cirrus_core::Aabb;
use cirrus_render::{ColorMode, Projection, RenderStats, ViewerEngine};
use eframe::egui::{self, Key, Modifiers, Popup};
use egui_phosphor::regular as icons;
use glam::DVec3;

use super::{
    format_count, format_gb, format_points, CirrusApp, DialogKind, EdlSettings, LeftTab, Proceed,
    Tool, UnsavedChoice,
};
use crate::commands::{Command, MenuItem, KEYED, MENUS};
use crate::health::Health;
use crate::performance::{Choice, Performance, Tier, MIN_BUDGET};
use crate::scene::{
    color_availability, default_clip, move_pivot, rebuild_source, rebuilds_from_las,
    rotation_degrees, rotation_from_degrees, ColorAvailability,
};
use crate::theme;

/// The centred scene title never grows past this many points.
const MAX_TITLE_WIDTH: f32 = 360.0;

/// Rail order by design group; a divider precedes each index in `TOOL_GROUP_STARTS`.
const TOOLS: [Tool; 7] = [
    Tool::Navigate,
    Tool::Lasso,
    Tool::Plane,
    Tool::Transform,
    Tool::Clip,
    Tool::Measure,
    Tool::Inspect,
];
const TOOL_GROUP_STARTS: [usize; 3] = [1, 3, 5];

enum RowAction {
    Select,
    Fit,
    Close,
    Rebuild,
}

impl CirrusApp {
    pub(super) fn set_tool(&mut self, tool: Tool) {
        if tool == self.tool {
            return;
        }
        // Editing needs its tool, so a pending edit ends with it.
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
            self.left_tab = LeftTab::Measures;
        }
    }

    /// Keyboard shortcuts other than Escape; the caller skips this while a
    /// text field has focus.
    pub(super) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Exact modifiers: Shift+E, Alt+F or Shift+1 never fire E, F or 1.
        let pressed = |modifiers: Modifiers, key| {
            ctx.input_mut(|input| {
                input.modifiers.matches_exact(modifiers) && input.consume_key(modifiers, key)
            })
        };
        for &command in KEYED {
            if let Some(shortcut) = command.shortcut() {
                if pressed(shortcut.modifiers, shortcut.logical_key) {
                    match self.command_state(command) {
                        Ok(()) => self.run_command(ctx, command),
                        Err(reason) => self.edit_tool.message = Some(reason.to_owned()),
                    }
                }
            }
        }
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) {
            self.run_command(ctx, Command::Redo);
        }
        if pressed(Modifiers::NONE, Key::Backspace) {
            self.run_command(ctx, Command::DeleteSelection);
        }
    }

    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let bar = ui.max_rect();
        ui.horizontal_centered(|ui| {
            ui.add_space(12.0);
            let widgets = &mut ui.style_mut().visuals.widgets;
            widgets.inactive.bg_stroke = egui::Stroke::NONE;
            widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
            let size = egui::vec2(theme::ICON_CHROME, theme::ICON_CHROME);
            ui.add(egui::Image::new((theme::mark_texture(&ctx).id(), size)));
            ui.label(
                egui::RichText::new("Cirrus")
                    .family(egui::FontFamily::Name(theme::SLAB.into()))
                    .size(18.0)
                    .color(theme::INK),
            );
            ui.add_space(8.0);
            for menu in MENUS {
                ui.menu_button(menu.title, |ui| {
                    theme::menu_items(ui);
                    for item in menu.items {
                        self.menu_item(ui, &ctx, item);
                    }
                });
            }
        });
        let name = self
            .scene_path
            .as_ref()
            .and_then(|path| path.file_stem())
            .map_or_else(|| "Untitled scene".into(), |stem| stem.to_string_lossy())
            .into_owned();
        let clouds = self.scene.clouds.len();
        let suffix = format!(
            "· {clouds} {}",
            if clouds == 1 { "cloud" } else { "clouds" }
        );
        let dirty = self.scene.is_dirty();
        let font = egui::FontId::proportional(12.0);
        let painter = ui.painter().clone();
        let width = |text: &str| {
            painter
                .layout_no_wrap(text.to_owned(), font.clone(), theme::INK)
                .size()
                .x
        };
        let gap = ui.spacing().item_spacing.x;
        let suffix_width = width(&suffix) + gap + if dirty { width("●") + gap } else { 0.0 };
        let name_width = width(&name).min(MAX_TITLE_WIDTH - suffix_width - gap);
        let total = name_width + gap + suffix_width;
        let rect = egui::Rect::from_center_size(bar.center(), egui::vec2(total, bar.height()));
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
            MenuItem::Command(command) => self.menu_command(ui, ctx, *command, false),
            MenuItem::Separator => {
                ui.separator();
            }
            MenuItem::Classes => {
                let enabled = self.scene.selection.is_some();
                let classes: Vec<_> = self
                    .scene
                    .classes
                    .entries()
                    .filter(|entry| entry.index < 256)
                    .map(|entry| (entry.index, entry.name.clone()))
                    .collect();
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
                let uniform = match current {
                    Some(ColorMode::Uniform(color)) => color,
                    _ => [0.82, 0.82, 0.82],
                };
                ui.menu_button("Color by", |ui| {
                    theme::menu_items(ui);
                    for mode in [
                        ColorMode::Rgb,
                        ColorMode::Intensity,
                        ColorMode::Classification,
                        ColorMode::Elevation,
                        ColorMode::Uniform(uniform),
                    ] {
                        let on = current.is_some_and(|c| {
                            std::mem::discriminant(&c) == std::mem::discriminant(&mode)
                        });
                        self.menu_command(ui, ctx, Command::ColorBy(mode), on);
                    }
                });
            }
            MenuItem::Filters => {
                for kind in 0..cirrus_core::edits::FILTERS.len() {
                    self.menu_command(ui, ctx, Command::Filter(kind), false);
                }
            }
            MenuItem::Diagnostics => {
                ui.menu_button("Diagnostics", |ui| {
                    theme::menu_items(ui);
                    let mut on = self.dev_log.is_some();
                    if ui.checkbox(&mut on, "Debug mode").changed() {
                        self.run_command(ctx, Command::ToggleDebugMode);
                    }
                    self.menu_command(ui, ctx, Command::OpenLogFolder, false);
                });
            }
        }
    }

    /// One menu row: label, right-aligned shortcut, the disabled reason on hover.
    fn menu_command(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, command: Command, on: bool) {
        let state = self.command_state(command);
        let mut button = egui::Button::new(command.label()).selected(on);
        if let Some(text) = command.shortcut_text() {
            button = button.shortcut_text(egui::RichText::new(text).color(theme::INK_3));
        }
        let response = ui
            .add_enabled(state.is_ok(), button)
            .on_disabled_hover_text(state.err().unwrap_or_default());
        if response.clicked() {
            self.run_command(ctx, command);
            ui.close();
        }
    }

    /// Save / Discard / Cancel before closing or replacing a dirty scene.
    pub(super) fn unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.unsaved_prompt else {
            return;
        };
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::new("unsaved_changes")).show(ctx, |ui| {
            ui.heading("Unsaved changes");
            ui.label(match action {
                Proceed::Close => "Save changes to this scene before closing?",
                Proceed::OpenScene | Proceed::ReplaceScene => {
                    "Save changes to this scene before opening another?"
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    choice = Some(UnsavedChoice::Save);
                }
                if ui.button("Discard").clicked() {
                    choice = Some(UnsavedChoice::Discard);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(UnsavedChoice::Cancel);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(UnsavedChoice::Cancel);
        }
        if let Some(choice) = choice {
            self.unsaved_prompt = None;
            self.proceed(ctx, action, Some(choice));
        }
    }

    pub(super) fn tool_rail(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = theme::RAIL_GAP;
        ui.add_space(theme::RAIL_PADDING);
        for (index, tool) in TOOLS.into_iter().enumerate() {
            let command = Command::Tool(tool);
            let (icon, name) = (command.icon().unwrap_or_default(), command.label());
            let key = command.shortcut_text().unwrap_or_default();
            if TOOL_GROUP_STARTS.contains(&index) {
                ui.add_space(4.0);
                let y = ui.cursor().top();
                let rect = ui.max_rect();
                ui.painter().hline(
                    rect.x_range().shrink(theme::RAIL_PADDING),
                    y,
                    egui::Stroke::new(1.0_f32, theme::DIVIDER),
                );
                ui.add_space(5.0);
            }
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(theme::TOOL_BUTTON, theme::TOOL_BUTTON),
                egui::Sense::click(),
            );
            let active = self.tool == tool;
            let fill = if active {
                theme::SELECTED
            } else if response.hovered() {
                theme::HOVER
            } else {
                egui::Color32::TRANSPARENT
            };
            ui.painter().rect_filled(rect, theme::BUTTON_RADIUS, fill);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                icon,
                egui::FontId::proportional(theme::ICON_RAIL),
                if active {
                    theme::ACCENT_TEXT
                } else {
                    theme::INK_2
                },
            );
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect,
                    theme::BUTTON_RADIUS,
                    egui::Stroke::new(2.0_f32, theme::ACCENT),
                    egui::StrokeKind::Inside,
                );
            }
            if response.on_hover_text(format!("{name}  {key}")).clicked() {
                self.run_command(ctx, command);
            }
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
            ui.add_space(4.0);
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
            if let Some(hint) = self.tool_hint() {
                ui.label(
                    egui::RichText::new(hint)
                        .size(theme::CHROME_TEXT)
                        .color(theme::INK_3),
                );
            }
            if self.tool == Tool::Plane {
                ui.separator();
                ui.label("Tolerance (scene units)");
                let field = ui.add(
                    egui::DragValue::new(&mut self.edit_tool.tolerance)
                        .range(0.0001..=f64::MAX)
                        .speed(0.001),
                );
                retune = field.drag_stopped() || field.lost_focus();
                ui.label(format!("{} of 3 points picked", self.edit_tool.picks.len()));
            }
        });
        if retune {
            self.retune_plane();
        }
    }

    /// Tabs and the add button over the active tab's content.
    pub(super) fn left_panel(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let count = self.scene.measurements.len();
            let measures = if count > 0 {
                format!("Measures {count}")
            } else {
                "Measures".to_owned()
            };
            for (tab, name) in [(LeftTab::Scene, "Scene"), (LeftTab::Measures, &measures)] {
                if ui
                    .selectable_label(self.left_tab == tab, theme::label_caps(name))
                    .clicked()
                {
                    self.left_tab = tab;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let state = self.command_state(Command::OpenCloud);
                let hint = match state {
                    Ok(()) => "Add clouds  Ctrl O",
                    Err(reason) => reason,
                };
                if icon_button(ui, state.is_ok(), icons::PLUS, hint).clicked() {
                    self.run_command(ctx, Command::OpenCloud);
                }
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| match self.left_tab {
            LeftTab::Scene => {
                self.scene_panel(ui);
                self.class_tree(ui);
            }
            LeftTab::Measures => self.measurements_section(ui),
        });
    }

    fn scene_panel(&mut self, ui: &mut egui::Ui) {
        let mut cancel = None;
        for (job, status) in &self.jobs {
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
                            None => "Opening".to_owned(),
                        },
                        theme::COUNT_TEXT,
                    ))
                    .on_hover_text(&status.message);
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), theme::PROGRESS_HEIGHT),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(rect, theme::PROGRESS_RADIUS, theme::DIVIDER);
                    let mut done = rect;
                    done.set_width(rect.width() * status.fraction.unwrap_or(0.0));
                    ui.painter()
                        .rect_filled(done, theme::PROGRESS_RADIUS, theme::ACCENT);
                });
            });
        }
        if let Some(job) = cancel {
            self.cancel_job(job);
        }
        if self.scene.clouds.is_empty() && self.jobs.is_empty() && self.unresolved_clouds.is_empty()
        {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.label(icon_text(icons::DOWNLOAD_SIMPLE, theme::ICON_EMPTY));
                ui.label("Drop LAS, LAZ, E57 or PLY files or .octree folders here");
                ui.small("or open one with Ctrl+O");
            });
        }
        let mut visibility = Vec::new();
        let mut action = None;
        for cloud in &self.scene.clouds {
            let key = cloud.key;
            let selected = self.scene.selected_cloud == Some(key);
            let visible = cloud.view.visible;
            let fill = if selected {
                theme::SELECTED
            } else {
                egui::Color32::TRANSPARENT
            };
            egui::Frame::new()
                .fill(fill)
                .corner_radius(theme::ROW_RADIUS)
                .inner_margin(theme::ROW_MARGIN)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (icon, hint) = if visible {
                            (icons::EYE, "Hide")
                        } else {
                            (icons::EYE_SLASH, "Show")
                        };
                        if icon_button(ui, true, icon, hint).clicked() {
                            visibility.push((key, !visible));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let dim = if visible { theme::INK_3 } else { theme::MUTED };
                            ui.label(
                                theme::mono(format_points(cloud.metadata.points), theme::COUNT_TEXT)
                                    .color(dim),
                            );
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
                                .flat_map(|measurement| [&measurement.first, &measurement.second])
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
                                    let mut name = egui::RichText::new(&cloud.name)
                                        .color(if visible { theme::INK } else { theme::MUTED });
                                    if selected {
                                        name = name.family(egui::FontFamily::Name(
                                            theme::SEMIBOLD.into(),
                                        ));
                                    }
                                    let row = ui
                                        .add(egui::Label::new(name).truncate().sense(egui::Sense::click()))
                                        .on_hover_text(format!(
                                            "{}\n{} points\n{}\nDouble-click to fit (shown clouds), right-click for more",
                                            cloud.name,
                                            cloud.metadata.points,
                                            cloud.output_path.display()
                                        ));
                                    if row.double_clicked() && visible {
                                        action = Some((key, RowAction::Fit));
                                    } else if row.clicked() {
                                        action = Some((key, RowAction::Select));
                                    }
                                    row.context_menu(|ui| {
                                        if ui
                                            .add_enabled(
                                                visible,
                                                egui::Button::new(theme::icon_label(
                                                    icons::CORNERS_OUT,
                                                    "Fit",
                                                ))
                                                .shortcut_text("F"),
                                            )
                                            .on_disabled_hover_text("Show the cloud to fit it")
                                            .clicked()
                                        {
                                            action = Some((key, RowAction::Fit));
                                        }
                                        if ui
                                            .button(theme::icon_label(icons::EYE, "Show only this"))
                                            .clicked()
                                        {
                                            visibility.extend(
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
                                            visibility.push((key, false));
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
                                            action = Some((key, RowAction::Rebuild));
                                        }
                                        ui.separator();
                                        if ui
                                            .button(
                                                theme::icon_label(icons::X, "Remove from scene")
                                                    .color(theme::ERROR),
                                            )
                                            .clicked()
                                        {
                                            action = Some((key, RowAction::Close));
                                        }
                                    });
                                },
                            );
                        });
                    });
                });
        }
        let mut missing_action = None;
        for saved in &self.unresolved_clouds {
            // Still opening: its job row above shows progress.
            if self.scene_opens.values().any(|id| *id == saved.id) {
                continue;
            }
            // Waiting for its turn to open: not missing yet.
            if self.scene_queue.contains(&saved.id) {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new());
                    ui.label(&saved.name).on_hover_text(&saved.output_path);
                    ui.small("Queued");
                });
                continue;
            }
            ui.horizontal(|ui| {
                ui.colored_label(ui.visuals().error_fg_color, icons::LINK_BREAK)
                    .on_hover_text("Missing source: right-click the name to relink or remove it");
                let row = ui
                    .selectable_label(false, egui::RichText::new(&saved.name).weak())
                    .on_hover_text(format!(
                        "Not found or unreadable: {}\nRight-click to relink or remove",
                        saved.output_path
                    ));
                row.context_menu(|ui| {
                    if ui
                        .button(theme::icon_label(icons::LINK_SIMPLE, "Relink..."))
                        .on_hover_text("Choose the moved .octree folder")
                        .clicked()
                    {
                        missing_action = Some((saved.id, true));
                    }
                    if ui
                        .button(
                            theme::icon_label(icons::X, "Remove from scene").color(theme::ERROR),
                        )
                        .on_hover_text("Also removes its measurements")
                        .clicked()
                    {
                        missing_action = Some((saved.id, false));
                    }
                });
            });
        }
        match missing_action {
            Some((id, true)) => {
                let ctx = ui.ctx().clone();
                self.start_picker(&ctx, DialogKind::Relink { id });
            }
            Some((id, false)) => {
                self.unresolved_clouds.retain(|saved| saved.id != id);
                self.scene.measurements.retain(|measurement| {
                    measurement.first.persistent_cloud_id != id
                        && measurement.second.persistent_cloud_id != id
                });
                self.scene.mark_dirty();
            }
            None => {}
        }
        for (key, visible) in visibility {
            if let Err(error) = self.scene.set_visible(key, visible) {
                self.transient_error = Some(error);
            }
        }
        let Some((key, action)) = action else {
            return;
        };
        if matches!(action, RowAction::Close) {
            self.open_manager.close_cloud(key);
            return;
        }
        if self.scene.selected_cloud != Some(key) {
            self.scene.commit_preview();
            self.scene.selected_cloud = Some(key);
        }
        match action {
            RowAction::Fit => {
                let ctx = ui.ctx().clone();
                self.run_command(&ctx, Command::FitSelected);
            }
            RowAction::Rebuild => self.rebuild_selected_cloud(),
            RowAction::Select | RowAction::Close => {}
        }
    }

    /// The selection's count and actions, shown in the floating bar.
    fn selection_actions(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if let Some((count, refining)) = self.selection_count() {
            ui.label(theme::mono(count, theme::CHROME_TEXT));
            if let Some(refining) = refining {
                ui.label(egui::RichText::new(refining).color(theme::INK_3));
                let id = self.scene.selection.expect("count implies selection");
                progress_bar(ui, self.refining_percent(id) as f32 / 100.0);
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
            if ui.button("Clear").on_hover_text("Clear  Esc").clicked() {
                command = Some(Command::ClearSelection);
            }
        });
        if let Some(command) = command {
            self.run_command(&ctx, command);
        }
    }

    /// The selection's actions floating above the view bar.
    pub(super) fn selection_bar(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        if self.scene.selection.is_none() {
            return;
        }
        egui::Area::new(egui::Id::new("selection_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(viewport.center_bottom() - egui::vec2(0.0, theme::SELECTION_BAR_LIFT))
            .movable(false)
            .show(ctx, |ui| {
                popover_frame().show(ui, |ui| self.selection_actions(ui));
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
        let tool = self.tool;
        let open_with = |section| (self.tool_changed && tool == section).then_some(true);
        let (open_transform, open_clip) = (open_with(Tool::Transform), open_with(Tool::Clip));
        let Some(cloud) = self.scene.selected() else {
            egui::CollapsingHeader::new("Color")
                .default_open(true)
                .show(ui, |ui| {
                    edl_controls(ui, &mut self.edl);
                });
            self.conversion_section(ui);
            ui.label("Open a cloud to view its properties");
            return;
        };
        let key = cloud.key;
        let availability = color_availability(&cloud.metadata.attributes);
        let las_source = rebuilds_from_las(&cloud.metadata.sources);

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
                let bounds = &cloud.metadata.bounding_box;
                let spacing = format!("{:.3}", cloud.metadata.spacing);
                for (name, value) in [
                    ("Points", format_count(cloud.metadata.points)),
                    ("Min", format!("{:.3?}", bounds.min)),
                    ("Max", format!("{:.3?}", bounds.max)),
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
        let mut color = cloud.view.color;
        let mut point_size = cloud.view.point_size;
        let mut size_changed = false;
        egui::CollapsingHeader::new("Color")
            .default_open(true)
            .show(ui, |ui| {
                color_choices(ui, &mut color, availability, las_source);
                ui.label("Point size (physical pixels)");
                size_changed = theme::with_mono_numbers(ui, |ui| {
                    ui.add(
                        egui::DragValue::new(&mut point_size)
                            .range(1.0..=20.0)
                            .speed(0.25),
                    )
                    .changed()
                });
                ui.separator();
                edl_controls(ui, &mut self.edl);
            });

        let speed = cloud.metadata.spacing.max(1e-3);
        let mut transform = cloud.view.transform;
        let (mut moved, mut turned, mut pivoted) = ((false, false), (false, false), (false, false));
        let mut reset_transform = false;
        egui::CollapsingHeader::new("Transform")
            .open(open_transform)
            .show(ui, |ui| {
                ui.add_enabled_ui(tool == Tool::Transform, |ui| {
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
                    reset_transform = ui.button("Reset transform").clicked();
                });
                if tool != Tool::Transform {
                    ui.small("Select the Transform tool to edit.");
                }
            });

        let mut clip = cloud.view.clip;
        let mut clipped = (false, false);
        let mut reset_clip = false;
        egui::CollapsingHeader::new("Clip box")
            .open(open_clip)
            .show(ui, |ui| {
                ui.add_enabled_ui(tool == Tool::Clip, |ui| {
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
                        ui.horizontal(|ui| {
                            let inside = ui.radio_value(&mut clip.keep_inside, true, "Inside");
                            let outside = ui.radio_value(&mut clip.keep_inside, false, "Outside");
                            if inside.changed() || outside.changed() {
                                clipped = (true, true);
                            }
                        });
                    }
                    reset_clip = ui
                        .add_enabled(clip.is_some(), egui::Button::new("Reset clip"))
                        .clicked();
                });
                if tool != Tool::Clip {
                    ui.small("Select the Clip box tool to edit.");
                }
            });

        let color_changed = color != cloud.view.color;
        self.conversion_section(ui);

        let size_edit = if size_changed {
            self.scene.set_point_size(key, point_size)
        } else {
            Ok(())
        };
        let color_edit = if color_changed {
            self.scene.set_color_mode(color)
        } else {
            Ok(())
        };
        let mut edits = size_edit.and(color_edit);
        let finished = moved.1 || turned.1 || pivoted.1 || clipped.1;
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.edit_cancelled = self.scene.preview.is_some() && !finished;
            self.scene.cancel_preview();
        } else if self.edit_cancelled {
            self.edit_cancelled = !finished;
        } else {
            if moved.0 || turned.0 || pivoted.0 {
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
        if reset_clip {
            edits = edits.and(self.scene.reset_clip(key));
        }
        if let Err(error) = edits {
            self.transient_error = Some(error);
        }
    }

    /// Measurements may span clouds, so this shows with or without a selection.
    fn measurements_section(&mut self, ui: &mut egui::Ui) {
        let mut measure_action = None;
        {
            ui.small("Distances in source units. Measure tool (M): click two displayed points.");
            for (index, measurement) in self.scene.measurements.iter().enumerate() {
                let ends = measurement.world_ends(&self.scene);
                ui.horizontal(|ui| {
                    let label = match ends {
                        Some([a, b]) => format!("#{} {:.3}", index + 1, a.distance(b)),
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
                match ends {
                    Some([a, b]) => {
                        let delta = b - a;
                        ui.label(theme::mono(
                            format!("ΔX {:.3}  ΔY {:.3}  ΔZ {:.3}", delta.x, delta.y, delta.z),
                            theme::COUNT_TEXT,
                        ))
                    }
                    None => ui.small("A measured cloud is missing or its source changed."),
                };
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

    fn conversion_section(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Conversion").show(ui, |ui| {
            theme::with_mono_numbers(ui, |ui| {
                let gib = 1024_u64 * 1024 * 1024;
                let mut memory_gib = self.open_manager.conversion_memory_budget / gib;
                if ui
                    .add(
                        egui::DragValue::new(&mut memory_gib)
                            .range(1..=1024)
                            .suffix(" GiB"),
                    )
                    .changed()
                {
                    self.open_manager.conversion_memory_budget = memory_gib * gib;
                }
                ui.add(
                    egui::DragValue::new(&mut self.open_manager.conversion_threads)
                        .range(1..=256)
                        .prefix("Threads "),
                );
            });
        });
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
                ui.add(
                    egui::ProgressBar::new(done as f32 / total.max(1) as f32).desired_width(160.0),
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
            if let Some((job, request)) = self.failed_destination.clone() {
                if ui
                    .add_enabled(
                        self.picker.is_none(),
                        egui::Button::new("Choose destination..."),
                    )
                    .clicked()
                {
                    let ctx = ui.ctx().clone();
                    self.start_picker(&ctx, DialogKind::Destination { job, request });
                }
            }
            let cloud_error = self.selected_cloud_error().cloned();
            if (self.transient_error.is_some()
                || self.last_open_error.is_some()
                || cloud_error.is_some())
                && icon_button(ui, true, icons::X, "Dismiss").clicked()
            {
                self.transient_error = None;
                self.last_open_error = None;
                self.failed_destination = None;
                if let (Some(key), Some(error)) = (self.scene.selected_cloud, cloud_error) {
                    self.dismissed_cloud_errors.insert(key, error);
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
            .frame(popover_frame())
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
                            let fraction = job.fraction.unwrap_or(0.0);
                            ui.label(theme::mono(
                                format!("{:.0}%", fraction * 100.0),
                                theme::CHROME_TEXT,
                            ));
                        });
                    });
                    progress_bar(ui, job.fraction.unwrap_or(0.0));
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
            .frame(popover_frame())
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
                    progress_bar(ui, used as f32 / cap.max(1) as f32);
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
    pub(super) fn viewport_pill(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        let mut color = self.scene.selected().map(|cloud| {
            (
                cloud.view.color,
                color_availability(&cloud.metadata.attributes),
                rebuilds_from_las(&cloud.metadata.sources),
            )
        });
        let before = color.map(|(mode, ..)| mode);
        egui::Area::new(egui::Id::new("viewport_pill"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(viewport.center_bottom() - egui::vec2(0.0, 12.0))
            .movable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(12_u8)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let any_visible =
                                self.scene.clouds.iter().any(|cloud| cloud.view.visible);
                            if icon_button(ui, any_visible, icons::CORNERS_OUT, "Fit all  Shift F")
                                .clicked()
                            {
                                self.run_command(ctx, Command::FitAll);
                            }
                            let projection = &self.scene.camera.projection;
                            let (icon, hint) = match projection {
                                Projection::Perspective => {
                                    (icons::PERSPECTIVE, "Perspective: switch to orthographic  5")
                                }
                                Projection::Orthographic => {
                                    (icons::SQUARE, "Orthographic: switch to perspective  5")
                                }
                            };
                            if icon_button(ui, true, icon, hint).clicked() {
                                self.run_command(ctx, Command::ToggleProjection);
                            }
                            if ui
                                .selectable_label(
                                    self.edl.enabled,
                                    icon_text(icons::CIRCLE_HALF, theme::ICON_CHROME),
                                )
                                .on_hover_text("Eye-dome lighting  E")
                                .clicked()
                            {
                                self.run_command(ctx, Command::ToggleEdl);
                            }
                            ui.add_enabled_ui(color.is_some(), |ui| {
                                ui.menu_button(
                                    icon_text(icons::PALETTE, theme::ICON_CHROME),
                                    |ui| {
                                        if let Some((mode, availability, las_source)) = &mut color {
                                            color_choices(ui, mode, *availability, *las_source);
                                        }
                                    },
                                )
                                .response
                                .on_hover_text("Color mode")
                                .on_disabled_hover_text("Color mode: select a cloud first");
                            });
                        });
                    });
            });
        if let Some((mode, ..)) = color.filter(|(mode, ..)| Some(*mode) != before) {
            if let Err(error) = self.scene.set_color_mode(mode) {
                self.transient_error = Some(error);
            }
        }
    }
}

fn icon_text(icon: &str, size: f32) -> egui::RichText {
    egui::RichText::new(icon).size(size)
}

/// Icon-only button; the tooltip names it and its shortcut.
fn icon_button(ui: &mut egui::Ui, enabled: bool, icon: &str, hint: &str) -> egui::Response {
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

fn popover_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::SURFACE)
        .stroke(egui::Stroke::new(1.0_f32, theme::LINE))
        .corner_radius(theme::POPOVER_RADIUS)
        .inner_margin(theme::POPOVER_PADDING)
}

/// 4 px track with an accent fill.
fn progress_bar(ui: &mut egui::Ui, fraction: f32) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), theme::PROGRESS_HEIGHT),
        egui::Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, theme::PROGRESS_RADIUS, theme::DIVIDER);
    let mut done = rect;
    done.set_width(rect.width() * fraction.clamp(0.0, 1.0));
    ui.painter()
        .rect_filled(done, theme::PROGRESS_RADIUS, theme::ACCENT);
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
    let auto = performance.auto_label();
    let selected = match performance.choice {
        Choice::Auto => auto.clone(),
        Choice::Fixed(tier) => tier.name().to_owned(),
    };
    egui::ComboBox::from_id_salt("performance")
        .width(ui.available_width())
        .truncate()
        .selected_text(selected)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut performance.choice, Choice::Auto, auto);
            for tier in Tier::ALL {
                ui.selectable_value(&mut performance.choice, Choice::Fixed(tier), tier.name());
            }
        });
    if performance.pending.is_some() {
        ui.small("Memory limits apply after the scene is closed or reopened");
    }
    let max = performance.max_budget(total_points);
    ui.add(
        egui::Slider::new(&mut performance.budget, MIN_BUDGET..=max)
            .logarithmic(true)
            .text("Point budget"),
    )
    .on_hover_text(
        "Points loaded and drawn while the view rests. Higher budgets refine \
         further when you stop moving. The maximum is what GPU memory holds, \
         up to every point of the open clouds.",
    );
    ui.small(format!(
        "While moving: {} pts (auto, aims for 30 fps)",
        format_points(performance.moving_cap())
    ));
    ui.checkbox(&mut performance.adaptive_points, "Adaptive point size")
        .on_hover_text(
            "Coarse data draws as large splats that shrink as finer levels load. \
             Point size is the minimum.",
        );
}

fn edl_controls(ui: &mut egui::Ui, edl: &mut EdlSettings) {
    ui.checkbox(&mut edl.enabled, "Eye-dome lighting (E)");
    ui.add_enabled_ui(edl.enabled, |ui| {
        ui.add(egui::Slider::new(&mut edl.strength, 0.0..=5.0).text("Strength"));
        ui.add(egui::Slider::new(&mut edl.radius, 1.0..=3.0).text("Radius (px)"));
    });
}

/// Color mode choices; modes the cloud has no data for stay disabled.
fn color_choices(
    ui: &mut egui::Ui,
    color: &mut ColorMode,
    availability: ColorAvailability,
    las_source: bool,
) {
    ui.add_enabled_ui(availability.rgb, |ui| {
        ui.radio_value(color, ColorMode::Rgb, "RGB");
    });
    ui.add_enabled_ui(availability.intensity, |ui| {
        ui.radio_value(color, ColorMode::Intensity, "Intensity");
    });
    ui.add_enabled_ui(availability.classification, |ui| {
        ui.radio_value(color, ColorMode::Classification, "Classification");
    });
    ui.radio_value(color, ColorMode::Elevation, "Elevation");
    let mut uniform = match *color {
        ColorMode::Uniform(color) => color,
        _ => [0.82, 0.82, 0.82],
    };
    if ui
        .radio(matches!(color, ColorMode::Uniform(_)), "Uniform")
        .clicked()
    {
        *color = ColorMode::Uniform(uniform);
    }
    if matches!(color, ColorMode::Uniform(_)) && ui.color_edit_button_rgb(&mut uniform).changed() {
        *color = ColorMode::Uniform(uniform);
    }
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
            "No classification in this cloud. Rebuild cache to import it from a LAS source."
        } else {
            "No classification in this cloud."
        });
    }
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
