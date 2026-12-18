//! The Section tool: clicks place the applied slab, the arrow moves it.

use eframe::egui;
use glam::{DMat4, DVec2, DVec3};
use nebula_core::Aabb;
use nebula_render::PickHit;

use super::{NebulaApp, Tool};
use crate::clip_handles::{edges, line_parameter};
use crate::handles::{pixel_ray, segment_distance, world_per_pixel};
use crate::scene::project_segment;
use crate::section::{series, Section, SectionKind, MIN_THICKNESS};
use crate::theme::{self, HANDLE_HIT};
use crate::viewport::SectionView;

/// On-screen length of the move arrow, in points.
const ARROW_LENGTH: f64 = 60.0;

pub(crate) struct SectionEdit {
    pub kind: SectionKind,
    pub thickness: f64,
    /// The vertical section's first pick.
    pub pick_a: Option<DVec3>,
    /// New section was pressed: the next pick creates instead of editing.
    pub new: bool,
    pub series: bool,
    pub step: f64,
    pub count: u32,
    /// The section at the press and the press's parameter along its normal.
    drag: Option<(Section, f64)>,
    /// A press removed a fitted line: the release is not a click.
    removed: bool,
}

impl Default for SectionEdit {
    fn default() -> Self {
        Self {
            kind: SectionKind::Horizontal,
            thickness: 0.05,
            pick_a: None,
            new: false,
            series: false,
            step: 0.5,
            count: 5,
            drag: None,
            removed: false,
        }
    }
}

impl SectionEdit {
    /// Drops the pending pick, New section and a drag.
    pub(super) fn leave(&mut self) {
        self.pick_a = None;
        self.new = false;
        self.drag = None;
        self.removed = false;
    }
}

/// The slab's centre and its unit normal.
fn axis(section: &Section, bounds: Aabb) -> (DVec3, DVec3) {
    let b = section.clip_box(bounds).bounds;
    let centre = (DVec3::from_array(b.min) + DVec3::from_array(b.max)) / 2.0;
    (centre, section.normal())
}

/// The section's fitted segments as world endpoints.
fn world_lines(section: &Section) -> Vec<[DVec3; 2]> {
    section
        .lines
        .iter()
        .map(|line| {
            [
                section.uv_to_world([line.u1, line.v1]),
                section.uv_to_world([line.u2, line.v2]),
            ]
        })
        .collect()
}

impl NebulaApp {
    /// A canvas click: creates a section, or re-places the applied one.
    pub(super) fn section_pick(&mut self, hit: Option<PickHit>) {
        let Some(hit) = hit else {
            return;
        };
        let Some(cloud) = self
            .scene
            .clouds
            .iter()
            .find(|cloud| cloud.key == hit.point.cloud)
        else {
            return;
        };
        let point = cloud.view.transform.local_to_world(
            hit.point.local_position,
            DVec3::from_array(cloud.metadata.offset),
        );
        let edit = &mut self.section_edit;
        let placed = match edit.kind {
            SectionKind::Horizontal => Section::horizontal(point, edit.thickness),
            SectionKind::Vertical => {
                let Some(a) = edit.pick_a.take() else {
                    edit.pick_a = Some(point);
                    return;
                };
                let Some(section) = Section::vertical(a, point, edit.thickness) else {
                    // Under 1 mm from the first pick: keep waiting for B.
                    edit.pick_a = Some(a);
                    return;
                };
                section
            }
        };
        let editing = self.scene.applied_section().filter(|_| !edit.new).cloned();
        match editing {
            Some(old) => self.scene.update_section(Section {
                kind: placed.kind,
                origin: placed.origin,
                yaw: placed.yaw,
                length: placed.length,
                ..old
            }),
            None => {
                let sections = if edit.series {
                    series(&placed, edit.step, edit.count)
                } else {
                    vec![placed]
                };
                self.scene.add_sections(sections, true);
                self.section_edit.new = false;
            }
        }
    }

