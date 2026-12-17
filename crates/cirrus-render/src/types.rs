use cirrus_core::edits::{ClipFrame, CloudClip};
use cirrus_core::{Aabb, NodeId};

use crate::Camera;
use glam::{DMat4, DQuat, DVec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CloudKey {
    pub id: u64,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeKey {
    pub cloud: CloudKey,
    pub node: NodeId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: DVec3,
    pub rotation: DQuat,
    pub pivot: DVec3,
    /// Uniform scale about the pivot; finite and positive.
    pub scale: f64,
}

impl Transform {
    pub fn identity(pivot: DVec3) -> Self {
        Self {
            translation: DVec3::ZERO,
            rotation: DQuat::IDENTITY,
            pivot,
            scale: 1.0,
        }
    }

    pub fn local_to_world(&self, local: DVec3, offset: DVec3) -> DVec3 {
        offset + self.pivot + self.scale * (self.rotation * (local - self.pivot)) + self.translation
    }

    /// `rotation` must be a validated unit quaternion and `scale` positive.
    pub fn world_to_local(&self, world: DVec3, offset: DVec3) -> DVec3 {
        self.pivot
            + self.rotation.conjugate() * (world - offset - self.pivot - self.translation)
                / self.scale
    }

    /// Cloud-local to world, the matrix form of `local_to_world`.
    pub fn local_to_world_matrix(&self, offset: DVec3) -> DMat4 {
        DMat4::from_scale_rotation_translation(
            DVec3::splat(self.scale),
            self.rotation,
            offset + self.pivot + self.translation,
        ) * DMat4::from_translation(-self.pivot)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipBox {
    /// Before `yaw`, in the box's frame: cloud-local for a cloud's box,
    /// world for the scene's.
    pub bounds: Aabb,
    /// Radians about the vertical axis through the centre of `bounds`.
    pub yaw: f64,
    pub keep_inside: bool,
    /// Whether it clips.
    pub active: bool,
    /// Whether its outline is drawn.
    pub shown: bool,
    /// How strongly the box clips, 0..=1: an outside point is removed when
    /// its hash < fade. Only read while `active`.
    pub fade: f32,
}

impl ClipBox {
    /// An unturned box, active and shown.
    pub fn new(bounds: Aabb, keep_inside: bool) -> Self {
        Self {
            bounds,
            yaw: 0.0,
            keep_inside,
            active: true,
            shown: true,
            fade: 1.0,
        }
    }

    /// The box as a test on positions that `to_frame` maps into its frame.
    pub fn frame(&self, to_frame: DMat4) -> ClipFrame {
        ClipFrame::new(
            self.bounds.min,
            self.bounds.max,
            self.yaw,
            affine_rows(to_frame),
            self.keep_inside,
        )
    }

    /// The box as a cloud stores it: bounds, side and yaw; not `active` or `shown`.
    pub fn cloud_clip(&self) -> CloudClip {
        CloudClip {
            min: self.bounds.min,
            max: self.bounds.max,
            keep_inside: self.keep_inside,
            yaw: self.yaw,
        }
    }
}

/// The top three rows of an affine matrix.
pub fn affine_rows(matrix: DMat4) -> [[f64; 4]; 3] {
    std::array::from_fn(|row| matrix.row(row).to_array())
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// Point colors are gamma-encoded display/sRGB controls. RGB value 32768,
/// normalized intensity 0.5, and `Uniform([0.5; 3])` intentionally produce the
/// same encoded midpoint before the renderer converts them to linear output.
pub enum ColorMode {
    Rgb,
    Intensity,
    Elevation,
    /// Gamma-encoded display/sRGB components in the inclusive range 0 to 1.
    Uniform([f32; 3]),
    /// Per-class palette set with `ViewerEngine::set_class_styles`.
    Classification,
    /// The scalar overlay's value per point through `ramp`, with its first
    /// stop at `low` and its last at `high`. Points without a value, beyond
    /// the range, or with `low >= high` draw `SCALAR_NONE`, or are neither
    /// drawn nor picked with `hide_outside`.
    /// The cloud needs an overlay from `ViewerEngine::set_scalar_overlay`;
    /// without one the ramp reads the raw intensity.
    Scalar {
        low: f32,
        high: f32,
        ramp: ScalarRamp,
        hide_outside: bool,
    },
}

/// Colour ramp of `ColorMode::Scalar`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScalarRamp {
    #[default]
    BlueRed,
    Grey,
    Viridis,
    Rainbow,
}

impl ScalarRamp {
    pub const ALL: [ScalarRamp; 4] = [Self::BlueRed, Self::Grey, Self::Viridis, Self::Rainbow];

    pub fn name(self) -> &'static str {
        match self {
            Self::BlueRed => "Blue-red",
            Self::Grey => "Grey",
            Self::Viridis => "Viridis",
            Self::Rainbow => "Rainbow",
        }
    }

    /// Five evenly spaced stops, low to high, gamma-encoded display/sRGB bytes.
    pub fn stops(self) -> [[u8; 3]; 5] {
        match self {
            Self::BlueRed => SCALAR_RAMP,
            Self::Grey => [
                [0x00, 0x00, 0x00],
                [0x40, 0x40, 0x40],
                [0x80, 0x80, 0x80],
                [0xBF, 0xBF, 0xBF],
                [0xFF, 0xFF, 0xFF],
            ],
            Self::Viridis => [
                [0x44, 0x01, 0x54],
                [0x3B, 0x52, 0x8B],
                [0x21, 0x91, 0x8C],
                [0x5E, 0xC9, 0x62],
                [0xFD, 0xE7, 0x25],
            ],
            Self::Rainbow => [
                [0x00, 0x00, 0xFF],
                [0x00, 0xFF, 0xFF],
                [0x00, 0xFF, 0x00],
                [0xFF, 0xFF, 0x00],
                [0xFF, 0x00, 0x00],
            ],
        }
    }
}

/// Diverging Blue-red ramp of `ColorMode::Scalar` from `low` to `high`, in
/// gamma-encoded display/sRGB bytes.
pub const SCALAR_RAMP: [[u8; 3]; 5] = [
    [0x2C, 0x7B, 0xB6],
    [0xAB, 0xD9, 0xE9],
    [0xFF, 0xFF, 0xBF],
    [0xFD, 0xAE, 0x61],
    [0xD7, 0x19, 0x1C],
];

/// `ColorMode::Scalar` colour of a point without a value.
pub const SCALAR_NONE: [u8; 3] = [0x8A, 0x93, 0x9E];

/// Display style of one class index. Hidden classes are not drawn or picked
/// in any color mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClassStyle {
    /// Gamma-encoded display/sRGB bytes.
    pub color: [u8; 3],
    pub visible: bool,
    /// Drawn in its class colour in every colour mode. Ignored when hidden.
    pub highlight: bool,
    /// Share of the class's points drawn when `visible`, 0..=1.
    pub fade: f32,
}

#[derive(Clone, Debug)]
pub struct CloudView {
    pub key: CloudKey,
    pub visible: bool,
    pub transform: Transform,
    pub clip: Option<ClipBox>,
    /// The scene's box, in world coordinates; clips every cloud.
    pub scene_clip: Option<ClipBox>,
    /// The applied section's slab, world frame; clips every cloud.
    pub section_clip: Option<ClipBox>,
    /// Draw points outside `section_clip` at 25 % instead of hiding them.
    pub section_dim: bool,
    pub color: ColorMode,
    pub point_size: f32,
    /// Share of points drawn, 0..=1; a point draws when its hash < fade.
    pub fade: f32,
    /// Previous colour mode and the weight of `color` against it, 0..=1.
    pub color_from: Option<(ColorMode, f32)>,
    /// Draws and picks the cloud in one column of the target instead of over
    /// all of it, so one frame can show several views.
    pub pane: Option<Pane>,
}

/// A full-height column of the target with its own camera. Every cloud of a
/// frame needs a pane once one cloud has it.
#[derive(Clone, Debug)]
pub struct Pane {
    pub camera: Camera,
    /// Left edge in target pixels.
    pub x: u32,
    pub width: u32,
}

impl CloudView {
    /// The camera and pixel size the cloud is seen with on a `viewport`
    /// target drawn with `camera`.
    pub(crate) fn lens<'a>(
        &'a self,
        camera: &'a Camera,
        viewport: [u32; 2],
    ) -> (&'a Camera, [u32; 2]) {
        match &self.pane {
            Some(pane) => (&pane.camera, [pane.width.max(1), viewport[1]]),
            None => (camera, viewport),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RenderLimits {
    pub point_budget: u64,
    pub cpu_bytes: u64,
    pub gpu_bytes: u64,
}

impl Default for RenderLimits {
    fn default() -> Self {
        Self {
            point_budget: 2_000_000,
            cpu_bytes: 512 * 1024 * 1024,
            gpu_bytes: 512 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PointRef {
    pub cloud: CloudKey,
    pub node_name: String,
    pub record_index: u32,
    pub local_position: DVec3,
}

#[derive(Clone, Debug)]
pub struct PickHit {
    pub point: PointRef,
    pub rgb: Option<[u16; 3]>,
    pub intensity: Option<u16>,
    pub normal: Option<[f32; 3]>,
    pub extras: Vec<(String, f32)>,
}

/// Viewport-wide eye-dome lighting. `radius` is in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdlSettings {
    pub enabled: bool,
    pub strength: f32,
    pub radius: f32,
}

impl EdlSettings {
    pub const STRENGTH_RANGE: std::ops::RangeInclusive<f32> = 0.0..=5.0;
    pub const RADIUS_RANGE: std::ops::RangeInclusive<f32> = 1.0..=3.0;

    /// Rejects NaN, infinities and values outside the documented ranges.
    pub fn validate(&self) -> Result<(), String> {
        if !Self::STRENGTH_RANGE.contains(&self.strength) {
            return Err(format!("EDL strength {} is outside 0 to 5", self.strength));
        }
        if !Self::RADIUS_RANGE.contains(&self.radius) {
            return Err(format!("EDL radius {} is outside 1 to 3", self.radius));
        }
        Ok(())
    }
}

impl Default for EdlSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            strength: 1.0,
            radius: 1.4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ClipBox, EdlSettings};
    use cirrus_core::Aabb;

    #[test]
    fn neutral_fades_are_the_default() {
        let clip = ClipBox::new(Aabb::new([0.0; 3], [1.0; 3]), true);
        assert_eq!(clip.fade, 1.0);
    }

    #[test]
    fn edl_defaults_are_on_and_valid() {
        let settings = EdlSettings::default();
        assert!(settings.enabled);
        assert_eq!((settings.strength, settings.radius), (1.0, 1.4));
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn edl_accepts_range_bounds_and_rejects_non_finite_or_out_of_range() {
        let with = |strength, radius| EdlSettings {
            enabled: true,
            strength,
            radius,
        };
        for (strength, radius) in [(0.0, 1.0), (5.0, 3.0)] {
            assert!(with(strength, radius).validate().is_ok());
        }
        for (strength, radius) in [
            (f32::NAN, 1.4),
            (f32::INFINITY, 1.4),
            (-0.1, 1.4),
            (5.1, 1.4),
            (1.0, f32::NAN),
            (1.0, f32::NEG_INFINITY),
            (1.0, 0.9),
            (1.0, 3.1),
        ] {
            assert!(
                with(strength, radius).validate().is_err(),
                "{strength} {radius}"
            );
        }
    }
}
