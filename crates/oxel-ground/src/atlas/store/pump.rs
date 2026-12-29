//! The writer and reader can each be inside a disk call. Neither owns the
//! simulation's patches, nor holds the pending table during I/O.
use super::*;
use std::sync::OnceLock;

type Reply = Arc<OnceLock<io::Result<Tile>>>;
type Request = (Key, Reply);

#[derive(Default)]
pub(in crate::atlas) struct Read {
    sent: bool,
    weather_joined: bool,
    replaced: CellMask,
    initial: Option<Arc<Archive>>,
    reply: Reply,
}
impl Read {
    pub(in crate::atlas) fn dirty(&self, t: &Patch) -> bool {
        t.edits > u64::from(self.weather_joined)
            || t.covered.any()
            || t.hosts
            || self.replaced.any()
    }

    fn offer(&mut self, key: Key, tx: &mpsc::SyncSender<Request>) {
        if self.sent {
            // The queue or worker owns the only other reference until
            // publication. If it unwound, no result can still be coming.
            if self.reply.get().is_none() && Arc::strong_count(&self.reply) == 1 {
                let _ = self
                    .reply
                    .set(Err(io::Error::other("ground reader exited")));
            }
            return;
        }
        match tx.try_send((key, self.reply.clone())) {
            Ok(()) => self.sent = true,
            Err(mpsc::TrySendError::Full(_)) => {}
            Err(mpsc::TrySendError::Disconnected(_)) => {
                let _ = self
                    .reply
                    .set(Err(io::Error::other("ground reader exited")));
            }
        }
    }
}

pub(super) struct Reads {
    pub(super) active: KeyMap<Read>,
    pub(super) preview: KeyMap<Read>,
    tx: Option<mpsc::SyncSender<Request>>,
    task: Option<thread::JoinHandle<()>>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Loading {
    /// Tile requests sent to the reader since open.
    pub requests: u64,
    pub completed: u64,
    /// Exact sheets that were ready before entering the active rings.
    pub prefetched: u64,
    /// Notifications folded into a wake already in the queue.
    pub coalesced: u64,
    /// Replacements of a still pending tile.
    pub merged: u64,
    pub pending_reads: usize,
    pub pending_writes: usize,
    /// Foreground disk reads and durability barriers, including explicit
    /// open, close, checkpoint and flush. Compare just across simulation ticks.
    pub waits: u64,
    /// Elapsed time for lookup, scheduling and integrating arriving detail.
    /// Excludes the common simulation work of building and adapting patches.
    pub load_time: std::time::Duration,
    /// Elapsed time for preparing retiring sheets and handing stocks to the writer.
    pub save_time: std::time::Duration,
    /// Full atlas activation including common planning, generation, solver
    /// pitch changes, retirement and store work. Excludes the physics step.
    pub activation_time: std::time::Duration,
}

impl Reads {
    pub(super) fn start(writer: Arc<Writer>) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<Request>(64);
        let task = thread::Builder::new()
            .name("ground reads".into())
            .spawn(move || {
                for (key, answer) in rx {
                    if Arc::strong_count(&answer) == 1 {
                        continue;
                    }
                    #[cfg(test)]
                    let _gate = writer.disk.lock().expect("disk gate");
                    let result = writer.load(key);
                    let _ = answer.set(result);
                }
            })?;
        Ok(Self {
            tx: Some(tx),
            task: Some(task),
            active: KeyMap::default(),
            preview: KeyMap::default(),
        })
    }
}

impl Drop for Reads {
    fn drop(&mut self) {
        self.active.clear();
        self.preview.clear();
        self.tx.take();
        if let Some(task) = self.task.take()
            && task.join().is_err()
        {
            eprintln!("Ground reader failed");
        }
    }
}

impl Writer {
    fn load(&self, key: Key) -> io::Result<Tile> {
        let data = self.db.read_head_cube(address(key))?;
        bands::decode(&self.site, key, data)
    }
}

impl Store {
    pub(in crate::atlas) fn joined_weather(&mut self, key: Key) {
        if let Some(read) = self.reads.active.get_mut(&key) {
            read.weather_joined = true;
        }
    }

