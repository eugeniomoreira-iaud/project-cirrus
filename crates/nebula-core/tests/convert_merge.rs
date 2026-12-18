//! Multi-file schema intersection and streamed point-count integration test.

mod common;

use common::{random_cloud, write_las};
use nebula_core::convert::{convert, CancelToken, ConvertOptions, Progress};
use nebula_core::Octree;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};

static LINES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

struct CaptureLogger;

impl log::Log for CaptureLogger {
    fn enabled(&self, _metadata: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        if record.level() <= log::Level::Warn {
            LINES
                .get_or_init(Default::default)
                .lock()
                .unwrap()
                .push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

fn init_capture() {
    let _ = log::set_boxed_logger(Box::new(CaptureLogger));
    log::set_max_level(log::LevelFilter::Warn);
}

fn warnings() -> Vec<String> {
    LINES.get_or_init(Default::default).lock().unwrap().clone()
}

fn write_ply_no_rgb(path: &Path, points: &[common::TestPoint]) -> std::io::Result<()> {
    let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
    writeln!(file, "ply")?;
    writeln!(file, "format ascii 1.0")?;
    writeln!(file, "element vertex {}", points.len())?;
    writeln!(file, "property float64 x")?;
    writeln!(file, "property float64 y")?;
    writeln!(file, "property float64 z")?;
    writeln!(file, "property ushort intensity")?;
    writeln!(file, "end_header")?;
    for point in points {
        writeln!(
            file,
            "{} {} {} {}",
            point.xyz[0], point.xyz[1], point.xyz[2], point.intensity
        )?;
    }
    file.flush()
}

#[test]
fn merging_drops_the_attribute_missing_from_one_input() {
    init_capture();
    let dir = tempfile::tempdir().unwrap();
    let bbox = nebula_core::Aabb::new(
        [500_000.0, 4_000_000.0, 100.0],
        [500_200.0, 4_000_200.0, 300.0],
    );
    let a = random_cloud(20_000, 21, bbox);
    let b = random_cloud(10_000, 22, bbox);
    let las = dir.path().join("with_rgb.las");
    let ply = dir.path().join("no_rgb.ply");
    write_las(&las, &a);
    write_ply_no_rgb(&ply, &b).unwrap();

    let output = dir.path().join("merged.octree");
    let opts = ConvertOptions {
        inputs: vec![las, ply],
        output: output.clone(),
        spacing: None,
        memory_budget: None,
        threads: Some(2),
        force: false,
        normals: Default::default(),
    };
    let cancel: CancelToken = Arc::new(AtomicBool::new(false));
    let report = convert(&opts, &(|_progress: Progress| {}), &cancel).unwrap();
    assert_eq!(report.points, 30_000);

    let octree = Octree::open(&output).unwrap();
    let metadata = octree.metadata();
    assert_eq!(metadata.points, 30_000);
    let names: Vec<&str> = metadata
        .attributes
        .iter()
        .map(|attribute| attribute.name.as_str())
        .collect();
    assert!(!names.contains(&"rgb"), "got {names:?}");
    assert!(names.contains(&"intensity"), "got {names:?}");
    assert!(names.contains(&"position"));
    assert!(warnings().iter().any(|warning| warning.contains("rgb")));
}
