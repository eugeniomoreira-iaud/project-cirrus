use cirrus_core::{Aabb, NodeId};
use glam::{DQuat, DVec3};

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
}

impl Transform {
    pub fn identity(pivot: DVec3) -> Self {
        Self {
            translation: DVec3::ZERO,
            rotation: DQuat::IDENTITY,
            pivot,
        }
    }

    pub fn local_to_world(&self, local: DVec3, offset: DVec3) -> DVec3 {
        offset + self.pivot + self.rotation * (local - self.pivot) + self.translation
    }

    /// `rotation` must be a validated unit quaternion.
    pub fn world_to_local(&self, world: DVec3, offset: DVec3) -> DVec3 {
        self.pivot + self.rotation.conjugate() * (world - offset - self.pivot - self.translation)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipBox {
    pub bounds: Aabb,
    pub keep_inside: bool,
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
}

#[derive(Clone, Debug)]
pub struct CloudView {
    pub key: CloudKey,
    pub visible: bool,
    pub transform: Transform,
    pub clip: Option<ClipBox>,
    pub color: ColorMode,
    pub point_size: f32,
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
