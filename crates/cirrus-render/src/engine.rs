use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use cirrus_core::Octree;

use crate::gpu::{FrameUploadBudget, FrameView, GpuState, POINT_BYTES};
use crate::picking::{PickId, PickSnapshot};
use crate::quality::renderer::QualityState;
use crate::quality::{Look, LookMode, RenderedImage};
use crate::streaming::{
    decrement_pending, next_revision, ClassOverlay, Control, DecodedNode, ScalarOverlay,
    ScalarSlot, ViewUpdate, WorkerMessage, WorkerSystem,
};
use crate::{
    Camera, ClassStyle, CloudKey, CloudView, DrawNode, EdlSettings, NodeKey, PickHit, RenderLimits,
};

const EVENT_CAPACITY: usize = 64;
const METADATA_PER_POLL: usize = 16;

/// World-space min and max corners.
type WorldBox = ([f64; 3], [f64; 3]);

#[derive(Clone, Debug)]
pub enum RenderEvent {
    Detached(CloudKey),
    Error { cloud: CloudKey, message: String },
    Pick { request: u64, hit: Option<PickHit> },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RenderStats {
    pub visible_points: u64,
    pub cpu_bytes: u64,
    pub gpu_bytes: u64,
    pub pending_loads: u32,
    pub pending_uploads: u32,
    pub retired_gpu_bytes: u64,
    pub viewport_bytes: u64,
    /// Points drawn by the last frame, after the draw cap.
    pub drawn_points: u64,
    /// World box of the selected nodes.
    pub visible_bounds: Option<([f64; 3], [f64; 3])>,
    /// Smallest world point spacing of the selected nodes; 0 without any.
    pub finest_spacing: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionStatus {
    Loading,
    Complete,
    BudgetLimited,
}

pub struct ViewerEngine {
    limits: RenderLimits,
    workers: WorkerSystem,
    view_revision: AtomicU64,
    current_generations: HashMap<u64, u64>,
    visible_clouds: HashSet<CloudKey>,
    resident_nodes: HashSet<NodeKey>,
    minimum_output_revisions: HashMap<CloudKey, u64>,
    last_view: Option<(Camera, [u32; 2], Vec<CloudView>)>,
    last_draws: Vec<DrawNode>,
    /// On-screen spacing, in pixels, at which the selection stops refining.
    refine_floor: f64,
    /// Most points drawn per frame; selection and residency ignore it.
    draw_cap: u64,
    /// Selection sees the viewport times this (1..=4).
    detail: u32,
    /// Size splats from node spacing instead of the fixed point size.
    adaptive_points: bool,
    /// Attached octrees, for node levels and parents in adaptive sizing.
    octrees: HashMap<CloudKey, Arc<Octree>>,
    /// Adaptive spacing of `last_draws`, reused by picking.
    last_spacing: HashMap<NodeKey, f32>,
    /// Start of the previous `prepare_frame`, to scale uploads to slow frames.
    last_prepare: Option<Instant>,
    /// Picks whose records are being reread by a worker, oldest first.
    resolving: VecDeque<(u64, CloudKey)>,
    decoded: HashMap<NodeKey, Arc<DecodedNode>>,
    completed: VecDeque<NodeKey>,
    events: VecDeque<RenderEvent>,
    reported_errors: HashSet<(CloudKey, String)>,
    gpu: Option<GpuState>,
    gpu_init_error: Option<String>,
    /// Still-job targets, between a job's first sample and `release_quality`.
    quality: Option<QualityState>,
}

impl ViewerEngine {
    pub fn new(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        limits: RenderLimits,
    ) -> Self {
        let mut engine = Self::streaming(limits);
        match GpuState::new(device, format, limits) {
            Ok(gpu) => engine.gpu = Some(gpu),
            Err(error) => engine.gpu_init_error = Some(error),
        }
        engine
    }

    pub fn streaming(limits: RenderLimits) -> Self {
        Self {
            workers: WorkerSystem::start(limits.cpu_bytes),
            limits,
            view_revision: AtomicU64::new(0),
            current_generations: HashMap::new(),
            visible_clouds: HashSet::new(),
            resident_nodes: HashSet::new(),
            minimum_output_revisions: HashMap::new(),
            last_view: None,
            last_draws: Vec::new(),
            refine_floor: 0.0,
            draw_cap: u64::MAX,
            detail: 1,
            adaptive_points: false,
            octrees: HashMap::new(),
            last_spacing: HashMap::new(),
            last_prepare: None,
            resolving: VecDeque::new(),
            decoded: HashMap::new(),
            completed: VecDeque::new(),
            events: VecDeque::new(),
            reported_errors: HashSet::new(),
            gpu: None,
            gpu_init_error: None,
            quality: None,
        }
    }

    pub fn set_wake_callback(&self, callback: impl Fn() + Send + Sync + 'static) {
        self.workers.set_wake_callback(Arc::new(callback));
    }

    pub fn attach(&mut self, key: CloudKey, octree: Arc<Octree>) {
        let gpu_residents = if let Some(gpu) = &mut self.gpu {
            gpu.remove_cloud_id(key.id);
            Some(gpu.resident_keys())
        } else {
            None
        };
        if let Some(residents) = gpu_residents {
            self.set_resident_nodes(residents);
        }
        self.current_generations.insert(key.id, key.generation);
        self.decoded.retain(|node, _| node.cloud.id != key.id);
        self.completed.retain(|node| node.cloud.id != key.id);
        self.reported_errors.retain(|(cloud, _)| cloud.id != key.id);
        self.minimum_output_revisions
            .retain(|cloud, _| cloud.id != key.id);
        if let Some(message) = self.gpu_init_error.clone() {
            self.reported_errors.insert((key, message.clone()));
            self.push_event(RenderEvent::Error {
                cloud: key,
                message,
            });
        }
        self.abandon_picks(|cloud| cloud.id == key.id);
        self.octrees.retain(|cloud, _| cloud.id != key.id);
        self.octrees.insert(key, Arc::clone(&octree));
        let _ = self.workers.control.send(Control::Attach { key, octree });
        let _ = self.publish_view();
    }

    pub fn detach(&mut self, key: CloudKey) {
        if let Some(gpu) = &mut self.gpu {
            gpu.remove_cloud(key);
        }
        if self.current_generations.get(&key.id) == Some(&key.generation) {
            self.current_generations.remove(&key.id);
        }
        self.decoded.retain(|node, _| node.cloud != key);
        self.completed.retain(|node| node.cloud != key);
        self.visible_clouds.remove(&key);
        self.minimum_output_revisions.remove(&key);
        let resident_count = self.resident_nodes.len();
        self.resident_nodes.retain(|node| node.cloud != key);
        if self.resident_nodes.len() != resident_count {
            *self
                .workers
                .latest_residents
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()) = self.resident_nodes.clone();
            self.workers
                .resident_revision
                .fetch_add(1, Ordering::AcqRel);
        }
        self.reported_errors.retain(|(cloud, _)| *cloud != key);
        self.octrees.remove(&key);
        self.set_class_overlay(key, None);
        self.workers
            .overlays
            .scalar
            .write()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&key);
        self.abandon_picks(|cloud| cloud == key);
        let _ = self.workers.control.send(Control::Detach(key));
        let _ = self.publish_view();
    }

