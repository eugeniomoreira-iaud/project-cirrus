#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use clap::Parser;

/// A release build on Windows has no console, so startup errors would vanish.
/// A capture run (`--screenshot`) only prints them, so it never waits on a
/// dialog nobody will close.
fn report_startup_error(message: &str) {
    eprintln!("{message}");
    if std::env::args_os().any(|arg| {
        let arg = arg.to_string_lossy();
        arg.starts_with("--screenshot") || arg.starts_with("--render")
    }) {
        return;
    }
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Nebula")
        .set_description(message)
        .show();
}

fn main() {
    env_logger::init();
    nebula_app::dev_log::migrate_legacy_data_dir();
    let launch = match nebula_app::diagnostics::LaunchOptions::try_parse() {
        Ok(launch) => launch,
        Err(error) => {
            report_startup_error(&error.to_string());
            std::process::exit(error.exit_code());
        }
    };
    if let Some(error) = nebula_app::diagnostics::render_options_error(&launch) {
        report_startup_error(&error);
        std::process::exit(1);
    }
    let mut viewport = eframe::egui::ViewportBuilder::default();
    if launch.screenshot.is_some() {
        // A fixed, realistic window so captures compare across runs.
        viewport = viewport.with_inner_size([1600.0, 1000.0]);
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: viewport.with_title("Nebula").with_icon(
            eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png"))
                .expect("bundled icon is a valid PNG"),
        ),
        ..Default::default()
    };
    if let Err(error) = eframe::run_native(
        "Nebula",
        options,
        Box::new(|cc| Ok(Box::new(nebula_app::app::NebulaApp::launch(cc, launch)))),
    ) {
        report_startup_error(&format!("Nebula could not start: {error}"));
        std::process::exit(1);
    }
}
