//! The right-hand dock: panels as `egui_dock` tabs, floating windows, the
//! contextual panels that follow the tool, and the icon strip.

use eframe::egui;
use egui_dock::{
    tab_viewer::OnCloseResponse, DockArea, DockState, Node, NodeIndex, SurfaceIndex, TabIndex,
    TabViewer, Tree,
};
use egui_phosphor::regular as icons;
use serde::{Deserialize, Serialize};

use super::panels::icon_button;
use super::{charts_window, NebulaApp, Tool};
use crate::commands::Command;
use crate::theme;

/// A dock tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Panel {
    Scene,
    Classes,
    Measures,
    Boxes,
    Results,
    Inspector,
    History,
    Charts,
    Pairs,
    FineAlign,
    ControlPoints,
    Look,
    Views,
}

impl Panel {
    /// The Window menu's rows: every closable panel.
    pub const MENU: [Panel; 8] = [
        Panel::Scene,
        Panel::Classes,
        Panel::Measures,
        Panel::Results,
        Panel::Boxes,
        Panel::Inspector,
        Panel::History,
        Panel::Charts,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Panel::Scene => "Scene",
            Panel::Classes => "Classes",
            Panel::Measures => "Measures",
            Panel::Boxes => "Boxes",
            Panel::Results => "Results",
            Panel::Inspector => "Inspector",
            Panel::History => "History",
            Panel::Charts => "Charts",
            Panel::Pairs => "Pairs",
            Panel::FineAlign => "Fine align",
            Panel::ControlPoints => "Control points",
            Panel::Look => "Look",
            Panel::Views => "Views",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Panel::Scene => icons::STACK,
            Panel::Classes => icons::SWATCHES,
            Panel::Measures => icons::CLIPBOARD_TEXT,
            Panel::Boxes => icons::CUBE,
            Panel::Results => icons::LIST_CHECKS,
            Panel::Inspector => icons::SLIDERS_HORIZONTAL,
            Panel::History => icons::CLOCK_COUNTER_CLOCKWISE,
            Panel::Charts => icons::CHART_LINE,
            Panel::Pairs => icons::LIST_NUMBERS,
            Panel::FineAlign => icons::MAGNET,
            Panel::ControlPoints => icons::MAP_PIN_AREA,
            Panel::Look => icons::CAMERA,
            Panel::Views => icons::FILM_STRIP,
        }
    }

    /// Contextual panels follow their tool; the user cannot close them.
    pub fn closable(self) -> bool {
        !matches!(
            self,
            Panel::Pairs | Panel::FineAlign | Panel::ControlPoints | Panel::Look | Panel::Views
        )
    }
}

/// Where a panel was when it left the dock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    Leaf(NodeIndex),
    /// Its window's rectangle, and whether it was minimised.
    Floating(egui::Rect, bool),
}

/// What a floating window's frame adds to its inner size.
const WINDOW_FRAME: f32 = 26.0;

/// The Control points window's default height.
const CONTROL_POINTS_HEIGHT: f32 = 480.0;

/// The Control points window's default width.
const GEOREF_WIDTH: f32 = 780.0;

/// Scene on top, Classes | Measures | Boxes in the middle, Inspector | History | Results below.
pub(crate) fn default_dock() -> DockState<Panel> {
    let mut dock = DockState::new(vec![Panel::Scene]);
    let surface = dock.main_surface_mut();
    let [_, rest] = surface.split_below(
        NodeIndex::root(),
        0.30,
        vec![Panel::Classes, Panel::Measures, Panel::Boxes],
    );
    surface.split_below(
        rest,
        0.25_f32 / 0.70,
        vec![Panel::Inspector, Panel::History, Panel::Results],
    );
    translate(&mut dock);
    dock
}

/// The tab menu's labels; a dock read from the layout file needs them again.
pub(crate) fn translate(dock: &mut DockState<Panel>) {
    let menu = &mut dock.translations.tab_context_menu;
    menu.eject_button = "Float".to_owned();
    menu.close_button = "Close".to_owned();
}

