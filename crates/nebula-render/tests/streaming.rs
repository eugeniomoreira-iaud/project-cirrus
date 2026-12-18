mod common;

use std::collections::HashSet;
use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::DQuat;
use nebula_core::{Aabb, NodeData, NodeId};
use nebula_render::{
    decoded_charge, Camera, CloudKey, NodeKey, Projection, RenderEvent, RenderLimits,
    ScalarOverlay, ViewerEngine,
};

use common::{corrupt_proxy_octree, test_octree, view, wide_test_octree};

fn limits(cpu_bytes: u64) -> RenderLimits {
    RenderLimits {
        point_budget: 100,
        cpu_bytes,
        gpu_bytes: 1024,
    }
}

fn set_test_view(engine: &mut ViewerEngine, cloud: u64) {
    engine.set_view(
        Camera::fit(
            Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
            1920.0 / 1080.0,
        ),
        [1920, 1080],
        vec![view(cloud)],
    );
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    // Generous: the deepest traversal takes about 1 s on an M5 but timed out
    // at 3 s on macOS CI runners. Only a real hang waits the full deadline.
    let deadline = Instant::now() + Duration::from_secs(15);
    while !condition() {
        assert!(Instant::now() < deadline, "condition timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn detach_rejects_queued_old_generation_data_and_releases_reader_and_budget() {
    let fixture = test_octree(64, &[64; 8]);
    let _directory = fixture.directory;
    let weak = Arc::downgrade(&fixture.octree);
    let key = CloudKey {
        id: 7,
        generation: 1,
    };
    let mut engine = ViewerEngine::streaming(RenderLimits {
        point_budget: 1_000,
        cpu_bytes: 1 << 20,
        gpu_bytes: 1 << 20,
    });
    engine.attach(key, Arc::clone(&fixture.octree));
    drop(fixture.octree);
    set_test_view(&mut engine, key.id);

    wait_until(|| engine.stats().pending_uploads == 8);
    engine.detach(key);

    let mut detached = false;
    wait_until(|| {
        detached |= engine
            .drain_events()
            .into_iter()
            .any(|event| matches!(event, RenderEvent::Detached(event_key) if event_key == key));
        detached && weak.upgrade().is_none() && engine.stats().cpu_bytes == 0
    });
    assert!(engine.drain_decoded().is_empty());
}

#[test]
fn decoded_cache_deduplicates_requests_and_releases_only_after_last_owner() {
    let fixture = test_octree(4, &[]);
    let _directory = fixture.directory;
    let key = CloudKey {
        id: 3,
        generation: 1,
    };
    let node_key = NodeKey {
        cloud: key,
        node: NodeId(0),
    };
    let mut engine = ViewerEngine::streaming(limits(1 << 20));
    engine.attach(key, fixture.octree);
    set_test_view(&mut engine, key.id);

    let mut decoded = Vec::new();
    wait_until(|| {
        decoded.extend(engine.drain_decoded());
        !decoded.is_empty()
    });
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].key, node_key);
    assert!(engine.stats().cpu_bytes > 0);

    engine.set_resident_nodes(vec![node_key]);
    wait_until(|| {
        engine
            .selected_nodes()
            .iter()
            .any(|node| node.key == node_key)
    });

    for _ in 0..5 {
        set_test_view(&mut engine, key.id);
        assert!(engine.drain_decoded().is_empty());
    }
    assert!(engine.evict_decoded(node_key));
    assert!(engine.stats().cpu_bytes > 0, "upload owner retains charge");
    decoded.clear();
    assert_eq!(engine.stats().cpu_bytes, 0);
    for _ in 0..10 {
        set_test_view(&mut engine, key.id);
        assert!(engine.drain_decoded().is_empty());
        std::thread::sleep(Duration::from_millis(1));
    }

    engine.set_resident_nodes(Vec::new());
    wait_until(|| {
        decoded.extend(engine.drain_decoded());
        decoded.iter().any(|node| node.key == node_key)
    });
}

/// The first scalar of the next node `drain_decoded` hands out.
fn next_scalar(engine: &mut ViewerEngine) -> f32 {
    let mut nodes = Vec::new();
    wait_until(|| {
        nodes.extend(engine.drain_decoded());
        !nodes.is_empty()
    });
    assert_eq!(nodes.len(), 1);
    nodes[0].data.scalar.as_ref().unwrap()[0]
}

