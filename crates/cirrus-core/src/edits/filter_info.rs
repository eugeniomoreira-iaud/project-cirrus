//! What each noise filter does, where it falls short and where it comes from.
//! Shown in the filter dialogs and Help → Filters; plan 05's report reuses it.

use super::FilterSpec;
use crate::format::metadata::Metadata;

pub struct Citation {
    pub authors: &'static str,
    pub title: &'static str,
    pub venue: &'static str,
    pub year: u16,
    pub link: &'static str,
}

pub struct ParameterInfo {
    pub name: &'static str,
    /// `"scene units"` for lengths, empty for counts and factors.
    pub unit: &'static str,
    pub help: &'static str,
}

pub struct FilterInfo {
    pub name: &'static str,
    pub description: &'static str,
    pub removes: &'static str,
    pub misses: &'static str,
    pub parameters: &'static [ParameterInfo],
    pub citations: &'static [Citation],
}

const RUSU_2008: Citation = Citation {
    authors: "R. B. Rusu, Z. C. Marton, N. Blodow, M. Dolha, M. Beetz",
    title: "Towards 3D Point Cloud Based Object Maps for Household Environments",
    venue: "Robotics and Autonomous Systems 56(11), 927–941",
    year: 2008,
    link: "https://doi.org/10.1016/j.robot.2008.08.005",
};

const RUSU_2011: Citation = Citation {
    authors: "R. B. Rusu, S. Cousins",
    title: "3D is here: Point Cloud Library (PCL)",
    venue: "IEEE International Conference on Robotics and Automation (ICRA), 1–4",
    year: 2011,
    link: "https://doi.org/10.1109/ICRA.2011.5980567",
};

const ESTER_1996: Citation = Citation {
    authors: "M. Ester, H.-P. Kriegel, J. Sander, X. Xu",
    title:
        "A Density-Based Algorithm for Discovering Clusters in Large Spatial Databases with Noise",
    venue: "Proceedings of KDD-96, AAAI, 226–231",
    year: 1996,
    link: "https://cdn.aaai.org/KDD/1996/KDD96-037.pdf",
};

const RUSU_2010: Citation = Citation {
    authors: "R. B. Rusu",
    title: "Semantic 3D Object Maps for Everyday Manipulation in Human Living Environments",
    venue: "KI – Künstliche Intelligenz 24(4), 345–348",
    year: 2010,
    link: "https://doi.org/10.1007/s13218-010-0059-6",
};

static STATISTICAL: FilterInfo = FilterInfo {
    name: "Statistical outlier removal",
    description: "For each point, averages the distance to its k nearest neighbours. \
        Points whose average is more than n standard deviations above the mean \
        of all points are selected, as is a point with no neighbours. Hidden and \
        deleted points are ignored.",
    removes: "Isolated points and thin sparse haze that sit farther from their \
        neighbours than the cloud typically does.",
    misses: "Dense clusters of noise, because their points have close neighbours. \
        Sparse but real areas, such as thin vegetation or far scan edges, can be \
        selected by mistake; at low n, such as the default 1.0 (about 16 % of a \
        normal distribution), real points are selected too.",
    parameters: &[
        ParameterInfo {
            name: "Neighbours (k)",
            unit: "",
            help: "How many nearest neighbours are averaged for each point.",
        },
        ParameterInfo {
            name: "Deviations (n)",
            unit: "",
            help: "How many standard deviations above the mean distance a point \
                may be. Lower selects more points.",
        },
    ],
    citations: &[RUSU_2008],
};

static RADIUS: FilterInfo = FilterInfo {
    name: "Radius outlier removal",
    description: "Selects every point with fewer than N other points within a \
        fixed radius, which includes points exactly at that distance. Hidden and \
        deleted points are ignored.",
    removes: "Isolated points and small sparse groups with too few neighbours \
        nearby.",
    misses: "Noise that is dense enough to meet the neighbour count. The result \
        depends on the local density: a radius that suits dense areas selects \
        legitimate points where the scan is sparse.",
    parameters: &[
        ParameterInfo {
            name: "Radius (r)",
            unit: "scene units",
            help: "Search distance around each point.",
        },
        ParameterInfo {
            name: "Min neighbours (N)",
            unit: "",
            help: "A point with fewer other points than this within the radius is \
                selected.",
        },
    ],
    citations: &[RUSU_2011],
};

static SMALL_CLUSTER: FilterInfo = FilterInfo {
    name: "Small-cluster removal",
    description: "Groups the points into connected components of occupied voxels \
        (26-connected) and selects the components that hold fewer than M points. \
        Hidden and deleted points are ignored.",
    removes: "Small detached groups of points, such as floating debris, birds or \
        reflections away from the main scan.",
    misses: "Noise attached to larger structures, and noise groups of M points or \
        more. It also selects small real objects that stand apart, such as a \
        lone post or a pole.",
    parameters: &[
        ParameterInfo {
            name: "Voxel size (v)",
            unit: "scene units",
            help: "Edge of the voxels. Points in the same or touching voxels \
                belong to one cluster, so a larger voxel joins more points.",
        },
        ParameterInfo {
            name: "Min points (M)",
            unit: "",
            help: "A cluster with fewer points than this is selected.",
        },
    ],
    citations: &[ESTER_1996, RUSU_2010],
};

