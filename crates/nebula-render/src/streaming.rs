use std::cmp::Ordering as CmpOrdering;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use glam::DVec3;
use nebula_core::{NodeData, NodeId, Octree};

use crate::budget::{decoded_charge, Budget, Reservation};
use crate::gpu::CloudMetadata;
use crate::picking::resolve_hit;
use crate::selection::{blend_counts, node_priority};
use crate::{select_nodes, Camera, CloudKey, CloudView, DrawNode, NodeKey, NodeSnapshot, PickHit};

const REQUEST_CAPACITY: usize = 32;
const RESULT_CAPACITY: usize = 8;
const READ_WORKERS: usize = 2;
const CANDIDATES_PER_ITERATION: usize = 4096;

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Default)]
struct WakeNotifier {
    callback: Arc<Mutex<Option<WakeCallback>>>,
}

impl WakeNotifier {
    fn set(&self, callback: WakeCallback) {
        *self
            .callback
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(callback);
    }

    fn notify(&self) {
        let callback = self
            .callback
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        if let Some(callback) = callback {
            callback();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamRequest {
    Read(NodeKey),
    Expand(NodeKey),
}

#[derive(Debug)]
pub struct DecodedNode {
    pub key: NodeKey,
    pub data: NodeData,
    pub reservation: Reservation,
}

/// Class index per point of a node, by node name, or `None` to keep the
/// source classification. Runs on the read workers.
pub type ClassOverlay = Arc<dyn Fn(&str, &NodeData) -> Option<Vec<u32>> + Send + Sync>;

/// Display value per point of a node, by node name, NaN where a point has
/// none, or `None` for no value. Runs on the read workers.
pub type ScalarOverlay = Arc<dyn Fn(&str, &NodeData) -> Option<Vec<f32>> + Send + Sync>;

/// A cloud's scalar overlay and its stamp, which changes with every overlay
/// set, so a node read under an earlier overlay can be told from a current one.
#[derive(Clone, Default)]
pub(crate) struct ScalarSlot {
    pub stamp: u64,
    pub overlay: Option<ScalarOverlay>,
}

/// Per-cloud overlays the read workers apply to every node they read.
#[derive(Clone, Default)]
pub(crate) struct Overlays {
    pub class: Arc<RwLock<HashMap<CloudKey, ClassOverlay>>>,
    pub scalar: Arc<RwLock<HashMap<CloudKey, ScalarSlot>>>,
}

pub(crate) enum WorkerMessage {
    /// A node and the scalar stamp it was read under.
    Decoded(DecodedNode, u64),
    Detached(CloudKey),
    Error {
        cloud: CloudKey,
        message: String,
    },
    Pick {
        request: u64,
        cloud: CloudKey,
        hit: Result<PickHit, String>,
    },
}

pub(crate) enum Control {
    Attach {
        key: CloudKey,
        octree: Arc<Octree>,
    },
    Detach(CloudKey),
    Evicted(NodeKey),
    Pick {
        request: u64,
        key: NodeKey,
        record_index: u32,
    },
}

#[derive(Clone)]
pub(crate) struct ViewUpdate {
    pub revision: u64,
    pub camera: Camera,
    pub viewport: [u32; 2],
    pub clouds: Vec<CloudView>,
    pub point_budget: u64,
    /// Children of a node at most this many pixels of spacing are skipped.
    pub refine_floor: f64,
}

#[derive(Default)]
pub(crate) struct SelectionOutput {
    pub revision: u64,
    pub nodes: Vec<DrawNode>,
    /// Every node the selection draws, resident or not, so uploads can size
    /// each node's share before it first lands. `nodes` keeps only the
    /// drawable ones.
    pub wanted: Vec<DrawNode>,
    /// The selection for `revision` has nothing left to visit.
    pub done: bool,
    /// The point budget cut the selection for `revision`.
    pub truncated: bool,
}

pub(crate) struct WorkerSystem {
    pub control: mpsc::Sender<Control>,
    pub latest_view: Arc<Mutex<Option<ViewUpdate>>>,
    pub latest_residents: Arc<Mutex<HashSet<NodeKey>>>,
    pub resident_revision: Arc<AtomicU64>,
    pub selection: Arc<Mutex<SelectionOutput>>,
    pub messages: Receiver<WorkerMessage>,
    pub metadata: Arc<Mutex<HashMap<u64, (CloudKey, CloudMetadata)>>>,
    pub budget: Budget,
    pub pending_loads: Arc<AtomicU32>,
    pub pending_uploads: Arc<AtomicU32>,
    pub overlays: Overlays,
    wake: WakeNotifier,
    #[cfg(test)]
    selection_gate: Arc<Mutex<Option<Arc<SelectionPublicationGate>>>>,
    shutdown: Arc<AtomicBool>,
    handles: Vec<JoinHandle<()>>,
}

impl WorkerSystem {
    pub fn start(cpu_bytes: u64) -> Self {
        let budget = Budget::new(cpu_bytes);
        let (control_tx, control_rx) = mpsc::channel();
        let (request_tx, request_rx) = mpsc::sync_channel(REQUEST_CAPACITY);
        let request_rx = Arc::new(Mutex::new(request_rx));
        let (message_tx, message_rx) = mpsc::sync_channel(RESULT_CAPACITY);
        let metadata = Arc::new(Mutex::new(HashMap::new()));
        let latest_view = Arc::new(Mutex::new(None));
        let latest_residents = Arc::new(Mutex::new(HashSet::new()));
        let resident_revision = Arc::new(AtomicU64::new(0));
        let selection = Arc::new(Mutex::new(SelectionOutput::default()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let pending_loads = Arc::new(AtomicU32::new(0));
        let pending_uploads = Arc::new(AtomicU32::new(0));
        let wake = WakeNotifier::default();
        let overlays = Overlays::default();
        #[cfg(test)]
        let selection_gate = Arc::new(Mutex::new(None));

        let mut handles = Vec::with_capacity(READ_WORKERS + 1);
        for index in 0..READ_WORKERS {
            let receiver = Arc::clone(&request_rx);
            let messages = message_tx.clone();
            let worker_shutdown = Arc::clone(&shutdown);
            let loads = Arc::clone(&pending_loads);
            let uploads = Arc::clone(&pending_uploads);
            let worker_wake = wake.clone();
            let worker_overlays = overlays.clone();
            handles.push(
                thread::Builder::new()
                    .name(format!("nebula-read-{index}"))
                    .spawn(move || {
                        read_worker(
                            receiver,
                            messages,
                            worker_shutdown,
                            loads,
                            uploads,
                            worker_wake,
                            worker_overlays,
                        )
                    })
                    .expect("failed to spawn point reader"),
            );
        }

        let hierarchy_view = Arc::clone(&latest_view);
        let hierarchy_residents = Arc::clone(&latest_residents);
        let hierarchy_resident_revision = Arc::clone(&resident_revision);
        let hierarchy_selection = Arc::clone(&selection);
        let hierarchy_shutdown = Arc::clone(&shutdown);
        let hierarchy_loads = Arc::clone(&pending_loads);
        let hierarchy_budget = budget.clone();
        let hierarchy_metadata = Arc::clone(&metadata);
        let hierarchy_wake = wake.clone();
        #[cfg(test)]
        let hierarchy_selection_gate = Arc::clone(&selection_gate);
        handles.push(
            thread::Builder::new()
                .name("nebula-hierarchy".to_string())
                .spawn(move || {
                    hierarchy_worker(HierarchyWorkerInputs {
                        control_rx,
                        requests: request_tx,
                        message_tx,
                        metadata: hierarchy_metadata,
                        latest_view: hierarchy_view,
                        latest_residents: hierarchy_residents,
                        resident_revision_source: hierarchy_resident_revision,
                        selection: hierarchy_selection,
                        budget: hierarchy_budget,
                        budget_limit: cpu_bytes,
                        shutdown: hierarchy_shutdown,
                        pending_loads: hierarchy_loads,
                        wake: hierarchy_wake,
                        #[cfg(test)]
                        selection_gate: hierarchy_selection_gate,
                    })
                })
                .expect("failed to spawn hierarchy worker"),
        );

        Self {
            control: control_tx,
            latest_view,
            latest_residents,
            resident_revision,
            selection,
            messages: message_rx,
            metadata,
            budget,
            pending_loads,
            pending_uploads,
            overlays,
            wake,
            #[cfg(test)]
            selection_gate,
            shutdown,
            handles,
        }
    }

    pub(crate) fn set_wake_callback(&self, callback: WakeCallback) {
        self.wake.set(callback);
    }
}

impl Drop for WorkerSystem {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

struct ReadJob {
    key: NodeKey,
    octree: Arc<Octree>,
    lease: Arc<()>,
    cancelled: Arc<AtomicBool>,
    reservation: Reservation,
    /// `(request, record_index)` when this read resolves an inspected point.
    pick: Option<(u64, u32)>,
    #[cfg(test)]
    gate: Option<Arc<ReadGate>>,
}

#[cfg(test)]
struct ReadGate {
    started: std::sync::Barrier,
    release: std::sync::Barrier,
}

#[cfg(test)]
struct SelectionPublicationGate {
    started: std::sync::Barrier,
    release: std::sync::Barrier,
}

struct CloudState {
    key: CloudKey,
    octree: Arc<Octree>,
    lease: Arc<()>,
    cancelled: Arc<AtomicBool>,
    requested: HashSet<NodeKey>,
    queued: HashSet<NodeKey>,
    load_queue: VecDeque<NodeId>,
    snapshots: HashMap<NodeId, NodeSnapshot>,
    parents: HashMap<NodeId, NodeId>,
    failed_hierarchy: HashSet<NodeId>,
}

impl CloudState {
    fn new(key: CloudKey, octree: Arc<Octree>) -> Self {
        Self {
            key,
            octree,
            lease: Arc::new(()),
            cancelled: Arc::new(AtomicBool::new(false)),
            requested: HashSet::new(),
            queued: HashSet::new(),
            load_queue: VecDeque::new(),
            snapshots: HashMap::new(),
            parents: HashMap::new(),
            failed_hierarchy: HashSet::new(),
        }
    }

    fn snapshot(&self, node_id: NodeId, residents: &HashSet<NodeKey>) -> NodeSnapshot {
        let node = self.octree.node(node_id);
        let key = NodeKey {
            cloud: self.key,
            node: node_id,
        };
        NodeSnapshot {
            key,
            bounds: node.bbox,
            offset: DVec3::from_array(self.octree.metadata().offset),
            spacing: self.octree.metadata().spacing / 2f64.powi(node.level as i32),
            points: node.num_points,
            children: Vec::new(),
            resident: node.num_points == 0 || residents.contains(&key),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ScanCandidate {
    key: NodeKey,
    priority: f64,
}

impl PartialEq for ScanCandidate {
    fn eq(&self, other: &Self) -> bool {
        self.priority.to_bits() == other.priority.to_bits() && self.key == other.key
    }
}

impl Eq for ScanCandidate {}

impl PartialOrd for ScanCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(other))
    }
}

impl Ord for ScanCandidate {
    fn cmp(&self, other: &Self) -> CmpOrdering {
        self.priority
            .total_cmp(&other.priority)
            .then_with(|| other.key.cloud.id.cmp(&self.key.cloud.id))
            .then_with(|| other.key.cloud.generation.cmp(&self.key.cloud.generation))
            .then_with(|| other.key.node.0.cmp(&self.key.node.0))
    }
}

struct IncrementalSelection {
    remaining: u64,
    draws: HashMap<NodeKey, u32>,
    complete: HashSet<NodeKey>,
    queued: HashSet<NodeKey>,
    candidates: BinaryHeap<ScanCandidate>,
    /// Nodes drawn whole, as (key, error, points), for the blend at the cut.
    /// Roots drawn by the coarse pass stay out of it.
    explored: Vec<(NodeKey, f64, u32)>,
    /// Queued nodes the blend drew in part, still to demand from the loader.
    band: Vec<NodeSnapshot>,
    dirty: bool,
    done: bool,
    truncated: bool,
}

impl IncrementalSelection {
    fn new(roots: &[NodeSnapshot], view: &ViewUpdate) -> Self {
        let mut planned_roots = roots.to_vec();
        for root in &mut planned_roots {
            root.resident = true;
        }
        let coarse = select_nodes(
            &planned_roots,
            &view.clouds,
            &view.camera,
            view.viewport,
            view.point_budget,
        );
        let draws = coarse
            .into_iter()
            .map(|node| (node.key, node.count))
            .collect::<HashMap<_, _>>();
        let used = draws.values().map(|count| u64::from(*count)).sum::<u64>();
        let mut selection = Self {
            remaining: view.point_budget.saturating_sub(used),
            draws,
            complete: HashSet::new(),
            queued: HashSet::new(),
            candidates: BinaryHeap::new(),
            explored: Vec::new(),
            band: Vec::new(),
            dirty: true,
            done: false,
            truncated: false,
        };
        for root in roots {
            let drawn = selection.draws.get(&root.key).copied().unwrap_or(0);
            if drawn == root.points {
                selection.complete.insert(root.key);
            } else {
                selection.enqueue(root, view);
            }
        }
        selection
    }

    fn demands_root(&self, root: &NodeSnapshot) -> bool {
        self.draws.get(&root.key).copied().unwrap_or(0) > 0
            || (root.points == 0 && self.remaining > 0)
    }

    fn enqueue(&mut self, snapshot: &NodeSnapshot, view: &ViewUpdate) {
        if self.remaining == 0
            || self.complete.contains(&snapshot.key)
            || !self.queued.insert(snapshot.key)
        {
            return;
        }
        let Some(cloud_view) = view
            .clouds
            .iter()
            .find(|cloud| cloud.key == snapshot.key.cloud)
        else {
            self.queued.remove(&snapshot.key);
            return;
        };
        if let Some(priority) = node_priority(snapshot, cloud_view, &view.camera, view.viewport) {
            self.candidates.push(ScanCandidate {
                key: snapshot.key,
                priority,
            });
        } else {
            self.queued.remove(&snapshot.key);
        }
    }

    fn expanded(&mut self, snapshot: &NodeSnapshot, children: &[NodeSnapshot], view: &ViewUpdate) {
        let above_floor = view
            .clouds
            .iter()
            .find(|cloud| cloud.key == snapshot.key.cloud)
            .and_then(|cloud| node_priority(snapshot, cloud, &view.camera, view.viewport))
            .is_some_and(|priority| priority > view.refine_floor);
        if above_floor && self.remaining > 0 && self.complete.contains(&snapshot.key) {
            for child in children {
                self.enqueue(child, view);
            }
        }
    }

    fn step(&mut self, clouds: &HashMap<CloudKey, CloudState>) -> Option<NodeSnapshot> {
        let next = self.next(clouds);
        if next.is_none() && !self.done {
            self.done = true;
            self.dirty = true;
        }
        next
    }

    fn next(&mut self, clouds: &HashMap<CloudKey, CloudState>) -> Option<NodeSnapshot> {
        if let Some(demanded) = self.band.pop() {
            return Some(demanded);
        }
        if self.remaining == 0 {
            self.queued.clear();
            return self.blend(clouds);
        }
        let candidate = self.candidates.pop()?;
        self.queued.remove(&candidate.key);
        let snapshot = clouds
            .get(&candidate.key.cloud)
            .and_then(|cloud| cloud.snapshots.get(&candidate.key.node))?;
        let snapshot = snapshot.clone();
        let drawn = self.draws.get(&snapshot.key).copied().unwrap_or(0);
        let needed = u64::from(snapshot.points.saturating_sub(drawn));
        if needed > self.remaining {
            // Whole nodes only, as in `select_nodes`: at the cut, blend.
            self.candidates.push(candidate);
            self.queued.clear();
            return self.blend(clouds);
        }
        if drawn == 0 && needed > 0 {
            self.explored
                .push((snapshot.key, candidate.priority, snapshot.points));
        }
        let count = needed as u32;
        if count > 0 {
            *self.draws.entry(snapshot.key).or_default() += count;
            self.remaining -= u64::from(count);
            self.dirty = true;
        }
        if drawn + count == snapshot.points {
            self.complete.insert(snapshot.key);
        }
        Some(snapshot)
    }

    /// Trades the whole-node cut for `blend_counts` over every explored and
    /// queued node, then demands the queued ones it draws, one per step.
    fn blend(&mut self, clouds: &HashMap<CloudKey, CloudState>) -> Option<NodeSnapshot> {
        self.truncated = true;
        let pool = self.remaining
            + self
                .explored
                .iter()
                .map(|&(_, _, points)| u64::from(points))
                .sum::<u64>();
        let mut queued = HashMap::new();
        for candidate in std::mem::take(&mut self.candidates) {
            let Some(snapshot) = clouds
                .get(&candidate.key.cloud)
                .and_then(|cloud| cloud.snapshots.get(&candidate.key.node))
            else {
                continue;
            };
            if snapshot.points > 0 && !self.draws.contains_key(&candidate.key) {
                self.explored
                    .push((candidate.key, candidate.priority, snapshot.points));
                queued.insert(candidate.key, snapshot.clone());
            }
        }
        self.remaining = 0;
        if queued.is_empty() {
            return None;
        }
        for (key, count) in blend_counts(&self.explored, pool) {
            if count == 0 {
                self.draws.remove(&key);
                self.complete.remove(&key);
            } else {
                self.draws.insert(key, count);
                if let Some(snapshot) = queued.remove(&key) {
                    self.band.push(snapshot);
                }
            }
        }
        self.explored.clear();
        self.dirty = true;
        self.band.pop()
    }

    /// The drawable nodes (resident ancestor chain), every wanted node, and
    /// whether the selection is done and was truncated.
    fn take_output(
        &mut self,
        clouds: &HashMap<CloudKey, CloudState>,
    ) -> Option<(Vec<DrawNode>, Vec<DrawNode>, bool, bool)> {
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        let mut wanted = self
            .draws
            .iter()
            .filter(|(_, count)| **count > 0)
            .map(|(key, count)| DrawNode {
                key: *key,
                count: *count,
            })
            .collect::<Vec<_>>();
        wanted.sort_by_key(|node| {
            (
                node.key.cloud.id,
                node.key.cloud.generation,
                node.key.node.0,
            )
        });
        let nodes = wanted
            .iter()
            .copied()
            .filter(|node| {
                clouds
                    .get(&node.key.cloud)
                    .is_some_and(|cloud| resident_ancestor_chain(cloud, node.key.node))
            })
            .collect();
        Some((nodes, wanted, self.done, self.truncated))
    }
}

fn resident_ancestor_chain(cloud: &CloudState, mut node: NodeId) -> bool {
    loop {
        let Some(snapshot) = cloud.snapshots.get(&node) else {
            return false;
        };
        if snapshot.points > 0 && !snapshot.resident {
            return false;
        }
        let Some(parent) = cloud.parents.get(&node).copied() else {
            return true;
        };
        node = parent;
    }
}

struct HierarchyWorkerInputs {
    control_rx: Receiver<Control>,
    requests: SyncSender<ReadJob>,
    message_tx: SyncSender<WorkerMessage>,
    metadata: Arc<Mutex<HashMap<u64, (CloudKey, CloudMetadata)>>>,
    latest_view: Arc<Mutex<Option<ViewUpdate>>>,
    latest_residents: Arc<Mutex<HashSet<NodeKey>>>,
    resident_revision_source: Arc<AtomicU64>,
    selection: Arc<Mutex<SelectionOutput>>,
    budget: Budget,
    budget_limit: u64,
    shutdown: Arc<AtomicBool>,
    pending_loads: Arc<AtomicU32>,
    wake: WakeNotifier,
    #[cfg(test)]
    selection_gate: Arc<Mutex<Option<Arc<SelectionPublicationGate>>>>,
}

fn hierarchy_worker(inputs: HierarchyWorkerInputs) {
    let HierarchyWorkerInputs {
        control_rx: controls,
        requests,
        message_tx: messages,
        metadata: pending_metadata,
        latest_view,
        latest_residents,
        resident_revision_source,
        selection,
        budget,
        budget_limit,
        shutdown,
        pending_loads,
        wake,
        #[cfg(test)]
        selection_gate,
    } = inputs;
    let mut clouds = HashMap::<CloudKey, CloudState>::new();
    let mut residents = HashSet::<NodeKey>::new();
    let mut resident_revision = 0u64;
    let mut detaching = Vec::<(CloudKey, Weak<()>)>::new();
    let mut view_revision = 0u64;
    let mut active_view: Option<ViewUpdate> = None;
    let mut scan = BinaryHeap::<ScanCandidate>::new();
    let mut incremental_selection: Option<IncrementalSelection> = None;
    let mut delivered_hierarchy_errors = HashSet::<CloudKey>::new();
    let mut pending_hierarchy_errors = HashMap::<CloudKey, String>::new();
    let mut picks = VecDeque::<(u64, NodeKey, u32)>::new();

    while !shutdown.load(Ordering::Acquire) {
        loop {
            match controls.try_recv() {
                Ok(Control::Attach { key, octree }) => {
                    let obsolete = clouds
                        .keys()
                        .copied()
                        .filter(|other| other.id == key.id && *other != key)
                        .collect::<Vec<_>>();
                    for old in obsolete {
                        let mut pending = pending_metadata
                            .lock()
                            .unwrap_or_else(|poison| poison.into_inner());
                        if pending
                            .get(&old.id)
                            .is_some_and(|(queued, _)| *queued == old)
                        {
                            pending.remove(&old.id);
                        }
                        drop(pending);
                        detach_cloud(
                            &mut clouds,
                            &mut residents,
                            &mut detaching,
                            &mut delivered_hierarchy_errors,
                            &mut pending_hierarchy_errors,
                            old,
                        );
                    }
                    let root = octree.read_node(octree.root()).unwrap_or_default();
                    let cloud_metadata =
                        CloudMetadata::from_metadata(octree.metadata(), &root.positions);
                    clouds.insert(key, CloudState::new(key, octree));
                    {
                        pending_metadata
                            .lock()
                            .unwrap_or_else(|poison| poison.into_inner())
                            .insert(key.id, (key, cloud_metadata));
                    }
                    wake.notify();
                }
                Ok(Control::Detach(key)) => {
                    let mut pending = pending_metadata
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    if pending
                        .get(&key.id)
                        .is_some_and(|(queued, _)| *queued == key)
                    {
                        pending.remove(&key.id);
                    }
                    drop(pending);
                    detach_cloud(
                        &mut clouds,
                        &mut residents,
                        &mut detaching,
                        &mut delivered_hierarchy_errors,
                        &mut pending_hierarchy_errors,
                        key,
                    );
                }
                Ok(Control::Evicted(key)) => {
                    if let Some(cloud) = clouds.get_mut(&key.cloud) {
                        cloud.requested.remove(&key);
                        // This view may have walked past it while it was still
                        // requested: walk it again.
                        if incremental_selection
                            .as_ref()
                            .is_some_and(|selection| selection.draws.contains_key(&key))
                        {
                            scan.push(ScanCandidate {
                                key,
                                priority: f64::INFINITY,
                            });
                        }
                    }
                }
                Ok(Control::Pick {
                    request,
                    key,
                    record_index,
                }) => {
                    // The engine abandons all but its two newest resolutions.
                    if picks.len() == 2 {
                        picks.pop_front();
                    }
                    picks.push_back((request, key, record_index));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        service_picks(
            &mut picks,
            &clouds,
            &requests,
            &messages,
            &budget,
            budget_limit,
            &pending_loads,
            &wake,
        );

        let newest = latest_view
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();

        let next_resident_revision = resident_revision_source.load(Ordering::Acquire);
        if next_resident_revision != resident_revision {
            resident_revision = next_resident_revision;
            residents = latest_residents
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .clone();
            for cloud in clouds.values_mut() {
                for snapshot in cloud.snapshots.values_mut() {
                    snapshot.resident = snapshot.points == 0 || residents.contains(&snapshot.key);
                }
            }
        }

        if let Some(newest) = newest {
            if newest.revision != view_revision {
                view_revision = newest.revision;
                scan.clear();
                for cloud in clouds.values_mut() {
                    while let Some(node_id) = cloud.load_queue.pop_front() {
                        cloud.queued.remove(&NodeKey {
                            cloud: cloud.key,
                            node: node_id,
                        });
                    }
                }
                let roots = visible_roots(&clouds, &residents, &newest);
                for root in &roots {
                    if let Some(cloud) = clouds.get_mut(&root.key.cloud) {
                        cloud.snapshots.insert(root.key.node, root.clone());
                    }
                }
                let selection_state = IncrementalSelection::new(&roots, &newest);
                for root in &roots {
                    if selection_state.demands_root(root) {
                        let cloud_view = newest
                            .clouds
                            .iter()
                            .find(|cloud| cloud.key == root.key.cloud)
                            .expect("visible root has a cloud view");
                        if let Some(priority) =
                            node_priority(root, cloud_view, &newest.camera, newest.viewport)
                        {
                            scan.push(ScanCandidate {
                                key: root.key,
                                priority,
                            });
                        }
                    }
                }
                incremental_selection = Some(selection_state);
                active_view = Some(newest);
            }
        }

        if let Some(view) = active_view.as_ref() {
            let views = view
                .clouds
                .iter()
                .filter(|cloud| cloud.visible)
                .map(|cloud| (cloud.key, cloud))
                .collect::<HashMap<_, _>>();
            let mut work = 0usize;
            while work < CANDIDATES_PER_ITERATION {
                let mut progressed = false;
                if let Some(candidate) = scan.pop() {
                    work += 1;
                    progressed = true;
                    let Some(cloud_view) = views.get(&candidate.key.cloud).copied() else {
                        continue;
                    };
                    let Some(cloud) = clouds.get_mut(&candidate.key.cloud) else {
                        continue;
                    };
                    let mut snapshot = cloud.snapshot(candidate.key.node, &residents);
                    if node_priority(&snapshot, cloud_view, &view.camera, view.viewport).is_none() {
                        continue;
                    }

                    let children = if cloud.failed_hierarchy.contains(&candidate.key.node) {
                        Vec::new()
                    } else {
                        match cloud.octree.try_children(candidate.key.node) {
                            Ok(children) => children,
                            Err(error) => {
                                cloud.failed_hierarchy.insert(candidate.key.node);
                                if !delivered_hierarchy_errors.contains(&cloud.key) {
                                    pending_hierarchy_errors.entry(cloud.key).or_insert_with(
                                        || {
                                            format!(
                                                "cannot expand hierarchy node {}: {error}",
                                                candidate.key.node.0
                                            )
                                        },
                                    );
                                }
                                Vec::new()
                            }
                        }
                    };
                    snapshot.children = children
                        .iter()
                        .map(|child| NodeKey {
                            cloud: cloud.key,
                            node: *child,
                        })
                        .collect();
                    let child_snapshots = children
                        .iter()
                        .map(|child| cloud.snapshot(*child, &residents))
                        .collect::<Vec<_>>();
                    cloud.snapshots.insert(candidate.key.node, snapshot.clone());
                    for child in &child_snapshots {
                        cloud.snapshots.insert(child.key.node, child.clone());
                        cloud.parents.insert(child.key.node, candidate.key.node);
                    }
                    if let Some(selection_state) = incremental_selection.as_mut() {
                        selection_state.expanded(&snapshot, &child_snapshots, view);
                    }

                    if snapshot.points > 0
                        && !snapshot.resident
                        && !cloud.requested.contains(&snapshot.key)
                        && cloud.queued.insert(snapshot.key)
                    {
                        cloud.load_queue.push_back(candidate.key.node);
                    }
                }

                if work < CANDIDATES_PER_ITERATION && scan.is_empty() {
                    if let Some(selection_state) = incremental_selection.as_mut() {
                        if let Some(demanded) = selection_state.step(&clouds) {
                            work += 1;
                            progressed = true;
                            let Some(cloud_view) = views.get(&demanded.key.cloud).copied() else {
                                continue;
                            };
                            if let Some(priority) =
                                node_priority(&demanded, cloud_view, &view.camera, view.viewport)
                            {
                                scan.push(ScanCandidate {
                                    key: demanded.key,
                                    priority,
                                });
                            }
                        }
                    }
                }
                if !progressed {
                    break;
                }
            }

            service_load_queues(
                &mut clouds,
                &requests,
                &messages,
                &budget,
                budget_limit,
                &pending_loads,
                &wake,
            );

            if let Some((selected, wanted, done, truncated)) = incremental_selection
                .as_mut()
                .and_then(|selection| selection.take_output(&clouds))
            {
                #[cfg(test)]
                {
                    let gate = selection_gate
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .take();
                    if let Some(gate) = gate {
                        gate.started.wait();
                        gate.release.wait();
                    }
                }
                let published = {
                    let mut output = selection
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    if view_revision == view.revision {
                        output.revision = view.revision;
                        output.nodes = selected;
                        output.wanted = wanted;
                        output.done = done;
                        output.truncated = truncated;
                        true
                    } else {
                        false
                    }
                };
                if published {
                    wake.notify();
                }
            }
        }

        flush_hierarchy_errors(
            &messages,
            &mut pending_hierarchy_errors,
            &mut delivered_hierarchy_errors,
            &wake,
        );
        poll_detaches(&messages, &mut detaching, &wake);
        thread::sleep(Duration::from_millis(1));
    }
}

fn visible_roots(
    clouds: &HashMap<CloudKey, CloudState>,
    residents: &HashSet<NodeKey>,
    view: &ViewUpdate,
) -> Vec<NodeSnapshot> {
    let mut roots = Vec::new();
    let mut visible = view
        .clouds
        .iter()
        .filter(|cloud| cloud.visible)
        .collect::<Vec<_>>();
    visible.sort_by_key(|cloud| (cloud.key.id, cloud.key.generation));
    for cloud_view in visible {
        let Some(cloud) = clouds.get(&cloud_view.key) else {
            continue;
        };
        let snapshot = cloud.snapshot(cloud.octree.root(), residents);
        if node_priority(&snapshot, cloud_view, &view.camera, view.viewport).is_some() {
            roots.push(snapshot);
        }
    }
    roots
}

fn service_load_queues(
    clouds: &mut HashMap<CloudKey, CloudState>,
    requests: &SyncSender<ReadJob>,
    messages: &SyncSender<WorkerMessage>,
    budget: &Budget,
    budget_limit: u64,
    pending_loads: &AtomicU32,
    wake: &WakeNotifier,
) {
    let mut keys = clouds.keys().copied().collect::<Vec<_>>();
    keys.sort_by_key(|key| (key.id, key.generation));
    for key in keys {
        let Some(cloud) = clouds.get_mut(&key) else {
            continue;
        };
        while let Some(node_id) = cloud.load_queue.front().copied() {
            let node_key = NodeKey {
                cloud: cloud.key,
                node: node_id,
            };
            let node = cloud.octree.node(node_id);
            let charge = decoded_charge(cloud.octree.layout(), node.num_points);
            let Some(charge) = charge.filter(|charge| *charge <= budget_limit) else {
                let detail = match charge {
                    Some(charge) => format!(
                        "decoded node {} requires {charge} bytes, exceeding the CPU budget",
                        node_id.0
                    ),
                    None => format!("decoded size overflows for node {}", node_id.0),
                };
                match messages.try_send(WorkerMessage::Error {
                    cloud: cloud.key,
                    message: detail,
                }) {
                    Ok(()) => {
                        cloud.load_queue.pop_front();
                        cloud.queued.remove(&node_key);
                        cloud.requested.insert(node_key);
                        wake.notify();
                    }
                    Err(TrySendError::Full(_)) => break,
                    Err(TrySendError::Disconnected(_)) => return,
                }
                continue;
            };
            let Some(reservation) = budget.reserve(charge) else {
                break;
            };
            let job = ReadJob {
                key: node_key,
                octree: Arc::clone(&cloud.octree),
                lease: Arc::clone(&cloud.lease),
                cancelled: Arc::clone(&cloud.cancelled),
                reservation,
                pick: None,
                #[cfg(test)]
                gate: None,
            };
            pending_loads.fetch_add(1, Ordering::AcqRel);
            match requests.try_send(job) {
                Ok(()) => {
                    cloud.load_queue.pop_front();
                    cloud.queued.remove(&node_key);
                    cloud.requested.insert(node_key);
                    wake.notify();
                }
                Err(TrySendError::Full(_)) => {
                    pending_loads.fetch_sub(1, Ordering::AcqRel);
                    break;
                }
                Err(TrySendError::Disconnected(_)) => {
                    pending_loads.fetch_sub(1, Ordering::AcqRel);
                    return;
                }
            }
        }
    }
}

/// Rereads picked nodes through the bounded read queue under the decoded-memory
/// budget. Picks of closed clouds are dropped; the engine completes them.
#[allow(clippy::too_many_arguments)]
fn service_picks(
    picks: &mut VecDeque<(u64, NodeKey, u32)>,
    clouds: &HashMap<CloudKey, CloudState>,
    requests: &SyncSender<ReadJob>,
    messages: &SyncSender<WorkerMessage>,
    budget: &Budget,
    budget_limit: u64,
    pending_loads: &AtomicU32,
    wake: &WakeNotifier,
) {
    while let Some(&(request, key, record_index)) = picks.front() {
        let Some(cloud) = clouds.get(&key.cloud) else {
            picks.pop_front();
            continue;
        };
        let points = cloud.octree.node(key.node).num_points;
        let charge = decoded_charge(cloud.octree.layout(), points);
        let Some(charge) = charge.filter(|charge| *charge <= budget_limit) else {
            let message = format!(
                "cannot inspect node {}: its decoded points exceed the CPU budget",
                key.node.0
            );
            if messages
                .try_send(WorkerMessage::Pick {
                    request,
                    cloud: key.cloud,
                    hit: Err(message),
                })
                .is_err()
            {
                return;
            }
            picks.pop_front();
            wake.notify();
            continue;
        };
        let Some(reservation) = budget.reserve(charge) else {
            return;
        };
        pending_loads.fetch_add(1, Ordering::AcqRel);
        let job = ReadJob {
            key,
            octree: Arc::clone(&cloud.octree),
            lease: Arc::clone(&cloud.lease),
            cancelled: Arc::clone(&cloud.cancelled),
            reservation,
            pick: Some((request, record_index)),
            #[cfg(test)]
            gate: None,
        };
        if requests.try_send(job).is_err() {
            pending_loads.fetch_sub(1, Ordering::AcqRel);
            return;
        }
        picks.pop_front();
        wake.notify();
    }
}

fn flush_hierarchy_errors(
    messages: &SyncSender<WorkerMessage>,
    pending: &mut HashMap<CloudKey, String>,
    delivered: &mut HashSet<CloudKey>,
    wake: &WakeNotifier,
) {
    let mut keys = pending.keys().copied().collect::<Vec<_>>();
    keys.sort_by_key(|key| (key.id, key.generation));
    for key in keys {
        let Some(message) = pending.get(&key).cloned() else {
            continue;
        };
        match messages.try_send(WorkerMessage::Error {
            cloud: key,
            message,
        }) {
            Ok(()) => {
                pending.remove(&key);
                delivered.insert(key);
                wake.notify();
            }
            Err(TrySendError::Full(_)) => break,
            Err(TrySendError::Disconnected(_)) => return,
        }
    }
}

fn poll_detaches(
    messages: &SyncSender<WorkerMessage>,
    detaching: &mut Vec<(CloudKey, Weak<()>)>,
    wake: &WakeNotifier,
) {
    let mut index = 0;
    while index < detaching.len() {
        if detaching[index].1.upgrade().is_some() {
            index += 1;
            continue;
        }
        let key = detaching[index].0;
        match messages.try_send(WorkerMessage::Detached(key)) {
            Ok(()) => {
                detaching.swap_remove(index);
                wake.notify();
            }
            Err(TrySendError::Full(_)) => index += 1,
            Err(TrySendError::Disconnected(_)) => return,
        }
    }
}

fn detach_cloud(
    clouds: &mut HashMap<CloudKey, CloudState>,
    residents: &mut HashSet<NodeKey>,
    detaching: &mut Vec<(CloudKey, Weak<()>)>,
    delivered_errors: &mut HashSet<CloudKey>,
    pending_errors: &mut HashMap<CloudKey, String>,
    key: CloudKey,
) {
    if let Some(cloud) = clouds.remove(&key) {
        cloud.cancelled.store(true, Ordering::Release);
        residents.retain(|node| node.cloud != key);
        delivered_errors.remove(&key);
        pending_errors.remove(&key);
        detaching.push((key, Arc::downgrade(&cloud.lease)));
    }
}

fn read_worker(
    requests: Arc<Mutex<Receiver<ReadJob>>>,
    messages: SyncSender<WorkerMessage>,
    shutdown: Arc<AtomicBool>,
    pending_loads: Arc<AtomicU32>,
    pending_uploads: Arc<AtomicU32>,
    wake: WakeNotifier,
    overlays: Overlays,
) {
    while !shutdown.load(Ordering::Acquire) {
        let request = requests
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .recv_timeout(Duration::from_millis(5));
        let job = match request {
            Ok(job) => job,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        execute_read(
            job,
            &messages,
            &shutdown,
            &pending_uploads,
            &wake,
            &overlays,
        );
        pending_loads.fetch_sub(1, Ordering::AcqRel);
    }
}

fn execute_read(
    job: ReadJob,
    messages: &SyncSender<WorkerMessage>,
    shutdown: &AtomicBool,
    pending_uploads: &AtomicU32,
    wake: &WakeNotifier,
    overlays: &Overlays,
) {
    if job.cancelled.load(Ordering::Acquire) || shutdown.load(Ordering::Acquire) {
        return;
    }
    #[cfg(test)]
    if let Some(gate) = &job.gate {
        gate.started.wait();
        gate.release.wait();
    }
    if job.cancelled.load(Ordering::Acquire) || shutdown.load(Ordering::Acquire) {
        return;
    }
    let data = match job.octree.read_node(job.key.node) {
        Ok(data) => data,
        Err(error) => {
            let cloud = job.key.cloud;
            let message = format!("cannot read node {}: {error}", job.key.node.0);
            let _ = send_cancellable(
                messages,
                match job.pick {
                    Some((request, _)) => WorkerMessage::Pick {
                        request,
                        cloud,
                        hit: Err(message),
                    },
                    None => WorkerMessage::Error { cloud, message },
                },
                &job.cancelled,
                shutdown,
                pending_uploads,
                wake,
            );
            return;
        }
    };
    if let Some((request, record_index)) = job.pick {
        let node_name = job.octree.node_name(job.key.node);
        let hit = resolve_hit(job.key.cloud, node_name, &data, record_index);
        drop(data);
        let _ = send_cancellable(
            messages,
            WorkerMessage::Pick {
                request,
                cloud: job.key.cloud,
                hit,
            },
            &job.cancelled,
            shutdown,
            pending_uploads,
            wake,
        );
        return;
    }
    let overlay = overlays
        .class
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&job.key.cloud)
        .cloned();
    let mut data = data;
    if let Some(overlay) = overlay {
        data.class_override = overlay(&job.octree.node_name(job.key.node), &data);
    }
    let scalar = overlays
        .scalar
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&job.key.cloud)
        .cloned()
        .unwrap_or_default();
    if let Some(overlay) = scalar.overlay {
        data.scalar = overlay(&job.octree.node_name(job.key.node), &data);
    }
    let ReadJob {
        key,
        reservation,
        lease,
        cancelled,
        ..
    } = job;
    let _lease = lease;
    let _ = send_cancellable(
        messages,
        WorkerMessage::Decoded(
            DecodedNode {
                key,
                data,
                reservation,
            },
            scalar.stamp,
        ),
        &cancelled,
        shutdown,
        pending_uploads,
        wake,
    );
}

fn send_cancellable(
    messages: &SyncSender<WorkerMessage>,
    mut message: WorkerMessage,
    cancelled: &AtomicBool,
    shutdown: &AtomicBool,
    pending_uploads: &AtomicU32,
    wake: &WakeNotifier,
) -> bool {
    let counts_upload = matches!(&message, WorkerMessage::Decoded(..));
    loop {
        if cancelled.load(Ordering::Acquire) || shutdown.load(Ordering::Acquire) {
            return false;
        }
        if counts_upload {
            pending_uploads.fetch_add(1, Ordering::AcqRel);
        }
        match messages.try_send(message) {
            Ok(()) => {
                wake.notify();
                return true;
            }
            Err(TrySendError::Full(returned)) => {
                if counts_upload {
                    pending_uploads.fetch_sub(1, Ordering::AcqRel);
                }
                message = returned;
                thread::yield_now();
            }
            Err(TrySendError::Disconnected(_)) => {
                if counts_upload {
                    pending_uploads.fetch_sub(1, Ordering::AcqRel);
                }
                return false;
            }
        }
    }
}

pub(crate) fn decrement_pending(counter: &AtomicU32) {
    counter.fetch_sub(1, Ordering::AcqRel);
}

pub(crate) fn next_revision(counter: &AtomicU64) -> u64 {
    counter.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use nebula_core::format::hierarchy::{encode_hierarchy, TreeNode};
    use nebula_core::format::layout::RecordLayout;
    use nebula_core::format::metadata::{BoundingBox, HierarchyInfo, Metadata, Quantizer};
    use nebula_core::{Aabb, NodeId};

    use super::*;

    fn tiny_octree(points: usize) -> (tempfile::TempDir, Arc<Octree>) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("barrier.octree");
        std::fs::create_dir_all(&path).unwrap();
        let attributes = RecordLayout::standard_attributes(false, false, false, &[]);
        let layout = RecordLayout::from_attributes(&attributes).unwrap();
        let quantizer = Quantizer {
            offset: [0.0; 3],
            scale: [0.001; 3],
        };
        let mut bytes = Vec::new();
        for position in [[-0.5; 3], [0.5; 3]].into_iter().take(points) {
            layout.write_record(
                &mut bytes,
                quantizer.quantize(position),
                None,
                None,
                None,
                &[],
            );
        }
        let tree = TreeNode {
            num_points: points as u32,
            byte_offset: 0,
            byte_size: bytes.len() as i64,
            children: Default::default(),
        };
        let hierarchy = encode_hierarchy(&tree, 8);
        std::fs::write(path.join("octree.bin"), bytes).unwrap();
        std::fs::write(path.join("hierarchy.bin"), hierarchy.bytes).unwrap();
        let bounds = Aabb::new([-1.0; 3], [1.0; 3]);
        Metadata {
            version: "2.0".to_string(),
            name: "barrier".to_string(),
            description: String::new(),
            points: points as u64,
            projection: String::new(),
            hierarchy: HierarchyInfo {
                first_chunk_size: hierarchy.first_chunk_size,
                step_size: 8,
                depth: hierarchy.depth,
            },
            offset: [0.0; 3],
            scale: [0.001; 3],
            spacing: 0.5,
            bounding_box: BoundingBox {
                min: bounds.min,
                max: bounds.max,
            },
            encoding: "DEFAULT".to_string(),
            attributes,
            sources: Vec::new(),
        }
        .write(&path.join("metadata.json"))
        .unwrap();
        let octree = Arc::new(Octree::open(&path).unwrap());
        (directory, octree)
    }

    #[test]
    fn cancellation_while_reader_is_barrier_blocked_releases_reserved_bytes() {
        let (_directory, octree) = tiny_octree(2);
        let budget = Budget::new(1 << 20);
        let reservation = budget.reserve(256).unwrap();
        let (messages, results) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let lease = Arc::new(());
        let weak_lease = Arc::downgrade(&lease);
        let gate = Arc::new(ReadGate {
            started: Barrier::new(2),
            release: Barrier::new(2),
        });
        let shutdown = Arc::new(AtomicBool::new(false));
        let pending = Arc::new(AtomicU32::new(0));
        let job = ReadJob {
            key: NodeKey {
                cloud: CloudKey {
                    id: 1,
                    generation: 1,
                },
                node: NodeId(0),
            },
            octree,
            lease,
            cancelled: Arc::clone(&cancelled),
            reservation,
            pick: None,
            gate: Some(Arc::clone(&gate)),
        };
        let worker_shutdown = Arc::clone(&shutdown);
        let worker_pending = Arc::clone(&pending);
        let handle = thread::spawn(move || {
            execute_read(
                job,
                &messages,
                &worker_shutdown,
                &worker_pending,
                &WakeNotifier::default(),
                &Overlays::default(),
            );
        });

        gate.started.wait();
        assert_eq!(budget.used(), 256);
        cancelled.store(true, Ordering::Release);
        gate.release.wait();
        handle.join().unwrap();

        assert!(matches!(
            results.try_recv(),
            Err(TryRecvError::Empty | TryRecvError::Disconnected)
        ));
        assert_eq!(budget.used(), 0);
        assert!(weak_lease.upgrade().is_none());
    }

    #[test]
    fn an_evicted_node_the_view_still_draws_is_read_again() {
        let (_directory, octree) = tiny_octree(2);
        let key = CloudKey {
            id: 9,
            generation: 1,
        };
        let cloud = CloudView {
            scene_clip: None,
            section_clip: None,
            section_dim: false,
            key,
            visible: true,
            transform: crate::Transform::identity(DVec3::ZERO),
            clip: None,
            color: crate::ColorMode::Elevation,
            point_size: 2.0,
            fade: 1.0,
            color_from: None,
            pane: None,
        };
        let workers = WorkerSystem::start(1 << 20);
        workers
            .control
            .send(Control::Attach { key, octree })
            .unwrap();
        *workers.latest_view.lock().unwrap() = Some(ViewUpdate {
            revision: 1,
            camera: Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0),
            viewport: [640, 480],
            clouds: vec![cloud],
            point_budget: 100,
            refine_floor: 0.0,
        });
        let read = || match workers.messages.recv_timeout(Duration::from_secs(1)) {
            Ok(WorkerMessage::Decoded(node, _)) => node.key,
            _ => panic!("no decoded node"),
        };
        let node = read();
        workers.control.send(Control::Evicted(node)).unwrap();
        assert_eq!(read(), node, "reread without a new view");
    }

    #[test]
    fn completed_zero_load_selection_wakes_once_after_publication() {
        let (_directory, octree) = tiny_octree(0);
        let key = CloudKey {
            id: 9,
            generation: 1,
        };
        let mut hidden = CloudView {
            scene_clip: None,
            section_clip: None,
            section_dim: false,
            key,
            visible: false,
            transform: crate::Transform::identity(DVec3::ZERO),
            clip: None,
            color: crate::ColorMode::Elevation,
            point_size: 2.0,
            fade: 1.0,
            color_from: None,
            pane: None,
        };
        let camera = Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0);
        let workers = WorkerSystem::start(1 << 20);
        let (wake_tx, wake_rx) = mpsc::sync_channel(16);
        workers.set_wake_callback(Arc::new(move || {
            let _ = wake_tx.try_send(());
        }));
        workers
            .control
            .send(Control::Attach { key, octree })
            .unwrap();
        *workers
            .latest_view
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(ViewUpdate {
            revision: 1,
            camera: camera.clone(),
            viewport: [640, 480],
            clouds: vec![hidden.clone()],
            point_budget: 100,
            refine_floor: 0.0,
        });

        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        while workers
            .selection
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .revision
            != 1
        {
            assert!(std::time::Instant::now() < deadline);
            thread::yield_now();
        }
        while wake_rx.try_recv().is_ok() {}
        assert_eq!(workers.pending_loads.load(Ordering::Acquire), 0);
        assert_eq!(workers.pending_uploads.load(Ordering::Acquire), 0);
        assert!(matches!(
            wake_rx.recv_timeout(Duration::from_millis(20)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));

        let gate = Arc::new(SelectionPublicationGate {
            started: Barrier::new(2),
            release: Barrier::new(2),
        });
        *workers
            .selection_gate
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(Arc::clone(&gate));
        hidden.visible = true;
        *workers
            .latest_view
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(ViewUpdate {
            revision: 2,
            camera,
            viewport: [640, 480],
            clouds: vec![hidden],
            point_budget: 100,
            refine_floor: 0.0,
        });

        gate.started.wait();
        assert_eq!(workers.pending_loads.load(Ordering::Acquire), 0);
        assert_eq!(workers.pending_uploads.load(Ordering::Acquire), 0);
        assert!(matches!(wake_rx.try_recv(), Err(TryRecvError::Empty)));
        gate.release.wait();

        wake_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("selection publication must wake the consumer");
        assert_eq!(
            workers
                .selection
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .revision,
            2,
            "selection must be visible before callback"
        );
        assert!(matches!(
            wake_rx.recv_timeout(Duration::from_millis(20)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
    }
}
