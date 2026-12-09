use cirrus_render::{Camera, CloudView, ViewerEngine};
use eframe::egui;
use glam::DVec3;

use crate::input::{
    apply_navigation, logical_delta_to_physical, logical_position_to_physical, ViewportInput,
};
use crate::scene::project_segment;

#[derive(Default)]
pub struct ViewportTexture {
    id: Option<egui::TextureId>,
    revision: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ViewportFrame {
    pub viewport: [u32; 2],
    pub pointer_pixel: Option<[u32; 2]>,
    pub interacting: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ctx: &egui::Context,
    startup_error: Option<&str>,
    camera: &mut Camera,
    clouds: &[CloudView],
    overlay: Option<(DVec3, Vec<[DVec3; 2]>)>,
    engine: Option<&mut ViewerEngine>,
    render_state: Option<&eframe::egui_wgpu::RenderState>,
    texture: &mut ViewportTexture,
) -> ViewportFrame {
    let mut frame = ViewportFrame {
        viewport: [1, 1],
        pointer_pixel: None,
        interacting: false,
    };
    egui::CentralPanel::default().show(ctx, |ui| {
        if let Some(message) = startup_error {
            ui.colored_label(ui.visuals().error_fg_color, message);
            return;
        }
        let (Some(engine), Some(render_state)) = (engine, render_state) else {
            return;
        };
        let logical_size = ui.available_size().max(egui::Vec2::splat(1.0));
        let pixels_per_point = ctx.pixels_per_point();
        let viewport = [
            (logical_size.x * pixels_per_point).round().max(1.0) as u32,
            (logical_size.y * pixels_per_point).round().max(1.0) as u32,
        ];
        frame.viewport = viewport;

        let (rect, response) = ui.allocate_exact_size(logical_size, egui::Sense::drag());
        let pointer_delta = response.drag_delta();
        let wheel = if response.hovered() {
            ctx.input(|input| input.smooth_scroll_delta.y) / 50.0
        } else {
            0.0
        };
        let (left_down, middle_down) = ctx.input(|input| {
            (
                input.pointer.button_down(egui::PointerButton::Primary),
                input.pointer.button_down(egui::PointerButton::Middle),
            )
        });
        apply_navigation(
            camera,
            ViewportInput {
                hovered: response.hovered(),
                dragging: response.dragged(),
                keyboard_owned: ctx.wants_keyboard_input(),
                pointer_delta: logical_delta_to_physical(
                    [pointer_delta.x, pointer_delta.y],
                    pixels_per_point,
                ),
                wheel: f64::from(wheel),
                middle_down,
                left_down,
            },
            viewport,
        );
        frame.pointer_pixel = response.interact_pointer_pos().map(|position| {
            logical_position_to_physical(
                [position.x, position.y],
                [rect.min.x, rect.min.y],
                pixels_per_point,
                viewport,
            )
        });
        frame.interacting = response.dragged() || wheel != 0.0;

        engine.set_view(camera.clone(), viewport, clouds.to_vec());
        let mut encoder =
            render_state
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("cirrus viewport encoder"),
                });
        engine.prepare_frame(&render_state.device, &render_state.queue, &mut encoder);
        render_state.queue.submit([encoder.finish()]);
        engine.after_submit(&render_state.queue);

        let revision = engine.viewport_revision();
        if revision != texture.revision {
            let mut renderer = render_state.renderer.write();
            if let Some(id) = texture.id.take() {
                renderer.free_texture(&id);
            }
            texture.id = engine.color_view().map(|view| {
                renderer.register_native_texture(
                    &render_state.device,
                    view,
                    wgpu::FilterMode::Linear,
                )
            });
            texture.revision = revision;
        }

        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        if let Some(id) = texture.id {
            ui.painter().image(
                id,
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        if let Some((pivot, edges)) = overlay {
            paint_overlay(ui.painter_at(rect), camera, viewport, pivot, &edges);
        }
    });
    frame
}

/// Draws the selected cloud's clip-box wireframe and pivot crosshair.
fn paint_overlay(
    painter: egui::Painter,
    camera: &Camera,
    viewport: [u32; 2],
    pivot: DVec3,
    edges: &[[DVec3; 2]],
) {
    let rect = painter.clip_rect();
    let scale = rect.size() / egui::vec2(viewport[0] as f32, viewport[1] as f32);
    let to_screen =
        |pixel: glam::DVec2| rect.min + egui::vec2(pixel.x as f32, pixel.y as f32) * scale;
    let clip_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(255, 200, 0));
    for [start, end] in edges {
        if let Some([start, end]) = project_segment(camera, viewport, *start, *end) {
            painter.line_segment([to_screen(start), to_screen(end)], clip_stroke);
        }
    }
    if let Some([center, _]) = project_segment(camera, viewport, pivot, pivot) {
        let center = to_screen(center);
        let stroke = egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(0, 220, 255));
        for arm in [egui::vec2(8.0, 0.0), egui::vec2(0.0, 8.0)] {
            painter.line_segment([center - arm, center + arm], stroke);
        }
    }
}