/// Thin overlaps' selection; not in the Filters menu.
pub const OVERLAP: FilterInfo = FilterInfo {
    name: "Overlap thinning",
    description: "Divides the scene into world voxels and counts the points of every \
        chosen cloud in each, ignoring classes, clip boxes and deletions. Selects \
        the thinned cloud's points in voxels where another chosen cloud has more \
        points, or as many and comes earlier in the scene.",
    removes: "Duplicate coverage where scans overlap, leaving the densest scan in \
        each voxel.",
    misses: "Overlaps between clouds that were not chosen, and misaligned \
        overlaps whose points fall in different voxels.",
    parameters: &[ParameterInfo {
        name: "Voxel size (v)",
        unit: "scene units",
        help: "Edge of the world voxels the clouds are counted in.",
    }],
    citations: &[],
};

const ZHANG_2016: Citation = Citation {
    authors: "W. Zhang, J. Qi, P. Wan, H. Wang, D. Xie, X. Wang, G. Yan",
    title: "An Easy-to-Use Airborne LiDAR Data Filtering Method Based on Cloth Simulation",
    venue: "Remote Sensing 8(6), 501",
    year: 2016,
    link: "https://doi.org/10.3390/rs8060501",
};

static GROUND: FilterInfo = FilterInfo {
    name: "Ground (cloth simulation)",
    description: "Turns the cloud upside down and drops a cloth onto it. The cloth \
        rests on the lowest points and follows the terrain; points within the max \
        distance of the cloth are selected as ground. Hidden and deleted points \
        are ignored.",
    removes: "Selects the bare ground: streets, fields, slopes and the floor around \
        buildings, without the buildings, trees and other objects above it.",
    misses: "Ground under dense low vegetation, which the cloth cannot reach, and \
        low objects within the max distance of the cloth, such as kerbs and low \
        walls, which are selected as ground.",
    parameters: &[
        ParameterInfo {
            name: "Terrain",
            unit: "",
            help: "How stiff the cloth is: Flat (3), Gentle slope (2) or Steep (1). \
                A stiffer cloth bridges objects better but cuts hills.",
        },
        ParameterInfo {
            name: "Cloth cell",
            unit: "m",
            help: "Distance between cloth nodes. Larger cells bridge wider objects \
                but follow small terrain features less.",
        },
        ParameterInfo {
            name: "Max distance",
            unit: "m",
            help: "A point this close to the cloth, above or below, is ground.",
        },
    ],
    citations: &[ZHANG_2016],
};

static HAG: FilterInfo = FilterInfo {
    name: "Height above ground",
    description: "Selects the points whose height above the ground model is within \
        the range. Hidden and deleted points are ignored.",
    removes: "Selects points at a chosen height over the terrain, such as low \
        vegetation, vehicles or anything above a given level.",
    misses: "Points outside the ground raster, and heights where the ground model \
        is wrong, such as under dense vegetation or buildings with no ground.",
    parameters: &[
        ParameterInfo {
            name: "From",
            unit: "m",
            help: "Lowest height above ground that is selected.",
        },
        ParameterInfo {
            name: "To",
            unit: "m",
            help: "Highest height above ground that is selected.",
        },
    ],
    citations: &[],
};

const WEINMANN_2015: Citation = Citation {
    authors: "M. Weinmann, B. Jutzi, S. Hinz, C. Mallet",
    title: "Semantic point cloud interpretation based on optimal neighborhoods, \
        relevant features and efficient classifiers",
    venue: "ISPRS Journal of Photogrammetry and Remote Sensing 105, 286–304",
    year: 2015,
    link: "https://doi.org/10.1016/j.isprsjprs.2015.01.016",
};

static VEGETATION: FilterInfo = FilterInfo {
    name: "Vegetation",
    description: "Among the points within the height range above the ground model, \
        selects those whose 16 nearest points spread in all directions: the \
        smallest of their three principal spreads (scatter) is large enough and \
        the points do not lie on a plane (planarity). Hidden and deleted points \
        are ignored.",
    removes: "Selects foliage and tree crowns, leaving out walls, roofs and the \
        ground, which are planar.",
    misses: "Trunks, wires and other thin linear parts, which are not scattered, \
        and very sparse foliage. Building edges and rough clutter at vegetation \
        height can be selected.",
    parameters: &[
        ParameterInfo {
            name: "From",
            unit: "m",
            help: "Lowest height above ground that is searched.",
        },
        ParameterInfo {
            name: "To",
            unit: "m",
            help: "Highest height above ground that is searched.",
        },
        ParameterInfo {
            name: "Scatter over",
            unit: "",
            help: "A point is selected only when its neighbourhood's smallest spread, \
                relative to the largest, is over this. Higher selects less.",
        },
        ParameterInfo {
            name: "Planarity under",
            unit: "",
            help: "A point is selected only when its neighbourhood's planarity is \
                under this. Lower selects less.",
        },
    ],
    citations: &[WEINMANN_2015],
};