struct PanelViewer<'a> {
    app: &'a mut NebulaApp,
    /// The active tab of every leaf, for the underline.
    active: Vec<Panel>,
}

impl TabViewer for PanelViewer<'_> {
    type Tab = Panel;

    fn title(&mut self, tab: &mut Panel) -> egui::WidgetText {
        let scene = &self.app.scene;
        let count = (scene.measurements.iter())
            .filter(|measurement| !scene.on_shelved(measurement))
            .count();
        match tab {
            Panel::Measures if count > 0 => format!("Measures {count}").into(),
            Panel::Results => self.app.results_title().into(),
            _ => tab.name().into(),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Panel) {
        self.app.panel_ui(ui, *tab);
    }

    fn id(&mut self, tab: &mut Panel) -> egui::Id {
        egui::Id::new(*tab)
    }

    fn is_closeable(&self, tab: &Panel) -> bool {
        tab.closable()
    }

    fn on_close(&mut self, tab: &mut Panel) -> OnCloseResponse {
        if *tab == Panel::Charts {
            self.app.charts = None;
        }
        OnCloseResponse::Close
    }

    fn on_tab_button(&mut self, tab: &mut Panel, response: &egui::Response) {
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tab.name()));
        if self.active.contains(tab) {
            let rect = response.rect;
            response.ctx.layer_painter(response.layer_id).hline(
                rect.x_range(),
                rect.bottom() - 1.0,
                egui::Stroke::new(2.0_f32, theme::ACCENT),
            );
        }
    }

    fn scroll_bars(&self, _tab: &Panel) -> [bool; 2] {
        [false, true]
    }
}

