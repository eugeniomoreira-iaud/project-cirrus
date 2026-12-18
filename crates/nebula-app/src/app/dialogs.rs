//! Dialog frame, footer and the dialogs built on them (design-system section 10).

use std::path::PathBuf;

use eframe::egui;
use egui_phosphor::regular as icons;
use nebula_render::CloudKey;

use super::{request_for_path, DialogKind, NebulaApp, Proceed, UnsavedChoice};
use crate::theme;

/// Sources waiting in the Open dialog for conversion and opening.
#[derive(Default)]
pub(super) struct OpenDialog {
    pub sources: Vec<PathBuf>,
}

pub(super) fn open_label(count: usize) -> String {
    format!("Open {count} cloud{}", if count == 1 { "" } else { "s" })
}

/// What the remove confirmation will take out of the scene: open clouds and
/// saved clouds that never opened (by persistent id).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RemoveTarget {
    pub clouds: Vec<CloudKey>,
    pub unresolved: Vec<u64>,
}

#[derive(Debug, PartialEq)]
pub(super) enum DialogChoice {
    Primary,
    Cancel,
    Secondary(usize),
}

/// A dialog's buttons, left to right: note, secondary actions, Cancel, primary.
pub(super) struct Footer<'a> {
    pub note: Option<&'a str>,
    pub secondary: &'a [&'a str],
    pub cancel: bool,
    pub primary: &'a str,
    /// `Err(reason)` disables the primary and shows the reason on hover.
    pub primary_state: Result<(), &'a str>,
    /// Hover text of the enabled primary.
    pub primary_hint: Option<&'a str>,
    /// The primary is destructive: red instead of accent.
    pub destructive: bool,
}

pub(super) fn dialog_title(ui: &mut egui::Ui, icon: &str, title: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(icon).size(theme::ICON_CHROME));
        ui.heading(title);
    });
}

/// Draws a dialog's footer; returns the button that was clicked.
pub(super) fn footer(ui: &mut egui::Ui, footer: &Footer) -> Option<DialogChoice> {
    let mut choice = None;
    let mut pick = |response: egui::Response, pick| {
        if response.clicked() {
            choice = Some(pick);
        }
    };
    ui.horizontal(|ui| {
        if let Some(note) = footer.note {
            ui.label(
                egui::RichText::new(note)
                    .size(theme::COUNT_TEXT)
                    .color(theme::INK_3),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut primary = ui
                .add_enabled(
                    footer.primary_state.is_ok(),
                    if footer.destructive {
                        theme::danger_button(footer.primary)
                    } else {
                        theme::primary_button(footer.primary)
                    },
                )
                .on_disabled_hover_text(footer.primary_state.err().unwrap_or_default());
            if let Some(hint) = footer.primary_hint {
                primary = primary.on_hover_text(hint);
            }
            pick(primary, DialogChoice::Primary);
            if footer.cancel {
                pick(ui.button("Cancel"), DialogChoice::Cancel);
            }
            for (index, label) in footer.secondary.iter().enumerate().rev() {
                pick(ui.button(*label), DialogChoice::Secondary(index));
            }
        });
    });
    choice
}

/// A modal with the dialog frame, a title, `body` and `footer`. Enter picks the
/// primary when it is enabled, the topmost modal has the keys and no widget has
/// focus (a focused button or header already takes Enter, and a text field lets go
/// of focus on Enter); Esc and a backdrop click cancel.
pub(super) fn modal(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    icon: &str,
    title: &str,
    footer_row: Footer,
    body: impl FnOnce(&mut egui::Ui),
) -> Option<DialogChoice> {
    let mut choice = None;
    let response = egui::Modal::new(egui::Id::new(id))
        .frame(theme::dialog_frame())
        .backdrop_color(theme::BACKDROP)
        .show(ctx, |ui| {
            // Frame padding and the 1 px border each side.
            ui.set_max_width(width - 2.0 * f32::from(theme::DIALOG_PADDING) - 2.0);
            dialog_title(ui, icon, title);
            body(ui);
            ui.add_space(theme::DIALOG_PADDING.into());
            choice = footer(ui, &footer_row);
        });
    if choice.is_none()
        && response.is_top_modal
        && footer_row.primary_state.is_ok()
        && ctx.memory(|memory| memory.focused()).is_none()
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
    {
        choice = Some(DialogChoice::Primary);
    }
    if choice.is_none() && response.should_close() {
        choice = Some(DialogChoice::Cancel);
    }
    choice
}

