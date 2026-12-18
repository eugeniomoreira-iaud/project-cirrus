//! The geometric features job: eligible points, one field file per feature,
//! run and field records, report.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use nebula_core::c2c::C2cCloud;
use nebula_core::edits::{ClassIndex, CloudClip, Members, TILE_POINTS};
use nebula_core::features::{features, Feature, FeatureStats};
use nebula_core::field::{FieldHeader, FieldWriter};
use nebula_core::{CancelToken, Error};
use serde::{Deserialize, Serialize};

use crate::analysis::{AnalysisRun, Coverage, FieldRecord};
use crate::c2c_job::C2cSide;
use crate::edits::{eligible_mask, EditStack};
use crate::report::{Block, Cell, OperationReport, Table};

pub const KIND: &str = "Features";
const TITLE: &str = "Geometric features · ";

/// Every n-th finite value of a field goes into the sample its clamp is taken from.
const SAMPLE_EVERY: u64 = 16;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeatParams {
    pub cloud: u64,
    /// Scene metres.
    pub radius: f64,
    pub features: Vec<Feature>,
    /// The camera position at Run: orients Signed roughness and Dip direction.
    pub eye: [f64; 3],
}

pub struct FeatWork {
    pub params: FeatParams,
    pub cloud: C2cSide,
    pub stack: EditStack,
    pub visible: HashSet<ClassIndex>,
    /// The cloud's active clip box.
    pub clip: Option<CloudClip>,
    /// One field file per feature, in `params.features` order.
    pub paths: Vec<PathBuf>,
}

