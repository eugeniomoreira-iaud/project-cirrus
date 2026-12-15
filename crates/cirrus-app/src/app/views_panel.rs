//! The Views panel: saved views, their timing, and the camera path output.

use std::path::PathBuf;

use cirrus_render::quality::check_output_size;
use eframe::egui;
use egui_phosphor::regular as icons;

use super::look_panel::output_rows;
use super::{CirrusApp, DialogKind};
use crate::path::Timeline;
use crate::theme;
use crate::views::{apply_view, capture_view, ViewsState};

pub(super) struct ViewsPanel {
    selected: usize,
    custom_size: bool,
    /// The picked output folder; the scene's folder when `None`.
    pub folder: Option<PathBuf>,
    name: String,
    resume: bool,
    /// Scroll to the path output on the next frame (Render path…).
    pub scroll_to_path: bool,
    /// The views before an edit still in progress; one undo step when it ends.
    pub(super) before: Option<ViewsState>,
}

impl Default for ViewsPanel {
    fn default() -> Self {
        Self {
            selected: 0,
            custom_size: false,
            folder: None,
            name: "path".to_owned(),
            resume: false,
            scroll_to_path: false,
            before: None,
        }
    }
}

fn seconds(ui: &mut egui::Ui, label: &str, value: &mut f32, min: f32) {
    ui.horizontal(|ui| {
        ui.label(label);
        theme::with_mono_numbers(ui, |ui| {
            ui.add(
                egui::DragValue::new(value)
                    .range(min..=600.0)
                    .speed(0.1)
                    .suffix(" s"),
            );
        });
    });
}

impl CirrusApp {
    fn path_folder(&self) -> Option<PathBuf> {
        self.views_panel.folder.clone().or_else(|| {
            self.scene_path
                .as_deref()
                .and_then(std::path::Path::parent)
                .map(PathBuf::from)
        })
    }

