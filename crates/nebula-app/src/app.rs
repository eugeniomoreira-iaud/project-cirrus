use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;
use nebula_core::Aabb;
use nebula_render::{
    Camera, CloudKey, EdlSettings, PickHit, RenderEvent, RenderLimits, ViewerEngine,
};

use crate::commands::Command;
use crate::dev_log::DevLog;
use crate::edits::{EditEvent, EditJobs, RemainingBounds};
use crate::gpu_memory::{self, GpuMemory};
use crate::open_jobs::{
    supported_source, FileJob, OpenError, OpenErrorKind, OpenJobEvent, OpenManager, OpenRequest,
    ShutdownReport,
};
use crate::performance::{Choice, Performance, Tier};
use crate::scene::{
    clip_edges, color_availability, color_supported, into_cloud_state, pivot_world, rebuild_source,
    Scene,
};
use crate::scene_file::{
    edl_settings, open_from, restore_cloud, save_to, scene_from_file, snapshot, CloudDto,
    SceneFileV1,
};

mod c2c_dialog;
mod charts_window;
mod class_tree;
mod clip_tool;
mod clutter;
mod contours_dialog;
mod dialogs;
pub(crate) mod dock;
mod export_dialog;
mod features_dialog;
mod fields;
mod filter_dialog;
mod flatness;
mod georef_panel;
mod ground_job;
mod history_panel;
mod look_panel;
pub(crate) mod menu_model;
mod merge_dialog;
mod ortho_export;
mod palette;
mod panels;
mod parts;
mod path_job;
mod planes;
pub(crate) mod preview;
mod register_panel;
mod render_dialog;
mod render_job;
mod results_panel;
mod section_output;
mod section_tool;
mod segment;
mod select_dialog;
mod snapping;
mod split;
mod split_by;
mod states;
mod thin_dialog;
mod timeline;
mod transform_handles;
mod vegetation_job;
mod views_panel;

pub use dock::Panel;

const FORCE_CLOSE_AFTER: Duration = Duration::from_secs(5);
/// Saved clouds opened at once; the rest wait so the opening queue never fills.
const SCENE_OPENS_IN_FLIGHT: usize = 8;
/// The export's key in `jobs`; open jobs count up from 0.
const EXPORT_JOB: u64 = u64::MAX;
/// The running refine's key in `jobs`.
const REGISTER_JOB: u64 = u64::MAX - 1;
/// The running section job's key in `jobs`.
const SECTION_JOB: u64 = u64::MAX - 2;
/// The running orthophoto export's key in `jobs`.
const ORTHO_JOB: u64 = u64::MAX - 3;
/// The running distance job's key in `jobs`.
const C2C_JOB: u64 = u64::MAX - 4;
/// The running plane fit's key in `jobs`.
const FLAT_JOB: u64 = u64::MAX - 6;
/// The running plane detection's key in `jobs`.
const PLANES_JOB: u64 = u64::MAX - 7;
/// The running overlap thinning's key in `jobs`.
const THIN_JOB: u64 = u64::MAX - 8;
/// The running vegetation report's key in `jobs`.
const VEGETATION_JOB: u64 = u64::MAX - 9;
/// The running geometric features job's key in `jobs`.
const FEATURES_JOB: u64 = u64::MAX - 10;
/// The running merge's key in `jobs`.
const MERGE_JOB: u64 = u64::MAX - 11;
/// The running clutter finder's key in `jobs`; the lowest reserved key.
const CLUTTER_JOB: u64 = u64::MAX - 12;
/// The running ground job's key in `jobs`.
const GROUND_JOB: u64 = u64::MAX - 5;

type SectionJob = FileJob<nebula_core::Result<Vec<crate::section_job::SectionOutcome>>>;

/// What needs the current scene saved or discarded first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Proceed {
    Close,
    OpenScene,
    /// Replace the scene with the loaded `pending_scene`.
    ReplaceScene,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnsavedChoice {
    Save,
    Discard,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UnsavedStep {
    Ask,
    Save,
    Proceed,
    Stay,
}

/// The dirty-scene decision shared by close and scene open: a clean scene
/// proceeds; a dirty one asks, then saves, discards or stays.
fn unsaved_step(dirty: bool, choice: Option<UnsavedChoice>) -> UnsavedStep {
    match choice {
        Some(UnsavedChoice::Cancel) => UnsavedStep::Stay,
        Some(UnsavedChoice::Discard) => UnsavedStep::Proceed,
        Some(UnsavedChoice::Save) if dirty => UnsavedStep::Save,
        None if dirty => UnsavedStep::Ask,
        _ => UnsavedStep::Proceed,
    }
}

/// How saved cloud `cloud` opens from `output`: a part with its mask
/// applied before anything sees it; `None` when its mask could not be read.
fn saved_request(cloud: &CloudDto, output: PathBuf) -> Option<OpenRequest> {
    match &cloud.part {
        Some(part) if part.file.is_some() => Some(OpenRequest::Part {
            output,
            mask: Some(Arc::clone(part.mask.as_ref()?)),
        }),
        _ => Some(OpenRequest::Existing(output)),
    }
}

/// A loaded scene replaces the current one without asking again only when
/// nothing changed since the user approved opening it.
fn loaded_scene_choice(approved: Option<u64>, revision: u64) -> Option<UnsavedChoice> {
    (approved == Some(revision)).then_some(UnsavedChoice::Discard)
}

struct SceneSave {
    job: FileJob<Vec<(u64, String)>>,
    path: PathBuf,
    /// The revision it captured and the scene it belongs to.
    revision: u64,
    epoch: u64,
    /// The ground raster path the saved model had.
    ground: Option<String>,
    started: Instant,
}

/// What a left click in the viewport does and which property section opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Tool {
    Navigate,
    Transform,
    Clip,
    Section,
    Inspect,
    Measure,
    Lasso,
    Plane,
    /// Align by pairs.
    AlignPairs,
    /// Fine align (ICP).
    Register,
    Georeference,
    /// The Look panel and the viewport preview.
    Render,
}

/// What a shape does to the selection when no modifier is held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SelectMode {
    #[default]
    Replace,
    Add,
    Subtract,
}

/// Lasso and Plane tool state; UI state, not scene state.
pub(crate) struct EditTool {
    /// Physical pixels of the lasso being drawn.
    lasso: Vec<[f64; 2]>,
    /// World points picked for the plane, at most three.
    picks: Vec<glam::DVec3>,
    /// Modifiers held at the latest plane click; the third click's decide
    /// the op.
    pick_modifiers: egui::Modifiers,
    /// Scene units.
    tolerance: f64,
    /// What a lasso does when no modifier is held.
    select_mode: SelectMode,
    /// The class Enter assigns: the last one assigned. Not saved.
    last_class: Option<u32>,
    /// Layer ID, points done and total of the running job.
    progress: Option<(u64, u64, u64)>,
    message: Option<String>,
}

impl Default for EditTool {
    fn default() -> Self {
        Self {
            lasso: Vec::new(),
            picks: Vec::new(),
            pick_modifiers: egui::Modifiers::NONE,
            tolerance: 0.01,
            select_mode: SelectMode::default(),
            last_class: None,
            progress: None,
            message: None,
        }
    }
}

/// The op a shape adds and whether it replaces the selection: Shift adds,
/// Alt subtracts, otherwise `mode` decides.
pub(crate) fn op_for(
    kind: nebula_core::edits::LayerKind,
    modifiers: egui::Modifiers,
    mode: SelectMode,
) -> (nebula_core::edits::SelectOp, bool) {
    use nebula_core::edits::SelectOp;
    if modifiers.shift {
        return (SelectOp::Add(kind), false);
    }
    if modifiers.alt {
        return (SelectOp::Subtract(kind), false);
    }
    match mode {
        SelectMode::Replace => (SelectOp::Add(kind), true),
        SelectMode::Add => (SelectOp::Add(kind), false),
        SelectMode::Subtract => (SelectOp::Subtract(kind), false),
    }
}

pub struct NebulaApp {
    scene: Scene,
    update_check: crate::update::UpdateCheck,
    startup_error: Option<String>,
    engine: Option<ViewerEngine>,
    render_state: Option<eframe::egui_wgpu::RenderState>,
    viewport_texture: crate::viewport::ViewportTexture,
    inspector: crate::viewport::Inspector,
    measure: crate::measurements::MeasurementTool,
    /// The last measure click hit no displayed point.
    measure_missed: bool,
    /// The last snap's planes and result, flashed for a second.
    snap_guides: Option<(Instant, Vec<[glam::DVec3; 2]>)>,
    /// Physical pixel of the last right click without drag, for the viewport menu.
    context_pixel: Option<[u32; 2]>,
    /// The half of the split viewport under the pointer; true is the right one.
    split_hover: Option<bool>,
    /// Measurement highlighted in the viewport; UI state, not scene state.
    selected_measurement: Option<u64>,
    open_manager: OpenManager,
    picker: Option<PickerJob>,
    jobs: BTreeMap<u64, JobStatus>,
    health: crate::health::HealthTracker,
    health_state: crate::health::Health,
    /// Start of the previous `update`, for the frame interval.
    last_update: Option<Instant>,
    submitted_requests: HashMap<u64, OpenRequest>,
    last_open_error: Option<OpenError>,
    failed_destination: Option<(u64, OpenRequest)>,
    cloud_errors: HashMap<CloudKey, String>,
    /// Render errors the user dismissed; a different message shows again.
    dismissed_cloud_errors: HashMap<CloudKey, String>,
    awaiting_first_draw: HashSet<CloudKey>,
    transient_error: Option<String>,
    viewport: [u32; 2],
    /// The viewport's screen area last frame, for the handles' hit test.
    viewport_rect: egui::Rect,
    /// Close progress and when closing started.
    shutdown: Option<(ShutdownReport, Instant)>,
    /// Escape cancelled a drag that is still held; ignore it until release.
    edit_cancelled: bool,
    tool: Tool,
    /// The tool changed this frame, so its property section opens.
    tool_changed: bool,
    dock: egui_dock::DockState<Panel>,
    /// The dock's screen area last frame.
    dock_rect: egui::Rect,
    /// A panel to bring to front once the dock is drawn.
    panel_focus: Option<Panel>,
    /// The platform draws the menus; the in-window bar leaves them out.
    native_menus: bool,
    #[cfg(target_os = "macos")]
    native_bar: Option<crate::macos_menu::NativeMenuBar>,
    /// Key events a native menu click hands to a focused text field next frame.
    pending_keys: Vec<egui::Event>,
    /// The dock column is an icon strip.
    dock_icons: bool,
    /// The icon strip's open popover. Kept here, not in egui's one open
    /// popup, which the popover's own combo boxes and context menus take.
    strip_open: Option<Panel>,
    /// The dock column takes `dock_width` exactly for one frame: after Reset
    /// layout, and on leaving icon mode, where egui remembers the strip's.
    reset_width: bool,
    /// The dock column's last width outside icon mode.
    dock_width: f32,
    /// `layout.json`; none under `--screenshot` and in tests.
    layout_path: Option<PathBuf>,
    /// Saved look presets; in memory only under `--screenshot` and in tests.
    saved_looks: crate::looks::SavedLooks,
    /// The text last written to `layout_path`.
    layout_written: Option<String>,
    /// A layout command ran; check the file even without a pointer release.
    layout_dirty: bool,
    /// Clamp the loaded floating windows into view on the first frame.
    clamp_windows: bool,
    /// Where each contextual panel was when it last left the dock.
    last_place: HashMap<Panel, dock::Place>,
    /// The member each rail group's button shows and runs.
    rail_shown: HashMap<crate::commands::RailGroup, Command>,
    edl: EdlSettings,
    /// The scene's look; `None` values are Auto.
    pub(crate) look: crate::looks::LookDto,
    /// The scene's still render settings.
    pub(crate) render_still: crate::looks::RenderSettingsDto,
    /// The scene's path render settings.
    pub(crate) render_path: crate::looks::RenderSettingsDto,
    /// `--view`: the saved view `--render` applies first.
    render_view: Option<String>,
    /// False when the scene had no look; `--render` then uses Draft.
    pub(crate) look_from_file: bool,
    /// False when the scene had no still settings; `--render` then uses 16 samples.
    pub(crate) render_still_from_file: bool,
    /// Where the scene was last saved or opened from.
    scene_path: Option<PathBuf>,
    scene_save: Option<SceneSave>,
    scene_load: Option<(FileJob<SceneFileV1>, PathBuf)>,
    /// A loaded scene waiting for the unsaved-changes decision.
    pending_scene: Option<(SceneFileV1, PathBuf)>,
    /// The revision the user approved replacing, before picking the file.
    open_approved: Option<u64>,
    /// A loaded scene waiting for the previous scene's clouds to detach.
    replacing: Option<(SceneFileV1, PathBuf, Instant)>,
    /// Bumped whenever the scene is replaced; stale saves and pickers are dropped.
    scene_epoch: u64,
    /// Saved clouds not open yet (still opening or missing); they stay in
    /// later saves until reopened, relinked or removed.
    unresolved_clouds: Vec<CloudDto>,
    /// Saved cloud IDs waiting to be submitted for opening, with the folder a
    /// relink chose (`None` opens the saved `output_path`).
    scene_queue: VecDeque<(u64, Option<PathBuf>)>,
    /// Open job to the saved cloud ID it reopens or relinks.
    scene_opens: HashMap<u64, u64>,
    /// Open job to the part it makes.
    pending_parts: HashMap<u64, parts::NewPart>,
    /// Parts the full open queue could not take yet, oldest first.
    waiting_parts: VecDeque<(OpenRequest, parts::NewPart)>,
    unsaved_prompt: Option<Proceed>,
    remove_prompt: Option<dialogs::RemoveTarget>,
    /// The open Split by class dialog.
    class_split: Option<split_by::ClassSplit>,
    /// The open Split by range dialog.
    range_split: Option<split_by::RangeSplit>,
    /// The running Split by source.
    source_split: Option<split_by::SourceSplit>,
    /// Delete and Backspace remove clouds, not points, after a click in the Clouds panel.
    clouds_focus: bool,
    clouds_rect: egui::Rect,
    /// The row whose name is being edited, with the edited text.
    renaming: Option<(crate::cloud_tree::NodeRef, String)>,
    /// The folder clicked last; an empty one highlights while it is set.
    last_folder: Option<crate::cloud_tree::FolderId>,
    filter_dialog: filter_dialog::FilterDialog,
    pub(crate) contours_dialog: contours_dialog::ContoursDialog,
    export_dialog: export_dialog::ExportDialog,
    /// The running LAS/LAZ export, with its row in `jobs` under `EXPORT_JOB`.
    export: Option<crate::export::ExportJob>,
    merge_dialog: merge_dialog::MergeDialog,
    /// The running merge, with its row in `jobs` under `MERGE_JOB`.
    merge: Option<crate::merge_job::MergeJob>,
    /// What the running merge needs to finish.
    merge_plan: Option<merge_dialog::MergePlan>,
    /// Open job of a finished merge's cache to the plan it completes.
    merge_opens: HashMap<u64, merge_dialog::MergePlan>,
    /// The running section job, with its row in `jobs` under `SECTION_JOB`.
    /// The job, its cancel token and the message shown when it succeeds.
    section_job: Option<(SectionJob, nebula_core::CancelToken, Option<String>)>,
    section_export: section_output::SectionExportDialog,
    ortho_dialog: ortho_export::OrthoDialog,
    /// The running orthophoto export, with its row in `jobs` under `ORTHO_JOB`.
    ortho_run: Option<ortho_export::OrthoRun>,
    c2c_dialog: c2c_dialog::C2cDialog,
    /// The running distance job, with its row in `jobs` under `C2C_JOB`.
    c2c_run: Option<c2c_dialog::C2cRun>,
    /// The running plane fit, with its row in `jobs` under `FLAT_JOB`.
    flat_run: Option<flatness::FlatRun>,
    /// Metres; kept for the next plane fit.
    flat_straightedge: f64,
    planes_dialog: planes::PlanesDialog,
    segment_dialog: segment::SegmentDialog,
    /// The running plane detection, with its row in `jobs` under `PLANES_JOB`.
    planes_run: Option<planes::PlanesRun>,
    thin_dialog: thin_dialog::ThinDialog,
    /// The running overlap thinning, with its row in `jobs` under `THIN_JOB`.
    thin_run: Option<thin_dialog::ThinRun>,
    features_dialog: features_dialog::FeaturesDialog,
    /// The running geometric features job, with its row in `jobs` under `FEATURES_JOB`.
    features_run: Option<features_dialog::FeatRun>,
    clutter_dialog: clutter::ClutterDialog,
    /// The running clutter finder, with its row in `jobs` under `CLUTTER_JOB`.
    clutter_run: Option<clutter::ClutterRun>,
    /// Section PNGs waiting for the section job to finish.
    section_pngs: Vec<crate::ortho::OrthoRequest>,
    /// What to continue with once the running save succeeds.
    after_save: Option<Proceed>,
    /// Set only by `--acceptance-report`.
    acceptance: Option<crate::diagnostics::Acceptance>,
    /// Set only by `--screenshot`: output path, when to capture, and
    /// when the capture was last requested.
    screenshot: Option<(PathBuf, Instant, Option<Instant>)>,
    /// The running still render.
    render_job: Option<render_job::RenderRun>,
    path_run: Option<path_job::PathRun>,
    /// The Render tool's accumulating preview.
    preview: preview::PreviewState,
    look_panel: look_panel::LookPanel,
    views_panel: views_panel::ViewsPanel,
    timeline: timeline::TimelineState,
    /// The path state the timeline scrubs to, for this frame only.
    scrub: Option<crate::path::FrameState>,
    /// Set only by `--render`: output path and launch time.
    render_hook: Option<(PathBuf, Instant)>,
    /// Scene file `--open-scene` opens on the first frame.
    open_scene: Option<PathBuf>,
    /// The last render's report line.
    render_message: Option<String>,
    performance: Performance,
    /// Set only by `--dev-log`.
    dev_log: Option<DevLog>,
    edit_tool: EditTool,
    class_form: Option<class_tree::ClassForm>,
    open_dialog: Option<dialogs::OpenDialog>,
    palette: Option<palette::Palette>,
    shortcut_sheet: bool,
    edit_jobs: EditJobs,
    /// Selection boxes around the points deletions leave.
    remaining_bounds: RemainingBounds,
    /// Readers of the open clouds, for selection jobs.
    octrees: HashMap<CloudKey, Arc<nebula_core::Octree>>,
    /// The Align by pairs session; kept while another tool is active.
    align: Option<crate::register_tool::Session>,
    /// The Fine align session; kept while another tool is active.
    register: Option<crate::register_tool::Session>,
    /// The pending selection when an alignment was just applied: while it is
    /// unchanged, Ctrl Z undoes that alignment before the selection.
    applied_over: Option<Option<u64>>,
    /// The Georeference session; kept while another tool is active.
    georef: Option<crate::georef::GeorefSession>,
    /// The Charts panel's selected chart title; `Some` while the panel is open.
    charts: Option<String>,
    /// The cloud and result the residual overlay is installed for.
    residual_shown: Option<(CloudKey, nebula_core::register::Similarity)>,
    /// The clouds drawing a scalar field from the store, and which.
    fields_shown: HashMap<CloudKey, fields::FieldView>,
    /// Visible-part distance values by field id, never saved.
    field_previews: HashMap<u64, fields::PreviewValues>,
    /// The selected History row: cloud ID and step index.
    history_row: Option<(u64, usize)>,
    /// The open Cloud matrix dialog.
    matrix: Option<history_panel::MatrixDialog>,
    handles: crate::handles::HandleState,
    clip_edit: clip_tool::ClipEdit,
    section_edit: section_tool::SectionEdit,
    results_selected: Vec<results_panel::ResultRow>,
    /// The section row being renamed and its new name.
    results_renaming: Option<(u64, String)>,
    /// The running ground job, with its row in `jobs` under `GROUND_JOB`.
    ground_run: Option<ground_job::GroundRun>,
    /// The last vegetation run's spec and eligibility, and the running report.
    vegetation_last: Option<(crate::ground::JobInput, String)>,
    vegetation_run: Option<vegetation_job::VegetationRun>,
    /// (model id, raster path) whose terrain is registered with the core.
    terrain_key: Option<(i64, String)>,
}