    pub fn set_view(&mut self, camera: Camera, viewport: [u32; 2], clouds: Vec<CloudView>) {
        self.visible_clouds = clouds
            .iter()
            .filter(|cloud| cloud.visible)
            .map(|cloud| cloud.key)
            .collect();
        if self.last_view.as_ref().is_some_and(
            |(current_camera, current_viewport, current_clouds)| {
                *current_viewport == viewport
                    && same_camera(current_camera, &camera)
                    && same_clouds(current_clouds, &clouds)
            },
        ) {
            return;
        }
        self.last_view = Some((camera, viewport, clouds));
        let _ = self.publish_view();
    }

    /// Draws at most `points` from the next frame on, coarsest nodes first.
    /// Selection, loading and residency are unchanged, so moving the cap
    /// never evicts or reloads nodes.
    pub fn set_draw_cap(&mut self, points: u64) {
        self.draw_cap = points;
    }

    /// Selects for `k` times the viewport on both sides (clamped to 1..=4);
    /// GPU targets keep the real viewport size.
    pub fn set_detail(&mut self, k: u32) {
        let k = k.clamp(1, 4);
        if self.detail != k {
            self.detail = k;
            let _ = self.publish_view();
        }
    }

    /// Whether the published selection answers the current view and is fully
    /// resident, or cannot be for lack of GPU memory.
    pub fn selection_status(&self) -> SelectionStatus {
        let output = self
            .workers
            .selection
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if output.revision != self.view_revision.load(Ordering::Acquire) {
            return SelectionStatus::Loading;
        }
        let wanted = output.wanted.iter().filter(|node| {
            self.current_generations.get(&node.key.cloud.id) == Some(&node.key.cloud.generation)
        });
        let mut bytes = 0_u64;
        let mut complete = true;
        for node in wanted {
            bytes += u64::from(node.count) * POINT_BYTES;
            complete &= match &self.gpu {
                Some(gpu) => gpu
                    .resident_count(node.key)
                    .is_some_and(|c| c >= node.count),
                None => self.resident_nodes.contains(&node.key),
            };
        }
        if complete {
            SelectionStatus::Complete
        } else if bytes > self.limits.gpu_bytes
            && self.workers.pending_loads.load(Ordering::Acquire) == 0
        {
            SelectionStatus::BudgetLimited
        } else {
            SelectionStatus::Loading
        }
    }

    /// Sizes each splat to cover its node's point spacing on screen (at least
    /// the cloud's point size), so coarse data draws large and refines as
    /// finer levels load.
    pub fn set_adaptive_points(&mut self, enabled: bool) {
        self.adaptive_points = enabled;
    }

    /// Sets the viewport clear colour (linear RGB) from the next frame on.
    pub fn set_background(&mut self, linear_rgb: [f64; 3]) {
        if let Some(gpu) = &mut self.gpu {
            gpu.set_background(linear_rgb);
        }
    }

    /// Clears the colour target with alpha 0 instead of 1 from the next
    /// frame on; points still write alpha 1, EDL keeps the alpha.
    pub fn set_transparent_background(&mut self, transparent: bool) {
        if let Some(gpu) = &mut self.gpu {
            gpu.set_clear_alpha(if transparent { 0.0 } else { 1.0 });
        }
    }

    /// Changes how many points the streamer selects and keeps resident.
    pub fn set_point_budget(&mut self, points: u64) {
        if self.limits.point_budget != points {
            self.limits.point_budget = points;
            let _ = self.publish_view();
        }
    }

    /// Children of a node whose on-screen spacing is at most `pixels` are
    /// not selected. 0 (the default) refines until the budget runs out.
    pub fn set_refine_floor(&mut self, pixels: f64) {
        if self.refine_floor != pixels {
            self.refine_floor = pixels;
            let _ = self.publish_view();
        }
    }

    /// `Some(truncated)` once the selection for the current view has nothing
    /// left to visit; `truncated` when the point budget cut it. `None` while
    /// it is still running.
    pub fn selection_done(&self) -> Option<bool> {
        let output = self
            .workers
            .selection
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        (output.done && output.revision == self.view_revision.load(Ordering::Acquire))
            .then_some(output.truncated)
    }

    /// After `prepare_frame`: `Some(truncated)` when the last frame drew
    /// every node the selection for the current view wants, in full, the
    /// selection is done and nothing is loading or uploading; `truncated`
    /// when the point budget cut the selection. `None` otherwise.
    pub fn detail_settled(&self) -> Option<bool> {
        let truncated = self.selection_done()?;
        let stats = self.stats();
        if stats.pending_loads > 0 || stats.pending_uploads > 0 {
            return None;
        }
        let wanted = self.wanted_counts();
        (wanted.len() == self.last_draws.len()
            && self
                .last_draws
                .iter()
                .all(|node| wanted.get(&node.key) == Some(&node.count)))
        .then_some(truncated)
    }

    /// Sets viewport-wide eye-dome lighting from the next frame on. Invalid
    /// settings are rejected and the previous ones stay in effect. Picking
    /// never uses EDL.
    pub fn set_edl(&mut self, settings: EdlSettings) -> Result<(), String> {
        settings.validate()?;
        if let Some(gpu) = &mut self.gpu {
            gpu.set_edl(settings);
        }
        Ok(())
    }

    /// Sets the palette, one style per class index, from the next frame on.
    /// Indices past the slice (and past 255 when it is shorter) draw grey.
    /// Only the palette buffer changes; resident points are not touched.
    pub fn set_class_styles(&mut self, styles: &[ClassStyle]) {
        if let Some(gpu) = &mut self.gpu {
            gpu.set_class_styles(styles);
        }
    }

