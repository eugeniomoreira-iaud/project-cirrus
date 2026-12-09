use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cirrus_core::Aabb;
use cirrus_render::{
    Camera, CloudKey, ColorMode, Projection, RenderEvent, RenderLimits, RenderStats, ViewerEngine,
};
use eframe::egui;
use glam::DVec3;

use crate::open_jobs::{
    supported_source, OpenError, OpenErrorKind, OpenJobEvent, OpenManager, OpenRequest,
    ShutdownReport,
};
use crate::scene::{
    clip_edges, color_availability, default_clip, into_cloud_state, move_pivot, pivot_world,
    rebuild_source, rotation_degrees, rotation_from_degrees, Scene,
};

const FORCE_CLOSE_AFTER: Duration = Duration::from_secs(5);

pub struct CirrusApp {
    scene: Scene,
    startup_error: Option<String>,
    engine: Option<ViewerEngine>,
    render_state: Option<eframe::egui_wgpu::RenderState>,
    viewport_texture: crate::viewport::ViewportTexture,
    inspector: crate::viewport::Inspector,
    open_manager: OpenManager,
    picker: Option<PickerJob>,
    jobs: BTreeMap<u64, JobStatus>,
    submitted_requests: HashMap<u64, OpenRequest>,
    latest_job: Option<u64>,
    last_open_error: Option<OpenError>,
    failed_destination: Option<(u64, OpenRequest)>,
    cloud_errors: HashMap<CloudKey, String>,
    awaiting_first_draw: HashSet<CloudKey>,
    transient_error: Option<String>,
    viewport: [u32; 2],
    /// Close progress and when closing started.
    shutdown: Option<(ShutdownReport, Instant)>,
    /// Escape cancelled a drag that is still held; ignore it until release.
    edit_cancelled: bool,
}

struct PickerJob {
    receiver: Receiver<Result<Option<PathBuf>, String>>,
    result: Option<Result<Option<PathBuf>, String>>,
    handle: Option<JoinHandle<()>>,
    /// The failed job and its request when picking a retry destination.
    retry: Option<(u64, OpenRequest)>,
}

enum PickerPoll {
    Pending,
    Finished(Result<Option<PathBuf>, String>),
}

enum DialogKind {
    File,
    Directory,
    Destination { job: u64, request: OpenRequest },
}

struct JobStatus {
    fraction: Option<f32>,
    message: String,
}

impl PickerJob {
    fn poll(&mut self) -> PickerPoll {
        if self.result.is_none() {
            self.result = match self.receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err("File picker stopped unexpectedly".to_owned()))
                }
                Err(TryRecvError::Empty) => None,
            };
        }
        if self.result.is_none()
            || self
                .handle
                .as_ref()
                .is_some_and(|handle| !handle.is_finished())
        {
            return PickerPoll::Pending;
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        PickerPoll::Finished(self.result.take().expect("picker result checked above"))
    }
}

