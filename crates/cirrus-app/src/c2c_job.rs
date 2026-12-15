//! The cloud-to-cloud distance job: run, statistics, records, charts, report.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cirrus_core::c2c::{c2c, c2c_loaded, C2cCloud, C2cStats};
use cirrus_core::edits::{Members, TILE_POINTS};
use cirrus_core::field::{field_nodes, FieldHeader, FieldWriter};
use cirrus_core::{CancelToken, Octree};
use serde::{Deserialize, Serialize};

use crate::analysis::{AnalysisRun, Coverage, FieldCloud, FieldRecord, HISTOGRAM_BINS};
use crate::export::local_to_world;
use crate::registration::mm;
use crate::report::{Block, Cell, Chart, Kind, OperationReport, Series, Table};
use crate::scene::CloudState;
use crate::scene_file::TransformDto;

const KIND: &str = "C2C";
/// |d| bins over [0, cutoff] for the median and p95.
const ABS_BINS: usize = 4096;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct C2cParams {
    pub compared: u64,
    pub reference: u64,
    /// Metres.
    pub cutoff: f64,
    /// Metres.
    pub tolerance: f64,
    pub coverage: Coverage,
}

pub struct C2cSide {
    pub id: u64,
    pub name: String,
    pub octree: Arc<Octree>,
    pub transform: TransformDto,
    pub local_to_world: [[f64; 4]; 4],
}

impl C2cSide {
    pub fn of(cloud: &CloudState, octree: Arc<Octree>) -> C2cSide {
        C2cSide {
            id: cloud.persistent_cloud_id,
            name: cloud.name.clone(),
            octree,
            transform: TransformDto::from(&cloud.view.transform),
            local_to_world: local_to_world(&cloud.view.transform, cloud.metadata.offset),
        }
    }

    fn cloud(&self) -> C2cCloud<'_> {
        C2cCloud {
            octree: &self.octree,
            local_to_world: self.local_to_world,
        }
    }

    fn record(&self) -> FieldCloud {
        FieldCloud {
            id: self.id,
            name: self.name.clone(),
            transform: self.transform,
        }
    }
}

pub struct C2cWork {
    pub params: C2cParams,
    pub compared: C2cSide,
    pub reference: C2cSide,
    /// Selection coverage: the compared cloud's pending selection.
    pub keep: Option<Arc<Members>>,
    /// Visible part: (compared, reference) loaded node names.
    pub loaded: Option<(Vec<String>, Vec<String>)>,
    /// Field file to write; None for Visible part.
    pub path: Option<PathBuf>,
}

