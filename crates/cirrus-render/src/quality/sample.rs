use crate::camera::{Camera, Projection};
use glam::{DMat4, DVec3, DVec4};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

/// Radical inverse of `index` in `base`; index >= 1, result in [0, 1).
pub fn halton(mut index: u32, base: u32) -> f64 {
    let (mut f, mut r) = (1.0, 0.0);
    while index > 0 {
        f /= f64::from(base);
        r += f * f64::from(index % base);
        index /= base;
    }
    r
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SampleOffsets {
    /// Sub-pixel jitter in pixels, each in [-0.5, 0.5).
    pub pixel: [f64; 2],
    /// Lens position inside the unit disk.
    pub lens: [f64; 2],
}

/// pixel: (halton(i+1, 2), halton(i+1, 3)) - 0.5; lens: concentric disk map
/// of (halton(i+1, 5), halton(i+1, 7)).
pub fn sample_offsets(index: u32) -> SampleOffsets {
    let i = index + 1;
    let (a, b) = (2.0 * halton(i, 5) - 1.0, 2.0 * halton(i, 7) - 1.0);
    let lens = if a == 0.0 && b == 0.0 {
        [0.0, 0.0]
    } else {
        let (r, phi) = if a.abs() > b.abs() {
            (a, FRAC_PI_4 * (b / a))
        } else {
            (b, FRAC_PI_2 - FRAC_PI_4 * (a / b))
        };
        [r * phi.cos(), r * phi.sin()]
    };
    SampleOffsets {
        pixel: [halton(i, 2) - 0.5, halton(i, 3) - 0.5],
        lens,
    }
}

/// Toward-sun unit vector, `(cos el cos az, cos el sin az, sin el)`,
/// jittered for sample `index` inside `softness` degrees with
/// halton(index+1, 11) angle and sqrt(halton(index+1, 13)) radius.
pub fn sun_direction(azimuth: f32, elevation: f32, softness: f32, index: u32) -> [f64; 3] {
    let (azimuth, elevation) = (
        f64::from(azimuth).to_radians(),
        f64::from(elevation).to_radians(),
    );
    let sun = DVec3::new(
        elevation.cos() * azimuth.cos(),
        elevation.cos() * azimuth.sin(),
        elevation.sin(),
    );
    let i = index + 1;
    let angle = halton(i, 11) * TAU;
    let radius = halton(i, 13).sqrt() * f64::from(softness).to_radians().tan();
    let side = sun.cross(DVec3::Z).normalize_or(DVec3::X);
    let up = side.cross(sun);
    (sun + (side * angle.cos() + up * angle.sin()) * radius)
        .normalize()
        .to_array()
}

/// `J * P * S * V`, camera-relative like `Camera::view_projection`.
pub fn sample_view_projection(
    camera: &Camera,
    viewport: [u32; 2],
    offsets: &SampleOffsets,
    aperture: f64,
    focus: f64,
) -> DMat4 {
    let (projection, view) = camera.projection_view(viewport);
    let t = if camera.projection == Projection::Perspective && aperture > 0.0 {
        [
            offsets.lens[0] * aperture * 0.5,
            offsets.lens[1] * aperture * 0.5,
        ]
    } else {
        [0.0, 0.0]
    };
    // Eye moves by t in view x/y; the shear keeps the focus plane fixed.
    let shift = DMat4::from_cols(
        DVec4::X,
        DVec4::Y,
        DVec4::new(-t[0] / focus, -t[1] / focus, 1.0, 0.0),
        DVec4::new(-t[0], -t[1], 0.0, 1.0),
    );
    let (w, h) = (f64::from(viewport[0].max(1)), f64::from(viewport[1].max(1)));
    let jitter = DMat4::from_cols(
        DVec4::X,
        DVec4::Y,
        DVec4::Z,
        DVec4::new(
            2.0 * offsets.pixel[0] / w,
            -2.0 * offsets.pixel[1] / h,
            0.0,
            1.0,
        ),
    );
    jitter * projection * shift * view
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZERO: SampleOffsets = SampleOffsets {
        pixel: [0.0; 2],
        lens: [0.0; 2],
    };

    fn cam(projection: Projection) -> Camera {
        Camera {
            target: DVec3::ZERO,
            yaw: 0.3,
            pitch: 0.4,
            distance: 10.0,
            vertical_fov: 0.8,
            ortho_height: 8.0,
            projection,
            dolly_below: 0.0,
        }
    }

    fn ndc(m: &DMat4, p: DVec3) -> [f64; 2] {
        let c = *m * p.extend(1.0);
        [c.x / c.w, c.y / c.w]
    }

    #[test]
    fn halton_matches_known_values() {
        assert_eq!(halton(1, 2), 0.5);
        assert_eq!(halton(2, 2), 0.25);
        assert_eq!(halton(3, 2), 0.75);
        assert_eq!(halton(1, 3), 1.0 / 3.0);
    }

    #[test]
    fn sun_direction_follows_azimuth_and_jitters_inside_softness() {
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9);
        assert!(near(sun_direction(0.0, 0.0, 0.0, 0), [1.0, 0.0, 0.0]));
        assert!(near(sun_direction(90.0, 90.0, 0.0, 0), [0.0, 0.0, 1.0]));
        let centre = DVec3::from_array(sun_direction(30.0, 40.0, 0.0, 0));
        let angles = (0..64)
            .map(|i| {
                DVec3::from_array(sun_direction(30.0, 40.0, 5.0, i))
                    .angle_between(centre)
                    .to_degrees()
            })
            .collect::<Vec<_>>();
        assert!(
            angles.iter().all(|angle| *angle <= 5.0 + 1e-9),
            "{angles:?}"
        );
        assert!(angles.iter().sum::<f64>() / 64.0 > 1.0);
    }

    #[test]
    fn sample_offsets_stay_inside_pixel_and_disk() {
        for i in 0..1024 {
            let o = sample_offsets(i);
            assert!(o.pixel.iter().all(|p| (-0.5..0.5).contains(p)));
            assert!(o.lens[0].hypot(o.lens[1]) <= 1.0 + 1e-12);
        }
    }

    #[test]
    fn zero_offsets_reproduce_the_camera() {
        let c = cam(Projection::Perspective);
        let a = sample_view_projection(&c, [800, 600], &ZERO, 0.0, 10.0).to_cols_array();
        let b = c.view_projection([800, 600]).to_cols_array();
        assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12));
    }

    #[test]
    fn pixel_offset_moves_ndc_by_one_pixel() {
        let c = cam(Projection::Perspective);
        let p = DVec3::new(0.3, -0.2, 0.5);
        let base = ndc(&c.view_projection([800, 600]), p);
        let o = SampleOffsets {
            pixel: [0.5, 0.0],
            lens: [0.0; 2],
        };
        let m = sample_view_projection(&c, [800, 600], &o, 0.0, 10.0);
        let j = ndc(&m, p);
        assert!((j[0] - base[0] - 1.0 / 800.0).abs() < 1e-9);
        assert!((j[1] - base[1]).abs() < 1e-9);
    }

    #[test]
    fn lens_offset_keeps_the_focus_plane() {
        let c = cam(Projection::Perspective);
        // Camera-relative: the eye is the origin.
        let forward = (c.target - c.origin()).normalize();
        let on_axis = |d: f64| forward * d;
        let at = |lens: [f64; 2], p: DVec3| {
            let o = SampleOffsets {
                pixel: [0.0; 2],
                lens,
            };
            ndc(&sample_view_projection(&c, [800, 600], &o, 0.5, 10.0), p)
        };
        let (a, b) = (
            at([1.0, 0.0], on_axis(10.0)),
            at([-1.0, 0.0], on_axis(10.0)),
        );
        assert!((a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
        let (a, b) = (
            at([1.0, 0.0], on_axis(20.0)),
            at([-1.0, 0.0], on_axis(20.0)),
        );
        assert!((a[0] - b[0]).abs() > 1e-4);

        let o = SampleOffsets {
            pixel: [0.0; 2],
            lens: [1.0, 0.0],
        };
        let c = cam(Projection::Orthographic);
        let a = sample_view_projection(&c, [800, 600], &o, 0.5, 10.0);
        let b = sample_view_projection(&c, [800, 600], &o, 0.0, 10.0);
        assert_eq!(a, b);
    }
}