    /// Sweep the active window forward by half a second of travel at
    /// this speed. Reserve half the reader queue for unpredicted turns.
    pub(in crate::atlas) fn ahead(
        &mut self,
        was: Key,
        now: Key,
        live: &KeyMap<usize>,
        radius: [i128; 2],
    ) {
        const LOOK: i128 = 30;
        const RESERVE: usize = 32;
        let start = std::time::Instant::now();
        let along = |i: usize| {
            now[i]
                .saturating_sub(was[i])
                .saturating_mul(LOOK)
                .clamp(-72, 72)
        };
        let end = add(now, along(0), along(1));
        let low = std::array::from_fn(|i| now[i].min(end[i]) - radius[i]);
        let high = std::array::from_fn(|i| now[i].max(end[i]) + radius[i]);
        let window = &mut self.reads.preview;
        window.retain(|k, _| {
            (0..2).all(|i| (low[i]..=high[i]).contains(&k[i])) && !live.contains_key(k)
        });
        let mut wanted: Vec<_> = self
            .far
            .within(low, high)
            .filter(|k| {
                !live.contains_key(k) && !window.contains_key(k) && !self.staged.contains_key(k)
            })
            .collect();
        wanted.sort_unstable_by_key(|&k| (distance(k, now), k));
        let tx = self.reads.tx.as_ref().expect("reader running");
        for key in wanted {
            if window.len() == RESERVE {
                break;
            }
            {
                let state = self.writer.state.lock().expect("store lock");
                if state.pending.contains_key(&key) || state.recent.iter().any(|(k, _)| *k == key) {
                    continue;
                }
            }
            let mut request = Read::default();
            request.offer(key, tx);
            if !request.sent {
                break;
            }
            window.insert(key, request);
            self.stats.requests += 1;
        }
        self.stats.load_time += start.elapsed();
    }

    pub(super) fn wake(&mut self, key: Key) -> Option<Tile> {
        match self.wake_plan(key) {
            Wake::None => None,
            Wake::Ready(tile) => Some(tile),
            Wake::Preview(page) => {
                let archive = self.overview(key, &page).preview(&self.writer.site, key);
                self.set_preview_initial(key, archive.clone());
                Some(Tile {
                    archive: Some(archive),
                    page,
                    reliefs: Default::default(),
                    fine: None,
                    prints: None,
                })
            }
        }
    }

    pub(super) fn wake_plan(&mut self, key: Key) -> Wake {
        let ahead = self.reads.preview.remove(&key);

        if let Some(tile) = self.held.remove(&key) {
            return Wake::Ready(tile);
        }
        if let Some(t) = self.staged.get(&key) {
            return Wake::Ready(t.clone());
        }
        let page = self.far.get(key);
        if page.is_none() && !self.scuffs.contains(&key) {
            return Wake::None;
        }
        {
            let state = self.writer.state.lock().expect("store lock");
            if let Some(t) = state.pending.get(&key) {
                return Wake::Ready(t.clone());
            }
            if let Some((_, t)) = state.recent.iter().find(|(k, _)| *k == key) {
                return Wake::Ready(t.clone());
            }
        }
        let request = if let Some(request) = ahead {
            if let Some(Ok(tile)) = request.reply.get() {
                self.stats.prefetched += 1;
                self.stats.completed += 1;
                return Wake::Ready(tile.clone());
            }
            request
        } else {
            let mut request = Read::default();
            request.offer(key, self.reads.tx.as_ref().expect("reader running"));
            self.stats.requests += 1;
            request
        };
        let Some(page) = page.cloned() else {
            // The generated terrain is already exact. Only the mark is in flight.
            self.reads.active.insert(key, request);
            return Wake::None;
        };
        // Ensure the overview is resolved before handing the page to parallel preview workers.
        let _ = self.overview(key, &page);
        self.reads.active.insert(key, request);
        Wake::Preview(page)
    }

    pub(super) fn set_preview_initial(&mut self, key: Key, initial: Arc<Archive>) {
        if let Some(request) = self.reads.active.get_mut(&key) {
            request.initial = Some(initial);
        }
    }

    pub(super) fn defer_attach(
        &mut self,
        key: Key,
        initial: Option<Arc<Archive>>,
        weather_joined: bool,
    ) {
        let mut request = Read {
            sent: false,
            weather_joined,
            replaced: CellMask::default(),
            initial,
            reply: Arc::default(),
        };
        request.offer(key, self.reads.tx.as_ref().expect("reader running"));
        self.reads.active.insert(key, request);
        self.stats.requests += 1;
    }
}

pub(super) enum Wake {
    None,
    Ready(Tile),
    Preview(far::Page),
}

