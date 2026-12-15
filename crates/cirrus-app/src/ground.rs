//! The ground model: the cloth found by the Ground filter, kept with the
//! scene and listed in Results.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use cirrus_core::edits::{eligible, ClassIndex, ClipFrame, CloudClip, FilterSpec};
use cirrus_core::ground::ClothStats;
use cirrus_core::{CancelToken, Octree};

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
}

impl GroundModel {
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
    let clip = input.clip.map(|clip| clip.frame());
    let eligible = |node: &str, data: &cirrus_core::NodeData| {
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
    };
    let (terrain, stats) = cirrus_core::ground::cloth(
        &input.octree,
        rigidness,
        cell,
        max_distance,
        &eligible,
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
        }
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
}