/// A square icon button named `name` for accessibility and its tooltip.
/// `open`: drawn selected, for a button whose popover is open.
fn strip_button(
    ui: &mut egui::Ui,
    size: f32,
    icon: &str,
    name: &str,
    open: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::click());
    let fill = if open {
        theme::SELECTED
    } else if response.hovered() {
        theme::HOVER
    } else {
        theme::NO_FILL
    };
    ui.painter().rect_filled(rect, theme::BUTTON_RADIUS, fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(theme::ICON_CHROME),
        if open {
            theme::ACCENT_TEXT
        } else {
            theme::INK_2
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    response.on_hover_text(name)
}

/// Removes a tab, and any window surfaces left empty at the end.
pub(crate) fn remove_tab(dock: &mut DockState<Panel>, found: (SurfaceIndex, NodeIndex, TabIndex)) {
    dock.remove_tab(found);
    while let Some(last) = dock.surfaces_count().checked_sub(1) {
        if last == 0 || dock.is_surface_valid(SurfaceIndex(last)) {
            break;
        }
        dock.remove_surface(SurfaceIndex(last));
    }
}

/// A floating window's screen rect. `WindowState::rect` is never set in
/// egui_dock 0.18, so this reads the egui area of the window, whose id
/// `show_window_surface` makes from the surface index.
pub(super) fn window_rect(ctx: &egui::Context, surface: SurfaceIndex) -> Option<egui::Rect> {
    ctx.memory(|mem| mem.area_rect(egui::Id::new(format!("window {surface:?}"))))
}

impl NebulaApp {
    pub(super) fn panel_ui(&mut self, ui: &mut egui::Ui, panel: Panel) {
        match panel {
            Panel::Scene => {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let state = self.command_state(Command::OpenCloud);
                        let add = format!(
                            "Add clouds  {}",
                            Command::OpenCloud.shortcut_text().unwrap_or_default()
                        );
                        let hint = match state {
                            Ok(()) => add.as_str(),
                            Err(reason) => reason,
                        };
                        if icon_button(ui, state.is_ok(), icons::PLUS, hint).clicked() {
                            self.run_command(&ui.ctx().clone(), Command::OpenCloud);
                        }
                        let folder = icon_button(ui, true, icons::FOLDER_PLUS, "New folder");
                        folder.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "New folder")
                        });
                        if folder.clicked() {
                            self.new_folder();
                        }
                    });
                });
                self.scene_panel(ui);
            }
            Panel::Classes => self.class_tree(ui),
            Panel::Measures => self.measurements_section(ui),
            Panel::Boxes => self.boxes_section(ui),
            Panel::Results => self.results_section(ui),
            Panel::Inspector => self.inspector(ui),
            Panel::History => match self.scene.selected().map(|cloud| cloud.key) {
                Some(key) => self.history_section(ui, key),
                None => {
                    ui.label(
                        egui::RichText::new("Select a cloud to see its history")
                            .color(theme::INK_3),
                    );
                }
            },
            Panel::Charts => self.charts_panel(ui),
            // Never inserted: the variant stays so saved layouts still parse.
            Panel::Pairs => {}
            Panel::FineAlign => self.register_panel(ui),
            Panel::ControlPoints => self.control_points_ui(ui),
            Panel::Look => self.look_panel(ui),
            Panel::Views => self.views_panel(ui),
        }
    }

    /// Shows the dock inside `ui`; floating windows stay within `bounds`.
    /// In icon mode the main surface is lent out while the dock draws, so only
    /// its windows show, and the strip stands in for it.
    pub(super) fn dock_panel(&mut self, ui: &mut egui::Ui, bounds: egui::Rect) {
        let mut dock = std::mem::replace(&mut self.dock, DockState::new(Vec::new()));
        let main = self
            .dock_icons
            .then(|| std::mem::replace(dock.main_surface_mut(), Tree::new(Vec::new())));
        match &main {
            Some(main) => self.icon_strip(ui, main),
            None => self.strip_open = None,
        }
        let active = dock
            .iter_leaves()
            .filter_map(|(_, leaf)| leaf.tabs.get(leaf.active.0).copied())
            .collect();
        DockArea::new(&mut dock)
            .id(egui::Id::new("dock"))
            .style(theme::dock_style(ui.style()))
            .show_leaf_collapse_buttons(true)
            .show_leaf_close_all_buttons(false)
            .tab_context_menus(true)
            .window_bounds(bounds)
            .show_inside(ui, &mut PanelViewer { app: self, active });
        if let Some(main) = main {
            // A window dropped on the strip lands in the stand-in tree; keep it.
            let stand_in = std::mem::replace(dock.main_surface_mut(), main);
            for &panel in stand_in.tabs() {
                dock.push_to_first_leaf(panel);
            }
        }
        self.dock = dock;
        self.dock_rect = ui.min_rect();
        if !self.dock_icons {
            // ponytail: put over the top tab bar's right end, which egui_dock
            // leaves empty; a leaf without room there hides it under its tabs.
            let size = theme::DOCK_TAB_HEIGHT;
            let rect = egui::Rect::from_min_size(
                self.dock_rect.right_top() - egui::vec2(size, 0.0),
                egui::Vec2::splat(size),
            );
            let collapse = ui.put(rect, |ui: &mut egui::Ui| {
                let name = Command::TogglePanelIcons.label();
                strip_button(ui, size, icons::CARET_DOUBLE_RIGHT, &name, false)
            });
            if collapse.clicked() {
                self.run_command(&ui.ctx().clone(), Command::TogglePanelIcons);
            }
        }
    }

    /// Expand panels, then one button per docked panel in leaf order, a rule
    /// between leaves; each opens its panel as a popover.
    fn icon_strip(&mut self, ui: &mut egui::Ui, main: &Tree<Panel>) {
        let ctx = ui.ctx().clone();
        let max_height = 0.7 * ctx.content_rect().height();
        let mut open_now = None;
        ui.vertical_centered(|ui| {
            let expand = strip_button(
                ui,
                theme::TOOL_BUTTON,
                icons::CARET_DOUBLE_LEFT,
                "Expand panels",
                false,
            );
            if expand.clicked() {
                self.run_command(&ctx, Command::TogglePanelIcons);
            }
            for (index, leaf) in main.iter().filter_map(Node::get_leaf).enumerate() {
                if index > 0 {
                    let y = ui.cursor().top() + theme::RAIL_DIVIDER_GAP;
                    ui.painter().hline(
                        ui.max_rect().x_range().shrink(theme::RAIL_DIVIDER_GAP),
                        y,
                        egui::Stroke::new(1.0_f32, theme::DIVIDER),
                    );
                    ui.add_space(2.0 * theme::RAIL_DIVIDER_GAP + 1.0);
                }
                for &panel in leaf.tabs() {
                    let mut open = self.strip_open == Some(panel);
                    let response =
                        strip_button(ui, theme::TOOL_BUTTON, panel.icon(), panel.name(), open);
                    if response.clicked() {
                        open = !open;
                    }
                    // A click that closes a nested popup leaves the popover open.
                    let nested = egui::Popup::is_any_open(&ctx);
                    let shown = egui::Popup::from_response(&response)
                        .open_bool(&mut open)
                        .align(egui::RectAlign::LEFT_START)
                        .width(300.0)
                        .frame(theme::popover_frame())
                        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
                        .show(|ui| {
                            ui.label(theme::label_caps(panel.name()));
                            egui::ScrollArea::vertical()
                                .id_salt(panel)
                                .max_height(max_height)
                                .show(ui, |ui| self.panel_ui(ui, panel));
                        });
                    if shown.is_some_and(|shown| shown.response.clicked_elsewhere())
                        && !nested
                        && !response.clicked()
                    {
                        open = false;
                    }
                    if open {
                        open_now = Some(panel);
                    }
                }
            }
        });
        self.strip_open = open_now;
    }

    /// Applies panel changes requested while the dock was drawn, and keeps the
    /// contextual panels in step with the app: Fine align while it is the tool,
    /// Charts while `charts` is set.
    pub(super) fn sync_panels(&mut self, ctx: &egui::Context) {
        if self.charts.is_some() && self.shown_charts().is_none() {
            self.charts = None;
        }
        let wanted = [
            (Panel::FineAlign, self.tool == Tool::Register),
            (
                Panel::ControlPoints,
                self.tool == Tool::Georeference && self.georef.is_some(),
            ),
            (Panel::Look, self.tool == Tool::Render),
            (Panel::Views, self.tool == Tool::Render),
            (Panel::Charts, self.charts.is_some()),
        ];
        // The viewport, once the side panels are placed.
        let viewport = ctx.available_rect();
        let mut changed = false;
        for (panel, want) in wanted {
            match self.dock.find_tab(&panel) {
                Some(found) if !want => {
                    let (surface, node, _) = found;
                    let place = if surface.is_main() {
                        Place::Leaf(node)
                    } else {
                        Place::Floating(
                            window_rect(ctx, surface).unwrap_or(egui::Rect::NOTHING),
                            crate::layout::is_minimized(&self.dock, surface),
                        )
                    };
                    self.last_place.insert(panel, place);
                    self.remove_panel(found);
                    changed = true;
                }
                None if want => {
                    self.insert_panel(panel, viewport);
                    changed = true;
                }
                _ => {}
            }
        }
        if let Some(panel) = self.panel_focus.take() {
            if let Some(found) = self.dock.find_tab(&panel) {
                self.dock.set_active_tab(found);
                changed = true;
            }
        }
        if changed {
            ctx.request_repaint();
        }
    }

    /// Puts a contextual panel back at its last place, else at its default,
    /// as the active tab of its leaf.
    fn insert_panel(&mut self, panel: Panel, viewport: egui::Rect) {
        match self.last_place.get(&panel).copied() {
            Some(Place::Leaf(node))
                if self
                    .dock
                    .main_surface()
                    .iter()
                    .nth(node.0)
                    .is_some_and(Node::is_leaf) =>
            {
                return self.dock.main_surface_mut()[node].append_tab(panel);
            }
            Some(Place::Floating(rect, minimized)) if rect.is_positive() => {
                self.float_panel(panel, rect);
                if let Some((surface, ..)) = self.dock.find_tab(&panel).filter(|_| minimized) {
                    crate::layout::minimize(&mut self.dock, surface);
                }
                return;
            }
            _ => {}
        }
        let inset = theme::VIEWPORT_INSET;
        match panel {
            Panel::ControlPoints => self.float_panel(
                panel,
                egui::Rect::from_min_size(
                    viewport.left_top() + egui::vec2(inset, inset + theme::SELECTION_BAR_LIFT),
                    egui::vec2(GEOREF_WIDTH, CONTROL_POINTS_HEIGHT),
                ),
            ),
            Panel::Charts => self.float_panel(
                panel,
                egui::Rect::from_min_size(
                    viewport.right_top() + egui::vec2(-inset - charts_window::SIZE.x, inset),
                    charts_window::SIZE,
                ),
            ),
            _ => match self.dock.find_tab(&Panel::Inspector) {
                // Right after the Inspector, so leaving shows the Inspector again.
                Some((surface, node, tab)) => {
                    self.dock[surface][node].insert_tab(TabIndex(tab.0 + 1), panel)
                }
                None => self.dock.push_to_first_leaf(panel),
            },
        }
    }

    /// Opens `panel` alone in a floating window at `rect`.
    fn float_panel(&mut self, panel: Panel, rect: egui::Rect) {
        let surface = self.dock.add_window(vec![panel]);
        if let Some(window) = self.dock.get_window_state_mut(surface) {
            window.set_position(rect.min).set_size(rect.size());
        }
    }

    fn remove_panel(&mut self, found: (SurfaceIndex, NodeIndex, TabIndex)) {
        remove_tab(&mut self.dock, found);
    }

    /// `TogglePanel`: closes an open panel, else opens it floating left of the dock.
    pub(super) fn toggle_panel(&mut self, panel: Panel) {
        if panel == Panel::Charts {
            if self.charts.take().is_none() {
                self.charts = Some(String::new());
            }
            return;
        }
        match self.dock.find_tab(&panel) {
            Some(found) => self.remove_panel(found),
            None => {
                // The window's frame adds `WINDOW_FRAME` to the inner size.
                let at = self.dock_rect.left_top()
                    + egui::vec2(-theme::DOCK_WIDTH - 8.0 - WINDOW_FRAME, 40.0);
                self.float_panel(
                    panel,
                    egui::Rect::from_min_size(at, egui::vec2(theme::DOCK_WIDTH, 400.0)),
                );
            }
        }
    }

    /// Reset layout: the default dock as a full-width column. Contextual
    /// panels come back with their tool at their default place.
    pub(crate) fn reset_layout(&mut self) {
        self.dock = default_dock();
        self.dock_icons = false;
        self.reset_width = true;
        self.dock_width = theme::DOCK_WIDTH;
        self.charts = None;
        self.last_place.clear();
        self.rail_shown = crate::commands::default_shown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::two_cloud_scene;
    use egui_kittest::kittest::{NodeT, Queryable};

    fn fraction(node: &Node<Panel>) -> f32 {
        match node {
            Node::Vertical(split) | Node::Horizontal(split) => split.fraction,
            _ => panic!("not a split"),
        }
    }

    #[test]
    fn default_dock_has_three_leaves() {
        let dock = default_dock();
        let leaves: Vec<&[Panel]> = dock
            .main_surface()
            .iter()
            .filter_map(|node| node.tabs())
            .collect();
        assert_eq!(
            leaves,
            [
                &[Panel::Scene][..],
                &[Panel::Classes, Panel::Measures, Panel::Boxes],
                &[Panel::Inspector, Panel::History, Panel::Results],
            ]
        );
        let surface = dock.main_surface();
        assert_eq!(fraction(&surface[NodeIndex(0)]), 0.30);
        assert_eq!(fraction(&surface[NodeIndex(2)]), 0.25_f32 / 0.70);
    }

    #[test]
    fn dock_tabs_are_labelled() {
        let harness = super::super::tests::app_harness();
        // The Classes panel also has a "Classes" group row, so match the node
        // at the top of its leaf: the tab.
        for (_, leaf) in harness.state().dock.iter_leaves() {
            for tab in &leaf.tabs {
                assert!(
                    harness
                        .get_all_by_label(tab.name())
                        .any(|node| (node.rect().top() - leaf.rect.top()).abs() < 1.0),
                    "no {} tab",
                    tab.name()
                );
            }
        }
        assert_eq!(harness.state().dock.iter_all_tabs().count(), 7);
    }

    #[test]
    fn measure_tool_focuses_measures() {
        let mut harness = super::super::tests::app_harness();
        assert_eq!(middle_tab(&harness), Panel::Classes);
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::Tool(Tool::Measure));
        harness.step();
        assert_eq!(middle_tab(&harness), Panel::Measures);
    }

    fn middle_tab(harness: &egui_kittest::Harness<'static, NebulaApp>) -> Panel {
        let leaf = harness.state().dock.main_surface()[NodeIndex(5)]
            .get_leaf()
            .expect("a leaf");
        leaf.tabs[leaf.active.0]
    }

    #[test]
    fn history_tab_shows_the_selected_cloud() {
        let mut harness = super::super::tests::app_harness();
        harness.state_mut().startup_error = None;
        harness.get_by_label("History").click();
        harness.run();
        harness.get_by_label("Select a cloud to see its history");

        let app = harness.state_mut();
        app.scene = two_cloud_scene();
        app.scene.selected_clouds = vec![app.scene.clouds[1].key];
        harness.run();
        harness.get_by_label("Matrix…");
        harness.get_by_label("Inspector").click();
        harness.run();
        assert!(harness.query_by_label("Matrix…").is_none());
    }

    type AppHarness = egui_kittest::Harness<'static, NebulaApp>;

    /// The app with two clouds open and no startup error.
    fn clouds_harness() -> AppHarness {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        harness.run();
        harness
    }

    fn command(harness: &mut AppHarness, command: Command) {
        let ctx = harness.ctx.clone();
        harness.state_mut().run_command(&ctx, command);
        harness.run();
    }

    fn found(harness: &AppHarness, panel: Panel) -> Option<(SurfaceIndex, NodeIndex, TabIndex)> {
        harness.state().dock.find_tab(&panel)
    }

    #[test]
    fn align_pairs_has_the_right_side_to_itself() {
        let mut harness = clouds_harness();
        harness.get_by_label("Inspector");
        harness.key_press(egui::Key::R);
        harness.run();
        harness.get_by_label("POINT PAIRS");
        assert!(harness.query_by_label("Inspector").is_none());
        assert!(found(&harness, Panel::Pairs).is_none());
        assert_eq!(harness.state().dock.surfaces_count(), 1);

        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Navigate);
        assert!(harness.query_by_label("POINT PAIRS").is_none());
        harness.get_by_label("Inspector");
    }

    #[test]
    fn fine_align_sits_beside_the_inspector() {
        let mut harness = clouds_harness();
        let fine = |harness: &mut AppHarness| {
            let ctx = harness.ctx.clone();
            harness
                .state_mut()
                .run_command(&ctx, Command::Tool(Tool::Register));
            harness.run();
        };
        let leave = |harness: &mut AppHarness| {
            harness.key_press(egui::Key::Escape);
            harness.run();
        };
        fine(&mut harness);
        let (surface, node, tab) = found(&harness, Panel::FineAlign).expect("a Fine align tab");
        let inspector = found(&harness, Panel::Inspector).expect("the Inspector");
        assert_eq!((surface, node), (inspector.0, inspector.1));
        let leaf = harness.state().dock[surface][node].get_leaf().unwrap();
        assert_eq!(leaf.active, tab);
        harness.get_by_label("CLOUDS");

        leave(&mut harness);
        assert!(found(&harness, Panel::FineAlign).is_none());
        assert!(found(&harness, Panel::Inspector).is_some());

        // Moved to the Classes leaf, it comes back there.
        fine(&mut harness);
        let dock = &mut harness.state_mut().dock;
        let tab = dock.find_tab(&Panel::FineAlign).unwrap();
        dock.remove_tab(tab);
        let (classes, _) = dock.find_main_surface_tab(&Panel::Classes).unwrap();
        dock.main_surface_mut()[classes].append_tab(Panel::FineAlign);
        harness.run();
        leave(&mut harness);
        fine(&mut harness);
        let (surface, node, _) = found(&harness, Panel::FineAlign).unwrap();
        assert_eq!((surface, node), (SurfaceIndex::main(), classes));
    }

    #[test]
    fn loaded_floating_charts_waits_for_the_next_open() {
        let mut harness = clouds_harness();
        let at = egui::Rect::from_min_size(egui::pos2(120.0, 140.0), egui::vec2(500.0, 380.0));
        let mut layout = crate::layout::Layout::default();
        layout.dock.add_window(vec![Panel::Charts]);
        layout.dock = crate::layout::with_window_rects(&layout.dock, |surface| {
            (surface.0 == 1).then_some(at)
        });
        harness.state_mut().apply_layout(layout);
        harness.run();
        assert!(found(&harness, Panel::Charts).is_none());
        assert_eq!(harness.state().dock.surfaces_count(), 1);
        assert_eq!(
            harness.state().last_place.get(&Panel::Charts),
            Some(&Place::Floating(at, false))
        );

        // The next open lands there.
        harness
            .state_mut()
            .insert_panel(Panel::Charts, egui::Rect::EVERYTHING);
        let (surface, ..) = found(&harness, Panel::Charts).expect("Charts reopened");
        harness.run();
        let shown = super::window_rect(&harness.ctx, surface).expect("a window");
        assert!(
            (shown.min - at.min).length() < 3.0,
            "{shown:?} not at {at:?}"
        );
    }

    /// The open Window menu's check row of `panel`.
    fn menu_row(harness: &AppHarness, panel: Panel) -> egui_kittest::Node<'_> {
        harness
            .get_all_by_role(egui::accesskit::Role::CheckBox)
            .find(|node| {
                node.accesskit_node()
                    .label()
                    .is_some_and(|label| label.ends_with(panel.name()))
            })
            .expect("a Window menu row")
    }

    fn ticked(harness: &AppHarness, panel: Panel) -> bool {
        let toggled = menu_row(harness, panel).accesskit_node().toggled();
        toggled == Some(egui::accesskit::Toggled::True)
    }

    #[test]
    fn toggle_panel_closes_and_reopens_history() {
        let mut harness = super::super::tests::app_harness();
        // A row click closes the menu, so each step opens it again.
        let open_menu = |harness: &mut AppHarness| {
            harness.get_by_label("Window").click();
            harness.run();
        };
        open_menu(&mut harness);
        assert!(ticked(&harness, Panel::History));

        menu_row(&harness, Panel::History).click();
        harness.run();
        assert!(found(&harness, Panel::History).is_none());
        open_menu(&mut harness);
        assert!(!ticked(&harness, Panel::History));

        menu_row(&harness, Panel::History).click();
        harness.run();
        let (surface, _, _) = found(&harness, Panel::History).expect("History again");
        assert!(!surface.is_main());
        let dock = harness.state().dock_rect;
        let rect = super::window_rect(&harness.ctx, surface).expect("a window");
        assert!(
            rect.max.x <= dock.left() - 7.0,
            "{rect:?} overlaps {dock:?}"
        );
        assert!((rect.min.y - dock.top() - 40.0).abs() < 1.0, "{rect:?}");
        open_menu(&mut harness);
        assert!(ticked(&harness, Panel::History));
    }

    #[test]
    fn contextual_panels_cannot_close() {
        let mut harness = super::super::tests::app_harness();
        let viewer = PanelViewer {
            app: harness.state_mut(),
            active: Vec::new(),
        };
        for panel in [Panel::FineAlign, Panel::Look, Panel::Views] {
            assert!(!viewer.is_closeable(&panel));
            assert!(!Panel::MENU.contains(&panel));
        }
        for panel in Panel::MENU {
            assert!(viewer.is_closeable(&panel));
        }
    }

    #[test]
    fn leaving_icon_mode_restores_the_dock_width() {
        let mut harness = super::super::tests::app_harness();
        harness.state_mut().startup_error = None;
        harness.run();
        let before = harness.state().dock_width;
        assert!((before - theme::DOCK_WIDTH).abs() < 1.0, "{before}");
        command(&mut harness, Command::TogglePanelIcons);
        harness.run();
        assert!((harness.state().dock_width - before).abs() < 0.5);
        command(&mut harness, Command::TogglePanelIcons);
        harness.run();
        let state = harness.state();
        assert!(
            (state.dock_width - before).abs() < 0.5,
            "{}",
            state.dock_width
        );
        // The panel's outer edge includes its margin, so compare with a margin's slack.
        assert!((state.dock_rect.width() - before).abs() < 20.0);
    }

    #[test]
    fn the_strip_expand_button_restores_the_dock_width() {
        let mut harness = super::super::tests::app_harness();
        harness.state_mut().startup_error = None;
        harness.run();
        let before = harness.state().dock_width;
        command(&mut harness, Command::TogglePanelIcons);
        harness.get_by_label("Expand panels").click();
        harness.run();
        let width = harness.state().dock_width;
        assert!((width - before).abs() < 0.5, "{width} not {before}");
    }

    #[test]
    fn icon_strip_lists_docked_panels() {
        let mut harness = super::super::tests::app_harness();
        harness.state_mut().startup_error = None;
        command(&mut harness, Command::TogglePanelIcons);
        let strip = harness.state().dock_rect;
        assert!(strip.width() <= theme::DOCK_STRIP_WIDTH + 1.0);
        let in_strip = |harness: &AppHarness, name: &str| {
            harness
                .get_all_by_label(name)
                .any(|node| strip.contains(node.rect().center()))
        };
        for panel in Panel::MENU.into_iter().take(5) {
            assert!(
                in_strip(&harness, panel.name()),
                "no {} button",
                panel.name()
            );
        }
        harness.get_by_label("Expand panels");

        // A floating History window leaves the strip and stays on screen.
        command(&mut harness, Command::TogglePanel(Panel::History));
        command(&mut harness, Command::TogglePanel(Panel::History));
        assert!(!in_strip(&harness, "History"));
        let floating = |harness: &AppHarness| {
            harness
                .get_all_by_label("History")
                .any(|node| node.rect().right() < strip.left())
        };
        assert!(floating(&harness));

        let content = "Open a cloud to view its properties";
        assert!(harness.query_by_label(content).is_none());
        harness
            .get_all_by_label("Inspector")
            .find(|node| strip.contains(node.rect().center()))
            .unwrap()
            .click();
        harness.run();
        harness.get_by_label(content);
        harness.get_by_label("INSPECTOR");
        assert!(floating(&harness));

        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(harness.query_by_label(content).is_none());
        assert!(floating(&harness));
    }

    #[test]
    fn strip_popover_keeps_its_context_menus() {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        command(&mut harness, Command::TogglePanelIcons);
        let strip = harness.state().dock_rect;
        harness
            .get_all_by_label("Scene")
            .find(|node| strip.contains(node.rect().center()))
            .unwrap()
            .click();
        harness.run();
        harness.get_by_label("cloud 1").click_secondary();
        harness.run();
        harness.get_by_label_contains("Rename").click();
        harness.run();
        harness.event(egui::Event::Text(" north".into()));
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state().scene.clouds[0].name, "cloud 1 north");
        harness.get_by_label("cloud 1 north");
        // Clicking outside still closes it.
        let pos = strip.center() - egui::vec2(400.0, 0.0);
        harness.event(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        harness.run();
        assert!(harness.query_by_label("cloud 1 north").is_none());
    }
}
