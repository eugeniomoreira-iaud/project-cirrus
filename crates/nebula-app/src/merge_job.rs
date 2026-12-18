//! Merge: runs `merge_clouds` for the scene's clouds on a job thread.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::Duration;

use nebula_core::convert::ConvertReport;
use nebula_core::export::{ExportCloud, FieldSource};
use nebula_core::merge::{merge_clouds, MergeOptions};
use nebula_core::source::MergeInput;
use nebula_core::{CancelToken, Error};

use crate::edits::{EditLayer, EditStack, LayerState};
use crate::export::{file_paths, local_to_world, ExportSource};

pub struct MergeRequest {
    pub sources: Vec<ExportSource>,
    /// The cache is `{folder}/{name}.octree`.
    pub name: String,
    pub folder: PathBuf,
    /// Add the **Source** field.
    pub source_field: bool,
    pub memory_budget: u64,
    pub threads: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MergeEvent {
    /// Layers of a merged cloud are still filling.
    Waiting,
    Progress {
        done: u64,
        total: u64,
    },
    Finished {
        output: PathBuf,
        points: u64,
    },
    Failed(String),
    Cancelled,
}

/// A running merge. Dropping it cancels the merge and waits for the thread.
pub struct MergeJob {
    cancel: CancelToken,
    events: Receiver<MergeEvent>,
    thread: Option<JoinHandle<()>>,
    /// A final event was polled.
    ended: bool,
}

/// The inputs of `request`: each source with its active layers in `layers`
/// and its fields, as export reads them.
pub fn merge_inputs(request: &MergeRequest, layers: &[EditLayer]) -> Vec<MergeInput> {
    request
        .sources
        .iter()
        .map(|source| MergeInput {
            name: source.name.clone(),
            cloud: ExportCloud {
                octree: source.octree.clone(),
                layers: layers
                    .iter()
                    .filter(|edit| edit.cloud == source.id && edit.state == LayerState::Active)
                    .map(|edit| edit.layer.clone())
                    .collect(),
                local_to_world: local_to_world(&source.transform, source.offset),
                fields: Vec::new(),
            },
            fields: source
                .fields
                .iter()
                .filter_map(|(name, _, field)| match field {
                    FieldSource::File(path) => Some((name.clone(), path.clone())),
                    // The cache's own fields travel with the merge.
                    FieldSource::Extra(_) => None,
                })
                .collect(),
        })
        .collect()
}

/// Whether export's file-name sanitising leaves `name` unchanged.
pub fn valid_name(folder: &Path, name: &str) -> bool {
    file_paths(folder, &[name.to_owned()], false)[0]
        .file_name()
        .is_some_and(|file| file.to_string_lossy() == format!("{name}.las"))
}

/// The existing `{name}.octree` or `{name}.octree.partial` in `folder`.
pub fn merge_conflict(folder: &Path, name: &str) -> Option<PathBuf> {
    [
        folder.join(format!("{name}.octree")),
        folder.join(format!("{name}.octree.partial")),
    ]
    .into_iter()
    .find(|path| path.exists())
}

/// Points and bytes the merged cache will hold, about: the octrees' kept
/// points at their own record size.
pub fn estimate(sources: &[ExportSource]) -> (u64, u64) {
    sources.iter().fold((0, 0), |(points, bytes), source| {
        let kept = source.octree.metadata().points;
        let size = source.octree.layout().record_size as u64;
        (points + kept, bytes + kept * size)
    })
}

fn run(
    request: &MergeRequest,
    stack: &EditStack,
    cancel: &CancelToken,
    send: &(dyn Fn(MergeEvent) + Sync),
) -> nebula_core::Result<ConvertReport> {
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
                send(MergeEvent::Waiting);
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
    let options = MergeOptions {
        name: request.name.clone(),
        output: request.folder.join(format!("{}.octree", request.name)),
        source_field: request.source_field,
        memory_budget: Some(request.memory_budget),
        threads: Some(request.threads),
    };
    merge_clouds(
        merge_inputs(request, &layers),
        &options,
        &|progress| {
            send(MergeEvent::Progress {
                done: progress.done,
                total: progress.total,
            })
        },
        cancel,
    )
    .map_err(|error| match error {
        Error::Format { detail, .. } if detail.contains("does not fit i32") => {
            Error::Invalid("The clouds are too far apart to merge".to_owned())
        }
        error => error,
    })
}

impl MergeJob {
    /// Starts the merge on its own thread; `wake` runs after every event.
    pub fn start(
        request: MergeRequest,
        stack: EditStack,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<MergeJob, String> {
        // `merge_clouds` checks neither the name nor the thread count.
        if !valid_name(&request.folder, &request.name) {
            return Err(format!("\"{}\" is not a valid name", request.name));
        }
        if request.threads == 0 {
            return Err("Merge needs at least one thread".to_owned());
        }
        if let Some(path) = merge_conflict(&request.folder, &request.name) {
            return Err(format!("{} already exists", path.display()));
        }
        let cancel = CancelToken::new(AtomicBool::new(false));
        let (tx, events) = mpsc::channel();
        let thread_cancel = cancel.clone();
        let thread = std::thread::Builder::new()
            .name("merge".to_owned())
            .spawn(move || {
                let send = |event| {
                    let _ = tx.send(event);
                    wake();
                };
                let last = match run(&request, &stack, &thread_cancel, &send) {
                    Ok(report) => MergeEvent::Finished {
                        output: report.output,
                        points: report.points,
                    },
                    Err(Error::Cancelled) => MergeEvent::Cancelled,
                    Err(error) => MergeEvent::Failed(error.to_string()),
                };
                send(last);
            })
            .map_err(|error| error.to_string())?;
        Ok(MergeJob {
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
    pub fn poll(&mut self) -> Vec<MergeEvent> {
        let mut events = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(event) => {
                    self.ended |= matches!(
                        event,
                        MergeEvent::Finished { .. } | MergeEvent::Failed(_) | MergeEvent::Cancelled
                    );
                    events.push(event);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if !std::mem::replace(&mut self.ended, true) {
                        events.push(MergeEvent::Failed("Merge stopped unexpectedly".to_owned()));
                    }
                    break;
                }
            }
        }
        events
    }
}

impl Drop for MergeJob {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edits::{EditLayer, EditStack, LayerState};
    use crate::export::ExportSource;
    use crate::scene::SourceIdentity;
    use crate::test_support::write_test_tree;
    use glam::DVec3;
    use nebula_core::edits::{Layer, LayerSpec, Members};
    use nebula_core::{CancelToken, Octree};
    use nebula_render::Transform;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::time::Duration;

    /// Three one-point nodes, moved by `shift` metres along x.
    fn source(dir: &Path, id: u64, shift: f64) -> ExportSource {
        let octree_path = dir.join(format!("tree-{id}"));
        write_test_tree(&octree_path, None, 2);
        let mut transform = Transform::identity(DVec3::ZERO);
        transform.translation.x = shift;
        ExportSource {
            id,
            name: format!("Cloud {id}"),
            octree: Arc::new(Octree::open(&octree_path).unwrap()),
            identity: SourceIdentity::from_cache(&octree_path).unwrap(),
            octree_path,
            transform,
            offset: [0.0; 3],
            registration: None,
            fields: Vec::new(),
        }
    }

    /// Deletes the root point of `cloud`.
    fn deletion(cloud: u64, complete: bool) -> EditLayer {
        let mut members = Members::default();
        members.insert("r", 1, vec![0]);
        EditLayer {
            cloud,
            layer: Layer {
                spec: LayerSpec {
                    scene_clip: None,
                    id: 1,
                    ops: Vec::new(),
                    target: 256,
                    visible: Vec::new(),
                    clip: None,
                },
                members,
                complete,
            },
            state: LayerState::Active,
        }
    }

    fn request(sources: Vec<ExportSource>, folder: &Path) -> MergeRequest {
        MergeRequest {
            sources,
            name: "merged".to_owned(),
            folder: folder.to_path_buf(),
            source_field: true,
            memory_budget: 1 << 30,
            threads: 2,
        }
    }

    fn drain(job: &mut MergeJob, timeout: Duration) -> Vec<MergeEvent> {
        let end = std::time::Instant::now() + timeout;
        let mut seen = Vec::new();
        while std::time::Instant::now() < end {
            seen.extend(job.poll());
            if seen.iter().any(|event| {
                matches!(
                    event,
                    MergeEvent::Finished { .. } | MergeEvent::Failed(_) | MergeEvent::Cancelled
                )
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        seen
    }

    fn folder_is_empty(dir: &Path) -> bool {
        std::fs::read_dir(dir).unwrap().next().is_none()
    }

    #[test]
    fn a_job_writes_the_merged_cache() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let sources = (1..=3)
            .map(|id| source(dir.path(), id, 10.0 * id as f64))
            .collect();
        let stack = EditStack::from_layers(vec![deletion(2, true)]);
        let mut job = MergeJob::start(request(sources, out.path()), stack, || {}).unwrap();
        let events = drain(&mut job, Duration::from_secs(20));
        let output = out.path().join("merged.octree");
        let finished = MergeEvent::Finished {
            output: output.clone(),
            points: 8,
        };
        assert_eq!(events.last(), Some(&finished), "{events:?}");
        assert!(events
            .iter()
            .any(|event| matches!(event, MergeEvent::Progress { .. })));
        let merged = Octree::open(&output).unwrap();
        assert_eq!(merged.metadata().points, 8);
        assert!(merged.metadata().sources.is_empty());
        assert!(!out.path().join("merged.octree.partial").exists());
    }

    #[test]
    fn merge_inputs_keep_active_layers_of_their_cloud() {
        let dir = tempfile::tempdir().unwrap();
        let mut undone = deletion(1, true);
        undone.state = LayerState::Undone;
        let layers = [deletion(1, true), undone, deletion(2, true)];
        let request = request(
            vec![source(dir.path(), 1, 0.0), source(dir.path(), 2, 0.0)],
            dir.path(),
        );
        let inputs = merge_inputs(&request, &layers);
        assert_eq!(inputs.len(), 2);
        assert_eq!(inputs[0].name, "Cloud 1");
        assert_eq!(inputs[0].cloud.layers.len(), 1);
        assert_eq!(inputs[1].cloud.layers.len(), 1);
    }

    #[test]
    fn merge_waits_for_incomplete_edits() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let sources = vec![source(dir.path(), 1, 0.0), source(dir.path(), 2, 5.0)];
        let stack = EditStack::from_layers(vec![deletion(1, false)]);
        let mut job = MergeJob::start(request(sources, out.path()), stack.clone(), || {}).unwrap();
        let events = drain(&mut job, Duration::from_millis(200));
        assert!(events.contains(&MergeEvent::Waiting));
        assert!(!events
            .iter()
            .any(|event| matches!(event, MergeEvent::Finished { .. })));
        stack.update(1, |layer| layer.complete = true);
        let events = drain(&mut job, Duration::from_secs(20));
        assert!(
            matches!(events.last(), Some(MergeEvent::Finished { points: 5, .. })),
            "{events:?}"
        );
    }

    #[test]
    fn cancel_leaves_the_folder_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        // While waiting.
        let sources = vec![source(dir.path(), 1, 0.0), source(dir.path(), 2, 5.0)];
        let stack = EditStack::from_layers(vec![deletion(1, false)]);
        let mut job = MergeJob::start(request(sources, out.path()), stack, || {}).unwrap();
        drain(&mut job, Duration::from_millis(150));
        job.cancel();
        let events = drain(&mut job, Duration::from_secs(10));
        assert_eq!(events.last(), Some(&MergeEvent::Cancelled));
        assert!(folder_is_empty(out.path()));
        // Mid-merge: the first progress report cancels.
        let sources = vec![source(dir.path(), 3, 0.0), source(dir.path(), 4, 5.0)];
        let cancel = CancelToken::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let result = run(
            &request(sources, out.path()),
            &EditStack::default(),
            &cancel,
            &move |_| flag.store(true, Ordering::Relaxed),
        );
        assert!(matches!(result, Err(nebula_core::Error::Cancelled)));
        assert!(folder_is_empty(out.path()));
    }

    #[test]
    fn an_existing_octree_is_refused_before_starting() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let sources = vec![source(dir.path(), 1, 0.0), source(dir.path(), 2, 5.0)];
        assert_eq!(merge_conflict(out.path(), "merged"), None);
        let partial = out.path().join("merged.octree.partial");
        std::fs::create_dir(&partial).unwrap();
        assert_eq!(merge_conflict(out.path(), "merged"), Some(partial.clone()));
        let error = MergeJob::start(
            request(sources.clone(), out.path()),
            EditStack::default(),
            || {},
        )
        .err()
        .unwrap();
        assert!(error.contains("merged.octree.partial"), "{error}");
        std::fs::remove_dir(&partial).unwrap();
        let octree = out.path().join("merged.octree");
        std::fs::create_dir(&octree).unwrap();
        assert_eq!(merge_conflict(out.path(), "merged"), Some(octree.clone()));
        assert!(MergeJob::start(
            request(sources.clone(), out.path()),
            EditStack::default(),
            || {}
        )
        .is_err());
        assert!(std::fs::read_dir(&octree).unwrap().next().is_none());
        // A name that is no file name, and no threads.
        let mut bad = request(sources.clone(), out.path());
        bad.name = "a/b".to_owned();
        assert!(MergeJob::start(bad, EditStack::default(), || {}).is_err());
        let mut bad = request(sources, out.path());
        bad.name = "fresh".to_owned();
        bad.threads = 0;
        assert!(MergeJob::start(bad, EditStack::default(), || {}).is_err());
    }

    #[test]
    fn a_dead_thread_fails_the_job_once() {
        let (tx, events) = mpsc::channel();
        let mut job = MergeJob {
            cancel: CancelToken::new(AtomicBool::new(false)),
            events,
            thread: None,
            ended: false,
        };
        tx.send(MergeEvent::Waiting).unwrap();
        drop(tx);
        assert_eq!(
            job.poll(),
            [
                MergeEvent::Waiting,
                MergeEvent::Failed("Merge stopped unexpectedly".to_owned())
            ]
        );
        assert!(job.poll().is_empty());
    }

    #[test]
    fn positions_too_far_apart_fail_with_a_message() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let sources = vec![source(dir.path(), 1, 0.0), source(dir.path(), 2, 1.0e7)];
        let mut job =
            MergeJob::start(request(sources, out.path()), EditStack::default(), || {}).unwrap();
        let events = drain(&mut job, Duration::from_secs(20));
        let Some(MergeEvent::Failed(message)) = events.last() else {
            panic!("{events:?}");
        };
        assert!(message.contains("too far apart"), "{message}");
        assert!(folder_is_empty(out.path()));
    }

    #[test]
    fn the_estimate_counts_kept_points_only() {
        let dir = tempfile::tempdir().unwrap();
        let whole = source(dir.path(), 1, 0.0);
        let mut part = source(dir.path(), 2, 0.0);
        let mut members = Members::default();
        members.insert("r", 1, vec![0]);
        Arc::get_mut(&mut part.octree)
            .unwrap()
            .apply_mask(Arc::new(members))
            .unwrap();
        let size = whole.octree.layout().record_size as u64;
        assert_eq!(estimate(&[whole, part]), (4, 4 * size));
    }
}
