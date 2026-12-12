//! Nonblocking byte-budget admission with ownership-based release.

use std::mem::size_of;
use std::sync::{Arc, Mutex};

use cirrus_core::format::layout::RecordLayout;
use cirrus_core::NodeData;

use crate::gpu::GpuPoint;

#[derive(Debug, Clone)]
pub struct Budget {
    limit: u64,
    used: Arc<Mutex<u64>>,
}

impl Budget {
    pub fn new(limit: u64) -> Self {
        Self {
            limit,
            used: Arc::new(Mutex::new(0)),
        }
    }

    pub fn reserve(&self, charge: u64) -> Option<Reservation> {
        let mut used = self
            .used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let next = used.checked_add(charge)?;
        if next > self.limit {
            return None;
        }
        *used = next;
        Some(Reservation {
            used: Arc::clone(&self.used),
            charge,
        })
    }

    pub fn used(&self) -> u64 {
        *self
            .used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn available(&self) -> u64 {
        self.limit.saturating_sub(self.used())
    }
}

#[derive(Debug)]
pub struct Reservation {
    used: Arc<Mutex<u64>>,
    charge: u64,
}

impl Reservation {
    pub fn bytes(&self) -> u64 {
        self.charge
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut used = self
            .used
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *used = used
            .checked_sub(self.charge)
            .expect("budget reservation exceeds used bytes");
    }
}

/// Conservative admission charge for one decoded node.
pub fn decoded_charge(layout: &RecordLayout, points: u32) -> Option<u64> {
    let extras = u64::try_from(layout.extras.len()).ok()?;
    let per_point = 12u64
        .checked_add(if layout.rgb.is_some() { 6 } else { 0 })?
        .checked_add(if layout.intensity.is_some() { 2 } else { 0 })?
        .checked_add(if layout.normal.is_some() { 12 } else { 0 })?
        .checked_add(if layout.classification.is_some() {
            1
        } else {
            0
        })?
        .checked_add(4u64.checked_mul(extras)?)?
        // `class_override` and `scalar`, whenever the cloud has those overlays.
        .checked_add(8)?;

    // NodeData::decode currently reserves the exact point count. The floor and
    // factor provide conservative headroom for tiny allocations and capacity changes.
    let vectors = per_point
        .checked_mul(u64::from(points).max(4))?
        .checked_mul(2)?;
    let vector_count = 1u64
        .checked_add(u64::from(layout.rgb.is_some()))?
        .checked_add(u64::from(layout.intensity.is_some()))?
        .checked_add(u64::from(layout.normal.is_some()))?
        .checked_add(u64::from(layout.classification.is_some()))?
        .checked_add(extras)?
        .checked_add(2)?;
    let vector_headers = vector_count.checked_mul(u64::try_from(size_of::<Vec<u8>>()).ok()?)?;
    let outer_extras = extras
        .max(4)
        .checked_mul(u64::try_from(size_of::<(String, Vec<f32>)>()).ok()?)?
        .checked_mul(2)?;
    let names = layout.extras.iter().try_fold(0u64, |sum, (name, _)| {
        sum.checked_add(u64::try_from(name.capacity()).ok()?.max(4).checked_mul(2)?)
    })?;

    vectors
        .checked_add(u64::try_from(size_of::<NodeData>()).ok()?)?
        .checked_add(vector_headers)?
        .checked_add(outer_extras)?
        .checked_add(names)?
        .checked_add(64)
}

/// Charge for the explicit upload staging allocation.
pub fn upload_charge(points: u32) -> Option<u64> {
    u64::from(points).checked_mul(size_of::<GpuPoint>() as u64)
}
