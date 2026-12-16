//! The two registration tools: Align by pairs' floating dialog, Fine align's
//! panel and step bar, their Show control and frame-loop glue.

use std::sync::Arc;
use std::time::Instant;

use cirrus_core::register::{Params, Which};
use cirrus_core::NodeData;
use cirrus_render::{PickHit, ScalarOverlay};
use eframe::egui;
use egui_phosphor::regular as icons;
use glam::DVec3;

use super::charts_window::plot_chart;
use super::panels::{icon_button, view_bar_style};
use super::{CirrusApp, DialogKind, JobStatus, Tool, REGISTER_JOB};
use crate::register_tool::{self, copy_view, pick_sigma, world, Kind, Session, Show, Step};
use crate::registration::{convergence, mm, utc_date, DRAFT};
use crate::scene::{fitted, ppm_text};
use crate::theme;

/// Diameter of a step bar number.
const STEP_DISC: f32 = 16.0;
/// The residual legend's ramp bar and the colour slices it is drawn in.
const LEGEND_BAR: egui::Vec2 = egui::vec2(160.0, 10.0);
const LEGEND_SLICES: usize = 32;

/// The legend's ramp bar, low to high.
pub(super) fn ramp_bar(ui: &mut egui::Ui) {
    let (bar, _) = ui.allocate_exact_size(LEGEND_BAR, egui::Sense::hover());
    let width = bar.width() / LEGEND_SLICES as f32;
    for slice in 0..LEGEND_SLICES {
        let t = (slice as f32 + 0.5) / LEGEND_SLICES as f32 * 2.0 - 1.0;
        let left = bar.left() + width * slice as f32;
        let rect = egui::Rect::from_x_y_ranges(left..=left + width, bar.y_range());
        ui.painter().rect_filled(rect, 0.0, theme::ramp_colour(t));
    }
}
/// Room kept below the rows for the options, RMSE and action buttons, so Apply
/// stays in view in a short panel.
const PAIRS_FOOTER: f32 = 150.0;

impl CirrusApp {
    /// Starts a Fine align session unless one is kept.
    pub(super) fn start_register(&mut self) {
        if self.register.is_none() {
            self.register = Session::new(&self.scene, Kind::Fine);
        }
        self.select_session_cloud();
    }

    /// Starts an Align by pairs session unless one is kept.
    pub(super) fn start_align(&mut self) {
        if self.align.is_none() {
            self.align = Session::new(&self.scene, Kind::Pairs);
        }
        self.select_session_cloud();
    }

    /// The active tool's session.
    pub(super) fn session(&self) -> Option<&Session> {
        match self.tool {
            Tool::AlignPairs => self.align.as_ref(),
            Tool::Register => self.register.as_ref(),
            _ => None,
        }
    }

    pub(super) fn session_mut(&mut self) -> Option<&mut Session> {
        Self::active(self.tool, &mut self.align, &mut self.register)
    }

