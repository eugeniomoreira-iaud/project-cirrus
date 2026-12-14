//! Two-point distance measurements whose endpoints are stable cloud-local
//! records, so they follow cloud transforms and never outlive their source.

use cirrus_render::{PointRef, Transform};
use glam::DVec3;

use crate::scene::{Scene, SourceIdentity};

#[derive(Clone, Debug)]
pub struct MeasurementEndpoint {
    pub persistent_cloud_id: u64,
    pub source_identity: SourceIdentity,
    pub node_name: String,
    pub record_index: u32,
    pub local_position: DVec3,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum MeasureKind {
    #[default]
    Distance,
    Polyline,
    Area,
    Height,
}

impl MeasureKind {
    pub const ALL: [MeasureKind; 4] = [Self::Distance, Self::Polyline, Self::Area, Self::Height];
}

#[derive(Clone, Debug)]
pub struct Measurement {
    /// Scene-unique; assigned by [`Scene::add_measurement`].
    pub id: u64,
    pub kind: MeasureKind,
    /// Two for Distance and Height, two or more for Polyline, three or more for Area.
    pub points: Vec<MeasurementEndpoint>,
}

/// The measure tool owns only an incomplete first endpoint; finished
/// measurements live in [`Scene::measurements`].
#[derive(Default)]
pub struct MeasurementTool {
    pub pending: Option<MeasurementEndpoint>,
}

impl MeasurementTool {
    /// The first click stores an endpoint; the second completes a measurement.
    pub fn click(&mut self, endpoint: MeasurementEndpoint) -> Option<Measurement> {
        match self.pending.take() {
            Some(first) => Some(Measurement {
                id: 0,
                kind: MeasureKind::Distance,
                points: vec![first, endpoint],
            }),
            None => {
                self.pending = Some(endpoint);
                None
            }
        }
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }
}

pub fn endpoint_distance(
    a: DVec3,
    ta: &Transform,
    oa: DVec3,
    b: DVec3,
    tb: &Transform,
    ob: DVec3,
) -> f64 {
    ta.local_to_world(a, oa).distance(tb.local_to_world(b, ob))
}

/// A stable endpoint for a picked point of a cloud that is still open.
pub fn endpoint(scene: &Scene, point: &PointRef) -> Option<MeasurementEndpoint> {
    let cloud = scene.clouds.iter().find(|cloud| cloud.key == point.cloud)?;
    Some(MeasurementEndpoint {
        persistent_cloud_id: cloud.persistent_cloud_id,
        source_identity: cloud.source_identity.clone(),
        node_name: point.node_name.clone(),
        record_index: point.record_index,
        local_position: point.local_position,
    })
}

impl MeasurementEndpoint {
    /// World position on the open cloud it was picked on; `None` once that
    /// cloud is closed or its source identity changed.
    pub fn world(&self, scene: &Scene) -> Option<DVec3> {
        let cloud = scene.clouds.iter().find(|cloud| {
            cloud.persistent_cloud_id == self.persistent_cloud_id
                && cloud.source_identity.same_content(&self.source_identity)
        })?;
        Some(cloud.view.transform.local_to_world(
            self.local_position,
            DVec3::from_array(cloud.metadata.offset),
        ))
    }
}

impl Measurement {
    /// `None` when any vertex no longer resolves.
    pub fn world_points(&self, scene: &Scene) -> Option<Vec<DVec3>> {
        self.points.iter().map(|end| end.world(scene)).collect()
    }

    /// Distance in source units under the clouds' current transforms: first
    /// to last vertex.
    pub fn world_distance(&self, scene: &Scene) -> Option<f64> {
        let points = self.world_points(scene)?;
        Some(points.first()?.distance(*points.last()?))
    }
}

/// Per-axis delta line shown under a highlighted measure and in the Measures list.
pub fn delta_text(delta: DVec3) -> String {
    format!("Δx {:.2} · Δy {:.2} · Δz {:.2}", delta.x, delta.y, delta.z)
}

/// Viewport label: "#n · length", plus the delta line when highlighted.
pub fn measure_label(number: usize, ends: [DVec3; 2], selected: bool) -> String {
    let mut label = format!("#{number} · {:.3}", ends[0].distance(ends[1]));
    if selected {
        label.push('\n');
        label.push_str(&delta_text(ends[1] - ends[0]));
    }
    label
}

#[cfg(test)]
mod tests {
    use cirrus_render::{Camera, PointRef, Transform};
    use glam::{DQuat, DVec3};

