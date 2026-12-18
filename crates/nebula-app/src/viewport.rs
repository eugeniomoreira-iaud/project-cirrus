use eframe::egui;
use glam::DVec3;
use nebula_render::{Camera, CloudKey, CloudView, Pane, PickHit, ViewerEngine};

use crate::handles::{handle_lines, GizmoView, Handle};
use crate::input::{
    apply_navigation, logical_delta_to_physical, logical_position_to_physical, ViewportInput,
};
use crate::scene::project_segment;

#[derive(Default)]
pub struct ViewportTexture {
    id: Option<egui::TextureId>,
    /// Viewport revision or preview generation, and whether it is the preview.
    source: (u64, bool),
}

impl ViewportTexture {
    /// Frees the registered target before its engine is replaced; the next
    /// frame registers the new engine's target.
    pub fn release(&mut self, render_state: &eframe::egui_wgpu::RenderState) {
        if let Some(id) = self.id.take() {
            render_state.renderer.write().free_texture(&id);
        }
        self.source = (0, false);
    }
}

#[derive(Debug)]
pub struct ViewportFrame {
    pub viewport: [u32; 2],
    pub pointer_pixel: Option<[u32; 2]>,
    /// A left click (not a drag) inside a non-empty viewport at `pointer_pixel`.
    pub clicked: bool,
    /// Screen area of the viewport, for overlays drawn above it.
    pub rect: egui::Rect,
    /// The central panel's rect, set even without an engine.
    pub area: egui::Rect,
    pub interacting: bool,
    /// Engine frame preparation and queue submission, on the UI thread.
    pub render_ms: f64,
    /// The preview sample failed this frame.
    pub preview_error: Option<String>,
    /// The lasso drag ended this frame.
    pub lasso_released: bool,
    /// Modifiers held when the current or last lasso drag started.
    pub lasso_modifiers: egui::Modifiers,
    /// The viewport's response; `None` without an engine.
    pub response: Option<egui::Response>,
    /// The half of a split viewport under the pointer; true is the right one.
    pub half: Option<bool>,
}

/// Appends a lasso vertex in physical pixels, skipping a repeat of the last.
pub fn push_lasso_point(polygon: &mut Vec<[f64; 2]>, pixel: [f64; 2]) {
    if polygon.last() != Some(&pixel) {
        polygon.push(pixel);
    }
}

/// A measurement drawn over the viewport: world path (`closed` adds the
/// last-to-first edge), label (empty while pending) and whether it is highlighted.
pub struct MeasureMark {
    pub path: Vec<DVec3>,
    pub closed: bool,
    pub label: String,
    pub selected: bool,
}

/// A registration pick: a numbered disc in its pair's colour; `label` marks
/// the pick whose match is awaited with a dashed ring and that text.
#[derive(Clone, Debug, PartialEq)]
pub struct PickMark {
    pub world: DVec3,
    pub number: usize,
    pub colour: egui::Color32,
    pub label: Option<String>,
}

/// Inspect-tool state. Each click gets a new request ID; bumping the ID
/// without a click drops whatever answer is still pending.
#[derive(Default)]
pub struct Inspector {
    request: u64,
    result: Option<Option<PickHit>>,
}

impl Inspector {
    pub fn invalidate(&mut self) {
        self.request += 1;
    }

    pub fn request(&mut self, engine: &mut ViewerEngine, pixel: [u32; 2]) {
        self.request += 1;
        engine.request_pick(self.request, pixel);
    }

    /// Whether a readback answers the latest click of the current tool epoch.
    pub fn is_current(&self, request: u64) -> bool {
        request == self.request
    }

    pub fn accept(&mut self, request: u64, hit: Option<PickHit>) {
        if request == self.request {
            self.result = Some(hit);
        }
    }
}

/// The inspect result as a card in the viewport's bottom-left corner.
pub fn show_inspect_card(
    ctx: &egui::Context,
    viewport: egui::Rect,
    inspector: &Inspector,
    clouds: &[crate::scene::CloudState],
    classes: &crate::classes::ClassTable,
) {
    egui::Area::new(egui::Id::new("inspect_card"))
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(
            viewport.left_bottom()
                + egui::vec2(crate::theme::VIEWPORT_INSET, -crate::theme::VIEWPORT_INSET),
        )
        .movable(false)
        .show(ctx, |ui| {
            crate::theme::popover_frame()
                .show(ui, |ui| inspect_card(ui, inspector, clouds, classes));
        });
}