struct PickerJob {
    receiver: Receiver<Result<Option<PathBuf>, String>>,
    result: Option<Result<Option<PathBuf>, String>>,
    handle: Option<JoinHandle<()>>,
    kind: DialogKind,
    epoch: u64,
}

enum PickerPoll {
    Pending,
    Finished(Result<Option<PathBuf>, String>),
}

#[derive(Clone)]
enum DialogKind {
    File,
    Directory,
    Destination {
        job: u64,
        request: OpenRequest,
    },
    OpenScene,
    SaveScene,
    /// Locate a missing saved cloud's .octree folder.
    Relink {
        id: u64,
    },
    /// The folder the export dialog writes to.
    ExportFolder,
    /// The folder the merge dialog writes to.
    MergeFolder,
    /// The folder Export section writes to.
    SectionFolder,
    /// The PNG Export orthophoto writes.
    OrthoFile,
    /// Where to write the processing report.
    SaveReport,
    /// Where to write the rendered still.
    RenderStill,
    /// The folder a path render writes its frames to.
    PathFolder,
    /// Save a cloud's transform history as CSV.
    TransformHistory {
        cloud: u64,
    },
    /// The empty folder for registration record `id`'s report.
    RegistrationReport {
        id: u64,
    },
    /// The empty folder for the georeference report.
    GeorefReport,
    /// The empty folder for analysis run `id`'s report.
    AnalysisReport {
        id: u64,
    },
    /// The empty folder for the segment planes report.
    SegmentReport,
    /// The control points CSV Georeference imports.
    ControlPointsCsv,
    /// The empty folder for the ground model report.
    GroundReport,
    /// The DXF Export contours writes.
    ContoursDxf,
    /// The empty folder for the vegetation report.
    VegetationReport,
}

