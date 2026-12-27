//! Process-wide operation counts for isolated rigs. Include every worker
//! that searches a wheel. Read only after all workers have returned.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub struct Count(AtomicU64);
impl Count {
    pub fn add(&self, n: usize) {
        self.0.fetch_add(n as u64, Relaxed);
    }
    pub fn take(&self) -> u64 {
        self.0.swap(0, Relaxed)
    }
}
pub static NORMAL_STEPS: Count = Count(AtomicU64::new(0));
pub static PATCH_STEPS: Count = Count(AtomicU64::new(0));
pub static HEIGHTS: Count = Count(AtomicU64::new(0));
pub static CELLS: Count = Count(AtomicU64::new(0));
pub static SAMPLES: Count = Count(AtomicU64::new(0));
pub static PLATES: Count = Count(AtomicU64::new(0));
pub static STENCIL: Count = Count(AtomicU64::new(0));
pub static PRESS: Count = Count(AtomicU64::new(0));
pub static AIR_CORNERS: Count = Count(AtomicU64::new(0));
pub static BEDS: Count = Count(AtomicU64::new(0));