    /// Sets the class index source for `cloud`'s nodes read from now on;
    /// `None` returns to the source classification. Nodes already loaded keep
    /// their classes until `reload_nodes`.
    pub fn set_class_overlay(&mut self, cloud: CloudKey, overlay: Option<ClassOverlay>) {
        let mut overlays = self
            .workers
            .overlays
            .class
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        match overlay {
            Some(overlay) => overlays.insert(cloud, overlay),
            None => overlays.remove(&cloud),
        };
    }

    /// Sets the per-point display value of `cloud`'s nodes read from now on,
    /// drawn by `ColorMode::Scalar`; `None` removes it. Nodes still decoded in
    /// memory, resident or not, and nodes still being read are read again;
    /// resident nodes whose decoded copy is already released keep their values
    /// until `reload_nodes`.
    /// `ColorMode::Scalar` needs an overlay installed on that cloud, else the
    /// intensity slot holds the raw intensity.
    pub fn set_scalar_overlay(&mut self, cloud: CloudKey, overlay: Option<ScalarOverlay>) {
        let mut slots = self
            .workers
            .overlays
            .scalar
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        let stamp = slots.get(&cloud).map_or(1, |slot| slot.stamp + 1);
        slots.insert(cloud, ScalarSlot { stamp, overlay });
        drop(slots);
        // Reads in flight carry the old stamp, which `poll` rejects.
        let stale = self
            .decoded
            .keys()
            .filter(|key| key.cloud == cloud)
            .copied()
            .collect::<HashSet<_>>();
        for key in &stale {
            self.drop_decoded(*key, true);
        }
        if let Some(gpu) = &mut self.gpu {
            gpu.remove_nodes(&stale);
        }
    }

