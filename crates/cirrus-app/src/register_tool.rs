//! The registration session: the two clouds, the picked pairs and the options,
//! with the pair solve computed on demand and a refinement kept only while it
//! still describes them. No UI; the panel and the refine job sit on top.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cirrus_core::edits::{ClassIndex, CloudClip, LayerKind, SelectOp};
use cirrus_core::register::{
    refine, solve_pairs, CloudInput, Event, IterationRow, Pair, PairOptions, PairSolve, Params,
    Refinement, Region, ResidualField, Setup, Similarity, Which,
};
use cirrus_core::{Aabb, CancelToken, Error, NodeData, Octree};
use cirrus_render::{Camera, CloudKey, CloudView, ColorMode, PointRef, Transform};
use glam::{DQuat, DVec3};

use crate::edits::{eligible_mask, EditStack};
use crate::export::local_to_world;
use crate::registration::{PickRef, RecordCloud, RegistrationRecord, DRAFT};
use crate::scene::{transformed_bounds, CloudState, Scene};
use crate::scene_file::TransformDto;
use crate::theme::{MUTED, PAIR_COLOURS, SKY, TINT_MOVING, TINT_TARGET};
use crate::transform_steps::StepSource;
use crate::viewport::PickMark;

/// Later estimates of a running refine wait this long to reach the preview.
const LIVE_EVERY: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Clouds,
    Pairs,
    Region,
    Refine,
    Review,
}

impl Step {
    pub const ALL: [Step; 5] = [
        Step::Clouds,
        Step::Pairs,
        Step::Region,
        Step::Refine,
        Step::Review,
    ];

    /// The step bar's text.
    pub fn label(self) -> &'static str {
        match self {
            Step::Clouds => "Clouds",
            Step::Pairs => "Pairs",
            Step::Region => "Region (optional)",
            Step::Refine => "Refine",
            Step::Review => "Review",
        }
    }
}

/// Which tool the session serves: Align by pairs or Fine align (ICP).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pairs,
    Fine,
}

/// Which clouds of the pair the viewport draws. Align by pairs has `Split`
/// (target left, moving right) and `Both` (its Overlay); Fine align the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    Both,
    Target,
    Moving,
    Split,
}

/// Frames `to` on `centre` with the view direction and zoom of `from`.
pub fn copy_view(from: &Camera, to: &mut Camera, centre: DVec3) {
    *to = Camera {
        target: centre,
        ..from.clone()
    };
}

/// The pixel size of one half of a split `viewport`.
pub fn half(viewport: [u32; 2]) -> [u32; 2] {
    [(viewport[0] / 2).max(1), viewport[1]]
}

/// A picked point and its precision: half the node's drawn spacing, metres.
#[derive(Clone, Debug)]
pub struct Pick {
    pub at: PickRef,
    pub sigma: f64,
}

/// One pair under construction; only the last pair may be incomplete.
#[derive(Clone, Debug, Default)]
pub struct PairPicks {
    pub target: Option<Pick>,
    pub moving: Option<Pick>,
    /// Left out of the solve and the record.
    pub disabled: bool,
}

impl PairPicks {
    fn incomplete(&self) -> bool {
        self.target.is_none() || self.moving.is_none()
    }

    fn slot(&mut self, target: bool) -> &mut Option<Pick> {
        if target {
            &mut self.target
        } else {
            &mut self.moving
        }
    }
}

pub struct Session {
    pub kind: Kind,
    /// Persistent cloud IDs.
    pub moving: u64,
    pub target: u64,
    pub step: Step,
    /// The furthest step reached; steps up to it can be revisited.
    pub furthest: Step,
    pub pairs: Vec<PairPicks>,
    pub selected: Option<usize>,
    pub params: Params,
    pub use_selection: bool,
    pub use_clip: bool,
    /// Fine align holds the cloud's point-pair alignment as anchors.
    pub anchors: bool,
    pub preview: bool,
    /// The last refinement with the setup and eligibility it ran on.
    pub refinement: Option<(Setup, Eligibility, Refinement)>,
    pub which: Which,
    /// Review colours the moving cloud by residual while the map can show.
    pub residual_map: bool,
    /// The last refinement's residual field, kept with it.
    residuals: Option<Arc<ResidualField>>,
    job: Option<RefineJob>,
    /// The setup and eligibility the running job was started with.
    run_setup: Option<Setup>,
    run_eligibility: Option<Eligibility>,
    /// When `live` last took an estimate.
    live_at: Option<Instant>,
    /// The latest estimate of the running job, throttled for the preview.
    pub live: Option<Similarity>,
    pub last_row: Option<IterationRow>,
    /// Every row of the running job; kept after a cancel or failure.
    pub log: Vec<IterationRow>,
    /// Points read so far out of the points to read.
    pub read: Option<(u64, u64)>,
    pub show: Show,
    pub tint: bool,
    /// The camera last used in each `Show` mode.
    cameras: [Option<Camera>; 4],
    /// The moving cloud's camera in `Split`; `None` until both halves fit.
    pub right: Option<Camera>,
    /// Names of the pair clouds seen, for the message when one closes.
    names: HashMap<u64, String>,
}

/// The residual map of the moving cloud: the field at the shown result.
pub struct ResidualMap {
    pub cloud: CloudKey,
    pub shown: Similarity,
    /// The colour ramp's limit, metres.
    pub limit: f64,
    /// The moving cloud's local frame to world, at `shown`.
    pub local_to_world: [[f64; 4]; 4],
    pub field: Arc<ResidualField>,
}

fn clip_of(c: &CloudState) -> Option<CloudClip> {
    c.view
        .clip
        .filter(|clip| clip.active)
        .map(|clip| clip.cloud_clip())
}

/// What, besides the `Setup`, decides which points sample a refine (spec 8.3):
/// the visible classes and, for the moving and the target cloud, the clip box
/// and the active edit layers.
#[derive(Clone, Debug, PartialEq)]
pub struct Eligibility {
    visible: Vec<ClassIndex>,
    clips: [Option<CloudClip>; 2],
    layers: [Vec<(u64, bool)>; 2],
    /// Moving and target as they are now: Fine align starts from them.
    transforms: [Option<Transform>; 2],
}

/// One cloud for the refine thread: what `CloudInput` needs, owned.
pub struct RefineInput {
    pub octree: Arc<Octree>,
    pub local_to_world: [[f64; 4]; 4],
    /// Persistent cloud ID, for the effective classes.
    pub cloud: u64,
    pub visible: HashSet<ClassIndex>,
    pub clip: Option<CloudClip>,
}

#[derive(Debug)]
pub enum RefineEvent {
    Progress(Event),
    Finished(Box<Refinement>, Arc<ResidualField>),
    Failed(String),
    Cancelled,
}

/// A running refine. Dropping it cancels the run and waits for the thread.
pub struct RefineJob {
    cancel: CancelToken,
    events: Receiver<RefineEvent>,
    thread: Option<JoinHandle<()>>,
    /// A final event was polled.
    ended: bool,
}

impl RefineJob {
    /// Starts the refine on its own thread; `wake` runs after every event.
    pub fn start(
        moving: RefineInput,
        target: RefineInput,
        setup: Setup,
        stack: EditStack,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<RefineJob, String> {
        let cancel = CancelToken::new(AtomicBool::new(false));
        let (tx, events) = mpsc::channel();
        let thread_cancel = cancel.clone();
        let thread = std::thread::Builder::new()
            .name("register".to_owned())
            .spawn(move || {
                let send = |event| {
                    let _ = tx.send(event);
                    wake();
                };
                let moving_eligible = |node: &str, data: &NodeData| {
                    eligible_mask(
                        &stack,
                        moving.cloud,
                        &moving.visible,
                        moving.clip,
                        node,
                        data,
                    )
                };
                let target_eligible = |node: &str, data: &NodeData| {
                    eligible_mask(
                        &stack,
                        target.cloud,
                        &target.visible,
                        target.clip,
                        node,
                        data,
                    )
                };
                let result = refine(
                    &CloudInput {
                        octree: &moving.octree,
                        local_to_world: moving.local_to_world,
                        eligible: &moving_eligible,
                    },
                    &CloudInput {
                        octree: &target.octree,
                        local_to_world: target.local_to_world,
                        eligible: &target_eligible,
                    },
                    &setup,
                    &thread_cancel,
                    &|event| send(RefineEvent::Progress(event)),
                );
                send(match result {
                    Ok((refinement, field)) => {
                        RefineEvent::Finished(Box::new(refinement), Arc::new(field))
                    }
                    Err(Error::Cancelled) => RefineEvent::Cancelled,
                    Err(error) => RefineEvent::Failed(error.to_string()),
                });
            })
            .map_err(|error| error.to_string())?;
        Ok(RefineJob {
            cancel,
            events,
            thread: Some(thread),
            ended: false,
        })
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The events since the last call. A thread that died without a final
    /// event yields `Failed` once.
    pub fn poll(&mut self) -> Vec<RefineEvent> {
        let mut events = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(event) => {
                    self.ended |= !matches!(event, RefineEvent::Progress(_));
                    events.push(event);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if !std::mem::replace(&mut self.ended, true) {
                        events.push(RefineEvent::Failed(
                            "Refine stopped unexpectedly".to_owned(),
                        ));
                    }
                    break;
                }
            }
        }
        events
    }
}

