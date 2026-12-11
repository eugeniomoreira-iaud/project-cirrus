//! Performance health for the status line: a pure function of frame timings
//! and cache use, so it is testable without a GPU.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::diagnostics::{p95_nearest_rank, FRAME_BUDGET_MS};

const WINDOW: Duration = Duration::from_secs(2);
const CACHE_LIMIT: f64 = 0.95;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Health {
    #[default]
    Ok,
    Slow,
    MemoryLow,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CacheUse {
    pub cpu_used: u64,
    pub cpu_cap: u64,
    pub gpu_used: u64,
    pub gpu_cap: u64,
    pub loading: bool,
}

impl CacheUse {
    fn full(self) -> bool {
        let at_limit = |used: u64, cap: u64| cap > 0 && used as f64 >= cap as f64 * CACHE_LIMIT;
        self.loading
            && (at_limit(self.cpu_used, self.cpu_cap) || at_limit(self.gpu_used, self.gpu_cap))
    }
}

#[derive(Debug, Default)]
pub struct HealthTracker {
    samples: VecDeque<(Instant, f64)>,
    state: Health,
    pending: Option<(Health, Instant)>,
}

impl HealthTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates one frame. `frame_ms` is the interval of a continuously
    /// repainting viewport, or `None` at rest: the window is dropped and Slow
    /// ends, since idle time is not a frame. The cache is checked either way.
    /// A state changes only after its condition held 2 s.
    pub fn update(&mut self, now: Instant, frame_ms: Option<f64>, cache: CacheUse) -> Health {
        if let Some(ms) = frame_ms {
            self.samples.push_back((now, ms));
        } else {
            self.samples.clear();
            if self.state == Health::Slow {
                self.state = Health::Ok;
            }
            if self
                .pending
                .is_some_and(|(pending, _)| pending == Health::Slow)
            {
                self.pending = None;
            }
        }
        while self
            .samples
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) > WINDOW)
        {
            self.samples.pop_front();
        }
        let over = self.p95_ms().is_some_and(|p95| p95 > FRAME_BUDGET_MS);
        let target = if cache.full() {
            Health::MemoryLow
        } else if over {
            Health::Slow
        } else {
            Health::Ok
        };
        if target == self.state {
            self.pending = None;
        } else {
            let since = match self.pending {
                Some((pending, since)) if pending == target => since,
                _ => now,
            };
            self.pending = Some((target, since));
            if now.duration_since(since) >= WINDOW {
                self.state = target;
                self.pending = None;
            }
        }
        self.state
    }

    pub fn fps(&self) -> f64 {
        let total: f64 = self.samples.iter().map(|(_, ms)| ms).sum();
        if total > 0.0 {
            self.samples.len() as f64 * 1000.0 / total
        } else {
            0.0
        }
    }

    pub fn p95_ms(&self) -> Option<f64> {
        let ms: Vec<f64> = self.samples.iter().map(|(_, ms)| *ms).collect();
        p95_nearest_rank(&ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(
        tracker: &mut HealthTracker,
        now: &mut Instant,
        frame_ms: f64,
        secs: f64,
        cache: CacheUse,
    ) -> Health {
        let mut state = tracker.state;
        let end = *now + Duration::from_secs_f64(secs);
        while *now < end {
            *now += Duration::from_secs_f64(frame_ms / 1000.0);
            state = tracker.update(*now, Some(frame_ms), cache);
        }
        state
    }

    #[test]
    fn health_needs_two_seconds() {
        let (mut t, mut now) = (HealthTracker::new(), Instant::now());
        let idle = CacheUse::default();
        assert_eq!(run(&mut t, &mut now, 40.0, 1.9, idle), Health::Ok);
        assert_eq!(run(&mut t, &mut now, 40.0, 0.2, idle), Health::Slow);
        // The window p95 recovers after ~1.85 s of fast frames, then holds 2 s.
        assert_eq!(run(&mut t, &mut now, 10.0, 1.9, idle), Health::Slow);
        assert_eq!(run(&mut t, &mut now, 10.0, 2.1, idle), Health::Ok);
    }

    #[test]
    fn slow_burst_then_gap_stays_ok() {
        let (mut t, mut now) = (HealthTracker::new(), Instant::now());
        let idle = CacheUse::default();
        assert_eq!(run(&mut t, &mut now, 40.0, 1.5, idle), Health::Ok);
        now += Duration::from_secs(10);
        assert_eq!(t.update(now, None, idle), Health::Ok);
        now += Duration::from_millis(40);
        assert_eq!(t.update(now, Some(40.0), idle), Health::Ok);
    }

    #[test]
    fn sustained_low_fps_is_slow() {
        let (mut t, mut now) = (HealthTracker::new(), Instant::now());
        assert_eq!(
            run(&mut t, &mut now, 125.0, 4.5, CacheUse::default()),
            Health::Slow
        );
    }

    #[test]
    fn memory_low_wins() {
        let (mut t, mut now) = (HealthTracker::new(), Instant::now());
        let full = CacheUse {
            gpu_used: 96,
            gpu_cap: 100,
            loading: true,
            ..CacheUse::default()
        };
        assert_eq!(run(&mut t, &mut now, 40.0, 2.2, full), Health::MemoryLow);
    }

    #[test]
    fn memory_low_fires_at_rest() {
        let (mut t, mut now) = (HealthTracker::new(), Instant::now());
        let full = CacheUse {
            gpu_used: 96,
            gpu_cap: 100,
            loading: true,
            ..CacheUse::default()
        };
        let mut state = Health::Ok;
        for _ in 0..25 {
            now += Duration::from_millis(100);
            state = t.update(now, None, full);
        }
        assert_eq!(state, Health::MemoryLow);
    }

    #[test]
    fn full_cache_idle_is_ok() {
        let (mut t, mut now) = (HealthTracker::new(), Instant::now());
        let idle_full = CacheUse {
            cpu_used: 100,
            cpu_cap: 100,
            gpu_used: 100,
            gpu_cap: 100,
            loading: false,
        };
        assert_eq!(run(&mut t, &mut now, 10.0, 3.0, idle_full), Health::Ok);
    }
}
