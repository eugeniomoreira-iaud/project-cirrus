//! The Look panel: every look parameter, presets, and the still output.

use cirrus_render::quality::check_output_size;
use eframe::egui;

use super::{CirrusApp, DialogKind};
use crate::looks::{auto_sun, LookDto, LookModeDto, ToneMapDto, BUILT_INS, SHADOW_MAPS};
use crate::theme;

const SIZES: [[u32; 2]; 2] = [[1920, 1080], [3840, 2160]];
const BUILT_IN_HINT: &str = "Built-in looks cannot be changed";

#[derive(Clone, Copy, PartialEq)]
enum NameFor {
    Save,
    Rename,
}

#[derive(Default)]
pub(super) struct LookPanel {
    /// The preset last picked or saved.
    selected: Option<String>,
    /// The inline name field: what it is for, and its text.
    naming: Option<(NameFor, String)>,
    /// The size combo shows Custom.
    custom_size: bool,
    /// Open the Output section on the next frame (Render still…).
    pub open_output: bool,
}

/// A drag value with the mono numerals the panels use.
fn drag<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    speed: f64,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        theme::with_mono_numbers(ui, |ui| {
            ui.add(egui::DragValue::new(value).range(range).speed(speed));
        });
    });
}

fn colour(ui: &mut egui::Ui, label: &str, value: &mut [f32; 3]) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.color_edit_button_rgb(value);
    });
}

/// A value that may be Auto: shown greyed at `resolved` while Auto, and
/// editing it turns Auto off.
fn auto_drag(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Option<f32>,
    resolved: f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f64,
) {
    ui.horizontal(|ui| {
        ui.label(label);
        let auto = value.is_none();
        let mut shown = value.unwrap_or(resolved);
        let changed = ui
            .scope(|ui| {
                if auto {
                    ui.visuals_mut().override_text_color = Some(theme::MUTED);
                }
                theme::with_mono_numbers(ui, |ui| {
                    ui.add(egui::DragValue::new(&mut shown).range(range).speed(speed))
                        .changed()
                })
            })
            .inner;
        if changed {
            *value = Some(shown);
        }
        let mut now_auto = value.is_none();
        if ui.checkbox(&mut now_auto, "Auto").changed() {
            *value = (!now_auto).then_some(shown);
        }
    });
}

/// Sun azimuth and elevation share one Auto toggle: editing either, or
/// turning Auto off, freezes both at what they resolve to.
fn sun_direction(ui: &mut egui::Ui, look: &mut LookDto, resolved: [f32; 2]) {
    let auto = look.sun_azimuth.is_none() || look.sun_elevation.is_none();
    let mut shown = [
        look.sun_azimuth.unwrap_or(resolved[0]),
        look.sun_elevation.unwrap_or(resolved[1]),
    ];
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Sun azimuth");
        ui.scope(|ui| {
            if auto {
                ui.visuals_mut().override_text_color = Some(theme::MUTED);
            }
            theme::with_mono_numbers(ui, |ui| {
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut shown[0])
                            .range(0.0..=360.0)
                            .speed(1.0),
                    )
                    .changed();
            });
        });
    });
    ui.horizontal(|ui| {
        ui.label("Sun elevation");
        ui.scope(|ui| {
            if auto {
                ui.visuals_mut().override_text_color = Some(theme::MUTED);
            }
            theme::with_mono_numbers(ui, |ui| {
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut shown[1])
                            .range(-90.0..=90.0)
                            .speed(0.5),
                    )
                    .changed();
            });
        });
        let mut now_auto = auto;
        if ui.checkbox(&mut now_auto, "Auto").changed() {
            (look.sun_azimuth, look.sun_elevation) = if now_auto {
                (None, None)
            } else {
                (Some(shown[0]), Some(shown[1]))
            };
        } else if changed {
            (look.sun_azimuth, look.sun_elevation) = (Some(shown[0]), Some(shown[1]));
        }
    });
}

fn section(ui: &mut egui::Ui, title: &str, open: Option<bool>, add: impl FnOnce(&mut egui::Ui)) {
    egui::CollapsingHeader::new(title)
        .default_open(true)
        .open(open)
        .show(ui, add);
}

