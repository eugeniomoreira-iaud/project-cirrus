//! Export: the processing report that accompanies exported or saved work.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cirrus_core::edits::{filter_info, ClassIndex, FilterInfo, LayerKind, SelectOp};
use cirrus_core::export::{ExportOptions, ExportSummary};
use cirrus_core::Octree;
use cirrus_render::Transform;

use crate::classes::ClassTable;
use crate::edits::{EditLayer, LayerState};
use crate::scene::{rotation_degrees, SourceIdentity};

/// One cloud of the scene as an export or report reads it.
#[derive(Clone)]
pub struct ExportSource {
    /// Persistent cloud ID.
    pub id: u64,
    pub name: String,
    pub octree: Arc<Octree>,
    pub octree_path: PathBuf,
    pub identity: SourceIdentity,
    pub transform: Transform,
    pub offset: [f64; 3],
}

/// An exported LAS/LAZ file the report describes.
pub struct ExportFile<'a> {
    pub path: &'a Path,
    pub options: &'a ExportOptions,
    pub summary: &'a ExportSummary,
}

/// `{code} {name}` for an entry with a code, `{name}` for a deletion class,
/// `class {index}` when the table has no entry.
fn class_label(classes: &ClassTable, index: ClassIndex) -> String {
    match classes.entries().find(|entry| entry.index == index) {
        Some(entry) => match entry.code {
            Some(code) => format!("{code} {}", entry.name),
            None => entry.name.clone(),
        },
        None => format!("class {index}"),
    }
}

fn kind_text(kind: &LayerKind) -> String {
    match kind {
        LayerKind::Lasso(lasso) => format!("lasso, {} corners", lasso.polygon.len()),
        LayerKind::Plane(plane) => format!("plane, tolerance {:.3}", plane.tolerance),
        LayerKind::Filter(spec) => {
            use cirrus_core::edits::FilterSpec::*;
            let parameters = match *spec {
                StatisticalOutlier { k, n } => format!("k = {k}, n = {n:.2}"),
                RadiusOutlier {
                    radius,
                    min_neighbours,
                } => format!("r = {radius:.3}, N = {min_neighbours}"),
                SmallCluster { voxel, min_points } => format!("v = {voxel:.3}, M = {min_points}"),
            };
            format!("{} ({parameters})", spec.name())
        }
    }
}

fn op_text(op: &SelectOp) -> String {
    match op {
        SelectOp::Add(kind) => format!("+ {}", kind_text(kind)),
        SelectOp::Subtract(kind) => format!("− {}", kind_text(kind)),
        SelectOp::Invert => "invert".to_owned(),
    }
}

fn join_labels(classes: &ClassTable, indices: impl Iterator<Item = ClassIndex>) -> String {
    indices
        .map(|index| class_label(classes, index))
        .collect::<Vec<_>>()
        .join(", ")
}

fn export_section(out: &mut String, classes: &ClassTable, file: &ExportFile) {
    let ExportFile {
        path,
        options,
        summary,
    } = file;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let _ = writeln!(out, "## Export\n\n- File: `{name}`");
    let _ = writeln!(
        out,
        "- Format: LAS 1.4, point format {}{}",
        if options.rgb { 7 } else { 6 },
        if options.laz { ", LAZ" } else { "" },
    );
    let _ = writeln!(out, "- Points written: {}", summary.points);
    let [sx, sy, sz] = summary.scale;
    let [ox, oy, oz] = summary.offset;
    let _ = writeln!(
        out,
        "- Coordinates: scale {sx} {sy} {sz}, offset {ox:.4} {oy:.4} {oz:.4}. Scale is the finest octree step of the clouds in this file; offset is the first cloud's origin in world coordinates."
    );
    let (deleted, kept): (Vec<_>, Vec<_>) = options.classes.iter().partition(|&&c| c >= 256);
    let _ = writeln!(
        out,
        "- Classes: {}",
        join_labels(classes, kept.into_iter().copied())
    );
    if deleted.is_empty() {
        let _ = writeln!(out, "- Deleted points: left out.");
    } else {
        let _ = writeln!(
            out,
            "- Deleted points written with the withheld flag: {}",
            join_labels(classes, deleted.into_iter().copied())
        );
    }
    out.push('\n');
}

