//! Clip tool: grabbing clip-box faces and edges in the viewport.

use cirrus_core::Aabb;
use cirrus_render::{ClipBox, PickHit};
use eframe::egui;
use egui_phosphor::regular as icons;
use glam::{DMat4, DVec2, DVec3};

use super::dialogs::dialog_title;
use super::{CirrusApp, Tool};
use crate::clip_handles::{dragged, edges, face_corners, grip_at, vertical_edge, ClipView, Grip};
use crate::theme::{self, HANDLE_HIT};
use crate::undo::ClipTarget;

/// The box the Clip tool edits and the pointer's grip on it.
pub(crate) struct ClipEdit {
    pub target: ClipTarget,
    hover: Option<Grip>,
    pub(super) drag: Option<ClipDrag>,
    /// Esc ended a drag; the button is still down.
    cancelled: bool,
    /// Typed step for Move and Resize, in the box's frame units.
    step: f64,
    /// Typed step for Turn, in degrees.
    turn_step: f64,
    /// Points picked along a wall while aligning the scene box to it.
    pub align: Option<Vec<DVec3>>,
    /// The Boxes tab's name for the next saved box.
    save_name: String,
    /// The saved box being renamed and its new name.
    renaming: Option<(usize, String)>,
    /// The open draft, while the Clip tool is.
    pub draft: Option<ClipDraft>,
}

/// A clip box edit that Save keeps and every other exit throws away.
pub(crate) struct ClipDraft {
    /// The Boxes row an Edit opened, overwritten by Save.
    pub saved: Option<usize>,
    /// Draft ops the opening made (Fit, recall, showing the outline).
    opening: u64,
}

impl ClipEdit {
    /// A handle drag is in progress.
    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

/// `Box N` with the lowest N >= 1 no saved row uses.
pub(crate) fn next_box_name(saved: &[crate::scene::SavedBox]) -> String {
    (1..)
        .map(|n| format!("Box {n}"))
        .find(|name| saved.iter().all(|row| row.name != *name))
        .expect("unbounded")
}

impl Default for ClipEdit {
    fn default() -> Self {
        Self {
            target: ClipTarget::Scene,
            hover: None,
            drag: None,
            cancelled: false,
            step: 0.5,
            turn_step: 15.0,
            align: None,
            save_name: String::new(),
            renaming: None,
            draft: None,
        }
    }
}

/// A Boxes tab row's action.
enum SavedAction {
    Recall(usize),
    Edit(usize),
    Update(usize),
    Rename(usize, String),
    Delete(usize),
}

/// A button's change to the edited box, applied as one undo step.
enum BoxAction {
    Set(ClipBox),
    /// Create, or reset around the clouds.
    Fit,
    Remove,
}

/// `clip` moved by `delta` along its frame's axes.
fn moved(clip: ClipBox, delta: DVec3) -> ClipBox {
    ClipBox {
        bounds: Aabb::new(
            (DVec3::from_array(clip.bounds.min) + delta).to_array(),
            (DVec3::from_array(clip.bounds.max) + delta).to_array(),
        ),
        ..clip
    }
}

/// `clip` with `size` about the same centre; sizes stay positive.
fn resized(clip: ClipBox, size: DVec3) -> ClipBox {
    let min = DVec3::from_array(clip.bounds.min);
    let max = DVec3::from_array(clip.bounds.max);
    let centre = (min + max) * 0.5;
    let half = size.max(DVec3::splat(1e-3)) * 0.5;
    ClipBox {
        bounds: Aabb::new((centre - half).to_array(), (centre + half).to_array()),
        ..clip
    }
}

/// Yaw that runs a box's X axis from `a` to `b`, folded to -90°..90°.
pub(crate) fn wall_yaw(a: DVec3, b: DVec3) -> Option<f64> {
    let along = (b - a).truncate();
    (along.length() > 1e-9).then(|| {
        let yaw = along.y.atan2(along.x);
        let half_turn = std::f64::consts::PI;
        if yaw > half_turn / 2.0 {
            yaw - half_turn
        } else if yaw < -half_turn / 2.0 {
            yaw + half_turn
        } else {
            yaw
        }
    })
}

pub(super) struct ClipDrag {
    grip: Grip,
    start: ClipBox,
    press: DVec2,
}

impl CirrusApp {
    /// World matrix of `target`'s frame; `None` for a closed cloud.
    pub(super) fn clip_frame(&self, target: ClipTarget) -> Option<DMat4> {
        match target {
            ClipTarget::Scene => Some(DMat4::IDENTITY),
            ClipTarget::Cloud(key) => {
                self.scene
                    .clouds
                    .iter()
                    .find(|cloud| cloud.key == key)
                    .map(|cloud| {
                        cloud
                            .view
                            .transform
                            .local_to_world_matrix(DVec3::from_array(cloud.metadata.offset))
                    })
            }
        }
    }

