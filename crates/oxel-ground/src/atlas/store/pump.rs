//! The writer and reader can each be inside a disk call. Neither owns the
//! simulation's patches, nor holds the pending table during I/O.
use super::*;
use std::sync::Condvar;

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

/// Time between coarser rings when a world opens (s), so that they are not
/// all refined in a single tick.
pub(super) const RING_STAGGER_S: f64 = REVEAL_S * 0.25;

/// Tolerance on elapsed simulated time, so that exact multiples of a step
/// do not slip one tick from rounding.
pub(super) const DUE_EPS_S: f64 = 1e-9;

/// Half-width in tiles of the immediate placement ring loaded synchronously
/// outside the simulation step (matching `Resolution::default().fine`).
const PLACE_RING: i128 = 3;

pub(super) type Reply = Arc<OnceLock<io::Result<Tile>>>;
type Request = (Key, Reply);
#[cfg(test)]
pub(super) type Deliver = Arc<dyn Fn(Key, io::Result<Tile>, Reply) + Send + Sync>;

/// Shortest queue of active reads that is searched for cancelled ones.
pub(super) const SWEEP: usize = 256;
/// Most reads that only look ahead.
const PREFETCH: usize = 32;

#[derive(Default)]
pub(super) struct Waiting {
    pub(super) active: VecDeque<Request>,
    pub(super) ahead: VecDeque<Request>,
    /// Length at which requests that nobody waits for any more are thrown out.
    sweep_at: usize,
    closed: bool,
}

/// Background disk reads. Those that somebody waits for are never refused,
/// and served before the bounded ones that look ahead.
#[derive(Default)]
pub(super) struct Queue {
    pub(super) state: Mutex<Waiting>,
    wake: Condvar,
}

impl Queue {
    fn state(&self) -> MutexGuard<'_, Waiting> {
        self.state.lock().expect("reader queue")
    }

    /// An active request takes the place of the same one that looked ahead.
    pub(super) fn push(&self, req: Request, ahead: bool) -> bool {
        let mut s = self.state();
        if s.closed || ahead && s.ahead.len() == PREFETCH {
            return false;
        }
        if ahead {
            s.ahead.push_back(req);
        } else {
            s.ahead.retain(|(_, reply)| !Arc::ptr_eq(reply, &req.1));
            // Whoever drives to and fro past a slow disk cancels reads that have not
            // begun. So the queue holds at most twice what is still wanted.
            if s.active.len() >= s.sweep_at.max(SWEEP) {
                s.active.retain(|(_, reply)| Arc::strong_count(reply) > 1);
                s.sweep_at = 2 * s.active.len();
            }
            s.active.push_back(req);
        }
        self.wake.notify_one();
        true
    }

    pub(super) fn pop(&self) -> Option<Request> {
        let empty = |s: &mut Waiting| !s.closed && s.active.is_empty() && s.ahead.is_empty();
        let mut s = self.wake.wait_while(self.state(), empty).expect("reader");
        s.active.pop_front().or_else(|| s.ahead.pop_front())
    }

    pub(super) fn close(&self) {
        *self.state() = Waiting {
            closed: true,
            ..Default::default()
        };
        self.wake.notify_all();
    }
}

#[derive(Default)]
pub(in crate::atlas) struct Read {
    pub(super) sent: bool,
    pub(super) weather_joined: bool,
    away: bool,
    late: bool,
    error_reported: bool,
    pub(super) blocked_save: bool,
    pub(super) due: f64,
    replaced: CellMask,
    initial: Option<Arc<Archive>>,
    pub(super) reply: Reply,
}

