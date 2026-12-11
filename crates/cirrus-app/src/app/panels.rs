//! Title bar, tool rail, scene and properties panels, status bar and the
//! viewport pill.

use cirrus_core::Aabb;
use cirrus_render::{ColorMode, Projection, ViewerEngine};
use eframe::egui::{self, Key, Modifiers};
use egui_phosphor::regular as icons;
use glam::DVec3;

use super::{
    format_points, render_counters, CirrusApp, DialogKind, EdlSettings, Proceed, Tool,
    UnsavedChoice,
};
use crate::performance::{Choice, Performance, Tier, MIN_BUDGET};
use crate::scene::{
    color_availability, default_clip, move_pivot, rebuild_source, rebuilds_from_las,
    rotation_degrees, rotation_from_degrees, ColorAvailability,
};
use crate::theme;

const TOOLS: [(Tool, &str, &str); 7] = [
    (
        Tool::Navigate,
        icons::HAND,
        "Navigate: orbit, pan and zoom (Esc)",
    ),
    (
        Tool::Transform,
        icons::ARROWS_OUT_CARDINAL,
        "Transform: move, rotate and re-pivot the selected cloud",
    ),
    (
        Tool::Clip,
        icons::BOUNDING_BOX,
        "Clip box: edit the selected cloud's clip box",
    ),
    (
        Tool::Inspect,
        icons::INFO,
        "Inspect: click a displayed point to read its attributes",
    ),
    (
        Tool::Measure,
        icons::RULER,
        "Measure: click two displayed points (M)",
    ),
    (
        Tool::Lasso,
        icons::LASSO,
        "Lasso: drag around points to select them (L)",
    ),
    (
        Tool::Plane,
        icons::POLYGON,
        "Plane: click three points to select a slab (P)",
    ),
];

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
        if pressed(Modifiers::COMMAND, Key::O) {
            self.start_picker(ctx, DialogKind::File);
        }
        if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) {
            self.save_scene(ctx, true);
        } else if pressed(Modifiers::COMMAND, Key::S) {
            self.save_scene(ctx, false);
        }
        let shift_redo = pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        if pressed(Modifiers::COMMAND, Key::Z) {
            self.undo();
        }
        if shift_redo || pressed(Modifiers::COMMAND, Key::Y) {
            self.redo();
        }
        if pressed(Modifiers::SHIFT, Key::F) {
            self.scene.fit_all(self.viewport);
        } else if pressed(Modifiers::NONE, Key::F) {
            self.scene.fit_selected(self.viewport);
        }
        if pressed(Modifiers::NONE, Key::Num1) {
            self.scene.front();
        }
        if pressed(Modifiers::NONE, Key::Num3) {
            self.scene.side();
        }
        if pressed(Modifiers::NONE, Key::Num7) {
            self.scene.top();
        }
        if pressed(Modifiers::NONE, Key::Num5) {
            toggle_projection(&mut self.scene.camera.projection);
        }
        if pressed(Modifiers::NONE, Key::E) {
            self.edl.enabled = !self.edl.enabled;
        }
        if pressed(Modifiers::NONE, Key::M) {
            self.set_tool(Tool::Measure);
        }
        if pressed(Modifiers::NONE, Key::L) {
            self.set_tool(Tool::Lasso);
        }
        if pressed(Modifiers::NONE, Key::P) {
            self.set_tool(Tool::Plane);
        }
        if pressed(Modifiers::COMMAND, Key::I) {
            self.select(cirrus_core::edits::SelectOp::Invert, false);
        }
        let delete = pressed(Modifiers::NONE, Key::Delete);
        if (delete || pressed(Modifiers::NONE, Key::Backspace)) && self.scene.selection.is_some() {
            self.commit_pending(None);
        }
        if pressed(Modifiers::NONE, Key::Enter) && self.scene.selection.is_some() {
            // A scene replace or a class removal can leave it without an entry.
            let class = self.edit_tool.last_class.filter(|class| {
                self.scene
                    .classes
                    .entries()
                    .any(|entry| entry.index == *class)
            });
            match class {
                Some(class) => self.commit_pending(Some(class)),
                None => {
                    self.edit_tool.message = Some("Assign a class once to use Enter.".to_owned())
                }
            }
        }
    }

    pub(super) fn title_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong("Cirrus");
            ui.separator();
            let ctx = ui.ctx().clone();
            let can_pick = self.engine.is_some() && self.picker.is_none();
            ui.add_enabled_ui(can_pick, |ui| {
                ui.menu_button(icon_text(icons::FOLDER_OPEN, theme::ICON_CHROME), |ui| {
                    if ui
                        .button(format!("{} Open cloud...", icons::FILE))
                        .on_hover_text("LAS, LAZ, E57, PLY, or metadata.json (Ctrl+O)")
                        .clicked()
                    {
                        self.start_picker(&ctx, DialogKind::File);
                    }
                    if ui
                        .button(format!("{} Open .octree folder...", icons::FOLDER))
                        .clicked()
                    {
                        self.start_picker(&ctx, DialogKind::Directory);
                    }
                    ui.separator();
                    if ui
                        .add_enabled(
                            !self.scene_busy(),
                            egui::Button::new(format!("{} Open scene...", icons::FILE_CLOUD)),
                        )
                        .on_hover_text("Replace this scene with a saved .cirrus-scene file")
                        .on_disabled_hover_text("Wait for the scene save or open to finish")
                        .clicked()
                    {
                        self.proceed(&ctx, Proceed::OpenScene, None);
                    }
                })
                .response
                .on_hover_text("Open a cloud or .octree folder (Ctrl+O)")
                .on_disabled_hover_text("Open is unavailable while a file picker is open");
            });
            let can_save = !self.scene_busy();
            if icon_button(ui, can_save, icons::FLOPPY_DISK, "Save scene (Ctrl+S)").clicked() {
                self.save_scene(&ctx, false);
            }
            if icon_button(
                ui,
                can_save,
                icons::FLOPPY_DISK_BACK,
                "Save scene as... (Ctrl+Shift+S)",
            )
            .clicked()
            {
                self.save_scene(&ctx, true);
            }
            let name = self
                .scene_path
                .as_ref()
                .and_then(|path| path.file_stem())
                .map_or_else(|| "Untitled scene".into(), |stem| stem.to_string_lossy());
            let dirty = self.scene.is_dirty();
            ui.label(if dirty {
                format!("{name} *")
            } else {
                name.into_owned()
            })
            .on_hover_text(if dirty { "Unsaved changes" } else { "Saved" });
            ui.separator();
            if icon_button(ui, true, icons::ARROW_U_UP_LEFT, "Undo (Ctrl+Z)").clicked() {
                self.undo();
            }
            if icon_button(
                ui,
                true,
                icons::ARROW_U_UP_RIGHT,
                "Redo (Ctrl+Y or Ctrl+Shift+Z)",
            )
            .clicked()
            {
                self.redo();
            }
            ui.separator();
            ui.menu_button("Filters", |ui| {
                for (kind, info) in cirrus_core::edits::FILTERS.into_iter().enumerate() {
                    if ui.button(format!("{}…", info.name)).clicked() {
                        self.filter_dialog.open(kind);
                    }
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("Filters…").clicked() {
                    self.filter_dialog.help = true;
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(cloud) = self.scene.selected() {
                    ui.label(format!(
                        "{} - {} pts",
                        cloud.name,
                        format_points(cloud.metadata.points)
                    ));
                }
            });
        });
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

    pub(super) fn tool_rail(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            for (tool, icon, hint) in TOOLS {
                if ui
                    .selectable_label(self.tool == tool, icon_text(icon, theme::ICON_RAIL))
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.set_tool(tool);
                }
            }
        });
    }

    pub(super) fn scene_panel(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::label_caps("Scene"));
        let mut cancel = None;
        for (job, status) in &self.jobs {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new());
                ui.label(&status.name).on_hover_text(&status.message);
                ui.small(match status.fraction {
                    Some(fraction) => format!("Converting {:.0}%", fraction * 100.0),
                    None => "Opening".to_owned(),
                })
                .on_hover_text(&status.message);
                if icon_button(ui, true, icons::X, "Cancel opening").clicked() {
                    cancel = Some(*job);
                }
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
        let mut visibility = None;
        let mut action = None;
        for cloud in &self.scene.clouds {
            let key = cloud.key;
            ui.horizontal(|ui| {
                let (icon, hint) = if cloud.view.visible {
                    (icons::EYE, "Hide")
                } else {
                    (icons::EYE_SLASH, "Show")
                };
                if icon_button(ui, true, icon, hint).clicked() {
                    visibility = Some((key, !cloud.view.visible));
                }
                let row = ui
                    .selectable_label(self.scene.selected_cloud == Some(key), &cloud.name)
                    .on_hover_text(format!(
                        "{} points\n{}\nDouble-click to fit (shown clouds), right-click for more",
                        cloud.metadata.points,
                        cloud.output_path.display()
                    ));
                if row.double_clicked() && cloud.view.visible {
                    action = Some((key, RowAction::Fit));
                } else if row.clicked() {
                    action = Some((key, RowAction::Select));
                }
                row.context_menu(|ui| {
                    if ui
                        .add_enabled(
                            cloud.view.visible,
                            egui::Button::new(format!("{} Fit", icons::CORNERS_OUT)),
                        )
                        .on_disabled_hover_text("Show the cloud to fit it")
                        .clicked()
                    {
                        action = Some((key, RowAction::Fit));
                    }
                    if ui.button(format!("{} Close", icons::X)).clicked() {
                        action = Some((key, RowAction::Close));
                    }
                    let rebuild = rebuild_source(&cloud.metadata.sources);
                    let hint = match &rebuild {
                        Ok(_) => "Close every cloud using this cache and convert it again",
                        Err(reason) => reason.as_str(),
                    };
                    if ui
                        .add_enabled(
                            rebuild.is_ok(),
                            egui::Button::new(format!("{} Rebuild cache", icons::ARROWS_CLOCKWISE)),
                        )
                        .on_hover_text(hint)
                        .on_disabled_hover_text(hint)
                        .clicked()
                    {
                        action = Some((key, RowAction::Rebuild));
                    }
                });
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
                            && !end.source_identity.same_content(&cloud.source_identity)
                    });
                if changed {
                    ui.colored_label(ui.visuals().warn_fg_color, icons::LINK_BREAK)
                        .on_hover_text(
                            "Source changed since its measurements were taken; they stay unavailable",
                        );
                }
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
                        .button(format!("{} Relink...", icons::LINK_SIMPLE))
                        .on_hover_text("Choose the moved .octree folder")
                        .clicked()
                    {
                        missing_action = Some((saved.id, true));
                    }
                    if ui
                        .button(format!("{} Remove from scene", icons::X))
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
        if let Some((key, visible)) = visibility {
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
            RowAction::Fit => self.scene.fit_selected(self.viewport),
            RowAction::Rebuild => self.rebuild_selected_cloud(),
            RowAction::Select | RowAction::Close => {}
        }
    }

    /// Plane picks and tolerance, or the lasso hint.
    fn edit_section(&mut self, ui: &mut egui::Ui) {
        let plane = self.tool == Tool::Plane;
        let mut retune = false;
        egui::CollapsingHeader::new(if plane { "Plane" } else { "Lasso" })
            .default_open(true)
            .show(ui, |ui| {
                let tool = &mut self.edit_tool;
                if plane {
                    ui.label("Tolerance (scene units)");
                    let field = ui.add(
                        egui::DragValue::new(&mut tool.tolerance)
                            .range(0.0001..=f64::MAX)
                            .speed(0.001),
                    );
                    retune = field.drag_stopped() || field.lost_focus();
                    ui.label(format!("{} of 3 points picked", tool.picks.len()));
                    ui.small("Shift adds, Alt subtracts; drags orbit.");
                } else {
                    ui.small("Drag around points to select them. Shift adds, Alt subtracts; right-drag orbits.");
                }
            });
        if retune {
            self.retune_plane();
        }
    }

    /// The selection's count and actions, shown in the floating bar.
    fn selection_actions(&mut self, ui: &mut egui::Ui) {
        if let Some(count) = self.selection_count() {
            ui.label(count);
        }
        let (mut commit, mut new_class, mut clear) = (None, false, false);
        ui.horizontal(|ui| {
            if ui
                .button("Delete")
                .on_hover_text("Delete (Delete)")
                .clicked()
            {
                commit = Some(None);
            }
            ui.menu_button(format!("Assign to {}", icons::CARET_DOWN), |ui| {
                for entry in self
                    .scene
                    .classes
                    .entries()
                    .filter(|entry| entry.index < 256)
                {
                    if ui.button(&entry.name).clicked() {
                        commit = Some(Some(entry.index));
                    }
                }
            })
            .response
            .on_hover_text("Enter repeats the last class");
            new_class = ui.button("New class from selection…").clicked();
            clear = ui.button("Clear").on_hover_text("Clear (Esc)").clicked();
        });
        if let Some(target) = commit {
            self.commit_pending(target);
        }
        if new_class {
            self.open_class_form(true);
        }
        if clear {
            self.clear_pending();
        }
    }

    /// The selection's actions floating above the viewport pill.
    pub(super) fn selection_bar(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        if self.scene.selection.is_none() {
            return;
        }
        egui::Area::new(egui::Id::new("selection_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(viewport.center_bottom() - egui::vec2(0.0, 64.0))
            .movable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(12_u8)
                    .show(ui, |ui| self.selection_actions(ui));
            });
    }

    pub(super) fn properties_panel(&mut self, ui: &mut egui::Ui) {
        let tool = self.tool;
        let open_with = |section| (self.tool_changed && tool == section).then_some(true);
        let (open_transform, open_clip, open_measure) = (
            open_with(Tool::Transform),
            open_with(Tool::Clip),
            open_with(Tool::Measure),
        );
        if matches!(tool, Tool::Lasso | Tool::Plane) {
            self.edit_section(ui);
        }
        let Some(cloud) = self.scene.selected() else {
            egui::CollapsingHeader::new("Display")
                .default_open(true)
                .show(ui, |ui| {
                    edl_controls(ui, &mut self.edl);
                    performance_controls(
                        ui,
                        &mut self.performance,
                        self.scene.clouds.iter().map(|c| c.metadata.points).sum(),
                    );
                });
            self.measurements_section(ui, open_measure);
            self.conversion_section(ui);
            ui.label("Open a cloud to view its properties");
            return;
        };
        let key = cloud.key;
        let availability = color_availability(&cloud.metadata.attributes);
        let las_source = rebuilds_from_las(&cloud.metadata.sources);

        let mut color = cloud.view.color;
        let mut point_size = cloud.view.point_size;
        let mut size_changed = false;
        egui::CollapsingHeader::new("Display")
            .default_open(true)
            .show(ui, |ui| {
                ui.label("Color");
                color_choices(ui, &mut color, availability, las_source);
                ui.label("Point size (physical pixels)");
                size_changed = ui
                    .add(
                        egui::DragValue::new(&mut point_size)
                            .range(1.0..=20.0)
                            .speed(0.25),
                    )
                    .changed();
                ui.separator();
                edl_controls(ui, &mut self.edl);
                performance_controls(
                    ui,
                    &mut self.performance,
                    self.scene.clouds.iter().map(|c| c.metadata.points).sum(),
                );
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

        egui::CollapsingHeader::new("Info").show(ui, |ui| {
            ui.label(format!("{} points", cloud.metadata.points));
            let bounds = &cloud.metadata.bounding_box;
            ui.small(format!("Min {:.3?}", bounds.min));
            ui.small(format!("Max {:.3?}", bounds.max));
            ui.small(format!("Spacing {:.3}", cloud.metadata.spacing));
            let attributes = cloud
                .metadata
                .attributes
                .iter()
                .map(|attribute| attribute.name.as_str())
                .collect::<Vec<_>>();
            ui.small(format!("Attributes: {}", attributes.join(", ")));
            ui.small(format!("Cache: {}", cloud.output_path.display()));
            match rebuild_source(&cloud.metadata.sources) {
                Ok(source) => ui.small(format!("Rebuild source: {}", source.display())),
                Err(reason) => ui.small(reason),
            };
        });
        let color_changed = color != cloud.view.color;
        self.measurements_section(ui, open_measure);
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
    fn measurements_section(&mut self, ui: &mut egui::Ui, open: Option<bool>) {
        let mut measure_action = None;
        egui::CollapsingHeader::new("Measurements")
            .open(open)
            .show(ui, |ui| {
                ui.small(
                    "Distances in source units. Measure tool (M): click two displayed points.",
                );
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
                                label,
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
                            ui.small(format!(
                                "ΔX {:.3}  ΔY {:.3}  ΔZ {:.3}",
                                delta.x, delta.y, delta.z
                            ))
                        }
                        None => ui.small("A measured cloud is missing or its source changed."),
                    };
                }
            });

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
    }

    pub(super) fn status_bar(&mut self, ui: &mut egui::Ui, status: &str) {
        ui.horizontal(|ui| {
            ui.label(status);
            if let Some(fraction) = self.jobs.values().next().and_then(|job| job.fraction) {
                ui.add(egui::ProgressBar::new(fraction).desired_width(160.0));
            }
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
                ui.small(render_counters(stats, self.scene.limits));
                if icon_button(ui, true, icons::FOLDER_OPEN, "Open log folder").clicked() {
                    if let Err(error) = crate::dev_log::open_log_dir() {
                        self.transient_error = Some(format!("Open log folder failed: {error}"));
                    }
                }
                let mut debug = self.dev_log.is_some();
                if ui
                    .checkbox(&mut debug, "Debug mode")
                    .on_hover_text("Record a usage log for each session; kept across restarts")
                    .changed()
                {
                    self.set_debug_mode(debug);
                    if debug {
                        self.log_startup();
                    }
                }
            });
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
                            if icon_button(ui, any_visible, icons::CORNERS_OUT, "Fit all (Shift+F)")
                                .clicked()
                            {
                                self.scene.fit_all(self.viewport);
                            }
                            let projection = &mut self.scene.camera.projection;
                            let (icon, hint) = match projection {
                                Projection::Perspective => (
                                    icons::PERSPECTIVE,
                                    "Perspective: switch to orthographic (5)",
                                ),
                                Projection::Orthographic => {
                                    (icons::SQUARE, "Orthographic: switch to perspective (5)")
                                }
                            };
                            if icon_button(ui, true, icon, hint).clicked() {
                                toggle_projection(projection);
                            }
                            if ui
                                .selectable_label(
                                    self.edl.enabled,
                                    icon_text(icons::CIRCLE_HALF, theme::ICON_CHROME),
                                )
                                .on_hover_text("Eye-dome lighting (E)")
                                .clicked()
                            {
                                self.edl.enabled = !self.edl.enabled;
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

fn toggle_projection(projection: &mut Projection) {
    *projection = match projection {
        Projection::Perspective => Projection::Orthographic,
        Projection::Orthographic => Projection::Perspective,
    };
}

fn performance_controls(ui: &mut egui::Ui, performance: &mut Performance, total_points: u64) {
    let auto = performance.auto_label();
    let selected = match performance.choice {
        Choice::Auto => auto.clone(),
        Choice::Fixed(tier) => tier.name().to_owned(),
    };
    egui::ComboBox::from_label("Performance")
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
            let response = ui.add(egui::DragValue::new(&mut value[axis]).speed(speed));
            edit.0 |= response.changed();
            edit.1 |= response.drag_stopped() || response.lost_focus();
        }
        edit
    })
    .inner
}