pub(super) fn built_in_look(name: &str) -> Option<LookDto> {
    let background = theme::viewport_clear().map(|c| c as f32);
    BUILT_INS
        .iter()
        .find(|b| b.name == name)
        .map(|b| (b.look)(background))
}

/// The Output rows shared by the still and the path: size, samples, detail,
/// point budget and shadow map.
pub(super) fn output_rows(
    ui: &mut egui::Ui,
    still: &mut crate::looks::RenderSettingsDto,
    custom_size: &mut bool,
    auto_budget: u64,
) {
    let name = match SIZES.iter().find(|s| **s == still.size) {
        Some(s) if !*custom_size => format!("{} × {}", s[0], s[1]),
        _ => "Custom".to_owned(),
    };
    ui.horizontal(|ui| {
        ui.label("Size");
        egui::ComboBox::from_id_salt("render_size")
            .selected_text(name)
            .show_ui(ui, |ui| {
                for size in SIZES {
                    let label = format!("{} × {}", size[0], size[1]);
                    if ui
                        .selectable_label(!*custom_size && still.size == size, label)
                        .clicked()
                    {
                        still.size = size;
                        *custom_size = false;
                    }
                }
                if ui.selectable_label(*custom_size, "Custom").clicked() {
                    *custom_size = true;
                }
            });
    });
    if *custom_size || !SIZES.contains(&still.size) {
        ui.horizontal(|ui| {
            theme::with_mono_numbers(ui, |ui| {
                ui.add(egui::DragValue::new(&mut still.size[0]).range(1..=u32::MAX));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut still.size[1]).range(1..=u32::MAX));
            });
        });
    }
    drag(ui, "Samples", &mut still.samples, 1..=1024, 1.0);
    drag(ui, "Detail", &mut still.detail, 1..=4, 0.1);
    ui.horizontal(|ui| {
        ui.label("Point budget");
        let mut auto = still.point_budget.is_none();
        let mut budget = still.point_budget.unwrap_or(auto_budget);
        let changed = ui
            .scope(|ui| {
                if auto {
                    ui.visuals_mut().override_text_color = Some(theme::MUTED);
                }
                theme::with_mono_numbers(ui, |ui| {
                    ui.add(
                        egui::DragValue::new(&mut budget)
                            .range(1..=u64::MAX)
                            .speed(100_000.0),
                    )
                    .changed()
                })
            })
            .inner;
        if changed {
            still.point_budget = Some(budget);
        }
        if ui.checkbox(&mut auto, "Auto").changed() {
            still.point_budget = (!auto).then_some(budget);
        }
    });
    ui.horizontal(|ui| {
        ui.label("Shadow map");
        let name = still
            .shadow_map
            .map_or("Auto".to_owned(), |m| m.to_string());
        egui::ComboBox::from_id_salt("shadow_map")
            .selected_text(name)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut still.shadow_map, None, "Auto");
                for size in SHADOW_MAPS {
                    ui.selectable_value(&mut still.shadow_map, Some(size), size.to_string());
                }
            });
    });
}

impl CirrusApp {
    /// Applies the built-in or saved preset called `name`.
    pub(super) fn apply_look_preset(&mut self, name: &str) {
        if let Some(look) = self.preset_look(name) {
            self.look = look;
            self.look_panel.selected = Some(name.to_owned());
        }
    }

    fn report(&mut self, result: Result<(), String>) -> bool {
        let ok = result.is_ok();
        if let Err(error) = result {
            self.edit_tool.message = Some(error);
        }
        ok
    }

