use cirrus_render::Camera;

pub struct CirrusApp {
    #[allow(dead_code)]
    camera: Camera,
    startup_error: Option<String>,
}

impl CirrusApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let startup_error = cc.wgpu_render_state.is_none().then(|| {
            "Cirrus could not initialize the wgpu renderer. Check graphics drivers and restart."
                .to_owned()
        });
        Self {
            camera: Camera::fit(cirrus_core_bounds(), 16.0 / 9.0),
            startup_error,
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
        crate::viewport::show(ctx, self.startup_error.as_deref());
    }
}

fn cirrus_core_bounds() -> cirrus_core::Aabb {
    cirrus_core::Aabb::new([-1.0; 3], [1.0; 3])
}