/// Name and value rows of a pick; rows the hit lacks are left out.
fn inspect_rows(
    hit: &PickHit,
    cloud_name: &str,
    world: DVec3,
    classes: &crate::classes::ClassTable,
) -> Vec<(String, String)> {
    let mut rows = vec![
        ("X".to_owned(), format!("{:.3}", world.x)),
        ("Y".to_owned(), format!("{:.3}", world.y)),
        ("Z".to_owned(), format!("{:.3}", world.z)),
    ];
    if let Some([r, g, b]) = hit.rgb {
        rows.push(("RGB".to_owned(), format!("{r} {g} {b}")));
    }
    if let Some(intensity) = hit.intensity {
        rows.push(("Intensity".to_owned(), intensity.to_string()));
    }
    let code = hit
        .extras
        .iter()
        .find(|(name, _)| name == "classification")
        .map(|(_, value)| *value as u32);
    if let Some(code) = code {
        let class = classes.entries().find(|entry| entry.index == code);
        rows.push((
            "Class".to_owned(),
            class.map_or(code.to_string(), |entry| format!("{code} {}", entry.name)),
        ));
    }
    rows.push(("Cloud".to_owned(), cloud_name.to_owned()));
    if let Some([x, y, z]) = hit.normal {
        rows.push(("Normal".to_owned(), format!("{x:.3} {y:.3} {z:.3}")));
    }
    rows.extend(
        hit.extras
            .iter()
            .filter(|(name, _)| name != "classification")
            .map(|(name, value)| (name.clone(), value.to_string())),
    );
    rows
}

fn inspect_card(
    ui: &mut egui::Ui,
    inspector: &Inspector,
    clouds: &[crate::scene::CloudState],
    classes: &crate::classes::ClassTable,
) {
    use crate::theme;
    ui.set_width(theme::POPOVER_CONTENT_WIDTH);
    let footer = |ui: &mut egui::Ui, text: String| {
        ui.label(egui::RichText::new(text).small().color(theme::INK_3));
    };
    let disclaimer =
        "Picks use the currently loaded detail, not a full-resolution nearest-point search.";
    let hit = match &inspector.result {
        None => {
            ui.label("Click a displayed point.");
            return footer(ui, disclaimer.to_owned());
        }
        Some(None) => {
            ui.label("No displayed point there.");
            return footer(ui, disclaimer.to_owned());
        }
        Some(Some(hit)) => hit,
    };
    let Some(cloud) = clouds.iter().find(|cloud| cloud.key == hit.point.cloud) else {
        ui.label("That cloud is no longer open.");
        return;
    };
    let world = cloud.view.transform.local_to_world(
        hit.point.local_position,
        DVec3::from_array(cloud.metadata.offset),
    );
    let rows = inspect_rows(hit, &cloud.name, world, classes);
    egui::Grid::new("inspect_rows")
        .num_columns(2)
        .spacing(theme::INSPECT_GRID_SPACING)
        .show(ui, |ui| {
            for (name, value) in rows {
                ui.label(egui::RichText::new(name).color(theme::INK_3));
                ui.label(theme::mono(value, theme::CHROME_TEXT));
                ui.end_row();
            }
        });
    ui.add_space(theme::INSPECT_FOOTER_GAP);
    footer(
        ui,
        format!(
            "Node {} record {}",
            hit.point.node_name, hit.point.record_index
        ),
    );
    footer(ui, disclaimer.to_owned());
}

