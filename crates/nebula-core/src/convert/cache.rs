//! Cache policy for octrees stored beside their source files.

use crate::convert::progress::{CancelToken, ProgressFn};
use crate::convert::{convert, ConvertOptions, NormalsMode};
use crate::format::metadata::{Metadata, SourceFingerprint};
use crate::reader::Octree;
use crate::Result;
use std::path::{Path, PathBuf};

/// Returns the default cache path beside `source`.
pub fn octree_path_for(source: &Path) -> PathBuf {
    let mut path = source.to_path_buf();
    path.set_extension("octree");
    path
}

/// Returns true when `octree_dir` is readable and all recorded sources match disk.
pub fn cache_is_valid(octree_dir: &Path) -> bool {
    let metadata = match Metadata::read(&octree_dir.join("metadata.json")) {
        Ok(metadata) => metadata,
        Err(_) => return false,
    };
    !metadata.sources.is_empty()
        && metadata.sources.iter().all(SourceFingerprint::matches_disk)
        && open_validated(octree_dir).is_some()
}

fn open_validated(octree_dir: &Path) -> Option<Octree> {
    let octree = Octree::open(octree_dir).ok()?;
    octree.validate_storage().ok()?;
    Some(octree)
}

fn open_matching_cache(
    octree_dir: &Path,
    inputs: &[SourceFingerprint],
    spacing: Option<f64>,
    normals: NormalsMode,
) -> Option<Octree> {
    let metadata = Metadata::read(&octree_dir.join("metadata.json")).ok()?;
    let requested_spacing = spacing.unwrap_or_else(|| metadata.cube_edge() / 128.0);
    if metadata.sources != inputs || metadata.spacing != requested_spacing {
        return None;
    }
    let has_normals = metadata.attributes.iter().any(|a| a.name == "normal");
    match normals {
        NormalsMode::Off => {}
        NormalsMode::Estimate if has_normals => {}
        NormalsMode::Estimate | NormalsMode::Recompute => return None,
    }
    open_validated(octree_dir)
}

/// The cache `open_or_convert` would reuse for `opts` without `force`, if
/// any; never converts.
pub fn open_matching(opts: &ConvertOptions) -> Result<Option<Octree>> {
    let inputs = (opts.inputs.iter())
        .map(|input| SourceFingerprint::of(input))
        .collect::<Result<Vec<_>>>()?;
    Ok(open_matching_cache(
        &opts.output,
        &inputs,
        opts.spacing,
        opts.normals,
    ))
}

