//! Transform tool handles: pointer input to group drags, and what the viewport paints.

use eframe::egui;
use glam::{DQuat, DVec2, DVec3, EulerRot};

use super::dialogs::dialog_title;
use super::{NebulaApp, Tool};
use crate::commands::Command;
use crate::handles::{
    delta_label, group_center, handle_lines, hit, move_amount, rotate_angle, snap, Drag, GizmoView,
    Handle, Pose, Session, TransformMode, MOVE_SNAP, ROTATE_SNAP_DEGREES,
};
use crate::scene::CloudState;
use crate::theme::{self, HANDLE_HIT};
use crate::transform_steps::StepSource;
use egui_phosphor::regular as icons;

/// Equal up to the rounding `preview_transforms` adds when it normalises.
fn same_transform(a: &nebula_render::Transform, b: &nebula_render::Transform) -> bool {
    a.translation.abs_diff_eq(b.translation, 1e-9)
        && a.rotation.abs_diff_eq(b.rotation, 1e-9)
        && a.pivot == b.pivot
        && a.scale == b.scale
}

const AXES: [DVec3; 3] = [DVec3::X, DVec3::Y, DVec3::Z];

impl NebulaApp {
    /// The clouds the handles move: the selected visible ones, in the Transform tool only.
    pub(super) fn gizmo_group(&self) -> Vec<&CloudState> {
        if self.tool != Tool::Transform {
            return Vec::new();
        }
        self.scene
            .selected_states()
            .into_iter()
            .filter(|cloud| self.scene.shown(cloud))
            .collect()
    }

    /// Keeps the move and rotate session in step with the tool and the
    /// selection: opens one for the selected clouds, and starts it again when
    /// the group changes or something else moved its clouds. Leaving the tool
    /// commits the pending preview (`set_tool`), so nothing is lost.
    pub(super) fn sync_session(&mut self) {
        if self.handles.drag.is_some() {
            return;
        }
        let group = self.gizmo_group();
        let center = group_center(&group);
        let start: Vec<_> = group
            .iter()
            .map(|cloud| {
                let offset = DVec3::from_array(cloud.metadata.offset);
                (cloud.key, cloud.view.transform, offset)
            })
            .collect();
        let in_step = self.handles.session.as_ref().is_some_and(|session| {
            let expected = session.transforms();
            expected.len() == start.len()
                && expected
                    .iter()
                    .zip(&start)
                    .all(|((key, want), (other, have, _))| {
                        key == other && same_transform(want, have)
                    })
        });
        if in_step {
            return;
        }
        // A new selection keeps what the last one's session changed, as
        // leaving the tool does.
        let other_clouds = self.handles.session.as_ref().is_some_and(|session| {
            session.changed()
                && !session
                    .start
                    .iter()
                    .map(|entry| entry.0)
                    .eq(start.iter().map(|entry| entry.0))
        });
        if other_clouds {
            self.scene.commit_preview_as(StepSource::Transform, None);
        }
        // ponytail: an Inspector or matrix edit made mid-session commits the
        // session's preview as its own step first; rebase rather than merge.
        self.handles.session = center.map(|center| Session::new(start, center));
    }

    /// Previews the session pose on its clouds.
    fn preview_session(&mut self) {
        let Some(session) = &self.handles.session else {
            return;
        };
        if !session.changed() {
            // Back at the start: nothing pending, so Esc and Undo stay idle.
            self.scene.cancel_preview();
            return;
        }
        if let Err(error) = self.scene.preview_transforms(&session.transforms()) {
            self.scene.cancel_preview();
            self.handles.session = None;
            self.transient_error = Some(error);
        }
    }

    /// Records the session as one history step and starts a new one.
    pub(super) fn apply_session(&mut self) {
        self.scene.commit_preview_as(StepSource::Transform, None);
        self.handles.session = None;
        self.sync_session();
    }