/// The second view of a split viewport: `cloud` alone in the right half with
/// its own camera. Everything else draws in the left half with the scene's.
/// Only the pair marks are painted over either half.
pub struct Split<'a> {
    pub cloud: CloudKey,
    pub camera: &'a mut Camera,
    pub marks: Vec<PickMark>,
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ctx: &egui::Context,
    startup_error: Option<&str>,
    camera: &mut Camera,
    clouds: &[CloudView],
    overlay: Option<(DVec3, Vec<[DVec3; 2]>)>,
    marks: &[MeasureMark],
    engine: Option<&mut ViewerEngine>,
    render_state: Option<&eframe::egui_wgpu::RenderState>,
    texture: &mut ViewportTexture,
    moving_draw_cap: u64,
    mut lasso: Option<&mut Vec<[f64; 2]>>,
    slab: &[[DVec3; 2]],
    guides: &[[DVec3; 2]],
    selection_edges: &[[DVec3; 2]],
    plane_picks: &[DVec3],
    pair_marks: &[PickMark],
    gizmo: Option<&GizmoView>,
    clip_view: Option<&crate::clip_handles::ClipView>,
    mut preview: Option<(
        &nebula_render::quality::Look,
        &mut crate::app::preview::PreviewState,
        [u32; 2],
        Option<u64>,
    )>,
    section: Option<&SectionView>,
    // The camera and viewport the engine renders instead of the user's.
    render_view: Option<(Camera, [u32; 2])>,
    contours: &[nebula_core::contour::Contour],
    mut split: Option<Split<'_>>,
) -> ViewportFrame {
    let mut frame = ViewportFrame {
        half: None,
        viewport: [1, 1],
        pointer_pixel: None,
        clicked: false,
        interacting: false,
        rect: egui::Rect::NOTHING,
        area: egui::Rect::NOTHING,
        render_ms: 0.0,
        preview_error: None,
        lasso_released: false,
        lasso_modifiers: egui::Modifiers::NONE,
        response: None,
    };
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(crate::theme::VIEWPORT))
        .show(ctx, |ui| {
            frame.area = ui.max_rect();
            if let Some(message) = startup_error {
                ui.colored_label(ui.visuals().error_fg_color, message);
                return;
            }
            let (Some(engine), Some(render_state)) = (engine, render_state) else {
                return;
            };
            let usable = ui.available_size().min_elem() >= 1.0;
            let logical_size = ui.available_size().max(egui::Vec2::splat(1.0));
            let pixels_per_point = ctx.pixels_per_point();
            let viewport = [
                (logical_size.x * pixels_per_point).round().max(1.0) as u32,
                (logical_size.y * pixels_per_point).round().max(1.0) as u32,
            ];
            frame.viewport = viewport;

            let (rect, response) =
                ui.allocate_exact_size(logical_size, egui::Sense::click_and_drag());
            frame.rect = rect;
            let pointer_delta = response.drag_delta();
            // A handle drag owns the left button and the wheel.
            let captured = gizmo.is_some_and(|gizmo| gizmo.captured)
                || clip_view.is_some_and(|view| view.captured)
                || section.is_some_and(|view| view.captured);
            let wheel = if response.hovered() && !captured {
                ctx.input(|input| input.smooth_scroll_delta.y) / 50.0
            } else {
                0.0
            };
            let (left_down, middle_down, right_down) = ctx.input(|input| {
                (
                    input.pointer.button_down(egui::PointerButton::Primary),
                    input.pointer.button_down(egui::PointerButton::Middle),
                    input.pointer.button_down(egui::PointerButton::Secondary),
                )
            });
            // A split viewport's left width, and the screen x where it ends.
            let left = (viewport[0] / 2).max(1);
            let middle = rect.min.x + left as f32 / pixels_per_point;
            let mut navigated = (&mut *camera, viewport);
            if let Some(split) = split.as_mut() {
                frame.half = response.hover_pos().map(|at| at.x >= middle);
                // A drag stays with the half it started in.
                let at = ctx
                    .input(|input| input.pointer.press_origin())
                    .or_else(|| response.hover_pos());
                navigated.1 = [left, viewport[1]];
                if at.is_some_and(|at| at.x >= middle) {
                    navigated.0 = &mut *split.camera;
                }
            }
            apply_navigation(
                navigated.0,
                ViewportInput {
                    hovered: response.hovered(),
                    dragging: response.dragged(),
                    keyboard_owned: ctx.wants_keyboard_input(),
                    pointer_delta: logical_delta_to_physical(
                        [pointer_delta.x, pointer_delta.y],
                        pixels_per_point,
                    ),
                    wheel: f64::from(wheel),
                    middle_down: middle_down && !captured,
                    // The lasso tool draws with the left button instead of orbiting.
                    left_down: left_down && lasso.is_none() && !captured,
                    right_down: right_down && !captured,
                    shift_down: ctx.input(|input| input.modifiers.shift),
                },
                navigated.1,
            );
            if let Some(polygon) = lasso.as_deref_mut() {
                let modifiers_id = egui::Id::new("lasso_modifiers");
                if response.drag_started_by(egui::PointerButton::Primary) {
                    polygon.clear();
                    let modifiers = ctx.input(|input| input.modifiers);
                    ctx.data_mut(|data| data.insert_temp(modifiers_id, modifiers));
                }
                frame.lasso_modifiers =
                    ctx.data(|data| data.get_temp(modifiers_id).unwrap_or_default());
                if response.dragged_by(egui::PointerButton::Primary) {
                    if let Some(position) = response.interact_pointer_pos() {
                        let pixel = (position - rect.min) * pixels_per_point;
                        push_lasso_point(polygon, [f64::from(pixel.x), f64::from(pixel.y)]);
                    }
                }
                frame.lasso_released = response.drag_stopped_by(egui::PointerButton::Primary);
            }
            frame.pointer_pixel = response.interact_pointer_pos().map(|position| {
                logical_position_to_physical(
                    [position.x, position.y],
                    [rect.min.x, rect.min.y],
                    pixels_per_point,
                    viewport,
                )
            });
            frame.clicked = usable
                && !captured
                && response.clicked()
                && response
                    .interact_pointer_pos()
                    .is_some_and(|position| rect.contains(position));
            frame.interacting =
                (response.dragged() && !(lasso.is_some() && left_down)) || wheel != 0.0;
            frame.response = Some(response);

            // Decided here, not from the previous frame: on a slow adapter one
            // frame outlasts the whole settle window.
            if frame.interacting && render_view.is_none() {
                engine.set_draw_cap(moving_draw_cap);
            }
            let render_begin = std::time::Instant::now();
            let (view_camera, view_size) = render_view.unwrap_or((camera.clone(), viewport));
            let mut clouds = clouds.to_vec();
            if let Some(split) = &split {
                for view in &mut clouds {
                    let moving = view.key == split.cloud;
                    view.pane = Some(Pane {
                        camera: if moving {
                            split.camera.clone()
                        } else {
                            camera.clone()
                        },
                        x: if moving { left } else { 0 },
                        width: if moving { viewport[0] - left } else { left },
                    });
                }
            }
            engine.set_view(view_camera, view_size, clouds);
            let mut encoder =
                render_state
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("cirrus viewport encoder"),
                    });
            engine.prepare_frame(&render_state.device, &render_state.queue, &mut encoder);
            render_state.queue.submit([encoder.finish()]);
            engine.after_submit(&render_state.queue);
            if let Some((look, state, _, scrub)) = preview.as_mut() {
                // A finished still drops the targets, and detail still
                // streaming in changes the image: start over.
                if !engine.quality_resident()
                    || engine.selection_status() == nebula_render::SelectionStatus::Loading
                {
                    **state = Default::default();
                }
                if let Some((index, accumulated)) =
                    state.next((camera.clone(), viewport, (*look).clone(), *scrub))
                {
                    let (device, queue) = (&render_state.device, &render_state.queue);
                    let mut encoder =
                        device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("cirrus preview encoder"),
                        });
                    // min(setting, 2048): every shadow map setting is at least 2048 (R77).
                    let result = engine
                        .render_sample(device, queue, &mut encoder, look, 2048, index, accumulated)
                        .and_then(|()| engine.finish_preview(queue, &mut encoder));
                    queue.submit([encoder.finish()]);
                    frame.preview_error = result.err();
                    ctx.request_repaint();
                }
            }
            frame.render_ms = crate::dev_log::millis(render_begin.elapsed());

            let preview_view = preview.is_some().then(|| engine.preview_view()).flatten();
            let source =
                preview_view.map_or((engine.viewport_revision(), false), |(_, g)| (g, true));
            if source != texture.source {
                let mut renderer = render_state.renderer.write();
                if let Some(id) = texture.id.take() {
                    renderer.free_texture(&id);
                }
                texture.id = preview_view
                    .map(|(view, _)| view)
                    .or_else(|| engine.color_view())
                    .map(|view| {
                        renderer.register_native_texture(
                            &render_state.device,
                            view,
                            wgpu::FilterMode::Linear,
                        )
                    });
                texture.source = source;
            }

            ui.painter().rect_filled(rect, 0.0, crate::theme::VIEWPORT);
            if let Some(id) = texture.id {
                ui.painter().image(
                    id,
                    rect,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
            if let Some(split) = split {
                let halves = [
                    (&*camera, left, rect.min.x..=middle, pair_marks),
                    (
                        &*split.camera,
                        viewport[0] - left,
                        middle..=rect.max.x,
                        &split.marks[..],
                    ),
                ];
                for (camera, width, x, marks) in halves {
                    let half = egui::Rect::from_x_y_ranges(x, rect.y_range());
                    let size = [width.max(1), viewport[1]];
                    paint_pair_marks(&ui.painter_at(half), camera, size, marks);
                }
                let divider = egui::Stroke::new(2.0_f32, crate::theme::SURFACE);
                ui.painter().vline(middle, rect.y_range(), divider);
                return;
            }
            if let Some((_, _, output, _)) = preview {
                let guide = crate::app::preview::frame_guide(rect, output);
                let painter = ui.painter_at(rect);
                for side in [
                    egui::Rect::from_x_y_ranges(rect.x_range(), rect.top()..=guide.top()),
                    egui::Rect::from_x_y_ranges(rect.x_range(), guide.bottom()..=rect.bottom()),
                    egui::Rect::from_x_y_ranges(rect.left()..=guide.left(), guide.y_range()),
                    egui::Rect::from_x_y_ranges(guide.right()..=rect.right(), guide.y_range()),
                ] {
                    painter.rect_filled(side, 0.0, crate::theme::BACKDROP);
                }
            }
            if let Some((pivot, edges)) = overlay {
                paint_overlay(ui.painter_at(rect), camera, viewport, pivot, &edges);
            }
            let painter = ui.painter_at(rect);
            let to_screen = screen_mapper(rect, viewport);
            let box_stroke =
                egui::Stroke::new(crate::theme::SELECTION_BOX_WIDTH, crate::theme::SKY);
            for [start, end] in selection_edges {
                if let Some([start, end]) = project_segment(camera, viewport, *start, *end) {
                    painter.extend(egui::Shape::dashed_line(
                        &[to_screen(start), to_screen(end)],
                        box_stroke,
                        crate::theme::GUIDE_DASH,
                        crate::theme::GUIDE_GAP,
                    ));
                }
            }
            paint_measurements(ui.painter_at(rect), camera, viewport, marks);
            paint_contours(ui.painter_at(rect), camera, viewport, contours);
            let stroke = egui::Stroke::new(1.5_f32, crate::theme::PENDING);
            for [start, end] in slab {
                if let Some([start, end]) = project_segment(camera, viewport, *start, *end) {
                    painter.line_segment([to_screen(start), to_screen(end)], stroke);
                }
            }
            let guide = egui::Stroke::new(crate::theme::GUIDE_WIDTH, crate::theme::GUIDE);
            for [start, end] in guides {
                if let Some([start, end]) = project_segment(camera, viewport, *start, *end) {
                    painter.line_segment([to_screen(start), to_screen(end)], guide);
                }
            }
            paint_plane_picks(&painter, camera, viewport, plane_picks);
            paint_pair_marks(&painter, camera, viewport, pair_marks);
            if let Some(polygon) = lasso.filter(|polygon| polygon.len() > 1) {
                let mut points = polygon
                    .iter()
                    .map(|&[x, y]| to_screen(glam::DVec2::new(x, y)))
                    .collect::<Vec<_>>();
                points.push(points[0]);
                painter.add(egui::Shape::line(
                    points,
                    egui::Stroke::new(2.0_f32, crate::theme::PENDING),
                ));
            }
            if let Some(view) = clip_view {
                paint_clip_view(&painter, camera, viewport, view);
            }
            if let Some(view) = section {
                paint_section(&painter, camera, viewport, view);
            }
            if let Some(gizmo) = gizmo {
                paint_gizmo(&painter, camera, viewport, gizmo, pixels_per_point);
            }
        });
    frame
}