    /// Drives the arrow handle; returns what to paint.
    pub(super) fn update_section_handle(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
    ) -> Option<SectionView> {
        let applied = self.scene.applied_section().cloned();
        let (Some(section), Some(bounds), Tool::Section) =
            (applied, self.scene.all_bounds(), self.tool)
        else {
            self.section_edit.drag = None;
            return None;
        };
        let (position, pressed, down) = ctx.input(|input| {
            (
                input.pointer.latest_pos(),
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
            )
        });
        let ppp = ctx.pixels_per_point();
        let pixel = position.map(|position| {
            let pixel = (position - rect.min) * ppp;
            DVec2::new(f64::from(pixel.x), f64::from(pixel.y))
        });
        let camera = self.scene.camera.clone();
        let viewport = self.viewport;
        let parameter = |section: &Section, pixel| {
            let (centre, normal) = axis(section, bounds);
            let (origin, direction) = pixel_ray(&camera, viewport, pixel);
            line_parameter(centre, normal, origin, direction)
        };
        // The release frame stays captured, so it is not a click.
        let mut captured = self.section_edit.drag.is_some() || self.section_edit.removed;
        let mut section = section;
        if let Some((start, from)) = &self.section_edit.drag {
            if let (true, Some(now)) = (down, pixel.and_then(|pixel| parameter(start, pixel))) {
                section = start.moved(now - from);
                self.scene.update_section(section.clone());
            }
        }
        if !down {
            self.section_edit.drag = None;
            self.section_edit.removed = false;
        }
        let (centre, normal) = axis(&section, bounds);
        let length = ARROW_LENGTH * f64::from(ppp) * world_per_pixel(&camera, viewport, centre);
        let arrow = [centre, centre + normal * length];
        let over = pixel.filter(|_| {
            position.is_some_and(|position| {
                rect.contains(position)
                    && ctx
                        .layer_id_at(position)
                        .is_some_and(|layer| layer.order == egui::Order::Background)
            })
        });
        let near = over.is_some_and(|pixel| {
            project_segment(&camera, viewport, arrow[0], arrow[1]).is_some_and(|segment| {
                segment_distance(pixel, segment) <= f64::from(HANDLE_HIT * ppp)
            })
        });
        if let (false, true, true, Some(pixel)) = (captured, pressed, near, over) {
            if let Some(from) = parameter(&section, pixel) {
                self.section_edit.drag = Some((section.clone(), from));
                captured = true;
            }
        }
        if let (false, true, Some(pixel)) = (captured, pressed, over.filter(|_| !near)) {
            let reach = f64::from(HANDLE_HIT * ppp);
            let nearest = world_lines(&section)
                .iter()
                .enumerate()
                .filter_map(|(index, [a, b])| {
                    let segment = project_segment(&camera, viewport, *a, *b)?;
                    Some((index, segment_distance(pixel, segment)))
                })
                .filter(|(_, distance)| *distance <= reach)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((index, _)) = nearest {
                // The slab is unchanged, so `update_section` keeps the other lines.
                section.lines.remove(index);
                self.scene.update_section(section.clone());
                self.section_edit.removed = true;
                captured = true;
            }
        }
        let label = match (&self.section_edit.drag, section.kind) {
            (Some((start, _)), _) => {
                let offset = DVec3::from_array(section.origin) - DVec3::from_array(start.origin);
                Some(format!("{:+.3} m", offset.dot(normal)))
            }
            (None, SectionKind::Horizontal) => Some(format!("{:.3} m", section.origin[2])),
            (None, SectionKind::Vertical) => None,
        };
        if self.section_edit.drag.is_some() {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if near {
            ctx.set_cursor_icon(egui::CursorIcon::Grab);
        }
        Some(SectionView {
            edges: edges(&section.clip_box(bounds), DMat4::IDENTITY),
            lines: world_lines(&section),
            arrow,
            hot: near || self.section_edit.drag.is_some(),
            captured,
            label,
        })
    }

    /// The Section tool's options bar entries.
    pub(super) fn section_options(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        for (kind, label) in [
            (SectionKind::Horizontal, "Horizontal"),
            (SectionKind::Vertical, "Vertical"),
        ] {
            if ui
                .selectable_label(self.section_edit.kind == kind, label)
                .clicked()
            {
                self.section_edit.kind = kind;
                self.section_edit.pick_a = None;
            }
        }
        let applied = self.scene.applied_section().cloned();
        if let Some(mut section) = applied.filter(|s| s.kind == SectionKind::Horizontal) {
            ui.label("Height");
            let field = theme::with_mono_numbers(ui, |ui| {
                ui.add(
                    egui::DragValue::new(&mut section.origin[2])
                        .speed(0.01)
                        .fixed_decimals(3)
                        .suffix(" m"),
                )
            });
            if field.changed() {
                self.scene.update_section(section);
            }
        }
        let applied = self.scene.applied_section().cloned();
        ui.label("Thickness");
        let mut thickness = applied
            .as_ref()
            .map_or(self.section_edit.thickness, |section| section.thickness);
        let field = theme::with_mono_numbers(ui, |ui| {
            ui.add(
                egui::DragValue::new(&mut thickness)
                    .range(MIN_THICKNESS..=f64::MAX)
                    .speed(0.01)
                    .fixed_decimals(3)
                    .suffix(" m"),
            )
        });
        if field.changed() {
            let thickness = thickness.max(MIN_THICKNESS);
            self.section_edit.thickness = thickness;
            if let Some(section) = applied.clone() {
                self.scene.update_section(Section {
                    thickness,
                    ..section
                });
            }
        }
        if let Some(section) = applied.filter(|s| s.kind == SectionKind::Vertical) {
            if ui.button("Flip").clicked() {
                let flip = !section.flip;
                self.scene.update_section(Section { flip, ..section });
            }
        }
        ui.label("Show:");
        ui.selectable_value(&mut self.scene.section_dim, false, "Slab only");
        ui.selectable_value(&mut self.scene.section_dim, true, "Slab + context dimmed");
        let edit = &mut self.section_edit;
        ui.checkbox(&mut edit.series, "Series");
        ui.add_enabled_ui(edit.series, |ui| {
            ui.label("Step");
            theme::with_mono_numbers(ui, |ui| {
                ui.add(
                    egui::DragValue::new(&mut edit.step)
                        .range(0.01..=f64::MAX)
                        .speed(0.01)
                        .fixed_decimals(2)
                        .suffix(" m"),
                )
            });
            ui.label("Count");
            theme::with_mono_numbers(ui, |ui| {
                ui.add(egui::DragValue::new(&mut edit.count).range(2..=100))
            });
        });
        if ui
            .selectable_label(self.section_edit.new, "New section")
            .clicked()
        {
            self.section_edit.new = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;
    use egui_kittest::kittest::Queryable;
    use glam::{DVec2, DVec3};
    use nebula_render::{CloudKey, PickHit, PointRef};

    use crate::app::section_tool::world_lines;
    use crate::app::tests::app_harness;
    use crate::app::{NebulaApp, Tool};
    use crate::commands::{Command, RailGroup, RAIL_GROUPS};
    use crate::scene::project_segment;
    use crate::section::{Section, SectionKind, MIN_THICKNESS};
    use nebula_core::section::Segment;

    type Harness = egui_kittest::Harness<'static, NebulaApp>;

    fn harness() -> Harness {
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        harness.run();
        harness
    }

    /// A hit on cloud 1 at world `point`.
    fn hit(app: &NebulaApp, point: DVec3) -> Option<PickHit> {
        let cloud = &app.scene.clouds[0];
        let offset = DVec3::from_array(cloud.metadata.offset);
        let local = cloud
            .view
            .transform
            .local_to_world_matrix(offset)
            .inverse()
            .transform_point3(point);
        Some(PickHit {
            point: PointRef {
                cloud: CloudKey {
                    id: 1,
                    generation: 0,
                },
                node_name: "r0".to_owned(),
                record_index: 0,
                local_position: local,
            },
            rgb: None,
            intensity: None,
            normal: None,
            extras: Vec::new(),
        })
    }

    fn pick(app: &mut NebulaApp, x: f64, y: f64, z: f64) {
        let hit = hit(app, DVec3::new(x, y, z));
        app.section_pick(hit);
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn s_opens_the_section_tool() {
        let mut harness = harness();
        harness.key_press(egui::Key::S);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Section);
        let (_, members) = RAIL_GROUPS
            .iter()
            .find(|(group, _)| *group == RailGroup::Clip)
            .unwrap();
        assert!(members.contains(&Command::Tool(Tool::Section)));
    }

    #[test]
    fn a_horizontal_click_creates_and_applies_section_1() {
        let mut harness = harness();
        let app = harness.state_mut();
        app.set_tool(Tool::Section);
        pick(app, 0.0, 0.0, 1.5);
        assert_eq!(app.scene.sections.len(), 1);
        let section = &app.scene.sections[0];
        assert_eq!(section.name, "Section 1");
        near(section.origin[2], 1.5);
        assert!(section.applied);
        assert!(app.scene.cloud_views()[0].section_clip.is_some());
    }

    #[test]
    fn two_vertical_clicks_create_a_slab() {
        let mut harness = harness();
        let app = harness.state_mut();
        app.set_tool(Tool::Section);
        app.section_edit.kind = SectionKind::Vertical;
        pick(app, 0.0, 0.0, 0.5);
        assert!(app.section_edit.pick_a.is_some());
        // The same spot again: no section, A stays pending.
        pick(app, 0.0, 0.0, 0.7);
        assert!(app.scene.sections.is_empty());
        assert!(app.section_edit.pick_a.is_some());
        pick(app, 2.0, 0.0, 0.5);
        assert_eq!(app.scene.sections.len(), 1);
        let section = &app.scene.sections[0];
        near(section.length, 2.0);
        near(section.yaw, 0.0);
        assert!(app.section_edit.pick_a.is_none());
    }

    #[test]
    fn editing_the_applied_section_replaces_it() {
        let mut harness = harness();
        let app = harness.state_mut();
        app.set_tool(Tool::Section);
        pick(app, 0.0, 0.0, 1.0);
        pick(app, 0.0, 0.0, 2.0);
        assert_eq!(app.scene.sections.len(), 1);
        near(app.scene.sections[0].origin[2], 2.0);
        harness.run();
        harness.get_by_label("New section").click();
        harness.run();
        let app = harness.state_mut();
        assert!(app.section_edit.new);
        pick(app, 0.0, 0.0, 0.5);
        assert_eq!(app.scene.sections.len(), 2);
        let applied = app.scene.applied_section().unwrap();
        assert_eq!(applied.name, "Section 2");
        near(applied.origin[2], 0.5);
        assert!(!app.section_edit.new);
    }

    #[test]
    fn a_series_click_adds_count_rows() {
        let mut harness = harness();
        let app = harness.state_mut();
        app.set_tool(Tool::Section);
        app.section_edit.series = true;
        app.section_edit.count = 5;
        pick(app, 0.0, 0.0, 1.0);
        let names: Vec<_> = app.scene.sections.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Section 1",
                "Section 2",
                "Section 3",
                "Section 4",
                "Section 5"
            ]
        );
        let applied: Vec<_> = app.scene.sections.iter().filter(|s| s.applied).collect();
        assert_eq!(applied.len(), 1);
        assert_eq!(applied[0].name, "Section 1");
        assert_eq!(crate::app::results_panel::result_rows(&app.scene).len(), 5);
    }

    #[test]
    fn thickness_is_clamped() {
        let mut harness = harness();
        let app = harness.state_mut();
        app.scene
            .add_sections(vec![Section::horizontal(DVec3::ZERO, 0.05)], true);
        for thickness in [0.0, -1.0] {
            let section = app.scene.sections[0].clone();
            app.scene.update_section(Section {
                thickness,
                ..section
            });
            assert_eq!(app.scene.sections[0].thickness, MIN_THICKNESS);
        }
    }

    #[test]
    fn escape_drops_the_first_pick_then_leaves() {
        let mut harness = harness();
        let app = harness.state_mut();
        let section = Section::vertical(DVec3::ZERO, DVec3::X, 0.05).unwrap();
        app.scene.add_sections(vec![section], true);
        app.set_tool(Tool::Section);
        app.section_edit.kind = SectionKind::Vertical;
        pick(app, 0.0, 0.0, 0.0);
        assert!(app.section_edit.pick_a.is_some());
        harness.run();
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(harness.state().section_edit.pick_a.is_none());
        assert_eq!(harness.state().tool, Tool::Section);
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Navigate);
        assert!(harness.state().scene.applied_section().is_some());
        harness.get_by_label("Section 1 applied");
    }

