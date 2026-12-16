//! Automatic Fine align: wide to tight passes, each on the part both clouds
//! share.

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use super::align::{overlap_box, refine_about, Params, Refinement, ResidualField, Setup, Stop};
use super::linalg::{invert_similarity, transform_point};
use super::pairs::{pair_errors, rms};
use super::quality::{matched_rms, quality};
use super::sample::{box_through, load, sample_level, CloudInput, CloudPoints, Event};
use super::{PairSolve, Region, Similarity, Vec3, Which};
use crate::{Aabb, CancelToken, Error, Result};

/// Start distance in metres and samples of each pass.
const LADDER: [(f64, u64); 3] = [(2.0, 200_000), (0.5, 500_000), (0.2, 1_000_000)];
const SAMPLE_MAX: u64 = 2_000_000;
/// A pass may not leave less than this part of the overlap it started with.
pub(super) const KEEP_OVERLAP: f64 = 0.9;
/// Noise allowed in the matched RMS of a pass that changes next to nothing.
pub(super) const WORSE: f64 = 1.01;

/// One pass of the automatic mode, as run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PassRecord {
    pub max_start: f64,
    pub sample: u64,
    pub estimate_scale: bool,
    /// Points of the shared part.
    pub moving_points: u64,
    pub target_points: u64,
    /// Metres, on the pass's own evaluation set.
    pub score_before: f64,
    pub score_after: f64,
    pub rmse: f64,
    pub overlap: f64,
    pub kept: bool,
    /// Why the pass was not kept.
    pub refusal: Option<String>,
    pub seconds: f64,
}

fn cell(p: Vec3, size: f64) -> [i64; 3] {
    p.map(|c| (c / size).floor() as i64)
}

/// The points of `cloud` whose cell, or one of the 26 around it, is in `other`.
fn near(cloud: &CloudPoints, world: &[Vec3], other: &HashSet<[i64; 3]>, size: f64) -> CloudPoints {
    let points = cloud
        .points
        .iter()
        .zip(world)
        .filter(|(_, &w)| {
            let c = cell(w, size);
            (0..27).any(|i| {
                other.contains(&[c[0] + i / 9 - 1, c[1] + i / 3 % 3 - 1, c[2] + i % 3 - 1])
            })
        })
        .map(|(&p, _)| p)
        .collect();
    CloudPoints {
        points,
        ..cloud.clone()
    }
}

/// Of each cloud, the points within about `radius` of the other one, the moving
/// cloud placed by `estimate`; with the world box of the target's share.
fn shared(
    moving: &CloudPoints,
    target: &CloudPoints,
    estimate: &Similarity,
    radius: f64,
) -> (CloudPoints, CloudPoints, Option<Aabb>) {
    let size = radius.max(2.0 * moving.spacing.max(target.spacing));
    let placed: Vec<Vec3> = moving
        .points
        .iter()
        .map(|&p| estimate.apply(transform_point(&moving.local_to_world, p)))
        .collect();
    let fixed: Vec<Vec3> = target
        .points
        .iter()
        .map(|&p| transform_point(&target.local_to_world, p))
        .collect();
    let cells = |world: &[Vec3]| world.iter().map(|&w| cell(w, size)).collect::<HashSet<_>>();
    let m = near(moving, &placed, &cells(&fixed), size);
    let t = near(target, &fixed, &cells(&placed), size);
    let area = t
        .points
        .iter()
        .map(|&p| transform_point(&target.local_to_world, p))
        .fold(None, |b: Option<Aabb>, p| {
            let b = b.unwrap_or(Aabb::new(p, p));
            Some(Aabb::new(
                std::array::from_fn(|a| b.min[a].min(p[a])),
                std::array::from_fn(|a| b.max[a].max(p[a])),
            ))
        });
    (m, t, area)
}

/// The setup of one pass: `setup` from `estimate` with `params`.
fn pass_setup(setup: &Setup, estimate: Similarity, params: Params) -> Setup {
    let errors = pair_errors(&estimate, &setup.pairs);
    Setup {
        region: setup.region.clone(),
        pairs: setup.pairs.clone(),
        start: PairSolve {
            transform: estimate,
            rmse: rms(&errors),
            errors,
            ..setup.start.clone()
        },
        params,
    }
}

struct Chosen {
    refinement: Refinement,
    field: ResidualField,
    moving: CloudPoints,
    target_to_world: [[f64; 4]; 4],
}

/// The finest spacing a run sampled.
fn finest(refinement: &Refinement) -> f64 {
    refinement.sampling.last().map_or(0.0, |s| s.h)
}

