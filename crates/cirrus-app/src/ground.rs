//! The ground model: the cloth found by the Ground filter, kept with the
//! scene and listed in Results.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use cirrus_core::contour::Contour;
use cirrus_core::edits::{eligible, ClassIndex, ClipFrame, CloudClip, FilterSpec};
use cirrus_core::ground::{ClothStats, Terrain};
use cirrus_core::section::{write_polylines_dxf, Polyline};
use cirrus_core::vegetation::VegetationStats;
use cirrus_core::{CancelToken, Octree};
use glam::{DMat4, DVec3};

use crate::edits::{base_classes, EditStack};

use crate::registration::utc_date_time;
use crate::report::{Block, Cell, Chart, Kind, OperationReport, Series, Table};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundModel {
    /// Unix seconds, as the other records.
    pub created: i64,
    /// Persistent id of the cloud the model was found on.
    pub cloud: u64,
    pub cloud_name: String,
    /// File (global) coordinates to world: `local_to_world_matrix(offset) *
    /// translate(-offset)`, since the raster is in file coordinates.
    pub file_to_world: [[f64; 4]; 4],
    /// Always `FilterSpec::Ground`.
    pub spec: FilterSpec,
    pub stats: ClothStats,
    /// The raster file.
    pub path: String,
    #[serde(default)]
    pub contours: ContourSettings,
}

/// Export contours settings, kept with the model and the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContourSettings {
    pub interval: f64,
    pub index_every: u32,
    /// `None` = the raster's own range.
    pub range: Option<[f64; 2]>,
    pub shown: bool,
}

impl Default for ContourSettings {
    fn default() -> Self {
        Self {
            interval: 0.5,
            index_every: 5,
            range: None,
            shown: false,
        }
    }
}

/// The world z of file z 0 when `file_to_world` moves z by a pure
/// translation (z row `[0, 0, 1, tz]`, column-major), else 0.
fn z_shift(model: &GroundModel) -> f64 {
    let f = &model.file_to_world;
    if f[0][2] == 0.0 && f[1][2] == 0.0 && f[2][2] == 1.0 {
        f[3][2]
    } else {
        0.0
    }
}

/// The raster's z range as the contour levels see it (world z when untilted).
pub fn world_z_range(model: &GroundModel, terrain: &Terrain) -> [f64; 2] {
    let r = cirrus_core::contour::z_range(terrain);
    if !r[0].is_finite() || !r[1].is_finite() {
        return [0.0, 0.0];
    }
    let shift = z_shift(model);
    [r[0] + shift, r[1] + shift]
}

/// Most contour levels traced on the UI thread.
pub const MAX_LEVELS: f64 = 2000.0;

/// Whether the model's interval and range ask for more than [`MAX_LEVELS`].
pub fn too_many_levels(model: &GroundModel, terrain: &Terrain) -> bool {
    let s = &model.contours;
    let r = s.range.unwrap_or_else(|| world_z_range(model, terrain));
    (r[1] - r[0]) / s.interval > MAX_LEVELS
}

/// World-space contours of the model (vertices mapped by `file_to_world`).
/// When the transform moves z by a pure translation the levels are round in
/// world z. With a tilt the levels stay round in file z and each contour is
/// a file-level line mapped as it is (not a world-level one).
pub fn world_contours(model: &GroundModel, terrain: &Terrain) -> Vec<Contour> {
    if too_many_levels(model, terrain) {
        return Vec::new();
    }
    let m = DMat4::from_cols_array_2d(&model.file_to_world);
    let settings = &model.contours;
    let shift = z_shift(model);
    let range = settings
        .range
        .unwrap_or_else(|| world_z_range(model, terrain));
    cirrus_core::contour::contours(
        terrain,
        settings.interval,
        settings.index_every,
        range,
        shift,
    )
    .into_iter()
    .map(|mut c| {
        for p in &mut c.points {
            *p = m.transform_point3(DVec3::from(*p)).to_array();
        }
        c.level = c.points.first().map_or(c.level, |p| p[2]);
        c
    })
    .collect()
}