    /// The stamp of `cloud`'s scalar overlay; 0 before one was ever set.
    fn scalar_stamp(&self, cloud: CloudKey) -> u64 {
        self.workers
            .overlays
            .scalar
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&cloud)
            .map_or(0, |slot| slot.stamp)
    }

    /// Names of `cloud`'s nodes on the GPU, so an edit job can do them first.
    pub fn loaded_nodes(&self, cloud: CloudKey) -> Vec<String> {
        let Some(octree) = self.octrees.get(&cloud) else {
            return Vec::new();
        };
        self.resident_nodes
            .iter()
            .filter(|key| key.cloud == cloud)
            .map(|key| octree.node_name(key.node))
            .collect()
    }

    /// Drops the decoded and resident copies of `cloud`'s nodes named in
    /// `names`, so they are read again through the current class overlay.
    // ponytail: the nodes (and their drawn descendants) blank until the
    // reread lands; keep the old buffer drawing until then if that shows.
    // A read already in flight keeps the overlay it started with.
    pub fn reload_nodes(&mut self, cloud: CloudKey, names: &[String]) {
        let Some(octree) = self.octrees.get(&cloud) else {
            return;
        };
        let names = names.iter().map(String::as_str).collect::<HashSet<_>>();
        let keys = self
            .resident_nodes
            .iter()
            .chain(self.decoded.keys())
            .filter(|key| key.cloud == cloud && names.contains(octree.node_name(key.node).as_str()))
            .copied()
            .collect::<HashSet<_>>();
        if keys.is_empty() {
            return;
        }
        for key in &keys {
            self.release_decoded(*key);
        }
        if let Some(gpu) = &mut self.gpu {
            gpu.remove_nodes(&keys);
        }
        let residents = self
            .resident_nodes
            .difference(&keys)
            .copied()
            .collect::<Vec<_>>();
        self.set_resident_nodes(residents);
    }

    /// Picks the point drawn at physical `pixel` of the last rendered frame.
    /// Exactly one `RenderEvent::Pick` answers each request: a miss, a stale
    /// view, a closed cloud or a replaced click report `hit: None`.
    pub fn request_pick(&mut self, request: u64, pixel: [u32; 2]) {
        if let (Some((camera, viewport, clouds)), Some(gpu)) = (&self.last_view, &mut self.gpu) {
            if pixel[0] < viewport[0] && pixel[1] < viewport[1] {
                gpu.queue_pick(
                    request,
                    pixel,
                    FrameView {
                        camera,
                        viewport: *viewport,
                        clouds,
                        draws: &self.last_draws,
                        revision: 0,
                        spacing: &self.last_spacing,
                    },
                );
                return;
            }
        }
        self.push_event(RenderEvent::Pick { request, hit: None });
    }

    fn finish_readback(&mut self, snapshot: PickSnapshot, id: Option<PickId>) {
        let view_unchanged = self
            .last_view
            .as_ref()
            .is_some_and(|(camera, viewport, clouds)| {
                *viewport == snapshot.viewport
                    && same_camera(camera, &snapshot.camera)
                    && same_clouds(clouds, &snapshot.clouds)
            });
        let target = id
            .filter(|_| view_unchanged)
            .and_then(|id| Some((*snapshot.slots.get(id.draw_slot as usize)?, id.record_index)))
            .filter(|(key, _)| {
                self.current_generations.get(&key.cloud.id) == Some(&key.cloud.generation)
            });
        let request = snapshot.request;
        let Some((key, record_index)) = target else {
            self.push_event(RenderEvent::Pick { request, hit: None });
            return;
        };
        if self.resolving.len() == 2 {
            let (abandoned, _) = self.resolving.pop_front().unwrap();
            self.push_event(RenderEvent::Pick {
                request: abandoned,
                hit: None,
            });
        }
        self.resolving.push_back((request, key.cloud));
        let _ = self.workers.control.send(Control::Pick {
            request,
            key,
            record_index,
        });
    }

    fn abandon_picks(&mut self, closed: impl Fn(CloudKey) -> bool) {
        while let Some(index) = self.resolving.iter().position(|(_, cloud)| closed(*cloud)) {
            let (request, _) = self.resolving.remove(index).unwrap();
            self.push_event(RenderEvent::Pick { request, hit: None });
        }
    }

    pub fn set_resident_nodes(&mut self, nodes: Vec<NodeKey>) {
        let next = nodes.into_iter().collect::<HashSet<_>>();
        if self.resident_nodes != next {
            let removed = self
                .resident_nodes
                .difference(&next)
                .copied()
                .collect::<HashSet<_>>();
            let removed_clouds = removed
                .iter()
                .map(|node| node.cloud)
                .collect::<HashSet<_>>();
            self.resident_nodes = next;
            *self
                .workers
                .latest_residents
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()) = self.resident_nodes.clone();
            self.workers
                .resident_revision
                .fetch_add(1, Ordering::AcqRel);
            // With the octrees at hand, `selected_nodes` drops evicted nodes
            // and their descendants and the rest of the cloud keeps drawing.
            // Without them, the whole cloud waits for a fresh selection.
            let scoped = removed_clouds
                .iter()
                .all(|cloud| self.octrees.contains_key(cloud));
            if !removed.is_empty() && !scoped {
                let mut output = self
                    .workers
                    .selection
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                let affected_clouds = output
                    .nodes
                    .iter()
                    .filter(|node| removed.contains(&node.key))
                    .map(|node| node.key.cloud)
                    .collect::<HashSet<_>>();
                output
                    .nodes
                    .retain(|node| !affected_clouds.contains(&node.key.cloud));
            }
            for key in removed {
                if !self.decoded.contains_key(&key) {
                    let _ = self.workers.control.send(Control::Evicted(key));
                }
            }
            if let Some(revision) = self.publish_view() {
                if !scoped {
                    for cloud in removed_clouds {
                        self.minimum_output_revisions.insert(cloud, revision);
                    }
                }
            }
        }
    }

    /// False when an ancestor of `key` that holds points is not resident:
    /// refinement is additive, so a child must not draw over the hole its
    /// evicted parent left. None without the cloud's octree.
    fn ancestors_resident(&self, key: NodeKey) -> Option<bool> {
        let octree = self.octrees.get(&key.cloud)?;
        let mut node = octree.node(key.node);
        while let Some(parent) = node.parent {
            node = octree.node(parent);
            let parent = NodeKey {
                cloud: key.cloud,
                node: parent,
            };
            if node.num_points > 0 && !self.resident_nodes.contains(&parent) {
                return Some(false);
            }
        }
        Some(true)
    }

    /// Points the published selection wants per node, resident or not, so
    /// uploads size each node's share to what is drawn.
    fn wanted_counts(&self) -> HashMap<NodeKey, u32> {
        let output = self
            .workers
            .selection
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        output
            .wanted
            .iter()
            .filter(|node| {
                self.current_generations.get(&node.key.cloud.id) == Some(&node.key.cloud.generation)
            })
            .map(|node| (node.key, node.count))
            .collect()
    }

    pub fn selected_nodes(&mut self) -> Vec<DrawNode> {
        self.poll();
        let output = self
            .workers
            .selection
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        output
            .nodes
            .iter()
            .copied()
            .filter(|node| {
                self.visible_clouds.contains(&node.key.cloud)
                    && self.resident_nodes.contains(&node.key)
                    && self.ancestors_resident(node.key) != Some(false)
                    && self
                        .minimum_output_revisions
                        .get(&node.key.cloud)
                        .is_none_or(|minimum| output.revision >= *minimum)
                    && self.current_generations.get(&node.key.cloud.id)
                        == Some(&node.key.cloud.generation)
            })
            .collect()
    }

    pub fn drain_decoded(&mut self) -> Vec<Arc<DecodedNode>> {
        self.poll();
        self.completed
            .drain(..)
            .filter_map(|key| self.decoded.get(&key).cloned())
            .collect()
    }

    pub fn evict_decoded(&mut self, key: NodeKey) -> bool {
        self.poll();
        self.drop_decoded(key, true)
    }

    /// Drops a decoded node without a new view. Unless it is on the GPU, the
    /// reader has to hear of it, or it never reads the node again.
    fn release_decoded(&mut self, key: NodeKey) {
        if self.drop_decoded(key, false) && !self.resident_nodes.contains(&key) {
            let _ = self.workers.control.send(Control::Evicted(key));
        }
    }

    fn drop_decoded(&mut self, key: NodeKey, notify_worker: bool) -> bool {
        self.completed.retain(|queued| *queued != key);
        let removed = self.decoded.remove(&key).is_some();
        if removed && notify_worker {
            let resident = self
                .workers
                .latest_residents
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .contains(&key);
            if !resident {
                let _ = self.workers.control.send(Control::Evicted(key));
                let _ = self.publish_view();
            }
        }
        removed
    }

    pub fn prepare_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let _ = device.poll(wgpu::PollType::Poll);
        // Uploads and cleanup get about a tenth of the previous frame, at
        // least the base 2 ms, so slow adapters still stream quickly.
        let now = Instant::now();
        let scale = self
            .last_prepare
            .replace(now)
            .map_or(1, |previous| (now - previous).as_millis() / 20)
            .clamp(1, 25) as u32;
        if let Some(gpu) = &self.gpu {
            for _ in 0..scale {
                if gpu.drain_completions() == 0 {
                    break;
                }
            }
        }
        let picks = self
            .gpu
            .as_mut()
            .map(GpuState::completed_picks)
            .unwrap_or_default();
        for (snapshot, id) in picks {
            self.finish_readback(snapshot, id);
        }
        self.poll();
        let current_draws = self.selected_nodes();
        let decoded = self
            .completed
            .drain(..)
            .filter_map(|key| self.decoded.get(&key).cloned())
            .collect::<Vec<_>>();
        let Some(mut gpu) = self.gpu.take() else {
            return;
        };
        gpu.set_wanted(self.wanted_counts());
        gpu.enqueue(decoded);
        gpu.write_palette(device, queue);
        let current_spacing = self.adaptive_spacing(&current_draws);
        let reserved_staging = gpu.uniform_staging_requirement(&current_draws, &current_spacing);
        let mut frame_budget = FrameUploadBudget::scaled(scale);
        if let Some((_, viewport, _)) = &self.last_view {
            gpu.ensure_targets(device, *viewport);
        }
        let upload = gpu.upload_frame(
            device,
            encoder,
            &self.workers.budget,
            &mut frame_budget,
            reserved_staging,
        );
        let resident_keys = gpu.resident_keys();
        self.gpu = Some(gpu);

        let residents_match = self.resident_nodes.len() == resident_keys.len()
            && resident_keys
                .iter()
                .all(|key| self.resident_nodes.contains(key));
        if upload.resident_changed || !residents_match {
            self.set_resident_nodes(resident_keys);
        }
        for key in upload.release_decoded {
            self.release_decoded(key);
        }
        for key in upload.retry_decoded {
            self.drop_decoded(key, true);
        }
        for (key, message) in upload.errors {
            self.drop_decoded(key, false);
            if self.current_generations.get(&key.cloud.id) == Some(&key.cloud.generation)
                && self.reported_errors.insert((key.cloud, message.clone()))
            {
                self.push_event(RenderEvent::Error {
                    cloud: key.cloud,
                    message,
                });
            }
        }

        let Some((camera, viewport, clouds)) = self.last_view.clone() else {
            return;
        };
        let selected = self.selected_nodes();
        let draws = cap_draws(&selected, self.draw_cap);
        let spacing = self.adaptive_spacing(&draws);
        if let Some(gpu) = &mut self.gpu {
            // Undrawn selected nodes stay recent, so uploads never evict them.
            gpu.mark_used(&selected);
            gpu.render(
                device,
                encoder,
                &self.workers.budget,
                &mut frame_budget,
                FrameView {
                    camera: &camera,
                    viewport,
                    clouds: &clouds,
                    draws: &draws,
                    revision: self.view_revision.load(Ordering::Acquire),
                    spacing: &spacing,
                },
            );
            gpu.encode_edl(queue, encoder, &camera);
            gpu.encode_pick(device, encoder, &self.workers.budget);
        }
        self.last_draws = draws;
        self.last_spacing = spacing;
    }

    /// Spacing each drawn node's splats cover. A node with drawn children
    /// takes the largest spacing among them, so parents shrink as their
    /// children load instead of covering the finer data. Empty when adaptive
    /// sizing is off.
    fn adaptive_spacing(&self, draws: &[DrawNode]) -> HashMap<NodeKey, f32> {
        if !self.adaptive_points {
            return HashMap::new();
        }
        let nodes = draws
            .iter()
            .filter_map(|draw| {
                let octree = self.octrees.get(&draw.key.cloud)?;
                let node = octree.node(draw.key.node);
                let full = octree.metadata().spacing / 2f64.powi(node.level as i32);
                let own = drawn_spacing(full, draw.count, node.num_points);
                Some((draw.key, node.level, node.parent, own))
            })
            .collect();
        propagate_spacing(nodes)
    }

    /// Draws sample `index` of the current view (the last `set_view`) over
    /// `selected_nodes()` (no draw cap) and folds it into the running mean
    /// of `accumulated` earlier samples; `accumulated == 0` starts over.
    /// Creates the quality targets at the view's size on first use. Submit
    /// each sample before encoding the next: its uniforms go through
    /// `queue.write_buffer`.
    /// Sun shadows use a `shadow_map` square depth map (capped by the GPU's
    /// texture limit) when `look` lights and shadows a solid image.
    #[allow(clippy::too_many_arguments)]
    pub fn render_sample(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        look: &Look,
        shadow_map: u32,
        index: u32,
        accumulated: u32,
    ) -> Result<(), String> {
        look.validate()?;
        let (camera, viewport, clouds) = self.last_view.clone().ok_or("no view to render")?;
        let max = device.limits().max_texture_dimension_2d;
        if viewport.iter().any(|side| *side == 0 || *side > max) {
            return Err(format!("Largest size on this GPU is {max} × {max}"));
        }
        let draws = self.selected_nodes();
        // Depth range of the sun's view; a 1 x 1 map while nothing casts.
        let shadow_bounds = self.draw_bounds(&draws).0.filter(|_| {
            look.mode == LookMode::Solid && look.lighting > 0.0 && look.shadow_strength > 0.0
        });
        let shadow_size = if shadow_bounds.is_some() {
            shadow_map.clamp(1, max)
        } else {
            1
        };
        let gpu = self.gpu.as_ref().ok_or_else(|| {
            self.gpu_init_error
                .clone()
                .unwrap_or_else(|| "no GPU renderer".to_owned())
        })?;
        let mut accumulated = accumulated;
        if self.quality.as_ref().is_none_or(|quality| {
            quality.size != viewport
                || quality.mode != look.mode
                || quality.shadow_size != shadow_size
        }) {
            self.quality = Some(QualityState::new(
                device,
                gpu,
                viewport,
                look.mode,
                shadow_size,
            ));
            // New targets hold no mean to fold into.
            accumulated = 0;
        }
        let quality = self.quality.as_mut().expect("created above");
        quality.sample(
            device,
            queue,
            encoder,
            gpu,
            (&camera, &clouds, &draws),
            look,
            shadow_bounds,
            index,
            accumulated,
        );
        Ok(())
    }

    /// World box and smallest world spacing of `draws` (0 without any).
    fn draw_bounds(&self, draws: &[DrawNode]) -> (Option<WorldBox>, f64) {
        let Some((_, _, clouds)) = &self.last_view else {
            return (None, 0.0);
        };
        let (mut low, mut high) = (glam::DVec3::INFINITY, glam::DVec3::NEG_INFINITY);
        let mut spacing = f64::INFINITY;
        for draw in draws {
            let (Some(octree), Some(view)) = (
                self.octrees.get(&draw.key.cloud),
                clouds.iter().find(|view| view.key == draw.key.cloud),
            ) else {
                continue;
            };
            let node = octree.node(draw.key.node);
            let offset = glam::DVec3::from_array(octree.metadata().offset);
            for corner in 0..8 {
                let global = glam::DVec3::from_array(std::array::from_fn(|axis| {
                    if corner >> axis & 1 == 0 {
                        node.bbox.min[axis]
                    } else {
                        node.bbox.max[axis]
                    }
                }));
                let world = view.transform.local_to_world(global - offset, offset);
                low = low.min(world);
                high = high.max(world);
            }
            spacing = spacing.min(
                octree.metadata().spacing / 2f64.powi(node.level as i32) * view.transform.scale,
            );
        }
        if low.x > high.x {
            return (None, 0.0);
        }
        (Some((low.to_array(), high.to_array())), spacing)
    }

    /// Encodes sRGB (alpha = coverage when `transparent`, else 1), copies
    /// out, waits for the map and returns the image.
    pub fn finish_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        transparent: bool,
    ) -> Result<RenderedImage, String> {
        self.quality
            .as_ref()
            .ok_or("no samples rendered")?
            .finish(device, queue, transparent)
    }

    /// The last sample's G-buffer normals as RGBA8 `n * 0.5 + 0.5` in view
    /// space, for tests.
    #[doc(hidden)]
    pub fn gbuffer_normals(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<RenderedImage, String> {
        self.quality
            .as_ref()
            .ok_or("no samples rendered")?
            .gbuffer_normals(device, queue)
    }

    /// Encodes the finish pass (opaque) into `encoder` without readback.
    pub fn finish_preview(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), String> {
        self.quality
            .as_ref()
            .ok_or("no samples rendered")?
            .encode_finish(queue, encoder, false);
        Ok(())
    }

    /// The quality output as an `Rgba8Unorm` view of the `Rgba8UnormSrgb`
    /// texture (as `color_view`, so egui shows the same colours) and a counter that changes whenever the targets are recreated.
    pub fn preview_view(&self) -> Option<(&wgpu::TextureView, u64)> {
        self.quality
            .as_ref()
            .map(|quality| (&quality.sample_view, quality.generation))
    }

    /// Drops the quality targets and buffers.
    pub fn release_quality(&mut self) {
        self.quality = None;
    }

    /// Whether the quality targets are allocated.
    pub fn quality_resident(&self) -> bool {
        self.quality.is_some()
    }

    pub fn color_view(&self) -> Option<&wgpu::TextureView> {
        self.gpu.as_ref().and_then(GpuState::color_view)
    }

    /// The viewport color target (`Rgba8UnormSrgb`), for offscreen captures.
    pub fn color_texture(&self) -> Option<&wgpu::Texture> {
        self.gpu.as_ref().and_then(GpuState::color_texture)
    }

    pub fn viewport_revision(&self) -> u64 {
        self.gpu.as_ref().map_or(0, GpuState::viewport_revision)
    }

    pub fn after_submit(&mut self, queue: &wgpu::Queue) {
        if let Some(gpu) = &mut self.gpu {
            gpu.after_submit(queue);
        }
    }

    pub fn drain_events(&mut self) -> Vec<RenderEvent> {
        self.poll();
        self.events.drain(..).collect()
    }

    pub fn stats(&self) -> RenderStats {
        let output = self
            .workers
            .selection
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let gpu_bytes = self.gpu.as_ref().map_or(0, GpuState::gpu_bytes);
        let gpu_uploads = self.gpu.as_ref().map_or(0, GpuState::pending_uploads);
        let retired_gpu_bytes = self.gpu.as_ref().map_or(0, GpuState::retired_gpu_bytes);
        let viewport_bytes = self.gpu.as_ref().map_or(0, GpuState::viewport_bytes);
        let selected = output
            .nodes
            .iter()
            .copied()
            .filter(|node| {
                self.visible_clouds.contains(&node.key.cloud)
                    && self.resident_nodes.contains(&node.key)
                    && self.ancestors_resident(node.key) != Some(false)
                    && self
                        .minimum_output_revisions
                        .get(&node.key.cloud)
                        .is_none_or(|minimum| output.revision >= *minimum)
                    && self.current_generations.get(&node.key.cloud.id)
                        == Some(&node.key.cloud.generation)
            })
            .collect::<Vec<_>>();
        drop(output);
        let (visible_bounds, finest_spacing) = self.draw_bounds(&selected);
        RenderStats {
            visible_points: selected.iter().map(|node| u64::from(node.count)).sum(),
            cpu_bytes: self.workers.budget.used(),
            gpu_bytes,
            pending_loads: self.workers.pending_loads.load(Ordering::Acquire),
            pending_uploads: self
                .workers
                .pending_uploads
                .load(Ordering::Acquire)
                .saturating_add(gpu_uploads),
            retired_gpu_bytes,
            viewport_bytes,
            drawn_points: self
                .last_draws
                .iter()
                .map(|node| u64::from(node.count))
                .sum(),
            visible_bounds,
            finest_spacing,
        }
    }

    fn publish_view(&self) -> Option<u64> {
        let (camera, viewport, clouds) = self.last_view.as_ref()?;
        let revision = next_revision(&self.view_revision);
        let mut latest = self
            .workers
            .latest_view
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *latest = Some(ViewUpdate {
            revision,
            camera: camera.clone(),
            viewport: viewport.map(|side| side.saturating_mul(self.detail)),
            clouds: clouds.clone(),
            point_budget: self.limits.point_budget,
            refine_floor: self.refine_floor,
        });
        Some(revision)
    }

    fn poll(&mut self) {
        let metadata = {
            let mut pending = self
                .workers
                .metadata
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            let ids = pending
                .keys()
                .copied()
                .take(METADATA_PER_POLL)
                .collect::<Vec<_>>();
            ids.into_iter()
                .filter_map(|id| pending.remove(&id))
                .collect::<Vec<_>>()
        };
        for (cloud, metadata) in metadata {
            if self.current_generations.get(&cloud.id) == Some(&cloud.generation) {
                if let Some(gpu) = &mut self.gpu {
                    gpu.set_metadata(cloud, metadata);
                }
            }
        }
        loop {
            if self.events.len() == EVENT_CAPACITY
                && self
                    .events
                    .iter()
                    .all(|event| matches!(event, RenderEvent::Detached(_)))
            {
                break;
            }
            let Ok(message) = self.workers.messages.try_recv() else {
                break;
            };
            match message {
                WorkerMessage::Decoded(node, stamp) => {
                    decrement_pending(&self.workers.pending_uploads);
                    if self.current_generations.get(&node.key.cloud.id)
                        != Some(&node.key.cloud.generation)
                    {
                        continue;
                    }
                    let key = node.key;
                    // Read under an overlay since replaced: read it again.
                    if stamp != self.scalar_stamp(key.cloud) {
                        let _ = self.workers.control.send(Control::Evicted(key));
                        let _ = self.publish_view();
                        continue;
                    }
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        self.decoded.entry(key)
                    {
                        entry.insert(Arc::new(node));
                        self.completed.push_back(key);
                    }
                }
                WorkerMessage::Detached(key) => self.push_event(RenderEvent::Detached(key)),
                WorkerMessage::Pick {
                    request,
                    cloud,
                    hit,
                } => {
                    let Some(index) = self
                        .resolving
                        .iter()
                        .position(|pending| *pending == (request, cloud))
                    else {
                        continue;
                    };
                    self.resolving.remove(index);
                    let hit = hit
                        .map_err(|message| {
                            self.push_event(RenderEvent::Error { cloud, message });
                        })
                        .ok();
                    self.push_event(RenderEvent::Pick { request, hit });
                }
                WorkerMessage::Error { cloud, message } => {
                    if self.current_generations.get(&cloud.id) == Some(&cloud.generation)
                        && self.reported_errors.insert((cloud, message.clone()))
                    {
                        self.push_event(RenderEvent::Error { cloud, message });
                    }
                }
            }
        }
    }

    fn push_event(&mut self, event: RenderEvent) {
        if self.events.len() >= EVENT_CAPACITY {
            let removable = self
                .events
                .iter()
                .position(|queued| !matches!(queued, RenderEvent::Detached(_)));
            if let Some(index) = removable {
                self.events.remove(index);
            } else {
                return;
            }
        }
        self.events.push_back(event);
    }
}