    pub(super) fn look_panel(&mut self, ui: &mut egui::Ui) {
        self.preset_row(ui);
        let auto = self.auto_inputs();
        let resolved = self.look.resolve(&auto);
        let without_normals: Vec<String> = if self.look.lighting > 0.0 {
            self.scene
                .clouds
                .iter()
                .filter(|cloud| {
                    self.scene.shown(cloud)
                        && !cloud.metadata.attributes.iter().any(|a| a.name == "normal")
                })
                .map(|cloud| cloud.name.clone())
                .collect()
        } else {
            Vec::new()
        };
        let open_output = std::mem::take(&mut self.look_panel.open_output).then_some(true);
        egui::ScrollArea::vertical().show(ui, |ui| {
            let look = &mut self.look;
            section(ui, "Points", None, |ui| {
                drag(ui, "Point size", &mut look.point_size, 0.25..=8.0, 0.05);
                ui.horizontal(|ui| {
                    ui.radio_value(&mut look.mode, LookModeDto::Solid, "Solid");
                    ui.radio_value(&mut look.mode, LookModeDto::SeeThrough, "See-through");
                });
            });
            section(ui, "See-through", None, |ui| {
                auto_drag(
                    ui,
                    "Opacity",
                    &mut look.opacity,
                    resolved.opacity,
                    0.005..=1.0,
                    0.005,
                );
                drag(ui, "Density", &mut look.density, 0.1..=4.0, 0.02);
            });
            section(ui, "EDL", None, |ui| {
                drag(ui, "Strength", &mut look.edl_strength, 0.0..=5.0, 0.02);
                drag(ui, "Radius", &mut look.edl_radius, 1.0..=3.0, 0.02);
            });
            section(ui, "Edges", None, |ui| {
                drag(ui, "Strength", &mut look.edge_strength, 0.0..=1.0, 0.01);
                drag(ui, "Thickness", &mut look.edge_thickness, 0.5..=4.0, 0.02);
                drag(
                    ui,
                    "Sensitivity",
                    &mut look.edge_sensitivity,
                    0.0..=1.0,
                    0.01,
                );
                colour(ui, "Colour", &mut look.edge_colour);
            });
            section(ui, "Depth of field", None, |ui| {
                let focus = resolved.focus_distance.unwrap_or(0.001);
                auto_drag(
                    ui,
                    "Focus distance",
                    &mut look.focus_distance,
                    focus,
                    0.001..=f32::MAX,
                    0.05,
                );
                auto_drag(
                    ui,
                    "Aperture",
                    &mut look.aperture,
                    resolved.aperture,
                    0.0..=f32::MAX,
                    0.01,
                );
            });
            section(ui, "Fog", None, |ui| {
                drag(ui, "Amount", &mut look.fog, 0.0..=1.0, 0.01);
                colour(ui, "Colour", &mut look.fog_colour);
            });
            section(ui, "Image", None, |ui| {
                drag(ui, "Exposure", &mut look.exposure, -4.0..=4.0, 0.02);
                drag(ui, "Contrast", &mut look.contrast, 0.0..=2.0, 0.01);
                drag(ui, "Saturation", &mut look.saturation, 0.0..=2.0, 0.01);
                ui.horizontal(|ui| {
                    ui.label("Tone map");
                    ui.selectable_value(&mut look.tone_map, ToneMapDto::None, "None");
                    ui.selectable_value(&mut look.tone_map, ToneMapDto::Filmic, "Filmic");
                });
                colour(ui, "Background", &mut look.background);
            });
            section(ui, "Light", None, |ui| {
                drag(ui, "Lighting", &mut look.lighting, 0.0..=1.0, 0.01);
                sun_direction(ui, look, [resolved.sun_azimuth, resolved.sun_elevation]);
                if ui.button("Place sun for this view").clicked() {
                    let (azimuth, elevation) = auto_sun(&auto);
                    look.sun_azimuth = Some(azimuth);
                    look.sun_elevation = Some(elevation);
                }
                drag(
                    ui,
                    "Sun intensity",
                    &mut look.sun_intensity,
                    0.0..=5.0,
                    0.02,
                );
                colour(ui, "Sun colour", &mut look.sun_colour);
                drag(
                    ui,
                    "Sky intensity",
                    &mut look.sky_intensity,
                    0.0..=2.0,
                    0.01,
                );
                colour(ui, "Sky colour", &mut look.sky_colour);
                for name in &without_normals {
                    ui.label(
                        egui::RichText::new(format!(
                            "No normals in {name}: reconvert with normals for lighting."
                        ))
                        .color(theme::INK_3),
                    );
                }
            });
            section(ui, "Shadows", None, |ui| {
                drag(ui, "Strength", &mut look.shadow_strength, 0.0..=1.0, 0.01);
                drag(ui, "Softness", &mut look.shadow_softness, 0.0..=10.0, 0.05);
                auto_drag(
                    ui,
                    "Area",
                    &mut look.shadow_area,
                    resolved.shadow_area,
                    0.001..=f32::MAX,
                    0.5,
                );
            });
            section(ui, "Occlusion", None, |ui| {
                drag(
                    ui,
                    "Strength",
                    &mut look.occlusion_strength,
                    0.0..=3.0,
                    0.01,
                );
                auto_drag(
                    ui,
                    "Radius",
                    &mut look.occlusion_radius,
                    resolved.occlusion_radius,
                    0.001..=f32::MAX,
                    0.01,
                );
            });
            section(ui, "Output", open_output, |ui| self.output_section(ui));
        });
    }

