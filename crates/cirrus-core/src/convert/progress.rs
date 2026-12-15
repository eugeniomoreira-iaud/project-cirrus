//! Progress reporting and cooperative cancellation for the converter.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Which converter pass a [`Progress`] event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    Bounds,
    Chunking,
    Normals,
    Indexing,
    Finalize,
}

/// One progress event. `done`/`total` are point counts, except in [`Pass::Bounds`]
/// where they count source files.
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub pass: Pass,
    pub done: u64,
    pub total: u64,
    pub eta: Option<Duration>,
}

/// Callback the converter invokes from arbitrary worker threads.
pub type ProgressFn<'a> = &'a (dyn Fn(Progress) + Sync);

/// Cooperative cancel flag, checked once per batch and once per chunk.
pub type CancelToken = Arc<AtomicBool>;

/// `elapsed * (total - done) / done`, or `None` before the first unit is done.
fn eta_of(elapsed: Duration, done: u64, total: u64) -> Option<Duration> {
    if done == 0 {
        return None;
    }
    let remaining = total.saturating_sub(done) as f64;
    Some(Duration::from_secs_f64(
        elapsed.as_secs_f64() * remaining / done as f64,
    ))
}

/// Counts completed units and forwards at most one report every 200 ms
/// (plus always the first one and always the completing one).
pub(crate) struct ProgressTracker {
    pass: Pass,
    total: u64,
    done: AtomicU64,
    started: Instant,
    last_report: Mutex<Instant>,
}

impl ProgressTracker {
    pub fn new(pass: Pass, total: u64) -> Self {
        let now = Instant::now();
        ProgressTracker {
            pass,
            total,
            done: AtomicU64::new(0),
            started: now,
            last_report: Mutex::new(now),
        }
    }

    /// Adds `n` completed units and reports if the throttle allows it.
    /// `n` must be > 0.
    pub fn add(&self, n: u64, report: ProgressFn) {
        // Keep increment and callback serialised so concurrent callers cannot
        // report a newer count before an older one.
        let mut last = self.last_report.lock().unwrap();
        let previous = self.done.fetch_add(n, Ordering::Relaxed);
        let done = previous + n;
        let now = Instant::now();
        let first = done == n;
        let complete = self.total > 0 && previous < self.total && done >= self.total;
        if !first && !complete && now.duration_since(*last) < Duration::from_millis(200) {
            return;
        }
        *last = now;
        report(Progress {
            pass: self.pass,
            done,
            total: self.total,
            eta: eta_of(now.duration_since(self.started), done, self.total),
        });
    }
}

/// `Err(Error::Cancelled)` once the token is set.
pub(crate) fn check_cancel(cancel: &CancelToken) -> crate::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(crate::Error::Cancelled)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn eta_is_elapsed_times_remaining_over_done() {
        // 10s spent on 25 of 100 -> 75 remaining -> 30s left.
        let eta = eta_of(Duration::from_secs(10), 25, 100).unwrap();
        assert!((eta.as_secs_f64() - 30.0).abs() < 1e-9, "eta = {eta:?}");
    }

    #[test]
    fn eta_is_none_before_any_progress() {
        assert!(eta_of(Duration::from_secs(3), 0, 100).is_none());
    }

    #[test]
    fn eta_is_zero_when_done_reaches_total() {
        assert_eq!(
            eta_of(Duration::from_secs(3), 100, 100).unwrap(),
            Duration::ZERO
        );
    }

    #[test]
    fn two_quick_adds_report_once() {
        let calls = AtomicUsize::new(0);
        let sink = |_p: Progress| {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let tracker = ProgressTracker::new(Pass::Chunking, 1_000);
        tracker.add(1, &sink);
        tracker.add(1, &sink);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "second add within 200 ms must be throttled"
        );
    }

    #[test]
    fn completion_always_reports() {
        let calls = AtomicUsize::new(0);
        let last = std::sync::Mutex::new(None::<Progress>);
        let sink = |p: Progress| {
            calls.fetch_add(1, Ordering::Relaxed);
            *last.lock().unwrap() = Some(p);
        };
        let tracker = ProgressTracker::new(Pass::Indexing, 3);
        tracker.add(1, &sink); // first add always reports
        tracker.add(1, &sink); // throttled
        tracker.add(1, &sink); // completion -> reports
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        let p = last.lock().unwrap().unwrap();
        assert_eq!(p.pass, Pass::Indexing);
        assert_eq!((p.done, p.total), (3, 3));
    }

    #[test]
    fn adds_after_completion_obey_throttle() {
        let calls = AtomicUsize::new(0);
        let sink = |_p: Progress| {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let tracker = ProgressTracker::new(Pass::Indexing, 3);
        tracker.add(3, &sink);
        tracker.add(1, &sink);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn check_cancel_returns_cancelled_when_set() {
        let token: CancelToken = Arc::new(AtomicBool::new(false));
        assert!(check_cancel(&token).is_ok());
        token.store(true, Ordering::Relaxed);
        assert!(matches!(check_cancel(&token), Err(crate::Error::Cancelled)));
    }
}
