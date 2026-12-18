#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookMode {
    Solid,
    SeeThrough,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToneMap {
    Filmic,
    None,
}

/// Rendering parameters of a still.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub point_size: f32,
    pub mode: LookMode,
    pub opacity: f32,
    pub density: f32,
    pub edl_strength: f32,
    pub edl_radius: f32,
    pub edge_strength: f32,
    pub edge_thickness: f32,
    pub edge_colour: [f32; 3],
    pub edge_sensitivity: f32,
    /// Lens diameter in metres; 0 is off. Ignored in orthographic views.
    pub aperture: f32,
    /// None: the camera's target distance.
    pub focus_distance: Option<f32>,
    pub fog: f32,
    pub fog_colour: [f32; 3],
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub tone_map: ToneMap,
    /// Linear RGB, like `set_background`.
    pub background: [f32; 3],
    /// Mix of the sun and sky light over the flat colour; 0 is flat.
    pub lighting: f32,
    /// Degrees counter-clockwise from +x.
    pub sun_azimuth: f32,
    /// Degrees above the horizon.
    pub sun_elevation: f32,
    pub sun_intensity: f32,
    pub sun_colour: [f32; 3],
    pub sky_intensity: f32,
    pub sky_colour: [f32; 3],
    pub shadow_strength: f32,
    /// Angular radius of the sun in degrees.
    pub shadow_softness: f32,
    /// Edge in metres of the square around the target that casts shadows.
    pub shadow_area: f32,
    /// 0 turns ambient occlusion off.
    pub occlusion_strength: f32,
    /// Reach in metres of ambient occlusion.
    pub occlusion_radius: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            point_size: 1.0,
            mode: LookMode::Solid,
            opacity: 0.05,
            density: 1.0,
            edl_strength: 1.0,
            edl_radius: 1.4,
            edge_strength: 0.0,
            edge_thickness: 1.0,
            edge_colour: [0.0; 3],
            edge_sensitivity: 0.5,
            aperture: 0.0,
            focus_distance: None,
            fog: 0.0,
            fog_colour: [0.0; 3],
            exposure: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            tone_map: ToneMap::None,
            background: [0.0; 3],
            lighting: 0.0,
            sun_azimuth: 225.0,
            sun_elevation: 35.0,
            sun_intensity: 1.6,
            sun_colour: [1.0; 3],
            sky_intensity: 0.35,
            sky_colour: [1.0; 3],
            shadow_strength: 1.0,
            shadow_softness: 0.5,
            shadow_area: 100.0,
            occlusion_strength: 1.0,
            occlusion_radius: 0.4,
        }
    }
}

impl Look {
    pub fn validate(&self) -> Result<(), String> {
        let checks = [
            ("point size", self.point_size, 0.25, 8.0),
            ("opacity", self.opacity, 0.005, 1.0),
            ("density", self.density, 0.1, 4.0),
            ("EDL strength", self.edl_strength, 0.0, 5.0),
            ("EDL radius", self.edl_radius, 1.0, 3.0),
            ("edge strength", self.edge_strength, 0.0, 1.0),
            ("edge thickness", self.edge_thickness, 0.5, 4.0),
            ("edge sensitivity", self.edge_sensitivity, 0.0, 1.0),
            ("aperture", self.aperture, 0.0, f32::MAX),
            ("fog", self.fog, 0.0, 1.0),
            ("exposure", self.exposure, -4.0, 4.0),
            ("contrast", self.contrast, 0.0, 2.0),
            ("saturation", self.saturation, 0.0, 2.0),
            ("lighting", self.lighting, 0.0, 1.0),
            ("sun azimuth", self.sun_azimuth, f32::MIN, f32::MAX),
            ("sun elevation", self.sun_elevation, -90.0, 90.0),
            ("sun intensity", self.sun_intensity, 0.0, 5.0),
            ("sky intensity", self.sky_intensity, 0.0, 2.0),
            ("shadow strength", self.shadow_strength, 0.0, 1.0),
            ("shadow softness", self.shadow_softness, 0.0, 10.0),
            ("shadow area", self.shadow_area, f32::MIN_POSITIVE, f32::MAX),
            ("occlusion strength", self.occlusion_strength, 0.0, 8.0),
            (
                "occlusion radius",
                self.occlusion_radius,
                f32::MIN_POSITIVE,
                f32::MAX,
            ),
        ];
        let colours = [("sun", self.sun_colour), ("sky", self.sky_colour)];
        for (name, colour) in colours {
            if !colour.iter().all(|c| (0.0..=1.0).contains(c)) {
                return Err(format!("{name} colour {colour:?} is outside 0 to 1"));
            }
        }
        for (name, v, lo, hi) in checks {
            if !(lo..=hi).contains(&v) {
                return Err(format!("{name} {v} is outside {lo} to {hi}"));
            }
        }
        if let Some(focus) = self
            .focus_distance
            .filter(|focus| focus.is_nan() || *focus <= 0.0)
        {
            return Err(format!("focus distance {focus} must be above 0"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_validate_rejects_out_of_range() {
        assert!(Look::default().validate().is_ok());
        for look in [
            Look {
                point_size: 0.2,
                ..Look::default()
            },
            Look {
                opacity: 0.0,
                ..Look::default()
            },
            Look {
                edge_thickness: 5.0,
                ..Look::default()
            },
            Look {
                exposure: 4.5,
                ..Look::default()
            },
            Look {
                aperture: -1.0,
                ..Look::default()
            },
            Look {
                focus_distance: Some(0.0),
                ..Look::default()
            },
        ] {
            assert!(look.validate().is_err());
        }
    }

    #[test]
    fn light_ranges_validate() {
        assert!(Look::default().validate().is_ok());
        for look in [
            Look {
                lighting: 1.5,
                ..Look::default()
            },
            Look {
                sun_intensity: 6.0,
                ..Look::default()
            },
            Look {
                sky_intensity: 3.0,
                ..Look::default()
            },
            Look {
                shadow_softness: 11.0,
                ..Look::default()
            },
            Look {
                shadow_area: 0.0,
                ..Look::default()
            },
            Look {
                sun_elevation: 91.0,
                ..Look::default()
            },
        ] {
            assert!(look.validate().is_err(), "{look:?}");
        }
    }

    #[test]
    fn occlusion_ranges_validate() {
        for look in [
            Look {
                occlusion_strength: 8.1,
                ..Look::default()
            },
            Look {
                occlusion_radius: 0.0,
                ..Look::default()
            },
        ] {
            assert!(look.validate().is_err(), "{look:?}");
        }
    }
}
