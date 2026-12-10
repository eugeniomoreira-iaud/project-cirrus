//! The scene's edit layers and the background jobs that fill them.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;

use cirrus_core::edits::{merge_classes, select, ClassIndex, Layer, LayerSpec, Members};
use cirrus_core::{CancelToken, NodeData, Octree};
use cirrus_render::ClassOverlay;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerState {
    Active,
    /// Undone; redo makes it active again. Not saved.
    Undone,
    /// Its cloud's source no longer matches; never applied.
    SourceChanged,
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
}

fn base_classes(data: &NodeData) -> Vec<u8> {
    data.classification
        .clone()
        .unwrap_or_else(|| vec![0; data.len()])
}

impl EditStack {
    pub fn from_layers(layers: Vec<EditLayer>) -> Self {
        Self {
            layers: Arc::new(RwLock::new(layers)),
        }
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

    /// Every layer, in stack order.
    pub fn layers(&self) -> Vec<EditLayer> {
        self.read().clone()
    }

    pub fn next_id(&self) -> u64 {
        self.read()
            .iter()
            .map(|edit| edit.layer.spec.id)
            .max()
            .unwrap_or(0)
            + 1
    }

    pub fn push(&self, cloud: u64, spec: LayerSpec) {
        self.write().push(EditLayer {
            cloud,
            layer: Layer {
                spec,
                members: Members::default(),
                complete: false,
            },
            state: LayerState::Active,
        });
    }

    pub fn remove(&self, id: u64) -> Option<EditLayer> {
        let mut layers = self.write();
        let index = layers.iter().position(|edit| edit.layer.spec.id == id)?;
        Some(layers.remove(index))
    }

    /// Drops every layer of a closed cloud.
    pub fn remove_cloud(&self, cloud: u64) {
        self.write().retain(|edit| edit.cloud != cloud);
    }

    pub fn get(&self, id: u64) -> Option<EditLayer> {
        self.read()
            .iter()
            .find(|edit| edit.layer.spec.id == id)
            .cloned()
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
            .write()
            .iter_mut()
            .find(|edit| edit.layer.spec.id == id)
        {
            edit.state = state;
        }
    }

    fn update(&self, id: u64, change: impl FnOnce(&mut Layer)) {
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
        self.write()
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
    fn merged(&self, cloud: u64, node: &str, base: &[u8], until: Option<u64>) -> Vec<ClassIndex> {
        let layers = self.read();
        let applied = layers
            .iter()
            .take_while(|edit| Some(edit.layer.spec.id) != until)
            .filter(|edit| edit.cloud == cloud && edit.state == LayerState::Active)
            .map(|edit| &edit.layer)
            .collect::<Vec<_>>();
        merge_classes(base, node, &applied)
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
                    && edit.state == LayerState::Active
                    && edit.layer.members.get(node).is_some()
            });
            touched.then(|| stack.effective(cloud, node, &base_classes(data)))
        })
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

struct Job {
    stack: EditStack,
    cloud: u64,
    octree: Arc<Octree>,
    spec: LayerSpec,
    order: Vec<String>,
}