/// The applied section's slab outline and move arrow, in the Section tool.
pub struct SectionView {
    pub edges: Vec<[DVec3; 2]>,
    /// The fitted lines' world endpoints.
    pub lines: Vec<[DVec3; 2]>,
    /// Slab centre to arrow tip.
    pub arrow: [DVec3; 2],
    /// The pointer is on the arrow, or drags it.
    pub hot: bool,
    /// An arrow drag owns the left button, through its release.
    pub captured: bool,
    /// Height, or the offset from the press while dragging.
    pub label: Option<String>,
}

/// Draws the slab outline and its arrow with the label at the tip.
fn paint_section(painter: &egui::Painter, camera: &Camera, viewport: [u32; 2], view: &SectionView) {
    let to_screen = screen_mapper(painter.clip_rect(), viewport);
    let guide = egui::Stroke::new(crate::theme::GUIDE_WIDTH, crate::theme::GUIDE);
    for [start, end] in &view.lines {
        if let Some([a, b]) = project_segment(camera, viewport, *start, *end) {
            painter.line_segment([to_screen(a), to_screen(b)], guide);
        }
    }
    let stroke = egui::Stroke::new(1.5_f32, crate::theme::PENDING);
    for [start, end] in &view.edges {
        if let Some([a, b]) = project_segment(camera, viewport, *start, *end) {
            painter.line_segment([to_screen(a), to_screen(b)], stroke);
        }
    }
    let [start, end] = view.arrow;
    let Some([a, b]) = project_segment(camera, viewport, start, end) else {
        return;
    };
    let width = if view.hot { 3.0_f32 } else { 2.0 };
    painter.arrow(
        to_screen(a),
        to_screen(b) - to_screen(a),
        egui::Stroke::new(width, crate::theme::PENDING),
    );
    if let Some(label) = &view.label {
        paint_label(
            painter,
            egui::Align2::LEFT_CENTER,
            to_screen(b) + egui::vec2(6.0, 0.0),
            label,
        );
    }
}

