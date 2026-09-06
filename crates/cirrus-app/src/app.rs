use std::path::{Path, PathBuf};
use std::sync::{
    mpsc::{self, Receiver, TryRecvError},
    Arc,
};
use std::thread::JoinHandle;
use std::time::Duration;

use cirrus_core::format::metadata::{Attribute, Metadata};
use cirrus_core::{Aabb, Octree};
use cirrus_render::{
    Camera, CloudKey, CloudView, ColorMode, RenderEvent, RenderLimits, Transform, ViewerEngine,
};
use eframe::egui;

pub struct CirrusApp {
    camera: Camera,
    startup_error: Option<String>,
    engine: Option<ViewerEngine>,
    render_state: Option<eframe::egui_wgpu::RenderState>,
    viewport_texture: crate::viewport::ViewportTexture,
    opening: Option<OpeningJob>,
    cloud: Option<CloudState>,
    next_generation: u64,
    transient_error: Option<String>,
    viewport: [u32; 2],
}

struct OpeningJob {
    generation: u64,
    receiver: Receiver<Result<Option<OpenedCloud>, String>>,
    cancelled: bool,
    result: Option<Result<Option<OpenedCloud>, String>>,
    handle: Option<JoinHandle<()>>,
}

enum OpeningPoll {
    Pending,
    Cancelled,
    Finished {
        generation: u64,
        result: Box<Result<Option<OpenedCloud>, String>>,
    },
}

struct OpenedCloud {
    directory: PathBuf,
    metadata: Metadata,
    octree: Arc<Octree>,
}

struct CloudState {
    directory: PathBuf,
    name: String,
    points: u64,
    bounds: Aabb,
    availability: ColorAvailability,
    view: CloudView,
    closing: bool,
    error: Option<String>,
    awaiting_first_draw: bool,
}