    /// Pointer input on the edited box, in the Clip tool only, and what the
    /// viewport draws for the scene box and the grip.
    pub(super) fn update_clip_handles(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
    ) -> ClipView {
        let mut view = ClipView {
            edges: self
                .scene
                .scene_clip
                .filter(|clip| clip.shown)
                .map(|clip| edges(&clip, DMat4::IDENTITY))
                .unwrap_or_default(),
            ..ClipView::default()
        };
        let target = self.clip_edit.target;
        let edited = self.scene.clip_box(target).zip(self.clip_frame(target));
        let (Some((clip, frame)), Tool::Clip) = (edited, self.tool) else {
            if self.clip_edit.drag.take().is_some() {
                self.scene.commit_preview();
            }
            self.clip_edit.hover = None;
            return view;
        };
        let (escape, position, pressed, down, shift) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::Escape),
                input.pointer.latest_pos(),
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.modifiers.shift,
            )
        });
        if escape {
            if let Some(drag) = self.clip_edit.drag.take() {
                // The unchanged box commits as nothing.
                let _ = self.scene.preview_box(target, Some(drag.start));
                self.scene.commit_preview();
                self.clip_edit.cancelled = true;
            }
        }
        let ppp = ctx.pixels_per_point();
        let pixel = position.map(|position| {
            let pixel = (position - rect.min) * ppp;
            DVec2::new(f64::from(pixel.x), f64::from(pixel.y))
        });
        let over = pixel.filter(|_| {
            position.is_some_and(|position| {
                rect.contains(position)
                    && ctx
                        .layer_id_at(position)
                        .is_some_and(|layer| layer.order == egui::Order::Background)
            })
        });
        let camera = &self.scene.camera;
        if self.clip_edit.drag.is_none()
            && !self.clip_edit.cancelled
            && self.clip_edit.align.is_none()
        {
            self.clip_edit.hover = over.and_then(|pixel| {
                grip_at(
                    &clip,
                    frame,
                    camera,
                    self.viewport,
                    pixel,
                    shift,
                    f64::from(HANDLE_HIT * ppp),
                )
            });
            if let (true, Some(grip), Some(press)) = (pressed, self.clip_edit.hover, over) {
                self.clip_edit.drag = Some(ClipDrag {
                    grip,
                    start: clip,
                    press,
                });
            }
        }
        if let Some(drag) = &self.clip_edit.drag {
            match (down, pixel) {
                (true, Some(now)) => {
                    let moved = dragged(
                        &drag.start,
                        frame,
                        drag.grip,
                        camera,
                        self.viewport,
                        drag.press,
                        now,
                    );
                    if let Some(moved) = moved {
                        if let Err(error) = self.scene.preview_box(target, Some(moved)) {
                            self.transient_error = Some(error);
                        }
                    }
                }
                (true, None) => {}
                (false, _) => {
                    self.clip_edit.drag = None;
                    self.scene.commit_preview();
                }
            }
        } else if !down {
            self.clip_edit.cancelled = false;
        }
        let grip = self.clip_edit.drag.as_ref().map(|drag| drag.grip);
        view.captured = grip.is_some() || self.clip_edit.cancelled;
        if grip.is_some() {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if self.clip_edit.hover.is_some() {
            ctx.set_cursor_icon(egui::CursorIcon::Grab);
        }
        // The live box, as the drag left it this frame.
        let clip = self.scene.clip_box(target).unwrap_or(clip);
        match grip.or(self.clip_edit.hover) {
            Some(Grip::Face { axis, positive }) => {
                view.face = Some(face_corners(&clip, frame, axis, positive));
            }
            Some(Grip::Edge(index)) => view.edge = Some(vertical_edge(&clip, frame, index)),
            None => {}
        }
        view
    }
}

impl CirrusApp {
    /// Opens a draft on `clip_edit.target`: recalls row `saved` (Active and
    /// Shown on), or fits a box when the target has none, or shows a hidden
    /// outline.
    pub(super) fn begin_clip_draft(&mut self, saved: Option<usize>) {
        self.scene.begin_draft();
        let target = self.clip_edit.target;
        let clip = match saved {
            Some(index) => Some(ClipBox {
                active: true,
                shown: true,
                ..self.scene.saved_boxes[index].clip
            }),
            None => match self.scene.clip_box(target) {
                None => self.fitted(target),
                Some(clip) if !clip.shown => Some(ClipBox {
                    shown: true,
                    ..clip
                }),
                Some(_) => None,
            },
        };
        if let Some(Err(error)) = clip.map(|clip| self.scene.set_box(target, Some(clip))) {
            self.transient_error = Some(error);
        }
        let opening = self.scene.history.draft_ops().unwrap_or(0);
        if saved.is_none() {
            self.clip_edit.save_name = next_box_name(&self.scene.saved_boxes);
        }
        self.clip_edit.draft = Some(ClipDraft { saved, opening });
    }

    /// The draft saw ops beyond its opening ones or has a pending preview.
    pub(super) fn clip_draft_changed(&self) -> bool {
        let steps = self.scene.history.draft_ops().unwrap_or(0);
        self.clip_edit
            .draft
            .as_ref()
            .is_some_and(|draft| steps > draft.opening)
            || self.scene.preview.is_some()
    }

    /// Throws the draft away, restoring the box it opened on.
    pub(super) fn discard_clip_draft(&mut self) {
        if self.clip_edit.draft.take().is_none() {
            return;
        }
        self.clip_edit.drag = None;
        self.clip_edit.align = None;
        self.scene.discard_draft();
    }

    /// Keeps the draft as one undo step and stores the box in its row. An
    /// unchanged draft is undone first, so only a net change is recorded.
    pub(super) fn save_clip_draft(&mut self) {
        let target = self.clip_edit.target;
        let Some(clip) = self.scene.clip_box(target) else {
            return;
        };
        let clip = ClipBox {
            active: true,
            shown: false,
            ..clip
        };
        let saved = self.clip_edit.draft.as_ref().and_then(|draft| draft.saved);
        let changed = self.clip_draft_changed();
        if !changed {
            self.discard_clip_draft();
        }
        if self.scene.clip_box(target) != Some(clip) {
            if let Err(error) = self.scene.set_box(target, Some(clip)) {
                self.transient_error = Some(error);
            }
        }
        if changed {
            self.scene.save_draft();
        }
        self.clip_edit.draft = None;
        match saved {
            Some(index) => self.scene.saved_boxes[index].clip = clip,
            None => {
                let cloud = match target {
                    ClipTarget::Scene => None,
                    ClipTarget::Cloud(key) => self
                        .scene
                        .clouds
                        .iter()
                        .find(|cloud| cloud.key == key)
                        .map(|cloud| cloud.persistent_cloud_id),
                };
                self.scene.saved_boxes.push(crate::scene::SavedBox {
                    name: self.clip_edit.save_name.trim().to_owned(),
                    cloud,
                    clip,
                });
            }
        }
        self.scene.mark_dirty();
        self.set_tool(Tool::Navigate);
    }