struct JobStatus {
    name: String,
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

impl NebulaApp {
    /// Headless test harnesses have no wgpu adapter; this drops that error so
    /// snapshots show the normal workspace.
    pub fn clear_startup_error(&mut self) {
        self.startup_error = None;
    }

    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let memory = cc.wgpu_render_state.as_ref().map_or_else(
            || GpuMemory {
                ram: gpu_memory::system_ram(),
                dedicated: None,
            },
            |state| gpu_memory::probe(&state.adapter),
        );
        let performance = Performance::new(
            cc.wgpu_render_state
                .as_ref()
                .map(|state| state.adapter.get_info().device_type),
            memory,
        );
        let limits = performance.tier().limits(memory);
        let startup_error = cc.wgpu_render_state.is_none().then(|| {
            "Nebula could not initialize the wgpu renderer. Check graphics drivers and restart."
                .to_owned()
        });
        crate::theme::install(&cc.egui_ctx);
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
                scene_clip: None,
                saved_boxes: Vec::new(),
                clouds: Vec::new(),
                camera: Camera::fit(nebula_core_bounds(), 16.0 / 9.0),
                limits,
                selected_clouds: Vec::new(),
                history: Default::default(),
                preview: None,
                revision: 0,
                saved_revision: 0,
                measurements: Vec::new(),
                last_cloud_id: 0,
                classes: crate::classes::ClassTable::default(),
                edits: Default::default(),
                pending_reloads: Vec::new(),
                selection: None,
                registrations: Vec::new(),
                reference: None,
                transform_steps: Vec::new(),
                sections: Vec::new(),
                section_dim: false,
                georeference: None,
                crs: None,
                views: Default::default(),
                analysis: Default::default(),
                tree: Default::default(),
                ground: None,
                shelved: Default::default(),
            },
            startup_error,
            engine,
            render_state,
            viewport_texture: Default::default(),
            inspector: Default::default(),
            measure: Default::default(),
            measure_missed: false,
            snap_guides: None,
            context_pixel: None,
            split_hover: None,
            selected_measurement: None,
            open_manager: OpenManager::new(),
            picker: None,
            jobs: BTreeMap::new(),
            health: crate::health::HealthTracker::new(),
            health_state: crate::health::Health::Ok,
            last_update: None,
            submitted_requests: HashMap::new(),
            last_open_error: None,
            failed_destination: None,
            cloud_errors: HashMap::new(),
            dismissed_cloud_errors: HashMap::new(),
            awaiting_first_draw: HashSet::new(),
            transient_error: None,
            viewport: [1, 1],
            viewport_rect: egui::Rect::NOTHING,
            shutdown: None,
            edit_cancelled: false,
            tool: Tool::Navigate,
            tool_changed: false,
            dock: dock::default_dock(),
            dock_rect: egui::Rect::NOTHING,
            panel_focus: None,
            native_menus: false,
            #[cfg(target_os = "macos")]
            native_bar: None,
            pending_keys: Vec::new(),
            dock_icons: false,
            strip_open: None,
            reset_width: false,
            dock_width: crate::theme::DOCK_WIDTH,
            layout_path: None,
            saved_looks: Default::default(),
            layout_written: None,
            layout_dirty: false,
            clamp_windows: false,
            last_place: HashMap::new(),
            rail_shown: crate::commands::default_shown(),
            edl: EdlSettings {
                enabled: performance.tier().edl_default(),
                ..Default::default()
            },
            look: look_panel::built_in_look("Classic").unwrap_or_default(),
            render_still: Default::default(),
            render_path: path_render_default(),
            render_view: None,
            look_from_file: false,
            render_still_from_file: false,
            scene_path: None,
            scene_save: None,
            scene_load: None,
            pending_scene: None,
            open_approved: None,
            replacing: None,
            scene_epoch: 0,
            unresolved_clouds: Vec::new(),
            scene_queue: VecDeque::new(),
            scene_opens: HashMap::new(),
            pending_parts: HashMap::new(),
            waiting_parts: VecDeque::new(),
            unsaved_prompt: None,
            remove_prompt: None,
            class_split: None,
            range_split: None,
            source_split: None,
            clouds_focus: false,
            clouds_rect: egui::Rect::NOTHING,
            renaming: None,
            last_folder: None,
            filter_dialog: Default::default(),
            update_check: Default::default(),
            contours_dialog: Default::default(),
            export_dialog: Default::default(),
            export: None,
            merge_dialog: Default::default(),
            merge: None,
            merge_plan: None,
            merge_opens: HashMap::new(),
            section_job: None,
            section_export: Default::default(),
            ortho_dialog: Default::default(),
            ortho_run: None,
            c2c_dialog: Default::default(),
            c2c_run: None,
            flat_run: None,
            planes_dialog: Default::default(),
            segment_dialog: Default::default(),
            planes_run: None,
            thin_dialog: Default::default(),
            thin_run: None,
            features_dialog: Default::default(),
            features_run: None,
            clutter_dialog: Default::default(),
            clutter_run: None,
            flat_straightedge: 2.0,
            section_pngs: Vec::new(),
            after_save: None,
            acceptance: None,
            screenshot: None,
            render_job: None,
            path_run: None,
            preview: Default::default(),
            look_panel: Default::default(),
            views_panel: Default::default(),
            timeline: Default::default(),
            scrub: None,
            render_hook: None,
            open_scene: None,
            render_message: None,
            performance,
            dev_log: None,
            edit_tool: EditTool::default(),
            class_form: None,
            open_dialog: None,
            palette: None,
            shortcut_sheet: false,
            edit_jobs: {
                let repaint = cc.egui_ctx.clone();
                EditJobs::new(move || repaint.request_repaint())
            },
            remaining_bounds: {
                let repaint = cc.egui_ctx.clone();
                RemainingBounds::new(move || repaint.request_repaint())
            },
            octrees: HashMap::new(),
            align: None,
            register: None,
            applied_over: None,
            georef: None,
            charts: None,
            residual_shown: None,
            fields_shown: HashMap::new(),
            field_previews: HashMap::new(),
            history_row: None,
            matrix: None,
            handles: Default::default(),
            clip_edit: Default::default(),
            section_edit: Default::default(),
            results_selected: Vec::new(),
            results_renaming: None,
            ground_run: None,
            vegetation_last: None,
            vegetation_run: None,
            terrain_key: None,
        }
    }

    /// `new` plus the explicit launch options; without them it is `new`.
    pub fn launch(
        cc: &eframe::CreationContext<'_>,
        options: crate::diagnostics::LaunchOptions,
    ) -> Self {
        let mut app = Self::new(cc);
        app.screenshot = options.screenshot.map(|path| {
            let at = Instant::now() + std::time::Duration::from_secs(options.screenshot_after);
            (path, at, None)
        });
        app.render_hook = options.render.map(|path| (path, Instant::now()));
        app.render_view = options.view;
        app.open_scene = options.open_scene;
        if let Some(path) = &options.dev_log {
            match DevLog::create(path) {
                Ok(log) => app.dev_log = Some(log),
                Err(error) => {
                    app.transient_error =
                        Some(format!("Developer log {} failed: {error}", path.display()))
                }
            }
        } else if crate::dev_log::debug_mode() {
            app.set_debug_mode(true);
        }
        app.log_startup();
        if app.screenshot.is_none() {
            app.load_layout();
            let (saved, message) = crate::looks::SavedLooks::load(crate::looks::looks_path());
            app.saved_looks = saved;
            if message.is_some() {
                app.edit_tool.message = message;
            }
            #[cfg(target_os = "macos")]
            match crate::macos_menu::NativeMenuBar::new(&cc.egui_ctx, &app.menu_model()) {
                Ok(bar) => {
                    app.native_bar = Some(bar);
                    app.native_menus = true;
                }
                Err(error) => eprintln!("native menu bar unavailable: {error}"),
            }
        }
        // The acceptance bar is defined for the High tier only.
        let forced = options
            .tier
            .or(options.acceptance_report.as_ref().map(|_| Tier::High));
        if let Some(tier) = forced {
            app.performance.choice = Choice::Fixed(tier);
            app.apply_performance(&cc.egui_ctx);
        }
        if let Some(tool) = options.tool {
            app.set_tool(tool);
        }
        let accepted = Instant::now();
        let mut jobs = Vec::new();
        for path in options.open {
            let request = OpenRequest::Existing(path);
            let submitted = app.open_manager.submit(request.clone());
            jobs.push(submitted.as_ref().ok().copied());
            app.track(submitted, request);
        }
        // The acceptance report follows the first cloud.
        if let Some(&job) = jobs.first() {
            app.acceptance = options.acceptance_report.map(|report| {
                crate::diagnostics::Acceptance::new(
                    report,
                    options.orbit_seconds,
                    job,
                    accepted,
                    app.render_state.as_ref(),
                    app.scene.limits,
                    app.performance.tier(),
                )
            });
        }
        app
    }

    /// Reads the layout file; a missing one is the default layout. Any other
    /// read error keeps the default and leaves the file alone for the session.
    fn load_layout(&mut self) {
        let Ok(path) = crate::layout::path() else {
            return;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let (layout, reason) = crate::layout::parse(&text);
                self.apply_layout(layout);
                if let Some(reason) = reason {
                    self.edit_tool.message = Some(format!("Layout reset: {reason}"));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                self.edit_tool.message = Some(format!("Layout reset: {error}"));
                return;
            }
        }
        self.layout_path = Some(path);
    }

    /// Takes a loaded layout. Charts follows `charts`, which starts closed, so
    /// a saved Charts window becomes the place the next open uses.
    fn apply_layout(&mut self, layout: crate::layout::Layout) {
        self.dock = layout.dock;
        self.dock_icons = layout.icons;
        self.dock_width = layout.dock_width;
        self.rail_shown.extend(layout.shown);
        self.clamp_windows = true;
        if let Some(found) = self.dock.find_tab(&Panel::Charts) {
            let rect = self
                .dock
                .get_window_state(found.0)
                .map(|window| window.rect());
            if let Some(rect) = rect.filter(|rect| rect.is_positive()) {
                let minimized = crate::layout::is_minimized(&self.dock, found.0);
                self.last_place
                    .insert(Panel::Charts, dock::Place::Floating(rect, minimized));
            }
            dock::remove_tab(&mut self.dock, found);
        }
    }

    /// Writes the layout file when it changed, on a pointer release or after
    /// a layout command.
    fn save_layout(&mut self, ctx: &egui::Context) {
        let released = ctx.input(|input| input.pointer.any_released());
        let Some(path) = self.layout_path.clone() else {
            return;
        };
        if !std::mem::take(&mut self.layout_dirty) && !released {
            return;
        }
        let defaults = crate::commands::default_shown();
        // Charts is closed until reopened; its last place stays in the file.
        let mut dock = self.dock.clone();
        let mut closed = None;
        if dock.find_tab(&Panel::Charts).is_none() {
            if let Some(&dock::Place::Floating(rect, minimized)) =
                self.last_place.get(&Panel::Charts)
            {
                closed = Some((dock.add_window(vec![Panel::Charts]), rect, minimized));
            }
        }
        let mut dock = crate::layout::with_window_rects(&dock, |surface| match closed {
            Some((closed, rect, _)) if closed == surface => Some(rect),
            _ => dock::window_rect(ctx, surface),
        });
        if let Some((surface, _, true)) = closed {
            crate::layout::minimize(&mut dock, surface);
        }
        let layout = crate::layout::Layout {
            dock,
            icons: self.dock_icons,
            dock_width: self.dock_width,
            shown: self
                .rail_shown
                .iter()
                .filter(|(group, command)| defaults[group] != **command)
                .map(|(group, command)| (*group, *command))
                .collect(),
        };
        let json = crate::layout::to_json(&layout);
        if self.layout_written.as_ref() == Some(&json) {
            return;
        }
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, &json));
        match written {
            Ok(()) => self.layout_written = Some(json),
            Err(error) => self.edit_tool.message = Some(format!("Layout not saved: {error}")),
        }
    }

    /// Drives `--screenshot`: keeps frames coming until the capture time,
    /// asks eframe for the frame every second until one arrives, then saves
    /// it and closes the window; gives up with exit code 2 after 60 s.
    fn poll_screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, at, requested)) = &mut self.screenshot else {
            return;
        };
        let image = ctx.input(|input| {
            input.raw.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let [width, height] = image.size;
            let bytes: Vec<u8> = image
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_array())
                .collect();
            if let Err(error) = image::save_buffer(
                &*path,
                &bytes,
                width as u32,
                height as u32,
                image::ExtendedColorType::Rgba8,
            ) {
                eprintln!("Screenshot {} failed: {error}", path.display());
                std::process::exit(1);
            }
            // A capture run skips the close protocol: an opened cloud marks
            // the scene unsaved, and its prompt would block a normal close.
            std::process::exit(0);
        }
        let now = Instant::now();
        match capture_step(now, *at, *requested) {
            Capture::Wait => {}
            Capture::Request => {
                *requested = Some(now);
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            Capture::GiveUp => {
                eprintln!(
                    "Screenshot not taken: no frame reached the screen within 60 s. ({})",
                    path.display()
                );
                std::process::exit(2);
            }
        }
        ctx.request_repaint();
    }

    fn start_picker(&mut self, ctx: &egui::Context, kind: DialogKind) {
        if self.engine.is_none() || self.picker.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        let repaint = ctx.clone();
        let stored = kind.clone();
        let report_name = format!("{} report.md", self.scene_name());
        let history_name = match &kind {
            DialogKind::TransformHistory { cloud } => self
                .scene
                .clouds
                .iter()
                .find(|c| c.persistent_cloud_id == *cloud)
                .map(|c| format!("{} transforms.csv", c.name))
                .unwrap_or_default(),
            _ => String::new(),
        };
        let spawn = std::thread::Builder::new()
            .name("nebula-file-picker".to_owned())
            .spawn(move || {
                let selected = match &kind {
                    DialogKind::File => rfd::FileDialog::new()
                        .add_filter(
                            "Point clouds and Nebula metadata",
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
                            OpenRequest::Existing(_) | OpenRequest::Part { .. } => {
                                "cloud.octree".to_owned()
                            }
                        };
                        rfd::FileDialog::new()
                            .add_filter("Nebula octree", &["octree"])
                            .set_file_name(file_name)
                            .save_file()
                    }
                    DialogKind::OpenScene => rfd::FileDialog::new()
                        .add_filter(
                            "Nebula scene",
                            &[
                                crate::scene_file::SCENE_EXT,
                                crate::scene_file::LEGACY_SCENE_EXT,
                            ],
                        )
                        .pick_file(),
                    DialogKind::SaveScene => rfd::FileDialog::new()
                        .add_filter("Nebula scene", &[crate::scene_file::SCENE_EXT])
                        .set_file_name(format!("scene.{}", crate::scene_file::SCENE_EXT))
                        .save_file(),
                    DialogKind::Relink { .. } => rfd::FileDialog::new()
                        .set_title("Locate the moved .octree folder")
                        .pick_folder(),
                    DialogKind::ExportFolder => rfd::FileDialog::new()
                        .set_title("Export folder")
                        .pick_folder(),
                    DialogKind::MergeFolder => rfd::FileDialog::new()
                        .set_title("Merge folder")
                        .pick_folder(),
                    DialogKind::SectionFolder => rfd::FileDialog::new()
                        .set_title("Section folder")
                        .pick_folder(),
                    DialogKind::OrthoFile => rfd::FileDialog::new()
                        .set_title("Orthophoto file")
                        .add_filter("PNG", &["png"])
                        .save_file(),
                    DialogKind::SaveReport => rfd::FileDialog::new()
                        .add_filter("Markdown", &["md"])
                        .set_file_name(report_name)
                        .save_file(),
                    DialogKind::RegistrationReport { .. }
                    | DialogKind::GeorefReport
                    | DialogKind::SegmentReport
                    | DialogKind::AnalysisReport { .. }
                    | DialogKind::GroundReport
                    | DialogKind::VegetationReport => rfd::FileDialog::new()
                        .set_title("Report folder")
                        .pick_folder(),
                    DialogKind::ContoursDxf => rfd::FileDialog::new()
                        .add_filter("DXF", &["dxf"])
                        .set_file_name("contours.dxf")
                        .save_file(),
                    DialogKind::RenderStill => rfd::FileDialog::new()
                        .add_filter("PNG", &["png"])
                        .set_file_name("render.png")
                        .save_file(),
                    DialogKind::PathFolder => rfd::FileDialog::new()
                        .set_title("Path folder")
                        .pick_folder(),
                    DialogKind::TransformHistory { .. } => rfd::FileDialog::new()
                        .add_filter("CSV", &["csv"])
                        .set_file_name(history_name)
                        .save_file(),
                    DialogKind::ControlPointsCsv => rfd::FileDialog::new()
                        .set_title("Control points")
                        .add_filter("Coordinates", &["csv", "txt"])
                        .pick_file(),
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
                    kind: stored,
                    epoch: self.scene_epoch,
                });
                self.transient_error = None;
            }
            Err(error) => {
                self.transient_error = Some(format!("Could not start the file picker: {error}"));
            }
        }
    }

    fn poll_picker(&mut self, ctx: &egui::Context) {
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        let PickerPoll::Finished(result) = picker.poll() else {
            return;
        };
        let picker = self.picker.take().expect("polled above");
        let kind = picker.kind;
        // A save or relink picked for a scene that was replaced meanwhile is stale.
        let stale = picker.epoch != self.scene_epoch
            && matches!(
                kind,
                DialogKind::SaveScene
                    | DialogKind::Relink { .. }
                    | DialogKind::SaveReport
                    | DialogKind::RegistrationReport { .. }
                    | DialogKind::GeorefReport
                    | DialogKind::SegmentReport
                    | DialogKind::AnalysisReport { .. }
                    | DialogKind::TransformHistory { .. }
                    | DialogKind::ControlPointsCsv
                    | DialogKind::GroundReport
                    | DialogKind::ContoursDxf
                    | DialogKind::VegetationReport
            );
        if matches!(kind, DialogKind::SaveScene) && (stale || !matches!(result, Ok(Some(_)))) {
            self.after_save = None;
        }
        if stale {
            return;
        }
        match result {
            Ok(Some(path)) => match kind {
                DialogKind::Destination { job, request } => {
                    let retried = self.open_manager.retry(job, path.clone());
                    if retried.as_ref().is_err_and(|error| !error.retryable) {
                        self.failed_destination = None;
                    }
                    let request = match request {
                        OpenRequest::Source { input, .. } => OpenRequest::Source {
                            input,
                            output: Some(path),
                        },
                        existing => existing,
                    };
                    self.track(retried, request);
                }
                DialogKind::File | DialogKind::Directory => self.queue_open(vec![path]),
                DialogKind::OpenScene => self.start_scene_load(ctx, path),
                DialogKind::SaveScene => self.start_scene_save(ctx, path),
                DialogKind::Relink { id } => self.relink(id, &path),
                DialogKind::ExportFolder => self.export_dialog.folder = Some(path),
                DialogKind::MergeFolder => self.merge_dialog.folder = Some(path),
                DialogKind::SectionFolder => self.section_export.folder = Some(path),
                DialogKind::OrthoFile => self.ortho_dialog.file = Some(path),
                DialogKind::SaveReport => self.save_report(&path),
                DialogKind::RenderStill => self.render_picked(path),
                DialogKind::PathFolder => self.views_panel.folder = Some(path),
                DialogKind::RegistrationReport { id } => self.save_registration_report(id, &path),
                DialogKind::GeorefReport => self.save_georef_report(&path),
                DialogKind::AnalysisReport { id } => self.save_analysis_report(id, &path),
                DialogKind::SegmentReport => self.save_segment_report(&path),
                DialogKind::TransformHistory { cloud } => {
                    self.save_transform_history(cloud, &path);
                }
                DialogKind::ControlPointsCsv => self.import_control_points(&path),
                DialogKind::GroundReport => self.save_ground_report(&path),
                DialogKind::ContoursDxf => self.save_contours(&path),
                DialogKind::VegetationReport => self.start_vegetation_report(ctx, &path),
            },
            Ok(None) => {}
            Err(error) => self.transient_error = Some(error),
        }
    }

    /// Existing octrees open at once; sources join the Open dialog's list.
    pub(super) fn queue_open(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            match request_for_path(path) {
                OpenRequest::Source { input, .. } => {
                    let dialog = self.open_dialog.get_or_insert_with(Default::default);
                    if !dialog.sources.contains(&input) {
                        dialog.sources.push(input);
                    }
                }
                existing => self.submit(existing),
            }
        }
    }

    fn submit(&mut self, request: OpenRequest) {
        let submitted = self.open_manager.submit(request.clone());
        self.track(submitted, request);
    }

    fn track(&mut self, submitted: Result<u64, OpenError>, request: OpenRequest) {
        match submitted {
            Ok(job) => {
                let path = match &request {
                    OpenRequest::Source { input, .. } => input,
                    OpenRequest::Existing(path) | OpenRequest::Part { output: path, .. } => path,
                };
                self.jobs.insert(
                    job,
                    JobStatus {
                        name: path.file_name().map_or_else(
                            || path.display().to_string(),
                            |name| name.to_string_lossy().into_owned(),
                        ),
                        fraction: None,
                        message: "Queued for opening".to_owned(),
                    },
                );
                self.submitted_requests.insert(job, request);
                self.last_open_error = None;
                self.failed_destination = None;
                self.transient_error = None;
            }
            Err(error) => self.last_open_error = Some(error),
        }
    }

    fn cancel_job(&mut self, job: u64) {
        let message = if job == EXPORT_JOB {
            if let Some(export) = &self.export {
                export.cancel();
            }
            "Cancelling export"
        } else if job == MERGE_JOB {
            if let Some(merge) = &self.merge {
                merge.cancel();
            }
            "Cancelling merge"
        } else if job == REGISTER_JOB {
            if let Some(session) = &self.register {
                session.cancel();
            }
            "Cancelling refine"
        } else if job == SECTION_JOB {
            if let Some((_, cancel, _)) = &self.section_job {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "Cancelling section job"
        } else if job == ORTHO_JOB {
            if let Some(run) = &self.ortho_run {
                run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "Cancelling orthophoto"
        } else if job == C2C_JOB {
            if let Some(run) = &self.c2c_run {
                run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "Cancelling distance job"
        } else if job == FLAT_JOB {
            if let Some(run) = &self.flat_run {
                run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "Cancelling plane fit"
        } else if job == PLANES_JOB {
            if let Some(run) = &self.planes_run {
                run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "Cancelling plane detection"
        } else if job == THIN_JOB {
            if let Some(run) = &self.thin_run {
                run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "Cancelling overlap thinning"
        } else if job == FEATURES_JOB {
            if let Some(run) = &self.features_run {
                run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "Cancelling geometric features"
        } else if job == CLUTTER_JOB {
            if let Some(run) = &self.clutter_run {
                run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "Cancelling clutter finder"
        } else if job == GROUND_JOB {
            if let Some(run) = &self.ground_run {
                run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "Cancelling ground job"
        } else if job == VEGETATION_JOB {
            if let Some(run) = &self.vegetation_run {
                run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            "Cancelling vegetation report"
        } else {
            self.open_manager.cancel(job);
            "Cancelling opening"
        };
        if let Some(status) = self.jobs.get_mut(&job) {
            status.message = message.to_owned();
        }
    }

    fn poll_open_jobs(&mut self) {
        self.open_manager.set_protected(self.protected_caches());
        for event in self.open_manager.poll() {
            match event {
                OpenJobEvent::Progress {
                    job,
                    fraction,
                    message,
                } => {
                    let status = self.jobs.entry(job).or_insert_with(|| JobStatus {
                        name: "Cloud".to_owned(),
                        fraction: None,
                        message: String::new(),
                    });
                    status.fraction = Some(fraction);
                    status.message = message;
                }
                OpenJobEvent::Ready { job, result } => {
                    self.jobs.remove(&job);
                    self.submitted_requests.remove(&job);
                    if let Some(part) = self.pending_parts.remove(&job) {
                        let (cloud, octree) = into_cloud_state(result);
                        self.finish_part(part, cloud, octree);
                        continue;
                    }
                    if let Some(plan) = self.merge_opens.remove(&job) {
                        let (cloud, octree) = into_cloud_state(result);
                        self.finish_merge(plan, cloud, octree);
                        continue;
                    }
                    let opened = self.scene_opens.remove(&job);
                    let saved = opened.and_then(|id| {
                        let index = self.unresolved_clouds.iter().position(|c| c.id == id)?;
                        Some(self.unresolved_clouds.remove(index))
                    });
                    // Removed from the scene while it was opening.
                    let removed = opened.is_some() && saved.is_none();
                    // A reopened scene keeps its saved camera.
                    let first = self.scene.clouds.is_empty() && saved.is_none();
                    let (cloud, octree) = into_cloud_state(result);
                    let key = cloud.key;
                    // Record indices mean nothing in another cache: the part
                    // must not show, so it stays unresolved before it attaches.
                    if let Some(saved) = saved.as_ref().filter(|saved| {
                        saved.part.as_ref().is_some_and(|part| part.file.is_some())
                            && !saved.source_identity.same_content(&cloud.source_identity)
                    }) {
                        self.transient_error = Some(format!(
                            "{} stays closed: its cache changed since the scene was saved.",
                            saved.name
                        ));
                        drop(octree);
                        self.open_manager.close_cloud(key);
                        self.unresolved_clouds.push(saved.clone());
                        continue;
                    }
                    if let Some(acceptance) = &mut self.acceptance {
                        acceptance.cloud_ready(job, key, &cloud.output_path);
                    }
                    let fields = serde_json::json!({
                        "octree": cloud.output_path,
                        "points": octree.metadata().points,
                    });
                    self.log_event("cloud_ready", fields);
                    if let Some(engine) = &mut self.engine {
                        self.octrees.insert(key, Arc::clone(&octree));
                        engine.attach(key, octree);
                        self.awaiting_first_draw.insert(key);
                        if removed {
                            self.open_manager.close_cloud(key);
                        } else if let Some(saved) = saved {
                            if !restore_cloud(&mut self.scene, cloud, &saved) {
                                let mut message = format!(
                                    "{} changed since the scene was saved; its measurements stay unavailable.",
                                    saved.name
                                );
                                for status in self.scene.edits.disable_changed(saved.id) {
                                    message.push(' ');
                                    message.push_str(&status);
                                }
                                self.transient_error = Some(message);
                            }
                        } else if let Err(error) = self.scene.add_cloud(cloud) {
                            self.transient_error = Some(error);
                            self.open_manager.close_cloud(key);
                        } else if first {
                            self.scene.fit_selected(self.viewport);
                        }
                        self.start_cloud_edits(key);
                    } else {
                        drop(octree);
                        self.open_manager.close_cloud(key);
                        self.unresolved_clouds.extend(saved);
                    }
                    self.forget_error_after_ready();
                }
                OpenJobEvent::Failed { job, error } => {
                    // A saved cloud that fails to open stays unresolved for relinking.
                    self.scene_opens.remove(&job);
                    self.merge_opens.remove(&job);
                    if let Some(part) = self.pending_parts.remove(&job) {
                        self.split_failed(&part, &error.message);
                    }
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
                    self.scene_opens.remove(&job);
                    self.merge_opens.remove(&job);
                    if let Some(part) = self.pending_parts.remove(&job) {
                        self.split_failed(&part, "it was cancelled");
                    }
                    self.jobs.remove(&job);
                    self.submitted_requests.remove(&job);
                }
            }
        }
        // Jobs just ended, so the queue may have room.
        self.submit_parts();
    }

    /// Gives a newly attached cloud its class overlay and resubmits the
    /// layers a saved scene left unfinished.
    fn start_cloud_edits(&mut self, key: CloudKey) {
        let Some(id) = self
            .scene
            .clouds
            .iter()
            .find(|cloud| cloud.key == key)
            .map(|cloud| cloud.persistent_cloud_id)
        else {
            return;
        };
        if let Some(engine) = &mut self.engine {
            engine.set_class_overlay(key, Some(self.scene.edits.overlay(id)));
        }
        if let Some(octree) = self.octrees.get(&key) {
            for spec in self.scene.edits.incomplete(id) {
                self.edit_jobs
                    .submit(&self.scene.edits, id, Arc::clone(octree), spec, Vec::new());
            }
        }
    }

    /// Applies finished, failed and cancelled selection jobs and reloads the
    /// loaded nodes whose classes changed.
    fn poll_edit_jobs(&mut self) {
        for event in self.edit_jobs.poll() {
            if !matches!(event, EditEvent::Progress { .. } | EditEvent::Node { .. }) {
                self.edit_tool.progress = None;
            }
            match event {
                EditEvent::Progress { id, done, total } => {
                    self.edit_tool.progress = Some((id, done, total));
                }
                EditEvent::Node { id, name } => {
                    if let Some(key) = self.layer_cloud(id) {
                        self.scene.pending_reloads.push((key, vec![name]));
                    }
                }
                // A saved layer is now complete; a pending one is never saved.
                EditEvent::Finished { id } => {
                    if self.scene.selection != Some(id) {
                        self.scene.mark_dirty();
                    }
                }
                EditEvent::Failed { id, message } => {
                    self.drop_edit(id);
                    self.transient_error = Some(format!("The edit failed: {message}"));
                }
                EditEvent::Cancelled { id } => self.drop_edit(id),
            }
        }
        self.apply_reloads();
    }

    /// Drops a failed or cancelled job's layer; a pending selection above a
    /// dropped committed layer must not keep the points it changed. A
    /// dropped selection leaves nothing to refresh.
    fn drop_edit(&mut self, id: u64) {
        self.scene.drop_edit(id);
        self.refresh_pending();
    }

    /// Reloads the loaded nodes whose classes changed.
    fn apply_reloads(&mut self) {
        let reloads = std::mem::take(&mut self.scene.pending_reloads);
        if let Some(engine) = &mut self.engine {
            for (key, names) in reloads {
                engine.reload_nodes(key, &names);
            }
        }
    }

    fn layer_cloud(&self, id: u64) -> Option<CloudKey> {
        let cloud = self.scene.edits.get(id)?.cloud;
        self.scene
            .clouds
            .iter()
            .find(|state| state.persistent_cloud_id == cloud)
            .map(|state| state.key)
    }

    fn rebuild_selected_cloud(&mut self) {
        let Some(cloud) = self.scene.selected() else {
            return;
        };
        let source = match rebuild_source(&cloud.metadata.sources) {
            Ok(source) => source,
            Err(reason) => {
                self.transient_error = Some(reason);
                return;
            }
        };
        self.open_manager.set_protected(self.protected_caches());
        match self
            .open_manager
            .request_rebuild(cloud.key, source, cloud.output_path.clone())
        {
            Ok(job) => {
                self.jobs.insert(
                    job,
                    JobStatus {
                        name: cloud.name.clone(),
                        fraction: None,
                        message: format!("Waiting for {} to close before rebuilding", cloud.name),
                    },
                );
                self.clear_open_error();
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
        // A shelved cloud whose redo entry went is closed like any other.
        for key in self.scene.take_dropped_shelved() {
            self.open_manager.close_cloud(key);
        }
        let shelved = &self.scene.shelved;
        self.awaiting_first_draw
            .retain(|key| !shelved.contains_key(key));
        for key in self.open_manager.take_detach_requests() {
            self.octrees.remove(&key);
            if let Some(cloud) = self.scene.clouds.iter().find(|cloud| cloud.key == key) {
                self.edit_jobs.cancel_cloud(cloud.persistent_cloud_id);
                self.edit_tool.progress = None;
            }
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
                    self.octrees.remove(&key);
                    self.scene.remove_cloud(key);
                    self.cloud_errors.remove(&key);
                    self.awaiting_first_draw.remove(&key);
                }
                RenderEvent::Error { cloud, message } => {
                    self.log_event("render_error", serde_json::json!({ "message": message }));
                    self.cloud_errors
                        .insert(cloud, format!("Render failure: {message}"));
                    self.awaiting_first_draw.remove(&cloud);
                }
                RenderEvent::Pick { request, hit } if self.tool == Tool::Measure => {
                    if self.inspector.is_current(request) {
                        self.measure_pick(hit);
                    }
                }
                RenderEvent::Pick { request, hit } if self.tool == Tool::Clip => {
                    if self.inspector.is_current(request) {
                        self.clip_align_pick(hit);
                    }
                }
                RenderEvent::Pick { request, hit } if self.tool == Tool::Plane => {
                    if self.inspector.is_current(request) {
                        self.plane_pick(hit);
                    }
                }
                RenderEvent::Pick { request, hit } if self.tool == Tool::Section => {
                    if self.inspector.is_current(request) {
                        self.section_pick(hit);
                    }
                }
                RenderEvent::Pick { request, hit }
                    if matches!(self.tool, Tool::AlignPairs | Tool::Register) =>
                {
                    if self.inspector.is_current(request) {
                        self.register_pick(hit);
                    }
                }
                RenderEvent::Pick { request, hit } if self.tool == Tool::Georeference => {
                    if self.inspector.is_current(request) {
                        self.georef_pick(hit);
                    }
                }
                RenderEvent::Pick { request, hit }
                    if matches!(self.tool, Tool::Navigate | Tool::Transform) =>
                {
                    if self.inspector.is_current(request) {
                        self.click_select(hit, self.edit_tool.pick_modifiers);
                    }
                }
                RenderEvent::Pick { request, hit } => self.inspector.accept(request, hit),
            }
        }
    }

    /// A viewport click: a hit selects its cloud (Shift or Ctrl toggles it);
    /// empty space clears the selection unless Shift or Ctrl is held.
    fn click_select(&mut self, hit: Option<PickHit>, modifiers: egui::Modifiers) {
        // A pick can outlive its cloud (closed while the request was in flight).
        if hit
            .as_ref()
            .is_some_and(|hit| !self.scene.clouds.iter().any(|c| c.key == hit.point.cloud))
        {
            return;
        }
        let additive = modifiers.shift || modifiers.command;
        match hit {
            Some(hit) if additive => self.scene.toggle_selected(hit.point.cloud),
            Some(hit) => self.scene.select_only(hit.point.cloud),
            None if !additive => self.scene.clear_cloud_selection(),
            None => {}
        }
    }

    /// Adds a plane point; the third selects the plane, a fourth click
    /// starts a new plane.
    fn plane_pick(&mut self, hit: Option<PickHit>) {
        if self.scene.selected().is_none() {
            self.edit_tool.message = Some("Select one cloud to edit.".to_owned());
            return;
        }
        let Some(hit) = hit else {
            self.edit_tool.message = Some("No displayed point there.".to_owned());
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
        let world = cloud.view.transform.local_to_world(
            hit.point.local_position,
            glam::DVec3::from_array(cloud.metadata.offset),
        );
        let tool = &mut self.edit_tool;
        if tool.picks.len() == 3 {
            tool.picks.clear();
        }
        tool.picks.push(world);
        tool.message = None;
        if tool.picks.len() == 3 {
            self.apply_plane();
        }
    }

    /// Adds `op` to the selection on the selected cloud and restarts its job.
    fn select(&mut self, op: nebula_core::edits::SelectOp, replace: bool) {
        let Some(key) = self.scene.selected().map(|cloud| cloud.key) else {
            self.edit_tool.message = Some("Select one cloud to edit.".to_owned());
            return;
        };
        match self.scene.select(key, op, replace) {
            Ok(spec) => {
                self.restart_selection(spec);
                self.edit_tool.message = None;
            }
            Err(error) => self.edit_tool.message = Some(error),
        }
    }

    /// (Re)starts the selection job of the selected cloud.
    fn restart_selection(&mut self, spec: nebula_core::edits::LayerSpec) {
        let Some(cloud) = self.scene.selected() else {
            return;
        };
        let (key, id) = (cloud.key, cloud.persistent_cloud_id);
        let Some(octree) = self.octrees.get(&key).cloned() else {
            return;
        };
        let loaded = self
            .engine
            .as_ref()
            .map(|engine| engine.loaded_nodes(key))
            .unwrap_or_default();
        self.edit_jobs
            .restart(&self.scene.edits, id, octree, spec, loaded);
        self.edit_tool.progress = None;
    }

    /// Clears the selection when the selected cloud changed and restarts its
    /// job when the visible classes or the clip box did.
    fn sync_selection(&mut self) {
        let Some(id) = self.scene.selection else {
            return;
        };
        let selected = self.scene.selected().map(|cloud| cloud.persistent_cloud_id);
        if self.scene.edits.spec(id).map(|(cloud, _)| cloud) != selected {
            self.clear_pending();
        } else if let Some(spec) = self.scene.refresh_selection() {
            self.restart_selection(spec);
        }
    }

    /// Drops the pending selection (Esc, Clear). Its job stops silently: a
    /// late Cancelled event could hit a reused layer ID.
    pub(super) fn clear_pending(&mut self) {
        let Some(id) = self.scene.selection else {
            return;
        };
        self.edit_jobs.stop(id);
        if self.edit_tool.progress.is_some_and(|(job, ..)| job == id) {
            self.edit_tool.progress = None;
        }
        self.scene.clear_selection();
        self.edit_tool.picks.clear();
        self.edit_tool.message = None;
    }

    /// Commits the pending selection: deletes it when `target` is `None`,
    /// else assigns `target` and remembers it for Enter. Every commit path
    /// goes through here.
    /// Commits the pending selection; returns its layer ID.
    pub(super) fn commit_pending(&mut self, target: Option<u32>) -> Option<u64> {
        let id = self.scene.commit_selection(target)?;
        if target.is_some() {
            self.edit_tool.last_class = target;
        }
        self.edit_tool.picks.clear();
        self.edit_tool.message = None;
        self.apply_reloads();
        Some(id)
    }

    /// Ctrl+Z: removes the pending selection's last op; with no selection
    /// pending it undoes the last scene edit. Registering outside the Region
    /// step the selection is the region, kept as drawn: Ctrl+Z undoes the
    /// last scene edit, such as an Apply.
    pub(super) fn undo(&mut self) {
        // A clip draft's steps go first, down to its start and no further.
        if self.clip_edit.draft.is_some() {
            if self.scene.undo() {
                self.refresh_pending();
            }
            return;
        }
        if self.undo_session() {
            return;
        }
        let Some(id) = self.scene.selection.filter(|_| self.undo_pops_selection()) else {
            self.applied_over = None;
            if self.scene.undo() {
                self.refresh_pending();
            }
            return;
        };
        match self.scene.pop_selection_op() {
            Some(spec) => self.restart_selection(spec),
            None => {
                self.edit_jobs.stop(id);
                if self.edit_tool.progress.is_some_and(|(job, ..)| job == id) {
                    self.edit_tool.progress = None;
                }
            }
        }
    }

    /// A pending selection exists and Ctrl+Z edits it: no registration
    /// session is active, or it is in the Region step.
    fn undo_pops_selection(&self) -> bool {
        self.scene.selection.is_some()
            && self.applied_over != Some(self.scene.selection)
            && self.clip_edit.draft.is_none()
            && self
                .session()
                .is_none_or(|s| s.step == crate::register_tool::Step::Region)
    }

    /// Redoes the last undone scene edit.
    pub(super) fn redo(&mut self) {
        if self.scene.redo() {
            self.refresh_pending();
        }
    }

    /// Restarts a pending selection after layers below it changed state
    /// (redo, restore): its members must not keep points they changed.
    pub(super) fn refresh_pending(&mut self) {
        let pending = self
            .scene
            .selection
            .and_then(|id| self.scene.edits.spec(id));
        if let Some((_, spec)) = pending {
            self.restart_selection(spec);
        }
    }

    /// Sets the tolerance of the selection's last op when it is a plane;
    /// otherwise the tolerance waits for the next plane.
    pub(super) fn retune_plane(&mut self) {
        use nebula_core::edits::{LayerKind, SelectOp};
        let Some(id) = self.scene.selection else {
            return;
        };
        let Some(cloud) = self.scene.selected() else {
            return;
        };
        // Typed in world units; stored in the cloud's local units.
        let tolerance = self.edit_tool.tolerance / cloud.view.transform.scale;
        let mut changed = false;
        self.scene.edits.update(id, |layer| {
            if let Some(
                SelectOp::Add(LayerKind::Plane(plane))
                | SelectOp::Subtract(LayerKind::Plane(plane)),
            ) = layer.spec.ops.last_mut()
            {
                changed = plane.tolerance != tolerance;
                plane.tolerance = tolerance;
            }
        });
        if let Some((_, spec)) = self.scene.edits.spec(id).filter(|_| changed) {
            self.restart_selection(spec);
        }
    }

    /// Builds the lasso shape from the drawn polygon and the current camera.
    fn apply_lasso(&mut self, modifiers: egui::Modifiers) {
        let polygon = std::mem::take(&mut self.edit_tool.lasso);
        let Some(cloud) = self.scene.selected() else {
            self.edit_tool.message = Some("Select one cloud to edit.".to_owned());
            return;
        };
        if polygon.len() < 3 {
            self.edit_tool.message = Some("A lasso needs at least three points.".to_owned());
            return;
        }
        let geometry = nebula_core::edits::LassoGeometry {
            polygon,
            local_to_clip: crate::scene::lasso_local_to_clip(
                &self.scene.camera,
                self.viewport,
                cloud,
            ),
            viewport: self.viewport,
        };
        let (op, replace) = op_for(
            nebula_core::edits::LayerKind::Lasso(geometry),
            modifiers,
            self.edit_tool.select_mode,
        );
        self.select(op, replace);
    }

    /// Builds the plane shape from the three picks, in the selected cloud's
    /// local frame. The picks stay for the slab preview.
    pub(super) fn apply_plane(&mut self) {
        let Some(cloud) = self.scene.selected() else {
            return;
        };
        let picks = match self.edit_tool.picks[..] {
            [a, b, c] => [a, b, c],
            _ => return,
        };
        match crate::scene::plane_in_cloud(cloud, picks, self.edit_tool.tolerance) {
            Ok(plane) => {
                let (op, replace) = op_for(
                    nebula_core::edits::LayerKind::Plane(plane),
                    self.edit_tool.pick_modifiers,
                    self.edit_tool.select_mode,
                );
                self.select(op, replace);
            }
            Err(error) => self.edit_tool.message = Some(error.to_string()),
        }
    }

    /// The selection's headline and refining line (see `selection_text`).
    pub(super) fn selection_count(&self) -> Option<(String, Option<String>)> {
        let id = self.scene.selection?;
        let (count, complete) = self.scene.edits.count(id)?;
        if complete {
            return Some(selection_text(count, None));
        }
        let (_, spec) = self.scene.edits.spec(id)?;
        Some(selection_text(
            count,
            Some((self.refining_percent(id), spec.ops.len())),
        ))
    }

    /// Progress of the selection job `id`, in percent.
    pub(super) fn refining_percent(&self, id: u64) -> u64 {
        match self.edit_tool.progress {
            Some((job, done, total)) if job == id => done * 100 / total.max(1),
            _ => 0,
        }
    }

    /// Feeds an accepted pick to the measure tool; a miss keeps the pending
    /// first endpoint.
    fn measure_pick(&mut self, hit: Option<PickHit>) {
        let endpoint = hit
            .and_then(|hit| crate::measurements::endpoint(&self.scene, &hit.point))
            .map(|endpoint| self.snap_endpoint(endpoint));
        self.measure_missed = endpoint.is_none();
        if let Some(measurement) = endpoint.and_then(|endpoint| self.measure.click(endpoint)) {
            self.scene.add_measurement(measurement);
        }
    }

    /// Finishes the unfinished Polyline or Area; too few vertices keep waiting.
    fn measure_finish(&mut self) {
        if let Some(measurement) = self.measure.finish() {
            self.scene.add_measurement(measurement);
        }
    }

    /// Runs the nonblocking close protocol once the window asks to close.
    ///
    /// Native close is cancelled until every opening worker is joined, every
    /// detach is acknowledged and the renderer has retired its GPU memory;
    /// frames keep repainting meanwhile so all of that can make progress.
    fn continue_close(&mut self, ctx: &egui::Context) {
        let close_requested = ctx.input(|input| input.viewport().close_requested());
        if close_requested && self.shutdown.is_none() {
            // Unsaved changes decide first; Cancel leaves every job untouched.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            // Closing throws an open clip draft away.
            if self.tool == Tool::Clip {
                self.set_tool(Tool::Navigate);
            }
            let hung = self
                .scene_save
                .as_ref()
                .is_some_and(|save| save.started.elapsed() >= FORCE_CLOSE_AFTER);
            match self.after_save {
                // Closing again while a save hangs closes anyway; the atomic
                // save leaves the previous file intact if it never finishes.
                Some(Proceed::Close) if hung => {
                    self.after_save = None;
                    self.shutdown = Some((self.open_manager.shutdown(), Instant::now()));
                }
                Some(_) => self.after_save = Some(Proceed::Close),
                None => self.proceed(ctx, Proceed::Close, None),
            }
            ctx.request_repaint();
            return;
        }
        let Some((_, started)) = self.shutdown else {
            return;
        };
        let report = self.open_manager.shutdown();
        self.shutdown = Some((report, started));
        let retiring = self
            .engine
            .as_ref()
            .is_some_and(|engine| engine.stats().retired_gpu_bytes != 0);
        // A renderer or worker that died never settles, so a close request
        // repeated after the timeout closes anyway.
        let forced = close_requested && started.elapsed() >= FORCE_CLOSE_AFTER;
        // A running scene save finishes so its staged file is not left behind.
        let saving = self.scene_save.is_some() || self.scene_load.is_some();
        if forced || (report.complete() && !retiring && !saving) {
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

    /// Why `command` cannot run now; the reason shows on a greyed item.
    pub(crate) fn command_state(&self, command: Command) -> Result<(), &'static str> {
        const BUSY: &str = "Wait for the scene save or open to finish";
        const NO_CLOUD: &str = "Select one cloud first";
        let cloud = self.scene.selected();
        match command {
            Command::OpenCloud
            | Command::OpenOctree
            | Command::OpenScene
            | Command::SaveScene
            | Command::SaveSceneAs
            | Command::Quit
                if self.scene_busy() =>
            {
                Err(BUSY)
            }
            Command::SaveScene | Command::SaveSceneAs if self.clip_edit.draft.is_some() => {
                Err("Save or cancel the clip box first")
            }
            Command::Tool(Tool::AlignPairs) if self.scene.clouds.len() < 2 => {
                Err("Align by pairs needs two clouds")
            }
            Command::Tool(Tool::Register) if self.scene.clouds.len() < 2 => {
                Err("Fine align needs two clouds")
            }
            Command::Tool(Tool::Georeference) if self.scene.clouds.is_empty() => {
                Err("Georeference needs a cloud")
            }
            // Aligning by pairs, Del removes the selected pair.
            Command::DeleteSelection if self.tool == Tool::AlignPairs => {
                match self.align.as_ref() {
                    Some(s) if s.selected.is_some() => Ok(()),
                    _ => Err("Select a pair first"),
                }
            }
            Command::DeleteSelection if self.tool == Tool::Register => {
                Err("The selection is the registration region")
            }
            Command::AssignLastClass | Command::AssignClass(_) | Command::NewClassFromSelection
                if self.tool == Tool::Register =>
            {
                Err("The selection is the registration region")
            }
            Command::DeleteSelection
            | Command::AssignLastClass
            | Command::AssignClass(_)
            | Command::NewClassFromSelection
                if self.scene.selection.is_none() =>
            {
                Err("Select points first")
            }
            Command::CloneCloud => match cloud {
                Some(cloud) => self.clone_reason(cloud.persistent_cloud_id),
                None => Err(NO_CLOUD),
            },
            Command::MergeClouds => self.merge_reason(&self.merge_selection()),
            Command::SplitByClass => match cloud {
                Some(cloud) => self.split_reason(cloud.persistent_cloud_id),
                None => Err(NO_CLOUD),
            },
            Command::ResetTransform
            | Command::SelectAll
            | Command::InvertSelection
            | Command::ColorBy(_)
            | Command::Filter(_)
                if cloud.is_none() =>
            {
                Err(NO_CLOUD)
            }
            Command::Filter(4 | 5)
                if self
                    .scene
                    .ground
                    .as_ref()
                    .is_none_or(|g| nebula_core::ground::terrain(g.created).is_none()) =>
            {
                Err("Run Ground first")
            }
            Command::CloudToCloud | Command::M3c2 if self.scene.clouds.len() < 2 => {
                Err("Open two clouds first")
            }
            Command::FlatnessVerticality => self.flat_reason().map(|_| ()),
            Command::DetectPlanes => self.planes_reason(),
            Command::SegmentPlanes => self.segment_reason(),
            Command::FindClutter => self.clutter_reason(self.clutter_source()),
            Command::ThinOverlaps => self.thin_reason(),
            Command::GeometricFeatures => self.features_reason(),
            Command::FitSelected if self.scene.selected_clouds.is_empty() => Err(NO_CLOUD),
            Command::ResetClip if self.scene.selected_clouds.len() > 1 => Err(NO_CLOUD),
            Command::ResetClip if cloud.is_none_or(|cloud| cloud.view.clip.is_none()) => {
                Err("No clip box to reset")
            }
            Command::Undo
                if !self.undo_pops_selection()
                    && self.scene.preview.is_none()
                    && self
                        .handles
                        .session
                        .as_ref()
                        .is_none_or(|s| s.undo.is_empty())
                    && !self.scene.history.can_undo() =>
            {
                Err("Nothing to undo")
            }
            Command::Redo if !self.scene.history.can_redo() => Err("Nothing to redo"),
            Command::ClearSelection
                if self.measure.pending.is_empty()
                    && self.scene.selection.is_none()
                    && !(self.tool == Tool::Plane && !self.edit_tool.picks.is_empty()) =>
            {
                Err("Nothing to clear")
            }
            Command::FitAll | Command::ExportLas | Command::ExportReport
                if self.scene.clouds.is_empty() =>
            {
                Err("Open a cloud first")
            }
            Command::RenderPath if self.scene.views.views.is_empty() => Err("Add a view first"),
            Command::RenderPath if self.render_busy() => Err("A render is running"),
            Command::ExportLas if self.export.is_some() => Err("An export is running"),
            Command::ExportSection if self.export_section_targets().is_empty() => {
                Err("Select or apply a section")
            }
            Command::ExportSection => self.section_job_state(),
            Command::ExportOrtho => self.ortho_state(),
            Command::ExportContours if self.scene.ground.is_none() => Err("Run Ground first"),
            Command::ColorBy(mode) => {
                let a = color_availability(&cloud.expect("checked").metadata.attributes);
                if color_supported(mode, a.rgb, a.intensity) {
                    Ok(())
                } else {
                    Err("This cloud has no data for that color mode")
                }
            }
            Command::RestoreAllDeleted if self.scene.edits.deletions().is_empty() => {
                Err("Nothing deleted")
            }
            Command::TogglePanel(Panel::Charts)
                if self.charts.is_none() && self.shown_charts().is_none() =>
            {
                Err("Charts open from Align by pairs, Fine align or a Results row")
            }
            _ => Ok(()),
        }
    }

    /// The one place commands run, from menus, shortcuts and buttons alike.
    pub(crate) fn run_command(&mut self, ctx: &egui::Context, command: Command) {
        if self.command_state(command).is_err() {
            return;
        }
        // The last render's report stays until the next command.
        self.render_message = None;
        let key = self.scene.selected().map(|cloud| cloud.key);
        let mut edit = Ok(());
        match command {
            Command::OpenCloud => self.start_picker(ctx, DialogKind::File),
            Command::OpenOctree => self.start_picker(ctx, DialogKind::Directory),
            Command::OpenScene => self.proceed(ctx, Proceed::OpenScene, None),
            Command::SaveScene => self.save_scene(ctx, false),
            Command::SaveSceneAs => self.save_scene(ctx, true),
            Command::ExportLas => {
                let folder = self
                    .scene_path
                    .as_deref()
                    .and_then(std::path::Path::parent)
                    .map(PathBuf::from);
                self.export_dialog.open(&self.scene, folder);
            }
            Command::ExportSection => self.open_export_section(self.export_section_targets()),
            Command::ExportOrtho => self.open_export_ortho(),
            Command::ExportReport => self.start_picker(ctx, DialogKind::SaveReport),
            Command::ExportContours => self.contours_dialog.open = true,
            Command::RenderStill => {
                self.set_tool(Tool::Render);
                self.look_panel.open_output = true;
            }
            Command::RenderPath => {
                self.set_tool(Tool::Render);
                self.views_panel.scroll_to_path = true;
            }
            Command::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::DeleteSelection if self.tool == Tool::AlignPairs => {
                if let Some(session) = &mut self.align {
                    session.remove_selected();
                }
            }
            Command::DeleteSelection => {
                self.commit_pending(None);
            }
            Command::AssignLastClass => {
                // A scene replace or a class removal can leave it without an entry.
                let class = self.edit_tool.last_class.filter(|class| {
                    self.scene
                        .classes
                        .entries()
                        .any(|entry| entry.index == *class)
                });
                match class {
                    Some(class) => {
                        self.commit_pending(Some(class));
                    }
                    None => {
                        self.edit_tool.message =
                            Some("Assign a class once to use Enter.".to_owned())
                    }
                }
            }
            Command::AssignClass(class) => {
                self.commit_pending(Some(class));
            }
            Command::CloneCloud => self.clone_selected(),
            Command::MergeClouds => self.open_merge(self.merge_selection()),
            Command::SplitByClass => self.open_class_split(ctx),
            Command::NewClassFromSelection => self.open_class_form(true),
            Command::NewClass => self.open_class_form(false),
            Command::ResetTransform => edit = self.scene.reset_transform(key.expect("checked")),
            Command::ResetClip => edit = self.scene.reset_clip(key.expect("checked")),
            Command::SelectAll => {
                // Invert of an empty selection takes every eligible point.
                self.clear_pending();
                self.select(nebula_core::edits::SelectOp::Invert, false);
            }
            Command::InvertSelection => self.select(nebula_core::edits::SelectOp::Invert, false),
            Command::ClearSelection => {
                if !self.measure.pending.is_empty() {
                    self.measure.cancel();
                    self.measure_missed = false;
                } else if self.scene.selection.is_some() {
                    self.clear_pending();
                } else if self.tool == Tool::Plane && !self.edit_tool.picks.is_empty() {
                    self.edit_tool.picks.clear();
                    self.edit_tool.message = None;
                }
            }
            Command::FitSelected if self.session().is_some() => self.register_fit(),
            Command::FitSelected => self.scene.fit_selected(self.viewport),
            Command::FitAll if self.splitting() => self.register_fit_halves(None),
            Command::FitAll => self.scene.fit_all(self.viewport),
            Command::ViewFront => self.scene.front(),
            Command::ViewSide => self.scene.side(),
            Command::ViewTop => self.scene.top(),
            Command::ToggleProjection => {
                panels::toggle_projection(&mut self.scene.camera.projection)
            }
            Command::ColorBy(mode) => edit = self.scene.set_color_mode(mode),
            Command::ToggleEdl => self.edl.enabled = !self.edl.enabled,
            Command::RestoreAllDeleted => {
                let layers: Vec<u64> = self
                    .scene
                    .edits
                    .deletions()
                    .into_iter()
                    .map(|(layer, ..)| layer)
                    .collect();
                self.restore(&layers);
            }
            Command::Filter(kind) => self.filter_dialog.open(kind),
            Command::FiltersGuide => self.filter_dialog.help = true,
            Command::CloudToCloud => self.open_c2c_dialog(false),
            Command::M3c2 => self.open_c2c_dialog(true),
            Command::FlatnessVerticality => match self.flat_work() {
                Ok(work) => self.start_flat(ctx, work, None),
                Err(reason) => self.transient_error = Some(reason),
            },
            Command::DetectPlanes => self.open_planes_dialog(),
            Command::SegmentPlanes => self.open_segment_dialog(),
            Command::FindClutter => self.open_clutter_dialog(),
            Command::ThinOverlaps => self.open_thin_dialog(),
            Command::GeometricFeatures => self.open_features_dialog(),
            Command::CommandPalette => self.palette = Some(Default::default()),
            Command::KeyboardShortcuts => self.shortcut_sheet = true,
            Command::Tool(tool) => self.set_tool(tool),
            Command::MeasureMode(kind) => {
                self.measure.set_kind(kind);
                self.measure_missed = false;
                self.set_tool(Tool::Measure);
            }
            Command::TransformMode(mode) => {
                self.handles.mode = mode;
                self.set_tool(Tool::Transform);
            }
            Command::ToggleDebugMode => {
                let on = self.dev_log.is_none();
                self.set_debug_mode(on);
                if on {
                    self.log_startup();
                }
            }
            Command::OpenLogFolder => {
                if let Err(error) = crate::dev_log::open_log_dir() {
                    self.transient_error = Some(format!("Open log folder failed: {error}"));
                }
            }
            Command::CheckUpdates => self.update_check.start(ctx),
            Command::TogglePanel(panel) => {
                self.toggle_panel(panel);
                self.layout_dirty = true;
            }
            Command::TogglePanelIcons => {
                self.dock_icons = !self.dock_icons;
                self.reset_width = !self.dock_icons;
                self.layout_dirty = true;
            }
            Command::ResetLayout => {
                self.reset_layout();
                self.layout_dirty = true;
            }
        }
        if let Err(error) = edit {
            self.transient_error = Some(error);
        }
    }

    /// What the look's Auto values are worked out from right now.
    pub(crate) fn auto_inputs(&self) -> crate::looks::AutoInputs {
        self.auto_inputs_for(&self.scene.camera)
    }

    /// Auto inputs as seen from `camera`, with the live engine's stats.
    pub(crate) fn auto_inputs_for(&self, camera: &Camera) -> crate::looks::AutoInputs {
        let stats = self.engine.as_ref().map(|engine| engine.stats());
        crate::looks::AutoInputs {
            target_distance: camera.distance as f32,
            visible_points: stats.as_ref().map_or(0, |stats| stats.visible_points),
            viewport: self.viewport,
            target: camera.target.to_array(),
            view_azimuth: (-camera.yaw.sin()).atan2(-camera.yaw.cos()).to_degrees() as f32,
            visible_bounds: stats.as_ref().and_then(|stats| stats.visible_bounds),
            finest_spacing: stats.map_or(0.0, |stats| stats.finest_spacing),
        }
    }

    fn render_busy(&self) -> bool {
        self.render_job.is_some() || self.path_run.is_some()
    }

    fn scene_busy(&self) -> bool {
        self.scene_save.is_some()
            || self.scene_load.is_some()
            || self.replacing.is_some()
            || self.shutdown.is_some()
    }

    /// A cloud opened: its error is stale, unless a failed destination still waits for a fix.
    fn forget_error_after_ready(&mut self) {
        if self.failed_destination.is_none() {
            self.last_open_error = None;
        }
    }

    /// Forgets the last open error and the fix action that went with it.
    fn clear_open_error(&mut self) {
        self.last_open_error = None;
        self.failed_destination = None;
    }

    /// Runs the macOS menu bar clicks. Draining before the end-of-frame sync means a
    /// click resolves against the ids it was built from, before a rebuild reuses them.
    #[cfg(target_os = "macos")]
    fn drain_native_menus(&mut self, ctx: &egui::Context) {
        let Some(bar) = self.native_bar.as_mut() else {
            return;
        };
        let commands = bar.drain();
        // The end-of-frame sync shows what the commands changed.
        for command in commands {
            self.native_menu_event(ctx, command);
        }
    }

    /// Mirrors the menu state into the macOS menu bar after the frame's changes.
    #[cfg(target_os = "macos")]
    fn sync_native_menus(&mut self) {
        let Some(mut bar) = self.native_bar.take() else {
            return;
        };
        bar.sync(&self.menu_model());
        self.native_bar = Some(bar);
    }

    /// A popup or the icon strip's popover is open; Escape closes it first.
    fn popup_open(&self, ctx: &egui::Context) -> bool {
        egui::Popup::is_any_open(ctx) || self.strip_open.is_some()
    }

    /// A modal dialog is up; shortcuts and the idle Escape stay out of its way.
    fn modal_open(&self) -> bool {
        self.unsaved_prompt.is_some()
            || self.remove_prompt.is_some()
            || self.class_split.is_some()
            || self.range_split.is_some()
            || self.class_form.is_some()
            || self.open_dialog.is_some()
            || self.palette.is_some()
            || self.shortcut_sheet
            || self.export_dialog.open
            || self.merge_dialog.open
            || self.render_busy()
    }

    /// The scene file's name, for the menu bar and dialogs.
    fn scene_name(&self) -> String {
        self.scene_path
            .as_ref()
            .and_then(|path| path.file_stem())
            .map_or_else(|| "Untitled scene".into(), |stem| stem.to_string_lossy())
            .into_owned()
    }

    /// Closes or opens another scene once unsaved changes are saved or
    /// discarded; `choice` answers the unsaved-changes prompt.
    fn proceed(&mut self, ctx: &egui::Context, action: Proceed, choice: Option<UnsavedChoice>) {
        self.scene.commit_preview();
        match unsaved_step(self.scene.is_dirty(), choice) {
            UnsavedStep::Ask => self.unsaved_prompt = Some(action),
            UnsavedStep::Save => {
                self.after_save = Some(action);
                self.save_scene(ctx, false);
            }
            UnsavedStep::Proceed => match action {
                Proceed::Close => {
                    self.shutdown = Some((self.open_manager.shutdown(), Instant::now()));
                }
                Proceed::OpenScene if !self.scene_busy() => {
                    self.open_approved = Some(self.scene.revision);
                    self.start_picker(ctx, DialogKind::OpenScene);
                }
                Proceed::OpenScene => {}
                Proceed::ReplaceScene => {
                    if let Some((file, path)) = self.pending_scene.take() {
                        self.replace_scene(file, path);
                    }
                }
            },
            UnsavedStep::Stay => {
                if action == Proceed::ReplaceScene {
                    self.pending_scene = None;
                }
            }
        }
    }

    /// Saves to the current scene file, or asks where when there is none.
    fn save_scene(&mut self, ctx: &egui::Context, save_as: bool) {
        if !self.scene_busy() {
            match self.scene_path.clone().filter(|_| !save_as) {
                Some(path) => self.start_scene_save(ctx, path),
                None => self.start_picker(ctx, DialogKind::SaveScene),
            }
        }
        let saving = self.scene_save.is_some()
            || self
                .picker
                .as_ref()
                .is_some_and(|picker| matches!(picker.kind, DialogKind::SaveScene));
        if !saving {
            self.after_save = None;
        }
    }

    fn start_scene_save(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.scene_busy() {
            self.transient_error = Some("Wait for the current scene save or open.".to_owned());
            self.after_save = None;
            return;
        }
        // The source's "Split off" deletions would be saved without their parts.
        if !self.pending_parts.is_empty() || !self.waiting_parts.is_empty() {
            self.transient_error = Some("Wait for the split to finish".to_owned());
            self.after_save = None;
            return;
        }
        self.scene.commit_preview();
        let mut file = snapshot(
            &self.scene,
            &self.unresolved_clouds,
            self.edl,
            &self.look,
            &self.render_still,
        );
        file.render_path = Some(self.render_path.clone());
        let revision = self.scene.revision;
        let ground = file.ground.as_ref().map(|ground| ground.path.clone());
        let target = path.clone();
        let repaint = ctx.clone();
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || save_to(&target, file),
        ) {
            Ok(job) => {
                self.scene_save = Some(SceneSave {
                    job,
                    path,
                    revision,
                    epoch: self.scene_epoch,
                    ground,
                    started: Instant::now(),
                })
            }
            Err(error) => {
                self.transient_error = Some(error);
                self.after_save = None;
            }
        }
    }

    fn start_scene_load(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.scene_busy() {
            self.transient_error = Some("Wait for the current scene save or open.".to_owned());
            return;
        }
        let target = path.clone();
        let repaint = ctx.clone();
        match FileJob::spawn(
            move || repaint.request_repaint(),
            move || open_from(&target),
        ) {
            Ok(job) => self.scene_load = Some((job, path)),
            Err(error) => self.transient_error = Some(error),
        }
    }

    fn poll_scene_files(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.scene_save.as_mut().and_then(|save| save.job.poll()) {
            let save = self.scene_save.take().expect("polled above");
            match result {
                // A save of a scene since replaced says nothing about this one.
                Ok(_) if save.epoch != self.scene_epoch => {}
                Ok(moved) => {
                    self.scene.history.rename_fields(&moved);
                    for (id, path) in moved {
                        let fields = &mut self.scene.analysis.fields;
                        if let Some(field) = fields.iter_mut().find(|f| f.id == id) {
                            field.path = path;
                        }
                    }
                    // Only the model that was saved moves to the saved raster.
                    if let Some(ground) = &mut self.scene.ground {
                        if save.ground.as_deref() == Some(ground.path.as_str()) {
                            if let Some(path) = crate::scene_file::saved_ground_raster(&save.path) {
                                ground.path = path;
                            }
                        }
                    }
                    self.adopt_saved_parts(&save.path);
                    // Edits made while saving keep the scene dirty.
                    self.scene.saved_revision = save.revision;
                    self.scene_path = Some(save.path);
                    if let Some(action) = self.after_save.take() {
                        if self.shutdown.is_none() {
                            self.proceed(ctx, action, None);
                        }
                    }
                }
                Err(error) => {
                    self.transient_error = Some(format!("Scene not saved: {error}"));
                    self.after_save = None;
                }
            }
        }
        if let Some(result) = self.scene_load.as_mut().and_then(|(job, _)| job.poll()) {
            let (_, path) = self.scene_load.take().expect("polled above");
            match result {
                Ok(file) if self.shutdown.is_none() => {
                    // Edits made while picking or loading are asked about again.
                    self.scene.commit_preview();
                    let choice = loaded_scene_choice(self.open_approved, self.scene.revision);
                    self.pending_scene = Some((file, path));
                    self.proceed(ctx, Proceed::ReplaceScene, choice);
                }
                Ok(_) => {}
                Err(error) => self.transient_error = Some(format!("Scene not opened: {error}")),
            }
        }
    }

    /// Cancels the old scene's jobs and closes its clouds; the loaded scene
    /// takes over once every reader has detached.
    fn replace_scene(&mut self, file: SceneFileV1, path: PathBuf) {
        for job in self.jobs.keys().copied().collect::<Vec<_>>() {
            self.cancel_job(job);
        }
        for key in self
            .scene
            .clouds
            .iter()
            .map(|cloud| cloud.key)
            .chain(self.scene.shelved.keys().copied())
            .collect::<Vec<_>>()
        {
            self.open_manager.close_cloud(key);
        }
        self.unresolved_clouds.clear();
        self.scene_queue.clear();
        self.scene_opens.clear();
        self.open_approved = None;
        self.align = None;
        self.register = None;
        self.georef = None;
        self.replacing = Some((file, path, Instant::now()));
    }

    fn finish_scene_replace(&mut self, ctx: &egui::Context) {
        if self.replacing.is_none() || self.shutdown.is_some() {
            return;
        }
        let retiring = self
            .engine
            .as_ref()
            .is_some_and(|engine| engine.stats().retired_gpu_bytes != 0);
        let settled = self.scene.clouds.is_empty() && self.open_manager.is_idle() && !retiring;
        let (file, path, started) = self.replacing.take().expect("checked above");
        // A renderer or worker that never settles must not block the new scene.
        let overdue = started.elapsed() >= FORCE_CLOSE_AFTER;
        if self.scene_save.is_some() || !(settled || overdue) {
            self.replacing = Some((file, path, started));
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        }
        let mut scene = scene_from_file(&file);
        scene.limits = self.performance.scene_limits(scene.limits);
        let (old, new) = (self.scene.limits, scene.limits);
        // Every cloud is detached when settled, so the old engine's workers are idle.
        if (old.point_budget, old.cpu_bytes, old.gpu_bytes)
            != (new.point_budget, new.cpu_bytes, new.gpu_bytes)
            && !(settled && self.rebuild_engine(ctx, new))
        {
            scene.limits = old;
            self.transient_error = Some(
                "The scene's saved render limits could not be applied; current limits stay."
                    .to_owned(),
            );
        }
        // The opened scene's limits follow the current choice; nothing waits.
        self.performance.pending = None;
        self.performance.budget = scene.limits.point_budget;
        self.log_event(
            "scene_opened",
            serde_json::json!({ "path": path, "limits": limits_json(scene.limits) }),
        );
        self.scene_epoch += 1;
        self.edit_jobs.cancel_all();
        // An analysis run belongs to the scene it started in: drop it, even
        // when it finished before seeing the cancel, so it never lands here.
        let cancels = [
            self.c2c_run.take().map(|run| run.cancel),
            self.flat_run.take().map(|run| run.cancel),
            self.planes_run.take().map(|run| run.cancel),
            self.thin_run.take().map(|run| run.cancel),
            self.features_run.take().map(|run| run.cancel),
        ];
        for cancel in cancels.into_iter().flatten() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        for job in [C2C_JOB, FLAT_JOB, PLANES_JOB, THIN_JOB, FEATURES_JOB] {
            self.jobs.remove(&job);
        }
        // The clutter finder too, and the field file it was writing.
        self.drop_clutter_run();
        self.clutter_dialog = Default::default();
        // Likewise a ground job: its model belongs to the old scene.
        if let Some(run) = self.ground_run.take() {
            run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            self.jobs.remove(&GROUND_JOB);
        }
        // And the vegetation run's eligibility and report.
        self.vegetation_last = None;
        if let Some(run) = self.vegetation_run.take() {
            run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            self.jobs.remove(&VEGETATION_JOB);
        }
        self.edit_tool.progress = None;
        self.segment_dialog = Default::default();
        self.scene = scene;
        // Before the clouds attach and edit jobs replay HAG layers.
        self.sync_terrain();
        self.fields_shown.clear();
        self.field_previews.clear();
        // The old scene's draft went with it.
        self.clip_edit.draft = None;
        self.clip_edit.drag = None;
        if matches!(self.tool, Tool::Clip | Tool::Section) {
            self.set_tool(Tool::Navigate);
        }
        if !file.layer_errors.is_empty() {
            self.transient_error = Some(file.layer_errors.join(" "));
        }
        self.edl = edl_settings(&file.edl);
        self.look_from_file = file.look.is_some();
        self.render_still_from_file = file.render_still.is_some();
        self.look = file
            .look
            .clone()
            .unwrap_or_else(|| look_panel::built_in_look("Classic").unwrap_or_default());
        self.look_panel = Default::default();
        self.views_panel = Default::default();
        self.render_still = file.render_still.clone().unwrap_or_default();
        self.render_path = file.render_path.clone().unwrap_or_else(path_render_default);
        self.scene_queue = file.clouds.iter().map(|cloud| (cloud.id, None)).collect();
        self.unresolved_clouds = file.clouds;
        self.scene_path = Some(path);
        self.measure.cancel();
        self.measure_missed = false;
        self.selected_measurement = None;
        self.inspector.invalidate();
        self.cloud_errors.clear();
        self.dismissed_cloud_errors.clear();
        self.awaiting_first_draw.clear();
        self.last_open_error = None;
        self.failed_destination = None;
        self.renaming = None;
        self.last_folder = None;
        self.clouds_focus = false;
    }

    /// Replaces the engine with one using `limits`; call only with no cloud
    /// attached.
    fn rebuild_engine(&mut self, ctx: &egui::Context, limits: RenderLimits) -> bool {
        let Some(state) = self.render_state.as_ref() else {
            return false;
        };
        self.viewport_texture.release(state);
        let engine = ViewerEngine::new(&state.device, &state.queue, state.target_format, limits);
        let repaint = ctx.clone();
        engine.set_wake_callback(move || repaint.request_repaint());
        self.engine = Some(engine);
        self.performance.pending = None;
        self.log_event(
            "engine_rebuilt",
            serde_json::json!({ "limits": limits_json(limits) }),
        );
        true
    }

    /// No cloud is attached or on its way, so the engine can be replaced.
    fn engine_idle(&self) -> bool {
        self.scene.clouds.is_empty()
            && self.scene_queue.is_empty()
            && self.replacing.is_none()
            && self.open_manager.is_idle()
            && self
                .engine
                .as_ref()
                .is_none_or(|engine| engine.stats().retired_gpu_bytes == 0)
    }

    /// Applies the current Performance choice: the point budget and EDL
    /// default at once, CPU and GPU limits once no cloud is attached.
    fn apply_performance(&mut self, ctx: &egui::Context) {
        let tier = self.performance.tier();
        let target = tier.limits(self.performance.memory);
        self.performance.reset_budget();
        self.sync_budget();
        if !self.performance.edl_touched {
            self.edl.enabled = tier.edl_default();
        }
        let memory_changed = (self.scene.limits.cpu_bytes, self.scene.limits.gpu_bytes)
            != (target.cpu_bytes, target.gpu_bytes);
        self.performance.pending = memory_changed.then_some(target);
        self.log_event(
            "performance",
            serde_json::json!({
                "choice": match self.performance.choice {
                    Choice::Auto => "auto",
                    Choice::Fixed(_) => "fixed",
                },
                "tier": tier,
                "limits": limits_json(target),
                "memory_pending": memory_changed,
            }),
        );
        self.apply_pending_limits(ctx);
    }

    fn apply_pending_limits(&mut self, ctx: &egui::Context) {
        if let Some(limits) = self.performance.pending {
            let limits = RenderLimits {
                point_budget: self.performance.budget,
                ..limits
            };
            if self.engine_idle() && self.rebuild_engine(ctx, limits) {
                self.scene.limits = limits;
            }
        }
    }

    /// Hands a changed point budget to the streamer; no rebuild needed.
    fn sync_budget(&mut self) {
        let budget = self.performance.budget;
        if budget != self.scene.limits.point_budget {
            self.scene.limits.point_budget = budget;
            if let Some(engine) = &mut self.engine {
                engine.set_point_budget(budget);
            }
        }
    }

    /// System details first, so logs from other machines can be compared.
    fn log_startup(&mut self) {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        system.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
        self.log_event(
            "startup",
            serde_json::json!({
                "app_version": env!("CARGO_PKG_VERSION"),
                "os": sysinfo::System::long_os_version(),
                "os_version": sysinfo::System::os_version(),
                "cpu": system.cpus().first().map(|cpu| cpu.brand()),
                "cpu_threads": system.cpus().len(),
                "total_memory_bytes": system.total_memory(),
                "adapter": self.render_state.as_ref().map(|state| {
                    crate::diagnostics::describe_adapter(&state.adapter.get_info())
                }),
                "detected_tier": self.performance.detected,
                "limits": limits_json(self.scene.limits),
            }),
        );
    }

    /// Debug mode: a persisted switch that records a new log per session in
    /// the per-user log folder. Turning it off also stops a `--dev-log` log.
    fn set_debug_mode(&mut self, on: bool) {
        let result = crate::dev_log::set_debug_mode(on).and_then(|()| {
            self.dev_log = None;
            if on {
                self.dev_log = Some(DevLog::create_session()?);
            }
            Ok(())
        });
        if let Err(error) = result {
            self.transient_error = Some(format!("Debug mode failed: {error}"));
        }
    }

    fn log_event(&mut self, kind: &str, fields: serde_json::Value) {
        if let Some(Err(error)) = self.dev_log.as_mut().map(|log| log.event(kind, fields)) {
            self.dev_log_failed(error);
        }
    }

    fn dev_log_failed(&mut self, error: std::io::Error) {
        self.dev_log = None;
        self.transient_error = Some(format!("Developer log stopped: {error}"));
    }

    fn submit_scene_clouds(&mut self) {
        while self.scene_opens.len() < SCENE_OPENS_IN_FLIGHT {
            let Some((id, relinked)) = self.scene_queue.pop_front() else {
                break;
            };
            let Some(cloud) = self.unresolved_clouds.iter().find(|cloud| cloud.id == id) else {
                continue;
            };
            let output = (relinked.clone()).unwrap_or_else(|| PathBuf::from(&cloud.output_path));
            let Some(request) = saved_request(cloud, output) else {
                continue;
            };
            if self
                .submit_saved(id, request)
                .is_some_and(|error| error.retryable)
            {
                // A full queue or a restarting worker: try again next frame.
                self.scene_queue.push_front((id, relinked));
                break;
            }
        }
    }

    /// Relinks saved cloud `id` to `path`, and every other unresolved cloud
    /// of the same cache with it.
    fn relink(&mut self, id: u64, path: &Path) {
        let Some(old) = (self.unresolved_clouds.iter())
            .find(|cloud| cloud.id == id)
            .map(|cloud| cloud.output_path.clone())
        else {
            return;
        };
        // A part records the canonical path and its source the one the user
        // gave (8.3 names on Windows, /var against /private/var on macOS);
        // the canonical forms match while the old folder still exists.
        let canonical_old = std::fs::canonicalize(&old).ok();
        let same = |other: &str| {
            other == old
                || (cfg!(windows) && other.eq_ignore_ascii_case(&old))
                || (canonical_old.is_some() && std::fs::canonicalize(other).ok() == canonical_old)
        };
        let mut unreadable = None;
        for cloud in &mut self.unresolved_clouds {
            if !same(&cloud.output_path) {
                continue;
            }
            // A part whose mask was not read tries its file again.
            if let Some(part) = cloud.part.as_mut().filter(|part| part.mask.is_none()) {
                if let Some(file) = &part.file {
                    match nebula_core::edits::read_layer(Path::new(file)) {
                        Ok(layer) => part.mask = Some(Arc::new(layer.members)),
                        Err(error) => {
                            unreadable = Some(format!(
                                "{} stays closed: its part file could not be read: {error}",
                                cloud.name
                            ));
                            continue;
                        }
                    }
                }
            }
            let id = cloud.id;
            self.scene_queue.retain(|(queued, _)| *queued != id);
            self.scene_queue.push_back((id, Some(path.to_path_buf())));
        }
        self.submit_scene_clouds();
        // After submitting, which clears the toast.
        if unreadable.is_some() {
            self.transient_error = unreadable;
        }
    }

    /// Opens a saved cloud, or its relinked folder, through the usual gate;
    /// returns the error when it could not be submitted.
    fn submit_saved(&mut self, id: u64, request: OpenRequest) -> Option<OpenError> {
        let unresolved = self.unresolved_clouds.iter().any(|cloud| cloud.id == id);
        if !unresolved || self.scene_opens.values().any(|open| *open == id) {
            return None;
        }
        let submitted = self.open_manager.submit(request.clone());
        let error = submitted.as_ref().err().cloned();
        if let Ok(job) = submitted {
            self.scene_opens.insert(job, id);
        }
        self.track(submitted, request);
        error
    }

    /// The selected cloud's render error unless the user dismissed it.
    fn selected_cloud_error(&self) -> Option<&String> {
        let key = self.scene.selected()?.key;
        self.cloud_errors
            .get(&key)
            .filter(|error| self.dismissed_cloud_errors.get(&key) != Some(*error))
    }

    /// The error the toast shows: a transient one, the last open error, or the selected cloud's.
    pub(super) fn current_error(&self) -> Option<String> {
        self.transient_error
            .clone()
            .or_else(|| self.last_open_error.as_ref().map(|e| e.message.clone()))
            .or_else(|| self.selected_cloud_error().cloned())
    }

    /// What the active tool wants next; shown in the status line and options bar.
    pub(crate) fn tool_hint(&self) -> String {
        match self.tool {
            Tool::Navigate => {
                "Click selects · drag orbits · Shift or middle drag pans · wheel zooms".to_owned()
            }
            Tool::Lasso => {
                let verb = match self.edit_tool.select_mode {
                    SelectMode::Replace => "select",
                    SelectMode::Add => "add",
                    SelectMode::Subtract => "subtract",
                };
                format!("Draw with left drag · orbit with right drag · release to {verb}")
            }
            Tool::Plane => match self.edit_tool.picks.len() {
                0 => "Click the first point",
                1 => "Click a second point",
                2 => "Click a third point off this line",
                _ => "Drag the thickness to adjust, or click to start again",
            }
            .to_owned(),
            Tool::Transform if self.gizmo_group().is_empty() => {
                "Select a cloud first to transform it".to_owned()
            }
            Tool::Transform => match self.handles.mode {
                crate::handles::TransformMode::Move => {
                    "Drag an arrow to move · Ctrl snaps to 0.1 · Esc cancels"
                }
                crate::handles::TransformMode::Rotate => {
                    "Drag a ring to rotate · Ctrl snaps to 5° · Esc cancels"
                }
            }
            .to_owned(),
            Tool::Clip => "Drag the box faces, or type values in the Clip box window".to_owned(),
            Tool::Measure => match (
                self.measure_missed,
                self.measure.pending.is_empty(),
                self.measure.kind,
            ) {
                (true, ..) => "No displayed point there · click again",
                (false, true, _) => "Click the first point",
                (false, false, crate::measurements::MeasureKind::Distance | crate::measurements::MeasureKind::Height) => {
                    "Click the second point · Esc cancels"
                }
                (false, false, _) => {
                    "Click the next point · Enter finishes · Backspace removes the last · Esc cancels"
                }
            }
            .to_owned(),
            Tool::Section => match (self.section_edit.kind, self.section_edit.pick_a) {
                (crate::section::SectionKind::Horizontal, _) => "Click a point to cut a plan",
                (_, None) => "Click the start of the section line",
                (_, Some(_)) => "Click the end of the section line",
            }
            .to_owned(),
            Tool::Inspect => "Click a displayed point".to_owned(),
            Tool::AlignPairs | Tool::Register => self.register_hint(),
            Tool::Georeference => self.georef_hint(),
            Tool::Render => "Edit the look in the Look panel".to_owned(),
        }
    }

    fn status_text(&self) -> String {
        if let Some(error) = &self.startup_error {
            return error.clone();
        }
        if let (Some(_), Some(save)) = (self.shutdown, &self.scene_save) {
            if save.started.elapsed() >= FORCE_CLOSE_AFTER {
                return "Closing — the scene save has not finished; if it never does, the previous file stays intact".to_owned();
            }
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
            return "Choose a file or folder".to_owned();
        }
        if self.scene_save.is_some() {
            return "Saving scene".to_owned();
        }
        if self.scene_load.is_some() || self.replacing.is_some() {
            return "Opening scene".to_owned();
        }
        if let Some(run) = &self.render_job {
            return run.status();
        }
        if let Some(run) = &self.path_run {
            return run.status();
        }
        if let Some((_, status)) = self.jobs.iter().next() {
            return match status.fraction {
                Some(fraction) => {
                    format!("{} — {:.0}%", status.message, f64::from(fraction) * 100.0)
                }
                None => status.message.clone(),
            };
        }
        if let Some(acceptance) = &self.acceptance {
            return acceptance.status();
        }
        if let Some(message) = &self.edit_tool.message {
            return message.clone();
        }
        if let Some((count, refining)) = self.selection_count() {
            return match refining {
                Some(refining) => format!("{count} — {refining}"),
                None => count,
            };
        }
        if let Some((_, done, total)) = self.edit_tool.progress {
            return format!(
                "Applying edit — {:.0}%",
                done as f64 * 100.0 / total.max(1) as f64
            );
        }
        if let Some(message) = &self.render_message {
            return message.clone();
        }
        // The other tools' hints live in the options bar only.
        if matches!(self.tool, Tool::Lasso | Tool::Plane | Tool::Measure) {
            return self.tool_hint();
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

impl NebulaApp {
    /// Feeds the interval since the previous frame to the health badge, as a
    /// frame sample only while the viewport repaints continuously.
    fn record_health(&mut self, now: Instant, interacting: bool) {
        let frame_ms = if interacting {
            self.last_update
                .replace(now)
                .map(|last| now.duration_since(last).as_secs_f64() * 1000.0)
        } else {
            self.last_update = None;
            None
        };
        let stats = self
            .engine
            .as_ref()
            .map(ViewerEngine::stats)
            .unwrap_or_default();
        let limits = self.scene.limits;
        self.health_state = self.health.update(
            now,
            frame_ms,
            crate::health::CacheUse {
                cpu_used: stats.cpu_bytes,
                cpu_cap: limits.cpu_bytes,
                gpu_used: stats.gpu_bytes,
                gpu_cap: limits.gpu_bytes,
                loading: stats.pending_loads > 0 || stats.pending_uploads > 0,
            },
        );
    }
}

impl eframe::App for NebulaApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        raw_input.events.append(&mut self.pending_keys);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let frame_begin = Instant::now();
        self.poll_screenshot(ctx);
        self.update_check.show(ctx);
        #[cfg(target_os = "macos")]
        self.drain_native_menus(ctx);
        if let Some(acceptance) = &mut self.acceptance {
            acceptance.begin_frame(Instant::now(), &mut self.scene.camera);
        }
        self.poll_picker(ctx);
        self.poll_open_jobs();
        self.poll_edit_jobs();
        self.poll_export();
        self.poll_merge();
        self.poll_section_job();
        self.poll_c2c_job();
        self.poll_flat_job();
        self.poll_planes_job();
        self.poll_thin_job();
        self.poll_features_job();
        self.poll_clutter();
        self.poll_ground_model();
        self.poll_vegetation_report();
        self.sync_terrain();
        self.poll_register();
        self.poll_engine_events();
        if let Some(path) = self.open_scene.take() {
            self.start_scene_load(ctx, path);
        }
        self.poll_render(ctx);
        self.poll_path(ctx);
        self.scrub = self.scrub_state(ctx);
        self.sync_selection();
        // The engine ignores an unchanged palette, so pushing every frame also
        // covers table edits, scene replacement and engine rebuilds.
        if let Some(engine) = self.engine.as_mut().filter(|_| self.path_run.is_none()) {
            let styles = match &self.scrub {
                Some(state) => state.classes.clone(),
                None => self.scene.classes.styles(),
            };
            engine.set_class_styles(&styles);
        }
        self.poll_scene_files(ctx);
        self.finish_scene_replace(ctx);
        self.submit_scene_clouds();
        let camera_before = self.scene.camera.clone();
        let edl_before = self.edl;
        let look_before = (self.look.clone(), self.render_still.clone());
        let choice_before = self.performance.choice;
        self.tool_changed = false;
        // Shortcuts never fire while a text field has focus, but Ctrl K and Ctrl / do.
        let modal = self.modal_open();
        let text_focus = ctx.wants_keyboard_input();
        let keyboard_free = !text_focus && !modal;
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        // Escape first closes a popup, cancels an edit or drops a pending
        // measure endpoint; only an otherwise idle Escape leaves the tool.
        let escape_idle = !self.popup_open(ctx)
            && self.scene.preview.is_none()
            && self.filter_dialog.kind.is_none()
            && self.matrix.is_none()
            && self.handles.drag.is_none()
            && !self.clip_edit.dragging();
        self.clouds_keys(ctx, text_focus, modal);
        if !modal && self.handles.drag.is_none() {
            self.handle_shortcuts(ctx, text_focus);
        }

        egui::TopBottomPanel::top("menu_bar")
            .exact_height(crate::theme::MENU_BAR_HEIGHT)
            .show(ctx, |ui| self.menu_bar(ui));
        egui::TopBottomPanel::top("options_bar")
            .exact_height(crate::theme::OPTIONS_BAR_HEIGHT)
            .frame(egui::Frame::NONE.fill(crate::theme::CANVAS).inner_margin(
                egui::Margin::symmetric(crate::theme::OPTIONS_BAR_PADDING, 0),
            ))
            .show(ctx, |ui| self.options_bar(ui));
        let status = self.status_text();
        egui::TopBottomPanel::bottom("status")
            .exact_height(crate::theme::STATUS_LINE_HEIGHT)
            .show(ctx, |ui| self.status_bar(ui, &status));
        let bounds = ctx.available_rect();
        egui::SidePanel::left("tool_rail")
            .resizable(false)
            .exact_width(crate::theme::RAIL_WIDTH)
            .show(ctx, |ui| self.tool_rail(ctx, ui));
        // Picking pairs gets the right side to itself, so the split keeps the
        // full height with nothing over either cloud.
        if self.tool == Tool::AlignPairs && self.align.is_some() {
            egui::SidePanel::right("pairs")
                .default_width(crate::theme::PAIRS_WIDTH)
                .width_range(crate::theme::PAIRS_WIDTH..=crate::theme::PANEL_MAX)
                .show(ctx, |ui| self.pairs_dialog_ui(ui));
        } else {
            let mut dock_side = egui::SidePanel::right("dock")
                .default_width(self.dock_width)
                .width_range(crate::theme::INSPECTOR_WIDTH..=crate::theme::PANEL_MAX);
            if self.dock_icons {
                dock_side = dock_side
                    .resizable(false)
                    .exact_width(crate::theme::DOCK_STRIP_WIDTH);
            }
            let exact = !self.dock_icons && std::mem::take(&mut self.reset_width);
            if exact {
                dock_side = dock_side.exact_width(self.dock_width);
            }
            let side = dock_side.show(ctx, |ui| self.dock_panel(ui, bounds));
            // A strip click that left icon mode set `reset_width` mid-show; the
            // column still has the strip's width this frame.
            if !self.dock_icons && !exact && !self.reset_width {
                self.dock_width = side.response.rect.width();
            }
        }
        self.timeline_strip(ctx);
        if std::mem::take(&mut self.clamp_windows) {
            crate::layout::clamp_windows(&mut self.dock, bounds);
        }
        self.sync_panels(ctx);
        self.save_layout(ctx);
        self.unsaved_dialog(ctx);
        self.remove_dialog(ctx);
        self.class_split_dialog(ctx);
        self.range_split_dialog(ctx);
        self.poll_source_split();
        self.class_dialog(ctx);
        self.open_dialog_ui(ctx);
        self.palette_ui(ctx);
        self.shortcut_sheet_ui(ctx);
        self.filter_dialogs(ctx);
        self.contours_dialog_ui(ctx);
        self.c2c_dialog_ui(ctx);
        self.planes_dialog_ui(ctx);
        self.segment_dialog_ui(ctx);
        self.thin_dialog_ui(ctx);
        self.features_dialog_ui(ctx);
        self.clutter_dialog_ui(ctx);
        self.matrix_dialog(ctx);
        self.transform_dialog(ctx);
        self.select_dialog(ctx);
        self.clip_dialog(ctx);
        self.export_dialog_ui(ctx);
        self.merge_dialog_ui(ctx);
        self.render_dialog_ui(ctx);
        self.export_section_dialog_ui(ctx);
        self.export_ortho_dialog_ui(ctx);
        // After the properties panel, which cancels a pending edit on Escape.
        if escape && keyboard_free && escape_idle {
            // With nothing to clear, Escape leaves the tool.
            if matches!(self.tool, Tool::AlignPairs | Tool::Register) {
                self.register_escape();
            } else if self.tool == Tool::Georeference {
                // Esc deselects the row first, then leaves.
                if self
                    .georef
                    .as_mut()
                    .and_then(|g| g.selected.take())
                    .is_none()
                {
                    self.set_tool(Tool::Navigate);
                }
            } else if self.tool == Tool::Clip {
                // Esc drops the wall pick first, then the draft.
                if self.clip_edit.align.take().is_none() {
                    self.set_tool(Tool::Navigate);
                }
            } else if self.tool == Tool::Section {
                // Esc drops the first vertical pick, then leaves.
                if self.section_edit.pick_a.take().is_none() {
                    self.set_tool(Tool::Navigate);
                }
            } else if self.command_state(Command::ClearSelection).is_ok() {
                self.run_command(ctx, Command::ClearSelection);
            } else {
                self.set_tool(Tool::Navigate);
            }
        }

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
            self.queue_open(dropped);
        }
        self.continue_close(ctx);
        self.drain_detach_requests();
        // Toggles so far are the user's; the tier default comes next.
        self.performance.edl_touched |= self.edl.enabled != edl_before.enabled;
        if self.performance.choice != choice_before {
            self.apply_performance(ctx);
        } else {
            self.apply_pending_limits(ctx);
        }
        self.sync_budget();
        let edl_after_tier = self.edl.enabled;
        let (draw_cap, coarse_for) = self.performance.draw_cap(frame_begin);
        if let Some(engine) = self
            .engine
            .as_mut()
            .filter(|_| self.render_job.is_none() && self.path_run.is_none())
        {
            engine.set_draw_cap(draw_cap);
        }
        if let Some(wait) = coarse_for {
            // Refine without further input once the camera rests.
            ctx.request_repaint_after(wait);
        }

        // With the views below, so no frame draws Scalar without its values.
        self.sync_residual_map();
        self.sync_fields();
        let mut cloud_views = match &self.scrub {
            Some(state) => state.clouds.clone(),
            None => self.scene.cloud_views(),
        };
        let (register_step, pair_marks) = match self.session() {
            Some(session) => {
                session.display(&self.scene, &mut cloud_views);
                // A split paints the moving cloud's marks over its own half.
                let left = match session.show {
                    crate::register_tool::Show::Split => crate::register_tool::Show::Target,
                    show => show,
                };
                (Some(session.step), session.marks_of(&self.scene, left))
            }
            None => (None, self.georef_marks()),
        };
        // Clicks pick pairs in Pairs; a left drag draws the region in Region.
        let register_picks = register_step == Some(crate::register_tool::Step::Pairs);
        let register_lasso = register_step == Some(crate::register_tool::Step::Region);
        // Before the overlay, so the pivot cross follows this frame's drag.
        let gizmo = self.update_handles(ctx, self.viewport_rect);
        let clip_view = self.update_clip_handles(ctx, self.viewport_rect);
        let section_view = self.update_section_handle(ctx, self.viewport_rect);
        let group = self.gizmo_group();
        let overlay = if group.len() > 1 {
            crate::handles::group_center(&group).map(|center| (center, Vec::new()))
        } else {
            group
                .first()
                .copied()
                .or_else(|| {
                    self.scene
                        .selected()
                        .filter(|cloud| self.scene.shown(cloud))
                })
                .map(|cloud| (pivot_world(cloud), clip_edges(cloud)))
        };
        // A pending chain never outlives any of its clouds.
        let pending = self
            .measure
            .pending
            .iter()
            .map(|endpoint| endpoint.world(&self.scene))
            .collect::<Option<Vec<_>>>();
        if pending.is_none() {
            self.measure.cancel();
        }
        // Closing or rebuilding a cloud drops its measurements; so does the highlight.
        let highlighted = self.selected_measurement;
        if !self
            .scene
            .measurements
            .iter()
            .any(|measurement| Some(measurement.id) == highlighted)
        {
            self.selected_measurement = None;
        }
        let mut marks = self
            .scene
            .measurements
            .iter()
            .enumerate()
            .filter_map(|(index, measurement)| {
                let points = measurement.world_points(&self.scene)?;
                let selected = self.selected_measurement == Some(measurement.id);
                let (path, closed) = crate::measurements::mark_path(measurement.kind, &points);
                Some(crate::viewport::MeasureMark {
                    path,
                    closed,
                    label: crate::measurements::measure_label(
                        index + 1,
                        measurement.kind,
                        &points,
                        selected,
                    ),
                    selected,
                })
            })
            .collect::<Vec<_>>();
        // Unfinished vertices draw as one open, unlabelled mark.
        marks.extend(
            pending
                .filter(|p| !p.is_empty())
                .map(|path| crate::viewport::MeasureMark {
                    path,
                    closed: false,
                    label: String::new(),
                    selected: false,
                }),
        );
        let selection_edges = if matches!(self.tool, Tool::Navigate | Tool::Transform) {
            self.scene
                .selected_states()
                .into_iter()
                .filter(|cloud| self.scene.shown(cloud))
                .flat_map(|cloud| {
                    let bounds = self
                        .octrees
                        .get(&cloud.key)
                        .and_then(|octree| {
                            self.remaining_bounds.get(
                                &self.scene.edits,
                                cloud.persistent_cloud_id,
                                octree,
                            )
                        })
                        .unwrap_or_else(|| crate::scene::tight_bounds(&cloud.metadata));
                    crate::scene::selection_edges(cloud, bounds)
                })
                .collect()
        } else {
            Vec::new()
        };
        let plane_picks = if self.tool == Tool::Plane {
            self.edit_tool.picks.clone()
        } else {
            Vec::new()
        };
        let slab = match (&plane_picks[..], self.scene.selected()) {
            (&[a, b, c], Some(cloud)) => {
                // A kept-inside clip box bounds the slab; its world box is
                // close enough for a preview.
                let edges = clip_edges(cloud);
                let bounds = match cloud.view.clip {
                    Some(clip) if clip.keep_inside => Aabb::new(
                        edges
                            .iter()
                            .flatten()
                            .fold(glam::DVec3::INFINITY, |m, p| m.min(*p))
                            .to_array(),
                        edges
                            .iter()
                            .flatten()
                            .fold(glam::DVec3::NEG_INFINITY, |m, p| m.max(*p))
                            .to_array(),
                    ),
                    _ => crate::scene::transformed_bounds(cloud),
                };
                crate::scene::slab_outlines([a, b, c], self.edit_tool.tolerance, bounds)
            }
            _ => Vec::new(),
        };
        if let Some(engine) = self.engine.as_mut() {
            // The engine keeps its previous settings when these are rejected;
            // the sliders already clamp to the valid ranges.
            if let Err(error) = engine.set_edl(self.edl) {
                self.transient_error = Some(error);
            }
            if self.render_job.is_none() && self.path_run.is_none() {
                engine.set_adaptive_points(self.performance.adaptive_points);
                engine.set_background(crate::theme::viewport_clear());
            }
        }
        let render_view = self.ortho_render_view();
        let (cloud_views, selection_edges) = self
            .ortho_preview()
            .unwrap_or((cloud_views, selection_edges));
        let previewing = self.tool == Tool::Render && !self.render_busy();
        let preview_look = previewing.then(|| match &self.scrub {
            Some(state) => state.look.clone(),
            None => self.look.resolve(&self.auto_inputs()),
        });
        let scrub_time = self.timeline.time.map(f64::to_bits);
        let mut guides = match &self.snap_guides {
            Some((at, lines)) if at.elapsed() < Duration::from_secs(1) => {
                ctx.request_repaint_after(Duration::from_secs(1) - at.elapsed());
                lines.clone()
            }
            _ => {
                self.snap_guides = None;
                Vec::new()
            }
        };
        guides.extend(
            (self.plane_guides().into_iter())
                .chain(self.object_guides())
                .flat_map(|(.., lines)| lines),
        );
        let draw_contours = self.prepare_contours();
        self.fit_split();
        let splitting = self.splitting() && render_view.is_none();
        let split = self
            .align
            .as_mut()
            .filter(|_| splitting)
            .and_then(|session| {
                let cloud = crate::register_tool::cloud(&self.scene, session.moving)?.key;
                let marks = session.marks_of(&self.scene, crate::register_tool::Show::Moving);
                let camera = session.right.as_mut()?;
                Some(crate::viewport::Split {
                    cloud,
                    camera,
                    marks,
                })
            });
        let viewport_frame = crate::viewport::show(
            ctx,
            self.startup_error.as_deref(),
            &mut self.scene.camera,
            &cloud_views,
            overlay,
            &marks,
            self.engine
                .as_mut()
                .filter(|_| self.render_job.is_none() && self.path_run.is_none()),
            self.render_state.as_ref(),
            &mut self.viewport_texture,
            self.performance.moving_cap(),
            (self.tool == Tool::Lasso || register_lasso).then_some(&mut self.edit_tool.lasso),
            &slab,
            &guides,
            &selection_edges,
            &plane_picks,
            &pair_marks,
            gizmo.as_ref(),
            Some(&clip_view),
            preview_look
                .as_ref()
                .map(|look| (look, &mut self.preview, self.render_still.size, scrub_time)),
            section_view.as_ref(),
            render_view,
            if draw_contours {
                self.contours_dialog.drawn()
            } else {
                &[]
            },
            split,
        );
        self.advance_ortho(ctx);
        if let Some(error) = viewport_frame.preview_error.clone() {
            self.transient_error = Some(error);
        }
        self.viewport_rect = viewport_frame.rect;
        self.split_hover = viewport_frame.half;
        self.state_cards(ctx, viewport_frame.area);
        if viewport_frame.lasso_released {
            self.apply_lasso(viewport_frame.lasso_modifiers);
        }
        self.performance
            .record_frame(frame_begin, viewport_frame.interacting);
        self.record_health(frame_begin, viewport_frame.interacting);
        if viewport_frame.viewport != self.viewport
            || viewport_frame.interacting
            || ctx.input(|input| input.key_pressed(egui::Key::Escape))
        {
            self.inspector.invalidate();
        }
        // The cube paints over the viewport and takes clicks on its faces only.
        let cube_face = viewport_frame
            .rect
            .is_positive()
            .then_some(())
            .filter(|_| !splitting)
            .and_then(|()| {
                let click = viewport_frame
                    .clicked
                    .then(|| ctx.input(|input| input.pointer.interact_pos()))
                    .flatten();
                crate::view_cube::show(ctx, viewport_frame.rect, &self.scene.camera, click)
            });
        if let Some(view) = cube_face {
            view.apply(&mut self.scene);
        }
        // In Navigate a click on a shown plane outline selects that plane.
        let plane_hit =
            (self.tool == Tool::Navigate && viewport_frame.clicked && cube_face.is_none())
                .then_some(viewport_frame.pointer_pixel)
                .flatten()
                .and_then(|[x, y]| {
                    self.plane_at(
                        glam::DVec2::new(f64::from(x), f64::from(y)),
                        viewport_frame.viewport,
                    )
                });
        if let Some((run, index)) = plane_hit {
            self.results_selected = vec![results_panel::ResultRow::Plane(run, index)];
            if let Err(error) = self.select_plane(run, index) {
                self.transient_error = Some(error);
            }
        }
        if let (true, true, Some(pixel), Some(engine)) = (
            matches!(
                self.tool,
                Tool::Inspect
                    | Tool::Measure
                    | Tool::Plane
                    | Tool::Section
                    | Tool::Navigate
                    | Tool::Transform
            ) || register_picks
                || self.tool == Tool::Georeference
                || (self.tool == Tool::Clip && self.clip_edit.align.is_some()),
            viewport_frame.clicked && cube_face.is_none() && plane_hit.is_none(),
            viewport_frame.pointer_pixel,
            self.engine.as_mut(),
        ) {
            self.inspector.request(engine, pixel);
            self.edit_tool.pick_modifiers = click_modifiers(ctx);
        }
        if let Some(response) = &viewport_frame.response {
            // egui reports a secondary click only without a drag, so right-drag orbit never opens it.
            // A right click over the cube is not the viewport's: no menu, no pick.
            let over_cube = ctx
                .pointer_hover_pos()
                .is_some_and(|point| crate::view_cube::rect(viewport_frame.rect).contains(point));
            if response.secondary_clicked() && !over_cube {
                self.context_pixel = viewport_frame.pointer_pixel;
            }
            if !(over_cube && response.secondary_clicked()) {
                response.context_menu(|ui| self.viewport_menu(ui, ctx));
            }
        }
        if viewport_frame.rect.is_positive() {
            self.view_bar(ctx, viewport_frame.rect);
            self.show_control(ctx, viewport_frame.rect);
            self.selection_bar(ctx, viewport_frame.rect);
            if self.tool == Tool::Inspect {
                crate::viewport::show_inspect_card(
                    ctx,
                    viewport_frame.rect,
                    &self.inspector,
                    &self.scene.clouds,
                    &self.scene.classes,
                );
            }
        }
        // By the area, which is the viewport's but also exists headless.
        self.split_bar(ctx, viewport_frame.area);
        self.residual_legend(ctx, viewport_frame.area);
        self.field_legend(ctx, viewport_frame.area);
        self.viewport = viewport_frame.viewport;
        self.performance.edl_touched |= self.edl.enabled != edl_after_tier;
        let view = |camera: &Camera| {
            (
                camera.target,
                [camera.yaw, camera.pitch, camera.distance],
                [camera.vertical_fov, camera.ortho_height],
                camera.projection,
            )
        };
        if view(&camera_before) != view(&self.scene.camera)
            || self.edl != edl_before
            || look_before != (self.look.clone(), self.render_still.clone())
        {
            self.scene.mark_dirty();
            // Overlays change the camera after this frame's render.
            ctx.request_repaint();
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
                    self.scene.shown(cloud),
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
            || self.scene_save.is_some()
            || self.scene_load.is_some()
            || self.open_manager.has_pending_jobs()
            || stats.pending_loads != 0
            || stats.pending_uploads != 0
            || !self.awaiting_first_draw.is_empty()
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        if self.export.is_some()
            || self.register.as_ref().is_some_and(|s| s.running())
            || self.c2c_run.is_some()
            || self.flat_run.is_some()
            || self.planes_run.is_some()
            || self.thin_run.is_some()
            || self.features_run.is_some()
            || self.clutter_run.is_some()
            || self.ground_run.is_some()
            || self.vegetation_run.is_some()
        {
            // Events wake the UI; this catches a job thread that died silently.
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        // The status bar is drawn before the panels that act on it.
        if !completed_first_draw.is_empty() || self.status_text() != status {
            ctx.request_repaint();
        }
        if let Some(acceptance) = &mut self.acceptance {
            acceptance.end_frame(
                ctx,
                viewport_frame.viewport,
                viewport_frame.interacting,
                &completed_first_draw,
                stats,
                self.render_state.as_ref(),
            );
        }
        if let Some(log) = &mut self.dev_log {
            let fields = serde_json::json!({
                "render_ms": viewport_frame.render_ms,
                "interacting": viewport_frame.interacting,
                "tier": self.performance.tier(),
                "selection_budget": self.scene.limits.point_budget,
                "draw_cap": if viewport_frame.interacting {
                    self.performance.moving_cap()
                } else {
                    draw_cap
                },
                "drawn_points": stats.drawn_points,
                "selected_points": stats.visible_points,
                "cpu_bytes": stats.cpu_bytes,
                "gpu_bytes": stats.gpu_bytes,
                "retired_gpu_bytes": stats.retired_gpu_bytes,
                "pending_loads": stats.pending_loads,
                "pending_uploads": stats.pending_uploads,
                "viewport": viewport_frame.viewport,
            });
            if let Err(error) = log.frame(frame_begin, fields) {
                self.dev_log_failed(error);
            }
        }
        #[cfg(target_os = "macos")]
        self.sync_native_menus();
    }
}

/// The modifiers of this frame's last primary-button release, else the
/// current ones; kittest resets modifiers within the frame of a click.
pub(super) fn click_modifiers(ctx: &egui::Context) -> egui::Modifiers {
    ctx.input(|input| {
        input
            .events
            .iter()
            .rev()
            .find_map(|event| match event {
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                    ..
                } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or(input.modifiers)
    })
}

/// Path renders start at 16 samples per frame.
fn path_render_default() -> crate::looks::RenderSettingsDto {
    crate::looks::RenderSettingsDto {
        samples: 16,
        ..Default::default()
    }
}

fn limits_json(limits: RenderLimits) -> serde_json::Value {
    serde_json::json!({
        "point_budget": limits.point_budget,
        "cpu_bytes": limits.cpu_bytes,
        "gpu_bytes": limits.gpu_bytes,
    })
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

/// Compact point count: `999`, `512 k`, `30.7 M`.
fn format_points(count: u64) -> String {
    match count {
        0..=9_999 => count.to_string(),
        10_000..=999_999 => format!("{:.0} k", count as f64 / 1e3),
        _ => format!("{:.1} M", count as f64 / 1e6),
    }
}

/// A count with comma-separated thousands: `1,284,330`.
pub(crate) fn format_count(count: u64) -> String {
    let digits = count.to_string();
    let mut grouped = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// The selection's headline and, while its job runs, the refining line.
/// `refining` is (percent, shape count).
pub(crate) fn selection_text(
    count: u64,
    refining: Option<(u64, usize)>,
) -> (String, Option<String>) {
    let count = format_count(count);
    match refining {
        None => (format!("{count} selected"), None),
        Some((percent, shapes)) => (
            format!("≥ {count} selected"),
            Some(format!(
                "refining · {percent}% · {shapes} shape{}",
                if shapes == 1 { "" } else { "s" }
            )),
        ),
    }
}

/// Memory as `1.1 of 3.6 GB` (binary gigabytes).
fn format_gb(used: u64, cap: u64) -> String {
    let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
    format!("{:.1} of {:.1} GB", gb(used), gb(cap))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Capture {
    Wait,
    Request,
    GiveUp,
}

/// The `--screenshot` schedule: nothing before `at`, then a request every
/// second until a frame arrives, and give up 60 s after `at`.
pub(crate) fn capture_step(now: Instant, at: Instant, requested: Option<Instant>) -> Capture {
    if now < at {
        Capture::Wait
    } else if now >= at + Duration::from_secs(60) {
        Capture::GiveUp
    } else if requested.is_none_or(|last| now >= last + Duration::from_secs(1)) {
        Capture::Request
    } else {
        Capture::Wait
    }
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

fn nebula_core_bounds() -> Aabb {
    Aabb::new([-1.0; 3], [1.0; 3])
}

#[cfg(test)]
mod tests {
    #[test]
    fn capture_retries_then_gives_up() {
        use super::{capture_step, Capture};
        use std::time::{Duration, Instant};
        let t0 = Instant::now() + Duration::from_secs(10);
        let secs = Duration::from_secs_f64;
        assert_eq!(capture_step(t0 - secs(1.0), t0, None), Capture::Wait);
        assert_eq!(capture_step(t0, t0, None), Capture::Request);
        assert_eq!(capture_step(t0 + secs(0.5), t0, Some(t0)), Capture::Wait);
        assert_eq!(capture_step(t0 + secs(1.0), t0, Some(t0)), Capture::Request);
        assert_eq!(
            capture_step(t0 + secs(60.0), t0, Some(t0 + secs(59.5))),
            Capture::GiveUp
        );
    }

    #[test]
    fn memory_in_gb() {
        assert_eq!(
            super::format_gb(1_181_116_006, 3_865_470_566),
            "1.1 of 3.6 GB"
        );
    }

    use std::path::PathBuf;

    use eframe::egui;
    use nebula_core::format::layout::RecordLayout;
    use nebula_core::format::metadata::{Attribute, AttributeType};
    use nebula_render::ColorMode;

    use super::{
        format_count, format_points, loaded_scene_choice, op_for, request_for_path, selection_text,
        still_awaiting_first_draw, unsaved_step, Tool, UnsavedChoice, UnsavedStep,
    };
    use crate::open_jobs::OpenRequest;
    use crate::scene::color_availability;

    #[test]
    fn op_for_mode_and_modifiers() {
        use super::SelectMode;
        use eframe::egui::Modifiers;
        use nebula_core::edits::{LayerKind, PlaneGeometry, SelectOp};
        let kind = LayerKind::Plane(PlaneGeometry {
            point: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            tolerance: 0.01,
            bounds: None,
        });
        let add = || SelectOp::Add(kind.clone());
        let subtract = || SelectOp::Subtract(kind.clone());
        for (mode, expected) in [
            (SelectMode::Replace, (add(), true)),
            (SelectMode::Add, (add(), false)),
            (SelectMode::Subtract, (subtract(), false)),
        ] {
            assert_eq!(op_for(kind.clone(), Modifiers::NONE, mode), expected);
            assert_eq!(op_for(kind.clone(), Modifiers::SHIFT, mode), (add(), false));
            assert_eq!(
                op_for(kind.clone(), Modifiers::ALT, mode),
                (subtract(), false)
            );
        }
    }

    #[test]
    fn retuning_a_plane_stores_cloud_units_on_a_scaled_cloud() {
        use nebula_core::edits::{LayerKind, PlaneGeometry, SelectOp};
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.scene = crate::scene::tests::two_cloud_scene();
        let key = app.scene.clouds[1].key;
        app.scene.selected_clouds = vec![key];
        let mut transform = app.scene.clouds[1].view.transform;
        transform.scale = 2.0;
        app.scene.set_transform(key, transform).unwrap();
        let plane = PlaneGeometry {
            point: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            tolerance: 0.05,
            bounds: None,
        };
        app.scene
            .select(key, SelectOp::Add(LayerKind::Plane(plane)), true)
            .unwrap();
        app.edit_tool.tolerance = 0.2;
        app.retune_plane();
        let id = app.scene.selection.unwrap();
        let (_, spec) = app.scene.edits.spec(id).unwrap();
        let [SelectOp::Add(LayerKind::Plane(plane))] = &spec.ops[..] else {
            panic!("{:?}", spec.ops);
        };
        assert_eq!(plane.tolerance, 0.1);
    }

    #[test]
    fn measure_from_here_starts_fresh() {
        use crate::commands::Command;
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.set_tool(Tool::Measure);
        app.measure.pending = vec![test_endpoint(0)];
        app.viewport_action(&ctx, Command::Tool(Tool::Measure), Some([10, 10]));
        assert!(app.measure.pending.is_empty());
        assert_eq!(app.tool, Tool::Measure);
        // The menu's Clear selection drops the selection, not a pending endpoint.
        app.measure.pending = vec![test_endpoint(0)];
        app.viewport_action(&ctx, Command::ClearSelection, None);
        assert!(!app.measure.pending.is_empty());
    }

    fn test_endpoint(record_index: u32) -> crate::measurements::MeasurementEndpoint {
        crate::measurements::MeasurementEndpoint {
            persistent_cloud_id: 1,
            source_identity: crate::scene::SourceIdentity { files: Vec::new() },
            node_name: String::new(),
            record_index,
            local_position: glam::DVec3::ZERO,
            snap: None,
        }
    }

    fn chain_harness(
        kind: crate::measurements::MeasureKind,
        n: u32,
    ) -> egui_kittest::Harness<'static, super::NebulaApp> {
        use crate::commands::Command;
        use nebula_render::PointRef;
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.scene = crate::scene::tests::two_cloud_scene();
        app.run_command(&ctx, Command::MeasureMode(kind));
        app.measure.pending = (0..n)
            .map(|i| {
                let point = PointRef {
                    cloud: app.scene.clouds[0].key,
                    node_name: "r0".to_owned(),
                    record_index: i,
                    local_position: glam::DVec3::X * f64::from(i),
                };
                crate::measurements::endpoint(&app.scene, &point).unwrap()
            })
            .collect();
        harness
    }

    #[test]
    fn backspace_and_enter_edit_the_unfinished_measure() {
        use crate::measurements::MeasureKind;
        let mut harness = chain_harness(MeasureKind::Polyline, 3);
        harness.key_press(egui::Key::Backspace);
        harness.run();
        assert_eq!(harness.state().measure.pending.len(), 2);
        harness.key_press(egui::Key::Enter);
        harness.run();
        let app = harness.state();
        assert!(app.measure.pending.is_empty());
        assert_eq!(app.scene.measurements.len(), 1);
        assert_eq!(app.scene.measurements[0].kind, MeasureKind::Polyline);
        assert_eq!(app.scene.measurements[0].points.len(), 2);

        // With nothing pending Backspace deletes the point selection.
        let key = harness.state().scene.clouds[0].key;
        let app = harness.state_mut();
        app.scene
            .select(key, nebula_core::edits::SelectOp::Invert, false)
            .unwrap();
        assert!(app.scene.selection.is_some());
        harness.key_press(egui::Key::Backspace);
        harness.run();
        assert!(harness.state().scene.selection.is_none());
    }

    #[test]
    fn escape_drops_the_whole_chain() {
        use crate::commands::Command;
        let mut harness = chain_harness(crate::measurements::MeasureKind::Polyline, 3);
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        app.run_command(&ctx, Command::ClearSelection);
        assert!(app.measure.pending.is_empty());
        assert!(app.scene.measurements.is_empty());
    }

    #[test]
    fn click_select_follows_picks() {
        use nebula_render::{CloudKey, PickHit, PointRef};
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.scene = crate::scene::tests::two_cloud_scene();
        let hit = |id| {
            Some(PickHit {
                point: PointRef {
                    cloud: CloudKey { id, generation: 0 },
                    node_name: "r0".to_owned(),
                    record_index: 0,
                    local_position: glam::DVec3::ZERO,
                },
                rgb: None,
                intensity: None,
                normal: None,
                extras: Vec::new(),
            })
        };
        let key = |id| CloudKey { id, generation: 0 };
        let shift = egui::Modifiers::SHIFT;
        let ctrl = egui::Modifiers::COMMAND;
        app.click_select(hit(2), egui::Modifiers::NONE);
        assert_eq!(app.scene.selected_clouds, [key(2)]);
        app.click_select(hit(1), shift);
        assert_eq!(app.scene.selected_clouds, [key(2), key(1)]);
        app.click_select(hit(1), ctrl);
        assert_eq!(app.scene.selected_clouds, [key(2)]);
        app.click_select(None, shift);
        assert_eq!(app.scene.selected_clouds, [key(2)]);
        app.click_select(None, egui::Modifiers::NONE);
        assert!(app.scene.selected_clouds.is_empty());
    }

    #[test]
    fn tool_hints_are_short_and_unprefixed() {
        use super::SelectMode;
        use crate::commands::Command;
        let mut harness = app_harness();
        let app = harness.state_mut();
        for tool in [
            Tool::Navigate,
            Tool::Transform,
            Tool::Clip,
            Tool::Section,
            Tool::Inspect,
            Tool::Measure,
            Tool::Lasso,
            Tool::Plane,
            Tool::AlignPairs,
            Tool::Register,
            Tool::Georeference,
        ] {
            app.set_tool(tool);
            let label = Command::Tool(tool).label();
            for picks in 0..=3 {
                app.edit_tool.picks = vec![glam::DVec3::ZERO; picks];
                for missed in [false, true] {
                    app.measure_missed = missed;
                    for mode in [SelectMode::Replace, SelectMode::Add, SelectMode::Subtract] {
                        app.edit_tool.select_mode = mode;
                        let hint = app.tool_hint();
                        assert!(hint.chars().count() <= 70, "{hint}");
                        assert!(!hint.starts_with(&*label), "{hint}");
                    }
                }
            }
        }
        app.set_tool(Tool::Navigate);
        assert_eq!(
            app.tool_hint(),
            "Click selects · drag orbits · Shift or middle drag pans · wheel zooms"
        );
        use crate::handles::TransformMode;
        app.set_tool(Tool::Transform);
        assert_eq!(app.tool_hint(), "Select a cloud first to transform it");
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.selected_clouds = vec![app.scene.clouds[0].key];
        for (mode, hint) in [
            (
                TransformMode::Move,
                "Drag an arrow to move · Ctrl snaps to 0.1 · Esc cancels",
            ),
            (
                TransformMode::Rotate,
                "Drag a ring to rotate · Ctrl snaps to 5° · Esc cancels",
            ),
        ] {
            app.handles.mode = mode;
            assert_eq!(app.tool_hint(), hint);
            assert!(hint.chars().count() <= 70);
        }
        app.scene.selected_clouds.clear();
        assert_eq!(app.tool_hint(), "Select a cloud first to transform it");
        // Register's hint follows the session's step.
        app.scene = crate::scene::tests::two_cloud_scene();
        app.register =
            crate::register_tool::Session::new(&app.scene, crate::register_tool::Kind::Fine);
        let label = Command::Tool(Tool::Register).label();
        for step in crate::register_tool::Step::ALL {
            app.register.as_mut().unwrap().step = step;
            let hint = app.tool_hint();
            assert!(hint.chars().count() <= 70, "{hint}");
            assert!(!hint.starts_with(&*label), "{hint}");
        }
    }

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
    fn edits_after_approving_an_open_are_asked_about_again() {
        // Unchanged since the user approved: no second question.
        assert_eq!(
            loaded_scene_choice(Some(4), 4),
            Some(UnsavedChoice::Discard)
        );
        // Edited while the picker or load ran: ask again.
        assert_eq!(loaded_scene_choice(Some(4), 5), None);
        assert_eq!(loaded_scene_choice(None, 4), None);
    }

    #[test]
    fn unsaved_changes_decide_before_close_or_open() {
        use UnsavedChoice::{Cancel, Discard, Save};
        // Clean scenes proceed; dirty ones ask first.
        assert_eq!(unsaved_step(false, None), UnsavedStep::Proceed);
        assert_eq!(unsaved_step(true, None), UnsavedStep::Ask);
        // Save waits for the save; Discard proceeds; Cancel stays put.
        assert_eq!(unsaved_step(true, Some(Save)), UnsavedStep::Save);
        assert_eq!(unsaved_step(true, Some(Discard)), UnsavedStep::Proceed);
        assert_eq!(unsaved_step(true, Some(Cancel)), UnsavedStep::Stay);
        assert_eq!(unsaved_step(false, Some(Cancel)), UnsavedStep::Stay);
        // A save that finished before the answer has nothing left to save.
        assert_eq!(unsaved_step(false, Some(Save)), UnsavedStep::Proceed);
    }

    #[test]
    fn point_counts_are_compact() {
        assert_eq!(format_points(999), "999");
        assert_eq!(format_points(512_000), "512 k");
        assert_eq!(format_points(30_700_000), "30.7 M");
    }

    #[test]
    fn format_count_groups_thousands() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1_000), "1,000");
        assert_eq!(format_count(1_284_330), "1,284,330");
    }

    #[test]
    fn selection_text_formats() {
        let text = selection_text;
        assert_eq!(
            text(1_284_330, Some((74, 2))),
            (
                "≥ 1,284,330 selected".to_owned(),
                Some("refining · 74% · 2 shapes".to_owned())
            )
        );
        assert_eq!(
            text(5, Some((0, 1))),
            (
                "≥ 5 selected".to_owned(),
                Some("refining · 0% · 1 shape".to_owned())
            )
        );
        assert_eq!(
            text(1_284_330, None),
            ("1,284,330 selected".to_owned(), None)
        );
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
    fn color_availability_needs_classification_attribute() {
        let with = |name: &str, attr_type| {
            let mut attributes = RecordLayout::standard_attributes(false, false, false, &[]);
            attributes.push(Attribute::new(name, attr_type, 1));
            color_availability(&attributes).classification
        };
        assert!(!color_availability(&[]).classification);
        assert!(with("classification", AttributeType::Uint8));
        // The decoder ignores other casings and types, so the picker must too.
        assert!(!with("Classification", AttributeType::Uint8));
        assert!(!with("classification", AttributeType::Float));
    }

    pub(super) fn app_harness() -> egui_kittest::Harness<'static, super::NebulaApp> {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1440.0, 900.0))
            .with_theme(egui::Theme::Light)
            .build_eframe(|cc| super::NebulaApp::new(cc));
        harness.run();
        harness
    }

    /// The harness has no wgpu state, so it starts with a startup error; clear it.
    fn error_harness() -> egui_kittest::Harness<'static, super::NebulaApp> {
        let mut harness = app_harness();
        harness.state_mut().startup_error = None;
        harness
    }

    #[test]
    fn errors_leave_the_status_line() {
        let mut harness = error_harness();
        let app = harness.state_mut();
        app.transient_error = Some("Disk full".into());
        assert!(!app.status_text().contains("Disk full"));
        assert_eq!(app.current_error().as_deref(), Some("Disk full"));
    }

    #[test]
    fn startup_error_hides_the_welcome_card() {
        use egui_kittest::kittest::Queryable;
        let mut harness = app_harness();
        assert!(harness.state().startup_error.is_some());
        assert!(harness.query_by_label("Drop scans here").is_none());
        harness.state_mut().startup_error = None;
        harness.run();
        assert!(harness.query_by_label("Drop scans here").is_some());
    }

    #[test]
    fn error_toast_offers_destination() {
        use crate::open_jobs::{OpenError, OpenErrorKind};
        use egui_kittest::kittest::Queryable;
        let mut harness = error_harness();
        let app = harness.state_mut();
        app.last_open_error = Some(OpenError {
            cloud: None,
            kind: OpenErrorKind::MemoryAdmission,
            message: "Not enough conversion memory".into(),
            retryable: true,
        });
        app.failed_destination = Some((
            1,
            OpenRequest::Source {
                input: "a.las".into(),
                output: None,
            },
        ));
        harness.run();
        harness.get_by_label("Choose destination…");
        harness.get_by_label("Conversion settings…");
        harness.get_by_label("Dismiss").click();
        harness.run();
        assert!(harness.state().current_error().is_none());
        assert!(harness.state().failed_destination.is_none());
    }

    #[test]
    fn another_cloud_ready_keeps_a_failed_destination() {
        use crate::open_jobs::{OpenError, OpenErrorKind};
        use egui_kittest::kittest::Queryable;
        let mut harness = error_harness();
        let app = harness.state_mut();
        app.last_open_error = Some(OpenError {
            cloud: None,
            kind: OpenErrorKind::DestinationDenied,
            message: "Can’t write the cache".into(),
            retryable: true,
        });
        app.failed_destination = Some((
            1,
            OpenRequest::Source {
                input: "a.las".into(),
                output: None,
            },
        ));
        // What the Ready event of another job does.
        app.forget_error_after_ready();
        harness.run();
        harness.get_by_label("Choose destination…");
        // Without a failed destination the error is stale and goes.
        let app = harness.state_mut();
        app.failed_destination = None;
        app.forget_error_after_ready();
        assert!(app.last_open_error.is_none());
    }

    #[test]
    fn memory_error_toast_opens_conversion_settings() {
        use crate::open_jobs::{OpenError, OpenErrorKind};
        use egui_kittest::kittest::Queryable;
        let mut harness = error_harness();
        harness.state_mut().last_open_error = Some(OpenError {
            cloud: None,
            kind: OpenErrorKind::MemoryAdmission,
            message: "Not enough conversion memory".into(),
            retryable: true,
        });
        harness.run();
        harness.get_by_label("Conversion settings…").click();
        harness.run();
        assert!(harness.state().open_dialog.is_some());
    }

    #[test]
    fn missing_source_banner_offers_relink() {
        use crate::scene::SourceIdentity;
        use crate::scene_file::{CloudDto, ColorDto, TransformDto};
        use egui_kittest::kittest::Queryable;
        let mut harness = error_harness();
        harness.state_mut().unresolved_clouds.push(CloudDto {
            id: 7,
            name: "north".into(),
            original_input: "C:/data/north.las".into(),
            output_path: "C:/data/north.octree".into(),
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
        harness.get_by_label("north was moved or renamed");
        harness.get_by_label("Relink…");
        harness.get_by_label("Remove from scene").click();
        harness.run();
        harness.get_by_label("Remove").click();
        harness.run();
        assert!(harness.state().unresolved_clouds.is_empty());
    }

    #[test]
    fn disabled_commands_do_not_run() {
        use crate::commands::Command;
        let mut harness = app_harness();
        let ctx = harness.ctx.clone();
        let app = harness.state_mut();
        assert_eq!(
            app.command_state(Command::DeleteSelection),
            Err("Select points first")
        );
        let before = app.scene.history.undo_len();
        app.run_command(&ctx, Command::DeleteSelection);
        assert_eq!(app.scene.history.undo_len(), before);
        // Panics on `expect("checked")` if the guard is missing.
        for command in [Command::ResetTransform, Command::ResetClip] {
            assert!(app.command_state(command).is_err());
            app.run_command(&ctx, command);
        }
        assert_eq!(app.scene.history.undo_len(), before);
    }

    #[test]
    fn several_clouds_disable_single_cloud_commands() {
        use crate::commands::Command;
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.selected_clouds = app.scene.clouds.iter().map(|c| c.key).collect();
        for command in [
            Command::ResetTransform,
            Command::ColorBy(ColorMode::Elevation),
            Command::Filter(0),
            Command::SelectAll,
            Command::InvertSelection,
            Command::ResetClip,
        ] {
            assert_eq!(app.command_state(command), Err("Select one cloud first"));
        }
        assert_eq!(app.command_state(Command::FitSelected), Ok(()));
    }

    #[test]
    fn scene_commands_wait_for_busy_scene() {
        use crate::commands::Command;
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.scene_save = Some(super::SceneSave {
            job: crate::open_jobs::FileJob::spawn(|| {}, || Ok(Vec::new())).unwrap(),
            path: PathBuf::new(),
            revision: 0,
            epoch: 0,
            ground: None,
            started: std::time::Instant::now(),
        });
        for command in [
            Command::SaveScene,
            Command::OpenScene,
            Command::OpenCloud,
            Command::Quit,
        ] {
            assert_eq!(
                app.command_state(command),
                Err("Wait for the scene save or open to finish")
            );
        }
    }

    #[test]
    fn letter_shortcuts_skip_focused_text() {
        use egui_kittest::kittest::Queryable;
        let mut harness = app_harness();
        harness.state_mut().open_class_form(false);
        harness.run();
        harness
            .get_by_role(egui::accesskit::Role::TextInput)
            .focus();
        harness.run();
        harness.key_press(egui::Key::L);
        harness.run();
        assert_eq!(harness.state().tool, super::Tool::Navigate);
    }

    /// Scene name only: a cloud row needs a cloud, and tests load no data.
    #[test]
    #[ignore]
    fn long_names() {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1440.0, 900.0))
            .with_theme(egui::Theme::Light)
            .build_eframe(|cc| super::NebulaApp::new(cc));
        harness.state_mut().clear_startup_error();
        harness.run();
        let name = "n".repeat(60);
        harness.state_mut().scene_path =
            Some(std::path::PathBuf::from(format!("{name}.nebula-scene")));
        harness.run();
        harness.snapshot("long_names");
    }

    #[test]
    fn long_scene_name_truncates() {
        use egui_kittest::kittest::Queryable;
        let mut harness = app_harness();
        let name = "n".repeat(60);
        harness.state_mut().scene_path =
            Some(std::path::PathBuf::from(format!("{name}.nebula-scene")));
        harness.run();
        let rect = harness.get_by_label_contains("nnnn").rect();
        assert!(rect.width() <= 360.0, "title is {} wide", rect.width());
        assert!(rect.width() > 100.0);
        // The painted text, not the allocated box, must be cut with an ellipsis.
        let painted: Vec<String> = harness
            .output()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Text(text) => Some(
                    text.galley
                        .rows
                        .iter()
                        .map(|row| row.text())
                        .collect::<String>(),
                ),
                _ => None,
            })
            .filter(|text| text.starts_with("nnnn"))
            .collect();
        assert_eq!(painted.len(), 1);
        assert!(
            painted[0].ends_with('…') && painted[0].len() < 60,
            "{}",
            painted[0]
        );
    }
}