/// Spacing of a node drawn with `count` of its `points`. A node drawn in part
/// is sparser: its spacing grows by 1 / sqrt(fraction), up to its parent's
/// (twice its own).
fn drawn_spacing(full: f64, count: u32, points: u32) -> f64 {
    let fraction = (f64::from(count) / f64::from(points.max(1))).min(1.0);
    (full / fraction.sqrt()).min(2.0 * full)
}

/// Drawn nodes as (key, level, parent, own spacing) to the spacing each
/// draws: its own, or the largest among its drawn children.
fn propagate_spacing(
    mut nodes: Vec<(NodeKey, u32, Option<cirrus_core::NodeId>, f64)>,
) -> HashMap<NodeKey, f32> {
    nodes.sort_by_key(|(_, level, _, _)| std::cmp::Reverse(*level));
    let drawn = nodes.iter().map(|(key, ..)| *key).collect::<HashSet<_>>();
    let mut from_children = HashMap::<NodeKey, f64>::new();
    let mut spacing = HashMap::with_capacity(nodes.len());
    for (key, _, parent, own) in nodes {
        let value = from_children.get(&key).copied().unwrap_or(own);
        spacing.insert(key, value as f32);
        if let Some(parent) = parent {
            let parent = NodeKey {
                cloud: key.cloud,
                node: parent,
            };
            if drawn.contains(&parent) {
                let entry = from_children.entry(parent).or_insert(value);
                *entry = entry.max(value);
            }
        }
    }
    spacing
}