    /// Moves an unchanged draft to `target`; refused while it has changes.
    pub(super) fn move_clip_draft(&mut self, target: ClipTarget, saved: Option<usize>) -> bool {
        if self.clip_draft_changed() {
            return false;
        }
        self.discard_clip_draft();
        self.clip_edit.target = target;
        self.begin_clip_draft(saved);
        true
    }

    /// The box `target` would get from Fit: around the visible clouds for the
    /// scene, around the cloud's points for a cloud.
    fn fitted(&self, target: ClipTarget) -> Option<ClipBox> {
        match target {
            ClipTarget::Cloud(key) => {
                let cloud = self.scene.clouds.iter().find(|cloud| cloud.key == key)?;
                Some(crate::scene::default_clip(&cloud.metadata))
            }
            ClipTarget::Scene => {
                let mut min = DVec3::INFINITY;
                let mut max = DVec3::NEG_INFINITY;
                for cloud in self
                    .scene
                    .clouds
                    .iter()
                    .filter(|cloud| self.scene.shown(cloud))
                {
                    let local = crate::scene::default_clip(&cloud.metadata);
                    let frame = cloud
                        .view
                        .transform
                        .local_to_world_matrix(DVec3::from_array(cloud.metadata.offset));
                    for [a, b] in edges(&local, frame) {
                        min = min.min(a).min(b);
                        max = max.max(a).max(b);
                    }
                }
                min.is_finite()
                    .then(|| ClipBox::new(Aabb::new(min.to_array(), max.to_array()), true))
            }
        }
    }

    /// Takes a pick while aligning the edited box to a wall; the second
    /// point turns the box.
    pub(super) fn clip_align_pick(&mut self, hit: Option<PickHit>) {
        let Some(points) = self.clip_edit.align.as_mut() else {
            return;
        };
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
        points.push(cloud.view.transform.local_to_world(
            hit.point.local_position,
            DVec3::from_array(cloud.metadata.offset),
        ));
        if let [a, b] = points[..] {
            self.clip_edit.align = None;
            let target = self.clip_edit.target;
            let to_frame = self.clip_frame(target).map(|frame| frame.inverse());
            let yaw = to_frame.and_then(|to_frame| {
                wall_yaw(to_frame.transform_point3(a), to_frame.transform_point3(b))
            });
            let (Some(yaw), Some(clip)) = (yaw, self.scene.clip_box(target)) else {
                self.transient_error = Some("Pick two points apart along the wall.".to_owned());
                return;
            };
            if let Err(error) = self.scene.set_box(target, Some(ClipBox { yaw, ..clip })) {
                self.transient_error = Some(error);
            }
        }
    }