impl Read {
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
        let error = self.reply.get().and_then(|reply| reply.as_ref().err());
        error.map(|error| writer.state().fail(error)).is_some()
    }

    // Keep the initial columns, replacement mask and weather history.
    // A return or an explicit placement can retry just the failed request.
    fn reset_failed(&mut self, now: f64, writer: &Writer) -> bool {
        let failed = self.report_error(writer);
        if failed {
            *self = Self {
                due: now + REVEAL_S,
                weather_joined: self.weather_joined,
                blocked_save: self.blocked_save,
                replaced: self.replaced,
                initial: self.initial.take(),
                ..Default::default()
            };
        }
        failed
    }

    /// Put it into the queue, or see whether an answer can still come.
    pub(super) fn offer(&mut self, key: Key, queue: &Queue) {
        // The queue or worker owns the only other reference until
        // publication. If it unwound, no result can still be coming.
        let lost = if self.sent {
            self.reply.get().is_none() && Arc::strong_count(&self.reply) == 1
        } else {
            self.sent = queue.push((key, self.reply.clone()), false);
            !self.sent
        };
        if lost {
            let error = io::Error::other("ground reader exited");
            let _ = self.reply.set(Err(error));
        }
    }
}

pub(super) struct Reads {
    pub(super) active: KeyMap<Read>,
    pub(super) preview: KeyMap<Read>,
    pub(super) queue: Arc<Queue>,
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
    pub load_time: Duration,
    /// Elapsed time for preparing retiring sheets and handing stocks to the writer.
    pub save_time: Duration,
    /// Full atlas activation including common planning, generation, solver
    /// pitch changes, retirement and store work. Excludes the physics step.
    pub activation_time: Duration,
}

impl Reads {
    pub(super) fn start(writer: Arc<Writer>) -> io::Result<Self> {
        struct CloseOnExit(Arc<Queue>);
        impl Drop for CloseOnExit {
            fn drop(&mut self) {
                self.0.close();
            }
        }
        let queue = Arc::new(Queue::default());
        let rx = CloseOnExit(queue.clone());
        let read = move || {
            let CloseOnExit(queue) = &rx;
            while let Some((key, answer)) = queue.pop() {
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
        };
        let name = "ground reads".into();
        Ok(Self {
            queue,
            task: Some(thread::Builder::new().name(name).spawn(read)?),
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
        if self.task.take().is_some_and(|task| task.join().is_err()) {
            eprintln!("Ground reader failed");
        }
    }
}

impl Store {
    pub(in crate::atlas) fn joined_weather(&mut self, key: Key) {
        if let Some(read) = self.reads.active.get_mut(&key) {
            read.weather_joined = true;
        }
    }

    /// Sweep the active window forward by half a second of travel at this speed.
    pub(in crate::atlas) fn ahead(
        &mut self,
        was: Key,
        now: Key,
        live: &KeyMap<usize>,
        radius: [i128; 2],
    ) {
        const LOOK: i128 = 30;
        const FARTHEST: i128 = 72;
        let start = Instant::now();
        let end: Key = std::array::from_fn(|i| {
            let along = now[i].saturating_sub(was[i]).saturating_mul(LOOK);
            now[i] + along.clamp(-FARTHEST, FARTHEST)
        });
        let low = std::array::from_fn(|i| now[i].min(end[i]) - radius[i]);
        let high = std::array::from_fn(|i| now[i].max(end[i]) + radius[i]);
        let window = &mut self.reads.preview;
        window.retain(|k, _| {
            (0..2).all(|i| (low[i]..=high[i]).contains(&k[i])) && !live.contains_key(k)
        });
        let known = |k: &Key| {
            live.contains_key(k) || window.contains_key(k) || self.staged.tiles.contains_key(k)
        };
        let keys = self.far.within(low, high).map(|(k, _)| k);
        let mut wanted: Vec<_> = keys.filter(|k| !known(k)).collect();
        wanted.sort_unstable_by_key(|&k| (distance(k, now), k));
        for key in wanted {
            if window.len() == PREFETCH {
                break;
            }
            if self.writer.state().find(key).is_some() {
                continue;
            }
            let mut request = Read::default();
            request.sent = self.reads.queue.push((key, request.reply.clone()), true);
            if !request.sent {
                break;
            }
            window.insert(key, request);
            self.stats.requests += 1;
        }
        self.stats.load_time += start.elapsed();
    }

    /// Ask for a tile that stands on `initial` until then.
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
            due,
            ..Default::default()
        };
        request.offer(key, &self.reads.queue);
        self.reads.active.insert(key, request);
        self.stats.requests += 1;
    }
}

impl Atlas {
    pub(in crate::atlas) fn wake_tile(&mut self, key: Key) -> Option<Arc<Archive>> {
        let (archive, page) = self.wake_tile_plan(key);
        let Some(page) = page else { return archive };
        let (preview, _) = preview_page(&page, &self.site, key);
        self.finish_preview_wake(key, preview.clone());
        Some(preview)
    }