/// The finest samples of the moving cloud at `estimate`, back in the frame
/// transforms apply to.
fn evaluation(
    moving: &CloudPoints,
    estimate: &Similarity,
    target_to_world: &[[f64; 4]; 4],
    region: &Region,
    h: f64,
) -> Vec<Vec3> {
    if h <= 0.0 {
        return Vec::new();
    }
    let back = invert_similarity(&estimate.matrix());
    sample_level(moving, estimate, target_to_world, region, h)
        .into_iter()
        .map(|w| transform_point(&back, w))
        .collect()
}

/// Runs the ladder. With `estimate_scale` only the last pass frees the scale,
/// but a refused pass is repeated with it free, as a wrong scale may be why. A
/// pass short of overlap is repeated with twice the samples. A pass is kept
/// when the shared points fit no worse, the overlap holds and the pairs stay
/// put. The record is that of the last kept pass, or of the last one run, with
/// every pass listed and the start and the end scored on one evaluation set.
pub(super) fn refine_auto(
    moving: &CloudInput,
    target: &CloudInput,
    setup: &Setup,
    cancel: &CancelToken,
    on_event: &(dyn Fn(Event) + Sync),
) -> Result<(Refinement, ResidualField)> {
    let started = Instant::now();
    let base = &setup.params;
    let start = setup.start.transform;
    let mut estimate = start;
    let mut area: Option<Aabb> = None;
    let mut passes = Vec::new();
    let (mut kept, mut last) = (None, None);
    for (i, &(radius, sample)) in LADDER.iter().enumerate() {
        let radius = if i == 0 {
            radius.max(base.max_start)
        } else {
            radius
        };
        let mut sample = sample.max(base.sample);
        let mut scaled = base.estimate_scale && i + 1 == LADDER.len();
        loop {
            let pass_started = Instant::now();
            let params = Params {
                auto: false,
                max_start: radius,
                sample,
                estimate_scale: scaled,
                ..base.clone()
            };
            let run = pass_setup(setup, estimate, params);
            let world =
                area.map_or_else(|| overlap_box(moving, target, &run), |a| a.expanded(radius));
            // The moving cloud is read in its own frame.
            let back = invert_similarity(&estimate.matrix());
            let a = load(
                moving,
                &box_through(&back, &world),
                sample,
                cancel,
                on_event,
            )?;
            let b = load(target, &world, sample, cancel, on_event)?;
            if cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let (mut m, mut t, found) = shared(&a, &b, &estimate, radius);
            if found.is_some() {
                area = found;
            } else {
                // Nothing shared: the run on everything loaded says so.
                (m, t) = (a, b);
            }
            let (refinement, field) = refine_about(&m, &t, &run, start.scale, cancel, on_event)?;
            let (before, after) = (&refinement.quality_pairs, &refinement.quality_refined);
            // Judged on the points both ends match: with partial coverage the
            // unmatched ones outweigh everything else in the score.
            let h = finest(&refinement);
            let e = evaluation(&m, &estimate, &t.local_to_world, &setup.region, h);
            let (was, now) = matched_rms(&field, &e, &estimate, &refinement.refined);
            let refusal = if refinement.log.is_empty() {
                Some("Too little overlap to move the cloud.".to_string())
            } else if now > WORSE * was {
                Some("The fit of the shared points got worse.".to_string())
            } else if after.overlap < KEEP_OVERLAP * before.overlap {
                Some("The overlap fell.".to_string())
            } else if after.pair_rmse > before.pair_rmse.max(refinement.pair_slack) {
                Some("The pairs moved more than their pick precision.".to_string())
            } else {
                None
            };
            let keep = refusal.is_none();
            let starved = refinement
                .levels
                .iter()
                .any(|l| l.stop == Stop::TooLittleOverlap);
            passes.push(PassRecord {
                max_start: radius,
                sample,
                estimate_scale: run.params.estimate_scale,
                moving_points: m.points.len() as u64,
                target_points: t.points.len() as u64,
                score_before: was,
                score_after: now,
                rmse: after.rmse,
                overlap: after.overlap,
                kept: keep,
                refusal,
                seconds: pass_started.elapsed().as_secs_f64(),
            });
            let chosen = Chosen {
                refinement,
                field,
                moving: m,
                target_to_world: t.local_to_world,
            };
            if keep {
                estimate = chosen.refinement.refined;
                kept = Some(chosen);
            } else {
                last = Some(chosen);
                if base.estimate_scale && !scaled {
                    scaled = true;
                    continue;
                }
                if starved && sample < SAMPLE_MAX {
                    sample = (2 * sample).min(SAMPLE_MAX);
                    continue;
                }
            }
            break;
        }
    }

    let improved = kept.is_some();
    let Some(chosen) = kept.or(last) else {
        return Err(Error::Invalid("No pass ran.".to_string()));
    };
    let mut refinement = chosen.refinement;
    refinement.pair_result = start;
    if improved {
        refinement.refined = estimate;
        refinement.offered = Which::Refined;
        // The guard of one pass may have refused what the shared points accept.
        if let Some(refused) = refinement.refusal.take() {
            refinement.warnings.retain(|w| *w != refused);
        }
        let e = evaluation(
            &chosen.moving,
            &estimate,
            &chosen.target_to_world,
            &setup.region,
            finest(&refinement),
        );
        let score = |t| quality(&chosen.field, &e, t, refinement.d_final, &setup.pairs);
        (refinement.quality_pairs, refinement.quality_refined) = (score(&start), score(&estimate));
    } else if refinement.refusal.is_none() {
        refinement.offered = Which::Pairs;
        refinement.refusal =
            Some("No pass improved the fit. Keeping the current alignment.".into());
        refinement.warnings.extend(refinement.refusal.clone());
    }
    // Without the widest pass the others start from a poorer fit and may
    // settle in the wrong place.
    let first = &passes[0];
    let widest_lost = !passes
        .iter()
        .any(|p| p.kept && p.max_start == first.max_start);
    if let (true, true, Some(why)) = (base.estimate_scale && improved, widest_lost, &first.refusal)
    {
        refinement.warnings.push(format!(
            "The first pass was refused: {why} Check the scale and position against the pairs."
        ));
    }
    if base.estimate_scale && improved {
        refinement.warnings.extend(scale_not_run(&passes));
    }
    for (n, pass) in passes.iter().enumerate() {
        refinement
            .timings
            .push((format!("pass {}", n + 1), pass.seconds));
    }
    refinement
        .timings
        .push(("total".to_string(), started.elapsed().as_secs_f64()));
    refinement.passes = passes;
    Ok((refinement, chosen.field))
}

