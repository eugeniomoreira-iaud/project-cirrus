use cirrus_render::{Camera, RenderLimits, ViewerEngine};

pub struct CirrusApp {
    camera: Camera,
    startup_error: Option<String>,
    engine: Option<ViewerEngine>,
    render_state: Option<eframe::egui_wgpu::RenderState>,
    viewport_texture: crate::viewport::ViewportTexture,
}

impl CirrusApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let startup_error = cc.wgpu_render_state.is_none().then(|| {
            "Cirrus could not initialize the wgpu renderer. Check graphics drivers and restart."
                .to_owned()
        });
        let render_state = cc.wgpu_render_state.clone();
        let engine = render_state.as_ref().map(|state| {
            ViewerEngine::new(
                &state.device,
                &state.queue,
                state.target_format,
                RenderLimits::default(),
            )
        });
        Self {
            camera: Camera::fit(cirrus_core_bounds(), 16.0 / 9.0),
            startup_error,
            engine,
            render_state,
            viewport_texture: Default::default(),
        }
    }
}

impl eframe::App for CirrusApp {
    fn update(&mut self, ctx: &eframe::egui::Context, _frame: &mut eframe::Frame) {
        eframe::egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add_enabled(false, eframe::egui::Button::new("Open"))
                    .on_disabled_hover_text("Cloud opening is added in the next viewer slice");
                ui.heading("Cirrus");
            });
        });
        eframe::egui::SidePanel::left("clouds").show(ctx, |ui| {
            ui.heading("Clouds");
            ui.label("No clouds open");
        });
        eframe::egui::SidePanel::right("properties").show(ctx, |ui| {
            ui.heading("Properties");
            ui.label("Select a cloud to view its properties");
        });
        eframe::egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.label("Ready");
        });
        crate::viewport::show(
            ctx,
            self.startup_error.as_deref(),
            &self.camera,
            self.engine.as_mut(),
            self.render_state.as_ref(),
            &mut self.viewport_texture,
        );
    }
}

fn cirrus_core_bounds() -> cirrus_core::Aabb {
    cirrus_core::Aabb::new([-1.0; 3], [1.0; 3])
}
