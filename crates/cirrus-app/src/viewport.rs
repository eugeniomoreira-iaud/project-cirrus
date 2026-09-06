pub fn show(ctx: &eframe::egui::Context, startup_error: Option<&str>) {
    eframe::egui::CentralPanel::default().show(ctx, |ui| {
        if let Some(message) = startup_error {
            ui.colored_label(ui.visuals().error_fg_color, message);
        } else {
            ui.centered_and_justified(|ui| {
                ui.label("Open a point cloud to begin");
            });
        }
    });
}
