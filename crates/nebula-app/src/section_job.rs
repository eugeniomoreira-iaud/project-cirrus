//! The section job: extracts each section's slab points and fits their lines.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::DVec3;
use nebula_core::section::{extract_slab, fit_lines, thin, write_dxf, Segment, SlabCloud};
use nebula_core::{CancelToken, Error, Octree};
use nebula_render::CloudKey;

use crate::edits::LayerState;
use crate::export::{file_paths, local_to_world};
use crate::report::{Block, Cell, Chart, Kind, OperationReport, Series, Table};
use crate::scene::Scene;
use crate::section::Section;

/// Width of a "Line-fit residuals" bin, in millimetres.
const RESIDUAL_BIN_MM: f64 = 0.5;

/// Where and what Export section writes.
pub struct SectionExport {
    pub folder: PathBuf,
    /// Point spacing in metres: one DXF point per cell of this size.
    pub spacing: f64,
    pub points: bool,
    pub lines: bool,
    /// EPSG code for the DXF comments and the report.
    pub crs: Option<u32>,
}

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
                cloud: nebula_core::export::ExportCloud {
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
                    fields: Vec::new(),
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

/// (`<name>.dxf`, `<name>-report`) per name, unique within the list.
pub fn section_files(folder: &Path, names: &[String]) -> Vec<(PathBuf, PathBuf)> {
    file_paths(folder, names, false)
        .into_iter()
        .map(|file| {
            let dxf = file.with_extension("dxf");
            let stem = dxf.file_stem().unwrap_or_default().to_string_lossy();
            let report = folder.join(format!("{stem}-report"));
            (dxf, report)
        })
        .collect()
}

/// The first of the files or folders that already exists.
pub fn section_conflict(files: &[(PathBuf, PathBuf)]) -> Option<PathBuf> {
    files
        .iter()
        .flat_map(|(dxf, report)| [dxf, report])
        .find(|path| path.exists())
        .cloned()
}

/// "Line-fit residuals": segment counts per 0.5 mm RMS bin; empty with no lines.
pub fn section_charts(section: &Section) -> Vec<Chart> {
    let bins: Vec<usize> = section
        .lines
        .iter()
        .map(|line| (line.rms * 1000.0 / RESIDUAL_BIN_MM) as usize)
        .collect();
    let Some(&last) = bins.iter().max() else {
        return Vec::new();
    };
    let mut counts = vec![0u32; last + 1];
    for bin in bins {
        counts[bin] += 1;
    }
    let mut points: Vec<[f64; 2]> = counts
        .iter()
        .enumerate()
        .map(|(i, &n)| [i as f64 * RESIDUAL_BIN_MM, n as f64])
        .collect();
    points.push([counts.len() as f64 * RESIDUAL_BIN_MM, counts[last] as f64]);
    vec![Chart {
        title: "Line-fit residuals".to_owned(),
        x_label: "Segment RMS (mm)".to_owned(),
        y_label: "Segments".to_owned(),
        series: vec![Series {
            name: "Segments".to_owned(),
            kind: Kind::Step,
            points,
        }],
        markers: None,
        band: None,
        y_from_zero: true,
    }]
}

/// Spec 7.3; `timings` = extract, fit, write.
pub fn section_report(
    section: &Section,
    clouds: &[String],
    timings: [Duration; 3],
    crs: Option<u32>,
) -> OperationReport {
    let seconds = |d: Duration| format!("{:.2} s", d.as_secs_f64());
    let mut metadata: Vec<(String, String)> = [
        ("Clouds", clouds.join(", ")),
        ("Frame", section.frame_text()),
        ("Plane", section.plane_text()),
        ("Thickness", format!("{:.3} m", section.thickness)),
        (
            "Points",
            section
                .points
                .map_or("—".to_owned(), crate::app::format_count),
        ),
        ("Extract", seconds(timings[0])),
        ("Fit", seconds(timings[1])),
        ("Write", seconds(timings[2])),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect();
    metadata.splice(2..2, crate::report::crs_row(crs));
    let lines = Table {
        title: "Fitted lines".to_owned(),
        name: "lines".to_owned(),
        columns: [
            "u1_m", "v1_m", "u2_m", "v2_m", "length_m", "inliers", "rms_mm",
        ]
        .map(str::to_owned)
        .to_vec(),
        rows: section
            .lines
            .iter()
            .map(|line| {
                [
                    line.u1,
                    line.v1,
                    line.u2,
                    line.v2,
                    line.length(),
                    line.inliers as f64,
                    line.rms * 1000.0,
                ]
                .map(Cell::Num)
                .to_vec()
            })
            .collect(),
    };
    let mut blocks = vec![Block::Table(lines)];
    blocks.extend(section_charts(section).into_iter().map(Block::Chart));
    OperationReport {
        title: section.name.clone(),
        metadata,
        blocks,
    }
}

/// Extracts each section and fits when `fit`; with `export`, writes each
/// section's DXF and report, removing everything it wrote on any error.
pub fn run(
    work: Vec<SectionWork>,
    export: Option<&SectionExport>,
    cancel: &CancelToken,
) -> nebula_core::Result<Vec<SectionOutcome>> {
    let names: Vec<String> = work.iter().map(|w| w.section.name.clone()).collect();
    let files = export.map_or_else(Vec::new, |e| section_files(&e.folder, &names));
    if let Some(path) = section_conflict(&files) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        return Err(Error::Invalid(format!(
            "{name} already exists there. Choose another folder."
        )));
    }
    let mut created: Vec<PathBuf> = Vec::new();
    let result: nebula_core::Result<Vec<SectionOutcome>> = work
        .into_iter()
        .enumerate()
        .map(|(index, work)| {
            let section = &work.section;
            let start = Instant::now();
            let points = extract_slab(&work.clouds, section.uv_rows(), cancel)?;
            let extracted = start.elapsed();
            let start = Instant::now();
            let lines = work
                .fit
                .then(|| fit_lines(&points, section.tolerance, section.min_length, cancel))
                .transpose()?;
            let fitted = start.elapsed();
            let outcome = SectionOutcome {
                id: section.id,
                points: points.len() as u64,
                lines,
            };
            if let (Some(export), Some((dxf, report))) = (export, files.get(index)) {
                let start = Instant::now();
                let mut section = section.clone();
                section.points = Some(outcome.points);
                if let Some(lines) = &outcome.lines {
                    section.lines = lines.clone();
                }
                let points = if export.points {
                    thin(&points, export.spacing)
                } else {
                    Vec::new()
                };
                let lines: &[Segment] = if export.lines { &section.lines } else { &[] };
                let mut comments = vec![
                    format!("Nebula {}", env!("CARGO_PKG_VERSION")),
                    format!("Section: {}", section.name),
                    format!("Frame: {}", section.frame_text()),
                    "units: metres".to_owned(),
                ];
                if let Some(code) = export.crs {
                    comments.insert(3, format!("CRS: EPSG:{code}"));
                }
                let file = std::fs::File::create_new(dxf)?;
                created.push(dxf.clone());
                let mut out = std::io::BufWriter::new(file);
                write_dxf(&mut out, &comments, &points, lines)?;
                out.flush()?;
                let written = start.elapsed();
                std::fs::create_dir(report)?;
                created.push(report.clone());
                section_report(
                    &section,
                    &work.names,
                    [extracted, fitted, written],
                    export.crs,
                )
                .write(report)
                .map_err(Error::Invalid)?;
            }
            Ok(outcome)
        })
        .collect();
    if result.is_err() {
        for path in created {
            let _ = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
        }
    }
    result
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

    /// Runs one fitting section at height `z` through the room, exporting to `export`.
    fn run_at(
        z: f64,
        export: Option<&SectionExport>,
        cancelled: bool,
    ) -> (u64, nebula_core::Result<Vec<SectionOutcome>>) {
        let dir = tempfile::tempdir().unwrap();
        let (scene, octrees) = room_scene(dir.path());
        let mut section = Section::horizontal(DVec3::new(2.0, 1.5, z), 0.2);
        section.name = "Section 1".to_owned();
        let (clouds, names) = slab_clouds(&scene, &octrees, &section);
        let work = SectionWork {
            section,
            clouds,
            names,
            fit: true,
        };
        let total = octrees.values().map(|o| o.metadata().points).sum();
        let cancel = Arc::new(AtomicBool::new(cancelled));
        (total, run(vec![work], export, &cancel))
    }

    fn fit_at(z: f64) -> (u64, SectionOutcome) {
        let (total, outcomes) = run_at(z, None, false);
        (total, outcomes.unwrap().remove(0))
    }

    fn export_to(folder: &std::path::Path) -> SectionExport {
        SectionExport {
            folder: folder.to_owned(),
            spacing: 0.01,
            points: true,
            lines: true,
            crs: None,
        }
    }

    #[test]
    fn section_files_name_each_section() {
        let folder = std::path::Path::new("out");
        let names = ["Section 1", "Section 1"].map(str::to_owned);
        let files = section_files(folder, &names);
        let expected = [
            ("Section 1.dxf", "Section 1-report"),
            ("Section 1 (2).dxf", "Section 1 (2)-report"),
        ]
        .map(|(dxf, report)| (folder.join(dxf), folder.join(report)));
        assert_eq!(files, expected);
    }

    #[test]
    fn export_writes_dxf_and_report() {
        let out = tempfile::tempdir().unwrap();
        let (_, outcomes) = run_at(1.0, Some(&export_to(out.path())), false);
        assert_eq!(outcomes.unwrap()[0].lines.as_ref().unwrap().len(), 5);
        let dxf = std::fs::read_to_string(out.path().join("Section 1.dxf")).unwrap();
        assert!(dxf.starts_with("999\n"));
        assert_eq!(dxf.lines().filter(|line| *line == "LINE").count(), 5);
        let report = out.path().join("Section 1-report");
        assert!(report.join("report.md").exists());
        let csv = std::fs::read_to_string(report.join("lines.csv")).unwrap();
        assert_eq!(csv.lines().count(), 6);
        assert!(report.join("chart-1-line-fit-residuals.svg").exists());
        assert!(!dxf.contains("CRS"));
        let md = std::fs::read_to_string(report.join("report.md")).unwrap();
        assert!(!md.contains("CRS"));

        let out = tempfile::tempdir().unwrap();
        let export = SectionExport {
            crs: Some(25829),
            ..export_to(out.path())
        };
        run_at(1.0, Some(&export), false).1.unwrap();
        let dxf = std::fs::read_to_string(out.path().join("Section 1.dxf")).unwrap();
        assert!(dxf.contains("999\nCRS: EPSG:25829\n"), "{dxf}");
        let md = std::fs::read_to_string(out.path().join("Section 1-report/report.md")).unwrap();
        assert!(
            md.contains("- Frame: ") && md.contains("- CRS: EPSG:25829"),
            "{md}"
        );
    }

    #[test]
    fn export_refuses_an_existing_file() {
        let out = tempfile::tempdir().unwrap();
        std::fs::create_dir(out.path().join("Section 1-report")).unwrap();
        let (_, outcomes) = run_at(1.0, Some(&export_to(out.path())), false);
        let error = outcomes.unwrap_err().to_string();
        assert!(error.contains("Section 1-report"), "{error}");
        assert!(!out.path().join("Section 1.dxf").exists());
    }

    #[test]
    fn export_checks_every_section_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let (scene, octrees) = room_scene(dir.path());
        let work: Vec<SectionWork> = (1..=2)
            .map(|n| {
                let mut section = Section::horizontal(DVec3::new(2.0, 1.5, 1.0), 0.2);
                section.name = format!("Section {n}");
                let (clouds, names) = slab_clouds(&scene, &octrees, &section);
                SectionWork {
                    section,
                    clouds,
                    names,
                    fit: true,
                }
            })
            .collect();
        let out = tempfile::tempdir().unwrap();
        std::fs::write(out.path().join("Section 2.dxf"), "keep").unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let error = run(work, Some(&export_to(out.path())), &cancel)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Section 2.dxf"), "{error}");
        assert!(!out.path().join("Section 1.dxf").exists());
        assert!(!out.path().join("Section 1-report").exists());
        assert!(out.path().join("Section 2.dxf").exists());
    }

    #[test]
    fn cancelled_export_leaves_nothing() {
        let out = tempfile::tempdir().unwrap();
        let (_, outcomes) = run_at(1.0, Some(&export_to(out.path())), true);
        assert!(matches!(outcomes, Err(nebula_core::Error::Cancelled)));
        assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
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