    /// `tool`'s session, borrowed apart from the rest of the app.
    fn active<'a>(
        tool: Tool,
        align: &'a mut Option<Session>,
        register: &'a mut Option<Session>,
    ) -> Option<&'a mut Session> {
        match tool {
            Tool::AlignPairs => align.as_mut(),
            Tool::Register => register.as_mut(),
            _ => None,
        }
    }

    /// Selects the cloud the tool acts on: Align by pairs' moving cloud, so
    /// the Inspector shows its History on leaving; Fine align's target, so the
    /// selection tools act on it.
    fn select_session_cloud(&mut self) {
        let Some(id) = self.session().map(|s| match s.kind {
            Kind::Pairs => s.moving,
            Kind::Fine => s.target,
        }) else {
            return;
        };
        if let Some(key) = register_tool::cloud(&self.scene, id).map(|c| c.key) {
            self.scene.select_only(key);
        }
    }

    pub(super) fn register_hint(&self) -> String {
        let Some(session) = self.session() else {
            return "Open two clouds first".to_owned();
        };
        match session.step {
            Step::Clouds => "Choose the cloud to align and the cloud to align it to".to_owned(),
            Step::Pairs => match (session.selected, session.awaiting()) {
                (Some(i), _) => format!("Click the new point for pair {} on either cloud", i + 1),
                (None, Some(n)) => format!("Click the match for pair {n} · Esc cancels"),
                (None, None) => {
                    "Click a target point, then the same feature on the moving cloud".to_owned()
                }
            },
            Step::Region => {
                "Left drag draws a lasso on the target · Shift adds · Alt subtracts".to_owned()
            }
            Step::Refine if session.running() => "Refining · Cancel stops it".to_owned(),
            Step::Refine => "Run refines the current alignment on the shared part".to_owned(),
            Step::Review => "Apply moves the cloud as one undo step".to_owned(),
        }
    }

    /// The Fine align panel: the current step.
    pub(super) fn register_panel(&mut self, ui: &mut egui::Ui) {
        let Some(session) = &self.register else {
            ui.label(egui::RichText::new("Open two clouds first").color(theme::INK_3));
            return;
        };
        match session.step {
            Step::Clouds => self.clouds_step(ui),
            // Align by pairs lists its pairs in the dialog.
            Step::Pairs => {}
            Step::Region => self.region_step(ui),
            Step::Refine => self.refine_step(ui),
            Step::Review => self.review_step(ui),
        }
    }

    /// The refine options and Run, while running the progress line and Cancel, and the convergence of the rows so far.
    fn refine_step(&mut self, ui: &mut egui::Ui) {
        let Some(session) = &mut self.register else {
            return;
        };
        let running = session.running();
        ui.label(theme::label_caps("Refine"));
        let anchors = session.anchor_record(&self.scene).map(|r| r.picks.len());
        let names = [session.moving, session.target]
            .map(|id| register_tool::cloud(&self.scene, id).map_or("", |c| c.name.as_str()));
        ui.add_enabled_ui(!running, |ui| {
            match anchors {
                Some(n) => ui.checkbox(
                    &mut session.anchors,
                    format!("Hold {n} point pairs as anchors"),
                ),
                None => ui
                    .add_enabled(
                        false,
                        egui::Checkbox::new(&mut false, "Hold point pairs as anchors"),
                    )
                    .on_disabled_hover_text(format!(
                        "No point-pair alignment of {} to {}",
                        names[0], names[1]
                    )),
            };
            refine_inputs(ui, &mut session.params)
        });
        let (mut run, mut cancel) = (false, false);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                run = ui
                    .add_enabled(!running, theme::primary_button("Run"))
                    .clicked();
            });
        });
        if running {
            let line = match (&session.last_row, session.read) {
                (Some(row), _) => format!(
                    "Level {} of {} · iteration {} · threshold {} mm · RMSE {} mm · overlap {:.0} %",
                    row.level + 1,
                    session.params.levels,
                    row.iteration + 1,
                    mm(row.threshold),
                    mm(row.rmse),
                    row.overlap * 100.0
                ),
                (None, read) => {
                    let (done, total) = read.unwrap_or_default();
                    let percent = done as f64 / total.max(1) as f64 * 100.0;
                    format!("Reading points · {percent:.0} %")
                }
            };
            ui.label(theme::mono(line, theme::CHROME_TEXT));
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel = ui.button("Cancel").clicked();
                });
            });
        }
        if !session.log.is_empty() {
            let chart = convergence(&session.log);
            plot_chart(ui, "refine_convergence", &chart, 120.0, false, false);
        }

        if run {
            let ctx = ui.ctx().clone();
            match session.run(&self.scene, &self.octrees, move || ctx.request_repaint()) {
                // An open Charts panel starts again, with fresh plot bounds.
                Ok(()) => {
                    if let Some(tab) = &mut self.charts {
                        tab.clear();
                    }
                }
                Err(error) => self.edit_tool.message = Some(error),
            }
        }
        if cancel {
            self.cancel_job(REGISTER_JOB);
        }
    }

    /// Both results side by side, the guard's verdict and the warnings; Apply
    /// moves the cloud, Discard starts over.
    fn review_step(&mut self, ui: &mut egui::Ui) {
        let Some(session) = &self.register else {
            return;
        };
        let scene = &self.scene;
        let Some(moving) = register_tool::cloud(scene, session.moving) else {
            return;
        };
        let solve = match session.start(scene) {
            Ok(solve) => solve,
            Err(reason) => {
                ui.label(egui::RichText::new(reason).color(theme::WARNING));
                return;
            }
        };
        let refined = session.refined(scene);
        let rejected = refined.is_some_and(|r| r.offered == Which::Pairs);
        let ink = if rejected { theme::INK_3 } else { theme::INK };
        let base = moving.view.transform.scale;
        let millimetres = |metres| format!("{} mm", mm(metres));
        let percent = |share: f64| format!("{:.0} %", share * 100.0);

        ui.label(theme::label_caps("Result"));
        let mut rows = Vec::new();
        if let Some(r) = refined {
            let (p, q) = (&r.quality_pairs, &r.quality_refined);
            rows.push((
                format!("Score (truncated RMS, {} mm cut)", mm(r.d_eval)),
                SCORE_HOVER.to_owned(),
                millimetres(p.score),
                Some(millimetres(q.score)),
            ));
            rows.push((
                format!("RMSE (point-to-plane, {} mm threshold)", mm(r.d_final)),
                RMSE_HOVER.to_owned(),
                millimetres(p.rmse),
                Some(millimetres(q.rmse)),
            ));
            rows.push((
                format!("Overlap (moving points within {} mm)", mm(r.d_final)),
                OVERLAP_HOVER.to_owned(),
                percent(p.overlap),
                Some(percent(q.overlap)),
            ));
        }
        if !session.pairs(scene).is_empty() {
            rows.push((
                "Pair RMSE".to_owned(),
                PAIR_RMSE_HOVER.to_owned(),
                millimetres(refined.map_or(solve.rmse, |r| r.quality_pairs.pair_rmse)),
                refined.map(|r| millimetres(r.quality_refined.pair_rmse)),
            ));
        }
        rows.push((
            "Scale".to_owned(),
            format!(
                "Scale the moving cloud gets; ± is 1σ from a spatial block bootstrap ({} draws).",
                session.params.bootstrap_draws
            ),
            format!("{:.4}", base * solve.transform.scale),
            refined.map(|r| {
                let scale = format!("{:.4}", base * r.refined.scale);
                match r.sigma[6] {
                    Some(sigma) => format!("{scale} ± {:.4}", base * sigma),
                    None => scale,
                }
            }),
        ));
        // Labels take the panel's width; the values sit in two columns below.
        ui.columns(2, |columns| {
            columns[0].label(egui::RichText::new("Before").color(theme::INK_2));
            if refined.is_some() {
                let head = if rejected { theme::INK_3 } else { theme::INK_2 };
                columns[1].label(egui::RichText::new("Refined").color(head));
            }
        });
        for (label, hover, pairs, refined) in rows {
            ui.label(label).on_hover_text(hover);
            ui.columns(2, |columns| {
                columns[0].label(theme::mono(pairs, theme::CHROME_TEXT));
                if let Some(refined) = refined {
                    columns[1].label(theme::mono(refined, theme::CHROME_TEXT).color(ink));
                }
            });
        }

        let note = |ui: &mut egui::Ui, text: String| {
            ui.label(egui::RichText::new(text).color(theme::WARNING));
        };
        let refusal = refined.and_then(|r| r.refusal.as_deref().filter(|_| rejected));
        if let Some(refusal) = refusal {
            note(ui, refusal.to_owned());
        }
        if session.refinement.is_some() && refined.is_none() {
            note(
                ui,
                "Refine is out of date: the clouds, region, options or visible points changed since it ran."
                    .to_owned(),
            );
        }
        for warning in refined
            .iter()
            .flat_map(|r| &r.warnings)
            .filter(|w| Some(w.as_str()) != refusal)
        {
            note(ui, format!("! {warning}"));
        }

        let mut which = session.which(scene);
        if refined.is_some() {
            ui.horizontal(|ui| {
                ui.label("Show");
                ui.radio_value(&mut which, Which::Pairs, "Before");
                ui.add_enabled_ui(!rejected, |ui| {
                    ui.radio_value(&mut which, Which::Refined, "Refined result");
                });
            });
        }
        let mut colour = session.residual_map;
        if session.can_colour_by_residual(scene) {
            ui.checkbox(&mut colour, "Colour by residual");
        }
        let name = moving.name.clone();
        let (mut charts, mut export, mut discard, mut apply) = (false, false, false, false);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                export = ui.button("Export report…").clicked();
                let any = refined.is_some()
                    || session
                        .setup(scene)
                        .is_ok_and(|setup| !setup.pairs.is_empty());
                charts = ui
                    .add_enabled(any, egui::Button::new("Charts…"))
                    .on_disabled_hover_text("No chart without anchors or a current refinement")
                    .clicked();
            });
        });
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                apply = ui
                    .add_enabled(
                        session.which(scene) == Which::Refined,
                        theme::primary_button(&format!("Apply to {name}")),
                    )
                    .on_disabled_hover_text("Apply needs a current refined result")
                    .clicked();
                discard = ui.button("Discard").clicked();
            });
        });

        if export {
            // The report is built when the folder is picked.
            self.start_picker(ui.ctx(), DialogKind::RegistrationReport { id: DRAFT });
        }
        let session = self.register.as_mut().expect("checked above");
        if which != session.which(&self.scene) {
            session.which = which;
        }
        session.residual_map = colour;
        if charts {
            // Opens with the first tab.
            self.charts = Some(String::new());
        }
        if apply {
            match session.apply(&mut self.scene) {
                Ok(_) => {
                    self.edit_tool.message = Some(format!("Applied to {name}. Ctrl Z undoes it."))
                }
                Err(error) => {
                    self.edit_tool.message = Some(error);
                    return;
                }
            }
        }
        if apply || discard {
            self.register = Session::new(&self.scene, Kind::Fine);
            self.select_session_cloud();
        }
    }

    /// Feeds a viewport pick to the session; the status line says what it did.
    pub(super) fn register_pick(&mut self, hit: Option<PickHit>) {
        let Some(session) = Self::active(self.tool, &mut self.align, &mut self.register)
            .filter(|s| s.step == Step::Pairs)
        else {
            return;
        };
        let message = match hit {
            None => "No displayed point there.".to_owned(),
            Some(hit) => match session.pick(&self.scene, &hit.point) {
                Ok(_) => {
                    let sigma = self
                        .scene
                        .clouds
                        .iter()
                        .find(|c| c.key == hit.point.cloud)
                        .map_or(0.0, |c| pick_sigma(c, &hit.point.node_name));
                    format!("Picked ±{} mm at this zoom · zoom in to refine", mm(sigma))
                }
                Err(reason) => reason,
            },
        };
        self.edit_tool.message = Some(message);
    }

    /// The clouds, one row per pair, the solve's options and quality, and
    /// Apply; a number click selects (or deselects) its pair.
    pub(super) fn pairs_dialog_ui(&mut self, ui: &mut egui::Ui) {
        caps_header(ui, "Point pairs", "3 needed, 4+ better");
        self.cloud_choice(ui);
        let Some(session) = &self.align else {
            return;
        };
        let scene = &self.scene;
        let (Some(target), Some(moving)) = (
            register_tool::cloud(scene, session.target),
            register_tool::cloud(scene, session.moving),
        ) else {
            return;
        };
        let solve = session.solve(scene);
        let complete = session.pairs(scene);
        let mono = |text: String| theme::mono(text, theme::CHROME_TEXT);
        let (mut toggled, mut clicked, mut repick, mut remove) = (None, None, None, None);
        egui::ScrollArea::vertical()
            .max_height(ui.available_height() - PAIRS_FOOTER)
            .show(ui, |ui| {
                egui::Grid::new("pairs_rows").num_columns(5).show(ui, |ui| {
                    ui.label("");
                    for head in ["#", "Reference", "Moving", "Residual"] {
                        ui.label(egui::RichText::new(head).color(theme::INK_3));
                    }
                    ui.end_row();
                    // The enabled, complete pairs are the solve's, in order.
                    let mut solved = 0;
                    for (index, pair) in session.pairs.iter().enumerate() {
                        let mut enabled = !pair.disabled;
                        let check = ui.add(egui::Checkbox::without_text(&mut enabled));
                        check.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::Checkbox,
                                true,
                                enabled,
                                format!("Use pair {}", index + 1),
                            )
                        });
                        if check.changed() {
                            toggled = Some(index);
                        }
                        let number = mono((index + 1).to_string());
                        if ui
                            .selectable_label(session.selected == Some(index), number)
                            .clicked()
                        {
                            clicked = Some(index);
                        }
                        for (pick, c) in [(&pair.target, target), (&pair.moving, moving)] {
                            let text = pick.as_ref().map_or("pick…".to_owned(), |pick| {
                                let [x, y, z] = world(c, pick);
                                format!("{x:.3}\n{y:.3}\n{z:.3}")
                            });
                            ui.label(mono(text));
                        }
                        // One cell, stacked: the table has to fit the side panel.
                        ui.vertical(|ui| {
                            if pair.disabled {
                                ui.label(mono("off".to_owned()));
                            } else if pair.target.is_some() && pair.moving.is_some() {
                                let j = solved;
                                solved += 1;
                                match &solve {
                                    Ok(s) if s.flagged[j] => {
                                        let text = mono(format!("{} mm", mm(s.errors[j])))
                                            .color(theme::ERROR);
                                        ui.label(text).on_hover_text("Check this pair");
                                    }
                                    Ok(s) => {
                                        ui.label(mono(format!("{} mm", mm(s.errors[j]))));
                                    }
                                    Err(_) => {}
                                }
                            }
                            ui.horizontal(|ui| {
                                let hint = "Re-pick: click the new point on either cloud";
                                if icon_button(ui, true, icons::CROSSHAIR_SIMPLE, hint).clicked() {
                                    repick = Some(index);
                                }
                                let hint = "Remove pair (Del)";
                                if icon_button(ui, true, icons::TRASH, hint).clicked() {
                                    remove = Some(index);
                                }
                            });
                        });
                        ui.end_row();
                    }
                });
            });

        let (mut keep_vertical, mut estimate_scale) =
            (session.params.keep_vertical, session.params.estimate_scale);
        let implied = |ui: &mut egui::Ui, text: String| {
            ui.label(egui::RichText::new(text).color(theme::INK_3));
        };
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut keep_vertical, "Keep vertical axis (no tilt)");
            if let Ok(s) = &solve {
                implied(ui, format!("tilt {:.2}°", s.implied_tilt_deg));
            }
            ui.checkbox(&mut estimate_scale, "Estimate scale");
            if let Ok(s) = &solve {
                let scale = s.implied_scale;
                implied(ui, format!("{scale:.4} ({})", ppm_text(scale)));
            }
        });
        if complete.len() >= 3 {
            match &solve {
                Ok(s) => {
                    let variance = complete
                        .iter()
                        .map(|p| p.sigma_moving.powi(2) + p.sigma_target.powi(2))
                        .sum::<f64>()
                        / complete.len() as f64;
                    ui.label(format!(
                        "Pair RMSE {} mm · pick precision ±{} mm",
                        mm(s.rmse),
                        mm(variance.sqrt())
                    ));
                }
                Err(reason) => {
                    ui.label(egui::RichText::new(reason).color(theme::WARNING));
                }
            }
        }
        let name = moving.name.clone();
        let (mut clear, mut preview, mut discard, mut apply) = (false, false, false, false);
        ui.horizontal(|ui| {
            clear = ui
                .add_enabled(!session.pairs.is_empty(), egui::Button::new("Clear all"))
                .clicked();
            preview = ui
                .add_enabled(
                    solve.is_ok() || session.preview,
                    egui::Button::selectable(session.preview, "Preview"),
                )
                .clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                apply = ui
                    .add_enabled(
                        solve.is_ok(),
                        theme::primary_button(&format!("Apply to {name}")),
                    )
                    .clicked();
                discard = ui.button("Discard").clicked();
            });
        });

        let session = self.align.as_mut().expect("checked above");
        if let Some(index) = toggled {
            session.pairs[index].disabled ^= true;
        }
        if let Some(index) = clicked {
            session.selected = (session.selected != Some(index)).then_some(index);
        }
        if let Some(index) = repick {
            session.selected = Some(index);
        }
        if let Some(index) = remove {
            session.remove_pair(index);
        }
        session.params.keep_vertical = keep_vertical;
        session.params.estimate_scale = estimate_scale;
        session.preview ^= preview;
        // The preview draws in the overlay; the halves keep the clouds apart.
        let overlay = preview && session.preview && session.show == Show::Split;
        if clear {
            session.clear_pairs();
        }
        if apply {
            match session.apply(&mut self.scene) {
                Ok(_) => {
                    self.edit_tool.message = Some(format!(
                        "Applied to {name}. Ctrl Z undoes it · Shift R refines it."
                    ))
                }
                Err(error) => {
                    self.edit_tool.message = Some(error);
                    return;
                }
            }
        }
        if apply || discard {
            self.align = Session::new(&self.scene, Kind::Pairs);
            self.select_session_cloud();
        } else if overlay {
            self.register_show(Show::Both);
        }
    }

    /// The target's pending selection and clip box as the region.
    fn region_step(&mut self, ui: &mut egui::Ui) {
        let Some(session) = &self.register else {
            return;
        };
        let scene = &self.scene;
        let target = register_tool::cloud(scene, session.target);
        let name = target.map_or("", |c| c.name.as_str());
        caps_header(ui, "Region", "optional · whole clouds if empty");

        let (mut use_selection, mut use_clip) = (session.use_selection, session.use_clip);
        let shapes = scene
            .selection
            .and_then(|id| scene.edits.spec(id))
            .filter(|(cloud, _)| *cloud == session.target)
            .map(|(_, spec)| spec.ops.len());
        match shapes {
            Some(n) => {
                let plural = if n == 1 { "" } else { "s" };
                ui.checkbox(
                    &mut use_selection,
                    format!("Use the pending selection on {name} ({n} shape{plural})"),
                );
            }
            None => {
                ui.label(format!("No pending selection on {name}"));
            }
        }
        let has_clip = target.is_some_and(|c| c.view.clip.is_some());
        ui.add_enabled(
            has_clip,
            egui::Checkbox::new(&mut use_clip, format!("Use the clip box of {name}")),
        )
        .on_disabled_hover_text(format!("{name} has no clip box"));
        if let Some((count, refining)) = self.selection_count() {
            ui.label(theme::mono(count, theme::CHROME_TEXT));
            if let Some(refining) = refining {
                ui.label(egui::RichText::new(refining).color(theme::INK_3));
            }
        }
        let region = session.region(scene);
        if let Err(reason) = &region {
            ui.label(egui::RichText::new(reason).color(theme::WARNING));
        }
        let (mut skip, mut next) = (false, false);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                next = ui
                    .add_enabled(region.is_ok(), theme::primary_button("Next"))
                    .clicked();
                skip = ui.button("Skip").clicked();
            });
        });

        let session = self.register.as_mut().expect("checked above");
        session.use_selection = use_selection && !skip;
        session.use_clip = use_clip && !skip;
        if skip || next {
            session.go(Step::Refine);
        }
    }

    fn clouds_step(&mut self, ui: &mut egui::Ui) {
        let Some(running) = self.register.as_ref().map(Session::running) else {
            return;
        };
        ui.label(theme::label_caps("Clouds"));
        self.cloud_choice(ui);
        let mut next = false;
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                next = ui
                    .add_enabled(!running, theme::primary_button("Next"))
                    .clicked();
            });
        });
        if let (true, Some(session)) = (next, &mut self.register) {
            session.go(Step::Region);
        }
    }

    /// The Reference, Align and (Fine align only) To choice and its notes,
    /// for the active tool's session. Align by pairs targets the reference.
    pub(super) fn cloud_choice(&mut self, ui: &mut egui::Ui) {
        let (Some(session), Some(reference)) = (self.session(), self.scene.reference_id()) else {
            return;
        };
        let scene = &self.scene;
        let (moving, target) = (session.moving, session.target);
        let two_clouds = session.kind == Kind::Pairs;
        let cloud = |id| scene.clouds.iter().find(|c| c.persistent_cloud_id == id);
        let name = |id| cloud(id).map_or("", |c| c.name.as_str());
        let aligned = |id| {
            scene.registrations.iter().any(|r| {
                r.moving.id == id && cloud(id).is_some_and(|c| r.is_current(&c.view.transform))
            })
        };
        let entry = |id| {
            if id == reference {
                format!("{} (reference)", name(id))
            } else if aligned(id) {
                format!("{} {}", icons::CHECK, name(id))
            } else {
                name(id).to_owned()
            }
        };
        let ids: Vec<u64> = scene.clouds.iter().map(|c| c.persistent_cloud_id).collect();
        let align: Vec<u64> = ids.iter().copied().filter(|&id| id != reference).collect();
        let mut to: Vec<u64> = ids.iter().copied().filter(|&id| id != moving).collect();
        to.sort_by_key(|&id| (id != reference, !aligned(id)));

        let (mut new_reference, mut new_moving, mut new_target) = (reference, moving, target);
        ui.add_enabled_ui(!session.running(), |ui| {
            egui::Grid::new("register_clouds")
                .num_columns(2)
                .show(ui, |ui| {
                    cloud_combo(ui, "Reference", &mut new_reference, &ids, &entry);
                    cloud_combo(ui, "Align", &mut new_moving, &align, &entry);
                    if !two_clouds {
                        cloud_combo(ui, "To", &mut new_target, &to, &entry);
                    }
                });
        });
        if let Some(record) = scene.registrations.iter().find(|r| r.moving.id == moving) {
            ui.label(
                egui::RichText::new(format!(
                    "{} is already registered to {} ({}). A new run replaces it on Apply.",
                    name(moving),
                    record.target.name,
                    utc_date(record.created)
                ))
                .color(theme::INK_2),
            );
        }
        if target != reference && !aligned(target) {
            ui.label(
                egui::RichText::new(format!(
                    "{} is not aligned yet. {} will follow it, not the reference.",
                    name(target),
                    name(moving)
                ))
                .color(theme::WARNING),
            );
        }

        let clouds = if new_reference != reference {
            self.scene.set_reference(new_reference);
            // The reference never moves: the old target takes its place.
            (moving == new_reference).then_some((target, new_reference))
        } else if new_moving != moving {
            let target = if new_moving == target {
                reference
            } else {
                target
            };
            Some((new_moving, target))
        } else if new_target != target {
            Some((moving, new_target))
        } else {
            return;
        };
        if let (Some((moving, target)), Some(session)) = (clouds, self.session_mut()) {
            session.set_clouds(moving, target);
        }
        self.select_session_cloud();
    }

    /// `Clouds · Region (optional) · Refine · Review`: the current step
    /// filled, done steps ticked; a click goes to a step that can be entered.
    pub(super) fn step_bar(&mut self, ui: &mut egui::Ui) {
        let Some(session) = &self.register else {
            return;
        };
        let mut go = None;
        for (index, &step) in session.steps().iter().enumerate() {
            if index > 0 {
                ui.label(egui::RichText::new("·").color(theme::INK_3));
            }
            let current = session.step == step;
            let done = session.done(step, &self.scene);
            let enabled = !session.running() && session.can_enter(step, &self.scene);
            ui.add_enabled_ui(enabled, |ui| {
                let size = egui::vec2(STEP_DISC, STEP_DISC);
                let (rect, disc) = ui.allocate_exact_size(size, egui::Sense::click());
                let (centre, radius) = (rect.center(), STEP_DISC / 2.0);
                let number = (index + 1).to_string();
                let font = egui::FontId::proportional(theme::COUNT_TEXT);
                let painter = ui.painter();
                if current {
                    painter.circle_filled(centre, radius, theme::ACCENT);
                    painter.text(
                        centre,
                        egui::Align2::CENTER_CENTER,
                        number,
                        font,
                        theme::SURFACE,
                    );
                } else if done {
                    let tick = egui::FontId::proportional(theme::ICON_CHROME);
                    painter.text(
                        centre,
                        egui::Align2::CENTER_CENTER,
                        icons::CHECK,
                        tick,
                        theme::OK,
                    );
                } else {
                    painter.circle_stroke(
                        centre,
                        radius - 0.5,
                        egui::Stroke::new(1.0_f32, theme::INK_3),
                    );
                    painter.text(
                        centre,
                        egui::Align2::CENTER_CENTER,
                        number,
                        font,
                        theme::INK_3,
                    );
                }
                let text = egui::RichText::new(step.label())
                    .size(theme::CHROME_TEXT)
                    .color(if current { theme::INK } else { theme::INK_2 });
                let label = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
                if (disc | label).clicked() {
                    go = Some(step);
                }
            });
        }
        ui.separator();
        if let (Some(step), Some(session)) = (go, &mut self.register) {
            session.go(step);
        }
    }

    /// The Show modes and the Tint switch, at the viewport's top centre.
    pub(super) fn show_control(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        let Some(session) = self.session_mut() else {
            return;
        };
        let mut show = session.show;
        egui::Area::new(egui::Id::new("register_show"))
            // Over the viewport, under floating windows such as Charts.
            .order(egui::Order::Background)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(viewport.center_top() + egui::vec2(0.0, theme::VIEWPORT_INSET))
            .movable(false)
            .show(ctx, |ui| {
                theme::view_bar_frame().show(ui, |ui| {
                    view_bar_style(ui);
                    ui.horizontal(|ui| {
                        let modes: &[_] = match session.kind {
                            Kind::Pairs => &[(Show::Split, "Split"), (Show::Both, "Overlay")],
                            Kind::Fine => &[
                                (Show::Both, "Both"),
                                (Show::Target, "Target"),
                                (Show::Moving, "Moving"),
                            ],
                        };
                        for &(mode, name) in modes {
                            let button = egui::Button::selectable(show == mode, name)
                                .min_size(egui::vec2(0.0, theme::TOOL_BUTTON));
                            if ui.add(button).on_hover_text("Tab cycles").clicked() {
                                show = mode;
                            }
                        }
                        // A dark box, so the light tick shows.
                        let widgets = &mut ui.visuals_mut().widgets;
                        widgets.inactive.bg_fill = theme::INK_2;
                        widgets.hovered.bg_fill = theme::INK_3;
                        widgets.active.bg_fill = theme::INK_3;
                        ui.checkbox(&mut session.tint, "Tint");
                    });
                });
            });
        if show != session.show {
            self.register_show(show);
        }
    }

    /// Keeps the moving cloud's residual overlay in step with the map Review
    /// wants: installed for the shown result, cleared when none is wanted.
    /// Runs before the views are built, so a frame never colours by a scalar
    /// the overlay did not set.
    pub(super) fn sync_residual_map(&mut self) {
        let wanted = self
            .register
            .as_ref()
            .filter(|_| self.tool == Tool::Register)
            .and_then(|session| session.residual_map_view(&self.scene));
        let key = wanted.as_ref().map(|map| (map.cloud, map.shown));
        if key == self.residual_shown {
            return;
        }
        if let Some(engine) = &mut self.engine {
            // The same cloud gets its new overlay below, with one reload.
            if let Some((old, _)) = self
                .residual_shown
                .filter(|old| Some(old.0) != key.map(|k| k.0))
            {
                engine.set_scalar_overlay(old, None);
                engine.reload_nodes(old, &engine.loaded_nodes(old));
            }
            if let Some(map) = wanted {
                let (field, local_to_world) = (map.field, map.local_to_world);
                let overlay: ScalarOverlay = Arc::new(move |_, data: &NodeData| {
                    Some(field.residuals(&data.positions, &local_to_world))
                });
                engine.set_scalar_overlay(map.cloud, Some(overlay));
                engine.reload_nodes(map.cloud, &engine.loaded_nodes(map.cloud));
            }
        }
        self.residual_shown = key;
    }

    /// The residual ramp, its range and the no-match grey at the viewport's
    /// bottom left, while the overlay is installed.
    pub(super) fn residual_legend(&self, ctx: &egui::Context, viewport: egui::Rect) {
        // Not with Show = Target, which hides the moving cloud it describes.
        let session = self.register.as_ref().filter(|s| s.show != Show::Target);
        let Some(limit) = self
            .residual_shown
            .and(session)
            .and_then(|session| session.refined(&self.scene))
            .map(|refined| refined.d_final)
        else {
            return;
        };
        egui::Area::new(egui::Id::new("residual_legend"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(
                viewport.left_bottom() + egui::vec2(theme::VIEWPORT_INSET, -theme::VIEWPORT_INSET),
            )
            .movable(false)
            .show(ctx, |ui| {
                theme::view_bar_frame().show(ui, |ui| {
                    view_bar_style(ui);
                    ui.vertical(|ui| {
                        ramp_bar(ui);
                        let range = format!("−{0} mm … +{0} mm", mm(limit));
                        ui.label(
                            theme::mono(range, theme::CHROME_TEXT).color(theme::viewport_text()),
                        );
                        ui.horizontal(|ui| {
                            let side = egui::Vec2::splat(LEGEND_BAR.y);
                            let (swatch, _) = ui.allocate_exact_size(side, egui::Sense::hover());
                            ui.painter().rect_filled(swatch, 0.0, theme::NO_MATCH);
                            ui.label(
                                egui::RichText::new("grey: no value or beyond the range")
                                    .color(theme::viewport_text()),
                            );
                        });
                    });
                });
            });
    }

    /// Switches the Show mode with its own camera, fitting a mode seen first.
    pub(super) fn register_show(&mut self, show: Show) {
        let Some(session) = Self::active(self.tool, &mut self.align, &mut self.register) else {
            return;
        };
        if session.set_show(show, &mut self.scene.camera) {
            self.register_fit();
        }
    }

    /// Fits the clouds the Show mode draws; in a split, the half under the
    /// pointer, or both when it is over neither.
    pub(super) fn register_fit(&mut self) {
        if self.splitting() {
            self.register_fit_halves(self.split_hover);
        } else if let Some(bounds) = self.session().and_then(|s| s.shown_bounds(&self.scene)) {
            self.scene.fit(bounds, self.viewport);
        }
    }

    /// Whether the viewport is split into the pair's two clouds.
    pub(super) fn splitting(&self) -> bool {
        self.tool == Tool::AlignPairs && self.align.as_ref().is_some_and(|s| s.show == Show::Split)
    }

    /// Frames each half on its own cloud; `half` limits it to one of them,
    /// true being the right one.
    pub(super) fn register_fit_halves(&mut self, half: Option<bool>) {
        let Some(session) = &mut self.align else {
            return;
        };
        let size = register_tool::half(self.viewport);
        if half != Some(true) {
            if let Some(bounds) = session.bounds_of(&self.scene, Show::Target) {
                self.scene.fit(bounds, size);
            }
        }
        if half != Some(false) {
            if let Some(bounds) = session.bounds_of(&self.scene, Show::Moving) {
                let from = session.right.as_ref().unwrap_or(&self.scene.camera);
                session.right = Some(fitted(from, bounds, size));
            }
        }
    }

    /// Frames both halves the first time a pair is shown split.
    pub(super) fn fit_split(&mut self) {
        if self.splitting() && self.align.as_ref().is_some_and(|s| s.right.is_none()) {
            self.register_fit_halves(None);
        }
    }

    /// Copies one half's view direction and zoom to the other, centred on
    /// that half's cloud; `from_right` says which half is the source.
    pub(super) fn register_copy_view(&mut self, from_right: bool) {
        let Some(session) = &mut self.align else {
            return;
        };
        let to = if from_right {
            Show::Target
        } else {
            Show::Moving
        };
        let (Some(bounds), Some(right)) =
            (session.bounds_of(&self.scene, to), session.right.as_mut())
        else {
            return;
        };
        let centre = (DVec3::from_array(bounds.min) + DVec3::from_array(bounds.max)) * 0.5;
        if from_right {
            copy_view(right, &mut self.scene.camera, centre);
        } else {
            copy_view(&self.scene.camera, right, centre);
        }
    }

    /// Each half's cloud name at its top and its Copy view button at its
    /// bottom, next to the divider's side of the viewport.
    pub(super) fn split_bar(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        let Some(session) = self.align.as_ref().filter(|_| self.splitting()) else {
            return;
        };
        let name = |id| register_tool::cloud(&self.scene, id).map_or("", |c| c.name.as_str());
        let titles = [
            format!("Reference: {}", name(session.target)),
            format!("Align: {}", name(session.moving)),
        ];
        let inset = theme::VIEWPORT_INSET;
        let mut copy = None;
        for (right, title) in titles.into_iter().enumerate() {
            // Titles and buttons sit at the outer corners, clear of the centre bars.
            let (top, bottom, x) = if right == 0 {
                (
                    egui::Align2::LEFT_TOP,
                    egui::Align2::LEFT_BOTTOM,
                    viewport.left() + inset,
                )
            } else {
                (
                    egui::Align2::RIGHT_TOP,
                    egui::Align2::RIGHT_BOTTOM,
                    viewport.right() - inset,
                )
            };
            egui::Area::new(egui::Id::new(("split_title", right)))
                .pivot(top)
                .fixed_pos(egui::pos2(x, viewport.top() + inset))
                .movable(false)
                .show(ctx, |ui| {
                    theme::view_bar_frame().show(ui, |ui| {
                        view_bar_style(ui);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title).color(theme::viewport_text()),
                            )
                            .extend(),
                        );
                    });
                });
            let label = if right == 0 {
                format!("Copy view {}", icons::ARROW_RIGHT)
            } else {
                format!("{} Copy view", icons::ARROW_LEFT)
            };
            egui::Area::new(egui::Id::new(("split_copy", right)))
                .order(egui::Order::Foreground)
                .pivot(bottom)
                .fixed_pos(egui::pos2(x, viewport.bottom() - inset))
                .movable(false)
                .show(ctx, |ui| {
                    theme::view_bar_frame().show(ui, |ui| {
                        view_bar_style(ui);
                        if ui.button(label).clicked() {
                            copy = Some(right == 1);
                        }
                    });
                });
        }
        if let Some(from_right) = copy {
            self.register_copy_view(from_right);
            ctx.request_repaint();
        }
    }

    /// Esc cancels the pick in progress, else leaves the tool; the pending
    /// selection stays as the region.
    pub(super) fn register_escape(&mut self) {
        if !self.session_mut().is_some_and(Session::cancel_pick) {
            self.set_tool(Tool::Navigate);
        }
    }

    /// Ends a session when a cloud of its pair was closed, keeps the
    /// reference out of the moving slot, and, while a tool is active, starts
    /// its session when none is kept and two clouds are open.
    pub(super) fn poll_register(&mut self) {
        let mut swapped = false;
        for slot in [&mut self.align, &mut self.register] {
            let Some(session) = slot.as_mut() else {
                continue;
            };
            if let Some(name) = session.closed(&self.scene) {
                *slot = None;
                self.edit_tool.message = Some(format!("Registration ended: {name} was closed."));
            } else if self.scene.reference_id() == Some(session.moving) {
                // The reference never moves, whichever way it was chosen: the
                // old target takes its place, as in the Reference combo.
                session.set_clouds(session.target, session.moving);
                swapped = true;
            } else if let Some(reference) = self
                .scene
                .reference_id()
                .filter(|&r| session.kind == Kind::Pairs && r != session.target)
            {
                session.set_clouds(session.moving, reference);
            } else if let Some(status) = session.poll(Instant::now()) {
                self.edit_tool.message = Some(status);
            }
        }
        if swapped {
            self.select_session_cloud();
        }
        // Not while a scene replacement is closing the old clouds.
        if self.session().is_none() && self.replacing.is_none() {
            match self.tool {
                Tool::AlignPairs => self.start_align(),
                Tool::Register => self.start_register(),
                _ => {}
            }
        }
        // The job row exists exactly while a refine runs.
        let row = self.register.as_ref().and_then(|session| {
            let (fraction, message) = session.progress(&self.scene)?;
            let name = |id| register_tool::cloud(&self.scene, id).map_or("", |c| c.name.as_str());
            Some(JobStatus {
                name: format!(
                    "Register {} to {}",
                    name(session.moving),
                    name(session.target)
                ),
                fraction: Some(fraction),
                message,
            })
        });
        match row {
            Some(row) => {
                self.jobs.insert(REGISTER_JOB, row);
            }
            None => {
                self.jobs.remove(&REGISTER_JOB);
            }
        }
    }
}

