use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::Duration;

use cirrus_core::Aabb;
use cirrus_render::{Camera, CloudKey, ColorMode, RenderEvent, RenderLimits, ViewerEngine};
use eframe::egui;

use crate::open_jobs::{OpenError, OpenErrorKind, OpenJobEvent, OpenManager, OpenRequest};
use crate::scene::{color_availability, into_cloud_state, rebuild_source, Scene};

pub struct CirrusApp {
    scene: Scene,
    startup_error: Option<String>,
    engine: Option<ViewerEngine>,
    render_state: Option<eframe::egui_wgpu::RenderState>,
    viewport_texture: crate::viewport::ViewportTexture,
    open_manager: OpenManager,
    picker: Option<PickerJob>,
    jobs: BTreeMap<u64, JobStatus>,
    submitted_requests: HashMap<u64, OpenRequest>,
    latest_job: Option<u64>,
    last_open_error: Option<OpenError>,
    failed_destination_request: Option<OpenRequest>,
    cloud_errors: HashMap<CloudKey, String>,
    awaiting_first_draw: HashSet<CloudKey>,
    transient_error: Option<String>,
    viewport: [u32; 2],
}

struct PickerJob {
    receiver: Receiver<Result<Option<OpenRequest>, String>>,
    result: Option<Result<Option<OpenRequest>, String>>,
    handle: Option<JoinHandle<()>>,
}

enum PickerPoll {
    Pending,
    Finished(Result<Option<OpenRequest>, String>),
}

