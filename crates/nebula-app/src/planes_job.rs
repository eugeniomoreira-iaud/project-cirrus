//! The planes job: run, record, rows, report, plane selections and outlines.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use glam::{DMat4, DVec3, DVec4};
use nebula_core::c2c::C2cCloud;
use nebula_core::edits::{ClipFrame, Members, PlaneGeometry};
use nebula_core::field::field_nodes;
use nebula_core::plane::{orient_plane, Vec3};
use nebula_core::planes::{detect_planes, DetectedPlane, PlaneParams, PlaneStats};
use nebula_core::CancelToken;
use serde::{Deserialize, Serialize};

use crate::analysis::{AnalysisRun, Coverage};
use crate::c2c_job::C2cSide;
use crate::flatness_job::{azimuth_text, grouped};
use crate::registration::mm;
use crate::report::{Block, Cell, OperationReport, Table};

pub const KIND: &str = "Planes";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanesParams {
    /// Persistent id.
    pub cloud: u64,
    pub params: PlaneParams,
    pub coverage: Coverage,
    /// Camera origin at command time.
    pub eye: [f64; 3],
    /// The cloud's, at run time.
    pub local_to_world: [[f64; 4]; 4],
}

pub enum Scope {
    /// Selection.
    Members(Arc<Members>),
    /// Clip box: local frames that must all keep a point.
    Clip(Vec<ClipFrame>),
    /// Visible part: the loaded node names.
    Loaded(Vec<String>),
}

