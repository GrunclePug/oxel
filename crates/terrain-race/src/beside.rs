//! Work that goes on beside the ticks, and that a tick only waits for when it needs
//! what comes out of it.
use rayon::ThreadPool;
use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{
        OnceLock,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

/// Threads of its own. In the pool of a tick, a worker that waits for a small part of
/// the tick could pick up this work and keep the tick waiting.
fn crew() -> Option<&'static ThreadPool> {
    static CREW: OnceLock<Option<ThreadPool>> = OnceLock::new();
    CREW.get_or_init(|| {
        let cores = thread::available_parallelism().map_or(1, usize::from);
        let threads = rayon::ThreadPoolBuilder::new().num_threads((cores / 4).clamp(1, 4));
        threads
            .thread_name(|i| format!("terrain-race-{i}"))
            .build()
            .ok()
    })
    .as_ref()
}

/// Something that is either here or at work.
pub(crate) struct Beside<T> {
    here: Option<T>,
    /// Those at work come back this way, with whatever made them panic.
    back: (Sender<thread::Result<T>>, Receiver<thread::Result<T>>),
}
impl<T: Send + 'static> Beside<T> {
    pub fn new(it: T) -> Self {
        Self {
            here: Some(it),
            back: channel(),
        }
    }
    /// Waits until it is back.
    ///
    /// # Panics
    /// If its work did.
    pub fn here(&mut self) -> &mut T {
        let Self {
            here,
            back: (_, back),
        } = self;
        here.get_or_insert_with(|| match back.recv().expect("this side keeps a sender") {
            Ok(it) => it,
            Err(panic) => resume_unwind(panic),
        })
    }
    /// Sends it to work, once it is back from the work before.
    pub fn send(&mut self, work: impl FnOnce(&mut T) + Send + 'static) {
        self.here();
        let mut it = self.here.take().expect("it is here now");
        let home = self.back.0.clone();
        let go = move || {
            let done = catch_unwind(AssertUnwindSafe(|| work(&mut it))).map(|()| it);
            // Whoever sent it may be gone.
            let _ = home.send(done);
        };
        match crew() {
            Some(crew) => crew.spawn(go),
            None => go(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_comes_back_in_its_order() {
        let mut all = Beside::new(vec![]);
        for i in 0..100 {
            all.send(move |all| all.push(i));
        }
        assert!(all.here().iter().copied().eq(0..100));
    }
    #[test]
    #[should_panic(expected = "the water is on fire")]
    fn whoever_asks_for_it_learns_of_a_panic() {
        let mut it = Beside::new(());
        it.send(|()| panic!("the water is on fire"));
        it.here();
    }
}
