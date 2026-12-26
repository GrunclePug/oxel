//! What takes longer than a frame is made beside the frames, so that the window always
//! answers: the first world with the picture of it.
use crate::maps::{Map, Site};
use std::{
    sync::atomic::{AtomicU8, Ordering},
    thread::{self, JoinHandle},
};

/// Something that a thread makes. Whoever drops this does not want it any more.
pub struct Making<T>(JoinHandle<T>);
impl<T: Send + 'static> Making<T> {
    pub fn start(name: &str, make: impl FnOnce() -> T + Send + 'static) -> Self {
        // As much room as the main thread has, which did this before.
        let thread = thread::Builder::new().name(name.into()).stack_size(8 << 20);
        Self(thread.spawn(make).expect("the system refused a thread"))
    }
    pub fn is_there(&self) -> bool {
        self.0.is_finished()
    }
    /// Waits for it if it is not there yet. An error is the panic that ended the thread.
    pub fn take(self) -> thread::Result<T> {
        self.0.join()
    }
}

/// What has to be there before the first picture, in the order in which a player reads of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Ground,
    Light,
    Crafts,
    Picture,
}
impl Step {
    const ALL: [Self; 4] = [Self::Ground, Self::Light, Self::Crafts, Self::Picture];
}
/// Which of them are done.
#[derive(Default)]
pub struct Steps(AtomicU8);
impl Steps {
    pub fn done(&self, step: Step) {
        self.0.fetch_or(1 << step as u8, Ordering::Relaxed);
    }
    /// The first one that is still open, and the share of all that is done.
    pub fn now(&self) -> (Step, f32) {
        let done = self.0.load(Ordering::Relaxed);
        let open = Step::ALL
            .into_iter()
            .find(|&step| done & 1 << step as u8 == 0);
        (
            open.unwrap_or(Step::Picture),
            done.count_ones() as f32 / Step::ALL.len() as f32,
        )
    }
}

pub type Place = (&'static Map, &'static Site);