pub struct PlanesWork {
    pub params: PlanesParams,
    pub cloud: C2cSide,
    pub scope: Scope,
    pub georeferenced: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanesSummary {
    pub planes: Vec<DetectedPlane>,
    pub stats: PlaneStats,
    pub georeferenced: bool,
}

/// `done` holds progress in per mille.
pub fn run(
    work: &PlanesWork,
    cancel: &CancelToken,
    done: &AtomicU64,
) -> nebula_core::Result<PlanesSummary> {
    let octree = &work.cloud.octree;
    let names: Vec<String> = match &work.scope {
        Scope::Members(m) => m.nodes().map(str::to_owned).collect(),
        Scope::Clip(_) => field_nodes(octree)?.into_iter().map(|(n, _)| n).collect(),
        Scope::Loaded(names) => names.clone(),
    };
    let keep = |node: &str, index: u32, local: Vec3| match &work.scope {
        Scope::Members(m) => m.get(node).is_some_and(|n| n.contains(index)),
        Scope::Clip(frames) => frames.iter().all(|f| f.keeps(local)),
        Scope::Loaded(_) => true,
    };
    let cloud = C2cCloud {
        octree,
        local_to_world: work.cloud.local_to_world,
    };
    let (planes, stats) =
        detect_planes(&cloud, &names, &keep, &work.params.params, cancel, &|f| {
            done.store((f * 1000.0) as u64, Ordering::Relaxed)
        })?;
    Ok(PlanesSummary {
        planes,
        stats,
        georeferenced: work.georeferenced,
    })
}

/// Run as Global Constraints; id 0 (add_run numbers it).
pub fn record(work: &PlanesWork, summary: &PlanesSummary, created: i64) -> AnalysisRun {
    AnalysisRun {
        id: 0,
        created,
        kind: KIND.to_owned(),
        title: format!(
            "Planes · {} · {}",
            work.cloud.name,
            work.params.coverage.label()
        ),
        metric: format!("{} found", summary.planes.len()),
        params: serde_json::to_value(&work.params).expect("params serialise"),
        summary: serde_json::to_value(summary).expect("summary serialises"),
    }
}

/// Params, summary and cloud name of a Planes run.
pub(crate) fn parts(run: &AnalysisRun) -> Option<(PlanesParams, PlanesSummary, String)> {
    if run.kind != KIND {
        return None;
    }
    let p: PlanesParams = serde_json::from_value(run.params.clone()).ok()?;
    let s: PlanesSummary = serde_json::from_value(run.summary.clone()).ok()?;
    let name = run.title.strip_prefix("Planes · ")?;
    let (name, _) = name.rsplit_once(" · ")?;
    Some((p, s, name.to_owned()))
}

/// The summary of a Planes run; `None` for other kinds.
pub fn summary(run: &AnalysisRun) -> Option<PlanesSummary> {
    parts(run).map(|(_, s, _)| s)
}

pub fn plane_count(run: &AnalysisRun) -> usize {
    parts(run).map_or(0, |(_, s, _)| s.planes.len())
}

/// Tilt in degrees (0 level, 90 vertical), oriented normal, and azimuth
/// text unless the tilt is under 1°.
fn angles(p: &DetectedPlane, eye: [f64; 3], georeferenced: bool) -> (f64, Vec3, Option<String>) {
    let n = p.plane.normal;
    let tilt = n[2].abs().min(1.0).acos().to_degrees();
    let (oriented, _) = orient_plane(n, p.plane.centre, eye);
    let azimuth = (tilt >= 1.0).then(|| {
        let h = oriented[0].hypot(oriented[1]);
        azimuth_text([oriented[0] / h, oriented[1] / h], georeferenced)
    });
    (tilt, oriented, azimuth)
}

/// (title, metric) of plane `index` (0-based) as Global Constraints.
pub fn plane_text(run: &AnalysisRun, index: usize) -> Option<(String, String)> {
    let (p, s, _) = parts(run)?;
    let plane = s.planes.get(index)?;
    let (tilt, _, azimuth) = angles(plane, p.eye, s.georeferenced);
    let mut title = format!(
        "Plane {} · {:.2} m² · tilt {tilt:.1}°",
        index + 1,
        plane.area
    );
    if let Some(a) = azimuth {
        title += &format!(", {a}");
    }
    Some((title, format!("RMS {} mm", mm(plane.plane.rms))))
}

/// Plane `index` as a selection in the cloud's local frame: point and
/// normal mapped through `params.local_to_world⁻¹`, tolerance and box
/// half-extents divided by its scale, `bounds` from `ClipFrame::oriented`.
pub fn plane_selection(run: &AnalysisRun, index: usize) -> Option<PlaneGeometry> {
    let (p, s, _) = parts(run)?;
    let plane = s.planes.get(index)?;
    let to_local = DMat4::from_cols_array_2d(&p.local_to_world).inverse();
    let scale = DVec4::from_array(p.local_to_world[0]).truncate().length();
    let point = |v: Vec3| to_local.transform_point3(DVec3::from_array(v)).to_array();
    let axis = |v: Vec3| {
        to_local
            .transform_vector3(DVec3::from_array(v))
            .normalize()
            .to_array()
    };
    let normal = axis(plane.plane.normal);
    Some(PlaneGeometry {
        point: point(plane.plane.centre),
        normal,
        tolerance: p.params.max_distance / scale,
        bounds: Some(ClipFrame::oriented(
            point(plane.box_centre),
            [axis(plane.plane.axes[0]), axis(plane.plane.axes[1]), normal],
            // Two grid cells (4·s) of in-plane margin take back the edge
            // points whose normals blend with a neighbouring plane, at any
            // turn of the box's axes.
            {
                let g = 4.0 * s.stats.spacing;
                [plane.half[0] + g, plane.half[1] + g, plane.half[2]].map(|h| h / scale)
            },
        )),
    })
}

/// Hull outlines per plane as world segments, mapped through
/// `now · params.local_to_world⁻¹`.
pub fn outlines(run: &AnalysisRun, now: &[[f64; 4]; 4]) -> Vec<Vec<[DVec3; 2]>> {
    let Some((p, s, _)) = parts(run) else {
        return Vec::new();
    };
    let m = DMat4::from_cols_array_2d(now) * DMat4::from_cols_array_2d(&p.local_to_world).inverse();
    s.planes
        .iter()
        .map(|plane| {
            let hull: Vec<DVec3> = plane
                .hull
                .iter()
                .map(|&v| m.transform_point3(DVec3::from_array(v)))
                .collect();
            (0..hull.len())
                .map(|i| [hull[i], hull[(i + 1) % hull.len()]])
                .collect()
        })
        .collect()
}

pub(crate) fn table(title: &str, name: &str, columns: &[&str], rows: Vec<Vec<Cell>>) -> Table {
    Table {
        title: title.to_owned(),
        name: name.to_owned(),
        columns: columns.iter().map(|c| (*c).to_owned()).collect(),
        rows,
    }
}

pub fn report(run: &AnalysisRun) -> Option<OperationReport> {
    let (p, s, cloud) = parts(run)?;
    let st = &s.stats;
    let metadata = [
        ("Cloud", cloud.clone()),
        ("Applies to", p.coverage.label().to_owned()),
        ("Min area", format!("{:.2} m²", p.params.min_area)),
        ("Max distance", format!("{:.3} m", p.params.max_distance)),
        (
            "Normal tolerance",
            format!("{:.0}°", p.params.normal_tolerance.to_degrees()),
        ),
        (
            "Sample",
            format!(
                "level {}, {:.1} mm spacing, {} points",
                st.level,
                st.spacing * 1000.0,
                grouped(st.sample)
            ),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let planes = s
        .planes
        .iter()
        .enumerate()
        .map(|(i, plane)| {
            let (tilt, n, azimuth) = angles(plane, p.eye, s.georeferenced);
            let c = plane.plane.centre;
            vec![
                Cell::Num((i + 1) as f64),
                Cell::Num(plane.area),
                Cell::Num(tilt),
                Cell::Text(azimuth.unwrap_or_default()),
                Cell::Num(plane.plane.rms * 1000.0),
                Cell::Num(plane.plane.count as f64),
                Cell::Num(c[0]),
                Cell::Num(c[1]),
                Cell::Num(c[2]),
                Cell::Num(n[0]),
                Cell::Num(n[1]),
                Cell::Num(n[2]),
            ]
        })
        .collect();
    let timings = [
        ("read", st.read),
        ("normals", st.normals),
        ("detect", st.detect),
        ("total", st.read + st.normals + st.detect),
    ]
    .into_iter()
    .map(|(phase, secs)| vec![Cell::Text(phase.to_owned()), Cell::Num(secs)])
    .collect();
    Some(OperationReport {
        title: format!("Detect planes · {cloud}"),
        metadata,
        blocks: vec![
            Block::Table(table(
                "Planes",
                "planes",
                &[
                    "plane", "area_m2", "tilt_deg", "azimuth", "rms_mm", "inliers", "cx", "cy",
                    "cz", "nx", "ny", "nz",
                ],
                planes,
            )),
            Block::Table(table("Timings", "timings", &["phase", "seconds"], timings)),
        ],
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::test_support::{analysis_run, corner_lattice, lattice_cloud};

    fn work(dir: &Path, shift: f64) -> PlanesWork {
        let (mut cloud, octree) = lattice_cloud(dir, 1, &corner_lattice());
        cloud.view.transform.translation += DVec3::new(shift, 0.0, 0.0);
        let names = field_nodes(&octree)
            .unwrap()
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        let side = C2cSide::of(&cloud, octree);
        PlanesWork {
            params: PlanesParams {
                cloud: 1,
                params: PlaneParams::default(),
                coverage: Coverage::VisiblePart,
                eye: [10.0, 10.0, 10.0],
                local_to_world: side.local_to_world,
            },
            cloud: side,
            scope: Scope::Loaded(names),
            georeferenced: false,
        }
    }

    fn done(dir: &Path, shift: f64) -> (PlanesWork, AnalysisRun) {
        let w = work(dir, shift);
        let cancel = Arc::new(AtomicBool::new(false));
        let s = run(&w, &cancel, &AtomicU64::new(0)).unwrap();
        let r = record(&w, &s, 5);
        (w, r)
    }

    fn floor(run: &AnalysisRun) -> usize {
        let (_, s, _) = parts(run).unwrap();
        s.planes
            .iter()
            .position(|p| p.plane.normal[2].abs() > 0.9)
            .unwrap()
    }

    #[test]
    fn run_finds_the_corner() {
        let dir = tempfile::tempdir().unwrap();
        let (_, r) = done(dir.path(), 0.0);
        let (_, s, _) = parts(&r).unwrap();
        let mut areas: Vec<f64> = s.planes.iter().map(|p| p.area).collect();
        areas.sort_by(f64::total_cmp);
        assert_eq!(areas.len(), 3, "{areas:?}");
        for (a, want) in areas.iter().zip([10.0, 10.0, 16.0]) {
            assert!((a - want).abs() <= 0.1 * want, "{areas:?}");
        }
    }

    #[test]
    fn record_names_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let (w, r) = done(dir.path(), 0.0);
        assert_eq!(r.kind, "Planes");
        assert_eq!(r.title, "Planes · cloud 1 · Visible part");
        assert_eq!(r.metric, "3 found");
        let back: PlanesParams = serde_json::from_value(r.params.clone()).unwrap();
        assert_eq!(back, w.params);
        assert_eq!(plane_count(&r), 3);
        assert_eq!(plane_count(&analysis_run(1, 0)), 0);
    }

    #[test]
    fn plane_rows_read() {
        let dir = tempfile::tempdir().unwrap();
        let (_, r) = done(dir.path(), 0.0);
        let f = floor(&r);
        for i in 0..3 {
            let (title, metric) = plane_text(&r, i).unwrap();
            assert!(title.starts_with("Plane "), "{title}");
            if i == f {
                assert!(title.contains("m² · tilt 0.0°"), "{title}");
                assert!(!title.contains("from +Y"), "{title}");
            } else {
                assert!(title.contains("tilt 90.0°, "), "{title}");
                assert!(title.contains("from +Y"), "{title}");
            }
            assert!(
                metric.starts_with("RMS ") && metric.ends_with(" mm"),
                "{metric}"
            );
        }
        assert!(plane_text(&r, 3).is_none());
    }

    #[test]
    fn empty_run_reads_zero() {
        let dir = tempfile::tempdir().unwrap();
        let w = work(dir.path(), 0.0);
        let r = record(&w, &PlanesSummary::default(), 5);
        assert_eq!(r.metric, "0 found");
        assert_eq!(plane_count(&r), 0);
        assert!(outlines(&r, &w.params.local_to_world).is_empty());
    }

    #[test]
    fn selection_is_local_and_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let (_, r) = done(dir.path(), 100.0);
        let g = plane_selection(&r, floor(&r)).unwrap();
        assert!((0.0..=4.0).contains(&g.point[0]), "{:?}", g.point);
        assert!((g.normal[2].abs() - 1.0).abs() < 1e-9, "{:?}", g.normal);
        assert!(g.normal[0].abs() < 1e-9 && g.normal[1].abs() < 1e-9);
        assert!((g.tolerance - 0.01).abs() < 1e-12);
        assert!(g.bounds.is_some());
    }

    #[test]
    fn outlines_follow_a_moved_cloud() {
        let dir = tempfile::tempdir().unwrap();
        let (w, r) = done(dir.path(), 0.0);
        let then = w.params.local_to_world;
        let mut now = then;
        now[3][0] += 1.0;
        let (a, b) = (outlines(&r, &then), outlines(&r, &now));
        assert_eq!(a.len(), 3);
        assert_eq!(a.len(), b.len());
        for (pa, pb) in a.iter().zip(&b) {
            assert!(!pa.is_empty());
            assert_eq!(pa.len(), pb.len());
            for (sa, sb) in pa.iter().zip(pb) {
                for k in 0..2 {
                    let d = sb[k] - sa[k] - DVec3::X;
                    assert!(d.abs().max_element() < 1e-9, "{d:?}");
                }
            }
        }
    }

    #[test]
    fn report_tables() {
        let dir = tempfile::tempdir().unwrap();
        let (_, r) = done(dir.path(), 0.0);
        let report = report(&r).unwrap();
        assert_eq!(report.title, "Detect planes · cloud 1");
        let keys: Vec<&str> = report.metadata.iter().map(|(k, _)| k.as_str()).collect();
        assert!(
            keys.contains(&"Min area") && keys.contains(&"Sample"),
            "{keys:?}"
        );
        let files = report.files();
        let planes = &files.iter().find(|(n, _)| n == "planes.csv").unwrap().1;
        let mut lines = planes.lines();
        assert_eq!(
            lines.next().unwrap(),
            "plane,area_m2,tilt_deg,azimuth,rms_mm,inliers,cx,cy,cz,nx,ny,nz"
        );
        assert_eq!(lines.count(), 3);
        assert!(files.iter().any(|(n, _)| n == "timings.csv"));
        assert!(super::report(&analysis_run(1, 0)).is_none());
    }
}
