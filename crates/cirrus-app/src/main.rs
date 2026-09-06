fn main() -> eframe::Result {
    env_logger::init();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "Cirrus",
        options,
        Box::new(|cc| Ok(Box::new(cirrus_app::app::CirrusApp::new(cc)))),
    )
}
