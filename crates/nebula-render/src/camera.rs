use glam::{DMat4, DVec3};
use nebula_core::Aabb;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

const MIN_RADIUS: f64 = 0.001;
const MAX_CAMERA_SCALE: f64 = 1e15;
const POLE_MARGIN: f64 = 1e-6;
/// Metres. The largest `dolly_below`, about 20 cm a wheel notch.
pub const DOLLY_BELOW: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    Perspective,
    Orthographic,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub target: DVec3,
    pub yaw: f64,
    pub pitch: f64,
    pub distance: f64,
    pub vertical_fov: f64,
    pub ortho_height: f64,
    pub projection: Projection,
    /// Zooming in stops closing on `target` here and flies forward instead.
    pub dolly_below: f64,
}

impl Camera {
    pub fn fit(bounds: Aabb, aspect: f64) -> Self {
        let center = DVec3::new(
            bounds.min[0] * 0.5 + bounds.max[0] * 0.5,
            bounds.min[1] * 0.5 + bounds.max[1] * 0.5,
            bounds.min[2] * 0.5 + bounds.max[2] * 0.5,
        );
        let half_extent = DVec3::new(
            bounds.max[0] * 0.5 - bounds.min[0] * 0.5,
            bounds.max[1] * 0.5 - bounds.min[1] * 0.5,
            bounds.max[2] * 0.5 - bounds.min[2] * 0.5,
        );
        let radius = half_extent
            .x
            .hypot(half_extent.y)
            .hypot(half_extent.z)
            .clamp(MIN_RADIUS, MAX_CAMERA_SCALE);
        let aspect = valid_aspect(aspect);
        let vertical_fov = FRAC_PI_4;
        let vertical_half_fov = vertical_fov * 0.5;
        let horizontal_half_fov = (vertical_half_fov.tan() * aspect).atan();
        let min_half_fov = vertical_half_fov.min(horizontal_half_fov);

        Self {
            target: center,
            yaw: -FRAC_PI_2,
            pitch: FRAC_PI_4,
            distance: (radius / min_half_fov.sin() * 1.1).min(MAX_CAMERA_SCALE),
            vertical_fov,
            ortho_height: (2.0 * radius * (1.0 / aspect).max(1.0) * 1.1).min(MAX_CAMERA_SCALE),
            projection: Projection::Perspective,
            dolly_below: (radius * 0.1).min(DOLLY_BELOW),
        }
    }

    pub fn orbit(&mut self, delta: [f64; 2]) {
        if delta[0].is_finite() {
            self.yaw = (self.yaw + delta[0]).rem_euclid(std::f64::consts::TAU);
        }
        if !delta[1].is_nan() {
            self.pitch =
                (self.pitch + delta[1]).clamp(-FRAC_PI_2 + POLE_MARGIN, FRAC_PI_2 - POLE_MARGIN);
        }
    }

    pub fn pan(&mut self, delta: [f64; 2], viewport: [u32; 2]) {
        if viewport[0] == 0 || viewport[1] == 0 || !delta[0].is_finite() || !delta[1].is_finite() {
            return;
        }
        let (_, right, up) = self.basis();
        let world_height = match self.projection {
            Projection::Perspective => 2.0 * self.distance * (self.vertical_fov * 0.5).tan(),
            Projection::Orthographic => self.ortho_height,
        };
        let units_per_pixel = world_height / f64::from(viewport[1]);
        self.target += (-right * delta[0] + up * delta[1]) * units_per_pixel;
    }

    pub fn zoom(&mut self, wheel: f64) {
        let wheel = if wheel.is_nan() { 0.0 } else { wheel };
        let factor = (-wheel.clamp(-100.0, 100.0) * 0.1).exp();
        // Closing on the target never passes it: near it, carry it ahead.
        if factor < 1.0
            && self.projection == Projection::Perspective
            && self.distance * factor < self.dolly_below
        {
            let (forward, _, _) = self.basis();
            self.target += forward * (self.dolly_below * (1.0 - factor));
            return;
        }
        self.distance = (self.distance * factor).clamp(1e-6, 1e15);
        self.ortho_height = (self.ortho_height * factor).clamp(1e-6, 1e15);
    }

    pub fn origin(&self) -> DVec3 {
        let (forward, _, _) = self.basis();
        self.target - forward * self.distance
    }

    pub fn view_projection(&self, viewport: [u32; 2]) -> DMat4 {
        let (projection, view) = self.projection_view(viewport);
        projection * view
    }

    /// Projection and view matrices behind `view_projection`.
    pub(crate) fn projection_view(&self, viewport: [u32; 2]) -> (DMat4, DMat4) {
        let aspect = valid_aspect(if viewport[1] == 0 {
            1.0
        } else {
            f64::from(viewport[0]) / f64::from(viewport[1])
        });
        let (near, far) = self.depth_range();
        let projection = match self.projection {
            Projection::Perspective => DMat4::perspective_rh(
                self.vertical_fov.clamp(1e-6, std::f64::consts::PI - 1e-6),
                aspect,
                near,
                far,
            ),
            Projection::Orthographic => {
                let half_height = self.ortho_height.clamp(1e-6, 1e15) * 0.5;
                let half_width = half_height * aspect;
                DMat4::orthographic_rh(
                    -half_width,
                    half_width,
                    -half_height,
                    half_height,
                    near,
                    far,
                )
            }
        };
        let (forward, _, up) = self.basis();
        let view = DMat4::look_at_rh(DVec3::ZERO, forward, up);
        (projection, view)
    }

    /// Near and far clip distances of `view_projection`.
    pub(crate) fn depth_range(&self) -> (f64, f64) {
        let distance = self.distance.clamp(1e-6, 1e15);
        // Preserve depth precision while retaining ample room around a fitted sphere.
        let near = (distance * 0.01).clamp(1e-9, 1e13);
        let far = (distance * 100.0).clamp(near * 2.0, 1e18);
        (near, far)
    }

    fn basis(&self) -> (DVec3, DVec3, DVec3) {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let forward = DVec3::new(-cos_pitch * cos_yaw, -cos_pitch * sin_yaw, -sin_pitch);
        let right = DVec3::new(-sin_yaw, cos_yaw, 0.0);
        let up = right.cross(forward);
        (forward, right, up)
    }
}

fn valid_aspect(aspect: f64) -> f64 {
    if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        1.0
    }
}
