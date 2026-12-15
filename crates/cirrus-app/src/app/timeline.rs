//! The timeline strip under the viewport: scrub, play, and drag a key's step.

use cirrus_render::Camera;
use eframe::egui;
use egui_phosphor::regular as icons;

use super::{CirrusApp, Tool};
use crate::path::{FrameState, PathFrames, Timeline};
use crate::theme;

const STRIP_HEIGHT: f32 = 56.0;
const MIN_STEP: f32 = 0.1;
const CONTROLS_WIDTH: f32 = 84.0;

#[derive(Default)]
pub struct TimelineState {
    /// The scrubbed time; `None` shows the live scene.
    pub time: Option<f64>,
    pub playing: bool,
    pub looping: bool,
    /// The camera the scrub last wrote; any other camera means the user moved it (R119).
    camera: Option<Camera>,
    /// Marker drag: (view, step at the start, pixels per second, pointer x at the start).
    drag: Option<(usize, f32, f32, f32)>,
}

impl TimelineState {
    fn detach(&mut self) {
        self.time = None;
        self.playing = false;
        self.camera = None;
    }
}

impl CirrusApp {
    /// This frame's scrubbed state, with the camera written into the scene.
    /// A mode cross-fade shows the nearer mode (R117).
    pub(super) fn scrub_state(&mut self, ctx: &egui::Context) -> Option<FrameState> {
        let views = &self.scene.views.views;
        if self.tool != Tool::Render || views.is_empty() || self.render_busy() {
            self.timeline.detach();
            return None;
        }
        let time = self.timeline.time?;
        if self
            .timeline
            .camera
            .as_ref()
            .is_some_and(|camera| *camera != self.scene.camera)
        {
            self.timeline.detach();
            return None;
        }
        let total = Timeline::new(views).total();
        let mut time = time.clamp(0.0, total);
        if self.timeline.playing {
            time += f64::from(ctx.input(|input| input.stable_dt));
            if time >= total {
                if self.timeline.looping && total > 0.0 {
                    time %= total;
                } else {
                    time = total;
                    self.timeline.playing = false;
                }
            }
            ctx.request_repaint();
        }
        self.timeline.time = Some(time);
        let mut state =
            PathFrames::new(views, |camera| self.auto_inputs_for(camera)).state(time, &self.scene);
        if let Some((look, weight)) = state.cross.take() {
            if weight >= 0.5 {
                state.look = look;
            }
        }
        self.scene.camera = state.camera.clone();
        self.timeline.camera = Some(state.camera.clone());
        Some(state)
    }

    pub(super) fn timeline_strip(&mut self, ctx: &egui::Context) {
        if self.tool != Tool::Render || self.scene.views.views.is_empty() || self.render_busy() {
            return;
        }
        egui::TopBottomPanel::bottom("timeline")
            .exact_height(STRIP_HEIGHT)
            .show(ctx, |ui| self.strip(ui));
    }

