use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cirrus_core::convert::{CancelToken, Progress};
use cirrus_core::edits::Members;
use cirrus_core::format::metadata::Metadata;
use cirrus_core::{ConvertOptions, NormalsMode, Octree};
use cirrus_render::{CloudKey, RenderEvent};

use crate::scene::SourceIdentity;

const REQUEST_QUEUE_CAPACITY: usize = 32;
const TERMINAL_QUEUE_CAPACITY: usize = 1;
const MAX_EVENTS_PER_POLL: usize = 16;
/// Total and available RAM in bytes. On macOS sysinfo subtracts the pages the
/// memory compressor occupies from free + inactive, which reads as zero on a
/// busy Mac, so take the kernel's own free percentage instead.
pub(crate) fn memory_total_and_available() -> (u64, u64) {
    let system = sysinfo::System::new_with_specifics(
        sysinfo::RefreshKind::nothing().with_memory(sysinfo::MemoryRefreshKind::everything()),
    );
    let total = system.total_memory();
    #[cfg(target_os = "macos")]
    {
        let mut level: libc::c_int = 0;
        let mut size = std::mem::size_of::<libc::c_int>();
        // SAFETY: the name is NUL-terminated and `level`/`size` describe a valid c_int buffer.
        let status = unsafe {
            libc::sysctlbyname(
                c"kern.memorystatus_level".as_ptr(),
                (&raw mut level).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if status == 0 && (0..=100).contains(&level) {
            return (total, total / 100 * level as u64);
        }
    }
    (total, system.available_memory())
}

/// Conversion memory budget suggested for this machine right now: 80 % of
/// the free RAM, capped at 60 % of the total, at least 1 GiB.
pub fn default_conversion_memory_budget() -> u64 {
    let (total, available) = memory_total_and_available();
    ((total as f64 * 0.6).min(available as f64 * 0.8) as u64).max(1 << 30)
}

/// Most memory a conversion should take right now: all the free RAM, capped
/// at 80 % of the total so the system never pages, at least 1 GiB.
pub fn max_conversion_memory_budget() -> u64 {
    let (total, available) = memory_total_and_available();
    ((total as f64 * 0.8) as u64).min(available).max(1 << 30)
}

/// Most threads a conversion can use: every logical core.
pub fn max_conversion_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |cores| cores.get())
}
/// Conversion threads suggested for this machine: every logical core but
/// one, so the window stays responsive, at least 1.
pub fn default_conversion_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(4, |cores| cores.get().saturating_sub(1))
        .max(1)
}

#[derive(Clone, Debug)]
pub enum OpenRequest {
    Existing(PathBuf),
    Source {
        input: PathBuf,
        output: Option<PathBuf>,
    },
    /// A part of the cloud cached in `output`: the points in `mask`, or all
    /// of them without one. Never converts.
    Part {
        output: PathBuf,
        mask: Option<Arc<Members>>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenErrorKind {
    UnsupportedInput,
    MissingPath,
    DestinationDenied,
    CorruptCache,
    MemoryAdmission,
    BusyPath,
    Worker,
    Render,
}

#[derive(Clone, Debug)]
pub struct OpenError {
    pub cloud: Option<CloudKey>,
    pub kind: OpenErrorKind,
    pub message: String,
    pub retryable: bool,
}

pub struct OpenResult {
    pub key: CloudKey,
    pub metadata: Metadata,
    pub original_input: PathBuf,
    pub output_path: PathBuf,
    pub source_identity: SourceIdentity,
    pub octree: Arc<Octree>,
}

#[allow(clippy::large_enum_variant)]
pub enum OpenJobEvent {
    Progress {
        job: u64,
        fraction: f32,
        message: String,
    },
    Ready {
        job: u64,
        result: OpenResult,
    },
    Failed {
        job: u64,
        error: OpenError,
    },
    Cancelled {
        job: u64,
    },
}

struct JobState {
    key: CloudKey,
    cancel: CancelToken,
    /// The submitted request, or `None` for a destructive rebuild that is
    /// never retried.
    request: Option<OpenRequest>,
}

/// Progress of an orderly shutdown; the app may close once it is complete.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShutdownReport {
    pub running_jobs: u32,
    pub awaiting_detach: u32,
}

impl ShutdownReport {
    pub fn complete(self) -> bool {
        self.running_jobs == 0 && self.awaiting_detach == 0
    }
}

struct WorkerRequest {
    job: u64,
    key: CloudKey,
    request: OpenRequest,
    memory_budget: u64,
    threads: usize,
    force: bool,
    normals: NormalsMode,
    cancel: CancelToken,
}

enum WorkerTerminal {
    Ready { job: u64, result: Box<OpenResult> },
    Failed { job: u64, error: OpenError },
    Cancelled { job: u64, key: CloudKey },
}

struct ProgressUpdate {
    job: u64,
    key: CloudKey,
    fraction: f32,
    message: String,
}

/// A rebuild that waits until every closed reader of its output is gone.
///
/// `awaiting` holds the keys still owed a worker terminal or a renderer
/// `Detached` event. The forced conversion is sent to the worker only once
/// that set is empty and the rebuild itself was not cancelled meanwhile.
struct PendingRebuild {
    key: CloudKey,
    source: PathBuf,
    output: PathBuf,
    cancel: CancelToken,
    awaiting: HashSet<CloudKey>,
}

/// Why a cache is never written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectReason {
    /// Parts in the scene read it.
    Parts,
    /// It is a merged cloud, the only copy: it records no source file.
    Merged,
}

#[derive(Default)]
struct PathLeases {
    entries: Vec<PathLease>,
    /// Paths held for a pending rebuild job until it reaches a terminal.
    reservations: Vec<(PathBuf, u64)>,
    /// Caches in the scene that are never written: lease key, the path as the
    /// user knows it, and why.
    protected: Vec<(PathBuf, PathBuf, ProtectReason)>,
}

struct PathLease {
    path: PathBuf,
    readers: HashSet<CloudKey>,
    opening_readers: HashSet<u64>,
    writer: Option<u64>,
}

impl PathLeases {
    fn acquire_read(&mut self, path: PathBuf, job: u64, key: CloudKey) -> Result<(), OpenError> {
        let conflict = self.entries.iter().any(|lease| {
            paths_overlap(&lease.path, &path) && (lease.path != path || lease.writer.is_some())
        });
        if conflict {
            return Err(busy_path_error(key, &path));
        }
        self.check_reservations(&path, job, key)?;
        if let Some(lease) = self.entries.iter_mut().find(|lease| lease.path == path) {
            lease.opening_readers.insert(job);
        } else {
            self.entries.push(PathLease {
                path,
                readers: HashSet::new(),
                opening_readers: HashSet::from([job]),
                writer: None,
            });
        }
        Ok(())
    }

    fn acquire_write(&mut self, path: PathBuf, job: u64, key: CloudKey) -> Result<(), OpenError> {
        if self.entries.iter().any(|lease| {
            paths_overlap(&lease.path, &path)
                && (!lease.readers.is_empty()
                    || !lease.opening_readers.is_empty()
                    || lease.writer.is_some())
        }) {
            return Err(busy_path_error(key, &path));
        }
        self.check_protected(&path, key)?;
        self.check_reservations(&path, job, key)?;
        self.entries.push(PathLease {
            path,
            readers: HashSet::new(),
            opening_readers: HashSet::new(),
            writer: Some(job),
        });
        Ok(())
    }

    /// The user's path and reason of a protected cache that overlaps lease
    /// key `path`; the first listed wins.
    fn protected(&self, path: &Path) -> Option<(&Path, ProtectReason)> {
        (self.protected.iter())
            .find(|(protected, _, _)| paths_overlap(protected, path))
            .map(|(_, shown, reason)| (shown.as_path(), *reason))
    }

    fn check_protected(&self, path: &Path, key: CloudKey) -> Result<(), OpenError> {
        match self.protected(path) {
            Some((shown, reason)) => Err(protected_error(shown, reason, key)),
            None => Ok(()),
        }
    }

    /// Refuses `path` while an overlapping rebuild is pending, and refuses a
    /// rebuild job whose output is not the cache it reserved.
    fn check_reservations(&self, path: &Path, job: u64, key: CloudKey) -> Result<(), OpenError> {
        for (reserved, owner) in &self.reservations {
            if *owner == job && !paths_overlap(reserved, path) {
                return Err(OpenError {
                    cloud: Some(key),
                    kind: OpenErrorKind::BusyPath,
                    message: format!(
                        "{} is not the cache being rebuilt ({})",
                        path.display(),
                        reserved.display()
                    ),
                    retryable: false,
                });
            }
            if *owner != job && paths_overlap(reserved, path) {
                return Err(OpenError {
                    cloud: Some(key),
                    kind: OpenErrorKind::BusyPath,
                    message: format!(
                        "{} overlaps a cache being rebuilt; try again when it finishes",
                        path.display()
                    ),
                    retryable: true,
                });
            }
        }
        Ok(())
    }

    fn transfer_to_reader(&mut self, job: u64, key: CloudKey) {
        self.reservations.retain(|(_, owner)| *owner != job);
        let lease = self
            .entries
            .iter_mut()
            .find(|lease| lease.writer == Some(job) || lease.opening_readers.contains(&job))
            .expect("open job owns a path lease");
        lease.opening_readers.remove(&job);
        if lease.writer == Some(job) {
            lease.writer = None;
        }
        lease.readers.insert(key);
    }

    fn release_job(&mut self, job: u64) {
        self.reservations.retain(|(_, owner)| *owner != job);
        for lease in &mut self.entries {
            lease.opening_readers.remove(&job);
            if lease.writer == Some(job) {
                lease.writer = None;
            }
        }
        self.remove_empty();
    }

    fn release_reader(&mut self, key: CloudKey) {
        for lease in &mut self.entries {
            lease.readers.remove(&key);
        }
        self.remove_empty();
    }

    fn remove_empty(&mut self) {
        self.entries.retain(|lease| {
            !lease.readers.is_empty() || !lease.opening_readers.is_empty() || lease.writer.is_some()
        });
    }
}

/// Reports whether two normalized lease keys name the same path or nest.
///
/// Callers pass keys built by `platform_path_key` from canonicalized paths,
/// never raw user strings, so a prefix match is a genuine ancestor relation.
pub fn paths_overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

#[cfg(test)]
struct CompletionGate {
    reached: SyncSender<u64>,
    release: Receiver<()>,
}

#[derive(Default)]
struct WorkerHooks {
    #[cfg(test)]
    completion_gate: Option<CompletionGate>,
    #[cfg(test)]
    error_gate: Option<CompletionGate>,
    #[cfg(test)]
    conversion_gate: Option<CompletionGate>,
    #[cfg(test)]
    terminal_sent: Option<SyncSender<u64>>,
    #[cfg(test)]
    panic_before_conversion: bool,
}

