pub mod budget;
pub mod camera;
pub mod engine;
pub mod gpu;
pub mod picking;
pub mod quality;
pub mod readback;
pub mod selection;
pub mod streaming;
pub mod types;

pub use budget::{decoded_charge, upload_charge, Budget, Reservation};
pub use camera::{Camera, Projection, DOLLY_BELOW};
pub use engine::{RenderEvent, RenderStats, SelectionStatus, ViewerEngine};
pub use readback::read_rgba;
pub use selection::{select_nodes, DrawNode, NodeSnapshot};
pub use streaming::{ClassOverlay, DecodedNode, ScalarOverlay, StreamRequest};
pub use types::{
    ClassStyle, ClipBox, CloudKey, CloudView, ColorMode, EdlSettings, NodeKey, Pane, PickHit,
    PointRef, RenderLimits, ScalarRamp, Transform, SCALAR_NONE, SCALAR_RAMP,
};

// Lets unit tests share the integration-test fixtures in `tests/common`.
#[cfg(test)]
extern crate self as nebula_render;
