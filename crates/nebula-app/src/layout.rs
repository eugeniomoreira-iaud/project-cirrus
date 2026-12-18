//! The per-user layout file: which panels are open and where, the icon strip,
//! the dock width and the shown member of each rail group.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

use eframe::egui;
use egui_dock::{DockState, SurfaceIndex};
use serde_json::{json, Value};

use crate::app::dock::{default_dock, remove_tab, translate};
use crate::app::Panel;
use crate::commands::{group_of, member_by_id, member_id, Command, RailGroup, RAIL_GROUPS};
use crate::theme;

pub struct Layout {
    pub dock: DockState<Panel>,
    pub icons: bool,
    pub dock_width: f32,
    /// Groups not listed show their first member.
    pub shown: HashMap<RailGroup, Command>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            dock: default_dock(),
            icons: false,
            dock_width: theme::DOCK_WIDTH,
            shown: HashMap::new(),
        }
    }
}

/// `layout.json` in the per-user data folder, beside the debug-mode marker.
pub fn path() -> io::Result<PathBuf> {
    Ok(crate::dev_log::data_dir()?.join("layout.json"))
}

/// The layout in `text`, and why part of it was reset. A part that fails
/// falls back alone; the reason is the first failure's.
pub fn parse(text: &str) -> (Layout, Option<String>) {
    let mut layout = Layout::default();
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(error) => return (layout, Some(error.to_string())),
    };
    let version = value.get("version");
    if version.and_then(Value::as_u64) != Some(1) {
        let shown = version.map_or("missing".to_owned(), Value::to_string);
        return (layout, Some(format!("unknown version {shown}")));
    }
    let mut reason = None;
    match serde_json::from_value::<DockState<Panel>>(value["dock"].clone()) {
        Ok(mut dock) => {
            translate(&mut dock);
            layout.dock = dock;
        }
        Err(error) => reason = Some(error.to_string()),
    }
    layout.icons = value["icons"].as_bool().unwrap_or(false);
    if let Some(width) = value["dock_width"].as_f64().filter(|w| w.is_finite()) {
        layout.dock_width = (width as f32).clamp(theme::INSPECTOR_WIDTH, theme::PANEL_MAX);
    }
    for (group, member) in value["shown"].as_object().into_iter().flatten() {
        let Some(group) = RAIL_GROUPS
            .iter()
            .map(|(g, _)| *g)
            .find(|g| g.id() == group)
        else {
            continue;
        };
        let id = member.as_str().unwrap_or_default();
        match member_by_id(id).filter(|command| group_of(*command) == Some(group)) {
            Some(command) => {
                layout.shown.insert(group, command);
            }
            None => {
                reason.get_or_insert(format!("unknown tool {id}"));
            }
        }
    }
    (layout, reason)
}

/// egui_dock keeps `Rect::NOTHING` in every node until it is drawn, and JSON
/// turns its infinities into null, which will not read back. Nodes are laid
/// out again before they are used, so any finite value will do.
fn finite_rects(value: &mut Value) {
    match value {
        Value::Object(map) if map.get("x") == Some(&Value::Null) => {
            map.insert("x".to_owned(), json!(0.0));
            map.insert("y".to_owned(), json!(0.0));
        }
        Value::Object(map) => map.values_mut().for_each(finite_rects),
        Value::Array(items) => items.iter_mut().for_each(finite_rects),
        _ => {}
    }
}

/// The file's text. Contextual panels, and the windows they leave empty, are
/// not saved.
pub fn to_json(layout: &Layout) -> String {
    let mut dock = layout.dock.clone();
    for panel in [
        Panel::Pairs,
        Panel::FineAlign,
        Panel::ControlPoints,
        Panel::Look,
        Panel::Views,
    ] {
        while let Some(found) = dock.find_tab(&panel) {
            remove_tab(&mut dock, found);
        }
    }
    let shown: HashMap<&str, &str> = layout
        .shown
        .iter()
        .filter_map(|(group, command)| Some((group.id(), member_id(*command)?)))
        .collect();
    let mut dock = serde_json::to_value(&dock).expect("a dock is plain data");
    finite_rects(&mut dock);
    let value = json!({
        "version": 1,
        "dock": dock,
        "icons": layout.icons,
        "dock_width": layout.dock_width,
        "shown": shown,
    });
    serde_json::to_string_pretty(&value).expect("a layout is plain data")
}

