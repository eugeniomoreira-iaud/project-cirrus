//! Regression tests for the `egui_dock` behaviour the app's dock relies on:
//! a dock shown inside a right side panel floats dragged tabs, collapses
//! leaves in a vertical split, and keeps window surfaces drawing while the
//! main surface is empty.

use eframe::egui;
use egui::{Id, Modifiers, PointerButton, Pos2, WidgetInfo, WidgetType};
use egui_dock::{DockArea, DockState, NodeIndex, SurfaceIndex, TabViewer, Tree};
use egui_kittest::{kittest::Queryable, Harness};

struct Viewer;

impl TabViewer for Viewer {
    type Tab = String;

    fn title(&mut self, tab: &mut String) -> egui::WidgetText {
        tab.as_str().into()
    }

    fn ui(&mut self, _ui: &mut egui::Ui, _tab: &mut String) {}

    fn on_tab_button(&mut self, tab: &mut String, response: &egui::Response) {
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tab.as_str()));
    }
}

fn dock() -> DockState<String> {
    let mut state = DockState::new(vec!["A".to_owned(), "B".to_owned()]);
    state
        .main_surface_mut()
        .split_below(NodeIndex::root(), 0.5, vec!["C".to_owned()]);
    state
}

fn show(ctx: &egui::Context, state: &mut DockState<String>) {
    egui::SidePanel::right("dock")
        .exact_width(320.0)
        .show(ctx, |ui| {
            DockArea::new(state)
                .id(Id::new("dock"))
                .show_leaf_collapse_buttons(true)
                .window_bounds(ctx.content_rect())
                .show_inside(ui, &mut Viewer);
        });
    egui::CentralPanel::default().show(ctx, |_| {});
}

fn harness(state: DockState<String>) -> Harness<'static, DockState<String>> {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1000.0, 700.0))
        .build_state(show, state);
    harness.run();
    harness
}

/// Queues a pointer move to `pos` and, when given, a primary button press or
/// release there. Callers run the harness; a press and release queued without
/// a run in between stay within egui's click time.
fn pointer(harness: &mut Harness<'_, DockState<String>>, pos: Pos2, pressed: Option<bool>) {
    harness.event(egui::Event::PointerMoved(pos));
    if let Some(pressed) = pressed {
        harness.event(egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
}

/// The rect of the leaf at `node` on the main surface.
fn leaf_rect(state: &DockState<String>, node: usize) -> egui::Rect {
    state.main_surface()[NodeIndex(node)]
        .rect()
        .expect("a leaf")
}

/// A tab dropped over the central panel stays docked: `egui_dock` only resolves
/// a drop while the pointer is over one of its own leaves. Dropping it in a
/// leaf body, away from the split targets, floats it into a window, which the
/// user can then move anywhere within `window_bounds`.
#[test]
fn a_tab_dragged_out_of_a_side_dock_floats() {
    let mut harness = harness(dock());
    let start = harness.get_by_label("B").rect().center();
    let end = leaf_rect(harness.state(), 2).left_bottom() + egui::vec2(12.0, -48.0);

    // `step`, not `run`: the drop overlay repaints every frame while shown.
    pointer(&mut harness, start, Some(true));
    for step in 1..=10 {
        pointer(&mut harness, start.lerp(end, step as f32 / 10.0), None);
        harness.step();
    }
    pointer(&mut harness, end, Some(false));
    harness.step();

    let state = harness.state();
    assert_eq!(state.surfaces_count(), 2);
    let (surface, _, _) = state.find_tab(&"B".into()).expect("B still exists");
    assert_ne!(surface, SurfaceIndex::main());
}

#[test]
fn a_leaf_collapses_in_a_vertical_split() {
    let mut harness = harness(dock());
    // Root 0 splits into the top leaf 1 and the bottom leaf 2.
    let top = leaf_rect(harness.state(), 1);
    let bottom_height = leaf_rect(harness.state(), 2).height();

    let button = top.left_top() + egui::vec2(12.0, 14.0);
    pointer(&mut harness, button, Some(true));
    pointer(&mut harness, button, Some(false));
    harness.run();

    let state = harness.state();
    assert!(state.main_surface()[NodeIndex(1)].is_collapsed());
    assert!(leaf_rect(state, 2).height() - bottom_height > 200.0);
}

#[test]
fn windows_show_while_the_main_surface_is_empty() {
    let mut state = dock();
    state.add_window(vec!["W".into()]);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1000.0, 700.0))
        .build_state(
            |ctx, state: &mut DockState<String>| {
                let main = std::mem::replace(state.main_surface_mut(), Tree::new(Vec::new()));
                show(ctx, state);
                *state.main_surface_mut() = main;
            },
            state,
        );
    harness.run();

    harness.get_by_label("W");
    let tabs: Vec<&String> = harness.state().main_surface().tabs().collect();
    assert_eq!(tabs, ["A", "B", "C"]);
}
