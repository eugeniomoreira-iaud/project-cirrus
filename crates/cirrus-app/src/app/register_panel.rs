//! The Register tool: its panel, step bar, Show control and frame-loop glue.

use cirrus_core::register::{Pair, PairSolve, Similarity};
use cirrus_render::PickHit;
use eframe::egui;
use egui_phosphor::regular as icons;
use glam::DVec3;

use super::panels::view_bar_style;
use super::{CirrusApp, Tool};
use crate::register_tool::{self, pick_sigma, Session, Show, Step};
use crate::registration::{mm, utc_date};
use crate::scene::ppm_text;
use crate::theme;

/// Diameter of a step bar number.
const STEP_DISC: f32 = 16.0;

impl CirrusApp {
    /// Starts a session unless one is kept, and selects its target so the
    /// selection tools act on it.
    pub(super) fn start_register(&mut self) {
        if self.register.is_none() {
            self.register = Session::new(&self.scene);
        }
        self.select_register_target();
    }

    fn select_register_target(&mut self) {
        let Some(target) = self.register.as_ref().map(|s| s.target) else {
            return;
        };
        let key = self
            .scene
            .clouds
            .iter()
            .find(|c| c.persistent_cloud_id == target)
            .map(|c| c.key);
        if key.is_some() && self.scene.selected_cloud != key {
            self.scene.commit_preview();
            self.scene.selected_cloud = key;
        }
    }

    pub(super) fn register_hint(&self) -> String {
        let Some(session) = &self.register else {
            return "Open two clouds first".to_owned();
        };
        match session.step {
            Step::Clouds => "Choose the cloud to align and the cloud to align it to".to_owned(),
            Step::Pairs => match session.awaiting() {
                Some(n) => format!("Click the match for pair {n} · Esc cancels"),
                None => {
                    "Click a target point, then the same feature on the moving cloud".to_owned()
                }
            },
            Step::Region => {
                "Left drag draws a lasso on the target · Shift adds · Alt subtracts".to_owned()
            }
            Step::Refine if session.running() => "Refining · Cancel stops it".to_owned(),
            Step::Refine => "Run refines the pair result on the shared part".to_owned(),
            Step::Review => "Apply moves the cloud as one undo step".to_owned(),
        }
    }

    /// Replaces the Inspector while the tool is active.
    pub(super) fn register_panel(&mut self, ui: &mut egui::Ui) {
        let Some(session) = &self.register else {
            ui.label(egui::RichText::new("Open two clouds first").color(theme::INK_3));
            return;
        };
        match session.step {
            Step::Clouds => self.clouds_step(ui),
            Step::Pairs => self.pairs_step(ui),
            Step::Region => self.region_step(ui),
            Step::Refine | Step::Review => {}
        }
    }

