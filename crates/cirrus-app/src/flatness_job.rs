//! The flatness job: run, records, charts, report.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use cirrus_core::c2c::C2cCloud;
use cirrus_core::edits::Members;
use cirrus_core::field::{field_nodes, FieldHeader, FieldWriter};
use cirrus_core::plane::{flatness, Flatness};
use cirrus_core::CancelToken;
use serde::{Deserialize, Serialize};

use crate::analysis::{AnalysisRun, Coverage, FieldRecord};
use crate::c2c_job::C2cSide;
use crate::registration::mm;
use crate::report::{Block, Cell, Chart, Kind, OperationReport, Series, Table};

pub const KIND: &str = "Flatness";
const FIELD: &str = "Distance to plane";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlatParams {
    pub cloud: u64,
    /// Metres.
    pub straightedge: f64,
    pub eye: [f64; 3],
}

pub struct FlatWork {
    pub params: FlatParams,
    pub cloud: C2cSide,
    pub keep: Arc<Members>,
    pub path: PathBuf,
    pub georeferenced: bool,
}

impl FlatWork {
    /// Progress counts both passes.
    pub fn total(&self) -> u64 {
        2 * self.keep.point_count()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FlatSummary {
    pub flatness: Flatness,
    pub georeferenced: bool,
    /// sums, residuals, straightedge, write, total (s).
    pub timings: Vec<(String, f64)>,
}

/// Field file with the selected nodes only in its table; dropped on error.
pub fn run(
    work: &FlatWork,
    cancel: &CancelToken,
    done: &AtomicU64,
) -> cirrus_core::Result<FlatSummary> {
    let start = std::time::Instant::now();
    let selected: HashSet<&str> = work.keep.nodes().collect();
    let table: Vec<_> = field_nodes(&work.cloud.octree)?
        .into_iter()
        .filter(|(name, _)| selected.contains(name.as_str()))
        .collect();
    let header = FieldHeader {
        name: FIELD.to_owned(),
        unit: "m".to_owned(),
    };
    let mut writer = FieldWriter::create(&work.path, &header, &table)?;
    let cloud = C2cCloud {
        octree: &work.cloud.octree,
        local_to_world: work.cloud.local_to_world,
    };
    let result = flatness(
        &cloud,
        &work.keep,
        work.params.eye,
        work.params.straightedge,
        cancel,
        &|n| done.store(n, Ordering::Relaxed),
        &mut |node, start, values| writer.write(node, start, values),
    )?;
    let t = std::time::Instant::now();
    writer.finish()?;
    let [sums, residuals, edge] = result.seconds;
    let timings = [
        ("sums", sums),
        ("residuals", residuals),
        ("straightedge", edge),
        ("write", t.elapsed().as_secs_f64()),
        ("total", start.elapsed().as_secs_f64()),
    ]
    .into_iter()
    .map(|(phase, s)| (phase.to_owned(), s))
    .collect();
    Ok(FlatSummary {
        flatness: result,
        georeferenced: work.georeferenced,
        timings,
    })
}

/// First free `<dir>/flat-<ms>.field`.
pub fn field_path(dir: &Path, unix_ms: i64) -> PathBuf {
    (unix_ms..)
        .map(|ms| dir.join(format!("flat-{ms}.field")))
        .find(|path| !path.exists())
        .expect("a free name")
}

fn kind_text(wall: bool) -> &'static str {
    if wall {
        "Wall"
    } else {
        "Floor"
    }
}

fn side_text(wall: bool) -> &'static str {
    if wall {
        "+ towards the camera"
    } else {
        "+ up"
    }
}

/// Run and field as Global Constraints; ids 0 (add_run numbers them).
pub fn records(work: &FlatWork, summary: &FlatSummary, created: i64) -> (AnalysisRun, FieldRecord) {
    let f = &summary.flatness;
    let run = AnalysisRun {
        id: 0,
        created,
        kind: KIND.to_owned(),
        title: format!("Flatness · {} · {}", work.cloud.name, kind_text(f.wall)),
        metric: format!("RMS {} mm · tilt {:.2}°", mm(f.rms), f.tilt.to_degrees()),
        params: serde_json::to_value(&work.params).expect("params serialise"),
        summary: serde_json::to_value(summary).expect("summary serialises"),
    };
    let field = FieldRecord {
        id: 0,
        name: FIELD.to_owned(),
        unit: "m".to_owned(),
        run: 0,
        coverage: Coverage::Selection,
        cloud: work.cloud.record(),
        reference: None,
        clamp: [-f.range as f32, f.range as f32],
        lod: None,
        path: work.path.to_string_lossy().replace('\\', "/"),
        created,
        note: Some(side_text(f.wall).to_owned()),
    };
    (run, field)
}

