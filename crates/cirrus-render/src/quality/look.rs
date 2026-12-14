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
        ];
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
}