impl Drop for RefineJob {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(crate) fn cloud(scene: &Scene, id: u64) -> Option<&CloudState> {
    scene.clouds.iter().find(|c| c.persistent_cloud_id == id)
}

/// A pick of `c` in world coordinates under the scene's transform.
pub(crate) fn world(c: &CloudState, pick: &Pick) -> [f64; 3] {
    let offset = DVec3::from_array(c.metadata.offset);
    c.view
        .transform
        .local_to_world(DVec3::from_array(pick.at.local), offset)
        .to_array()
}

impl Session {
    /// Target = the reference; moving = the selected cloud, else the first
    /// cloud without a current record, else the first. `None` below two clouds.
    pub fn new(scene: &Scene, kind: Kind) -> Option<Session> {
        let target = scene.reference_id().filter(|_| scene.clouds.len() > 1)?;
        let others: Vec<_> = scene
            .clouds
            .iter()
            .filter(|c| c.persistent_cloud_id != target)
            .collect();
        let current = |c: &CloudState| {
            scene
                .registrations
                .iter()
                .any(|r| r.moving.id == c.persistent_cloud_id && r.is_current(&c.view.transform))
        };
        let moving = scene
            .selected()
            .filter(|c| c.persistent_cloud_id != target)
            .or_else(|| others.iter().copied().find(|c| !current(c)))
            .or_else(|| others.first().copied())?
            .persistent_cloud_id;
        let names = [moving, target]
            .into_iter()
            .filter_map(|id| Some((id, cloud(scene, id)?.name.clone())))
            .collect();
        let first = match kind {
            Kind::Pairs => Step::Pairs,
            Kind::Fine => Step::Clouds,
        };
        Some(Session {
            kind,
            moving,
            target,
            step: first,
            furthest: first,
            pairs: Vec::new(),
            selected: None,
            params: Params::default(),
            use_selection: true,
            use_clip: false,
            anchors: true,
            preview: false,
            refinement: None,
            which: Which::Pairs,
            residual_map: true,
            residuals: None,
            job: None,
            run_setup: None,
            run_eligibility: None,
            live_at: None,
            live: None,
            last_row: None,
            log: Vec::new(),
            read: None,
            show: match kind {
                Kind::Pairs => Show::Split,
                Kind::Fine => Show::Both,
            },
            tint: true,
            cameras: Default::default(),
            right: None,
            names,
        })
    }

    /// The tool's steps, in order.
    pub fn steps(&self) -> &'static [Step] {
        match self.kind {
            Kind::Pairs => &[Step::Pairs],
            Kind::Fine => &[Step::Clouds, Step::Region, Step::Refine, Step::Review],
        }
    }

    /// Changing either cloud drops everything picked, computed or running
    /// for the old pair and starts over at the first step.
    pub fn set_clouds(&mut self, moving: u64, target: u64) {
        if (self.moving, self.target) != (moving, target) {
            self.moving = moving;
            self.target = target;
            self.step = self.steps()[0];
            self.furthest = self.step;
            self.pairs.clear();
            self.selected = None;
            self.preview = false;
            self.refinement = None;
            self.residuals = None;
            // Dropping the job cancels it and waits for its thread.
            self.job = None;
            self.run_setup = None;
            self.run_eligibility = None;
            self.log.clear();
            // The halves frame the new pair.
            self.right = None;
        }
    }

    /// The mode Tab switches to.
    pub fn next_show(&self) -> Show {
        match (self.kind, self.show) {
            (Kind::Pairs, Show::Split) => Show::Both,
            (Kind::Pairs, _) => Show::Split,
            (Kind::Fine, Show::Both) => Show::Target,
            (Kind::Fine, Show::Target) => Show::Moving,
            (Kind::Fine, _) => Show::Both,
        }
    }

    /// Stores the pick and returns its 1-based pair number. With a selected
    /// pair it replaces that pair's slot; else it fills or replaces the last
    /// incomplete pair's slot; else it starts a pair.
    pub fn pick(&mut self, scene: &Scene, point: &PointRef) -> Result<usize, String> {
        let (Some(target), Some(moving)) = (cloud(scene, self.target), cloud(scene, self.moving))
        else {
            return Err("That cloud is no longer open.".to_owned());
        };
        let on_target = point.cloud == target.key;
        if !on_target && point.cloud != moving.key {
            return Err(format!("Pick on {} or {}.", target.name, moving.name));
        }
        let pick = Pick {
            at: PickRef {
                node: point.node_name.clone(),
                record: point.record_index,
                local: point.local_position.to_array(),
            },
            sigma: pick_sigma(if on_target { target } else { moving }, &point.node_name),
        };
        let index = match self.selected.filter(|&i| i < self.pairs.len()) {
            Some(i) => i,
            None => {
                if !self.pairs.last().is_some_and(PairPicks::incomplete) {
                    self.pairs.push(PairPicks::default());
                }
                self.pairs.len() - 1
            }
        };
        *self.pairs[index].slot(on_target) = Some(pick);
        Ok(index + 1)
    }

    /// Drops an incomplete last pair.
    pub fn cancel_pick(&mut self) -> bool {
        let incomplete = self.pairs.last().is_some_and(PairPicks::incomplete);
        if incomplete {
            self.pairs.pop();
            self.selected = self.selected.filter(|&i| i < self.pairs.len());
        }
        incomplete
    }

    pub fn remove_selected(&mut self) -> bool {
        self.selected.take().is_some_and(|i| self.remove_pair(i))
    }

    /// Removes pair `index`; a selection stays on its pair.
    pub fn remove_pair(&mut self, index: usize) -> bool {
        if index >= self.pairs.len() {
            return false;
        }
        self.pairs.remove(index);
        self.selected = match self.selected {
            Some(i) if i == index => None,
            Some(i) if i > index => Some(i - 1),
            other => other,
        };
        true
    }

    /// No pairs, no selection, preview off.
    pub fn clear_pairs(&mut self) {
        self.pairs.clear();
        self.selected = None;
        self.preview = false;
    }

    /// The number of the incomplete last pair, whose match is awaited; none
    /// while a row is selected, since the next pick replaces that pair's slot.
    pub fn awaiting(&self) -> Option<usize> {
        self.pairs
            .last()
            .filter(|p| p.incomplete() && self.selected.is_none())
            .map(|_| self.pairs.len())
    }

