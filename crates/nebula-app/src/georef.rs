//! Georeference: surveyed control points picked on the clouds.

use std::time::{SystemTime, UNIX_EPOCH};

use glam::DVec3;
use nebula_core::register::{solve_pairs, Pair, PairOptions, PairSolve, Similarity};
use nebula_render::PointRef;
use serde::{Deserialize, Serialize};

use crate::register_tool::{cloud, moved, pick_sigma};
use crate::registration::{chart, mm, series, utc_date_time, PickRef};
use crate::report::{crs_row, Block, Cell, Chart, Kind, OperationReport, Table};
use crate::scene::Scene;
use crate::theme::{MUTED, PAIR_COLOURS, SKY};
use crate::transform_steps::StepSource;
use crate::viewport::PickMark;

/// A control point's pick: the cloud it was made on (persistent ID), the
/// point, and its precision in metres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlPick {
    pub cloud: u64,
    pub at: PickRef,
    pub sigma: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlPoint {
    pub name: String,
    pub surveyed: [f64; 3],
    #[serde(default)]
    pub pick: Option<ControlPick>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Residual {
    /// World point before Apply.
    pub picked: [f64; 3],
    /// Metres.
    pub error: f64,
}

/// The last applied georeference, kept with the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeorefRecord {
    /// Unix seconds, UTC.
    pub created: i64,
    pub software: String,
    pub points: Vec<ControlPoint>,
    pub options: PairOptions,
    pub transform: Similarity,
    pub rms: f64,
    /// One per point; None when the point was not in the solve.
    pub residuals: Vec<Option<Residual>>,
}

pub struct GeorefSession {
    pub points: Vec<ControlPoint>,
    pub selected: Option<usize>,
    pub options: PairOptions,
    /// The EPSG field's text.
    pub epsg: String,
}

impl GeorefSession {
    /// The stored record's rows and options, else empty rows, Keep vertical
    /// on, Estimate scale off; the EPSG text is the scene's code.
    pub fn new(scene: &Scene) -> GeorefSession {
        let (points, options) = match &scene.georeference {
            Some(record) => (record.points.clone(), record.options),
            None => (
                Vec::new(),
                PairOptions {
                    keep_vertical: true,
                    estimate_scale: false,
                },
            ),
        };
        GeorefSession {
            points,
            selected: None,
            options,
            epsg: scene.crs.map(|c| c.to_string()).unwrap_or_default(),
        }
    }

    /// Appends `CP<nn>` at (0, 0, 0), enabled, unpicked.
    pub fn add_point(&mut self) {
        self.points.push(ControlPoint {
            name: format!("CP{:02}", self.points.len() + 1),
            surveyed: [0.0; 3],
            pick: None,
            enabled: true,
        });
    }

    /// Appends the parsed rows; nothing on error. Returns the count.
    pub fn import(&mut self, text: &str) -> Result<usize, String> {
        let rows = parse_control_points(text)?;
        let count = rows.len();
        self.points
            .extend(rows.into_iter().map(|(name, surveyed)| ControlPoint {
                name,
                surveyed,
                pick: None,
                enabled: true,
            }));
        Ok(count)
    }

    /// The first enabled unpicked row, while no row is selected.
    pub fn awaiting(&self) -> Option<usize> {
        if self.selected.is_some() {
            return None;
        }
        self.points
            .iter()
            .position(|p| p.enabled && p.pick.is_none())
    }

    /// Stores the pick on the selected row, else the awaited one; clears
    /// the selection. Returns the row index.
    pub fn pick(&mut self, scene: &Scene, point: &PointRef) -> Result<usize, String> {
        if self.points.is_empty() {
            return Err("Add a point first".to_owned());
        }
        let index = match self.selected.filter(|&i| i < self.points.len()) {
            Some(i) => i,
            None => self
                .awaiting()
                .ok_or_else(|| "Select a point to re-pick it".to_owned())?,
        };
        let Some(c) = scene.clouds.iter().find(|c| c.key == point.cloud) else {
            return Err("That cloud is no longer open.".to_owned());
        };
        self.points[index].pick = Some(ControlPick {
            cloud: c.persistent_cloud_id,
            at: PickRef {
                node: point.node_name.clone(),
                record: point.record_index,
                local: point.local_position.to_array(),
            },
            sigma: pick_sigma(c, &point.node_name),
        });
        self.selected = None;
        Ok(index)
    }