/// Opens a matching cache or converts the requested source and options.
///
/// `force: true` bypasses a matching cache. A stale cache is replaced even
/// when `force` is false because cache freshness already governs reuse.
pub fn open_or_convert(
    source: &Path,
    opts: Option<ConvertOptions>,
    progress: ProgressFn,
    cancel: &CancelToken,
) -> Result<Octree> {
    let explicitly_forced = opts.as_ref().is_some_and(|options| options.force);
    let mut opts = opts.unwrap_or_else(|| ConvertOptions {
        inputs: vec![source.to_path_buf()],
        output: octree_path_for(source),
        spacing: None,
        memory_budget: None,
        threads: None,
        force: true,
        normals: NormalsMode::Off,
    });
    let source_fingerprint = SourceFingerprint::of(source)?;
    let input_fingerprints = opts
        .inputs
        .iter()
        .map(|input| SourceFingerprint::of(input))
        .collect::<Result<Vec<_>>>()?;
    if !input_fingerprints
        .iter()
        .any(|fingerprint| fingerprint.path == source_fingerprint.path)
    {
        return Err(crate::Error::Format {
            path: source.to_path_buf(),
            detail: "requested source is not included in conversion inputs".to_string(),
        });
    }

    if !explicitly_forced {
        if let Some(octree) = open_matching_cache(
            &opts.output,
            &input_fingerprints,
            opts.spacing,
            opts.normals,
        ) {
            log::debug!("cache hit: {}", opts.output.display());
            return Ok(octree);
        }
    }

    opts.force = true;
    convert(&opts, progress, cancel)?;
    Octree::open(&opts.output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::{CancelToken, ConvertOptions, Progress};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn octree_path_sits_beside_the_source() {
        let p = octree_path_for(Path::new("C:/data/church.laz"));
        assert_eq!(p, PathBuf::from("C:/data/church.octree"));
        let p = octree_path_for(Path::new("/data/scan.e57"));
        assert_eq!(p, PathBuf::from("/data/scan.octree"));
    }

    #[test]
    fn missing_directory_is_not_a_valid_cache() {
        assert!(!cache_is_valid(Path::new("does/not/exist.octree")));
    }

    #[test]
    fn reuses_the_cache_and_reconverts_after_the_source_changes() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let bbox = crate::format::node::Aabb::new([0.0, 0.0, 0.0], [50.0, 50.0, 50.0]);
        let pts = crate::convert::test_support::random_points(5_000, 31, bbox);
        let src = dir.path().join("cloud.las");
        write_test_las(&src, &pts);

        let calls = AtomicUsize::new(0);
        let sink = |_p: Progress| {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));

        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        assert_eq!(octree.metadata().points, 5_000);
        let after_first = calls.load(Ordering::Relaxed);
        assert!(after_first > 0, "the first call must convert");
        drop(octree);

        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        assert_eq!(octree.metadata().points, 5_000);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            after_first,
            "cache hit must not convert"
        );
        drop(octree);

        {
            let mut f = std::fs::OpenOptions::new().append(true).open(&src).unwrap();
            f.write_all(&[0u8]).unwrap();
        }
        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        assert!(
            calls.load(Ordering::Relaxed) > after_first,
            "stale cache must reconvert"
        );
        assert_eq!(octree.metadata().points, 5_000);
    }

    #[test]
    fn different_source_at_the_same_output_reconverts() {
        let dir = tempfile::tempdir().unwrap();
        let bbox = crate::format::node::Aabb::new([0.0, 0.0, 0.0], [8.0, 8.0, 8.0]);
        let first = dir.path().join("first.las");
        let second = dir.path().join("second.las");
        write_test_las(
            &first,
            &crate::convert::test_support::random_points(64, 41, bbox),
        );
        write_test_las(
            &second,
            &crate::convert::test_support::random_points(96, 42, bbox),
        );
        let output = dir.path().join("shared.octree");
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));

        let first_octree = open_or_convert(
            &first,
            Some(options(&first, &output, None, false)),
            &|_| {},
            &cancel,
        )
        .unwrap();
        assert_eq!(first_octree.metadata().points, 64);
        drop(first_octree);

        let second_octree = open_or_convert(
            &second,
            Some(options(&second, &output, None, false)),
            &|_| {},
            &cancel,
        )
        .unwrap();
        assert_eq!(second_octree.metadata().points, 96);
        assert_eq!(
            second_octree.metadata().sources,
            vec![crate::format::metadata::SourceFingerprint::of(&second).unwrap()]
        );
    }

    #[test]
    fn explicit_options_must_include_the_requested_source() {
        let dir = tempfile::tempdir().unwrap();
        let bbox = crate::format::node::Aabb::new([0.0, 0.0, 0.0], [8.0, 8.0, 8.0]);
        let requested = dir.path().join("requested.las");
        let configured = dir.path().join("configured.las");
        write_test_las(
            &requested,
            &crate::convert::test_support::random_points(32, 51, bbox),
        );
        write_test_las(
            &configured,
            &crate::convert::test_support::random_points(32, 52, bbox),
        );
        let output = dir.path().join("shared.octree");
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));

        let error = open_or_convert(
            &requested,
            Some(options(&configured, &output, None, false)),
            &|_| {},
            &cancel,
        )
        .unwrap_err();

        assert!(matches!(error, crate::Error::Format { .. }));
        assert!(!output.exists());
    }

    #[test]
    fn spacing_and_force_control_cache_reuse() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("cloud.las");
        let output = dir.path().join("custom.octree");
        let bbox = crate::format::node::Aabb::new([0.0, 0.0, 0.0], [8.0, 8.0, 8.0]);
        write_test_las(
            &src,
            &crate::convert::test_support::random_points(128, 43, bbox),
        );
        let calls = AtomicUsize::new(0);
        let sink = |_| {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));

        let octree = open_or_convert(
            &src,
            Some(options(&src, &output, Some(1.0), false)),
            &sink,
            &cancel,
        )
        .unwrap();
        assert_eq!(octree.metadata().spacing, 1.0);
        drop(octree);
        let after_first = calls.load(Ordering::Relaxed);

        drop(
            open_or_convert(
                &src,
                Some(options(&src, &output, Some(1.0), false)),
                &sink,
                &cancel,
            )
            .unwrap(),
        );
        assert_eq!(calls.load(Ordering::Relaxed), after_first);

        let octree = open_or_convert(
            &src,
            Some(options(&src, &output, Some(2.0), false)),
            &sink,
            &cancel,
        )
        .unwrap();
        assert_eq!(octree.metadata().spacing, 2.0);
        drop(octree);
        let after_spacing_change = calls.load(Ordering::Relaxed);
        assert!(after_spacing_change > after_first);

        drop(
            open_or_convert(
                &src,
                Some(options(&src, &output, Some(2.0), true)),
                &sink,
                &cancel,
            )
            .unwrap(),
        );
        let after_force = calls.load(Ordering::Relaxed);
        assert!(after_force > after_spacing_change);

        let octree = open_or_convert(
            &src,
            Some(options(&src, &output, None, false)),
            &sink,
            &cancel,
        )
        .unwrap();
        assert_eq!(
            octree.metadata().spacing,
            octree.metadata().cube_edge() / 128.0
        );
        assert!(calls.load(Ordering::Relaxed) > after_force);
    }

    #[test]
    fn missing_octree_data_is_reconverted() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("cloud.las");
        let bbox = crate::format::node::Aabb::new([0.0, 0.0, 0.0], [8.0, 8.0, 8.0]);
        write_test_las(
            &src,
            &crate::convert::test_support::random_points(64, 44, bbox),
        );
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let octree = open_or_convert(&src, None, &|_| {}, &cancel).unwrap();
        let output = octree_path_for(&src);
        drop(octree);

        std::fs::remove_file(output.join("octree.bin")).unwrap();
        assert!(!cache_is_valid(&output));

        let octree = open_or_convert(&src, None, &|_| {}, &cancel).unwrap();
        assert_eq!(octree.metadata().points, 64);
        assert!(output.join("octree.bin").is_file());
    }

    #[test]
    fn truncated_octree_data_is_reconverted() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("cloud.las");
        let bbox = crate::format::node::Aabb::new([0.0, 0.0, 0.0], [8.0, 8.0, 8.0]);
        write_test_las(
            &src,
            &crate::convert::test_support::random_points(64, 45, bbox),
        );
        let calls = AtomicUsize::new(0);
        let sink = |_| {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        let output = octree_path_for(&src);
        drop(octree);
        let after_first = calls.load(Ordering::Relaxed);

        std::fs::OpenOptions::new()
            .write(true)
            .open(output.join("octree.bin"))
            .unwrap()
            .set_len(1)
            .unwrap();
        assert!(!cache_is_valid(&output));

        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        assert_eq!(octree.metadata().points, 64);
        assert!(calls.load(Ordering::Relaxed) > after_first);
    }

    #[test]
    fn corrupt_later_hierarchy_chunk_is_reconverted() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("deep.las");
        let point = crate::convert::test_support::TestPt {
            xyz: [1.0, 2.0, 3.0],
            rgb: [100, 200, 300],
            intensity: 400,
        };
        write_test_las(&src, &vec![point; 10_001]);
        let calls = AtomicUsize::new(0);
        let sink = |_| {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        let output = octree_path_for(&src);
        let first_chunk_size = octree.metadata().hierarchy.first_chunk_size;
        assert!(octree.metadata().hierarchy.depth > 5);
        drop(octree);
        let after_first = calls.load(Ordering::Relaxed);
        assert!(
            std::fs::metadata(output.join("hierarchy.bin"))
                .unwrap()
                .len()
                > first_chunk_size
        );

        std::fs::OpenOptions::new()
            .write(true)
            .open(output.join("hierarchy.bin"))
            .unwrap()
            .set_len(first_chunk_size)
            .unwrap();
        assert!(!cache_is_valid(&output));

        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        assert_eq!(octree.metadata().points, 10_001);
        assert!(calls.load(Ordering::Relaxed) > after_first);
    }

    #[test]
    fn repeated_proxy_range_is_reconverted_without_hanging() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("cycle.las");
        let point = crate::convert::test_support::TestPt {
            xyz: [1.0, 2.0, 3.0],
            rgb: [100, 200, 300],
            intensity: 400,
        };
        write_test_las(&src, &vec![point; 10_001]);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let octree = open_or_convert(&src, None, &|_| {}, &cancel).unwrap();
        let output = octree_path_for(&src);
        drop(octree);
        repeat_a_later_proxy_range(&output);

        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "convert::cache::tests::repeated_proxy_range_worker",
                "--ignored",
            ])
            .env("NEBULA_TEST_REPEATED_PROXY_CACHE", &output)
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if std::time::Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("cache validation did not finish within 2 seconds");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(status.success(), "cache validation worker failed: {status}");

        let calls = AtomicUsize::new(0);
        let sink = |_| {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let octree = open_or_convert(&src, None, &sink, &cancel).unwrap();
        assert_eq!(octree.metadata().points, 10_001);
        assert!(calls.load(Ordering::Relaxed) > 0);
    }

    #[test]
    #[ignore]
    fn repeated_proxy_range_worker() {
        let Some(output) = std::env::var_os("NEBULA_TEST_REPEATED_PROXY_CACHE") else {
            return;
        };
        assert!(!cache_is_valid(Path::new(&output)));
    }

    fn repeat_a_later_proxy_range(output: &Path) {
        use crate::format::hierarchy::{NodeRecord, NODE_RECORD_SIZE};
        use crate::format::node::NodeType;

        let metadata =
            crate::format::metadata::Metadata::read(&output.join("metadata.json")).unwrap();
        let path = output.join("hierarchy.bin");
        let mut bytes = std::fs::read(&path).unwrap();
        let first_proxy = bytes[..metadata.hierarchy.first_chunk_size as usize]
            .chunks_exact(NODE_RECORD_SIZE)
            .map(|bytes| NodeRecord::decode(bytes.try_into().unwrap()).unwrap())
            .find(|record| record.node_type == NodeType::Proxy)
            .expect("deep tree must have a proxy in its first chunk");
        let later_start = first_proxy.byte_offset as usize;
        let later_end = later_start + first_proxy.byte_size as usize;
        let relative_proxy = bytes[later_start..later_end]
            .chunks_exact(NODE_RECORD_SIZE)
            .position(|bytes| {
                NodeRecord::decode(bytes.try_into().unwrap())
                    .unwrap()
                    .node_type
                    == NodeType::Proxy
            })
            .expect("second hierarchy chunk must contain another proxy");
        let record_start = later_start + relative_proxy * NODE_RECORD_SIZE;
        let mut repeated = NodeRecord::decode(
            (&bytes[record_start..record_start + NODE_RECORD_SIZE])
                .try_into()
                .unwrap(),
        )
        .unwrap();
        repeated.byte_offset = first_proxy.byte_offset;
        repeated.byte_size = first_proxy.byte_size;
        bytes[record_start..record_start + NODE_RECORD_SIZE].copy_from_slice(&repeated.encode());
        std::fs::write(path, bytes).unwrap();
    }

    fn options(source: &Path, output: &Path, spacing: Option<f64>, force: bool) -> ConvertOptions {
        ConvertOptions {
            inputs: vec![source.to_path_buf()],
            output: output.to_path_buf(),
            spacing,
            memory_budget: None,
            threads: Some(1),
            force,
            normals: NormalsMode::Off,
        }
    }

    #[test]
    fn cache_without_normals_misses_when_normals_requested() {
        use crate::convert::Pass;
        use std::sync::Mutex;

        let dir = tempfile::tempdir().unwrap();
        let bbox = crate::format::node::Aabb::new([0.0, 0.0, 0.0], [50.0, 50.0, 50.0]);
        let pts = crate::convert::test_support::random_points(5_000, 41, bbox);
        let src = dir.path().join("cloud.las");
        write_test_las(&src, &pts);
        let cancel: CancelToken = Arc::new(AtomicBool::new(false));
        let ignore = |_p: Progress| {};
        drop(open_or_convert(&src, None, &ignore, &cancel).unwrap());

        let passes = Mutex::new(Vec::new());
        let sink = |p: Progress| passes.lock().unwrap().push(p.pass);
        let mut opts = options(&src, &octree_path_for(&src), None, false);
        opts.normals = NormalsMode::Estimate;
        let octree = open_or_convert(&src, Some(opts.clone()), &sink, &cancel).unwrap();
        assert!(octree.layout().normal.is_some());
        assert!(passes.lock().unwrap().contains(&Pass::Normals));
        drop(octree);

        passes.lock().unwrap().clear();
        drop(open_or_convert(&src, Some(opts.clone()), &sink, &cancel).unwrap());
        assert!(passes.lock().unwrap().is_empty(), "second call must hit");

        opts.normals = NormalsMode::Recompute;
        drop(open_or_convert(&src, Some(opts), &sink, &cancel).unwrap());
        assert!(passes.lock().unwrap().contains(&Pass::Normals));
    }

    fn write_test_las(path: &Path, pts: &[crate::convert::test_support::TestPt]) {
        use las::{Builder, Color, Point, Writer};

        let mut builder = Builder::from((1, 4));
        builder.point_format = las::point::Format::new(2).unwrap();
        let header = builder.into_header().unwrap();
        let mut writer = Writer::from_path(path, header).unwrap();
        for p in pts {
            writer
                .write_point(Point {
                    x: p.xyz[0],
                    y: p.xyz[1],
                    z: p.xyz[2],
                    intensity: p.intensity,
                    color: Some(Color {
                        red: p.rgb[0],
                        green: p.rgb[1],
                        blue: p.rgb[2],
                    }),
                    ..Default::default()
                })
                .unwrap();
        }
        writer.close().unwrap();
    }
}