/// Selection jobs, first in first out, one running at a time. Job IDs are
/// layer IDs.
pub struct EditJobs {
    queue: VecDeque<Job>,
    /// Layer ID, cancel token, thread and persistent cloud ID.
    running: Option<(u64, CancelToken, JoinHandle<()>, u64)>,
    sender: Sender<EditEvent>,
    receiver: Receiver<EditEvent>,
    /// Events produced on this thread (cancelled queued jobs).
    local: Vec<EditEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl EditJobs {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            queue: VecDeque::new(),
            running: None,
            sender,
            receiver,
            local: Vec::new(),
            wake: Arc::new(wake),
        }
    }

    /// Queues the selection that fills layer `spec.id` of `stack`; `order`
    /// names the loaded nodes, done first.
    pub fn submit(
        &mut self,
        stack: &EditStack,
        cloud: u64,
        octree: Arc<Octree>,
        spec: LayerSpec,
        order: Vec<String>,
    ) -> u64 {
        let id = spec.id;
        self.queue.push_back(Job {
            stack: stack.clone(),
            cloud,
            octree,
            spec,
            order,
        });
        self.start_next();
        id
    }

    pub fn cancel(&mut self, id: u64) {
        if let Some(index) = self.queue.iter().position(|job| job.spec.id == id) {
            self.queue.remove(index);
            self.local.push(EditEvent::Cancelled { id });
        } else if let Some((running, cancel, _, _)) = &self.running {
            if *running == id {
                cancel.store(true, Ordering::Release);
            }
        }
    }

    /// Cancels the jobs of a closing cloud.
    pub fn cancel_cloud(&mut self, cloud: u64) {
        let ids = self
            .queue
            .iter()
            .filter(|job| job.cloud == cloud)
            .map(|job| job.spec.id)
            .chain(
                self.running
                    .as_ref()
                    .filter(|running| running.3 == cloud)
                    .map(|running| running.0),
            )
            .collect::<Vec<_>>();
        for id in ids {
            self.cancel(id);
        }
    }

    pub fn cancel_all(&mut self) {
        let ids = self
            .queue
            .iter()
            .map(|job| job.spec.id)
            .chain(self.running.as_ref().map(|running| running.0))
            .collect::<Vec<_>>();
        for id in ids {
            self.cancel(id);
        }
    }

    pub fn is_busy(&self) -> bool {
        self.running.is_some() || !self.queue.is_empty()
    }

    pub fn poll(&mut self) -> Vec<EditEvent> {
        let mut events = std::mem::take(&mut self.local);
        while let Ok(event) = self.receiver.try_recv() {
            let done = matches!(
                event,
                EditEvent::Finished { .. } | EditEvent::Failed { .. } | EditEvent::Cancelled { .. }
            );
            events.push(event);
            if done {
                if let Some((_, _, handle, _)) = self.running.take() {
                    let _ = handle.join();
                }
                self.start_next();
            }
        }
        events
    }

    fn start_next(&mut self) {
        if self.running.is_some() {
            return;
        }
        let Some(job) = self.queue.pop_front() else {
            return;
        };
        let (id, cloud) = (job.spec.id, job.cloud);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let token = Arc::clone(&cancel);
        let sender = self.sender.clone();
        let wake = Arc::clone(&self.wake);
        let handle = std::thread::Builder::new()
            .name(format!("cirrus-edit-{id}"))
            .spawn(move || {
                let send = |event| {
                    let _ = sender.send(event);
                    wake();
                };
                let Job {
                    stack,
                    cloud,
                    octree,
                    spec,
                    order,
                } = job;
                // Unused until the scheduling rewrite: every node is visited.
                let _ = order;
                let effective = |node: &str, data: &NodeData| {
                    stack.merged(cloud, node, &base_classes(data), Some(id))
                };
                let result = select(
                    &octree,
                    &spec,
                    &effective,
                    &|_| true,
                    &token,
                    &|done, total| send(EditEvent::Progress { id, done, total }),
                    &|node, points, indices| {
                        stack.update(id, |layer| layer.members.insert(node, points, indices));
                        send(EditEvent::Node {
                            id,
                            name: node.to_owned(),
                        });
                    },
                );
                send(match result {
                    Ok(_) => {
                        stack.update(id, |layer| layer.complete = true);
                        EditEvent::Finished { id }
                    }
                    Err(cirrus_core::Error::Cancelled) => EditEvent::Cancelled { id },
                    Err(error) => EditEvent::Failed {
                        id,
                        message: error.to_string(),
                    },
                });
            })
            .expect("failed to spawn edit job");
        self.running = Some((id, cancel, handle, cloud));
    }
}