/// "32° from +Y" or, georeferenced, "N 32° E".
pub fn azimuth_text(direction: [f64; 2], georeferenced: bool) -> String {
    let bearing = direction[0].atan2(direction[1]).to_degrees();
    if !georeferenced {
        return format!(
            "{}° from +Y",
            bearing.rem_euclid(360.0).round() as u32 % 360
        );
    }
    let from_north = bearing.abs().round();
    let (ns, angle) = if direction[1] >= 0.0 {
        ("N", from_north)
    } else {
        ("S", 180.0 - from_north)
    };
    format!("{ns} {angle}° {}", if bearing >= 0.0 { "E" } else { "W" })
}

fn signed_mm(metres: f64) -> String {
    format!("{:+.1}", metres * 1000.0).replace('-', "−")
}

fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Inspector and report lines: kind/tilt, offset/fall with direction,
/// flatness, low/high, straightedge.
pub fn lines(summary: &FlatSummary) -> Vec<String> {
    let f = &summary.flatness;
    let (kind, tilt, noun, verb) = if f.wall {
        ("Wall", "vertical", "Lean", "leans")
    } else {
        ("Floor", "level", "Fall", "falls")
    };
    let mut shift = format!("{noun} {:.0} mm over {:.2} m", f.offset * 1000.0, f.span);
    if let Some(d) = f.direction {
        shift += &format!(" · {verb} {}", azimuth_text(d, summary.georeferenced));
    }
    vec![
        format!("{kind} · tilt {:.2}° from {tilt}", f.tilt.to_degrees()),
        shift,
        format!(
            "RMS {} mm · p95 {} mm · max {} mm",
            mm(f.rms),
            mm(f.p95),
            mm(f.max_abs)
        ),
        format!("Low {} mm · high {} mm", signed_mm(f.min), signed_mm(f.max)),
        format!(
            "Worst gap {} mm · {} windows",
            mm(f.gap),
            grouped(f.windows)
        ),
    ]
}

/// Params, summary and cloud name of a Flatness run.
fn parts(run: &AnalysisRun) -> Option<(FlatSummary, String)> {
    if run.kind != KIND {
        return None;
    }
    serde_json::from_value::<FlatParams>(run.params.clone()).ok()?;
    let s: FlatSummary = serde_json::from_value(run.summary.clone()).ok()?;
    let name = run.title.strip_prefix("Flatness · ")?;
    let (name, _) = name.rsplit_once(" · ")?;
    Some((s, name.to_owned()))
}

fn charts_of(s: &FlatSummary) -> Vec<Chart> {
    let f = &s.flatness;
    let edge = |i: usize| (-f.range + 2.0 * f.range * i as f64 / f.bins.len() as f64) * 1000.0;
    let mut points: Vec<[f64; 2]> = f
        .bins
        .iter()
        .enumerate()
        .map(|(i, &n)| [edge(i), n as f64])
        .collect();
    points.push([f.range * 1000.0, f.bins.last().map_or(0.0, |&n| n as f64)]);
    let residuals = Chart {
        title: "Residuals".to_owned(),
        x_label: "Residual (mm)".to_owned(),
        y_label: "Points".to_owned(),
        series: vec![Series {
            name: format!(
                "RMS {} mm · p95 {} mm · max {} mm",
                mm(f.rms),
                mm(f.p95),
                mm(f.max_abs)
            ),
            kind: Kind::Step,
            points,
        }],
        markers: None,
        band: None,
        y_from_zero: true,
    };
    let profile = Chart {
        title: "Profile".to_owned(),
        x_label: if f.wall { "Height (m)" } else { "Along (m)" }.to_owned(),
        y_label: "Mean residual (mm)".to_owned(),
        series: vec![Series {
            name: "Mean residual".to_owned(),
            kind: Kind::Line,
            points: f.profile.iter().map(|p| [p[0], p[1] * 1000.0]).collect(),
        }],
        markers: None,
        band: None,
        y_from_zero: false,
    };
    vec![residuals, profile]
}