#[test]
fn nodes_read_under_an_old_scalar_overlay_are_read_again() {
    let fixture = test_octree(4, &[]);
    let _directory = fixture.directory;
    let key = CloudKey {
        id: 41,
        generation: 1,
    };
    let overlay = |value: f32| -> Option<ScalarOverlay> {
        Some(Arc::new(move |_: &str, data: &NodeData| {
            Some(vec![value; data.len()])
        }))
    };
    let mut engine = ViewerEngine::streaming(limits(1 << 20));
    engine.attach(key, fixture.octree);
    engine.set_scalar_overlay(key, overlay(1.0));
    set_test_view(&mut engine, key.id);

    // Read under 1.0 and waiting in the channel, which nothing has polled.
    wait_until(|| engine.stats().pending_uploads == 1);
    engine.set_scalar_overlay(key, overlay(2.0));
    assert_eq!(next_scalar(&mut engine), 2.0);

    // Decoded and kept for its upload.
    engine.set_scalar_overlay(key, overlay(3.0));
    assert_eq!(next_scalar(&mut engine), 3.0);
}

#[test]
fn oversized_node_is_rejected_and_reported_once() {
    let fixture = test_octree(4, &[]);
    let _directory = fixture.directory;
    let key = CloudKey {
        id: 9,
        generation: 1,
    };
    let mut engine = ViewerEngine::streaming(limits(1));
    engine.attach(key, fixture.octree);
    set_test_view(&mut engine, key.id);

    let mut errors = Vec::new();
    wait_until(|| {
        errors.extend(
            engine
                .drain_events()
                .into_iter()
                .filter(|event| matches!(event, RenderEvent::Error { cloud, .. } if *cloud == key)),
        );
        !errors.is_empty()
    });
    assert_eq!(errors.len(), 1);
    assert_eq!(engine.stats().cpu_bytes, 0);
    for _ in 0..5 {
        set_test_view(&mut engine, key.id);
        errors.extend(
            engine
                .drain_events()
                .into_iter()
                .filter(|event| matches!(event, RenderEvent::Error { cloud, .. } if *cloud == key)),
        );
    }
    assert_eq!(errors.len(), 1);
}

#[test]
fn zero_point_root_does_not_block_child_decode() {
    let fixture = test_octree(0, &[4]);
    let _directory = fixture.directory;
    let key = CloudKey {
        id: 11,
        generation: 1,
    };
    let child_key = NodeKey {
        cloud: key,
        node: NodeId(1),
    };
    let mut engine = ViewerEngine::streaming(limits(1 << 20));
    engine.attach(key, fixture.octree);
    set_test_view(&mut engine, key.id);

    let mut keys = HashSet::new();
    wait_until(|| {
        keys.extend(engine.drain_decoded().into_iter().map(|node| node.key));
        keys.contains(&child_key)
    });
    engine.set_resident_nodes(vec![child_key]);
    wait_until(|| {
        engine
            .selected_nodes()
            .iter()
            .any(|node| node.key == child_key && node.count == 4)
    });
}

#[test]
fn detach_acknowledges_one_cloud_when_another_cloud_shares_the_octree() {
    let fixture = test_octree(4, &[]);
    let _directory = fixture.directory;
    let weak = Arc::downgrade(&fixture.octree);
    let first = CloudKey {
        id: 21,
        generation: 1,
    };
    let second = CloudKey {
        id: 22,
        generation: 1,
    };
    let mut engine = ViewerEngine::streaming(limits(1 << 20));
    engine.attach(first, Arc::clone(&fixture.octree));
    engine.attach(second, Arc::clone(&fixture.octree));
    drop(fixture.octree);
    engine.set_view(
        Camera::fit(
            Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
            1920.0 / 1080.0,
        ),
        [1920, 1080],
        vec![view(first.id), view(second.id)],
    );

    engine.detach(first);
    wait_until(|| {
        engine
            .drain_events()
            .into_iter()
            .any(|event| matches!(event, RenderEvent::Detached(key) if key == first))
    });
    assert!(
        weak.upgrade().is_some(),
        "second cloud still owns the reader"
    );

    engine.detach(second);
    wait_until(|| {
        let detached = engine
            .drain_events()
            .into_iter()
            .any(|event| matches!(event, RenderEvent::Detached(key) if key == second));
        detached && weak.upgrade().is_none()
    });
}