impl FeatWork {
    pub fn total(&self) -> u64 {
        self.cloud.octree.metadata().points
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FeatSummary {
    pub stats: FeatureStats,
    /// Default `[low, high]` per feature, in `params.features` order.
    pub clamps: Vec<[f32; 2]>,
    /// eligible, features, write, total (s).
    pub timings: Vec<(String, f64)>,
}

impl FeatSummary {
    pub fn mean_neighbours(&self) -> f64 {
        self.stats.neighbours as f64 / self.stats.points.max(1) as f64
    }
}

/// `<Feature> (r=<radius> m)`, the radius to the millimetre.
pub fn field_name(feature: Feature, radius: f64) -> String {
    format!(
        "{} (r={} m)",
        feature.name(),
        (radius * 1000.0).round() / 1000.0
    )
}

/// Eligible points of the cloud: visible effective class, inside the clip box.
fn eligible(work: &FeatWork, cancel: &CancelToken) -> nebula_core::Result<Members> {
    let octree = &work.cloud.octree;
    let mut keep = Members::default();
    let mut stack = vec![octree.root()];
    while let Some(id) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let n = octree.node(id).num_points;
        if n > 0 {
            let name = octree.node_name(id);
            let data = octree.read_node(id)?;
            let mask = eligible_mask(
                &work.stack,
                work.params.cloud,
                &work.visible,
                work.clip,
                &name,
                &data,
            );
            keep.insert(&name, n, (0..n).filter(|&i| mask[i as usize]).collect());
        }
        stack.extend(octree.try_children(id)?);
    }
    Ok(keep)
}

/// Ratios and angles have fixed ranges; the others take the 2nd to 98th
/// percentile of `sample` (Signed roughness symmetric about 0).
fn clamp(feature: Feature, sample: &mut [f32]) -> [f32; 2] {
    let fixed = match feature {
        Feature::Linearity
        | Feature::Planarity
        | Feature::Sphericity
        | Feature::Anisotropy
        | Feature::Verticality => Some(1.0),
        Feature::Omnivariance | Feature::SurfaceVariation => Some(1.0 / 3.0),
        Feature::Eigenentropy => Some(3f32.ln()),
        Feature::Dip => Some(90.0),
        Feature::DipDirection => Some(360.0),
        _ => None,
    };
    if let Some(high) = fixed {
        return [0.0, high];
    }
    if sample.is_empty() {
        return [0.0, 1.0];
    }
    sample.sort_unstable_by(f32::total_cmp);
    let at = |q: f64| sample[((sample.len() - 1) as f64 * q).round() as usize];
    let [low, high] = if feature == Feature::SignedRoughness {
        let m = at(0.02).abs().max(at(0.98).abs());
        [-m, m]
    } else {
        [at(0.02), at(0.98)]
    };
    // Handles need low < high.
    if low < high {
        [low, high]
    } else {
        [low - 0.5, low + 0.5]
    }
}

/// Field files with every node in their tables (ineligible points NaN);
/// on cancel or error no file is left, finished ones included.
pub fn run(
    work: &FeatWork,
    cancel: &CancelToken,
    done: &AtomicU64,
) -> nebula_core::Result<FeatSummary> {
    let start = Instant::now();
    let keep = eligible(work, cancel)?;
    let t_eligible = start.elapsed().as_secs_f64();
    let p = &work.params;
    let mut writers = p
        .features
        .iter()
        .zip(&work.paths)
        .map(|(&f, path)| {
            let header = FieldHeader {
                name: field_name(f, p.radius),
                unit: f.unit().to_owned(),
            };
            FieldWriter::create(path, &header, &work.cloud.octree)
        })
        .collect::<nebula_core::Result<Vec<_>>>()?;
    let mut samples = vec![(0u64, Vec::new()); p.features.len()];
    let cloud = C2cCloud {
        octree: &work.cloud.octree,
        local_to_world: work.cloud.local_to_world,
    };
    let t = Instant::now();
    let stats = features(
        &cloud,
        &keep,
        p.radius,
        &p.features,
        p.eye,
        TILE_POINTS,
        cancel,
        &|n| done.store(n, Ordering::Relaxed),
        &mut |f, node, start, values| {
            let i = p.features.iter().position(|&g| g == f).expect("wanted");
            let (seen, sample) = &mut samples[i];
            for &v in values.iter().filter(|v| v.is_finite()) {
                if *seen % SAMPLE_EVERY == 0 {
                    sample.push(v);
                }
                *seen += 1;
            }
            writers[i].write(node, start, values)
        },
    )?;
    let t_features = t.elapsed().as_secs_f64();
    let t = Instant::now();
    let mut finished: Vec<&Path> = Vec::new();
    for (writer, path) in writers.into_iter().zip(&work.paths) {
        if let Err(error) = writer.finish() {
            for path in finished {
                let _ = std::fs::remove_file(path);
            }
            return Err(error);
        }
        finished.push(path);
    }
    let clamps = p
        .features
        .iter()
        .zip(&mut samples)
        .map(|(&f, (_, sample))| clamp(f, sample))
        .collect();
    let timings = [
        ("eligible", t_eligible),
        ("features", t_features),
        ("write", t.elapsed().as_secs_f64()),
        ("total", start.elapsed().as_secs_f64()),
    ]
    .into_iter()
    .map(|(phase, s)| (phase.to_owned(), s))
    .collect();
    Ok(FeatSummary {
        stats,
        clamps,
        timings,
    })
}

/// First free `<dir>/feat-<ms>.field`, one per feature.
pub fn field_paths(dir: &Path, unix_ms: i64, count: usize) -> Vec<PathBuf> {
    (0..count)
        .map(|_| crate::c2c_job::field_path(dir, "feat", unix_ms))
        .collect()
}

fn radius_text(radius: f64) -> String {
    format!("{} m", (radius * 1000.0).round() / 1000.0)
}

fn note(feature: Feature) -> Option<String> {
    match feature {
        Feature::SignedRoughness => Some("+ towards the camera at Run".to_owned()),
        Feature::DipDirection => Some("clockwise from +Y".to_owned()),
        _ => None,
    }
}

/// The run and one field per feature; ids 0 (add_run numbers them).
pub fn records(
    work: &FeatWork,
    summary: &FeatSummary,
    created: i64,
) -> (AnalysisRun, Vec<FieldRecord>) {
    let p = &work.params;
    let run = AnalysisRun {
        id: 0,
        created,
        kind: KIND.to_owned(),
        title: format!("{TITLE}{} · r {}", work.cloud.name, radius_text(p.radius)),
        metric: format!(
            "{} fields · {:.0} neighbours",
            p.features.len(),
            summary.mean_neighbours()
        ),
        params: serde_json::to_value(p).expect("params serialise"),
        summary: serde_json::to_value(summary).expect("summary serialises"),
    };
    let coverage = if work.clip.is_some() {
        Coverage::ClipBox
    } else {
        Coverage::WholeCloud
    };
    let fields = p
        .features
        .iter()
        .zip(&work.paths)
        .zip(&summary.clamps)
        .map(|((&f, path), &clamp)| FieldRecord {
            id: 0,
            name: field_name(f, p.radius),
            unit: f.unit().to_owned(),
            run: 0,
            coverage,
            cloud: work.cloud.record(),
            reference: None,
            clamp,
            lod: None,
            path: path.to_string_lossy().replace('\\', "/"),
            created,
            shared: Vec::new(),
            note: note(f),
        })
        .collect();
    (run, fields)
}

fn table(title: &str, name: &str, columns: &[&str], rows: Vec<Vec<Cell>>) -> Table {
    Table {
        title: title.to_owned(),
        name: name.to_owned(),
        columns: columns.iter().map(|c| (*c).to_owned()).collect(),
        rows,
    }
}

/// None unless kind "Features" with params and summary that parse.
pub fn report(run: &AnalysisRun) -> Option<OperationReport> {
    if run.kind != KIND {
        return None;
    }
    let p: FeatParams = serde_json::from_value(run.params.clone()).ok()?;
    let s: FeatSummary = serde_json::from_value(run.summary.clone()).ok()?;
    let (cloud, _) = run.title.strip_prefix(TITLE)?.rsplit_once(" · ")?;
    let text = |s: &str| Cell::Text(s.to_owned());
    let metadata = [
        ("Cloud", cloud.to_owned()),
        ("Points", s.stats.points.to_string()),
        ("Radius", radius_text(p.radius)),
        ("Mean neighbours", format!("{:.1}", s.mean_neighbours())),
        ("Tiles", s.stats.tiles.to_string()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let fields = p
        .features
        .iter()
        .zip(&s.clamps)
        .map(|(f, c)| {
            vec![
                text(f.name()),
                text(f.unit()),
                Cell::Num(f64::from(c[0])),
                Cell::Num(f64::from(c[1])),
            ]
        })
        .collect();
    let timings = s
        .timings
        .iter()
        .map(|(phase, secs)| vec![text(phase), Cell::Num(*secs)])
        .collect();
    Some(OperationReport {
        title: format!("{TITLE}{cloud}"),
        metadata,
        blocks: vec![
            Block::Table(table(
                "Fields",
                "fields",
                &["feature", "unit", "low", "high"],
                fields,
            )),
            Block::Table(table("Timings", "timings", &["phase", "seconds"], timings)),
        ],
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use nebula_core::field::field_nodes;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    use nebula_core::field::FieldFile;

    use super::*;
    use crate::test_support::lattice_cloud;

    /// A 2 m square floor, 5 cm lattice, z = 0.
    pub(crate) fn floor() -> Vec<[f64; 3]> {
        (0..40)
            .flat_map(|i| (0..40).map(move |j| [i as f64 * 0.05, j as f64 * 0.05, 0.0]))
            .collect()
    }

    /// All features on the floor at `radius` with the cloud scaled by `scale`.
    pub(crate) fn work(dir: &Path, radius: f64, scale: f64) -> FeatWork {
        std::fs::create_dir_all(dir).unwrap();
        let (mut cloud, octree) = lattice_cloud(dir, 1, &floor());
        cloud.view.transform.scale = scale;
        let features = Feature::ALL.to_vec();
        FeatWork {
            params: FeatParams {
                cloud: 1,
                radius,
                eye: [0.0, 0.0, 10.0],
                features: features.clone(),
            },
            cloud: C2cSide::of(&cloud, octree),
            stack: EditStack::default(),
            visible: (0..256).collect(),
            clip: None,
            paths: field_paths(&dir.join("fields"), 1, features.len()),
        }
    }

    fn run_ok(work: &FeatWork) -> FeatSummary {
        std::fs::create_dir_all(work.paths[0].parent().unwrap()).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        run(work, &cancel, &AtomicU64::new(0)).unwrap()
    }

    /// All values of a field file, node by node.
    fn values(path: &Path, nodes: &[(String, u32)]) -> Vec<f32> {
        let file = FieldFile::open(path).unwrap();
        nodes
            .iter()
            .flat_map(|(name, _)| file.values(name).unwrap().unwrap_or_default())
            .collect()
    }

    fn mean(values: &[f32]) -> f64 {
        let finite: Vec<f64> = (values.iter())
            .filter(|v| v.is_finite())
            .map(|&v| f64::from(v))
            .collect();
        finite.iter().sum::<f64>() / finite.len() as f64
    }

    #[test]
    fn run_writes_one_field_per_feature() {
        let dir = tempfile::tempdir().unwrap();
        let w = work(dir.path(), 0.12, 1.0);
        let s = run_ok(&w);
        assert_eq!(s.stats.points, 1600);
        assert!(s.mean_neighbours() > 10.0, "{}", s.mean_neighbours());
        assert_eq!(s.clamps.len(), 15);
        let nodes = field_nodes(&w.cloud.octree).unwrap();
        for (f, path) in Feature::ALL.iter().zip(&w.paths) {
            let file = FieldFile::open(path).unwrap();
            assert_eq!(file.header().name, field_name(*f, 0.12));
            assert_eq!(file.header().unit, f.unit());
            assert_eq!(values(path, &nodes).len(), 1600);
        }
        let planarity = values(&w.paths[Feature::Planarity as usize], &nodes);
        assert!(mean(&planarity) > 0.9, "{}", mean(&planarity));
        // No intensity in a PLY lattice.
        let anomaly = values(&w.paths[Feature::IntensityAnomaly as usize], &nodes);
        assert!(anomaly.iter().all(|v| v.is_nan()));
        let (run, fields) = records(&w, &s, 5);
        assert_eq!(run.kind, "Features");
        assert_eq!(run.title, "Geometric features · cloud 1 · r 0.12 m");
        assert_eq!(fields.len(), 15);
        assert_eq!(fields[1].name, "Planarity (r=0.12 m)");
        assert_eq!(fields[1].clamp, [0.0, 1.0]);
        assert!(fields.iter().all(|f| f.clamp[0] < f.clamp[1]));
        assert_eq!(fields[0].coverage, Coverage::WholeCloud);
        let back: FeatParams = serde_json::from_value(run.params.clone()).unwrap();
        assert_eq!(back, w.params);
        let files: Vec<String> = report(&run)
            .unwrap()
            .files()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        for name in ["fields.csv", "timings.csv"] {
            assert!(files.iter().any(|f| f == name), "{files:?}");
        }
        assert!(report(&crate::test_support::analysis_run(1, 0)).is_none());
    }

    #[test]
    fn cancel_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let w = work(dir.path(), 0.12, 1.0);
        std::fs::create_dir_all(w.paths[0].parent().unwrap()).unwrap();
        let cancel = Arc::new(AtomicBool::new(true));
        let result = run(&w, &cancel, &AtomicU64::new(0));
        assert!(matches!(result, Err(Error::Cancelled)));
        let left = std::fs::read_dir(w.paths[0].parent().unwrap()).unwrap();
        assert_eq!(left.count(), 0);
    }

    #[test]
    fn scale_keeps_ratios_and_scales_lengths() {
        let dir = tempfile::tempdir().unwrap();
        let one = work(&dir.path().join("a"), 0.12, 1.0);
        let two = work(&dir.path().join("b"), 0.24, 2.0);
        let (a, b) = (run_ok(&one), run_ok(&two));
        assert_eq!(a.stats.neighbours, b.stats.neighbours);
        let nodes = field_nodes(&one.cloud.octree).unwrap();
        let at = |w: &FeatWork, f: Feature| mean(&values(&w.paths[f as usize], &nodes));
        let close = |x: f64, y: f64| (x - y).abs() <= 1e-4 * y.abs().max(1e-9);
        for f in [Feature::Planarity, Feature::Linearity, Feature::Verticality] {
            assert!(close(at(&one, f), at(&two, f)), "{f:?}");
        }
        assert!(close(
            2.0 * at(&one, Feature::PointSpacing),
            at(&two, Feature::PointSpacing)
        ));
        assert!(close(
            at(&one, Feature::Density) / 8.0,
            at(&two, Feature::Density)
        ));
    }
}