const SCORE_HOVER: &str = "Root mean square of the point-to-plane residuals of the moving samples, each capped at the cut; a sample with no planar target within the cut counts as the cut.";
const RMSE_HOVER: &str =
    "Root mean square of the accepted point-to-plane residuals within the threshold.";
const OVERLAP_HOVER: &str =
    "Share of the moving samples with an accepted correspondence within the threshold.";
const PAIR_RMSE_HOVER: &str =
    "Root mean square distance between the picked pairs after the transform.";

/// Estimate scale and its bound, Keep vertical axis, and the Advanced
/// parameters within the ranges `Params::validate` accepts.
fn refine_inputs(ui: &mut egui::Ui, params: &mut Params) {
    ui.checkbox(&mut params.auto, "Automatic").on_hover_text(
        "Refines wide to tight on the part both clouds share. Max start distance and Sample under Advanced are its lower limits.",
    );
    ui.horizontal(|ui| {
        ui.checkbox(&mut params.estimate_scale, "Estimate scale");
        ui.label("bound ±");
        percent_field(ui, &mut params.scale_bound, 0.1..=10.0);
        ui.label("%");
    });
    ui.checkbox(&mut params.keep_vertical, "Keep vertical axis");
    egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
        egui::Grid::new("register_advanced")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Max start distance (m)");
                ui.add(
                    egui::DragValue::new(&mut params.max_start)
                        .range(0.001..=f64::INFINITY)
                        .speed(0.01),
                );
                ui.end_row();
                ui.label("Levels");
                ui.add(egui::DragValue::new(&mut params.levels).range(1..=5));
                ui.end_row();
                ui.label("Iterations / level");
                ui.add(egui::DragValue::new(&mut params.iterations).range(1..=200));
                ui.end_row();
                ui.label("Sample (points per cloud)");
                ui.add(
                    egui::DragValue::new(&mut params.sample)
                        .range(20_000..=2_000_000)
                        .speed(1000.0),
                );
                ui.end_row();
                ui.label("Anchor weight (%)");
                percent_field(ui, &mut params.anchor_weight, 0.0..=100.0);
                ui.end_row();
            });
    });
}

