use cirrus_render::{Camera, ViewerEngine};

#[derive(Default)]
pub struct ViewportTexture {
    id: Option<eframe::egui::TextureId>,
    revision: u64,
}

pub fn show(
    ctx: &eframe::egui::Context,
    startup_error: Option<&str>,
    camera: &Camera,
    engine: Option<&mut ViewerEngine>,
    render_state: Option<&eframe::egui_wgpu::RenderState>,
    texture: &mut ViewportTexture,
) {
    eframe::egui::CentralPanel::default().show(ctx, |ui| {
        if let Some(message) = startup_error {
            ui.colored_label(ui.visuals().error_fg_color, message);
            return;
        }
        let (Some(engine), Some(render_state)) = (engine, render_state) else {
            return;
        };
        let logical_size = ui.available_size().max(eframe::egui::Vec2::splat(1.0));
        let pixels_per_point = ctx.pixels_per_point();
        let viewport = [
            (logical_size.x * pixels_per_point).round().max(1.0) as u32,
            (logical_size.y * pixels_per_point).round().max(1.0) as u32,
        ];
        engine.set_view(camera.clone(), viewport, Vec::new());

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

        if let Some(id) = texture.id {
            ui.add(eframe::egui::Image::new((id, logical_size)));
        }
        let stats = engine.stats();
        if stats.pending_loads != 0 || stats.pending_uploads != 0 {
            ctx.request_repaint();
        }
    });
}