/// Writes world-space `contours` as a DXF with the index lines on their own layer.
pub fn write_contours(
    path: &Path,
    model: &GroundModel,
    contours: &[Contour],
    crs: Option<u32>,
) -> Result<(), String> {
    let mut comments = vec![
        format!("Cirrus {}", env!("CARGO_PKG_VERSION")),
        format!("Ground model: {}", model.cloud_name),
        "units: metres".to_owned(),
    ];
    if let Some(code) = crs {
        comments.insert(2, format!("CRS: EPSG:{code}"));
    }
    let polylines: Vec<Polyline> = contours
        .iter()
        .map(|c| Polyline {
            layer: usize::from(c.index),
            closed: c.closed,
            points: &c.points,
        })
        .collect();
    let file = std::fs::File::create_new(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            crate::ortho::clash_text(path)
        } else {
            e.to_string()
        }
    })?;
    let mut out = std::io::BufWriter::new(file);
    write_polylines_dxf(
        &mut out,
        &comments,
        &[("CIRRUS_CONTOURS", 8), ("CIRRUS_CONTOURS_INDEX", 7)],
        &polylines,
    )
    .map_err(|e| e.to_string())?;
    std::io::Write::flush(&mut out).map_err(|e| e.to_string())
}

/// File (global) coordinates to world for `cloud`, as the Ground job records it.
pub fn file_to_world(cloud: &crate::scene::CloudState) -> [[f64; 4]; 4] {
    let offset = DVec3::from_array(cloud.metadata.offset);
    (cloud.view.transform.local_to_world_matrix(offset) * DMat4::from_translation(-offset))
        .to_cols_array_2d()
}

impl GroundModel {
    /// Maps `cloud`'s local positions into the raster's file frame; `None`
    /// when the model's transform cannot be inverted.
    pub fn to_ground(&self, cloud: &crate::scene::CloudState) -> Option<[[f64; 4]; 4]> {
        let f = DMat4::from_cols_array_2d(&self.file_to_world);
        if f.determinant().abs() < 1e-12 {
            return None;
        }
        let offset = DVec3::from_array(cloud.metadata.offset);
        Some((f.inverse() * cloud.view.transform.local_to_world_matrix(offset)).to_cols_array_2d())
    }

    /// The warning when the model's cloud moved since, or is not open.
    pub fn stale(&self, scene: &crate::scene::Scene) -> Option<String> {
        let now = scene
            .clouds
            .iter()
            .find(|cloud| cloud.persistent_cloud_id == self.cloud)
            .map(file_to_world);
        (now != Some(self.file_to_world)).then(|| {
            format!(
                "Ground model is older than cloud {}; run Ground again",
                self.cloud_name
            )
        })
    }

    fn params(&self) -> (u32, f64, f64) {
        match self.spec {
            FilterSpec::Ground {
                rigidness,
                cell,
                max_distance,
            } => (rigidness, cell, max_distance),
            _ => (2, 0.5, 0.2),
        }
    }

    fn share(&self) -> f64 {
        self.stats.sample_ground as f64 / self.stats.sample_points.max(1) as f64
    }

    /// (title, metric) as the Results row shows them.
    pub fn row_text(&self) -> (String, String) {
        (
            format!(
                "Ground model · cell {:.2} m · {:.0} % ground",
                self.params().1,
                self.share() * 100.0
            ),
            format!(
                "cloth {} × {}, {} iterations",
                self.stats.cols, self.stats.rows, self.stats.iterations
            ),
        )
    }

    /// Height of the sample points over the cloth.
    pub fn chart(&self) -> Chart {
        let max = self.params().2;
        let edge = |i: usize| max * (i as f64 / 4.0 - 2.0);
        let bins = &self.stats.residuals;
        let mut points: Vec<[f64; 2]> = bins
            .iter()
            .enumerate()
            .map(|(i, &n)| [edge(i), n as f64])
            .collect();
        points.push([edge(bins.len()), bins.last().map_or(0.0, |&n| n as f64)]);
        Chart {
            title: "Height over cloth".to_owned(),
            x_label: "Height over cloth (m)".to_owned(),
            y_label: "Sample points".to_owned(),
            series: vec![Series {
                name: format!("{:.1} % ground", self.share() * 100.0),
                kind: Kind::Step,
                points,
            }],
            markers: Some((format!("max distance {max:.2} m"), vec![-max, max])),
            band: None,
            y_from_zero: true,
        }
    }