impl CirrusApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let limits = RenderLimits::default();
        let startup_error = cc.wgpu_render_state.is_none().then(|| {
            "Cirrus could not initialize the wgpu renderer. Check graphics drivers and restart."
                .to_owned()
        });
        let render_state = cc.wgpu_render_state.clone();
        let engine = render_state.as_ref().map(|state| {
            ViewerEngine::new(&state.device, &state.queue, state.target_format, limits)
        });
        if let Some(engine) = &engine {
            let repaint = cc.egui_ctx.clone();
            engine.set_wake_callback(move || repaint.request_repaint());
        }
        Self {
            scene: Scene {
                clouds: Vec::new(),
                camera: Camera::fit(cirrus_core_bounds(), 16.0 / 9.0),
                limits,
                selected_cloud: None,
                history: Default::default(),
                preview: None,
                revision: 0,
                saved_revision: 0,
            },
            startup_error,
            engine,
            render_state,
            viewport_texture: Default::default(),
            inspector: Default::default(),
            open_manager: OpenManager::new(),
            picker: None,
            jobs: BTreeMap::new(),
            submitted_requests: HashMap::new(),
            latest_job: None,
            last_open_error: None,
            failed_destination: None,
            cloud_errors: HashMap::new(),
            awaiting_first_draw: HashSet::new(),
            transient_error: None,
            viewport: [1, 1],
            shutdown: None,
            edit_cancelled: false,
        }
    }

    fn start_picker(&mut self, ctx: &egui::Context, kind: DialogKind) {
        if self.engine.is_none() || self.picker.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        let repaint = ctx.clone();
        let retry = match &kind {
            DialogKind::Destination { job, request } => Some((*job, request.clone())),
            DialogKind::File | DialogKind::Directory => None,
        };
        let spawn = std::thread::Builder::new()
            .name("cirrus-file-picker".to_owned())
            .spawn(move || {
                let selected = match &kind {
                    DialogKind::File => rfd::FileDialog::new()
                        .add_filter(
                            "Point clouds and Cirrus metadata",
                            &["las", "laz", "e57", "ply", "json"],
                        )
                        .pick_file(),
                    DialogKind::Directory => rfd::FileDialog::new().pick_folder(),
                    DialogKind::Destination { request, .. } => {
                        let file_name = match request {
                            OpenRequest::Source { input, .. } => input
                                .file_stem()
                                .and_then(|stem| stem.to_str())
                                .map(|stem| format!("{stem}.octree"))
                                .unwrap_or_else(|| "cloud.octree".to_owned()),
                            OpenRequest::Existing(_) => "cloud.octree".to_owned(),
                        };
                        rfd::FileDialog::new()
                            .add_filter("Cirrus octree", &["octree"])
                            .set_file_name(file_name)
                            .save_file()
                    }
                };
                let _ = sender.try_send(Ok(selected));
                repaint.request_repaint();
            });
        match spawn {
            Ok(handle) => {
                self.picker = Some(PickerJob {
                    receiver,
                    result: None,
                    handle: Some(handle),
                    retry,
                });
                self.transient_error = None;
            }
            Err(error) => {
                self.transient_error = Some(format!("Could not start the file picker: {error}"));
            }
        }
    }

    fn poll_picker(&mut self) {
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        let PickerPoll::Finished(result) = picker.poll() else {
            return;
        };
        let retry = self.picker.take().and_then(|picker| picker.retry);
        match result {
            Ok(Some(path)) => match retry {
                Some((job, request)) => {
                    let retried = self.open_manager.retry(job, path.clone());
                    if retried.as_ref().is_err_and(|error| !error.retryable) {
                        self.failed_destination = None;
                    }
                    let request = match request {
                        OpenRequest::Source { input, .. } => OpenRequest::Source {
                            input,
                            output: Some(path),
                        },
                        existing @ OpenRequest::Existing(_) => existing,
                    };
                    self.track(retried, request);
                }
                None => self.submit(request_for_path(path)),
            },
            Ok(None) => {}
            Err(error) => self.transient_error = Some(error),
        }
    }

    fn submit(&mut self, request: OpenRequest) {
        let submitted = self.open_manager.submit(request.clone());
        self.track(submitted, request);
    }

    fn track(&mut self, submitted: Result<u64, OpenError>, request: OpenRequest) {
        match submitted {
            Ok(job) => {
                self.jobs.insert(
                    job,
                    JobStatus {
                        fraction: None,
                        message: "Queued for opening".to_owned(),
                    },
                );
                self.submitted_requests.insert(job, request);
                self.latest_job = Some(job);
                self.last_open_error = None;
                self.failed_destination = None;
                self.transient_error = None;
            }
            Err(error) => self.last_open_error = Some(error),
        }
    }

    fn cancel_latest_job(&mut self) {
        let Some(job) = self.latest_job else {
            return;
        };
        self.open_manager.cancel(job);
        if let Some(status) = self.jobs.get_mut(&job) {
            status.message = "Cancelling opening".to_owned();
        }
    }

    fn poll_open_jobs(&mut self) {
        for event in self.open_manager.poll() {
            match event {
                OpenJobEvent::Progress {
                    job,
                    fraction,
                    message,
                } => {
                    self.jobs.insert(
                        job,
                        JobStatus {
                            fraction: Some(fraction),
                            message,
                        },
                    );
                }
                OpenJobEvent::Ready { job, result } => {
                    self.jobs.remove(&job);
                    self.submitted_requests.remove(&job);
                    let first = self.scene.clouds.is_empty();
                    let (cloud, octree) = into_cloud_state(result);
                    let key = cloud.key;
                    if let Some(engine) = &mut self.engine {
                        engine.attach(key, octree);
                        self.awaiting_first_draw.insert(key);
                        if let Err(error) = self.scene.add_cloud(cloud) {
                            self.transient_error = Some(error);
                            self.open_manager.close_cloud(key);
                        } else if first {
                            self.scene.fit_selected(self.viewport);
                        }
                    } else {
                        drop(octree);
                        self.open_manager.close_cloud(key);
                    }
                    self.last_open_error = None;
                }
                OpenJobEvent::Failed { job, error } => {
                    self.jobs.remove(&job);
                    let request = self.submitted_requests.remove(&job);
                    self.failed_destination = if matches!(
                        error.kind,
                        OpenErrorKind::DestinationDenied | OpenErrorKind::BusyPath
                    ) {
                        request
                            .filter(|request| matches!(request, OpenRequest::Source { .. }))
                            .map(|request| (job, request))
                    } else {
                        None
                    };
                    self.last_open_error = Some(error);
                }
                OpenJobEvent::Cancelled { job } => {
                    self.jobs.remove(&job);
                    self.submitted_requests.remove(&job);
                }
            }
        }
        self.latest_job = self.jobs.keys().next_back().copied();
    }

    fn rebuild_selected_cloud(&mut self) {
        let Some(cloud) = self
            .scene
            .clouds
            .iter()
            .find(|cloud| Some(cloud.key) == self.scene.selected_cloud)
        else {
            return;
        };
        let source = match rebuild_source(&cloud.metadata.sources) {
            Ok(source) => source,
            Err(reason) => {
                self.transient_error = Some(reason);
                return;
            }
        };
        match self
            .open_manager
            .request_rebuild(cloud.key, source, cloud.output_path.clone())
        {
            Ok(job) => {
                self.jobs.insert(
                    job,
                    JobStatus {
                        fraction: None,
                        message: format!("Waiting for {} to close before rebuilding", cloud.name),
                    },
                );
                self.latest_job = Some(job);
                self.last_open_error = None;
                self.transient_error = None;
            }
            Err(error) => self.last_open_error = Some(error),
        }
    }

    /// Removes every cloud the manager closed and hands its key to the renderer.
    ///
    /// Without a renderer nothing maps the reader, so the detach is
    /// acknowledged immediately.
    fn drain_detach_requests(&mut self) {
        for key in self.open_manager.take_detach_requests() {
            self.scene.remove_cloud(key);
            self.cloud_errors.remove(&key);
            self.awaiting_first_draw.remove(&key);
            match &mut self.engine {
                Some(engine) => engine.detach(key),
                None => self
                    .open_manager
                    .accept_render_event(&RenderEvent::Detached(key)),
            }
        }
    }

    fn poll_engine_events(&mut self) {
        let events = self
            .engine
            .as_mut()
            .map(ViewerEngine::drain_events)
            .unwrap_or_default();
        for event in events {
            self.open_manager.accept_render_event(&event);
            match event {
                RenderEvent::Detached(key) => {
                    self.scene.remove_cloud(key);
                    self.cloud_errors.remove(&key);
                    self.awaiting_first_draw.remove(&key);
                }
                RenderEvent::Error { cloud, message } => {
                    self.cloud_errors
                        .insert(cloud, format!("Render failure: {message}"));
                    self.awaiting_first_draw.remove(&cloud);
                }
                RenderEvent::Pick { request, hit } => self.inspector.accept(request, hit),
            }
        }
    }

    /// Runs the nonblocking close protocol once the window asks to close.
    ///
    /// Native close is cancelled until every opening worker is joined, every
    /// detach is acknowledged and the renderer has retired its GPU memory;
    /// frames keep repainting meanwhile so all of that can make progress.
    fn continue_close(&mut self, ctx: &egui::Context) {
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if !close_requested && self.shutdown.is_none() {
            return;
        }
        let started = self
            .shutdown
            .map_or_else(Instant::now, |(_, started)| started);
        let report = self.open_manager.shutdown();
        self.shutdown = Some((report, started));
        let retiring = self
            .engine
            .as_ref()
            .is_some_and(|engine| engine.stats().retired_gpu_bytes != 0);
        // A renderer or worker that died never settles, so a close request
        // repeated after the timeout closes anyway.
        let forced = close_requested && started.elapsed() >= FORCE_CLOSE_AFTER;
        if forced || (report.complete() && !retiring) {
            if !close_requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else {
            if close_requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn status_text(&self) -> String {
        if let Some(error) = &self.startup_error {
            return error.clone();
        }
        if let Some((report, _)) = self.shutdown {
            return format!(
                "Closing — waiting for {} opening jobs and {} renderer detaches (close again after {} s to force)",
                report.running_jobs,
                report.awaiting_detach,
                FORCE_CLOSE_AFTER.as_secs()
            );
        }
        if self.picker.is_some() {
            return "Choose a point cloud or octree".to_owned();
        }
        if let Some(error) = &self.transient_error {
            return error.clone();
        }
        if let Some(error) = &self.last_open_error {
            return format!("Open error: {}", error.message);
        }
        if let Some((_, status)) = self.jobs.iter().next() {
            return match status.fraction {
                Some(fraction) => {
                    format!("{} — {:.0}%", status.message, f64::from(fraction) * 100.0)
                }
                None => status.message.clone(),
            };
        }
        if let Some(key) = self.scene.selected_cloud {
            if let Some(error) = self.cloud_errors.get(&key) {
                return error.clone();
            }
        }
        let stats = self
            .engine
            .as_ref()
            .map(ViewerEngine::stats)
            .unwrap_or_default();
        if self.scene.clouds.is_empty() {
            "Ready — open a point cloud or octree".to_owned()
        } else if stats.pending_loads != 0
            || stats.pending_uploads != 0
            || !self.awaiting_first_draw.is_empty()
        {
            format!("Loading detail — {} points visible", stats.visible_points)
        } else {
            format!("Ready — {} points visible", stats.visible_points)
        }
    }
}

impl eframe::App for CirrusApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_picker();
        self.poll_open_jobs();
        self.poll_engine_events();
        let camera_before = self.scene.camera.clone();

        let mut open_file = false;
        let mut open_directory = false;
        let mut cancel_open = false;
        let mut rebuild_cloud = false;
        let mut choose_destination = false;
        let rebuild = self
            .scene
            .clouds
            .iter()
            .find(|cloud| Some(cloud.key) == self.scene.selected_cloud)
            .map(|cloud| rebuild_source(&cloud.metadata.sources));

        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let can_pick = self.engine.is_some() && self.picker.is_none();
                open_file = ui
                    .add_enabled(can_pick, egui::Button::new("Open cloud..."))
                    .on_hover_text("Open LAS, LAZ, E57, PLY, or metadata.json")
                    .clicked();
                open_directory = ui
                    .add_enabled(can_pick, egui::Button::new("Open .octree folder..."))
                    .clicked();
                cancel_open = ui
                    .add_enabled(
                        self.latest_job.is_some(),
                        egui::Button::new("Cancel opening"),
                    )
                    .clicked();
                choose_destination = ui
                    .add_enabled(
                        self.picker.is_none() && self.failed_destination.is_some(),
                        egui::Button::new("Choose destination..."),
                    )
                    .clicked();
                ui.separator();
                if ui
                    .add_enabled(
                        self.scene.clouds.iter().any(|cloud| cloud.view.visible),
                        egui::Button::new("Fit all"),
                    )
                    .clicked()
                {
                    self.scene.fit_all(self.viewport);
                }
                if ui
                    .add_enabled(
                        self.scene
                            .selected()
                            .is_some_and(|cloud| cloud.view.visible),
                        egui::Button::new("Fit selected"),
                    )
                    .clicked()
                {
                    self.scene.fit_selected(self.viewport);
                }
                if ui.button("Top").clicked() {
                    self.scene.top();
                }
                if ui.button("Front").clicked() {
                    self.scene.front();
                }
                if ui.button("Side").clicked() {
                    self.scene.side();
                }
                let projection = &mut self.scene.camera.projection;
                ui.selectable_value(projection, Projection::Perspective, "Perspective");
                ui.selectable_value(projection, Projection::Orthographic, "Orthographic");
                if ui
                    .toggle_value(&mut self.inspector.active, "Inspect")
                    .changed()
                {
                    self.inspector.invalidate();
                }
                ui.separator();
                let keyboard_free = !ui.ctx().wants_keyboard_input();
                let (undo_key, redo_key) = ui.input_mut(|input| {
                    if !keyboard_free {
                        return (false, false);
                    }
                    // Ctrl+Shift+Z first: logical matching would also take it as Ctrl+Z.
                    let shift_redo = input.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                        egui::Key::Z,
                    );
                    let undo = input.consume_key(egui::Modifiers::COMMAND, egui::Key::Z);
                    let redo = input.consume_key(egui::Modifiers::COMMAND, egui::Key::Y);
                    (undo, shift_redo || redo)
                });
                if ui.button("Undo").clicked() || undo_key {
                    self.scene.undo();
                }
                if ui.button("Redo").clicked() || redo_key {
                    self.scene.redo();
                }
                ui.separator();
                let rebuild_hint = match &rebuild {
                    Some(Ok(_)) => "Close every cloud using this cache and convert it again",
                    Some(Err(reason)) => reason.as_str(),
                    None => "Select a cloud to rebuild its cache",
                };
                rebuild_cloud = ui
                    .add_enabled(
                        matches!(rebuild, Some(Ok(_))),
                        egui::Button::new("Rebuild cache"),
                    )
                    .on_hover_text(rebuild_hint)
                    .on_disabled_hover_text(rebuild_hint)
                    .clicked();
                ui.separator();
                ui.heading("Cirrus");
            });
        });

        egui::SidePanel::left("clouds").show(ctx, |ui| {
            ui.heading("Clouds");
            if self.scene.clouds.is_empty() {
                ui.label(if self.open_manager.has_pending_jobs() {
                    "Opening..."
                } else {
                    "No clouds open"
                });
            }
            let mut visibility = None;
            let mut select = None;
            let mut close = None;
            for cloud in &self.scene.clouds {
                ui.horizontal(|ui| {
                    let mut visible = cloud.view.visible;
                    if ui.checkbox(&mut visible, "").changed() {
                        visibility = Some((cloud.key, visible));
                    }
                    if ui
                        .selectable_label(self.scene.selected_cloud == Some(cloud.key), &cloud.name)
                        .clicked()
                    {
                        select = Some(cloud.key);
                    }
                    if ui.small_button("Close").clicked() {
                        close = Some(cloud.key);
                    }
                });
                ui.small(format!("{} points", cloud.metadata.points));
                ui.small(cloud.output_path.display().to_string());
            }
            if let Some((key, visible)) = visibility {
                if let Err(error) = self.scene.set_visible(key, visible) {
                    self.transient_error = Some(error);
                }
            }
            if select.is_some() {
                self.scene.commit_preview();
                self.scene.selected_cloud = select;
            }
            if let Some(key) = close {
                self.open_manager.close_cloud(key);
            }
        });

        egui::SidePanel::right("properties")
            .default_width(220.0)
            .show(ctx, |ui| {
                ui.heading("Properties");
                ui.collapsing("Conversion", |ui| {
                    let gib = 1024_u64 * 1024 * 1024;
                    let mut memory_gib = self.open_manager.conversion_memory_budget / gib;
                    if ui
                        .add(
                            egui::DragValue::new(&mut memory_gib)
                                .range(1..=1024)
                                .suffix(" GiB"),
                        )
                        .changed()
                    {
                        self.open_manager.conversion_memory_budget = memory_gib * gib;
                    }
                    ui.add(
                        egui::DragValue::new(&mut self.open_manager.conversion_threads)
                            .range(1..=256)
                            .prefix("Threads "),
                    );
                });
                let Some(cloud) = self.scene.selected() else {
                    ui.label("Open a cloud to view its properties");
                    return;
                };
                let key = cloud.key;
                let availability = color_availability(&cloud.metadata.attributes);
                ui.separator();
                ui.label(format!("{} points", cloud.metadata.points));
                let bounds = &cloud.metadata.bounding_box;
                ui.small(format!("Min {:.3?}", bounds.min));
                ui.small(format!("Max {:.3?}", bounds.max));
                ui.small(format!("Spacing {:.3}", cloud.metadata.spacing));
                let attributes = cloud
                    .metadata
                    .attributes
                    .iter()
                    .map(|attribute| attribute.name.as_str())
                    .collect::<Vec<_>>();
                ui.small(format!("Attributes: {}", attributes.join(", ")));

                ui.separator();
                ui.label("Point size (physical pixels)");
                let mut point_size = cloud.view.point_size;
                let size_changed = ui
                    .add(
                        egui::DragValue::new(&mut point_size)
                            .range(1.0..=20.0)
                            .speed(0.25),
                    )
                    .changed();

                ui.separator();
                ui.label("Color");
                let mut color = cloud.view.color;
                ui.add_enabled_ui(availability.rgb, |ui| {
                    ui.radio_value(&mut color, ColorMode::Rgb, "RGB");
                });
                ui.add_enabled_ui(availability.intensity, |ui| {
                    ui.radio_value(&mut color, ColorMode::Intensity, "Intensity");
                });
                ui.radio_value(&mut color, ColorMode::Elevation, "Elevation");
                let mut uniform = match color {
                    ColorMode::Uniform(color) => color,
                    _ => [0.82, 0.82, 0.82],
                };
                if ui
                    .radio(matches!(color, ColorMode::Uniform(_)), "Uniform")
                    .clicked()
                {
                    color = ColorMode::Uniform(uniform);
                }
                if matches!(color, ColorMode::Uniform(_))
                    && ui.color_edit_button_rgb(&mut uniform).changed()
                {
                    color = ColorMode::Uniform(uniform);
                }
                if availability.rgb_all_zero {
                    ui.small("RGB disabled: this cloud's recorded RGB range is all zero.");
                } else if !availability.rgb {
                    ui.small("RGB disabled: this cloud has no RGB attribute.");
                }
                if !availability.intensity {
                    ui.small("Intensity disabled: this cloud has no intensity attribute.");
                }

                ui.separator();
                ui.label("Transform (source units, degrees XYZ)");
                let speed = cloud.metadata.spacing.max(1e-3);
                let mut transform = cloud.view.transform;
                // ponytail: Euler angles are re-derived from the quaternion each
                // frame, so editing one axis near Y = ±90° can jump orientation;
                // keep the Euler triple in UI state while a field is focused if
                // that matters.
                let mut degrees = rotation_degrees(transform.rotation);
                let mut pivot = transform.pivot;
                let moved = edit_vec3(ui, "Move", &mut transform.translation, speed);
                let turned = edit_vec3(ui, "Rotate", &mut degrees, 0.5);
                let pivoted = edit_vec3(ui, "Pivot", &mut pivot, speed);
                if turned.0 {
                    transform.rotation = rotation_from_degrees(degrees);
                }
                if pivoted.0 {
                    transform = move_pivot(transform, pivot);
                }
                let reset_transform = ui.button("Reset transform").clicked();

                ui.separator();
                let mut clip = cloud.view.clip;
                let mut clipping = clip.is_some();
                let toggled = ui
                    .checkbox(&mut clipping, "Clip box (cloud-local source units)")
                    .changed();
                if toggled {
                    clip = clipping.then(|| default_clip(&cloud.metadata));
                }
                let mut clipped = (toggled, toggled);
                if let Some(clip) = &mut clip {
                    let mut min = DVec3::from_array(clip.bounds.min);
                    let mut max = DVec3::from_array(clip.bounds.max);
                    let low = edit_vec3(ui, "Min", &mut min, speed);
                    let high = edit_vec3(ui, "Max", &mut max, speed);
                    if low.0 {
                        min = min.min(max);
                    }
                    if high.0 {
                        max = max.max(min);
                    }
                    clipped = (clipped.0 || low.0 || high.0, clipped.1 || low.1 || high.1);
                    clip.bounds = Aabb::new(min.to_array(), max.to_array());
                    ui.horizontal(|ui| {
                        let inside = ui.radio_value(&mut clip.keep_inside, true, "Inside");
                        let outside = ui.radio_value(&mut clip.keep_inside, false, "Outside");
                        if inside.changed() || outside.changed() {
                            clipped = (true, true);
                        }
                    });
                }
                let reset_clip = ui
                    .add_enabled(clip.is_some(), egui::Button::new("Reset clip"))
                    .clicked();

                ui.separator();
                match rebuild_source(&cloud.metadata.sources) {
                    Ok(source) => ui.small(format!("Rebuild source: {}", source.display())),
                    Err(reason) => ui.small(reason),
                };
                let color_changed = color != cloud.view.color;
                let size_edit = if size_changed {
                    self.scene.set_point_size(key, point_size)
                } else {
                    Ok(())
                };
                let color_edit = if color_changed {
                    self.scene.set_color_mode(color)
                } else {
                    Ok(())
                };
                let mut edits = size_edit.and(color_edit);
                let finished = moved.1 || turned.1 || pivoted.1 || clipped.1;
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    self.edit_cancelled = self.scene.preview.is_some() && !finished;
                    self.scene.cancel_preview();
                } else if self.edit_cancelled {
                    self.edit_cancelled = !finished;
                } else {
                    if moved.0 || turned.0 || pivoted.0 {
                        edits = edits.and(self.scene.preview_transform(key, transform));
                    }
                    if clipped.0 {
                        edits = edits.and(self.scene.preview_clip(key, clip));
                    }
                    if finished {
                        self.scene.commit_preview();
                    }
                }
                if reset_transform {
                    edits = edits.and(self.scene.reset_transform(key));
                }
                if reset_clip {
                    edits = edits.and(self.scene.reset_clip(key));
                }
                if let Err(error) = edits {
                    self.transient_error = Some(error);
                }
            });

        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });
        if self.engine.is_none() && !dropped.is_empty() {
            self.transient_error =
                Some("Cannot open dropped files: the renderer is unavailable.".to_owned());
        } else {
            for path in dropped {
                self.submit(request_for_path(path));
            }
        }

        if open_file {
            self.start_picker(ctx, DialogKind::File);
        }
        if open_directory {
            self.start_picker(ctx, DialogKind::Directory);
        }
        if cancel_open {
            self.cancel_latest_job();
        }
        if choose_destination {
            if let Some((job, request)) = self.failed_destination.clone() {
                self.start_picker(ctx, DialogKind::Destination { job, request });
            }
        }
        if rebuild_cloud {
            self.rebuild_selected_cloud();
        }
        self.continue_close(ctx);
        self.drain_detach_requests();

        let status = self.status_text();
        let progress = self.jobs.values().next().and_then(|job| job.fraction);
        let counters = render_counters(
            self.engine
                .as_ref()
                .map(ViewerEngine::stats)
                .unwrap_or_default(),
            self.scene.limits,
        );
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(status);
                if let Some(fraction) = progress {
                    ui.add(egui::ProgressBar::new(fraction).desired_width(160.0));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.small(counters);
                });
            });
        });

        let cloud_views = self
            .scene
            .clouds
            .iter()
            .map(|cloud| cloud.view.clone())
            .collect::<Vec<_>>();
        let overlay = self
            .scene
            .selected()
            .filter(|cloud| cloud.view.visible)
            .map(|cloud| (pivot_world(cloud), clip_edges(cloud)));
        let viewport_frame = crate::viewport::show(
            ctx,
            self.startup_error.as_deref(),
            &mut self.scene.camera,
            &cloud_views,
            overlay,
            self.engine.as_mut(),
            self.render_state.as_ref(),
            &mut self.viewport_texture,
        );
        if viewport_frame.viewport != self.viewport
            || viewport_frame.interacting
            || ctx.input(|input| input.key_pressed(egui::Key::Escape))
        {
            self.inspector.invalidate();
        }
        if let (true, true, Some(pixel), Some(engine)) = (
            self.inspector.active,
            viewport_frame.clicked,
            viewport_frame.pointer_pixel,
            self.engine.as_mut(),
        ) {
            self.inspector.request(engine, pixel);
        }
        crate::viewport::show_inspector(ctx, &self.inspector, &self.scene.clouds);
        self.viewport = viewport_frame.viewport;
        let view = |camera: &Camera| {
            (
                camera.target,
                [camera.yaw, camera.pitch, camera.distance],
                [camera.vertical_fov, camera.ortho_height],
                camera.projection,
            )
        };
        if view(&camera_before) != view(&self.scene.camera) {
            self.scene.mark_dirty();
        }

        let stats = self
            .engine
            .as_ref()
            .map(ViewerEngine::stats)
            .unwrap_or_default();
        let completed_first_draw = self
            .scene
            .clouds
            .iter()
            .filter(|cloud| self.awaiting_first_draw.contains(&cloud.key))
            .filter(|cloud| {
                !still_awaiting_first_draw(
                    true,
                    cloud.view.visible,
                    self.cloud_errors.contains_key(&cloud.key),
                    viewport_frame.interacting,
                    stats.visible_points,
                )
            })
            .map(|cloud| cloud.key)
            .collect::<Vec<_>>();
        for key in &completed_first_draw {
            self.awaiting_first_draw.remove(key);
        }
        if viewport_frame.interacting
            || self.picker.is_some()
            || self.open_manager.has_pending_jobs()
            || stats.pending_loads != 0
            || stats.pending_uploads != 0
            || !self.awaiting_first_draw.is_empty()
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        if !completed_first_draw.is_empty() {
            ctx.request_repaint();
        }
    }
}