#[derive(Clone, Copy)]
enum DialogKind {
    Metadata,
    Directory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ColorAvailability {
    rgb: bool,
    rgb_all_zero: bool,
    intensity: bool,
}

impl ColorAvailability {
    fn default_mode(self) -> ColorMode {
        if self.rgb {
            ColorMode::Rgb
        } else if self.intensity {
            ColorMode::Intensity
        } else {
            ColorMode::Elevation
        }
    }
}

impl OpeningJob {
    fn poll(&mut self) -> OpeningPoll {
        if self.result.is_none() {
            self.result = match self.receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err("Opening worker stopped unexpectedly".to_owned()))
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
            return OpeningPoll::Pending;
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let result = self.result.take().expect("checked above");
        if self.cancelled {
            OpeningPoll::Cancelled
        } else {
            OpeningPoll::Finished {
                generation: self.generation,
                result: Box::new(result),
            }
        }
    }
}

impl CirrusApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let startup_error = cc.wgpu_render_state.is_none().then(|| {
            "Cirrus could not initialize the wgpu renderer. Check graphics drivers and restart."
                .to_owned()
        });
        let render_state = cc.wgpu_render_state.clone();
        let engine = render_state.as_ref().map(|state| {
            ViewerEngine::new(
                &state.device,
                &state.queue,
                state.target_format,
                RenderLimits::default(),
            )
        });
        if let Some(engine) = &engine {
            let repaint = cc.egui_ctx.clone();
            engine.set_wake_callback(move || repaint.request_repaint());
        }
        Self {
            camera: Camera::fit(cirrus_core_bounds(), 16.0 / 9.0),
            startup_error,
            engine,
            render_state,
            viewport_texture: Default::default(),
            opening: None,
            cloud: None,
            next_generation: 0,
            transient_error: None,
            viewport: [1, 1],
        }
    }

    fn start_open(&mut self, ctx: &egui::Context, kind: DialogKind) {
        if self.engine.is_none() || self.opening.is_some() || self.cloud.is_some() {
            return;
        }
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        let generation = self.next_generation;
        let (sender, receiver) = mpsc::sync_channel(1);
        let repaint = ctx.clone();
        let spawn = std::thread::Builder::new()
            .name("cirrus-open-octree".to_owned())
            .spawn(move || {
                let selected = match kind {
                    DialogKind::Metadata => rfd::FileDialog::new()
                        .add_filter("Cirrus octree metadata", &["json"])
                        .set_file_name("metadata.json")
                        .pick_file(),
                    DialogKind::Directory => rfd::FileDialog::new().pick_folder(),
                };
                let result = selected.map(open_octree).transpose();
                let _ = sender.try_send(result);
                repaint.request_repaint();
            });
        match spawn {
            Ok(handle) => {
                self.opening = Some(OpeningJob {
                    generation,
                    receiver,
                    cancelled: false,
                    result: None,
                    handle: Some(handle),
                });
                self.transient_error = None;
            }
            Err(error) => {
                self.transient_error = Some(format!("Could not start the open dialog: {error}"));
            }
        }
    }

    fn cancel_opening(&mut self) {
        if let Some(job) = &mut self.opening {
            job.cancelled = true;
        }
    }

    fn poll_opening(&mut self) {
        let Some(job) = self.opening.as_mut() else {
            return;
        };
        match job.poll() {
            OpeningPoll::Pending => {}
            OpeningPoll::Cancelled => {
                self.opening = None;
            }
            OpeningPoll::Finished { generation, result } => {
                self.opening = None;
                match *result {
                    Ok(Some(opened)) => self.attach_opened(generation, opened),
                    Ok(None) => {}
                    Err(error) => self.transient_error = Some(error),
                }
            }
        }
    }

    fn attach_opened(&mut self, generation: u64, opened: OpenedCloud) {
        let availability = color_availability(&opened.metadata.attributes);
        let bounds = Aabb::new(
            opened.metadata.bounding_box.min,
            opened.metadata.bounding_box.max,
        );
        let center = bounds.center();
        let pivot = glam::DVec3::new(
            center[0] - opened.metadata.offset[0],
            center[1] - opened.metadata.offset[1],
            center[2] - opened.metadata.offset[2],
        );
        let key = CloudKey { id: 1, generation };
        let name = if opened.metadata.name.trim().is_empty() {
            opened
                .directory
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Octree")
                .to_owned()
        } else {
            opened.metadata.name.clone()
        };
        let view = CloudView {
            key,
            visible: true,
            transform: Transform::identity(pivot),
            clip: None,
            color: availability.default_mode(),
            point_size: 2.0,
        };

        self.camera = fit_camera(bounds, self.viewport);
        if let Some(engine) = &mut self.engine {
            engine.attach(key, opened.octree);
        }
        self.cloud = Some(CloudState {
            directory: opened.directory,
            name,
            points: opened.metadata.points,
            bounds,
            availability,
            view,
            closing: false,
            error: None,
            awaiting_first_draw: true,
        });
        self.transient_error = None;
    }

    fn close_cloud(&mut self) {
        let Some(cloud) = self.cloud.as_mut() else {
            return;
        };
        if cloud.closing {
            return;
        }
        cloud.closing = true;
        cloud.view.visible = false;
        if let Some(engine) = &mut self.engine {
            engine.detach(cloud.view.key);
        }
    }

    fn poll_engine_events(&mut self) {
        let events = self
            .engine
            .as_mut()
            .map(ViewerEngine::drain_events)
            .unwrap_or_default();
        for event in events {
            match event {
                RenderEvent::Detached(key) => {
                    if self
                        .cloud
                        .as_ref()
                        .is_some_and(|cloud| cloud.view.key == key)
                    {
                        self.cloud = None;
                    }
                }
                RenderEvent::Error {
                    cloud: key,
                    message,
                } => {
                    if let Some(cloud) = self.cloud.as_mut().filter(|cloud| cloud.view.key == key) {
                        cloud.error = Some(message);
                    }
                }
                RenderEvent::Pick { .. } => {}
            }
        }
    }

    fn fit_cloud(&mut self) {
        if let Some(cloud) = &self.cloud {
            self.camera = fit_camera(cloud.bounds, self.viewport);
        }
    }

    fn status_text(&self) -> String {
        if let Some(error) = &self.startup_error {
            return error.clone();
        }
        if let Some(opening) = &self.opening {
            return if opening.cancelled {
                "Cancelling opening — close the file dialog to finish".to_owned()
            } else {
                "Opening octree...".to_owned()
            };
        }
        if let Some(error) = &self.transient_error {
            return format!("Open error: {error}");
        }
        let Some(cloud) = &self.cloud else {
            return "Ready — open an octree".to_owned();
        };
        if cloud.closing {
            return format!("Closing {}...", cloud.name);
        }
        if let Some(error) = &cloud.error {
            return format!("{}: {error}", cloud.name);
        }
        let stats = self
            .engine
            .as_ref()
            .map(ViewerEngine::stats)
            .unwrap_or_default();
        if stats.pending_loads != 0 || stats.pending_uploads != 0 || cloud.awaiting_first_draw {
            format!(
                "Loading detail for {} — {} points visible",
                cloud.name, stats.visible_points
            )
        } else {
            format!("Ready — {} points visible", stats.visible_points)
        }
    }
}

