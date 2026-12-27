//! Server rollback within the current process. Keep the integrators as well
//! as their last outputs. Only immutable engine maps, FFT plans and pictures
//! can be shared with a live simulation.
use crate::{Boat, vessel::Vessel};

/// An opaque in-memory save of a single simulation object. Restore in the
/// corresponding world snapshot, with the same time, inputs and environment.
#[derive(Clone)]
pub struct Checkpoint<T>(T);

impl Boat {
    /// Save between guest ticks, including unclaimed impulses, tuning, water
    /// aboard, partial spray sheets and the complete vessel.
    #[must_use]
    pub fn checkpoint(&self) -> Checkpoint<Self> {
        Checkpoint(self.clone())
    }

    /// Resume the same guest. Its contact identity belongs to the saved
    /// world, so never insert both copies into a single world.
    #[must_use]
    pub fn restore(saved: &Checkpoint<Self>) -> Self {
        saved.0.clone()
    }
}

impl Vessel {
    /// Keep the hull's carried water, propeller inflows, engine states,
    /// wave history and loads that have yet to reach the environment.
    #[must_use]
    pub fn checkpoint(&self) -> Checkpoint<Self> {
        Checkpoint(self.clone())
    }

    /// Resume a standalone vessel at the saved substep boundary.
    #[must_use]
    pub fn restore(saved: &Checkpoint<Self>) -> Self {
        saved.0.clone()
    }
}