/// Draws the scene box outline and the grabbed face or edge.
fn paint_clip_view(
    painter: &egui::Painter,
    camera: &Camera,
    viewport: [u32; 2],
    view: &crate::clip_handles::ClipView,
) {
    let to_screen = screen_mapper(painter.clip_rect(), viewport);
    let segment = |[start, end]: [DVec3; 2]| {
        project_segment(camera, viewport, start, end).map(|[a, b]| [to_screen(a), to_screen(b)])
    };
    let stroke = egui::Stroke::new(1.0_f32, crate::theme::SKY);
    for edge in &view.edges {
        if let Some(points) = segment(*edge) {
            painter.line_segment(points, stroke);
        }
    }
    if let Some(face) = view.face {
        // ponytail: a face crossing the near plane is not filled.
        let points = face
            .iter()
            .map(|point| segment([*point, *point]).map(|[a, _]| a))
            .collect::<Option<Vec<_>>>();
        if let Some(points) = points {
            painter.add(egui::Shape::convex_polygon(
                points,
                crate::theme::SKY.gamma_multiply(0.18),
                egui::Stroke::new(2.0_f32, crate::theme::SKY),
            ));
        }
    }
    if let Some(points) = view.edge.and_then(segment) {
        painter.line_segment(points, egui::Stroke::new(3.0_f32, crate::theme::SKY));
    }
}

