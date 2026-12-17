//! The Results tab: one row per registration, section, analysis run or the
//! georeference, oldest first.

use eframe::egui;

use super::{format_count, CirrusApp};
use crate::commands::Command;
use crate::scene::Scene;
use crate::section::SectionKind;
use crate::theme;

/// One Results row; the number is the record's or section's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResultRow {
    Registration(u64),
    Section(u64),
    Analysis(u64),
    Georeference,
    /// Plane `index` (0-based) of Planes run `id`, shown under its run.
    Plane(u64, u32),
    Ground,
}

/// Every row, oldest `created` first.
pub(crate) fn result_rows(scene: &Scene) -> Vec<ResultRow> {
    let mut rows: Vec<(i64, ResultRow)> = scene
        .registrations
        .iter()
        .map(|record| (record.created, ResultRow::Registration(record.id)))
        .chain(
            scene
                .sections
                .iter()
                .map(|section| (section.created, ResultRow::Section(section.id))),
        )
        .chain(
            scene
                .analysis
                .runs
                .iter()
                .map(|run| (run.created, ResultRow::Analysis(run.id))),
        )
        .chain(
            scene
                .georeference
                .iter()
                .map(|record| (record.created, ResultRow::Georeference)),
        )
        .chain(
            scene
                .ground
                .iter()
                .map(|model| (model.created, ResultRow::Ground)),
        )
        .collect();
    rows.sort_by_key(|row| row.0);
    rows.into_iter().map(|row| row.1).collect()
}

/// (title, metric) as the row shows them.
pub(crate) fn row_text(scene: &Scene, row: ResultRow) -> Option<(String, String)> {
    match row {
        ResultRow::Registration(id) => {
            let record = scene.registrations.iter().find(|record| record.id == id)?;
            Some((
                format!(
                    "Registration · {} to {}",
                    record.moving.name, record.target.name
                ),
                record.metric_text(),
            ))
        }
        ResultRow::Section(id) => {
            let section = scene.sections.iter().find(|section| section.id == id)?;
            let title = match section.kind {
                SectionKind::Horizontal => {
                    format!("{} · horizontal {:.3} m", section.name, section.origin[2])
                }
                SectionKind::Vertical => {
                    format!("{} · vertical {:.2} m", section.name, section.thickness)
                }
            };
            let metric = section
                .points
                .map_or("—".to_owned(), |n| format!("{} pts", format_count(n)));
            Some((title, metric))
        }
        ResultRow::Analysis(id) => {
            let run = scene.analysis.runs.iter().find(|run| run.id == id)?;
            let metric = if stale_run(scene, id).is_some() {
                "Not current".to_owned()
            } else {
                run.metric.clone()
            };
            Some((run.title.clone(), metric))
        }
        ResultRow::Plane(id, index) => {
            let run = scene.analysis.runs.iter().find(|run| run.id == id)?;
            crate::planes_job::plane_text(run, index as usize)
        }
        ResultRow::Georeference => {
            let record = scene.georeference.as_ref()?;
            let points = record.residuals.iter().flatten().count();
            let crs = scene.crs.map_or(String::new(), |c| format!(" · EPSG:{c}"));
            Some((
                format!("Georeference · {points} points{crs}"),
                format!("RMS {} mm", crate::registration::mm(record.rms)),
            ))
        }
        ResultRow::Ground => Some(scene.ground.as_ref()?.row_text()),
    }
}

/// `Not current: Scan 3 moved since` for the first stale field of the run.
fn stale_run(scene: &Scene, run: u64) -> Option<String> {
    scene
        .analysis
        .fields
        .iter()
        .filter(|field| field.run == run)
        .find_map(|field| crate::analysis::stale_text(scene, field))
}

impl CirrusApp {
    /// The Results tab title: `Results`, or `Results N` with rows.
    pub(super) fn results_title(&self) -> String {
        match result_rows(&self.scene).len() {
            0 => "Results".to_owned(),
            count => format!("Results {count}"),
        }
    }

