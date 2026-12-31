//! The writer and reader can each be inside a disk call. Neither owns the
//! simulation's patches, nor holds the pending table during I/O.
use super::*;
use std::{
    collections::VecDeque,
    sync::{Condvar, OnceLock},
};

/// Simulated seconds a waking tile stays on its step-8 preview before
/// installing exact detail. Measured in elapsed simulation time (never a
/// tick count) so 30/60/144 Hz runs reveal at the same moment, well before
/// a 60–100 km/h vehicle crosses from the outer ring (20.25 m) into the
/// fine ring (6.75 m, 0.49–0.81 s), while giving disk reads and prefetches
/// a 250 ms window to finish before `due`.
///
/// Replies within this interval give identical physics in any delivery order.
/// A missing reply increments [`Loading::late_reads`] once and the solver
/// continues on the preview without waiting, so the trajectory can differ.
pub const REVEAL_S: f64 = 0.25;

/// Deterministic stagger between coarser deferred rings at `open_store` (s),
/// so opening a large saved world spreads outer-ring installs across waves
/// instead of refining every deferred tile on a single tick.
pub(super) const RING_STAGGER_S: f64 = REVEAL_S * 0.25;

/// Small tolerance on elapsed simulated time comparisons so exact step
/// multiples (e.g. 15 / 60 s or 36 / 144 s) do not slip one tick from
/// floating-point rounding.
const DUE_EPS_S: f64 = 1e-9;

/// Half-width in tiles of the immediate placement ring loaded synchronously
/// outside the simulation step (matching `Resolution::default().fine`).
const PLACE_RING: i128 = 3;

type Reply = Arc<OnceLock<io::Result<Tile>>>;
type Request = (Key, Reply);
#[cfg(test)]
pub(super) type Deliver = Arc<dyn Fn(Key, io::Result<Tile>, Reply) + Send + Sync>;

struct QueueState {
    active: VecDeque<Request>,
    /// Length at which requests that nobody waits for any more are thrown out.
    sweep_at: usize,
    preview: VecDeque<Request>,
    closed: bool,
}

/// Shortest queue of active reads that is searched for cancelled ones.
const SWEEP: usize = 256;

impl QueueState {
    /// Whoever drives to and fro past a slow disk cancels reads that have not begun.
    /// They go here, so that the queue holds at most twice what is still wanted.
    fn add_active(&mut self, req: Request) {
        if self.active.len() >= self.sweep_at {
            self.active
                .retain(|(_, reply)| Arc::strong_count(reply) > 1);
            self.sweep_at = SWEEP.max(2 * self.active.len());
        }
        self.active.push_back(req);
    }
}

/// Priority queue for background disk reads: active reads that somebody waits for
/// are never refused, and served before bounded `ahead()` prefetches.
struct ReaderQueue {
    state: Mutex<QueueState>,
    wake: Condvar,
}

impl ReaderQueue {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(QueueState {
                active: VecDeque::new(),
                sweep_at: SWEEP,
                preview: VecDeque::new(),
                closed: false,
            }),
            wake: Condvar::new(),
        })
    }

    fn push_active(&self, req: Request) -> bool {
        let mut s = self.state.lock().expect("reader queue");
        if s.closed {
            return false;
        }
        s.add_active(req);
        self.wake.notify_one();
        true
    }

    fn promote_active(&self, req: Request) -> bool {
        let mut s = self.state.lock().expect("reader queue");
        if s.closed {
            return false;
        }
        s.preview.retain(|(_, reply)| !Arc::ptr_eq(reply, &req.1));
        s.add_active(req);
        self.wake.notify_one();
        true
    }

    fn push_preview(&self, req: Request, limit: usize) -> bool {
        let mut s = self.state.lock().expect("reader queue");
        if s.closed || s.preview.len() >= limit {
            return false;
        }
        s.preview.push_back(req);
        self.wake.notify_one();
        true
    }

    fn pop(&self) -> Option<Request> {
        let mut s = self.state.lock().expect("reader queue");
        loop {
            if s.closed {
                return None;
            }
            if let Some(req) = s.active.pop_front().or_else(|| s.preview.pop_front()) {
                return Some(req);
            }
            s = self.wake.wait(s).expect("reader queue");
        }
    }

    fn close(&self) {
        let mut s = self.state.lock().expect("reader queue");
        s.closed = true;
        s.active.clear();
        s.preview.clear();
        self.wake.notify_all();
    }
}

#[derive(Default)]
pub(in crate::atlas) struct Read {
    sent: bool,
    weather_joined: bool,
    away: bool,
    late: bool,
    error_reported: bool,
    pub(super) blocked_save: bool,
    due: f64,
    replaced: CellMask,
    initial: Option<Arc<Archive>>,
    reply: Reply,
}
impl Read {
    fn pending(due: f64) -> Self {
        Self {
            due,
            ..Self::default()
        }
    }

