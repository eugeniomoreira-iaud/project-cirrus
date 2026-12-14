//! Looks as stored data: Auto values, built-in presets and still render settings.

use std::time::Duration;

use cirrus_render::quality::{Look, LookMode, StillSettings, ToneMap};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum LookModeDto {
    Solid,
    SeeThrough,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ToneMapDto {
    Filmic,
    None,
}

/// Every `Look` field. `None` in `opacity`, `focus_distance` and `aperture` is Auto.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct LookDto {
    pub point_size: f32,
    pub mode: LookModeDto,
    pub opacity: Option<f32>,
    pub density: f32,
    pub edl_strength: f32,
    pub edl_radius: f32,
    pub edge_strength: f32,
    pub edge_thickness: f32,
    pub edge_colour: [f32; 3],
    pub edge_sensitivity: f32,
    pub aperture: Option<f32>,
    pub focus_distance: Option<f32>,
    pub fog: f32,
    pub fog_colour: [f32; 3],
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub tone_map: ToneMapDto,
    pub background: [f32; 3],
}

impl Default for LookDto {
    fn default() -> Self {
        Self {
            opacity: None,
            aperture: Some(0.0),
            ..Self::from_look(&Look::default())
        }
    }
}

/// What Auto values are worked out from.
pub struct AutoInputs {
    pub target_distance: f32,
    pub visible_points: u64,
    pub viewport: [u32; 2],
}

/// A wall of `n` overlapping layers reaches 0.5 coverage (spec 6.2, R38).
pub fn auto_opacity(point_size: f32, auto: &AutoInputs) -> f32 {
    let area = (auto.viewport[0].max(1) as f32) * (auto.viewport[1].max(1) as f32);
    let radius = point_size / 2.0;
    let n = (auto.visible_points as f32 * std::f32::consts::PI * radius * radius / area).max(1.0);
    (1.0 - 0.5f32.powf(1.0 / n)).clamp(0.005, 1.0)
}

pub fn auto_aperture(auto: &AutoInputs) -> f32 {
    0.02 * auto.target_distance
}

impl LookDto {
    pub fn resolve(&self, auto: &AutoInputs) -> Look {
        Look {
            point_size: self.point_size,
            mode: match self.mode {
                LookModeDto::Solid => LookMode::Solid,
                LookModeDto::SeeThrough => LookMode::SeeThrough,
            },
            opacity: self
                .opacity
                .unwrap_or_else(|| auto_opacity(self.point_size, auto))
                .clamp(0.005, 1.0),
            density: self.density,
            edl_strength: self.edl_strength,
            edl_radius: self.edl_radius,
            edge_strength: self.edge_strength,
            edge_thickness: self.edge_thickness,
            edge_colour: self.edge_colour,
            edge_sensitivity: self.edge_sensitivity,
            aperture: self
                .aperture
                .unwrap_or_else(|| auto_aperture(auto))
                .max(0.0),
            focus_distance: Some(
                self.focus_distance
                    .unwrap_or(auto.target_distance)
                    .max(0.001),
            ),
            fog: self.fog,
            fog_colour: self.fog_colour,
            exposure: self.exposure,
            contrast: self.contrast,
            saturation: self.saturation,
            tone_map: match self.tone_map {
                ToneMapDto::Filmic => ToneMap::Filmic,
                ToneMapDto::None => ToneMap::None,
            },
            background: self.background,
        }
    }

    /// A look with no Auto values.
    pub fn from_look(look: &Look) -> LookDto {
        LookDto {
            point_size: look.point_size,
            mode: match look.mode {
                LookMode::Solid => LookModeDto::Solid,
                LookMode::SeeThrough => LookModeDto::SeeThrough,
            },
            opacity: Some(look.opacity),
            density: look.density,
            edl_strength: look.edl_strength,
            edl_radius: look.edl_radius,
            edge_strength: look.edge_strength,
            edge_thickness: look.edge_thickness,
            edge_colour: look.edge_colour,
            edge_sensitivity: look.edge_sensitivity,
            aperture: Some(look.aperture),
            focus_distance: look.focus_distance,
            fog: look.fog,
            fog_colour: look.fog_colour,
            exposure: look.exposure,
            contrast: look.contrast,
            saturation: look.saturation,
            tone_map: match look.tone_map {
                ToneMap::Filmic => ToneMapDto::Filmic,
                ToneMap::None => ToneMapDto::None,
            },
            background: look.background,
        }
    }
}

pub struct BuiltIn {
    pub name: &'static str,
    pub look: fn(background: [f32; 3]) -> LookDto,
}

const DARK: [f32; 3] = [0.02; 3];
const WHITE: [f32; 3] = [1.0; 3];

fn classic(background: [f32; 3]) -> LookDto {
    LookDto {
        background,
        ..LookDto::default()
    }
}

fn daylight_on(background: [f32; 3]) -> LookDto {
    LookDto {
        tone_map: ToneMapDto::Filmic,
        edl_strength: 0.0,
        background,
        ..LookDto::default()
    }
}

fn daylight(_: [f32; 3]) -> LookDto {
    daylight_on(DARK)
}

fn illustration(_: [f32; 3]) -> LookDto {
    LookDto {
        edge_strength: 1.0,
        edge_thickness: 1.0,
        edge_colour: [0.0; 3],
        edge_sensitivity: 0.5,
        ..daylight_on(WHITE)
    }
}

fn studio_white(_: [f32; 3]) -> LookDto {
    daylight_on(WHITE)
}

fn xray_on(background: [f32; 3]) -> LookDto {
    LookDto {
        mode: LookModeDto::SeeThrough,
        opacity: None,
        density: 1.0,
        tone_map: ToneMapDto::Filmic,
        background,
        ..LookDto::default()
    }
}

