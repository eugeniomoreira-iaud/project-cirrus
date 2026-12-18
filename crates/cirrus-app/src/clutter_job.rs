//! The clutter job: run the finder over a Planes run's planes, write the
//! `Object` field, record the run, report.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use cirrus_core::clutter::{find_clutter, ClutterObject, ClutterParams, StructurePlane};
use cirrus_core::edits::{ClassIndex, CloudClip};
use cirrus_core::field::{field_nodes, FieldHeader, FieldWriter};
use cirrus_core::{CancelToken, Error, NodeData};
use serde::{Deserialize, Serialize};

use crate::analysis::{AnalysisRun, Coverage, FieldRecord};
use crate::c2c_job::C2cSide;
use crate::edits::{eligible_mask, EditStack};
use crate::planes_job;
use crate::report::{Block, Cell, OperationReport};
use crate::scene::CloudState;

pub const KIND: &str = "Clutter";
const TITLE: &str = "Clutter · ";
const FIELD_NAME: &str = "Object";

/// A tilt under this (degrees) is a level plane: the floor is the lowest.
const LEVEL: f64 = 10.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClutterRequest {
    /// Persistent id.
    pub cloud: u64,
    /// Ticked planes, as 0-based indices into the Planes run.
    pub planes: Vec<usize>,
    pub params: ClutterParams,
    /// The Planes run's id.
    pub run: u64,
    /// The cloud's, at run time.
    pub local_to_world: [[f64; 4]; 4],
}

pub struct ClutterWork {
    pub request: ClutterRequest,
    pub cloud: C2cSide,
    /// The ticked planes, from `structure`.
    pub planes: Vec<StructurePlane>,
    pub stack: EditStack,
    pub visible: HashSet<ClassIndex>,
    /// The cloud's active clip box.
    pub clip: Option<CloudClip>,
    /// The `Object` field file.
    pub path: PathBuf,
}

