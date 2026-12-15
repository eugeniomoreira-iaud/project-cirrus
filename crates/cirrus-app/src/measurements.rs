//! Two-point distance measurements whose endpoints are stable cloud-local
//! records, so they follow cloud transforms and never outlive their source.

use cirrus_core::snap::{SnapKind, SnapMode};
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
    /// What the endpoint snapped to; None for the picked point itself.
    pub snap: Option<SnapKind>,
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

/// The measure tool owns only the unfinished vertices; finished
/// measurements live in [`Scene::measurements`].
pub struct MeasurementTool {
    pub kind: MeasureKind,
    pub pending: Vec<MeasurementEndpoint>,
    /// None = Nearest point.
    pub snap: Option<SnapMode>,
    /// Snap radius in metres.
    pub radius: f64,
}

impl Default for MeasurementTool {
    fn default() -> Self {
        Self {
            kind: MeasureKind::default(),
            pending: Vec::new(),
            snap: None,
            radius: 0.25,
        }
    }
}

/// "on a plane", "edge of 2 planes", "corner of 3 planes"; None → "nearest point".
pub fn snap_text(kind: Option<SnapKind>) -> &'static str {
    match kind {
        Some(SnapKind::Plane) => "on a plane",
        Some(SnapKind::Edge) => "edge of 2 planes",
        Some(SnapKind::Corner) => "corner of 3 planes",
        None => "nearest point",
    }
}

impl MeasurementTool {
    /// Distance/Height complete on the second point. Polyline/Area push; a
    /// point on the same record as the last vertex calls `finish`.
    pub fn click(&mut self, endpoint: MeasurementEndpoint) -> Option<Measurement> {
        let chain = matches!(self.kind, MeasureKind::Polyline | MeasureKind::Area);
        if chain
            && self
                .pending
                .last()
                .is_some_and(|last| last.same_record(&endpoint))
        {
            return self.finish();
        }
        self.pending.push(endpoint);
        if chain || self.pending.len() < 2 {
            return None;
        }
        self.finish()
    }

    /// Polyline >= 2, Area >= 3 vertices: takes them as a measure; else None, pending kept.
    pub fn finish(&mut self) -> Option<Measurement> {
        let needed = match self.kind {
            MeasureKind::Area => 3,
            _ => 2,
        };
        (self.pending.len() >= needed).then(|| Measurement {
            id: 0,
            kind: self.kind,
            points: std::mem::take(&mut self.pending),
        })
    }

    /// Drops the last vertex; false when none.
    pub fn pop(&mut self) -> bool {
        self.pending.pop().is_some()
    }

    pub fn cancel(&mut self) {
        self.pending.clear();
    }

    /// Changes mode; drops pending vertices when the kind changes.
    pub fn set_kind(&mut self, kind: MeasureKind) {
        if self.kind != kind {
            self.cancel();
        }
        self.kind = kind;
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
        snap: None,
    })
}

impl MeasurementEndpoint {
    fn same_record(&self, other: &Self) -> bool {
        self.persistent_cloud_id == other.persistent_cloud_id
            && self.node_name == other.node_name
            && self.record_index == other.record_index
    }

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

/// Length of the path through `points`; `closed` adds the last-to-first edge.
pub fn path_length(points: &[DVec3], closed: bool) -> f64 {
    let open: f64 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    match (closed, points.first(), points.last()) {
        (true, Some(first), Some(last)) if points.len() > 2 => open + last.distance(*first),
        _ => open,
    }
}

/// |Newell vector| of the closed polygon, relative to points[0]; 0 for < 3 points.
pub fn newell_area(points: &[DVec3]) -> f64 {
    if points.len() < 3 {
        return 0.0;
    }
    let origin = points[0];
    let sum = (0..points.len()).fold(DVec3::ZERO, |acc, i| {
        let a = points[i] - origin;
        let b = points[(i + 1) % points.len()] - origin;
        acc + a.cross(b)
    });
    sum.length() * 0.5
}

/// (|Δz|, horizontal distance) between two points.
pub fn height(a: DVec3, b: DVec3) -> (f64, f64) {
    ((b.z - a.z).abs(), a.truncate().distance(b.truncate()))
}

/// Viewport label: "#n · length"; a selected Distance adds the delta line.
pub fn measure_label(number: usize, kind: MeasureKind, points: &[DVec3], selected: bool) -> String {
    let mut label = match kind {
        MeasureKind::Distance | MeasureKind::Polyline => {
            format!("#{number} · {:.3}", path_length(points, false))
        }
        MeasureKind::Area => format!("#{number} · {:.3}", newell_area(points)),
        MeasureKind::Height => format!("#{number} · Δz {:.3}", height(points[0], points[1]).0),
    };
    if selected && kind == MeasureKind::Distance {
        label.push('\n');
        label.push_str(&delta_text(points[1] - points[0]));
    }
    label
}

/// What the viewport draws: the points, Area closed, Height as [higher, elbow, lower].
pub fn mark_path(kind: MeasureKind, points: &[DVec3]) -> (Vec<DVec3>, bool) {
    match kind {
        MeasureKind::Height if points.len() == 2 => {
            let (high, low) = if points[0].z >= points[1].z {
                (points[0], points[1])
            } else {
                (points[1], points[0])
            };
            (vec![high, DVec3::new(low.x, low.y, high.z), low], false)
        }
        _ => (points.to_vec(), kind == MeasureKind::Area),
    }
}

/// Measures row text, e.g. "#4 23.418 · 5 legs".
pub fn measure_row(number: usize, kind: MeasureKind, points: &[DVec3]) -> String {
    match kind {
        MeasureKind::Distance => format!("#{number} {:.3}", path_length(points, false)),
        MeasureKind::Polyline => format!(
            "#{number} {:.3} · {} legs",
            path_length(points, false),
            points.len() - 1
        ),
        MeasureKind::Area => format!(
            "#{number} {:.3} · perimeter {:.3}",
            newell_area(points),
            path_length(points, true)
        ),
        MeasureKind::Height => {
            let (dz, horizontal) = height(points[0], points[1]);
            format!("#{number} Δz {dz:.3} · horizontal {horizontal:.3}")
        }
    }
}

#[cfg(test)]
mod tests {
    use cirrus_render::{Camera, PointRef, Transform};
    use glam::{DQuat, DVec3};