enum DialogKind {
    File,
    Directory,
    Destination { request: OpenRequest },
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
            },
            startup_error,
            engine,
            render_state,
            viewport_texture: Default::default(),
            open_manager: OpenManager::new(),
            picker: None,
            jobs: BTreeMap::new(),
            submitted_requests: HashMap::new(),
            latest_job: None,
            last_open_error: None,
            failed_destination_request: None,
            cloud_errors: HashMap::new(),
            awaiting_first_draw: HashSet::new(),
            transient_error: None,
            viewport: [1, 1],
        }
    }

    fn start_picker(&mut self, ctx: &egui::Context, kind: DialogKind) {
        if self.engine.is_none() || self.picker.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        let repaint = ctx.clone();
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
                    DialogKind::Destination { request } => {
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
                let request = selected.and_then(|path| match kind {
                    DialogKind::Directory => Some(OpenRequest::Existing(path)),
                    DialogKind::File
                        if path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.eq_ignore_ascii_case("metadata.json")) =>
                    {
                        Some(OpenRequest::Existing(path))
                    }
                    DialogKind::File => Some(OpenRequest::Source {
                        input: path,
                        output: None,
                    }),
                    DialogKind::Destination { request } => source_with_destination(&request, path),
                });
                let _ = sender.try_send(Ok(request));
                repaint.request_repaint();
            });
        match spawn {
            Ok(handle) => {
                self.picker = Some(PickerJob {
                    receiver,
                    result: None,
                    handle: Some(handle),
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
        self.picker = None;
        match result {
            Ok(Some(request)) => self.submit(request),
            Ok(None) => {}
            Err(error) => self.transient_error = Some(error),
        }
    }

    fn submit(&mut self, request: OpenRequest) {
        match self.open_manager.submit(request.clone()) {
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
                self.failed_destination_request = None;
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
                    if first {
                        self.scene.camera = fit_camera(
                            Aabb::new(
                                cloud.metadata.bounding_box.min,
                                cloud.metadata.bounding_box.max,
                            ),
                            self.viewport,
                        );
                    }
                    if let Some(engine) = &mut self.engine {
                        engine.attach(key, octree);
                        self.awaiting_first_draw.insert(key);
                        self.scene.selected_cloud = Some(key);
                        self.scene.clouds.push(cloud);
                    } else {
                        drop(octree);
                        self.open_manager.close_cloud(key);
                    }
                    self.last_open_error = None;
                }
                OpenJobEvent::Failed { job, error } => {
                    self.jobs.remove(&job);
                    let request = self.submitted_requests.remove(&job);
                    self.failed_destination_request =
                        if error.kind == OpenErrorKind::DestinationDenied {
                            request.filter(|request| matches!(request, OpenRequest::Source { .. }))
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

    fn close_selected_cloud(&mut self) {
        let Some(key) = self.scene.selected_cloud else {
            return;
        };
        self.open_manager.close_cloud(key);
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
            self.scene.clouds.retain(|cloud| cloud.key != key);
            self.cloud_errors.remove(&key);
            self.awaiting_first_draw.remove(&key);
            if self.scene.selected_cloud == Some(key) {
                self.scene.selected_cloud = self.scene.clouds.first().map(|cloud| cloud.key);
            }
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
                    self.scene.clouds.retain(|cloud| cloud.key != key);
                    self.cloud_errors.remove(&key);
                    self.awaiting_first_draw.remove(&key);
                    if self.scene.selected_cloud == Some(key) {
                        self.scene.selected_cloud =
                            self.scene.clouds.first().map(|cloud| cloud.key);
                    }
                }
                RenderEvent::Error { cloud, message } => {
                    self.cloud_errors.insert(cloud, message);
                    self.awaiting_first_draw.remove(&cloud);
                }
                RenderEvent::Pick { .. } => {}
            }
        }
    }

    fn fit_selected(&mut self) {
        let Some(cloud) = self
            .scene
            .clouds
            .iter()
            .find(|cloud| Some(cloud.key) == self.scene.selected_cloud)
        else {
            return;
        };
        self.scene.camera = fit_camera(
            Aabb::new(
                cloud.metadata.bounding_box.min,
                cloud.metadata.bounding_box.max,
            ),
            self.viewport,
        );
    }

    fn status_text(&self) -> String {
        if let Some(error) = &self.startup_error {
            return error.clone();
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

        let mut open_file = false;
        let mut open_directory = false;
        let mut cancel_open = false;
        let mut close_cloud = false;
        let mut rebuild_cloud = false;
        let mut fit = false;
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
                        self.picker.is_none()
                            && self.failed_destination_request.is_some()
                            && self.last_open_error.as_ref().is_some_and(|error| {
                                error.kind == OpenErrorKind::DestinationDenied
                            }),
                        egui::Button::new("Choose destination..."),
                    )
                    .clicked();
                fit = ui
                    .add_enabled(
                        self.scene.selected_cloud.is_some(),
                        egui::Button::new("Fit"),
                    )
                    .clicked();
                close_cloud = ui
                    .add_enabled(
                        self.scene.selected_cloud.is_some(),
                        egui::Button::new("Close"),
                    )
                    .clicked();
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
            for cloud in &mut self.scene.clouds {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut cloud.view.visible, "");
                    if ui
                        .selectable_label(self.scene.selected_cloud == Some(cloud.key), &cloud.name)
                        .clicked()
                    {
                        self.scene.selected_cloud = Some(cloud.key);
                    }
                });
                ui.small(format!("{} points", cloud.metadata.points));
                ui.small(cloud.output_path.display().to_string());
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
                let Some(index) = self
                    .scene
                    .clouds
                    .iter()
                    .position(|cloud| Some(cloud.key) == self.scene.selected_cloud)
                else {
                    ui.label("Open a cloud to view its properties");
                    return;
                };
                let cloud = &mut self.scene.clouds[index];
                let availability = color_availability(&cloud.metadata.attributes);
                ui.label("Point size (physical pixels)");
                ui.add(
                    egui::DragValue::new(&mut cloud.view.point_size)
                        .range(1.0..=20.0)
                        .speed(0.25),
                );
                if !cloud.view.point_size.is_finite() {
                    cloud.view.point_size = 2.0;
                }
                cloud.view.point_size = cloud.view.point_size.clamp(1.0, 20.0);

                ui.separator();
                ui.label("Color");
                ui.add_enabled_ui(availability.rgb, |ui| {
                    ui.radio_value(&mut cloud.view.color, ColorMode::Rgb, "RGB");
                });
                ui.add_enabled_ui(availability.intensity, |ui| {
                    ui.radio_value(&mut cloud.view.color, ColorMode::Intensity, "Intensity");
                });
                ui.radio_value(&mut cloud.view.color, ColorMode::Elevation, "Elevation");
                let mut uniform = match cloud.view.color {
                    ColorMode::Uniform(color) => color,
                    _ => [0.82, 0.82, 0.82],
                };
                if ui
                    .radio(matches!(cloud.view.color, ColorMode::Uniform(_)), "Uniform")
                    .clicked()
                {
                    cloud.view.color = ColorMode::Uniform(uniform);
                }
                if matches!(cloud.view.color, ColorMode::Uniform(_))
                    && ui.color_edit_button_rgb(&mut uniform).changed()
                {
                    cloud.view.color = ColorMode::Uniform(uniform);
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
                match rebuild_source(&cloud.metadata.sources) {
                    Ok(source) => ui.small(format!("Rebuild source: {}", source.display())),
                    Err(reason) => ui.small(reason),
                };
            });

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
            if let Some(request) = self.failed_destination_request.clone() {
                self.start_picker(ctx, DialogKind::Destination { request });
            }
        }
        if close_cloud {
            self.close_selected_cloud();
        }
        if rebuild_cloud {
            self.rebuild_selected_cloud();
        }
        self.drain_detach_requests();
        if fit {
            self.fit_selected();
            ctx.request_repaint();
        }

        let status = self.status_text();
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.label(status);
        });

        let cloud_views = self
            .scene
            .clouds
            .iter()
            .map(|cloud| cloud.view.clone())
            .collect::<Vec<_>>();
        let viewport_frame = crate::viewport::show(
            ctx,
            self.startup_error.as_deref(),
            &mut self.scene.camera,
            &cloud_views,
            self.engine.as_mut(),
            self.render_state.as_ref(),
            &mut self.viewport_texture,
        );
        self.viewport = viewport_frame.viewport;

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