impl ClutterWork {
    /// For `run`'s `done`: points read of this many.
    pub fn total(&self) -> u64 {
        self.cloud.octree.metadata().points
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectRow {
    pub points: u64,
    /// World box.
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// m: top of the box over the lowest level plane used, else the box's own height.
    pub height: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClutterSummary {
    /// Largest first, as the field numbers them.
    pub objects: Vec<ObjectRow>,
    pub structure: u64,
    pub candidates: u64,
    pub noise: u64,
    pub seconds: f64,
}

/// What a finished run hands back: the objects' members for Assign, and
/// the part that is stored.
pub struct ClutterOutcome {
    pub objects: Vec<ClutterObject>,
    pub summary: ClutterSummary,
}

/// The planes `ticked` (0-based) of a Planes run, in the world frame.
pub fn structure(run: &AnalysisRun, ticked: &[usize]) -> Option<Vec<StructurePlane>> {
    let summary = planes_job::summary(run)?;
    ticked
        .iter()
        .map(|&i| summary.planes.get(i).map(StructurePlane::from))
        .collect()
}

/// Whether the cloud still sits where it did at the Planes run.
pub fn planes_current(run: &AnalysisRun, cloud: &CloudState) -> bool {
    let Some((params, _, _)) = planes_job::parts(run) else {
        return false;
    };
    let now = crate::export::local_to_world(&cloud.view.transform, cloud.metadata.offset);
    params
        .local_to_world
        .iter()
        .flatten()
        .zip(now.iter().flatten())
        .all(|(a, b)| (a - b).abs() <= 1e-9)
}

/// The `Object` field: the object's 1-based number on its points, NaN
/// elsewhere. No file is left behind on cancel or error.
fn write_field(
    work: &ClutterWork,
    objects: &[ClutterObject],
    cancel: &CancelToken,
) -> cirrus_core::Result<()> {
    let octree = &work.cloud.octree;
    let header = FieldHeader {
        name: FIELD_NAME.to_owned(),
        unit: String::new(),
    };
    let mut writer = FieldWriter::create(&work.path, &header, octree)?;
    for (node, count) in field_nodes(octree)? {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let mut values: Option<Vec<f32>> = None;
        for (number, object) in objects.iter().enumerate() {
            if let Some(members) = object.members.get(&node) {
                let values = values.get_or_insert_with(|| vec![f32::NAN; count as usize]);
                for index in members.iter() {
                    values[index as usize] = (number + 1) as f32;
                }
            }
        }
        if let Some(values) = values {
            writer.write(&node, 0, &values)?;
        }
    }
    writer.finish()
}

/// `done` holds points read, of `work.total()`.
pub fn run(
    work: &ClutterWork,
    cancel: &CancelToken,
    done: &AtomicU64,
) -> cirrus_core::Result<ClutterOutcome> {
    if work.planes.is_empty() {
        return Err(Error::Invalid("Tick at least one plane".to_owned()));
    }
    let start = Instant::now();
    let p = &work.request;
    let keep = |node: &str, data: &NodeData| {
        eligible_mask(&work.stack, p.cloud, &work.visible, work.clip, node, data)
    };
    let result = find_clutter(
        &work.cloud.octree,
        &work.cloud.local_to_world,
        &work.planes,
        &keep,
        &p.params,
        cancel,
        &|seen, _| {
            done.fetch_max(seen, Ordering::Relaxed);
        },
    )?;
    write_field(work, &result.objects, cancel)?;
    // shortcut: the lowest level plane used is taken for the floor; unticking
    // the floor makes the lowest ceiling or table the datum. Upgrade to the
    // Segment-planes label if heights read wrong.
    let floor = work
        .planes
        .iter()
        .filter(|s| s.plane.normal[2].abs().min(1.0).acos().to_degrees() < LEVEL)
        .map(|s| s.plane.centre[2])
        .min_by(f64::total_cmp);
    let objects = result
        .objects
        .iter()
        .map(|o| ObjectRow {
            points: o.points,
            min: o.min,
            max: o.max,
            height: o.max[2] - floor.unwrap_or(o.min[2]),
        })
        .collect();
    let summary = ClutterSummary {
        objects,
        structure: result.structure,
        candidates: result.candidates,
        noise: result.noise,
        seconds: start.elapsed().as_secs_f64(),
    };
    Ok(ClutterOutcome {
        objects: result.objects,
        summary,
    })
}

/// The run and its `Object` field (already written by `run`); ids 0
/// (add_run numbers them).
pub fn records(
    work: &ClutterWork,
    summary: &ClutterSummary,
    created: i64,
) -> (AnalysisRun, FieldRecord) {
    let count = summary.objects.len();
    let run = AnalysisRun {
        id: 0,
        created,
        kind: KIND.to_owned(),
        title: format!("{TITLE}{}", work.cloud.name),
        metric: format!("{count} object{}", if count == 1 { "" } else { "s" }),
        params: serde_json::to_value(&work.request).expect("params serialise"),
        summary: serde_json::to_value(summary).expect("summary serialises"),
    };
    let field = FieldRecord {
        id: 0,
        name: FIELD_NAME.to_owned(),
        unit: String::new(),
        run: 0,
        coverage: if work.clip.is_some() {
            Coverage::ClipBox
        } else {
            Coverage::WholeCloud
        },
        cloud: work.cloud.record(),
        reference: None,
        // The handles need low < high.
        clamp: [1.0, count.max(2) as f32],
        lod: None,
        path: work.path.to_string_lossy().replace('\\', "/"),
        created,
        shared: Vec::new(),
        note: None,
    };
    (run, field)
}

/// None unless kind "Clutter" with params and summary that parse.
pub fn report(run: &AnalysisRun) -> Option<OperationReport> {
    if run.kind != KIND {
        return None;
    }
    let p: ClutterRequest = serde_json::from_value(run.params.clone()).ok()?;
    let s: ClutterSummary = serde_json::from_value(run.summary.clone()).ok()?;
    let cloud = run.title.strip_prefix(TITLE)?;
    let planes: Vec<String> = p.planes.iter().map(|i| (i + 1).to_string()).collect();
    let metadata = [
        ("Cloud", cloud.to_owned()),
        ("Planes run", format!("#{}", p.run)),
        ("Planes used", planes.join(", ")),
        ("Tolerance", format!("{:.3} m", p.params.tolerance)),
        ("Plane margin", format!("{:.3} m", p.params.margin)),
        (
            "Cluster distance",
            format!("{:.3} m", p.params.cluster_distance),
        ),
        ("Min points", p.params.min_points.to_string()),
        ("Structure points", s.structure.to_string()),
        ("Candidate points", s.candidates.to_string()),
        ("Noise points", s.noise.to_string()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let plane_rows = p
        .planes
        .iter()
        .map(|&i| vec![Cell::Num((i + 1) as f64)])
        .collect();
    let object_rows = s
        .objects
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let mut row = vec![Cell::Num((i + 1) as f64), Cell::Num(o.points as f64)];
            row.extend(o.min.iter().chain(&o.max).map(|&v| Cell::Num(v)));
            row.push(Cell::Num(o.height));
            row
        })
        .collect();
    let timings = vec![vec![Cell::Text("total".to_owned()), Cell::Num(s.seconds)]];
    Some(OperationReport {
        title: format!("Find clutter · {cloud}"),
        metadata,
        blocks: vec![
            Block::Table(planes_job::table(
                "Planes used",
                "planes",
                &["plane"],
                plane_rows,
            )),
            Block::Table(planes_job::table(
                "Objects",
                "objects",
                &[
                    "object", "points", "min_x", "min_y", "min_z", "max_x", "max_y", "max_z",
                    "height_m",
                ],
                object_rows,
            )),
            Block::Table(planes_job::table(
                "Timings",
                "timings",
                &["phase", "seconds"],
                timings,
            )),
        ],
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    use cirrus_core::field::FieldFile;
    use cirrus_core::plane::Plane;
    use cirrus_core::planes::{DetectedPlane, PlaneParams};
    use glam::DVec3;

    use super::*;
    use crate::planes_job::{PlanesParams, PlanesSummary};
    use crate::test_support::{analysis_run, lattice_cloud};

    /// Points of the box `lo` to `hi` on a 0.05 m lattice.
    fn block(lo: [f64; 3], hi: [f64; 3]) -> Vec<[f64; 3]> {
        let n = |k: usize| ((hi[k] - lo[k]) / 0.05).round() as usize + 1;
        let mut points = Vec::new();
        for i in 0..n(0) {
            for j in 0..n(1) {
                for k in 0..n(2) {
                    let at = |a: usize, s: usize| lo[a] + s as f64 * 0.05;
                    points.push([at(0, i), at(1, j), at(2, k)]);
                }
            }
        }
        points
    }

    /// A 2 m square floor (1681 points), a box of 245 points and one of 75
    /// standing on it, 0.4 m apart.
    fn room() -> Vec<[f64; 3]> {
        let mut points = block([0.0, 0.0, 0.0], [2.0, 2.0, 0.0]);
        points.extend(block([0.8, 0.8, 0.05], [1.1, 1.1, 0.25]));
        points.extend(block([1.5, 0.2, 0.05], [1.7, 0.4, 0.15]));
        points
    }

    fn plane(
        centre: [f64; 3],
        normal: [f64; 3],
        axes: [[f64; 3]; 2],
        half: [f64; 2],
    ) -> DetectedPlane {
        DetectedPlane {
            plane: Plane {
                centre,
                normal,
                axes,
                ..Plane::default()
            },
            hull: Vec::new(),
            box_centre: centre,
            half: [half[0], half[1], 0.0],
            area: 4.0 * half[0] * half[1],
        }
    }

    /// A Planes run with the floor (0) and a wall at x = 2 (1).
    fn planes_run(side: &C2cSide) -> AnalysisRun {
        let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        let params = PlanesParams {
            cloud: 1,
            params: PlaneParams::default(),
            coverage: Coverage::VisiblePart,
            eye: [0.0; 3],
            local_to_world: side.local_to_world,
        };
        let summary = PlanesSummary {
            planes: vec![
                plane([1.0, 1.0, 0.0], z, [x, y], [1.0, 1.0]),
                plane([2.0, 1.0, 1.0], x, [y, z], [1.0, 1.0]),
            ],
            ..Default::default()
        };
        AnalysisRun {
            id: 3,
            created: 0,
            kind: planes_job::KIND.to_owned(),
            title: format!("Planes · {} · Visible part", side.name),
            metric: "2 found".to_owned(),
            params: serde_json::to_value(params).unwrap(),
            summary: serde_json::to_value(summary).unwrap(),
        }
    }

    fn work(dir: &Path) -> (ClutterWork, AnalysisRun) {
        let (cloud, octree) = lattice_cloud(dir, 1, &room());
        let side = C2cSide::of(&cloud, octree);
        let run = planes_run(&side);
        std::fs::create_dir_all(dir.join("fields")).unwrap();
        let request = ClutterRequest {
            cloud: 1,
            planes: vec![0],
            params: ClutterParams {
                cluster_distance: 0.1,
                min_points: 50,
                ..ClutterParams::default()
            },
            run: run.id,
            local_to_world: side.local_to_world,
        };
        let work = ClutterWork {
            planes: structure(&run, &request.planes).unwrap(),
            request,
            cloud: side,
            stack: EditStack::default(),
            visible: (0..256).collect(),
            clip: None,
            path: dir.join("fields").join("clutter-1.field"),
        };
        (work, run)
    }

    fn run_ok(work: &ClutterWork) -> ClutterOutcome {
        let cancel = Arc::new(AtomicBool::new(false));
        run(work, &cancel, &AtomicU64::new(0)).unwrap()
    }

    #[test]
    fn the_job_finds_the_objects_of_a_room() {
        let dir = tempfile::tempdir().unwrap();
        let (w, _) = work(dir.path());
        let done = AtomicU64::new(0);
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = run(&w, &cancel, &done).unwrap();
        let s = &outcome.summary;
        assert_eq!(done.load(Ordering::Relaxed), w.total());
        let points: Vec<u64> = s.objects.iter().map(|o| o.points).collect();
        assert_eq!(points, [245, 75]);
        assert_eq!(outcome.objects.len(), 2);
        assert_eq!((s.structure, s.candidates, s.noise), (1681, 320, 0));
        // 0.25 m above the floor plane at z = 0.
        assert!((s.objects[0].height - 0.25).abs() < 1e-3, "{:?}", s.objects);
        assert!((s.objects[1].height - 0.15).abs() < 1e-3, "{:?}", s.objects);
        let (run, field) = records(&w, s, 7);
        assert_eq!(run.kind, "Clutter");
        assert_eq!(run.title, "Clutter · cloud 1");
        assert_eq!(run.metric, "2 objects");
        let back: ClutterRequest = serde_json::from_value(run.params.clone()).unwrap();
        assert_eq!(back, w.request);
        let back: ClutterSummary = serde_json::from_value(run.summary.clone()).unwrap();
        assert_eq!(&back, s);
        assert_eq!((field.name.as_str(), field.unit.as_str()), ("Object", ""));
        assert_eq!(field.coverage, Coverage::WholeCloud);
        assert_eq!(field.clamp, [1.0, 2.0]);
        assert_eq!(field.path, w.path.to_string_lossy().replace('\\', "/"));
    }

    #[test]
    fn the_object_field_numbers_the_points() {
        let dir = tempfile::tempdir().unwrap();
        let (w, _) = work(dir.path());
        let outcome = run_ok(&w);
        let file = FieldFile::open(&w.path).unwrap();
        assert_eq!(file.header().name, "Object");
        let mut seen = [0u64; 3];
        for (node, count) in field_nodes(&w.cloud.octree).unwrap() {
            let values = file.values(&node).unwrap().unwrap();
            assert_eq!(values.len(), count as usize);
            for (number, object) in outcome.objects.iter().enumerate() {
                let Some(members) = object.members.get(&node) else {
                    continue;
                };
                for index in members.iter() {
                    assert_eq!(values[index as usize], (number + 1) as f32);
                }
            }
            for v in values {
                seen[if v.is_nan() { 0 } else { v as usize }] += 1;
            }
        }
        // Floor points stay NaN; the objects' points carry 1 and 2.
        assert_eq!(seen[0], 1681);
        assert_eq!((seen[1], seen[2]), (245, 75));
    }

    #[test]
    fn a_moved_cloud_is_not_current() {
        let dir = tempfile::tempdir().unwrap();
        let (mut cloud, octree) = lattice_cloud(dir.path(), 1, &room());
        let run = planes_run(&C2cSide::of(&cloud, octree));
        assert!(planes_current(&run, &cloud));
        cloud.view.transform.translation += DVec3::X;
        assert!(!planes_current(&run, &cloud));
        assert!(!planes_current(&analysis_run(1, 0), &cloud));
    }

    #[test]
    fn cancel_leaves_no_field_file() {
        let dir = tempfile::tempdir().unwrap();
        let (w, _) = work(dir.path());
        let cancel = Arc::new(AtomicBool::new(true));
        let result = run(&w, &cancel, &AtomicU64::new(0));
        assert!(matches!(result, Err(Error::Cancelled)));
        let left = std::fs::read_dir(w.path.parent().unwrap()).unwrap();
        assert_eq!(left.count(), 0);
    }

    #[test]
    fn no_ticked_plane_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (mut w, run_record) = work(dir.path());
        assert_eq!(structure(&run_record, &[]).unwrap().len(), 0);
        assert!(structure(&run_record, &[5]).is_none());
        w.planes.clear();
        let cancel = Arc::new(AtomicBool::new(false));
        let result = run(&w, &cancel, &AtomicU64::new(0));
        assert!(matches!(result, Err(Error::Invalid(_))));
        let left = std::fs::read_dir(w.path.parent().unwrap()).unwrap();
        assert_eq!(left.count(), 0);
    }

    #[test]
    fn the_report_lists_planes_and_objects() {
        let dir = tempfile::tempdir().unwrap();
        let (w, _) = work(dir.path());
        let outcome = run_ok(&w);
        let (run, _) = records(&w, &outcome.summary, 7);
        let report = report(&run).unwrap();
        assert_eq!(report.title, "Find clutter · cloud 1");
        let meta = |key: &str| {
            let (_, v) = report.metadata.iter().find(|(k, _)| k == key).unwrap();
            v.clone()
        };
        assert_eq!(meta("Planes used"), "1");
        assert_eq!(meta("Planes run"), "#3");
        assert_eq!(meta("Cluster distance"), "0.100 m");
        assert_eq!(meta("Min points"), "50");
        let files = report.files();
        let file = |name: &str| files.iter().find(|(n, _)| n == name).unwrap().1.clone();
        assert_eq!(file("planes.csv").lines().count(), 2);
        let objects = file("objects.csv");
        let mut lines = objects.lines();
        assert_eq!(
            lines.next().unwrap(),
            "object,points,min_x,min_y,min_z,max_x,max_y,max_z,height_m"
        );
        assert!(lines.next().unwrap().starts_with("1,245,"));
        assert!(lines.next().unwrap().starts_with("2,75,"));
        assert!(lines.next().is_none());
        assert!(files.iter().any(|(n, _)| n == "timings.csv"));
        assert!(super::report(&analysis_run(1, 0)).is_none());
    }
}
