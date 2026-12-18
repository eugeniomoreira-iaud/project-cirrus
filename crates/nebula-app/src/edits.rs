//! The scene's edit layers and the background jobs that fill them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;

use nebula_core::edits::{
    eligible, merge_classes, run_filter, select, ClassIndex, CloudClip, FilterSpec, Layer,
    LayerKind, LayerSpec, Members, SelectOp, TILE_POINTS,
};
use nebula_core::{CancelToken, NodeData, Octree};
use nebula_render::ClassOverlay;

use crate::classes::FIRST_DELETION_INDEX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerState {
    Active,
    /// Undone; redo makes it active again. Not saved.
    Undone,
    /// Its cloud's source no longer matches; never applied.
    SourceChanged,
    /// The selection being built; applied (highlighted) but never saved and
    /// never on the undo stack.
    Pending,
}

impl LayerState {
    fn applied(self) -> bool {
        matches!(self, Self::Active | Self::Pending)
    }
}

#[derive(Clone, Debug)]
pub struct EditLayer {
    /// Persistent cloud ID.
    pub cloud: u64,
    pub layer: Layer,
    pub state: LayerState,
}

/// Layers in stack order, shared with the read workers' class overlay and the
/// selection jobs, which fill members in as they go.
// ponytail: members stay in memory; spill to the edits folder if large
// lassos on billion-point clouds run out of RAM.
#[derive(Clone, Default)]
pub struct EditStack {
    layers: Arc<RwLock<Vec<EditLayer>>>,
    /// Bumped when a layer is added, removed or changes state; jobs filling
    /// members do not bump it.
    changes: Arc<AtomicU64>,
}

pub(crate) fn base_classes(data: &NodeData) -> Vec<u8> {
    data.classification
        .clone()
        .unwrap_or_else(|| vec![0; data.len()])
}

/// Whether each point of `data` takes part in a registration: its effective
/// class is visible and the cloud's clip box keeps it.
pub fn eligible_mask(
    stack: &EditStack,
    cloud: u64,
    visible: &HashSet<ClassIndex>,
    clip: Option<CloudClip>,
    node: &str,
    data: &NodeData,
) -> Vec<bool> {
    let clip = clip.map(|clip| clip.frame());
    data.positions
        .iter()
        .zip(stack.effective(cloud, node, &base_classes(data)))
        .map(|(position, class)| {
            eligible(visible, clip.as_ref(), None, position.map(f64::from), class)
        })
        .collect()
}

impl EditStack {
    pub fn from_layers(layers: Vec<EditLayer>) -> Self {
        Self {
            layers: Arc::new(RwLock::new(layers)),
            changes: Arc::default(),
        }
    }