impl NebulaApp {
    /// Don’t save / Cancel / Save before closing or replacing a dirty scene.
    pub(super) fn unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.unsaved_prompt else {
            return;
        };
        let loss = match action {
            Proceed::Close => {
                "If you don’t save, your changes to this scene are lost when Nebula closes."
            }
            Proceed::OpenScene | Proceed::ReplaceScene => {
                "If you don’t save, your changes to this scene are lost when the other scene opens."
            }
        };
        let choice = modal(
            ctx,
            "unsaved_changes",
            theme::DIALOG_NARROW,
            icons::FLOPPY_DISK,
            &format!("Save changes to {}?", self.scene_name()),
            Footer {
                note: None,
                secondary: &["Don’t save"],
                cancel: true,
                primary: "Save",
                primary_state: Ok(()),
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                ui.label(loss);
                ui.label(
                    egui::RichText::new("Point data on disk is never changed.")
                        .size(theme::COUNT_TEXT)
                        .color(theme::INK_3),
                );
            },
        );
        if let Some(choice) = choice {
            self.unsaved_prompt = None;
            let choice = match choice {
                DialogChoice::Primary => UnsavedChoice::Save,
                DialogChoice::Cancel => UnsavedChoice::Cancel,
                DialogChoice::Secondary(_) => UnsavedChoice::Discard,
            };
            self.proceed(ctx, action, Some(choice));
        }
    }
}

impl NebulaApp {
    /// Opens the remove confirmation; nothing to remove opens nothing.
    pub(super) fn ask_remove(&mut self, target: RemoveTarget) {
        if !target.clouds.is_empty() || !target.unresolved.is_empty() {
            self.remove_prompt = Some(target);
        }
    }

    /// Cancel / Remove before taking clouds out of the scene.
    pub(super) fn remove_dialog(&mut self, ctx: &egui::Context) {
        let Some(target) = &self.remove_prompt else {
            return;
        };
        let count = target.clouds.len() + target.unresolved.len();
        let (title, body) = if count == 1 {
            let name = target
                .clouds
                .iter()
                .filter_map(|key| self.scene.clouds.iter().find(|cloud| cloud.key == *key))
                .map(|cloud| cloud.name.as_str())
                .chain(target.unresolved.iter().filter_map(|id| {
                    self.unresolved_clouds
                        .iter()
                        .find(|saved| saved.id == *id)
                        .map(|saved| saved.name.as_str())
                }))
                .next()
                .unwrap_or("this cloud");
            (
                format!("Remove \"{name}\" from the scene?"),
                "The file on disk is kept. Its edits, measurements and undo history in this scene are lost.",
            )
        } else {
            (
                format!("Remove {count} clouds from the scene?"),
                "The files on disk are kept. Their edits, measurements and undo history in this scene are lost.",
            )
        };
        let choice = modal(
            ctx,
            "remove_clouds",
            theme::DIALOG_NARROW,
            icons::TRASH,
            &title,
            Footer {
                note: None,
                secondary: &[],
                cancel: true,
                primary: "Remove",
                primary_state: Ok(()),
                primary_hint: None,
                destructive: true,
            },
            |ui| {
                ui.label(body);
            },
        );
        if let Some(choice) = choice {
            let target = self.remove_prompt.take().unwrap_or_default();
            if choice == DialogChoice::Primary {
                self.apply_remove(target);
            }
        }
    }

    /// Closes the open clouds and drops the unresolved ones with their measurements.
    pub(super) fn apply_remove(&mut self, mut target: RemoveTarget) {
        for key in target.clouds {
            self.open_manager.close_cloud(key);
        }
        // A saved cloud that opened while the dialog was up closes like any open one.
        target.unresolved.retain(|id| {
            match self
                .scene
                .clouds
                .iter()
                .find(|c| c.persistent_cloud_id == *id)
            {
                Some(cloud) => {
                    self.open_manager.close_cloud(cloud.key);
                    false
                }
                None => true,
            }
        });
        if target.unresolved.is_empty() {
            return;
        }
        self.unresolved_clouds
            .retain(|saved| !target.unresolved.contains(&saved.id));
        for &id in &target.unresolved {
            self.scene.tree.remove_cloud(id);
        }
        self.scene.measurements.retain(|measurement| {
            !measurement
                .points
                .iter()
                .any(|end| target.unresolved.contains(&end.persistent_cloud_id))
        });
        self.scene.mark_dirty();
    }