    fn strip(&mut self, ui: &mut egui::Ui) {
        let mut views = self.scene.views.clone();
        let timeline = Timeline::new(&views.views);
        let total = timeline.total();
        ui.horizontal(|ui| {
            let (icon, label) = if self.timeline.playing {
                (icons::PAUSE, "Pause")
            } else {
                (icons::PLAY, "Play")
            };
            if ui.button(icon).on_hover_text(label).clicked() {
                self.timeline.playing = !self.timeline.playing;
                if self.timeline.playing {
                    let at = self.timeline.time.unwrap_or(0.0);
                    self.timeline.time = Some(if at >= total { 0.0 } else { at });
                }
            }
            if ui
                .selectable_label(self.timeline.looping, icons::REPEAT)
                .on_hover_text("Loop")
                .clicked()
            {
                self.timeline.looping = !self.timeline.looping;
            }
            ui.add_space(CONTROLS_WIDTH - 60.0);
            let width = (ui.available_width() - 12.0).max(1.0);
            let scale = width / total.max(1.0) as f32;
            let (rect, ruler) =
                ui.allocate_exact_size(egui::vec2(width, 40.0), egui::Sense::click_and_drag());
            let x = |t: f64| rect.left() + t as f32 * scale;
            let painter = ui.painter_at(rect.expand(6.0));
            painter.line_segment(
                [rect.left_center(), rect.right_center()],
                egui::Stroke::new(1.0_f32, theme::SELECTED_LINE),
            );
            for second in 0..=total.max(1.0).floor() as u32 {
                painter.text(
                    egui::pos2(x(f64::from(second)), rect.top()),
                    egui::Align2::CENTER_TOP,
                    format!("{second}s"),
                    egui::FontId::proportional(10.0),
                    ui.visuals().weak_text_color(),
                );
            }
            if ruler.dragged() || ruler.clicked() {
                if let Some(pointer) = ruler.interact_pointer_pos() {
                    let time = f64::from((pointer.x - rect.left()) / scale).clamp(0.0, total);
                    self.timeline.time = Some(time);
                }
            }
            if let Some(time) = self.timeline.time {
                painter.line_segment(
                    [
                        egui::pos2(x(time), rect.top()),
                        egui::pos2(x(time), rect.bottom()),
                    ],
                    egui::Stroke::new(2.0_f32, theme::ACCENT),
                );
            }
            for (i, start) in timeline.key_times().into_iter().enumerate() {
                let size = egui::Vec2::splat(14.0);
                let marker = ui.interact(
                    egui::Rect::from_center_size(egui::pos2(x(start), rect.center().y), size),
                    ui.id().with(("marker", i)),
                    if i == 0 {
                        egui::Sense::click()
                    } else {
                        egui::Sense::click_and_drag()
                    },
                );
                marker.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Marker {}", i + 1),
                    )
                });
                painter.circle_filled(marker.rect.center(), 5.0, theme::ACCENT_TEXT);
                if marker.drag_started() {
                    self.timeline.drag = Some((
                        i,
                        views.views[i].step_s,
                        scale,
                        marker.interact_pointer_pos().map_or(0.0, |p| p.x),
                    ));
                }
                if let (true, Some((view, step, scale, from))) =
                    (marker.dragged(), self.timeline.drag)
                {
                    if let (true, Some(pointer)) = (view == i, marker.interact_pointer_pos()) {
                        views.views[i].step_s = (step + (pointer.x - from) / scale).max(MIN_STEP);
                    }
                }
            }
        });
        if views != self.scene.views {
            self.views_panel
                .before
                .get_or_insert_with(|| self.scene.views.clone());
            self.scene.views = views;
        }
        if ui.ctx().dragged_id().is_none() {
            self.timeline.drag = None;
            if let Some(before) = self.views_panel.before.take() {
                let after = std::mem::replace(&mut self.scene.views, before);
                self.scene.set_views(after);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton};
    use egui_kittest::kittest::Queryable;

    fn harness() -> egui_kittest::Harness<'static, CirrusApp> {
        let mut harness = crate::app::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.set_tool(Tool::Render);
        for yaw in [0.0, 1.0] {
            app.scene.camera.yaw = yaw;
            let view = crate::views::capture_view(&app.scene, &app.look, "v");
            app.scene.views.views.push(view);
        }
        let id = app.scene.clouds[0].persistent_cloud_id;
        app.scene.views.views[1]
            .clouds
            .iter_mut()
            .find(|cloud| cloud.id == id)
            .unwrap()
            .visible = false;
        harness.run();
        harness
    }

    fn button(harness: &egui_kittest::Harness<'static, CirrusApp>, pos: egui::Pos2, down: bool) {
        harness.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: down,
            modifiers: Modifiers::NONE,
        });
    }

    #[test]
    fn scrubbing_applies_the_path_state() {
        let mut harness = harness();
        let app = harness.state_mut();
        let step = f64::from(app.scene.views.views[1].step_s);
        app.timeline.time = Some(step / 2.0);
        harness.run();
        let app = harness.state();
        let yaw = app.scene.camera.yaw;
        assert!(yaw > 0.0 && yaw < 1.0, "yaw {yaw}");
        let fade = app.scrub.as_ref().unwrap().clouds[0].fade;
        assert!(fade > 0.0 && fade < 1.0, "fade {fade}");
        assert!(app.scene.cloud_views()[0].visible);
        assert!(app.scene.clouds[0].view.visible);
    }

    #[test]
    fn dragging_a_marker_sets_the_step_before_it() {
        let mut harness = harness();
        let steps = harness.state().scene.history.undo_len();
        let before = harness.state().scene.views.views[1].step_s;
        let first = harness.get_by_label("Marker 1").rect().center();
        let from = harness.get_by_label("Marker 2").rect().center();
        let pixels = (from.x - first.x) / before;
        harness.event(Event::PointerMoved(from));
        harness.run();
        button(&harness, from, true);
        harness.run();
        for pos in [from + egui::vec2(3.0, 0.0), from + egui::vec2(pixels, 0.0)] {
            harness.event(Event::PointerMoved(pos));
            harness.run();
        }
        button(&harness, from + egui::vec2(pixels, 0.0), false);
        harness.run();
        let after = harness.state().scene.views.views[1].step_s;
        assert!((after - (before + 1.0)).abs() < 0.05, "{before} -> {after}");
        assert_eq!(harness.state().scene.history.undo_len(), steps + 1);
    }

    #[test]
    fn orbit_detaches_the_playhead() {
        let mut harness = harness();
        harness.state_mut().timeline.time = Some(0.5);
        harness.run();
        assert!(harness.state().timeline.time.is_some());
        harness.state_mut().scene.camera.yaw += 0.3;
        harness.run();
        assert_eq!(harness.state().timeline.time, None);
    }
}