    /// Puts the clouds back where the session began.
    pub(super) fn cancel_session(&mut self) {
        self.scene.cancel_preview();
        self.handles.session = None;
        self.sync_session();
    }

    /// Ctrl+Z inside the session; `false` when it has nothing to undo.
    pub(super) fn undo_session(&mut self) -> bool {
        let undone = self
            .handles
            .session
            .as_mut()
            .is_some_and(|session| session.undo());
        if undone {
            self.preview_session();
        }
        undone
    }

    pub(super) fn begin_handle_drag(&mut self, handle: Handle, press: DVec2) {
        self.sync_session();
        let Some(session) = &self.handles.session else {
            return;
        };
        self.handles.drag = Some(Drag {
            handle,
            press,
            center: session.center + session.pose.translation,
            pose: session.pose,
            amount: 0.0,
        });
    }

    pub(super) fn drag_handle_to(&mut self, pixel: DVec2, snap_to_step: bool) {
        let (Some(drag), Some(session)) = (&mut self.handles.drag, &mut self.handles.session)
        else {
            return;
        };
        let (camera, viewport) = (&self.scene.camera, self.viewport);
        let amount = match drag.handle {
            Handle::Arrow(axis) => {
                move_amount(camera, viewport, drag.center, axis, drag.press, pixel)
                    .map(|amount| (amount, MOVE_SNAP))
            }
            Handle::Ring(axis) => {
                rotate_angle(camera, viewport, drag.center, axis, drag.press, pixel)
                    .map(|angle| (angle, ROTATE_SNAP_DEGREES.to_radians()))
            }
        };
        if let Some((amount, step)) = amount {
            drag.amount = if snap_to_step {
                snap(amount, step)
            } else {
                amount
            };
        }
        session.pose = match drag.handle {
            Handle::Arrow(axis) => Pose {
                translation: drag.pose.translation + AXES[axis] * drag.amount,
                ..drag.pose
            },
            // About the handles' centre, which the session's moves carry along.
            Handle::Ring(axis) => Pose {
                rotation: DQuat::from_axis_angle(AXES[axis], drag.amount) * drag.pose.rotation,
                ..drag.pose
            },
        };
        self.preview_session();
    }

    pub(super) fn end_handle_drag(&mut self) {
        if self.handles.drag.take().is_some() {
            if let Some(session) = &mut self.handles.session {
                session.settle();
            }
        }
    }

    /// Esc during a drag: back to the pose the drag began at.
    pub(super) fn cancel_handle_drag(&mut self) {
        if let (Some(drag), Some(session)) = (self.handles.drag.take(), &mut self.handles.session) {
            session.pose = drag.pose;
            self.preview_session();
        }
        self.handles.hover = None;
        self.handles.cancelled = true;
    }