    /// Removes row `index`; a selection stays on its row.
    pub fn remove(&mut self, index: usize) {
        if index >= self.points.len() {
            return;
        }
        self.points.remove(index);
        self.selected = match self.selected {
            Some(i) if i == index => None,
            Some(i) if i > index => Some(i - 1),
            other => other,
        };
    }

    /// (row index, pair) for each enabled row picked on an open cloud, in row order.
    pub fn pairs(&self, scene: &Scene) -> Vec<(usize, Pair)> {
        self.points
            .iter()
            .enumerate()
            .filter(|(_, p)| p.enabled)
            .filter_map(|(index, p)| {
                let pair = Pair {
                    moving: picked_world(scene, p)?,
                    target: p.surveyed,
                    sigma_moving: p.pick.as_ref()?.sigma,
                    sigma_target: 0.0,
                };
                Some((index, pair))
            })
            .collect()
    }

    /// `Pick at least 3 points.` below three pairs, else `solve_pairs(.., self.options)`.
    pub fn solve(&self, scene: &Scene) -> Result<PairSolve, String> {
        let pairs: Vec<Pair> = self.pairs(scene).into_iter().map(|(_, p)| p).collect();
        if pairs.len() < 3 {
            return Err("Pick at least 3 points.".to_owned());
        }
        solve_pairs(&pairs, self.options).map_err(|e| e.to_string())
    }

    /// What Apply stores now (created = now, software = this version).
    pub fn record(&self, scene: &Scene) -> Result<GeorefRecord, String> {
        let solve = self.solve(scene)?;
        let mut residuals = vec![None; self.points.len()];
        for ((index, pair), error) in self.pairs(scene).into_iter().zip(&solve.errors) {
            residuals[index] = Some(Residual {
                picked: pair.moving,
                error: *error,
            });
        }
        let created = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Ok(GeorefRecord {
            created,
            software: env!("CARGO_PKG_VERSION").to_owned(),
            points: self.points.clone(),
            options: self.options,
            transform: solve.transform,
            rms: solve.rmse,
            residuals,
        })
    }

    /// Moves every open cloud by the solve as one undo command with one
    /// `Georeference` history step each (rms = the solve's RMSE), then
    /// stores the record. Returns the number of clouds moved.
    pub fn apply(&self, scene: &mut Scene) -> Result<usize, String> {
        let record = self.record(scene)?;
        let values: Vec<_> = scene
            .clouds
            .iter()
            .map(|c| {
                let value = moved(&c.view.transform, c.metadata.offset, &record.transform);
                (c.key, value)
            })
            .collect();
        scene.preview_transforms(&values)?;
        scene.commit_preview_as(StepSource::Georeference, Some(record.rms));
        scene.set_georeference(record);
        Ok(values.len())
    }
}

/// The pick's world point under its cloud's current transform; None when
/// unpicked or the cloud is not open.
pub fn picked_world(scene: &Scene, point: &ControlPoint) -> Option<[f64; 3]> {
    let pick = point.pick.as_ref()?;
    let c = cloud(scene, pick.cloud)?;
    let offset = DVec3::from_array(c.metadata.offset);
    Some(
        c.view
            .transform
            .local_to_world(DVec3::from_array(pick.at.local), offset)
            .to_array(),
    )
}

/// One mark per picked row on a shown cloud: number = row + 1, `MUTED` when
/// disabled, `SKY` when selected, else `PAIR_COLOURS[row % len]`; no label.
pub fn marks(scene: &Scene, points: &[ControlPoint], selected: Option<usize>) -> Vec<PickMark> {
    points
        .iter()
        .enumerate()
        .filter_map(|(index, p)| {
            cloud(scene, p.pick.as_ref()?.cloud).filter(|c| scene.shown(c))?;
            let colour = if !p.enabled {
                MUTED
            } else if selected == Some(index) {
                SKY
            } else {
                PAIR_COLOURS[index % PAIR_COLOURS.len()]
            };
            Some(PickMark {
                world: DVec3::from_array(picked_world(scene, p)?),
                number: index + 1,
                colour,
                label: None,
            })
        })
        .collect()
}

