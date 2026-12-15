//! Measure tool snapping: moves a picked endpoint onto a local plane, edge or corner.

use std::time::Instant;

use cirrus_core::c2c::C2cCloud;
use cirrus_core::field::field_nodes;
use cirrus_core::snap::{gather, snap};
use glam::DVec3;

use super::CirrusApp;
use crate::export::local_to_world;
use crate::measurements::MeasurementEndpoint;

impl CirrusApp {
    /// Gathers from every visible open cloud (engine loaded nodes, or every
    /// node without an engine), snaps, and returns the endpoint moved into
    /// the picked cloud's local frame with `snap` set, plus the guides
    /// (per plane a square of half-size radius around its centre, and a
    /// cross at the result). On Err: the endpoint unchanged and
    /// `edit_tool.message` = `<reason> · kept the nearest point`.
    pub(super) fn snap_endpoint(&mut self, endpoint: MeasurementEndpoint) -> MeasurementEndpoint {
        let Some(mode) = self.measure.snap else {
            return endpoint;
        };
        // ponytail: runs on the pick event on the UI thread; a job if a pick exceeds 50 ms.
        match self.try_snap(&endpoint, mode) {
            Ok((snapped, guides)) => {
                self.edit_tool.message = None;
                self.snap_guides = Some((Instant::now(), guides));
                snapped
            }
            Err(reason) => {
                self.edit_tool.message = Some(format!("{reason} · kept the nearest point"));
                endpoint
            }
        }
    }

    fn try_snap(
        &self,
        endpoint: &MeasurementEndpoint,
        mode: cirrus_core::snap::SnapMode,
    ) -> Result<(MeasurementEndpoint, Vec<[DVec3; 2]>), String> {
        let radius = self.measure.radius;
        let pick = endpoint
            .world(&self.scene)
            .ok_or("Snap: the picked cloud is closed")?;
        let mut points = Vec::new();
        for cloud in self.scene.clouds.iter().filter(|cloud| cloud.view.visible) {
            let Some(octree) = self.octrees.get(&cloud.key) else {
                continue;
            };
            let names = match &self.engine {
                Some(engine) => engine.loaded_nodes(cloud.key),
                None => field_nodes(octree)
                    .map_err(|error| format!("Snap: {error}"))?
                    .into_iter()
                    .map(|(name, _)| name)
                    .collect(),
            };
            let side = C2cCloud {
                octree,
                local_to_world: local_to_world(&cloud.view.transform, cloud.metadata.offset),
            };
            points.extend(
                gather(&side, &names, pick.to_array(), radius)
                    .map_err(|error| format!("Snap: {error}"))?,
            );
        }
        let snapped = snap(&points, pick.to_array(), mode, radius)?;
        let position = DVec3::from_array(snapped.position);
        let cloud = self
            .scene
            .clouds
            .iter()
            .find(|cloud| cloud.persistent_cloud_id == endpoint.persistent_cloud_id)
            .ok_or("Snap: the picked cloud is closed")?;
        let mut guides = Vec::new();
        for plane in &snapped.planes {
            let c = DVec3::from_array(plane.centre);
            let [u, v] = plane.axes.map(|a| DVec3::from_array(a) * radius);
            let corners = [c + u + v, c - u + v, c - u - v, c + u - v];
            guides.extend((0..4).map(|k| [corners[k], corners[(k + 1) % 4]]));
        }
        let arm = radius / 5.0;
        guides.extend(
            [DVec3::X, DVec3::Y, DVec3::Z].map(|a| [position - a * arm, position + a * arm]),
        );
        Ok((
            MeasurementEndpoint {
                local_position: cloud
                    .view
                    .transform
                    .world_to_local(position, DVec3::from_array(cloud.metadata.offset)),
                snap: Some(snapped.kind),
                ..endpoint.clone()
            },
            guides,
        ))
    }
}

#[cfg(test)]
mod tests {
    use cirrus_core::snap::{SnapKind, SnapMode};
    use glam::DVec3;

    use super::CirrusApp;
    use crate::app::tests::app_harness;
    use crate::measurements::MeasurementEndpoint;
    use crate::test_support::lattice_cloud;

    type Harness = egui_kittest::Harness<'static, CirrusApp>;

    /// Cloud 1 built from `points`; the endpoint is its point nearest `near`.
    fn app_with(
        dir: &std::path::Path,
        points: &[[f64; 3]],
        near: [f64; 3],
    ) -> (Harness, MeasurementEndpoint) {
        let (cloud, octree) = lattice_cloud(dir, 1, points);
        let d = |p: &[f64; 3]| DVec3::from_array(*p).distance(DVec3::from_array(near));
        let p = *points.iter().min_by(|a, b| d(a).total_cmp(&d(b))).unwrap();
        let endpoint = MeasurementEndpoint {
            persistent_cloud_id: cloud.persistent_cloud_id,
            source_identity: cloud.source_identity.clone(),
            node_name: "r".to_owned(),
            record_index: 0,
            local_position: cloud.view.transform.world_to_local(
                DVec3::from_array(p),
                DVec3::from_array(cloud.metadata.offset),
            ),
            snap: None,
        };
        let mut harness = app_harness();
        let app = harness.state_mut();
        app.startup_error = None;
        app.scene = crate::scene::tests::two_cloud_scene();
        app.scene.clouds.clear();
        app.octrees.insert(cloud.key, octree);
        app.scene.add_cloud(cloud).unwrap();
        (harness, endpoint)
    }

    #[test]
    fn snapped_corner_follows_its_cloud() {
        let dir = tempfile::tempdir().unwrap();
        let mut points = Vec::new();
        for i in 0..=80 {
            for j in 0..=80 {
                let (a, b) = (i as f64 * 0.005, j as f64 * 0.005);
                points.extend([[0.0, a, b], [a, 0.0, b], [a, b, 0.0]]);
            }
        }
        let (mut harness, endpoint) = app_with(dir.path(), &points, [0.02, 0.01, 0.015]);
        let app = harness.state_mut();
        app.measure.snap = Some(SnapMode::Intersection);
        let snapped = app.snap_endpoint(endpoint);
        assert_eq!(snapped.snap, Some(SnapKind::Corner));
        assert!(app.snap_guides.is_some());
        assert!(snapped.world(&app.scene).unwrap().length() < 1e-3);
        app.scene.clouds[0].view.transform.translation += DVec3::X;
        assert!(snapped.world(&app.scene).unwrap().distance(DVec3::X) < 1e-3);
    }

    #[test]
    fn failed_snap_keeps_the_nearest_point() {
        let dir = tempfile::tempdir().unwrap();
        let points: Vec<[f64; 3]> = (0..9)
            .map(|k| [(k % 3) as f64 * 0.01, (k / 3) as f64 * 0.01, 0.0])
            .collect();
        let (mut harness, endpoint) = app_with(dir.path(), &points, [0.0; 3]);
        let app = harness.state_mut();
        app.measure.snap = Some(SnapMode::Plane);
        let kept = app.snap_endpoint(endpoint.clone());
        assert_eq!(kept.local_position, endpoint.local_position);
        assert_eq!(kept.snap, None);
        assert_eq!(
            app.edit_tool.message.as_deref(),
            Some("Snap: too few points near the pick · kept the nearest point")
        );
    }
}
