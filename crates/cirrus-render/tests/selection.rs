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

#[test]
fn tiles_at_equal_on_screen_spacing_draw_the_same_share_at_the_budget_cut() {
    let mut small = snapshot(1, 1, 40, Vec::new());
    small.spacing = 0.5;
    let mut large = snapshot(1, 2, 80, Vec::new());
    large.spacing = 0.5;
    let root = snapshot(1, 0, 1, vec![small.key, large.key]);
    let camera = Camera::fit(
        Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
        1920.0 / 1080.0,
    );

    let selected = select_nodes(
        &[root.clone(), small.clone(), large.clone()],
        &[view(1)],
        &camera,
        [1920, 1080],
        61,
    );
    let count = |key| {
        selected
            .iter()
            .find(|node| node.key == key)
            .map_or(0, |node| node.count)
    };

    assert_eq!(count(root.key), 1);
    assert!(
        selected
            .iter()
            .map(|node| u64::from(node.count))
            .sum::<u64>()
            <= 61
    );
    // Before the blend the cut drew one tile whole and the other not at all.
    assert!(count(small.key) > 0 && count(small.key) < 40);
    assert!(count(large.key) > 0 && count(large.key) < 80);
    assert!(count(large.key).abs_diff(2 * count(small.key)) <= 1);
}

#[test]
fn refinement_follows_the_nearest_part_of_a_node_not_its_center() {
    let camera = Camera::fit(
        Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
        1920.0 / 1080.0,
    );
    let eye = camera.origin();
    let forward = (camera.target - eye).normalize();
    let d = camera.distance;
    let cube = |center: DVec3, half: f64| {
        Aabb::new(
            (center - DVec3::splat(half)).to_array(),
            (center + DVec3::splat(half)).to_array(),
        )
    };
    // The large node reaches back to the eye, but its center is far away.
    let large_bounds = cube(eye + forward * 5.0 * d, 4.5 * d);
    // The small node is nearer by center, farther by nearest face.
    let small_bounds = cube(eye + forward * 1.5 * d, 0.1 * d);

    let mut large_child = snapshot(1, 3, 10, Vec::new());
    large_child.bounds = large_bounds;
    large_child.spacing = 0.5;
    let mut small_child = snapshot(1, 4, 10, Vec::new());
    small_child.bounds = small_bounds;
    small_child.spacing = 0.5;
    let mut large = snapshot(1, 1, 1, vec![large_child.key]);
    large.bounds = large_bounds;
    let mut small = snapshot(1, 2, 1, vec![small_child.key]);
    small.bounds = small_bounds;
    let mut root = snapshot(1, 0, 1, vec![large.key, small.key]);
    root.bounds = cube(eye + forward * 5.0 * d, 5.0 * d);
    root.spacing = 2.0;

    let selected = select_nodes(
        &[root, large, small, large_child.clone(), small_child.clone()],
        &[view(1)],
        &camera,
        [1920, 1080],
        13,
    );

    assert!(selected.iter().any(|node| node.key == large_child.key));
    assert!(!selected.iter().any(|node| node.key == small_child.key));
}

#[test]
fn scaled_cloud_selects_like_an_equally_large_cloud() {
    let camera = Camera::fit(
        Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
        1920.0 / 1080.0,
    );
    let count = |bounds: f64, spacing: f64, scale: f64| {
        let mut child = snapshot(1, 1, 40, Vec::new());
        child.bounds = Aabb::new([-bounds; 3], [bounds; 3]);
        child.spacing = spacing;
        let mut root = snapshot(1, 0, 3, vec![child.key]);
        root.bounds = child.bounds;
        root.spacing = spacing * 2.0;
        let mut scaled = view(1);
        scaled.transform.scale = scale;
        select_nodes(&[root, child], &[scaled], &camera, [1920, 1080], 7)
            .iter()
            .map(|node| (node.key.node.0, node.count))
            .collect::<Vec<_>>()
    };

    let scaled = count(1.0, 1.0, 2.0);
    assert_eq!(scaled, count(2.0, 2.0, 1.0));
    assert!(scaled.iter().all(|&(_, count)| count > 0));
    assert_eq!(scaled.len(), 2);
}

#[test]
fn scale_about_a_far_pivot_moves_the_node_out_of_view() {
    let camera = Camera::fit(
        Aabb::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
        1920.0 / 1080.0,
    );
    let count = |scale: f64| {
        let mut scaled = view(1);
        scaled.transform = cirrus_render::Transform {
            pivot: DVec3::new(10.0, 0.0, 0.0),
            scale,
            ..cirrus_render::Transform::identity(DVec3::ZERO)
        };
        select_nodes(
            &[snapshot(1, 0, 4, Vec::new())],
            &[scaled],
            &camera,
            [1920, 1080],
            4,
        )
        .len()
    };

    assert_eq!(count(1.0), 1);
    assert_eq!(count(0.01), 0);
}
