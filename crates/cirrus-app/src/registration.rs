//! What the scene keeps of a registration: enough to rebuild its report and
//! tell whether it still describes the clouds.

use cirrus_core::format::metadata::SourceFingerprint;
use cirrus_core::register::{Refinement, Setup, Which};
use cirrus_render::Transform;
use serde::{Deserialize, Serialize};

use crate::export::plain_path;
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
        let mm = |metres: f64| format!("{:.1}", metres * 1000.0);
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

    /// What changed since: the moving cloud's transform, the target.
    pub fn notes(&self, scene: &Scene) -> Vec<String> {
        let open = |id| scene.clouds.iter().find(|c| c.persistent_cloud_id == id);
        let mut notes = Vec::new();
        if open(self.moving.id).is_some_and(|c| !self.is_current(&c.view.transform)) {
            notes.push("Not current: the transform changed since".to_owned());
        }
        let name = &self.target.name;
        match open(self.target.id) {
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

/// Translation, pivot and scale exactly, the rotation within 1e-12: reopening
/// a scene normalises its quaternion.
fn same_transform(a: &Transform, b: &Transform) -> bool {
    a.translation == b.translation
        && a.pivot == b.pivot
        && a.scale == b.scale
        && a.rotation.abs_diff_eq(b.rotation, 1e-12)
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

#[cfg(test)]
mod tests {
    use cirrus_core::register::Which;
    use cirrus_render::{CloudKey, Transform};
    use glam::{DQuat, DVec3};

    use super::*;
    use crate::scene::tests::two_cloud_scene;
    use crate::scene_file::TransformDto;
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
    fn notes_follow_the_scene() {
        let record = registration_record(true);
        let mut scene = two_cloud_scene();
        assert!(record.notes(&scene).is_empty());

        let original = scene.clouds[1].view.transform;
        let mut moved = original;
        moved.translation.x += 0.001;
        scene.set_transform(key(2), moved).unwrap();
        assert_eq!(
            record.notes(&scene),
            ["Not current: the transform changed since"]
        );

        scene.set_transform(key(2), original).unwrap();
        let mut moved = scene.clouds[0].view.transform;
        moved.translation.x += 0.001;
        scene.set_transform(key(1), moved).unwrap();
        assert_eq!(record.notes(&scene), ["cloud 1 moved after this alignment"]);

        scene.remove_cloud(key(1));
        assert_eq!(
            record.notes(&scene),
            ["cloud 1 was removed after this alignment"]
        );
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
        let t = Transform {
            translation: DVec3::new(1e6, 2e6, 50.0),
            rotation: DQuat::from_axis_angle(DVec3::new(1.0, 2.0, 3.0).normalize(), 0.7),
            pivot: DVec3::new(10.5, -3.25, 7.0),
            scale: 1.0127,
        };
        let mut record = registration_record(true);
        record.result = TransformDto::from(&t);
        let reloaded = Transform::from(&TransformDto::from(&t));
        assert!(record.is_current(&reloaded));
        let mut moved = reloaded;
        moved.translation.z += 0.001;
        assert!(!record.is_current(&moved));
    }
}
