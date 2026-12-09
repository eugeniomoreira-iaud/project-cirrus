mod common;

use cirrus_core::Aabb;
use cirrus_render::{select_nodes, Camera};
use glam::DVec3;

use common::{snapshot, view};

#[test]
fn additive_selection_keeps_coarse_points_and_clamps_a_tiny_budget() {
    let child_key = snapshot(1, 1, 4, Vec::new()).key;
    let root_key = snapshot(1, 0, 3, vec![child_key]).key;
    let mut child = snapshot(1, 1, 4, Vec::new());
    child.spacing = 0.5;
    let nodes = [snapshot(1, 0, 3, vec![child_key]), child];
    let views = [view(1)];
    let bounds = Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]);
    let camera = Camera::fit(bounds, 1920.0 / 1080.0);

    let selected = select_nodes(&nodes, &views, &camera, [1920, 1080], 7);
    assert_eq!(
        selected
            .iter()
            .map(|node| u64::from(node.count))
            .sum::<u64>(),
        7
    );
    assert!(selected.iter().any(|node| node.key == root_key));
    assert!(selected.iter().any(|node| node.key == child_key));

    let tiny = select_nodes(&nodes, &views, &camera, [1920, 1080], 2);
    assert_eq!(
        tiny.iter().map(|node| u64::from(node.count)).sum::<u64>(),
        2
    );
    assert_eq!(tiny.len(), 1);
    assert_eq!(tiny[0].key, root_key);
}

#[test]
fn coarse_allocation_is_independent_of_cloud_opening_order() {
    let nodes = [
        snapshot(20, 0, 10, Vec::new()),
        snapshot(10, 0, 10, Vec::new()),
    ];
    let camera = Camera::fit(
        Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
        1920.0 / 1080.0,
    );

    let forward = select_nodes(&nodes, &[view(20), view(10)], &camera, [1920, 1080], 4);
    let reverse = select_nodes(
        &nodes.iter().cloned().rev().collect::<Vec<_>>(),
        &[view(10), view(20)],
        &camera,
        [1920, 1080],
        4,
    );

    assert_eq!(
        forward
            .iter()
            .map(|node| (node.key.cloud.id, node.count))
            .collect::<Vec<_>>(),
        reverse
            .iter()
            .map(|node| (node.key.cloud.id, node.count))
            .collect::<Vec<_>>()
    );
    assert_eq!(forward.len(), 2);
    assert!(forward.iter().all(|node| node.count > 0));
}

#[test]
fn zero_point_ancestor_still_reaches_resident_descendants() {
    let child = snapshot(1, 1, 4, Vec::new());
    let mut root = snapshot(1, 0, 0, vec![child.key]);
    root.resident = false;
    let camera = Camera::fit(
        Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
        1920.0 / 1080.0,
    );

    let selected = select_nodes(&[root, child.clone()], &[view(1)], &camera, [1920, 1080], 4);

    assert_eq!(
        selected,
        vec![cirrus_render::DrawNode {
            key: child.key,
            count: 4
        }]
    );
}

#[test]
fn budget_larger_than_all_available_points_does_not_overflow() {
    let nodes = [
        snapshot(1, 0, 10, Vec::new()),
        snapshot(2, 0, 10, Vec::new()),
    ];
    let camera = Camera::fit(
        Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
        1920.0 / 1080.0,
    );

    let selected = select_nodes(&nodes, &[view(1), view(2)], &camera, [1920, 1080], u64::MAX);

    assert_eq!(
        selected
            .iter()
            .map(|node| u64::from(node.count))
            .sum::<u64>(),
        20
    );
}

#[test]
fn coarse_quota_favors_the_cloud_with_more_projected_area() {
    let mut large = snapshot(1, 0, 100, Vec::new());
    large.bounds = Aabb::new([-2.0; 3], [2.0; 3]);
    let mut small = snapshot(2, 0, 100, Vec::new());
    small.bounds = Aabb::new([-0.25; 3], [0.25; 3]);
    let camera = Camera::fit(large.bounds, 1920.0 / 1080.0);

    let selected = select_nodes(
        &[small, large],
        &[view(2), view(1)],
        &camera,
        [1920, 1080],
        10,
    );
    let large_count = selected
        .iter()
        .find(|node| node.key.cloud.id == 1)
        .unwrap()
        .count;
    let small_count = selected
        .iter()
        .find(|node| node.key.cloud.id == 2)
        .unwrap()
        .count;

    assert!(large_count > small_count);
    assert!(small_count > 0);
}

#[test]
fn global_bounds_are_normalized_by_metadata_offset_before_transform() {
    let offset = DVec3::splat(1_000_000_000.0);
    let mut node = snapshot(1, 0, 4, Vec::new());
    node.bounds = Aabb::new(
        (offset - DVec3::ONE).to_array(),
        (offset + DVec3::ONE).to_array(),
    );
    node.offset = offset;
    let camera = Camera::fit(node.bounds, 1920.0 / 1080.0);

    let selected = select_nodes(&[node], &[view(1)], &camera, [1920, 1080], 4);

    assert_eq!(selected.iter().map(|node| node.count).sum::<u32>(), 4);
}