impl WorkerHooks {
    fn before_error_terminal(&mut self, _job: u64) {
        #[cfg(test)]
        if let Some(gate) = self.error_gate.take() {
            let _ = gate.reached.send(_job);
            let _ = gate.release.recv();
        }
    }

    fn before_conversion(&mut self, _job: u64) {
        #[cfg(test)]
        assert!(!self.panic_before_conversion, "test worker panic");
        #[cfg(test)]
        if let Some(gate) = self.conversion_gate.take() {
            let _ = gate.reached.send(_job);
            let _ = gate.release.recv();
        }
    }

    fn before_terminal_send(&mut self, _job: u64) {
        #[cfg(test)]
        if let Some(gate) = self.completion_gate.take() {
            let _ = gate.reached.send(_job);
            let _ = gate.release.recv();
        }
    }

    fn after_terminal_send(&mut self, _job: u64) {
        #[cfg(test)]
        if let Some(sent) = self.terminal_sent.take() {
            let _ = sent.send(_job);
        }
    }
}

pub struct OpenManager {
    request_sender: Option<SyncSender<WorkerRequest>>,
    terminal_receiver: Receiver<WorkerTerminal>,
    progress: Arc<Mutex<Option<ProgressUpdate>>>,
    live_keys: Arc<Mutex<HashSet<CloudKey>>>,
    leases: Arc<Mutex<PathLeases>>,
    jobs: HashMap<u64, JobState>,
    rebuilds: HashMap<u64, PendingRebuild>,
    detach_requests: Vec<CloudKey>,
    /// Keys handed out for renderer detach and not yet acknowledged.
    detaching: HashSet<CloudKey>,
    /// Source conversions refused for their destination, by failed job.
    failed: HashMap<u64, OpenRequest>,
    /// The paths last given to `set_protected`, so an unchanged list skips
    /// canonicalizing.
    protected_from: Vec<(PathBuf, ProtectReason)>,
    shutting_down: bool,
    next_job: u64,
    next_cloud: u64,
    worker_error: Option<String>,
    worker: Option<JoinHandle<()>>,
    pub conversion_memory_budget: u64,
    pub conversion_threads: usize,
    pub estimate_normals: bool,
    pub recompute_normals: bool,
}

impl Default for OpenManager {
    fn default() -> Self {
        Self::new()
    }
}

impl OpenManager {
    pub fn new() -> Self {
        Self::new_with_hooks(WorkerHooks::default())
    }

    #[cfg(test)]
    fn with_completion_gate(reached: SyncSender<u64>, release: Receiver<()>) -> Self {
        Self::new_with_hooks(WorkerHooks {
            completion_gate: Some(CompletionGate { reached, release }),
            ..WorkerHooks::default()
        })
    }

    #[cfg(test)]
    fn with_error_gate(reached: SyncSender<u64>, release: Receiver<()>) -> Self {
        Self::new_with_hooks(WorkerHooks {
            error_gate: Some(CompletionGate { reached, release }),
            ..WorkerHooks::default()
        })
    }

    #[cfg(test)]
    fn with_conversion_gate(reached: SyncSender<u64>, release: Receiver<()>) -> Self {
        Self::new_with_hooks(WorkerHooks {
            conversion_gate: Some(CompletionGate { reached, release }),
            ..WorkerHooks::default()
        })
    }

    #[cfg(test)]
    fn with_buffered_terminal_gate(
        reached: SyncSender<u64>,
        release: Receiver<()>,
        terminal_sent: SyncSender<u64>,
    ) -> Self {
        Self::new_with_hooks(WorkerHooks {
            completion_gate: Some(CompletionGate { reached, release }),
            terminal_sent: Some(terminal_sent),
            ..WorkerHooks::default()
        })
    }

    fn new_with_hooks(hooks: WorkerHooks) -> Self {
        let (request_sender, request_receiver) = mpsc::sync_channel(REQUEST_QUEUE_CAPACITY);
        let (terminal_sender, terminal_receiver) = mpsc::sync_channel(TERMINAL_QUEUE_CAPACITY);
        let progress = Arc::new(Mutex::new(None));
        let live_keys = Arc::new(Mutex::new(HashSet::new()));
        let leases = Arc::new(Mutex::new(PathLeases::default()));
        let worker_progress = Arc::clone(&progress);
        let worker_live_keys = Arc::clone(&live_keys);
        let worker_leases = Arc::clone(&leases);
        let spawn = std::thread::Builder::new()
            .name("cirrus-open-worker".to_owned())
            .spawn(move || {
                worker_loop(
                    request_receiver,
                    terminal_sender,
                    worker_progress,
                    worker_live_keys,
                    worker_leases,
                    hooks,
                );
            });
        let (worker, worker_error, sender) = match spawn {
            Ok(handle) => (Some(handle), None, Some(request_sender)),
            Err(error) => (
                None,
                Some(format!("Could not start opening worker: {error}")),
                None,
            ),
        };
        Self {
            request_sender: sender,
            terminal_receiver,
            progress,
            live_keys,
            leases,
            jobs: HashMap::new(),
            rebuilds: HashMap::new(),
            detach_requests: Vec::new(),
            detaching: HashSet::new(),
            failed: HashMap::new(),
            protected_from: Vec::new(),
            shutting_down: false,
            next_job: 0,
            next_cloud: 0,
            worker_error,
            worker,
            conversion_memory_budget: default_conversion_memory_budget(),
            conversion_threads: default_conversion_threads(),
            estimate_normals: true,
            recompute_normals: false,
        }
    }

    /// How many submissions were made, whatever became of them.
    #[cfg(test)]
    pub(crate) fn submitted(&self) -> u64 {
        self.next_job
    }

    /// Sets the caches that parts read or that are merged clouds. Neither a
    /// rebuild nor a conversion may write them.
    pub fn set_protected(&mut self, paths: Vec<(PathBuf, ProtectReason)>) {
        if paths == self.protected_from {
            return;
        }
        let mut resolved = true;
        let keys = paths
            .iter()
            .map(|(path, reason)| {
                let key = canonical_path_for_lease(path).unwrap_or_else(|_| {
                    resolved = false;
                    platform_path_key(lexically_normalize(path.clone()))
                });
                (key, path.clone(), *reason)
            })
            .collect();
        self.leases
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .protected = keys;
        // A lexical key is retried on the next call: its path may exist by then.
        self.protected_from = if resolved { paths } else { Vec::new() };
    }

    /// What conversions sent from now on do about normals.
    pub fn normals_mode(&self) -> NormalsMode {
        match (self.estimate_normals, self.recompute_normals) {
            (false, _) => NormalsMode::Off,
            (true, false) => NormalsMode::Estimate,
            (true, true) => NormalsMode::Recompute,
        }
    }