    /// The non-modal Clip window, open while the Clip tool is.
    pub(super) fn clip_dialog(&mut self, ctx: &egui::Context) {
        if self.tool != Tool::Clip {
            self.clip_edit.align = None;
            return;
        }
        // The draft's cloud was closed: nothing is left to restore.
        if self.clip_edit.draft.is_some() && self.clip_frame(self.clip_edit.target).is_none() {
            self.scene.history.end_draft();
            self.clip_edit.draft = None;
            self.set_tool(Tool::Navigate);
            return;
        }
        // A cloud's box follows the selection; without one cloud, the scene's.
        let selected = self.scene.selected().map(|cloud| cloud.key);
        if let ClipTarget::Cloud(key) = self.clip_edit.target {
            if selected != Some(key) {
                self.move_clip_draft(selected.map_or(ClipTarget::Scene, ClipTarget::Cloud), None);
            }
        }
        let mut target = self.clip_edit.target;
        let current = self.scene.clip_box(target);
        let scene_box = target == ClipTarget::Scene;
        let mut set: Option<BoxAction> = None;
        let mut preview: Option<ClipBox> = None;
        let mut commit = false;
        let mut align = false;
        let changed = self.clip_draft_changed();
        let no_cloud = scene_box && !self.scene.clouds.iter().any(|c| self.scene.shown(c));
        let naming = (self.clip_edit.draft.as_ref()).is_some_and(|draft| draft.saved.is_none());
        let (mut save, mut cancel) = (false, false);
        let mut bottom = |ui: &mut egui::Ui, name: &mut String| {
            ui.separator();
            ui.horizontal(|ui| {
                if naming {
                    ui.add(
                        egui::TextEdit::singleline(name)
                            .hint_text("Name")
                            .desired_width(120.0),
                    );
                }
                let reason = if current.is_none() {
                    "Create a box first"
                } else if naming && name.trim().is_empty() {
                    "Type a name first"
                } else {
                    ""
                };
                save = ui
                    .add_enabled(reason.is_empty(), theme::primary_button("Save"))
                    .on_disabled_hover_text(reason)
                    .clicked();
                cancel = ui.button("Cancel").clicked();
            });
        };
        let pinned = match target {
            ClipTarget::Cloud(_) => Some(target),
            ClipTarget::Scene => selected.map(ClipTarget::Cloud),
        };
        let cloud = pinned.unwrap_or(target);
        let edit = &mut self.clip_edit;
        let mut window = egui::Window::new("Clip box");
        if self.viewport_rect.is_finite() {
            window = window.default_pos(self.viewport_rect.right_top() + egui::vec2(-12.0, 12.0));
        }
        window
            .id(egui::Id::new("clip_dialog"))
            .frame(theme::dialog_frame())
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::RIGHT_TOP)
            .show(ctx, |ui| {
                dialog_title(ui, icons::CROP, "Clip box");
                ui.label(
                    egui::RichText::new(
                        "Drag a face to push or pull it; Shift grabs the back face. \
                         Drag a vertical edge to turn the box.",
                    )
                    .color(theme::INK_3),
                );
                ui.horizontal(|ui| {
                    ui.label("Box");
                    let locked = "Save or cancel this box first";
                    ui.add_enabled_ui(!changed, |ui| {
                        ui.selectable_value(&mut target, ClipTarget::Scene, "Scene")
                            .on_disabled_hover_text(locked);
                        ui.add_enabled_ui(pinned.is_some(), |ui| {
                            ui.selectable_value(&mut target, cloud, "Cloud")
                                .on_disabled_hover_text(if changed {
                                    locked
                                } else {
                                    "Select one cloud first"
                                });
                        });
                    });
                });
                let Some(clip) = current else {
                    if no_cloud {
                        ui.label(
                            egui::RichText::new("Show a cloud to fit a box").color(theme::INK_3),
                        );
                    } else {
                        ui.label(egui::RichText::new("No box yet.").color(theme::INK_3));
                        if ui.button("Create around the clouds").clicked() {
                            set = Some(BoxAction::Fit);
                        }
                    }
                    bottom(ui, &mut edit.save_name);
                    return;
                };
                ui.horizontal(|ui| {
                    let mut shown = clip.shown;
                    if ui.checkbox(&mut shown, "Shown").changed() {
                        set = Some(BoxAction::Set(ClipBox { shown, ..clip }));
                    }
                    let mut active = clip.active;
                    if ui.checkbox(&mut active, "Active").changed() {
                        set = Some(BoxAction::Set(ClipBox { active, ..clip }));
                    }
                });
                ui.horizontal(|ui| {
                    for (keep, name) in [(true, "Keep inside"), (false, "Keep outside")] {
                        if ui.radio(clip.keep_inside == keep, name).clicked() {
                            set = Some(BoxAction::Set(ClipBox {
                                keep_inside: keep,
                                ..clip
                            }));
                        }
                    }
                });
                let min = DVec3::from_array(clip.bounds.min);
                let max = DVec3::from_array(clip.bounds.max);
                let (mut centre, mut size) = ((min + max) * 0.5, max - min);
                let mut yaw = clip.yaw.to_degrees();
                theme::with_mono_numbers(ui, |ui| {
                    egui::Grid::new("clip_values")
                        .num_columns(4)
                        .show(ui, |ui| {
                            let mut field = |ui: &mut egui::Ui, value: &mut f64, speed: f64| {
                                let response = ui
                                    .add(egui::DragValue::new(value).speed(speed).max_decimals(3));
                                commit |= response.drag_stopped() || response.lost_focus();
                                response.changed()
                            };
                            ui.label("Centre");
                            let mut changed = false;
                            for axis in 0..3 {
                                changed |= field(ui, &mut centre[axis], 0.01);
                            }
                            if changed {
                                preview = Some(moved(clip, centre - (min + max) * 0.5));
                            }
                            ui.end_row();
                            ui.label("Size");
                            let mut changed = false;
                            for axis in 0..3 {
                                changed |= field(ui, &mut size[axis], 0.01);
                            }
                            if changed {
                                preview = Some(resized(clip, size));
                            }
                            ui.end_row();
                            ui.label("Yaw °");
                            if field(ui, &mut yaw, 0.5) {
                                preview = Some(ClipBox {
                                    yaw: yaw.to_radians(),
                                    ..clip
                                });
                            }
                            ui.end_row();
                        });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Step");
                    theme::with_mono_numbers(ui, |ui| {
                        ui.add(
                            egui::DragValue::new(&mut edit.step)
                                .range(0.0..=f64::MAX)
                                .speed(0.01),
                        );
                    });
                });
                for (name, resize) in [("Move", false), ("Resize", true)] {
                    ui.horizontal(|ui| {
                        ui.label(name);
                        for axis in 0..3 {
                            for sign in [-1.0, 1.0] {
                                let label = format!(
                                    "{}{}",
                                    if sign < 0.0 { "−" } else { "+" },
                                    ["X", "Y", "Z"][axis]
                                );
                                if ui.small_button(label).clicked() {
                                    let mut delta = DVec3::ZERO;
                                    delta[axis] = sign * edit.step;
                                    set = Some(BoxAction::Set(if resize {
                                        resized(clip, max - min + delta)
                                    } else {
                                        moved(clip, delta)
                                    }));
                                }
                            }
                        }
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Turn");
                    theme::with_mono_numbers(ui, |ui| {
                        ui.add(
                            egui::DragValue::new(&mut edit.turn_step)
                                .range(0.0..=180.0)
                                .suffix("°"),
                        );
                    });
                    for sign in [-1.0, 1.0] {
                        let label = if sign < 0.0 { "−" } else { "+" };
                        if ui.small_button(label).clicked() {
                            let yaw = clip.yaw + sign * edit.turn_step.to_radians();
                            set = Some(BoxAction::Set(ClipBox { yaw, ..clip }));
                        }
                    }
                });
                let aligning = edit.align.as_ref().map(Vec::len);
                let label = match aligning {
                    Some(picked) => format!("Click point {} of 2 on the wall", picked + 1),
                    None => "Align to wall".to_owned(),
                };
                if ui
                    .selectable_label(aligning.is_some(), label)
                    .on_hover_text("Click two points along a wall; the box turns to run along it.")
                    .clicked()
                {
                    align = true;
                }
                ui.horizontal(|ui| {
                    if ui
                        .button("Fit")
                        .on_hover_text("Reset the box around the clouds")
                        .clicked()
                    {
                        set = Some(BoxAction::Fit);
                    }
                    if ui.button("Remove").clicked() {
                        set = Some(BoxAction::Remove);
                    }
                });
                bottom(ui, &mut edit.save_name);
            });
        if cancel {
            self.set_tool(Tool::Navigate);
            return;
        }
        if save {
            self.save_clip_draft();
            return;
        }
        if align {
            self.clip_edit.align = match self.clip_edit.align {
                Some(_) => None,
                None => Some(Vec::new()),
            };
        }
        if target != self.clip_edit.target {
            self.move_clip_draft(target, None);
            return;
        }
        let result = match (set, preview) {
            (Some(BoxAction::Set(clip)), _) => Some(self.scene.set_box(target, Some(clip))),
            (Some(BoxAction::Fit), _) => self
                .fitted(target)
                .map(|clip| self.scene.set_box(target, Some(clip))),
            (Some(BoxAction::Remove), _) => Some(self.scene.set_box(target, None)),
            (None, Some(clip)) => Some(self.scene.preview_box(target, Some(clip))),
            (None, None) => None,
        };
        if let Some(Err(error)) = result {
            self.transient_error = Some(error);
        }
        if commit {
            self.scene.commit_preview();
        }
    }
}

