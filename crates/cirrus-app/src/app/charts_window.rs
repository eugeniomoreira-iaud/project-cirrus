//! The Registration Charts panel and the plots it draws: a report `Chart`
//! with `egui_plot`.

use eframe::egui;
use egui_plot::{Corner, Legend, Line, LineStyle, Plot, Points, Polygon, VLine};

use super::results_panel::ResultRow;
use super::CirrusApp;
use crate::report::{Block, Chart, Kind, MARKER_COLOUR, SERIES_COLOURS};
use crate::{registration, section_job, theme};

/// The floating panel's default size, and its plot's height, points.
pub(super) const SIZE: egui::Vec2 = egui::vec2(560.0, 420.0);
const HEIGHT: f32 = 300.0;

impl CirrusApp {
    /// The charts of the Fine align session's current setup and refinement;
    /// `None` when there is nothing to chart.
    pub(super) fn session_charts(&self) -> Option<Vec<Chart>> {
        let session = self.register.as_ref()?;
        let setup = session.setup(&self.scene).ok()?;
        let charts = registration::charts(&setup, session.refined(&self.scene));
        (!charts.is_empty()).then_some(charts)
    }

    /// The live session's charts, else those of the last selected Results row.
    pub(super) fn shown_charts(&self) -> Option<Vec<Chart>> {
        if let Some(charts) = self.session_charts() {
            return Some(charts);
        }
        let charts: Vec<Chart> = match self.results_selected.last()? {
            ResultRow::Registration(id) => {
                let record = self.scene.registrations.iter().find(|r| r.id == *id)?;
                registration::report(record)
                    .blocks
                    .into_iter()
                    .filter_map(|block| match block {
                        Block::Chart(chart) => Some(chart),
                        _ => None,
                    })
                    .collect()
            }
            ResultRow::Section(id) => {
                section_job::section_charts(self.scene.sections.iter().find(|s| s.id == *id)?)
            }
            ResultRow::Analysis(id) => {
                let run = self.scene.analysis.runs.iter().find(|r| r.id == *id)?;
                crate::c2c_job::charts(run).or_else(|| crate::flatness_job::charts(run))?
            }
            ResultRow::Georeference => crate::georef::charts(self.scene.georeference.as_ref()?),
            ResultRow::Plane(..) => return None,
            ResultRow::Ground => vec![self.scene.ground.as_ref()?.chart()],
        };
        (!charts.is_empty()).then_some(charts)
    }

    /// One tab per chart; `sync_panels` closes the panel when nothing is left to chart.
    pub(super) fn charts_panel(&mut self, ui: &mut egui::Ui) {
        let Some(selected) = self.charts.clone() else {
            return;
        };
        let Some(charts) = self.shown_charts() else {
            ui.label(
                egui::RichText::new(
                    "Charts appear here while Align by pairs or Fine align has a result, or for a Results row.",
                )
                .color(theme::INK_3),
            );
            return;
        };
        let shown = charts
            .iter()
            .find(|chart| chart.title == selected)
            .unwrap_or(&charts[0]);
        // Opening, or a new run, leaves the tab empty: the plots start afresh.
        let fresh = selected.is_empty();
        let mut picked = None;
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
        if picked.is_some() {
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