/// Thins every draw by the same share so their counts sum to at most `cap`,
/// in their original order. Node slots are an even sample of each node (see
/// `pack_node_range`), so the view keeps its uniform density at a lower level
/// instead of dropping whole tiles, which flickered as the cap moved. Every
/// root (node 0) keeps at least one point so no visible cloud goes blank.
fn cap_draws(draws: &[DrawNode], cap: u64) -> Vec<DrawNode> {
    let total = draws.iter().map(|node| u64::from(node.count)).sum::<u64>();
    if total <= cap {
        return draws.to_vec();
    }
    draws
        .iter()
        .filter_map(|node| {
            let share = (u128::from(node.count) * u128::from(cap) / u128::from(total)) as u32;
            let count = if node.key.node.0 == 0 {
                share.max(1)
            } else {
                share
            };
            (count > 0).then_some(DrawNode { count, ..*node })
        })
        .collect()
}

fn same_camera(left: &Camera, right: &Camera) -> bool {
    left.target == right.target
        && left.yaw == right.yaw
        && left.pitch == right.pitch
        && left.distance == right.distance
        && left.vertical_fov == right.vertical_fov
        && left.ortho_height == right.ortho_height
        && left.projection == right.projection
}

fn same_clouds(left: &[CloudView], right: &[CloudView]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            left.key == right.key
                && left.visible == right.visible
                && left.transform == right.transform
                && left.clip == right.clip
                && left.scene_clip == right.scene_clip
                && left.section_clip == right.section_clip
                && left.section_dim == right.section_dim
                && left.color == right.color
                && left.point_size == right.point_size
                && left.fade == right.fade
                && left.color_from == right.color_from
                && match (&left.pane, &right.pane) {
                    (Some(a), Some(b)) => {
                        a.x == b.x && a.width == b.width && same_camera(&a.camera, &b.camera)
                    }
                    (None, None) => true,
                    _ => false,
                }
        })
}

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod test_common;

