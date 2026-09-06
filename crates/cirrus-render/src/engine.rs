use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use cirrus_core::Octree;

use crate::streaming::{
    decrement_pending, next_revision, Control, DecodedNode, ViewUpdate, WorkerMessage, WorkerSystem,
};
use crate::{Camera, CloudKey, CloudView, DrawNode, NodeKey, PickHit, RenderLimits};

const EVENT_CAPACITY: usize = 64;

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
    decoded: HashMap<NodeKey, Arc<DecodedNode>>,
    completed: VecDeque<NodeKey>,
    events: VecDeque<RenderEvent>,
    reported_errors: HashSet<(CloudKey, String)>,
}

impl ViewerEngine {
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
            decoded: HashMap::new(),
            completed: VecDeque::new(),
            events: VecDeque::new(),
            reported_errors: HashSet::new(),
        }
    }

    pub fn attach(&mut self, key: CloudKey, octree: Arc<Octree>) {
        self.current_generations.insert(key.id, key.generation);
        self.decoded.retain(|node, _| node.cloud.id != key.id);
        self.completed.retain(|node| node.cloud.id != key.id);
        self.reported_errors.retain(|(cloud, _)| cloud.id != key.id);
        self.minimum_output_revisions
            .retain(|cloud, _| cloud.id != key.id);
        let _ = self.workers.control.send(Control::Attach { key, octree });
        let _ = self.publish_view();
    }

    pub fn detach(&mut self, key: CloudKey) {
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
            if !removed.is_empty() {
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
                for cloud in removed_clouds {
                    self.minimum_output_revisions.insert(cloud, revision);
                }
            }
        }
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
        self.completed.retain(|queued| *queued != key);
        let removed = self.decoded.remove(&key).is_some();
        if removed {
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
        RenderStats {
            visible_points: output
                .nodes
                .iter()
                .filter(|node| {
                    self.visible_clouds.contains(&node.key.cloud)
                        && self.resident_nodes.contains(&node.key)
                        && self
                            .minimum_output_revisions
                            .get(&node.key.cloud)
                            .is_none_or(|minimum| output.revision >= *minimum)
                        && self.current_generations.get(&node.key.cloud.id)
                            == Some(&node.key.cloud.generation)
                })
                .map(|node| u64::from(node.count))
                .sum(),
            cpu_bytes: self.workers.budget.used(),
            gpu_bytes: 0,
            pending_loads: self.workers.pending_loads.load(Ordering::Acquire),
            pending_uploads: self.workers.pending_uploads.load(Ordering::Acquire),
            retired_gpu_bytes: 0,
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
            viewport: *viewport,
            clouds: clouds.clone(),
            point_budget: self.limits.point_budget,
        });
        Some(revision)
    }

    fn poll(&mut self) {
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
                WorkerMessage::Decoded(node) => {
                    decrement_pending(&self.workers.pending_uploads);
                    if self.current_generations.get(&node.key.cloud.id)
                        != Some(&node.key.cloud.generation)
                    {
                        continue;
                    }
                    let key = node.key;
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        self.decoded.entry(key)
                    {
                        entry.insert(Arc::new(node));
                        self.completed.push_back(key);
                    }
                }
                WorkerMessage::Detached(key) => self.push_event(RenderEvent::Detached(key)),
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
                && left.color == right.color
                && left.point_size == right.point_size
        })
}

#[cfg(test)]
mod tests {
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