    /// The ground of a tile, or the page for a preview of it while it is read.
    pub(in crate::atlas) fn wake_tile_plan(
        &mut self,
        key: Key,
    ) -> (Option<Arc<Archive>>, Option<PreviewPage>) {
        if let Some(a) = self.dormant.remove(&key) {
            return (Some(a), None);
        }
        let Some(store) = &mut self.store else {
            return (None, None);
        };
        let start = Instant::now();
        let ahead = store.reads.preview.remove(&key);
        // Retained thermal snow rows are held by deterministic climate state,
        // never by disk or writer timing.
        if let Some(tile) = store.held.remove(&key) {
            self.imprints.load(key, tile.prints, CellMask::default());
            self.reliefs.extend(tile.reliefs.resolve());
            return (tile.archive, None);
        }
        // Keep an already-in-flight detached print-only scuff read intact
        // instead of queuing a duplicate request or resetting its `due`.
        if !store.complete(key) || !store.knows(key) {
            return (None, None);
        }
        // Reuse any in-memory copy (`staged`, `pending`, `recent`, or finished
        // prefetch) without issuing a disk read, while keeping the same preview
        // and elapsed-time reveal schedule as a cold disk read.
        let mut request = if let Some(tile) = store.cached(key) {
            let request = Read {
                sent: true,
                ..Default::default()
            };
            let _ = request.reply.set(Ok(tile));
            request
        } else if let Some(request) = ahead {
            if request.reply.get().is_some() {
                store.stats.prefetched += 1;
            } else {
                store.reads.queue.push((key, request.reply.clone()), false);
            }
            request
        } else {
            let mut request = Read::default();
            request.offer(key, &store.reads.queue);
            store.stats.requests += 1;
            request
        };
        request.due = self.now + REVEAL_S;
        request.report_error(&store.writer);
        store.reads.active.insert(key, request);
        // Without a page the generated terrain is already exact. Only the mark is in flight.
        let page = store.far.get(key).cloned();
        if let Some(page) = &page {
            // Resolved before parallel workers make previews of it.
            store.overview(key, page);
        }
        store.stats.load_time += start.elapsed();
        (None, page)
    }

    pub(in crate::atlas) fn finish_preview_wake(&mut self, key: Key, initial: Arc<Archive>) {
        let store = self.store.as_mut();
        if let Some(request) = store.and_then(|s| s.reads.active.get_mut(&key)) {
            request.initial = Some(initial);
            self.imprints.preview(key);
        }
    }

