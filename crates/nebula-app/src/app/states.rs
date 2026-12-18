//! Welcome and first-conversion cards over an empty viewport (design-system section 11).

use eframe::egui;
use egui_phosphor::regular as icons;

use super::panels::{icon_button, lockup, progress_bar};
use super::{DialogKind, NebulaApp};
use crate::commands::Command;
use crate::open_jobs::{OpenErrorKind, OpenRequest};
use crate::theme;

/// Start and end (0 to 1) of the sliding segment of an indeterminate bar.
pub(super) fn indeterminate_span(time: f64) -> (f32, f32) {
    let start = (time / theme::INDETERMINATE_PERIOD).fract() as f32 * 0.7;
    (start, start + 0.3)
}

impl NebulaApp {
    /// The error toast, then the card centred in the viewport `area`: Welcome when
    /// nothing is open or loading, first-conversion progress while the first cloud
    /// builds its cache. A startup error shows in the viewport instead of a card.
    pub(super) fn state_cards(&mut self, ctx: &egui::Context, area: egui::Rect) {
        self.error_toast(ctx, area);
        if !self.scene.clouds.is_empty() || self.startup_error.is_some() {
            return;
        }
        // The export and the refine are not first conversions.
        let first_open = self.jobs.iter().find(|(id, _)| **id < super::CLUTTER_JOB);
        let job = first_open.map(|(id, status)| {
            (
                *id,
                status.name.clone(),
                status.fraction,
                status.message.clone(),
                // Only a source file builds a cache; a converted folder just opens.
                matches!(
                    self.submitted_requests.get(id),
                    Some(OpenRequest::Source { .. })
                ),
            )
        });
        let welcome = job.is_none()
            && self.unresolved_clouds.is_empty()
            && self.scene_load.is_none()
            && self.replacing.is_none();
        if job.is_none() && !welcome {
            return;
        }
        let mut cancel = None;
        let mut run = None;
        egui::Area::new(egui::Id::new("state_card"))
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(area.center())
            .movable(false)
            .show(ctx, |ui| {
                theme::popover_frame().show(ui, |ui| {
                    ui.set_width(theme::CARD_CONTENT_WIDTH);
                    match &job {
                        None => run = self.welcome_card(ui),
                        Some((id, name, fraction, message, building)) => {
                            if conversion_card(ui, name, *fraction, message, *building) {
                                cancel = Some(*id);
                            }
                        }
                    }
                });
            });
        if let Some(job) = cancel {
            self.cancel_job(job);
        }
        if let Some(command) = run {
            self.run_command(ctx, command);
        }
    }

    /// The error toast at the viewport's bottom right, with the fix action its error has.
    fn error_toast(&mut self, ctx: &egui::Context, area: egui::Rect) {
        let Some(error) = self.current_error() else {
            return;
        };
        let memory = self
            .last_open_error
            .as_ref()
            .is_some_and(|error| error.kind == OpenErrorKind::MemoryAdmission);
        let (mut destination, mut settings, mut dismiss) = (false, false, false);
        // A dialog's backdrop covers the toast, so its actions wait for the dialog.
        let locked = self.modal_open();
        let wait = "Close the dialog first";
        egui::Area::new(egui::Id::new("error_toast"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(area.right_bottom() - egui::Vec2::splat(theme::VIEWPORT_INSET))
            .movable(false)
            .show(ctx, |ui| {
                theme::banner_frame(theme::ERROR_FILL, theme::ERROR).show(ui, |ui| {
                    ui.set_width(
                        theme::TOAST_WIDTH
                            - 2.0 * f32::from(theme::BANNER_PADDING)
                            - theme::BORDERS,
                    );
                    ui.horizontal_top(|ui| {
                        ui.label(egui::RichText::new(icons::WARNING_OCTAGON).color(theme::ERROR));
                        ui.add(
                            egui::Label::new(egui::RichText::new(&error).color(theme::ERROR))
                                .wrap(),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        if self.failed_destination.is_some() {
                            let button = ui.add_enabled(
                                self.picker.is_none() && !locked,
                                egui::Button::new("Choose destination…"),
                            );
                            destination = if locked {
                                button.on_disabled_hover_text(wait)
                            } else {
                                button
                            }
                            .clicked();
                        }
                        if memory {
                            settings = ui
                                .add_enabled(!locked, egui::Button::new("Conversion settings…"))
                                .on_disabled_hover_text(wait)
                                .clicked();
                        }
                        dismiss = ui
                            .add_enabled(!locked, egui::Button::new("Dismiss"))
                            .on_disabled_hover_text(wait)
                            .clicked();
                    });
                });
            });
        if destination {
            if let Some((job, request)) = self.failed_destination.clone() {
                self.start_picker(ctx, DialogKind::Destination { job, request });
            }
        }
        if settings {
            self.open_conversion_settings();
        }
        if dismiss {
            if let (Some(key), Some(error)) = (
                self.scene.selected().map(|cloud| cloud.key),
                self.selected_cloud_error().cloned(),
            ) {
                self.dismissed_cloud_errors.insert(key, error);
            }
            self.transient_error = None;
            self.last_open_error = None;
            self.failed_destination = None;
        }
    }

    fn welcome_card(&self, ui: &mut egui::Ui) -> Option<Command> {
        let mut run = None;
        ui.horizontal(|ui| lockup(ui, theme::ICON_EMPTY, true));
        ui.vertical_centered(|ui| {
            ui.heading("Drop scans here");
            ui.label(
                egui::RichText::new("LAS, LAZ, E57, PLY or a converted .octree folder")
                    .color(theme::INK_3),
            );
        });
        ui.vertical_centered(|ui| {
            for command in [Command::OpenCloud, Command::OpenOctree, Command::OpenScene] {
                let state = self.command_state(command);
                let response = ui
                    .add_enabled(state.is_ok(), egui::Button::new(command.label()))
                    .on_disabled_hover_text(state.err().unwrap_or_default());
                if response.clicked() {
                    run = Some(command);
                }
            }
        });
        run
    }
}

/// Progress for the first cloud's cache (`building`) or open; true when Cancel was clicked.
fn conversion_card(
    ui: &mut egui::Ui,
    name: &str,
    fraction: Option<f32>,
    message: &str,
    building: bool,
) -> bool {
    let (verb, ready) = if building {
        ("building cache", "its cache is")
    } else {
        ("opening", "it is")
    };
    let mut cancel = false;
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("{name} · {verb}"))
                        .size(theme::NAME_TEXT)
                        .family(egui::FontFamily::Name(theme::SEMIBOLD.into())),
                )
                .truncate(),
            );
        },
        |ui| cancel = icon_button(ui, true, icons::X, "Cancel opening").clicked(),
    );
    progress_bar(ui, fraction);
    ui.add(egui::Label::new(egui::RichText::new(message).small().color(theme::INK_3)).truncate());
    ui.label(
        egui::RichText::new(format!("The cloud appears when {ready} ready."))
            .small()
            .color(theme::INK_3),
    );
    cancel
}

