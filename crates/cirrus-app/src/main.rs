use clap::Parser;

fn main() -> eframe::Result {
    env_logger::init();
    let launch = cirrus_app::diagnostics::LaunchOptions::parse();
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "Cirrus",
        options,
        Box::new(|cc| Ok(Box::new(cirrus_app::app::CirrusApp::launch(cc, launch)))),
    )
}