impl Atlas {
    pub(crate) fn note_replacement(&mut self, cell: Key) {
        if let Some(store) = &mut self.store
            && let Some(request) = store.reads.active.get_mut(&tile(cell))
        {
            request.replaced.mark(local(cell));
        }
    }

    /// A tick only installs complete replies. An explicit durability
    /// barrier can also fetch the last outstanding rows directly.
    pub(super) fn arrive(&mut self, flush: bool) -> io::Result<()> {
        let Some(store) = &mut self.store else {
            return Ok(());
        };
        if store.reads.active.is_empty() {
            return Ok(());
        }
        let start = std::time::Instant::now();
        let tx = store.reads.tx.as_ref().expect("reader running");
        if !flush {
            for (&key, request) in &mut store.reads.active {
                request.offer(key, tx);
            }
        }
        let mut ready: Vec<_> = store
            .reads
            .active
            .iter()
            .filter_map(|(&key, r)| (flush || r.reply.get().is_some()).then_some(key))
            .collect();
        if ready.is_empty() {
            store.stats.load_time += start.elapsed();
            return Ok(());
        }
        ready.sort_unstable();
        // Activation also happens between ticks when observers move.
        let physical = |key: &Key| store.reads.active[key].initial.is_some();
        self.serial += u64::from(ready.iter().any(physical));
        let refined = if self.leaves.is_empty() || ready.iter().all(physical) {
            self.before_detail(&ready)
        } else {
            let ground: Vec<_> = ready.iter().copied().filter(physical).collect();
            self.before_detail(&ground)
        };
        let store = self.store.as_mut().expect("attached");
        for key in ready {
            let reply = &store.reads.active[&key].reply;
            let tile = match reply.get() {
                Some(Ok(t)) => t.clone(),
                Some(Err(e)) => {
                    let error = io::Error::new(e.kind(), e.to_string());
                    store.reads.active.remove(&key);
                    store.writer.state.lock().expect("store lock").fail(error);
                    continue;
                }
                None => {
                    store
                        .waits
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    store.writer.load(key)?
                }
            };
            let Some(&slot) = self.ids.get(&key) else {
                return Err(invalid("loading tile retired before arrival"));
            };
            let t = &mut self.patches[slot];
            let request = &store.reads.active[&key];
            let Some(archive) = &tile.archive else {
                let replaced = request.replaced;
                store.reads.active.remove(&key);
                self.imprints.load(key, tile.prints, replaced);
                store.stats.completed += 1;
                continue;
            };
            let coarse = request
                .initial
                .as_ref()
                .ok_or_else(|| invalid("missing ground preview"))?;
            let level = t.level;
            t.adapt(0);
            bands::refine(t, coarse, archive, request.replaced)?;
            t.wet = t.data.iter().any(|c| c.env.water.depth > 0.);
            t.seeping = t.data.iter().any(|c| c.env.pore_water > 0.);
            t.adapt(level);
            t.touch(self.serial);
            self.reliefs
                .extend(tile.reliefs.resolve().iter().map(|(&k, v)| (k, v.clone())));
            let replaced = request.replaced;
            store.reads.active.remove(&key);
            self.imprints.load(key, tile.prints, replaced);
            store.stats.completed += 1;
            self.geometry += 1;
            self.replan = true;
        }
        for (key, previous) in refined {
            self.restore_detail(key, previous);
        }
        let store = self.store.as_mut().expect("attached");
        store.stats.load_time += start.elapsed();
        store.writer.state.lock().expect("store lock").check()
    }
}

impl crate::Domain {
    pub fn loading(&self) -> Loading {
        let Some(s) = &self.bed.map.store else {
            return Loading::default();
        };
        let state = s.writer.state.lock().expect("store lock");
        Loading {
            waits: s.waits.load(std::sync::atomic::Ordering::Relaxed),
            pending_reads: s.reads.active.len(),
            pending_writes: state.pending.len() + s.staged.len(),
            ..s.stats
        }
    }
}

#[test]
fn dropped_request_releases_the_waiter() {
    let (tx, rx) = mpsc::sync_channel(1);
    let mut read = Read::default();
    read.offer([1, 2], &tx);
    let taken = rx.recv().unwrap();
    read.offer([1, 2], &tx);
    assert!(read.reply.get().is_none());
    drop(taken);
    read.offer([1, 2], &tx);
    assert!(read.reply.get().is_some_and(Result::is_err));
}
