//! Non-destructive edit layers: each assigns a class to the points a lasso or
//! plane selected. A point's effective class comes from the last layer that
//! contains it. Points are identified by node name and index within the node.

mod filter;
mod layer;
mod members;
mod select;
mod tiles;

pub use filter::{run_filter, FilterHits, FilterSpec};
pub use layer::{
    merge_classes, read_layer, write_layer, ClassIndex, LassoGeometry, Layer, LayerKind, LayerSpec,
    PlaneGeometry, SelectOp,
};
pub use members::{Members, NodeMembers};
pub use select::{eligible, plane_from_points, select};
pub use tiles::{region, tiles, RegionPoint, Tile, TILE_POINTS};