/// Draws the Transform handles in axis colours, the active one wider, with
/// a letter per axis and the drag's delta beside the centre.
fn paint_gizmo(
    painter: &egui::Painter,
    camera: &Camera,
    viewport: [u32; 2],
    gizmo: &GizmoView,
    pixels_per_point: f32,
) {
    use crate::theme::{
        AXIS_X, AXIS_Y, AXIS_Z, CHROME_TEXT, HANDLE_HEAD, HANDLE_HOVER_WIDTH, HANDLE_WIDTH,
        LABEL_GAP,
    };
    let to_screen = screen_mapper(painter.clip_rect(), viewport);
    let lines = handle_lines(camera, viewport, gizmo.center, gizmo.mode, pixels_per_point);
    let mut lettered = Vec::new();
    for (handle, points) in lines {
        let (Handle::Arrow(axis) | Handle::Ring(axis)) = handle;
        let colour = [AXIS_X, AXIS_Y, AXIS_Z][axis];
        let width = if gizmo.active == Some(handle) {
            HANDLE_HOVER_WIDTH
        } else {
            HANDLE_WIDTH
        };
        let points: Vec<egui::Pos2> = points.into_iter().map(&to_screen).collect();
        let letter_at = match handle {
            Handle::Arrow(_) => {
                let (start, tip) = (points[0], points[1]);
                let along = (tip - start).normalized();
                let across = along.rot90() * HANDLE_HEAD * 0.5;
                let base = tip - along * HANDLE_HEAD;
                painter.line_segment([start, base], egui::Stroke::new(width, colour));
                painter.add(egui::Shape::convex_polygon(
                    vec![tip, base + across, base - across],
                    colour,
                    egui::Stroke::NONE,
                ));
                tip + along * (LABEL_GAP + CHROME_TEXT * 0.5)
            }
            Handle::Ring(_) => {
                let top = points
                    .iter()
                    .copied()
                    .min_by(|a, b| a.y.total_cmp(&b.y))
                    .unwrap_or_default();
                painter.add(egui::Shape::line(points, egui::Stroke::new(width, colour)));
                top - egui::vec2(0.0, LABEL_GAP + CHROME_TEXT * 0.5)
            }
        };
        if lettered.contains(&handle) {
            continue;
        }
        lettered.push(handle);
        painter.text(
            letter_at,
            egui::Align2::CENTER_CENTER,
            ["X", "Y", "Z"][axis],
            egui::FontId::monospace(CHROME_TEXT),
            colour,
        );
    }
    let center = project_segment(camera, viewport, gizmo.center, gizmo.center);
    if let (Some(label), Some([center, _])) = (&gizmo.label, center) {
        let at = to_screen(center) + egui::vec2(LABEL_GAP * 4.0, -LABEL_GAP * 4.0);
        paint_label(painter, egui::Align2::LEFT_BOTTOM, at, label);
    }
}