impl eframe::App for CirrusApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_opening();
        self.poll_engine_events();

        let mut open_metadata = false;
        let mut open_directory = false;
        let mut cancel_open = false;
        let mut close_cloud = false;
        let mut fit = false;

        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let can_open =
                    self.engine.is_some() && self.opening.is_none() && self.cloud.is_none();
                open_metadata = ui
                    .add_enabled(can_open, egui::Button::new("Open metadata..."))
                    .on_hover_text("Open an octree metadata.json file")
                    .clicked();
                open_directory = ui
                    .add_enabled(can_open, egui::Button::new("Open .octree folder..."))
                    .clicked();
                cancel_open = ui
                    .add_enabled(
                        self.opening
                            .as_ref()
                            .is_some_and(|opening| !opening.cancelled),
                        egui::Button::new("Cancel opening"),
                    )
                    .clicked();
                fit = ui
                    .add_enabled(
                        self.cloud.as_ref().is_some_and(|cloud| !cloud.closing),
                        egui::Button::new("Fit"),
                    )
                    .clicked();
                close_cloud = ui
                    .add_enabled(
                        self.cloud.as_ref().is_some_and(|cloud| !cloud.closing),
                        egui::Button::new("Close"),
                    )
                    .clicked();
                ui.separator();
                ui.heading("Cirrus");
            });
        });

        egui::SidePanel::left("clouds").show(ctx, |ui| {
            ui.heading("Clouds");
            match self.cloud.as_mut() {
                Some(cloud) => {
                    ui.add_enabled(
                        !cloud.closing,
                        egui::Checkbox::new(&mut cloud.view.visible, &cloud.name),
                    );
                    ui.small(format!("{} points", cloud.points));
                    ui.small(cloud.directory.display().to_string());
                }
                None if self.opening.is_some() => {
                    ui.spinner();
                    ui.label(
                        if self
                            .opening
                            .as_ref()
                            .is_some_and(|opening| opening.cancelled)
                        {
                            "Cancelling..."
                        } else {
                            "Opening..."
                        },
                    );
                }
                None => {
                    ui.label("No clouds open");
                }
            }
        });

        egui::SidePanel::right("properties")
            .default_width(220.0)
            .show(ctx, |ui| {
                ui.heading("Properties");
                let Some(cloud) = self.cloud.as_mut() else {
                    ui.label("Open a cloud to view its properties");
                    return;
                };
                ui.add_enabled_ui(!cloud.closing, |ui| {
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
                    ui.add_enabled_ui(cloud.availability.rgb, |ui| {
                        ui.radio_value(&mut cloud.view.color, ColorMode::Rgb, "RGB");
                    });
                    ui.add_enabled_ui(cloud.availability.intensity, |ui| {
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

                    if cloud.availability.rgb_all_zero {
                        ui.small("RGB disabled: this cloud's recorded RGB range is all zero.");
                    } else if !cloud.availability.rgb {
                        ui.small("RGB disabled: this cloud has no RGB attribute.");
                    }
                    if !cloud.availability.intensity {
                        ui.small("Intensity disabled: this cloud has no intensity attribute.");
                    }
                });
            });

        if open_metadata {
            self.start_open(ctx, DialogKind::Metadata);
        }
        if open_directory {
            self.start_open(ctx, DialogKind::Directory);
        }
        if cancel_open {
            self.cancel_opening();
        }
        if close_cloud {
            self.close_cloud();
        }
        if fit {
            self.fit_cloud();
            ctx.request_repaint();
        }

        let status = self.status_text();
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.label(status);
        });

        let cloud_view = self
            .cloud
            .as_ref()
            .filter(|cloud| !cloud.closing)
            .map(|cloud| &cloud.view);
        let viewport_frame = crate::viewport::show(
            ctx,
            self.startup_error.as_deref(),
            &mut self.camera,
            cloud_view,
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
        let mut first_draw_wait_ended = false;
        if let Some(cloud) = &mut self.cloud {
            let awaiting = still_awaiting_first_draw(
                cloud.awaiting_first_draw,
                cloud.view.visible,
                cloud.error.is_some(),
                viewport_frame.interacting,
                stats.visible_points,
            );
            first_draw_wait_ended = cloud.awaiting_first_draw && !awaiting;
            cloud.awaiting_first_draw = awaiting;
        }
        let waiting_for_first_draw = self
            .cloud
            .as_ref()
            .is_some_and(|cloud| cloud.awaiting_first_draw);
        if viewport_frame.interacting
            || self.opening.is_some()
            || stats.pending_loads != 0
            || stats.pending_uploads != 0
            || waiting_for_first_draw
            || self.cloud.as_ref().is_some_and(|cloud| cloud.closing)
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        if first_draw_wait_ended {
            ctx.request_repaint();
        }
    }
}