    /// How many times a layer was added, removed or changed state.
    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::Relaxed)
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, Vec<EditLayer>> {
        self.layers
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, Vec<EditLayer>> {
        self.layers
            .write()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// `write`, counted in `changes`.
    fn change(&self) -> std::sync::RwLockWriteGuard<'_, Vec<EditLayer>> {
        self.changes.fetch_add(1, Ordering::Relaxed);
        self.write()
    }

    /// Appends a layer as it is; jobs may be filling the others meanwhile.
    pub fn add(&self, layer: EditLayer) {
        self.change().push(layer);
    }

    /// Every layer, in stack order.
    pub fn layers(&self) -> Vec<EditLayer> {
        self.read().clone()
    }

    /// Active deletion edits as (layer ID, class index, member count),
    /// oldest first.
    pub fn deletions(&self) -> Vec<(u64, u32, u64)> {
        self.read()
            .iter()
            .filter(|edit| edit.state == LayerState::Active && edit.layer.spec.target >= 256)
            .map(|edit| {
                (
                    edit.layer.spec.id,
                    edit.layer.spec.target,
                    edit.layer.members.point_count(),
                )
            })
            .collect()
    }

    /// `cloud`'s active deletion layer IDs, or `None` while one still fills.
    pub fn settled_deletions(&self, cloud: u64) -> Option<Vec<u64>> {
        let mut ids = Vec::new();
        for edit in self.read().iter().filter(|edit| {
            edit.cloud == cloud
                && edit.state == LayerState::Active
                && edit.layer.spec.target >= FIRST_DELETION_INDEX
        }) {
            if !edit.layer.complete {
                return None;
            }
            ids.push(edit.layer.spec.id);
        }
        Some(ids)
    }

    /// `cloud`'s active layers as (layer ID, job finished): with the visible
    /// classes and the clip box, they decide which points a registration uses.
    pub fn active(&self, cloud: u64) -> Vec<(u64, bool)> {
        self.read()
            .iter()
            .filter(|edit| edit.cloud == cloud && edit.state == LayerState::Active)
            .map(|edit| (edit.layer.spec.id, edit.layer.complete))
            .collect()
    }

    /// The class index each layer targets.
    pub fn targets(&self) -> Vec<u32> {
        self.read()
            .iter()
            .map(|edit| edit.layer.spec.target)
            .collect()
    }

    pub fn next_id(&self) -> u64 {
        self.read()
            .iter()
            .map(|edit| edit.layer.spec.id)
            .max()
            .unwrap_or(0)
            + 1
    }

    /// Adds a pending layer.
    pub fn push(&self, cloud: u64, spec: LayerSpec) {
        self.change().push(EditLayer {
            cloud,
            layer: Layer {
                spec,
                members: Members::default(),
                complete: false,
            },
            state: LayerState::Pending,
        });
    }

    pub fn remove(&self, id: u64) -> Option<EditLayer> {
        let mut layers = self.change();
        let index = layers.iter().position(|edit| edit.layer.spec.id == id)?;
        Some(layers.remove(index))
    }

    /// Drops every layer of a closed cloud.
    pub fn remove_cloud(&self, cloud: u64) {
        self.change().retain(|edit| edit.cloud != cloud);
    }

    pub fn get(&self, id: u64) -> Option<EditLayer> {
        self.read()
            .iter()
            .find(|edit| edit.layer.spec.id == id)
            .cloned()
    }

    /// A layer's cloud and spec, without copying its members.
    pub fn spec(&self, id: u64) -> Option<(u64, LayerSpec)> {
        self.read()
            .iter()
            .find(|edit| edit.layer.spec.id == id)
            .map(|edit| (edit.cloud, edit.layer.spec.clone()))
    }

    /// A layer's member count and whether its job finished.
    pub fn count(&self, id: u64) -> Option<(u64, bool)> {
        self.read()
            .iter()
            .find(|edit| edit.layer.spec.id == id)
            .map(|edit| (edit.layer.members.point_count(), edit.layer.complete))
    }

    /// Node names the layer has members in.
    pub fn node_names(&self, id: u64) -> Vec<String> {
        self.read()
            .iter()
            .find(|edit| edit.layer.spec.id == id)
            .map(|edit| edit.layer.members.nodes().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    pub fn set_state(&self, id: u64, state: LayerState) {
        if let Some(edit) = self
            .change()
            .iter_mut()
            .find(|edit| edit.layer.spec.id == id)
        {
            edit.state = state;
        }
    }

    pub(crate) fn update(&self, id: u64, change: impl FnOnce(&mut Layer)) {
        if let Some(edit) = self
            .write()
            .iter_mut()
            .find(|edit| edit.layer.spec.id == id)
        {
            change(&mut edit.layer);
        }
    }

    /// Disables `cloud`'s layers because its source changed; one status line
    /// per layer.
    pub fn disable_changed(&self, cloud: u64) -> Vec<String> {
        self.change()
            .iter_mut()
            .filter(|edit| edit.cloud == cloud && edit.state != LayerState::SourceChanged)
            .map(|edit| {
                edit.state = LayerState::SourceChanged;
                format!("Layer {} disabled: source changed.", edit.layer.spec.id)
            })
            .collect()
    }

    /// Active layers of `cloud` that their job never finished, to resubmit.
    pub fn incomplete(&self, cloud: u64) -> Vec<LayerSpec> {
        self.read()
            .iter()
            .filter(|edit| {
                edit.cloud == cloud && edit.state == LayerState::Active && !edit.layer.complete
            })
            .map(|edit| edit.layer.spec.clone())
            .collect()
    }

    /// Effective classes of `node` of `cloud` from its source codes `base`:
    /// the last active layer containing a point wins. Layers from `until`
    /// on are ignored, so a job sees only the layers below its own.
    pub(crate) fn merged(
        &self,
        cloud: u64,
        node: &str,
        base: &[u8],
        until: Option<u64>,
    ) -> Vec<ClassIndex> {
        let layers = self.read();
        let applied = layers
            .iter()
            .take_while(|edit| Some(edit.layer.spec.id) != until)
            .filter(|edit| edit.cloud == cloud && edit.state.applied())
            .map(|edit| &edit.layer)
            .collect::<Vec<_>>();
        merge_classes(base, node, &applied)
    }

    /// States and completeness of `cloud`'s layers below layer `id`: with the spec, they
    /// decide which points a job on `id` sees.
    pub(crate) fn fingerprint(&self, cloud: u64, id: u64) -> Vec<(u64, LayerState, bool)> {
        self.read()
            .iter()
            .filter(|edit| edit.cloud == cloud && edit.layer.spec.id < id)
            .map(|edit| (edit.layer.spec.id, edit.state, edit.layer.complete))
            .collect()
    }

    pub fn effective(&self, cloud: u64, node: &str, base: &[u8]) -> Vec<ClassIndex> {
        self.merged(cloud, node, base, None)
    }

    /// The engine's class overlay for `cloud`; it reads the live stack, so
    /// later changes show once the affected nodes are reloaded.
    pub fn overlay(&self, cloud: u64) -> ClassOverlay {
        let stack = self.clone();
        Arc::new(move |node: &str, data: &NodeData| {
            let touched = stack.read().iter().any(|edit| {
                edit.cloud == cloud
                    && edit.state.applied()
                    && edit.layer.members.get(node).is_some()
            });
            touched.then(|| stack.effective(cloud, node, &base_classes(data)))
        })
    }
}

/// Global box of `cloud`'s points that no deletion hides; `None` if none
/// remain, a node cannot be read or the scan is cancelled.
pub fn remaining_bounds(
    stack: &EditStack,
    cloud: u64,
    octree: &Octree,
    cancel: &AtomicBool,
) -> Option<[[f64; 3]; 2]> {
    let mut min = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    let mut nodes = vec![octree.root()];
    while let Some(id) = nodes.pop() {
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        nodes.extend(octree.try_children(id).ok()?);
        let positions = octree.read_positions(id).ok()?;
        // Source classes are below 256, so zeros stand in for them.
        let classes = stack.effective(cloud, &octree.node_name(id), &vec![0; positions.len()]);
        for (position, class) in positions.iter().zip(classes) {
            if class < FIRST_DELETION_INDEX {
                for axis in 0..3 {
                    min[axis] = min[axis].min(position[axis]);
                    max[axis] = max[axis].max(position[axis]);
                }
            }
        }
    }
    let quantizer = octree.quantizer();
    (min[0] <= max[0]).then(|| {
        [
            quantizer.dequantize_global(min),
            quantizer.dequantize_global(max),
        ]
    })
}

struct BoundsScan {
    octree: Arc<Octree>,
    deletions: Vec<u64>,
    cancel: CancelToken,
    bounds: Arc<Mutex<Option<[[f64; 3]; 2]>>>,
}

/// Each cloud's box around the points its deletions leave, rescanned on a
/// thread whenever its settled deletions change.
pub struct RemainingBounds {
    scans: HashMap<u64, BoundsScan>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl RemainingBounds {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            scans: HashMap::new(),
            wake: Arc::new(wake),
        }
    }

    /// `cloud`'s box after its deletions: `None` without deletions, the last
    /// known box (or `None`) while a scan runs or a deletion still fills.
    pub fn get(
        &mut self,
        stack: &EditStack,
        cloud: u64,
        octree: &Arc<Octree>,
    ) -> Option<[[f64; 3]; 2]> {
        let known = |scan: &BoundsScan| *scan.bounds.lock().unwrap_or_else(|p| p.into_inner());
        let Some(deletions) = stack.settled_deletions(cloud) else {
            return self.scans.get(&cloud).and_then(known);
        };
        if deletions.is_empty() {
            if let Some(old) = self.scans.remove(&cloud) {
                old.cancel.store(true, Ordering::Release);
            }
            return None;
        }
        let stale = self
            .scans
            .get(&cloud)
            .is_none_or(|scan| scan.deletions != deletions || !Arc::ptr_eq(&scan.octree, octree));
        if stale {
            let last = self.scans.get(&cloud).and_then(known);
            if let Some(old) = self.scans.get(&cloud) {
                old.cancel.store(true, Ordering::Release);
            }
            let scan = BoundsScan {
                octree: Arc::clone(octree),
                deletions,
                cancel: Arc::default(),
                bounds: Arc::new(Mutex::new(last)),
            };
            let (stack, octree, cancel, bounds, wake) = (
                stack.clone(),
                Arc::clone(octree),
                Arc::clone(&scan.cancel),
                Arc::clone(&scan.bounds),
                Arc::clone(&self.wake),
            );
            std::thread::spawn(move || {
                if let Some(found) = remaining_bounds(&stack, cloud, &octree, &cancel) {
                    *bounds.lock().unwrap_or_else(|p| p.into_inner()) = Some(found);
                    wake();
                }
            });
            self.scans.insert(cloud, scan);
        }
        self.scans.get(&cloud).and_then(known)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditEvent {
    Progress {
        id: u64,
        done: u64,
        total: u64,
    },
    /// The layer gained members in this node; reload it if loaded.
    Node {
        id: u64,
        name: String,
    },
    Finished {
        id: u64,
    },
    Failed {
        id: u64,
        message: String,
    },
    Cancelled {
        id: u64,
    },
}

/// The distinct filters a selection uses, in op order.
pub(crate) fn filter_specs(spec: &LayerSpec) -> Vec<FilterSpec> {
    let mut filters = Vec::new();
    for op in &spec.ops {
        if let SelectOp::Add(LayerKind::Filter(filter))
        | SelectOp::Subtract(LayerKind::Filter(filter)) = op
        {
            if !filters.contains(filter) {
                filters.push(filter.clone());
            }
        }
    }
    filters
}

/// What a filter's hits depend on: cloud, filter, visible classes, clip box
/// and the states of the layers below.
type FilterKey = (
    u64,
    FilterSpec,
    Vec<ClassIndex>,
    Option<CloudClip>,
    Option<nebula_core::edits::ClipFrame>,
    Vec<(u64, LayerState, bool)>,
);
type FilterCache = Vec<(FilterKey, Arc<Members>)>;
/// Hits computed elsewhere (overlap thinning) by cloud and filter.
type Seeds = Vec<(u64, FilterSpec, Arc<Members>)>;

/// Filter jobs report their filters' progress in the first 800 of this
/// total and the selection's in the rest.
const FILTER_TOTAL: u64 = 1000;

/// One pass of a job: over the loaded nodes, or over the whole cloud.
#[derive(Clone)]
struct Pass {
    serial: u64,
    stack: EditStack,
    cloud: u64,
    octree: Arc<Octree>,
    spec: LayerSpec,
    loaded: Arc<HashSet<String>>,
    cancel: CancelToken,
    /// Set when the pass over the whole cloud starts; the pass over the
    /// loaded nodes publishes nothing after, as its view may be older.
    rest_started: Arc<AtomicBool>,
}

/// A submitted job; its two passes share its serial and cancel token.
struct Live {
    serial: u64,
    cloud: u64,
    cancel: CancelToken,
    stack: EditStack,
    /// Passes not finished yet.
    left: u8,
}

/// Selection jobs. Each runs its pass over the loaded nodes at once on its
/// own thread, an early highlight that may miss earlier jobs' members; its
/// pass over every node, which settles the result, waits, first in first
/// out, behind earlier jobs, one running at a time. Job IDs are layer IDs.
pub struct EditJobs {
    live: HashMap<u64, Live>,
    queue: VecDeque<Pass>,
    /// The running pass over the rest of a cloud.
    running: Option<JoinHandle<()>>,
    /// Running passes over loaded nodes, by serial.
    loaded: Vec<(u64, JoinHandle<()>)>,
    next_serial: u64,
    /// Serial, whether the pass is over the rest, and the event.
    sender: Sender<(u64, bool, EditEvent)>,
    receiver: Receiver<(u64, bool, EditEvent)>,
    /// Events produced on this thread (cancelled jobs).
    local: Vec<EditEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// The last filter job's hits, one entry per distinct filter, so adding
    /// a lasso to a filter selection does not recompute the filter.
    filters: Arc<Mutex<FilterCache>>,
    seeds: Arc<Mutex<Seeds>>,
    /// Passes over the rest wait while a test holds this for writing.
    #[cfg(test)]
    pub(crate) hold: Arc<RwLock<()>>,
}

impl EditJobs {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            live: HashMap::new(),
            queue: VecDeque::new(),
            running: None,
            loaded: Vec::new(),
            next_serial: 0,
            sender,
            receiver,
            local: Vec::new(),
            wake: Arc::new(wake),
            filters: Arc::default(),
            seeds: Arc::default(),
            #[cfg(test)]
            hold: Arc::default(),
        }
    }

    /// Fills layer `spec.id` of `stack`: the nodes named in `loaded` at once,
    /// then the rest behind earlier jobs. A filter selection skips the
    /// loaded nodes, as its hits need the whole cloud.
    pub fn submit(
        &mut self,
        stack: &EditStack,
        cloud: u64,
        octree: Arc<Octree>,
        spec: LayerSpec,
        loaded: Vec<String>,
    ) -> u64 {
        let id = spec.id;
        self.next_serial += 1;
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        stack.update(id, |layer| layer.complete = false);
        let filtered = !filter_specs(&spec).is_empty();
        let pass = Pass {
            serial: self.next_serial,
            stack: stack.clone(),
            cloud,
            octree,
            spec,
            loaded: Arc::new(loaded.into_iter().collect()),
            cancel: Arc::clone(&cancel),
            rest_started: Arc::default(),
        };
        self.live.insert(
            id,
            Live {
                serial: pass.serial,
                cloud,
                cancel,
                stack: stack.clone(),
                left: if filtered { 1 } else { 2 },
            },
        );
        if !filtered {
            self.loaded
                .push((pass.serial, self.spawn(pass.clone(), false)));
        }
        self.queue.push_back(pass);
        self.start_next();
        id
    }

    /// Cancels the layer's job without an event and submits it again.
    pub fn restart(
        &mut self,
        stack: &EditStack,
        cloud: u64,
        octree: Arc<Octree>,
        spec: LayerSpec,
        loaded: Vec<String>,
    ) -> u64 {
        self.stop(spec.id);
        self.submit(stack, cloud, octree, spec, loaded)
    }

    /// Cancels a job without an event; later events of its passes are dropped.
    pub fn stop(&mut self, id: u64) -> bool {
        let Some(live) = self.live.remove(&id) else {
            return false;
        };
        live.cancel.store(true, Ordering::Release);
        self.queue.retain(|pass| pass.serial != live.serial);
        true
    }

    pub fn cancel(&mut self, id: u64) {
        if self.stop(id) {
            self.local.push(EditEvent::Cancelled { id });
        }
    }

    /// Stops the jobs of a closing cloud without events: its layers are gone,
    /// and a late event could hit a layer reusing an ID.
    pub fn cancel_cloud(&mut self, cloud: u64) {
        let ids = self
            .live
            .iter()
            .filter(|(_, live)| live.cloud == cloud)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ids {
            self.stop(id);
        }
    }

    /// Hits for `filter` on cloud `cloud` (persistent id), used instead of
    /// `run_filter` while the pending selection uses that exact spec.
    pub fn seed_hits(&mut self, cloud: u64, filter: FilterSpec, members: Arc<Members>) {
        let mut seeds = self.seeds.lock().unwrap_or_else(|p| p.into_inner());
        seeds.retain(|(c, ..)| *c != cloud);
        seeds.push((cloud, filter, members));
    }

    /// Stops every job without events, for a scene replacement.
    pub fn cancel_all(&mut self) {
        let ids = self.live.keys().copied().collect::<Vec<_>>();
        for id in ids {
            self.stop(id);
        }
        // Cloud IDs restart in a new scene, so old hits would match.
        self.filters
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        self.seeds.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }

    pub fn is_busy(&self) -> bool {
        !self.live.is_empty()
    }

    pub fn poll(&mut self) -> Vec<EditEvent> {
        let mut events = std::mem::take(&mut self.local);
        while let Ok((serial, rest, event)) = self.receiver.try_recv() {
            let done = matches!(
                event,
                EditEvent::Finished { .. } | EditEvent::Failed { .. } | EditEvent::Cancelled { .. }
            );
            if done {
                let handle = if rest {
                    self.running.take()
                } else {
                    let index = self.loaded.iter().position(|(s, _)| *s == serial);
                    index.map(|index| self.loaded.swap_remove(index).1)
                };
                if let Some(handle) = handle {
                    let _ = handle.join();
                }
                if rest {
                    self.start_next();
                }
            }
            // Events of a cancelled or restarted job are stale.
            let Some((&id, live)) = self.live.iter_mut().find(|(_, live)| live.serial == serial)
            else {
                continue;
            };
            match event {
                EditEvent::Finished { .. } => {
                    live.left -= 1;
                    if live.left == 0 {
                        live.stack.update(id, |layer| layer.complete = true);
                        self.live.remove(&id);
                        events.push(event);
                    }
                }
                EditEvent::Failed { .. } | EditEvent::Cancelled { .. } => {
                    self.stop(id);
                    events.push(event);
                }
                _ => events.push(event),
            }
        }
        events
    }

    fn start_next(&mut self) {
        if self.running.is_some() {
            return;
        }
        if let Some(pass) = self.queue.pop_front() {
            self.running = Some(self.spawn(pass, true));
        }
    }

    /// Runs a pass over the loaded nodes, or over the rest when `rest`.
    fn spawn(&self, pass: Pass, rest: bool) -> JoinHandle<()> {
        let sender = self.sender.clone();
        let wake = Arc::clone(&self.wake);
        let cache = Arc::clone(&self.filters);
        let seeds = Arc::clone(&self.seeds);
        #[cfg(test)]
        let hold = Arc::clone(&self.hold);
        std::thread::Builder::new()
            .name(format!("cirrus-edit-{}", pass.spec.id))
            .spawn(move || {
                #[cfg(test)]
                let _held = rest.then(|| hold.read());
                let Pass {
                    serial,
                    stack,
                    cloud,
                    octree,
                    spec,
                    loaded,
                    cancel,
                    rest_started,
                } = pass;
                if rest {
                    rest_started.store(true, Ordering::Release);
                }
                let id = spec.id;
                let send = |event| {
                    let _ = sender.send((serial, rest, event));
                    wake();
                };
                let effective = |node: &str, data: &NodeData| {
                    stack.merged(cloud, node, &base_classes(data), Some(id))
                };
                let wanted = filter_specs(&spec);
                let fraction = |done: u64, total: u64| {
                    if total == 0 {
                        1.0
                    } else {
                        done as f64 / total as f64
                    }
                };
                let result = (|| {
                    // Only the pass over every node runs filters.
                    let below = stack.fingerprint(cloud, id);
                    let cached = cache.lock().unwrap_or_else(|p| p.into_inner()).clone();
                    let visible = spec.visible.iter().copied().collect::<HashSet<_>>();
                    let clip = spec.clip.map(|clip| clip.frame());
                    let eligible = |node: &str, data: &NodeData| {
                        data.positions
                            .iter()
                            .zip(effective(node, data))
                            .map(|(position, class)| {
                                eligible(
                                    &visible,
                                    clip.as_ref(),
                                    spec.scene_clip.as_ref(),
                                    position.map(f64::from),
                                    class,
                                )
                            })
                            .collect()
                    };
                    let mut entries = Vec::new();
                    for (index, filter) in wanted.iter().enumerate() {
                        let key = (
                            cloud,
                            filter.clone(),
                            spec.visible.clone(),
                            spec.clip,
                            spec.scene_clip,
                            below.clone(),
                        );
                        let seeded = seeds
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .iter()
                            .find(|(c, f, _)| *c == cloud && f == filter)
                            .map(|(.., members)| Arc::clone(members));
                        let known = cached.iter().find(|(known, _)| *known == key);
                        let members = match seeded.or_else(|| known.map(|(_, m)| Arc::clone(m))) {
                            Some(members) => members,
                            None => Arc::new(run_filter(
                                &octree,
                                filter,
                                &eligible,
                                TILE_POINTS,
                                &cancel,
                                &|done, total| {
                                    let part = (index as f64 + fraction(done, total))
                                        / wanted.len() as f64;
                                    send(EditEvent::Progress {
                                        id,
                                        done: (part * 0.8 * FILTER_TOTAL as f64) as u64,
                                        total: FILTER_TOTAL,
                                    });
                                },
                            )?),
                        };
                        entries.push((key, members));
                    }
                    let hits = entries
                        .iter()
                        .map(|((_, filter, ..), members)| (filter.clone(), Arc::clone(members)))
                        .collect::<Vec<_>>();
                    if !entries.is_empty() && !cancel.load(Ordering::Acquire) {
                        *cache.lock().unwrap_or_else(|p| p.into_inner()) = entries;
                    }
                    select(
                        &octree,
                        &spec,
                        &hits,
                        &effective,
                        &|name| rest || loaded.contains(name),
                        &cancel,
                        // Only the pass over every node knows the job's total.
                        &|done, total| match (rest, hits.is_empty()) {
                            (false, _) => {}
                            (true, true) => send(EditEvent::Progress { id, done, total }),
                            (true, false) => send(EditEvent::Progress {
                                id,
                                done: ((0.8 + 0.2 * fraction(done, total)) * FILTER_TOTAL as f64)
                                    as u64,
                                total: FILTER_TOTAL,
                            }),
                        },
                        &|node, points, indices| {
                            // Checked under the stack's lock, so a cancelled pass
                            // never overwrites the pass that replaced it, nor the
                            // loaded pass the pass over every node.
                            // Only a changed node is reloaded: a reload evicts
                            // the node from the renderer, and a pass visits
                            // every node.
                            let mut changed = false;
                            stack.update(id, |layer| {
                                if !cancel.load(Ordering::Acquire)
                                    && (rest || !rest_started.load(Ordering::Acquire))
                                {
                                    changed = layer.members.insert(node, points, indices);
                                }
                            });
                            if changed {
                                send(EditEvent::Node {
                                    id,
                                    name: node.to_owned(),
                                });
                            }
                        },
                    )
                })();
                send(match result {
                    Ok(_) => EditEvent::Finished { id },
                    Err(nebula_core::Error::Cancelled) => EditEvent::Cancelled { id },
                    Err(error) => EditEvent::Failed {
                        id,
                        message: error.to_string(),
                    },
                });
            })
            .expect("failed to spawn edit job")
    }
}

impl Drop for EditJobs {
    fn drop(&mut self) {
        for live in self.live.values() {
            live.cancel.store(true, Ordering::Release);
        }
        for handle in self
            .running
            .take()
            .into_iter()
            .chain(self.loaded.drain(..).map(|(_, handle)| handle))
        {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use nebula_core::edits::{
        CloudClip, FilterSpec, LassoGeometry, LayerKind, PlaneGeometry, SelectOp,
    };
    use nebula_core::{NodeData, Octree};
    use nebula_render::CloudKey;

    use super::{eligible_mask, EditEvent, EditJobs, EditStack, LayerState};
    use crate::scene::tests::two_cloud_scene;

    const KEY: CloudKey = CloudKey {
        id: 1,
        generation: 0,
    };

    fn plane() -> SelectOp {
        SelectOp::Add(LayerKind::Plane(PlaneGeometry {
            point: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            tolerance: 10.0,
            bounds: None,
        }))
    }

    /// Every test point lies within 0.5 of the others, so each has fewer than
    /// 100 neighbours and hits.
    fn ror() -> SelectOp {
        SelectOp::Add(LayerKind::Filter(FilterSpec::RadiusOutlier {
            radius: 0.5,
            min_neighbours: 100,
        }))
    }

    /// Whether `events` hold progress of job `id`'s filter phase (the first
    /// 80 % of its total).
    fn filtering(events: &[EditEvent], job: u64) -> bool {
        events.iter().any(|event| {
            matches!(event, EditEvent::Progress { id, done, total }
                if *id == job && *done * 5 <= *total * 4)
        })
    }

    /// A one-point root with `children` one-point children `r0`, `r1`, ….
    fn octree(children: usize) -> (tempfile::TempDir, Arc<Octree>) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cloud.octree");
        crate::test_support::write_test_tree(&path, None, children);
        let octree = Arc::new(Octree::open(&path).unwrap());
        (directory, octree)
    }

    fn poll_until(jobs: &mut EditJobs, events: &mut Vec<EditEvent>, done: EditEvent) {
        let deadline = Instant::now() + Duration::from_secs(300);
        while !events.contains(&done) {
            assert!(Instant::now() < deadline, "no {done:?} in {events:?}");
            events.extend(jobs.poll());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn select_then_delete_is_one_undo_step() {
        let mut scene = two_cloud_scene();
        let spec = scene.select(KEY, plane(), true).unwrap();
        scene.edits.update(spec.id, |layer| {
            layer.members.insert("r", 3, vec![1]);
        });
        assert_eq!(scene.commit_selection(None), Some(spec.id));
        assert_eq!(scene.selection, None);
        let entry = scene.classes.entries().find(|e| e.index == 256).unwrap();
        assert_eq!(entry.name, "Deleted — Plane #1");
        assert!(!entry.visible && !entry.highlight && !entry.export);
        assert_eq!(scene.edits.effective(1, "r", &[2, 2, 2]), [2, 256, 2]);
        let state = |scene: &crate::scene::Scene| scene.edits.get(spec.id).unwrap().state;
        assert!(scene.undo());
        assert_eq!(state(&scene), LayerState::Undone);
        assert!(scene.redo());
        assert_eq!(state(&scene), LayerState::Active);
        assert!(scene.undo());
        assert!(!scene.undo());
    }

    #[test]
    fn remaining_bounds_leave_out_deleted_points() {
        let (_directory, octree) = octree(2);
        let mut scene = two_cloud_scene();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let bounds = |scene: &crate::scene::Scene| {
            super::remaining_bounds(&scene.edits, 1, &octree, &cancel).unwrap()
        };
        assert!((bounds(&scene)[1][0] - 0.3).abs() < 1e-9);
        let spec = scene.select(KEY, plane(), true).unwrap();
        scene.edits.update(spec.id, |layer| {
            layer.members.insert("r1", 1, vec![0]);
            layer.complete = true;
        });
        scene.commit_selection(None);
        assert_eq!(scene.edits.settled_deletions(1), Some(vec![spec.id]));
        let [min, max] = bounds(&scene);
        assert!((min[0] - 0.1).abs() < 1e-9 && (max[0] - 0.2).abs() < 1e-9);
    }

    #[test]
    fn assign_drops_the_temporary_class() {
        let mut scene = two_cloud_scene();
        let spec = scene.select(KEY, plane(), true).unwrap();
        scene.edits.update(spec.id, |layer| {
            layer.members.insert("r", 3, vec![1]);
        });
        scene.commit_selection(Some(6));
        assert!(scene.classes.entries().all(|entry| entry.index < 256));
        assert_eq!(scene.edits.effective(1, "r", &[2, 2, 2]), [2, 6, 2]);
        assert!(!scene.pending_reloads.is_empty());
    }

    #[test]
    fn restart_keeps_the_pending_layer() {
        let (_directory, octree) = octree(0);
        let mut scene = two_cloud_scene();
        let spec = scene.select(KEY, plane(), true).unwrap();
        let mut jobs = EditJobs::new(|| {});
        let loaded = vec!["r".to_owned()];
        jobs.submit(&scene.edits, 1, octree.clone(), spec, loaded.clone());
        let spec = scene.select(KEY, SelectOp::Invert, false).unwrap();
        jobs.restart(&scene.edits, 1, octree, spec.clone(), loaded);

        let mut events = Vec::new();
        poll_until(&mut jobs, &mut events, EditEvent::Finished { id: spec.id });
        assert!(!events
            .iter()
            .any(|event| matches!(event, EditEvent::Cancelled { .. })));
        assert_eq!(scene.edits.get(spec.id).unwrap().state, LayerState::Pending);
        assert!(scene
            .classes
            .entries()
            .any(|entry| entry.index == spec.target && entry.highlight));
        // The inverted plane leaves the one point unselected.
        assert_eq!(scene.edits.effective(1, "r", &[0]), [0]);
    }

    #[test]
    fn unchanged_nodes_are_not_reloaded() {
        let (_directory, octree) = octree(0);
        let mut scene = two_cloud_scene();
        let spec = scene.select(KEY, plane(), true).unwrap();
        let mut jobs = EditJobs::new(|| {});
        let loaded = vec!["r".to_owned()];
        jobs.submit(
            &scene.edits,
            1,
            octree.clone(),
            spec.clone(),
            loaded.clone(),
        );
        let mut events = Vec::new();
        poll_until(&mut jobs, &mut events, EditEvent::Finished { id: spec.id });
        assert!(events
            .iter()
            .any(|event| matches!(event, EditEvent::Node { .. })));

        // The same selection again changes no node, so nothing reloads.
        jobs.restart(&scene.edits, 1, octree, spec.clone(), loaded);
        let mut events = Vec::new();
        poll_until(&mut jobs, &mut events, EditEvent::Finished { id: spec.id });
        assert!(!events
            .iter()
            .any(|event| matches!(event, EditEvent::Node { .. })));
    }

    #[test]
    fn pop_and_clear() {
        let mut scene = two_cloud_scene();
        scene.select(KEY, plane(), true).unwrap();
        scene.select(KEY, SelectOp::Invert, false).unwrap();
        assert!(scene.pop_selection_op().is_some());
        assert!(scene.pop_selection_op().is_none());
        assert_eq!(scene.selection, None);
        assert!(scene.classes.entries().all(|entry| entry.index < 256));
        assert!(scene.edits.layers().is_empty());
    }

    #[test]
    fn restore_is_undoable() {
        let mut scene = two_cloud_scene();
        let spec = scene.select(KEY, plane(), true).unwrap();
        scene.commit_selection(Some(6));
        scene.restore_edit(spec.id);
        let state = |scene: &crate::scene::Scene| scene.edits.get(spec.id).unwrap().state;
        assert_eq!(state(&scene), LayerState::Undone);
        assert!(scene.undo());
        assert_eq!(state(&scene), LayerState::Active);
    }

    #[test]
    fn loaded_pass_runs_while_an_earlier_job_is_queued() {
        let (_directory, octree) = octree(8);
        let mut scene = two_cloud_scene();
        let first = scene.select(KEY, plane(), true).unwrap();
        scene.commit_selection(Some(6));
        let second = scene.select(KEY, plane(), true).unwrap();
        let mut jobs = EditJobs::new(|| {});
        // Holds the first job's pass over the whole cloud until released.
        let hold = Arc::clone(&jobs.hold);
        let held = hold.write().unwrap();
        jobs.submit(&scene.edits, 1, octree.clone(), first.clone(), Vec::new());
        jobs.submit(
            &scene.edits,
            1,
            octree,
            second.clone(),
            vec!["r3".to_owned()],
        );

        let mut events = Vec::new();
        let r3 = EditEvent::Node {
            id: second.id,
            name: "r3".to_owned(),
        };
        poll_until(&mut jobs, &mut events, r3);
        assert!(!events.contains(&EditEvent::Finished { id: first.id }));
        drop(held);
        poll_until(
            &mut jobs,
            &mut events,
            EditEvent::Finished { id: second.id },
        );
        assert!(events.contains(&EditEvent::Finished { id: first.id }));
        assert!(!jobs.is_busy());
        assert!(scene.edits.layers().iter().all(|edit| edit.layer.complete));
    }

    #[test]
    fn rest_pass_corrects_the_loaded_pass() {
        let (_directory, octree) = octree(8);
        let mut scene = two_cloud_scene();
        let first = scene.select(KEY, plane(), true).unwrap();
        scene.commit_selection(None);
        let second = scene.select(KEY, plane(), true).unwrap();
        let mut jobs = EditJobs::new(|| {});
        let hold = Arc::clone(&jobs.hold);
        let held = hold.write().unwrap();
        // As after reopening: the first job has no loaded pass.
        jobs.submit(&scene.edits, 1, octree.clone(), first.clone(), Vec::new());
        jobs.submit(
            &scene.edits,
            1,
            octree,
            second.clone(),
            vec!["r3".to_owned()],
        );

        let mut events = Vec::new();
        let r3 = EditEvent::Node {
            id: second.id,
            name: "r3".to_owned(),
        };
        poll_until(&mut jobs, &mut events, r3);
        // The loaded pass saw the first layer empty and took r3's point.
        assert!(scene.edits.node_names(second.id).contains(&"r3".to_owned()));
        assert!(!events
            .iter()
            .any(|event| matches!(event, EditEvent::Progress { id, .. } if *id == second.id)));
        drop(held);
        poll_until(
            &mut jobs,
            &mut events,
            EditEvent::Finished { id: second.id },
        );
        // The first layer deleted it, so the selection must not keep it.
        assert!(!scene.edits.node_names(second.id).contains(&"r3".to_owned()));
        assert!(scene.edits.node_names(first.id).contains(&"r3".to_owned()));
    }

    #[test]
    fn cancel_all_and_cancel_cloud_emit_no_events() {
        let (_directory, octree) = octree(8);
        let mut scene = two_cloud_scene();
        let first = scene.select(KEY, plane(), true).unwrap();
        let mut jobs = EditJobs::new(|| {});
        let hold = Arc::clone(&jobs.hold);
        let held = hold.write().unwrap();
        jobs.submit(&scene.edits, 1, octree.clone(), first.clone(), Vec::new());
        jobs.cancel_cloud(1);
        assert!(!jobs.is_busy());
        jobs.submit(&scene.edits, 1, octree, first, Vec::new());
        jobs.cancel_all();
        assert!(!jobs.is_busy());
        drop(held);
        // Stale events of the stopped passes are dropped, not reported.
        let deadline = Instant::now() + Duration::from_millis(200);
        while Instant::now() < deadline {
            assert!(jobs.poll().is_empty());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn filter_selection_skips_the_loaded_pass() {
        let (_directory, octree) = octree(8);
        let mut scene = two_cloud_scene();
        let spec = scene.select(KEY, ror(), true).unwrap();
        let mut jobs = EditJobs::new(|| {});
        let hold = Arc::clone(&jobs.hold);
        let held = hold.write().unwrap();
        jobs.submit(&scene.edits, 1, octree, spec.clone(), vec!["r3".to_owned()]);
        let deadline = Instant::now() + Duration::from_millis(200);
        while Instant::now() < deadline {
            assert!(!jobs
                .poll()
                .iter()
                .any(|event| matches!(event, EditEvent::Node { .. })));
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(held);
        let mut events = Vec::new();
        poll_until(&mut jobs, &mut events, EditEvent::Finished { id: spec.id });
        assert!(filtering(&events, spec.id));
        assert_eq!(scene.edits.count(spec.id), Some((9, true)));
    }

    #[test]
    fn adding_a_lasso_reuses_the_filter() {
        let (_directory, octree) = octree(8);
        let mut scene = two_cloud_scene();
        let spec = scene.select(KEY, ror(), true).unwrap();
        let mut jobs = EditJobs::new(|| {});
        jobs.submit(&scene.edits, 1, octree.clone(), spec.clone(), Vec::new());
        let mut events = Vec::new();
        poll_until(&mut jobs, &mut events, EditEvent::Finished { id: spec.id });
        assert!(filtering(&events, spec.id));

        let lasso = SelectOp::Subtract(LayerKind::Lasso(LassoGeometry {
            polygon: Vec::new(),
            local_to_clip: [[0.0; 4]; 4],
            viewport: [1, 1],
        }));
        let spec = scene.select(KEY, lasso, false).unwrap();
        jobs.restart(&scene.edits, 1, octree, spec.clone(), Vec::new());
        let mut events = Vec::new();
        poll_until(&mut jobs, &mut events, EditEvent::Finished { id: spec.id });
        assert!(!filtering(&events, spec.id));
        assert_eq!(scene.edits.count(spec.id), Some((9, true)));
    }

    #[test]
    fn cache_misses_when_visibility_changes() {
        let (_directory, octree) = octree(8);
        let mut scene = two_cloud_scene();
        let spec = scene.select(KEY, ror(), true).unwrap();
        let mut jobs = EditJobs::new(|| {});
        jobs.submit(&scene.edits, 1, octree.clone(), spec.clone(), Vec::new());
        let mut events = Vec::new();
        poll_until(&mut jobs, &mut events, EditEvent::Finished { id: spec.id });

        scene.classes.add_class("Hidden", 20, [0; 3]).unwrap();
        scene.classes.entry_mut(20).unwrap().visible = false;
        let spec = scene.refresh_selection().unwrap();
        jobs.restart(&scene.edits, 1, octree, spec.clone(), Vec::new());
        let mut events = Vec::new();
        poll_until(&mut jobs, &mut events, EditEvent::Finished { id: spec.id });
        assert!(filtering(&events, spec.id));
    }

    #[test]
    fn cache_misses_when_clip_or_lower_layers_change() {
        let (_directory, octree) = octree(8);
        let mut scene = two_cloud_scene();
        let lower = scene.select(KEY, plane(), true).unwrap();
        scene.commit_selection(Some(6));
        let spec = scene.select(KEY, ror(), true).unwrap();
        let mut jobs = EditJobs::new(|| {});
        let stack = scene.edits.clone();
        let run = |jobs: &mut EditJobs, spec: nebula_core::edits::LayerSpec| {
            jobs.restart(&stack, 1, octree.clone(), spec.clone(), Vec::new());
            let mut events = Vec::new();
            poll_until(jobs, &mut events, EditEvent::Finished { id: spec.id });
            filtering(&events, spec.id)
        };
        assert!(run(&mut jobs, spec.clone()));
        assert!(!run(&mut jobs, spec.clone()));

        // A clip box that keeps every point still changes the key.
        scene.edits.update(spec.id, |layer| {
            layer.spec.clip = Some(CloudClip {
                min: [0.0; 3],
                max: [1.0; 3],
                keep_inside: true,
                yaw: 0.0,
            });
        });
        let spec = scene.edits.get(spec.id).unwrap().layer.spec;
        assert!(run(&mut jobs, spec.clone()));

        // So does turning it.
        scene.edits.update(spec.id, |layer| {
            layer.spec.clip.as_mut().unwrap().yaw = 0.5;
        });
        let spec = scene.edits.get(spec.id).unwrap().layer.spec;
        assert!(run(&mut jobs, spec.clone()));

        scene.restore_edit(lower.id);
        assert!(run(&mut jobs, spec.clone()));
        assert!(scene.undo());
        assert!(run(&mut jobs, spec));
    }

    #[test]
    fn invalid_filter_fails() {
        let (_directory, octree) = octree(0);
        let mut scene = two_cloud_scene();
        let op = SelectOp::Add(LayerKind::Filter(FilterSpec::RadiusOutlier {
            radius: 0.0,
            min_neighbours: 4,
        }));
        let spec = scene.select(KEY, op, true).unwrap();
        let mut jobs = EditJobs::new(|| {});
        jobs.submit(&scene.edits, 1, octree, spec.clone(), Vec::new());
        let mut events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(300);
        while !events
            .iter()
            .any(|event| matches!(event, EditEvent::Failed { id, .. } if *id == spec.id))
        {
            assert!(Instant::now() < deadline, "no Failed in {events:?}");
            events.extend(jobs.poll());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!jobs.is_busy());
    }

    #[test]
    fn filter_delete_names_the_filter() {
        let mut scene = two_cloud_scene();
        let spec = scene.select(KEY, ror(), true).unwrap();
        assert_eq!(scene.commit_selection(None), Some(spec.id));
        let entry = scene
            .classes
            .entries()
            .find(|entry| entry.index == spec.target)
            .unwrap();
        assert_eq!(entry.name, "Deleted — Radius outlier #1");
    }

    #[test]
    fn eligible_mask_drops_hidden_classes_and_clipped_points() {
        let data = NodeData {
            positions: vec![[0.0; 3], [1.0; 3], [5.0; 3]],
            classification: Some(vec![2, 6, 2]),
            ..Default::default()
        };
        let visible = HashSet::from([2]);
        let clip = Some(CloudClip {
            min: [-1.0; 3],
            max: [2.0; 3],
            keep_inside: true,
            yaw: 0.0,
        });
        let mask = eligible_mask(&EditStack::default(), 1, &visible, clip, "r", &data);
        assert_eq!(mask, [true, false, false]);

        // A box long on Y after a quarter turn: it was thin in Y before.
        let turned = Some(CloudClip {
            min: [-1.0, -0.1, -1.0],
            max: [1.0, 0.1, 1.0],
            keep_inside: true,
            yaw: std::f64::consts::FRAC_PI_2,
        });
        let data = NodeData {
            positions: vec![[0.0, 0.5, 0.0], [0.5, 0.0, 0.0]],
            classification: Some(vec![2, 2]),
            ..Default::default()
        };
        let mask = eligible_mask(&EditStack::default(), 1, &visible, turned, "r", &data);
        assert_eq!(mask, [true, false]);
    }
}