/// "Residual per point": one `Kind::Points` series, x = row number, y = mm.
pub fn charts(record: &GeorefRecord) -> Vec<Chart> {
    let points = record
        .residuals
        .iter()
        .enumerate()
        .filter_map(|(i, r)| Some([i as f64 + 1.0, r.as_ref()?.error * 1000.0]))
        .collect();
    vec![chart(
        "Residual per point",
        "Point",
        "Residual (mm)",
        vec![series("Residual", Kind::Points, points)],
    )]
}

/// The georeference report: metadata, the transform, the control points
/// table and the charts.
pub fn report(record: &GeorefRecord, crs: Option<u32>) -> OperationReport {
    let yes_no = |on: bool| if on { "yes" } else { "no" }.to_owned();
    let mut metadata = vec![
        (
            "Date".to_owned(),
            format!("{} UTC", utc_date_time(record.created)),
        ),
        ("Software".to_owned(), format!("Cirrus {}", record.software)),
    ];
    metadata.extend(crs_row(crs));
    metadata.extend([
        (
            "Keep vertical".to_owned(),
            yes_no(record.options.keep_vertical),
        ),
        (
            "Estimate scale".to_owned(),
            yes_no(record.options.estimate_scale),
        ),
        ("RMS".to_owned(), format!("{} mm", mm(record.rms))),
    ]);
    let t = &record.transform;
    let [x, y, z, w] = t.rotation;
    let [tx, ty, tz] = t.translation;
    let transform = format!(
        "## Transform\n\n- Scale: {:.6}\n- Rotation (x, y, z, w): {x:.9}, {y:.9}, {z:.9}, {w:.9}\n- Translation (m): {tx:.3}, {ty:.3}, {tz:.3}",
        t.scale
    );
    let rows = record
        .points
        .iter()
        .zip(&record.residuals)
        .map(|(p, r)| {
            let mut row = vec![Cell::Text(p.name.clone())];
            row.extend(p.surveyed.map(Cell::Num));
            match r {
                Some(r) => {
                    row.extend(r.picked.map(Cell::Num));
                    row.push(Cell::Num(r.error * 1000.0));
                }
                None => row.extend((0..4).map(|_| Cell::Text(String::new()))),
            }
            row.push(Cell::Text(yes_no(p.enabled)));
            row
        })
        .collect();
    let table = Table {
        title: "Control points".to_owned(),
        name: "control_points".to_owned(),
        columns: [
            "name",
            "surveyed_x_m",
            "surveyed_y_m",
            "surveyed_z_m",
            "picked_x_m",
            "picked_y_m",
            "picked_z_m",
            "residual_mm",
            "enabled",
        ]
        .map(str::to_owned)
        .to_vec(),
        rows,
    };
    let mut blocks = vec![Block::Text(transform), Block::Table(table)];
    blocks.extend(charts(record).into_iter().map(Block::Chart));
    OperationReport {
        title: "Georeference".to_owned(),
        metadata,
        blocks,
    }
}