    pub fn report(&self) -> OperationReport {
        let (rigidness, cell, max) = self.params();
        let s = &self.stats;
        let terrain = match rigidness {
            3 => "Flat".to_owned(),
            2 => "Gentle slope".to_owned(),
            1 => "Steep".to_owned(),
            n => format!("rigidness {n}"),
        };
        let metadata = [
            ("Date", format!("{} UTC", utc_date_time(self.created))),
            ("Cloud", self.cloud_name.clone()),
            ("Terrain", terrain),
            ("Cloth cell", format!("{cell:.2} m")),
            ("Max distance", format!("{max:.2} m")),
            (
                "Sample level",
                format!(
                    "level {}, {:.1} cm spacing",
                    s.level,
                    s.level_spacing * 100.0
                ),
            ),
        ]
        .map(|(k, v)| (k.to_owned(), v))
        .to_vec();
        let text = |t: &str| Cell::Text(t.to_owned());
        let table = |title: &str, name: &str, columns: &[&str], rows| Table {
            title: title.to_owned(),
            name: name.to_owned(),
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
            rows,
        };
        let statistics = [
            ("cloth_columns", s.cols as f64),
            ("cloth_rows", s.rows as f64),
            ("iterations", f64::from(s.iterations)),
            ("sample_points", s.sample_points as f64),
            ("ground_share", self.share()),
        ]
        .map(|(k, v)| vec![text(k), Cell::Num(v)])
        .to_vec();
        let timings = vec![
            vec![text("raster pass"), Cell::Num(s.raster_seconds)],
            vec![text("cloth"), Cell::Num(s.cloth_seconds)],
        ];
        let edge = |i: usize| max * (i as f64 / 4.0 - 2.0);
        let residuals = s
            .residuals
            .iter()
            .enumerate()
            .map(|(i, &n)| {
                vec![
                    Cell::Num(edge(i)),
                    Cell::Num(edge(i + 1)),
                    Cell::Num(n as f64),
                ]
            })
            .collect();
        OperationReport {
            title: "Ground (cloth simulation)".to_owned(),
            metadata,
            blocks: vec![
                Block::Table(table(
                    "Statistics",
                    "statistics",
                    &["statistic", "value"],
                    statistics,
                )),
                Block::Table(table("Timings", "timings", &["phase", "seconds"], timings)),
                Block::Chart(self.chart()),
                Block::Table(table(
                    "Residuals",
                    "residuals",
                    &["bin_low_m", "bin_high_m", "points"],
                    residuals,
                )),
            ],
        }
    }
}

/// What the ground job needs from the scene.
#[derive(Clone)]
pub struct JobInput {
    pub octree: Arc<Octree>,
    pub stack: EditStack,
    pub cloud: u64,
    pub visible: HashSet<ClassIndex>,
    pub clip: Option<CloudClip>,
    /// The scene clip in the cloud's frame, as the selection job has it.
    pub scene_clip: Option<ClipFrame>,
    /// The selection layer: only layers below it set the classes.
    pub until: Option<u64>,
    pub spec: FilterSpec,
    /// Where the raster is written.
    pub path: PathBuf,
}

/// Which points of `input`'s cloud the job may use: visible class, inside
/// the clip and the scene clip, classes as the layers below `until` set them.
fn eligibility(input: &JobInput) -> impl Fn(&str, &cirrus_core::NodeData) -> Vec<bool> + Sync + '_ {
    let clip = input.clip.map(|clip| clip.frame());
    move |node, data| {
        let classes = input
            .stack
            .merged(input.cloud, node, &base_classes(data), input.until);
        data.positions
            .iter()
            .zip(classes)
            .map(|(position, class)| {
                eligible(
                    &input.visible,
                    clip.as_ref(),
                    input.scene_clip.as_ref(),
                    position.map(f64::from),
                    class,
                )
            })
            .collect()
    }
}