fn source_section(out: &mut String, source: &ExportSource) {
    let _ = writeln!(
        out,
        "### {}\n\n- Octree: `{}`",
        source.name,
        source.octree_path.display()
    );
    // The files the converter read, from the octree metadata; an octree
    // converted before the metadata recorded them lists its own files.
    let recorded = &source.octree.metadata().sources;
    let (label, files) = if recorded.is_empty() {
        ("Octree file", &source.identity.files)
    } else {
        ("Source", recorded)
    };
    for file in files {
        let _ = writeln!(
            out,
            "- {label}: `{}`, {} bytes, modified {} (Unix time)",
            file.path, file.size, file.mtime
        );
    }
    let t = &source.transform;
    // Rounded first so a tiny negative angle does not print as `-0.000`.
    let r = rotation_degrees(t.rotation).map(|degrees| (degrees * 1000.0).round() / 1000.0 + 0.0);
    let _ = writeln!(
        out,
        "- Transform: translation {:.4} {:.4} {:.4}, rotation {:.3}° {:.3}° {:.3}° (XYZ) about pivot {:.4} {:.4} {:.4}\n",
        t.translation.x, t.translation.y, t.translation.z, r.x, r.y, r.z, t.pivot.x, t.pivot.y, t.pivot.z
    );
}