/// A fraction edited in percent, written back only when edited so the
/// setup stays equal to the one a refine ran on.
fn percent_field(ui: &mut egui::Ui, value: &mut f64, range: std::ops::RangeInclusive<f64>) {
    let mut percent = *value * 100.0;
    if ui
        .add(egui::DragValue::new(&mut percent).range(range))
        .changed()
    {
        *value = percent / 100.0;
    }
}

/// A section's caps label with its note on the right.
pub(super) fn caps_header(ui: &mut egui::Ui, caps: &str, note: &str) {
    ui.horizontal(|ui| {
        ui.label(theme::label_caps(caps));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(note).color(theme::INK_3));
        });
    });
}

/// A labelled cloud choice in the Clouds grid.
fn cloud_combo(
    ui: &mut egui::Ui,
    label: &str,
    selected: &mut u64,
    ids: &[u64],
    entry: &dyn Fn(u64) -> String,
) {
    ui.label(label);
    egui::ComboBox::from_id_salt(label)
        .selected_text(entry(*selected))
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for &id in ids {
                ui.selectable_value(selected, id, entry(id));
            }
        });
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use cirrus_core::edits::{LayerKind, SelectOp};
    use cirrus_core::register::{Refinement, Which};
    use cirrus_render::{PickHit, PointRef};
    use eframe::egui::{
        self,
        accesskit::{Role, Toggled},
        Key, Modifiers,
    };
    use egui_dock::{DockState, SurfaceIndex};
    use egui_kittest::kittest::{NodeT, Queryable};
    use egui_kittest::Harness;
    use glam::DVec3;

    use crate::app::dock::default_dock;
    use crate::app::{CirrusApp, Panel, Tool, REGISTER_JOB};
    use crate::commands::Command;
    use crate::register_tool::tests::lattice_scene;
    use crate::register_tool::{Show, Step};
    use crate::registration::{mm, RecordCloud, DRAFT};
    use crate::scene::tests::{cloud, two_cloud_scene};
    use crate::scene::{plane_in_cloud, Scene};
    use crate::scene_file::{snapshot, TransformDto};
    use crate::test_support::registration_record;
    use crate::transform_steps::StepSource;
    use egui_phosphor::regular as icons;

    fn harness(scene: Scene) -> Harness<'static, CirrusApp> {
        let mut harness = super::super::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = scene;
        harness.run();
        harness
    }

    fn press(harness: &mut Harness<'static, CirrusApp>, key: Key) {
        harness.key_press(key);
        harness.run();
    }

    /// Fine align, as the Tools menu runs it; Shift R reaches it only after Align by pairs.
    fn fine(harness: &mut Harness<'static, CirrusApp>) {
        let ctx = harness.ctx.clone();
        harness
            .state_mut()
            .run_command(&ctx, Command::Tool(Tool::Register));
        harness.run();
    }

    fn shift_r(harness: &mut Harness<'static, CirrusApp>) {
        harness.key_press_modifiers(Modifiers::SHIFT, Key::R);
        harness.run();
    }

    fn step(harness: &Harness<'static, CirrusApp>) -> Step {
        harness.state().register.as_ref().unwrap().step
    }

    #[test]
    fn r_opens_the_pairs_dialog_and_shift_r_the_fine_tool() {
        let mut harness = harness(two_cloud_scene());
        press(&mut harness, Key::R);
        assert_eq!(harness.state().tool, Tool::AlignPairs);
        harness.get_by_label("POINT PAIRS");
        // The moving cloud is selected, so the Inspector shows its History on leaving.
        let moving = harness.state().scene.clouds[1].key;
        assert_eq!(harness.state().scene.selected_clouds, [moving]);

        shift_r(&mut harness);
        assert_eq!(harness.state().tool, Tool::Register);
        harness.get_by_label("CLOUDS");
        assert!(harness.query_by_label("Info").is_none());
        assert!(harness.query_by_label("POINT PAIRS").is_none());
        let target = harness.state().scene.clouds[0].key;
        assert_eq!(harness.state().scene.selected_clouds, [target]);

        press(&mut harness, Key::Escape);
        assert_eq!(harness.state().tool, Tool::Navigate);
        harness.get_by_label("Info");

        let mut scene = two_cloud_scene();
        scene.clouds.pop();
        let mut one = self::harness(scene);
        press(&mut one, Key::R);
        assert_eq!(one.state().tool, Tool::Navigate);
        assert_eq!(
            one.state().edit_tool.message.as_deref(),
            Some("Align by pairs needs two clouds")
        );
        // Shift R skips the two-cloud tools to Georeference, which needs one.
        shift_r(&mut one);
        assert_eq!(one.state().tool, Tool::Georeference);
    }

    #[test]
    fn each_tool_keeps_its_own_session() {
        let mut harness = pairs_harness(&TRIANGLE);
        harness.state_mut().align.as_mut().unwrap().preview = true;
        harness.run();
        let base = harness.state().scene.clouds[1].view.transform;
        fine(&mut harness);
        let app = harness.state();
        assert!(app.register.as_ref().unwrap().pairs.is_empty());
        let session = app.session().unwrap();
        assert!(session.marks(&app.scene).is_empty());
        // Only the active tool's preview moves the drawn cloud.
        let mut views: Vec<_> = app.scene.clouds.iter().map(|c| c.view.clone()).collect();
        session.display(&app.scene, &mut views);
        assert_eq!(views[1].transform, base);

        press(&mut harness, Key::R);
        assert_eq!(pairs(&harness), 3);
        harness.get_by_label("2.500\n0.000\n0.000");
        let app = harness.state();
        assert_eq!(app.session().unwrap().marks(&app.scene).len(), 6);
    }

    /// The enable checkboxes of the dialog's rows, top to bottom.
    fn row_boxes<'h>(harness: &'h Harness<'static, CirrusApp>) -> Vec<egui_kittest::Node<'h>> {
        harness
            .get_all_by_role(Role::CheckBox)
            .filter(|node| {
                node.accesskit_node()
                    .label()
                    .unwrap_or_default()
                    .starts_with("Use pair")
            })
            .collect()
    }

    #[test]
    fn many_pairs_keep_apply_in_reach_and_the_split_full_height() {
        let points: Vec<_> = (0..16)
            .map(|i| [f64::from(i % 4) * 4.0, f64::from(i / 4) * 4.0, 0.0])
            .collect();
        let mut harness = pairs_harness(&points);
        let split = harness.state().viewport[1];
        press(&mut harness, Key::Tab);
        assert_eq!(
            harness.state().viewport[1],
            split,
            "Split keeps the full height"
        );
        press(&mut harness, Key::Tab);
        harness
            .get_by_role_and_label(Role::Button, "Apply to cloud 2")
            .click();
        harness.run();
        assert_eq!(harness.state().scene.registrations.len(), 1);
    }

    #[test]
    fn pairs_dialog_rows_toggle_repick_delete_clear() {
        let mut harness = pairs_harness(&[TRIANGLE[0], TRIANGLE[1], TRIANGLE[2], [3.0, 3.0, 0.0]]);
        assert_eq!(row_boxes(&harness).len(), 4);
        row_boxes(&harness)[1].click();
        harness.run();
        harness.get_by_label("off");
        let app = harness.state();
        let session = app.align.as_ref().unwrap();
        assert!(session.pairs[1].disabled);
        assert_eq!(session.solve(&app.scene).unwrap().errors.len(), 3);

        harness
            .get_all_by_label(icons::CROSSHAIR_SIMPLE)
            .next()
            .unwrap()
            .click();
        harness.run();
        assert_eq!(harness.state().align.as_ref().unwrap().selected, Some(0));
        assert_eq!(
            harness.state().tool_hint(),
            "Click the new point for pair 1 on either cloud"
        );

        harness
            .get_all_by_label(icons::TRASH)
            .nth(2)
            .unwrap()
            .click();
        harness.run();
        assert_eq!(pairs(&harness), 3);
        harness.get_by_label("Clear all").click();
        harness.run();
        assert_eq!(pairs(&harness), 0);
    }

    #[test]
    fn apply_from_the_dialog_moves_the_cloud() {
        let mut harness = pairs_harness(&TRIANGLE);
        let base = harness.state().scene.clouds[1].view.transform;
        harness.get_by_label("Apply to cloud 2").click();
        harness.run();
        let app = harness.state();
        let offset = DVec3::from_array(app.scene.clouds[1].metadata.offset);
        let local = DVec3::new(0.3, -0.2, 0.7);
        let shift = app.scene.clouds[1]
            .view
            .transform
            .local_to_world(local, offset)
            - base.local_to_world(local, offset);
        assert!(shift.distance(DVec3::new(-0.5, 0.0, 0.0)) < 1e-9, "{shift}");
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Applied to cloud 2. Ctrl Z undoes it · Shift R refines it.")
        );
        assert!(app.align.as_ref().unwrap().pairs.is_empty());
    }

    #[test]
    fn clouds_step_warns_about_chains_and_old_records() {
        let mut scene = two_cloud_scene();
        scene.clouds.push(cloud(3, 1.0, 3.0, Vec::new()));
        let mut record = registration_record(true);
        record.target = RecordCloud::of(&scene.clouds[2]);
        scene.add_registration(record);
        scene.selected_clouds = vec![scene.clouds[1].key];
        let mut harness = harness(scene);
        fine(&mut harness);
        harness.get_by_label(
            "cloud 2 is already registered to cloud 3 (12 Dec 2026). A new run replaces it on Apply.",
        );

        // Reference, Align, To.
        harness
            .get_all_by_role(Role::ComboBox)
            .nth(2)
            .unwrap()
            .click();
        harness.run();
        harness
            .get_by_role_and_label(Role::Button, "cloud 3")
            .click();
        harness.run();
        harness
            .get_by_label("cloud 3 is not aligned yet. cloud 2 will follow it, not the reference.");

        // The moving cloud made reference stops moving: the target takes its place.
        harness
            .get_all_by_role(Role::ComboBox)
            .next()
            .unwrap()
            .click();
        harness.run();
        // Cloud 2's record is current, so it is listed with a tick.
        let ticked = format!("{} cloud 2", egui_phosphor::regular::CHECK);
        harness.get_by_role_and_label(Role::Button, &ticked).click();
        harness.run();
        let app = harness.state();
        let session = app.register.as_ref().unwrap();
        assert_eq!((session.moving, session.target), (3, 2));
        assert_eq!(app.scene.reference, Some(2));
        assert_eq!(app.scene.selected_clouds, [app.scene.clouds[1].key]);
    }

    #[test]
    fn pairs_take_two_clouds_and_target_the_reference() {
        let mut scene = two_cloud_scene();
        scene.clouds.push(cloud(3, 1.0, 3.0, Vec::new()));
        let mut harness = harness(scene);
        press(&mut harness, Key::R);
        assert_eq!(harness.get_all_by_role(Role::ComboBox).count(), 2);
        harness.state_mut().scene.set_reference(3);
        harness.run();
        assert_eq!(harness.state().align.as_ref().unwrap().target, 3);
        fine(&mut harness);
        assert_eq!(harness.get_all_by_role(Role::ComboBox).count(), 3);
    }

    #[test]
    fn tab_toggles_split_and_overlay_and_cycles_fine_show() {
        let mut harness = harness(two_cloud_scene());
        press(&mut harness, Key::R);
        assert_eq!(harness.state().session().unwrap().show, Show::Split);
        for want in [Show::Both, Show::Split] {
            press(&mut harness, Key::Tab);
            assert_eq!(harness.state().session().unwrap().show, want);
        }
        fine(&mut harness);
        for want in [Show::Target, Show::Moving, Show::Both] {
            press(&mut harness, Key::Tab);
            assert_eq!(harness.state().session().unwrap().show, want);
        }
    }

    #[test]
    fn split_halves_keep_their_cameras_and_copy_view_centres_the_other() {
        let mut harness = harness(two_cloud_scene());
        press(&mut harness, Key::R);
        harness.get_by_label("Reference: cloud 1");
        harness.get_by_label("Align: cloud 2");
        let right = |harness: &Harness<'static, CirrusApp>| {
            let session = harness.state().align.as_ref().unwrap();
            session.right.clone().expect("the right half is framed")
        };
        let left_target = harness.state().scene.camera.target;
        assert_ne!(right(&harness).target, left_target);

        harness.state_mut().scene.camera.yaw = 1.25;
        let copy = format!("Copy view {}", egui_phosphor::regular::ARROW_RIGHT);
        harness.get_by_label(&copy).click();
        harness.run();
        assert_eq!(right(&harness).yaw, 1.25);
        assert_ne!(right(&harness).target, left_target);

        // Overlay has its own camera; Split comes back as it was left.
        let split = harness.state().scene.camera.clone();
        press(&mut harness, Key::Tab);
        assert!(harness.query_by_label(&copy).is_none());
        harness.state_mut().scene.camera.yaw = 2.5;
        press(&mut harness, Key::Tab);
        assert_eq!(harness.state().scene.camera.yaw, split.yaw);
        assert_eq!(right(&harness).yaw, 1.25);
    }

    #[test]
    fn del_and_enter_leave_the_region_alone() {
        let mut scene = two_cloud_scene();
        let key = scene.clouds[0].key;
        scene.selected_clouds = vec![key];
        let corner = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let plane = plane_in_cloud(&scene.clouds[0], corner, 0.01).unwrap();
        scene
            .select(key, SelectOp::Add(LayerKind::Plane(plane)), true)
            .unwrap();
        let selection = scene.selection;
        let mut harness = harness(scene);
        let layers = harness.state().scene.edits.layers().len();
        fine(&mut harness);
        press(&mut harness, Key::Delete);
        assert_eq!(
            harness.state().edit_tool.message.as_deref(),
            Some("The selection is the registration region")
        );
        press(&mut harness, Key::Enter);
        let app = harness.state();
        assert!(selection.is_some());
        assert_eq!(app.scene.selection, selection);
        assert_eq!(app.scene.edits.layers().len(), layers);
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("The selection is the registration region")
        );
    }

    #[test]
    fn enter_without_a_selection_names_the_region() {
        let mut harness = harness(two_cloud_scene());
        fine(&mut harness);
        press(&mut harness, Key::Enter);
        assert_eq!(
            harness.state().edit_tool.message.as_deref(),
            Some("The selection is the registration region")
        );
    }

    #[test]
    fn the_reference_never_becomes_the_moving_cloud() {
        let mut harness = harness(two_cloud_scene());
        fine(&mut harness);
        let session = harness.state().register.as_ref().unwrap();
        assert_eq!((session.moving, session.target), (2, 1));

        // "Use as reference" in the scene panel acts on the moving cloud.
        harness.state_mut().scene.set_reference(2);
        harness.run();
        let session = harness.state().register.as_ref().unwrap();
        assert_eq!((session.moving, session.target), (1, 2));
        assert_eq!(session.step, Step::Clouds);
    }

    #[test]
    fn a_session_restarts_while_two_clouds_remain() {
        let mut scene = two_cloud_scene();
        scene.clouds.push(cloud(3, 1.0, 3.0, Vec::new()));
        let mut harness = harness(scene);
        fine(&mut harness);

        let key = harness.state().scene.clouds[1].key;
        harness.state_mut().scene.remove_cloud(key);
        harness.run();
        let app = harness.state();
        let session = app.register.as_ref().unwrap();
        assert_eq!((session.moving, session.target), (3, 1));
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Registration ended: cloud 2 was closed.")
        );

        let key = harness.state().scene.clouds[1].key;
        harness.state_mut().scene.remove_cloud(key);
        harness.run();
        let app = harness.state();
        assert_eq!(app.tool, Tool::Register);
        assert!(app.register.is_none());
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Registration ended: cloud 3 was closed.")
        );
    }

    const TRIANGLE: [[f64; 3]; 3] = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 3.0, 1.0]];

    /// A hit on cloud `index` at the world point `world`, in node `r`.
    fn hit(scene: &Scene, index: usize, world: [f64; 3]) -> Option<PickHit> {
        let c = &scene.clouds[index];
        let offset = DVec3::from_array(c.metadata.offset);
        Some(PickHit {
            point: PointRef {
                cloud: c.key,
                node_name: "r".to_owned(),
                record_index: 0,
                local_position: c
                    .view
                    .transform
                    .world_to_local(DVec3::from_array(world), offset),
            },
            rgb: None,
            intensity: None,
            normal: None,
            extras: Vec::new(),
        })
    }

    /// Picks each target, then its match 0.5 m along x on the moving cloud.
    fn pick_pairs(harness: &mut Harness<'static, CirrusApp>, targets: &[[f64; 3]]) {
        for t in targets {
            let app = harness.state_mut();
            app.register_pick(hit(&app.scene, 0, *t));
            app.register_pick(hit(&app.scene, 1, [t[0] + 0.5, t[1], t[2]]));
        }
        harness.run();
    }

    /// Align by pairs on `two_cloud_scene` with `targets` picked.
    fn pairs_harness(targets: &[[f64; 3]]) -> Harness<'static, CirrusApp> {
        let mut harness = harness(two_cloud_scene());
        press(&mut harness, Key::R);
        pick_pairs(&mut harness, targets);
        harness
    }

    /// Fine align on `two_cloud_scene` after Align by pairs applied `targets`.
    fn fine_harness(targets: &[[f64; 3]]) -> Harness<'static, CirrusApp> {
        let mut harness = pairs_harness(targets);
        harness.get_by_label("Apply to cloud 2").click();
        harness.run();
        fine(&mut harness);
        harness
    }

    fn pairs(harness: &Harness<'static, CirrusApp>) -> usize {
        harness.state().align.as_ref().unwrap().pairs.len()
    }

    #[test]
    fn pairs_step_lists_pairs_and_solves() {
        let mut harness = pairs_harness(&TRIANGLE[..2]);
        let message = harness.state().edit_tool.message.clone().unwrap();
        assert!(
            message.starts_with("Picked ±500.0 mm at this zoom"),
            "{message}"
        );
        harness.get_by_label("3 needed, 4+ better");
        harness.get_by_label("0.000\n0.000\n0.000");
        harness.get_by_label("2.500\n0.000\n0.000");
        assert!(harness.query_by_label("0.0 mm").is_none());
        assert!(harness.query_by_label_contains("Pair RMSE").is_none());
        let apply = harness.get_by_role_and_label(Role::Button, "Apply to cloud 2");
        assert!(apply.accesskit_node().is_disabled());

        pick_pairs(&mut harness, &TRIANGLE[2..]);
        assert_eq!(harness.get_all_by_label("0.0 mm").count(), 3);
        harness.get_by_label_contains("Pair RMSE 0.0 mm · pick precision ±707.1 mm");
        harness.get_by_label("tilt 0.00°");
        let apply = harness.get_by_role_and_label(Role::Button, "Apply to cloud 2");
        assert!(!apply.accesskit_node().is_disabled());
    }

    #[test]
    fn del_removes_the_selected_pair_and_esc_cancels_a_pick() {
        let mut harness = pairs_harness(&TRIANGLE);
        harness.get_by_label("2").click();
        harness.run();
        assert_eq!(harness.state().align.as_ref().unwrap().selected, Some(1));
        press(&mut harness, Key::Delete);
        assert_eq!(pairs(&harness), 2);

        let app = harness.state_mut();
        app.register_pick(hit(&app.scene, 0, [5.0; 3]));
        harness.run();
        assert_eq!(pairs(&harness), 3);
        harness.get_by_label("pick…");
        press(&mut harness, Key::Escape);
        assert_eq!(harness.state().tool, Tool::AlignPairs);
        assert_eq!(pairs(&harness), 2);
        press(&mut harness, Key::Escape);
        assert_eq!(harness.state().tool, Tool::Navigate);
    }

    #[test]
    fn preview_moves_only_the_drawn_cloud() {
        let mut harness = pairs_harness(&TRIANGLE);
        let base = harness.state().scene.clouds[1].view.transform;
        harness.get_by_label("Preview").click();
        harness.run();

        let app = harness.state();
        let mut views: Vec<_> = app.scene.clouds.iter().map(|c| c.view.clone()).collect();
        app.session().unwrap().display(&app.scene, &mut views);
        let offset = DVec3::from_array(app.scene.clouds[1].metadata.offset);
        let local = DVec3::new(0.3, -0.2, 0.7);
        let shift =
            views[1].transform.local_to_world(local, offset) - base.local_to_world(local, offset);
        assert!(shift.distance(DVec3::new(-0.5, 0.0, 0.0)) < 1e-9, "{shift}");
        assert_eq!(app.scene.clouds[1].view.transform, base);
        let saved = snapshot(
            &app.scene,
            &[],
            app.edl,
            &Default::default(),
            &Default::default(),
        );
        assert_eq!(saved.clouds[1].transform, TransformDto::from(&base));
    }

    #[test]
    fn region_step_uses_the_targets_selection() {
        let mut harness = harness(two_cloud_scene());
        fine(&mut harness);
        harness
            .state_mut()
            .register
            .as_mut()
            .unwrap()
            .go(Step::Region);
        harness.run();
        harness.get_by_label("No pending selection on cloud 1");
        let clip = harness.get_by_label("Use the clip box of cloud 1");
        assert!(clip.accesskit_node().is_disabled());

        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        let corner = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let plane = plane_in_cloud(&app.scene.clouds[0], corner, 0.01).unwrap();
        let op = SelectOp::Add(LayerKind::Plane(plane));
        app.scene.select(key, op.clone(), true).unwrap();
        harness.run();
        let region = |harness: &Harness<'static, CirrusApp>| {
            let app = harness.state();
            app.register.as_ref().unwrap().region(&app.scene).unwrap()
        };
        assert_eq!(region(&harness).ops, std::slice::from_ref(&op));

        harness
            .get_by_label("Use the pending selection on cloud 1 (1 shape)")
            .click();
        harness.run();
        assert!(region(&harness).ops.is_empty());
    }

    /// The Refine step on the lattice clouds, aligned by the record's four
    /// corner pairs, two of them a few mm off.
    fn refine_harness(dir: &Path) -> Harness<'static, CirrusApp> {
        let (scene, octrees) = lattice_scene(dir);
        let mut harness = harness(scene);
        harness.state_mut().octrees = octrees;
        press(&mut harness, Key::R);
        for pair in registration_record(false).setup.pairs {
            let app = harness.state_mut();
            app.register_pick(hit(&app.scene, 0, pair.target));
            app.register_pick(hit(&app.scene, 1, pair.moving));
        }
        harness.run();
        harness.get_by_label("Apply to cloud 2").click();
        harness.run();
        fine(&mut harness);
        harness.get_by_role_and_label(Role::Button, "Next").click();
        harness.run();
        harness.get_by_label("Skip").click();
        harness.run();
        assert_eq!(step(&harness), Step::Refine);
        harness
    }

    /// Clicks Run; the job row shows from the next frame.
    fn run_refine(harness: &mut Harness<'static, CirrusApp>) {
        harness.get_by_role_and_label(Role::Button, "Run").click();
        harness.step();
        harness.step();
        assert_eq!(
            harness
                .state()
                .jobs
                .get(&REGISTER_JOB)
                .map(|j| j.name.as_str()),
            Some("Register cloud 2 to cloud 1")
        );
    }

    /// Runs frames until the job row is gone.
    fn wait_for_the_job(harness: &mut Harness<'static, CirrusApp>, timeout: Duration) {
        let started = Instant::now();
        while harness.state().jobs.contains_key(&REGISTER_JOB) {
            assert!(started.elapsed() < timeout, "the refine did not end");
            std::thread::sleep(Duration::from_millis(2));
            harness.step();
        }
    }

    #[test]
    fn run_refines_lattices_and_apply_is_one_undo_step() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = refine_harness(dir.path());
        run_refine(&mut harness);
        wait_for_the_job(&mut harness, Duration::from_secs(60));
        assert_eq!(step(&harness), Step::Review);
        harness.run();

        // Below the fold of the Inspector leaf.
        harness.get_by_label("Apply to cloud 2").scroll_to_me();
        harness.run();
        harness.get_by_label("Apply to cloud 2").click();
        harness.run();
        let app = harness.state();
        assert_eq!(app.scene.history.undo_len(), 2);
        assert_eq!(app.scene.registrations.len(), 1);
        let record = app.scene.registrations[0].clone();
        let (target, moving) = (&app.scene.clouds[0], &app.scene.clouds[1]);
        assert!(record.is_current(&moving.view.transform));
        let world = |c: &crate::scene::CloudState, local: [f64; 3]| {
            let offset = DVec3::from_array(c.metadata.offset);
            c.view
                .transform
                .local_to_world(DVec3::from_array(local), offset)
        };
        for [m, t] in &record.picks {
            let gap = world(moving, m.local).distance(world(target, t.local));
            assert!(gap < 0.005, "{gap}");
        }
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Applied to cloud 2. Ctrl Z undoes it.")
        );
        assert_eq!(step(&harness), Step::Clouds);

        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run();
        let app = harness.state();
        let notes = record.notes(&app.scene, &[]);
        assert!(notes.contains(&"Not current: the transform changed since".to_owned()));
    }

    #[test]
    fn ctrl_z_after_apply_undoes_it_and_leaves_the_region() {
        let mut harness = pairs_harness(&TRIANGLE);
        // On the moving cloud, which Align by pairs selects.
        let app = harness.state_mut();
        let key = app.scene.clouds[1].key;
        let corner = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let plane = plane_in_cloud(&app.scene.clouds[1], corner, 0.01).unwrap();
        app.scene
            .select(key, SelectOp::Add(LayerKind::Plane(plane)), true)
            .unwrap();
        let (selection, base) = (app.scene.selection, app.scene.clouds[1].view.transform);
        harness.run();
        harness.get_by_label("Apply to cloud 2").click();
        harness.run();
        assert_ne!(harness.state().scene.clouds[1].view.transform, base);

        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run();
        let app = harness.state();
        assert_eq!(app.scene.clouds[1].view.transform, base);
        assert!(selection.is_some());
        assert_eq!(app.scene.selection, selection);
    }

    /// A filter selection pending on cloud 1, which a region refuses.
    fn refuse_region(app: &mut CirrusApp) {
        let key = app.scene.clouds[0].key;
        let filter = cirrus_core::edits::FilterSpec::StatisticalOutlier { k: 8, n: 2.0 };
        let op = SelectOp::Add(LayerKind::Filter(filter));
        app.scene.select(key, op, false).unwrap();
    }

    /// A plane selection pending on cloud 1.
    fn select_plane(app: &mut CirrusApp) {
        let key = app.scene.clouds[0].key;
        let corner = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let plane = plane_in_cloud(&app.scene.clouds[0], corner, 0.01).unwrap();
        app.scene
            .select(key, SelectOp::Add(LayerKind::Plane(plane)), true)
            .unwrap();
    }

    #[test]
    fn undo_reads_disabled_when_it_would_do_nothing() {
        let mut harness = pairs_harness(&TRIANGLE);
        select_plane(harness.state_mut());
        assert!(!harness.state().scene.history.can_undo());
        // Outside the Region step the selection is the region and stays.
        assert_eq!(
            harness.state().command_state(Command::Undo),
            Err("Nothing to undo")
        );
        // Fine align's Region step edits it.
        fine(&mut harness);
        let app = harness.state_mut();
        select_plane(app);
        app.register.as_mut().unwrap().go(Step::Region);
        assert_eq!(harness.state().command_state(Command::Undo), Ok(()));
    }

    #[test]
    fn preview_can_be_turned_off_when_pairs_stop_solving() {
        let mut harness = pairs_harness(&TRIANGLE);
        let preview =
            |harness: &Harness<'static, CirrusApp>| harness.state().align.as_ref().unwrap().preview;
        harness.get_by_label("Preview").click();
        harness.run();
        assert!(preview(&harness));

        harness.state_mut().align.as_mut().unwrap().selected = Some(2);
        press(&mut harness, Key::Delete);
        assert_eq!(pairs(&harness), 2);
        let button = harness.get_by_role_and_label(Role::Button, "Preview");
        assert!(!button.accesskit_node().is_disabled());
        button.click();
        harness.run();
        assert!(!preview(&harness));
        assert!(harness
            .get_by_role_and_label(Role::Button, "Preview")
            .accesskit_node()
            .is_disabled());
    }

    #[test]
    fn assign_here_is_disabled_while_registering() {
        let mut harness = harness(two_cloud_scene());
        fine(&mut harness);
        let app = harness.state_mut();
        select_plane(app);
        app.scene.classes.register_histogram(&[1, 0, 1]);
        harness.run();
        harness.get_by_label("Never classified").click_secondary();
        harness.run();
        assert!(harness
            .get_by_label("Assign selection here")
            .accesskit_node()
            .is_disabled());
    }

    #[test]
    fn a_late_pick_outside_the_pairs_step_is_ignored() {
        let mut harness = pairs_harness(&TRIANGLE[..2]);
        fine(&mut harness);
        let message = harness.state().edit_tool.message.clone();
        let app = harness.state_mut();
        app.register_pick(hit(&app.scene, 0, [5.0; 3]));
        assert_eq!(pairs(&harness), 2);
        assert_eq!(harness.state().edit_tool.message, message);
    }

    #[test]
    fn del_is_refused_while_a_refine_runs() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = refine_harness(dir.path());
        harness.state_mut().register.as_mut().unwrap().selected = Some(0);
        run_refine(&mut harness);
        harness.key_press(Key::Delete);
        harness.step();
        let app = harness.state();
        assert!(app.register.as_ref().unwrap().running());
        assert_eq!(app.register.as_ref().unwrap().pairs(&app.scene).len(), 4);
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("The selection is the registration region")
        );
    }

    #[test]
    fn cancel_closes_the_job_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = refine_harness(dir.path());
        run_refine(&mut harness);
        harness.state_mut().cancel_job(REGISTER_JOB);
        assert_eq!(
            harness.state().jobs[&REGISTER_JOB].message,
            "Cancelling refine"
        );
        wait_for_the_job(&mut harness, Duration::from_secs(60));
        assert_eq!(
            harness.state().edit_tool.message.as_deref(),
            Some("Refine cancelled.")
        );
        assert_eq!(step(&harness), Step::Refine);
    }

    #[test]
    fn closing_a_pair_cloud_ends_session_and_job() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = refine_harness(dir.path());
        run_refine(&mut harness);
        let key = harness.state().scene.clouds[0].key;
        harness.state_mut().scene.remove_cloud(key);
        harness.step();
        let app = harness.state();
        assert!(app.register.is_none());
        assert!(!app.jobs.contains_key(&REGISTER_JOB));
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Registration ended: cloud 1 was closed.")
        );
    }

    /// Lands `refinement` on the triangle pairs and shows Review.
    fn finish(harness: &mut Harness<'static, CirrusApp>, refinement: Refinement) {
        let app = harness.state_mut();
        let session = app.register.as_mut().unwrap();
        let setup = session.setup(&app.scene).unwrap();
        session.finished(setup, session.eligibility(&app.scene), refinement);
        harness.run();
    }

    /// Review of the triangle pairs after the record's refine, as `edit` changes it.
    fn review_harness(edit: impl FnOnce(&mut Refinement)) -> Harness<'static, CirrusApp> {
        let mut harness = fine_harness(&TRIANGLE);
        let mut refinement = registration_record(true).refinement.unwrap();
        edit(&mut refinement);
        finish(&mut harness, refinement);
        harness
    }

    fn worse(r: &mut Refinement) {
        r.offered = Which::Pairs;
        r.quality_refined.score = r.quality_pairs.score + 0.0005;
        let refusal = format!(
            "Refine made the fit worse (score {} mm to {} mm). Keeping the current alignment.",
            mm(r.quality_pairs.score),
            mm(r.quality_refined.score)
        );
        r.warnings.push(refusal.clone());
        r.refusal = Some(refusal);
    }

    fn apply(harness: &Harness<'static, CirrusApp>) -> bool {
        !harness
            .get_by_role_and_label(Role::Button, "Apply to cloud 2")
            .accesskit_node()
            .is_disabled()
    }

    #[test]
    fn review_shows_a_rejected_refine() {
        let harness = review_harness(|r| {
            r.offered = Which::Pairs;
            r.refusal = Some("Refusal worded anyhow.".to_owned());
            r.warnings = vec![
                "Refusal worded anyhow.".to_owned(),
                "Weak along X.".to_owned(),
            ];
        });
        harness.get_by_label("Refusal worded anyhow.");
        harness.get_by_label("! Weak along X.");
        assert!(harness.query_by_label("! Refusal worded anyhow.").is_none());
        assert_eq!(harness.get_all_by_label("Before").count(), 2);
        assert!(harness
            .get_by_label("Refined result")
            .accesskit_node()
            .is_disabled());
        assert!(!apply(&harness));
    }

    #[test]
    fn review_applies_only_a_refined_result() {
        let harness = review_harness(worse);
        assert!(!apply(&harness));

        let mut harness = review_harness(|r| r.offered = Which::Refined);
        assert!(apply(&harness));
        // Below the fold of the Inspector leaf.
        harness.get_by_label("Apply to cloud 2").scroll_to_me();
        harness.run();
        harness.get_by_label("Apply to cloud 2").click();
        harness.run();
        let scene = &harness.state().scene;
        assert_eq!(scene.registrations[0].applied, Which::Refined);
        assert_eq!(scene.steps(2).last().unwrap().source, StepSource::Fine);
    }

    #[test]
    fn stale_refine_disables_apply() {
        let mut harness = review_harness(|r| r.offered = Which::Refined);
        let go = |harness: &mut Harness<'static, CirrusApp>, to| {
            harness.state_mut().register.as_mut().unwrap().go(to);
            harness.run();
        };
        go(&mut harness, Step::Refine);
        harness.get_by_label("Keep vertical axis").click();
        harness.run();
        go(&mut harness, Step::Review);
        harness.get_by_label(
            "Refine is out of date: the clouds, region, options or visible points changed since it ran.",
        );
        assert!(!apply(&harness));
        assert_eq!(harness.state().scene.registrations.len(), 1);
    }

    #[test]
    fn refine_step_offers_anchors() {
        let mut harness = fine_harness(&TRIANGLE);
        harness
            .state_mut()
            .register
            .as_mut()
            .unwrap()
            .go(Step::Refine);
        harness.run();
        assert!(harness.query_by_label_contains("Skip refine").is_none());
        let held = harness.get_by_role_and_label(Role::CheckBox, "Hold 3 point pairs as anchors");
        assert_eq!(held.accesskit_node().toggled(), Some(Toggled::True));
        held.click();
        harness.run();
        assert!(!harness.state().register.as_ref().unwrap().anchors);

        let mut harness = self::harness(two_cloud_scene());
        fine(&mut harness);
        harness
            .state_mut()
            .register
            .as_mut()
            .unwrap()
            .go(Step::Refine);
        harness.run();
        let off = harness.get_by_role_and_label(Role::CheckBox, "Hold point pairs as anchors");
        assert!(off.accesskit_node().is_disabled());
    }

    #[test]
    fn colour_by_residual_installs_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = refine_harness(dir.path());
        run_refine(&mut harness);
        wait_for_the_job(&mut harness, Duration::from_secs(60));
        harness.run();

        let moving = harness.state().scene.clouds[1].key;
        let shown = |harness: &Harness<'static, CirrusApp>| {
            let app = harness.state();
            app.register.as_ref().unwrap().shown(&app.scene).unwrap()
        };
        let residual_shown = |harness: &Harness<'static, CirrusApp>| harness.state().residual_shown;
        assert_eq!(residual_shown(&harness), Some((moving, shown(&harness))));
        let checkbox = harness.get_by_role_and_label(Role::CheckBox, "Colour by residual");
        assert_eq!(checkbox.accesskit_node().toggled(), Some(Toggled::True));
        harness.get_by_label("grey: no value or beyond the range");
        // Show = Target hides the moving cloud, and so its legend.
        let set_show = |harness: &mut Harness<'static, CirrusApp>, show| {
            harness.state_mut().register.as_mut().unwrap().show = show;
            harness.run();
        };
        set_show(&mut harness, Show::Target);
        assert!(harness
            .query_by_label("grey: no value or beyond the range")
            .is_none());
        set_show(&mut harness, Show::Both);
        harness.get_by_label("grey: no value or beyond the range");
        let range = harness
            .get_by_label_contains(" mm … +")
            .accesskit_node()
            .value()
            .unwrap();
        assert!(range.starts_with('−'), "{range}");

        // Each flip of the shown result recomputes the map.
        let solve = {
            let app = harness.state();
            app.register.as_ref().unwrap().start(&app.scene).unwrap()
        };
        harness.state_mut().register.as_mut().unwrap().which = Which::Pairs;
        harness.run();
        assert_eq!(residual_shown(&harness), Some((moving, solve.transform)));

        harness.get_by_label("Colour by residual").click();
        harness.run();
        assert_eq!(residual_shown(&harness), None);
        assert!(harness
            .query_by_label("grey: no value or beyond the range")
            .is_none());
        harness.get_by_label("Colour by residual").click();
        harness.run();
        assert!(residual_shown(&harness).is_some());

        press(&mut harness, Key::Escape);
        assert_eq!(residual_shown(&harness), None);
        fine(&mut harness);
        assert!(residual_shown(&harness).is_some());

        // Apply takes the refined result only.
        harness.state_mut().register.as_mut().unwrap().which = Which::Refined;
        harness.run();
        // Below the fold of the Inspector leaf.
        harness.get_by_label("Apply to cloud 2").scroll_to_me();
        harness.run();
        harness.get_by_label("Apply to cloud 2").click();
        harness.run();
        assert_eq!(residual_shown(&harness), None);
    }

    #[test]
    fn show_bar_stays_under_floating_windows() {
        let mut harness = review_harness(|_| {});
        let app = harness.state_mut();
        let ctx = egui::Context::default();
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let at = viewport.center_top() + egui::vec2(0.0, crate::theme::VIEWPORT_INSET + 10.0);
        let bar = egui::Id::new("register_show");
        let frame = |app: &mut CirrusApp, window: bool| {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |_| {});
                app.show_control(ctx, viewport);
                if window {
                    egui::Window::new("probe")
                        .fixed_pos(egui::Pos2::ZERO)
                        .show(ctx, |ui| ui.allocate_space(egui::vec2(700.0, 200.0)));
                }
            });
        };
        let top = || ctx.layer_id_at(at).unwrap().id;
        frame(app, false);
        frame(app, false);
        assert_eq!(top(), bar, "the bar is over the viewport");
        frame(app, true);
        frame(app, true);
        // What a click on the bar does.
        let layer = ctx
            .memory(|m| m.areas().visible_layer_ids())
            .into_iter()
            .find(|layer| layer.id == bar)
            .unwrap();
        ctx.move_to_top(layer);
        frame(app, true);
        assert_eq!(top(), egui::Id::new("probe"));
    }

    /// The chart tabs of the open Charts panel, left to right.
    fn tabs(harness: &Harness<'static, CirrusApp>) -> Vec<&'static str> {
        ["Convergence", "Overlap", "Residuals", "Pairs", "Scale"]
            .into_iter()
            .filter(|title| {
                harness
                    .query_by_role_and_label(Role::Button, title)
                    .is_some()
            })
            .collect()
    }

    #[test]
    fn draft_report_needs_a_session() {
        let mut harness = fine_harness(&TRIANGLE);
        harness
            .state_mut()
            .register
            .as_mut()
            .unwrap()
            .go(Step::Review);
        harness.run();
        let folder = tempfile::tempdir().unwrap();
        harness
            .state_mut()
            .save_registration_report(DRAFT, folder.path());
        assert_eq!(harness.state().transient_error, None);
        let text = std::fs::read_to_string(folder.path().join("report.md")).unwrap();
        assert!(text.contains("not applied yet"), "{text}");
        assert!(text.contains("cloud 2"), "{text}");

        // A region that is refused leaves no report.
        refuse_region(harness.state_mut());
        let unsolved = tempfile::tempdir().unwrap();
        harness
            .state_mut()
            .save_registration_report(DRAFT, unsolved.path());
        let error = harness.state().transient_error.clone().unwrap();
        assert!(error.starts_with("Report not saved: "), "{error}");
        assert_eq!(std::fs::read_dir(unsolved.path()).unwrap().count(), 0);

        harness.state_mut().register = None;
        let empty = tempfile::tempdir().unwrap();
        harness
            .state_mut()
            .save_registration_report(DRAFT, empty.path());
        assert_eq!(
            harness.state().transient_error.as_deref(),
            Some("Report not saved: the registration session has ended.")
        );
        assert_eq!(std::fs::read_dir(empty.path()).unwrap().count(), 0);
    }

    fn charts_tab(harness: &Harness<'static, CirrusApp>) -> Option<SurfaceIndex> {
        let found = harness.state().dock.find_tab(&Panel::Charts);
        found.map(|(surface, ..)| surface)
    }

    #[test]
    fn charts_window_follows_the_session() {
        let mut harness = fine_harness(&TRIANGLE);
        harness
            .state_mut()
            .register
            .as_mut()
            .unwrap()
            .go(Step::Review);
        harness.run();
        assert!(tabs(&harness).is_empty());
        harness.get_by_label("Charts…").click();
        harness.run();
        assert!(charts_tab(&harness).is_some_and(|surface| !surface.is_main()));
        assert_eq!(tabs(&harness), ["Pairs"]);

        finish(&mut harness, registration_record(true).refinement.unwrap());
        assert_eq!(
            tabs(&harness),
            ["Convergence", "Overlap", "Residuals", "Pairs", "Scale"]
        );
        for title in tabs(&harness) {
            harness.get_by_role_and_label(Role::Button, title).click();
            harness.run();
            assert_eq!(harness.state().charts.as_deref(), Some(title));
        }

        // A stale refinement is not charted.
        let session = harness.state_mut().register.as_mut().unwrap();
        session.params.keep_vertical = !session.params.keep_vertical;
        harness.run();
        assert_eq!(tabs(&harness), ["Pairs"]);

        // Closing the tab clears the charts.
        harness.get_by_label("Charts").click_secondary();
        harness.run();
        harness.get_by_label("Close").click();
        harness.run();
        assert!(harness.state().charts.is_none());
        assert_eq!(charts_tab(&harness), None);

        // Esc leaves the tool and the panel open.
        harness.get_by_label("Charts…").click();
        harness.run();
        press(&mut harness, Key::Escape);
        assert!(harness.state().charts.is_some());
        assert!(charts_tab(&harness).is_some());
        assert_eq!(harness.state().tool, Tool::Navigate);

        refuse_region(harness.state_mut());
        harness.run();
        assert!(harness.state().charts.is_none());
        assert_eq!(charts_tab(&harness), None);
    }

    #[test]
    fn live_session_wins_over_the_row() {
        use crate::app::results_panel::ResultRow;
        let mut harness = review_harness(|_| {});
        let app = harness.state_mut();
        app.scene.registrations = vec![registration_record(true)];
        app.results_selected = vec![ResultRow::Registration(app.scene.registrations[0].id)];
        let live = app.session_charts();
        assert!(live.is_some());
        assert_eq!(app.shown_charts(), live);
    }

    #[test]
    fn reset_layout_after_closing_everything() {
        let mut harness = review_harness(|_| {});
        harness.get_by_label("Charts…").click();
        harness.run();
        press(&mut harness, Key::Escape);
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        for panel in &Panel::MENU[..7] {
            app.run_command(&ctx, Command::TogglePanel(*panel));
        }
        app.run_command(&ctx, Command::TogglePanelIcons);
        harness.run();
        let dock = &harness.state().dock;
        assert_eq!(dock.main_surface().num_tabs(), 0);
        assert!(charts_tab(&harness).is_some_and(|surface| !surface.is_main()));

        harness.state_mut().run_command(&ctx, Command::ResetLayout);
        harness.run();
        let tabs = |dock: &DockState<Panel>| {
            dock.iter_all_tabs()
                .map(|(at, tab)| (at, *tab))
                .collect::<Vec<_>>()
        };
        let app = harness.state();
        assert_eq!(tabs(&app.dock), tabs(&default_dock()));
        assert_eq!(app.dock.surfaces_count(), 1);
        assert!(!app.dock_icons);
    }

    #[test]
    #[ignore]
    fn snapshot_dock_floating_collapsed() {
        let mut harness = review_harness(|_| {});
        harness.get_by_label("Charts…").click();
        harness.run();
        // The collapse button sits at the left of each leaf's tab bar.
        let collapse = |harness: &mut Harness<'static, CirrusApp>, rect: egui::Rect| {
            let at = rect.left_top() + egui::vec2(12.0, 14.0);
            harness.event(egui::Event::PointerMoved(at));
            for pressed in [true, false] {
                harness.event(egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
            harness.run();
        };
        let leaf = |harness: &Harness<'static, CirrusApp>, panel| {
            let (surface, node, _) = harness.state().dock.find_tab(&panel).unwrap();
            harness.state().dock[surface][node].rect().unwrap()
        };
        let charts = leaf(&harness, Panel::Charts);
        collapse(&mut harness, charts);
        let classes = leaf(&harness, Panel::Classes);
        collapse(&mut harness, classes);
        harness.snapshot_options(
            "dock_floating_collapsed",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn refine_step_plots_the_log() {
        let mut harness = fine_harness(&TRIANGLE);
        let session = |harness: &mut Harness<'static, CirrusApp>| {
            harness
                .state_mut()
                .register
                .as_mut()
                .unwrap()
                .go(Step::Refine);
            harness.run();
        };
        session(&mut harness);
        let legend = |harness: &Harness<'static, CirrusApp>, name| {
            harness
                .query_by_role_and_label(Role::CheckBox, name)
                .is_some()
        };
        assert!(!legend(&harness, "RMSE") && !legend(&harness, "Threshold"));

        let log = registration_record(true).refinement.unwrap().log;
        harness.state_mut().register.as_mut().unwrap().log = log;
        harness.run();
        assert!(legend(&harness, "RMSE") && legend(&harness, "Threshold"));
    }

    #[test]
    #[ignore]
    fn snapshot_register_charts() {
        let mut harness = review_harness(|_| {});
        harness.get_by_label("Charts…").click();
        harness.run();
        harness.snapshot_options(
            "register_charts",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_register_refine_log() {
        let mut harness = fine_harness(&TRIANGLE);
        let app = harness.state_mut();
        let session = app.register.as_mut().unwrap();
        session.go(Step::Refine);
        session.log = registration_record(true).refinement.unwrap().log;
        harness.run();
        // The plot sizes its axes over a few frames.
        for _ in 0..5 {
            harness.step();
        }
        harness.snapshot_options(
            "register_refine_log",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_register_refine() {
        let mut harness = fine_harness(&TRIANGLE);
        harness
            .state_mut()
            .register
            .as_mut()
            .unwrap()
            .go(Step::Refine);
        harness.run();
        harness.get_by_label("Advanced").click();
        harness.run();
        harness.snapshot_options(
            "register_refine",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_register_review() {
        let mut harness = review_harness(|_| {});
        harness.snapshot_options(
            "register_review",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_register_review_rejected() {
        let mut harness = review_harness(worse);
        harness.snapshot_options(
            "register_review_rejected",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_register_pairs() {
        let mut harness = pairs_harness(&TRIANGLE[..2]);
        let app = harness.state_mut();
        app.register_pick(hit(&app.scene, 0, TRIANGLE[2]));
        harness.run();
        harness.snapshot_options(
            "register_pairs",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_register_region() {
        let mut harness = fine_harness(&TRIANGLE);
        let app = harness.state_mut();
        select_plane(app);
        app.register.as_mut().unwrap().go(Step::Region);
        harness.run();
        harness.snapshot_options(
            "register_region",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_register_clouds() {
        let mut harness = harness(two_cloud_scene());
        fine(&mut harness);
        harness.snapshot_options(
            "register_clouds",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }
}
