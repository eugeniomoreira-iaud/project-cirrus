//! The section job: extracts each section's slab points and fits their lines.

use std::collections::HashMap;
use std::sync::Arc;

use cirrus_core::section::{extract_slab, fit_lines, Segment, SlabCloud};
use cirrus_core::{CancelToken, Octree};
use cirrus_render::CloudKey;
use glam::DVec3;

use crate::edits::LayerState;
use crate::export::local_to_world;
use crate::scene::Scene;
use crate::section::Section;

/// One section to extract, with the clouds it cuts.
pub struct SectionWork {
    pub section: Section,
    pub clouds: Vec<SlabCloud>,
    /// The clouds' names, in `clouds` order.
    pub names: Vec<String>,
    /// Whether to fit lines to the extracted points.
    pub fit: bool,
}

#[derive(Debug)]
pub struct SectionOutcome {
    pub id: u64,
    pub points: u64,
    /// The fitted lines when the work asked for a fit.
    pub lines: Option<Vec<Segment>>,
}

/// Shown clouds with an octree, as `SlabCloud`s for `section`; empty with no bounds.
pub fn slab_clouds(
    scene: &Scene,
    octrees: &HashMap<CloudKey, Arc<Octree>>,
    section: &Section,
) -> (Vec<SlabCloud>, Vec<String>) {
    let Some(bounds) = scene.all_bounds() else {
        return (Vec::new(), Vec::new());
    };
    let slab = section.clip_box(bounds);
    let layers = scene.edits.layers();
    let visible = scene.visible_classes();
    scene
        .clouds
        .iter()
        .filter(|cloud| scene.shown(cloud))
        .filter_map(|cloud| {
            let octree = octrees.get(&cloud.key)?.clone();
            let m = cloud
                .view
                .transform
                .local_to_world_matrix(DVec3::from_array(cloud.metadata.offset));
            let slab_cloud = SlabCloud {
                cloud: cirrus_core::export::ExportCloud {
                    octree,
                    layers: layers
                        .iter()
                        .filter(|edit| {
                            edit.cloud == cloud.persistent_cloud_id
                                && edit.state == LayerState::Active
                        })
                        .map(|edit| edit.layer.clone())
                        .collect(),
                    local_to_world: local_to_world(&cloud.view.transform, cloud.metadata.offset),
                },
                visible: visible.clone(),
                clip: cloud
                    .view
                    .clip
                    .filter(|clip| clip.active)
                    .map(|clip| clip.cloud_clip()),
                scene_clip: scene
                    .scene_clip
                    .filter(|clip| clip.active)
                    .map(|clip| clip.frame(m)),
                slab: slab.frame(m),
            };
            Some((slab_cloud, cloud.name.clone()))
        })
        .unzip()
}

/// Extracts each section, fits when `fit`; Task 5 adds the export argument.
pub fn run(
    work: Vec<SectionWork>,
    cancel: &CancelToken,
) -> cirrus_core::Result<Vec<SectionOutcome>> {
    work.into_iter()
        .map(|work| {
            let section = &work.section;
            let points = extract_slab(&work.clouds, section.uv_rows(), cancel)?;
            let lines = work
                .fit
                .then(|| fit_lines(&points, section.tolerance, section.min_length, cancel))
                .transpose()?;
            Ok(SectionOutcome {
                id: section.id,
                points: points.len() as u64,
                lines,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::two_cloud_scene;
    use crate::test_support::{lattice_cloud, room_slice};
    use std::sync::atomic::AtomicBool;

    /// A scene holding only the lattice room, with its octree.
    fn room_scene(dir: &std::path::Path) -> (Scene, HashMap<CloudKey, Arc<Octree>>) {
        let (cloud, octree) = lattice_cloud(dir, 1, &room_slice());
        let mut scene = two_cloud_scene();
        scene.clouds.clear();
        let key = cloud.key;
        scene.add_cloud(cloud).unwrap();
        (scene, HashMap::from([(key, octree)]))
    }

    fn fit_at(z: f64) -> (u64, SectionOutcome) {
        let dir = tempfile::tempdir().unwrap();
        let (scene, octrees) = room_scene(dir.path());
        let section = Section::horizontal(DVec3::new(2.0, 1.5, z), 0.2);
        let (clouds, names) = slab_clouds(&scene, &octrees, &section);
        let work = SectionWork {
            section,
            clouds,
            names,
            fit: true,
        };
        let total = octrees.values().map(|o| o.metadata().points).sum();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut outcomes = run(vec![work], &cancel).unwrap();
        (total, outcomes.remove(0))
    }

    #[test]
    fn fit_lines_job_finds_the_walls() {
        let (total, outcome) = fit_at(1.0);
        assert_eq!(outcome.points, total);
        assert_eq!(outcome.lines.unwrap().len(), 5);
    }

    #[test]
    fn empty_slab_fits_nothing() {
        let (_, outcome) = fit_at(50.0);
        assert_eq!(outcome.points, 0);
        assert_eq!(outcome.lines, Some(vec![]));
    }
}