    pub fn submit(&mut self, request: OpenRequest) -> Result<u64, OpenError> {
        let job = self.next_job.checked_add(1).ok_or_else(|| OpenError {
            cloud: None,
            kind: OpenErrorKind::Worker,
            message: "Open job identifiers are exhausted".to_owned(),
            retryable: false,
        })?;
        let cloud_id = self.next_cloud.checked_add(1).ok_or_else(|| OpenError {
            cloud: None,
            kind: OpenErrorKind::Worker,
            message: "Cloud identifiers are exhausted".to_owned(),
            retryable: false,
        })?;
        self.next_job = job;
        self.next_cloud = cloud_id;
        let key = CloudKey {
            id: cloud_id,
            generation: 1,
        };
        if let Some(message) = &self.worker_error {
            return Err(OpenError {
                cloud: Some(key),
                kind: OpenErrorKind::Worker,
                message: message.clone(),
                retryable: true,
            });
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.live_keys
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(key);
        self.jobs.insert(
            job,
            JobState {
                key,
                cancel: Arc::clone(&cancel),
                request: Some(request.clone()),
            },
        );
        self.send_request(WorkerRequest {
            job,
            key,
            request,
            memory_budget: self.conversion_memory_budget,
            threads: self.conversion_threads.max(1),
            force: false,
            normals: self.normals_mode(),
            cancel,
        })?;
        Ok(job)
    }

    fn send_request(&mut self, request: WorkerRequest) -> Result<(), OpenError> {
        let job = request.job;
        let key = request.key;
        let send = self
            .request_sender
            .as_ref()
            .expect("worker error checked above")
            .try_send(request);
        if let Err(error) = send {
            self.jobs.remove(&job);
            self.live_keys
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .remove(&key);
            return Err(match error {
                TrySendError::Full(_) => OpenError {
                    cloud: Some(key),
                    kind: OpenErrorKind::BusyPath,
                    message: format!(
                        "Opening queue is full (one active job and {REQUEST_QUEUE_CAPACITY} queued)"
                    ),
                    retryable: true,
                },
                TrySendError::Disconnected(_) => OpenError {
                    cloud: Some(key),
                    kind: OpenErrorKind::Worker,
                    message: "Opening worker stopped unexpectedly".to_owned(),
                    retryable: true,
                },
            });
        }
        Ok(())
    }

    /// Closes every cloud mapping `key`'s cache, then rebuilds that cache from
    /// `source` into `output` once all of them are gone.
    ///
    /// The rebuilt cloud reuses `key.id` with the next generation. The forced
    /// conversion starts only after each closed reader has been acknowledged
    /// by a worker terminal or a renderer `Detached` event, and a rebuild that
    /// is cancelled while waiting is reported as `Cancelled` without running.
    pub fn request_rebuild(
        &mut self,
        key: CloudKey,
        source: PathBuf,
        output: PathBuf,
    ) -> Result<u64, OpenError> {
        let job = self.next_job.checked_add(1).ok_or_else(|| OpenError {
            cloud: Some(key),
            kind: OpenErrorKind::Worker,
            message: "Open job identifiers are exhausted".to_owned(),
            retryable: false,
        })?;
        let generation = key.generation.checked_add(1).ok_or_else(|| OpenError {
            cloud: Some(key),
            kind: OpenErrorKind::Worker,
            message: "Cloud generations are exhausted".to_owned(),
            retryable: false,
        })?;
        if let Some(message) = &self.worker_error {
            return Err(OpenError {
                cloud: Some(key),
                kind: OpenErrorKind::Worker,
                message: message.clone(),
                retryable: true,
            });
        }
        let (sharing, opening) = {
            let mut leases = self
                .leases
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            let Some(mapped) = leases
                .entries
                .iter()
                .find(|lease| lease.readers.contains(&key))
            else {
                return Err(OpenError {
                    cloud: Some(key),
                    kind: OpenErrorKind::BusyPath,
                    message: format!(
                        "{} is not mapped by the selected cloud; wait for it to finish opening",
                        output.display()
                    ),
                    retryable: true,
                });
            };
            leases.check_protected(&mapped.path, key)?;
            let overlapping = leases
                .entries
                .iter()
                .filter(|lease| paths_overlap(&lease.path, &mapped.path));
            let sharing = overlapping
                .clone()
                .flat_map(|lease| lease.readers.iter().copied())
                .collect::<Vec<_>>();
            let opening = overlapping
                .flat_map(|lease| lease.opening_readers.iter().copied())
                .collect::<Vec<_>>();
            let reserved = mapped.path.clone();
            leases.reservations.push((reserved, job));
            (sharing, opening)
        };
        self.next_job = job;
        let mut awaiting = self.close_keys(&sharing);
        for opening_job in opening {
            if let Some(state) = self.jobs.get(&opening_job) {
                awaiting.insert(state.key);
                self.cancel(opening_job);
            }
        }
        let rebuilt = CloudKey {
            id: key.id,
            generation,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.live_keys
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(rebuilt);
        self.jobs.insert(
            job,
            JobState {
                key: rebuilt,
                cancel: Arc::clone(&cancel),
                request: None,
            },
        );
        self.rebuilds.insert(
            job,
            PendingRebuild {
                key: rebuilt,
                source,
                output,
                cancel,
                awaiting,
            },
        );
        Ok(job)
    }

    /// Invalidates `keys` and returns the ones whose release is still owed.
    ///
    /// A key with an unfinished job is cancelled and settles through its
    /// worker terminal. A key without one was handed to the renderer, so a
    /// detach request is queued and its `Detached` event settles it.
    fn close_keys(&mut self, keys: &[CloudKey]) -> HashSet<CloudKey> {
        let mut live_keys = self
            .live_keys
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let mut awaiting = HashSet::new();
        for &key in keys {
            live_keys.remove(&key);
            let mut opening = false;
            for state in self.jobs.values().filter(|state| state.key == key) {
                state.cancel.store(true, Ordering::Release);
                opening = true;
            }
            if !opening {
                self.detach_requests.push(key);
                self.detaching.insert(key);
            }
            awaiting.insert(key);
        }
        awaiting
    }

    fn acknowledge(&mut self, key: CloudKey) {
        for rebuild in self.rebuilds.values_mut() {
            rebuild.awaiting.remove(&key);
        }
    }

    fn dispatch_rebuilds(&mut self, events: &mut Vec<OpenJobEvent>) {
        let mut ready = self
            .rebuilds
            .iter()
            .filter(|(_, rebuild)| rebuild.awaiting.is_empty())
            .map(|(job, _)| *job)
            .collect::<Vec<_>>();
        ready.sort_unstable();
        for job in ready {
            let rebuild = self.rebuilds.remove(&job).expect("listed above");
            let mut live_keys = self
                .live_keys
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if !live_keys.contains(&rebuild.key) || rebuild.cancel.load(Ordering::Acquire) {
                live_keys.remove(&rebuild.key);
                drop(live_keys);
                self.jobs.remove(&job);
                self.leases
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .release_job(job);
                events.push(OpenJobEvent::Cancelled { job });
                continue;
            }
            drop(live_keys);
            let request = WorkerRequest {
                job,
                key: rebuild.key,
                request: OpenRequest::Source {
                    input: rebuild.source,
                    output: Some(rebuild.output),
                },
                memory_budget: self.conversion_memory_budget,
                threads: self.conversion_threads.max(1),
                force: true,
                normals: self.normals_mode(),
                cancel: rebuild.cancel,
            };
            if let Err(error) = self.send_request(request) {
                self.leases
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .release_job(job);
                events.push(OpenJobEvent::Failed { job, error });
            }
        }
    }

    pub fn take_detach_requests(&mut self) -> Vec<CloudKey> {
        std::mem::take(&mut self.detach_requests)
    }

    pub fn poll(&mut self) -> Vec<OpenJobEvent> {
        let mut events = Vec::with_capacity(MAX_EVENTS_PER_POLL);
        if let Some(progress) = self
            .progress
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()
        {
            if self
                .live_keys
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .contains(&progress.key)
            {
                events.push(OpenJobEvent::Progress {
                    job: progress.job,
                    fraction: progress.fraction,
                    message: progress.message,
                });
            }
        }
        while events.len() < MAX_EVENTS_PER_POLL {
            let terminal = match self.terminal_receiver.try_recv() {
                Ok(terminal) => terminal,
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            };
            match terminal {
                WorkerTerminal::Ready { job, result } => {
                    self.jobs.remove(&job);
                    let live = self
                        .live_keys
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .contains(&result.key);
                    if live {
                        events.push(OpenJobEvent::Ready {
                            job,
                            result: *result,
                        });
                    } else {
                        let key = result.key;
                        drop(result);
                        self.leases
                            .lock()
                            .unwrap_or_else(|poison| poison.into_inner())
                            .release_reader(key);
                        self.acknowledge(key);
                        events.push(OpenJobEvent::Cancelled { job });
                    }
                }
                WorkerTerminal::Failed { job, error } => {
                    let state = self.jobs.remove(&job);
                    let live = state.as_ref().is_some_and(|state| {
                        self.live_keys
                            .lock()
                            .unwrap_or_else(|poison| poison.into_inner())
                            .remove(&state.key)
                    });
                    self.leases
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .release_job(job);
                    if let Some(state) = &state {
                        self.acknowledge(state.key);
                    }
                    if live {
                        if let Some(request @ OpenRequest::Source { .. }) =
                            state.and_then(|state| state.request)
                        {
                            if matches!(
                                error.kind,
                                OpenErrorKind::DestinationDenied | OpenErrorKind::BusyPath
                            ) {
                                self.failed.insert(job, request);
                            }
                        }
                        events.push(OpenJobEvent::Failed { job, error });
                    } else {
                        events.push(OpenJobEvent::Cancelled { job });
                    }
                }
                WorkerTerminal::Cancelled { job, key } => {
                    self.jobs.remove(&job);
                    self.live_keys
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .remove(&key);
                    let mut leases = self
                        .leases
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    leases.release_job(job);
                    leases.release_reader(key);
                    drop(leases);
                    self.acknowledge(key);
                    events.push(OpenJobEvent::Cancelled { job });
                }
            }
        }
        self.dispatch_rebuilds(&mut events);
        events
    }

    pub fn cancel(&mut self, job: u64) {
        let Some(state) = self.jobs.get(&job) else {
            return;
        };
        self.live_keys
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&state.key);
        state.cancel.store(true, Ordering::Release);
    }

    pub fn close_cloud(&mut self, key: CloudKey) {
        self.close_keys(&[key]);
    }

    /// Resubmits a retryable failed source conversion into `destination`
    /// under a fresh job and key, through the same path lease gate.
    ///
    /// Cancelled jobs, corrupt caches and rebuilds are never retried.
    pub fn retry(&mut self, job: u64, destination: PathBuf) -> Result<u64, OpenError> {
        let Some(OpenRequest::Source { input, .. }) = self.failed.get(&job) else {
            return Err(OpenError {
                cloud: None,
                kind: OpenErrorKind::Worker,
                message: format!(
                    "Open job {job} has no retryable conversion failure; cancelled jobs, corrupt caches and rebuilds are not retried"
                ),
                retryable: false,
            });
        };
        let request = OpenRequest::Source {
            input: input.clone(),
            output: Some(destination),
        };
        let retried = self.submit(request)?;
        self.failed.remove(&job);
        Ok(retried)
    }

    /// Starts or continues an orderly shutdown without blocking.
    ///
    /// The first call refuses further submissions, cancels every queued or
    /// active open and requests detach for every live cloud. Every call joins
    /// the worker once it has exited and reports what is still outstanding.
    pub fn shutdown(&mut self) -> ShutdownReport {
        if !self.shutting_down {
            self.shutting_down = true;
            self.worker_error = Some("Cirrus is closing; no new clouds can be opened".to_owned());
            self.request_sender = None;
            self.failed.clear();
            let jobs = self.jobs.keys().copied().collect::<Vec<_>>();
            for job in jobs {
                self.cancel(job);
            }
            let live = self
                .live_keys
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .iter()
                .copied()
                .collect::<Vec<_>>();
            self.close_keys(&live);
        }
        if let Some(worker) = self.worker.take_if(|worker| worker.is_finished()) {
            if worker.join().is_err() {
                // A panicked worker never sends the terminals it owes; settle
                // every job it held so close cannot wait on them forever.
                let orphaned = self
                    .jobs
                    .iter()
                    .filter(|(job, _)| !self.rebuilds.contains_key(job))
                    .map(|(job, state)| (*job, state.key))
                    .collect::<Vec<_>>();
                for (job, key) in orphaned {
                    self.jobs.remove(&job);
                    self.leases
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .release_job(job);
                    self.acknowledge(key);
                }
            }
        }
        ShutdownReport {
            running_jobs: (self.jobs.len() + usize::from(self.worker.is_some())) as u32,
            awaiting_detach: self.detaching.len() as u32,
        }
    }

    pub fn accept_render_event(&mut self, event: &RenderEvent) {
        if let RenderEvent::Detached(key) = event {
            self.detaching.remove(key);
            self.leases
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .release_reader(*key);
            self.acknowledge(*key);
        }
    }

    pub fn has_pending_jobs(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// No job is running and every closed cloud's detach was acknowledged.
    pub fn is_idle(&self) -> bool {
        self.jobs.is_empty() && self.detaching.is_empty()
    }
}

/// One background file task (scene save or load) the UI polls without
/// blocking.
pub struct FileJob<T> {
    receiver: Receiver<Result<T, String>>,
    handle: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> FileJob<T> {
    pub fn spawn(
        wake: impl Fn() + Send + 'static,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let handle = std::thread::Builder::new()
            .name("cirrus-file-job".to_owned())
            .spawn(move || {
                let _ = sender.send(work());
                wake();
            })
            .map_err(|error| format!("Could not start a file worker: {error}"))?;
        Ok(Self {
            receiver,
            handle: Some(handle),
        })
    }

    /// The result once the worker finished; a worker that died reports an error.
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        let result = match self.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err("The file worker stopped unexpectedly".to_owned())
            }
        };
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        Some(result)
    }
}

impl Drop for OpenManager {
    fn drop(&mut self) {
        self.request_sender.take();
        let mut live_keys = self
            .live_keys
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        for state in self.jobs.values() {
            live_keys.remove(&state.key);
        }
        drop(live_keys);
        for state in self.jobs.values() {
            state.cancel.store(true, Ordering::Release);
        }
    }
}

fn worker_loop(
    requests: Receiver<WorkerRequest>,
    terminals: SyncSender<WorkerTerminal>,
    progress: Arc<Mutex<Option<ProgressUpdate>>>,
    live_keys: Arc<Mutex<HashSet<CloudKey>>>,
    leases: Arc<Mutex<PathLeases>>,
    mut hooks: WorkerHooks,
) {
    while let Ok(request) = requests.recv() {
        let terminal = run_request(&request, &progress, &live_keys, &leases, &mut hooks);
        hooks.before_terminal_send(request.job);
        if terminals.send(terminal).is_err() {
            break;
        }
        hooks.after_terminal_send(request.job);
    }
}

