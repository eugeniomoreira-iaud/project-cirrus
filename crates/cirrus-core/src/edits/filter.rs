//! Noise filters as a selection shape: the parameters a layer stores.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::members::Members;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FilterSpec {
    StatisticalOutlier { k: u32, n: f64 },
    RadiusOutlier { radius: f64, min_neighbours: u32 },
    SmallCluster { voxel: f64, min_points: u32 },
}

impl FilterSpec {
    pub fn name(&self) -> &'static str {
        match self {
            FilterSpec::StatisticalOutlier { .. } => "Statistical outlier",
            FilterSpec::RadiusOutlier { .. } => "Radius outlier",
            FilterSpec::SmallCluster { .. } => "Small cluster",
        }
    }
}

/// Precomputed hits of each filter a layer uses, matched by equal spec.
pub type FilterHits = [(FilterSpec, Arc<Members>)];
