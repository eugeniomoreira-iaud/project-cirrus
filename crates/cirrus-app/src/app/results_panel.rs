//! The Results tab: one row per registration, oldest first.

use eframe::egui;

use super::CirrusApp;
use crate::scene::Scene;
use crate::theme;

/// One Results row; the number is the record's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResultRow {
    Registration(u64),
}

/// Every row, oldest `created` first.
pub(crate) fn result_rows(scene: &Scene) -> Vec<ResultRow> {
    let mut rows: Vec<(i64, ResultRow)> = scene
        .registrations
        .iter()
        .map(|record| (record.created, ResultRow::Registration(record.id)))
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
    }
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
        let rows = result_rows(&self.scene);
        self.results_selected.retain(|row| rows.contains(row));
        if rows.is_empty() {
            ui.label(
                egui::RichText::new("Registrations and sections appear here.").color(theme::INK_3),
            );
            return;
        }
        let mut click = None;
        let mut export = None;
        for (index, row) in rows.iter().copied().enumerate() {
            let Some((title, metric)) = row_text(&self.scene, row) else {
                continue;
            };
            let ResultRow::Registration(id) = row;
            let open = self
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
                });
            let selected = self.results_selected.contains(&row);
            ui.horizontal(|ui| {
                ui.label(
                    theme::mono(format!("#{}", index + 1), theme::COUNT_TEXT).color(theme::INK_3),
                );
                let mut response = ui.add(egui::Button::selectable(selected, &title));
                if open.is_none() {
                    response = response.on_hover_text("Cloud not open");
                }
                if response.clicked() {
                    click = Some((
                        row,
                        open,
                        ui.input(|i| i.modifiers.command || i.modifiers.shift),
                    ));
                }
                response.context_menu(|ui| {
                    if ui.button("Export report…").clicked() {
                        export = Some(id);
                        ui.close();
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(theme::mono(metric, theme::COUNT_TEXT).color(theme::INK_2));
                });
            });
        }
        if let Some((row, open, multi)) = click {
            if multi {
                match self.results_selected.iter().position(|r| *r == row) {
                    Some(at) => {
                        self.results_selected.remove(at);
                    }
                    None => self.results_selected.push(row),
                }
            } else {
                self.results_selected = vec![row];
            }
            if let (Some(key), true) = (open, self.results_selected.contains(&row)) {
                self.scene.select_only(key);
                self.scene.fit_selected(self.viewport);
            }
        }
        if let Some(id) = export {
            self.start_picker(ui.ctx(), super::DialogKind::RegistrationReport { id });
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
