//! The simulation waits for its own cubes. Camera requests may fill the same
//! cache, but cannot change what a simulation step sees.
use crate::{Address, Loader};
use std::{
    collections::{BTreeMap, VecDeque},
    error::Error,
};

/// Loads one cube at a time on the worker. The source can keep generator state.
pub trait CubeSource<D>: Send {
    fn load(&mut self, address: Address) -> Result<D, Box<dyn Error + Send + Sync>>;
}

impl<D, S: CubeSource<D> + ?Sized> CubeSource<D> for Box<S> {
    fn load(&mut self, address: Address) -> Result<D, Box<dyn Error + Send + Sync>> {
        (**self).load(address)
    }
}

/// For games with no streamed data.
pub struct Empty;

impl CubeSource<()> for Empty {
    fn load(&mut self, _: Address) -> Result<(), Box<dyn Error + Send + Sync>> {
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("load cube {address:?}: {message}")]
    Load { address: Address, message: String },
    #[error("start cube loader: {0}")]
    Spawn(std::io::Error),
    #[error("cube loader thread stopped")]
    LoaderGone,
}

fn error_chain(error: Box<dyn Error + Send + Sync>) -> String {
    let mut message = error.to_string();
    let mut cause = error.source();
    while let Some(e) = cause {
        message.push_str(": ");
        message.push_str(&e.to_string());
        cause = e.source();
    }
    message
}

// Keep speculative work on the caller side. A requirement or shutdown can
// then wait for at most the current read, even with a full prefetch queue.
const PREFETCH: usize = 64;

#[derive(PartialEq, Eq)]
enum Pending {
    Idle,
    Loading(Address),
    Evicted,
}

pub struct Residency<D> {
    loader: Loader<Address, Box<dyn CubeSource<D>>, Result<D, String>>,
    pending: Pending,
    wanted: VecDeque<Address>,
    cache: BTreeMap<Address, Result<D, String>>,
    required: Vec<Address>,
    previous: Vec<Address>,
}

impl<D: Send + 'static> Residency<D> {
    pub fn new(source: impl CubeSource<D> + 'static) -> Result<Self, LoadError> {
        // The one reusable page owns the source, so it never needs a lock.
        let mut page = Some(Box::new(source) as Box<dyn CubeSource<D>>);
        let loader = Loader::new(
            1,
            1,
            || page.take().expect("one source page"),
            |address, source| source.load(*address).map_err(error_chain),
        )
        .map_err(LoadError::Spawn)?;
        Ok(Self {
            loader,
            pending: Pending::Idle,
            wanted: VecDeque::new(),
            cache: BTreeMap::new(),
            required: Vec::new(),
            previous: Vec::new(),
        })
    }

    /// Wait for all required cubes, retrying earlier failures once. Report the
    /// first error in caller order. Other cubes stay cached until eviction.
    pub fn require(&mut self, addresses: &[Address]) -> Result<(), LoadError> {
        self.required.clear();
        self.required.extend_from_slice(addresses);
        self.required.sort_unstable();
        self.required.dedup();
        self.wanted
            .retain(|a| self.required.binary_search(a).is_err());

        if self.pending != Pending::Idle
            && addresses
                .iter()
                .any(|a| !matches!(self.cache.get(a), Some(Ok(_))))
        {
            self.receive(true)?;
        }
        for address in &self.required {
            if self.cache.get(address).is_some_and(Result::is_err) {
                self.cache.remove(address);
            }
        }
        for &address in addresses {
            if !self.cache.contains_key(&address) {
                self.submit(address)?;
                self.receive(true)?;
            }
        }
        self.want(&[])?;
        for &address in addresses {
            if let Some(Err(message)) = self.cache.get(&address) {
                return Err(LoadError::Load {
                    address,
                    message: message.clone(),
                });
            }
        }
        Ok(())
    }

    /// Retire cubes which have left the simulation, keeping unrelated render data.
    pub fn require_for_tick(&mut self, addresses: &[Address]) -> Result<(), LoadError> {
        std::mem::swap(&mut self.previous, &mut self.required);
        let result = self.require(addresses);
        for address in &self.previous {
            if self.required.binary_search(address).is_err() {
                self.cache.remove(address);
            }
        }
        result
    }

    /// Pump best-effort render requests without waiting. Repeat the visible set
    /// each frame to retry requests past the prefetch limit.
    pub fn want(&mut self, addresses: &[Address]) -> Result<(), LoadError> {
        self.receive(false)?;
        for &address in addresses {
            if self.wanted.len() == PREFETCH {
                break;
            }
            if self.pending != Pending::Loading(address)
                && !self.cache.contains_key(&address)
                && !self.wanted.contains(&address)
            {
                self.wanted.push_back(address);
            }
        }
        if self.pending == Pending::Idle
            && let Some(address) = self.wanted.pop_front()
        {
            self.submit(address)?;
        }
        Ok(())
    }

    /// A late result for an evicted request must not repopulate the cache.
    pub fn evict(&mut self, keep: &[Address]) {
        let retain = |a: &Address| self.required.binary_search(a).is_ok() || keep.contains(a);
        self.cache.retain(|a, _| retain(a));
        self.wanted.retain(retain);
        if let Pending::Loading(address) = self.pending
            && !retain(&address)
        {
            self.pending = Pending::Evicted;
        }
    }

    fn submit(&mut self, address: Address) -> Result<(), LoadError> {
        self.loader
            .try_submit(address)
            .map_err(|_| LoadError::LoaderGone)?;
        self.pending = Pending::Loading(address);
        Ok(())
    }

    fn receive(&mut self, wait: bool) -> Result<(), LoadError> {
        if let Some(done) = self
            .loader
            .receive(wait)
            .map_err(|_| LoadError::LoaderGone)?
        {
            if self.pending != Pending::Evicted {
                self.cache.insert(done.request, done.result);
            }
            self.pending = Pending::Idle;
        }
        Ok(())
    }
}