    #[test]
    fn dragging_the_arrow_moves_the_slab() {
        let flat = Section::horizontal(DVec3::new(0.0, 0.0, 1.0), 0.05);
        near(flat.moved(0.25).origin[2], 1.25);
        let upright = Section::vertical(DVec3::ZERO, DVec3::X, 0.05).unwrap();
        assert!(upright.normal().abs_diff_eq(DVec3::Y, 1e-12));
        near(upright.moved(0.25).origin[1], 0.25);
    }

    fn segment(u1: f64, v1: f64, u2: f64, v2: f64) -> Segment {
        Segment {
            u1,
            v1,
            u2,
            v2,
            inliers: 40,
            rms: 0.001,
        }
    }

    /// An applied horizontal section at z 0 with segments at y = -0.5 and 0.5.
    fn lined(harness: &mut Harness) -> Section {
        let app = harness.state_mut();
        let mut section = Section::horizontal(DVec3::ZERO, 0.05);
        section.lines = vec![segment(-0.5, -0.5, 0.5, -0.5), segment(-0.5, 0.5, 0.5, 0.5)];
        app.scene.add_sections(vec![section], true);
        app.tool = Tool::Section;
        app.viewport = [1440, 900];
        app.scene.applied_section().cloned().unwrap()
    }

    /// One frame of `update_section_handle` with the primary button pressed at `pixel`.
    fn press(app: &mut NebulaApp, pixel: DVec2) -> Option<crate::viewport::SectionView> {
        let ctx = egui::Context::default();
        let pos = egui::pos2(pixel.x as f32, pixel.y as f32);
        let input = egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0));
        let mut view = None;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            view = app.update_section_handle(ctx, rect);
        });
        view
    }

    fn midpoint(app: &NebulaApp, section: &Section, index: usize) -> DVec2 {
        let [a, b] = world_lines(section)[index];
        let [a, b] = project_segment(&app.scene.camera, app.viewport, a, b).unwrap();
        (a + b) / 2.0
    }

    #[test]
    fn fitted_lines_are_drawn() {
        let mut harness = harness();
        let section = lined(&mut harness);
        let view = press(harness.state_mut(), DVec2::ZERO).unwrap();
        assert_eq!(view.lines.len(), 2);
        let end = section.uv_to_world([0.5, 0.5]);
        assert!(view.lines[1][1].abs_diff_eq(end, 1e-9));
    }

    #[test]
    fn clicking_a_line_removes_it() {
        let mut harness = harness();
        let section = lined(&mut harness);
        let app = harness.state_mut();
        let pixel = midpoint(app, &section, 0);
        let view = press(app, pixel).unwrap();
        assert!(view.captured);
        assert_eq!(app.scene.sections.len(), 1);
        let left = &app.scene.applied_section().unwrap().lines;
        assert_eq!(left.len(), 1);
        near(left[0].v1, 0.5);
        assert!(app.scene.is_dirty());
    }

    #[test]
    fn clicking_beside_a_line_picks() {
        let mut harness = harness();
        let section = lined(&mut harness);
        let app = harness.state_mut();
        let pixel = midpoint(app, &section, 0) + DVec2::new(0.0, 20.0);
        let view = press(app, pixel).unwrap();
        assert!(!view.captured);
        assert_eq!(app.scene.applied_section().unwrap().lines.len(), 2);
    }
}
