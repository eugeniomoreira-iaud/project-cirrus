//! Analysis runs and the scalar fields they produce, as saved in the scene.

use std::collections::BTreeMap;

use cirrus_core::format::metadata::{Attribute, AttributeType};
use cirrus_render::{ColorMode, ScalarRamp, Transform};
use serde::{Deserialize, Serialize};

use crate::registration::same_transform;
use crate::scene::{CloudState, Scene};
use crate::scene_file::TransformDto;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Coverage {
    VisiblePart,
    Selection,
    WholeCloud,
    ClipBox,
}

impl Coverage {
    pub fn label(self) -> &'static str {
        match self {
            Coverage::VisiblePart => "Visible part",
            Coverage::Selection => "Selection",
            Coverage::WholeCloud => "Whole cloud",
            Coverage::ClipBox => "Clip box",
        }
    }
}

/// A cloud as it was when a field was computed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldCloud {
    pub id: u64,
    pub name: String,
    pub transform: TransformDto,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldRecord {
    pub id: u64,
    /// "C2C to Scan 1"
    pub name: String,
    /// "m"
    pub unit: String,
    /// `AnalysisRun` id, not a row number.
    pub run: u64,
    pub coverage: Coverage,
    pub cloud: FieldCloud,
    pub reference: Option<FieldCloud>,
    /// Default `[low, high]`.
    pub clamp: [f32; 2],
    /// Metres.
    pub lod: Option<f64>,
    /// Absolute while open, scene-relative on disk.
    pub path: String,
    /// Unix seconds, UTC.
    pub created: i64,
    /// "unsigned (no normals in Scan 1)"; shown under the legend.
    #[serde(default)]
    pub note: Option<String>,
    /// Further persistent cloud ids of the same cache that show the field.
    #[serde(default)]
    pub shared: Vec<u64>,
}

