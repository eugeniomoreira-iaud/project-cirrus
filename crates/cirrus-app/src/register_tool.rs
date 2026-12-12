//! The registration session: the two clouds, the picked pairs and the options,
//! with the pair solve computed on demand and a refinement kept only while it
//! still describes them. No UI; the panel and the refine job sit on top.

use std::time::{SystemTime, UNIX_EPOCH};

use cirrus_core::edits::{LayerKind, SelectOp};
use cirrus_core::register::{
    solve_pairs, Pair, PairOptions, PairSolve, Params, Refinement, Region, Setup, Similarity, Which,
};
use cirrus_render::{PointRef, Transform};
use glam::{DQuat, DVec3};

use crate::registration::{PickRef, RecordCloud, RegistrationRecord};
use crate::scene::{CloudState, Scene};
use crate::scene_file::TransformDto;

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
    pub preview: bool,
    /// The last refinement with the setup it ran on.
    pub refinement: Option<(Setup, Refinement)>,
    pub which: Which,
}

fn cloud(scene: &Scene, id: u64) -> Option<&CloudState> {
    scene.clouds.iter().find(|c| c.persistent_cloud_id == id)
}

impl Session {
    /// Target = the reference; moving = the selected cloud, else the first
    /// cloud without a current record, else the first. `None` below two clouds.
    pub fn new(scene: &Scene) -> Option<Session> {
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
        Some(Session {
            moving,
            target,
            step: Step::Clouds,
            furthest: Step::Clouds,
            pairs: Vec::new(),
            selected: None,
            params: Params::default(),
            use_selection: true,
            use_clip: false,
            preview: false,
            refinement: None,
            which: Which::Pairs,
        })
    }

    /// Changing either cloud drops everything picked or computed for the old pair.
    pub fn set_clouds(&mut self, moving: u64, target: u64) {
        if (self.moving, self.target) != (moving, target) {
            self.moving = moving;
            self.target = target;
            self.pairs.clear();
            self.selected = None;
            self.preview = false;
            self.refinement = None;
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
        match self.selected.take().filter(|&i| i < self.pairs.len()) {
            Some(i) => {
                self.pairs.remove(i);
                true
            }
            None => false,
        }
    }

    /// The number of the incomplete last pair, whose match is awaited.
    pub fn awaiting(&self) -> Option<usize> {
        self.pairs
            .last()
            .filter(|p| p.incomplete())
            .map(|_| self.pairs.len())
    }

    /// The complete pairs in world coordinates under the scene's transforms.
    pub fn pairs(&self, scene: &Scene) -> Vec<Pair> {
        let (Some(moving), Some(target)) = (cloud(scene, self.moving), cloud(scene, self.target))
        else {
            return Vec::new();
        };
        let world = |c: &CloudState, pick: &Pick| {
            let offset = DVec3::from_array(c.metadata.offset);
            c.view
                .transform
                .local_to_world(DVec3::from_array(pick.at.local), offset)
                .to_array()
        };
        self.pairs
            .iter()
            .filter_map(|p| {
                let (m, t) = (p.moving.as_ref()?, p.target.as_ref()?);
                Some(Pair {
                    moving: world(moving, m),
                    target: world(target, t),
                    sigma_moving: m.sigma,
                    sigma_target: t.sigma,
                })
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

    /// The target's pending selection and clip box, as chosen.
    pub fn region(&self, scene: &Scene) -> Result<Region, String> {
        let mut region = Region::default();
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
            region.clip = cloud(scene, self.target)
                .and_then(|c| c.view.clip)
                .map(|clip| (clip.bounds.min, clip.bounds.max, clip.keep_inside));
        }
        Ok(region)
    }

    pub fn setup(&self, scene: &Scene) -> Result<Setup, String> {
        Ok(Setup {
            region: self.region(scene)?,
            pairs: self.pairs(scene),
            start: self.solve(scene)?,
            params: self.params.clone(),
        })
    }

    /// The refinement, while the setup it ran on is still the current one.
    pub fn refined(&self, scene: &Scene) -> Option<&Refinement> {
        let (setup, refinement) = self.refinement.as_ref()?;
        self.setup(scene)
            .is_ok_and(|current| current == *setup)
            .then_some(refinement)
    }

    /// Stores a finished refinement and shows it in Review.
    pub fn finished(&mut self, setup: Setup, refinement: Refinement) {
        self.which = refinement.offered;
        self.refinement = Some((setup, refinement));
        self.go(Step::Review);
    }

    pub fn done(&self, step: Step, scene: &Scene) -> bool {
        match step {
            Step::Clouds => true,
            Step::Pairs => self.solve(scene).is_ok(),
            Step::Region => self.furthest > Step::Region,
            Step::Refine => self.refined(scene).is_some(),
            Step::Review => false,
        }
    }

    pub fn can_enter(&self, step: Step, scene: &Scene) -> bool {
        step <= self.furthest && (step <= Step::Pairs || self.solve(scene).is_ok())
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
        let review = self.step == Step::Review;
        if !review && !self.preview {
            return None;
        }
        match self.refined(scene) {
            Some(r) if review && self.which(scene) == Which::Refined => Some(r.refined),
            _ => self.solve(scene).ok().map(|s| s.transform),
        }
    }

    /// Moves the moving cloud as one undo step and records it; returns the
    /// record's ID.
    pub fn apply(&self, scene: &mut Scene) -> Result<u64, String> {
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
        let key = moving.key;
        let transform = moved(&moving.view.transform, moving.metadata.offset, &delta);
        let picks = self
            .pairs
            .iter()
            .filter_map(|p| Some([p.moving.as_ref()?.at.clone(), p.target.as_ref()?.at.clone()]))
            .collect();
        scene.set_transform(key, transform)?;
        let result = cloud(scene, self.moving)
            .map(|c| TransformDto::from(&c.view.transform))
            .ok_or("That cloud is no longer open.")?;
        let created = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Ok(scene.add_registration(RegistrationRecord {
            id: 0,
            created,
            software: env!("CARGO_PKG_VERSION").to_owned(),
            moving: moving_record,
            target: target_record,
            picks,
            setup,
            refinement,
            applied: which,
            result,
        }))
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
mod tests {
    use cirrus_core::edits::FilterSpec;
    use cirrus_render::{ClipBox, CloudKey, CloudView};
    use glam::EulerRot;

    use super::*;
    use crate::scene::plane_in_cloud;
    use crate::scene::tests::two_cloud_scene;
    use crate::test_support::registration_record;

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
        let mut session = Session::new(scene).unwrap();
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
        let session = Session::new(&scene).unwrap();
        assert_eq!((session.target, session.moving), (1, 2));
        assert_eq!(session.step, Step::Clouds);
        scene.clouds.pop();
        assert!(Session::new(&scene).is_none());
    }

    #[test]
    fn picks_fill_slots_in_either_order() {
        let mut scene = two_cloud_scene();
        let mut session = Session::new(&scene).unwrap();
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
        let mut session = Session::new(&scene).unwrap();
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
        scene
            .set_clip(
                key,
                Some(ClipBox {
                    bounds,
                    keep_inside: true,
                }),
            )
            .unwrap();
        assert_eq!(session.region(&scene).unwrap().clip, None);
        session.use_clip = true;
        assert_eq!(
            session.region(&scene).unwrap().clip,
            Some(([-0.5; 3], [0.5; 3], true))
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
        session.finished(session.setup(&scene).unwrap(), refinement);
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
}