#[test]
fn transient_budget_pressure_retries_after_cached_owner_is_released() {
    let fixture = test_octree(4, &[4]);
    let _directory = fixture.directory;
    let charge = decoded_charge(fixture.octree.layout(), 4).unwrap();
    let key = CloudKey {
        id: 31,
        generation: 1,
    };
    let root = NodeKey {
        cloud: key,
        node: NodeId(0),
    };
    let child = NodeKey {
        cloud: key,
        node: NodeId(1),
    };
    let mut engine = ViewerEngine::streaming(limits(charge));
    engine.attach(key, fixture.octree);
    set_test_view(&mut engine, key.id);

    let mut first = Vec::new();
    wait_until(|| {
        first.extend(engine.drain_decoded());
        !first.is_empty()
    });
    assert_eq!(first[0].key, root);
    engine.set_resident_nodes(vec![root]);
    assert!(engine.evict_decoded(root));
    drop(first);

    let mut retried = Vec::new();
    wait_until(|| {
        retried.extend(engine.drain_decoded());
        retried.iter().any(|node| node.key == child)
    });
}

#[test]
fn stable_view_advances_past_one_candidate_iteration_without_losing_ancestors() {
    let fixture = wide_test_octree(5, 1);
    let _directory = fixture.directory;
    let node_count = fixture.octree.node_count_loaded() as u32;
    assert!(node_count > 4096);
    let key = CloudKey {
        id: 41,
        generation: 1,
    };
    let root = NodeKey {
        cloud: key,
        node: NodeId(0),
    };
    let deep = NodeKey {
        cloud: key,
        node: NodeId(node_count - 1),
    };
    let mut engine = ViewerEngine::streaming(RenderLimits {
        point_budget: u64::from(node_count),
        cpu_bytes: 16 << 20,
        gpu_bytes: 1 << 20,
    });
    engine.attach(key, fixture.octree);
    set_test_view(&mut engine, key.id);
    engine.set_resident_nodes(
        (0..node_count)
            .map(|node| NodeKey {
                cloud: key,
                node: NodeId(node),
            })
            .collect(),
    );

    let mut selected = Vec::new();
    wait_until(|| {
        set_test_view(&mut engine, key.id);
        selected = engine.selected_nodes();
        selected.iter().any(|node| node.key == deep)
    });
    assert!(selected.iter().any(|node| node.key == root));
    assert!(
        selected
            .iter()
            .map(|node| u64::from(node.count))
            .sum::<u64>()
            <= u64::from(node_count)
    );
}

#[test]
fn tiny_point_budget_loads_only_the_demanded_coarse_node() {
    let fixture = wide_test_octree(3, 1);
    let _directory = fixture.directory;
    let key = CloudKey {
        id: 51,
        generation: 1,
    };
    let root = NodeKey {
        cloud: key,
        node: NodeId(0),
    };
    let mut engine = ViewerEngine::streaming(RenderLimits {
        point_budget: 1,
        cpu_bytes: 1 << 20,
        gpu_bytes: 1 << 20,
    });
    engine.attach(key, fixture.octree);
    set_test_view(&mut engine, key.id);

    let mut decoded = Vec::new();
    wait_until(|| {
        decoded.extend(engine.drain_decoded());
        !decoded.is_empty() && engine.stats().pending_loads == 0
    });
    for _ in 0..10 {
        decoded.extend(engine.drain_decoded());
        std::thread::sleep(Duration::from_millis(1));
    }

    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].key, root);
}

#[test]
fn detached_event_backpressure_keeps_sixty_five_acknowledgements_lossless() {
    let fixture = test_octree(1, &[]);
    let _directory = fixture.directory;
    let mut engine = ViewerEngine::streaming(limits(1 << 20));
    for id in 100..165 {
        let key = CloudKey { id, generation: 1 };
        engine.attach(key, Arc::clone(&fixture.octree));
        engine.detach(key);
    }
    drop(fixture.octree);

    for _ in 0..40 {
        let _ = engine.selected_nodes();
        std::thread::sleep(Duration::from_millis(2));
    }
    let first = engine.drain_events();
    assert!(first.len() <= 64);
    let mut detached = first
        .into_iter()
        .filter_map(|event| match event {
            RenderEvent::Detached(key) => Some(key),
            _ => None,
        })
        .collect::<HashSet<_>>();
    wait_until(|| {
        detached.extend(
            engine
                .drain_events()
                .into_iter()
                .filter_map(|event| match event {
                    RenderEvent::Detached(key) => Some(key),
                    _ => None,
                }),
        );
        detached.len() == 65
    });
}