fn viewport_aspect(viewport: [u32; 2]) -> f64 {
    f64::from(viewport[0].max(1)) / f64::from(viewport[1].max(1))
}

fn source_with_destination(request: &OpenRequest, output: PathBuf) -> Option<OpenRequest> {
    match request {
        OpenRequest::Source { input, .. } => Some(OpenRequest::Source {
            input: input.clone(),
            output: Some(output),
        }),
        OpenRequest::Existing(_) => None,
    }
}

fn fit_camera(bounds: Aabb, viewport: [u32; 2]) -> Camera {
    Camera::fit(bounds, viewport_aspect(viewport))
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
    use std::path::{Path, PathBuf};

    use cirrus_core::format::metadata::{Attribute, AttributeType};
    use cirrus_render::ColorMode;

    use super::{fit_camera, source_with_destination, still_awaiting_first_draw};
    use crate::open_jobs::OpenRequest;
    use crate::scene::color_availability;

    #[test]
    fn fit_uses_current_viewport_aspect() {
        let bounds = cirrus_core::Aabb::new([0.0; 3], [10.0; 3]);

        let portrait = fit_camera(bounds, [500, 1000]);
        let landscape = fit_camera(bounds, [1000, 500]);

        assert!(portrait.distance > landscape.distance);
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

    #[test]
    fn denied_source_can_be_resubmitted_with_a_chosen_destination() {
        let request = OpenRequest::Source {
            input: PathBuf::from("survey.laz"),
            output: None,
        };

        let retry = source_with_destination(&request, PathBuf::from("chosen.octree"));

        assert!(matches!(
            retry,
            Some(OpenRequest::Source { input, output: Some(output) })
                if input == Path::new("survey.laz")
                    && output == Path::new("chosen.octree")
        ));
    }
}