    /// Opens the Open dialog, empty if nothing is queued, to reach the conversion settings.
    pub(super) fn open_conversion_settings(&mut self) {
        self.open_dialog.get_or_insert_with(Default::default);
    }

    /// Lists the queued sources and the conversion settings before opening them.
    pub(super) fn open_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &self.open_dialog else {
            return;
        };
        let label = match dialog.sources.len() {
            0 => "Open clouds".to_owned(),
            count => open_label(count),
        };
        let primary_state = if dialog.sources.is_empty() {
            Err("Add a file to open")
        } else {
            Ok(())
        };
        let manager = &mut self.open_manager;
        let can_add = self.engine.is_some() && self.picker.is_none();
        let mut add_files = false;
        let choice = modal(
            ctx,
            "open_clouds",
            theme::DIALOG_WIDE,
            icons::FILE,
            &label,
            Footer {
                note: None,
                secondary: &[],
                cancel: true,
                primary: &label,
                primary_state,
                primary_hint: None,
                destructive: false,
            },
            |ui| {
                egui::ScrollArea::vertical()
                    .max_height(theme::OPEN_LIST_HEIGHT)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for path in &dialog.sources {
                            let name = path.file_name().map_or_else(
                                || path.display().to_string(),
                                |name| name.to_string_lossy().into_owned(),
                            );
                            ui.add(egui::Label::new(name).truncate())
                                .on_hover_text(path.display().to_string());
                        }
                    });
                add_files = ui
                    .add_enabled(can_add, egui::Button::new("Add files…"))
                    .clicked();
                ui.label(
                    egui::RichText::new(
                        "Files without a cache are converted first. Clouds appear as they are ready.",
                    )
                    .size(theme::NAME_TEXT)
                    .color(theme::INK_2),
                );
                ui.horizontal(|ui| {
                    ui.label("Cache folder");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new("Next to each source").color(theme::INK_3));
                    });
                });
                egui::CollapsingHeader::new("Advanced").show(ui, |ui| {
                    let gib = 1024_u64 * 1024 * 1024;
                    let mut memory_gib = manager.conversion_memory_budget / gib;
                    let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                    let mut edited = false;
                    egui::Grid::new("open_advanced")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("Memory limit");
                            theme::with_mono_numbers(ui, |ui| {
                                let memory = ui.add(
                                    egui::DragValue::new(&mut memory_gib)
                                        .range(1..=1024)
                                        .suffix(" GiB"),
                                );
                                if memory.changed() {
                                    manager.conversion_memory_budget = memory_gib * gib;
                                }
                                edited |= enter && memory.lost_focus();
                            });
                            ui.end_row();
                            ui.label("Threads");
                            theme::with_mono_numbers(ui, |ui| {
                                let threads = ui.add(
                                    egui::DragValue::new(&mut manager.conversion_threads)
                                        .range(1..=256),
                                );
                                edited |= enter && threads.lost_focus();
                            });
                        });
                    ui.horizontal(|ui| {
                        if ui
                            .small_button("Suggest from free memory and cores")
                            .clicked()
                        {
                            manager.conversion_memory_budget =
                                crate::open_jobs::default_conversion_memory_budget();
                            manager.conversion_threads =
                                crate::open_jobs::default_conversion_threads();
                        }
                        if ui
                            .small_button("Maximum")
                            .on_hover_text(
                                "All free memory (up to 80 % of the total) and every core. \
                                 The window may stutter while converting.",
                            )
                            .clicked()
                        {
                            manager.conversion_memory_budget =
                                crate::open_jobs::max_conversion_memory_budget();
                            manager.conversion_threads = crate::open_jobs::max_conversion_threads();
                        }
                    });
                    ui.checkbox(&mut manager.estimate_normals, "Estimate normals");
                    ui.add_enabled(
                        manager.estimate_normals,
                        egui::Checkbox::new(&mut manager.recompute_normals, "Recompute normals"),
                    );
                    // Enter that commits a typed value must not also open the clouds.
                    if edited {
                        ui.input_mut(|input| {
                            input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        });
                    }
                });
            },
        );
        if add_files {
            self.start_picker(ctx, DialogKind::File);
        }
        match choice {
            Some(DialogChoice::Primary) => {
                for path in self
                    .open_dialog
                    .take()
                    .map(|dialog| dialog.sources)
                    .unwrap_or_default()
                {
                    self.submit(request_for_path(path));
                }
            }
            Some(_) => self.open_dialog = None,
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app_harness;
    use super::super::{Proceed, Tool};
    use eframe::egui;
    use egui_kittest::kittest::Queryable;

    fn open_prompt() -> egui_kittest::Harness<'static, crate::app::NebulaApp> {
        let mut harness = app_harness();
        harness.state_mut().unsaved_prompt = Some(Proceed::OpenScene);
        harness.run();
        harness
    }

    #[test]
    fn unsaved_footer_order() {
        let harness = open_prompt();
        let left = |label| harness.get_by_label(label).rect().left();
        assert!(left("Don’t save") < left("Cancel"));
        assert!(left("Cancel") < left("Save"));
    }

    #[test]
    fn enter_runs_the_primary_button() {
        let mut harness = open_prompt();
        harness.key_press(egui::Key::Enter);
        harness.run();
        let app = harness.state();
        // A clean scene saves nothing and goes on; the harness has no engine, so no picker starts.
        assert_eq!(app.unsaved_prompt, None);
        assert_eq!(app.open_approved, Some(app.scene.revision));
    }

    #[test]
    fn modal_blocks_shortcuts() {
        let mut harness = open_prompt();
        harness.key_press(egui::Key::L);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Navigate);
        assert_eq!(harness.state().unsaved_prompt, Some(Proceed::OpenScene));
    }

    #[test]
    fn escape_cancels_only_the_dialog() {
        let mut harness = app_harness();
        harness.state_mut().tool = Tool::Lasso;
        harness.state_mut().unsaved_prompt = Some(Proceed::OpenScene);
        harness.run();
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().unsaved_prompt, None);
        assert_eq!(harness.state().tool, Tool::Lasso);
    }

    fn queued(
        sources: &[&std::path::Path],
    ) -> egui_kittest::Harness<'static, crate::app::NebulaApp> {
        let mut harness = app_harness();
        harness
            .state_mut()
            .queue_open(sources.iter().map(|path| path.to_path_buf()).collect());
        harness.run();
        harness
    }

    #[test]
    fn open_label_counts() {
        assert_eq!(super::open_label(1), "Open 1 cloud");
        assert_eq!(super::open_label(3), "Open 3 clouds");
    }

    #[test]
    fn queue_open_splits_sources() {
        use std::path::Path;
        let mut harness = queued(&[Path::new("a.las")]);
        harness.state_mut().queue_open(
            ["a.las", "b.e57", "c.octree"]
                .map(std::path::PathBuf::from)
                .to_vec(),
        );
        let app = harness.state();
        let sources = &app.open_dialog.as_ref().unwrap().sources;
        assert_eq!(sources, &[Path::new("a.las"), Path::new("b.e57")]);
        // Only the octree went to the manager.
        assert_eq!(app.open_manager.submitted(), 1);
    }

    #[test]
    fn open_dialog_cancel_and_open() {
        let dir = tempfile::tempdir().unwrap();
        let sources = ["a.ply", "b.ply"].map(|name| dir.path().join(name));
        for source in &sources {
            crate::test_support::write_test_ply(source);
        }
        let refs = [sources[0].as_path(), sources[1].as_path()];
        let mut harness = queued(&refs);
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(harness.state().open_dialog.is_none());
        assert_eq!(harness.state().open_manager.submitted(), 0);
        harness.state_mut().queue_open(sources.to_vec());
        harness.run();
        harness.key_press(egui::Key::Enter);
        // The conversions keep the app repainting, so `run` would not settle.
        harness.step();
        assert!(harness.state().open_dialog.is_none());
        assert_eq!(harness.state().open_manager.submitted(), 2);
    }

    #[test]
    fn open_dialog_estimates_normals_by_default() {
        use egui::accesskit::{Role, Toggled};
        use egui_kittest::kittest::NodeT;
        use std::path::Path;
        let mut harness = queued(&[Path::new("a.las")]);
        harness.get_by_label("Advanced").click();
        harness.run();
        let estimate = harness.get_by_role_and_label(Role::CheckBox, "Estimate normals");
        assert_eq!(estimate.accesskit_node().toggled(), Some(Toggled::True));
        let recompute = harness.get_by_role_and_label(Role::CheckBox, "Recompute normals");
        assert_eq!(recompute.accesskit_node().toggled(), Some(Toggled::False));
        assert!(!recompute.accesskit_node().is_disabled());
        assert_eq!(
            harness.state().open_manager.normals_mode(),
            nebula_core::NormalsMode::Estimate
        );

        harness
            .get_by_role_and_label(Role::CheckBox, "Estimate normals")
            .click();
        harness.run();
        let recompute = harness.get_by_role_and_label(Role::CheckBox, "Recompute normals");
        assert!(recompute.accesskit_node().is_disabled());
        assert_eq!(
            harness.state().open_manager.normals_mode(),
            nebula_core::NormalsMode::Off
        );
    }

    #[test]
    fn enter_on_a_focused_header_does_not_open() {
        use std::path::Path;
        let mut harness = queued(&[Path::new("a.las")]);
        harness.get_by_label("Advanced").focus();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(harness.state().open_dialog.is_some());
        assert_eq!(harness.state().open_manager.submitted(), 0);
    }

    #[test]
    fn empty_open_dialog_offers_add_files() {
        let mut harness = app_harness();
        harness.state_mut().open_conversion_settings();
        harness.run();
        harness.get_by_label("Add files…");
    }

    #[test]
    fn empty_open_dialog_has_no_primary() {
        use egui_kittest::kittest::NodeT;
        let mut harness = app_harness();
        harness.state_mut().open_conversion_settings();
        harness.run();
        // The title and the primary share their text; only the button is disabled.
        assert!(harness
            .get_all_by_label("Open clouds")
            .any(|node| node.accesskit_node().is_disabled()));
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(harness.state().open_dialog.is_some());
        assert_eq!(harness.state().open_manager.submitted(), 0);
    }

    fn remove_harness() -> egui_kittest::Harness<'static, crate::app::NebulaApp> {
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        harness.run();
        harness
    }

    #[test]
    fn trash_button_asks_before_removing() {
        let mut harness = remove_harness();
        let (key, name) = {
            let cloud = &harness.state().scene.clouds[0];
            (cloud.key, cloud.name.clone())
        };
        harness.get_by_label(&name).hover();
        harness.run();
        harness.get_by_label("Remove from scene").click();
        harness.run();
        let app = harness.state();
        assert_eq!(
            app.remove_prompt,
            Some(super::RemoveTarget {
                clouds: vec![key],
                unresolved: vec![]
            })
        );
        assert_eq!(app.scene.clouds.len(), 2);
        harness.get_by_label(&format!("Remove \"{name}\" from the scene?"));
    }

    #[test]
    fn cancel_keeps_and_remove_closes() {
        let mut harness = remove_harness();
        let key = harness.state().scene.clouds[0].key;
        let target = super::RemoveTarget {
            clouds: vec![key],
            unresolved: vec![],
        };
        harness.state_mut().ask_remove(target.clone());
        harness.run();
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().remove_prompt, None);
        assert!(harness
            .state_mut()
            .open_manager
            .take_detach_requests()
            .is_empty());
        harness.state_mut().ask_remove(target);
        harness.run();
        harness.get_by_label("Remove").click();
        harness.run();
        assert_eq!(harness.state().remove_prompt, None);
        assert!(harness
            .state()
            .scene
            .clouds
            .iter()
            .all(|cloud| cloud.key != key));
    }

    #[test]
    fn removing_an_unresolved_cloud_drops_its_tree_node() {
        let mut harness = remove_harness();
        let app = harness.state_mut();
        // Cloud 2 is saved but never opened; its tree node stays.
        app.scene.clouds.pop();
        app.scene.tree.new_folder("Nave", &[2]);
        app.apply_remove(super::RemoveTarget {
            clouds: vec![],
            unresolved: vec![2],
        });
        assert_eq!(app.scene.tree.order(), [1]);
    }

    #[test]
    fn several_clouds_use_the_plural_copy() {
        let mut harness = remove_harness();
        let clouds = harness
            .state()
            .scene
            .clouds
            .iter()
            .map(|cloud| cloud.key)
            .collect();
        harness.state_mut().ask_remove(super::RemoveTarget {
            clouds,
            unresolved: vec![],
        });
        harness.run();
        harness.get_by_label("Remove 2 clouds from the scene?");
        harness.get_by_label(
            "The files on disk are kept. Their edits, measurements and undo history in this scene are lost.",
        );
    }

    #[test]
    fn remove_dialog_blocks_shortcuts() {
        let mut harness = remove_harness();
        let key = harness.state().scene.clouds[0].key;
        harness.state_mut().ask_remove(super::RemoveTarget {
            clouds: vec![key],
            unresolved: vec![],
        });
        harness.run();
        assert!(harness.state().modal_open());
        harness.key_press(egui::Key::L);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Navigate);
    }

    /// Two clouds with real one-point octrees and classes 0 and 6; the trees
    /// live as long as the returned directory.
    fn export_harness() -> (
        egui_kittest::Harness<'static, crate::app::NebulaApp>,
        tempfile::TempDir,
    ) {
        let mut harness = app_harness();
        let trees = tempfile::tempdir().unwrap();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        let mut histogram = vec![0; 256];
        histogram[0] = 1;
        histogram[6] = 1;
        app.scene.classes.register_histogram(&histogram);
        for (index, cloud) in app.scene.clouds.iter().enumerate() {
            let path = trees.path().join(format!("tree{index}"));
            crate::test_support::write_test_tree(&path, None, 0);
            let octree = nebula_core::Octree::open(&path).unwrap();
            app.octrees.insert(cloud.key, std::sync::Arc::new(octree));
        }
        harness.run();
        (harness, trees)
    }

    fn open_export(harness: &mut egui_kittest::Harness<'static, crate::app::NebulaApp>) {
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::E);
        harness.run();
    }

    #[test]
    fn ctrl_e_opens_the_export_dialog() {
        let (mut harness, _trees) = export_harness();
        let edl = harness.state().edl.enabled;
        open_export(&mut harness);
        let dialog = &harness.state().export_dialog;
        assert!(dialog.open);
        assert_eq!(dialog.clouds, [1, 2]);
        harness.get_by_label("Clouds · 2 of 2");
        // Ctrl E is not the E key: eye-dome lighting stays as it was.
        assert_eq!(harness.state().edl.enabled, edl);
    }

    #[test]
    fn the_export_dialog_blocks_shortcuts() {
        let (mut harness, _trees) = export_harness();
        open_export(&mut harness);
        harness.key_press(egui::Key::L);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Navigate);
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(!harness.state().export_dialog.open);
    }

    #[test]
    fn export_needs_a_folder() {
        use egui_kittest::kittest::NodeT;
        let (mut harness, _trees) = export_harness();
        open_export(&mut harness);
        assert!(harness
            .get_by_label("Export 2 files")
            .accesskit_node()
            .is_disabled());
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(harness.state().export.is_none());
        assert!(harness.state().export_dialog.open);
    }

    #[test]
    fn existing_file_blocks_export() {
        use egui_kittest::kittest::NodeT;
        let (mut harness, _trees) = export_harness();
        let folder = tempfile::tempdir().unwrap();
        let name = harness.state().scene.clouds[0].name.clone();
        std::fs::write(folder.path().join(format!("{name}.las")), b"x").unwrap();
        harness.state_mut().export_dialog.folder = Some(folder.path().to_path_buf());
        open_export(&mut harness);
        assert!(harness
            .get_by_label("Export 2 files")
            .accesskit_node()
            .is_disabled());
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(harness.state().export.is_none());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn export_runs_and_reports() {
        let (mut harness, _trees) = export_harness();
        let folder = tempfile::tempdir().unwrap();
        harness.state_mut().export_dialog.folder = Some(folder.path().to_path_buf());
        open_export(&mut harness);
        harness.key_press(egui::Key::Enter);
        harness.step();
        // A tiny export can finish within the first frame, so the job may be gone already.
        assert!(
            harness.state().jobs.contains_key(&super::super::EXPORT_JOB)
                || harness.state().status_text().starts_with("Exported")
        );
        assert!(!harness.state().export_dialog.open);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
        while harness.state().jobs.contains_key(&super::super::EXPORT_JOB) {
            assert!(
                std::time::Instant::now() < deadline,
                "export did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
            harness.step();
        }
        for name in ["cloud 1", "cloud 2"] {
            let las = folder.path().join(format!("{name}.las"));
            let reader = las::Reader::from_path(&las).unwrap();
            assert_eq!(reader.header().number_of_points(), 1);
            assert!(folder.path().join(format!("{name}.report.md")).exists());
        }
        assert_eq!(
            harness.state().status_text(),
            "Exported 2 points to 2 files."
        );
    }

    #[test]
    fn the_export_row_is_not_an_opening_job() {
        let (mut harness, _trees) = export_harness();
        let job = super::super::EXPORT_JOB;
        harness.state_mut().jobs.insert(
            job,
            crate::app::JobStatus {
                name: "Export LAS".to_owned(),
                fraction: None,
                message: "Export waiting for edits".to_owned(),
            },
        );
        harness.run();
        assert!(harness
            .query_by_label("Opening · no estimate yet")
            .is_none());
        assert_eq!(harness.state().status_text(), "Export waiting for edits");
        harness.state_mut().cancel_job(job);
        assert_eq!(harness.state().jobs[&job].message, "Cancelling export");
    }

    /// The scene panel and the first-conversion card list opening jobs only.
    #[test]
    fn the_open_job_filters_still_skip_reserved_keys() {
        let status = |name: &str| crate::app::JobStatus {
            name: name.to_owned(),
            fraction: None,
            message: "Working".to_owned(),
        };
        let reserved = [
            (super::super::CLUTTER_JOB, "Find clutter"),
            (super::super::MERGE_JOB, "Merge clouds"),
            (super::super::EXPORT_JOB, "Export LAS"),
        ];
        let (mut harness, _trees) = export_harness();
        for (job, name) in reserved {
            harness.state_mut().jobs.insert(job, status(name));
        }
        harness.run();
        assert!(harness
            .query_by_label("Opening · no estimate yet")
            .is_none());
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        for (job, name) in reserved {
            harness.state_mut().jobs.insert(job, status(name));
        }
        harness.run();
        assert!(harness.query_by_label("Find clutter · opening").is_none());
        assert!(harness.query_by_label("Merge clouds · opening").is_none());
        // An opening job, below them all, is still listed.
        harness.state_mut().jobs.insert(1, status("north.laz"));
        harness.run_steps(2);
        harness.get_by_label("north.laz · opening");
    }

    #[test]
    fn report_command_writes_markdown() {
        let (mut harness, _trees) = export_harness();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("report.md");
        harness.state_mut().scene.crs = Some(25829);
        harness.state_mut().save_report(&path);
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.starts_with("# Processing report — Untitled scene"));
    }

    #[test]
    fn inspector_shows_registration_record() {
        use crate::test_support::registration_record;
        let (mut harness, _trees) = export_harness();
        let app = harness.state_mut();
        let key = app.scene.clouds[1].key;
        app.scene.selected_clouds = vec![key];
        app.scene.add_registration(registration_record(true));
        harness.run();
        let record = harness.state().scene.registrations[0].clone();
        harness.get_by_label(&record.headline());
        harness.get_by_label("Export report…");
        assert!(harness.query_by_label_contains("Not current").is_none());
        assert!(harness
            .query_by_label_contains("after this alignment")
            .is_none());
        let sources = harness.state().export_sources(None);
        assert_eq!(sources[0].registration, None);
        assert_eq!(sources[1].registration, Some(record.source_line()));

        let mut transform = harness.state().scene.clouds[1].view.transform;
        transform.translation.x += 1.0;
        harness
            .state_mut()
            .scene
            .set_transform(key, transform)
            .unwrap();
        harness.run();
        harness.get_by_label("Not current: the transform changed since");
        assert_eq!(harness.state().export_sources(None)[1].registration, None);
    }

    #[test]
    fn registration_report_command_writes_and_refuses() {
        let (mut harness, _trees) = export_harness();
        let id = harness
            .state_mut()
            .scene
            .add_registration(crate::test_support::registration_record(true));
        let folder = tempfile::tempdir().unwrap();
        harness
            .state_mut()
            .save_registration_report(id, folder.path());
        assert_eq!(harness.state().transient_error, None);
        let text = std::fs::read_to_string(folder.path().join("report.md")).unwrap();
        assert!(text.starts_with("# Registration — "));
        harness
            .state_mut()
            .save_registration_report(id, folder.path());
        let error = harness.state().transient_error.clone().unwrap();
        assert!(error.starts_with("Report not saved: "), "{error}");
        assert!(error.contains("is not empty"), "{error}");
    }

    #[test]
    fn report_of_a_replaced_record_says_so() {
        let (mut harness, _trees) = export_harness();
        let folder = tempfile::tempdir().unwrap();
        harness
            .state_mut()
            .save_registration_report(99, folder.path());
        assert_eq!(
            harness.state().transient_error.as_deref(),
            Some("Report not saved: registration #99 no longer exists.")
        );
    }

    #[test]
    #[ignore]
    fn snapshot_export_dialog() {
        let (mut harness, _trees) = export_harness();
        harness.state_mut().export_dialog.folder = Some("C:/exports".into());
        for name in ["Roughness", "Density"] {
            use nebula_core::format::metadata::{Attribute, AttributeType};
            let attribute = Attribute::new(name, AttributeType::Float, 1);
            harness.state_mut().scene.clouds[0]
                .metadata
                .attributes
                .push(attribute);
        }
        open_export(&mut harness);
        harness.snapshot_options(
            "export_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_open_dialog() {
        use std::path::Path;
        let mut harness = queued(&[
            Path::new("C:/scans/survey-north.laz"),
            Path::new("C:/scans/yard.e57"),
        ]);
        harness.state_mut().startup_error = None;
        // Pin the machine-derived defaults so the snapshot is stable.
        harness.state_mut().open_manager.conversion_memory_budget = 8 << 30;
        harness.state_mut().open_manager.conversion_threads = 4;
        harness.get_by_label("Advanced").click();
        harness.run();
        harness.snapshot_options(
            "open_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_unsaved_changes() {
        let mut harness = open_prompt();
        harness.state_mut().startup_error = None;
        harness.state_mut().unsaved_prompt = Some(Proceed::Close);
        harness.run();
        harness.snapshot_options(
            "unsaved_changes",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_filter_dialog() {
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        harness.state_mut().filter_dialog.open(0);
        harness.run();
        harness.snapshot_options(
            "filter_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn ground_dialog() {
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        harness.state_mut().filter_dialog.open(3);
        harness.run();
        harness.snapshot_options(
            "ground_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn vegetation_dialog() {
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        let _dir = super::super::ground_job::tests::app_with_cloud(&mut harness);
        let app = harness.state_mut();
        let mut model = crate::ground::tests::model();
        model.file_to_world = crate::ground::file_to_world(&app.scene.clouds[0]);
        model.cloud = app.scene.clouds[0].persistent_cloud_id;
        app.scene.ground = Some(model);
        harness.state_mut().filter_dialog.open(5);
        harness.run();
        harness.snapshot_options(
            "vegetation_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_welcome() {
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        harness.run();
        harness.snapshot_options(
            "welcome_card",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_error_toast() {
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        harness.state_mut().transient_error =
            Some("Can’t write the cache to D:\\scans (read-only).".to_owned());
        harness.run();
        harness.snapshot_options(
            "error_toast",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_missing_source() {
        use crate::scene::SourceIdentity;
        use crate::scene_file::{CloudDto, ColorDto, TransformDto};
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        harness.state_mut().unresolved_clouds.push(CloudDto {
            id: 7,
            name: "north".to_owned(),
            original_input: "C:/data/north.las".to_owned(),
            output_path: "C:/data/north.octree".to_owned(),
            source_identity: SourceIdentity { files: Vec::new() },
            visible: true,
            point_size: 2.0,
            color: ColorDto::Rgb,
            transform: TransformDto {
                translation: [0.0; 3],
                pivot: [0.0; 3],
                rotation_xyzw: [0.0, 0.0, 0.0, 1.0],
                scale: 1.0,
            },
            clip: None,
            part: None,
        });
        harness.state_mut().scene.tree.insert(7);
        harness.run();
        harness.snapshot_options(
            "missing_source",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    #[ignore]
    fn snapshot_first_conversion() {
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        harness.state_mut().submitted_requests.insert(
            1,
            crate::open_jobs::OpenRequest::Source {
                input: "north.laz".into(),
                output: None,
            },
        );
        harness.state_mut().jobs.insert(
            1,
            crate::app::JobStatus {
                name: "north.laz".to_owned(),
                fraction: Some(0.62),
                message: "Sorting points".to_owned(),
            },
        );
        harness.run();
        harness.snapshot_options(
            "first_conversion",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }
}