impl Drop for EditJobs {
    fn drop(&mut self) {
        if let Some((_, cancel, handle, _)) = self.running.take() {
            cancel.store(true, Ordering::Release);
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use cirrus_core::edits::{LayerKind, PlaneGeometry};
    use cirrus_render::CloudKey;

    use super::{EditEvent, EditJobs, EditStack};
    use crate::scene::tests::two_cloud_scene;

    const KEY: CloudKey = CloudKey {
        id: 1,
        generation: 0,
    };

    fn plane() -> LayerKind {
        LayerKind::Plane(PlaneGeometry {
            point: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            tolerance: 10.0,
        })
    }

    #[test]
    fn undo_disables_the_layer_and_redo_restores_it() {
        let mut scene = two_cloud_scene();
        let spec = scene.add_edit(KEY, plane(), Some(6)).unwrap();
        scene
            .edits
            .update(spec.id, |layer| layer.members.insert("r", 3, vec![1]));
        assert_eq!(scene.edits.effective(1, "r", &[2, 2, 2]), [2, 6, 2]);
        assert_eq!(scene.edits.effective(2, "r", &[2, 2, 2]), [2, 2, 2]);

        assert!(scene.undo());
        assert_eq!(scene.edits.effective(1, "r", &[2, 2, 2]), [2, 2, 2]);
        assert_eq!(
            std::mem::take(&mut scene.pending_reloads),
            [(KEY, vec!["r".to_owned()])]
        );
        assert!(scene.redo());
        assert_eq!(scene.edits.effective(1, "r", &[2, 2, 2]), [2, 6, 2]);
        assert_eq!(scene.pending_reloads, [(KEY, vec!["r".to_owned()])]);
    }

    #[test]
    fn cancel_removes_layer_and_deletion_class() {
        let mut scene = two_cloud_scene();
        let spec = scene.add_edit(KEY, plane(), None).unwrap();
        assert_eq!(spec.target, 256);
        let deletion = scene.classes.entries().find(|entry| entry.index == 256);
        assert_eq!(deletion.unwrap().name, "Deleted — Plane #1");

        scene.discard_edit(spec.id);
        assert!(scene.edits.layers().is_empty());
        assert!(scene.classes.entries().all(|entry| entry.index != 256));
        assert!(!scene.undo(), "the discarded layer leaves no undo step");
    }

    #[test]
    fn jobs_run_one_at_a_time() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cloud.octree");
        crate::test_support::write_test_octree(&path, None);
        let octree = std::sync::Arc::new(cirrus_core::Octree::open(&path).unwrap());
        let mut scene = two_cloud_scene();
        let first = scene.add_edit(KEY, plane(), Some(6)).unwrap();
        let second = scene.add_edit(KEY, plane(), Some(7)).unwrap();
        let mut jobs = EditJobs::new(|| {});
        jobs.submit(&scene.edits, 1, octree.clone(), first.clone(), Vec::new());
        jobs.submit(&scene.edits, 1, octree, second.clone(), Vec::new());

        let mut events = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while events.last() != Some(&EditEvent::Finished { id: second.id }) {
            assert!(Instant::now() < deadline, "jobs never finished: {events:?}");
            events.extend(jobs.poll());
            std::thread::sleep(Duration::from_millis(2));
        }
        let finished = events
            .iter()
            .position(|event| *event == EditEvent::Finished { id: first.id })
            .unwrap();
        let id = |event: &EditEvent| match event {
            EditEvent::Progress { id, .. }
            | EditEvent::Node { id, .. }
            | EditEvent::Finished { id }
            | EditEvent::Failed { id, .. }
            | EditEvent::Cancelled { id } => *id,
        };
        assert!(events[..=finished]
            .iter()
            .all(|event| id(event) == first.id));
        assert!(events[finished + 1..]
            .iter()
            .all(|event| id(event) == second.id));
        assert!(events.contains(&EditEvent::Node {
            id: second.id,
            name: "r".to_owned()
        }));
        assert!(!jobs.is_busy());
        let stack: &EditStack = &scene.edits;
        assert!(stack.layers().iter().all(|edit| edit.layer.complete));
        // The test octree's one point is unclassified (0), visible, in the slab.
        assert_eq!(stack.effective(1, "r", &[0]), [7]);
    }
}