    use super::{
        delta_text, endpoint, endpoint_distance, measure_label, MeasureKind, Measurement,
        MeasurementTool,
    };
    use crate::scene::project_segment;
    use crate::scene::tests::two_cloud_scene;
    use crate::viewport::Inspector;

    fn point(scene: &crate::scene::Scene, index: usize, local: DVec3) -> PointRef {
        PointRef {
            cloud: scene.clouds[index].key,
            node_name: "r0".to_owned(),
            record_index: 7,
            local_position: local,
        }
    }

    #[test]
    fn measure_label_formats() {
        let ends = [DVec3::ZERO, DVec3::new(3.0, 4.0, 0.0)];
        assert_eq!(delta_text(ends[1]), "Δx 3.00 · Δy 4.00 · Δz 0.00");
        assert_eq!(measure_label(3, ends, false), "#3 · 5.000");
        assert_eq!(
            measure_label(3, ends, true),
            "#3 · 5.000\nΔx 3.00 · Δy 4.00 · Δz 0.00"
        );
    }

    #[test]
    fn unit_distance_survives_large_offset_and_transform() {
        let mut t = Transform::identity(glam::DVec3::ZERO);
        t.rotation = glam::DQuat::from_rotation_z(0.6);
        t.translation = glam::DVec3::new(10.0, 20.0, 30.0);
        let offset = glam::DVec3::new(700000.0, 9500000.0, 100.0);
        let d = endpoint_distance(glam::DVec3::ZERO, &t, offset, glam::DVec3::X, &t, offset);
        assert!((d - 1.0).abs() < 0.01);
    }

    #[test]
    fn second_click_completes_and_escape_rejects_late_hits() {
        let scene = two_cloud_scene();
        let a = endpoint(&scene, &point(&scene, 0, DVec3::ZERO)).unwrap();
        let b = endpoint(&scene, &point(&scene, 1, DVec3::X)).unwrap();
        let mut tool = MeasurementTool::default();
        assert!(tool.click(a.clone()).is_none());
        assert!(tool.pending.is_some());
        let measurement = tool.click(b.clone()).unwrap();
        assert!(tool.pending.is_none());
        assert_eq!(measurement.points[0].local_position, DVec3::ZERO);
        assert_eq!(measurement.points[1].local_position, DVec3::X);

        // Escape cancels the first endpoint and bumps the pick epoch, so a
        // readback for the old request no longer counts as a click.
        let mut inspector = Inspector::default();
        assert!(tool.click(a).is_none());
        let late = 0;
        assert!(inspector.is_current(late));
        tool.cancel();
        inspector.invalidate();
        assert!(tool.pending.is_none());
        assert!(!inspector.is_current(late));
        assert!(tool.click(b).is_none());
    }

    #[test]
    fn endpoints_follow_their_clouds_independently() {
        let mut scene = two_cloud_scene();
        let measurement = Measurement {
            id: 0,
            kind: MeasureKind::Distance,
            points: vec![
                endpoint(&scene, &point(&scene, 0, DVec3::ZERO)).unwrap(),
                endpoint(&scene, &point(&scene, 1, DVec3::ZERO)).unwrap(),
            ],
        };
        // Offsets are [-1; 3] and [1; 3].
        let before = measurement.world_distance(&scene).unwrap();
        assert!((before - 12.0_f64.sqrt()).abs() < 1e-9);
        let key = scene.clouds[1].key;
        let mut moved = scene.clouds[1].view.transform;
        moved.translation = DVec3::new(-2.0, -2.0, 0.0);
        scene.set_transform(key, moved).unwrap();
        assert!((measurement.world_distance(&scene).unwrap() - 2.0).abs() < 1e-9);
        let [a, b]: [DVec3; 2] = measurement
            .world_points(&scene)
            .unwrap()
            .try_into()
            .unwrap();
        assert!((b - a).abs_diff_eq(DVec3::new(0.0, 0.0, 2.0), 1e-9));
    }

    #[test]
    fn rigid_transform_preserves_same_cloud_distance() {
        let mut scene = two_cloud_scene();
        let measurement = Measurement {
            id: 0,
            kind: MeasureKind::Distance,
            points: vec![
                endpoint(&scene, &point(&scene, 0, DVec3::new(0.2, 0.1, 0.0))).unwrap(),
                endpoint(&scene, &point(&scene, 0, DVec3::new(0.2, 0.1, 3.0))).unwrap(),
            ],
        };
        let key = scene.clouds[0].key;
        let mut turned = scene.clouds[0].view.transform;
        turned.rotation = DQuat::from_rotation_x(1.1);
        turned.translation = DVec3::new(5.0, -3.0, 8.0);
        scene.set_transform(key, turned).unwrap();
        assert!((measurement.world_distance(&scene).unwrap() - 3.0).abs() < 1e-9);
    }

