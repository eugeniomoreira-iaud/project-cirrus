//! Export: the processing report that accompanies exported or saved work.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use glam::DVec3;
use nebula_core::edits::{filter_info, Citation, ClassIndex, FilterInfo, LayerKind, SelectOp};
use nebula_core::export::{
    cut_bytes, export_las, ExportCloud, ExportOptions, ExportSummary, FieldSource,
};
use nebula_core::format::metadata::SourceFingerprint;
use nebula_core::{CancelToken, Error, Octree};
use nebula_render::Transform;

use crate::classes::ClassTable;
use crate::edits::{EditLayer, EditStack, LayerState};
use crate::scene::{ppm_text, rotation_degrees, SourceIdentity};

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
    /// The registration record's `source_line`, when the transform is still its result.
    pub registration: Option<String>,
    /// (field name, description, source): current whole-cloud run fields, oldest
    /// first, then the cache's stored fields. The description is the run title or
    /// "stored in the cache".
    pub fields: Vec<(String, String, FieldSource)>,
}

/// The names `fields` get in a LAS file: cut to 32 bytes, and numbered " 2", " 3"
/// when two become equal.
pub fn export_names(fields: &[String]) -> Vec<String> {
    let mut written: Vec<String> = Vec::new();
    for field in fields {
        let mut name = cut_bytes(field, 32).to_owned();
        for number in 2.. {
            if !written.contains(&name) {
                break;
            }
            let suffix = format!(" {number}");
            name = format!("{}{suffix}", cut_bytes(field, 32 - suffix.len()));
        }
        written.push(name);
    }
    written
}

/// An exported LAS/LAZ file the report describes.
pub struct ExportFile<'a> {
    pub path: &'a Path,
    pub options: &'a ExportOptions,
    /// The scene's names of `options.fields`, in order.
    pub field_names: &'a [String],
    pub summary: &'a ExportSummary,
    /// `{field} — {cloud}: {reason}` for each field left out.
    pub skipped: &'a [String],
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
        LayerKind::Class(class) => format!("class {class}"),
        LayerKind::Plane(plane) => format!(
            "plane, tolerance {:.3} (cloud-local source units)",
            plane.tolerance
        ),
        LayerKind::Filter(spec) => {
            use nebula_core::edits::FilterSpec::*;
            let parameters = match *spec {
                StatisticalOutlier { k, n } => format!("k = {k}, n = {n:.2}"),
                RadiusOutlier {
                    radius,
                    min_neighbours,
                } => format!("r = {radius:.3}, N = {min_neighbours}"),
                SmallCluster { voxel, min_points } => format!("v = {voxel:.3}, M = {min_points}"),
                Overlap { voxel, run } => format!("v = {voxel:.3}, run #{run}"),
                Ground {
                    rigidness,
                    cell,
                    max_distance,
                } => format!("rigidness = {rigidness}, cell = {cell:.2} m, max distance = {max_distance:.2} m"),
                HeightAboveGround { low, high, .. } => format!("{low:.2} to {high:.2} m"),
                Vegetation {
                    low,
                    high,
                    scatter_over,
                    planarity_under,
                    ..
                } => format!("{low:.2} to {high:.2} m, scatter > {scatter_over:.2}, planarity < {planarity_under:.2}"),
            };
            format!("{} ({parameters})", spec.name())
        }
    }
}

