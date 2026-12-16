//! What the scene keeps of a registration: enough to rebuild its report and
//! tell whether it still describes the clouds, and the report itself.

use cirrus_core::edits::{Citation, CloudClip};
use cirrus_core::format::metadata::SourceFingerprint;
use cirrus_core::register::{
    Histogram, IterationRow, Pair, Params, Refinement, Role, Setup, Similarity, Which, PRNG,
};
use cirrus_render::Transform;
use glam::{DMat3, DMat4, DVec3};
use serde::{Deserialize, Serialize};

use crate::export::{citation_line, file_lines, op_text, plain_path, transform_text};
use crate::report::{Block, Cell, Chart, Kind, OperationReport, Series, Table};
use crate::scene::{CloudState, Scene, SourceIdentity};
use crate::scene_file::TransformDto;

/// A picked point, as a measurement endpoint names it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PickRef {
    pub node: String,
    pub record: u32,
    pub local: [f64; 3],
}

/// A cloud as it was when the registration ran. Paths are history: they are
/// kept as they were, not relocated with the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordCloud {
    pub id: u64,
    pub name: String,
    pub octree: String,
    pub sources: Vec<SourceFingerprint>,
    pub identity: SourceIdentity,
    pub points: u64,
    pub offset: [f64; 3],
    pub transform: TransformDto,
}