#[cfg(test)]
mod tests {
    use super::test_common as common;
    use std::time::{Duration, Instant};

    use cirrus_core::{Aabb, NodeId};

    use super::*;

    fn engine_with_output(residents: &[NodeKey], output: Vec<DrawNode>) -> ViewerEngine {
        let mut engine = ViewerEngine::streaming(RenderLimits::default());
        let cloud = output[0].key.cloud;
        engine
            .current_generations
            .insert(cloud.id, cloud.generation);
        engine.visible_clouds.insert(cloud);
        engine.resident_nodes.extend(residents.iter().copied());
        *engine
            .workers
            .latest_residents
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = engine.resident_nodes.clone();
        engine
            .workers
            .selection
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .nodes = output;
        engine
    }

    fn keys() -> (NodeKey, NodeKey) {
        let cloud = CloudKey {
            id: 1,
            generation: 1,
        };
        (
            NodeKey {
                cloud,
                node: NodeId(0),
            },
            NodeKey {
                cloud,
                node: NodeId(1),
            },
        )
    }

    fn draw(cloud: u64, node: u32, count: u32) -> DrawNode {
        DrawNode {
            key: NodeKey {
                cloud: CloudKey {
                    id: cloud,
                    generation: 1,
                },
                node: NodeId(node),
            },
            count,
        }
    }

    fn set_selection(engine: &ViewerEngine, revision: u64, wanted: Vec<DrawNode>) {
        let mut output = engine
            .workers
            .selection
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        output.revision = revision;
        output.wanted = wanted;
    }

    #[test]
    fn selection_status_waits_for_the_current_revision() {
        let node = draw(1, 0, 10);
        let engine = engine_with_output(&[node.key], vec![node]);
        engine.view_revision.store(2, Ordering::Release);
        set_selection(&engine, 1, vec![node]);
        assert_eq!(engine.selection_status(), SelectionStatus::Loading);
        set_selection(&engine, 2, vec![node]);
        assert_eq!(engine.selection_status(), SelectionStatus::Complete);
    }

    #[test]
    fn selection_status_drops_back_when_a_wanted_node_leaves() {
        let node = draw(1, 0, 10);
        let mut engine = engine_with_output(&[node.key], vec![node]);
        set_selection(&engine, 0, vec![node]);
        assert_eq!(engine.selection_status(), SelectionStatus::Complete);
        engine.set_resident_nodes(vec![]);
        assert_eq!(engine.selection_status(), SelectionStatus::Loading);
    }