pub(crate) fn op_text(op: &SelectOp) -> String {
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

fn export_section(
    out: &mut String,
    classes: &ClassTable,
    sources: &[&ExportSource],
    file: &ExportFile,
) {
    let ExportFile {
        path,
        options,
        field_names,
        summary,
        skipped,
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
        "- Coordinates: scale {sx} {sy} {sz}, offset {ox:.4} {oy:.4} {oz:.4}. Scale is the finest octree step of the clouds in this file, after their transforms; offset is the first cloud's origin in world coordinates."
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
    if !options.fields.is_empty() || !skipped.is_empty() {
        out.push_str("## Scalar fields\n\n");
        for (field, scene_name) in options.fields.iter().zip(*field_names) {
            // `cloud (run title)` or `cloud (stored in the cache)`.
            let clouds: Vec<String> = sources
                .iter()
                .filter_map(|source| {
                    let (_, origin, _) = source.fields.iter().rev().find(|f| f.0 == *scene_name)?;
                    Some(format!("{} ({origin})", source.name))
                })
                .collect();
            let _ = write!(out, "- {}", field.name);
            if !clouds.is_empty() {
                let _ = write!(out, " — {}", clouds.join(", "));
            }
            out.push('\n');
        }
        for line in *skipped {
            let _ = writeln!(out, "- {line}");
        }
        out.push('\n');
    }
}

/// The `- Octree:` line for `octree` and the `- Source:` lines for the files
/// the converter read, from the octree metadata. An octree with none (a merged
/// cloud, or one converted before the metadata recorded them) says so and
/// lists its own files (`- Octree file:`). Each line ends with a newline.
pub(crate) fn file_lines(
    octree: &str,
    sources: &[SourceFingerprint],
    identity: &SourceIdentity,
) -> String {
    let (label, files, note) = if sources.is_empty() {
        ("Octree file", identity.files.as_slice(), ", no source file")
    } else {
        ("Source", sources, "")
    };
    let mut out = format!("- Octree: `{octree}`{note}\n");
    for file in files {
        let _ = writeln!(
            out,
            "- {label}: `{}`, {} bytes, modified {} (Unix time)",
            file.path, file.size, file.mtime
        );
    }
    out
}

/// What follows `- Transform: ` in a report.
pub(crate) fn transform_text(t: &Transform) -> String {
    // Rounded first so a tiny negative angle does not print as `-0.000`.
    let r = rotation_degrees(t.rotation).map(|degrees| (degrees * 1000.0).round() / 1000.0 + 0.0);
    format!(
        "translation {:.4} {:.4} {:.4}, rotation {:.3}° {:.3}° {:.3}° (XYZ) about pivot {:.4} {:.4} {:.4}, scale {:.7} ({})",
        t.translation.x,
        t.translation.y,
        t.translation.z,
        r.x,
        r.y,
        r.z,
        t.pivot.x,
        t.pivot.y,
        t.pivot.z,
        t.scale,
        ppm_text(t.scale)
    )
}

/// `- {authors}, "{title}", {venue}, {year}. {link}`
pub(crate) fn citation_line(c: &Citation) -> String {
    format!(
        "- {}, \"{}\", {}, {}. {}",
        c.authors, c.title, c.venue, c.year, c.link
    )
}

fn source_section(out: &mut String, source: &ExportSource) {
    let _ = writeln!(out, "### {}\n", source.name);
    out.push_str(&file_lines(
        &plain_path(&source.octree_path),
        &source.octree.metadata().sources,
        &source.identity,
    ));
    let _ = writeln!(out, "- Transform: {}", transform_text(&source.transform));
    if let Some(line) = &source.registration {
        let _ = writeln!(out, "- {line}");
    }
    out.push('\n');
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
        "# Processing report — {title}\n\nWritten by Nebula {}. Source point data is never modified.\n\n",
        env!("CARGO_PKG_VERSION")
    );
    if let Some(file) = &file {
        export_section(&mut out, classes, sources, file);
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
                if !info.citations.is_empty() && !cited.iter().any(|seen| std::ptr::eq(*seen, info))
                {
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
                let _ = writeln!(out, "{}", citation_line(c));
            }
        }
    }
    out
}

/// Column-major matrix, as `LassoGeometry::local_to_clip`, taking local metres
/// to world: `Transform::local_to_world_matrix`.
pub fn local_to_world(transform: &Transform, offset: [f64; 3]) -> [[f64; 4]; 4] {
    transform
        .local_to_world_matrix(DVec3::from_array(offset))
        .to_cols_array_2d()
}

