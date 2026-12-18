use nebula_app::app::NebulaApp;

fn harness(ppp: f32) -> egui_kittest::Harness<'static, NebulaApp> {
    sized_harness(ppp, eframe::egui::vec2(1440.0, 900.0))
}

fn sized_harness(ppp: f32, size: eframe::egui::Vec2) -> egui_kittest::Harness<'static, NebulaApp> {
    let mut h = egui_kittest::Harness::builder()
        .with_size(size)
        .with_pixels_per_point(ppp)
        .with_theme(eframe::egui::Theme::Light)
        .build_eframe(|cc| NebulaApp::new(cc));
    h.state_mut().clear_startup_error();
    h.run();
    h
}

/// The fps readout varies per run, so allow a few differing pixels.
fn snap(h: &mut egui_kittest::Harness<'_, NebulaApp>, name: &str) {
    h.snapshot_options(
        name,
        &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
    );
}

#[test]
#[ignore]
fn empty_workspace() {
    snap(&mut harness(1.0), "empty_workspace");
}

#[test]
#[ignore]
fn dock_default() {
    let mut h = sized_harness(1.0, eframe::egui::vec2(1600.0, 1000.0));
    snap(&mut h, "dock_default");
}

#[test]
#[ignore]
fn empty_workspace_150() {
    snap(&mut harness(1.5), "empty_workspace_150");
}

#[test]
#[ignore]
fn menu_file_open() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    h.get_by_label("File").click();
    h.run();
    snap(&mut h, "menu_file_open");
}

#[test]
#[ignore]
fn menu_window() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    h.get_by_label("Window").click();
    h.run();
    snap(&mut h, "menu_window");
}

/// The dock as an icon strip, from the dock's own button.
fn strip_harness() -> egui_kittest::Harness<'static, NebulaApp> {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    h.get_by_label("Collapse panels to icons").click();
    h.run();
    h
}

#[test]
#[ignore]
fn dock_icon_strip() {
    snap(&mut strip_harness(), "dock_icon_strip");
}

#[test]
#[ignore]
fn dock_strip_popover() {
    use egui_kittest::kittest::Queryable;
    let mut h = strip_harness();
    h.get_by_label("Inspector").click();
    h.run();
    snap(&mut h, "dock_strip_popover");
}

#[test]
#[ignore]
fn lasso_tool() {
    use eframe::egui::Key;
    let mut h = harness(1.0);
    h.key_press(Key::L);
    h.run();
    snap(&mut h, "lasso_tool");
}

#[test]
#[ignore]
fn section_options_bar() {
    use eframe::egui::Key;
    let mut h = harness(1.0);
    h.key_press(Key::S);
    h.run();
    snap(&mut h, "section_options_bar");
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
    snap(&mut h, "performance_popover");
}

#[test]
#[ignore]
fn plane_tool() {
    use eframe::egui::Key;
    let mut h = harness(1.0);
    h.key_press(Key::P);
    h.run();
    snap(&mut h, "plane_tool");
}

#[test]
#[ignore]
fn clip_tool() {
    use eframe::egui::Key;
    let mut h = harness(1.0);
    h.key_press(Key::C);
    h.run();
    snap(&mut h, "clip_tool");
}

#[test]
#[ignore]
fn new_class_dialog() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    // The first plus adds clouds; the class tree's sits below it.
    h.get_all_by_label(egui_phosphor::regular::PLUS)
        .last()
        .unwrap()
        .click();
    h.run();
    snap(&mut h, "new_class_dialog");
}

#[test]
#[ignore]
fn command_palette() {
    use eframe::egui::{Key, Modifiers};
    let mut h = harness(1.0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run();
    h.event(eframe::egui::Event::Text("fi".to_owned()));
    h.run();
    snap(&mut h, "command_palette");
}

#[test]
#[ignore]
fn keyboard_sheet() {
    use eframe::egui::{Key, Modifiers};
    let mut h = harness(1.0);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Slash);
    h.run();
    snap(&mut h, "keyboard_sheet");
}

#[test]
#[ignore]
fn rail_flyout_measure() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    h.get_by_label("Distance").click_secondary();
    h.run();
    snap(&mut h, "rail_flyout_measure");
}

#[test]
#[ignore]
fn rail_disabled_tooltip() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    h.get_by_label("Assign last class").hover();
    h.run();
    snap(&mut h, "rail_disabled_tooltip");
}

/// Picking a tier or a budget must not close the Performance popover.
#[test]
#[ignore]
fn performance_popover_stays_open_while_editing() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    h.get_by_label("Performance indicator").click();
    h.run();
    h.get_by_label("Low").click();
    h.run();
    assert!(
        h.query_by_label("Medium").is_some(),
        "popover closed after a tier pick"
    );
    h.get_all_by_label("Point budget").next().unwrap().click();
    h.run();
    assert!(
        h.query_by_label("Medium").is_some(),
        "popover closed after a budget click"
    );
}

#[test]
#[ignore]
fn snapshot_look_panel() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    h.get_by_label("Render").click();
    h.run();
    h.get_by_label("Look").click();
    h.run();
    snap(&mut h, "look_panel");
}

#[test]
#[ignore]
fn snapshot_views_panel() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness(1.0);
    h.get_by_label("Render").click();
    h.run();
    for _ in 0..2 {
        h.get_by_label("Add view").click();
        h.run();
    }
    snap(&mut h, "views_panel");
}