/// `dock` with each floating window's rectangle set to `rect_of`'s answer.
/// egui_dock never records a window's rectangle while it runs, so the caller
/// supplies what the user sees; the field can only be set through serde.
pub fn with_window_rects(
    dock: &DockState<Panel>,
    rect_of: impl Fn(SurfaceIndex) -> Option<egui::Rect>,
) -> DockState<Panel> {
    let mut value = serde_json::to_value(dock).expect("a dock is plain data");
    for (index, surface) in value["surfaces"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let state = surface
            .get_mut("Window")
            .and_then(|window| window.get_mut(1));
        if let (Some(state), Some(rect)) = (state, rect_of(SurfaceIndex(index))) {
            state["screen_rect"] = serde_json::to_value(rect).expect("a rect is plain data");
        }
    }
    finite_rects(&mut value);
    serde_json::from_value(value).unwrap_or_else(|_| dock.clone())
}

/// Whether the floating window `surface` is minimised; egui_dock exposes it
/// only through serde.
pub fn is_minimized(dock: &DockState<Panel>, surface: SurfaceIndex) -> bool {
    serde_json::to_value(dock)
        .is_ok_and(|value| value["surfaces"][surface.0]["Window"][1]["minimized"] == json!(true))
}

/// Minimises the floating window `surface`.
pub fn minimize(dock: &mut DockState<Panel>, surface: SurfaceIndex) {
    let mut value = serde_json::to_value(&*dock).expect("a dock is plain data");
    value["surfaces"][surface.0]["Window"][1]["minimized"] = json!(true);
    finite_rects(&mut value);
    if let Ok(minimised) = serde_json::from_value(value) {
        *dock = minimised;
    }
}