    /// The record of the moving cloud's point-pair alignment to the target
    /// that Fine align can hold as anchors.
    pub fn anchor_record<'a>(&self, scene: &'a Scene) -> Option<&'a RegistrationRecord> {
        scene.registrations.iter().find(|r| {
            r.moving.id == self.moving
                && r.target.id == self.target
                && !r.picks.is_empty()
                && r.picks.len() == r.setup.pairs.len()
        })
    }

    /// The moving and target picks the solve and the record use: Align by
    /// pairs' enabled, complete pairs; Fine align's anchors, from the record
    /// of the cloud's point-pair alignment.
    fn picks(&self, scene: &Scene) -> Vec<(Pick, Pick)> {
        match self.kind {
            Kind::Pairs => self
                .pairs
                .iter()
                .filter(|p| !p.disabled)
                .filter_map(|p| Some((p.moving.clone()?, p.target.clone()?)))
                .collect(),
            Kind::Fine => self
                .anchor_record(scene)
                .filter(|_| self.anchors)
                .map(|r| {
                    r.picks
                        .iter()
                        .zip(&r.setup.pairs)
                        .map(|([m, t], pair)| {
                            (
                                Pick {
                                    at: m.clone(),
                                    sigma: pair.sigma_moving,
                                },
                                Pick {
                                    at: t.clone(),
                                    sigma: pair.sigma_target,
                                },
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// The picks in world coordinates under the scene's transforms.
    pub fn pairs(&self, scene: &Scene) -> Vec<Pair> {
        let (Some(moving), Some(target)) = (cloud(scene, self.moving), cloud(scene, self.target))
        else {
            return Vec::new();
        };
        self.picks(scene)
            .iter()
            .map(|(m, t)| Pair {
                moving: world(moving, m),
                target: world(target, t),
                sigma_moving: m.sigma,
                sigma_target: t.sigma,
            })
            .collect()
    }

    pub fn solve(&self, scene: &Scene) -> Result<PairSolve, String> {
        let options = PairOptions {
            keep_vertical: self.params.keep_vertical,
            estimate_scale: self.params.estimate_scale,
        };
        solve_pairs(&self.pairs(scene), options).map_err(|e| e.to_string())
    }

    /// What the refine starts from: Align by pairs' solve; for Fine align the
    /// moving cloud as it is, with how far its anchors sit from their targets.
    pub fn start(&self, scene: &Scene) -> Result<PairSolve, String> {
        if self.kind == Kind::Pairs {
            return self.solve(scene);
        }
        if cloud(scene, self.moving).is_none() || cloud(scene, self.target).is_none() {
            return Err("That cloud is no longer open.".to_owned());
        }
        let errors: Vec<f64> = self
            .pairs(scene)
            .iter()
            .map(|p| DVec3::from_array(p.moving).distance(DVec3::from_array(p.target)))
            .collect();
        let rmse = (errors.iter().map(|e| e * e).sum::<f64>() / errors.len().max(1) as f64).sqrt();
        Ok(PairSolve {
            transform: Similarity::IDENTITY,
            flagged: vec![false; errors.len()],
            errors,
            rmse,
            implied_tilt_deg: 0.0,
            implied_scale: 1.0,
        })
    }

    /// The target's pending selection and clip box, as chosen; none for
    /// Align by pairs.
    pub fn region(&self, scene: &Scene) -> Result<Region, String> {
        let mut region = Region::default();
        if self.kind == Kind::Pairs {
            return Ok(region);
        }
        if self.use_selection {
            if let Some((cloud, spec)) = scene.selection.and_then(|id| scene.edits.spec(id)) {
                if cloud == self.target {
                    region.ops = spec.ops;
                }
            }
        }
        let filter = |op: &SelectOp| {
            matches!(
                op,
                SelectOp::Add(LayerKind::Filter(_)) | SelectOp::Subtract(LayerKind::Filter(_))
            )
        };
        if region.ops.iter().any(filter) {
            return Err("A region takes lasso and plane shapes only.".to_owned());
        }
        if self.use_clip {
            region.clip = cloud(scene, self.target).and_then(clip_of);
        }
        Ok(region)
    }

    pub fn setup(&self, scene: &Scene) -> Result<Setup, String> {
        Ok(Setup {
            region: self.region(scene)?,
            pairs: self.pairs(scene),
            start: self.start(scene)?,
            params: self.params.clone(),
        })
    }

    pub fn eligibility(&self, scene: &Scene) -> Eligibility {
        let clouds = [self.moving, self.target];
        Eligibility {
            visible: scene.visible_classes(),
            clips: clouds.map(|id| cloud(scene, id).and_then(clip_of)),
            layers: clouds.map(|id| scene.edits.active(id)),
            transforms: clouds.map(|id| cloud(scene, id).map(|c| c.view.transform)),
        }
    }

    /// The refinement, while the setup and eligibility it ran on are still
    /// the current ones.
    pub fn refined(&self, scene: &Scene) -> Option<&Refinement> {
        let (setup, eligibility, refinement) = self.refinement.as_ref()?;
        (self.setup(scene).is_ok_and(|current| current == *setup)
            && self.eligibility(scene) == *eligibility)
            .then_some(refinement)
    }

    /// Stores a finished refinement and shows it in Review.
    pub fn finished(&mut self, setup: Setup, eligibility: Eligibility, refinement: Refinement) {
        self.which = refinement.offered;
        self.residuals = None;
        self.refinement = Some((setup, eligibility, refinement));
        self.go(Step::Review);
    }

    /// Starts refining the current setup on both clouds' octrees.
    pub fn run(
        &mut self,
        scene: &Scene,
        octrees: &HashMap<CloudKey, Arc<Octree>>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), String> {
        let visible: HashSet<_> = scene.visible_classes().into_iter().collect();
        let input = |id| -> Result<RefineInput, String> {
            let c = cloud(scene, id).ok_or("That cloud is no longer open.")?;
            let octree = octrees
                .get(&c.key)
                .ok_or_else(|| format!("{} is still loading", c.name))?;
            Ok(RefineInput {
                octree: Arc::clone(octree),
                local_to_world: local_to_world(&c.view.transform, c.metadata.offset),
                cloud: id,
                visible: visible.clone(),
                clip: clip_of(c),
            })
        };
        let (moving, target) = (input(self.moving)?, input(self.target)?);
        let setup = self.setup(scene)?;
        let job = RefineJob::start(moving, target, setup.clone(), scene.edits.clone(), wake)?;
        self.job = Some(job);
        self.run_setup = Some(setup);
        self.run_eligibility = Some(self.eligibility(scene));
        self.live_at = None;
        self.live = None;
        self.last_row = None;
        self.log.clear();
        self.read = None;
        Ok(())
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    pub fn cancel(&self) {
        if let Some(job) = &self.job {
            job.cancel();
        }
    }

    /// Takes the job's events: progress updates the fields, an end stores the
    /// result or returns the status to show, and clears the job's state.
    pub fn poll(&mut self, now: Instant) -> Option<String> {
        for event in self.job.as_mut()?.poll() {
            let status = match event {
                RefineEvent::Progress(Event::Read { done, total }) => {
                    self.read = Some((done, total));
                    continue;
                }
                RefineEvent::Progress(Event::Iteration(row, estimate)) => {
                    self.last_row = Some(row);
                    self.log.push(row);
                    if self
                        .live_at
                        .is_none_or(|at| now.saturating_duration_since(at) >= LIVE_EVERY)
                    {
                        self.live = Some(estimate);
                        self.live_at = Some(now);
                    }
                    continue;
                }
                RefineEvent::Finished(refinement, field) => {
                    self.log.clear();
                    if let (Some(setup), Some(eligibility)) =
                        (self.run_setup.take(), self.run_eligibility.take())
                    {
                        self.finished(setup, eligibility, *refinement);
                        self.residuals = Some(field);
                    }
                    None
                }
                RefineEvent::Cancelled => Some("Refine cancelled.".to_owned()),
                RefineEvent::Failed(error) => Some(format!("Refine failed: {error}")),
            };
            self.job = None;
            self.run_setup = None;
            self.run_eligibility = None;
            self.live_at = None;
            self.live = None;
            self.last_row = None;
            self.read = None;
            return status;
        }
        None
    }

    /// The fraction done and the job row's message while refining: reading
    /// fills the first 30 %, the levels the rest.
    pub fn progress(&self, _scene: &Scene) -> Option<(f32, String)> {
        let job = self.job.as_ref()?;
        let params = &self.run_setup.as_ref()?.params;
        let (fraction, message) = match (&self.last_row, self.read) {
            (Some(row), _) => {
                let levels = f64::from(params.levels);
                let level = f64::from(row.level)
                    + f64::from(row.iteration + 1) / f64::from(params.iterations);
                (
                    0.3 + 0.7 * (level / levels).min(1.0),
                    format!(
                        "Level {} of {} · iteration {}",
                        row.level + 1,
                        params.levels,
                        row.iteration + 1
                    ),
                )
            }
            (None, read) => {
                let (done, total) = read.unwrap_or_default();
                (
                    0.3 * done as f64 / total.max(1) as f64,
                    "Reading points".to_owned(),
                )
            }
        };
        let message = if job.cancel.load(Ordering::Relaxed) {
            "Cancelling refine".to_owned()
        } else {
            message
        };
        Some((fraction as f32, message))
    }

    pub fn done(&self, step: Step, scene: &Scene) -> bool {
        match step {
            Step::Clouds => true,
            Step::Pairs => self.start(scene).is_ok(),
            Step::Region => self.furthest > Step::Region,
            Step::Refine => self.refined(scene).is_some(),
            Step::Review => false,
        }
    }

    pub fn can_enter(&self, step: Step, scene: &Scene) -> bool {
        step <= self.furthest && (step == Step::Clouds || self.start(scene).is_ok())
    }

    pub fn go(&mut self, step: Step) {
        self.step = step;
        self.furthest = self.furthest.max(step);
    }

    /// The result that applies: the refined one only while it is current and
    /// was offered.
    pub fn which(&self, scene: &Scene) -> Which {
        match (self.which, self.refined(scene)) {
            (Which::Refined, Some(r)) if r.offered == Which::Refined => Which::Refined,
            _ => Which::Pairs,
        }
    }

    /// The world similarity to draw on the moving cloud, if any.
    pub fn shown(&self, scene: &Scene) -> Option<Similarity> {
        // A moved cloud would leave its half's camera.
        if self.show == Show::Split {
            return None;
        }
        if self.running() {
            return self
                .live
                .or_else(|| self.start(scene).ok().map(|s| s.transform));
        }
        let review = self.step == Step::Review;
        if !review && !self.preview {
            return None;
        }
        match self.refined(scene) {
            Some(r) if review && self.which(scene) == Which::Refined => Some(r.refined),
            _ => self.start(scene).ok().map(|s| s.transform),
        }
    }

    /// Whether Review can colour the moving cloud by residual: a current
    /// refinement with its field, and no refine running.
    pub fn can_colour_by_residual(&self, scene: &Scene) -> bool {
        self.step == Step::Review
            && !self.running()
            && self.refined(scene).is_some()
            && self.residuals.is_some()
            && cloud(scene, self.moving).is_some()
    }

    /// The residual map the viewport draws, while `residual_map` is on and
    /// it can show: the field at the shown result of the moving cloud.
    pub fn residual_map_view(&self, scene: &Scene) -> Option<ResidualMap> {
        if !self.residual_map || !self.can_colour_by_residual(scene) {
            return None;
        }
        let moving = cloud(scene, self.moving)?;
        let shown = self.shown(scene)?;
        let at = moved(&moving.view.transform, moving.metadata.offset, &shown);
        Some(ResidualMap {
            cloud: moving.key,
            shown,
            limit: self.refined(scene)?.d_final,
            local_to_world: local_to_world(&at, moving.metadata.offset),
            field: Arc::clone(self.residuals.as_ref()?),
        })
    }

    /// Overrides the views for the viewport: only the pair as `show` allows,
    /// tinted when `tint`, the moving cloud where `shown` puts it and, with
    /// a residual map, coloured by residual.
    pub fn display(&self, scene: &Scene, views: &mut [CloudView]) {
        let shown = self.shown(scene);
        let limit = self.residual_map_view(scene).map(|map| map.limit as f32);
        let uniform =
            |c: [u8; 4]| ColorMode::Uniform([c[0], c[1], c[2]].map(|c| f32::from(c) / 255.0));
        for (cloud, view) in scene.clouds.iter().zip(views) {
            let id = cloud.persistent_cloud_id;
            let (hidden_by, tint) = if id == self.target {
                (Show::Moving, TINT_TARGET)
            } else if id == self.moving {
                (Show::Target, TINT_MOVING)
            } else {
                view.visible = false;
                continue;
            };
            view.visible &= self.show != hidden_by;
            if self.tint {
                view.color = uniform(tint.to_array());
            }
            if let (true, Some(delta)) = (id == self.moving, &shown) {
                view.transform = moved(&cloud.view.transform, cloud.metadata.offset, delta);
            }
            if let (true, Some(limit)) = (id == self.moving, limit) {
                view.color = ColorMode::Scalar {
                    low: -limit,
                    high: limit,
                };
            }
        }
    }

    /// A mark per pick on a shown cloud, where the viewport draws it: `MUTED`
    /// for a disabled pair, `SKY` for the selected one, the awaited pair's
    /// pick labelled.
    pub fn marks(&self, scene: &Scene) -> Vec<PickMark> {
        self.marks_of(scene, self.show)
    }

    /// `marks` for the clouds `show` draws.
    pub fn marks_of(&self, scene: &Scene, show: Show) -> Vec<PickMark> {
        let shown = self.shown(scene);
        let mut marks = Vec::new();
        for (index, pair) in self.pairs.iter().enumerate() {
            let number = index + 1;
            let colour = if pair.disabled {
                MUTED
            } else if self.selected == Some(index) {
                SKY
            } else {
                PAIR_COLOURS[index % PAIR_COLOURS.len()]
            };
            let label = (self.awaiting() == Some(number))
                .then(|| format!("Click the match for pair {number}"));
            for (id, hidden_by, pick) in [
                (self.target, Show::Moving, &pair.target),
                (self.moving, Show::Target, &pair.moving),
            ] {
                let (Some(pick), Some(c)) = (pick, cloud(scene, id)) else {
                    continue;
                };
                if !scene.shown(c) || show == hidden_by {
                    continue;
                }
                let mut world = world(c, pick);
                if let (true, Some(delta)) = (id == self.moving, &shown) {
                    world = delta.apply(world);
                }
                marks.push(PickMark {
                    world: DVec3::from_array(world),
                    number,
                    colour,
                    label: label.clone(),
                });
            }
        }
        marks
    }

    /// Stores `camera` as the current mode's and switches to `show`'s camera;
    /// true when `show` has none yet, so the caller fits.
    pub fn set_show(&mut self, show: Show, camera: &mut Camera) -> bool {
        self.cameras[self.show as usize] = Some(camera.clone());
        self.show = show;
        match &self.cameras[show as usize] {
            Some(saved) => {
                *camera = saved.clone();
                false
            }
            None => true,
        }
    }

    /// The world box of the clouds `show` draws, the moving one where
    /// `shown` puts it.
    pub fn shown_bounds(&self, scene: &Scene) -> Option<Aabb> {
        self.bounds_of(scene, self.show)
    }

    /// `shown_bounds` for the clouds `show` draws.
    pub fn bounds_of(&self, scene: &Scene, show: Show) -> Option<Aabb> {
        let shown = self.shown(scene);
        let mut min = DVec3::INFINITY;
        let mut max = DVec3::NEG_INFINITY;
        for (id, hidden_by) in [(self.target, Show::Moving), (self.moving, Show::Target)] {
            let Some(c) = cloud(scene, id).filter(|_| show != hidden_by) else {
                continue;
            };
            let bounds = transformed_bounds(c);
            for corner in 0..8 {
                let mut p = [0.0; 3];
                for (axis, value) in p.iter_mut().enumerate() {
                    *value = if corner & (1 << axis) == 0 {
                        bounds.min[axis]
                    } else {
                        bounds.max[axis]
                    };
                }
                if let (true, Some(delta)) = (id == self.moving, &shown) {
                    p = delta.apply(p);
                }
                min = min.min(DVec3::from_array(p));
                max = max.max(DVec3::from_array(p));
            }
        }
        (min.x <= max.x).then(|| Aabb::new(min.to_array(), max.to_array()))
    }

    /// The name of a pair cloud that is no longer open.
    pub fn closed(&mut self, scene: &Scene) -> Option<String> {
        for id in [self.moving, self.target] {
            match cloud(scene, id) {
                Some(c) => {
                    self.names.entry(id).or_insert_with(|| c.name.clone());
                }
                None => return Some(self.names.get(&id).cloned().unwrap_or_default()),
            }
        }
        None
    }

    /// What Apply would store, with the `DRAFT` ID.
    pub fn record(&self, scene: &Scene) -> Result<RegistrationRecord, String> {
        let setup = self.setup(scene)?;
        let which = self.which(scene);
        let refinement = self.refined(scene).cloned();
        let delta = match (&refinement, which) {
            (Some(r), Which::Refined) => r.refined,
            _ => setup.start.transform,
        };
        let (Some(moving), Some(target)) = (cloud(scene, self.moving), cloud(scene, self.target))
        else {
            return Err("That cloud is no longer open.".to_owned());
        };
        let (moving_record, target_record) = (RecordCloud::of(moving), RecordCloud::of(target));
        let result = TransformDto::from(&moved(
            &moving.view.transform,
            moving.metadata.offset,
            &delta,
        ));
        let picks = self
            .picks(scene)
            .into_iter()
            .map(|(m, t)| [m.at, t.at])
            .collect();
        let created = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Ok(RegistrationRecord {
            id: DRAFT,
            created,
            software: env!("CARGO_PKG_VERSION").to_owned(),
            moving: moving_record,
            target: target_record,
            picks,
            setup,
            refinement,
            applied: which,
            result,
        })
    }

    /// Moves the moving cloud as one undo step and records it; returns the
    /// record's ID.
    pub fn apply(&self, scene: &mut Scene) -> Result<u64, String> {
        let mut record = self.record(scene)?;
        let key = cloud(scene, self.moving)
            .ok_or("That cloud is no longer open.")?
            .key;
        let transform = Transform::from(&record.result);
        match self.kind {
            Kind::Pairs => scene.set_transform_as(
                key,
                transform,
                StepSource::Pairs,
                Some(record.setup.start.rmse),
            )?,
            Kind::Fine => {
                let rms = record.refinement.as_ref().map(|r| r.quality_refined.rmse);
                scene.set_transform_as(key, transform, StepSource::Fine, rms)?
            }
        }
        // What the scene holds, as it saves it.
        record.result = cloud(scene, self.moving)
            .map(|c| TransformDto::from(&c.view.transform))
            .ok_or("That cloud is no longer open.")?;
        Ok(scene.add_registration(record))
    }
}

/// `delta` applied after `transform`, with the same pivot: `rotation = q(delta)
/// · R`, `scale = s_delta · s`, and the translation that puts the pivot where
/// `delta` sends it.
pub fn moved(transform: &Transform, offset: [f64; 3], delta: &Similarity) -> Transform {
    let origin = DVec3::from_array(offset) + transform.pivot;
    Transform {
        translation: DVec3::from_array(delta.apply((origin + transform.translation).to_array()))
            - origin,
        rotation: (DQuat::from_array(delta.rotation) * transform.rotation).normalize(),
        pivot: transform.pivot,
        scale: delta.scale * transform.scale,
    }
}

/// Half the node's level spacing in world units: the precision of a pick.
pub fn pick_sigma(cloud: &CloudState, node: &str) -> f64 {
    let level = node.len().saturating_sub(1) as u32;
    cloud.metadata.level_spacing(level) * cloud.view.transform.scale / 2.0
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use cirrus_core::edits::{FilterSpec, LayerSpec};
    use cirrus_core::register::Event;
    use cirrus_render::{ClipBox, CloudKey, CloudView, ColorMode};
    use eframe::egui::Color32;
    use glam::EulerRot;

    use super::*;
    use crate::edits::LayerState;
    use crate::scene::tests::two_cloud_scene;
    use crate::scene::{plane_in_cloud, transformed_bounds};
    use crate::test_support::{corner_lattice, lattice_cloud, lattice_offset, registration_record};
    use crate::theme::{TINT_MOVING, TINT_TARGET};

    /// A pick on cloud `index` at the world point `world`.
    fn point(scene: &Scene, index: usize, node: &str, world: [f64; 3]) -> PointRef {
        let c = &scene.clouds[index];
        let offset = DVec3::from_array(c.metadata.offset);
        PointRef {
            cloud: c.key,
            node_name: node.to_owned(),
            record_index: 0,
            local_position: c
                .view
                .transform
                .world_to_local(DVec3::from_array(world), offset),
        }
    }

    /// Target picks `targets`, each with its moving match 0.5 m along x.
    fn picked(scene: &Scene, targets: &[[f64; 3]]) -> Session {
        let mut session = Session::new(scene, Kind::Pairs).unwrap();
        for t in targets {
            session.pick(scene, &point(scene, 0, "r", *t)).unwrap();
            let m = [t[0] + 0.5, t[1], t[2]];
            session.pick(scene, &point(scene, 1, "r", m)).unwrap();
        }
        session
    }

    const TRIANGLE: [[f64; 3]; 3] = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 3.0, 1.0]];

    #[test]
    fn new_needs_two_clouds_and_picks_defaults() {
        let mut scene = two_cloud_scene();
        let session = Session::new(&scene, Kind::Fine).unwrap();
        assert_eq!((session.target, session.moving), (1, 2));
        assert_eq!(session.step, Step::Clouds);
        let pairs = Session::new(&scene, Kind::Pairs).unwrap();
        assert_eq!((pairs.step, pairs.furthest), (Step::Pairs, Step::Pairs));
        assert_eq!(pairs.steps(), [Step::Pairs]);
        assert_eq!(
            session.steps(),
            [Step::Clouds, Step::Region, Step::Refine, Step::Review]
        );
        scene.clouds.pop();
        assert!(Session::new(&scene, Kind::Pairs).is_none());
    }

    #[test]
    fn picks_fill_slots_in_either_order() {
        let mut scene = two_cloud_scene();
        let mut session = Session::new(&scene, Kind::Pairs).unwrap();
        let p = |s: &Scene, i, w| point(s, i, "r0", w);

        assert_eq!(session.pick(&scene, &p(&scene, 0, [0.0; 3])), Ok(1));
        assert_eq!(session.awaiting(), Some(1));
        assert_eq!(session.pick(&scene, &p(&scene, 1, [1.0; 3])), Ok(1));
        assert!(!session.pairs[0].incomplete() && session.awaiting().is_none());
        assert_eq!(session.pick(&scene, &p(&scene, 1, [2.0; 3])), Ok(2));
        assert_eq!(session.pick(&scene, &p(&scene, 0, [3.0; 3])), Ok(2));
        assert!(!session.pairs[1].incomplete());

        // A third cloud is refused and fills nothing.
        let c2 = &scene.clouds[1];
        let key = CloudKey {
            id: 3,
            generation: 0,
        };
        let third = CloudState {
            key,
            name: "cloud 3".to_owned(),
            metadata: c2.metadata.clone(),
            original_input: c2.original_input.clone(),
            output_path: c2.output_path.clone(),
            source_identity: c2.source_identity.clone(),
            persistent_cloud_id: 3,
            view: CloudView {
                key,
                ..c2.view.clone()
            },
        };
        scene.clouds.push(third);
        assert_eq!(
            session.pick(&scene, &p(&scene, 2, [0.0; 3])),
            Err("Pick on cloud 1 or cloud 2.".to_owned())
        );
        assert_eq!(session.pairs.len(), 2);

        // A selected pair takes the replacement.
        session.selected = Some(0);
        let replacement = p(&scene, 0, [9.0; 3]);
        assert_eq!(session.pick(&scene, &replacement), Ok(1));
        assert_eq!(session.pairs.len(), 2);
        assert_eq!(
            session.pairs[0].target.as_ref().unwrap().at.local,
            replacement.local_position.to_array()
        );
        session.selected = None;

        // A lone pick is a pending pair that can be cancelled.
        assert_eq!(session.pick(&scene, &p(&scene, 0, [4.0; 3])), Ok(3));
        let sigma = session.pairs[2].target.as_ref().unwrap().sigma;
        assert!((sigma - 0.25).abs() < 1e-12);
        assert!(session.cancel_pick());
        assert_eq!(session.pairs.len(), 2);
        assert!(!session.cancel_pick());
    }

    #[test]
    fn marks_number_colour_and_await() {
        let scene = two_cloud_scene();
        let mut session = picked(&scene, &TRIANGLE[..1]);
        session
            .pick(&scene, &point(&scene, 0, "r", TRIANGLE[1]))
            .unwrap();
        session.selected = Some(0);
        let check = |marks: Vec<PickMark>, want: &[([f64; 3], usize, Color32, Option<&str>)]| {
            assert_eq!(marks.len(), want.len(), "{marks:?}");
            for (mark, (world, number, colour, label)) in marks.iter().zip(want) {
                assert!(mark.world.distance(DVec3::from_array(*world)) < 1e-9);
                assert_eq!((mark.number, mark.colour), (*number, *colour));
                assert_eq!(mark.label.as_deref(), *label);
            }
        };
        // A selected row replaces its own pair's slot, so no match is awaited.
        assert_eq!(session.awaiting(), None);
        check(
            session.marks(&scene),
            &[
                (TRIANGLE[0], 1, SKY, None),
                ([0.5, 0.0, 0.0], 1, SKY, None),
                (TRIANGLE[1], 2, PAIR_COLOURS[1], None),
            ],
        );
        session.show = Show::Moving;
        check(session.marks(&scene), &[([0.5, 0.0, 0.0], 1, SKY, None)]);

        session.show = Show::Both;
        session.selected = None;
        assert_eq!(session.awaiting(), Some(2));
        check(
            session.marks(&scene),
            &[
                (TRIANGLE[0], 1, PAIR_COLOURS[0], None),
                ([0.5, 0.0, 0.0], 1, PAIR_COLOURS[0], None),
                (
                    TRIANGLE[1],
                    2,
                    PAIR_COLOURS[1],
                    Some("Click the match for pair 2"),
                ),
            ],
        );
    }

    #[test]
    fn three_pairs_solve_and_collinear_pairs_are_refused() {
        let scene = two_cloud_scene();
        let solve = picked(&scene, &TRIANGLE).solve(&scene).unwrap();
        let t = solve.transform.translation;
        assert!((t[0] + 0.5).abs() < 1e-9 && t[1].abs() < 1e-9 && t[2].abs() < 1e-9);

        let line = [[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
        assert_eq!(
            picked(&scene, &line).solve(&scene).unwrap_err(),
            "Pairs lie almost on one line. Add a pair off that line."
        );
    }

    #[test]
    fn disabled_pairs_leave_the_solve_and_the_record() {
        let scene = two_cloud_scene();
        let mut session = picked(
            &scene,
            &[TRIANGLE[0], TRIANGLE[1], TRIANGLE[2], [3.0, 3.0, 0.0]],
        );
        session.pairs[3].disabled = true;
        assert_eq!(session.pairs(&scene).len(), 3);
        assert_eq!(session.solve(&scene).unwrap().errors.len(), 3);
        assert_eq!(session.record(&scene).unwrap().picks.len(), 3);
        let marks = session.marks(&scene);
        let fourth: Vec<_> = marks.iter().filter(|m| m.number == 4).collect();
        assert_eq!(fourth.len(), 2);
        assert!(fourth.iter().all(|m| m.colour == MUTED));
        assert!(marks
            .iter()
            .filter(|m| m.number < 4)
            .all(|m| m.colour != MUTED));
    }

    #[test]
    fn clear_and_remove_pairs() {
        let scene = two_cloud_scene();
        let mut session = picked(&scene, &TRIANGLE);
        assert!(session.remove_pair(0));
        assert_eq!(session.pairs.len(), 2);
        assert!(!session.remove_pair(2));
        session.preview = true;
        session.selected = Some(0);
        session.clear_pairs();
        assert!(session.pairs.is_empty());
        assert_eq!(session.selected, None);
        assert!(!session.preview);
    }

    #[test]
    fn pairs_apply_records_a_pairs_step() {
        let mut scene = two_cloud_scene();
        let key = scene.clouds[0].key;
        let corner = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let plane = plane_in_cloud(&scene.clouds[0], corner, 0.01).unwrap();
        scene
            .select(key, SelectOp::Add(LayerKind::Plane(plane)), true)
            .unwrap();
        let session = picked(&scene, &TRIANGLE);
        let rmse = session.solve(&scene).unwrap().rmse;
        session.apply(&mut scene).unwrap();
        let last = *scene.steps(2).last().unwrap();
        assert_eq!(last.source, StepSource::Pairs);
        assert_eq!(last.rms, Some(rmse));
        let record = &scene.registrations[0];
        assert!(record.refinement.is_none());
        assert_eq!(record.setup.region, Region::default());
    }

    #[test]
    fn moved_composes_on_the_left() {
        let t = Transform {
            translation: DVec3::new(5.0, -2.0, 0.5),
            rotation: DQuat::from_euler(EulerRot::XYZ, 0.4, -1.1, 2.0),
            pivot: DVec3::new(1.0, 2.0, 3.0),
            scale: 1.3,
        };
        let offset = [1e6, 2e6, 50.0];
        let (axis, angle) = (DVec3::new(1.0, 2.0, -1.0).normalize(), 0.3_f64);
        let delta = Similarity {
            rotation: (axis * (angle / 2.0).sin())
                .extend((angle / 2.0).cos())
                .to_array(),
            translation: [3.0, -1.0, 7.0],
            scale: 1.02,
        };
        let m = moved(&t, offset, &delta);
        assert_eq!(m.pivot, t.pivot);
        for l in [[0.5, -1.0, 2.0], [10.0, 20.0, -3.0], [-4.0, 0.1, 7.0]] {
            let l = DVec3::from_array(l);
            let want = delta.apply(t.local_to_world(l, DVec3::from_array(offset)).to_array());
            let got = m.local_to_world(l, DVec3::from_array(offset));
            assert!(got.distance(DVec3::from_array(want)) < 1e-6);
        }
    }

    #[test]
    fn region_takes_shapes_and_the_clip_box() {
        let mut scene = two_cloud_scene();
        let key = scene.clouds[0].key;
        let mut session = Session::new(&scene, Kind::Fine).unwrap();
        assert_eq!(session.region(&scene).unwrap(), Region::default());

        let corner = [DVec3::ZERO, DVec3::X, DVec3::Y];
        let plane = plane_in_cloud(&scene.clouds[0], corner, 0.01).unwrap();
        let op = SelectOp::Add(LayerKind::Plane(plane));
        scene.select(key, op.clone(), true).unwrap();
        assert_eq!(
            session.region(&scene).unwrap().ops,
            std::slice::from_ref(&op)
        );

        let bounds = cirrus_core::Aabb::new([-0.5; 3], [0.5; 3]);
        let clip = ClipBox {
            yaw: 0.5,
            active: true,
            shown: true,
            bounds,
            keep_inside: true,
            fade: 1.0,
        };
        scene.set_clip(key, Some(clip)).unwrap();
        assert_eq!(session.region(&scene).unwrap().clip, None);
        session.use_clip = true;
        assert_eq!(
            session.region(&scene).unwrap().clip,
            Some(clip.cloud_clip())
        );

        let filter = SelectOp::Add(LayerKind::Filter(FilterSpec::StatisticalOutlier {
            k: 8,
            n: 2.0,
        }));
        scene.select(key, filter, false).unwrap();
        assert_eq!(
            session.region(&scene).unwrap_err(),
            "A region takes lasso and plane shapes only."
        );
    }

    #[test]
    fn results_go_stale_when_inputs_change() {
        let mut scene = two_cloud_scene();
        let mut session = picked(&scene, &TRIANGLE);
        let refinement = registration_record(true).refinement.unwrap();
        let setup = session.setup(&scene).unwrap();
        session.finished(setup, session.eligibility(&scene), refinement);
        assert!(session.refined(&scene).is_some());
        assert!(session.done(Step::Refine, &scene));
        assert_eq!(session.step, Step::Review);

        session.params.keep_vertical = !session.params.keep_vertical;
        assert!(session.refined(&scene).is_none());
        assert_eq!(session.which(&scene), Which::Pairs);
        session.params.keep_vertical = !session.params.keep_vertical;
        assert!(session.refined(&scene).is_some());

        let key = scene.clouds[1].key;
        let mut shifted = scene.clouds[1].view.transform;
        shifted.translation.x += 0.001;
        scene.set_transform(key, shifted).unwrap();
        assert!(session.refined(&scene).is_none());
    }

    #[test]
    fn results_go_stale_when_eligibility_changes() {
        let mut scene = two_cloud_scene();
        scene.classes.register_histogram(&[0, 5]);
        let mut session = picked(&scene, &TRIANGLE);
        let refinement = registration_record(true).refinement.unwrap();
        let setup = session.setup(&scene).unwrap();
        session.finished(setup, session.eligibility(&scene), refinement);
        assert!(session.refined(&scene).is_some());

        // A hidden class.
        scene.classes.entry_mut(1).unwrap().visible = false;
        assert!(session.refined(&scene).is_none());
        scene.classes.entry_mut(1).unwrap().visible = true;
        assert!(session.refined(&scene).is_some());

        // A clip box on either cloud, though the region does not use it.
        for index in 0..2 {
            let key = scene.clouds[index].key;
            let clip = ClipBox {
                yaw: 0.0,
                active: true,
                shown: true,
                bounds: cirrus_core::Aabb::new([-0.5; 3], [0.5; 3]),
                keep_inside: true,
                fade: 1.0,
            };
            scene.set_clip(key, Some(clip)).unwrap();
            assert!(session.refined(&scene).is_none(), "clip on cloud {index}");
            scene.set_clip(key, None).unwrap();
            assert!(session.refined(&scene).is_some());
        }

        // Deleted points: an active edit layer on either cloud.
        for cloud in [1, 2] {
            let spec = LayerSpec {
                scene_clip: None,
                id: cloud,
                ops: Vec::new(),
                target: 256,
                visible: Vec::new(),
                clip: None,
            };
            scene.edits.push(cloud, spec);
            // Pending selections do not change which points are eligible.
            assert!(session.refined(&scene).is_some());
            scene.edits.set_state(cloud, LayerState::Active);
            assert!(session.refined(&scene).is_none(), "layer on cloud {cloud}");
            scene.edits.set_state(cloud, LayerState::Undone);
            assert!(session.refined(&scene).is_some());
        }
    }

    #[test]
    fn apply_is_one_undo_step_and_current() {
        let mut scene = two_cloud_scene();
        let before = scene.clouds[1].view.transform;
        let session = picked(&scene, &TRIANGLE);
        let id = session.apply(&mut scene).unwrap();

        assert_eq!(scene.history.undo_len(), 1);
        assert_eq!(scene.registrations.len(), 1);
        let record = scene.registrations[0].clone();
        assert_eq!(record.id, id);
        let moving = &scene.clouds[1];
        assert!(record.is_current(&moving.view.transform));
        assert_eq!(record.applied, Which::Pairs);
        let world = |c: &CloudState, p: &PickRef| {
            c.view
                .transform
                .local_to_world(
                    DVec3::from_array(p.local),
                    DVec3::from_array(c.metadata.offset),
                )
                .to_array()
        };
        for [m, t] in &record.picks {
            let (got, want) = (world(moving, m), world(&scene.clouds[0], t));
            assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9));
        }

        assert!(scene.undo());
        assert_eq!(scene.clouds[1].view.transform, before);
        let notes = record.notes(&scene, &[]);
        assert!(notes.contains(&"Not current: the transform changed since".to_owned()));
    }

    #[test]
    fn record_is_what_apply_stores() {
        let mut scene = two_cloud_scene();
        let session = picked(&scene, &TRIANGLE);
        let draft = session.record(&scene).unwrap();
        assert_eq!(draft.id, 0);

        session.apply(&mut scene).unwrap();
        let stored = &scene.registrations[0];
        assert_eq!(stored.picks, draft.picks);
        assert_eq!(stored.setup, draft.setup);
        assert_eq!(stored.applied, draft.applied);
        assert_eq!(stored.refinement, draft.refinement);
        let (draft_transform, applied) = (
            Transform::from(&draft.result),
            scene.clouds[1].view.transform,
        );
        let parts = |t: &Transform| {
            [
                t.translation.to_array().to_vec(),
                t.rotation.to_array().to_vec(),
                t.pivot.to_array().to_vec(),
                vec![t.scale],
            ]
            .concat()
        };
        for (d, a) in parts(&draft_transform).iter().zip(parts(&applied)) {
            assert!((d - a).abs() < 1e-12, "{d} vs {a}");
        }

        // A stale refinement is not what Apply stores.
        let scene = two_cloud_scene();
        let mut session = picked(&scene, &TRIANGLE);
        let setup = session.setup(&scene).unwrap();
        let refinement = registration_record(true).refinement.unwrap();
        session.finished(setup, session.eligibility(&scene), refinement);
        session.params.keep_vertical = !session.params.keep_vertical;
        let draft = session.record(&scene).unwrap();
        assert!(draft.refinement.is_none());
        assert_eq!(draft.applied, Which::Pairs);
    }

    /// `two_cloud_scene` with the triangle pairs applied to cloud 2.
    fn aligned_scene() -> Scene {
        let mut scene = two_cloud_scene();
        picked(&scene, &TRIANGLE).apply(&mut scene).unwrap();
        scene
    }

    #[test]
    fn fine_starts_from_the_current_transform() {
        let scene = aligned_scene();
        let mut session = Session::new(&scene, Kind::Fine).unwrap();
        let start = session.start(&scene).unwrap();
        assert_eq!(start.transform, Similarity::IDENTITY);
        assert_eq!(start.errors.len(), 3);
        assert!(start.errors.iter().all(|e| *e < 1e-9), "{:?}", start.errors);
        let record = &scene.registrations[0];
        for (pair, held) in session.pairs(&scene).iter().zip(&record.setup.pairs) {
            assert_eq!(pair.sigma_moving, held.sigma_moving);
            assert_eq!(pair.sigma_target, held.sigma_target);
        }
        assert_eq!(session.record(&scene).unwrap().picks, record.picks);

        session.anchors = false;
        assert!(session.pairs(&scene).is_empty());
        assert!(session.start(&scene).unwrap().errors.is_empty());
        assert!(session.record(&scene).unwrap().picks.is_empty());
    }

    #[test]
    fn anchors_follow_the_record_and_target() {
        let mut scene = aligned_scene();
        scene
            .clouds
            .push(crate::scene::tests::cloud(3, 1.0, 3.0, Vec::new()));
        let mut session = Session::new(&scene, Kind::Fine).unwrap();
        session.set_clouds(2, 1);
        assert!(session.anchor_record(&scene).is_some());
        session.set_clouds(2, 3);
        assert!(session.anchor_record(&scene).is_none());
        session.set_clouds(2, 1);
        scene.registrations[0].picks.clear();
        assert!(session.anchor_record(&scene).is_none());
    }

    #[test]
    fn refinement_goes_stale_when_a_cloud_moves() {
        for anchors in [true, false] {
            let mut scene = aligned_scene();
            let (target, moving) = (scene.clouds[0].key, scene.clouds[1].key);
            // A second step on cloud 2, so reverting to step 0 moves it.
            let mut nudged = scene.clouds[1].view.transform;
            nudged.translation.y += 0.001;
            scene.set_transform(moving, nudged).unwrap();
            let mut session = Session::new(&scene, Kind::Fine).unwrap();
            session.anchors = anchors;
            let refinement = registration_record(true).refinement.unwrap();
            let setup = session.setup(&scene).unwrap();
            session.finished(setup, session.eligibility(&scene), refinement);
            assert!(session.refined(&scene).is_some());
            assert_eq!(session.which(&scene), Which::Refined);

            let mut shifted = scene.clouds[0].view.transform;
            shifted.translation.x += 0.001;
            scene.set_transform(target, shifted).unwrap();
            assert!(session.refined(&scene).is_none(), "anchors {anchors}");
            assert_eq!(session.which(&scene), Which::Pairs);
            assert!(scene.undo());
            assert!(session.refined(&scene).is_some());

            assert!(scene.revert_transform(moving, 0).unwrap());
            assert!(session.refined(&scene).is_none(), "anchors {anchors}");
        }
    }

    #[test]
    fn fine_apply_records_an_icp_step() {
        let dir = tempfile::tempdir().unwrap();
        let (mut scene, octrees, mut session) = aligned_lattices(dir.path());
        session.run(&scene, &octrees, || {}).unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while session.running() {
            assert!(Instant::now() < deadline, "the job did not end");
            session.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(session.step, Step::Review);
        let rmse = session.refined(&scene).unwrap().quality_refined.rmse;
        session.apply(&mut scene).unwrap();
        let last = *scene.steps(2).last().unwrap();
        assert_eq!(last.source, StepSource::Fine);
        assert_eq!(last.rms, Some(rmse));

        assert!(scene.undo());
        assert_eq!(scene.steps(2).last().unwrap().source, StepSource::Pairs);
    }

    /// Target = the corner lattice, moving = the lattice through `lattice_offset`.
    pub(crate) fn lattice_scene(dir: &Path) -> (Scene, HashMap<CloudKey, Arc<Octree>>) {
        let lattice = corner_lattice();
        let off = lattice_offset();
        let moved: Vec<_> = lattice.iter().map(|&p| off.apply(p)).collect();
        let (target, target_octree) = lattice_cloud(dir, 1, &lattice);
        let (moving, moving_octree) = lattice_cloud(dir, 2, &moved);
        let octrees = HashMap::from([(target.key, target_octree), (moving.key, moving_octree)]);
        let mut scene = two_cloud_scene();
        scene.clouds = vec![target, moving];
        (scene, octrees)
    }

    /// The lattice clouds with the moving one aligned by the record's pairs,
    /// and a Fine session at Refine with the record's parameters.
    pub(crate) fn aligned_lattices(dir: &Path) -> (Scene, HashMap<CloudKey, Arc<Octree>>, Session) {
        let (mut scene, octrees) = lattice_scene(dir);
        let record = registration_record(false);
        let mut pairs = Session::new(&scene, Kind::Pairs).unwrap();
        for pair in &record.setup.pairs {
            pairs
                .pick(&scene, &point(&scene, 0, "r", pair.target))
                .unwrap();
            pairs
                .pick(&scene, &point(&scene, 1, "r", pair.moving))
                .unwrap();
        }
        pairs.apply(&mut scene).unwrap();
        let mut session = Session::new(&scene, Kind::Fine).unwrap();
        session.params = record.setup.params.clone();
        session.go(Step::Refine);
        (scene, octrees, session)
    }

    fn refine_input(
        scene: &Scene,
        index: usize,
        octrees: &HashMap<CloudKey, Arc<Octree>>,
    ) -> RefineInput {
        let c = &scene.clouds[index];
        RefineInput {
            octree: octrees[&c.key].clone(),
            local_to_world: local_to_world(&c.view.transform, c.metadata.offset),
            cloud: c.persistent_cloud_id,
            visible: scene.visible_classes().into_iter().collect(),
            clip: None,
        }
    }

    fn start_job(scene: &Scene, octrees: &HashMap<CloudKey, Arc<Octree>>) -> RefineJob {
        RefineJob::start(
            refine_input(scene, 1, octrees),
            refine_input(scene, 0, octrees),
            registration_record(false).setup,
            scene.edits.clone(),
            || {},
        )
        .unwrap()
    }

    /// Polls until the final event; returns every event.
    fn drain(job: &mut RefineJob, timeout: Duration) -> Vec<RefineEvent> {
        let deadline = Instant::now() + timeout;
        let mut events = Vec::new();
        while Instant::now() < deadline {
            events.extend(job.poll());
            if events
                .last()
                .is_some_and(|event| !matches!(event, RefineEvent::Progress(_)))
            {
                return events;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("no final event in {timeout:?}: {events:?}");
    }

    #[test]
    fn job_refines_two_lattices() {
        let dir = tempfile::tempdir().unwrap();
        let (scene, octrees) = lattice_scene(dir.path());
        let mut job = start_job(&scene, &octrees);
        let events = drain(&mut job, Duration::from_secs(60));
        let (last, progress) = events.split_last().unwrap();
        assert!(matches!(last, RefineEvent::Finished(..)), "{last:?}");
        assert!(progress
            .iter()
            .all(|event| matches!(event, RefineEvent::Progress(_))));
        assert!(progress
            .iter()
            .any(|event| matches!(event, RefineEvent::Progress(Event::Read { .. }))));
        assert!(job.poll().is_empty());
    }

    #[test]
    fn cancel_ends_the_job_within_500_ms() {
        // A loaded machine can stall one attempt; any of three may pass.
        let mut took = Vec::new();
        for _ in 0..3 {
            let dir = tempfile::tempdir().unwrap();
            let (scene, octrees) = lattice_scene(dir.path());
            let mut job = start_job(&scene, &octrees);
            job.cancel();
            let cancelled = Instant::now();
            let events = drain(&mut job, Duration::from_secs(60));
            assert!(matches!(events.last(), Some(RefineEvent::Cancelled)));
            let elapsed = cancelled.elapsed();
            if elapsed < Duration::from_millis(500) {
                return;
            }
            took.push(elapsed);
        }
        panic!("cancel took 500 ms or more in all three attempts: {took:?}");
    }

    #[test]
    fn session_poll_throttles_the_preview_and_lands_in_review() {
        let dir = tempfile::tempdir().unwrap();
        let (scene, octrees, mut session) = aligned_lattices(dir.path());
        session
            .log
            .push(registration_record(true).refinement.unwrap().log[0]);
        session.run(&scene, &octrees, || {}).unwrap();
        assert!(session.running() && session.log.is_empty());

        let t0 = Instant::now();
        let deadline = t0 + Duration::from_secs(60);
        let mut live = Vec::new();
        let mut seen = Vec::new();
        while session.running() {
            assert!(Instant::now() < deadline, "the job did not end");
            assert_eq!(session.poll(t0), None);
            live.extend(session.live);
            seen.push((session.log.clone(), session.last_row));
            std::thread::sleep(Duration::from_millis(2));
        }
        live.dedup();
        assert!(live.len() <= 1, "{live:?}");
        assert_eq!(session.step, Step::Review);
        let (_, _, refinement) = session.refinement.as_ref().unwrap();
        assert!(session.refined(&scene).is_some());
        assert!(session.live.is_none() && session.last_row.is_none() && session.read.is_none());
        // The log holds every Iteration polled so far, up to the latest row.
        for (log, last) in seen {
            let upto = last.map_or(0, |row| {
                refinement.log.iter().position(|r| *r == row).unwrap() + 1
            });
            assert_eq!(log[..], refinement.log[..upto]);
        }
        assert!(session.log.is_empty());
    }

    #[test]
    fn residual_map_follows_the_shown_result() {
        let dir = tempfile::tempdir().unwrap();
        let (scene, octrees, mut session) = aligned_lattices(dir.path());
        session.run(&scene, &octrees, || {}).unwrap();
        // Not while the refine runs.
        assert!(!session.can_colour_by_residual(&scene));
        let deadline = Instant::now() + Duration::from_secs(60);
        while session.running() {
            assert!(Instant::now() < deadline, "the job did not end");
            session.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(2));
        }

        let moving = scene.clouds[1].key;
        let limit = session.refined(&scene).unwrap().d_final;
        let colour = |session: &Session| {
            let mut views: Vec<_> = scene.clouds.iter().map(|c| c.view.clone()).collect();
            session.display(&scene, &mut views);
            views[1].color
        };
        let map = session.residual_map_view(&scene).unwrap();
        assert_eq!(map.cloud, moving);
        assert_eq!(map.shown, session.shown(&scene).unwrap());
        assert_eq!(map.limit, limit);
        assert_eq!(
            colour(&session),
            ColorMode::Scalar {
                low: -(limit as f32),
                high: limit as f32
            }
        );

        session.which = Which::Pairs;
        let pairs = session.start(&scene).unwrap().transform;
        assert_eq!(pairs, Similarity::IDENTITY);
        assert_ne!(map.shown, pairs);
        assert_eq!(session.residual_map_view(&scene).unwrap().shown, pairs);

        session.residual_map = false;
        assert!(session.residual_map_view(&scene).is_none());
        let tint = TINT_MOVING.to_array();
        assert_eq!(
            colour(&session),
            ColorMode::Uniform([tint[0], tint[1], tint[2]].map(|c| f32::from(c) / 255.0))
        );

        // A stale refinement draws no map.
        session.residual_map = true;
        assert!(session.residual_map_view(&scene).is_some());
        session.params.keep_vertical = !session.params.keep_vertical;
        assert!(session.residual_map_view(&scene).is_none());
        session.params.keep_vertical = !session.params.keep_vertical;
        assert!(session.residual_map_view(&scene).is_some());
        session.go(Step::Refine);
        assert!(session.residual_map_view(&scene).is_none());
    }

    #[test]
    fn the_log_follows_the_events_and_survives_cancel_and_failure() {
        let scene = two_cloud_scene();
        let mut session = Session::new(&scene, Kind::Fine).unwrap();
        let row = registration_record(true).refinement.unwrap().log[0];
        let estimate = Similarity::IDENTITY;
        for (end, status) in [
            (RefineEvent::Cancelled, "Refine cancelled."),
            (RefineEvent::Failed("x".to_owned()), "Refine failed: x"),
        ] {
            let (tx, events) = mpsc::channel();
            session.job = Some(RefineJob {
                cancel: CancelToken::new(AtomicBool::new(false)),
                events,
                thread: None,
                ended: false,
            });
            for n in 1..=2 {
                tx.send(RefineEvent::Progress(Event::Iteration(row, estimate)))
                    .unwrap();
                assert_eq!(session.poll(Instant::now()), None);
                assert_eq!(session.log.len(), n);
            }
            tx.send(end).unwrap();
            assert_eq!(session.poll(Instant::now()).as_deref(), Some(status));
            assert!(!session.running());
            assert_eq!(session.log.len(), 2);
            session.log.clear();
        }
    }

    /// A job whose thread is gone: its sender dropped without a final event.
    fn dead_job() -> RefineJob {
        let (_, events) = mpsc::channel();
        RefineJob {
            cancel: CancelToken::new(AtomicBool::new(false)),
            events,
            thread: None,
            ended: false,
        }
    }

    #[test]
    fn a_dead_thread_fails_once() {
        let mut job = dead_job();
        let events = job.poll();
        assert!(
            matches!(events.as_slice(), [RefineEvent::Failed(m)] if m == "Refine stopped unexpectedly")
        );
        assert!(job.poll().is_empty());
    }

    #[test]
    fn display_hides_others_tints_and_previews() {
        let mut scene = two_cloud_scene();
        scene
            .clouds
            .push(crate::scene::tests::cloud(3, 1.0, 3.0, Vec::new()));
        let mut session = picked(&scene, &TRIANGLE);
        let views = |session: &Session| {
            let mut views: Vec<_> = scene.clouds.iter().map(|c| c.view.clone()).collect();
            session.display(&scene, &mut views);
            views
        };
        let tint =
            |c: [u8; 4]| ColorMode::Uniform([c[0], c[1], c[2]].map(|c| f32::from(c) / 255.0));

        let shown = views(&session);
        assert!(shown[0].visible && shown[1].visible && !shown[2].visible);
        assert_eq!(shown[0].color, tint(TINT_TARGET.to_array()));
        assert_eq!(shown[1].color, tint(TINT_MOVING.to_array()));
        assert_eq!(shown[1].transform, scene.clouds[1].view.transform);

        session.show = Show::Target;
        let shown = views(&session);
        assert!(shown[0].visible && !shown[1].visible);
        assert_eq!(
            session.shown_bounds(&scene),
            Some(transformed_bounds(&scene.clouds[0]))
        );

        session.show = Show::Both;
        session.preview = true;
        let base = scene.clouds[1].view.transform;
        let delta = session.shown(&scene).unwrap();
        let offset = scene.clouds[1].metadata.offset;
        assert_eq!(views(&session)[1].transform, moved(&base, offset, &delta));
        assert_eq!(scene.clouds[1].view.transform, base);
    }

    #[test]
    fn each_show_mode_keeps_its_camera() {
        let scene = two_cloud_scene();
        let mut session = Session::new(&scene, Kind::Fine).unwrap();
        let mut camera = scene.camera.clone();
        let first = camera.yaw;
        assert!(session.set_show(Show::Target, &mut camera));
        camera.yaw = first + 1.0;
        assert!(!session.set_show(Show::Both, &mut camera));
        assert_eq!(camera.yaw, first);
        assert!(!session.set_show(Show::Target, &mut camera));
        assert_eq!(camera.yaw, first + 1.0);
        assert_eq!(session.show, Show::Target);
    }

    #[test]
    fn closed_names_the_pair_cloud_that_is_gone() {
        let mut scene = two_cloud_scene();
        let mut session = Session::new(&scene, Kind::Fine).unwrap();
        assert_eq!(session.closed(&scene), None);
        scene.clouds.remove(0);
        assert_eq!(session.closed(&scene).as_deref(), Some("cloud 1"));
    }

    #[test]
    fn progress_counts_reading_then_levels() {
        let scene = two_cloud_scene();
        let mut session = Session::new(&scene, Kind::Fine).unwrap();
        assert_eq!(session.progress(&scene), None);

        session.job = Some(dead_job());
        session.run_setup = Some(registration_record(false).setup); // 2 levels
        session.read = Some((50, 100));
        assert_eq!(
            session.progress(&scene),
            Some((0.15, "Reading points".to_owned()))
        );

        let row = registration_record(true).refinement.unwrap().log[0];
        let iterations = f64::from(session.run_setup.as_ref().unwrap().params.iterations);
        session.last_row = Some(IterationRow {
            level: 1,
            iteration: 0,
            ..row
        });
        let (fraction, message) = session.progress(&scene).unwrap();
        let want = 0.3 + 0.7 * ((1.0 + 1.0 / iterations) / 2.0);
        assert!((f64::from(fraction) - want).abs() < 1e-6);
        assert_eq!(message, "Level 2 of 2 · iteration 1");

        session.cancel();
        assert_eq!(session.progress(&scene).unwrap().1, "Cancelling refine");

        // Another pair drops the job and starts over at Clouds.
        session.go(Step::Region);
        session.set_clouds(1, 2);
        assert!(!session.running() && session.run_setup.is_none());
        assert_eq!(session.furthest, Step::Clouds);
    }
}