/// The vegetation job body: reruns the filter in `input.spec` over the
/// registered terrain for its statistics; the members are dropped.
pub fn run_vegetation(
    input: &JobInput,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> cirrus_core::Result<VegetationStats> {
    let FilterSpec::Vegetation { model, .. } = input.spec else {
        return Err(cirrus_core::Error::Invalid(
            "Not a vegetation filter.".into(),
        ));
    };
    let terrain = cirrus_core::ground::terrain(model)
        .ok_or_else(|| cirrus_core::Error::Invalid("Run Ground first".into()))?;
    cirrus_core::vegetation::vegetation(
        &input.octree,
        &terrain,
        &input.spec,
        &eligibility(input),
        cirrus_core::edits::TILE_POINTS,
        cancel,
        progress,
    )
    .map(|(_, stats)| stats)
}

/// The Vegetation report: bands, and the scatter and planarity of the
/// selected points with their thresholds.
pub fn vegetation_report(
    stats: &VegetationStats,
    spec: &FilterSpec,
    cloud_name: &str,
) -> OperationReport {
    let FilterSpec::Vegetation {
        low,
        high,
        scatter_over,
        planarity_under,
        ..
    } = *spec
    else {
        return OperationReport {
            title: "Vegetation".to_owned(),
            metadata: Vec::new(),
            blocks: Vec::new(),
        };
    };
    let band = [
        ("Low", 0.2, 0.5),
        ("Medium", 0.5, 2.0),
        ("High", 2.0, 1000.0),
        ("All", 0.2, 1000.0),
    ]
    .iter()
    .find(|b| (b.1, b.2) == (low, high))
    .map_or("Custom", |b| b.0);
    let top = if high >= 1000.0 {
        "∞".to_owned()
    } else {
        format!("{high:.2}")
    };
    let metadata = [
        ("Cloud", cloud_name.to_owned()),
        ("Band", band.to_owned()),
        ("HAG", format!("{low:.2} to {top} m")),
        ("Scatter over", format!("{scatter_over:.2}")),
        ("Planarity under", format!("{planarity_under:.2}")),
    ]
    .map(|(k, v)| (k.to_owned(), v))
    .to_vec();
    let text = |t: &str| Cell::Text(t.to_owned());
    let table = |title: &str, name: &str, columns: &[&str], rows| {
        Block::Table(Table {
            title: title.to_owned(),
            name: name.to_owned(),
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
            rows,
        })
    };
    let bands = ["Low", "Medium", "High"]
        .iter()
        .zip(stats.bands)
        .map(|(name, n)| vec![text(name), Cell::Num(n as f64)])
        .collect();
    let timings = vec![
        vec![text("candidates"), Cell::Num(stats.candidates as f64)],
        vec![text("vegetation"), Cell::Num(stats.seconds)],
    ];
    let mut blocks = vec![table("Bands", "bands", &["band", "points"], bands)];
    for (name, title, bins, threshold) in [
        ("scatter", "Scatter", &stats.scatter, scatter_over),
        ("planarity", "Planarity", &stats.planarity, planarity_under),
    ] {
        let edge = |i: usize| i as f64 / bins.len().max(1) as f64;
        let mut points: Vec<[f64; 2]> = bins
            .iter()
            .enumerate()
            .map(|(i, &n)| [edge(i), n as f64])
            .collect();
        points.push([1.0, bins.last().map_or(0.0, |&n| n as f64)]);
        blocks.push(Block::Chart(Chart {
            title: title.to_owned(),
            x_label: title.to_owned(),
            y_label: "Selected points".to_owned(),
            series: vec![Series {
                name: "Selected points".to_owned(),
                kind: Kind::Step,
                points,
            }],
            markers: Some((format!("threshold {threshold:.2}"), vec![threshold])),
            band: None,
            y_from_zero: true,
        }));
        let rows = bins
            .iter()
            .enumerate()
            .map(|(i, &n)| {
                vec![
                    Cell::Num(edge(i)),
                    Cell::Num(edge(i + 1)),
                    Cell::Num(n as f64),
                ]
            })
            .collect();
        blocks.push(table(title, name, &["bin_low", "bin_high", "points"], rows));
    }
    blocks.push(table("Timings", "timings", &["phase", "seconds"], timings));
    OperationReport {
        title: "Vegetation".to_owned(),
        metadata,
        blocks,
    }
}

/// The job body: the cloth over the cloud's eligible points, its raster
/// written to `input.path`. `progress` counts raster-pass points.
pub fn run_job(
    input: &JobInput,
    cancel: &CancelToken,
    progress: &(dyn Fn(u64, u64) + Sync),
) -> cirrus_core::Result<ClothStats> {
    let FilterSpec::Ground {
        rigidness,
        cell,
        max_distance,
    } = input.spec
    else {
        return Err(cirrus_core::Error::Invalid("Not a ground filter.".into()));
    };
    let (terrain, stats) = cirrus_core::ground::cloth(
        &input.octree,
        rigidness,
        cell,
        max_distance,
        &eligibility(input),
        cancel,
        progress,
    )?;
    if let Some(dir) = input.path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    terrain.write(&input.path)?;
    Ok(stats)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn model() -> GroundModel {
        GroundModel {
            created: 1_700_000_000,
            cloud: 1,
            cloud_name: "Scan 1".into(),
            file_to_world: [[0.0; 4]; 4],
            spec: FilterSpec::Ground {
                rigidness: 2,
                cell: 0.5,
                max_distance: 0.2,
            },
            stats: ClothStats {
                cols: 812,
                rows: 640,
                iterations: 37,
                level: 3,
                level_spacing: 0.125,
                sample_points: 1000,
                sample_ground: 610,
                residuals: vec![1; 48],
                raster_seconds: 0.5,
                cloth_seconds: 0.25,
            },
            path: String::new(),
            contours: Default::default(),
        }
    }

    fn cone() -> Terrain {
        let z = (0..25)
            .map(|i| {
                3.0 - ((i % 5) as f32 - 2.0)
                    .abs()
                    .max(((i / 5) as f32 - 2.0).abs())
            })
            .collect();
        Terrain {
            origin: [0.0, 0.0],
            cell: 1.0,
            cols: 5,
            rows: 5,
            z,
        }
    }

    #[test]
    fn contour_settings_default_and_old_files_load() {
        let mut json = serde_json::to_value(model()).unwrap();
        json.as_object_mut().unwrap().remove("contours");
        let old: GroundModel = serde_json::from_value(json).unwrap();
        assert_eq!(old.contours, ContourSettings::default());
        assert_eq!(old.contours.interval, 0.5);
        assert_eq!(old.contours.index_every, 5);
    }

    #[test]
    fn world_contours_apply_the_transform() {
        let mut m = model();
        m.file_to_world =
            DMat4::from_translation(DVec3::new(100.0, 200.0, 10.0)).to_cols_array_2d();
        m.contours.interval = 1.0;
        let t = cone();
        let file = cirrus_core::contour::contours(&t, 1.0, 5, [0.0, 3.0], 0.0);
        let world = world_contours(&m, &t);
        assert_eq!(file.len(), world.len());
        assert!(!file.is_empty());
        for (f, w) in file.iter().zip(&world) {
            assert_eq!(w.level, f.level + 10.0);
            assert_eq!(w.points[0][0], f.points[0][0] + 100.0);
            assert_eq!(w.points[0][1], f.points[0][1] + 200.0);
        }
    }

    #[test]
    fn too_many_levels_trace_nothing() {
        let mut m = model();
        m.contours.interval = 0.001;
        m.contours.range = Some([0.0, 3.0]);
        assert!(too_many_levels(&m, &cone()));
        assert!(world_contours(&m, &cone()).is_empty());
        m.contours.interval = 1.0;
        assert!(!too_many_levels(&m, &cone()));
    }

    #[test]
    fn contours_dxf_refuses_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.dxf");
        std::fs::write(&path, "x").unwrap();
        let err = write_contours(&path, &model(), &[], None).unwrap_err();
        assert!(err.contains("already exists"), "{err}");
    }

    #[test]
    fn levels_are_round_in_world_z() {
        let mut m = model();
        m.file_to_world =
            DMat4::from_translation(DVec3::new(100.0, 200.0, 10.3)).to_cols_array_2d();
        m.contours.interval = 0.5;
        let c = world_contours(&m, &cone());
        assert!(!c.is_empty());
        for c in &c {
            assert!(
                (c.level / 0.5 - (c.level / 0.5).round()).abs() < 1e-6,
                "{}",
                c.level
            );
        }
    }

    #[test]
    fn contours_dxf_has_layers_and_comments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.dxf");
        let mut m = model();
        m.contours.interval = 1.0;
        let t = cone();
        let c = world_contours(&m, &t);
        write_contours(&path, &m, &c, Some(25829)).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("CIRRUS_CONTOURS_INDEX") && text.contains("CIRRUS_CONTOURS\n"));
        let at = |s: &str| text.find(s).unwrap();
        assert!(at("Ground model: Scan 1") < at("CRS: EPSG:25829"));
        assert!(at("CRS: EPSG:25829") < at("units: metres"));
    }

    #[test]
    fn row_text_reads_cell_and_share() {
        assert_eq!(
            model().row_text(),
            (
                "Ground model · cell 0.50 m · 61 % ground".to_owned(),
                "cloth 812 × 640, 37 iterations".to_owned()
            )
        );
    }

    #[test]
    fn report_has_tables_and_chart() {
        let dir = tempfile::tempdir().unwrap();
        model().report().write(dir.path()).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for want in ["statistics.csv", "timings.csv", "residuals.csv"] {
            assert!(names.iter().any(|n| n == want), "{names:?}");
        }
        assert_eq!(names.iter().filter(|n| n.ends_with(".svg")).count(), 1);
    }

    #[test]
    fn to_ground_of_a_rotated_cloud_matches_hand_hag() {
        use cirrus_render::Transform;
        use glam::DQuat;
        let dir = tempfile::tempdir().unwrap();
        let (mut cloud, _octree) =
            crate::test_support::lattice_cloud(dir.path(), 1, &[[0.0, 0.0, 0.0]]);
        let mut m = model();
        m.file_to_world = file_to_world(&cloud);
        // 90 degrees about z plus a translation, no pivot.
        cloud.view.transform = Transform {
            translation: DVec3::new(10.0, 5.0, 1.0),
            rotation: DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2),
            pivot: DVec3::ZERO,
            scale: 1.0,
        };
        let to_ground = DMat4::from_cols_array_2d(&m.to_ground(&cloud).unwrap());
        let o = DVec3::from_array(cloud.metadata.offset);
        let (px, py, pz) = (1.0, 2.0, 3.0);
        // Rotating (x, y) by 90 degrees gives (-y, x); the model's cloud is untransformed.
        let by_hand = [-py + 10.0 + o.x, px + 5.0 + o.y, pz + 1.0 + o.z];
        let got = to_ground.transform_point3(DVec3::new(px, py, pz));
        for (a, b) in got.to_array().iter().zip(by_hand) {
            assert!((a - b).abs() < 1e-9, "{got:?} vs {by_hand:?}");
        }
        // Terrain z = 0.1 x: HAG through the helper equals HAG by hand.
        let hag = got.z - 0.1 * got.x;
        assert!((hag - (by_hand[2] - 0.1 * by_hand[0])).abs() < 1e-9);
    }

    #[test]
    fn vegetation_report_has_tables() {
        let stats = VegetationStats {
            bands: [1, 2, 3],
            scatter: vec![1; 50],
            planarity: vec![2; 50],
            candidates: 10,
            seconds: 0.5,
        };
        let spec = FilterSpec::Vegetation {
            model: 1,
            low: 0.2,
            high: 1000.0,
            scatter_over: 0.05,
            planarity_under: 0.5,
            to_ground: None,
        };
        let dir = tempfile::tempdir().unwrap();
        let report = vegetation_report(&stats, &spec, "Scan 1");
        assert_eq!(report.title, "Vegetation");
        assert_eq!(report.metadata[1], ("Band".to_owned(), "All".to_owned()));
        report.write(dir.path()).unwrap();
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        for want in ["bands.csv", "scatter.csv", "planarity.csv", "timings.csv"] {
            assert!(names.iter().any(|n| n == want), "{names:?}");
        }
        assert_eq!(names.iter().filter(|n| n.ends_with(".svg")).count(), 2);
    }
}