    use super::{
        delta_text, endpoint, endpoint_distance, height, mark_path, measure_label, measure_row,
        newell_area, path_length, MeasureKind, Measurement, MeasurementTool,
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

    fn unit_square() -> Vec<DVec3> {
        vec![DVec3::ZERO, DVec3::X, DVec3::new(1.0, 1.0, 0.0), DVec3::Y]
    }

    #[test]
    fn measure_label_formats() {
        let ends = [DVec3::ZERO, DVec3::new(3.0, 4.0, 0.0)];
        let d = MeasureKind::Distance;
        assert_eq!(delta_text(ends[1]), "Δx 3.00 · Δy 4.00 · Δz 0.00");
        assert_eq!(measure_label(3, d, &ends, false), "#3 · 5.000");
        assert_eq!(
            measure_label(3, d, &ends, true),
            "#3 · 5.000\nΔx 3.00 · Δy 4.00 · Δz 0.00"
        );
        let path = [ends[0], DVec3::new(3.0, 0.0, 0.0), ends[1]];
        assert_eq!(
            measure_label(4, MeasureKind::Polyline, &path, true),
            "#4 · 7.000"
        );
        assert_eq!(
            measure_label(5, MeasureKind::Area, &unit_square(), true),
            "#5 · 1.000"
        );
        let h = [DVec3::new(0.0, 0.0, 1.0), DVec3::new(3.0, 4.0, 4.204)];
        assert_eq!(
            measure_label(6, MeasureKind::Height, &h, true),
            "#6 · Δz 3.204"
        );
    }

    #[test]
    fn mark_path_shapes() {
        let square = unit_square();
        assert_eq!(
            mark_path(MeasureKind::Area, &square[..3]),
            (square[..3].to_vec(), true)
        );
        assert_eq!(
            mark_path(MeasureKind::Polyline, &square[..3]),
            (square[..3].to_vec(), false)
        );
        let (low, high) = (DVec3::new(0.0, 0.0, 1.0), DVec3::new(3.0, 4.0, 4.0));
        let want = (vec![high, DVec3::new(0.0, 0.0, 4.0), low], false);
        assert_eq!(mark_path(MeasureKind::Height, &[low, high]), want);
        assert_eq!(mark_path(MeasureKind::Height, &[high, low]), want);
    }

    #[test]
    fn measure_row_formats() {
        let two = [DVec3::ZERO, DVec3::new(3.0, 0.0, 0.0)];
        assert_eq!(measure_row(1, MeasureKind::Distance, &two), "#1 3.000");
        let path = [
            DVec3::ZERO,
            DVec3::new(3.0, 0.0, 0.0),
            DVec3::new(3.0, 4.0, 0.0),
        ];
        assert_eq!(
            measure_row(4, MeasureKind::Polyline, &path),
            "#4 7.000 · 2 legs"
        );
        assert_eq!(
            measure_row(5, MeasureKind::Area, &unit_square()),
            "#5 1.000 · perimeter 4.000"
        );
        let h = [DVec3::new(0.0, 0.0, 1.0), DVec3::new(3.0, 4.0, 4.204)];
        assert_eq!(
            measure_row(6, MeasureKind::Height, &h),
            "#6 Δz 3.204 · horizontal 5.000"
        );
    }

    #[test]
    fn newell_area_of_a_unit_square_at_any_tilt() {
        let square = unit_square();
        assert!((newell_area(&square) - 1.0).abs() < 1e-12);
        let q = DQuat::from_euler(glam::EulerRot::XYZ, 0.3, -0.7, 1.1);
        let moved: Vec<DVec3> = square
            .iter()
            .map(|p| q * *p + DVec3::new(500_000.0, 4_000_000.0, 40.0))
            .collect();
        assert!((newell_area(&moved) - 1.0).abs() < 1e-9);
        let reversed: Vec<DVec3> = moved.iter().rev().copied().collect();
        assert!((newell_area(&reversed) - 1.0).abs() < 1e-9);
        assert_eq!(newell_area(&square[..2]), 0.0);
    }

    #[test]
    fn newell_area_of_an_l_shape() {
        let l: Vec<DVec3> = [(0., 0.), (2., 0.), (2., 1.), (1., 1.), (1., 2.), (0., 2.)]
            .iter()
            .map(|&(x, y)| DVec3::new(x, y, 0.0))
            .collect();
        assert!((newell_area(&l) - 3.0).abs() < 1e-12);
    }

    #[test]
    fn path_length_open_and_closed() {
        let p = [
            DVec3::ZERO,
            DVec3::new(3.0, 0.0, 0.0),
            DVec3::new(3.0, 4.0, 0.0),
        ];
        assert_eq!(path_length(&p, false), 7.0);
        assert_eq!(path_length(&p, true), 12.0);
    }

    #[test]
    fn height_gives_dz_and_horizontal() {
        let (a, b) = (DVec3::new(0.0, 0.0, 1.0), DVec3::new(3.0, 4.0, 4.204));
        for (x, y) in [(a, b), (b, a)] {
            let (dz, h) = height(x, y);
            assert!((dz - 3.204).abs() < 1e-12 && (h - 5.0).abs() < 1e-12);
        }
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
        assert_eq!(tool.pending.len(), 1);
        let measurement = tool.click(b.clone()).unwrap();
        assert!(tool.pending.is_empty());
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
        assert!(tool.pending.is_empty());
        assert!(!inspector.is_current(late));
        assert!(tool.click(b).is_none());
    }

    fn at(scene: &crate::scene::Scene, record: u32) -> super::MeasurementEndpoint {
        let mut p = point(scene, 0, DVec3::ZERO);
        p.record_index = record;
        endpoint(scene, &p).unwrap()
    }

    #[test]
    fn polyline_clicks_finish_on_a_repeat_or_enter() {
        let scene = two_cloud_scene();
        let (a, b, c) = (at(&scene, 1), at(&scene, 2), at(&scene, 3));
        let mut tool = MeasurementTool {
            kind: MeasureKind::Polyline,
            ..Default::default()
        };
        for p in [&a, &b, &c] {
            assert!(tool.click(p.clone()).is_none());
        }
        let m = tool.click(c.clone()).unwrap();
        assert_eq!(m.kind, MeasureKind::Polyline);
        let rec: Vec<_> = m.points.iter().map(|p| p.record_index).collect();
        assert_eq!(rec, [1, 2, 3]);
        assert!(tool.pending.is_empty());
        tool.click(a);
        tool.click(b);
        assert_eq!(tool.finish().unwrap().points.len(), 2);
    }

    #[test]
    fn area_needs_three_vertices() {
        let scene = two_cloud_scene();
        let (a, b, c) = (at(&scene, 1), at(&scene, 2), at(&scene, 3));
        let mut tool = MeasurementTool {
            kind: MeasureKind::Area,
            ..Default::default()
        };
        tool.click(a);
        tool.click(b.clone());
        assert!(tool.click(b).is_none());
        assert_eq!(tool.pending.len(), 2);
        assert!(tool.finish().is_none());
        tool.click(c);
        let m = tool.finish().unwrap();
        assert_eq!((m.kind, m.points.len()), (MeasureKind::Area, 3));
    }

    #[test]
    fn pop_and_set_kind() {
        let scene = two_cloud_scene();
        let (a, b) = (at(&scene, 1), at(&scene, 2));
        let mut tool = MeasurementTool {
            kind: MeasureKind::Polyline,
            ..Default::default()
        };
        tool.click(a.clone());
        tool.click(b);
        assert!(tool.pop());
        assert_eq!(tool.pending.len(), 1);
        assert!(tool.pop());
        assert!(!tool.pop());
        tool.click(a);
        tool.set_kind(MeasureKind::Height);
        assert!(tool.pending.is_empty());
        tool.click(at(&scene, 5));
        tool.set_kind(MeasureKind::Height);
        assert_eq!(tool.pending.len(), 1);
    }

    #[test]
    fn height_completes_on_the_second_point() {
        let scene = two_cloud_scene();
        let mut tool = MeasurementTool {
            kind: MeasureKind::Height,
            ..Default::default()
        };
        assert!(tool.click(at(&scene, 1)).is_none());
        let m = tool.click(at(&scene, 2)).unwrap();
        assert_eq!((m.kind, m.points.len()), (MeasureKind::Height, 2));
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
        let path = [
            offset,
            offset + DVec3::X * 0.5,
            offset + DVec3::new(0.5, 0.5, 0.0),
        ];
        for leg in path.windows(2) {
            let [a, b] = project_segment(&camera, viewport, leg[0], leg[1]).unwrap();
            assert!(a.distance(b) > 1.0, "{a:?} {b:?}");
        }
    }
}
