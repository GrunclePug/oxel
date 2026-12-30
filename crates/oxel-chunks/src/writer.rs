//! Keep at most one unpublished transaction in flight. The caller owns the
//! dirty set, coalesces newer changes and clears only an acknowledged prefix.
use crate::{Commit, Digest, Loader, Prepared, WorldStore};
use std::{io, sync::Arc, time::Duration};

pub struct Completion {
    /// Present once preparation succeeded, even on an uncertain final sync.
    pub expected: Option<(Commit, Digest)>,
    pub result: io::Result<Commit>,
}

pub struct Writer<R> {
    queue: Loader<R, (), Completion>,
    interval: Duration,
    next: Duration,
    failed: bool,
    busy: bool,
}

impl<R: Send + 'static> Writer<R> {
    /// The callback borrows an owned snapshot or a set of pooled pages.
    /// Prepare, publish, and any filesystem waits happen on the worker.
    pub fn new(
        store: Arc<WorldStore>,
        interval: Duration,
        prepare: impl Fn(&WorldStore, &R) -> io::Result<Prepared> + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let queue = Loader::new(
            1,
            1,
            || (),
            move |request, _| {
                let mut expected = None;
                let result = prepare(&store, request).and_then(|p| {
                    expected = Some((p.result(), p.receipt()));
                    store.publish(p)
                });
                Completion { expected, result }
            },
        )?;
        Ok(Self {
            queue,
            interval,
            next: Duration::ZERO,
            failed: false,
            busy: false,
        })
    }

    /// Whether a save could start now. Ask before copying what it would hold.
    pub fn idle(&self, now: Duration) -> bool {
        !self.failed && now >= self.next && !self.busy
    }

    /// Supply monotonic host time. Busy, closed or early returns the job intact.
    pub fn try_save(&mut self, now: Duration, request: R) -> Result<(), R> {
        if self.failed || now < self.next {
            return Err(request);
        }
        self.queue.try_submit(request)?;
        self.busy = true;
        self.next = now.saturating_add(self.interval);
        Ok(())
    }

    /// After an error, close owners off the tick and check the receipt on
    /// reopen. Reconcile a stale parent before making a fresh writer.
    pub fn poll(&mut self) -> Option<(R, Completion)> {
        let job = self.queue.poll()?;
        self.busy = false;
        self.failed = job.result.result.is_err();
        Some((job.request, job.result))
    }
}
