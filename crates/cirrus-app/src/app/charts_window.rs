//! The Registration charts window and the plots it draws: a report `Chart`
//! with `egui_plot`.

use eframe::egui;
use egui_phosphor::regular as icons;
use egui_plot::{Corner, Legend, Line, LineStyle, Plot, Points, Polygon, VLine};

use super::dialogs::dialog_title;
use super::CirrusApp;
use crate::registration;
use crate::report::{Chart, Kind, MARKER_COLOUR, SERIES_COLOURS};
use crate::theme;

/// The window's inner width and its plot's height, points.
const WIDTH: f32 = 560.0;
const HEIGHT: f32 = 300.0;

impl CirrusApp {
    /// One tab per chart of the session's current setup and refinement.
    /// Closes with the session, or when its pairs stop solving.
    pub(super) fn charts_window(&mut self, ctx: &egui::Context) {
        let Some(selected) = self.charts.clone() else {
            return;
        };
        let session = self.register.as_ref();
        let Some(setup) = session.and_then(|s| s.setup(&self.scene).ok()) else {
            self.charts = None;
            return;
        };
        let charts = registration::charts(&setup, session.and_then(|s| s.refined(&self.scene)));
        // Fine align without anchors or a current refinement has no chart.
        let Some(shown) = charts
            .iter()
            .find(|chart| chart.title == selected)
            .or(charts.first())
        else {
            self.charts = None;
            return;
        };
        // Esc closes the window unless it only ends a text edit or a popup.
        let mut close = !self.modal_open()
            && !ctx.wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|input| input.key_pressed(egui::Key::Escape));
        // Opening, or a new run, leaves the tab empty: the plots start afresh.
        let fresh = selected.is_empty();
        let mut picked = None;
        egui::Window::new("Registration charts")
            .id(egui::Id::new("charts_window"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                dialog_title(ui, icons::CHART_LINE, "Registration charts");
                ui.horizontal(|ui| {
                    for chart in &charts {
                        let on = chart.title == shown.title;
                        if ui.selectable_label(on, &chart.title).clicked() {
                            picked = Some(chart.title.clone());
                        }
                    }
                });
                plot_chart(
                    ui,
                    &format!("chart_{}", shown.title),
                    shown,
                    HEIGHT,
                    true,
                    fresh,
                );
                ui.add_space(theme::DIALOG_PADDING.into());
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close |= ui.button("Close").clicked();
                    });
                });
            });
        if close {
            self.charts = None;
        } else if picked.is_some() {
            self.charts = picked;
        } else if fresh {
            self.charts = Some(shown.title.clone());
        }
    }
}

