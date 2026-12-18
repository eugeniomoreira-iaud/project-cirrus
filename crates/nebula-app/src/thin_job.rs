//! The overlap-thinning job: run, record and report.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use nebula_core::c2c::C2cCloud;
use nebula_core::edits::{Members, TILE_POINTS};
use nebula_core::thin::thin_overlaps;
use nebula_core::CancelToken;
use serde::{Deserialize, Serialize};

use crate::analysis::AnalysisRun;
use crate::c2c_job::{tile_threads, C2cSide};
use crate::report::{Block, Cell, OperationReport, Table};

pub const KIND: &str = "Thin";
const TITLE: &str = "Thin overlaps · ";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThinParams {
    /// Persistent ids.
    pub cloud: u64,
    pub against: Vec<u64>,
    /// Metres.
    pub voxel: f64,
}

pub struct ThinWork {
    pub params: ThinParams,
    pub thinned: C2cSide,
    /// In scene order.
    pub others: Vec<C2cSide>,
    /// How many of `others` precede the thinned cloud in scene order.
    pub before: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ThinSummary {
    pub points: u64,
    pub selected: u64,
    /// Against cloud name, points yielded to it.
    pub by_cloud: Vec<(String, u64)>,
    /// Phase, seconds: `read`, `count`, `total`.
    pub timings: Vec<(String, f64)>,
}

/// `done` counts the thinned cloud's points processed.
pub fn run(
    work: &ThinWork,
    cancel: &CancelToken,
    done: &AtomicU64,
) -> nebula_core::Result<(Members, ThinSummary)> {
    let start = Instant::now();
    fn cloud(side: &C2cSide) -> C2cCloud<'_> {
        C2cCloud {
            octree: &side.octree,
            local_to_world: side.local_to_world,
        }
    }
    let others: Vec<C2cCloud> = work.others.iter().map(cloud).collect();
    let thinning = thin_overlaps(
        &cloud(&work.thinned),
        &others,
        work.before,
        work.params.voxel,
        TILE_POINTS,
        tile_threads(),
        cancel,
        &|n| done.store(n, Ordering::Relaxed),
    )?;
    let summary = ThinSummary {
        points: thinning.points,
        selected: thinning.selected,
        by_cloud: work
            .others
            .iter()
            .map(|o| o.name.clone())
            .zip(thinning.by_cloud.iter().copied())
            .collect(),
        timings: [
            ("read", thinning.read),
            ("count", thinning.count),
            ("total", start.elapsed().as_secs_f64()),
        ]
        .map(|(phase, secs)| (phase.to_owned(), secs))
        .to_vec(),
    };
    Ok((thinning.members, summary))
}

/// Share of the thinned cloud's points selected, in per cent.
pub fn share(summary: &ThinSummary) -> f64 {
    summary.selected as f64 * 100.0 / summary.points.max(1) as f64
}

/// Run as Global Constraints; id 0 (add_run numbers it).
pub fn record(work: &ThinWork, summary: &ThinSummary, created: i64) -> AnalysisRun {
    AnalysisRun {
        id: 0,
        created,
        kind: KIND.to_owned(),
        title: format!("{TITLE}{}", work.thinned.name),
        metric: format!("{:.0} % selected", share(summary)),
        params: serde_json::to_value(&work.params).expect("params serialise"),
        summary: serde_json::to_value(summary).expect("summary serialises"),
    }
}

pub fn report(run: &AnalysisRun) -> Option<OperationReport> {
    if run.kind != KIND {
        return None;
    }
    let p: ThinParams = serde_json::from_value(run.params.clone()).ok()?;
    let s: ThinSummary = serde_json::from_value(run.summary.clone()).ok()?;
    let thinned = run.title.strip_prefix(TITLE)?;
    let against: Vec<&str> = s.by_cloud.iter().map(|(n, _)| n.as_str()).collect();
    let metadata = [
        ("Thinned", thinned.to_owned()),
        ("Against", against.join(", ")),
        ("Voxel size", format!("{:.1} mm", p.voxel * 1000.0)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let counts = s
        .by_cloud
        .iter()
        .map(|(name, n)| (name.as_str(), *n))
        .chain([("total", s.selected)])
        .map(|(name, n)| vec![Cell::Text(name.to_owned()), Cell::Num(n as f64)])
        .collect();
    let timings = s
        .timings
        .iter()
        .map(|(phase, secs)| vec![Cell::Text(phase.clone()), Cell::Num(*secs)])
        .collect();
    let table = |title: &str, name: &str, columns: [&str; 2], rows| {
        Block::Table(Table {
            title: title.to_owned(),
            name: name.to_owned(),
            columns: columns.map(str::to_owned).to_vec(),
            rows,
        })
    };
    Some(OperationReport {
        title: run.title.clone(),
        metadata,
        blocks: vec![
            table("Counts", "counts", ["cloud", "points_yielded"], counts),
            table("Timings", "timings", ["phase", "seconds"], timings),
        ],
    })
}
