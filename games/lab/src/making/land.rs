//! One record for each destination. A cancelled journey may still report a
//! finished job, but only to the record that went away with it.
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Ground,
    Trees,
    Props,
    Craft,
    Tick,
    Mesh,
    Woods,
}

const JOBS: [Job; 7] = [
    Job::Ground,
    Job::Trees,
    Job::Props,
    Job::Craft,
    Job::Tick,
    Job::Mesh,
    Job::Woods,
];

#[derive(Default)]
pub struct Land(AtomicU8);
impl Land {
    pub const SHARE: f32 = 1. / JOBS.len() as f32;

    pub fn begin(&self, job: Job) {
        self.0.store(job as u8, Ordering::Relaxed);
    }

    /// The job in hand and how many jobs before it are finished.
    pub fn now(&self) -> (Job, f32) {
        let i = self.0.load(Ordering::Relaxed) as usize;
        (JOBS[i], i as f32 * Self::SHARE)
    }
}
