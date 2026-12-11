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

#[test]
#[ignore]
fn menu_file_open() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    h.get_by_label("File").click();
    h.run();
    h.snapshot("menu_file_open");
}

#[test]
#[ignore]
fn lasso_tool() {
    use eframe::egui::Key;
    let mut h = harness(1.0);
    h.key_press(Key::L);
    h.run();
    h.snapshot("lasso_tool");
}

#[test]
#[ignore]
fn rail_buttons_are_labelled() {
    use egui_kittest::kittest::Queryable;
    let h = harness(1.0);
    h.get_by_label("Lasso select");
}

#[test]
#[ignore]
fn performance_popover() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    h.get_by_label("Performance indicator").click();
    h.run();
    h.snapshot("performance_popover");
}
