//! The Georeference tool's Control points panel and picking.

use std::path::Path;

use eframe::egui;
use egui_phosphor::regular as icons;
use nebula_render::PickHit;

use super::panels::icon_button;
use super::register_panel::caps_header;
use super::{DialogKind, NebulaApp, Tool};
use crate::georef::{picked_world, GeorefSession};
use crate::register_tool::pick_sigma;
use crate::registration::mm;
use crate::scene::ppm_text;
use crate::theme;

impl NebulaApp {
    /// Starts a Georeference session unless one is kept.
    pub(super) fn start_georef(&mut self) {
        if self.georef.is_none() {
            self.georef = Some(GeorefSession::new(&self.scene));
        }
    }

    /// Feeds a viewport pick to the session; the status line says what it did.
    pub(super) fn georef_pick(&mut self, hit: Option<PickHit>) {
        let Some(session) = self.georef.as_mut() else {
            return;
        };
        let message = match hit {
            None => "No displayed point there.".to_owned(),
            Some(hit) => match session.pick(&self.scene, &hit.point) {
                Ok(index) => {
                    let sigma = self
                        .scene
                        .clouds
                        .iter()
                        .find(|c| c.key == hit.point.cloud)
                        .map_or(0.0, |c| pick_sigma(c, &hit.point.node_name));
                    format!(
                        "Picked {} ±{} mm at this zoom · zoom in to refine",
                        session.points[index].name,
                        mm(sigma)
                    )
                }
                Err(reason) => reason,
            },
        };
        self.edit_tool.message = Some(message);
    }