fn open_octree(path: PathBuf) -> Result<OpenedCloud, String> {
    let directory = octree_directory(&path)?;
    let octree = Arc::new(
        Octree::open(&directory)
            .map_err(|error| format!("Could not open {}: {error}", directory.display()))?,
    );
    let metadata = octree.metadata().clone();
    Ok(OpenedCloud {
        directory,
        metadata,
        octree,
    })
}

fn octree_directory(path: &Path) -> Result<PathBuf, String> {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("metadata.json"))
    {
        return path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "metadata.json has no parent directory".to_owned());
    }
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("octree"))
    {
        return Ok(path.to_path_buf());
    }
    Err("Select a .octree directory or its metadata.json file".to_owned())
}

fn color_availability(attributes: &[Attribute]) -> ColorAvailability {
    let rgb = attributes
        .iter()
        .find(|attribute| attribute.name.eq_ignore_ascii_case("rgb"));
    let rgb_all_zero = rgb.is_some_and(|attribute| {
        !attribute.min.is_empty()
            && !attribute.max.is_empty()
            && attribute
                .min
                .iter()
                .chain(&attribute.max)
                .all(|value| *value == 0.0)
    });
    ColorAvailability {
        rgb: rgb.is_some() && !rgb_all_zero,
        rgb_all_zero,
        intensity: attributes
            .iter()
            .any(|attribute| attribute.name.eq_ignore_ascii_case("intensity")),
    }
}

fn viewport_aspect(viewport: [u32; 2]) -> f64 {
    f64::from(viewport[0].max(1)) / f64::from(viewport[1].max(1))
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
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use cirrus_core::format::metadata::{Attribute, AttributeType};
    use cirrus_render::ColorMode;

    use super::{
        color_availability, fit_camera, octree_directory, still_awaiting_first_draw, OpeningJob,
        OpeningPoll,
    };

    #[test]
    fn fit_uses_current_viewport_aspect() {
        let bounds = cirrus_core::Aabb::new([0.0; 3], [10.0; 3]);

        let portrait = fit_camera(bounds, [500, 1000]);
        let landscape = fit_camera(bounds, [1000, 500]);

        assert!(portrait.distance > landscape.distance);
    }

    #[test]
    fn cancelled_opening_stays_owned_until_worker_finishes_and_rejects_result() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let (sent_sender, sent_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = mpsc::sync_channel(0);
        let handle = std::thread::spawn(move || {
            sender.send(Err("late result".to_owned())).unwrap();
            sent_sender.send(()).unwrap();
            let _ = release_receiver.recv_timeout(Duration::from_millis(250));
        });
        let mut job = OpeningJob {
            generation: 7,
            receiver,
            cancelled: false,
            result: None,
            handle: Some(handle),
        };

        job.cancelled = true;
        sent_receiver.recv().unwrap();
        let before_exit = job.poll();
        let _ = release_sender.send(());
        assert!(matches!(before_exit, OpeningPoll::Pending));

        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            match job.poll() {
                OpeningPoll::Cancelled => break,
                OpeningPoll::Pending if Instant::now() < deadline => std::thread::yield_now(),
                _ => panic!("cancelled opening did not finish after its worker exited"),
            }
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
    fn metadata_file_and_octree_directory_resolve_to_octree_directory() {
        assert_eq!(
            octree_directory(Path::new("survey.octree/metadata.json")),
            Ok(PathBuf::from("survey.octree"))
        );
        assert_eq!(
            octree_directory(Path::new("survey.octree")),
            Ok(PathBuf::from("survey.octree"))
        );
        assert!(octree_directory(Path::new("survey.laz")).is_err());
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
