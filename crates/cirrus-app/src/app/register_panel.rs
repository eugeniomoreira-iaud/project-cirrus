//! The Register tool: its panel, step bar, Show control and frame-loop glue.

use eframe::egui;
use egui_phosphor::regular as icons;

use super::panels::view_bar_style;
use super::{CirrusApp, Tool};
use crate::register_tool::{Session, Show, Step};
use crate::registration::utc_date;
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
        if session.step == Step::Clouds {
            self.clouds_step(ui);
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
    use eframe::egui::{accesskit::Role, Key};
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;
    use glam::DVec3;

    use crate::app::{CirrusApp, Tool};
    use crate::register_tool::{Show, Step};
    use crate::registration::RecordCloud;
    use crate::scene::tests::{cloud, two_cloud_scene};
    use crate::scene::{plane_in_cloud, Scene};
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
