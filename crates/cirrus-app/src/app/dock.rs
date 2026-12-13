//! The right-hand dock: panels as `egui_dock` tabs.

use eframe::egui;
use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
use egui_phosphor::regular as icons;
use serde::{Deserialize, Serialize};

use super::panels::icon_button;
use super::{CirrusApp, Tool};
use crate::commands::Command;
use crate::theme;

/// A dock tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Panel {
    Scene,
    Classes,
    Measures,
    Inspector,
    History,
}

impl Panel {
    pub fn name(self) -> &'static str {
        match self {
            Panel::Scene => "Scene",
            Panel::Classes => "Classes",
            Panel::Measures => "Measures",
            Panel::Inspector => "Inspector",
            Panel::History => "History",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Panel::Scene => icons::STACK,
            Panel::Classes => icons::SWATCHES,
            Panel::Measures => icons::CLIPBOARD_TEXT,
            Panel::Inspector => icons::SLIDERS_HORIZONTAL,
            Panel::History => icons::CLOCK_COUNTER_CLOCKWISE,
        }
    }

    pub fn closable(self) -> bool {
        true
    }
}

/// Scene on top, Classes | Measures in the middle, Inspector | History below.
pub(crate) fn default_dock() -> DockState<Panel> {
    let mut dock = DockState::new(vec![Panel::Scene]);
    let surface = dock.main_surface_mut();
    let [_, rest] = surface.split_below(
        NodeIndex::root(),
        0.30,
        vec![Panel::Classes, Panel::Measures],
    );
    surface.split_below(
        rest,
        0.25_f32 / 0.70,
        vec![Panel::Inspector, Panel::History],
    );
    let menu = &mut dock.translations.tab_context_menu;
    menu.eject_button = "Float".to_owned();
    menu.close_button = "Close".to_owned();
    dock
}

struct PanelViewer<'a> {
    app: &'a mut CirrusApp,
    /// The active tab of every leaf, for the underline.
    active: Vec<Panel>,
}

impl TabViewer for PanelViewer<'_> {
    type Tab = Panel;

    fn title(&mut self, tab: &mut Panel) -> egui::WidgetText {
        let count = self.app.scene.measurements.len();
        match tab {
            Panel::Measures if count > 0 => format!("Measures {count}").into(),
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

impl CirrusApp {
    pub(super) fn panel_ui(&mut self, ui: &mut egui::Ui, panel: Panel) {
        match panel {
            Panel::Scene => {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let state = self.command_state(Command::OpenCloud);
                        let hint = match state {
                            Ok(()) => "Add clouds  Ctrl O",
                            Err(reason) => reason,
                        };
                        if icon_button(ui, state.is_ok(), icons::PLUS, hint).clicked() {
                            self.run_command(&ui.ctx().clone(), Command::OpenCloud);
                        }
                    });
                });
                self.scene_panel(ui);
            }
            Panel::Classes => self.class_tree(ui),
            Panel::Measures => self.measurements_section(ui),
            // ponytail: Fine align replaces the Inspector until Task 3 gives it a tab.
            Panel::Inspector if self.tool == Tool::Register => self.register_panel(ui),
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
        }
    }

    /// Shows the dock inside `ui`; floating windows stay within `bounds`.
    pub(super) fn dock_panel(&mut self, ui: &mut egui::Ui, bounds: egui::Rect) {
        let mut dock = std::mem::replace(&mut self.dock, DockState::new(Vec::new()));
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
        self.dock = dock;
        self.dock_rect = ui.min_rect();
    }

    /// Applies panel changes requested while the dock was drawn.
    pub(super) fn sync_panels(&mut self) {
        if let Some(panel) = self.panel_focus.take() {
            if let Some(found) = self.dock.find_tab(&panel) {
                self.dock.set_active_tab(found);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::two_cloud_scene;
    use egui_dock::Node;
    use egui_kittest::kittest::Queryable;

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
                &[Panel::Classes, Panel::Measures],
                &[Panel::Inspector, Panel::History],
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
        assert_eq!(harness.state().dock.iter_all_tabs().count(), 5);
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

    fn middle_tab(harness: &egui_kittest::Harness<'static, CirrusApp>) -> Panel {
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
}