/// Three numeric fields on one row. Returns whether a value changed and
/// whether an edit finished (drag release, Enter or focus loss).
fn edit_vec3(ui: &mut egui::Ui, label: &str, value: &mut DVec3, speed: f64) -> (bool, bool) {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut edit = (false, false);
        for axis in 0..3 {
            let response = ui.add(egui::DragValue::new(&mut value[axis]).speed(speed));
            edit.0 |= response.changed();
            edit.1 |= response.drag_stopped() || response.lost_focus();
        }
        edit
    })
    .inner
}

/// Classifies a picked or dropped path by name only, so the UI thread never
/// touches the disk. Anything that is not a LAS/LAZ/E57/PLY source is opened
/// as an existing octree; the opening worker reports unsupported inputs.
fn request_for_path(path: PathBuf) -> OpenRequest {
    if supported_source(&path) {
        OpenRequest::Source {
            input: path,
            output: None,
        }
    } else {
        OpenRequest::Existing(path)
    }
}

fn render_counters(stats: RenderStats, limits: RenderLimits) -> String {
    const MIB: u64 = 1024 * 1024;
    format!(
        "{} / {} points | CPU {} / {} MiB | GPU {} / {} MiB | {} loads, {} uploads pending",
        stats.visible_points,
        limits.point_budget,
        stats.cpu_bytes / MIB,
        limits.cpu_bytes / MIB,
        stats.gpu_bytes / MIB,
        limits.gpu_bytes / MIB,
        stats.pending_loads,
        stats.pending_uploads,
    )
}