#[test]
fn resident_child_waits_for_its_nonempty_ancestor_before_drawing() {
    let fixture = test_octree(4, &[4]);
    let _directory = fixture.directory;
    let key = CloudKey {
        id: 61,
        generation: 1,
    };
    let root = NodeKey {
        cloud: key,
        node: NodeId(0),
    };
    let child = NodeKey {
        cloud: key,
        node: NodeId(1),
    };
    let mut engine = ViewerEngine::streaming(limits(1 << 20));
    engine.attach(key, fixture.octree);
    set_test_view(&mut engine, key.id);
    let mut decoded = HashSet::new();
    wait_until(|| {
        decoded.extend(engine.drain_decoded().into_iter().map(|node| node.key));
        decoded.contains(&root) && decoded.contains(&child)
    });

    engine.set_resident_nodes(vec![child]);
    for _ in 0..10 {
        assert!(engine.selected_nodes().is_empty());
        std::thread::sleep(Duration::from_millis(1));
    }

    engine.set_resident_nodes(vec![root, child]);
    wait_until(|| {
        let selected = engine.selected_nodes();
        selected.iter().any(|node| node.key == root)
            && selected.iter().any(|node| node.key == child)
    });
}

#[test]
fn exhausted_budget_does_not_turn_queued_siblings_into_load_demand() {
    let fixture = test_octree(0, &[1; 8]);
    let _directory = fixture.directory;
    let key = CloudKey {
        id: 71,
        generation: 1,
    };
    let mut engine = ViewerEngine::streaming(RenderLimits {
        point_budget: 1,
        cpu_bytes: 1 << 20,
        gpu_bytes: 1 << 20,
    });
    engine.attach(key, fixture.octree);
    set_test_view(&mut engine, key.id);

    let mut decoded = Vec::new();
    wait_until(|| {
        decoded.extend(engine.drain_decoded());
        !decoded.is_empty() && engine.stats().pending_loads == 0
    });
    for _ in 0..10 {
        decoded.extend(engine.drain_decoded());
        std::thread::sleep(Duration::from_millis(1));
    }

    assert_eq!(decoded.len(), 1);
    assert!((1..=8).contains(&decoded[0].key.node.0));
}

#[test]
fn budget_smaller_than_visible_cloud_count_loads_only_a_quota_winner() {
    let fixture = test_octree(1, &[]);
    let _directory = fixture.directory;
    let first = CloudKey {
        id: 81,
        generation: 1,
    };
    let second = CloudKey {
        id: 82,
        generation: 1,
    };
    let mut engine = ViewerEngine::streaming(RenderLimits {
        point_budget: 1,
        cpu_bytes: 1 << 20,
        gpu_bytes: 1 << 20,
    });
    engine.attach(second, Arc::clone(&fixture.octree));
    engine.attach(first, fixture.octree);
    engine.set_view(
        Camera::fit(
            Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
            1920.0 / 1080.0,
        ),
        [1920, 1080],
        vec![view(second.id), view(first.id)],
    );

    let mut decoded = Vec::new();
    wait_until(|| {
        decoded.extend(engine.drain_decoded());
        !decoded.is_empty() && engine.stats().pending_loads == 0
    });
    for _ in 0..10 {
        decoded.extend(engine.drain_decoded());
        std::thread::sleep(Duration::from_millis(1));
    }

    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].key.cloud, first);
}

#[test]
fn demanded_roots_expand_before_the_last_point_chooses_a_global_child() {
    let fixture = test_octree(1, &[1]);
    let _directory = fixture.directory;
    let low = CloudKey {
        id: 83,
        generation: 1,
    };
    let high = CloudKey {
        id: 84,
        generation: 1,
    };
    let low_child = NodeKey {
        cloud: low,
        node: NodeId(1),
    };
    let high_child = NodeKey {
        cloud: high,
        node: NodeId(1),
    };
    let mut engine = ViewerEngine::streaming(RenderLimits {
        point_budget: 3,
        cpu_bytes: 1 << 20,
        gpu_bytes: 1 << 20,
    });
    engine.attach(low, Arc::clone(&fixture.octree));
    engine.attach(high, fixture.octree);
    let mut low_view = view(low.id);
    low_view.transform.rotation = DQuat::from_rotation_x(FRAC_PI_2);
    let mut high_view = view(high.id);
    high_view.transform.rotation = DQuat::from_rotation_x(-FRAC_PI_2);
    engine.set_view(
        Camera::fit(
            Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
            1920.0 / 1080.0,
        ),
        [1920, 1080],
        vec![low_view, high_view],
    );

    let mut decoded = HashSet::new();
    wait_until(|| {
        decoded.extend(engine.drain_decoded().into_iter().map(|node| node.key));
        decoded.len() == 3 && engine.stats().pending_loads == 0
    });

    assert!(decoded.contains(&high_child));
    assert!(!decoded.contains(&low_child));
}