impl<D> Residency<D> {
    pub fn get(&self, address: Address) -> Option<&D> {
        self.required.binary_search(&address).ok()?;
        self.get_any(address)
    }

    /// Render access, including cubes outside the required set.
    pub fn get_any(&self, address: Address) -> Option<&D> {
        self.cache.get(&address)?.as_ref().ok()
    }

    pub fn view(&self) -> View<'_, D> {
        View(self)
    }
}

/// The simulation can read only resident cubes it required.
pub struct View<'a, D>(&'a Residency<D>);

impl<D> View<'_, D> {
    pub fn get(&self, address: Address) -> Option<&D> {
        self.0.get(address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[expect(
        clippy::disallowed_methods,
        reason = "tests time the loader, not the simulation"
    )]
    fn now() -> Instant {
        Instant::now()
    }

    struct Slow(u64);

    impl CubeSource<String> for Slow {
        fn load(&mut self, c: Address) -> Result<String, Box<dyn Error + Send + Sync>> {
            std::thread::sleep(Duration::from_millis(self.0));
            if c.ijh()[0] < 0 {
                return Err("no chunks to the west".into());
            }
            Ok(format!("{},{},{}", c.ijh()[0], c.ijh()[2], c.ijh()[1]))
        }
    }

    struct Panics;

    impl CubeSource<u8> for Panics {
        fn load(&mut self, _: Address) -> Result<u8, Box<dyn Error + Send + Sync>> {
            panic!("source broke");
        }
    }

    #[test]
    fn required_chunks_are_resident_after_require() {
        let mut chunks = Residency::new(Slow(5)).expect("loader starts");
        let a = Address::flat(0, [0, 0, 0]);
        let b = Address::flat(0, [1, 0, 0]);
        chunks.require(&[a, b]).expect("loads");
        assert_eq!(chunks.get(a).map(String::as_str), Some("0,0,0"));
        assert_eq!(chunks.view().get(b).map(String::as_str), Some("1,0,0"));
    }

    #[test]
    fn wanted_chunks_are_hidden_from_the_simulation() {
        let mut chunks = Residency::new(Slow(1)).expect("loader starts");
        let far = Address::flat(0, [5, 0, 0]);
        chunks.want(&[far]).expect("requests");
        let start = now();
        while chunks.get_any(far).is_none() && start.elapsed() < Duration::from_secs(5) {
            chunks.want(&[]).expect("drains");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(chunks.get_any(far).is_some());
        assert!(chunks.get(far).is_none());
        assert!(chunks.view().get(far).is_none());
        chunks.evict(&[]);
        assert!(chunks.get_any(far).is_none());
    }

    #[test]
    fn required_chunks_jump_the_queue() {
        let mut chunks = Residency::new(Slow(20)).expect("loader starts");
        let wants: Vec<Address> = (10..40).map(|x| Address::flat(0, [x, 0, 0])).collect();
        chunks.want(&wants).expect("requests");
        let start = now();
        chunks
            .require(&[Address::flat(0, [0, 0, 0])])
            .expect("loads");
        // 30 wants would take 600 ms; the requirement waits for at most a couple.
        assert!(
            start.elapsed() < Duration::from_millis(300),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn drop_does_not_wait_for_the_queue() {
        let mut chunks = Residency::new(Slow(20)).expect("loader starts");
        let wants: Vec<Address> = (0..50).map(|x| Address::flat(0, [x, 0, 0])).collect();
        chunks.want(&wants).expect("requests");
        let start = now();
        drop(chunks);
        assert!(
            start.elapsed() < Duration::from_millis(200),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn load_errors_are_reported_in_order_and_retried() {
        let mut chunks = Residency::new(Slow(1)).expect("loader starts");
        let (w1, w2) = (Address::flat(0, [-1, 0, 0]), Address::flat(0, [-2, 0, 0]));
        chunks.want(&[w2]).expect("requests");
        let err = chunks.require(&[w1, w2]).expect_err("west fails");
        let msg = err.to_string();
        assert!(
            msg.contains("[-1, 0, 0]") && msg.contains("no chunks to the west"),
            "{msg}"
        );
        chunks.require(&[]).expect("nothing required");
        chunks.evict(&[]);
        assert!(chunks.require(&[w1]).is_err(), "retried and failed again");
    }

    #[test]
    fn require_after_evict_reloads() {
        let mut chunks = Residency::new(Slow(1)).expect("loader starts");
        let a = Address::flat(0, [3, 0, 0]);
        chunks.require(&[a]).expect("loads");
        chunks.require(&[]).expect("nothing required");
        chunks.evict(&[]);
        assert!(chunks.get_any(a).is_none());
        chunks.require(&[a]).expect("reloads");
        assert!(chunks.get(a).is_some());
    }

    #[test]
    fn eviction_cancels_pending_and_queued_wants() {
        let mut chunks = Residency::new(Empty).expect("loader starts");
        let [a, b, c] = [0, 1, 2].map(|x| Address::flat(0, [x, 0, 0]));
        chunks.want(&[a, b]).expect("requests");
        chunks.evict(&[]);
        chunks.require(&[c]).expect("passes the first request");
        assert!(chunks.get_any(a).is_none());
        assert!(chunks.wanted.is_empty());
        assert!(chunks.pending == Pending::Idle);
    }

    #[test]
    fn retry_while_prefetch_is_pending() {
        struct Flaky(bool);
        impl CubeSource<()> for Flaky {
            fn load(&mut self, _: Address) -> Result<(), Box<dyn Error + Send + Sync>> {
                if std::mem::take(&mut self.0) {
                    return Err("transient".into());
                }
                Ok(())
            }
        }
        let mut chunks = Residency::new(Flaky(true)).expect("loader starts");
        let [a, b] = [0, 1].map(|x| Address::flat(0, [x, 0, 0]));
        chunks
            .require(&[a, a])
            .expect_err("one attempt per address");
        chunks.want(&[b]).expect("requests");
        chunks.require_for_tick(&[a]).expect("retries");
        assert_eq!(chunks.view().get(a), Some(&()));
        chunks.require_for_tick(&[]).expect("retires");
        assert_eq!(chunks.get_any(a), None);
        assert_eq!(chunks.get_any(b), Some(&()));
    }

    #[test]
    fn a_panicking_source_reports_loader_gone() {
        let mut chunks = Residency::new(Panics).expect("loader starts");
        let err = chunks
            .require(&[Address::flat(0, [0, 0, 0])])
            .expect_err("source panics");
        assert!(matches!(err, LoadError::LoaderGone), "{err}");
    }
}