fn run_request(
    request: &WorkerRequest,
    progress: &Arc<Mutex<Option<ProgressUpdate>>>,
    live_keys: &Arc<Mutex<HashSet<CloudKey>>>,
    leases: &Arc<Mutex<PathLeases>>,
    hooks: &mut WorkerHooks,
) -> WorkerTerminal {
    if cancelled_or_dead(request, live_keys) {
        return WorkerTerminal::Cancelled {
            job: request.job,
            key: request.key,
        };
    }
    let cache = |input: &Path, mask: Option<&Arc<Members>>| {
        octree_directory(input)
            .map_err(|message| OpenError {
                cloud: Some(request.key),
                kind: OpenErrorKind::UnsupportedInput,
                message,
                retryable: false,
            })
            .and_then(|output| open_existing(request, input, &output, mask, leases))
    };
    let opened = match &request.request {
        OpenRequest::Existing(input) => cache(input, None),
        OpenRequest::Part { output, mask } => cache(output, mask.as_ref()),
        OpenRequest::Source { input, output } => {
            open_source(request, input, output.as_deref(), progress, leases, hooks)
        }
    };
    let opened = match opened {
        Ok(opened) => opened,
        Err(error) => {
            hooks.before_error_terminal(request.job);
            leases
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .release_job(request.job);
            if cancelled_or_dead(request, live_keys) {
                return WorkerTerminal::Cancelled {
                    job: request.job,
                    key: request.key,
                };
            }
            return WorkerTerminal::Failed {
                job: request.job,
                error,
            };
        }
    };
    if cancelled_or_dead(request, live_keys) {
        drop(opened.octree);
        leases
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .release_job(request.job);
        return WorkerTerminal::Cancelled {
            job: request.job,
            key: request.key,
        };
    }
    leases
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .transfer_to_reader(request.job, request.key);
    WorkerTerminal::Ready {
        job: request.job,
        result: Box::new(opened),
    }
}

fn cancelled_or_dead(request: &WorkerRequest, live_keys: &Arc<Mutex<HashSet<CloudKey>>>) -> bool {
    request.cancel.load(Ordering::Acquire)
        || !live_keys
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .contains(&request.key)
}

fn open_existing(
    request: &WorkerRequest,
    input: &Path,
    output: &Path,
    mask: Option<&Arc<Members>>,
    leases: &Arc<Mutex<PathLeases>>,
) -> Result<OpenResult, OpenError> {
    let output = std::fs::canonicalize(output)
        .map_err(|error| classify_io(error, request.key, input, false))?;
    let lease_path = platform_path_key(lexically_normalize(output.clone()));
    leases
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .acquire_read(lease_path, request.job, request.key)?;
    let mut octree = Octree::open(&output)
        .map_err(|error| classify_core(error, request.key, input, &output, false))?;
    // Before the metadata is cloned: counts and bounds are the mask's.
    if let Some(mask) = mask {
        octree
            .apply_mask(Arc::clone(mask))
            .map_err(|error| classify_core(error, request.key, input, &output, false))?;
    }
    let metadata = octree.metadata().clone();
    let source_identity = SourceIdentity::from_cache(&output)
        .map_err(|error| classify_core(error, request.key, input, &output, false))?;
    Ok(OpenResult {
        key: request.key,
        metadata,
        original_input: input.to_path_buf(),
        output_path: output,
        source_identity,
        octree: Arc::new(octree),
    })
}

fn open_source(
    request: &WorkerRequest,
    input: &Path,
    explicit_output: Option<&Path>,
    progress_slot: &Arc<Mutex<Option<ProgressUpdate>>>,
    leases: &Arc<Mutex<PathLeases>>,
    hooks: &mut WorkerHooks,
) -> Result<OpenResult, OpenError> {
    if !supported_source(input) {
        return Err(OpenError {
            cloud: Some(request.key),
            kind: OpenErrorKind::UnsupportedInput,
            message: format!(
                "Unsupported input {}. Choose a LAS, LAZ, E57, or PLY file",
                input.display()
            ),
            retryable: false,
        });
    }
    let output = explicit_output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| cirrus_core::convert::cache::octree_path_for(input));
    // A merged cache is the only copy of its cloud, whether or not the scene
    // lists it now; conversion would replace it, forced or not.
    if Metadata::read(&output.join("metadata.json"))
        .is_ok_and(|metadata| metadata.sources.is_empty())
    {
        return Err(protected_error(&output, ProtectReason::Merged, request.key));
    }
    let lease_path = canonical_path_for_lease(&output)
        .map_err(|error| classify_io(error, request.key, &output, true))?;
    // A protected cache is never written; one that already matches the
    // source opens read-only.
    let read_only = {
        let mut leases = leases.lock().unwrap_or_else(|poison| poison.into_inner());
        let shown = (!request.force)
            .then(|| {
                (leases.protected(&lease_path)).map(|(shown, reason)| (shown.to_path_buf(), reason))
            })
            .flatten();
        if shown.is_some() {
            leases.acquire_read(lease_path, request.job, request.key)?;
        } else {
            leases.acquire_write(lease_path, request.job, request.key)?;
        }
        shown
    };
    let options = ConvertOptions {
        inputs: vec![input.to_path_buf()],
        output: output.clone(),
        spacing: None,
        memory_budget: Some(request.memory_budget),
        threads: Some(request.threads),
        force: request.force,
        normals: request.normals,
    };
    let update_progress = |update: Progress| {
        let fraction = if update.total == 0 {
            0.0
        } else {
            (update.done as f64 / update.total as f64).clamp(0.0, 1.0) as f32
        };
        *progress_slot
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(ProgressUpdate {
            job: request.job,
            key: request.key,
            fraction,
            message: format!("{:?}: {} of {}", update.pass, update.done, update.total),
        });
    };
    let octree = if let Some((shown, reason)) = read_only {
        cirrus_core::convert::cache::open_matching(&options)
            .map_err(|error| classify_core(error, request.key, input, &output, false))?
            .ok_or_else(|| protected_error(&shown, reason, request.key))?
    } else {
        hooks.before_conversion(request.job);
        cirrus_core::convert::cache::open_or_convert(
            input,
            Some(options),
            &update_progress,
            &request.cancel,
        )
        .map_err(|error| classify_core(error, request.key, input, &output, true))?
    };
    let metadata = octree.metadata().clone();
    let source_identity = SourceIdentity::from_cache(&output)
        .map_err(|error| classify_core(error, request.key, input, &output, true))?;
    let output_path = std::fs::canonicalize(&output)
        .map_err(|error| classify_io(error, request.key, &output, true))?;
    Ok(OpenResult {
        key: request.key,
        metadata,
        original_input: input.to_path_buf(),
        output_path,
        source_identity,
        octree: Arc::new(octree),
    })
}

fn octree_directory(path: &Path) -> Result<PathBuf, String> {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("metadata.json"))
    {
        return path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| "metadata.json has no parent directory".to_owned());
    }
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("octree"))
    {
        return Ok(path.to_path_buf());
    }
    Err(format!(
        "{} is not an .octree directory or metadata.json",
        path.display()
    ))
}

pub(crate) fn supported_source(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "las" | "laz" | "e57" | "ply"
            )
        })
}

fn canonical_path_for_lease(path: &Path) -> std::io::Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    for ancestor in absolute.ancestors() {
        match std::fs::canonicalize(ancestor) {
            Ok(existing) => {
                let suffix = absolute
                    .strip_prefix(ancestor)
                    .expect("ancestor comes from this path");
                return Ok(platform_path_key(lexically_normalize(
                    existing.join(suffix),
                )));
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) || error.raw_os_error() == Some(267) => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        format!("no existing parent for {}", path.display()),
    ))
}

fn lexically_normalize(path: PathBuf) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(component.as_os_str()),
            Component::Normal(part) => normalized.push(part),
        }
    }
    normalized
}

#[cfg(windows)]
fn platform_path_key(path: PathBuf) -> PathBuf {
    let mut normalized = path.to_string_lossy().replace('/', "\\");
    if let Some(rest) = normalized.strip_prefix("\\\\?\\UNC\\") {
        normalized = format!("\\\\{rest}");
    } else if let Some(rest) = normalized.strip_prefix("\\\\?\\") {
        normalized = rest.to_owned();
    }
    // ponytail: Unicode to_lowercase, not the NTFS upcase table; non-ASCII case
    // folding and 8.3 short names in a not-yet-existing suffix can alias. Upgrade
    // to CompareStringOrdinal(ignore case) if that matters.
    PathBuf::from(normalized.to_lowercase())
}

#[cfg(not(windows))]
fn platform_path_key(path: PathBuf) -> PathBuf {
    path
}