impl CirrusApp {
    /// `saved`'s target: the scene, or its cloud while that is open.
    fn saved_target(&self, cloud: Option<u64>) -> Option<ClipTarget> {
        match cloud {
            None => Some(ClipTarget::Scene),
            Some(id) => self
                .scene
                .clouds
                .iter()
                .find(|cloud| cloud.persistent_cloud_id == id)
                .map(|cloud| ClipTarget::Cloud(cloud.key)),
        }
    }

    /// The Boxes tab: saved clip boxes to recall, edit, update and rename.
    pub(super) fn boxes_section(&mut self, ui: &mut egui::Ui) {
        let target = self.clip_edit.target;
        let current = self.scene.clip_box(target);
        let kind = match target {
            ClipTarget::Scene => "scene".to_owned(),
            ClipTarget::Cloud(key) => self
                .scene
                .clouds
                .iter()
                .find(|cloud| cloud.key == key)
                .map_or_else(String::new, |cloud| cloud.name.clone()),
        };
        ui.small(format!(
            "Save the {kind} box under a name; click a row to recall it."
        ));
        let mut save = false;
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.clip_edit.save_name)
                    .hint_text("Name")
                    .desired_width(120.0),
            );
            let reason = if current.is_none() {
                "No box to save: create one with the Clip tool"
            } else if self.clip_edit.save_name.trim().is_empty() {
                "Type a name first"
            } else {
                ""
            };
            save = ui
                .add_enabled(reason.is_empty(), egui::Button::new("Save current"))
                .on_disabled_hover_text(reason)
                .clicked();
        });
        if let (true, Some(clip)) = (save, current) {
            let cloud = match target {
                ClipTarget::Scene => None,
                ClipTarget::Cloud(key) => self
                    .scene
                    .clouds
                    .iter()
                    .find(|cloud| cloud.key == key)
                    .map(|cloud| cloud.persistent_cloud_id),
            };
            self.scene.saved_boxes.push(crate::scene::SavedBox {
                name: std::mem::take(&mut self.clip_edit.save_name)
                    .trim()
                    .to_owned(),
                cloud,
                clip,
            });
            self.scene.mark_dirty();
        }
        let rows = self
            .scene
            .saved_boxes
            .iter()
            .map(|saved| {
                let owner = match saved.cloud {
                    None => "Scene".to_owned(),
                    Some(id) => self
                        .scene
                        .clouds
                        .iter()
                        .find(|cloud| cloud.persistent_cloud_id == id)
                        .map_or_else(|| "Closed cloud".to_owned(), |cloud| cloud.name.clone()),
                };
                let available = self.saved_target(saved.cloud).is_some();
                (saved.name.clone(), owner, available)
            })
            .collect::<Vec<_>>();
        let mut action = None;
        let renaming = &mut self.clip_edit.renaming;
        for (index, (name, owner, available)) in rows.into_iter().enumerate() {
            ui.horizontal(|ui| {
                if let Some((_, new_name)) = renaming.as_mut().filter(|(at, _)| *at == index) {
                    let field = ui.add(egui::TextEdit::singleline(new_name).desired_width(120.0));
                    if field.lost_focus() && !new_name.trim().is_empty() {
                        action = Some(SavedAction::Rename(index, new_name.trim().to_owned()));
                    } else {
                        field.request_focus();
                    }
                    return;
                }
                if ui
                    .add_enabled(available, egui::Button::selectable(false, &name))
                    .on_hover_text(format!("{owner} box: recall it"))
                    .on_disabled_hover_text("Its cloud is not open")
                    .clicked()
                {
                    action = Some(SavedAction::Recall(index));
                }
                ui.small(egui::RichText::new(&owner).color(theme::INK_3));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if super::panels::icon_button(ui, true, icons::TRASH, "Delete").clicked() {
                        action = Some(SavedAction::Delete(index));
                    }
                    if super::panels::icon_button(ui, true, icons::PENCIL_SIMPLE, "Rename")
                        .clicked()
                    {
                        *renaming = Some((index, name.clone()));
                    }
                    let update = "Update: store the current box here";
                    if super::panels::icon_button(ui, available, icons::ARROW_LINE_DOWN, update)
                        .clicked()
                    {
                        action = Some(SavedAction::Update(index));
                    }
                    let edit = "Edit: recall it in the Clip tool";
                    if super::panels::icon_button(ui, available, icons::CROP, edit).clicked() {
                        action = Some(SavedAction::Edit(index));
                    }
                });
            });
        }
        let Some(action) = action else {
            return;
        };
        let ctx = ui.ctx().clone();
        match action {
            SavedAction::Recall(index) | SavedAction::Edit(index) => {
                let saved = self.scene.saved_boxes[index].clone();
                let Some(target) = self.saved_target(saved.cloud) else {
                    return;
                };
                let clip = ClipBox {
                    active: true,
                    shown: true,
                    ..saved.clip
                };
                if let Err(error) = self.scene.set_box(target, Some(clip)) {
                    self.transient_error = Some(error);
                }
                if let SavedAction::Edit(_) = action {
                    if let ClipTarget::Cloud(key) = target {
                        self.scene.select_only(key);
                    }
                    self.clip_edit.target = target;
                    self.run_command(&ctx, crate::commands::Command::Tool(Tool::Clip));
                }
            }
            SavedAction::Update(index) => {
                let cloud = self.scene.saved_boxes[index].cloud;
                if let Some(clip) = self
                    .saved_target(cloud)
                    .and_then(|target| self.scene.clip_box(target))
                {
                    self.scene.saved_boxes[index].clip = clip;
                    self.scene.mark_dirty();
                }
            }
            SavedAction::Rename(index, name) => {
                self.scene.saved_boxes[index].name = name;
                self.clip_edit.renaming = None;
                self.scene.mark_dirty();
            }
            SavedAction::Delete(index) => {
                self.scene.saved_boxes.remove(index);
                self.clip_edit.renaming = None;
                self.scene.mark_dirty();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::{NodeT, Queryable};
    use glam::DVec3;

    use super::wall_yaw;
    use crate::app::tests::app_harness;
    use crate::app::Tool;

    #[test]
    fn wall_yaw_runs_along_the_wall_either_way() {
        let quarter = std::f64::consts::FRAC_PI_4;
        let (a, b) = (DVec3::ZERO, DVec3::new(1.0, 1.0, 3.0));
        assert!((wall_yaw(a, b).unwrap() - quarter).abs() < 1e-12);
        assert!((wall_yaw(b, a).unwrap() - quarter).abs() < 1e-12);
        assert_eq!(wall_yaw(a, DVec3::Z), None);
    }

    #[test]
    fn clip_window_creates_moves_and_undoes_the_scene_box() {
        let mut harness = app_harness();
        {
            let app = harness.state_mut();
            app.scene = crate::scene::tests::two_cloud_scene();
            app.set_tool(Tool::Clip);
        }
        harness.run();
        let created = harness.state().scene.scene_clip.expect("fitted on opening");
        // The first +X is Move's; Resize has one too.
        harness.get_all_by_label("+X").next().unwrap().click();
        harness.run();
        let moved = harness.state().scene.scene_clip.unwrap();
        assert!((moved.bounds.min[0] - created.bounds.min[0] - 0.5).abs() < 1e-9);
        assert_eq!(moved.bounds.max[1], created.bounds.max[1]);
        harness.state_mut().undo();
        assert_eq!(harness.state().scene.scene_clip, Some(created));
    }

    #[test]
    fn boxes_tab_saves_and_recalls_the_scene_box() {
        use cirrus_core::Aabb;
        use cirrus_render::ClipBox;
        let mut harness = app_harness();
        let saved = ClipBox::new(Aabb::new([0.0; 3], [1.0; 3]), true);
        {
            let app = harness.state_mut();
            app.scene = crate::scene::tests::two_cloud_scene();
            app.scene.scene_clip = Some(saved);
            app.clip_edit.save_name = "Nave".to_owned();
        }
        harness.run();
        harness.get_by_label("Boxes").click();
        harness.run();
        harness.get_by_label("Save current").click();
        harness.run();
        assert_eq!(harness.state().scene.saved_boxes.len(), 1);
        harness.state_mut().scene.scene_clip = Some(ClipBox {
            active: false,
            ..saved
        });
        harness.run();
        harness.get_by_label("Nave").click();
        harness.run();
        assert_eq!(harness.state().scene.scene_clip, Some(saved));
    }

    use cirrus_core::Aabb;
    use cirrus_render::ClipBox;
    use eframe::egui;

    use super::next_box_name;
    use crate::commands::Command;
    use crate::scene::SavedBox;
    use crate::undo::ClipTarget;

    type Harness = egui_kittest::Harness<'static, crate::app::CirrusApp>;

    /// A harness on two unselected clouds, neither with a box.
    fn draft_harness() -> Harness {
        let mut harness = app_harness();
        harness.state_mut().scene = crate::scene::tests::two_cloud_scene();
        harness.run();
        harness
    }

    fn unit_box(min: f64) -> ClipBox {
        ClipBox::new(Aabb::new([min; 3], [min + 1.0; 3]), true)
    }

    fn row(name: &str) -> SavedBox {
        SavedBox {
            name: name.to_owned(),
            cloud: None,
            clip: unit_box(0.0),
        }
    }

    #[test]
    fn next_box_name_takes_the_lowest_free_number() {
        assert_eq!(
            next_box_name(&[row("Box 1"), row("Box 3"), row("Nave")]),
            "Box 2"
        );
        assert_eq!(next_box_name(&[]), "Box 1");
    }

    #[test]
    fn opening_fits_a_scene_box_and_leaving_removes_it() {
        let mut harness = draft_harness();
        let app = harness.state_mut();
        app.set_tool(Tool::Clip);
        assert!(app.scene.scene_clip.is_some());
        assert_eq!(app.clip_edit.target, ClipTarget::Scene);
        assert_eq!(app.clip_edit.save_name, "Box 1");
        app.set_tool(Tool::Navigate);
        assert_eq!(app.scene.scene_clip, None);
        assert_eq!(app.scene.history.undo_len(), 0);
    }

    #[test]
    fn one_selected_cloud_opens_its_box() {
        let mut harness = draft_harness();
        let app = harness.state_mut();
        let k1 = app.scene.clouds[0].key;
        app.scene.select_only(k1);
        app.set_tool(Tool::Clip);
        assert_eq!(app.clip_edit.target, ClipTarget::Cloud(k1));
        assert!(app.scene.clouds[0].view.clip.is_some());
    }

    #[test]
    fn save_adds_one_row_and_one_undo_step() {
        let mut harness = draft_harness();
        let app = harness.state_mut();
        app.set_tool(Tool::Clip);
        app.scene
            .set_box(ClipTarget::Scene, Some(unit_box(5.0)))
            .unwrap();
        app.save_clip_draft();
        let live = app.scene.scene_clip.unwrap();
        assert_eq!(app.scene.saved_boxes.len(), 1);
        assert_eq!(app.scene.saved_boxes[0].name, "Box 1");
        assert_eq!(app.scene.saved_boxes[0].clip.bounds, live.bounds);
        assert!(live.active && !live.shown);
        assert_eq!(app.tool, Tool::Navigate);
        assert_eq!(app.scene.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.scene.scene_clip, None);
        assert_eq!(app.scene.saved_boxes.len(), 1);
    }

    #[test]
    fn every_exit_restores_the_earlier_box() {
        let mut harness = draft_harness();
        let b0 = unit_box(0.0);
        let b1 = unit_box(5.0);
        harness
            .state_mut()
            .scene
            .set_box(ClipTarget::Scene, Some(b0))
            .unwrap();
        let undo_len = harness.state().scene.history.undo_len();
        let can_redo = harness.state().scene.history.can_redo();
        assert_eq!(undo_len, 1);
        for exit in 0..3 {
            if exit == 2 {
                // Clean at open, so closing must not ask.
                let scene = &mut harness.state_mut().scene;
                scene.saved_revision = scene.revision;
            }
            {
                let app = harness.state_mut();
                app.set_tool(Tool::Clip);
                app.scene.set_box(ClipTarget::Scene, Some(b1)).unwrap();
            }
            harness.run();
            match exit {
                0 => harness.state_mut().set_tool(Tool::Measure),
                1 => {
                    harness.key_press(egui::Key::Escape);
                    harness.run();
                }
                _ => {
                    harness
                        .input_mut()
                        .viewports
                        .entry(egui::ViewportId::ROOT)
                        .or_default()
                        .events
                        .push(egui::ViewportEvent::Close);
                    harness.step();
                }
            }
            let app = harness.state();
            assert_eq!(app.scene.scene_clip, Some(b0), "exit {exit}");
            assert_eq!(app.scene.history.undo_len(), 1, "exit {exit}");
            assert_eq!(app.scene.history.can_redo(), can_redo, "exit {exit}");
            assert_ne!(app.tool, Tool::Clip, "exit {exit}");
        }
        assert!(harness.state().unsaved_prompt.is_none());
    }

    #[test]
    fn escape_cancels_the_align_pick_before_the_draft() {
        let mut harness = draft_harness();
        harness.state_mut().set_tool(Tool::Clip);
        harness.run();
        harness.state_mut().clip_edit.align = Some(vec![]);
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().clip_edit.align, None);
        assert_eq!(harness.state().tool, Tool::Clip);
        assert!(harness.state().scene.scene_clip.is_some());
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().tool, Tool::Navigate);
        assert_eq!(harness.state().scene.scene_clip, None);
    }

    #[test]
    fn undo_stops_at_the_draft_start() {
        use cirrus_core::edits::{LayerKind, PlaneGeometry, SelectOp};
        let mut harness = draft_harness();
        let app = harness.state_mut();
        let k1 = app.scene.clouds[0].key;
        app.scene.select_only(k1);
        let plane = PlaneGeometry {
            point: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            tolerance: 0.01,
        };
        app.scene
            .select(k1, SelectOp::Add(LayerKind::Plane(plane)), true)
            .unwrap();
        let id = app.scene.selection.unwrap();
        let ops = app.scene.edits.spec(id).unwrap().1.ops.len();
        let s0 = unit_box(-3.0);
        app.scene.set_box(ClipTarget::Scene, Some(s0)).unwrap();
        app.set_tool(Tool::Clip);
        assert_eq!(app.clip_edit.target, ClipTarget::Cloud(k1));
        app.scene
            .set_box(ClipTarget::Cloud(k1), Some(unit_box(0.0)))
            .unwrap();
        for _ in 0..3 {
            app.undo();
        }
        assert_eq!(app.scene.clouds[0].view.clip, None);
        assert_eq!(app.scene.scene_clip, Some(s0));
        assert_eq!(app.scene.edits.spec(id).unwrap().1.ops.len(), ops);
        assert_eq!(app.command_state(Command::Undo), Err("Nothing to undo"));
    }

    #[test]
    fn switching_target_with_changes_is_refused() {
        let mut harness = draft_harness();
        let app = harness.state_mut();
        let (k1, k2) = (app.scene.clouds[0].key, app.scene.clouds[1].key);
        app.set_tool(Tool::Clip);
        let b1 = unit_box(5.0);
        app.scene.set_box(ClipTarget::Scene, Some(b1)).unwrap();
        assert!(!app.move_clip_draft(ClipTarget::Cloud(k1), None));
        assert_eq!(app.clip_edit.target, ClipTarget::Scene);
        assert_eq!(app.scene.scene_clip, Some(b1));
        app.set_tool(Tool::Navigate);
        app.scene.select_only(k1);
        app.set_tool(Tool::Clip);
        app.scene.select_only(k2);
        harness.run();
        let app = harness.state();
        assert_eq!(app.clip_edit.target, ClipTarget::Cloud(k2));
        assert_eq!(app.scene.clouds[0].view.clip, None);
        assert!(app.scene.clouds[1].view.clip.is_some());
    }

    #[test]
    fn scene_save_is_refused_during_a_draft() {
        let mut harness = draft_harness();
        harness.state_mut().set_tool(Tool::Clip);
        assert_eq!(
            harness.state().command_state(Command::SaveScene),
            Err("Save or cancel the clip box first")
        );
    }

    #[test]
    fn removing_the_drafts_cloud_drops_the_draft() {
        let mut harness = draft_harness();
        {
            let app = harness.state_mut();
            let k1 = app.scene.clouds[0].key;
            app.scene.select_only(k1);
            app.set_tool(Tool::Clip);
            app.scene.remove_cloud(k1);
        }
        harness.run();
        let app = harness.state();
        assert_eq!(app.tool, Tool::Navigate);
        assert!(app.clip_edit.draft.is_none());
        assert_eq!(app.scene.history.draft_len(), None);
    }

    #[test]
    fn a_pending_typed_value_is_saved_or_cancelled() {
        let mut harness = draft_harness();
        let app = harness.state_mut();
        let b1 = unit_box(5.0);
        app.set_tool(Tool::Clip);
        app.scene.preview_box(ClipTarget::Scene, Some(b1)).unwrap();
        app.save_clip_draft();
        assert_eq!(app.scene.saved_boxes[0].clip.bounds, b1.bounds);
        assert_eq!(app.scene.history.undo_len(), 1);
        app.undo();
        app.set_tool(Tool::Clip);
        app.scene.preview_box(ClipTarget::Scene, Some(b1)).unwrap();
        app.set_tool(Tool::Navigate);
        assert_eq!(app.scene.scene_clip, None);
    }

    #[test]
    fn save_and_cancel_buttons_end_the_draft() {
        let mut harness = draft_harness();
        harness.state_mut().set_tool(Tool::Clip);
        harness.run();
        harness.get_by_label("Save").click();
        harness.run();
        {
            let app = harness.state();
            assert_eq!(app.scene.saved_boxes.len(), 1);
            assert_eq!(app.scene.saved_boxes[0].name, "Box 1");
            assert_eq!(app.tool, Tool::Navigate);
        }
        harness.state_mut().set_tool(Tool::Clip);
        harness.run();
        harness.get_all_by_label("+X").next().unwrap().click();
        harness.run();
        harness.get_by_label("Cancel").click();
        harness.run();
        let app = harness.state();
        assert_eq!(app.scene.scene_clip, Some(app.scene.saved_boxes[0].clip));
        assert_eq!(app.tool, Tool::Navigate);
    }

    #[test]
    fn save_is_off_without_a_box() {
        let mut harness = draft_harness();
        harness.state_mut().set_tool(Tool::Clip);
        harness.run();
        harness.get_by_label("Remove").click();
        harness.run();
        assert!(harness.get_by_label("Save").accesskit_node().is_disabled());
    }

    #[test]
    fn a_scene_without_shown_clouds_cannot_fit() {
        let mut harness = draft_harness();
        {
            let app = harness.state_mut();
            for cloud in &mut app.scene.clouds {
                cloud.view.visible = false;
            }
            app.set_tool(Tool::Clip);
        }
        harness.run();
        harness.get_by_label("Show a cloud to fit a box");
        assert!(harness.get_by_label("Save").accesskit_node().is_disabled());
        assert_eq!(harness.state().scene.scene_clip, None);
    }

    #[test]
    fn the_box_choice_is_locked_while_the_draft_has_changes() {
        let mut harness = draft_harness();
        {
            let app = harness.state_mut();
            let k1 = app.scene.clouds[0].key;
            app.set_tool(Tool::Clip);
            app.scene
                .set_box(ClipTarget::Scene, Some(unit_box(5.0)))
                .unwrap();
            app.scene.select_only(k1);
        }
        harness.run();
        let cloud = harness.get_by_label("Cloud");
        assert!(cloud.accesskit_node().is_disabled());
        cloud.click();
        harness.run();
        assert_eq!(harness.state().clip_edit.target, ClipTarget::Scene);
    }

    #[test]
    fn a_cloud_box_turns_from_the_window() {
        let mut harness = draft_harness();
        {
            let app = harness.state_mut();
            let k1 = app.scene.clouds[0].key;
            app.scene.select_only(k1);
            app.set_tool(Tool::Clip);
        }
        harness.run();
        harness.get_by_label("Yaw °");
        harness.get_by_label("Align to wall");
        harness.get_by_label("+").click();
        harness.run();
        let yaw = harness.state().scene.clouds[0].view.clip.unwrap().yaw;
        assert!((yaw - 15f64.to_radians()).abs() < 1e-12, "{yaw}");
    }

    #[test]
    fn align_to_wall_reads_points_in_the_cloud_frame() {
        use cirrus_render::{PickHit, PointRef};
        use std::f64::consts::FRAC_PI_2;
        let mut harness = draft_harness();
        let app = harness.state_mut();
        let k1 = app.scene.clouds[0].key;
        app.scene.clouds[0].view.transform.rotation = glam::DQuat::from_rotation_z(FRAC_PI_2);
        app.scene.select_only(k1);
        app.set_tool(Tool::Clip);
        app.clip_edit.align = Some(vec![]);
        let hit = |y: f64| {
            Some(PickHit {
                point: PointRef {
                    cloud: k1,
                    node_name: "r0".to_owned(),
                    record_index: 0,
                    local_position: DVec3::new(0.0, y, 0.0),
                },
                rgb: None,
                intensity: None,
                normal: None,
                extras: Vec::new(),
            })
        };
        app.clip_align_pick(hit(0.0));
        app.clip_align_pick(hit(1.0));
        let yaw = app.scene.clouds[0].view.clip.unwrap().yaw;
        assert!((yaw - FRAC_PI_2).abs() < 1e-9, "{yaw}");
    }

    #[test]
    fn undoing_the_opening_fit_then_one_edit_is_a_change() {
        let mut harness = draft_harness();
        let app = harness.state_mut();
        app.set_tool(Tool::Clip);
        app.undo();
        app.scene
            .set_box(ClipTarget::Scene, Some(unit_box(5.0)))
            .unwrap();
        assert!(app.clip_draft_changed());
    }

    #[test]
    fn saving_an_untouched_draft_pushes_no_undo_step() {
        let mut harness = draft_harness();
        let app = harness.state_mut();
        let b0 = ClipBox {
            shown: false,
            ..unit_box(0.0)
        };
        app.scene.set_box(ClipTarget::Scene, Some(b0)).unwrap();
        let undo_len = app.scene.history.undo_len();
        app.set_tool(Tool::Clip);
        app.save_clip_draft();
        assert_eq!(app.scene.history.undo_len(), undo_len);
        assert_eq!(app.scene.saved_boxes.len(), 1);
        assert_eq!(app.scene.scene_clip, Some(b0));
    }

    #[test]
    fn replacing_the_scene_drops_a_drag() {
        let mut harness = draft_harness();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.scene.clouds.clear();
        app.clip_edit.drag = Some(super::ClipDrag {
            grip: crate::clip_handles::Grip::Edge(0),
            start: unit_box(0.0),
            press: glam::DVec2::ZERO,
        });
        app.replacing = Some((
            crate::scene_file::tests::empty_scene_file(),
            std::path::PathBuf::from("x.cirrus"),
            std::time::Instant::now(),
        ));
        app.finish_scene_replace(&ctx);
        assert!(app.replacing.is_none());
        assert!(app.clip_edit.drag.is_none());
    }

    #[test]
    #[ignore]
    fn snapshot_clip_dialog() {
        let mut harness = app_harness();
        {
            let app = harness.state_mut();
            app.scene = crate::scene::tests::two_cloud_scene();
            app.set_tool(Tool::Clip);
        }
        harness.run();
        harness.snapshot_options(
            "clip_dialog",
            &egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(300),
        );
    }
}