#[cfg(test)]
mod tests {
    use super::super::tests::app_harness;
    use super::indeterminate_span;
    use crate::scene::{CloudState, SourceIdentity};
    use egui_kittest::kittest::Queryable;

    #[test]
    fn indeterminate_span_sweeps() {
        assert_eq!(indeterminate_span(0.0), (0.0, 0.3));
        let near =
            |(a, b): (f32, f32), (c, d): (f32, f32)| (a - c).abs() < 1e-6 && (b - d).abs() < 1e-6;
        assert!(near(indeterminate_span(0.6), (0.35, 0.65)));
        assert!(near(indeterminate_span(1.2), (0.0, 0.3)));
    }

    #[test]
    fn no_welcome_once_a_cloud_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.octree");
        crate::test_support::write_test_octree(&path, None);
        let key = nebula_render::CloudKey {
            id: 1,
            generation: 0,
        };
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        harness.run();
        harness.get_by_label("Drop scans here");
        harness.state_mut().scene.clouds.push(CloudState {
            part: None,
            key,
            name: "a".to_owned(),
            metadata: nebula_core::format::metadata::Metadata::read(&path.join("metadata.json"))
                .unwrap(),
            original_input: path.clone(),
            output_path: path,
            source_identity: SourceIdentity { files: Vec::new() },
            persistent_cloud_id: 1,
            view: nebula_render::CloudView {
                scene_clip: None,
                section_clip: None,
                section_dim: false,
                key,
                visible: true,
                transform: nebula_render::Transform::identity(glam::DVec3::ZERO),
                clip: None,
                color: nebula_render::ColorMode::Rgb,
                point_size: 2.0,
                fade: 1.0,
                color_from: None,
                pane: None,
            },
        });
        harness.run();
        assert!(harness.query_by_label("Drop scans here").is_none());
    }

    #[test]
    fn opening_an_octree_is_not_building_a_cache() {
        use crate::app::JobStatus;
        use crate::open_jobs::OpenRequest;
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        let app = harness.state_mut();
        app.jobs.insert(
            1,
            JobStatus {
                name: "a".to_owned(),
                fraction: None,
                message: String::new(),
            },
        );
        app.submitted_requests
            .insert(1, OpenRequest::Existing("a.octree".into()));
        harness.step();
        harness.get_by_label("a · opening");
        harness.state_mut().submitted_requests.insert(
            1,
            OpenRequest::Source {
                input: "a.las".into(),
                output: None,
            },
        );
        harness.step();
        harness.get_by_label("a · building cache");
    }

    #[test]
    fn toast_waits_for_a_modal() {
        use egui_kittest::kittest::NodeT;
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.transient_error = Some("Disk full".to_owned());
        app.unsaved_prompt = Some(crate::app::Proceed::OpenScene);
        harness.run();
        assert!(harness
            .get_by_label("Dismiss")
            .accesskit_node()
            .is_disabled());
        harness.state_mut().unsaved_prompt = None;
        harness.run();
        harness.get_by_label("Dismiss").click();
        harness.run();
        assert_eq!(harness.state().transient_error, None);
    }
}