/// Name, X, Y, Z per line. The separator is `;` when the line holds one,
/// else tab, else `,`, else runs of spaces; with `;` or tab a `,` in a number
/// is a decimal comma. Blank lines are skipped, and so is a first line whose
/// X is not a number (a header). Extra fields are ignored.
pub fn parse_control_points(text: &str) -> Result<Vec<(String, [f64; 3])>, String> {
    let mut rows = Vec::new();
    let mut first = true;
    for (number, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (fields, decimal_comma): (Vec<&str>, bool) = if line.contains(';') {
            (line.split(';').map(str::trim).collect(), true)
        } else if line.contains('\t') {
            (line.split('\t').map(str::trim).collect(), true)
        } else if line.contains(',') {
            (line.split(',').map(str::trim).collect(), false)
        } else {
            (line.split_whitespace().collect(), false)
        };
        let number_of = |field: &str| {
            let field = if decimal_comma {
                field.replace(',', ".")
            } else {
                field.to_owned()
            };
            field.parse::<f64>().ok()
        };
        let header = first && fields.get(1).is_some_and(|x| number_of(x).is_none());
        first = false;
        if header {
            continue;
        }
        let parsed = match fields.as_slice() {
            [name, x, y, z, ..] if !name.is_empty() => {
                number_of(x).zip(number_of(y)).zip(number_of(z))
            }
            _ => None,
        };
        let Some(((x, y), z)) = parsed else {
            return Err(format!(
                "Not imported: line {} needs a name, X, Y and Z.",
                number + 1
            ));
        };
        rows.push((fields[0].to_owned(), [x, y, z]));
    }
    Ok(rows)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::scene::tests::two_cloud_scene;
    use nebula_core::register::Similarity;

    /// A pick on cloud `index` at the world point `world`.
    pub(crate) fn point(scene: &Scene, index: usize, world: [f64; 3]) -> PointRef {
        let c = &scene.clouds[index];
        let offset = DVec3::from_array(c.metadata.offset);
        PointRef {
            cloud: c.key,
            node_name: "r".to_owned(),
            record_index: 0,
            local_position: c
                .view
                .transform
                .world_to_local(DVec3::from_array(world), offset),
        }
    }

    /// 30° about Z, scale 1, national translation.
    pub(crate) fn national() -> Similarity {
        let half = 15f64.to_radians();
        Similarity {
            rotation: [0.0, 0.0, half.sin(), half.cos()],
            translation: [512_000.0, 4_381_000.0, 40.0],
            scale: 1.0,
        }
    }

    /// Four rows picked on both clouds, surveyed at `national().apply(p)`.
    pub(crate) fn solvable(scene: &Scene) -> GeorefSession {
        let mut session = GeorefSession::new(scene);
        let picks = [
            (0, [0.0, 0.0, 0.0]),
            (0, [1.0, 0.0, 0.2]),
            (1, [0.0, 1.0, 0.5]),
            (1, [2.0, 2.0, 2.0]),
        ];
        for (cloud, world) in picks {
            session.add_point();
            session.points.last_mut().unwrap().surveyed = national().apply(world);
            session.pick(scene, &point(scene, cloud, world)).unwrap();
        }
        session
    }

    #[test]
    fn solve_recovers_a_known_similarity() {
        let scene = two_cloud_scene();
        let solve = solvable(&scene).solve(&scene).unwrap();
        let (got, want) = (solve.transform, national());
        let sign = if got.rotation[3] < 0.0 { -1.0 } else { 1.0 };
        for k in 0..4 {
            assert!(
                (sign * got.rotation[k] - want.rotation[k]).abs() < 1e-9,
                "{got:?}"
            );
        }
        for k in 0..3 {
            assert!(
                (got.translation[k] - want.translation[k]).abs() < 1e-6,
                "{got:?}"
            );
        }
        assert!(solve.rmse < 1e-6, "{}", solve.rmse);
    }

    #[test]
    fn disabled_rows_leave_the_solve() {
        let scene = two_cloud_scene();
        let mut session = solvable(&scene);
        session.points[1].enabled = false;
        let rows: Vec<_> = session.pairs(&scene).iter().map(|(i, _)| *i).collect();
        assert_eq!(rows, [0, 2, 3]);
        assert!(session.solve(&scene).is_ok());
        session.points[2].enabled = false;
        assert_eq!(
            session.solve(&scene).unwrap_err(),
            "Pick at least 3 points."
        );
    }

    #[test]
    fn rows_on_a_closed_cloud_leave_the_solve() {
        let mut scene = two_cloud_scene();
        let session = solvable(&scene);
        let key = scene.clouds[1].key;
        scene.remove_cloud(key);
        let rows: Vec<_> = session.pairs(&scene).iter().map(|(i, _)| *i).collect();
        assert_eq!(rows, [0, 1]);
        let numbers: Vec<_> = marks(&scene, &session.points, None)
            .iter()
            .map(|m| m.number)
            .collect();
        assert_eq!(numbers, [1, 2]);
        assert_eq!(picked_world(&scene, &session.points[2]), None);
    }

    #[test]
    fn apply_moves_every_cloud_in_one_undo_step() {
        let mut scene = two_cloud_scene();
        let session = solvable(&scene);
        let rmse = session.solve(&scene).unwrap().rmse;
        let local = DVec3::new(0.3, -0.2, 0.7);
        let world = |scene: &Scene, i: usize| {
            let c = &scene.clouds[i];
            c.view
                .transform
                .local_to_world(local, DVec3::from_array(c.metadata.offset))
        };
        let before: Vec<_> = (0..2).map(|i| scene.clouds[i].view.transform).collect();
        let old: Vec<_> = (0..2).map(|i| world(&scene, i)).collect();
        let undo_len = scene.history.undo_len();

        assert_eq!(session.apply(&mut scene), Ok(2));
        for i in 0..2 {
            let want = DVec3::from_array(national().apply(old[i].to_array()));
            assert!(world(&scene, i).distance(want) < 1e-6);
            let id = scene.clouds[i].persistent_cloud_id;
            let last = *scene.steps(id).last().unwrap();
            assert_eq!(last.source.label(), "Georeference");
            assert_eq!(last.rms, Some(rmse));
        }
        for p in &session.points {
            let got = DVec3::from_array(picked_world(&scene, p).unwrap());
            assert!(got.distance(DVec3::from_array(p.surveyed)) < 1e-6);
        }
        assert_eq!(scene.history.undo_len(), undo_len + 1);

        assert!(scene.undo());
        for i in 0..2 {
            assert_eq!(scene.clouds[i].view.transform, before[i]);
            let id = scene.clouds[i].persistent_cloud_id;
            assert!(scene
                .steps(id)
                .iter()
                .all(|s| s.source != StepSource::Georeference));
        }
    }

    #[test]
    fn apply_stores_the_record() {
        let mut scene = two_cloud_scene();
        let mut session = solvable(&scene);
        session.add_point();
        let before: Vec<_> = session
            .points
            .iter()
            .map(|p| picked_world(&scene, p))
            .collect();
        let solve = session.solve(&scene).unwrap();
        session.apply(&mut scene).unwrap();
        let record = scene.georeference.as_ref().unwrap();
        assert_eq!(record.points, session.points);
        assert_eq!(record.options, session.options);
        assert_eq!(record.transform, solve.transform);
        assert_eq!(record.rms, solve.rmse);
        assert_eq!(record.residuals.len(), 5);
        for (residual, want) in record.residuals.iter().zip(before) {
            assert_eq!(residual.as_ref().map(|r| r.picked), want);
        }
        assert_eq!(record.residuals[4], None);
    }

    #[test]
    fn reopening_resolves_the_rest() {
        let mut scene = two_cloud_scene();
        scene.crs = Some(25829);
        let session = solvable(&scene);
        session.apply(&mut scene).unwrap();
        let again = GeorefSession::new(&scene);
        assert_eq!(again.points, session.points);
        assert_eq!(again.epsg, "25829");
        let solve = again.solve(&scene).unwrap();
        assert!(solve.rmse < 1e-6, "{}", solve.rmse);
        let t = solve.transform;
        assert!(t.rotation[3].abs() > 1.0 - 1e-9, "{t:?}");
        // At national coordinates a 1e-11 rotation trades off translation,
        // so judge the transform by what it does to the surveyed points.
        for p in &again.points {
            let moved = DVec3::from_array(t.apply(p.surveyed));
            assert!(
                moved.distance(DVec3::from_array(p.surveyed)) < 1e-6,
                "{t:?}"
            );
        }

        assert!(scene.undo());
        assert!(scene.georeference.is_some());
        let solve = GeorefSession::new(&scene).solve(&scene).unwrap();
        for (got, want) in solve
            .transform
            .translation
            .iter()
            .zip(national().translation)
        {
            assert!((got - want).abs() < 1e-6);
        }
    }

    /// The Task 4 record: four solved rows and a fifth left unpicked.
    pub(crate) fn applied_record() -> GeorefRecord {
        let mut scene = two_cloud_scene();
        let mut session = solvable(&scene);
        session.add_point();
        session.apply(&mut scene).unwrap();
        scene.georeference.unwrap()
    }

    #[test]
    fn report_lists_points_and_chart() {
        let record = applied_record();
        let report = report(&record, Some(25829));
        let row = |key: &str| report.metadata.iter().find(|(k, _)| k == key);
        assert_eq!(
            row("CRS"),
            Some(&("CRS".to_owned(), "EPSG:25829".to_owned()))
        );
        assert_eq!(row("RMS").unwrap().1, format!("{} mm", mm(record.rms)));
        let tables: Vec<_> = report
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Table(t) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(tables[0].name, "control_points");
        assert_eq!(tables[0].rows.len(), 5);
        assert_eq!(tables[0].columns.len(), 9);
        let charts: Vec<_> = report
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Chart(c) => Some(c),
                _ => None,
            })
            .collect();
        assert_eq!(charts.len(), 1);
        assert_eq!(charts[0].title, "Residual per point");
        assert_eq!(charts[0].series[0].points.len(), 4);
        let dir = tempfile::tempdir().unwrap();
        report.write(dir.path()).unwrap();
        assert!(dir.path().join("report.md").exists());
        assert!(dir.path().join("control_points.csv").exists());
        assert!(super::report(&record, None)
            .metadata
            .iter()
            .all(|(k, _)| k != "CRS"));
    }

    #[test]
    fn csv_import_variants() {
        let want = vec![("CP01".to_owned(), [1.5, 2.0, 3.0])];
        for text in [
            "name,X,Y,Z\nCP01,1.5,2,3\n",
            "CP01;1,5;2;3\r\n\r\n",
            "CP01\t1,5\t2\t3",
            "CP01   1.5  2 3",
        ] {
            assert_eq!(parse_control_points(text), Ok(want.clone()), "{text:?}");
        }
        let european = "Name;E;N;H\r\nCP01;512034,112;4381220,905;41,233\r\n\r\nCP02;1;2;3\r\n";
        assert_eq!(
            parse_control_points(european),
            Ok(vec![
                ("CP01".to_owned(), [512034.112, 4381220.905, 41.233]),
                ("CP02".to_owned(), [1.0, 2.0, 3.0]),
            ])
        );
        let short = "a,b,c,d\nCP01,1,2\n";
        let error = parse_control_points(short).unwrap_err();
        assert!(error.contains("line 2"), "{error}");
        let mut session = GeorefSession::new(&two_cloud_scene());
        assert!(session.import(short).is_err());
        assert!(session.points.is_empty());
    }

    #[test]
    fn picks_fill_the_awaited_then_the_selected_row() {
        let scene = two_cloud_scene();
        let mut session = GeorefSession::new(&scene);
        assert_eq!(
            session.pick(&scene, &point(&scene, 0, [0.0; 3])),
            Err("Add a point first".to_owned())
        );
        for _ in 0..3 {
            session.add_point();
        }
        let names: Vec<_> = session.points.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["CP01", "CP02", "CP03"]);
        assert_eq!(session.awaiting(), Some(0));

        assert_eq!(session.pick(&scene, &point(&scene, 0, [0.0; 3])), Ok(0));
        let first = &scene.clouds[0];
        assert_eq!(
            session.points[0].pick.as_ref().unwrap().cloud,
            first.persistent_cloud_id
        );
        assert_eq!(session.awaiting(), Some(1));

        session.selected = Some(0);
        assert_eq!(session.pick(&scene, &point(&scene, 1, [2.0; 3])), Ok(0));
        let second = &scene.clouds[1];
        assert_eq!(
            session.points[0].pick.as_ref().unwrap().cloud,
            second.persistent_cloud_id
        );
        assert_eq!(session.selected, None);

        for _ in 0..2 {
            session.pick(&scene, &point(&scene, 0, [0.0; 3])).unwrap();
        }
        assert_eq!(
            session.pick(&scene, &point(&scene, 0, [0.0; 3])),
            Err("Select a point to re-pick it".to_owned())
        );
    }

    #[test]
    fn marks_number_and_colour_picked_rows() {
        let scene = two_cloud_scene();
        let mut session = GeorefSession::new(&scene);
        for _ in 0..3 {
            session.add_point();
        }
        let (a, b) = ([0.5, -0.5, 0.25], [2.0, 1.5, 2.5]);
        session.pick(&scene, &point(&scene, 0, a)).unwrap();
        session.selected = Some(2);
        session.pick(&scene, &point(&scene, 1, b)).unwrap();
        session.points[2].enabled = false;
        session.selected = Some(0);

        let marks = marks(&scene, &session.points, session.selected);
        let got: Vec<_> = marks.iter().map(|m| (m.number, m.colour)).collect();
        assert_eq!(got, [(1, SKY), (3, MUTED)]);
        assert!(marks.iter().all(|m| m.label.is_none()));
        for (row, want) in [(0, a), (2, b)] {
            let world = picked_world(&scene, &session.points[row]).unwrap();
            assert!(DVec3::from_array(world).distance(DVec3::from_array(want)) < 1e-9);
        }
        assert_eq!(picked_world(&scene, &session.points[1]), None);
    }
}