    /// Feeds a viewport pick to the session; the status line says what it did.
    pub(super) fn register_pick(&mut self, hit: Option<PickHit>) {
        let Some(session) = &mut self.register else {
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

    /// The pair rows, the solve's options and its quality; a row click
    /// selects (or deselects) its pair.
    fn pairs_step(&mut self, ui: &mut egui::Ui) {
        let Some(session) = &self.register else {
            return;
        };
        let scene = &self.scene;
        let solve = session.solve(scene);
        let complete = session.pairs(scene);
        let refined = session.refined(scene).map(|r| r.refined);
        caps_header(ui, "Point pairs", "3 needed, 4+ better");

        let mut clicked = None;
        let mut rows = complete.iter().enumerate();
        for (index, picks) in session.pairs.iter().enumerate() {
            let selected = session.selected == Some(index);
            let n = index + 1;
            let both = picks.target.is_some() && picks.moving.is_some();
            let row = match both.then(|| rows.next()).flatten() {
                Some((j, pair)) => pair_row(ui, n, selected, j, pair, &solve, refined),
                None => ui.selectable_label(
                    selected,
                    theme::mono(format!("{n}  pick…"), theme::CHROME_TEXT),
                ),
            };
            if row.clicked() {
                clicked = Some(index);
            }
        }

        let (mut keep_vertical, mut estimate_scale) =
            (session.params.keep_vertical, session.params.estimate_scale);
        let implied = |ui: &mut egui::Ui, text: String| {
            ui.label(egui::RichText::new(text).color(theme::INK_3));
        };
        ui.checkbox(&mut keep_vertical, "Keep vertical axis (no tilt)");
        if let Ok(s) = &solve {
            implied(ui, format!("Pairs imply tilt {:.2}°", s.implied_tilt_deg));
        }
        ui.checkbox(&mut estimate_scale, "Estimate scale");
        if let Ok(s) = &solve {
            let scale = s.implied_scale;
            implied(
                ui,
                format!("Pairs imply scale {scale:.4} ({})", ppm_text(scale)),
            );
        }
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
        let (mut preview, mut next) = (false, false);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                next = ui
                    .add_enabled(solve.is_ok(), theme::primary_button("Next"))
                    .clicked();
                preview = ui
                    .add_enabled(
                        solve.is_ok(),
                        egui::Button::selectable(session.preview, "Preview"),
                    )
                    .clicked();
            });
        });

        let session = self.register.as_mut().expect("checked above");
        if let Some(index) = clicked {
            session.selected = (session.selected != Some(index)).then_some(index);
        }
        session.params.keep_vertical = keep_vertical;
        session.params.estimate_scale = estimate_scale;
        session.preview ^= preview;
        if next {
            session.go(Step::Region);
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
        let (Some(session), Some(reference)) = (&self.register, self.scene.reference_id()) else {
            return;
        };
        let scene = &self.scene;
        let (moving, target) = (session.moving, session.target);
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
        ui.label(theme::label_caps("Clouds"));
        ui.add_enabled_ui(!session.running(), |ui| {
            egui::Grid::new("register_clouds")
                .num_columns(2)
                .show(ui, |ui| {
                    cloud_combo(ui, "Reference", &mut new_reference, &ids, &entry);
                    cloud_combo(ui, "Align", &mut new_moving, &align, &entry);
                    cloud_combo(ui, "To", &mut new_target, &to, &entry);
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
        let mut next = false;
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                next = ui
                    .add_enabled(
                        !session.running(),
                        theme::primary_button("Next: pick pairs"),
                    )
                    .clicked();
            });
        });

        let session = self.register.as_mut().expect("checked above");
        if next {
            session.go(Step::Pairs);
        }
        if new_reference != reference {
            self.scene.set_reference(new_reference);
            // The reference never moves: the old target takes its place.
            if moving == new_reference {
                session.set_clouds(target, new_reference);
            }
        } else if new_moving != moving {
            let target = if new_moving == target {
                reference
            } else {
                target
            };
            session.set_clouds(new_moving, target);
        } else if new_target != target {
            session.set_clouds(moving, new_target);
        } else {
            return;
        }
        self.select_register_target();
    }

    /// `Clouds · Pairs · Region (optional) · Refine · Review`: the current
    /// step filled, done steps ticked; a click goes to a step that can be entered.
    pub(super) fn step_bar(&mut self, ui: &mut egui::Ui) {
        let Some(session) = &self.register else {
            return;
        };
        let mut go = None;
        for (index, step) in Step::ALL.into_iter().enumerate() {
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

    /// Both, Target or Moving and the Tint switch, at the viewport's top centre.
    pub(super) fn show_control(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        let Some(session) = self
            .register
            .as_mut()
            .filter(|_| self.tool == Tool::Register)
        else {
            return;
        };
        let mut show = session.show;
        egui::Area::new(egui::Id::new("register_show"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(viewport.center_top() + egui::vec2(0.0, theme::VIEWPORT_INSET))
            .movable(false)
            .show(ctx, |ui| {
                theme::view_bar_frame().show(ui, |ui| {
                    view_bar_style(ui);
                    ui.horizontal(|ui| {
                        for (mode, name) in [
                            (Show::Both, "Both"),
                            (Show::Target, "Target"),
                            (Show::Moving, "Moving"),
                        ] {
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

    /// Switches the Show mode with its own camera, fitting a mode seen first.
    pub(super) fn register_show(&mut self, show: Show) {
        let Some(session) = &mut self.register else {
            return;
        };
        if session.set_show(show, &mut self.scene.camera) {
            self.register_fit();
        }
    }

    /// Fits the clouds the Show mode draws.
    pub(super) fn register_fit(&mut self) {
        if let Some(bounds) = self
            .register
            .as_ref()
            .and_then(|s| s.shown_bounds(&self.scene))
        {
            self.scene.fit(bounds, self.viewport);
        }
    }

    /// Esc cancels the pick in progress, else leaves the tool; the pending
    /// selection stays as the region.
    pub(super) fn register_escape(&mut self) {
        if !self.register.as_mut().is_some_and(Session::cancel_pick) {
            self.set_tool(Tool::Navigate);
        }
    }

    /// Ends the session when a cloud of the pair was closed, keeps the
    /// reference out of the moving slot, and, while the tool is active, starts
    /// a session when none is kept and two clouds are open.
    pub(super) fn poll_register(&mut self) {
        if let Some(session) = &mut self.register {
            if let Some(name) = session.closed(&self.scene) {
                self.register = None;
                self.edit_tool.message = Some(format!("Registration ended: {name} was closed."));
            } else if self.scene.reference_id() == Some(session.moving) {
                // The reference never moves, whichever way it was chosen: the
                // old target takes its place, as in the Reference combo.
                session.cancel();
                session.set_clouds(session.target, session.moving);
                session.go(Step::Clouds);
                if self.tool == Tool::Register {
                    self.select_register_target();
                }
            }
        }
        // Not while a scene replacement is closing the old clouds.
        if self.tool == Tool::Register && self.register.is_none() && self.replacing.is_none() {
            self.start_register();
        }
    }
}

/// A section's caps label with its note on the right.
fn caps_header(ui: &mut egui::Ui, caps: &str, note: &str) {
    ui.horizontal(|ui| {
        ui.label(theme::label_caps(caps));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(note).color(theme::INK_3));
        });
    });
}

/// A complete pair's row: its number, error and error after refine, the
/// points on hover, and a flag when the solve doubts the pair.
fn pair_row(
    ui: &mut egui::Ui,
    n: usize,
    selected: bool,
    j: usize,
    pair: &Pair,
    solve: &Result<PairSolve, String>,
    refined: Option<Similarity>,
) -> egui::Response {
    let millimetres = |metres| format!("{} mm", mm(metres));
    let error = solve
        .as_ref()
        .map_or("—".to_owned(), |s| millimetres(s.errors[j]));
    let after = refined.map_or("—".to_owned(), |r| {
        let moved = DVec3::from_array(r.apply(pair.moving));
        millimetres(moved.distance(DVec3::from_array(pair.target)))
    });
    let ([tx, ty, tz], [mx, my, mz]) = (pair.target, pair.moving);
    ui.horizontal(|ui| {
        let text = theme::mono(format!("{n}  {error}  {after}"), theme::CHROME_TEXT);
        let row = ui.selectable_label(selected, text).on_hover_text(format!(
            "Target {tx:.2} {ty:.2} {tz:.2} · Moving {mx:.2} {my:.2} {mz:.2}"
        ));
        if solve.as_ref().is_ok_and(|s| s.flagged[j]) {
            ui.label(egui::RichText::new("Check this pair").color(theme::ERROR));
        }
        row
    })
    .inner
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
    use cirrus_core::edits::{LayerKind, SelectOp};
    use cirrus_render::{PickHit, PointRef};
    use eframe::egui::{accesskit::Role, Key};
    use egui_kittest::kittest::{NodeT, Queryable};
    use egui_kittest::Harness;
    use glam::DVec3;

    use crate::app::{CirrusApp, Tool};
    use crate::register_tool::{Show, Step};
    use crate::registration::RecordCloud;
    use crate::scene::tests::{cloud, two_cloud_scene};
    use crate::scene::{plane_in_cloud, Scene};
    use crate::scene_file::{snapshot, TransformDto};
    use crate::test_support::registration_record;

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

    fn step(harness: &Harness<'static, CirrusApp>) -> Step {
        harness.state().register.as_ref().unwrap().step
    }

    #[test]
    fn r_needs_two_clouds() {
        let mut scene = two_cloud_scene();
        scene.clouds.pop();
        let mut harness = harness(scene);
        press(&mut harness, Key::R);
        let app = harness.state();
        assert_eq!(app.tool, Tool::Navigate);
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Register needs two clouds")
        );
    }

    #[test]
    fn r_opens_the_clouds_step_and_resumes() {
        let mut harness = harness(two_cloud_scene());
        press(&mut harness, Key::R);
        harness.get_by_label("CLOUDS");
        assert!(harness.query_by_label("Info").is_none());
        let target = harness.state().scene.clouds[0].key;
        assert_eq!(harness.state().scene.selected_cloud, Some(target));

        harness.get_by_label("Next: pick pairs").click();
        harness.run();
        assert_eq!(step(&harness), Step::Pairs);
        press(&mut harness, Key::Escape);
        assert_eq!(harness.state().tool, Tool::Navigate);
        harness.get_by_label("Info");
        press(&mut harness, Key::R);
        assert_eq!(step(&harness), Step::Pairs);
    }

    #[test]
    fn clouds_step_warns_about_chains_and_old_records() {
        let mut scene = two_cloud_scene();
        scene.clouds.push(cloud(3, 1.0, 3.0, Vec::new()));
        let mut record = registration_record(true);
        record.target = RecordCloud::of(&scene.clouds[2]);
        scene.add_registration(record);
        scene.selected_cloud = Some(scene.clouds[1].key);
        let mut harness = harness(scene);
        press(&mut harness, Key::R);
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
        assert_eq!(app.scene.selected_cloud, Some(app.scene.clouds[1].key));
    }

    #[test]
    fn tab_cycles_show() {
        let mut harness = harness(two_cloud_scene());
        press(&mut harness, Key::R);
        for want in [Show::Target, Show::Moving, Show::Both] {
            press(&mut harness, Key::Tab);
            assert_eq!(harness.state().register.as_ref().unwrap().show, want);
        }
    }

    #[test]
    fn del_and_enter_leave_the_region_alone() {
        let mut scene = two_cloud_scene();
        let key = scene.clouds[0].key;
        scene.selected_cloud = Some(key);
        let corner = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let plane = plane_in_cloud(&scene.clouds[0], corner, 0.01).unwrap();
        scene
            .select(key, SelectOp::Add(LayerKind::Plane(plane)), true)
            .unwrap();
        let selection = scene.selection;
        let mut harness = harness(scene);
        let layers = harness.state().scene.edits.layers().len();
        press(&mut harness, Key::R);
        press(&mut harness, Key::Delete);
        assert_eq!(
            harness.state().edit_tool.message.as_deref(),
            Some("Select a pair first")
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
        press(&mut harness, Key::R);
        press(&mut harness, Key::Enter);
        assert_eq!(
            harness.state().edit_tool.message.as_deref(),
            Some("The selection is the registration region")
        );
    }

    #[test]
    fn the_reference_never_becomes_the_moving_cloud() {
        let mut harness = harness(two_cloud_scene());
        press(&mut harness, Key::R);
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
        press(&mut harness, Key::R);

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

    /// The Pairs step of `two_cloud_scene` with `targets` picked.
    fn pairs_harness(targets: &[[f64; 3]]) -> Harness<'static, CirrusApp> {
        let mut harness = harness(two_cloud_scene());
        press(&mut harness, Key::R);
        harness.get_by_label("Next: pick pairs").click();
        harness.run();
        pick_pairs(&mut harness, targets);
        harness
    }

    fn pairs(harness: &Harness<'static, CirrusApp>) -> usize {
        harness.state().register.as_ref().unwrap().pairs.len()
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
        harness.get_by_label("1  —  —");
        harness.get_by_label("2  —  —");
        assert!(harness.query_by_label_contains("Pair RMSE").is_none());

        pick_pairs(&mut harness, &TRIANGLE[2..]);
        harness.get_by_label("3  0.0 mm  —");
        harness.get_by_label_contains("Pair RMSE 0.0 mm · pick precision ±707.1 mm");
        harness.get_by_label_contains("Pairs imply tilt 0.00°");
        let next = harness.get_by_role_and_label(Role::Button, "Next");
        assert!(!next.accesskit_node().is_disabled());
        next.click();
        harness.run();
        assert_eq!(step(&harness), Step::Region);
    }

    #[test]
    fn del_removes_the_selected_pair_and_esc_cancels_a_pick() {
        let mut harness = pairs_harness(&TRIANGLE);
        harness.get_by_label("2  0.0 mm  —").click();
        harness.run();
        assert_eq!(harness.state().register.as_ref().unwrap().selected, Some(1));
        press(&mut harness, Key::Delete);
        assert_eq!(pairs(&harness), 2);

        let app = harness.state_mut();
        app.register_pick(hit(&app.scene, 0, [5.0; 3]));
        harness.run();
        assert_eq!(pairs(&harness), 3);
        harness.get_by_label("3  pick…");
        press(&mut harness, Key::Escape);
        assert_eq!(harness.state().tool, Tool::Register);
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
        app.register
            .as_ref()
            .unwrap()
            .display(&app.scene, &mut views);
        let offset = DVec3::from_array(app.scene.clouds[1].metadata.offset);
        let local = DVec3::new(0.3, -0.2, 0.7);
        let shift =
            views[1].transform.local_to_world(local, offset) - base.local_to_world(local, offset);
        assert!(shift.distance(DVec3::new(-0.5, 0.0, 0.0)) < 1e-9, "{shift}");
        assert_eq!(app.scene.clouds[1].view.transform, base);
        let saved = snapshot(&app.scene, &[], app.edl);
        assert_eq!(saved.clouds[1].transform, TransformDto::from(&base));
    }

    #[test]
    fn region_step_uses_the_targets_selection() {
        let mut harness = harness(two_cloud_scene());
        press(&mut harness, Key::R);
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
        let mut harness = pairs_harness(&TRIANGLE);
        let app = harness.state_mut();
        let key = app.scene.clouds[0].key;
        let corner = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let plane = plane_in_cloud(&app.scene.clouds[0], corner, 0.01).unwrap();
        app.scene
            .select(key, SelectOp::Add(LayerKind::Plane(plane)), true)
            .unwrap();
        harness.get_by_role_and_label(Role::Button, "Next").click();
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
        press(&mut harness, Key::R);
        harness.snapshot_options(
            "register_clouds",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }
}