fn protected_error(shown: &Path, reason: ProtectReason, key: CloudKey) -> OpenError {
    let shown = shown.to_string_lossy();
    let shown = shown.strip_prefix(r"\\?\").unwrap_or(&shown);
    let why = match reason {
        ProtectReason::Parts => "is read by parts in the scene. Export or remove its parts first.",
        ProtectReason::Merged => "is a merged cloud with no source file. Export it first.",
    };
    OpenError {
        cloud: Some(key),
        kind: OpenErrorKind::BusyPath,
        message: format!("{shown} {why}"),
        retryable: false,
    }
}

fn busy_path_error(key: CloudKey, path: &Path) -> OpenError {
    OpenError {
        cloud: Some(key),
        kind: OpenErrorKind::BusyPath,
        message: format!(
            "{} overlaps a cache currently being opened or displayed",
            path.display()
        ),
        retryable: true,
    }
}

fn classify_io(error: std::io::Error, key: CloudKey, path: &Path, destination: bool) -> OpenError {
    let (kind, retryable, action) = match error.kind() {
        std::io::ErrorKind::NotFound => (OpenErrorKind::MissingPath, true, "Check the path"),
        std::io::ErrorKind::PermissionDenied if destination => {
            (OpenErrorKind::DestinationDenied, true, "Choose destination")
        }
        _ => (OpenErrorKind::Worker, true, "Try again"),
    };
    OpenError {
        cloud: Some(key),
        kind,
        message: format!("{}: {error}. {action}", path.display()),
        retryable,
    }
}

fn classify_core(
    error: cirrus_core::Error,
    key: CloudKey,
    input: &Path,
    output: &Path,
    converting: bool,
) -> OpenError {
    let (kind, retryable, message) = match &error {
        cirrus_core::Error::Cancelled => (
            OpenErrorKind::Worker,
            false,
            format!("Opening {} was cancelled", input.display()),
        ),
        cirrus_core::Error::OutOfMemory { .. } => (
            OpenErrorKind::MemoryAdmission,
            true,
            format!(
                "Not enough conversion memory to convert {} into {}: {error}. Raise Memory limit under Advanced in the Open dialog, then retry.",
                input.display(),
                output.display()
            ),
        ),
        cirrus_core::Error::Io(io) if io.kind() == std::io::ErrorKind::NotFound => (
            OpenErrorKind::MissingPath,
            true,
            format!(
                "Missing file while opening {} (cache {}): {error}",
                input.display(),
                output.display()
            ),
        ),
        cirrus_core::Error::Io(io)
            if converting && io.kind() == std::io::ErrorKind::PermissionDenied =>
        {
            (
                OpenErrorKind::DestinationDenied,
                true,
                format!(
                    "Could not write {} for {}: {error}. Choose destination",
                    output.display(),
                    input.display()
                ),
            )
        }
        cirrus_core::Error::Source { detail, .. } if detail.contains("unsupported extension") => (
            OpenErrorKind::UnsupportedInput,
            false,
            format!("Unsupported input {}: {error}", input.display()),
        ),
        cirrus_core::Error::Format { path, .. } if !converting => {
            let part = match path.file_name().and_then(|name| name.to_str()) {
                Some("metadata.json") => "metadata",
                Some("hierarchy.bin") => "hierarchy",
                _ => "node data",
            };
            (
                OpenErrorKind::CorruptCache,
                false,
                format!(
                    "Corrupt {part} in cache {} opened from {}: {error}. Rebuild the cache from its source",
                    output.display(),
                    input.display()
                ),
            )
        }
        cirrus_core::Error::Source { .. } => (
            OpenErrorKind::UnsupportedInput,
            false,
            format!("Malformed input {}: {error}", input.display()),
        ),
        cirrus_core::Error::Format { .. } => (
            OpenErrorKind::Worker,
            false,
            format!(
                "Conversion of {} into {} failed on malformed data: {error}",
                input.display(),
                output.display()
            ),
        ),
        _ => (
            OpenErrorKind::Worker,
            true,
            format!(
                "Opening worker failed for {} (cache {}): {error}",
                input.display(),
                output.display()
            ),
        ),
    };
    OpenError {
        cloud: Some(key),
        kind,
        message,
        retryable,
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use cirrus_core::Aabb;
    use cirrus_render::{Camera, CloudKey, ColorMode, RenderEvent, RenderLimits, ViewerEngine};

    use super::{
        paths_overlap, FileJob, OpenErrorKind, OpenJobEvent, OpenManager, OpenRequest, OpenResult,
        ProtectReason, ShutdownReport,
    };
    use crate::test_support::{write_test_octree, write_test_ply};

    #[test]
    fn shutdown_requires_workers_and_readers_to_finish() {
        assert!(!ShutdownReport {
            running_jobs: 1,
            awaiting_detach: 0
        }
        .complete());
        assert!(!ShutdownReport {
            running_jobs: 0,
            awaiting_detach: 1
        }
        .complete());
        assert!(ShutdownReport::default().complete());
    }

    #[test]
    fn file_jobs_report_results_and_dead_workers() {
        let finish = |mut job: FileJob<u32>| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(result) = job.poll() {
                    return result;
                }
                assert!(Instant::now() < deadline, "file job timed out");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        assert_eq!(finish(FileJob::spawn(|| {}, || Ok(7)).unwrap()), Ok(7));
        let died = FileJob::spawn(|| {}, || -> Result<u32, String> { panic!("worker died") });
        assert!(finish(died.unwrap()).is_err());
    }

    #[test]
    fn ownership_conflicts_in_both_ancestor_directions() {
        let a = Path::new("cache/a.octree");
        assert!(paths_overlap(a, a));
        assert!(paths_overlap(a, Path::new("cache")));
        assert!(paths_overlap(a, Path::new("cache/a.octree/nested")));
        assert!(!paths_overlap(a, Path::new("cache/ab.octree")));
    }

    fn wait_for_terminal(manager: &mut OpenManager, job: u64) -> OpenJobEvent {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(event) = manager.poll().into_iter().find(|event| match event {
                OpenJobEvent::Progress { .. } => false,
                OpenJobEvent::Ready { job: found, .. }
                | OpenJobEvent::Failed { job: found, .. }
                | OpenJobEvent::Cancelled { job: found } => *found == job,
            }) {
                return event;
            }
            assert!(Instant::now() < deadline, "open job timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn existing_cache_opens_after_original_input_removal() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("removed.ply");
        std::fs::write(&source, b"source").unwrap();
        let output = dir.path().join("cached.octree");
        write_test_octree(&output, Some(&source));
        std::fs::remove_file(source).unwrap();
        let mut manager = OpenManager::new();

        let metadata_path = output.join("metadata.json");
        let job = manager
            .submit(OpenRequest::Existing(metadata_path.clone()))
            .unwrap();
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("existing cache did not open");
        };

        assert_eq!(result.output_path, output.canonicalize().unwrap());
        assert_eq!(result.original_input, metadata_path);
        assert_eq!(result.metadata.points, 1);
        assert!(result.source_identity.matches_disk());
    }

    #[test]
    fn source_conversion_uses_the_default_cache_path() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.ply");
        write_test_ply(&source);
        let expected_output = dir.path().join("source.octree");
        let mut manager = OpenManager::new();

        let job = manager
            .submit(OpenRequest::Source {
                input: source.clone(),
                output: None,
            })
            .unwrap();
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("source did not convert");
        };

        assert_eq!(result.original_input, source);
        assert_eq!(result.output_path, expected_output.canonicalize().unwrap());
        assert_eq!(result.metadata.points, 1);
    }

    #[test]
    fn cancelled_late_ready_is_dropped_before_its_path_is_released() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("cached.octree");
        let source = dir.path().join("replacement.ply");
        write_test_ply(&source);
        // A cache with a source file: one without is a merged cache, never replaced.
        write_test_octree(&output, Some(&source));
        let (reached_sender, reached_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = mpsc::sync_channel(0);
        let mut manager = OpenManager::with_completion_gate(reached_sender, release_receiver);

        let cancelled = manager
            .submit(OpenRequest::Existing(output.clone()))
            .unwrap();
        reached_receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        manager.cancel(cancelled);
        release_sender.send(()).unwrap();
        assert!(matches!(
            wait_for_terminal(&mut manager, cancelled),
            OpenJobEvent::Cancelled { .. }
        ));

        let replacement = manager
            .submit(OpenRequest::Source {
                input: source,
                output: Some(output),
            })
            .unwrap();
        assert!(matches!(
            wait_for_terminal(&mut manager, replacement),
            OpenJobEvent::Ready { .. }
        ));
    }

    #[test]
    fn non_worker_failure_after_cancellation_is_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.octree");
        let (reached_sender, reached_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = mpsc::sync_channel(0);
        let mut manager = OpenManager::with_error_gate(reached_sender, release_receiver);

        let job = manager.submit(OpenRequest::Existing(missing)).unwrap();
        reached_receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        manager.cancel(job);
        release_sender.send(()).unwrap();

        assert!(matches!(
            wait_for_terminal(&mut manager, job),
            OpenJobEvent::Cancelled { .. }
        ));
    }

    #[test]
    fn buffered_failure_is_suppressed_after_cancellation() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.octree");
        let (reached_sender, reached_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = mpsc::sync_channel(0);
        let (sent_sender, sent_receiver) = mpsc::sync_channel(0);
        let mut manager =
            OpenManager::with_buffered_terminal_gate(reached_sender, release_receiver, sent_sender);

        let job = manager.submit(OpenRequest::Existing(missing)).unwrap();
        reached_receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        release_sender.send(()).unwrap();
        sent_receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        manager.cancel(job);

        assert!(matches!(
            wait_for_terminal(&mut manager, job),
            OpenJobEvent::Cancelled { .. }
        ));
    }

    #[test]
    fn ready_result_transfers_one_octree_owner_to_attachment() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("cached.octree");
        write_test_octree(&output, None);
        let mut manager = OpenManager::new();
        let job = manager.submit(OpenRequest::Existing(output)).unwrap();
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("existing cache did not open");
        };

        let key = result.key;
        let (cloud, octree) = crate::scene::into_cloud_state(result);
        assert_eq!(cloud.key, key);
        assert!(cloud.view.visible);
        assert_eq!(cloud.view.clip, None);
        assert_eq!(cloud.view.point_size, 2.0);
        assert_eq!(cloud.view.color, ColorMode::Rgb);
        assert_eq!(cloud.view.transform.translation, glam::DVec3::ZERO);
        assert_eq!(cloud.view.transform.rotation, glam::DQuat::IDENTITY);
        assert_eq!(cloud.view.transform.pivot, glam::DVec3::splat(0.5));
        assert_eq!(Arc::strong_count(&octree), 1);

        manager.close_cloud(key);
        drop(octree);
        manager.accept_render_event(&RenderEvent::Detached(key));
    }

    #[test]
    fn mapped_cache_blocks_overlapping_source_output() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("cached.octree");
        write_test_octree(&output, None);
        let source = dir.path().join("replacement.ply");
        write_test_ply(&source);
        let mut manager = OpenManager::new();
        let open = manager
            .submit(OpenRequest::Existing(output.clone()))
            .unwrap();
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(&mut manager, open) else {
            panic!("existing cache did not open");
        };

        let outputs = [
            output.join("nested.octree"),
            dir.path().to_path_buf(),
            dir.path()
                .join("missing-parent")
                .join("..")
                .join("cached.octree"),
        ];
        for conflicting_output in outputs {
            let conflicting = manager
                .submit(OpenRequest::Source {
                    input: source.clone(),
                    output: Some(conflicting_output),
                })
                .unwrap();
            let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, conflicting)
            else {
                panic!("overlapping output was not rejected");
            };
            assert_eq!(error.kind, OpenErrorKind::BusyPath);
        }

        manager.close_cloud(result.key);
        manager.accept_render_event(&RenderEvent::Detached(result.key));
    }

    #[test]
    fn manager_holds_one_active_job_and_thirty_two_queued_requests() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("cached.octree");
        write_test_octree(&output, None);
        let (reached_sender, reached_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = mpsc::sync_channel(0);
        let mut manager = OpenManager::with_completion_gate(reached_sender, release_receiver);
        let active = manager
            .submit(OpenRequest::Existing(output.clone()))
            .unwrap();
        reached_receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        let queued = (0..32)
            .map(|index| {
                manager.submit(OpenRequest::Existing(PathBuf::from(format!(
                    "missing-{index}.octree"
                ))))
            })
            .collect::<Vec<_>>();
        assert!(queued.iter().all(Result::is_ok));
        assert_eq!(
            manager
                .submit(OpenRequest::Existing(PathBuf::from("overflow.octree")))
                .unwrap_err()
                .kind,
            OpenErrorKind::BusyPath
        );

        manager.cancel(active);
        for job in queued.into_iter().flatten() {
            manager.cancel(job);
        }
        release_sender.send(()).unwrap();
    }

    #[test]
    fn a_part_opens_a_cache_its_source_still_reads() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("a.octree");
        crate::test_support::write_test_octree(&output, None);
        let mut manager = OpenManager::new();
        let source = open_existing(&mut manager, &output);
        let job = manager
            .submit(OpenRequest::Part {
                output: source.output_path.clone(),
                mask: None,
            })
            .unwrap();
        assert!(matches!(
            wait_for_terminal(&mut manager, job),
            OpenJobEvent::Ready { .. }
        ));
        // A relink may name the cache's metadata.json, as Existing does.
        let job = manager
            .submit(OpenRequest::Part {
                output: output.join("metadata.json"),
                mask: None,
            })
            .unwrap();
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("a part did not open from metadata.json");
        };
        assert_eq!(result.output_path, source.output_path);
    }

    const PARTS_REFUSAL: &str = "Export or remove its parts first.";

    #[test]
    fn rebuild_is_refused_while_a_part_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let mut manager = OpenManager::new();
        let opened = open_existing(&mut manager, &output);
        let job = manager
            .submit(OpenRequest::Part {
                output: opened.output_path.clone(),
                mask: None,
            })
            .unwrap();
        assert!(matches!(
            wait_for_terminal(&mut manager, job),
            OpenJobEvent::Ready { .. }
        ));
        manager.set_protected(vec![(opened.output_path.clone(), ProtectReason::Parts)]);

        let error = manager
            .request_rebuild(opened.key, source, output)
            .unwrap_err();
        assert!(error.message.contains(PARTS_REFUSAL), "{}", error.message);
        assert!(manager.take_detach_requests().is_empty());
    }

    #[test]
    fn conversion_is_refused_for_an_unresolved_part() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let mut manager = OpenManager::new();
        manager.set_protected(vec![(output.clone(), ProtectReason::Parts)]);

        let job = manager
            .submit(OpenRequest::Source {
                input: source,
                output: Some(output.clone()),
            })
            .unwrap();
        let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("conversion of a protected cache was not refused");
        };
        assert!(error.message.contains(PARTS_REFUSAL), "{}", error.message);
        // The user's path, not the lease key.
        let shown = format!("{} is read by parts", output.display());
        assert!(error.message.starts_with(&shown), "{}", error.message);
    }

    #[test]
    fn a_protected_cache_that_matches_its_source_opens_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.ply");
        write_test_ply(&source);
        let output = dir.path().join("source.octree");
        let mut manager = OpenManager::new();
        let request = OpenRequest::Source {
            input: source,
            output: Some(output.clone()),
        };
        let job = manager.submit(request.clone()).unwrap();
        let OpenJobEvent::Ready { result: first, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("the source did not convert");
        };
        let written = std::fs::metadata(output.join("octree.bin"))
            .unwrap()
            .modified()
            .unwrap();
        manager.set_protected(vec![(output.clone(), ProtectReason::Parts)]);

        let job = manager.submit(request).unwrap();
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("a matching protected cache did not open");
        };
        assert_eq!(result.metadata.points, first.metadata.points);
        let after = std::fs::metadata(output.join("octree.bin"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(after, written, "the protected cache was rewritten");
    }

    const MERGED_REFUSAL: &str = "is a merged cloud with no source file. Export it first.";

    /// A cache with no source file, and a source whose conversion would land on it.
    fn merged_fixture(dir: &Path) -> (PathBuf, PathBuf) {
        let source = dir.join("source.ply");
        write_test_ply(&source);
        let output = dir.join("merged.octree");
        write_test_octree(&output, None);
        (source, output)
    }

    /// Converting a source onto the merged cache fails and leaves it as it was.
    fn refuses_to_write_a_merged_cache(set_mode: impl FnOnce(&mut OpenManager)) {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = merged_fixture(dir.path());
        let before = std::fs::read(output.join("metadata.json")).unwrap();
        let mut manager = OpenManager::new();
        set_mode(&mut manager);
        manager.set_protected(vec![(output.clone(), ProtectReason::Merged)]);
        let job = manager
            .submit(OpenRequest::Source {
                input: source,
                output: Some(output.clone()),
            })
            .unwrap();
        let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("conversion of a merged cache was not refused");
        };
        let shown = format!("{} {MERGED_REFUSAL}", output.display());
        assert_eq!(error.message, shown);
        assert_eq!(std::fs::read(output.join("metadata.json")).unwrap(), before);
    }

    #[test]
    fn a_merged_cache_refuses_recompute_normals() {
        refuses_to_write_a_merged_cache(|manager| manager.recompute_normals = true);
    }

    #[test]
    fn a_merged_cache_refuses_estimate_normals() {
        refuses_to_write_a_merged_cache(|manager| manager.estimate_normals = true);
    }

    #[test]
    fn a_merged_cache_opens_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let (_, output) = merged_fixture(dir.path());
        let before = std::fs::read(output.join("octree.bin")).unwrap();
        let mut manager = OpenManager::new();
        manager.recompute_normals = true;
        manager.set_protected(vec![(output.clone(), ProtectReason::Merged)]);
        let opened = open_existing(&mut manager, &output);
        assert!(opened.metadata.sources.is_empty());
        assert_eq!(std::fs::read(output.join("octree.bin")).unwrap(), before);
    }

    /// Both files of a cache that `write_test_octree` wrote with no source.
    fn merged_bytes(output: &Path) -> (Vec<u8>, Vec<u8>) {
        (
            std::fs::read(output.join("octree.bin")).unwrap(),
            std::fs::read(output.join("metadata.json")).unwrap(),
        )
    }

    /// No scene lists the cache: the scene was replaced, the cloud closed, or
    /// this is a later session.
    #[test]
    fn a_merged_cache_on_disk_is_not_overwritten_by_a_source_open() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = merged_fixture(dir.path());
        // The source's default cache path is the merged cache.
        let default_output = dir.path().join("source.octree");
        std::fs::rename(&output, &default_output).unwrap();
        let before = merged_bytes(&default_output);
        let mut manager = OpenManager::new();
        let job = manager
            .submit(OpenRequest::Source {
                input: source.clone(),
                output: None,
            })
            .unwrap();
        let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("a source open overwrote a merged cache");
        };
        assert_eq!(
            error.message,
            format!("{} {MERGED_REFUSAL}", default_output.display())
        );
        assert_eq!(merged_bytes(&default_output), before);

        // A forced rebuild takes the same path through the worker.
        let opened = open_existing(&mut manager, &default_output);
        let job = manager
            .request_rebuild(opened.key, source, default_output.clone())
            .unwrap();
        drop(opened.octree);
        manager.accept_render_event(&RenderEvent::Detached(opened.key));
        let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("a forced conversion overwrote a merged cache");
        };
        assert!(error.message.contains(MERGED_REFUSAL), "{}", error.message);
        assert_eq!(merged_bytes(&default_output), before);
    }

    #[test]
    fn rebuild_stays_disabled_with_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = merged_fixture(dir.path());
        let reason = crate::scene::rebuild_source(&[]).unwrap_err();
        assert!(reason.contains("no source file"), "{reason}");
        let mut manager = OpenManager::new();
        let opened = open_existing(&mut manager, &output);
        manager.set_protected(vec![(output.clone(), ProtectReason::Merged)]);

        let error = manager
            .request_rebuild(opened.key, source, output)
            .unwrap_err();
        assert!(error.message.contains(MERGED_REFUSAL), "{}", error.message);
        assert!(manager.take_detach_requests().is_empty());
    }

    #[test]
    fn parts_keep_their_own_refusal_text() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let mut manager = OpenManager::new();
        manager.set_protected(vec![(output.clone(), ProtectReason::Parts)]);
        let job = manager
            .submit(OpenRequest::Source {
                input: source,
                output: Some(output),
            })
            .unwrap();
        let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("conversion of a protected cache was not refused");
        };
        assert!(error.message.contains(PARTS_REFUSAL), "{}", error.message);
        assert!(!error.message.contains("merged"), "{}", error.message);
    }

    #[test]
    fn removing_the_last_part_allows_rebuild() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let mut manager = OpenManager::new();
        let opened = open_existing(&mut manager, &output);
        manager.set_protected(vec![(output.clone(), ProtectReason::Parts)]);
        manager.set_protected(Vec::new());

        assert!(manager.request_rebuild(opened.key, source, output).is_ok());
    }

    fn open_existing(manager: &mut OpenManager, output: &Path) -> OpenResult {
        let job = manager
            .submit(OpenRequest::Existing(output.to_path_buf()))
            .unwrap();
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(manager, job) else {
            panic!("existing cache did not open");
        };
        result
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < deadline, "condition timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn rebuild_fixture(dir: &Path) -> (PathBuf, PathBuf) {
        let source = dir.join("source.ply");
        write_test_ply(&source);
        let output = dir.join("cached.octree");
        write_test_octree(&output, Some(&source));
        (source, output)
    }

    #[test]
    fn rebuild_waits_for_every_cloud_sharing_the_output() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let (reached_sender, reached_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = mpsc::sync_channel(0);
        let mut manager = OpenManager::with_conversion_gate(reached_sender, release_receiver);
        let first = open_existing(&mut manager, &output);
        let second = open_existing(&mut manager, &output);
        let first_octree = first.octree;
        let second_octree = second.octree;

        let job = manager
            .request_rebuild(first.key, source, output.clone())
            .unwrap();
        let mut detach = manager.take_detach_requests();
        detach.sort_by_key(|key| key.id);
        assert_eq!(detach, vec![first.key, second.key]);
        assert!(manager.take_detach_requests().is_empty());

        drop(first_octree);
        manager.accept_render_event(&RenderEvent::Detached(first.key));
        manager.poll();
        assert!(
            manager.rebuilds.contains_key(&job),
            "one acknowledgment must not start the rebuild"
        );
        assert!(reached_receiver.try_recv().is_err());

        drop(second_octree);
        manager.accept_render_event(&RenderEvent::Detached(second.key));
        manager.poll();
        assert!(!manager.rebuilds.contains_key(&job));
        reached_receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        release_sender.send(()).unwrap();
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("rebuild did not complete");
        };
        assert_eq!(
            result.key,
            CloudKey {
                id: first.key.id,
                generation: 2
            }
        );
        assert_eq!(result.metadata.name, "cached");
        assert_eq!(result.output_path, output.canonicalize().unwrap());
    }

    #[test]
    fn stale_ready_is_dropped_after_rebuild_cancels_its_open() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let mut manager = OpenManager::new();
        let attached = open_existing(&mut manager, &output);
        let attached_octree = attached.octree;
        let stale = manager
            .submit(OpenRequest::Existing(output.clone()))
            .unwrap();
        let stale_key = manager.jobs[&stale].key;
        wait_until(|| {
            manager
                .leases
                .lock()
                .unwrap()
                .entries
                .iter()
                .any(|lease| lease.readers.contains(&stale_key))
        });

        let job = manager
            .request_rebuild(attached.key, source, output.clone())
            .unwrap();
        assert_eq!(manager.take_detach_requests(), vec![attached.key]);
        assert!(matches!(
            wait_for_terminal(&mut manager, stale),
            OpenJobEvent::Cancelled { .. }
        ));
        assert!(manager.rebuilds.contains_key(&job));

        drop(attached_octree);
        manager.accept_render_event(&RenderEvent::Detached(attached.key));
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("rebuild did not complete");
        };
        assert_eq!(result.key.generation, 2);
        assert_eq!(result.metadata.name, "cached");
    }

    #[test]
    fn live_node_worker_delays_detach_until_reader_is_released() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let mut manager = OpenManager::new();
        let opened = open_existing(&mut manager, &output);
        let key = opened.key;
        let (cloud, octree) = crate::scene::into_cloud_state(opened);
        let weak = Arc::downgrade(&octree);
        let mut engine = ViewerEngine::streaming(RenderLimits::default());
        engine.attach(key, octree);
        engine.set_view(
            Camera::fit(Aabb::new([0.0; 3], [1.0; 3]), 16.0 / 9.0),
            [1920, 1080],
            vec![cloud.view],
        );

        let job = manager
            .request_rebuild(key, source, output.clone())
            .unwrap();
        for detach in manager.take_detach_requests() {
            engine.detach(detach);
        }

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let events = engine.drain_events();
            let detached = events
                .iter()
                .any(|event| matches!(event, RenderEvent::Detached(detached) if *detached == key));
            if detached {
                assert!(
                    weak.upgrade().is_none(),
                    "renderer acknowledged detach while a node worker still mapped the reader"
                );
            }
            for event in &events {
                manager.accept_render_event(event);
            }
            manager.poll();
            if detached {
                break;
            }
            assert!(
                manager.rebuilds.contains_key(&job),
                "rebuild started before the renderer acknowledged detach"
            );
            assert!(
                Instant::now() < deadline,
                "renderer never acknowledged detach"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!manager.rebuilds.contains_key(&job));
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("rebuild did not complete");
        };
        assert_eq!(result.key.generation, 2);
        assert_eq!(result.metadata.name, "cached");
    }

    #[test]
    fn cancelled_rebuild_never_calls_the_converter() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let (reached_sender, reached_receiver) = mpsc::sync_channel(0);
        let (_release_sender, release_receiver) = mpsc::sync_channel(0);
        let mut manager = OpenManager::with_conversion_gate(reached_sender, release_receiver);
        let opened = open_existing(&mut manager, &output);
        let octree = opened.octree;

        let job = manager
            .request_rebuild(opened.key, source, output.clone())
            .unwrap();
        assert_eq!(manager.take_detach_requests(), vec![opened.key]);
        manager.cancel(job);
        drop(octree);
        manager.accept_render_event(&RenderEvent::Detached(opened.key));
        assert!(matches!(
            wait_for_terminal(&mut manager, job),
            OpenJobEvent::Cancelled { .. }
        ));
        assert!(!manager.rebuilds.contains_key(&job));
        assert!(!manager.has_pending_jobs());
        assert!(reached_receiver.try_recv().is_err());

        // The worker is FIFO and the conversion gate is never released, so a
        // later open of the same cache completes only if no conversion ran.
        let reopened = open_existing(&mut manager, &output);
        assert_eq!(reopened.metadata.name, "app-test");
    }

    fn wait_for_terminals(
        manager: &mut OpenManager,
        jobs: &[u64],
    ) -> std::collections::HashMap<u64, OpenJobEvent> {
        let mut found = std::collections::HashMap::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while found.len() < jobs.len() {
            for event in manager.poll() {
                let job = match &event {
                    OpenJobEvent::Progress { .. } => continue,
                    OpenJobEvent::Ready { job, .. }
                    | OpenJobEvent::Failed { job, .. }
                    | OpenJobEvent::Cancelled { job } => *job,
                };
                if jobs.contains(&job) {
                    found.insert(job, event);
                }
            }
            assert!(Instant::now() < deadline, "open jobs timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
        found
    }

    fn busy(event: &OpenJobEvent) -> bool {
        matches!(event, OpenJobEvent::Failed { error, .. } if error.kind == OpenErrorKind::BusyPath)
    }

    #[test]
    fn rebuild_refuses_opens_queued_before_or_requested_during_the_wait() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let blocker_source = dir.path().join("blocker.ply");
        write_test_ply(&blocker_source);
        let (reached_sender, reached_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = mpsc::sync_channel(0);
        let mut manager = OpenManager::with_conversion_gate(reached_sender, release_receiver);
        let mapped = open_existing(&mut manager, &output);
        let mapped_octree = mapped.octree;
        let blocker = manager
            .submit(OpenRequest::Source {
                input: blocker_source,
                output: Some(dir.path().join("blocker.octree")),
            })
            .unwrap();
        reached_receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        let queued = manager
            .submit(OpenRequest::Existing(output.clone()))
            .unwrap();

        let job = manager
            .request_rebuild(mapped.key, source, output.clone())
            .unwrap();
        assert_eq!(manager.take_detach_requests(), vec![mapped.key]);
        let during = manager
            .submit(OpenRequest::Existing(output.clone()))
            .unwrap();
        drop(mapped_octree);
        manager.accept_render_event(&RenderEvent::Detached(mapped.key));
        manager.poll();
        release_sender.send(()).unwrap();

        let events = wait_for_terminals(&mut manager, &[blocker, queued, during, job]);
        assert!(busy(&events[&queued]), "queued open attached");
        assert!(busy(&events[&during]), "open during the wait attached");
        let OpenJobEvent::Ready { result, .. } = &events[&job] else {
            panic!("rebuild did not complete");
        };
        assert_eq!(result.key.generation, 2);
        assert_eq!(result.metadata.name, "cached");
    }

    #[test]
    fn rebuild_output_must_overlap_the_mapped_cache() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let mut manager = OpenManager::new();
        let mapped = open_existing(&mut manager, &output);
        let mapped_octree = mapped.octree;
        let elsewhere = dir.path().join("elsewhere.octree");

        let job = manager
            .request_rebuild(mapped.key, source, elsewhere.clone())
            .unwrap();
        drop(mapped_octree);
        manager.accept_render_event(&RenderEvent::Detached(mapped.key));
        assert!(busy(&wait_for_terminal(&mut manager, job)));
        assert!(!elsewhere.exists());
    }

    #[test]
    fn lease_path_walks_past_a_file_ancestor() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file.txt");
        std::fs::write(&file, b"not a directory").unwrap();
        let lease =
            super::canonical_path_for_lease(&file.join("child").join("cache.octree")).unwrap();
        assert!(lease.starts_with(super::canonical_path_for_lease(&file).unwrap()));
    }

    #[cfg(windows)]
    #[test]
    fn windows_case_alias_of_mapped_cache_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("cached.octree");
        write_test_octree(&output, None);
        let source = dir.path().join("replacement.ply");
        write_test_ply(&source);
        let mut manager = OpenManager::new();
        let mapped = open_existing(&mut manager, &output);

        let conflicting = manager
            .submit(OpenRequest::Source {
                input: source,
                output: Some(dir.path().join("CACHED.OCTREE")),
            })
            .unwrap();
        let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, conflicting)
        else {
            panic!("case alias of a mapped cache was not rejected");
        };
        assert_eq!(error.kind, OpenErrorKind::BusyPath);

        manager.close_cloud(mapped.key);
        manager.accept_render_event(&RenderEvent::Detached(mapped.key));
    }

    #[cfg(windows)]
    #[test]
    fn windows_junction_alias_of_mapped_cache_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let output = real.join("cached.octree");
        write_test_octree(&output, None);
        let source = dir.path().join("replacement.ply");
        write_test_ply(&source);
        let link = dir.path().join("link");
        let junction = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&real)
            .output();
        match junction {
            Ok(created) if created.status.success() && link.join("cached.octree").is_dir() => {}
            outcome => {
                eprintln!(
                    "JUNCTION CAPABILITY UNAVAILABLE: {outcome:?}. \
                     The junction alias gate was not verified in this environment."
                );
                return;
            }
        }
        let mut manager = OpenManager::new();
        let mapped = open_existing(&mut manager, &output);

        let conflicting = manager
            .submit(OpenRequest::Source {
                input: source,
                output: Some(link.join("cached.octree")),
            })
            .unwrap();
        let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, conflicting)
        else {
            panic!("junction alias of a mapped cache was not rejected");
        };
        assert_eq!(error.kind, OpenErrorKind::BusyPath);
        eprintln!("junction alias gate verified through {}", link.display());

        manager.close_cloud(mapped.key);
        manager.accept_render_event(&RenderEvent::Detached(mapped.key));
    }

    fn shutdown_until(
        manager: &mut OpenManager,
        done: impl Fn(ShutdownReport) -> bool,
    ) -> ShutdownReport {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            manager.poll();
            let report = manager.shutdown();
            if done(report) {
                return report;
            }
            assert!(Instant::now() < deadline, "shutdown timed out: {report:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn shutdown_waits_for_worker_exit_and_detach_acknowledgment() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let (reached_sender, reached_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = mpsc::sync_channel(0);
        let mut manager = OpenManager::with_conversion_gate(reached_sender, release_receiver);
        let attached = open_existing(&mut manager, &output);
        let attached_octree = attached.octree;
        let converting = manager
            .submit(OpenRequest::Source {
                input: source,
                output: Some(dir.path().join("other.octree")),
            })
            .unwrap();
        reached_receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();

        let report = manager.shutdown();
        assert!(!report.complete());
        assert!(report.running_jobs >= 1);
        assert_eq!(report.awaiting_detach, 1);
        assert_eq!(manager.take_detach_requests(), vec![attached.key]);
        assert!(manager.submit(OpenRequest::Existing(output)).is_err());

        release_sender.send(()).unwrap();
        assert!(matches!(
            wait_for_terminal(&mut manager, converting),
            OpenJobEvent::Cancelled { .. }
        ));
        let report = shutdown_until(&mut manager, |report| report.running_jobs == 0);
        assert!(manager.worker.is_none(), "exited worker was not joined");
        assert_eq!(report.awaiting_detach, 1);
        assert!(
            !report.complete(),
            "closed before the renderer acknowledged"
        );

        drop(attached_octree);
        manager.accept_render_event(&RenderEvent::Detached(attached.key));
        assert!(manager.shutdown().complete());
    }

    #[test]
    fn repeated_shutdown_issues_no_duplicate_detaches() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("cached.octree");
        write_test_octree(&output, None);
        let mut manager = OpenManager::new();
        let closed = open_existing(&mut manager, &output);
        let live = open_existing(&mut manager, &output);
        manager.close_cloud(closed.key);
        assert_eq!(manager.take_detach_requests(), vec![closed.key]);

        for _ in 0..3 {
            assert_eq!(manager.shutdown().awaiting_detach, 2);
        }
        assert_eq!(manager.take_detach_requests(), vec![live.key]);

        manager.accept_render_event(&RenderEvent::Detached(closed.key));
        manager.accept_render_event(&RenderEvent::Detached(live.key));
        shutdown_until(&mut manager, ShutdownReport::complete);
        assert!(manager.take_detach_requests().is_empty());
    }

    #[test]
    fn failed_open_preserves_another_attached_cloud() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("cached.octree");
        write_test_octree(&output, None);
        let (reached_sender, reached_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = mpsc::sync_channel(0);
        let mut manager = OpenManager::with_error_gate(reached_sender, release_receiver);
        let attached = open_existing(&mut manager, &output);

        let failing = manager
            .submit(OpenRequest::Existing(dir.path().join("missing.octree")))
            .unwrap();
        reached_receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        release_sender.send(()).unwrap();
        let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, failing) else {
            panic!("missing cache did not fail");
        };

        assert_eq!(error.kind, OpenErrorKind::MissingPath);
        assert!(manager.take_detach_requests().is_empty());
        assert!(manager.live_keys.lock().unwrap().contains(&attached.key));
        assert!(manager
            .leases
            .lock()
            .unwrap()
            .entries
            .iter()
            .any(|lease| lease.readers.contains(&attached.key)));
    }

    #[test]
    fn cancelled_job_cannot_be_retried() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.ply");
        write_test_ply(&source);
        let (reached_sender, reached_receiver) = mpsc::sync_channel(0);
        let (release_sender, release_receiver) = mpsc::sync_channel(0);
        let mut manager = OpenManager::with_conversion_gate(reached_sender, release_receiver);
        let job = manager
            .submit(OpenRequest::Source {
                input: source,
                output: Some(dir.path().join("first.octree")),
            })
            .unwrap();
        reached_receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        manager.cancel(job);
        release_sender.send(()).unwrap();
        assert!(matches!(
            wait_for_terminal(&mut manager, job),
            OpenJobEvent::Cancelled { .. }
        ));

        let elsewhere = dir.path().join("elsewhere.octree");
        assert!(manager.retry(job, elsewhere.clone()).is_err());
        assert!(!manager.has_pending_jobs());
        assert!(!elsewhere.exists());
    }

    #[test]
    fn retry_clones_request_into_destination_through_the_lease_gate() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let mut manager = OpenManager::new();
        let mapped = open_existing(&mut manager, &output);
        let mapped_octree = mapped.octree;
        let failed = manager
            .submit(OpenRequest::Source {
                input: source.clone(),
                output: Some(output.clone()),
            })
            .unwrap();
        assert!(busy(&wait_for_terminal(&mut manager, failed)));

        let blocked = manager.retry(failed, output.clone()).unwrap();
        assert_ne!(blocked, failed);
        assert!(busy(&wait_for_terminal(&mut manager, blocked)));
        assert!(
            manager.retry(failed, output.clone()).is_err(),
            "a retried failure was retried twice"
        );

        // Queued ahead of the rebuild after its reader is released, the retry
        // must still be refused by the rebuild reservation.
        let rebuild = manager
            .request_rebuild(mapped.key, source.clone(), output.clone())
            .unwrap();
        assert_eq!(manager.take_detach_requests(), vec![mapped.key]);
        drop(mapped_octree);
        manager.accept_render_event(&RenderEvent::Detached(mapped.key));
        let racing = manager.retry(blocked, output.clone()).unwrap();
        let events = wait_for_terminals(&mut manager, &[racing, rebuild]);
        assert!(matches!(
            &events[&racing],
            OpenJobEvent::Failed { error, .. }
                if error.kind == OpenErrorKind::BusyPath && error.message.contains("being rebuilt")
        ));
        assert!(matches!(&events[&rebuild], OpenJobEvent::Ready { .. }));

        let elsewhere = dir.path().join("elsewhere.octree");
        let moved = manager.retry(racing, elsewhere.clone()).unwrap();
        let OpenJobEvent::Ready { result, .. } = wait_for_terminal(&mut manager, moved) else {
            panic!("retry into the chosen destination did not open");
        };
        assert_eq!(result.original_input, source);
        assert_eq!(result.output_path, elsewhere.canonicalize().unwrap());
        assert_ne!(result.key.id, mapped.key.id);
    }

    #[test]
    fn corruption_and_rebuild_failures_are_never_retried() {
        let dir = tempfile::tempdir().unwrap();
        let corrupt = dir.path().join("corrupt.octree");
        std::fs::create_dir(&corrupt).unwrap();
        std::fs::write(corrupt.join("metadata.json"), b"not json").unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let elsewhere = dir.path().join("elsewhere.octree");
        let mut manager = OpenManager::new();

        let job = manager.submit(OpenRequest::Existing(corrupt)).unwrap();
        let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, job) else {
            panic!("corrupt cache did not fail");
        };
        assert_eq!(error.kind, OpenErrorKind::CorruptCache);
        assert!(error.message.contains("Corrupt metadata"));
        assert!(manager.retry(job, elsewhere.clone()).is_err());

        let mapped = open_existing(&mut manager, &output);
        manager.conversion_memory_budget = 0;
        let rebuild = manager
            .request_rebuild(mapped.key, source, output.clone())
            .unwrap();
        drop(mapped.octree);
        manager.accept_render_event(&RenderEvent::Detached(mapped.key));
        let OpenJobEvent::Failed { error, .. } = wait_for_terminal(&mut manager, rebuild) else {
            panic!("rebuild without memory did not fail");
        };
        assert_eq!(error.kind, OpenErrorKind::MemoryAdmission);
        assert!(error.retryable);
        assert!(manager.retry(rebuild, elsewhere.clone()).is_err());
        assert!(!elsewhere.exists());
    }

    #[test]
    fn open_errors_have_distinct_contextual_messages() {
        use cirrus_core::Error;
        use std::io::ErrorKind;

        let key = CloudKey {
            id: 1,
            generation: 1,
        };
        let input = Path::new("in/survey.laz");
        let output = Path::new("out/survey.octree");
        let classify =
            |error, converting| super::classify_core(error, key, input, output, converting);
        let format = |name: &str| Error::Format {
            path: output.join(name),
            detail: "bad".to_owned(),
        };
        let cases = [
            (
                classify(Error::Io(ErrorKind::NotFound.into()), true),
                OpenErrorKind::MissingPath,
                "Missing file",
            ),
            (
                classify(
                    Error::Source {
                        file: input.to_path_buf(),
                        offset: 0,
                        detail: "unsupported extension".to_owned(),
                    },
                    true,
                ),
                OpenErrorKind::UnsupportedInput,
                "Unsupported input",
            ),
            (
                classify(Error::Io(ErrorKind::PermissionDenied.into()), true),
                OpenErrorKind::DestinationDenied,
                "Choose destination",
            ),
            (
                classify(format("metadata.json"), false),
                OpenErrorKind::CorruptCache,
                "Corrupt metadata",
            ),
            (
                classify(format("hierarchy.bin"), false),
                OpenErrorKind::CorruptCache,
                "Corrupt hierarchy",
            ),
            (
                classify(format("octree.bin"), false),
                OpenErrorKind::CorruptCache,
                "Corrupt node data",
            ),
            (
                classify(
                    Error::OutOfMemory {
                        needed: 2,
                        budget: 1,
                    },
                    true,
                ),
                OpenErrorKind::MemoryAdmission,
                "conversion memory",
            ),
            (
                classify(
                    Error::Attr {
                        name: "rgb".to_owned(),
                        detail: "bad".to_owned(),
                    },
                    true,
                ),
                OpenErrorKind::Worker,
                "Opening worker failed",
            ),
            (
                classify(
                    Error::Source {
                        file: input.to_path_buf(),
                        offset: 7,
                        detail: "bad header".to_owned(),
                    },
                    true,
                ),
                OpenErrorKind::UnsupportedInput,
                "Malformed input",
            ),
            (
                classify(format("chunk-r7"), true),
                OpenErrorKind::Worker,
                "Conversion of",
            ),
        ];
        for (index, (error, kind, phrase)) in cases.iter().enumerate() {
            assert_eq!(error.kind, *kind, "{}", error.message);
            assert!(error.message.contains(phrase), "{}", error.message);
            assert!(error.message.contains("survey"), "{}", error.message);
            assert!(!error.message.contains("  "), "{}", error.message);
            for (other, _, other_phrase) in &cases[index + 1..] {
                assert!(!other.message.contains(phrase), "{}", other.message);
                assert!(!error.message.contains(other_phrase), "{}", error.message);
            }
        }
        assert!(cases.iter().any(|(error, kind, _)| {
            *kind == OpenErrorKind::MemoryAdmission && error.message.contains("Advanced")
        }));
        assert!(cases[0].0.retryable && cases[6].0.retryable);
        assert!(!cases[3].0.retryable && !cases[4].0.retryable && !cases[5].0.retryable);
        assert!(!cases[8].0.retryable && !cases[9].0.retryable);
    }

    #[test]
    fn only_destination_failures_are_kept_for_retry_until_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let (source, output) = rebuild_fixture(dir.path());
        let mut manager = OpenManager::new();
        let _mapped = open_existing(&mut manager, &output);

        let missing = manager
            .submit(OpenRequest::Existing(dir.path().join("missing.octree")))
            .unwrap();
        assert!(matches!(
            wait_for_terminal(&mut manager, missing),
            OpenJobEvent::Failed { error, .. } if error.retryable
        ));
        assert!(
            manager.failed.is_empty(),
            "an existing-cache failure was kept"
        );

        let busy_output = manager
            .submit(OpenRequest::Source {
                input: source,
                output: Some(output),
            })
            .unwrap();
        assert!(busy(&wait_for_terminal(&mut manager, busy_output)));
        assert_eq!(manager.failed.len(), 1);

        manager.shutdown();
        assert!(manager.failed.is_empty());
        assert!(manager
            .retry(busy_output, dir.path().join("x.octree"))
            .is_err());
    }

    #[test]
    fn shutdown_settles_jobs_owed_by_a_panicked_worker() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.ply");
        write_test_ply(&source);
        let mut manager = OpenManager::new_with_hooks(super::WorkerHooks {
            panic_before_conversion: true,
            ..super::WorkerHooks::default()
        });
        manager
            .submit(OpenRequest::Source {
                input: source,
                output: Some(dir.path().join("out.octree")),
            })
            .unwrap();
        wait_until(|| manager.worker.as_ref().unwrap().is_finished());

        shutdown_until(&mut manager, ShutdownReport::complete);
        assert!(!manager.has_pending_jobs());
    }
}

#[cfg(test)]
mod machine_default_tests {
    #[test]
    fn conversion_defaults_follow_the_machine() {
        assert!(super::default_conversion_memory_budget() >= 1 << 30);
        let threads = super::default_conversion_threads();
        let cores = std::thread::available_parallelism().map_or(1, |c| c.get());
        assert!(threads >= 1 && threads <= cores.max(1));
        assert_eq!(super::max_conversion_threads(), cores);
        let (total, available) = super::memory_total_and_available();
        assert!(
            available > 0 && available <= total,
            "{available} of {total}"
        );
        let max = super::max_conversion_memory_budget();
        assert!(max >= super::default_conversion_memory_budget());
        assert!(max <= (total as f64 * 0.8) as u64 || max == 1 << 30);
    }
}
