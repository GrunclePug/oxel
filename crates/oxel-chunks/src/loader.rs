//! Bounded ownership transfer. Tier work uses nonblocking submission and polling.
//! Construction, shutdown (which joins workers) and pool sizing belong off the tick.
use crate::Budget;
use std::{
    io,
    ops::{Deref, DerefMut},
    sync::{
        Arc,
        mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel},
    },
    thread::{Builder, JoinHandle},
};

/// An owned page. Dropping it returns the same allocation to its original pool.
/// It can stay with a renderer until the transfer fence completes.
pub struct Page<P> {
    data: Option<Box<P>>,
    free: SyncSender<Box<P>>,
}
impl<P> Deref for Page<P> {
    type Target = P;
    fn deref(&self) -> &P {
        self.data.as_deref().expect("live page")
    }
}
impl<P> DerefMut for Page<P> {
    fn deref_mut(&mut self) -> &mut P {
        self.data.as_deref_mut().expect("live page")
    }
}
impl<P> Drop for Page<P> {
    fn drop(&mut self) {
        if let Some(data) = self.data.take() {
            // At most N pages exist. A disconnected pool has already shut down.
            let _ = self.free.try_send(data);
        }
    }
}

pub struct Loaded<R, P, T> {
    pub request: R,
    pub page: Page<P>,
    /// For fallible work use a Result here. Even errors return the request.
    pub result: T,
}

pub struct Loader<R, P, T> {
    free: Receiver<Box<P>>,
    recycle: SyncSender<Box<P>>,
    submit: Vec<SyncSender<(R, Page<P>)>>,
    ready: Receiver<Loaded<R, P, T>>,
    threads: Vec<JoinHandle<()>>,
    next: usize,
}

impl<R: Send + 'static, P: Send + 'static, T: Send + 'static> Loader<R, P, T> {
    /// Capacity includes queued, working, ready and borrowed pages together.
    /// A worker receives exclusive access to its page. It must initialise all
    /// values that a reader will use, including on reuse for a different key.
    pub fn new(
        workers: usize,
        capacity: usize,
        mut page: impl FnMut() -> P,
        work: impl Fn(&R, &mut P) -> T + Send + Sync + 'static,
    ) -> io::Result<Self> {
        if workers == 0 || capacity == 0 {
            return Err(io::Error::other("a loader needs workers and pages"));
        }
        let (recycle, free) = sync_channel(capacity);
        let (done, ready) = sync_channel(capacity);
        for _ in 0..capacity {
            recycle.try_send(Box::new(page())).expect("pool has room");
        }
        let mut loader = Self {
            free,
            recycle,
            submit: Vec::with_capacity(workers),
            ready,
            threads: Vec::with_capacity(workers),
            next: 0,
        };
        let work = Arc::new(work);
        for _ in 0..workers {
            let (tx, rx) = sync_channel::<(R, Page<P>)>(capacity.div_ceil(workers));
            let (done, work) = (done.clone(), work.clone());
            let handle = Builder::new().spawn(move || {
                for (request, mut page) in rx {
                    let result = work(&request, &mut page);
                    if done
                        .try_send(Loaded {
                            request,
                            page,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
            loader.threads.push(handle);
            loader.submit.push(tx);
        }
        Ok(loader)
    }

    /// Back pressure leaves ownership with the caller. Keep answering from
    /// the current tier until a result with a matching snapshot arrives.
    pub fn try_submit(&mut self, request: R) -> Result<(), R> {
        let Ok(data) = self.free.try_recv() else {
            return Err(request);
        };
        let mut job = (
            request,
            Page {
                data: Some(data),
                free: self.recycle.clone(),
            },
        );
        for _ in 0..self.submit.len() {
            let tx = &self.submit[self.next];
            self.next = (self.next + 1) % self.submit.len();
            match tx.try_send(job) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Full(back) | TrySendError::Disconnected(back)) => job = back,
            }
        }
        Err(job.0)
    }

    /// Spend a tier's allowance only once ownership transfers to a worker.
    pub fn try_schedule(
        &mut self,
        request: R,
        remaining: &mut Budget,
        cost: Budget,
    ) -> Result<(), R> {
        let mut after = *remaining;
        if !after.claim(cost) {
            return Err(request);
        }
        self.try_submit(request)?;
        *remaining = after;
        Ok(())
    }

    /// Results are unordered. The caller publishes by address and version.
    pub fn poll(&self) -> Option<Loaded<R, P, T>> {
        self.receive(false).ok().flatten()
    }

    /// Residency can wait at a simulation barrier and must detect a dead worker.
    pub(crate) fn receive(&self, wait: bool) -> Result<Option<Loaded<R, P, T>>, TryRecvError> {
        if wait {
            return self
                .ready
                .recv()
                .map(Some)
                .map_err(|_| TryRecvError::Disconnected);
        }
        match self.ready.try_recv() {
            Ok(done) => Ok(Some(done)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(error) => Err(error),
        }
    }
}
impl<R, P, T> Drop for Loader<R, P, T> {
    fn drop(&mut self) {
        self.submit.clear();
        for worker in self.threads.drain(..) {
            let _ = worker.join();
        }
    }
}