impl RecordCloud {
    pub fn of(cloud: &CloudState) -> RecordCloud {
        RecordCloud {
            id: cloud.persistent_cloud_id,
            name: cloud.name.clone(),
            octree: plain_path(&cloud.output_path),
            sources: cloud.metadata.sources.clone(),
            identity: cloud.source_identity.clone(),
            points: cloud.metadata.points,
            offset: cloud.metadata.offset,
            transform: TransformDto::from(&cloud.view.transform),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegistrationRecord {
    pub id: u64,
    /// Unix seconds, UTC.
    pub created: i64,
    pub software: String,
    pub moving: RecordCloud,
    pub target: RecordCloud,
    /// Moving, target; in the order of `setup.pairs`.
    pub picks: Vec<[PickRef; 2]>,
    pub setup: Setup,
    /// `None` when Refine was skipped.
    pub refinement: Option<Refinement>,
    pub applied: Which,
    /// The moving cloud's transform after Apply.
    pub result: TransformDto,
}

impl RegistrationRecord {
    /// `score 6.1 mm` of the applied result, or `pair RMSE 6.1 mm` without Refine.
    pub fn metric_text(&self) -> String {
        match &self.refinement {
            Some(r) => {
                let quality = match self.applied {
                    Which::Refined => &r.quality_refined,
                    Which::Pairs => &r.quality_pairs,
                };
                format!("score {} mm", mm(quality.score))
            }
            None => format!("pair RMSE {} mm", mm(self.setup.start.rmse)),
        }
    }

    /// The Inspector's line: `Aligned to TLS_01 · 12 Dec 2026 · score 6.1 mm · scale 1.0127 ± 0.0004`.
    pub fn headline(&self) -> String {
        let mut line = format!(
            "Aligned to {} · {} · {} · scale {:.4}",
            self.target.name,
            utc_date(self.created),
            self.metric_text(),
            self.result.scale
        );
        if let (Which::Refined, Some(r)) = (self.applied, &self.refinement) {
            if let Some(sigma) = r.sigma[6] {
                line += &format!(" ± {:.4}", sigma * self.result.scale / r.refined.scale);
            }
        }
        line
    }

    /// The processing report's Sources line, without its `- `.
    pub fn source_line(&self) -> String {
        format!(
            "Registered to {}, {}, see registration report #{}",
            self.target.name,
            self.metric_text(),
            self.id
        )
    }

    /// The moving cloud still has the transform this record left it with.
    pub fn is_current(&self, moving: &Transform) -> bool {
        same_transform(&Transform::from(&self.result), moving)
    }

    /// What changed since: the moving cloud's transform, the target. A target
    /// in `unresolved` (saved but not open yet) is not reported as removed.
    pub fn notes(&self, scene: &Scene, unresolved: &[u64]) -> Vec<String> {
        let open = |id| scene.clouds.iter().find(|c| c.persistent_cloud_id == id);
        let mut notes = Vec::new();
        if open(self.moving.id).is_some_and(|c| !self.is_current(&c.view.transform)) {
            notes.push("Not current: the transform changed since".to_owned());
        }
        let name = &self.target.name;
        match open(self.target.id) {
            None if unresolved.contains(&self.target.id) => {}
            None => notes.push(format!("{name} was removed after this alignment")),
            Some(c)
                if !same_transform(&Transform::from(&self.target.transform), &c.view.transform) =>
            {
                notes.push(format!("{name} moved after this alignment"))
            }
            Some(_) => {}
        }
        notes
    }
}

/// Both put every point in the same place: a pivot moved with the points held
/// is no change. The slack covers the quaternion a reopened scene normalises.
pub(crate) fn same_transform(a: &Transform, b: &Transform) -> bool {
    let origin = |t: &Transform| t.local_to_world(DVec3::ZERO, DVec3::ZERO);
    a.scale == b.scale
        && a.rotation.abs_diff_eq(b.rotation, 1e-12)
        && origin(a).abs_diff_eq(origin(b), 1e-6)
}

/// `12 Dec 2026`, from Unix seconds (days to civil date, after Howard Hinnant).
pub fn utc_date(secs: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{day} {} {year}", MONTHS[month as usize - 1])
}

/// `13 Dec 2026 14:02`, from Unix seconds.
pub fn utc_date_time(secs: i64) -> String {
    let minutes = secs.rem_euclid(86_400) / 60;
    format!("{} {:02}:{:02}", utc_date(secs), minutes / 60, minutes % 60)
}

/// `6.1`: metres as millimetres, one decimal.
pub(crate) fn mm(metres: f64) -> String {
    format!("{:.1}", metres * MM)
}

const MM: f64 = 1000.0;

/// The papers behind the method; the first two cover the pair solve.
pub const CITATIONS: [Citation; 5] = [
    Citation {
        authors: "B. K. P. Horn",
        title: "Closed-form solution of absolute orientation using unit quaternions",
        venue: "Journal of the Optical Society of America A 4(4), 629–642",
        year: 1987,
        link: "https://doi.org/10.1364/JOSAA.4.000629",
    },
    Citation {
        authors: "S. Umeyama",
        title: "Least-squares estimation of transformation parameters between two point patterns",
        venue: "IEEE Transactions on Pattern Analysis and Machine Intelligence 13(4), 376–380",
        year: 1991,
        link: "https://doi.org/10.1109/34.88573",
    },
    Citation {
        authors: "Y. Chen, G. Medioni",
        title: "Object modeling by registration of multiple range images",
        venue: "IEEE International Conference on Robotics and Automation (ICRA), 2724–2729",
        year: 1991,
        link: "https://doi.org/10.1109/ROBOT.1991.132043",
    },
    Citation {
        authors: "D. Chetverikov, D. Svirko, D. Stepanov, P. Krsek",
        title: "The Trimmed Iterative Closest Point algorithm",
        venue: "16th International Conference on Pattern Recognition (ICPR) 3, 545–548",
        year: 2002,
        link: "https://doi.org/10.1109/ICPR.2002.1047997",
    },
    Citation {
        authors: "A. E. Beaton, J. W. Tukey",
        title: "The fitting of power series, meaning polynomials, illustrated on band-spectroscopic data",
        venue: "Technometrics 16(2), 147–185",
        year: 1974,
        link: "https://doi.org/10.1080/00401706.1974.10489171",
    },
];

fn precision(pair: &Pair) -> f64 {
    pair.sigma_moving.hypot(pair.sigma_target)
}

/// `values` against 1, 2, 3, ….
pub(crate) fn numbered(values: impl Iterator<Item = f64>) -> Vec<[f64; 2]> {
    values
        .enumerate()
        .map(|(i, v)| [i as f64 + 1.0, v])
        .collect()
}

pub(crate) fn series(name: &str, kind: Kind, points: Vec<[f64; 2]>) -> Series {
    Series {
        name: name.to_owned(),
        kind,
        points,
    }
}

pub(crate) fn chart(title: &str, x: &str, y: &str, series: Vec<Series>) -> Chart {
    Chart {
        title: title.to_owned(),
        x_label: x.to_owned(),
        y_label: y.to_owned(),
        series,
        markers: None,
        band: None,
        y_from_zero: true,
    }
}

/// Lower edge of bin `i` (the upper edge of bin `i - 1`), metres.
fn bin_edge(h: &Histogram, i: usize) -> f64 {
    h.half_width * (2.0 * i as f64 / h.bins.len() as f64 - 1.0)
}

/// Each bin's low edge with its count, then the last high edge with the last count.
fn steps(h: &Histogram) -> Vec<[f64; 2]> {
    let mut points: Vec<_> = (0..h.bins.len())
        .map(|i| [bin_edge(h, i) * MM, h.bins[i] as f64])
        .collect();
    points.push([h.half_width * MM, h.bins.last().map_or(0.0, |&n| n as f64)]);
    points
}

/// The row numbers, from 1, at which a level (or the scale estimate) starts.
fn level_starts(log: &[IterationRow]) -> Vec<f64> {
    let mut starts = Vec::new();
    let mut last = None;
    for (i, row) in log.iter().enumerate() {
        let key = (row.level, row.scale_estimated);
        if last != Some(key) {
            starts.push(i as f64 + 1.0);
            last = Some(key);
        }
    }
    starts
}

/// RMSE and threshold per row of `log`, with the level starts marked.
pub fn convergence(log: &[IterationRow]) -> Chart {
    let by_row = |f: fn(&IterationRow) -> f64| numbered(log.iter().map(f));
    let mut convergence = chart(
        "Convergence",
        "Iteration (all levels)",
        "RMSE (mm)",
        vec![
            series("RMSE", Kind::Line, by_row(|row| row.rmse * MM)),
            series("Threshold", Kind::Dashed, by_row(|row| row.threshold * MM)),
        ],
    );
    convergence.markers = Some(("Level start".to_owned(), level_starts(log)));
    convergence
}

/// The report's charts, in order; without a refinement only the Pairs chart,
/// and none without pairs.
/// Log charts plot the row number from 1 over the whole log.
pub fn charts(setup: &Setup, refinement: Option<&Refinement>) -> Vec<Chart> {
    let mut out = Vec::new();
    if let Some(r) = refinement {
        let by_row = |f: fn(&IterationRow) -> f64| numbered(r.log.iter().map(f));
        let mut overlap = chart(
            "Overlap",
            "Iteration (all levels)",
            "Overlap (%)",
            vec![series(
                "Overlap",
                Kind::Line,
                by_row(|row| row.overlap * 100.0),
            )],
        );
        overlap.markers = Some(("Level start".to_owned(), level_starts(&r.log)));
        let mut residuals = chart(
            "Residuals",
            "Signed point-to-plane residual (mm)",
            "Points",
            vec![
                series("Before", Kind::Step, steps(&r.quality_pairs.histogram)),
                series(
                    "Refined result",
                    Kind::Step,
                    steps(&r.quality_refined.histogram),
                ),
            ],
        );
        residuals.markers = Some(("±d_final".to_owned(), vec![-r.d_final * MM, r.d_final * MM]));
        out.extend([convergence(&r.log), overlap, residuals]);
    }

    if !setup.pairs.is_empty() {
        let errors = |name: &str, errors: &[f64]| {
            series(name, Kind::Points, numbered(errors.iter().map(|e| e * MM)))
        };
        let mut pairs = vec![errors("Error, pair result", &setup.start.errors)];
        if let Some(r) = refinement {
            pairs.push(errors(
                "Error, refined result",
                &r.quality_refined.pair_errors,
            ));
        }
        pairs.push(series(
            "Pick precision",
            Kind::Points,
            numbered(setup.pairs.iter().map(|p| precision(p) * MM)),
        ));
        out.push(chart("Pairs", "Pair", "Distance (mm)", pairs));
    }

    if let Some((r, s)) = refinement.and_then(|r| Some((r, r.scale.as_ref()?))) {
        let rows: Vec<_> = r
            .log
            .iter()
            .enumerate()
            .filter(|(_, row)| row.scale_estimated)
            .map(|(i, row)| [i as f64 + 1.0, row.scale])
            .collect();
        let mut lines = vec![series("Scale", Kind::Line, rows.clone())];
        if let (true, Some(first), Some(last)) = (s.bound_hit, rows.first(), rows.last()) {
            let side = if s.estimate >= s.pair_scale {
                s.bound
            } else {
                -s.bound
            };
            let at = s.pair_scale * (1.0 + side);
            lines.push(series(
                "Bound",
                Kind::Dashed,
                vec![[first[0], at], [last[0], at]],
            ));
        }
        let mut scale = chart(
            "Scale",
            "Iteration (finest level, scale estimated)",
            "Scale",
            lines,
        );
        scale.band = Some((
            "±2σ".to_owned(),
            [s.estimate - 2.0 * s.sigma, s.estimate + 2.0 * s.sigma],
        ));
        scale.y_from_zero = false;
        out.push(scale);
    }
    out
}

fn text(s: impl Into<String>) -> Cell {
    Cell::Text(s.into())
}

fn opt(v: Option<f64>) -> Cell {
    v.map_or_else(|| text(""), Cell::Num)
}

fn num(v: impl Into<f64>) -> Cell {
    Cell::Num(v.into())
}

fn columns(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

/// `{:.9}`, with a rounded-away negative zero printed as 0.
fn fixed9(v: f64) -> String {
    let s = format!("{v:.9}");
    match s.strip_prefix('-') {
        Some(t) if t.bytes().all(|b| b == b'0' || b == b'.') => t.to_owned(),
        _ => s,
    }
}

/// Row-major, one row per line.
fn matrix_block<const N: usize>(rows: [[f64; N]; N]) -> String {
    let lines: Vec<_> = rows.iter().map(|row| row.map(fixed9).join(" ")).collect();
    format!("```text\n{}\n```", lines.join("\n"))
}

fn guard_text(r: &Refinement, anchored: bool) -> String {
    let (p, q) = (&r.quality_pairs, &r.quality_refined);
    let numbers = if anchored {
        format!(
            "score {} mm to {} mm, pair RMSE {} mm to {} mm (allowed {} mm).",
            mm(p.score),
            mm(q.score),
            mm(p.pair_rmse),
            mm(q.pair_rmse),
            mm(p.pair_rmse.max(r.pair_slack))
        )
    } else {
        format!("score {} mm to {} mm.", mm(p.score), mm(q.score))
    };
    match r.offered {
        Which::Refined => format!("Refine passed the never-worse check: {numbers}"),
        Which::Pairs => {
            format!(
                "Refine did not pass the never-worse check: {numbers} The alignment it started from was kept."
            )
        }
    }
}

fn result_text(record: &RegistrationRecord) -> String {
    let name = &record.moving.name;
    let t = Transform::from(&record.result);
    let offset = DVec3::from_array(record.moving.offset);
    let world = t.local_to_world_matrix(offset) * DMat4::from_translation(-offset);
    let anchored = !record.setup.pairs.is_empty();
    let applied = match (record.applied, anchored) {
        (Which::Refined, _) => "refined",
        (Which::Pairs, true) => "pair",
        (Which::Pairs, false) => "start",
    };
    let guard = record.refinement.as_ref().map_or_else(
        || "Refine was skipped; the pair result was applied.".to_owned(),
        |r| guard_text(r, anchored),
    );
    format!(
        "## Result\n\nApplied: {applied} result.\n\n{guard}\n\nTransform of {name}: {}\n\nRotation matrix, without scale:\n\n{}\n\nWorld matrix, source coordinates of {name} to world:\n\n{}",
        transform_text(&t),
        matrix_block(DMat3::from_quat(t.rotation).transpose().to_cols_array_2d()),
        matrix_block(world.transpose().to_cols_array_2d()),
    )
}

fn cloud_text(role: &str, c: &RecordCloud) -> String {
    format!(
        "### {role}: {}\n\n- Octree: `{}`\n{}- Points: {}\n- Transform at solve: {}",
        c.name,
        c.octree,
        file_lines(&c.sources, &c.identity),
        c.points,
        transform_text(&Transform::from(&c.transform))
    )
}

fn region_text(record: &RegistrationRecord) -> String {
    let region = &record.setup.region;
    let target = &record.target.name;
    let mut lines = Vec::new();
    if !region.ops.is_empty() {
        let ops: Vec<_> = region.ops.iter().map(op_text).collect();
        lines.push(format!("Shapes on {target}: {}.", ops.join(" ")));
    }
    if let Some(CloudClip {
        min,
        max,
        keep_inside,
        yaw,
    }) = region.clip
    {
        let turned = if yaw != 0.0 {
            format!(", turned {:.1}°", yaw.to_degrees())
        } else {
            String::new()
        };
        lines.push(format!(
            "Clip box of {target}, cloud-local: min {:.3} {:.3} {:.3}, max {:.3} {:.3} {:.3}{turned}, keeping {}.",
            min[0], min[1], min[2], max[0], max[1], max[2],
            if keep_inside { "inside" } else { "outside" }
        ));
    }
    if lines.is_empty() {
        "Whole clouds (no region).".to_owned()
    } else {
        lines.join("\n\n")
    }
}

fn pairs_table(record: &RegistrationRecord) -> Table {
    let setup = &record.setup;
    let refinement = record.refinement.as_ref();
    let rows = setup
        .pairs
        .iter()
        .enumerate()
        .map(|(j, pair)| {
            let mut row = vec![num(j as f64 + 1.0)];
            row.extend(pair.target.iter().chain(&pair.moving).map(|&v| num(v)));
            row.push(num(precision(pair)));
            row.push(opt(setup.start.errors.get(j).copied()));
            row.push(opt(
                refinement.and_then(|r| r.quality_refined.pair_errors.get(j).copied())
            ));
            row
        })
        .collect();
    Table {
        title: "Point pairs".to_owned(),
        name: "pairs".to_owned(),
        columns: columns(&[
            "pair",
            "target_x_m",
            "target_y_m",
            "target_z_m",
            "moving_x_m",
            "moving_y_m",
            "moving_z_m",
            "precision_m",
            "error_pairs_m",
            "error_refined_m",
        ]),
        rows,
    }
}

fn method_text(record: &RegistrationRecord) -> String {
    let setup = &record.setup;
    let p = &setup.params;
    let start = if setup.start.transform == Similarity::IDENTITY {
        let anchors = match setup.pairs.len() {
            0 => "with no anchors".to_owned(),
            n => format!(
                "holding {n} picked pairs from its point-pair alignment as weighted anchors"
            ),
        };
        format!(
            "Start. The fine alignment started from {}'s transform at the time, {anchors}.",
            record.moving.name
        )
    } else {
        "Point pairs. The transform that best maps the moving picks onto the target picks in the least-squares sense is solved in closed form with unit quaternions (Horn 1987), with the uniform scale of Umeyama (1991) when scale is estimated. With Keep vertical axis, only the rotation about the world Z axis is solved. A pick's precision is half the drawn point spacing where it was picked.".to_owned()
    };
    let mut paragraphs = vec!["## Method".to_owned(), start];
    if record.refinement.is_some() {
        let anchored = !setup.pairs.is_empty();
        paragraphs.extend([
            "Sampling. Both clouds are read down to the finest octree level whose nodes in the overlap hold at most the sample budget, keeping visible points inside the region. Each level thins both clouds to one point per cell of a common spacing h, set by the sparser cloud and doubled per coarser level.".to_owned(),
            format!("Fine alignment. At each level every moving sample is matched to the nearest planar target sample within a threshold, if their normals agree, and point-to-plane distances are minimised (Chen and Medioni 1991) with Tukey biweights (Beaton and Tukey 1974), dropping matches beyond the threshold as trimmed ICP does (Chetverikov et al. 2002). {}The threshold shrinks with the spread of the residuals, from the coarsest level to the finest.",
                if anchored { "The picked pairs stay in the solve as weighted anchors. " } else { "" }),
            if anchored {
                "Scores and guard. Both results are scored on the same evaluation set, the moving samples of the finest level. The refined result is offered only if its score is not worse than the pair result's and it keeps the pairs within their pick precision.".to_owned()
            } else {
                "Scores and guard. Both results are scored on the same evaluation set, the moving samples of the finest level. The refined result is offered only if its score is not worse than the start's.".to_owned()
            },
            format!(
                "Uncertainty. Standard deviations come from a spatial block bootstrap: the normal equations of the last iteration are summed per cell of a grid over the region ({} cells per diagonal) and {} resamples of the cells are solved again.",
                p.bootstrap_cells, p.bootstrap_draws
            ),
        ]);
        if p.estimate_scale {
            paragraphs.push(format!(
                "Scale. Scale is estimated at the finest level only, bounded to ±{} % of the {word} scale, and kept only if it differs from the {word} scale by more than twice its standard deviation without a worse score.",
                (p.scale_bound * 1e4).round() / 100.0,
                word = if anchored { "pair" } else { "start" }
            ));
        }
    }
    paragraphs.join("\n\n")
}

fn parameters_table(p: &Params) -> Table {
    let yes = |b: bool| text(if b { "yes" } else { "no" });
    let rows = [
        ("auto", "", yes(p.auto)),
        ("sample", "points", num(p.sample as f64)),
        ("levels", "levels", num(p.levels)),
        ("iterations", "per level", num(p.iterations)),
        ("max_start", "m", num(p.max_start)),
        ("normal_radius", "h", num(p.normal_radius)),
        ("normal_angle_deg", "deg", num(p.normal_angle_deg)),
        ("planarity", "1", num(p.planarity)),
        ("anchor_weight", "1", num(p.anchor_weight)),
        ("scale_bound", "1", num(p.scale_bound)),
        ("estimate_scale", "", yes(p.estimate_scale)),
        ("keep_vertical", "", yes(p.keep_vertical)),
        (
            "converged_rotation_deg",
            "deg",
            num(p.converged_rotation_deg),
        ),
        ("converged_translation", "h", num(p.converged_translation)),
        ("converged_scale", "1", num(p.converged_scale)),
        ("bootstrap_draws", "draws", num(p.bootstrap_draws)),
        (
            "bootstrap_cells",
            "cells per diagonal",
            num(p.bootstrap_cells),
        ),
        ("condition_limit", "1", num(p.condition_limit)),
        ("seed", "", text(p.seed.to_string())),
    ];
    Table {
        title: "Parameters".to_owned(),
        name: "parameters".to_owned(),
        columns: columns(&["parameter", "unit", "value"]),
        rows: rows
            .into_iter()
            .map(|(name, unit, value)| vec![text(name), text(unit), value])
            .collect(),
    }
}

fn passes_table(r: &Refinement) -> Table {
    let yes = |b: bool| text(if b { "yes" } else { "no" });
    Table {
        title: "Automatic passes".to_owned(),
        name: "passes".to_owned(),
        columns: columns(&[
            "pass",
            "max_start_m",
            "sample",
            "estimate_scale",
            "moving_points",
            "target_points",
            "shared_rms_before_m",
            "shared_rms_after_m",
            "rmse_m",
            "overlap",
            "kept",
            "reason",
            "seconds",
        ]),
        rows: r
            .passes
            .iter()
            .enumerate()
            .map(|(i, p)| {
                vec![
                    num((i + 1) as f64),
                    num(p.max_start),
                    num(p.sample as f64),
                    yes(p.estimate_scale),
                    num(p.moving_points as f64),
                    num(p.target_points as f64),
                    num(p.score_before),
                    num(p.score_after),
                    num(p.rmse),
                    num(p.overlap),
                    yes(p.kept),
                    text(p.refusal.clone().unwrap_or_default()),
                    num(p.seconds),
                ]
            })
            .collect(),
    }
}

fn sampling_table(r: &Refinement) -> Table {
    Table {
        title: "Sampling".to_owned(),
        name: "sampling".to_owned(),
        columns: columns(&[
            "level",
            "cloud",
            "octree_levels",
            "h_m",
            "points_read",
            "points_kept",
        ]),
        rows: r
            .sampling
            .iter()
            .map(|s| {
                vec![
                    num(s.level + 1),
                    text(match s.cloud {
                        Role::Moving => "moving",
                        Role::Target => "target",
                    }),
                    num(s.levels_read),
                    num(s.h),
                    num(s.points_read as f64),
                    num(s.points_kept as f64),
                ]
            })
            .collect(),
    }
}

fn citations_text(refined: bool) -> String {
    let shown = if refined {
        &CITATIONS[..]
    } else {
        &CITATIONS[..2]
    };
    let lines: Vec<_> = shown.iter().map(citation_line).collect();
    format!("### Citations\n\n{}", lines.join("\n"))
}

/// The Review table, every definition spelled out. Without a refinement only
/// the pair RMSE and the scale of the pair result.
fn summary_table(record: &RegistrationRecord) -> Table {
    let setup = &record.setup;
    let r = record.refinement.as_ref();
    let draws = setup.params.bootstrap_draws;
    let (d_eval, d_final) = r.map_or_else(Default::default, |r| (mm(r.d_eval), mm(r.d_final)));
    let mut rows = Vec::new();
    let mut add = |metric: &str,
                   unit: &str,
                   pairs: Option<f64>,
                   refined: Option<f64>,
                   sigma: Option<f64>,
                   definition: String| {
        rows.push(vec![
            text(metric),
            text(unit),
            opt(pairs),
            opt(refined),
            opt(sigma),
            text(definition),
        ]);
    };
    if let Some(r) = r {
        let (p, q) = (&r.quality_pairs, &r.quality_refined);
        add(
            "score",
            "mm",
            Some(p.score * MM),
            Some(q.score * MM),
            None,
            format!("Truncated RMS of the point-to-plane residual over the evaluation set, each residual capped at d_eval = {d_eval} mm; a point with no planar target within d_eval counts d_eval."),
        );
        add(
            "rmse",
            "mm",
            Some(p.rmse * MM),
            Some(q.rmse * MM),
            None,
            format!("RMS of the signed point-to-plane residuals of the evaluation points with a planar target within d_final = {d_final} mm."),
        );
        add(
            "overlap",
            "%",
            Some(p.overlap * 100.0),
            Some(q.overlap * 100.0),
            None,
            format!(
                "Share of the evaluation set with a planar target within d_final = {d_final} mm."
            ),
        );
    }
    if !setup.pairs.is_empty() {
        add(
        "pair_rmse",
        "mm",
        Some(setup.start.rmse * MM),
        r.map(|r| r.quality_refined.pair_rmse * MM),
        None,
        r.map_or_else(
            || "RMS distance from each moving pick, mapped by the pair result, to its target pick.".to_owned(),
            |r| format!("RMS distance from each moving pick, mapped by the result, to its target pick; refining may raise it to at most the larger of the pair result's value and pair_slack = {} mm.", mm(r.pair_slack)),
        ),
    );
    }
    if let Some(r) = r {
        let (p, q) = (&r.quality_pairs.histogram, &r.quality_refined.histogram);
        add(
            "median_abs_residual",
            "mm",
            Some(p.median_abs * MM),
            Some(q.median_abs * MM),
            None,
            format!("Median of |r| over the evaluation points with a planar target within d_eval = {d_eval} mm."),
        );
        add(
            "p95_abs_residual",
            "mm",
            Some(p.p95_abs * MM),
            Some(q.p95_abs * MM),
            None,
            format!("95th percentile (nearest rank) of |r| over the evaluation points with a planar target within d_eval = {d_eval} mm."),
        );
    }
    add(
        "scale",
        "1",
        Some(setup.start.transform.scale),
        r.map(|r| r.refined.scale),
        r.and_then(|r| r.sigma[6]),
        if r.is_some() {
            format!("Uniform scale of the result, on top of the moving cloud's scale at solve; sigma is one standard deviation over {draws} bootstrap resamples, empty when scale was held fixed.")
        } else {
            "Uniform scale of the pair result, on top of the moving cloud's scale at solve."
                .to_owned()
        },
    );
    if let Some(r) = r {
        for (i, axis) in ["x", "y", "z"].into_iter().enumerate() {
            add(
                &format!("rotation_{axis}"),
                "deg",
                None,
                None,
                r.sigma[i],
                format!("One standard deviation of the rotation about {axis} over {draws} bootstrap resamples; empty when held fixed."),
            );
        }
        for (i, axis) in ["x", "y", "z"].into_iter().enumerate() {
            add(
                &format!("translation_{axis}"),
                "mm",
                None,
                None,
                r.sigma[3 + i].map(|v| v * MM),
                format!("One standard deviation of the shift along {axis}, about the centroid of the target samples, over {draws} bootstrap resamples; empty when held fixed."),
            );
        }
        add(
            "condition",
            "1",
            None,
            Some(r.condition),
            None,
            format!("Condition number of the rotation-translation normal matrix from surface samples, rotations per region radius; above {} the weakest direction is warned about.", setup.params.condition_limit),
        );
        if let Some(s) = &r.scale {
            add(
                "score_estimated_scale",
                "mm",
                None,
                Some(s.score_scaled * MM),
                None,
                format!("Score of the finest-level run that estimated scale, kept or not (d_eval = {d_eval} mm)."),
            );
            add(
                "score_fixed_scale",
                "mm",
                None,
                Some(s.score_fixed * MM),
                None,
                format!("Score of the finest-level run with scale held at the {} scale (d_eval = {d_eval} mm).", if setup.pairs.is_empty() { "start" } else { "pair" }),
            );
        }
    }
    Table {
        title: "Summary".to_owned(),
        name: "summary".to_owned(),
        columns: columns(&[
            "metric",
            "unit",
            if setup.pairs.is_empty() {
                "start"
            } else {
                "pairs"
            },
            "refined",
            "sigma",
            "definition",
        ]),
        rows,
    }
}

fn warnings_text(r: Option<&Refinement>) -> String {
    let lines: Vec<_> = r
        .map(|r| r.warnings.iter().map(|w| format!("- {w}")).collect())
        .unwrap_or_default();
    let body = if lines.is_empty() {
        "None.".to_owned()
    } else {
        lines.join("\n")
    };
    format!("### Warnings\n\n{body}")
}

fn iterations_table(r: &Refinement) -> Table {
    Table {
        title: "Iterations".to_owned(),
        name: "iterations".to_owned(),
        columns: columns(&[
            "level",
            "iteration",
            "h_m",
            "threshold_m",
            "correspondences",
            "moving_samples",
            "rmse_m",
            "overlap_fraction",
            "rotation_step_deg",
            "translation_step_m",
            "scale",
        ]),
        rows: r
            .log
            .iter()
            .map(|row| {
                vec![
                    num(row.level + 1),
                    num(row.iteration + 1),
                    num(row.h),
                    num(row.threshold),
                    num(row.correspondences as f64),
                    num(row.moving_samples as f64),
                    num(row.rmse),
                    num(row.overlap),
                    num(row.rotation_step_deg),
                    num(row.translation_step),
                    num(row.scale),
                ]
            })
            .collect(),
    }
}

/// One row per bin, then the counts below the first bin and above the last.
fn histogram_table(r: &Refinement) -> Table {
    let (p, q) = (&r.quality_pairs.histogram, &r.quality_refined.histogram);
    let count = |h: &Histogram, i: usize| num(h.bins.get(i).copied().unwrap_or(0) as f64);
    let mut rows: Vec<_> = (0..p.bins.len())
        .map(|i| {
            vec![
                num(bin_edge(p, i)),
                num(bin_edge(p, i + 1)),
                count(p, i),
                count(q, i),
            ]
        })
        .collect();
    rows.push(vec![
        text(""),
        num(-p.half_width),
        num(p.under as f64),
        num(q.under as f64),
    ]);
    rows.push(vec![
        num(p.half_width),
        text(""),
        num(p.over as f64),
        num(q.over as f64),
    ]);
    Table {
        title: "Residual histogram".to_owned(),
        name: "histogram".to_owned(),
        columns: columns(&["bin_low_m", "bin_high_m", "count_pairs", "count_refined"]),
        rows,
    }
}

fn reproducibility_text(r: Option<&Refinement>) -> String {
    let mut out = "## Reproducibility\n\nRegistration uses no randomness except the bootstrap generator, whose seed is above, and its parallel sums run over fixed chunks in a fixed order, so results are bit-identical across runs and thread counts on one machine. Re-running with these inputs and parameters gives the same transform.".to_owned();
    if let Some(r) = r.filter(|r| !r.timings.is_empty()) {
        let lines: Vec<_> = r
            .timings
            .iter()
            .map(|(name, s)| format!("- {name}: {s:.3} s"))
            .collect();
        out += &format!("\n\nTimings:\n\n{}", lines.join("\n"));
    }
    out
}

/// The ID of a record that is not stored yet; its report says "not applied yet".
pub const DRAFT: u64 = 0;

/// The registration report: Markdown, charts and CSV tables, from the record alone.
pub fn report(record: &RegistrationRecord) -> OperationReport {
    let setup = &record.setup;
    let refinement = record.refinement.as_ref();
    let time = record.created.rem_euclid(86_400);
    let metadata = [
        (
            "Date",
            format!(
                "{} {:02}:{:02} UTC",
                utc_date(record.created),
                time / 3600,
                time % 3600 / 60
            ),
        ),
        ("Software", format!("Cirrus {}", record.software)),
        (
            "Record",
            if record.id == DRAFT {
                "not applied yet".to_owned()
            } else {
                format!("#{}", record.id)
            },
        ),
        ("Seed", format!("{} ({PRNG})", setup.params.seed)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();

    let mut blocks = vec![
        Block::Text(result_text(record)),
        Block::Text(format!(
            "## Inputs\n\n{}\n\n{}\n\n### Region\n\n{}",
            cloud_text("Moving", &record.moving),
            cloud_text("Target", &record.target),
            region_text(record)
        )),
        Block::Table(pairs_table(record)),
        Block::Text(method_text(record)),
        Block::Table(parameters_table(&setup.params)),
    ];
    blocks.extend(
        refinement
            .filter(|r| !r.passes.is_empty())
            .map(|r| Block::Table(passes_table(r))),
    );
    blocks.extend(refinement.map(|r| Block::Table(sampling_table(r))));
    blocks.extend([
        Block::Text(citations_text(refinement.is_some())),
        Block::Text("## Quality".to_owned()),
        Block::Table(summary_table(record)),
        Block::Text(warnings_text(refinement)),
    ]);
    blocks.extend(charts(setup, refinement).into_iter().map(Block::Chart));
    if let Some(r) = refinement {
        blocks.push(Block::Table(iterations_table(r)));
        blocks.push(Block::Table(histogram_table(r)));
    }
    blocks.push(Block::Text(reproducibility_text(refinement)));
    OperationReport {
        title: format!(
            "Registration — {} to {}",
            record.moving.name, record.target.name
        ),
        metadata,
        blocks,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use cirrus_core::register::Which;
    use cirrus_render::{CloudKey, EdlSettings, Transform};
    use glam::{DQuat, DVec3};

    use super::*;
    use crate::scene::tests::two_cloud_scene;
    use crate::scene_file::{open_from, save_to, snapshot, TransformDto};
    use crate::test_support::registration_record;

    fn key(id: u64) -> CloudKey {
        CloudKey { id, generation: 0 }
    }

    #[test]
    fn utc_date_counts_days() {
        for (secs, date) in [
            (0, "1 Jan 1970"),
            (1_709_164_800, "29 Feb 2024"),
            (1_797_033_600 + 50_000, "12 Dec 2026"),
            (-1, "31 Dec 1969"),
        ] {
            assert_eq!(utc_date(secs), date);
        }
    }

    #[test]
    fn utc_date_time_formats() {
        assert_eq!(utc_date_time(0), "1 Jan 1970 00:00");
        assert_eq!(utc_date_time(31_586_520), "1 Jan 1971 14:02");
    }

    #[test]
    fn notes_follow_the_scene() {
        let record = registration_record(true);
        let mut scene = two_cloud_scene();
        assert!(record.notes(&scene, &[]).is_empty());

        let original = scene.clouds[1].view.transform;
        let mut moved = original;
        moved.translation.x += 0.001;
        scene.set_transform(key(2), moved).unwrap();
        assert_eq!(
            record.notes(&scene, &[]),
            ["Not current: the transform changed since"]
        );

        scene.set_transform(key(2), original).unwrap();
        let mut moved = scene.clouds[0].view.transform;
        moved.translation.x += 0.001;
        scene.set_transform(key(1), moved).unwrap();
        assert_eq!(
            record.notes(&scene, &[]),
            ["cloud 1 moved after this alignment"]
        );

        scene.remove_cloud(key(1));
        assert_eq!(
            record.notes(&scene, &[]),
            ["cloud 1 was removed after this alignment"]
        );
    }

    #[test]
    fn notes_skip_unresolved_targets() {
        let record = registration_record(true);
        let mut scene = two_cloud_scene();
        scene.remove_cloud(key(record.target.id));
        let text = format!("{} was removed after this alignment", record.target.name);
        assert_eq!(record.notes(&scene, &[]), [text]);
        assert!(record.notes(&scene, &[record.target.id]).is_empty());
    }

    #[test]
    fn region_text_names_a_turned_box() {
        let mut record = registration_record(true);
        let mut clip = CloudClip {
            min: [0.0; 3],
            max: [1.0; 3],
            keep_inside: true,
            yaw: 0.0,
        };
        record.setup.region.clip = Some(clip);
        let plain = region_text(&record);
        assert!(
            plain.ends_with("max 1.000 1.000 1.000, keeping inside."),
            "{plain}"
        );
        clip.yaw = 0.5;
        record.setup.region.clip = Some(clip);
        let text = region_text(&record);
        assert!(text.contains(", turned 28.6°, keeping inside."), "{text}");
    }

    #[test]
    fn texts_follow_the_record() {
        let refined = registration_record(true);
        assert_eq!(refined.applied, Which::Refined);
        let refinement = refined.refinement.as_ref().unwrap();
        let sigma = refinement.sigma[6].unwrap() * refined.result.scale / refinement.refined.scale;
        let headline = refined.headline();
        assert!(
            headline.starts_with("Aligned to cloud 1 · 12 Dec 2026 · score "),
            "{headline}"
        );
        assert!(headline.contains(" mm · scale "), "{headline}");
        assert!(
            headline.ends_with(&format!(" ± {sigma:.4}")),
            "{headline} {sigma}"
        );
        let source = refined.source_line();
        assert!(
            source.starts_with("Registered to cloud 1, score "),
            "{source}"
        );
        assert!(source.ends_with(", see registration report #4"), "{source}");

        let skipped = registration_record(false);
        assert!(skipped.metric_text().starts_with("pair RMSE "));
        assert!(!skipped.headline().contains('±'));
    }

    #[test]
    fn reloaded_transform_stays_current() {
        let mut t = Transform {
            translation: DVec3::new(1e6, 2e6, 50.0),
            rotation: DQuat::from_axis_angle(DVec3::new(1.0, 2.0, 3.0).normalize(), 0.7),
            pivot: DVec3::new(10.5, -3.25, 7.0),
            scale: 1.0127,
        };
        // Un-normalised, as a transform that was only ever in memory.
        t.rotation *= 1.0 + 1e-15;
        let mut record = registration_record(true);
        record.result = TransformDto::from(&t);
        assert!(record.is_current(&t));
        let saved = Transform::from(&TransformDto::from(&t));
        let reloaded = Transform::from(&TransformDto::from(&saved));
        assert!(record.is_current(&reloaded));
        let mut moved = reloaded;
        moved.translation.z += 0.001;
        assert!(!record.is_current(&moved));
        let pivot_only = crate::scene::move_pivot(reloaded, DVec3::new(-700.0, 80.0, 0.5));
        assert!(record.is_current(&pivot_only));
    }

    fn file<'a>(files: &'a [(String, String)], name: &str) -> &'a str {
        let names: Vec<_> = files.iter().map(|f| &f.0).collect();
        &files
            .iter()
            .find(|f| f.0 == name)
            .unwrap_or_else(|| panic!("no {name} in {names:?}"))
            .1
    }

    #[test]
    fn csv_headers_match_the_spec() {
        let files = report(&registration_record(true)).files();
        for (name, header) in [
            ("iterations.csv", "level,iteration,h_m,threshold_m,correspondences,moving_samples,rmse_m,overlap_fraction,rotation_step_deg,translation_step_m,scale"),
            ("pairs.csv", "pair,target_x_m,target_y_m,target_z_m,moving_x_m,moving_y_m,moving_z_m,precision_m,error_pairs_m,error_refined_m"),
            ("histogram.csv", "bin_low_m,bin_high_m,count_pairs,count_refined"),
            ("summary.csv", "metric,unit,pairs,refined,sigma,definition"),
            ("sampling.csv", "level,cloud,octree_levels,h_m,points_read,points_kept"),
        ] {
            assert_eq!(file(&files, name).lines().next(), Some(header), "{name}");
        }
        assert_eq!(file(&files, "histogram.csv").lines().count(), 64);
    }

    #[test]
    fn report_lists_automatic_passes() {
        let mut record = registration_record(true);
        let pass = |max_start| cirrus_core::register::PassRecord {
            max_start,
            sample: 200_000,
            estimate_scale: false,
            moving_points: 10,
            target_points: 20,
            score_before: 0.3,
            score_after: 0.01,
            rmse: 0.01,
            overlap: 0.3,
            kept: true,
            refusal: None,
            seconds: 1.5,
        };
        record.refinement.as_mut().unwrap().passes = vec![pass(2.0), pass(0.2)];
        let files = report(&record).files();
        assert!(file(&files, "report.md").contains("Automatic passes"));
        assert_eq!(file(&files, "passes.csv").trim().lines().count(), 3);
    }

    #[test]
    fn report_follows_the_spec_order() {
        let files = report(&registration_record(true)).files();
        let md = file(&files, "report.md");
        assert!(
            md.starts_with("# Registration — cloud 2 to cloud 1\n"),
            "{md}"
        );
        assert!(md.contains("- Date: 12 Dec 2026 14:03 UTC"));
        assert!(md.contains("- Record: #4"));
        assert!(md.contains("- Seed: 24301 (splitmix64)"));
        let mut from = 0;
        for heading in [
            "## Result",
            "## Inputs",
            "## Method",
            "## Quality",
            "## Reproducibility",
        ] {
            let at = md[from..]
                .find(&format!("\n{heading}\n"))
                .unwrap_or_else(|| panic!("{heading} missing or out of order"));
            from += at + heading.len();
        }
        for name in [
            "chart-1-convergence.svg",
            "chart-2-overlap.svg",
            "chart-3-residuals.svg",
            "chart-4-pairs.svg",
            "chart-5-scale.svg",
        ] {
            file(&files, name);
            assert!(md.contains(&format!("]({name})")), "{name}");
        }
        for citation in &CITATIONS {
            assert_eq!(md.matches(citation.title).count(), 1, "{}", citation.title);
        }
        assert!(md.contains("Applied: refined result."));
        assert!(md.contains("Refine passed the never-worse check: score "));
        assert!(md.contains("Timings:\n\n- "));
        assert!(
            md.contains("Re-running with these inputs and parameters gives the same transform.")
        );
    }

    #[test]
    fn charts_follow_the_record() {
        let record = registration_record(true);
        let refinement = record.refinement.as_ref().unwrap();
        let all = charts(&record.setup, Some(refinement));
        let titles: Vec<_> = all.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Convergence", "Overlap", "Residuals", "Pairs", "Scale"]
        );
        for chart in &all {
            let finite = chart.series.iter().flat_map(|s| &s.points);
            assert!(finite.flatten().all(|v| v.is_finite()), "{}", chart.title);
        }

        assert_eq!(all[0].series[0].points.len(), refinement.log.len());
        let levels: HashSet<_> = refinement
            .log
            .iter()
            .map(|row| (row.level, row.scale_estimated))
            .collect();
        assert_eq!(all[0].markers.as_ref().unwrap().1.len(), levels.len());
        assert_eq!(all[0].markers.as_ref().unwrap().1[0], 1.0);
        assert_eq!(all[1].markers, all[0].markers);

        assert_eq!(all[2].series.len(), 2);
        assert!(all[2].series.iter().all(|s| s.points.len() == 62));
        let d_final = refinement.d_final * 1000.0;
        assert_eq!(all[2].markers.as_ref().unwrap().1, [-d_final, d_final]);

        let pair_x: Vec<_> = all[3].series[0].points.iter().map(|p| p[0]).collect();
        assert_eq!(pair_x, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(all[3].series.len(), 3);

        let mut unscaled = refinement.clone();
        unscaled.scale = None;
        assert_eq!(charts(&record.setup, Some(&unscaled)).len(), 4);
        let pairs_only = charts(&record.setup, None);
        assert_eq!(pairs_only.len(), 1);
        assert_eq!(pairs_only[0].series.len(), 2);
    }

    #[test]
    fn charts_skip_pairs_without_anchors() {
        let mut record = registration_record(true);
        record.setup.pairs.clear();
        record.setup.start.errors.clear();
        let refinement = record.refinement.as_ref();
        let all = charts(&record.setup, refinement);
        let titles: Vec<_> = all.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Convergence", "Overlap", "Residuals", "Scale"]);
        assert_eq!(all[2].series[0].name, "Before");
        assert!(charts(&record.setup, None).is_empty());
    }

    #[test]
    fn method_names_the_start() {
        let pairs = method_text(&registration_record(true));
        assert!(pairs.contains("Point pairs. The transform"));
        assert!(!pairs.contains("Start. The fine alignment"));

        let mut record = registration_record(true);
        record.setup.start.transform = Similarity::IDENTITY;
        let held = method_text(&record);
        assert!(held.contains(
            "Start. The fine alignment started from cloud 2's transform at the time, holding 4 picked pairs from its point-pair alignment as weighted anchors."
        ));
        assert!(!held.contains("Point pairs. The transform"));

        record.setup.pairs.clear();
        let none = method_text(&record);
        assert!(none.contains("at the time, with no anchors."));
        assert!(!none.contains("Point pairs. The transform"));
        assert!(!none.contains("pair"), "{none}");
        let files = report(&record).files();
        let md = file(&files, "report.md");
        assert!(md.contains("Applied: refined result.") || md.contains("Applied: start result."));
        let summary = file(&files, "summary.csv");
        assert!(!summary.contains("pair"), "{summary}");
    }

    #[test]
    fn convergence_is_the_first_report_chart() {
        let record = registration_record(true);
        let refinement = record.refinement.as_ref().unwrap();
        assert_eq!(
            charts(&record.setup, Some(refinement))[0],
            convergence(&refinement.log)
        );
    }

    #[test]
    fn scale_chart_draws_the_bound_only_when_hit() {
        let record = registration_record(true);
        let mut refinement = record.refinement.clone().unwrap();
        let chart = |r: &Refinement| charts(&record.setup, Some(r)).pop().unwrap();
        let set = |r: &mut Refinement, hit, estimate| {
            let report = r.scale.as_mut().unwrap();
            (
                report.bound_hit,
                report.pair_scale,
                report.bound,
                report.estimate,
            ) = (hit, 1.0, 0.02, estimate);
        };
        set(&mut refinement, false, 1.015);
        assert_eq!(chart(&refinement).series.len(), 1);

        for (estimate, bound) in [(1.015, 1.02), (0.99, 0.98)] {
            set(&mut refinement, true, estimate);
            let chart = chart(&refinement);
            assert_eq!(chart.series[1].name, "Bound");
            let (line, dashed) = (&chart.series[0].points, &chart.series[1].points);
            assert_eq!(dashed.len(), 2);
            assert!(dashed.iter().all(|p| (p[1] - bound).abs() < 1e-12));
            assert_eq!(dashed[0][0], line[0][0]);
            assert_eq!(dashed[1][0], line[line.len() - 1][0]);
        }
    }

    #[test]
    fn skipped_refine_reports_pairs_only() {
        let files = report(&registration_record(false)).files();
        let names: Vec<_> = files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(
            names,
            [
                "report.md",
                "chart-1-pairs.svg",
                "pairs.csv",
                "parameters.csv",
                "summary.csv"
            ]
        );
        let md = file(&files, "report.md");
        assert!(md.contains("Applied: pair result."));
        assert!(md.contains("Refine was skipped; the pair result was applied."));
        assert!(md.contains(CITATIONS[0].title) && md.contains(CITATIONS[1].title));
        assert!(!md.contains(CITATIONS[2].title));
        assert!(!md.contains("Timings:"));
        assert!(file(&files, "pairs.csv")
            .lines()
            .nth(1)
            .unwrap()
            .ends_with(','));
        let metrics: Vec<_> = file(&files, "summary.csv")
            .lines()
            .skip(1)
            .map(|line| line.split(',').next().unwrap())
            .collect();
        assert_eq!(metrics, ["pair_rmse", "scale"]);
    }

    #[test]
    fn rejected_refine_says_so() {
        let mut record = registration_record(true);
        record.applied = Which::Pairs;
        record.refinement.as_mut().unwrap().offered = Which::Pairs;
        let files = report(&record).files();
        let md = file(&files, "report.md");
        assert!(md.contains("Applied: pair result."));
        assert!(md.lines().any(|line| line
            .starts_with("Refine did not pass the never-worse check: score ")
            && line.ends_with(" mm). The alignment it started from was kept.")));
        assert!(!md.contains("Refine passed"));
    }

    #[test]
    fn world_matrix_maps_source_coordinates() {
        let mut record = registration_record(true);
        record.moving.offset = [10.0, 20.0, 30.0];
        let t = Transform {
            translation: DVec3::new(1.5, -2.0, 0.25),
            rotation: DQuat::from_axis_angle(DVec3::new(1.0, 2.0, 3.0).normalize(), 0.7),
            pivot: DVec3::new(4.0, 5.0, 6.0),
            scale: 1.0127,
        };
        record.result = TransformDto::from(&t);
        let files = report(&record).files();
        let md = file(&files, "report.md");
        let label = "World matrix, source coordinates of cloud 2 to world:\n\n```text\n";
        let block = md.split(label).nth(1).expect(label);
        let m: Vec<Vec<f64>> = block
            .lines()
            .take(4)
            .map(|row| row.split(' ').map(|v| v.parse().unwrap()).collect())
            .collect();
        let source = DVec3::new(12.0, 21.5, 33.0);
        let want = t.local_to_world(
            source - DVec3::from_array(record.moving.offset),
            DVec3::from_array(record.moving.offset),
        );
        for (r, want) in m.iter().zip(want.to_array()) {
            let got = r[0] * source.x + r[1] * source.y + r[2] * source.z + r[3];
            assert!((got - want).abs() < 1e-7, "{got} {want}");
        }
        assert_eq!(m[3], [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn registration_report_regenerates_from_a_saved_scene() {
        let record = registration_record(true);
        let dir = tempfile::tempdir().unwrap();
        let mut scene = two_cloud_scene();
        for cloud in &mut scene.clouds {
            cloud.original_input = dir.path().join("scan.las");
            cloud.output_path = dir.path().join("scan.octree");
        }
        scene.registrations.push(record.clone());
        let path = dir.path().join("scene.cirrus-scene");
        save_to(
            &path,
            snapshot(
                &scene,
                &[],
                EdlSettings::default(),
                &Default::default(),
                &Default::default(),
            ),
        )
        .unwrap();
        let loaded = open_from(&path).unwrap();
        assert_eq!(loaded.registrations.len(), 1);
        assert_eq!(
            report(&loaded.registrations[0]).files(),
            report(&record).files()
        );
    }
}
