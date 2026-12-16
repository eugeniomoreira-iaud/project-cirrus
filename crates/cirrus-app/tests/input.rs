use cirrus_app::input::{
    apply_navigation, logical_delta_to_physical, logical_position_to_physical, ViewportInput,
};
use cirrus_core::Aabb;
use cirrus_render::Camera;

fn camera() -> Camera {
    Camera::fit(Aabb::new([0.0; 3], [10.0; 3]), 16.0 / 9.0)
}

fn input() -> ViewportInput {
    ViewportInput {
        hovered: false,
        dragging: false,
        keyboard_owned: false,
        pointer_delta: [0.0; 2],
        wheel: 0.0,
        middle_down: false,
        left_down: false,
        right_down: false,
        shift_down: false,
    }
}

#[test]
fn wheel_outside_viewport_does_not_zoom() {
    let mut camera = camera();
    let original = camera.distance;

    apply_navigation(
        &mut camera,
        ViewportInput {
            wheel: 5.0,
            ..input()
        },
        [1920, 1080],
    );

    assert_eq!(camera.distance, original);
}

#[test]
fn wheel_over_viewport_zooms() {
    let mut camera = camera();
    let original = camera.distance;

    apply_navigation(
        &mut camera,
        ViewportInput {
            hovered: true,
            wheel: 1.0,
            ..input()
        },
        [1920, 1080],
    );

    assert!(camera.distance < original);
}

#[test]
fn left_drag_started_in_viewport_keeps_orbiting_outside() {
    let mut camera = camera();
    let original = (camera.yaw, camera.pitch);

    apply_navigation(
        &mut camera,
        ViewportInput {
            hovered: false,
            dragging: true,
            pointer_delta: [20.0, -10.0],
            left_down: true,
            ..input()
        },
        [1920, 1080],
    );

    assert_ne!((camera.yaw, camera.pitch), original);
}

#[test]
fn middle_drag_uses_physical_pixel_delta_for_pan() {
    let mut actual = camera();
    let mut expected = actual.clone();
    expected.pan([40.0, -20.0], [1920, 1080]);

    apply_navigation(
        &mut actual,
        ViewportInput {
            hovered: true,
            dragging: true,
            pointer_delta: [40.0, -20.0],
            middle_down: true,
            ..input()
        },
        [1920, 1080],
    );

    assert_eq!(actual.target, expected.target);
}

#[test]
fn button_without_viewport_drag_does_not_move_camera() {
    let mut camera = camera();
    let original = camera.clone();

    apply_navigation(
        &mut camera,
        ViewportInput {
            hovered: true,
            pointer_delta: [40.0, -20.0],
            left_down: true,
            ..input()
        },
        [1920, 1080],
    );

    assert_eq!(camera.target, original.target);
    assert_eq!(camera.yaw, original.yaw);
    assert_eq!(camera.pitch, original.pitch);
}

#[test]
fn keyboard_owned_input_does_not_navigate() {
    let mut camera = camera();
    let original = camera.clone();

    apply_navigation(
        &mut camera,
        ViewportInput {
            hovered: true,
            dragging: true,
            keyboard_owned: true,
            pointer_delta: [40.0, -20.0],
            wheel: 1.0,
            left_down: true,
            ..input()
        },
        [1920, 1080],
    );

    assert_eq!(camera.target, original.target);
    assert_eq!(camera.yaw, original.yaw);
    assert_eq!(camera.pitch, original.pitch);
    assert_eq!(camera.distance, original.distance);
}

#[test]
fn logical_pointer_delta_scales_to_physical_pixels() {
    assert_eq!(logical_delta_to_physical([2.0, -3.0], 1.5), [3.0, -4.5]);
}

#[test]
fn pointer_position_is_relative_to_viewport_origin_and_clamped() {
    assert_eq!(
        logical_position_to_physical([110.0, 70.0], [100.0, 50.0], 1.5, [30, 40]),
        [15, 30]
    );
    assert_eq!(
        logical_position_to_physical([200.0, 10.0], [100.0, 50.0], 1.5, [30, 40]),
        [29, 0]
    );
}

#[test]
fn dragging_right_turns_the_scene_right() {
    let mut camera = camera();
    let original = camera.yaw;

    apply_navigation(
        &mut camera,
        ViewportInput {
            hovered: true,
            dragging: true,
            left_down: true,
            pointer_delta: [10.0, 0.0],
            ..input()
        },
        [1920, 1080],
    );

    let turned = (camera.yaw - original).rem_euclid(std::f64::consts::TAU);
    assert!(turned > std::f64::consts::PI, "camera moves left: {turned}");
}

#[test]
fn right_drag_orbits() {
    let mut camera = camera();
    let original = camera.yaw;

    apply_navigation(
        &mut camera,
        ViewportInput {
            hovered: true,
            dragging: true,
            right_down: true,
            pointer_delta: [10.0, 0.0],
            ..input()
        },
        [1920, 1080],
    );

    assert_ne!(camera.yaw, original);
}

#[test]
fn shift_turns_an_orbit_drag_into_a_pan() {
    for (left_down, right_down) in [(true, false), (false, true)] {
        let mut camera = camera();
        let original = camera.clone();
        apply_navigation(
            &mut camera,
            ViewportInput {
                dragging: true,
                pointer_delta: [20.0, 10.0],
                left_down,
                right_down,
                shift_down: true,
                ..input()
            },
            [1920, 1080],
        );
        assert_eq!((camera.yaw, camera.pitch), (original.yaw, original.pitch));
        assert_ne!(camera.target, original.target);
    }
}