    #[test]
    fn detail_scales_the_selection_viewport() {
        let mut engine = ViewerEngine::streaming(RenderLimits::default());
        let camera = Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0);
        engine.set_view(camera, [800, 600], vec![common::view(1)]);
        let viewport = |engine: &ViewerEngine| {
            engine
                .workers
                .latest_view
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .viewport
        };
        engine.set_detail(3);
        assert_eq!(viewport(&engine), [2400, 1800]);
        engine.set_detail(9);
        assert_eq!(viewport(&engine), [3200, 2400]);
        engine.set_detail(1);
        assert_eq!(viewport(&engine), [800, 600]);
    }

    #[test]
    fn drawn_spacing_grows_for_a_partial_node_up_to_the_parent() {
        assert_eq!(super::drawn_spacing(1.0, 100, 100), 1.0);
        assert_eq!(super::drawn_spacing(1.0, 25, 100), 2.0);
        assert!((super::drawn_spacing(1.0, 50, 100) - 2f64.sqrt()).abs() < 1e-12);
        assert_eq!(super::drawn_spacing(1.0, 1, 100), 2.0);
    }

    #[test]
    fn spacing_follows_the_coarsest_drawn_child() {
        let key = |node| draw(1, node, 1).key;
        // Root 0 has children 1 and 2; 1 has child 3. Node 2 is not drawn.
        let spacing = propagate_spacing(vec![
            (key(0), 0, None, 8.0),
            (key(1), 1, Some(NodeId(0)), 4.0),
            (key(3), 2, Some(NodeId(1)), 2.0),
        ]);
        assert_eq!(spacing[&key(3)], 2.0, "a leaf keeps its own spacing");
        assert_eq!(spacing[&key(1)], 2.0, "shrinks to its loaded child");
        assert_eq!(spacing[&key(0)], 2.0, "propagates up the drawn chain");

        let coarse = propagate_spacing(vec![(key(0), 0, None, 8.0)]);
        assert_eq!(coarse[&key(0)], 8.0, "alone, the root draws large");

        let mixed = propagate_spacing(vec![
            (key(0), 0, None, 8.0),
            (key(1), 1, Some(NodeId(0)), 4.0),
            (key(2), 1, Some(NodeId(0)), 4.0),
            (key(3), 2, Some(NodeId(1)), 2.0),
        ]);
        assert_eq!(mixed[&key(0)], 4.0, "the coarsest child wins");
    }

    #[test]
    fn draw_cap_thins_every_node_evenly_and_keeps_roots_and_order() {
        let draws = vec![
            draw(1, 0, 10),
            draw(1, 1, 10),
            draw(1, 5, 20),
            draw(2, 0, 10),
            draw(2, 2, 10),
        ];
        assert_eq!(cap_draws(&draws, 60), draws, "cap at the total draws all");
        assert_eq!(cap_draws(&draws, u64::MAX), draws);

        let capped = cap_draws(&draws, 30);
        assert_eq!(
            capped,
            vec![
                draw(1, 0, 5),
                draw(1, 1, 5),
                draw(1, 5, 10),
                draw(2, 0, 5),
                draw(2, 2, 5)
            ]
        );

        let roots = cap_draws(&draws, 0);
        assert_eq!(roots, vec![draw(1, 0, 1), draw(2, 0, 1)], "roots stay");

        for cap in 2..=60 {
            let kept = cap_draws(&draws, cap);
            let sum = kept.iter().map(|node| u64::from(node.count)).sum::<u64>();
            assert!(sum <= cap.max(2), "cap {cap} drew {sum}");
        }
    }

    #[test]
    fn residency_addition_retains_the_published_coarse_draw() {
        let (root, child) = keys();
        let mut engine = engine_with_output(
            &[root],
            vec![DrawNode {
                key: root,
                count: 4,
            }],
        );

        engine.set_resident_nodes(vec![root, child]);

        assert_eq!(
            engine.selected_nodes(),
            vec![DrawNode {
                key: root,
                count: 4
            }]
        );
    }

    #[test]
    fn evicting_one_node_keeps_the_rest_of_its_cloud_drawn() {
        let fixture = common::wide_test_octree(2, 8);
        let (root, _) = keys();
        let node = |id: u32| NodeKey {
            cloud: root.cloud,
            node: NodeId(id),
        };
        let (left, right) = (node(1), node(2));
        for key in [left, right] {
            assert_eq!(fixture.octree.node(key.node).parent, Some(NodeId(0)));
        }
        let grandchild = (0..fixture.octree.node_count_loaded() as u32)
            .map(node)
            .find(|key| fixture.octree.node(key.node).parent == Some(left.node))
            .expect("left has children");
        let draw = |key| DrawNode { key, count: 8 };
        let mut engine = engine_with_output(
            &[root, left, right, grandchild],
            vec![draw(root), draw(left), draw(right), draw(grandchild)],
        );
        engine
            .octrees
            .insert(root.cloud, Arc::clone(&fixture.octree));

        engine.set_resident_nodes(vec![root, right, grandchild]);
        assert_eq!(
            engine.selected_nodes(),
            vec![draw(root), draw(right)],
            "the evicted node and its descendants go, the cloud stays"
        );

        engine.set_resident_nodes(vec![right, grandchild]);
        assert!(engine.selected_nodes().is_empty(), "no orphans of the root");
    }

    #[test]
    fn removing_a_selected_ancestor_suppresses_its_cloud_descendants() {
        let (root, child) = keys();
        let mut engine = engine_with_output(
            &[root, child],
            vec![
                DrawNode {
                    key: root,
                    count: 4,
                },
                DrawNode {
                    key: child,
                    count: 4,
                },
            ],
        );

        engine.set_resident_nodes(vec![child]);

        assert!(engine.selected_nodes().is_empty());
    }

    #[test]
    fn removal_rejects_late_old_output_and_accepts_the_new_revision() {
        let (root, child) = keys();
        let survivor = NodeKey {
            cloud: root.cloud,
            node: NodeId(2),
        };
        let mut engine = engine_with_output(
            &[root, child, survivor],
            vec![
                DrawNode {
                    key: root,
                    count: 4,
                },
                DrawNode {
                    key: child,
                    count: 4,
                },
            ],
        );
        engine.last_view = Some((
            Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
            [1, 1],
            Vec::new(),
        ));

        engine.set_resident_nodes(vec![child, survivor]);
        let removal_revision = engine.view_revision.load(Ordering::Acquire);
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let worker_revision = engine
                .workers
                .selection
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .revision;
            if worker_revision == removal_revision {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "worker did not process removal view"
            );
            std::thread::sleep(Duration::from_millis(1));
        }

        {
            let mut output = engine
                .workers
                .selection
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            output.revision = removal_revision - 1;
            output.nodes = vec![
                DrawNode {
                    key: root,
                    count: 4,
                },
                DrawNode {
                    key: child,
                    count: 4,
                },
            ];
        }
        assert!(engine.selected_nodes().is_empty());
        assert_eq!(engine.stats().visible_points, 0);

        {
            let mut output = engine
                .workers
                .selection
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            output.revision = removal_revision;
            output.nodes = vec![DrawNode {
                key: survivor,
                count: 4,
            }];
        }
        assert_eq!(
            engine.selected_nodes(),
            vec![DrawNode {
                key: survivor,
                count: 4,
            }]
        );
        assert_eq!(engine.stats().visible_points, 4);
    }
}