/// None unless kind "Flatness" with a summary that parses.
pub fn charts(run: &AnalysisRun) -> Option<Vec<Chart>> {
    Some(charts_of(&parts(run)?.0))
}

fn table(title: &str, name: &str, columns: &[&str], rows: Vec<Vec<Cell>>) -> Table {
    Table {
        title: title.to_owned(),
        name: name.to_owned(),
        columns: columns.iter().map(|c| (*c).to_owned()).collect(),
        rows,
    }
}

pub fn report(run: &AnalysisRun) -> Option<OperationReport> {
    let (s, cloud) = parts(run)?;
    let f = &s.flatness;
    let text = |s: &str| Cell::Text(s.to_owned());
    let metadata = [
        ("Cloud", cloud.clone()),
        ("Points", f.points.to_string()),
        ("Kind", kind_text(f.wall).to_owned()),
        ("Side", side_text(f.wall).to_owned()),
        ("Straightedge", format!("{:.1} m", f.straightedge)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let mut fit: Vec<(&str, f64)> = vec![
        ("tilt_deg", f.tilt.to_degrees()),
        ("span_m", f.span),
        ("offset_m", f.offset),
    ];
    if let Some(d) = f.direction {
        fit.push((
            "direction_deg",
            d[0].atan2(d[1]).to_degrees().rem_euclid(360.0),
        ));
    }
    fit.extend([
        ("rms_m", f.rms),
        ("p95_m", f.p95),
        ("max_abs_m", f.max_abs),
        ("min_m", f.min),
        ("max_m", f.max),
        ("worst_gap_m", f.gap),
        ("windows", f.windows as f64),
    ]);
    let fit = fit
        .into_iter()
        .map(|(k, v)| vec![text(k), Cell::Num(v)])
        .collect();
    let timings = s
        .timings
        .iter()
        .map(|(phase, secs)| vec![text(phase), Cell::Num(*secs)])
        .collect();
    let width = 2.0 * f.range / f.bins.len() as f64;
    let histogram = f
        .bins
        .iter()
        .enumerate()
        .map(|(i, &n)| {
            let low = (-f.range + width * i as f64) * 1000.0;
            vec![
                Cell::Num(low),
                Cell::Num(low + width * 1000.0),
                Cell::Num(n as f64),
            ]
        })
        .collect();
    let profile = f
        .profile
        .iter()
        .map(|p| vec![Cell::Num(p[0]), Cell::Num(p[1] * 1000.0)])
        .collect();
    let [residuals, profile_chart]: [Chart; 2] = charts_of(&s).try_into().ok()?;
    Some(OperationReport {
        title: format!("Flatness and verticality · {cloud}"),
        metadata,
        blocks: vec![
            Block::Table(table("Fit", "fit", &["statistic", "value"], fit)),
            Block::Table(table("Timings", "timings", &["phase", "seconds"], timings)),
            Block::Table(table(
                "Histogram",
                "histogram",
                &["bin_low_mm", "bin_high_mm", "points"],
                histogram,
            )),
            Block::Table(table(
                "Profile",
                "profile",
                &["position_m", "mean_residual_mm"],
                profile,
            )),
            Block::Chart(residuals),
            Block::Chart(profile_chart),
        ],
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use cirrus_core::Error;

    use super::*;
    use crate::test_support::{analysis_run, lattice_cloud};

    #[test]
    fn azimuth_text_reads_bearings() {
        let r = std::f64::consts::FRAC_1_SQRT_2;
        for (d, geo, want) in [
            ([0.0, 1.0], false, "0° from +Y"),
            ([r, r], false, "45° from +Y"),
            ([-1.0, 0.0], false, "270° from +Y"),
            ([r, r], true, "N 45° E"),
            ([r, -r], true, "S 45° E"),
            ([-r, -r], true, "S 45° W"),
            ([-r, r], true, "N 45° W"),
        ] {
            assert_eq!(azimuth_text(d, geo), want, "{d:?} {geo}");
        }
    }

    fn work(dir: &Path) -> FlatWork {
        let mut lattice = Vec::new();
        for i in 0..40 {
            for j in 0..40 {
                let (x, y) = (i as f64 * 0.05, j as f64 * 0.05);
                lattice.push([x, y, 0.01 * x]);
            }
        }
        let (cloud, octree) = lattice_cloud(dir, 1, &lattice);
        let n = field_nodes(&octree)
            .unwrap()
            .into_iter()
            .find(|(name, _)| name == "r")
            .unwrap()
            .1;
        let mut keep = Members::default();
        keep.insert("r", n, (0..n).collect());
        FlatWork {
            params: FlatParams {
                cloud: 1,
                straightedge: 2.0,
                eye: [0.0, 0.0, 10.0],
            },
            cloud: C2cSide::of(&cloud, octree),
            keep: Arc::new(keep),
            path: dir.join("flat-1.field"),
            georeferenced: false,
        }
    }

    fn tmp(path: &Path) -> PathBuf {
        let mut s = path.as_os_str().to_owned();
        s.push(".tmp");
        s.into()
    }

    fn done(dir: &Path) -> (FlatWork, FlatSummary) {
        let w = work(dir);
        let cancel = Arc::new(AtomicBool::new(false));
        let s = run(&w, &cancel, &AtomicU64::new(0)).unwrap();
        (w, s)
    }

    #[test]
    fn run_writes_selected_nodes_only() {
        let dir = tempfile::tempdir().unwrap();
        let (w, s) = done(dir.path());
        let n = w.keep.point_count();
        assert_eq!(s.flatness.points, n);
        let file = cirrus_core::field::FieldFile::open(&w.path).unwrap();
        assert_eq!(file.values("r").unwrap().unwrap().len() as u64, n);
        for (name, _) in field_nodes(&w.cloud.octree).unwrap() {
            if name != "r" {
                assert!(file.values(&name).unwrap().is_none(), "{name}");
            }
        }
        assert!(!tmp(&w.path).exists());

        let again = tempfile::tempdir().unwrap();
        let w = work(again.path());
        let cancel = Arc::new(AtomicBool::new(true));
        let result = run(&w, &cancel, &AtomicU64::new(0));
        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(!w.path.exists() && !tmp(&w.path).exists());
    }

    #[test]
    fn records_name_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let (w, s) = done(dir.path());
        let (run, field) = records(&w, &s, 5);
        assert_eq!(run.kind, "Flatness");
        assert_eq!(run.title, "Flatness · cloud 1 · Floor");
        assert_eq!(run.metric, "RMS 0.0 mm · tilt 0.57°");
        assert_eq!(field.name, "Distance to plane");
        assert_eq!(field.unit, "m");
        assert_eq!(field.clamp, [-0.001, 0.001]);
        assert_eq!(field.note.as_deref(), Some("+ up"));
        assert_eq!(field.coverage, Coverage::Selection);
        assert!(field.reference.is_none());
        assert!(!field.path.contains('\\'));
        let back: FlatParams = serde_json::from_value(run.params).unwrap();
        assert_eq!(back, w.params);
    }

    #[test]
    fn charts_and_report() {
        let dir = tempfile::tempdir().unwrap();
        let (w, s) = done(dir.path());
        let (run, _) = records(&w, &s, 5);
        let charts = charts(&run).unwrap();
        let titles: Vec<&str> = charts.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Residuals", "Profile"]);
        assert_eq!(charts[1].x_label, "Along (m)");
        let files: Vec<String> = report(&run)
            .unwrap()
            .files()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        for name in ["fit.csv", "timings.csv", "histogram.csv", "profile.csv"] {
            assert!(files.iter().any(|f| f == name), "{files:?}");
        }
        let mut other = run.clone();
        other.kind = "C2C".to_owned();
        assert!(super::charts(&other).is_none() && report(&other).is_none());
        assert!(super::charts(&analysis_run(1, 0)).is_none());
    }
}