/// The Markdown processing report for `sources`: the files read, their
/// transforms, every active edit and the papers behind the filters used. With
/// `file`, it also describes that exported LAS/LAZ file.
pub fn report(
    title: &str,
    sources: &[&ExportSource],
    layers: &[EditLayer],
    classes: &ClassTable,
    file: Option<ExportFile>,
) -> String {
    let mut out = format!(
        "# Processing report — {title}\n\nWritten by Cirrus {}. Source point data is never modified.\n\n",
        env!("CARGO_PKG_VERSION")
    );
    if let Some(file) = &file {
        export_section(&mut out, classes, file);
    }
    out.push_str("## Sources\n\n");
    for source in sources {
        source_section(&mut out, source);
    }
    let listed: Vec<(&EditLayer, &ExportSource)> = layers
        .iter()
        .filter(|layer| layer.state == LayerState::Active)
        .filter_map(|layer| {
            let source = sources.iter().find(|s| s.id == layer.cloud)?;
            Some((layer, *source))
        })
        .collect();
    out.push_str("## Edits\n\n");
    if listed.is_empty() {
        out.push_str("No edits.\n");
    } else {
        out.push_str("Edits in stack order. A point takes the class of the last edit that contains it. Each edit keeps the points it selected when it ran.\n\n| # | Cloud | Selection | Target | Points |\n|---|---|---|---|---|\n");
    }
    let mut cited: Vec<&'static FilterInfo> = Vec::new();
    for (edit, source) in listed {
        let spec = &edit.layer.spec;
        let selection = spec.ops.iter().map(op_text).collect::<Vec<_>>().join(" ");
        let running = if edit.layer.complete {
            ""
        } else {
            " (running)"
        };
        let _ = writeln!(
            out,
            "| {} | {} | {selection} | {} | {}{running} |",
            spec.id,
            source.name,
            class_label(classes, spec.target),
            edit.layer.members.point_count()
        );
        for op in &spec.ops {
            if let SelectOp::Add(LayerKind::Filter(f)) | SelectOp::Subtract(LayerKind::Filter(f)) =
                op
            {
                let info = filter_info(f);
                if !cited.iter().any(|seen| std::ptr::eq(*seen, info)) {
                    cited.push(info);
                }
            }
        }
    }
    if !cited.is_empty() {
        out.push_str("\n## Citations\n");
        for info in cited {
            let _ = writeln!(out, "\n### {}\n", info.name);
            for c in info.citations {
                let _ = writeln!(
                    out,
                    "- {}, \"{}\", {}, {}. {}",
                    c.authors, c.title, c.venue, c.year, c.link
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classes::{ClassEntry, ClassTable};
    use crate::test_support::write_test_tree;
    use cirrus_core::edits::{FilterSpec, Layer, LayerSpec, Members};
    use glam::DVec3;

    fn source(dir: &Path) -> ExportSource {
        let original = dir.join("scan.las");
        std::fs::write(&original, b"las").unwrap();
        let octree_path = dir.join("tree");
        write_test_tree(&octree_path, Some(&original), 0);
        ExportSource {
            id: 7,
            name: "Scan".to_owned(),
            octree: Arc::new(Octree::open(&octree_path).unwrap()),
            identity: SourceIdentity::from_cache(&octree_path).unwrap(),
            octree_path,
            transform: Transform::identity(DVec3::ZERO),
            offset: [0.0; 3],
        }
    }

    fn classes() -> ClassTable {
        let entry = |index, code, name: &str| ClassEntry {
            index,
            code,
            name: name.to_owned(),
            color: [0; 3],
            visible: true,
            export: true,
            user: false,
            highlight: false,
        };
        ClassTable::from_entries([
            entry(2, Some(2), "Ground"),
            entry(6, Some(6), "Building"),
            entry(256, None, "Deleted — Statistical outlier #2"),
        ])
    }

    fn layer(id: u64, kind: LayerKind, target: ClassIndex, state: LayerState) -> EditLayer {
        let mut members = Members::default();
        members.insert("r", 10, vec![0, 1, 2]);
        EditLayer {
            cloud: 7,
            layer: Layer {
                spec: LayerSpec {
                    id,
                    ops: vec![SelectOp::Add(kind)],
                    target,
                    visible: Vec::new(),
                    clip: None,
                },
                members,
                complete: true,
            },
            state,
        }
    }

    fn lasso() -> LayerKind {
        LayerKind::Lasso(cirrus_core::edits::LassoGeometry {
            polygon: vec![[0.0; 2]; 4],
            local_to_clip: [[0.0; 4]; 4],
            viewport: [1, 1],
        })
    }

    fn sor() -> LayerKind {
        LayerKind::Filter(FilterSpec::StatisticalOutlier { k: 6, n: 1.0 })
    }

    #[test]
    fn report_lists_sources_edits_and_citations() {
        let dir = tempfile::tempdir().unwrap();
        let source = source(dir.path());
        let layers = [
            layer(1, lasso(), 6, LayerState::Active),
            layer(2, sor(), 256, LayerState::Active),
            layer(3, lasso(), 2, LayerState::Undone),
            layer(4, lasso(), 2, LayerState::Pending),
            layer(5, sor(), 256, LayerState::Active),
        ];
        let text = report("Site", &[&source], &layers, &classes(), None);

        assert!(text.contains(&format!("- Octree: `{}`", source.octree_path.display())));
        let fingerprint = &source.octree.metadata().sources[0];
        assert!(text.contains(&format!(
            "- Source: `{}`, {} bytes, modified {} (Unix time)",
            fingerprint.path, fingerprint.size, fingerprint.mtime
        )));
        assert!(text.contains("- Transform: translation 0.0000 0.0000 0.0000, rotation 0.000° 0.000° 0.000° (XYZ) about pivot 0.0000 0.0000 0.0000"));
        let row1 = text
            .find("| 1 | Scan | + lasso, 4 corners | 6 Building | 3 |")
            .unwrap();
        let row2 = text
            .find("| 2 | Scan | + Statistical outlier (k = 6, n = 1.00) | Deleted — Statistical outlier #2 | 3 |")
            .unwrap();
        assert!(row1 < row2);
        assert!(!text.contains("| 3 | Scan |") && !text.contains("| 4 | Scan |"));
        assert!(text.contains("| 5 | Scan |"));
        let title =
            filter_info(&FilterSpec::StatisticalOutlier { k: 6, n: 1.0 }).citations[0].title;
        assert_eq!(text.matches(title).count(), 1);
        assert!(!text.contains("## Export"));
    }

    #[test]
    fn report_without_filters_has_no_citations() {
        let dir = tempfile::tempdir().unwrap();
        let source = source(dir.path());
        let layers = [layer(1, lasso(), 6, LayerState::Active)];
        let text = report("Site", &[&source], &layers, &classes(), None);
        assert!(!text.contains("## Citations"));
        let none = report("Site", &[&source], &[], &classes(), None);
        assert!(none.contains("No edits."));
    }

    #[test]
    fn report_describes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = source(dir.path());
        let options = ExportOptions {
            classes: vec![2, 6, 256],
            rgb: true,
            laz: true,
        };
        let summary = ExportSummary {
            points: 42,
            scale: [0.001; 3],
            offset: [0.0; 3],
        };
        let path = dir.path().join("scan.laz");
        let file = ExportFile {
            path: &path,
            options: &options,
            summary: &summary,
        };
        let text = report("Site", &[&source], &[], &classes(), Some(file));
        assert!(text.contains("- File: `scan.laz`"));
        assert!(text.contains("point format 7, LAZ"));
        assert!(text.contains("Points written: 42"));
        assert!(text.contains("scale 0.001 0.001 0.001"));
        assert!(text.contains("- Classes: 2 Ground, 6 Building\n"));
        assert!(text.contains(
            "- Deleted points written with the withheld flag: Deleted — Statistical outlier #2"
        ));
    }
}
