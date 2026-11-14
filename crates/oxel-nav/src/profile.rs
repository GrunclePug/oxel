//! Test-only coarse bake timers; never compiled into the library.
#![expect(
    clippy::disallowed_methods,
    reason = "release evidence measures wall time"
)]

use std::{
    cell::RefCell,
    collections::BTreeMap,
    time::{Duration, Instant},
};

thread_local! {
    static TIMES: RefCell<BTreeMap<&'static str, Duration>> = RefCell::default();
}

pub(crate) struct Timer(Instant);

impl Timer {
    pub(crate) fn new() -> Self {
        Self(Instant::now())
    }
    pub(crate) fn mark(&mut self, name: &'static str) {
        let elapsed = self.0.elapsed();
        TIMES.with(|times| *times.borrow_mut().entry(name).or_default() += elapsed);
        self.0 = Instant::now();
    }
}

pub(crate) fn reset() {
    TIMES.with(|times| times.borrow_mut().clear());
}
pub(crate) fn report() -> Duration {
    TIMES.with(|times| {
        let times = times.borrow();
        for (stage, elapsed) in times.iter() {
            println!("stage {stage}: {elapsed:?}");
        }
        times
            .iter()
            .filter(|(stage, _)| !stage.starts_with("topology "))
            .map(|(_, elapsed)| elapsed)
            .sum()
    })
}
