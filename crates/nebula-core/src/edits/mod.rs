//! Non-destructive edit layers: each assigns a class to the points a lasso or
//! plane selected. A point's effective class comes from the last layer that
//! contains it. Points are identified by node name and index within the node.

pub(crate) mod filter;
mod filter_info;
mod layer;
mod members;
mod select;
mod tiles;

pub use filter::{
    run_filter, FilterHits, FilterSpec, CELL_RANGE, HAG_RANGE, K_RANGE, MAX_DISTANCE_RANGE,
    MIN_NEIGHBOURS_RANGE, MIN_POINTS_RANGE, N_RANGE, RIGIDNESS_RANGE,
};
pub use filter_info::{default_filter, filter_info, Citation, FilterInfo, ParameterInfo, FILTERS};
pub use layer::{
    merge_classes, read_layer, write_layer, ClassIndex, ClipFrame, CloudClip, LassoGeometry, Layer,
    LayerKind, LayerSpec, PlaneGeometry, SelectOp, IDENTITY_ROWS,
};
pub use members::{Members, NodeMembers};
pub use select::{eligible, group, plane_from_points, select, GroupKey};
pub(crate) use select::{in_lasso, in_plane};
pub use tiles::{region, tiles, RegionPoint, Tile, TILE_POINTS};