/// Statistical, radius, small cluster, ground, height above ground,
/// vegetation: the order of the Filters menu.
pub const FILTERS: [&FilterInfo; 6] = [
    &STATISTICAL,
    &RADIUS,
    &SMALL_CLUSTER,
    &GROUND,
    &HAG,
    &VEGETATION,
];

pub fn filter_info(filter: &FilterSpec) -> &'static FilterInfo {
    match filter {
        FilterSpec::StatisticalOutlier { .. } => FILTERS[0],
        FilterSpec::RadiusOutlier { .. } => FILTERS[1],
        FilterSpec::SmallCluster { .. } => FILTERS[2],
        FilterSpec::Overlap { .. } => &OVERLAP,
        FilterSpec::Ground { .. } => FILTERS[3],
        FilterSpec::HeightAboveGround { .. } => FILTERS[4],
        FilterSpec::Vegetation { .. } => FILTERS[5],
    }
}

/// The filter of menu index `kind` with defaults sized to the cloud's finest
/// level spacing.
pub fn default_filter(kind: usize, metadata: &Metadata) -> FilterSpec {
    let s = metadata.level_spacing(metadata.hierarchy.depth);
    match kind {
        0 => FilterSpec::StatisticalOutlier { k: 6, n: 1.0 },
        1 => FilterSpec::RadiusOutlier {
            radius: 4.0 * s,
            min_neighbours: 4,
        },
        3 => FilterSpec::Ground {
            rigidness: 2,
            cell: 0.5,
            max_distance: 0.2,
        },
        4 => FilterSpec::HeightAboveGround {
            model: 0,
            low: 0.5,
            high: 2.0,
            to_ground: None,
        },
        5 => FilterSpec::Vegetation {
            model: 0,
            low: 0.2,
            high: 1000.0,
            scatter_over: 0.15,
            planarity_under: 0.7,
            to_ground: None,
        },
        _ => FilterSpec::SmallCluster {
            voxel: 2.0 * s,
            min_points: 50,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(spacing: f64) -> Metadata {
        serde_json::from_value(serde_json::json!({
            "version": "2.0", "points": 0,
            "hierarchy": {"firstChunkSize": 22, "stepSize": 5, "depth": 3},
            "offset": [0.0, 0.0, 0.0], "scale": [0.001, 0.001, 0.001],
            "spacing": spacing,
            "boundingBox": {"min": [0.0, 0.0, 0.0], "max": [64.0, 64.0, 64.0]},
            "encoding": "DEFAULT", "attributes": []
        }))
        .unwrap()
    }

    #[test]
    fn every_filter_has_a_record() {
        let m = metadata(8.0);
        // Parameter count is the number of fields of the variant.
        let cases = [
            (
                "Statistical outlier removal",
                2,
                vec!["10.1016/j.robot.2008.08.005"],
            ),
            (
                "Radius outlier removal",
                2,
                vec!["10.1109/ICRA.2011.5980567"],
            ),
            (
                "Small-cluster removal",
                2,
                vec!["KDD96-037", "10.1007/s13218-010-0059-6"],
            ),
            ("Ground (cloth simulation)", 3, vec!["10.3390/rs8060501"]),
            ("Height above ground", 2, vec![]),
            ("Vegetation", 4, vec!["10.1016/j.isprsjprs.2015.01.016"]),
        ];
        for (kind, (name, fields, links)) in cases.into_iter().enumerate() {
            let spec = default_filter(kind, &m);
            let info = filter_info(&spec);
            assert_eq!(info.name, name);
            assert!(std::ptr::eq(info, FILTERS[kind]));
            // `model` and `to_ground` are not parameters.
            let debug = format!("{spec:?}");
            let fields_of_variant = debug.matches(": ").count()
                - debug.matches("model: ").count()
                - debug.matches("to_ground: ").count();
            assert_eq!(fields_of_variant, fields);
            assert_eq!(info.parameters.len(), fields_of_variant);
            assert!(!info.description.is_empty());
            assert!(!info.removes.is_empty());
            assert!(!info.misses.is_empty());
            assert_eq!(info.citations.len(), links.len());
            for (citation, link) in info.citations.iter().zip(links) {
                assert!(citation.link.contains(link), "{name}: {}", citation.link);
            }
        }
    }

    #[test]
    fn defaults_are_valid() {
        let m = metadata(8.0);
        for kind in 0..FILTERS.len() {
            assert!(default_filter(kind, &m).is_valid(m.cube_edge()));
        }
    }

    #[test]
    fn defaults_follow_the_cloud_spacing() {
        // Finest level spacing: 8 / 2^3 = 1.
        let m = metadata(8.0);
        assert_eq!(
            default_filter(0, &m),
            FilterSpec::StatisticalOutlier { k: 6, n: 1.0 }
        );
        assert_eq!(
            default_filter(1, &m),
            FilterSpec::RadiusOutlier {
                radius: 4.0,
                min_neighbours: 4
            }
        );
        assert_eq!(
            default_filter(2, &m),
            FilterSpec::SmallCluster {
                voxel: 2.0,
                min_points: 50
            }
        );
    }
}