    pub(in crate::atlas) fn retry_returns(&mut self) {
        let Some(store) = &mut self.store else { return };
        for (&k, read) in &mut store.reads.active {
            // Physics can still need a tile after the player has left.
            if self.ids.get(&k).is_none_or(|&i| !self.patches[i].near) {
                read.away = true;
            } else if std::mem::take(&mut read.away) && read.reset_failed(self.now, &store.writer) {
                read.offer(k, &store.reads.queue);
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
        let start = Instant::now();
        let mut ready = Vec::new();
        for (&key, r) in &mut store.reads.active {
            if flush {
                ready.push(key);
            } else if !r.error_reported {
                r.offer(key, &store.reads.queue);
                // Only successful detail waits for the reveal time.
                r.error_reported = r.report_error(&store.writer);
                if !r.error_reported && self.now + DUE_EPS_S >= r.due {
                    if r.reply.get().is_some() {
                        ready.push(key);
                    } else if !std::mem::replace(&mut r.late, true) {
                        store.stats.late_reads += 1;
                    }
                }
            }
        }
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
        let store = self.store.as_ref();
        let Some(store) = store.filter(|s| self.now <= s.opened) else {
            return;
        };
        let reads = store.reads.active.iter();
        let stand = reads.filter(|(key, read)| read.is_physical() && store.stands(**key));
        let ready: Vec<_> = stand.map(|(key, _)| *key).collect();
        if !ready.is_empty() {
            let result = self.arrive_keys(ready, Instant::now());
            self.note(result);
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
        let centre = tile(at.cell);
        let side = 2 * PLACE_RING + 1;
        for i in 0..side * side {
            let key = add(centre, i % side - PLACE_RING, i / side - PLACE_RING);
            let saved = self.store.as_ref().is_some_and(|s| s.knows(key));
            if saved && !self.ids.contains_key(&key) {
                self.ensure(key, 0);
            }
        }
        let Some(store) = &mut self.store else {
            return Ok(());
        };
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
        self.arrive_keys(ready, Instant::now())
    }

    pub(super) fn arrive_keys(&mut self, mut ready: Vec<Key>, start: Instant) -> io::Result<()> {
        ready.sort_unstable();
        let store = self.store.as_ref().expect("attached");
        // Only an explicit barrier or the hard memory limit can get here
        // without a reply. Never let a failed preview retire as an exact sheet.
        ready.retain(|key| {
            let read = &store.reads.active[key];
            let load = || store.waited(|| store.writer.load(*key));
            read.reply.get_or_init(load);
            !read.report_error(&store.writer)
        });
        // Activation also happens between ticks when observers move.
        let physical = |key: &Key| store.reads.active[key].is_physical();
        self.serial += u64::from(ready.iter().any(physical));
        let refined = self.before_detail(|key| ready.binary_search(&key).is_ok() && physical(&key));
        let store = self.store.as_mut().expect("attached");
        for key in ready {
            let request = &store.reads.active[&key];
            store.deferred_live |= request.blocked_save;
            let tile = request.reply.get().and_then(|reply| reply.as_ref().ok());
            let tile = tile.expect("successful read");
            let missing = tile.is_missing();
            let made = (missing && request.is_physical())
                .then(|| Archive::exact(&mut Patch::new(key, &self.site, 0)));
            if let Some(archive) = made.as_ref().or(tile.archive.as_ref()) {
                let slot = self.ids.get(&key);
                let slot = slot.ok_or_else(|| invalid("loading tile retired before arrival"))?;
                let t = &mut self.patches[*slot];
                let coarse = request.initial.as_ref();
                let coarse = coarse.ok_or_else(|| invalid("missing ground preview"))?;
                let level = t.level;
                t.adapt(0);
                bands::refine(t, coarse, archive, request.replaced)?;
                t.wet = t.data.iter().any(|c| c.env.water.depth > 0.);
                t.seeping = t.data.iter().any(|c| c.env.pore_water > 0.);
                t.adapt(level);
                t.touch(self.serial);
                self.reliefs.extend(tile.reliefs.resolve());
                self.geometry += 1;
                self.replan = true;
            }
            let (prints, replaced) = (tile.prints.clone(), request.replaced);
            store.reads.active.remove(&key);
            if missing {
                store.forget(key);
            }
            self.imprints.load(key, prints, replaced);
            store.stats.completed += 1;
        }
        for (key, previous) in refined {
            self.restore_detail(key, previous);
        }
        let store = self.attached();
        store.stats.load_time += start.elapsed();
        store.writer.state().check()
    }
}

impl crate::Domain {
    pub fn loading(&self) -> Loading {
        let Some(s) = &self.bed.map.store else {
            return Loading::default();
        };
        Loading {
            waits: s.waits.load(Relaxed),
            pending_reads: s.reads.active.len(),
            pending_writes: s.writer.state().pending.tiles.len() + s.staged.tiles.len(),
            ..s.stats
        }
    }
}