    /// The non-modal "Move and rotate" window of the Transform tool.
    pub(super) fn transform_dialog(&mut self, ctx: &egui::Context) {
        self.sync_session();
        let Some(session) = &self.handles.session else {
            return;
        };
        let mut pose = session.pose;
        let (changed, can_undo, count) = (
            session.changed(),
            !session.undo.is_empty(),
            session.start.len(),
        );
        let (euler_x, euler_y, euler_z) = pose.rotation.to_euler(EulerRot::XYZ);
        // Float noise such as -1e-15 would read "-0.00°" on an untouched axis.
        let mut degrees = [euler_x, euler_y, euler_z].map(|angle| {
            let degrees = angle.to_degrees();
            if degrees.abs() < 1e-9 {
                0.0
            } else {
                degrees
            }
        });
        let mut translation = pose.translation.to_array();
        let (mut edited, mut settled) = (false, false);
        let (mut apply, mut cancel, mut reset, mut undo) = (false, false, false, false);
        let mut window = egui::Window::new("Move and rotate");
        // Headless runs have no viewport rect yet.
        if self.viewport_rect.is_finite() {
            window = window.default_pos(self.viewport_rect.right_top() + egui::vec2(-12.0, 12.0));
        }
        window
            .id(egui::Id::new("transform_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::RIGHT_TOP)
            .show(ctx, |ui| {
                dialog_title(ui, icons::ARROWS_OUT_CARDINAL, "Move and rotate");
                let what = if count == 1 {
                    "1 cloud".to_owned()
                } else {
                    format!("{count} clouds")
                };
                ui.label(
                    egui::RichText::new(format!(
                        "{what}. Drag the handles or type values; Apply records one step."
                    ))
                    .color(theme::INK_3),
                );
                ui.horizontal(|ui| {
                    for mode in [TransformMode::Move, TransformMode::Rotate] {
                        let name = Command::TransformMode(mode).label();
                        ui.selectable_value(&mut self.handles.mode, mode, name);
                    }
                });
                egui::Grid::new("transform_values")
                    .num_columns(4)
                    .show(ui, |ui| {
                        ui.label("");
                        for axis in ["X", "Y", "Z"] {
                            ui.label(egui::RichText::new(axis).color(theme::INK_3));
                        }
                        ui.end_row();
                        let mut row = |ui: &mut egui::Ui,
                                       label: &str,
                                       values: &mut [f64; 3],
                                       speed: f64,
                                       suffix: &str,
                                       decimals: usize| {
                            ui.label(label);
                            for value in values.iter_mut() {
                                theme::with_mono_numbers(ui, |ui| {
                                    let response = ui.add(
                                        egui::DragValue::new(value)
                                            .speed(speed)
                                            .suffix(suffix)
                                            .fixed_decimals(decimals),
                                    );
                                    edited |= response.changed();
                                    settled |= response.drag_stopped() || response.lost_focus();
                                });
                            }
                            ui.end_row();
                        };
                        row(ui, "Move", &mut translation, 0.01, " m", 3);
                        row(ui, "Rotate", &mut degrees, 0.5, "°", 2);
                    });
                ui.add_space(theme::DIALOG_PADDING.into());
                ui.horizontal(|ui| {
                    reset = ui
                        .add_enabled(changed, egui::Button::new("Reset"))
                        .clicked();
                    undo = ui
                        .add_enabled(can_undo, egui::Button::new("Undo"))
                        .on_hover_text(format!(
                            "Undo the last drag or edit  {}",
                            Command::Undo.shortcut_text().unwrap_or_default()
                        ))
                        .clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        apply = ui
                            .add_enabled(changed, theme::primary_button("Apply"))
                            .on_disabled_hover_text("Nothing to apply yet")
                            .clicked();
                        cancel = ui
                            .add_enabled(changed, egui::Button::new("Cancel"))
                            .clicked();
                    });
                });
            });
        if edited {
            pose.translation = DVec3::from_array(translation);
            let [x, y, z] = degrees.map(f64::to_radians);
            pose.rotation = DQuat::from_euler(EulerRot::XYZ, x, y, z);
            if let Some(session) = &mut self.handles.session {
                session.pose = pose;
            }
            self.preview_session();
        }
        if reset {
            if let Some(session) = &mut self.handles.session {
                session.pose = Pose::default();
            }
            self.preview_session();
            settled = true;
        }
        if settled {
            if let Some(session) = &mut self.handles.session {
                session.settle();
            }
        }
        if undo {
            self.undo_session();
        } else if apply {
            self.apply_session();
        } else if cancel {
            self.cancel_session();
        }
    }