    pub(super) fn results_section(&mut self, ui: &mut egui::Ui) {
        let rows = self.with_plane_rows(result_rows(&self.scene));
        self.results_selected.retain(|row| rows.contains(row));
        if rows.is_empty() {
            ui.label(
                egui::RichText::new(
                    "Registrations, sections, the georeference and analysis runs appear here.",
                )
                .color(theme::INK_3),
            );
            return;
        }
        let mut click = None;
        let mut export = None;
        let mut show_chart = None;
        let mut rename = None;
        let mut remove_id = None;
        let mut look = None;
        let mut colour = None;
        let mut remove_run = None;
        let mut recompute = None;
        let mut fit_id = None;
        let mut export_section = None;
        let mut export_georef = false;
        let mut export_analysis = None;
        let mut export_ground = false;
        let mut number = 0;
        for row in rows.iter().copied() {
            let Some((title, metric)) = row_text(&self.scene, row) else {
                continue;
            };
            let open = match row {
                ResultRow::Registration(id) => self
                    .scene
                    .registrations
                    .iter()
                    .find(|r| r.id == id)
                    .and_then(|record| {
                        self.scene
                            .clouds
                            .iter()
                            .find(|cloud| cloud.persistent_cloud_id == record.moving.id)
                            .map(|cloud| cloud.key)
                    }),
                ResultRow::Section(_)
                | ResultRow::Analysis(_)
                | ResultRow::Georeference
                | ResultRow::Plane(..)
                | ResultRow::Ground => None,
            };
            let selected = match row {
                ResultRow::Section(id) => {
                    self.results_selected.contains(&row)
                        || self.scene.sections.iter().any(|s| s.id == id && s.applied)
                }
                _ => self.results_selected.contains(&row),
            };
            ui.horizontal(|ui| {
                if matches!(row, ResultRow::Plane(..)) {
                    ui.add_space(ui.spacing().indent);
                } else {
                    number += 1;
                    ui.label(
                        theme::mono(format!("#{number}"), theme::COUNT_TEXT).color(theme::INK_3),
                    );
                }
                if let ResultRow::Section(id) = row {
                    if let Some((_, name)) =
                        self.results_renaming.as_mut().filter(|(at, _)| *at == id)
                    {
                        let field = ui.add(egui::TextEdit::singleline(name).desired_width(120.0));
                        if field.lost_focus() {
                            // Escape or an empty name keeps the old one.
                            let new = name.trim().to_owned();
                            if !new.is_empty() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                rename = Some((id, new));
                            }
                            self.results_renaming = None;
                        } else {
                            field.request_focus();
                        }
                        return;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let color = if matches!(row, ResultRow::Analysis(_)) && metric == "Not current"
                    {
                        theme::WARNING
                    } else {
                        theme::INK_2
                    };
                    ui.label(theme::mono(metric, theme::COUNT_TEXT).color(color));
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let mut response = ui.add(
                            egui::Button::selectable(selected, &title)
                                .wrap_mode(egui::TextWrapMode::Truncate),
                        );
                        response = response.on_hover_text(
                            if open.is_none() && matches!(row, ResultRow::Registration(_)) {
                                format!("{title}\nCloud not open")
                            } else if let Some(text) = match row {
                                ResultRow::Analysis(id) => stale_run(&self.scene, id),
                                _ => None,
                            } {
                                format!("{title}\n{text}")
                            } else {
                                title.clone()
                            },
                        );
                        if response.clicked() {
                            click = Some((
                                row,
                                open,
                                ui.input(|i| i.modifiers.command || i.modifiers.shift),
                            ));
                        }
                        response.context_menu(|ui| match row {
                            ResultRow::Registration(id) => {
                                let record = self.scene.registrations.iter().find(|r| r.id == id);
                                let has_chart = record.is_some_and(|r| {
                                    crate::registration::report(r)
                                        .blocks
                                        .iter()
                                        .any(|b| matches!(b, crate::report::Block::Chart(_)))
                                });
                                if has_chart && ui.button("Show chart").clicked() {
                                    show_chart = Some(row);
                                    ui.close();
                                }
                                if ui.button("Export report…").clicked() {
                                    export = Some(id);
                                    ui.close();
                                }
                            }
                            ResultRow::Section(id) => {
                                if ui.button("Look along section").clicked() {
                                    look = Some(id);
                                    ui.close();
                                }
                                let state = self.section_job_state();
                                let fit =
                                    ui.add_enabled(state.is_ok(), egui::Button::new("Fit lines"));
                                if let Err(reason) = state {
                                    fit.on_disabled_hover_text(reason);
                                } else if fit.clicked() {
                                    fit_id = Some(id);
                                    ui.close();
                                }
                                let state = self.section_job_state();
                                let button = ui.add_enabled(
                                    state.is_ok(),
                                    egui::Button::new(Command::ExportSection.label()),
                                );
                                if let Err(reason) = state {
                                    button.on_disabled_hover_text(reason);
                                } else if button.clicked() {
                                    export_section = Some(id);
                                    ui.close();
                                }
                                if ui.button("Rename").clicked() {
                                    let name = self.scene.sections.iter().find(|s| s.id == id);
                                    self.results_renaming = Some((
                                        id,
                                        name.map_or_else(String::new, |s| s.name.clone()),
                                    ));
                                    ui.close();
                                }
                                let remove = egui::RichText::new("Remove").color(theme::ERROR);
                                if ui.button(remove).clicked() {
                                    remove_id = Some(id);
                                    ui.close();
                                }
                            }
                            ResultRow::Analysis(id) => {
                                let run = self.scene.analysis.runs.iter().find(|r| r.id == id);
                                let charted = run
                                    .and_then(|r| {
                                        crate::c2c_job::charts(r)
                                            .or_else(|| crate::flatness_job::charts(r))
                                    })
                                    .is_some();
                                if charted && ui.button("Show chart").clicked() {
                                    show_chart = Some(row);
                                    ui.close();
                                }
                                let tabled = run.is_some_and(|r| {
                                    [
                                        crate::planes_job::KIND,
                                        crate::thin_job::KIND,
                                        crate::features_job::KIND,
                                    ]
                                    .contains(&r.kind.as_str())
                                });
                                if (charted || tabled) && ui.button("Export report…").clicked() {
                                    export_analysis = Some(id);
                                    ui.close();
                                }
                                let first = self
                                    .scene
                                    .analysis
                                    .fields
                                    .iter()
                                    .find(|field| field.run == id);
                                let cloud = first.and_then(|field| {
                                    self.scene
                                        .clouds
                                        .iter()
                                        .find(|c| c.persistent_cloud_id == field.cloud.id)
                                        .map(|c| c.key)
                                });
                                if let Some(field) = first.map(|field| field.id) {
                                    let button = ui.add_enabled(
                                        cloud.is_some(),
                                        egui::Button::new("Colour by this"),
                                    );
                                    if cloud.is_none() {
                                        button.on_disabled_hover_text("Cloud not open");
                                    } else if button.clicked() {
                                        colour = Some((field, cloud));
                                        ui.close();
                                    }
                                }
                                if stale_run(&self.scene, id).is_some() {
                                    match self.recompute_state(id) {
                                        Ok(work) => {
                                            if ui.button("Recompute").clicked() {
                                                recompute = Some((id, work));
                                                ui.close();
                                            }
                                        }
                                        Err(reason) => {
                                            ui.add_enabled(false, egui::Button::new("Recompute"))
                                                .on_disabled_hover_text(reason);
                                        }
                                    }
                                }
                                let remove = egui::RichText::new("Remove").color(theme::ERROR);
                                if ui.button(remove).clicked() {
                                    remove_run = Some(id);
                                    ui.close();
                                }
                            }
                            ResultRow::Plane(..) => {}
                            ResultRow::Georeference => {
                                if ui.button("Show chart").clicked() {
                                    show_chart = Some(row);
                                    ui.close();
                                }
                                if ui.button("Export report…").clicked() {
                                    export_georef = true;
                                    ui.close();
                                }
                            }
                            ResultRow::Ground => {
                                if ui.button("Show chart").clicked() {
                                    show_chart = Some(row);
                                    ui.close();
                                }
                                if ui.button("Export report…").clicked() {
                                    export_ground = true;
                                    ui.close();
                                }
                            }
                        });
                    });
                });
            });
        }
        if let Some((id, work)) = recompute {
            self.start_c2c(ui.ctx(), work, Some(id));
        }
        if let Some(row) = show_chart {
            self.results_selected = vec![row];
            self.charts = Some(String::new());
        }
        if let Some((row, open, multi)) = click {
            if multi {
                match self.results_selected.iter().position(|r| *r == row) {
                    Some(at) => {
                        self.results_selected.remove(at);
                    }
                    None => self.results_selected.push(row),
                }
            } else if let ResultRow::Section(id) = row {
                let applied = self.scene.sections.iter().any(|s| s.id == id && s.applied);
                self.scene.apply_section((!applied).then_some(id));
                self.results_selected = if applied { Vec::new() } else { vec![row] };
            } else {
                self.results_selected = vec![row];
                if let ResultRow::Plane(run, index) = row {
                    if let Err(error) = self.select_plane(run, index) {
                        self.transient_error = Some(error);
                    }
                }
            }
            if let (Some(key), true) = (open, self.results_selected.contains(&row)) {
                self.scene.select_only(key);
                self.scene.fit_selected(self.viewport);
            }
        }
        if let Some((id, name)) = rename {
            if let Some(section) = self.scene.sections.iter().find(|s| s.id == id) {
                let section = crate::section::Section {
                    name,
                    ..section.clone()
                };
                self.scene.update_section(section);
            }
        }
        if let Some(id) = look {
            self.scene.look_along(id, self.viewport);
        }
        if let Some(id) = fit_id {
            self.start_fit_lines(ui.ctx(), id);
        }
        if let Some(id) = export_section {
            // The menu's row joins the targets only when it is not among them.
            let targets = self.export_section_targets();
            self.open_export_section(if targets.contains(&id) {
                targets
            } else {
                vec![id]
            });
        }
        if let Some(id) = remove_id {
            self.scene.remove_section(id);
        }
        if let Some((field, cloud)) = colour {
            if self.scene.show_field(field).is_ok() {
                if let Some(key) = cloud {
                    self.scene.select_only(key);
                }
            }
        }
        if let Some(id) = remove_run {
            let title = row_text(&self.scene, ResultRow::Analysis(id)).map(|text| text.0);
            if let (Some(title), true) = (title, self.scene.remove_run(id)) {
                self.edit_tool.message = Some(format!(
                    "Removed \u{201c}{title}\u{201d}. Ctrl Z restores it."
                ));
            }
        }
        if let Some(id) = export {
            self.start_picker(ui.ctx(), super::DialogKind::RegistrationReport { id });
        }
        if export_georef {
            self.start_picker(ui.ctx(), super::DialogKind::GeorefReport);
        }
        if let Some(id) = export_analysis {
            self.start_picker(ui.ctx(), super::DialogKind::AnalysisReport { id });
        }
        if export_ground {
            self.start_picker(ui.ctx(), super::DialogKind::GroundReport);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::dock::Panel;
    use crate::scene::tests::two_cloud_scene;
    use crate::test_support::registration_record;
    use egui_kittest::kittest::{NodeT, Queryable};

    fn record(id: u64, created: i64, moving: u64) -> crate::registration::RegistrationRecord {
        let mut record = registration_record(true);
        record.id = id;
        record.created = created;
        record.moving.id = moving;
        record
    }

    #[test]
    fn rows_follow_creation_time() {
        let mut scene = two_cloud_scene();
        scene.registrations = vec![record(1, 30, 1), record(2, 10, 2)];
        assert_eq!(
            result_rows(&scene),
            [ResultRow::Registration(2), ResultRow::Registration(1)]
        );
    }

    #[test]
    fn ground_row_follows_creation_time() {
        let mut scene = two_cloud_scene();
        scene.registrations = vec![record(1, 30, 1), record(2, 10, 2)];
        let mut model = crate::ground::tests::model();
        model.created = 20;
        scene.ground = Some(model);
        assert_eq!(
            result_rows(&scene),
            [
                ResultRow::Registration(2),
                ResultRow::Ground,
                ResultRow::Registration(1)
            ]
        );
        assert!(row_text(&scene, ResultRow::Ground)
            .unwrap()
            .0
            .starts_with("Ground model"));
    }

    #[test]
    fn registration_row_text() {
        let mut scene = two_cloud_scene();
        let mut one = record(1, 1, 1);
        one.moving.name = "Scan 3".into();
        one.target.name = "Scan 1".into();
        let metric = one.metric_text();
        scene.registrations = vec![one];
        let (title, shown) = row_text(&scene, ResultRow::Registration(1)).unwrap();
        assert_eq!(title, "Registration · Scan 3 to Scan 1");
        assert_eq!(shown, metric);
    }

    /// Brings the Results tab to the front.
    fn show_results(harness: &mut egui_kittest::Harness<'static, CirrusApp>) {
        let app = harness.state_mut();
        let at = app.dock.find_tab(&Panel::Results).expect("a Results tab");
        app.dock.set_active_tab(at);
        harness.run();
    }

    fn harness_with_records() -> egui_kittest::Harness<'static, CirrusApp> {
        let mut harness = crate::app::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        app.scene.registrations = vec![record(1, 10, 2), record(2, 20, 99)];
        harness.run();
        harness
    }

    #[test]
    fn results_tab_lists_and_counts() {
        let mut harness = harness_with_records();
        show_results(&mut harness);
        assert_eq!(harness.state().results_title(), "Results 2");
        harness.get_by_label("#1");
        harness.get_by_label("#2");
    }

    #[test]
    fn clicking_a_registration_selects_and_frames_its_cloud() {
        let mut harness = harness_with_records();
        show_results(&mut harness);
        let before = harness.state().scene.camera.target;
        let key = harness.state().scene.clouds[1].key;
        harness
            .get_all_by_label_contains("Registration ·")
            .next()
            .unwrap()
            .click();
        harness.run();
        assert_eq!(harness.state().scene.selected_clouds, [key]);
        assert_ne!(harness.state().scene.camera.target, before);
    }

    #[test]
    fn closed_cloud_row_exports_and_multi_selects() {
        let mut harness = harness_with_records();
        show_results(&mut harness);
        let titles: Vec<_> = harness
            .get_all_by_label_contains("Registration ·")
            .collect();
        assert_eq!(titles.len(), 2);
        // Row 2 (`moving 99`) has no open cloud.
        titles[1].click_secondary();
        harness.run();
        harness.get_by_label("Export report…");
        harness.key_press(egui::Key::Escape);
        harness.run();
        harness
            .get_all_by_label_contains("Registration ·")
            .nth(1)
            .unwrap()
            .click();
        harness.run();
        assert_eq!(
            harness.state().results_selected,
            [ResultRow::Registration(2)]
        );
        harness
            .get_all_by_label_contains("Registration ·")
            .next()
            .unwrap()
            .click_modifiers(egui::Modifiers::SHIFT);
        harness.run();
        assert_eq!(harness.state().results_selected.len(), 2);
    }

    fn section_scene() -> egui_kittest::Harness<'static, CirrusApp> {
        use crate::section::Section;
        use glam::DVec3;
        let mut harness = crate::app::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        app.scene.add_sections(
            vec![Section::horizontal(DVec3::new(0.0, 0.0, 3.2), 0.05)],
            false,
        );
        harness.run();
        show_results(&mut harness);
        harness
    }

    #[test]
    fn section_rows_toggle_and_remove() {
        let mut harness = section_scene();
        harness.get_by_label_contains("Section 1 ·").click();
        harness.run();
        assert!(harness.state().scene.sections[0].applied);
        harness.get_by_label("Section 1 applied");
        harness
            .get_all_by_label_contains("Section 1 ·")
            .next()
            .unwrap()
            .click_secondary();
        harness.run();
        harness.get_by_label("Remove").click();
        harness.run();
        assert!(harness.state().scene.sections.is_empty());
        assert!(harness.query_by_label("Section 1 applied").is_none());
    }

    #[test]
    fn show_chart_opens_a_registration_s_charts() {
        let mut harness = harness_with_records();
        show_results(&mut harness);
        let expected: Vec<String> =
            crate::registration::report(&harness.state().scene.registrations[0])
                .blocks
                .into_iter()
                .filter_map(|b| match b {
                    crate::report::Block::Chart(c) => Some(c.title),
                    _ => None,
                })
                .collect();
        assert!(!expected.is_empty());
        harness
            .get_all_by_label_contains("Registration ·")
            .next()
            .unwrap()
            .click_secondary();
        harness.run();
        harness.get_by_label("Show chart").click();
        harness.run();
        assert!(harness.state().dock.find_tab(&Panel::Charts).is_some());
        let titles: Vec<String> = harness
            .state()
            .shown_charts()
            .unwrap()
            .into_iter()
            .map(|c| c.title)
            .collect();
        assert_eq!(titles, expected);
    }

    #[test]
    fn selecting_a_section_with_lines_charts_it() {
        let mut harness = section_scene();
        harness.state_mut().scene.sections[0].lines = vec![cirrus_core::section::Segment {
            u1: 0.0,
            v1: 0.0,
            u2: 1.0,
            v2: 0.0,
            inliers: 40,
            rms: 0.001,
        }];
        harness.get_by_label_contains("Section 1 ·").click();
        harness.run();
        let charts = harness.state().shown_charts().unwrap();
        assert_eq!(charts[0].title, "Line-fit residuals");
    }

    #[test]
    fn results_menu_looks_along() {
        let mut harness = section_scene();
        harness
            .get_by_label_contains("Section 1 ·")
            .click_secondary();
        harness.run();
        harness.get_by_label("Look along section").click();
        harness.run();
        let camera = &harness.state().scene.camera;
        assert_eq!(camera.projection, cirrus_render::Projection::Orthographic);
    }

    #[test]
    fn section_row_text() {
        use crate::section::Section;
        use glam::DVec3;
        let mut scene = two_cloud_scene();
        scene.add_sections(
            vec![
                Section::horizontal(DVec3::new(0.0, 0.0, 3.2), 0.05),
                Section::vertical(DVec3::ZERO, DVec3::X, 0.05).unwrap(),
            ],
            false,
        );
        scene.sections[1].points = Some(1_204_330);
        let text = |id| row_text(&scene, ResultRow::Section(id)).unwrap();
        assert_eq!(
            text(1),
            ("Section 1 · horizontal 3.200 m".to_owned(), "—".to_owned())
        );
        assert_eq!(
            text(2),
            (
                "Section 2 · vertical 0.05 m".to_owned(),
                "1,204,330 pts".to_owned()
            )
        );
    }

    #[test]
    #[ignore]
    fn snapshot_results_panel() {
        use crate::section::Section;
        use glam::DVec3;
        let mut harness = harness_with_records();
        let app = harness.state_mut();
        app.scene.registrations = vec![record(1, 10, 2)];
        app.scene.add_sections(
            vec![
                Section::horizontal(DVec3::new(0.0, 0.0, 1.1), 0.05),
                Section::vertical(DVec3::ZERO, DVec3::X, 0.05).unwrap(),
            ],
            false,
        );
        app.scene.sections[1].points = Some(1_204_330);
        app.scene.sections[0].applied = true;
        let mut record = crate::georef::tests::applied_record();
        record.created = 15;
        app.scene.georeference = Some(record);
        app.scene.crs = Some(25829);
        {
            use crate::test_support::{analysis_run, field_record};
            let mut field = field_record(std::path::Path::new("d"), 0, &app.scene.clouds[0], 16);
            field.cloud.transform.translation[0] += 1.0;
            app.scene.add_run(analysis_run(0, 16), vec![field]);
        }
        show_results(&mut harness);
        harness.snapshot_options(
            "results_panel",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }

    #[test]
    fn georeference_row_and_menu() {
        let mut harness = harness_with_records();
        let app = harness.state_mut();
        let mut record = crate::georef::tests::applied_record();
        record.created = 15;
        app.scene.georeference = Some(record);
        app.scene.crs = Some(25829);
        harness.run();
        show_results(&mut harness);
        harness.get_by_label("#2");
        let title = "Georeference · 4 points · EPSG:25829";
        harness.get_by_label(title);
        harness.get_by_label("RMS 0.0 mm");
        assert_eq!(
            result_rows(&harness.state().scene)[1],
            ResultRow::Georeference
        );
        harness.get_by_label(title).click_secondary();
        harness.run();
        harness.get_by_label("Export report…");
        assert!(harness.query_by_label("Remove").is_none());
        harness.get_by_label("Show chart").click();
        harness.run();
        assert!(harness.state().dock.find_tab(&Panel::Charts).is_some());
        let charts = harness.state().shown_charts().unwrap();
        assert_eq!(charts[0].title, "Residual per point");

        harness.get_by_label(title).click();
        harness.run();
        assert_eq!(harness.state().georef_marks().len(), 4);
    }

    /// Registration at 10, a stale run at 15, a section at 20.
    fn analysis_scene() -> egui_kittest::Harness<'static, CirrusApp> {
        use crate::section::Section;
        use crate::test_support::{analysis_run, field_record};
        use glam::DVec3;
        let mut harness = crate::app::tests::app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = two_cloud_scene();
        app.scene.registrations = vec![record(1, 10, 2)];
        app.scene.add_sections(
            vec![Section::horizontal(DVec3::new(0.0, 0.0, 3.2), 0.05)],
            false,
        );
        app.scene.sections[0].created = 20;
        let mut field = field_record(std::path::Path::new("d"), 0, &app.scene.clouds[0], 15);
        field.cloud.transform.translation[0] += 1.0;
        app.scene.add_run(analysis_run(0, 15), vec![field]);
        harness.run();
        show_results(&mut harness);
        harness
    }

    #[test]
    fn analysis_rows_sort_and_read() {
        let harness = analysis_scene();
        let scene = &harness.state().scene;
        assert_eq!(
            result_rows(scene),
            [
                ResultRow::Registration(1),
                ResultRow::Analysis(1),
                ResultRow::Section(1)
            ]
        );
        assert_eq!(
            row_text(scene, ResultRow::Analysis(1)),
            Some(("Test · Cloud 1".to_owned(), "Not current".to_owned()))
        );
        harness.get_by_label("#2");
    }

    #[test]
    fn c2c_row_menu_has_chart_and_report() {
        use crate::analysis::Coverage;
        use crate::c2c_job::{C2cParams, C2cSummary};
        let mut harness = analysis_scene();
        let app = harness.state_mut();
        let run = &mut app.scene.analysis.runs[0];
        run.kind = "C2C".to_owned();
        run.title = "C2C · Cloud 1 to Cloud 2".to_owned();
        run.params = serde_json::to_value(C2cParams {
            compared: 1,
            reference: 2,
            cutoff: 0.1,
            tolerance: 0.005,
            coverage: Coverage::WholeCloud,
            m3c2: None,
        })
        .unwrap();
        run.summary = serde_json::to_value(C2cSummary::default()).unwrap();
        let id = run.id;
        harness.run();
        harness
            .get_by_label("C2C · Cloud 1 to Cloud 2")
            .click_secondary();
        harness.run();
        harness.get_by_label("Export report…");
        harness.get_by_label("Colour by this");
        harness.get_by_label("Remove");
        harness.get_by_label("Show chart").click();
        harness.run();
        let app = harness.state();
        assert_eq!(app.results_selected, [ResultRow::Analysis(id)]);
        let titles: Vec<String> = app
            .shown_charts()
            .unwrap()
            .into_iter()
            .map(|c| c.title)
            .collect();
        assert_eq!(titles, ["Distance"]);
    }

    #[test]
    fn flatness_row_menu_has_chart_and_report() {
        use crate::flatness_job::{FlatParams, FlatSummary};
        let mut harness = analysis_scene();
        let run = &mut harness.state_mut().scene.analysis.runs[0];
        run.kind = "Flatness".to_owned();
        run.title = "Flatness · Cloud 1 · Floor".to_owned();
        run.params = serde_json::to_value(FlatParams {
            cloud: 1,
            straightedge: 2.0,
            eye: [0.0; 3],
        })
        .unwrap();
        run.summary = serde_json::to_value(FlatSummary::default()).unwrap();
        harness.run();
        harness
            .get_by_label("Flatness · Cloud 1 · Floor")
            .click_secondary();
        harness.run();
        harness.get_by_label("Export report…");
        harness.get_by_label("Colour by this");
        harness.get_by_label("Remove");
        harness.get_by_label("Show chart").click();
        harness.run();
        let titles: Vec<String> = harness
            .state()
            .shown_charts()
            .unwrap()
            .into_iter()
            .map(|c| c.title)
            .collect();
        assert_eq!(titles, ["Residuals", "Profile"]);
    }

    #[test]
    fn analysis_row_menu() {
        let mut harness = analysis_scene();
        let open = |harness: &mut egui_kittest::Harness<'static, CirrusApp>| {
            harness.get_by_label("Test · Cloud 1").click_secondary();
            harness.run();
        };
        open(&mut harness);
        let recompute = harness.get_by_label("Recompute");
        assert!(recompute.accesskit_node().is_disabled());
        recompute.hover();
        harness.run();
        harness.get_by_label("Recompute is not available for Test yet");
        harness.get_by_label("Remove");
        harness.get_by_label("Colour by this").click();
        harness.run();
        assert!(harness.state().scene.analysis.shown.contains_key(&1));
        open(&mut harness);
        harness.get_by_label("Remove").click();
        harness.run();
        let app = harness.state();
        assert!(app.scene.analysis.runs.is_empty());
        assert!(app.scene.analysis.fields.is_empty());
        assert!(app.scene.analysis.shown.is_empty());
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Removed \u{201c}Test · Cloud 1\u{201d}. Ctrl Z restores it.")
        );
        let scene = &mut harness.state_mut().scene;
        assert!(scene.undo());
        assert_eq!(scene.analysis.runs.len(), 1);
        assert_eq!(scene.analysis.fields.len(), 1);
        assert!(scene.analysis.shown.contains_key(&1));
        assert!(scene.redo());
        assert!(scene.analysis.runs.is_empty() && scene.analysis.shown.is_empty());
    }

    #[test]
    fn window_menu_lists_results() {
        assert!(Panel::MENU.contains(&Panel::Results));
        let mut harness = harness_with_records();
        show_results(&mut harness);
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.run_command(&ctx, crate::commands::Command::TogglePanel(Panel::Results));
        harness.run();
        assert!(harness
            .state()
            .dock
            .iter_all_tabs()
            .all(|(_, tab)| *tab != Panel::Results));
        harness.get_by_label("Window").click();
        harness.run();
        harness
            .get_all_by_role(egui::accesskit::Role::CheckBox)
            .find(|n| {
                n.accesskit_node()
                    .label()
                    .is_some_and(|l| l.ends_with("Results"))
            })
            .expect("a Results row")
            .click();
        harness.run();
        assert!(harness
            .state()
            .dock
            .iter_all_tabs()
            .any(|(_, tab)| *tab == Panel::Results));
    }
}