/// `chart` as a plot that starts at, and double click returns to, `Chart::axes`.
/// Not `interactive` it keeps those bounds and ignores the pointer. `reset`
/// forgets any zoom and pan the plot remembers.
pub(super) fn plot_chart(
    ui: &mut egui::Ui,
    id: &str,
    chart: &Chart,
    height: f32,
    interactive: bool,
    reset: bool,
) {
    let (x, y) = chart.axes();
    // `default_x_bounds` would undo every drag and zoom (egui_plot 0.34.1), so the
    // axes are the bounds to fit; the default margin keeps edge items whole.
    // The small fixed plot has its data at the right, so its legend goes left.
    let corner = if interactive {
        Corner::RightTop
    } else {
        Corner::LeftTop
    };
    let mut plot = Plot::new(id)
        .height(height)
        .x_axis_label(chart.x_label.as_str())
        .y_axis_label(chart.y_label.as_str())
        .legend(Legend::default().position(corner))
        .include_x(x.min)
        .include_x(x.max)
        .include_y(y.min)
        .include_y(y.max);
    if reset {
        plot = plot.reset();
    }
    if !interactive {
        plot = plot
            .allow_zoom(false)
            .allow_drag(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .allow_axis_zoom_drag(false);
    }
    plot.show(ui, |plot_ui| {
        if let Some((name, [low, high])) = &chart.band {
            let colour = theme::rgb(SERIES_COLOURS[0]);
            let corners = vec![[x.min, *low], [x.max, *low], [x.max, *high], [x.min, *high]];
            plot_ui.polygon(
                Polygon::new(name, corners)
                    .stroke(egui::Stroke::new(0.0_f32, colour))
                    .fill_color(colour.gamma_multiply(0.15)),
            );
        }
        if let Some((name, at)) = &chart.markers {
            for &at in at {
                plot_ui.vline(
                    VLine::new(name, at)
                        .color(theme::rgb(MARKER_COLOUR))
                        .style(LineStyle::Dashed { length: 2.0 }),
                );
            }
        }
        for (i, series) in chart.series.iter().enumerate() {
            let colour = theme::rgb(SERIES_COLOURS[i % 3]);
            if series.dots() {
                let points = Points::new(&series.name, series.points.clone());
                plot_ui.points(points.color(colour).radius(3.0_f32));
                continue;
            }
            let line = Line::new(&series.name, series.path())
                .color(colour)
                .width(1.5_f32);
            plot_ui.line(match series.kind {
                Kind::Dashed => line.style(LineStyle::Dashed { length: 6.0 }),
                _ => line,
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui_kittest::Harness;
    use egui_plot::{PlotBounds, PlotMemory};

    use super::*;
    use crate::test_support::registration_record;

    /// Drags the plot, zooms it and double clicks it; returns its bounds at
    /// the start and after each step.
    fn bounds_after_pointer(interactive: bool) -> (Chart, [PlotBounds; 4]) {
        let log = registration_record(true).refinement.unwrap().log;
        let chart = registration::convergence(&log);
        let shown = chart.clone();
        let seen = Rc::new(Cell::new(None));
        let sink = Rc::clone(&seen);
        let mut harness = Harness::builder()
            .with_size(egui::vec2(600.0, 400.0))
            .build_ui(move |ui| {
                plot_chart(ui, "p", &shown, 300.0, interactive, false);
                let id = ui.make_persistent_id(egui::Id::new("p"));
                sink.set(PlotMemory::load(ui.ctx(), id).map(|memory| *memory.bounds()));
            });
        let frame = |harness: &mut Harness<'_>, events: Vec<egui::Event>| {
            harness.input_mut().events.extend(events);
            harness.step();
        };
        let settled = |harness: &mut Harness<'_>| {
            harness.run();
            seen.get().unwrap()
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (from, to) = (egui::pos2(300.0, 150.0), egui::pos2(360.0, 150.0));
        frame(&mut harness, vec![egui::Event::PointerMoved(from)]);
        let first = settled(&mut harness);

        frame(&mut harness, vec![button(from, true)]);
        frame(&mut harness, vec![egui::Event::PointerMoved(to)]);
        frame(&mut harness, vec![button(to, false)]);
        let dragged = settled(&mut harness);

        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 100.0),
            modifiers: egui::Modifiers::CTRL,
        };
        frame(&mut harness, vec![wheel]);
        let zoomed = settled(&mut harness);

        // A frame is a quarter of a second; a double click needs two within 0.3.
        for _ in 0..2 {
            frame(&mut harness, vec![button(to, true), button(to, false)]);
        }
        let reset = settled(&mut harness);
        (chart, [first, dragged, zoomed, reset])
    }

    /// `Chart::axes` plus egui_plot's default 5 % margin on each side.
    fn assert_start_view(chart: &Chart, bounds: PlotBounds) {
        let (x, y) = chart.axes();
        let pad = |a: &crate::report::Axis| (a.max - a.min) * 0.05;
        let want = [
            [x.min - pad(&x), y.min - pad(&y)],
            [x.max + pad(&x), y.max + pad(&y)],
        ];
        for (got, want) in [bounds.min(), bounds.max()].iter().zip(want) {
            assert!((got[0] - want[0]).abs() < 1e-4 && (got[1] - want[1]).abs() < 1e-4);
        }
    }

    #[test]
    fn plots_start_at_the_axes_and_double_click_goes_back() {
        let (chart, [first, dragged, zoomed, reset]) = bounds_after_pointer(true);
        for bounds in [first, reset] {
            assert_start_view(&chart, bounds);
        }
        assert_ne!(dragged, first);
        assert_ne!(zoomed, dragged);
    }

    #[test]
    fn a_fixed_plot_ignores_the_pointer() {
        let (chart, bounds) = bounds_after_pointer(false);
        for bounds in bounds {
            assert_start_view(&chart, bounds);
        }
    }
}