    /// Runs the handles for this frame before the viewport draws; `rect` is
    /// the viewport's screen area from the previous frame.
    pub(super) fn update_handles(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
    ) -> Option<GizmoView> {
        let (escape, position, pressed, down, command) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::Escape),
                input.pointer.latest_pos(),
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.modifiers.command,
            )
        });
        // Before anything that needs the rect, which is empty headless.
        if escape && self.handles.drag.is_some() {
            self.cancel_handle_drag();
        } else if escape
            && !ctx.wants_keyboard_input()
            && self.handles.session.as_ref().is_some_and(Session::changed)
        {
            self.cancel_session();
        }
        let ppp = ctx.pixels_per_point();
        let pixel = position.map(|position| {
            let pixel = (position - rect.min) * ppp;
            DVec2::new(f64::from(pixel.x), f64::from(pixel.y))
        });
        // Over the viewport itself, not a popup or overlay above it.
        let over = pixel.filter(|_| {
            position.is_some_and(|position| {
                rect.contains(position)
                    && ctx
                        .layer_id_at(position)
                        .is_some_and(|layer| layer.order == egui::Order::Background)
            })
        });
        self.sync_session();
        let center = self
            .handles
            .session
            .as_ref()
            .map(|session| session.center + session.pose.translation);
        if self.handles.drag.is_none() && !self.handles.cancelled {
            self.handles.hover = center.zip(over).and_then(|(center, pixel)| {
                let lines = handle_lines(
                    &self.scene.camera,
                    self.viewport,
                    center,
                    self.handles.mode,
                    ppp,
                );
                hit(&lines, pixel, f64::from(HANDLE_HIT * ppp))
            });
            if let (true, Some(handle), Some(pixel)) = (pressed, self.handles.hover, over) {
                self.begin_handle_drag(handle, pixel);
            }
        }
        let captured = self.handles.drag.is_some() || self.handles.cancelled;
        if self.handles.drag.is_some() {
            match (down, pixel) {
                (true, Some(pixel)) => self.drag_handle_to(pixel, command),
                (true, None) => {}
                (false, _) => self.end_handle_drag(),
            }
        } else if !down {
            self.handles.cancelled = false;
        }
        let drag = self.handles.drag.as_ref();
        if drag.is_some() {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if self.handles.hover.is_some() && !captured {
            ctx.set_cursor_icon(egui::CursorIcon::Grab);
        }
        let center = match drag {
            Some(drag) => match drag.handle {
                Handle::Arrow(axis) => drag.center + AXES[axis] * drag.amount,
                Handle::Ring(_) => drag.center,
            },
            None => center?,
        };
        Some(GizmoView {
            center,
            mode: self.handles.mode,
            active: drag.map(|drag| drag.handle).or(self.handles.hover),
            label: drag.map(|drag| delta_label(drag.handle, drag.amount)),
            captured,
        })
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;
    use glam::{DQuat, DVec2, DVec3};

    use crate::app::tests::app_harness;
    use crate::app::{NebulaApp, Tool};
    use crate::commands::Command;
    use crate::handles::{Handle, TransformMode};
    use crate::scene::{pivot_world, project_segment};
    use crate::transform_steps::StepSource;

    const VP: [u32; 2] = [800, 600];

    fn setup(app: &mut NebulaApp, selected: &[usize]) {
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.selected_clouds = selected.iter().map(|&i| app.scene.clouds[i].key).collect();
        app.set_tool(Tool::Transform);
        app.scene.top();
        app.viewport = VP;
    }

    fn px(app: &NebulaApp, p: DVec3) -> DVec2 {
        project_segment(&app.scene.camera, VP, p, p).unwrap()[0]
    }

    fn last_source(app: &NebulaApp, index: usize) -> StepSource {
        let id = app.scene.clouds[index].persistent_cloud_id;
        app.scene.steps(id).last().unwrap().source
    }

    #[test]
    fn arrow_drag_previews_until_apply_records_one_step() {
        let mut harness = app_harness();
        let app = harness.state_mut();
        setup(app, &[0, 1]);
        let c = DVec3::ONE;
        let before: Vec<_> = app.scene.clouds.iter().map(|c| c.view.transform).collect();
        app.begin_handle_drag(Handle::Arrow(0), px(app, c));
        app.drag_handle_to(px(app, c + DVec3::X * 1.04), true);
        for (cloud, before) in app.scene.clouds.iter().zip(&before) {
            let moved = cloud.view.transform.translation - before.translation;
            assert!((moved - DVec3::X).length() < 1e-9, "{moved}");
        }
        app.end_handle_drag();
        assert!(app.handles.drag.is_none());
        assert_eq!(app.scene.history.undo_len(), 0);
        app.apply_session();
        assert_eq!(app.scene.history.undo_len(), 1);
        assert_eq!(last_source(app, 0), StepSource::Transform);
        assert_eq!(last_source(app, 1), StepSource::Transform);
        assert!(app.scene.undo());
        for (cloud, before) in app.scene.clouds.iter().zip(&before) {
            assert_eq!(cloud.view.transform, *before);
        }
    }

    /// One frame of real pointer input through `update_handles`. The headless
    /// harness has no viewport rect, so this feeds the handles a fixed one.
    fn frame(app: &mut NebulaApp, ctx: &egui::Context, events: Vec<egui::Event>) {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let input = egui::RawInput {
            screen_rect: Some(rect),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            app.update_handles(ctx, rect);
        });
    }

    fn pointer(p: DVec2, down: Option<bool>) -> Vec<egui::Event> {
        let pos = egui::pos2(p.x as f32, p.y as f32);
        let mut events = vec![egui::Event::PointerMoved(pos)];
        if let Some(pressed) = down {
            events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        events
    }

    #[test]
    fn pointer_drag_previews_and_escape_cancels_the_drag() {
        let mut harness = app_harness();
        let app = harness.state_mut();
        setup(app, &[0]);
        let ctx = egui::Context::default();
        let center = pivot_world(&app.scene.clouds[0]);
        let before = app.scene.clouds[0].view.transform;
        let lines =
            crate::handles::handle_lines(&app.scene.camera, VP, center, TransformMode::Move, 1.0);
        let line = &lines
            .iter()
            .find(|(h, _)| *h == Handle::Arrow(0))
            .unwrap()
            .1;
        let start = (line[0] + line[1]) / 2.0;
        let end = start + (line[1] - line[0]).normalize() * 40.0;
        frame(app, &ctx, vec![]);
        frame(app, &ctx, pointer(start, None));
        frame(app, &ctx, pointer(start, Some(true)));
        assert!(app.handles.drag.is_some());
        frame(app, &ctx, pointer(end, None));
        assert!(app.scene.clouds[0].view.transform.translation != before.translation);
        frame(app, &ctx, pointer(end, Some(false)));
        assert!(app.handles.drag.is_none());
        assert_eq!(app.scene.history.undo_len(), 0);
        app.apply_session();
        assert_eq!(app.scene.history.undo_len(), 1);
        assert!(app.scene.undo());

        // Second drag, cancelled with Esc: back at the start, no step.
        frame(app, &ctx, pointer(start, None));
        frame(app, &ctx, pointer(start, Some(true)));
        frame(app, &ctx, pointer(end, None));
        assert!(app.handles.drag.is_some());
        frame(
            app,
            &ctx,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(app.handles.drag.is_none());
        assert_eq!(app.scene.clouds[0].view.transform, before);
        assert!(!app.scene.history.can_undo());
    }

    #[test]
    fn ring_drag_rotates_about_the_group_centre() {
        let mut harness = app_harness();
        let app = harness.state_mut();
        setup(app, &[0, 1]);
        app.handles.mode = TransformMode::Rotate;
        let c = DVec3::ONE;
        app.begin_handle_drag(Handle::Ring(2), px(app, c + DVec3::X * 0.5));
        app.drag_handle_to(px(app, c + DVec3::Y * 0.5), true);
        let first = pivot_world(&app.scene.clouds[0]);
        let second = pivot_world(&app.scene.clouds[1]);
        assert!(
            (first - DVec3::new(2.0, 0.0, 0.0)).length() < 1e-6,
            "{first}"
        );
        assert!(
            (second - DVec3::new(0.0, 2.0, 2.0)).length() < 1e-6,
            "{second}"
        );
        app.end_handle_drag();
        app.apply_session();
        assert_eq!(last_source(app, 0), StepSource::Transform);
        assert_eq!(last_source(app, 1), StepSource::Transform);
    }

    #[test]
    fn single_cloud_rotates_about_its_pivot() {
        let mut harness = app_harness();
        let app = harness.state_mut();
        setup(app, &[1]);
        // Pull back so the off-centre cloud's pivot is in view.
        app.scene.camera.distance *= 3.0;
        app.handles.mode = TransformMode::Rotate;
        let p = DVec3::splat(2.0);
        let before = app.scene.clouds[1].view.transform;
        app.begin_handle_drag(Handle::Ring(2), px(app, p + DVec3::X * 0.5));
        app.drag_handle_to(px(app, p + DVec3::Y * 0.5), true);
        let after = app.scene.clouds[1].view.transform;
        assert!((after.translation - before.translation).length() < 1e-12);
        let want = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2) * before.rotation;
        assert!(after.rotation.abs_diff_eq(want, 1e-9), "{}", after.rotation);
    }

    #[test]
    fn escape_cancels_a_drag_and_keeps_inspector_edits() {
        let mut harness = app_harness();
        {
            let app = harness.state_mut();
            setup(app, &[0]);
            let c = pivot_world(&app.scene.clouds[0]);
            app.begin_handle_drag(Handle::Arrow(0), px(app, c));
            app.drag_handle_to(px(app, c + DVec3::X * 0.5), false);
            assert!(app.scene.preview.is_some());
        }
        harness.key_press(egui::Key::Escape);
        harness.run();
        let app = harness.state_mut();
        assert_eq!(
            app.scene.clouds[0].view.transform,
            crate::scene::tests::two_cloud_scene().clouds[0]
                .view
                .transform
        );
        assert!(!app.scene.history.can_undo());
        assert!(app.handles.drag.is_none());
        assert!(!app.edit_cancelled);
        assert_eq!(app.tool, Tool::Transform);
        let key = app.scene.clouds[0].key;
        let mut transform = app.scene.clouds[0].view.transform;
        transform.translation.z += 1.0;
        app.scene.preview_transform(key, transform).unwrap();
        harness.run();
        assert!(harness.state().scene.preview.is_some());
    }

    #[test]
    fn transform_mode_command_opens_the_tool_in_that_mode() {
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.run_command(&ctx, Command::TransformMode(TransformMode::Rotate));
        assert_eq!(app.tool, Tool::Transform);
        assert_eq!(app.handles.mode, TransformMode::Rotate);
    }

    #[test]
    fn hidden_clouds_stay_out_of_the_group() {
        let mut harness = app_harness();
        let app = harness.state_mut();
        setup(app, &[0, 1]);
        let hidden = app.scene.clouds[1].key;
        app.scene.set_visible(hidden, false).unwrap();
        let group: Vec<_> = app.gizmo_group().iter().map(|c| c.key).collect();
        assert_eq!(group, [app.scene.clouds[0].key]);
        let before = app.scene.clouds[1].view.transform;
        let c = pivot_world(&app.scene.clouds[0]);
        app.begin_handle_drag(Handle::Arrow(0), px(app, c));
        assert_eq!(app.handles.drag.as_ref().unwrap().center, c);
        app.drag_handle_to(px(app, c + DVec3::X), false);
        app.end_handle_drag();
        app.apply_session();
        assert_eq!(app.scene.clouds[1].view.transform, before);
        let id = app.scene.clouds[1].persistent_cloud_id;
        assert!(app.scene.steps(id).is_empty());
        assert!(!app
            .scene
            .steps(app.scene.clouds[0].persistent_cloud_id)
            .is_empty());
    }

    #[test]
    fn move_then_rotate_is_one_step_with_undo_inside_the_session() {
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        setup(app, &[0, 1]);
        app.scene.camera.distance *= 3.0;
        let before: Vec<_> = app.scene.clouds.iter().map(|c| c.view.transform).collect();
        let c = DVec3::ONE;
        app.begin_handle_drag(Handle::Arrow(0), px(app, c));
        app.drag_handle_to(px(app, c + DVec3::X), true);
        app.end_handle_drag();
        let moved: Vec<_> = app.scene.clouds.iter().map(|c| c.view.transform).collect();
        app.handles.mode = TransformMode::Rotate;
        let c = c + DVec3::X;
        app.begin_handle_drag(Handle::Ring(2), px(app, c + DVec3::X * 0.5));
        app.drag_handle_to(px(app, c + DVec3::Y * 0.5), true);
        app.end_handle_drag();
        assert_eq!(app.scene.history.undo_len(), 0);
        assert_eq!(app.handles.session.as_ref().unwrap().undo.len(), 2);

        // Ctrl Z steps back through the session, not the scene history.
        assert_eq!(app.command_state(Command::Undo), Ok(()));
        app.run_command(&ctx, Command::Undo);
        let now: Vec<_> = app.scene.clouds.iter().map(|c| c.view.transform).collect();
        assert_eq!(now, moved);

        app.apply_session();
        assert_eq!(app.scene.history.undo_len(), 1);
        let id = app.scene.clouds[0].persistent_cloud_id;
        let steps = app.scene.steps(id);
        assert_eq!(steps.len(), 2, "the start and one Transform step");
        assert_eq!(steps[1].source, StepSource::Transform);
        assert!(app.scene.undo());
        let now: Vec<_> = app.scene.clouds.iter().map(|c| c.view.transform).collect();
        assert_eq!(now, before);
    }

    #[test]
    fn cancel_puts_the_clouds_back_and_records_nothing() {
        let mut harness = app_harness();
        let app = harness.state_mut();
        setup(app, &[0]);
        let before = app.scene.clouds[0].view.transform;
        let c = pivot_world(&app.scene.clouds[0]);
        app.begin_handle_drag(Handle::Arrow(1), px(app, c));
        app.drag_handle_to(px(app, c + DVec3::Y), false);
        app.end_handle_drag();
        assert_ne!(app.scene.clouds[0].view.transform, before);
        app.cancel_session();
        assert_eq!(app.scene.clouds[0].view.transform, before);
        assert!(!app.scene.history.can_undo());
        assert!(app.scene.preview.is_none());
        assert!(!app.handles.session.as_ref().unwrap().changed());
    }

    #[test]
    fn leaving_the_tool_keeps_the_session_as_one_step() {
        let mut harness = app_harness();
        let app = harness.state_mut();
        setup(app, &[0]);
        let c = pivot_world(&app.scene.clouds[0]);
        app.begin_handle_drag(Handle::Arrow(1), px(app, c));
        app.drag_handle_to(px(app, c + DVec3::Y), false);
        app.end_handle_drag();
        let moved = app.scene.clouds[0].view.transform;
        app.set_tool(Tool::Navigate);
        app.sync_session();
        assert!(app.handles.session.is_none());
        assert_eq!(app.scene.clouds[0].view.transform, moved);
        assert_eq!(app.scene.history.undo_len(), 1);
        assert_eq!(last_source(app, 0), StepSource::Transform);
    }

    #[test]
    #[ignore]
    fn snapshot_transform_dialog() {
        let mut harness = app_harness();
        {
            let app = harness.state_mut();
            setup(app, &[0, 1]);
            app.scene.camera.distance *= 3.0;
            let c = DVec3::ONE;
            app.begin_handle_drag(Handle::Arrow(0), px(app, c));
            app.drag_handle_to(px(app, c + DVec3::X * 0.5), true);
            app.end_handle_drag();
        }
        harness.run();
        harness.snapshot_options(
            "transform_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }
}