/// Draws the numbered plane pick discs and, until the plane is complete,
/// dashed guide lines between consecutive picks.
fn paint_plane_picks(
    painter: &egui::Painter,
    camera: &Camera,
    viewport: [u32; 2],
    picks: &[DVec3],
) {
    let to_screen = screen_mapper(painter.clip_rect(), viewport);
    let project = |point: DVec3| {
        project_segment(camera, viewport, point, point).map(|[pixel, _]| to_screen(pixel))
    };
    let points = picks.iter().map(|&pick| project(pick)).collect::<Vec<_>>();
    if picks.len() < 3 {
        let stroke = egui::Stroke::new(crate::theme::GUIDE_WIDTH, crate::theme::GUIDE);
        for pair in points.windows(2) {
            if let [Some(a), Some(b)] = pair {
                painter.extend(egui::Shape::dashed_line(
                    &[*a, *b],
                    stroke,
                    crate::theme::GUIDE_DASH,
                    crate::theme::GUIDE_GAP,
                ));
            }
        }
    }
    for (index, point) in points.into_iter().enumerate() {
        let Some(point) = point else { continue };
        painter.circle_filled(point, crate::theme::PICK_RADIUS, crate::theme::PENDING);
        painter.text(
            point,
            egui::Align2::CENTER_CENTER,
            (index + 1).to_string(),
            egui::FontId::monospace(crate::theme::PICK_TEXT),
            crate::theme::VIEWPORT,
        );
    }
}

/// Draws the registration picks: numbered discs, and a dashed ring with its
/// label around the pick awaiting a match.
fn paint_pair_marks(
    painter: &egui::Painter,
    camera: &Camera,
    viewport: [u32; 2],
    marks: &[PickMark],
) {
    use crate::theme::{GUIDE_DASH, GUIDE_GAP, GUIDE_WIDTH, LABEL_GAP, PICK_RADIUS, PICK_TEXT};
    let to_screen = screen_mapper(painter.clip_rect(), viewport);
    for mark in marks {
        let Some([pixel, _]) = project_segment(camera, viewport, mark.world, mark.world) else {
            continue;
        };
        let point = to_screen(pixel);
        painter.circle_filled(point, PICK_RADIUS, mark.colour);
        painter.text(
            point,
            egui::Align2::CENTER_CENTER,
            mark.number.to_string(),
            egui::FontId::monospace(PICK_TEXT),
            crate::theme::SURFACE,
        );
        if let Some(label) = &mark.label {
            let ring = PICK_RADIUS + 4.0;
            let circle: Vec<_> = (0..=32)
                .map(|i| {
                    let angle = i as f32 / 32.0 * std::f32::consts::TAU;
                    point + ring * egui::vec2(angle.cos(), angle.sin())
                })
                .collect();
            painter.extend(egui::Shape::dashed_line(
                &circle,
                egui::Stroke::new(GUIDE_WIDTH, mark.colour),
                GUIDE_DASH,
                GUIDE_GAP,
            ));
            let at = point + egui::vec2(ring + LABEL_GAP, 0.0);
            paint_label(painter, egui::Align2::LEFT_CENTER, at, label);
        }
    }
}

/// A label on a `VIEWPORT` plate anchored at `at`; the plate keeps it legible
/// over bright points.
fn paint_label(painter: &egui::Painter, align: egui::Align2, at: egui::Pos2, text: &str) {
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        egui::FontId::monospace(crate::theme::CHROME_TEXT),
        crate::theme::viewport_text(),
    );
    let plate = align
        .anchor_size(at, galley.size())
        .expand2(crate::theme::LABEL_PAD);
    painter.rect_filled(plate, crate::theme::LABEL_RADIUS, crate::theme::VIEWPORT);
    painter.galley(
        plate.min + crate::theme::LABEL_PAD,
        galley,
        crate::theme::viewport_text(),
    );
}

/// Draws the selected cloud's clip-box wireframe and pivot crosshair.
fn paint_overlay(
    painter: egui::Painter,
    camera: &Camera,
    viewport: [u32; 2],
    pivot: DVec3,
    edges: &[[DVec3; 2]],
) {
    let to_screen = screen_mapper(painter.clip_rect(), viewport);
    let clip_stroke = egui::Stroke::new(1.0_f32, crate::theme::SKY);
    for [start, end] in edges {
        if let Some([start, end]) = project_segment(camera, viewport, *start, *end) {
            painter.line_segment([to_screen(start), to_screen(end)], clip_stroke);
        }
    }
    if let Some([center, _]) = project_segment(camera, viewport, pivot, pivot) {
        let center = to_screen(center);
        let stroke = egui::Stroke::new(2.0_f32, crate::theme::SKY);
        for arm in [egui::vec2(8.0, 0.0), egui::vec2(0.0, 8.0)] {
            painter.line_segment([center - arm, center + arm], stroke);
        }
    }
}

/// Maps physical viewport pixels to screen points inside `rect`.
fn screen_mapper(rect: egui::Rect, viewport: [u32; 2]) -> impl Fn(glam::DVec2) -> egui::Pos2 {
    let scale = rect.size() / egui::vec2(viewport[0] as f32, viewport[1] as f32);
    move |pixel| rect.min + egui::vec2(pixel.x as f32, pixel.y as f32) * scale
}