impl C2cWork {
    /// Points the progress counts to.
    pub fn total(&self) -> u64 {
        if let Some(keep) = &self.keep {
            return keep.point_count();
        }
        match &self.loaded {
            None => self.compared.octree.metadata().points,
            Some((names, _)) => {
                let names: HashSet<&str> = names.iter().map(String::as_str).collect();
                field_nodes(&self.compared.octree)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|(name, _)| names.contains(name.as_str()))
                    .map(|(_, count)| u64::from(count))
                    .sum()
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct C2cSummary {
    pub compared: u64,
    pub with_value: u64,
    pub signed: bool,
    /// Metres; median and p95 are of |d|.
    pub mean: f64,
    pub rms: f64,
    pub median: f64,
    pub p95: f64,
    /// Share of valued points with |d| <= tolerance.
    pub within: f64,
    /// HISTOGRAM_BINS over [-cutoff, cutoff].
    pub bins: Vec<u64>,
    /// read, grid, query, write, total (s).
    pub timings: Vec<(String, f64)>,
}

/// Streams values in: count, sum, sum of squares, within, the 64 bins and
/// 4096 |d| bins over [0, cutoff] for median and p95 (linear in the bin).
pub struct Accumulator {
    cutoff: f64,
    tolerance: f64,
    count: u64,
    sum: f64,
    sum_sq: f64,
    within: u64,
    bins: Vec<u64>,
    abs: Vec<u64>,
}

impl Accumulator {
    pub fn new(cutoff: f64, tolerance: f64) -> Accumulator {
        Accumulator {
            cutoff,
            tolerance,
            count: 0,
            sum: 0.0,
            sum_sq: 0.0,
            within: 0,
            bins: vec![0; HISTOGRAM_BINS],
            abs: vec![0; ABS_BINS],
        }
    }

    pub fn add(&mut self, values: &[f32]) {
        let bin = |x: f64, n: usize| ((x * n as f64) as usize).min(n - 1);
        for &v in values.iter().filter(|v| !v.is_nan()) {
            let d = f64::from(v);
            self.count += 1;
            self.sum += d;
            self.sum_sq += d * d;
            self.within += u64::from(d.abs() <= self.tolerance);
            let signed = ((d + self.cutoff) / (2.0 * self.cutoff)).max(0.0);
            self.bins[bin(signed, HISTOGRAM_BINS)] += 1;
            self.abs[bin(d.abs() / self.cutoff, ABS_BINS)] += 1;
        }
    }

    /// The `k`-th smallest |d| (from 0): its bin, linear in the bin.
    fn nth(&self, k: u64) -> f64 {
        let width = self.cutoff / ABS_BINS as f64;
        let mut before = 0;
        for (i, &n) in self.abs.iter().enumerate() {
            if before + n > k {
                return (i as f64 + (k - before) as f64 / n as f64 + 0.5 / n as f64) * width;
            }
            before += n;
        }
        self.cutoff
    }

    /// Quantile `q` of |d|, interpolating between neighbouring ranks.
    fn quantile(&self, q: f64) -> f64 {
        let r = q * (self.count - 1) as f64;
        let (lo, hi) = (r.floor() as u64, r.ceil() as u64);
        let t = r - lo as f64;
        self.nth(lo) * (1.0 - t) + self.nth(hi) * t
    }

    pub fn finish(self, stats: &C2cStats, timings: Vec<(String, f64)>) -> C2cSummary {
        let mut summary = C2cSummary {
            compared: stats.compared,
            with_value: self.count,
            signed: stats.signed,
            timings,
            ..Default::default()
        };
        if self.count > 0 {
            let n = self.count as f64;
            summary.mean = self.sum / n;
            summary.rms = (self.sum_sq / n).sqrt();
            summary.median = self.quantile(0.5);
            summary.p95 = self.quantile(0.95);
            summary.within = self.within as f64 / n;
        }
        summary.bins = self.bins;
        summary
    }
}

pub struct C2cOutcome {
    pub summary: C2cSummary,
    pub preview: Option<HashMap<String, Arc<[f32]>>>,
}

fn timings(stats: &C2cStats, write: Duration, total: Duration) -> Vec<(String, f64)> {
    [
        ("read", stats.read),
        ("grid", stats.grid),
        ("query", stats.query),
        ("write", write),
        ("total", total),
    ]
    .into_iter()
    .map(|(phase, d)| (phase.to_owned(), d.as_secs_f64()))
    .collect()
}

/// Field file via FieldWriter (finish on success, dropped on error) or the
/// preview in memory. `done` counts points for the progress bar.
pub fn run(
    work: &C2cWork,
    cancel: &CancelToken,
    done: &AtomicU64,
) -> cirrus_core::Result<C2cOutcome> {
    let start = Instant::now();
    let p = &work.params;
    let mut acc = Accumulator::new(p.cutoff, p.tolerance);
    let (compared, reference) = (work.compared.cloud(), work.reference.cloud());
    if let Some((compared_nodes, reference_nodes)) = &work.loaded {
        let (values, stats) = c2c_loaded(
            &compared,
            &reference,
            p.cutoff,
            compared_nodes,
            reference_nodes,
            cancel,
        )?;
        done.store(stats.compared, Ordering::Relaxed);
        let mut preview = HashMap::new();
        for (name, values) in values {
            acc.add(&values);
            preview.insert(name, Arc::from(values));
        }
        let timings = timings(&stats, Duration::ZERO, start.elapsed());
        return Ok(C2cOutcome {
            summary: acc.finish(&stats, timings),
            preview: Some(preview),
        });
    }
    let path = work
        .path
        .as_deref()
        .expect("a field path unless Visible part");
    let header = FieldHeader {
        name: field_name(&work.reference.name),
        unit: "m".to_owned(),
    };
    let mut writer = FieldWriter::create(path, &header, &field_nodes(&work.compared.octree)?)?;
    let mut write_time = Duration::ZERO;
    let stats = c2c(
        &compared,
        &reference,
        p.cutoff,
        TILE_POINTS,
        tile_threads(),
        work.keep.as_deref(),
        cancel,
        &|n| done.store(n, Ordering::Relaxed),
        &mut |node, start, values| {
            acc.add(values);
            let t = Instant::now();
            let result = writer.write(node, start, values);
            write_time += t.elapsed();
            result
        },
    )?;
    let t = Instant::now();
    writer.finish()?;
    write_time += t.elapsed();
    let timings = timings(&stats, write_time, start.elapsed());
    Ok(C2cOutcome {
        summary: acc.finish(&stats, timings),
        preview: None,
    })
}

/// Tiles run at once: as many as half the free RAM holds at about 300 bytes
/// per tile point (compared and reference reads, grid), at most one per core.
fn tile_threads() -> usize {
    let (_, available) = crate::open_jobs::memory_total_and_available();
    let fit = available / 2 / (TILE_POINTS * 300);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (fit as usize).clamp(1, cores)
}

/// First free `<dir>/c2c-<ms>.field`, `c2c-<ms+1>.field`, …
pub fn field_path(dir: &Path, unix_ms: i64) -> PathBuf {
    (unix_ms..)
        .map(|ms| dir.join(format!("c2c-{ms}.field")))
        .find(|path| !path.exists())
        .expect("a free name")
}

fn field_name(reference: &str) -> String {
    format!("C2C to {reference}")
}

fn sign_text(signed: bool, reference: &str) -> String {
    if signed {
        format!("signed by {reference} normals")
    } else {
        format!("unsigned (no normals in {reference})")
    }
}

/// Run and field as Global Constraints; ids 0 (add_run numbers them).
pub fn records(work: &C2cWork, outcome: &C2cOutcome, created: i64) -> (AnalysisRun, FieldRecord) {
    let p = &work.params;
    let s = &outcome.summary;
    let (compared, reference) = (&work.compared.name, &work.reference.name);
    let suffix = match p.coverage {
        Coverage::WholeCloud => String::new(),
        coverage => format!(" · {}", coverage.label()),
    };
    let run = AnalysisRun {
        id: 0,
        created,
        kind: KIND.to_owned(),
        title: format!("C2C · {compared} to {reference}{suffix}"),
        metric: format!("RMS {} mm", mm(s.rms)),
        params: serde_json::to_value(p).expect("params serialise"),
        summary: serde_json::to_value(s).expect("summary serialises"),
    };
    let field = FieldRecord {
        id: 0,
        name: field_name(reference),
        unit: "m".to_owned(),
        run: 0,
        coverage: p.coverage,
        cloud: work.compared.record(),
        reference: Some(work.reference.record()),
        clamp: [-p.cutoff as f32, p.cutoff as f32],
        lod: None,
        path: work
            .path
            .as_ref()
            .map(|path| path.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default(),
        created,
        note: (!s.signed).then(|| sign_text(false, reference)),
    };
    (run, field)
}

/// Params, summary and (compared, reference) names of a C2C run.
fn parts(run: &AnalysisRun) -> Option<(C2cParams, C2cSummary, String, String)> {
    if run.kind != KIND {
        return None;
    }
    let p: C2cParams = serde_json::from_value(run.params.clone()).ok()?;
    let s: C2cSummary = serde_json::from_value(run.summary.clone()).ok()?;
    let mut names = run.title.strip_prefix("C2C · ")?;
    if p.coverage != Coverage::WholeCloud {
        names = names.strip_suffix(&format!(" · {}", p.coverage.label()))?;
    }
    // ponytail: a cloud name holding " to " splits early; store the names
    // in the params if that ever matters.
    let (compared, reference) = names.split_once(" to ")?;
    Some((p, s, compared.to_owned(), reference.to_owned()))
}

/// Lower edge of bin `i` of `[-cutoff, cutoff]`, in mm.
fn bin_edge_mm(cutoff: f64, i: usize) -> f64 {
    (-cutoff + 2.0 * cutoff * i as f64 / HISTOGRAM_BINS as f64) * 1000.0
}

fn chart(p: &C2cParams, s: &C2cSummary) -> Chart {
    let mut points: Vec<[f64; 2]> = s
        .bins
        .iter()
        .enumerate()
        .map(|(i, &n)| [bin_edge_mm(p.cutoff, i), n as f64])
        .collect();
    points.push([p.cutoff * 1000.0, s.bins.last().map_or(0.0, |&n| n as f64)]);
    let name = format!(
        "RMS {} mm · median {} mm · p95 {} mm · mean {:+.1} mm",
        mm(s.rms),
        mm(s.median),
        mm(s.p95),
        s.mean * 1000.0
    );
    let tolerance = p.tolerance * 1000.0;
    Chart {
        title: if s.signed {
            "Signed distance"
        } else {
            "Distance"
        }
        .to_owned(),
        x_label: "Distance (mm)".to_owned(),
        y_label: "Points".to_owned(),
        series: vec![Series {
            name,
            kind: Kind::Step,
            points,
        }],
        markers: Some((
            format!("±{} mm: {:.1} % within", mm(p.tolerance), s.within * 100.0),
            vec![-tolerance, tolerance],
        )),
        band: None,
        y_from_zero: true,
    }
}

/// None unless kind "C2C" with a summary and params that parse.
pub fn charts(run: &AnalysisRun) -> Option<Vec<Chart>> {
    let (p, s, _, _) = parts(run)?;
    Some(vec![chart(&p, &s)])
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
    let (p, s, compared, reference) = parts(run)?;
    let text = |s: &str| Cell::Text(s.to_owned());
    let metadata = [
        ("Compared", compared.clone()),
        ("Reference", reference.clone()),
        ("Applies to", p.coverage.label().to_owned()),
        ("Cutoff", format!("{:.3} m", p.cutoff)),
        ("Tolerance", format!("{} mm", mm(p.tolerance))),
        ("Sign", sign_text(s.signed, &reference)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let statistics = [
        ("compared_points", s.compared as f64),
        ("points_with_value", s.with_value as f64),
        ("mean_m", s.mean),
        ("rms_m", s.rms),
        ("median_abs_m", s.median),
        ("p95_abs_m", s.p95),
        ("within_tolerance_share", s.within),
    ]
    .into_iter()
    .map(|(k, v)| vec![text(k), Cell::Num(v)])
    .collect();
    let timings = s
        .timings
        .iter()
        .map(|(phase, secs)| vec![text(phase), Cell::Num(*secs)])
        .collect();
    let histogram = s
        .bins
        .iter()
        .enumerate()
        .map(|(i, &n)| {
            vec![
                Cell::Num(bin_edge_mm(p.cutoff, i)),
                Cell::Num(bin_edge_mm(p.cutoff, i + 1)),
                Cell::Num(n as f64),
            ]
        })
        .collect();
    Some(OperationReport {
        title: format!("Cloud-to-cloud distance · {compared} to {reference}"),
        metadata,
        blocks: vec![
            Block::Table(table(
                "Statistics",
                "statistics",
                &["statistic", "value"],
                statistics,
            )),
            Block::Table(table("Timings", "timings", &["phase", "seconds"], timings)),
            Block::Table(table(
                "Histogram",
                "histogram",
                &["bin_low_mm", "bin_high_mm", "points"],
                histogram,
            )),
            Block::Chart(chart(&p, &s)),
        ],
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use cirrus_core::field::FieldFile;
    use cirrus_core::Error;
    use glam::DVec3;

    use super::*;
    use crate::test_support::{analysis_run, corner_lattice, lattice_cloud};

    #[test]
    fn accumulator_statistics() {
        let mut acc = Accumulator::new(0.1, 0.0025);
        acc.add(&[-0.002, 0.001, 0.003, f32::NAN, 0.004]);
        let s = acc.finish(&C2cStats::default(), Vec::new());
        assert_eq!(s.with_value, 4);
        assert!((s.mean - 0.0015).abs() < 1e-9, "{}", s.mean);
        // The inputs are f32: sqrt(0.0000075) of the values as widened to f64.
        let sq: f64 = [-0.002_f32, 0.001, 0.003, 0.004]
            .map(|v| f64::from(v).powi(2))
            .iter()
            .sum();
        assert!((s.rms - (sq / 4.0).sqrt()).abs() < 1e-12, "{}", s.rms);
        assert!((s.rms - 0.0000075_f64.sqrt()).abs() < 1e-9);
        assert_eq!(s.within, 0.5);
        assert!((s.median - 0.0025).abs() < 0.1 / 4096.0, "{}", s.median);
        assert_eq!(s.bins.iter().sum::<u64>(), 4);
        assert_eq!(s.bins[31], 1);
    }

    fn work(dir: &Path, coverage: Coverage) -> C2cWork {
        let lattice = corner_lattice();
        let (mut a, octree_a) = lattice_cloud(dir, 1, &lattice);
        let (b, octree_b) = lattice_cloud(dir, 2, &lattice);
        a.view.transform.translation += DVec3::new(0.0, 0.0, 0.01);
        C2cWork {
            params: C2cParams {
                compared: 1,
                reference: 2,
                cutoff: 0.1,
                tolerance: 0.005,
                coverage,
            },
            compared: C2cSide::of(&a, octree_a),
            reference: C2cSide::of(&b, octree_b),
            keep: None,
            loaded: None,
            path: Some(dir.join("out").join("c2c-1.field")),
        }
    }

    fn whole_run(dir: &Path) -> (C2cWork, C2cOutcome) {
        let w = work(dir, Coverage::WholeCloud);
        std::fs::create_dir_all(w.path.as_ref().unwrap().parent().unwrap()).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = run(&w, &cancel, &AtomicU64::new(0)).unwrap();
        (w, outcome)
    }

    fn tmp(path: &Path) -> PathBuf {
        let mut s = path.as_os_str().to_owned();
        s.push(".tmp");
        s.into()
    }

    #[test]
    fn run_writes_the_field_file() {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, outcome) = whole_run(dir.path());
        let path = w.path.clone().unwrap();
        let file = FieldFile::open(&path).unwrap();
        let nodes = field_nodes(&w.compared.octree).unwrap();
        for (name, _) in &nodes {
            for v in file.values(name).unwrap().unwrap() {
                assert!((v - 0.01).abs() < 1e-6, "{name}: {v}");
            }
        }
        assert!((outcome.summary.rms - 0.01).abs() < 1e-6);
        assert!(!outcome.summary.signed);
        assert!(!tmp(&path).exists());

        let names: Vec<String> = nodes.into_iter().map(|(n, _)| n).collect();
        let reference: Vec<String> = field_nodes(&w.reference.octree)
            .unwrap()
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        let visible = dir.path().join("visible.field");
        w.loaded = Some((names.clone(), reference));
        w.path = Some(visible.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = run(&w, &cancel, &AtomicU64::new(0)).unwrap();
        assert!(!visible.exists());
        let preview = outcome.preview.unwrap();
        assert!(names.iter().all(|n| preview.contains_key(n)));

        let again = dir.path().join("again");
        std::fs::create_dir(&again).unwrap();
        let mut w = work(&again, Coverage::WholeCloud);
        let path = again.join("cancelled.field");
        w.path = Some(path.clone());
        let cancel = Arc::new(AtomicBool::new(true));
        let result = run(&w, &cancel, &AtomicU64::new(0));
        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(!path.exists() && !tmp(&path).exists());
    }

    #[test]
    fn records_name_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let (w, outcome) = whole_run(dir.path());
        let (run, field) = records(&w, &outcome, 5);
        assert_eq!(run.title, "C2C · cloud 1 to cloud 2");
        assert_eq!(run.metric, "RMS 10.0 mm");
        assert_eq!(field.name, "C2C to cloud 2");
        assert_eq!(field.clamp, [-0.1, 0.1]);
        assert_eq!(
            field.note.as_deref(),
            Some("unsigned (no normals in cloud 2)")
        );
        assert!(!field.path.contains('\\'));
        let back: C2cParams = serde_json::from_value(run.params.clone()).unwrap();
        assert_eq!(back, w.params);
        let mut w = w;
        w.params.coverage = Coverage::Selection;
        let (run, _) = records(&w, &outcome, 5);
        assert!(run.title.ends_with(" · Selection"));
        assert!(charts(&run).is_some());
    }

    #[test]
    fn charts_and_report() {
        let dir = tempfile::tempdir().unwrap();
        let (w, outcome) = whole_run(dir.path());
        let (run, _) = records(&w, &outcome, 5);
        let charts = charts(&run).unwrap();
        assert_eq!(charts.len(), 1);
        assert_eq!(charts[0].title, "Distance");
        assert_eq!(charts[0].markers.as_ref().unwrap().1, vec![-5.0, 5.0]);
        assert!(charts[0].series[0].name.starts_with("RMS 10.0 mm"));
        let files: Vec<String> = report(&run)
            .unwrap()
            .files()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        for name in ["statistics.csv", "timings.csv", "histogram.csv"] {
            assert!(files.iter().any(|f| f == name), "{files:?}");
        }
        assert!(super::charts(&analysis_run(1, 0)).is_none());
        assert!(report(&analysis_run(1, 0)).is_none());
    }
}