    #[test]
    fn scaled_cloud_measures_world_distance() {
        let mut scene = two_cloud_scene();
        let measurement = Measurement {
            id: 0,
            kind: MeasureKind::Distance,
            points: vec![
                endpoint(&scene, &point(&scene, 0, DVec3::new(0.2, 0.1, 0.0))).unwrap(),
                endpoint(&scene, &point(&scene, 0, DVec3::new(0.2, 0.1, 3.0))).unwrap(),
            ],
        };
        let key = scene.clouds[0].key;
        let mut scaled = scene.clouds[0].view.transform;
        scaled.rotation = DQuat::from_rotation_x(1.1);
        scaled.translation = DVec3::new(5.0, -3.0, 8.0);
        scaled.scale = 2.5;
        scene.set_transform(key, scaled).unwrap();
        assert!((measurement.world_distance(&scene).unwrap() - 7.5).abs() < 1e-9);
    }

    #[test]
    fn changed_missing_or_closed_clouds_never_resolve() {
        let mut scene = two_cloud_scene();
        let measurement = Measurement {
            id: 0,
            kind: MeasureKind::Distance,
            points: vec![
                endpoint(&scene, &point(&scene, 0, DVec3::ZERO)).unwrap(),
                endpoint(&scene, &point(&scene, 1, DVec3::ZERO)).unwrap(),
            ],
        };
        let mut other = scene.clouds[1].key;
        other.generation += 1;
        let stray = PointRef {
            cloud: other,
            ..point(&scene, 1, DVec3::ZERO)
        };
        assert!(endpoint(&scene, &stray).is_none());

        scene.add_measurement(measurement.clone());
        let identity = &mut scene.clouds[1].source_identity.files;
        identity.push(cirrus_core::format::metadata::SourceFingerprint {
            path: "changed".to_owned(),
            size: 1,
            mtime: 1,
        });
        assert!(measurement.world_distance(&scene).is_none());
        scene.clouds[1].source_identity.files.clear();
        assert!(measurement.world_distance(&scene).is_some());
        scene.clouds[1].persistent_cloud_id = 9;
        assert!(measurement.world_distance(&scene).is_none());
        scene.clouds[1].persistent_cloud_id = 2;

        let revision = scene.revision;
        scene.remove_cloud(scene.clouds[0].key);
        assert!(scene.measurements.is_empty());
        assert!(scene.revision > revision);
    }

    #[test]
    fn added_measurements_keep_unique_ids_across_removals() {
        let mut scene = two_cloud_scene();
        let measurement = |scene: &crate::scene::Scene, cloud| Measurement {
            id: 0,
            kind: MeasureKind::Distance,
            points: vec![
                endpoint(scene, &point(scene, cloud, DVec3::ZERO)).unwrap(),
                endpoint(scene, &point(scene, cloud, DVec3::X)).unwrap(),
            ],
        };
        scene.add_measurement(measurement(&scene, 0));
        scene.add_measurement(measurement(&scene, 1));
        let ids = scene.measurements.iter().map(|m| m.id).collect::<Vec<_>>();
        assert_ne!(ids[0], ids[1]);
        scene.delete_measurement(0);
        scene.add_measurement(measurement(&scene, 1));
        assert_eq!(scene.measurements[0].id, ids[1]);
        assert!(!ids.contains(&scene.measurements[1].id));
    }

    #[test]
    fn markers_project_near_large_offsets() {
        let offset = DVec3::new(700_000.0, 9_500_000.0, 100.0);
        let bounds = cirrus_core::Aabb::new(
            (offset - DVec3::ONE).to_array(),
            (offset + DVec3::ONE).to_array(),
        );
        let camera = Camera::fit(bounds, 1.0);
        let viewport = [400, 400];
        let [center, _] = project_segment(&camera, viewport, offset, offset).unwrap();
        assert!(
            center.abs_diff_eq(glam::DVec2::splat(200.0), 1e-3),
            "{center:?}"
        );
        let [near, far] = project_segment(
            &camera,
            viewport,
            offset + DVec3::new(0.001, 0.0, 0.0),
            offset - DVec3::new(0.001, 0.0, 0.0),
        )
        .unwrap();
        assert!(near.distance(far) > 0.01, "{near:?} {far:?}");
    }
}