/// `{name}.las|.laz` per name in `folder`, made safe for Windows: forbidden
/// characters become `_`, trailing dots and spaces go, an empty name becomes
/// `cloud` and a device name (`CON`, `COM1`, …) gets a trailing `_`. A repeated
/// name (ignoring case) gets ` (2)`, ` (3)`, … before the extension.
pub fn file_paths(folder: &Path, names: &[String], laz: bool) -> Vec<PathBuf> {
    let extension = if laz { "laz" } else { "las" };
    let mut used = HashSet::new();
    names
        .iter()
        .map(|name| {
            let name: String = name
                .chars()
                .map(|c| {
                    if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            let name = name.trim_end_matches(['.', ' ']).trim_start();
            let device = name
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_uppercase();
            let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str())
                || (device.len() == 4
                    && (device.starts_with("COM") || device.starts_with("LPT"))
                    && device.ends_with(|c: char| ('1'..='9').contains(&c)));
            let name = match name {
                "" => "cloud".to_owned(),
                name if reserved => format!("{name}_"),
                name => name.to_owned(),
            };
            let mut stem = name.clone();
            let mut number = 1;
            while !used.insert(stem.to_lowercase()) {
                number += 1;
                stem = format!("{name} ({number})");
            }
            folder.join(format!("{stem}.{extension}"))
        })
        .collect()
}

/// `a.las` → `a.report.md`.
pub fn report_path(file: &Path) -> PathBuf {
    file.with_extension("report.md")
}

/// The first target that already exists: each file, then its report when `report`.
pub fn export_conflict(files: &[PathBuf], report: bool) -> Option<PathBuf> {
    files.iter().find_map(|file| {
        let targets = [Some(file.clone()), report.then(|| report_path(file))];
        targets.into_iter().flatten().find(|path| path.exists())
    })
}

pub struct ExportRequest {
    pub sources: Vec<ExportSource>,
    /// One file per source, or one file that takes every source.
    pub files: Vec<PathBuf>,
    pub options: ExportOptions,
    /// The scene's names of `options.fields`, in order; those are the written names.
    pub field_names: Vec<String>,
    /// `{field} — {cloud}: {reason}` for each field left out of the export.
    pub skipped: Vec<String>,
    /// Write `{file}.report.md` next to each file.
    pub report: bool,
    pub classes: ClassTable,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExportEvent {
    /// Layers of an exported cloud are still filling.
    Waiting,
    Progress {
        done: u64,
        total: u64,
    },
    Finished {
        points: u64,
        files: usize,
    },
    Failed(String),
    Cancelled,
}

/// A running export. Dropping it cancels the export and waits for the thread.
pub struct ExportJob {
    cancel: CancelToken,
    events: Receiver<ExportEvent>,
    thread: Option<JoinHandle<()>>,
    /// A final event was polled.
    ended: bool,
}

fn taken(path: &Path) -> Error {
    Error::Invalid(format!("{} already exists", path.display()))
}

/// Runs the export; every file and report it creates is pushed to `written`.
fn run(
    request: &ExportRequest,
    stack: &EditStack,
    cancel: &CancelToken,
    send: &dyn Fn(ExportEvent),
    written: &mut Vec<PathBuf>,
) -> nebula_core::Result<(u64, usize)> {
    let filling = || {
        request
            .sources
            .iter()
            .any(|source| !stack.incomplete(source.id).is_empty())
    };
    let mut waiting = false;
    let layers = loop {
        while filling() {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            if !std::mem::replace(&mut waiting, true) {
                send(ExportEvent::Waiting);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let layers = stack.layers();
        // A layer may have been committed between the wait and the snapshot.
        let committed = layers.iter().any(|edit| {
            edit.state == LayerState::Active
                && !edit.layer.complete
                && request.sources.iter().any(|source| source.id == edit.cloud)
        });
        if !committed {
            break layers;
        }
    };
    let groups: Vec<(&Path, Vec<&ExportSource>)> = if request.files.len() == 1 {
        vec![(&request.files[0], request.sources.iter().collect())]
    } else {
        request
            .files
            .iter()
            .zip(&request.sources)
            .map(|(file, source)| (file.as_path(), vec![source]))
            .collect()
    };
    let points_of = |sources: &[&ExportSource]| -> u64 {
        sources
            .iter()
            .map(|source| source.octree.metadata().points)
            .sum()
    };
    let total: u64 = groups.iter().map(|(_, sources)| points_of(sources)).sum();
    let mut before = 0;
    let mut points = 0;
    for (file, sources) in &groups {
        // Checked here, not only when the dialog opened: the folder may have changed.
        if let Some(path) = export_conflict(&[file.to_path_buf()], request.report) {
            return Err(taken(&path));
        }
        let clouds: Vec<ExportCloud> = sources
            .iter()
            .map(|source| ExportCloud {
                octree: source.octree.clone(),
                layers: layers
                    .iter()
                    .filter(|edit| edit.cloud == source.id && edit.state == LayerState::Active)
                    .map(|edit| edit.layer.clone())
                    .collect(),
                local_to_world: local_to_world(&source.transform, source.offset),
                // The newest field of each name.
                fields: request
                    .field_names
                    .iter()
                    .map(|wanted| {
                        source
                            .fields
                            .iter()
                            .rev()
                            .find(|(name, ..)| name == wanted)
                            .map(|(.., field)| field.clone())
                    })
                    .collect(),
            })
            .collect();
        let summary = export_las(&clouds, file, &request.options, cancel, &|done, _| {
            send(ExportEvent::Progress {
                done: before + done,
                total,
            });
        })?;
        written.push(file.to_path_buf());
        points += summary.points;
        before += points_of(sources);
        if request.report {
            let skipped: Vec<String> = request
                .skipped
                .iter()
                .filter(|line| {
                    sources
                        .iter()
                        .any(|source| line.contains(&format!(" — {}:", source.name)))
                })
                .cloned()
                .collect();
            let title = match sources.as_slice() {
                [only] => only.name.clone(),
                _ => file
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
            };
            let text = report(
                &title,
                sources,
                &layers,
                &request.classes,
                Some(ExportFile {
                    path: file,
                    options: &request.options,
                    field_names: &request.field_names,
                    summary: &summary,
                    skipped: &skipped,
                }),
            );
            let path = report_path(file);
            // `create_new` never replaces a report that appeared since the check.
            let mut out = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|error| match error.kind() {
                    std::io::ErrorKind::AlreadyExists => taken(&path),
                    _ => Error::from(error),
                })?;
            written.push(path);
            out.write_all(text.as_bytes())?;
        }
    }
    Ok((points, groups.len()))
}

impl ExportJob {
    /// Starts the export on its own thread; `wake` runs after every event.
    pub fn start(
        request: ExportRequest,
        stack: EditStack,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<ExportJob, String> {
        let files = request.files.len();
        if request.sources.is_empty() || (files != 1 && files != request.sources.len()) {
            return Err("Export needs one file per cloud, or one file for all".to_owned());
        }
        let cancel = CancelToken::new(AtomicBool::new(false));
        let (tx, events) = mpsc::channel();
        let thread_cancel = cancel.clone();
        let thread = std::thread::Builder::new()
            .name("export".to_owned())
            .spawn(move || {
                let send = |event| {
                    let _ = tx.send(event);
                    wake();
                };
                let mut written = Vec::new();
                let last = match run(&request, &stack, &thread_cancel, &send, &mut written) {
                    Ok((points, files)) => ExportEvent::Finished { points, files },
                    Err(error) => {
                        for path in &written {
                            let _ = fs::remove_file(path);
                        }
                        match error {
                            Error::Cancelled => ExportEvent::Cancelled,
                            error => ExportEvent::Failed(error.to_string()),
                        }
                    }
                };
                send(last);
            })
            .map_err(|error| error.to_string())?;
        Ok(ExportJob {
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
    pub fn poll(&mut self) -> Vec<ExportEvent> {
        let mut events = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(event) => {
                    self.ended |= matches!(
                        event,
                        ExportEvent::Finished { .. }
                            | ExportEvent::Failed(_)
                            | ExportEvent::Cancelled
                    );
                    events.push(event);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if !std::mem::replace(&mut self.ended, true) {
                        events.push(ExportEvent::Failed(
                            "Export stopped unexpectedly".to_owned(),
                        ));
                    }
                    break;
                }
            }
        }
        events
    }
}

impl Drop for ExportJob {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The path without Windows' `\\?\` verbatim prefix, as a user would type it.
pub(crate) fn plain_path(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => rest.to_owned(),
        },
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_path_drops_the_verbatim_prefix() {
        assert_eq!(
            plain_path(Path::new(r"\\?\C:\a\b.octree")),
            r"C:\a\b.octree"
        );
        assert_eq!(plain_path(Path::new(r"\\?\UNC\srv\s\b")), r"\\srv\s\b");
        assert_eq!(plain_path(Path::new("C:/a")), "C:/a");
    }
    use crate::classes::{ClassEntry, ClassTable};
    use crate::test_support::write_test_tree;
    use glam::DVec3;
    use nebula_core::edits::{FilterSpec, Layer, LayerSpec, Members};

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
            registration: None,
            fields: Vec::new(),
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
                    scene_clip: None,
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
        LayerKind::Lasso(nebula_core::edits::LassoGeometry {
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

        assert!(text.contains(&format!("- Octree: `{}`", plain_path(&source.octree_path))));
        let fingerprint = &source.octree.metadata().sources[0];
        assert!(text.contains(&format!(
            "- Source: `{}`, {} bytes, modified {} (Unix time)",
            fingerprint.path, fingerprint.size, fingerprint.mtime
        )));
        assert!(text.contains("- Transform: translation 0.0000 0.0000 0.0000, rotation 0.000° 0.000° 0.000° (XYZ) about pivot 0.0000 0.0000 0.0000, scale 1.0000000 (0 ppm)"));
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
    fn the_report_names_a_cache_without_sources() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = source(dir.path());
        let merged = dir.path().join("merged");
        write_test_tree(&merged, None, 0);
        source.octree = Arc::new(Octree::open(&merged).unwrap());
        source.identity = SourceIdentity::from_cache(&merged).unwrap();
        source.octree_path = merged;
        let text = report("Site", &[&source], &[], &classes(), None);
        let path = plain_path(&source.octree_path);
        assert!(text.contains(&format!("- Octree: `{path}`, no source file\n")));
        assert!(!text.contains("- Source:"));
    }

    #[test]
    fn report_lists_registration_and_tolerance_unit() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = source(dir.path());
        let plane = LayerKind::Plane(nebula_core::edits::PlaneGeometry {
            point: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            tolerance: 0.05,
            bounds: None,
        });
        let layers = [layer(1, plane, 2, LayerState::Active)];
        let plain = report("Site", &[&source], &layers, &classes(), None);
        assert!(plain.contains("plane, tolerance 0.050 (cloud-local source units)"));
        assert!(!plain.contains("Registered"));

        let line = "Registered to TLS_01, score 6.1 mm, see registration report #4";
        source.registration = Some(line.to_owned());
        let text = report("Site", &[&source], &layers, &classes(), None);
        let transform = text.find("- Transform: ").unwrap();
        let end = transform + text[transform..].find('\n').unwrap();
        assert!(text[end..].starts_with(&format!("\n- {line}\n\n")));
    }

    #[test]
    fn report_prints_scale() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = source(dir.path());
        source.transform.scale = 1.0127;
        let text = report("Site", &[&source], &[], &classes(), None);
        assert!(text.contains("scale 1.0127000 (+12,700 ppm)"));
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
    fn report_lists_scalar_fields() {
        let dir = tempfile::tempdir().unwrap();
        let source = source(dir.path());
        let options = ExportOptions {
            classes: vec![2],
            rgb: false,
            laz: false,
            fields: vec![nebula_core::export::ExportField {
                name: "C2C to Scan 1".to_owned(),
                description: String::new(),
            }],
        };
        let summary = ExportSummary {
            points: 1,
            scale: [0.001; 3],
            offset: [0.0; 3],
        };
        let skipped = ["C2C to Scan 1 — Scan 2: not current".to_owned()];
        let path = dir.path().join("scan.las");
        let file = ExportFile {
            path: &path,
            options: &options,
            field_names: &["C2C to Scan 1".to_owned()],
            summary: &summary,
            skipped: &skipped,
        };
        let text = report("Site", &[&source], &[], &classes(), Some(file));
        assert!(text.contains("## Scalar fields"));
        assert!(text.contains("- C2C to Scan 1\n"));
        assert!(text.contains("- C2C to Scan 1 — Scan 2: not current\n"));
    }

    #[test]
    fn report_describes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = source(dir.path());
        let options = ExportOptions {
            classes: vec![2, 6, 256],
            rgb: true,
            laz: true,
            fields: Vec::new(),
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
            field_names: &[],
            summary: &summary,
            skipped: &[],
        };
        let text = report("Site", &[&source], &[], &classes(), Some(file));
        assert!(text.contains("- File: `scan.laz`"));
        assert!(text.contains("point format 7, LAZ"));
        assert!(text.contains("Points written: 42"));
        assert!(text.contains("scale 0.001 0.001 0.001"));
        assert!(text.contains("after their transforms"));
        assert!(text.contains("- Classes: 2 Ground, 6 Building\n"));
        assert!(text.contains(
            "- Deleted points written with the withheld flag: Deleted — Statistical outlier #2"
        ));
    }

    fn world_of(matrix: &[[f64; 4]; 4], p: DVec3) -> DVec3 {
        let row =
            |r: usize| matrix[0][r] * p.x + matrix[1][r] * p.y + matrix[2][r] * p.z + matrix[3][r];
        DVec3::new(row(0), row(1), row(2))
    }

    #[test]
    fn local_to_world_matches_the_transform() {
        let transform = Transform {
            translation: DVec3::new(5.0, -2.0, 0.5),
            rotation: glam::DQuat::from_euler(glam::EulerRot::XYZ, 0.4, -1.1, 2.0),
            pivot: DVec3::new(1.0, 2.0, 3.0),
            scale: 1.3,
        };
        let offset = [100.0, 200.0, -50.0];
        let matrix = local_to_world(&transform, offset);
        for local in [
            DVec3::ZERO,
            DVec3::new(1.0, 2.0, 3.0),
            DVec3::new(-7.5, 4.25, 9.0),
        ] {
            let expected = transform.local_to_world(local, DVec3::from_array(offset));
            assert!((world_of(&matrix, local) - expected).length() < 1e-9);
        }
    }

    #[test]
    fn file_paths_number_duplicates() {
        let names = ["a", "a", "b"].map(str::to_owned);
        let dir = Path::new("out");
        assert_eq!(
            file_paths(dir, &names, false),
            [dir.join("a.las"), dir.join("a (2).las"), dir.join("b.las")]
        );
        assert_eq!(file_paths(dir, &names[2..], true), [dir.join("b.laz")]);
        let cased = ["North", "north"].map(str::to_owned);
        assert_eq!(
            file_paths(dir, &cased, false),
            [dir.join("North.las"), dir.join("north (2).las")]
        );
        assert_eq!(
            file_paths(dir, &["a/b:c".to_owned()], false),
            [dir.join("a_b_c.las")]
        );
        let odd = ["", "  ", "x. .", "con", "Com1", "lpt9.old", "COM0", "aux"].map(str::to_owned);
        assert_eq!(
            file_paths(dir, &odd, false),
            [
                dir.join("cloud.las"),
                dir.join("cloud (2).las"),
                dir.join("x.las"),
                dir.join("con_.las"),
                dir.join("Com1_.las"),
                dir.join("lpt9.old_.las"),
                dir.join("COM0.las"),
                dir.join("aux_.las"),
            ]
        );
        let spaced = [" con", "con .txt"].map(str::to_owned);
        assert_eq!(
            file_paths(dir, &spaced, false),
            [dir.join("con_.las"), dir.join("con .txt_.las")]
        );
        assert_eq!(
            report_path(Path::new("x/a.las")),
            Path::new("x").join("a.report.md")
        );
    }

    #[test]
    fn conflict_names_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let files = [dir.path().join("a.las"), dir.path().join("b.las")];
        assert_eq!(export_conflict(&files, true), None);
        std::fs::write(dir.path().join("a.report.md"), b"x").unwrap();
        assert_eq!(
            export_conflict(&files, true),
            Some(dir.path().join("a.report.md"))
        );
        assert_eq!(export_conflict(&files, false), None);
        std::fs::write(&files[1], b"x").unwrap();
        assert_eq!(export_conflict(&files, false), Some(files[1].clone()));
    }

    fn tree_source(dir: &Path, id: u64, name: &str) -> ExportSource {
        let octree_path = dir.join(format!("tree-{id}"));
        write_test_tree(&octree_path, None, 2);
        ExportSource {
            id,
            name: name.to_owned(),
            octree: Arc::new(Octree::open(&octree_path).unwrap()),
            identity: SourceIdentity::from_cache(&octree_path).unwrap(),
            octree_path,
            transform: Transform::identity(DVec3::ZERO),
            offset: [0.0; 3],
            registration: None,
            fields: Vec::new(),
        }
    }

    fn request(
        sources: Vec<ExportSource>,
        files: Vec<PathBuf>,
        classes_on: Vec<ClassIndex>,
    ) -> ExportRequest {
        ExportRequest {
            sources,
            files,
            options: ExportOptions {
                classes: classes_on,
                rgb: false,
                laz: false,
                fields: Vec::new(),
            },
            field_names: Vec::new(),
            skipped: Vec::new(),
            report: true,
            classes: classes(),
        }
    }

    /// Polls until a final event or `timeout`; every event seen.
    fn drain(job: &mut ExportJob, timeout: Duration) -> Vec<ExportEvent> {
        let end = std::time::Instant::now() + timeout;
        let mut seen = Vec::new();
        while std::time::Instant::now() < end {
            seen.extend(job.poll());
            if seen.iter().any(|event| {
                matches!(
                    event,
                    ExportEvent::Finished { .. } | ExportEvent::Failed(_) | ExportEvent::Cancelled
                )
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        seen
    }

    fn codes(path: &Path) -> Vec<u8> {
        let mut reader = las::Reader::from_path(path).unwrap();
        reader.read_all().unwrap().classification().collect()
    }

    fn folder_is_empty(dir: &Path) -> bool {
        std::fs::read_dir(dir).unwrap().next().is_none()
    }

    #[test]
    fn per_cloud_export_writes_files_and_reports() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let sources = vec![
            tree_source(dir.path(), 1, "North"),
            tree_source(dir.path(), 2, "South"),
        ];
        let names = ["North", "South"].map(str::to_owned);
        let files = file_paths(out.path(), &names, false);
        let mut job = ExportJob::start(
            request(sources, files.clone(), vec![0]),
            EditStack::default(),
            || {},
        )
        .unwrap();
        let events = drain(&mut job, Duration::from_secs(10));
        assert_eq!(
            events.last(),
            Some(&ExportEvent::Finished {
                points: 6,
                files: 2
            })
        );
        for (file, name) in files.iter().zip(&names) {
            assert_eq!(codes(file).len(), 3);
            let text = std::fs::read_to_string(report_path(file)).unwrap();
            assert!(text.contains(name.as_str()));
        }
    }

    #[test]
    fn a_dead_thread_fails_the_job_once() {
        let (tx, events) = mpsc::channel();
        let mut job = ExportJob {
            cancel: CancelToken::new(AtomicBool::new(false)),
            events,
            thread: None,
            ended: false,
        };
        tx.send(ExportEvent::Waiting).unwrap();
        drop(tx);
        assert_eq!(
            job.poll(),
            [
                ExportEvent::Waiting,
                ExportEvent::Failed("Export stopped unexpectedly".to_owned())
            ]
        );
        assert!(job.poll().is_empty());
    }

    #[test]
    fn a_final_event_before_the_sender_drops_is_kept() {
        let (tx, events) = mpsc::channel();
        let mut job = ExportJob {
            cancel: CancelToken::new(AtomicBool::new(false)),
            events,
            thread: None,
            ended: false,
        };
        tx.send(ExportEvent::Cancelled).unwrap();
        drop(tx);
        assert_eq!(job.poll(), [ExportEvent::Cancelled]);
        assert!(job.poll().is_empty());
    }

    #[test]
    fn export_waits_for_incomplete_layers() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let mut edit = layer(1, lasso(), 6, LayerState::Active);
        edit.layer.complete = false;
        // Every point of the three one-point nodes.
        edit.layer.members.insert("r0", 1, vec![0]);
        edit.layer.members.insert("r1", 1, vec![0]);
        let stack = EditStack::from_layers(vec![edit]);
        let file = out.path().join("Scan.las");
        let mut job = ExportJob::start(
            request(
                vec![tree_source(dir.path(), 7, "Scan")],
                vec![file.clone()],
                vec![6],
            ),
            stack.clone(),
            || {},
        )
        .unwrap();
        let events = drain(&mut job, Duration::from_millis(200));
        assert!(events.contains(&ExportEvent::Waiting));
        assert!(!events
            .iter()
            .any(|event| matches!(event, ExportEvent::Finished { .. })));
        stack.update(1, |layer| layer.complete = true);
        let events = drain(&mut job, Duration::from_secs(10));
        assert_eq!(
            events.last(),
            Some(&ExportEvent::Finished {
                points: 3,
                files: 1
            })
        );
        assert_eq!(codes(&file), [6, 6, 6]);
    }

    #[test]
    fn pending_selection_is_not_exported() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let stack = EditStack::from_layers(vec![layer(1, lasso(), 6, LayerState::Pending)]);
        let file = out.path().join("Scan.las");
        let mut job = ExportJob::start(
            request(
                vec![tree_source(dir.path(), 7, "Scan")],
                vec![file.clone()],
                vec![0],
            ),
            stack,
            || {},
        )
        .unwrap();
        let events = drain(&mut job, Duration::from_secs(10));
        assert_eq!(
            events.last(),
            Some(&ExportEvent::Finished {
                points: 3,
                files: 1
            })
        );
        assert_eq!(codes(&file), [0, 0, 0]);
    }

    #[test]
    fn failed_second_file_removes_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let sources = vec![
            tree_source(dir.path(), 1, "North"),
            tree_source(dir.path(), 2, "South"),
        ];
        let files = vec![
            out.path().join("North.las"),
            out.path().join("missing").join("South.las"),
        ];
        let mut job = ExportJob::start(
            request(sources, files, vec![0]),
            EditStack::default(),
            || {},
        )
        .unwrap();
        let events = drain(&mut job, Duration::from_secs(10));
        // The first file was written before the second failed.
        assert!(events.contains(&ExportEvent::Progress { done: 3, total: 6 }));
        assert!(matches!(events.last(), Some(ExportEvent::Failed(_))));
        assert!(folder_is_empty(out.path()));
    }

    #[test]
    fn existing_target_fails_the_export_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let file = out.path().join("Scan.las");
        std::fs::write(&file, b"mine").unwrap();
        let mut job = ExportJob::start(
            request(
                vec![tree_source(dir.path(), 7, "Scan")],
                vec![file.clone()],
                vec![0],
            ),
            EditStack::default(),
            || {},
        )
        .unwrap();
        let events = drain(&mut job, Duration::from_secs(10));
        assert!(matches!(events.last(), Some(ExportEvent::Failed(_))));
        assert_eq!(std::fs::read(&file).unwrap(), b"mine");
    }

    #[test]
    fn cancel_while_waiting_leaves_the_folder_empty() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let mut edit = layer(1, lasso(), 6, LayerState::Active);
        edit.layer.complete = false;
        let mut job = ExportJob::start(
            request(
                vec![tree_source(dir.path(), 7, "Scan")],
                vec![out.path().join("Scan.las")],
                vec![6],
            ),
            EditStack::from_layers(vec![edit]),
            || {},
        )
        .unwrap();
        let events = drain(&mut job, Duration::from_millis(150));
        assert!(events.contains(&ExportEvent::Waiting));
        job.cancel();
        let events = drain(&mut job, Duration::from_secs(10));
        assert_eq!(events.last(), Some(&ExportEvent::Cancelled));
        assert!(folder_is_empty(out.path()));
    }

    fn named(name: &str, origin: &str, source: FieldSource) -> (String, String, FieldSource) {
        (name.to_owned(), origin.to_owned(), source)
    }

    #[test]
    fn long_names_are_cut_and_made_unique() {
        let names =
            |list: &[&str]| export_names(&list.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(names(&["a", "b", "a"]), ["a", "b", "a 2"]);
        let long = "x".repeat(40);
        assert_eq!(
            names(&[&long, &format!("{long}y"), &long]),
            [
                "x".repeat(32),
                format!("{} 2", "x".repeat(30)),
                format!("{} 3", "x".repeat(30))
            ]
        );
        // The cut never splits a character: 11 of 3 bytes is 33 bytes.
        let wide = "€".repeat(11);
        let written = names(&[&wide, &wide]);
        assert_eq!(written[0], "€".repeat(10));
        assert_eq!(written[1], format!("{} 2", "€".repeat(10)));
        assert!(written.iter().all(|name| name.len() <= 32));
    }

    #[test]
    fn the_report_names_where_a_field_came_from() {
        let dir = tempfile::tempdir().unwrap();
        let mut run = source(dir.path());
        run.fields = vec![named(
            "f",
            "C2C run",
            FieldSource::File(PathBuf::from("f.field")),
        )];
        let mut stored = run.clone();
        stored.name = "Other".to_owned();
        stored.fields = vec![named(
            "f",
            "stored in the cache",
            FieldSource::Extra("f".into()),
        )];
        let options = ExportOptions {
            classes: vec![2],
            rgb: false,
            laz: false,
            fields: vec![nebula_core::export::ExportField {
                name: "f".to_owned(),
                description: String::new(),
            }],
        };
        let summary = ExportSummary {
            points: 1,
            scale: [0.001; 3],
            offset: [0.0; 3],
        };
        let path = dir.path().join("scan.las");
        let file = ExportFile {
            path: &path,
            options: &options,
            field_names: &["f".to_owned()],
            summary: &summary,
            skipped: &[],
        };
        let text = report("Site", &[&run, &stored], &[], &classes(), Some(file));
        assert!(text.contains("- f — Scan (C2C run), Other (stored in the cache)\n"));
    }

    /// A merged cache of two clouds whose field `f` is 1.5 in the first and 2.5
    /// in the second; the second lies 100 m east.
    #[test]
    fn a_merged_cloud_exports_its_source_and_fields() {
        use crate::test_support::{field_record, lattice_cloud, write_field};
        use nebula_core::merge::{merge_clouds, MergeOptions};
        use nebula_core::source::MergeInput;

        let dir = tempfile::tempdir().unwrap();
        let mut inputs = Vec::new();
        for (id, east, value) in [(1, 0.0, 1.5_f32), (2, 100.0, 2.5)] {
            let points = [[east, 0.0, 0.0], [east + 1.0, 0.0, 0.0], [east, 1.0, 0.0]];
            let (cloud, octree) = lattice_cloud(dir.path(), id, &points);
            let record = field_record(dir.path(), id, &cloud, 0);
            write_field(&record, &octree, |_, _| value);
            let offset = octree.metadata().offset;
            let mut to_world = local_to_world(&Transform::identity(DVec3::ZERO), [0.0; 3]);
            to_world[3] = [offset[0], offset[1], offset[2], 1.0];
            inputs.push(MergeInput {
                name: cloud.name.clone(),
                cloud: ExportCloud {
                    octree,
                    layers: Vec::new(),
                    local_to_world: to_world,
                    fields: Vec::new(),
                },
                fields: vec![("f".to_owned(), PathBuf::from(&record.path))],
            });
        }
        let merged = dir.path().join("merged.octree");
        let options = MergeOptions {
            name: "merged".into(),
            output: merged.clone(),
            source_field: true,
            memory_budget: None,
            threads: Some(1),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        merge_clouds(inputs, &options, &|_| {}, &cancel).unwrap();

        let octree = Octree::open(&merged).unwrap();
        let mut merged_source = source(dir.path());
        merged_source.offset = octree.metadata().offset;
        merged_source.octree = Arc::new(octree);
        merged_source.fields = ["f", "Source"]
            .map(|name| named(name, "stored in the cache", FieldSource::Extra(name.into())))
            .to_vec();
        let out = tempfile::tempdir().unwrap();
        let file = out.path().join("merged.las");
        let mut request = request(vec![merged_source], vec![file.clone()], vec![0]);
        request.field_names = vec!["f".to_owned(), "Source".to_owned()];
        request.options.fields = request
            .field_names
            .iter()
            .map(|name| nebula_core::export::ExportField {
                name: name.clone(),
                description: "stored in the cache".to_owned(),
            })
            .collect();
        let mut job = ExportJob::start(request, EditStack::default(), || {}).unwrap();
        let events = drain(&mut job, Duration::from_secs(10));
        assert_eq!(
            events.last(),
            Some(&ExportEvent::Finished {
                points: 6,
                files: 1
            })
        );

        let mut reader = las::Reader::from_path(&file).unwrap();
        let vlr = reader
            .header()
            .vlrs()
            .iter()
            .find(|vlr| vlr.record_id == 4)
            .unwrap()
            .clone();
        let name = |i: usize| {
            let raw = &vlr.data[i * 192 + 4..i * 192 + 36];
            String::from_utf8_lossy(raw)
                .trim_end_matches('\0')
                .to_owned()
        };
        assert_eq!([name(0), name(1)], ["f", "Source"]);
        let points: Vec<las::Point> = reader
            .read_all()
            .unwrap()
            .points()
            .map(|p| p.unwrap())
            .collect();
        assert_eq!(points.len(), 6);
        for point in points.iter() {
            let value =
                |at: usize| f32::from_le_bytes(point.extra_bytes[at..at + 4].try_into().unwrap());
            let (field, from) = if point.x < 50.0 {
                (1.5, 0.0)
            } else {
                (2.5, 1.0)
            };
            assert_eq!((value(0), value(4)), (field, from), "x {}", point.x);
        }
        let text = std::fs::read_to_string(report_path(&file)).unwrap();
        assert!(text.contains("- f — Scan (stored in the cache)\n"));
    }
}