fn still_awaiting_first_draw(
    awaiting: bool,
    visible: bool,
    has_error: bool,
    interacting: bool,
    visible_points: u64,
) -> bool {
    awaiting && visible && !has_error && !interacting && visible_points == 0
}

fn cirrus_core_bounds() -> Aabb {
    Aabb::new([-1.0; 3], [1.0; 3])
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cirrus_core::format::metadata::{Attribute, AttributeType};
    use cirrus_render::ColorMode;

    use super::{request_for_path, still_awaiting_first_draw};
    use crate::open_jobs::OpenRequest;
    use crate::scene::color_availability;

    #[test]
    fn picked_and_dropped_paths_share_request_classification() {
        for existing in ["a/metadata.json", "a/b.OCTREE", "a/plain-folder"] {
            assert!(matches!(
                request_for_path(PathBuf::from(existing)),
                OpenRequest::Existing(_)
            ));
        }
        for source in ["survey.laz", "scan.E57", "a.las", "b.ply"] {
            assert!(matches!(
                request_for_path(PathBuf::from(source)),
                OpenRequest::Source { output: None, .. }
            ));
        }
    }

    #[test]
    fn first_draw_repaint_stops_after_hide_error_navigation_or_success() {
        assert!(still_awaiting_first_draw(true, true, false, false, 0));
        assert!(!still_awaiting_first_draw(true, false, false, false, 0));
        assert!(!still_awaiting_first_draw(true, true, true, false, 0));
        assert!(!still_awaiting_first_draw(true, true, false, true, 0));
        assert!(!still_awaiting_first_draw(true, true, false, false, 1));
        assert!(!still_awaiting_first_draw(false, true, false, false, 0));
    }

    #[test]
    fn zero_rgb_range_falls_back_to_available_intensity() {
        let mut rgb = Attribute::new("rgb", AttributeType::Uint16, 3);
        rgb.min = vec![0.0; 3];
        rgb.max = vec![0.0; 3];
        let intensity = Attribute::new("intensity", AttributeType::Uint16, 1);

        let availability = color_availability(&[rgb, intensity]);

        assert!(!availability.rgb);
        assert!(availability.rgb_all_zero);
        assert!(availability.intensity);
        assert_eq!(availability.default_mode(), ColorMode::Intensity);
    }

    #[test]
    fn varying_rgb_is_available_and_preferred() {
        let mut rgb = Attribute::new("RGB", AttributeType::Uint16, 3);
        rgb.min = vec![0.0; 3];
        rgb.max = vec![65535.0; 3];

        let availability = color_availability(&[rgb]);

        assert!(availability.rgb);
        assert!(!availability.rgb_all_zero);
        assert!(!availability.intensity);
        assert_eq!(availability.default_mode(), ColorMode::Rgb);
    }
}