/// Says so when every pass that left the scale free was thrown away.
fn scale_not_run(passes: &[PassRecord]) -> Option<String> {
    if passes.iter().any(|p| p.kept && p.estimate_scale) {
        return None;
    }
    let why = passes
        .iter()
        .rev()
        .find(|p| p.estimate_scale)?
        .refusal
        .as_deref()?;
    Some(format!("The scale was not changed: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_scale_pass_is_reported() {
        let pass = |estimate_scale, kept: bool| PassRecord {
            max_start: 1.0,
            sample: 1,
            estimate_scale,
            moving_points: 0,
            target_points: 0,
            score_before: 0.0,
            score_after: 0.0,
            rmse: 0.0,
            overlap: 0.0,
            kept,
            refusal: (!kept).then(|| "The overlap fell.".to_string()),
            seconds: 0.0,
        };
        assert_eq!(
            scale_not_run(&[pass(false, true), pass(true, false)]).as_deref(),
            Some("The scale was not changed: The overlap fell.")
        );
        assert_eq!(scale_not_run(&[pass(true, true), pass(true, false)]), None);
    }

    fn line(from: f64, to: f64) -> CloudPoints {
        CloudPoints {
            local_to_world: Similarity::IDENTITY.matrix(),
            spacing: 0.1,
            levels_read: 1,
            points: (0..)
                .map(|i| [from + 0.1 * f64::from(i), 0.0, 0.0])
                .take_while(|p| p[0] <= to)
                .collect(),
        }
    }

    #[test]
    fn shared_keeps_only_points_near_the_other_cloud() {
        let shift = Similarity {
            translation: [8.0, 0.0, 0.0],
            ..Similarity::IDENTITY
        };
        // The moving cloud lands on 8..18; the target covers 0..10.
        let (m, t, area) = shared(&line(0.0, 10.0), &line(0.0, 10.0), &shift, 0.5);
        assert!(m.points.iter().all(|p| p[0] + 8.0 < 11.1), "{:?}", m.points);
        assert!(t.points.iter().all(|p| p[0] > 6.9), "{:?}", t.points);
        assert!(!m.points.is_empty() && !t.points.is_empty());
        assert!(area.unwrap().min[0] > 6.9);
        let far = Similarity {
            translation: [100.0, 0.0, 0.0],
            ..Similarity::IDENTITY
        };
        let (m, t, area) = shared(&line(0.0, 10.0), &line(0.0, 10.0), &far, 0.5);
        assert!(m.points.is_empty() && t.points.is_empty() && area.is_none());
    }
}
