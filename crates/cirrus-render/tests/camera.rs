use cirrus_core::Aabb;
use cirrus_render::{Camera, Projection, Transform};
use glam::{DQuat, DVec3};

#[test]
fn fit_large_offset_uses_camera_relative_coordinates() {
    let bounds = Aabb::new(
        [700_000.0, 9_500_000.0, 0.0],
        [700_010.0, 9_500_010.0, 10.0],
    );
    let camera = Camera::fit(bounds, 16.0 / 9.0);
    let relative = DVec3::from_array(bounds.center()) - camera.origin();
    let ndc = camera
        .view_projection([1920, 1080])
        .project_point3(relative);
    assert!(ndc.x.abs() < 1e-8 && ndc.y.abs() < 1e-8);
    assert!((0.0..=1.0).contains(&ndc.z));
}

#[test]
fn transform_roundtrip_preserves_local_coordinates() {
    let t = Transform::identity(DVec3::splat(5.0));
    let offset = DVec3::new(700_000.0, 9_500_000.0, 0.0);
    let local = DVec3::new(0.125, 1.0, 2.0);
    assert!((t.world_to_local(t.local_to_world(local, offset), offset) - local).length() < 1e-8);
}

#[test]
fn rotated_transform_roundtrip_preserves_local_coordinates() {
    let t = Transform {
        translation: DVec3::new(3.0, -7.0, 11.0),
        rotation: DQuat::from_rotation_z(0.7),
        pivot: DVec3::new(4.0, 5.0, 6.0),
        scale: 1.0,
    };
    let offset = DVec3::new(700_000.0, 9_500_000.0, 50.0);
    let local = DVec3::new(0.125, 1.0, 2.0);
    assert!((t.world_to_local(t.local_to_world(local, offset), offset) - local).length() < 1e-8);
}

#[test]
fn scaled_transform_roundtrip_and_matrix_agree() {
    let t = Transform {
        translation: DVec3::new(3.0, -2.0, 1.0),
        rotation: DQuat::from_euler(glam::EulerRot::XYZ, 0.3, -0.5, 1.2),
        pivot: DVec3::new(1.0, 2.0, 3.0),
        scale: 0.98,
    };
    let offset = DVec3::new(1.0e6, 2.0e6, 50.0);
    let a = DVec3::new(0.125, 1.0, 2.0);
    let b = DVec3::new(-3.0, 4.5, 0.75);
    let c = DVec3::new(10.0, -20.0, 30.0);
    assert!((t.world_to_local(t.local_to_world(a, offset), offset) - a).length() < 1e-8);
    assert!(
        (t.local_to_world(t.pivot, offset) - (offset + t.pivot + t.translation)).length() < 1e-9
    );
    let apart = (t.local_to_world(a, offset) - t.local_to_world(b, offset)).length();
    assert!((apart - 0.98 * (a - b).length()).abs() < 1e-9);
    let matrix = t.local_to_world_matrix(offset);
    for local in [a, b, c] {
        assert!((matrix.transform_point3(local) - t.local_to_world(local, offset)).length() < 1e-6);
    }
}

#[test]
fn single_point_fit_is_finite() {
    let camera = Camera::fit(Aabb::new([2.0; 3], [2.0; 3]), 16.0 / 9.0);
    assert!(camera.distance.is_finite() && camera.distance > 0.0);
    assert!(camera.ortho_height.is_finite() && camera.ortho_height > 0.0);
    assert!(camera.view_projection([1920, 1080]).is_finite());
}

#[test]
fn extreme_finite_bounds_fit_stays_finite() {
    let bounds = Aabb::new([-f64::MAX; 3], [f64::MAX; 3]);
    let camera = Camera::fit(bounds, 9.0 / 16.0);

    assert!(camera.target.is_finite());
    assert!(camera.distance.is_finite() && camera.distance > 0.0);
    assert!(camera.ortho_height.is_finite() && camera.ortho_height > 0.0);
    assert!(camera.origin().is_finite());
    assert!(camera.view_projection([900, 1600]).is_finite());
}

#[test]
fn maximum_finite_single_point_fit_stays_finite() {
    let camera = Camera::fit(Aabb::new([f64::MAX; 3], [f64::MAX; 3]), 1.0);

    assert_eq!(camera.target, DVec3::splat(f64::MAX));
    assert!(camera.origin().is_finite());
    assert!(camera.view_projection([800, 800]).is_finite());
}

#[test]
fn portrait_fit_keeps_all_corners_visible() {
    let bounds = Aabb::new([-10.0, -10.0, -10.0], [10.0, 10.0, 10.0]);
    let camera = Camera::fit(bounds, 9.0 / 16.0);
    let matrix = camera.view_projection([900, 1600]);
    for x in [-10.0, 10.0] {
        for y in [-10.0, 10.0] {
            for z in [-10.0, 10.0] {
                let ndc = matrix.project_point3(DVec3::new(x, y, z) - camera.origin());
                assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0);
                assert!((0.0..=1.0).contains(&ndc.z));
            }
        }
    }
}

#[test]
fn extreme_zoom_stays_finite_and_positive() {
    let mut camera = Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0);
    for wheel in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 1e300, -1e300] {
        camera.zoom(wheel);
        assert!(camera.distance.is_finite() && camera.distance > 0.0);
        assert!(camera.ortho_height.is_finite() && camera.ortho_height > 0.0);
    }
}

#[test]
fn orthographic_fit_keeps_corners_in_webgpu_depth() {
    let bounds = Aabb::new([-4.0, -3.0, -2.0], [4.0, 3.0, 2.0]);
    let mut camera = Camera::fit(bounds, 16.0 / 9.0);
    camera.projection = Projection::Orthographic;
    let matrix = camera.view_projection([1920, 1080]);
    for corner in [[-4.0, -3.0, -2.0], [4.0, 3.0, 2.0]] {
        let ndc = matrix.project_point3(DVec3::from_array(corner) - camera.origin());
        assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0);
        assert!((0.0..=1.0).contains(&ndc.z));
    }
}

#[test]
fn orbit_up_vector_stays_finite_near_poles() {
    let mut camera = Camera::fit(Aabb::new([-1.0; 3], [1.0; 3]), 1.0);
    camera.orbit([0.0, f64::MAX]);
    assert!(camera.origin().is_finite());
    assert!(camera.view_projection([800, 600]).is_finite());
    camera.orbit([0.0, -f64::MAX]);
    assert!(camera.origin().is_finite());
    assert!(camera.view_projection([800, 600]).is_finite());
}

#[test]
fn large_offset_zoomed_pole_pan_stays_finite() {
    let bounds = Aabb::new(
        [700_000.0, 9_500_000.0, 100.0],
        [700_010.0, 9_500_010.0, 110.0],
    );
    let mut camera = Camera::fit(bounds, 16.0 / 9.0);
    for _ in 0..20 {
        camera.zoom(100.0);
    }
    camera.orbit([0.0, f64::MAX]);
    camera.pan([40.0, -20.0], [1920, 1080]);

    assert!(camera.target.is_finite());
    assert!(camera.view_projection([1920, 1080]).is_finite());
}

#[test]
fn zooming_in_flies_past_the_orbit_centre() {
    let mut camera = Camera::fit(Aabb::new([-20.0; 3], [20.0; 3]), 1.0);
    let centre = camera.target;
    let ahead = (centre - camera.origin()).normalize();
    for _ in 0..200 {
        camera.zoom(1.0);
    }
    assert!((camera.origin() - centre).dot(ahead) > 5.0);
    assert!(camera.distance > 1.0);
}