impl FieldRecord {
    /// Whether persistent cloud `id` shows the field.
    pub fn on(&self, id: u64) -> bool {
        self.cloud.id == id || self.shared.contains(&id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnalysisRun {
    pub id: u64,
    pub created: i64,
    /// "C2C"; Recompute dispatches on it.
    pub kind: String,
    /// "C2C · Scan 3 to Scan 1"
    pub title: String,
    /// "RMS 3.1 mm"
    pub metric: String,
    /// As run, for Recompute.
    pub params: serde_json::Value,
    /// Result statistics, for charts and the report.
    #[serde(default)]
    pub summary: serde_json::Value,
}

/// Serde form of `ScalarRamp`; cirrus-render has no serde.
#[derive(Serialize, Deserialize)]
#[serde(remote = "ScalarRamp")]
enum RampDef {
    BlueRed,
    Grey,
    Viridis,
    Rainbow,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub field: u64,
    pub low: f32,
    pub high: f32,
    /// Absent in older files: Blue-red.
    #[serde(default, with = "RampDef")]
    pub ramp: ScalarRamp,
    /// Absent in older files: off.
    #[serde(default)]
    pub hide_outside: bool,
}

impl Shown {
    /// The field at `low` and `high` with the default ramp, not hiding.
    pub fn new(field: u64, low: f32, high: f32) -> Self {
        Self {
            field,
            low,
            high,
            ramp: ScalarRamp::default(),
            hide_outside: false,
        }
    }

    /// The colour mode that draws this display.
    pub fn color(&self) -> ColorMode {
        ColorMode::Scalar {
            low: self.low,
            high: self.high,
            ramp: self.ramp,
            hide_outside: self.hide_outside,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Analysis {
    #[serde(default)]
    pub runs: Vec<AnalysisRun>,
    #[serde(default)]
    pub fields: Vec<FieldRecord>,
    /// Per persistent cloud id.
    #[serde(default)]
    pub shown: BTreeMap<u64, Shown>,
    /// Highest run and field id ever issued, so a removed id is never reused
    /// (Undo of Remove would restore a duplicate).
    #[serde(default)]
    pub issued_run: u64,
    #[serde(default)]
    pub issued_field: u64,
}

/// Name of the first open cloud (`on`, then the reference) whose transform
/// differs from the record's; None when current or not open. `on` is the
/// cloud showing or exporting the field: its owner or one sharing it.
pub fn moved_cloud(scene: &Scene, field: &FieldRecord, on: u64) -> Option<String> {
    [
        Some((on, &field.cloud)),
        field.reference.as_ref().map(|saved| (saved.id, saved)),
    ]
    .into_iter()
    .flatten()
    .find_map(|(id, saved)| {
        let open = scene
            .clouds
            .iter()
            .find(|cloud| cloud.persistent_cloud_id == id)?;
        (!same_transform(&open.view.transform, &Transform::from(&saved.transform)))
            .then(|| open.name.clone())
    })
}

/// `Not current: Scan 3 moved since`.
pub fn stale_text(scene: &Scene, field: &FieldRecord, on: u64) -> Option<String> {
    moved_cloud(scene, field, on).map(|name| format!("Not current: {name} moved since"))
}

/// `−0.100 … +0.100 m`.
pub fn clamp_text(low: f32, high: f32, unit: &str) -> String {
    let signed = |value: f32| format!("{value:+.3}").replace('-', "\u{2212}");
    format!("{} … {} {unit}", signed(low), signed(high))
}

/// Virtual field id of height above ground: computed from the ground model, never stored or exported.
pub const HAG_FIELD: u64 = u64::MAX;
pub const HAG_CLAMP: [f32; 2] = [-10.0, 10.0];

/// Set in the id of a field stored as an extra attribute of the cache.
pub const STORED_FIELD_BIT: u64 = 1 << 63;

/// Scene id of the stored field `name`: FNV-1a of the name with `STORED_FIELD_BIT` set, so a saved
/// `Shown` finds it again.
pub fn stored_field_id(name: &str) -> u64 {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    STORED_FIELD_BIT | (hash & !STORED_FIELD_BIT)
}

pub fn is_stored(id: u64) -> bool {
    id != HAG_FIELD && id & STORED_FIELD_BIT != 0
}

/// The extra attributes of the cloud's cache as fields: id, name and `[min, max]` (widened when it
/// is a point or unknown, so a clamp can span it).
pub fn stored_fields(cloud: &CloudState) -> Vec<(u64, String, [f32; 2])> {
    cloud
        .metadata
        .attributes
        .iter()
        .filter(|a| a.attr_type == AttributeType::Float && a.num_elements == 1)
        .map(|a| {
            let low = a.min.first().map_or(0.0, |v| *v as f32);
            let high = a.max.first().map_or(low + 1.0, |v| *v as f32);
            let high = if high > low { high } else { low + 1.0 };
            (stored_field_id(&a.name), a.name.clone(), [low, high])
        })
        .collect()
}

/// `0 station 1 · 1 station 2` from a description holding a JSON array of labels.
pub fn source_note(attribute: &Attribute) -> Option<String> {
    let labels: Vec<String> = serde_json::from_str(&attribute.description).ok()?;
    (!labels.is_empty()).then(|| {
        let numbered = labels.iter().enumerate();
        numbered
            .map(|(index, label)| format!("{index} {label}"))
            .collect::<Vec<_>>()
            .join(" \u{b7} ")
    })
}

pub const HISTOGRAM_BINS: usize = 64;

/// The default clamp widened by half its span on each side.
pub fn histogram_range(clamp: [f32; 2]) -> [f32; 2] {
    let half = (clamp[1] - clamp[0]) * 0.5;
    [clamp[0] - half, clamp[1] + half]
}

/// HISTOGRAM_BINS counts over `range`; NaN and outside values skipped.
pub fn histogram(values: impl Iterator<Item = f32>, range: [f32; 2]) -> Vec<u32> {
    let mut bins = vec![0; HISTOGRAM_BINS];
    let span = range[1] - range[0];
    for value in values {
        if (range[0]..=range[1]).contains(&value) {
            let bin = ((value - range[0]) / span * HISTOGRAM_BINS as f32) as usize;
            bins[bin.min(HISTOGRAM_BINS - 1)] += 1;
        }
    }
    bins
}

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::*;
    use crate::scene::tests::two_cloud_scene;
    use crate::test_support::field_record;

    #[test]
    fn not_current_follows_the_transform() {
        let mut scene = two_cloud_scene();
        let mut record = field_record(std::path::Path::new("d"), 1, &scene.clouds[0], 0);
        record.reference = Some(FieldCloud {
            id: 2,
            name: "cloud 2".into(),
            transform: TransformDto::from(&scene.clouds[1].view.transform),
        });
        assert_eq!(stale_text(&scene, &record, 1), None);
        let original = scene.clouds[1].view.transform;
        scene.clouds[1].view.transform.translation += DVec3::new(0.1, 0.0, 0.0);
        assert_eq!(
            stale_text(&scene, &record, 1).as_deref(),
            Some("Not current: cloud 2 moved since")
        );
        scene.clouds[1].view.transform = original;
        assert_eq!(stale_text(&scene, &record, 1), None);
        scene.clouds[1].view.transform.translation += DVec3::X;
        scene.clouds.remove(1);
        assert_eq!(stale_text(&scene, &record, 1), None);
    }

    #[test]
    fn a_moved_part_is_not_current() {
        let mut scene = two_cloud_scene();
        let mut record = field_record(std::path::Path::new("d"), 1, &scene.clouds[0], 0);
        record.shared = vec![2];
        scene.clouds[1].view.transform = scene.clouds[0].view.transform;
        assert_eq!(stale_text(&scene, &record, 2), None);
        scene.clouds[1].view.transform.translation += DVec3::X;
        assert_eq!(stale_text(&scene, &record, 1), None);
        assert!(stale_text(&scene, &record, 2).is_some());
        // With the owner closed too.
        scene.clouds.remove(0);
        assert!(stale_text(&scene, &record, 2).is_some());
    }

    #[test]
    fn clamp_text_and_histogram() {
        assert_eq!(clamp_text(-0.1, 0.1, "m"), "\u{2212}0.100 … +0.100 m");
        assert_eq!(histogram_range([-0.1, 0.1]), [-0.2, 0.2]);
        let bins = histogram([-0.2, 0.0, 0.199, f32::NAN, 0.3].into_iter(), [-0.2, 0.2]);
        assert_eq!(bins.iter().sum::<u32>(), 3);
        assert_eq!((bins[0], bins[32], bins[63]), (1, 1, 1));
    }
}
