//! Transform tool handles: pointer input to group drags, and what the viewport paints.

use eframe::egui;
use glam::{DQuat, DVec2, DVec3};

use super::{CirrusApp, Tool};
use crate::handles::{
    delta_label, group_center, handle_lines, hit, move_amount, rotate_about, rotate_angle, snap,
    Drag, GizmoView, Handle, MOVE_SNAP, ROTATE_SNAP_DEGREES,
};
use crate::scene::CloudState;
use crate::theme::HANDLE_HIT;
use crate::transform_steps::StepSource;

const AXES: [DVec3; 3] = [DVec3::X, DVec3::Y, DVec3::Z];

impl CirrusApp {
    /// The clouds the handles move: the selected visible ones, in the Transform tool only.
    pub(super) fn gizmo_group(&self) -> Vec<&CloudState> {
        if self.tool != Tool::Transform {
            return Vec::new();
        }
        self.scene
            .selected_states()
            .into_iter()
            .filter(|cloud| cloud.view.visible)
            .collect()
    }

    pub(super) fn begin_handle_drag(&mut self, handle: Handle, press: DVec2) {
        let group = self.gizmo_group();
        let Some(center) = group_center(&group) else {
            return;
        };
        let start = group
            .iter()
            .map(|cloud| {
                let offset = DVec3::from_array(cloud.metadata.offset);
                (cloud.key, cloud.view.transform, offset)
            })
            .collect();
        self.handles.drag = Some(Drag {
            handle,
            press,
            center,
            start,
            amount: 0.0,
        });
    }

    pub(super) fn drag_handle_to(&mut self, pixel: DVec2, snap_to_step: bool) {
        let Some(drag) = &mut self.handles.drag else {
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
        let values: Vec<_> = drag
            .start
            .iter()
            .map(|&(key, transform, offset)| {
                let value = match drag.handle {
                    Handle::Arrow(axis) => cirrus_render::Transform {
                        translation: transform.translation + AXES[axis] * drag.amount,
                        ..transform
                    },
                    Handle::Ring(axis) => rotate_about(
                        transform,
                        offset,
                        drag.center,
                        DQuat::from_axis_angle(AXES[axis], drag.amount),
                    ),
                };
                (key, value)
            })
            .collect();
        if let Err(error) = self.scene.preview_transforms(&values) {
            self.cancel_handle_drag();
            self.transient_error = Some(error);
        }
    }

    pub(super) fn end_handle_drag(&mut self) {
        if let Some(drag) = self.handles.drag.take() {
            let source = match drag.handle {
                Handle::Arrow(_) => StepSource::Move,
                Handle::Ring(_) => StepSource::Rotate,
            };
            self.scene.commit_preview_as(source, None);
        }
    }

    pub(super) fn cancel_handle_drag(&mut self) {
        self.scene.cancel_preview();
        self.handles.drag = None;
        self.handles.hover = None;
        self.handles.cancelled = true;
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
        let center = group_center(&self.gizmo_group());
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
    use crate::app::{CirrusApp, Tool};
    use crate::commands::Command;
    use crate::handles::{Handle, TransformMode};
    use crate::scene::{pivot_world, project_segment};
    use crate::transform_steps::StepSource;

    const VP: [u32; 2] = [800, 600];

    fn setup(app: &mut CirrusApp, selected: &[usize]) {
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.selected_clouds = selected.iter().map(|&i| app.scene.clouds[i].key).collect();
        app.set_tool(Tool::Transform);
        app.scene.top();
        app.viewport = VP;
    }

    fn px(app: &CirrusApp, p: DVec3) -> DVec2 {
        project_segment(&app.scene.camera, VP, p, p).unwrap()[0]
    }

    fn last_source(app: &CirrusApp, index: usize) -> StepSource {
        let id = app.scene.clouds[index].persistent_cloud_id;
        app.scene.steps(id).last().unwrap().source
    }

    #[test]
    fn arrow_drag_moves_the_group_as_one_step() {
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
        assert_eq!(app.scene.history.undo_len(), 1);
        assert_eq!(last_source(app, 0), StepSource::Move);
        assert_eq!(last_source(app, 1), StepSource::Move);
        assert!(app.scene.undo());
        for (cloud, before) in app.scene.clouds.iter().zip(&before) {
            assert_eq!(cloud.view.transform, *before);
        }
    }

    /// One frame of real pointer input through `update_handles`. The headless
    /// harness has no viewport rect, so this feeds the handles a fixed one.
    fn frame(app: &mut CirrusApp, ctx: &egui::Context, events: Vec<egui::Event>) {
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
    fn pointer_drag_commits_one_step_and_escape_cancels() {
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
        assert_eq!(last_source(app, 0), StepSource::Rotate);
        assert_eq!(last_source(app, 1), StepSource::Rotate);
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
        assert_eq!(app.scene.clouds[1].view.transform, before);
        let id = app.scene.clouds[1].persistent_cloud_id;
        assert!(app.scene.steps(id).is_empty());
        assert!(!app
            .scene
            .steps(app.scene.clouds[0].persistent_cloud_id)
            .is_empty());
    }
}