/// Moves every floating window inside `bounds`, shrinking it when it is larger.
pub fn clamp_windows(dock: &mut DockState<Panel>, bounds: egui::Rect) {
    for index in 1..dock.surfaces_count() {
        let Some(window) = dock.get_window_state_mut(SurfaceIndex(index)) else {
            continue;
        };
        let rect = window.rect();
        if !(rect.min.is_finite() && rect.max.is_finite()) {
            continue;
        }
        let size = rect.size().min(bounds.size());
        let min = rect.min.clamp(bounds.min, bounds.max - size);
        window.set_position(min).set_size(size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, right: f32, bottom: f32) -> egui::Rect {
        egui::Rect::from_min_max(egui::pos2(x, y), egui::pos2(right, bottom))
    }

    fn tabs(dock: &DockState<Panel>) -> Vec<Panel> {
        dock.iter_all_tabs().map(|(_, tab)| *tab).collect()
    }

    /// The layout with Charts in a window at `at`.
    fn with_charts_window(at: egui::Rect) -> Layout {
        let mut layout = Layout::default();
        layout.dock.add_window(vec![Panel::Charts]);
        layout.dock = with_window_rects(&layout.dock, |surface| (surface.0 == 1).then_some(at));
        layout
    }

    fn window_json(dock: &DockState<Panel>) -> Value {
        serde_json::to_value(dock).unwrap()["surfaces"][1]["Window"][1].clone()
    }

    #[test]
    fn default_round_trips() {
        let layout = Layout {
            icons: true,
            dock_width: 400.0,
            ..Layout::default()
        };
        let (back, reason) = parse(&to_json(&layout));
        assert_eq!(reason, None);
        assert_eq!(tabs(&back.dock), tabs(&Layout::default().dock));
        assert!(back.icons);
        assert_eq!(back.dock_width, 400.0);
        assert!(back.shown.is_empty());
        assert_eq!(
            back.dock.translations.tab_context_menu.eject_button,
            "Float"
        );
    }

    #[test]
    fn floating_collapsed_charts_round_trips() {
        let mut layout = with_charts_window(rect(100.0, 100.0, 660.0, 520.0));
        // Minimising is private to egui_dock, so set it as the file does.
        let mut value = serde_json::to_value(&layout.dock).unwrap();
        value["surfaces"][1]["Window"][1]["minimized"] = json!(true);
        layout.dock = serde_json::from_value(value).unwrap();

        let (mut back, reason) = parse(&to_json(&layout));
        assert_eq!(reason, None);
        let (surface, ..) = back.dock.find_tab(&Panel::Charts).expect("Charts");
        assert!(!surface.is_main());
        let window = back.dock.get_window_state(surface).unwrap();
        assert_eq!(window.rect(), rect(100.0, 100.0, 660.0, 520.0));
        assert_eq!(window_json(&back.dock)["minimized"], json!(true));
    }

    #[test]
    fn minimize_sets_the_flag() {
        let mut dock = with_charts_window(rect(100.0, 100.0, 660.0, 520.0)).dock;
        assert!(!is_minimized(&dock, SurfaceIndex(1)));
        minimize(&mut dock, SurfaceIndex(1));
        assert!(is_minimized(&dock, SurfaceIndex(1)));
    }

    #[test]
    fn contextual_panels_are_stripped() {
        let mut layout = Layout::default();
        layout.dock.add_window(vec![Panel::Pairs]);
        let (surface, node, _) = layout.dock.find_tab(&Panel::Inspector).unwrap();
        layout.dock[surface][node].append_tab(Panel::FineAlign);

        let (back, reason) = parse(&to_json(&layout));
        assert_eq!(reason, None);
        assert_eq!(tabs(&back.dock), tabs(&Layout::default().dock));
        assert_eq!(back.dock.surfaces_count(), 1);
    }

    #[test]
    fn bad_parts_fall_back_alone() {
        let default_tabs = tabs(&Layout::default().dock);
        let good: Value = serde_json::from_str(&to_json(&Layout::default())).unwrap();
        let good = &good["dock"];

        let (layout, reason) = parse(r#"{"version": 2}"#);
        assert_eq!(reason.as_deref(), Some("unknown version 2"));
        assert_eq!(tabs(&layout.dock), default_tabs);

        let (layout, reason) = parse("{ nope");
        assert!(reason.is_some_and(|reason| reason.contains("key must be a string")));
        assert_eq!(tabs(&layout.dock), default_tabs);

        let bad = good.to_string().replace("\"scene\"", "\"bogus\"");
        let text = format!(
            r#"{{"version": 1, "dock": {bad}, "icons": true, "dock_width": 350.0,
                "shown": {{"select": "plane"}}}}"#
        );
        let (layout, reason) = parse(&text);
        assert!(reason.is_some_and(|reason| reason.contains("bogus")));
        assert_eq!(tabs(&layout.dock), default_tabs);
        assert!(layout.icons);
        assert_eq!(layout.dock_width, 350.0);
        assert_eq!(
            layout.shown[&RailGroup::Select],
            Command::Tool(crate::app::Tool::Plane)
        );

        let text = format!(
            r#"{{"version": 1, "dock": {good},
                "shown": {{"select": "plane", "measure": "perimeter"}}}}"#
        );
        let (layout, reason) = parse(&text);
        assert_eq!(reason.as_deref(), Some("unknown tool perimeter"));
        assert_eq!(
            layout.shown[&RailGroup::Select],
            Command::Tool(crate::app::Tool::Plane)
        );
        assert!(!layout.shown.contains_key(&RailGroup::Measure));
        assert_eq!(
            member_by_id("area"),
            Some(Command::MeasureMode(crate::measurements::MeasureKind::Area))
        );
        assert_eq!(tabs(&layout.dock), default_tabs);
    }

    #[test]
    fn off_screen_windows_are_clamped() {
        let bounds = rect(0.0, 76.0, 1600.0, 976.0);
        let mut layout = with_charts_window(rect(3000.0, 2000.0, 3560.0, 2420.0));
        clamp_windows(&mut layout.dock, bounds);
        let window = window_json(&layout.dock);
        let pos = &window["next_position"];
        let size = &window["next_size"];
        let min = egui::pos2(
            pos["x"].as_f64().unwrap() as f32,
            pos["y"].as_f64().unwrap() as f32,
        );
        let size = egui::vec2(
            size["x"].as_f64().unwrap() as f32,
            size["y"].as_f64().unwrap() as f32,
        );
        assert_eq!(size, egui::vec2(560.0, 420.0));
        assert!(bounds.contains_rect(egui::Rect::from_min_size(min, size)));
    }
}