    fn ready(tile: Tile, due: f64) -> Self {
        Self {
            sent: true,
            due,
            reply: Arc::new(OnceLock::from(Ok(tile))),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn reply_pending(&self) -> bool {
        self.sent && self.reply.get().is_none()
    }

    pub(in crate::atlas) fn is_physical(&self) -> bool {
        self.initial.is_some()
    }

    pub(in crate::atlas) fn dirty(&self, t: &Patch) -> bool {
        t.edits > u64::from(self.weather_joined)
            || t.covered.any()
            || t.hosts
            || self.replaced.any()
    }

    pub(super) fn report_error(&self, writer: &Writer) -> bool {
        let Some(Err(error)) = self.reply.get() else {
            return false;
        };
        writer.state.lock().expect("store lock").fail(error);
        true
    }

    // Keep the initial columns, replacement mask and weather history.
    // A return or an explicit placement can retry just the failed request.
    fn reset_failed(&mut self, now: f64, writer: &Writer) -> bool {
        if !self.report_error(writer) {
            return false;
        }
        self.away = false;
        self.sent = false;
        self.late = false;
        self.error_reported = false;
        self.due = now + REVEAL_S;
        self.reply = Arc::default();
        true
    }

    fn offer_active(&mut self, key: Key, queue: &ReaderQueue) {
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
        if queue.push_active((key, self.reply.clone())) {
            self.sent = true;
        } else {
            let _ = self
                .reply
                .set(Err(io::Error::other("ground reader exited")));
        }
    }

    fn offer_preview(&mut self, key: Key, queue: &ReaderQueue, limit: usize) {
        if self.sent {
            return;
        }
        if queue.push_preview((key, self.reply.clone()), limit) {
            self.sent = true;
        }
    }
}

pub(super) struct Reads {
    pub(super) active: KeyMap<Read>,
    pub(super) preview: KeyMap<Read>,
    queue: Arc<ReaderQueue>,
    task: Option<thread::JoinHandle<()>>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Loading {
    /// Tile requests sent to the reader since open.
    pub requests: u64,
    pub completed: u64,
    /// Exact sheets that were ready before entering the active rings.
    pub prefetched: u64,
    /// Active reads whose reply was still absent when simulated time reached `due`.
    pub late_reads: u64,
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
        struct CloseOnExit(Arc<ReaderQueue>);
        impl Drop for CloseOnExit {
            fn drop(&mut self) {
                self.0.close();
            }
        }
        let queue = ReaderQueue::new();
        let rx = queue.clone();
        let task = thread::Builder::new()
            .name("ground reads".into())
            .spawn(move || {
                let _guard = CloseOnExit(rx.clone());
                while let Some((key, answer)) = rx.pop() {
                    if Arc::strong_count(&answer) == 1 || answer.get().is_some() {
                        continue;
                    }
                    #[cfg(test)]
                    let _gate = writer.disk.lock().expect("disk gate");
                    let result = writer.load(key);
                    #[cfg(test)]
                    if let Some(hook) = writer.deliver.lock().expect("deliver hook").clone() {
                        hook(key, result, answer);
                        continue;
                    }
                    let _ = answer.set(result);
                }
            })?;
        Ok(Self {
            queue,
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
        self.queue.close();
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
        let queue = &self.reads.queue;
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
            request.offer_preview(key, queue, RESERVE);
            if !request.sent {
                break;
            }
            window.insert(key, request);
            self.stats.requests += 1;
        }
        self.stats.load_time += start.elapsed();
    }

    pub(super) fn wake(&mut self, key: Key, now: f64) -> Option<Tile> {
        match self.wake_plan(key, now) {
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

    pub(super) fn wake_plan(&mut self, key: Key, now: f64) -> Wake {
        let ahead = self.reads.preview.remove(&key);

        // Retained thermal snow rows are held by deterministic climate state,
        // never by disk or writer timing.
        if let Some(tile) = self.held.remove(&key) {
            return Wake::Ready(tile);
        }
        // Keep an already-in-flight detached print-only scuff read intact
        // instead of queuing a duplicate request or resetting its `due`.
        if self.reads.active.contains_key(&key) {
            return Wake::None;
        }
        let page = self.far.get(key).cloned();
        if page.is_none() && !self.scuffs.contains(&key) {
            return Wake::None;
        }
        let cached = self.staged.get(&key).cloned().or_else(|| {
            let state = self.writer.state.lock().expect("store lock");
            state.pending.get(&key).cloned().or_else(|| {
                state
                    .recent
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, t)| t.clone())
            })
        });
        let due = now + REVEAL_S;
        // Reuse any in-memory copy (`staged`, `pending`, `recent`, or finished
        // prefetch) without issuing a disk read, while keeping the same preview
        // and elapsed-time reveal schedule as a cold disk read.
        let request = if let Some(tile) = cached {
            Read::ready(tile, due)
        } else if let Some(mut request) = ahead {
            request.due = due;
            if request.reply.get().is_some() {
                self.stats.prefetched += 1;
            } else {
                // Promote in-flight prefetch ahead of remaining preview work,
                // removing any stale duplicate from `preview`.
                let _ = self
                    .reads
                    .queue
                    .promote_active((key, request.reply.clone()));
            }
            request
        } else {
            let mut request = Read::pending(due);
            request.offer_active(key, &self.reads.queue);
            self.stats.requests += 1;
            request
        };
        request.report_error(&self.writer);
        let Some(page) = page else {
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
        due: f64,
    ) {
        let mut request = Read {
            weather_joined,
            initial,
            ..Read::pending(due)
        };
        request.offer_active(key, &self.reads.queue);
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
    pub(in crate::atlas) fn retry_returns(&mut self) {
        let Some(store) = &mut self.store else { return };
        for (&k, read) in &mut store.reads.active {
            // Physics can still need a tile after the player has left.
            if self.ids.get(&k).is_none_or(|&i| !self.patches[i].near) {
                read.away = true;
            } else if std::mem::take(&mut read.away) && read.reset_failed(self.now, &store.writer) {
                read.offer_active(k, &store.reads.queue);
                store.stats.requests += 1;
            }
        }
    }

    pub(crate) fn note_replacement(&mut self, cell: Key, first: Key) {
        let Some(store) = &mut self.store else { return };
        store.link_transfer(tile(first), tile(cell));
        if let Some(request) = store.reads.active.get_mut(&tile(cell)) {
            request.replaced.mark(local(cell));
            self.imprints.replace_preview_cell(cell);
        }
    }

    /// A simulation tick only installs complete replies whose elapsed `due`
    /// time has arrived, never waiting on I/O. An explicit durability barrier
    /// (`flush = true`) installs all outstanding rows directly.
    pub(super) fn arrive(&mut self, flush: bool) -> io::Result<()> {
        let Some(store) = &mut self.store else {
            return Ok(());
        };
        if store.reads.active.is_empty() {
            return Ok(());
        }
        let start = std::time::Instant::now();
        let now = self.now;
        if !flush {
            for (&key, request) in &mut store.reads.active {
                if request.error_reported {
                    continue;
                }
                request.offer_active(key, &store.reads.queue);
                // Only successful detail waits for the reveal time.
                if request.report_error(&store.writer) {
                    request.error_reported = true;
                    continue;
                }
                if now + DUE_EPS_S >= request.due && request.reply.get().is_none() && !request.late
                {
                    request.late = true;
                    store.stats.late_reads += 1;
                }
            }
        }
        let ready: Vec<_> = store
            .reads
            .active
            .iter()
            .filter_map(|(&key, r)| {
                (flush || (now + DUE_EPS_S >= r.due && r.reply.get().is_some_and(Result::is_ok)))
                    .then_some(key)
            })
            .collect();
        if ready.is_empty() {
            store.stats.load_time += start.elapsed();
            return Ok(());
        }
        self.arrive_keys(ready, start)
    }

    /// Vehicles, boats and people get their places after a world has opened, some of them in
    /// its first tick, and with them come more tiles. No time has passed yet, so those in which
    /// something stood in the water are read in full here too, see `attach_store`.
    pub(in crate::atlas) fn finish_opening(&mut self) {
        let Some(store) = (self.store.as_ref()).filter(|s| self.now <= s.opened) else {
            return;
        };
        let stands = |key: &Key| {
            let page = store.far.get(*key).and_then(|page| page.get());
            page.is_some_and(|far| far.stands)
        };
        let reads = store.reads.active.iter();
        let mut ready: Vec<_> = reads
            .filter(|(key, read)| read.is_physical() && stands(key))
            .map(|(key, _)| *key)
            .collect();
        if ready.is_empty() {
            return;
        }
        ready.sort_unstable();
        if let Err(error) = self.arrive_keys(ready, Instant::now()) {
            let store = self.store.as_ref().expect("attached");
            store.writer.state.lock().expect("store lock").fail(error);
        }
    }

    /// Whether the exact ground of a tile is still being read, and a preview stands in for it.
    pub(crate) fn previews(&self, key: Key) -> bool {
        let read = self.store.as_ref().and_then(|s| s.reads.active.get(&key));
        read.is_some_and(Read::is_physical)
    }

    /// Synchronously install exact saved ground for the immediate placement
    /// ring around `at`. Called only outside the simulation step (e.g. Rescue,
    /// vehicle/person placement) so nothing spawns on a coarse preview.
    pub(crate) fn load_exact_at(&mut self, at: Location) -> io::Result<()> {
        if self.store.is_none() {
            return Ok(());
        }
        let centre = tile(at.cell);
        for z in -PLACE_RING..=PLACE_RING {
            for x in -PLACE_RING..=PLACE_RING {
                let key = add(centre, x, z);
                let needs_wake = !self.ids.contains_key(&key)
                    && self
                        .store
                        .as_ref()
                        .is_some_and(|s| s.far.get(key).is_some() || s.scuffs.contains(&key));
                if needs_wake {
                    self.ensure(key, 0);
                }
            }
        }
        let store = self.store.as_mut().expect("attached");
        let mut ready = Vec::new();
        for (&key, read) in &mut store.reads.active {
            if distance(key, centre) <= PLACE_RING {
                read.reset_failed(self.now, &store.writer);
                ready.push(key);
            }
        }
        if ready.is_empty() {
            return Ok(());
        }
        self.arrive_keys(ready, std::time::Instant::now())
    }

    pub(super) fn arrive_keys(
        &mut self,
        mut ready: Vec<Key>,
        start: std::time::Instant,
    ) -> io::Result<()> {
        ready.sort_unstable();
        let store = self.store.as_ref().expect("attached");
        // Only an explicit barrier or the hard memory limit can get here
        // without a reply. Never let a failed preview retire as an exact sheet.
        ready.retain(|key| {
            let read = &store.reads.active[key];
            let _ = read.reply.get_or_init(|| {
                store.waits.fetch_add(1, Ordering::Relaxed);
                let began = Instant::now();
                let result = store.writer.load(*key);
                store.record_wait(began);
                result
            });
            !read.report_error(&store.writer)
        });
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
            let request = &store.reads.active[&key];
            store.deferred_live |= request.blocked_save;
            let tile = request
                .reply
                .get()
                .expect("ready")
                .as_ref()
                .expect("successful read");
            let prints = tile.prints.clone();
            let Some(archive) = &tile.archive else {
                let replaced = request.replaced;
                store.reads.active.remove(&key);
                self.imprints.load(key, prints, replaced);
                store.stats.completed += 1;
                continue;
            };
            let Some(&slot) = self.ids.get(&key) else {
                return Err(invalid("loading tile retired before arrival"));
            };
            let t = &mut self.patches[slot];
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
            self.imprints.load(key, prints, replaced);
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
    let queue = ReaderQueue::new();
    let mut read = Read::pending(0.);
    read.offer_active([1, 2], &queue);
    let taken = queue.pop().unwrap();
    read.offer_active([1, 2], &queue);
    assert!(read.reply.get().is_none());
    drop(taken);
    read.offer_active([1, 2], &queue);
    assert!(read.reply.get().is_some_and(Result::is_err));
}

#[test]
fn promote_active_deduplicates_preview_and_close_releases_waiters() {
    let queue = ReaderQueue::new();
    let mut read = Read::default();
    read.offer_preview([3, 4], &queue, 1);
    assert!(read.sent);
    // Preview queue is full at limit 1; promoting removes it from preview and moves to active.
    assert!(queue.promote_active(([3, 4], read.reply.clone())));
    {
        let s = queue.state.lock().unwrap();
        assert!(s.preview.is_empty());
        assert_eq!(s.active.len(), 1);
    }
    assert_eq!(Arc::strong_count(&read.reply), 2);
    // Closing drains queued requests so callers see `strong_count == 1` and get an error.
    queue.close();
    assert!(queue.pop().is_none());
    assert_eq!(Arc::strong_count(&read.reply), 1);
    read.offer_active([3, 4], &queue);
    assert!(read.reply.get().is_some_and(Result::is_err));
}

#[test]
fn cancelled_reads_do_not_pile_up_behind_a_stopped_reader() {
    let queue = ReaderQueue::new();
    let mut wanted = Vec::new();
    for i in 0..20 * SWEEP {
        let mut read = Read::pending(0.);
        read.offer_active([i as i128, 0], &queue);
        if i % 40 == 0 {
            wanted.push(read);
        }
    }
    let queued = queue.state.lock().unwrap().active.len();
    assert!(
        queued <= SWEEP.max(2 * wanted.len()),
        "{queued} requests wait for {} readers",
        wanted.len()
    );
    // None of those that somebody waits for is lost, and they keep their order.
    let mut left = std::iter::from_fn(|| {
        let mut s = queue.state.lock().unwrap();
        s.active.pop_front()
    })
    .filter(|(_, reply)| Arc::strong_count(reply) > 1)
    .map(|(key, _)| key[0]);
    assert!((0..wanted.len()).all(|n| left.next() == Some(40 * n as i128)));
    assert!(left.next().is_none());
}

#[cfg(test)]
mod tests;