#[test]
fn corrupt_hierarchy_is_not_retried_until_a_new_cloud_lifetime() {
    let fixture = corrupt_proxy_octree();
    let first = CloudKey {
        id: 91,
        generation: 1,
    };
    let mut engine = ViewerEngine::streaming(limits(1 << 20));
    engine.attach(first, Arc::clone(&fixture.octree));
    set_test_view(&mut engine, first.id);

    let mut saw_error = false;
    let mut same_lifetime_decoded = HashSet::new();
    wait_until(|| {
        saw_error |= engine
            .drain_events()
            .into_iter()
            .any(|event| matches!(event, RenderEvent::Error { cloud, .. } if cloud == first));
        same_lifetime_decoded.extend(engine.drain_decoded().into_iter().map(|node| node.key));
        saw_error && engine.stats().pending_loads == 0
    });
    let loaded_before_repair = same_lifetime_decoded.len();
    fixture.repair();
    let mut camera = Camera::fit(
        Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
        1920.0 / 1080.0,
    );
    for _ in 0..5 {
        camera.orbit([0.01, 0.0]);
        engine.set_view(camera.clone(), [1920, 1080], vec![view(first.id)]);
        std::thread::sleep(Duration::from_millis(10));
        same_lifetime_decoded.extend(engine.drain_decoded().into_iter().map(|node| node.key));
    }
    assert!(same_lifetime_decoded
        .iter()
        .all(|key| key.node != NodeId(2)));
    assert_eq!(same_lifetime_decoded.len(), loaded_before_repair);

    engine.detach(first);
    let second = CloudKey {
        id: first.id,
        generation: 2,
    };
    let repaired = Arc::new(nebula_core::Octree::open(&fixture.path).unwrap());
    engine.attach(second, repaired);
    let mut second_view = view(second.id);
    second_view.key = second;
    engine.set_view(camera, [1920, 1080], vec![second_view]);
    let mut decoded = HashSet::new();
    wait_until(|| {
        decoded.extend(engine.drain_decoded().into_iter().map(|node| node.key));
        decoded.contains(&NodeKey {
            cloud: second,
            node: NodeId(2),
        })
    });
}

/// A `wide_test_octree(3, 8)` engine under an orthographic top view whose
/// root spacing (0.5) is 4 px: 64 px over an ortho height of 8.
fn ortho_floor_engine(point_budget: u64, floor: f64) -> (common::TestOctree, ViewerEngine) {
    let fixture = wide_test_octree(3, 8);
    let key = view(61).key;
    let mut engine = ViewerEngine::streaming(RenderLimits {
        point_budget,
        cpu_bytes: 16 << 20,
        gpu_bytes: 1 << 20,
    });
    engine.attach(key, Arc::clone(&fixture.octree));
    engine.set_refine_floor(floor);
    engine.set_view(
        Camera {
            target: glam::DVec3::ZERO,
            yaw: -FRAC_PI_2,
            pitch: FRAC_PI_2,
            distance: 10.0,
            vertical_fov: std::f64::consts::FRAC_PI_4,
            ortho_height: 8.0,
            projection: Projection::Orthographic,
            dolly_below: 0.0,
        },
        [64, 64],
        vec![view(61)],
    );
    let nodes = fixture.octree.node_count_loaded() as u32;
    engine.set_resident_nodes(
        (0..nodes)
            .map(|node| NodeKey {
                cloud: key,
                node: NodeId(node),
            })
            .collect(),
    );
    (fixture, engine)
}

#[test]
fn selection_stops_at_the_refine_floor() {
    // Levels 0-2 are 1 + 8 + 64 nodes; level 2 is at 1 px, so the floor of
    // 1 px keeps its children out. Floor 0 takes all 585 nodes.
    for (floor, nodes) in [(1.0, 73), (0.0, 585)] {
        let (_fixture, mut engine) = ortho_floor_engine(1 << 20, floor);
        wait_until(|| engine.selection_done().is_some());
        assert_eq!(engine.selection_done(), Some(false));
        assert_eq!(engine.selected_nodes().len(), nodes, "floor {floor}");
    }
}

#[test]
fn selection_reports_truncation() {
    let (_fixture, engine) = ortho_floor_engine(100, 0.0);
    wait_until(|| engine.selection_done().is_some());
    assert_eq!(engine.selection_done(), Some(true));
}
