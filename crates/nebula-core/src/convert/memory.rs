use crate::{Error, Result};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Debug, Default)]
struct MemoryState {
    used: u64,
    active: usize,
}

/// Admission gate for active chunk work and pass-3 data retained for pass 4.
#[derive(Debug)]
pub(crate) struct MemoryGate {
    budget: u64,
    state: Mutex<MemoryState>,
    cv: Condvar,
}

impl MemoryGate {
    pub fn new(budget: u64) -> Self {
        MemoryGate {
            budget,
            state: Mutex::new(MemoryState::default()),
            cv: Condvar::new(),
        }
    }

    /// Waits while active reservations can still release enough memory.
    /// Returns immediately once retained data makes the request impossible.
    pub fn acquire(&self, bytes: u64) -> Result<()> {
        if bytes > self.budget {
            return Err(Error::OutOfMemory {
                needed: bytes,
                budget: self.budget,
            });
        }

        let mut state = self.state.lock().unwrap();
        loop {
            let needed = state.used.saturating_add(bytes);
            if needed <= self.budget {
                state.used = needed;
                state.active += 1;
                return Ok(());
            }
            if state.active == 0 {
                return Err(Error::OutOfMemory {
                    needed,
                    budget: self.budget,
                });
            }
            state = self.cv.wait(state).unwrap();
        }
    }

    pub fn release(&self, bytes: u64) {
        let mut state = self.state.lock().unwrap();
        debug_assert!(state.active > 0);
        debug_assert!(state.used >= bytes);
        state.used = state.used.saturating_sub(bytes);
        state.active = state.active.saturating_sub(1);
        drop(state);
        self.cv.notify_all();
    }

    pub(super) fn retain_permanently(&self, bytes: u64) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let needed = state.used.saturating_add(bytes);
        if needed > self.budget {
            return Err(Error::OutOfMemory {
                needed,
                budget: self.budget,
            });
        }
        state.used = needed;
        Ok(())
    }

    pub(super) fn replace_active(&self, reserved: u64, retained: u64) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        debug_assert!(state.active > 0);
        debug_assert!(state.used >= reserved);
        state.used = state.used.saturating_sub(reserved).saturating_add(retained);
        state.active = state.active.saturating_sub(1);
        let result = if state.used > self.budget {
            Err(Error::OutOfMemory {
                needed: state.used,
                budget: self.budget,
            })
        } else {
            Ok(())
        };
        drop(state);
        self.cv.notify_all();
        result
    }

    pub(super) fn acquire_reservation(self: &Arc<Self>, bytes: u64) -> Result<MemoryReservation> {
        self.acquire(bytes)?;
        Ok(MemoryReservation {
            gate: self.clone(),
            bytes,
            active: true,
        })
    }
}

/// Releases active bytes on every error and during unwinding.
pub(super) struct MemoryReservation {
    gate: Arc<MemoryGate>,
    bytes: u64,
    active: bool,
}

impl MemoryReservation {
    pub(super) fn retain(mut self, bytes: u64) -> Result<()> {
        let result = self.gate.replace_active(self.bytes, bytes);
        self.active = false;
        result
    }
}

impl Drop for MemoryReservation {
    fn drop(&mut self) {
        if self.active {
            self.gate.release(self.bytes);
        }
    }
}
