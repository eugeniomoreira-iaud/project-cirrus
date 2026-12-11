use cirrus_app::app::CirrusApp;

fn harness(ppp: f32) -> egui_kittest::Harness<'static, CirrusApp> {
    let mut h = egui_kittest::Harness::builder()
        .with_size(eframe::egui::vec2(1440.0, 900.0))
        .with_pixels_per_point(ppp)
        .with_theme(eframe::egui::Theme::Light)
        .build_eframe(|cc| CirrusApp::new(cc));
    h.run();
    h
}

#[test]
#[ignore]
fn empty_workspace() {
    harness(1.0).snapshot("empty_workspace");
}

#[test]
#[ignore]
fn empty_workspace_150() {
    harness(1.5).snapshot("empty_workspace_150");
}