    /// The session's marks in Georeference; else the record's while its
    /// Results row is selected.
    pub(super) fn georef_marks(&self) -> Vec<crate::viewport::PickMark> {
        let row = super::results_panel::ResultRow::Georeference;
        match (&self.georef, &self.scene.georeference, self.tool) {
            (Some(g), _, Tool::Georeference) => {
                crate::georef::marks(&self.scene, &g.points, g.selected)
            }
            (_, Some(record), tool)
                if tool != Tool::Georeference && self.results_selected.contains(&row) =>
            {
                crate::georef::marks(&self.scene, &record.points, None)
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn georef_hint(&self) -> String {
        let Some(session) = &self.georef else {
            return "Add a point or Import CSV…".to_owned();
        };
        let name = |i: usize| &session.points[i].name;
        match (session.selected, session.awaiting()) {
            _ if session.points.is_empty() => "Add a point or Import CSV…".to_owned(),
            (Some(i), _) => format!("Click the new point for {}", name(i)),
            (None, Some(i)) => format!("Click the point for {} · Esc leaves", name(i)),
            (None, None) => "Apply moves every cloud as one undo step".to_owned(),
        }
    }

    /// Appends the file's control points; the status line says how it went.
    pub(super) fn import_control_points(&mut self, path: &Path) {
        let Some(session) = self.georef.as_mut() else {
            return;
        };
        let result = std::fs::read_to_string(path)
            .map_err(|error| format!("Not imported: {error}"))
            .and_then(|text| session.import(&text));
        self.edit_tool.message = Some(match result {
            Ok(1) => "Imported 1 point.".to_owned(),
            Ok(count) => format!("Imported {count} points."),
            Err(error) => error,
        });
    }

    /// One row per control point, then `+ Point` and `Import CSV…`; a number
    /// click selects (or deselects) its row.
    pub(super) fn control_points_ui(&mut self, ui: &mut egui::Ui) {
        caps_header(ui, "Control points", "3 needed, 4+ better");
        let scene = &self.scene;
        let Some(session) = self.georef.as_mut() else {
            return;
        };
        let awaiting = session.awaiting();
        let solve = session.solve(scene);
        let solved: Vec<usize> = session.pairs(scene).iter().map(|(i, _)| *i).collect();
        let mono = |text: String| theme::mono(text, theme::CHROME_TEXT);
        let (mut clicked, mut remove) = (None, None);
        let spacing = ui.spacing().item_spacing * egui::vec2(2.0, 1.0);
        egui::ScrollArea::vertical()
            .max_height(260.0)
            .show(ui, |ui| {
                egui::Grid::new("control_points_rows")
                    .num_columns(9)
                    .spacing(spacing)
                    .show(ui, |ui| {
                        ui.label("");
                        for head in ["#", "Name", "X (E)", "Y (N)", "Z", "Picked", "Residual"] {
                            ui.label(egui::RichText::new(head).color(theme::INK_3));
                        }
                        ui.end_row();
                        for (index, point) in session.points.iter_mut().enumerate() {
                            let use_label = format!("Use {}", point.name);
                            let check = ui.add(egui::Checkbox::without_text(&mut point.enabled));
                            check.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::Checkbox,
                                    true,
                                    point.enabled,
                                    use_label.clone(),
                                )
                            });
                            let number = mono((index + 1).to_string());
                            if ui
                                .selectable_label(session.selected == Some(index), number)
                                .clicked()
                            {
                                clicked = Some(index);
                            }
                            ui.add(egui::TextEdit::singleline(&mut point.name).desired_width(56.0));
                            for value in &mut point.surveyed {
                                ui.add(egui::DragValue::new(value).speed(0.0).fixed_decimals(3));
                            }
                            let picked = if picked_world(scene, point).is_some() {
                                "✓".to_owned()
                            } else if awaiting == Some(index) {
                                format!("Click the point for {}", point.name)
                            } else {
                                "—".to_owned()
                            };
                            ui.label(picked);
                            match (solved.iter().position(|&i| i == index), &solve) {
                                _ if !point.enabled => ui.label(mono("off".to_owned())),
                                (Some(j), Ok(s)) if s.flagged[j] => ui
                                    .label(
                                        mono(format!("{} mm", mm(s.errors[j]))).color(theme::ERROR),
                                    )
                                    .on_hover_text("Check this point"),
                                (Some(j), Ok(s)) => {
                                    ui.label(mono(format!("{} mm", mm(s.errors[j]))))
                                }
                                _ => ui.label(""),
                            };
                            if icon_button(ui, true, icons::TRASH, "Remove point").clicked() {
                                remove = Some(index);
                            }
                            ui.end_row();
                        }
                    });
            });
        let mut import = false;
        ui.horizontal(|ui| {
            if ui.button("+ Point").clicked() {
                session.add_point();
            }
            import = ui.button("Import CSV…").clicked();
        });
        let implied = |ui: &mut egui::Ui, text: String| {
            ui.label(egui::RichText::new(text).color(theme::INK_3));
        };
        ui.horizontal(|ui| {
            ui.checkbox(&mut session.options.keep_vertical, "Keep vertical");
            if let Ok(s) = &solve {
                implied(ui, format!("tilt {:.2}°", s.implied_tilt_deg));
            }
            ui.checkbox(&mut session.options.estimate_scale, "Estimate scale");
            if let Ok(s) = &solve {
                let scale = s.implied_scale;
                implied(ui, format!("{scale:.4} ({})", ppm_text(scale)));
            }
            ui.with_layout(
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| match &solve {
                    Ok(s) => {
                        ui.label(format!("RMS {} mm", mm(s.rmse)));
                    }
                    Err(reason) if solved.len() >= 3 => {
                        ui.label(egui::RichText::new(reason).color(theme::WARNING));
                    }
                    Err(_) => {}
                },
            );
        });
        let mut crs = None;
        ui.horizontal(|ui| {
            let label = ui.label("EPSG");
            let code = |text: &str| text.trim().parse::<u32>().ok().filter(|&c| c > 0);
            let text = session.epsg.trim();
            let valid = text.is_empty() || code(text).is_some();
            let mut edit = egui::TextEdit::singleline(&mut session.epsg).desired_width(80.0);
            if !valid {
                edit = edit.text_color(theme::ERROR);
            }
            let mut response = ui.add(edit).labelled_by(label.id);
            if !valid {
                response = response.on_hover_text("EPSG codes are whole numbers above 0");
            }
            // The code is scene data, written as typed; invalid text leaves it.
            if response.changed() {
                let text = session.epsg.trim();
                if text.is_empty() {
                    crs = Some(None);
                } else if let Some(c) = code(text) {
                    crs = Some(Some(c));
                }
            }
        });
        if let Some(index) = clicked {
            session.selected = (session.selected != Some(index)).then_some(index);
        }
        if let Some(index) = remove {
            session.remove(index);
        }
        let count = scene.clouds.len();
        let blocked = match (&solve, self.unresolved_clouds.first()) {
            (Err(reason), _) => Some(reason.clone()),
            (Ok(_), Some(cloud)) => Some(format!("Open or relink {} first", cloud.name)),
            (Ok(_), None) => None,
        };
        let (mut cancel, mut apply) = (false, false);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if count == 1 {
                    "Apply to 1 cloud".to_owned()
                } else {
                    format!("Apply to {count} clouds")
                };
                let button = ui.add_enabled(blocked.is_none(), theme::primary_button(&label));
                apply = match &blocked {
                    Some(reason) => {
                        button.on_disabled_hover_text(reason);
                        false
                    }
                    None => button.clicked(),
                };
                cancel = ui.button("Cancel").clicked();
            });
        });
        if let Some(crs) = crs {
            self.scene.set_crs(crs);
        }
        if import {
            self.start_picker(&ui.ctx().clone(), DialogKind::ControlPointsCsv);
        }
        if cancel {
            self.georef = None;
            self.set_tool(Tool::Navigate);
        }
        if apply {
            let session = self.georef.as_ref().expect("checked above");
            self.edit_tool.message = Some(match session.apply(&mut self.scene) {
                Ok(1) => "Georeferenced 1 cloud. Ctrl Z undoes it.".to_owned(),
                Ok(n) => format!("Georeferenced {n} clouds. Ctrl Z undoes it."),
                Err(error) => error,
            });
            self.scene.fit_all(self.viewport);
            self.georef = Some(GeorefSession::new(&self.scene));
        }
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::Queryable;

    use crate::app::{Panel, Tool};
    use crate::commands::Command;
    use crate::scene::tests::two_cloud_scene;

    #[test]
    fn control_points_panel_follows_the_tool() {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        harness.run();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::Tool(Tool::Georeference));
        harness.run();
        let (surface, ..) = harness
            .state()
            .dock
            .find_tab(&Panel::ControlPoints)
            .expect("a Control points tab");
        assert!(!surface.is_main());

        for _ in 0..2 {
            harness.get_by_label("+ Point").click();
            harness.run();
        }
        for name in ["CP01", "CP02"] {
            assert!(harness.get_all_by_value(name).next().is_some(), "{name}");
        }

        harness.key_press(eframe::egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Navigate);
        assert!(harness
            .state()
            .dock
            .find_tab(&Panel::ControlPoints)
            .is_none());
        assert!(harness.state().georef.is_some());
    }

    #[test]
    fn rows_on_a_closed_cloud_draw_unpicked() {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        app.georef = Some(crate::georef::tests::solvable(&app.scene));
        harness.run();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::Tool(Tool::Georeference));
        harness.run();
        harness.get_by_label_contains("RMS ");
        assert!(harness.query_by_label("—").is_none());

        let key = harness.state().scene.clouds[1].key;
        harness.state_mut().scene.remove_cloud(key);
        harness.run();
        assert_eq!(harness.get_all_by_label("—").count(), 2);
    }

    #[test]
    fn epsg_field_sets_the_crs() {
        use eframe::egui::{Event, Key};
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        harness.run();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::Tool(Tool::Georeference));
        harness.run();
        harness
            .get_by_role_and_label(eframe::egui::accesskit::Role::TextInput, "EPSG")
            .click();
        harness.run();
        harness.event(Event::Text("25829".into()));
        harness.run();
        assert_eq!(harness.state().scene.crs, Some(25829));
        harness.event(Event::Text("abc".into()));
        harness.run();
        assert_eq!(harness.state().scene.crs, Some(25829));
        for _ in 0..8 {
            harness.key_press(Key::Backspace);
        }
        harness.run();
        assert_eq!(harness.state().scene.crs, None);
    }

    #[test]
    fn apply_waits_for_unresolved_clouds() {
        use crate::scene::SourceIdentity;
        use crate::scene_file::{CloudDto, ColorDto, TransformDto};
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        app.georef = Some(crate::georef::tests::solvable(&app.scene));
        app.unresolved_clouds.push(CloudDto {
            id: 9,
            name: "Scan 9".into(),
            original_input: "C:/data/scan9.las".into(),
            output_path: "C:/data/scan9.octree".into(),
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
        harness.run();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::Tool(Tool::Georeference));
        harness.run();
        // The disabled hover only shows on a disabled button.
        harness.get_by_label("Apply to 2 clouds").hover();
        harness.run();
        harness.get_by_label("Open or relink Scan 9 first");
        harness.get_by_label("Apply to 2 clouds").click();
        harness.run();
        assert_eq!(harness.state().edit_tool.message, None);

        harness.state_mut().unresolved_clouds.clear();
        harness.run();
        harness.get_by_label("Apply to 2 clouds").click();
        harness.run();
        assert_eq!(
            harness.state().edit_tool.message.as_deref(),
            Some("Georeferenced 2 clouds. Ctrl Z undoes it.")
        );
    }

    #[test]
    #[ignore]
    fn snapshot_control_points_panel() {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        app.scene.crs = Some(25829);
        let mut session = crate::georef::tests::solvable(&app.scene);
        session.points.last_mut().unwrap().pick = None;
        app.georef = Some(session);
        harness.run();
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::Tool(Tool::Georeference));
        harness.run();
        harness.run();
        harness.snapshot_options(
            "control_points_panel",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }
}