/// Draws each measurement's path, vertex rings and label.
fn paint_measurements(
    painter: egui::Painter,
    camera: &Camera,
    viewport: [u32; 2],
    marks: &[MeasureMark],
) {
    let to_screen = screen_mapper(painter.clip_rect(), viewport);
    let project = |point: DVec3| {
        project_segment(camera, viewport, point, point).map(|[pixel, _]| to_screen(pixel))
    };
    for mark in marks {
        let color = if mark.selected {
            crate::theme::SKY
        } else {
            crate::theme::MEASURE
        };
        let stroke = egui::Stroke::new(2.0_f32, color);
        let mut legs: Vec<[DVec3; 2]> = mark.path.windows(2).map(|w| [w[0], w[1]]).collect();
        if let (true, Some(&last), Some(&first)) = (
            mark.closed && mark.path.len() > 2,
            mark.path.last(),
            mark.path.first(),
        ) {
            legs.push([last, first]);
        }
        for [start, end] in &legs {
            if let Some([a, b]) = project_segment(camera, viewport, *start, *end) {
                painter.line_segment([to_screen(a), to_screen(b)], stroke);
            }
        }
        for point in mark.path.iter().copied().filter_map(project) {
            painter.circle_stroke(point, 4.0, stroke);
        }
        let middle = legs
            .last()
            .and_then(|[start, end]| project((*start + *end) * 0.5));
        if let Some(middle) = middle.filter(|_| !mark.label.is_empty()) {
            let at = middle - egui::vec2(0.0, crate::theme::LABEL_GAP);
            paint_label(&painter, egui::Align2::CENTER_BOTTOM, at, &mark.label);
        }
    }
}

/// Contour lines in the guide colour, index lines twice as wide.
fn paint_contours(
    painter: egui::Painter,
    camera: &Camera,
    viewport: [u32; 2],
    contours: &[nebula_core::contour::Contour],
) {
    let to_screen = screen_mapper(painter.clip_rect(), viewport);
    for contour in contours {
        let width = crate::theme::GUIDE_WIDTH * if contour.index { 2.0 } else { 1.0 };
        let stroke = egui::Stroke::new(width, crate::theme::GUIDE);
        let point = |p: &[f64; 3]| DVec3::from(*p);
        let closing = match (
            contour.closed,
            contour.points.last(),
            contour.points.first(),
        ) {
            (true, Some(last), Some(first)) => Some([last, first]),
            _ => None,
        };
        let legs = contour
            .points
            .windows(2)
            .map(|w| [&w[0], &w[1]])
            .chain(closing);
        for [start, end] in legs {
            if let Some([a, b]) = project_segment(camera, viewport, point(start), point(end)) {
                painter.line_segment([to_screen(a), to_screen(b)], stroke);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{inspect_rows, push_lasso_point};
    use glam::DVec3;
    use nebula_render::{PickHit, PointRef};

    #[test]
    fn inspect_rows_name_class_and_skip_missing() {
        let mut classes = crate::classes::ClassTable::default();
        classes.register_histogram(&[0, 0, 5]);
        let mut hit = PickHit {
            point: PointRef {
                cloud: nebula_render::CloudKey {
                    id: 1,
                    generation: 1,
                },
                node_name: "r0".to_owned(),
                record_index: 7,
                local_position: DVec3::ZERO,
            },
            rgb: None,
            intensity: Some(9),
            normal: None,
            extras: vec![("classification".to_owned(), 2.0), ("gps".to_owned(), 1.5)],
        };
        let rows = inspect_rows(&hit, "Site", DVec3::new(1.0, 2.0, 3.0), &classes);
        let rows = rows
            .iter()
            .map(|(n, v)| (n.as_str(), v.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            rows,
            [
                ("X", "1.000"),
                ("Y", "2.000"),
                ("Z", "3.000"),
                ("Intensity", "9"),
                ("Class", "2 Ground"),
                ("Cloud", "Site"),
                ("gps", "1.5"),
            ]
        );
        hit.extras[0].1 = 40.0;
        let rows = inspect_rows(&hit, "Site", DVec3::ZERO, &classes);
        assert!(rows.contains(&("Class".to_owned(), "40".to_owned())));
    }

    #[test]
    fn lasso_polygon_drops_duplicate_points() {
        let mut polygon = Vec::new();
        for pixel in [[1.0, 2.0], [1.0, 2.0], [3.0, 2.0], [3.0, 2.0], [1.0, 2.0]] {
            push_lasso_point(&mut polygon, pixel);
        }
        assert_eq!(polygon, [[1.0, 2.0], [3.0, 2.0], [1.0, 2.0]]);
    }
}