    fn preset_row(&mut self, ui: &mut egui::Ui) {
        let selected = self.look_panel.selected.clone();
        let saved = selected
            .as_deref()
            .is_some_and(|n| self.saved_looks.presets.iter().any(|p| p.name == n));
        let text = match &selected {
            Some(name) if self.preset_look(name).as_ref() == Some(&self.look) => name.clone(),
            Some(_) => "Custom".to_owned(),
            // Nothing picked yet: name the first preset the look matches.
            None => BUILT_INS
                .iter()
                .map(|b| b.name)
                .chain(self.saved_looks.presets.iter().map(|p| p.name.as_str()))
                .find(|name| self.preset_look(name).as_ref() == Some(&self.look))
                .unwrap_or("Custom")
                .to_owned(),
        };
        let mut pick = None;
        egui::ComboBox::from_id_salt("look_preset")
            .selected_text(text)
            .show_ui(ui, |ui| {
                for built_in in &BUILT_INS {
                    if ui
                        .selectable_label(selected.as_deref() == Some(built_in.name), built_in.name)
                        .clicked()
                    {
                        pick = Some(built_in.name.to_owned());
                    }
                }
                if !self.saved_looks.presets.is_empty() {
                    ui.separator();
                }
                for preset in &self.saved_looks.presets {
                    if ui
                        .selectable_label(selected.as_deref() == Some(&preset.name), &preset.name)
                        .clicked()
                    {
                        pick = Some(preset.name.clone());
                    }
                }
            });
        if let Some(name) = pick {
            self.apply_look_preset(&name);
        }
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Save as…").clicked() {
                action = Some(0);
            }
            if ui.button("Duplicate").clicked() {
                action = Some(1);
            }
            for (index, label) in [(2, "Rename"), (3, "Delete")] {
                let response = ui.add_enabled(saved, egui::Button::new(label));
                if response
                    .on_disabled_hover_text(if selected.is_some() {
                        BUILT_IN_HINT
                    } else {
                        "Pick a saved look first"
                    })
                    .clicked()
                {
                    action = Some(index);
                }
            }
        });
        let name = selected.unwrap_or_else(|| "Look".to_owned());
        match action {
            Some(0) => self.look_panel.naming = Some((NameFor::Save, String::new())),
            Some(1) => {
                let copy = format!("{name} copy");
                let result = self.saved_looks.save(&copy, self.look.clone());
                if self.report(result) {
                    self.look_panel.selected = Some(copy);
                }
            }
            Some(2) => self.look_panel.naming = Some((NameFor::Rename, name)),
            Some(_) => {
                let result = self.saved_looks.delete(&name);
                if self.report(result) {
                    self.look_panel.selected = None;
                }
            }
            None => {}
        }
        self.naming_row(ui);
    }

    fn preset_look(&self, name: &str) -> Option<LookDto> {
        built_in_look(name).or_else(|| {
            self.saved_looks
                .presets
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.look.clone())
        })
    }

    fn naming_row(&mut self, ui: &mut egui::Ui) {
        let Some((kind, mut text)) = self.look_panel.naming.take() else {
            return;
        };
        let (mut done, mut cancel) = (false, false);
        ui.horizontal(|ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(140.0));
            done = ui.add(theme::primary_button("Save")).clicked()
                || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            cancel = ui.button("Cancel").clicked();
        });
        if done {
            let result = match (kind, self.look_panel.selected.clone()) {
                (NameFor::Rename, Some(from)) => self.saved_looks.rename(&from, &text),
                _ => self.saved_looks.save(&text, self.look.clone()),
            };
            if self.report(result) {
                self.look_panel.selected = Some(text.trim().to_owned());
                return;
            }
        } else if cancel {
            return;
        }
        self.look_panel.naming = Some((kind, text));
    }

    fn output_section(&mut self, ui: &mut egui::Ui) {
        let max = self.render_state.as_ref().map_or(u32::MAX, |state| {
            state.device.limits().max_texture_dimension_2d
        });
        let auto_budget = self.performance.tier().max_budget(self.performance.memory);
        let still = &mut self.render_still;
        output_rows(ui, still, &mut self.look_panel.custom_size, auto_budget);
        ui.checkbox(&mut still.transparent, "Transparent background");
        let size_check = check_output_size(still.size, max);
        let ready = self.engine.is_some()
            && self
                .scene
                .clouds
                .iter()
                .any(|cloud| self.scene.shown(cloud));
        let state = size_check
            .and_then(|()| {
                ready
                    .then_some(())
                    .ok_or("Show a cloud to render".to_owned())
            })
            .and_then(|()| match self.ortho_run {
                Some(_) => Err("An orthophoto export is running".to_owned()),
                None => Ok(()),
            });
        let response = ui.add_enabled(state.is_ok(), theme::primary_button("Render still…"));
        let response = match &state {
            Err(reason) => response.on_disabled_hover_text(reason),
            Ok(()) => response,
        };
        if let Err(reason) = &state {
            ui.label(egui::RichText::new(reason).color(theme::INK_3));
        }
        if response.clicked() {
            self.start_picker(&ui.ctx().clone(), DialogKind::RenderStill);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::Tool;
    use crate::commands::Command;
    use egui_kittest::kittest::{NodeT, Queryable};

    #[test]
    fn render_still_selects_the_render_tool() {
        let mut harness = crate::app::tests::app_harness();
        let ctx = harness.ctx.clone();
        harness.state_mut().run_command(&ctx, Command::RenderStill);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Render);
        assert!(harness
            .state()
            .dock
            .find_tab(&crate::app::dock::Panel::Look)
            .is_some());
        harness.state_mut().set_tool(Tool::Navigate);
        harness.run();
        assert!(harness
            .state()
            .dock
            .find_tab(&crate::app::dock::Panel::Look)
            .is_none());
    }

    fn render_harness() -> egui_kittest::Harness<'static, crate::app::CirrusApp> {
        let mut harness = crate::app::tests::app_harness();
        harness.state_mut().set_tool(Tool::Render);
        harness.run();
        harness.get_by_label("Look").click();
        harness.run();
        harness
    }

    #[test]
    fn place_sun_freezes_auto() {
        let mut harness = render_harness();
        harness.state_mut().apply_look_preset("Daylight");
        // Looking along +x: view azimuth 0.
        harness.state_mut().scene.camera.yaw = std::f64::consts::PI;
        harness.run();
        assert_eq!(harness.state().look.sun_azimuth, None);
        harness
            .get_by_label("Place sun for this view")
            .click_accesskit();
        harness.run();
        let look = &harness.state().look;
        assert_eq!(look.sun_azimuth.map(|a| a.round()), Some(140.0));
        assert_eq!(look.sun_elevation, Some(35.0));
    }

    #[test]
    fn look_panel_names_clouds_without_normals() {
        let mut harness = render_harness();
        let mut cloud = crate::scene::tests::cloud(1, 0.0, 10.0, vec![]);
        cloud.name = "scan_01".to_owned();
        harness.state_mut().scene.add_cloud(cloud).unwrap();
        harness.state_mut().apply_look_preset("Daylight");
        harness.run();
        harness.get_by_label("No normals in scan_01: reconvert with normals for lighting.");
        harness.state_mut().apply_look_preset("Classic");
        harness.run();
        assert!(harness
            .query_by_label("No normals in scan_01: reconvert with normals for lighting.")
            .is_none());
    }

    #[test]
    fn new_app_starts_with_the_classic_look() {
        let harness = crate::app::tests::app_harness();
        assert_eq!(
            harness.state().look,
            super::built_in_look("Classic").unwrap()
        );
    }

    #[test]
    fn built_in_cannot_be_renamed_or_deleted() {
        let mut harness = render_harness();
        harness.state_mut().apply_look_preset("Daylight");
        harness.run();
        for label in ["Rename", "Delete"] {
            assert!(harness.get_by_label(label).accesskit_node().is_disabled());
        }
        harness.state_mut().apply_look_preset("X-ray");
        harness.run();
        let xray = super::built_in_look("X-ray").unwrap();
        assert_eq!(harness.state().look, xray);
    }
}