    #[allow(clippy::needless_range_loop)] // rows are edited in place and reordered by index
    pub(super) fn views_panel(&mut self, ui: &mut egui::Ui) {
        let mut views = self.scene.views.clone();
        let mut apply = None;
        let scroll = std::mem::take(&mut self.views_panel.scroll_to_path);
        egui::ScrollArea::vertical().show(ui, |ui| {
            let count = views.views.len();
            let selected = &mut self.views_panel.selected;
            *selected = (*selected).min(count.saturating_sub(1));
            let mut moved = None;
            let mut delete = None;
            let mut update = None;
            for i in 0..count {
                let fill = if i == *selected {
                    theme::SELECTED
                } else {
                    egui::Color32::TRANSPARENT
                };
                let (_, dropped) = ui.dnd_drop_zone::<usize, ()>(
                    egui::Frame::new().fill(fill).inner_margin(2.0),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.dnd_drag_source(egui::Id::new(("view_row", i)), i, |ui| {
                                ui.label(icons::DOTS_SIX_VERTICAL);
                            });
                            let name = ui.add(
                                egui::TextEdit::singleline(&mut views.views[i].name)
                                    .desired_width(ui.available_width()),
                            );
                            if name.gained_focus() || name.clicked() {
                                *selected = i;
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Apply").clicked() {
                                *selected = i;
                                apply = Some(i);
                            }
                            if ui.button("Update from current").clicked() {
                                *selected = i;
                                update = Some(i);
                            }
                            if ui.button("Delete").clicked() {
                                delete = Some(i);
                            }
                        });
                    },
                );
                if let Some(from) = dropped {
                    moved = Some((*from, i));
                }
            }
            if let Some(i) = update {
                let view = &mut views.views[i];
                let fresh = capture_view(&self.scene, &self.look, &view.name);
                *view = crate::views::ViewDto {
                    step_s: view.step_s,
                    hold_s: view.hold_s,
                    ..fresh
                };
            }
            if let Some((from, to)) = moved {
                let view = views.views.remove(from);
                views.views.insert(to, view);
                *selected = to;
            }
            if let Some(i) = delete {
                views.views.remove(i);
            }
            if ui.button("Add view").clicked() {
                let name = format!("View {}", count + 1);
                views
                    .views
                    .push(capture_view(&self.scene, &self.look, &name));
                *selected = count;
            }
            ui.separator();
            if let Some(view) = views.views.get_mut(*selected) {
                if *selected > 0 {
                    seconds(ui, "Step", &mut view.step_s, 0.1);
                }
                seconds(ui, "Hold", &mut view.hold_s, 0.0);
            }
            ui.horizontal(|ui| {
                ui.label("Frame rate");
                egui::ComboBox::from_id_salt("path_fps")
                    .selected_text(format!("{} fps", views.path.fps))
                    .show_ui(ui, |ui| {
                        for fps in [24, 30, 60] {
                            ui.selectable_value(&mut views.path.fps, fps, format!("{fps} fps"));
                        }
                    });
            });
            let timeline = Timeline::new(&views.views);
            ui.label(format!(
                "Total {:.1} s · {} frames",
                timeline.total(),
                timeline.frames(views.path.fps)
            ));
            ui.separator();
            let open = scroll.then_some(true);
            let header = egui::CollapsingHeader::new("Path output")
                .default_open(true)
                .open(open)
                .show(ui, |ui| self.path_output(ui, !views.views.is_empty()));
            if scroll {
                header.header_response.scroll_to_me(Some(egui::Align::TOP));
            }
        });
        if let Some(i) = apply {
            if let Some(view) = views.views.get(i) {
                self.look = apply_view(&mut self.scene, view);
            }
        }
        if views != self.scene.views {
            self.views_panel
                .before
                .get_or_insert_with(|| self.scene.views.clone());
            self.scene.views = views;
        }
        // A drag or a text edit is one undo step: it ends with the drag or the focus.
        let ctx = ui.ctx();
        if ctx.dragged_id().is_none() && !ctx.wants_keyboard_input() {
            if let Some(before) = self.views_panel.before.take() {
                let after = std::mem::replace(&mut self.scene.views, before);
                self.scene.set_views(after);
            }
        }
    }

    fn path_output(&mut self, ui: &mut egui::Ui, has_views: bool) {
        let max = self.render_state.as_ref().map_or(u32::MAX, |state| {
            state.device.limits().max_texture_dimension_2d
        });
        let auto_budget = self.performance.tier().max_budget(self.performance.memory);
        output_rows(
            ui,
            &mut self.render_path,
            &mut self.views_panel.custom_size,
            auto_budget,
        );
        let folder = self.path_folder();
        ui.horizontal(|ui| {
            ui.label("Folder");
            let text = folder
                .as_ref()
                .map_or("Pick a folder".to_owned(), |f| f.display().to_string());
            if ui.button(text).clicked() {
                self.start_picker(&ui.ctx().clone(), DialogKind::PathFolder);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut self.views_panel.name);
        });
        ui.checkbox(&mut self.views_panel.resume, "Resume");
        let name = self.views_panel.name.trim().to_owned();
        let state = self
            .command_state(crate::commands::Command::RenderPath)
            .map_err(str::to_owned)
            .and_then(|()| check_output_size(self.render_path.size, max))
            .and_then(|()| {
                if !has_views {
                    Err("Add a view first".to_owned())
                } else if folder.is_none() {
                    Err("Pick a folder".to_owned())
                } else if name.is_empty() {
                    Err("Name the path".to_owned())
                } else {
                    Ok(())
                }
            });
        let response = ui.add_enabled(state.is_ok(), theme::primary_button("Render path…"));
        let response = match &state {
            Err(reason) => response.on_disabled_hover_text(reason),
            Ok(()) => response,
        };
        if response.clicked() {
            if let Some(folder) = folder {
                let resume = self.views_panel.resume;
                self.start_path_render(folder, name, resume);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::Tool;
    use crate::commands::Command;
    use egui_kittest::kittest::{NodeT, Queryable};

    fn harness() -> egui_kittest::Harness<'static, crate::app::CirrusApp> {
        let mut harness = crate::app::tests::app_harness();
        harness.state_mut().set_tool(Tool::Render);
        harness.run();
        harness
    }

    #[test]
    fn add_apply_update_delete_views() {
        let mut harness = harness();
        harness.get_by_label("Add view").click();
        harness.run();
        assert_eq!(harness.state().scene.views.views[0].name, "View 1");
        let saved = harness.state().scene.camera.clone();
        harness.state_mut().scene.camera.yaw += 1.0;
        harness.get_by_label("Apply").click();
        harness.run();
        assert_eq!(harness.state().scene.camera, saved);
        harness.state_mut().scene.camera.yaw += 1.0;
        let moved = harness.state().scene.camera.clone();
        harness.get_by_label("Update from current").click();
        harness.run();
        assert_eq!(
            crate::scene_file::CameraDto::from(&moved),
            harness.state().scene.views.views[0].camera
        );
        harness.get_by_label("Delete").click();
        harness.run();
        assert!(harness.state().scene.views.views.is_empty());
        harness.state_mut().scene.undo();
        assert_eq!(harness.state().scene.views.views.len(), 1);
    }

    #[test]
    fn step_and_hold_edit_the_selected_view() {
        let mut harness = harness();
        for _ in 0..2 {
            harness.get_by_label("Add view").click();
            harness.run();
        }
        let steps = harness.state().scene.history.undo_len();
        let edit = |harness: &mut egui_kittest::Harness<'static, crate::app::CirrusApp>,
                    index: usize,
                    text: &str| {
            let node = harness
                .get_all_by_role(eframe::egui::accesskit::Role::SpinButton)
                .nth(index)
                .unwrap();
            node.click();
            harness.run();
            harness.event(eframe::egui::Event::Text(text.to_owned()));
            harness.key_press(eframe::egui::Key::Enter);
            harness.run();
        };
        edit(&mut harness, 0, "2");
        edit(&mut harness, 1, "1");
        let views = &harness.state().scene.views;
        assert_eq!((views.views[1].step_s, views.views[1].hold_s), (2.0, 1.0));
        harness.get_by_label("Total 3.0 s · 91 frames");
        assert_eq!(harness.state().scene.history.undo_len(), steps + 2);
    }

    #[test]
    fn render_path_needs_a_view() {
        let mut harness = harness();
        assert!(harness.state().command_state(Command::RenderPath).is_err());
        assert!(harness
            .get_by_label("Render path…")
            .accesskit_node()
            .is_disabled());
        harness.get_by_label("Add view").click();
        harness.run();
        assert!(harness.state().command_state(Command::RenderPath).is_ok());
        let ctx = harness.ctx.clone();
        assert!(harness
            .state()
            .palette_entries()
            .iter()
            .any(|entry| entry.command == Command::RenderPath && entry.label == "Render path…"));
        harness.state_mut().run_command(&ctx, Command::RenderPath);
    }
}