fn xray(_: [f32; 3]) -> LookDto {
    xray_on(DARK)
}

fn xray_white(_: [f32; 3]) -> LookDto {
    xray_on(WHITE)
}

fn cinematic(_: [f32; 3]) -> LookDto {
    LookDto {
        aperture: None,
        focus_distance: None,
        ..daylight_on(DARK)
    }
}

pub const BUILT_INS: [BuiltIn; 8] = [
    BuiltIn {
        name: "Draft",
        look: classic,
    },
    BuiltIn {
        name: "Daylight",
        look: daylight,
    },
    BuiltIn {
        name: "Illustration",
        look: illustration,
    },
    BuiltIn {
        name: "Studio white",
        look: studio_white,
    },
    BuiltIn {
        name: "X-ray",
        look: xray,
    },
    BuiltIn {
        name: "X-ray white",
        look: xray_white,
    },
    BuiltIn {
        name: "Cinematic",
        look: cinematic,
    },
    BuiltIn {
        name: "Classic",
        look: classic,
    },
];

/// Settings of a still; they never interpolate and are not part of the look.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct RenderSettingsDto {
    pub size: [u32; 2],
    pub samples: u32,
    pub detail: u32,
    /// `None` is Auto.
    pub point_budget: Option<u64>,
    pub load_timeout_s: u32,
    pub transparent: bool,
}

impl Default for RenderSettingsDto {
    fn default() -> Self {
        Self {
            size: [1920, 1080],
            samples: 64,
            detail: 2,
            point_budget: None,
            load_timeout_s: 120,
            transparent: false,
        }
    }
}

impl RenderSettingsDto {
    pub fn still(&self, auto_budget: u64) -> StillSettings {
        StillSettings {
            size: self.size,
            samples: self.samples,
            detail: self.detail,
            point_budget: self.point_budget.unwrap_or(auto_budget),
            load_timeout: Duration::from_secs(self.load_timeout_s.into()),
            transparent: self.transparent,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.size.contains(&0) {
            return Err("Size must be at least 1 × 1".to_owned());
        }
        if !(1..=1024).contains(&self.samples) {
            return Err(format!("Samples {} is outside 1 to 1024", self.samples));
        }
        if !(1..=4).contains(&self.detail) {
            return Err(format!("Detail {} is outside 1 to 4", self.detail));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(visible_points: u64) -> AutoInputs {
        AutoInputs {
            target_distance: 50.0,
            visible_points,
            viewport: [100, 100],
        }
    }

    fn builtin(name: &str) -> LookDto {
        let b = BUILT_INS.iter().find(|b| b.name == name).unwrap();
        (b.look)([0.1; 3])
    }

    #[test]
    fn auto_opacity_gives_half_coverage_for_n_layers() {
        // n = pts * pi * 1 / 10000 = 4 for point size 2.
        let pts = (4.0 * 10_000.0 / std::f32::consts::PI) as u64;
        let a = auto_opacity(2.0, &auto(pts));
        assert!((1.0 - (1.0 - a).powi(4) - 0.5).abs() < 1e-3);
        assert_eq!(auto_opacity(2.0, &auto(0)), 0.5);
        assert_eq!(auto_opacity(2.0, &auto(u64::MAX / 2)), 0.005);
    }

    #[test]
    fn resolve_fills_auto_values() {
        let a = auto(1000);
        let xray = builtin("X-ray").resolve(&a);
        assert_eq!(xray.mode, LookMode::SeeThrough);
        assert_eq!(xray.opacity, auto_opacity(1.0, &a));
        let cine = builtin("Cinematic").resolve(&a);
        assert_eq!(cine.focus_distance, Some(50.0));
        assert_eq!(cine.aperture, 1.0);
        for b in &BUILT_INS {
            (b.look)([0.1; 3]).resolve(&a).validate().unwrap();
        }
    }

    #[test]
    fn look_dto_round_trips_and_fills_missing_fields() {
        for b in &BUILT_INS {
            let look = (b.look)([0.1; 3]);
            let json = serde_json::to_string(&look).unwrap();
            assert_eq!(serde_json::from_str::<LookDto>(&json).unwrap(), look);
        }
        let parsed: LookDto = serde_json::from_str(r#"{"point_size": 2.0}"#).unwrap();
        assert_eq!(
            parsed,
            LookDto {
                point_size: 2.0,
                ..LookDto::default()
            }
        );
        let auto: LookDto = serde_json::from_str(r#"{"opacity": null}"#).unwrap();
        assert_eq!(auto.opacity, None);
    }

    #[test]
    fn built_in_names_are_in_spec_order() {
        let names: Vec<_> = BUILT_INS.iter().map(|b| b.name).collect();
        assert_eq!(
            names,
            [
                "Draft",
                "Daylight",
                "Illustration",
                "Studio white",
                "X-ray",
                "X-ray white",
                "Cinematic",
                "Classic"
            ]
        );
    }

    #[test]
    fn render_settings_default_and_validate() {
        let s = RenderSettingsDto::default();
        assert!(s.validate().is_ok());
        let still = s.still(5_000_000);
        assert_eq!(still.size, [1920, 1080]);
        assert_eq!(still.samples, 64);
        assert_eq!(still.detail, 2);
        assert_eq!(still.point_budget, 5_000_000);
        assert_eq!(still.load_timeout, Duration::from_secs(120));
        assert!(RenderSettingsDto {
            samples: 0,
            ..s.clone()
        }
        .validate()
        .is_err());
        assert!(RenderSettingsDto { detail: 5, ..s }.validate().is_err());
    }
}
