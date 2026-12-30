//! The atlas owns hot patches. Each dirty tile has one pending copy until
//! the writer publishes its revision. A single wake can cover many changes.
use super::*;
use crate::checkpoint::invalid;
use oxel_chunks::{Address, Edit, WorldStore};
use std::{
    io,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
mod balance;
mod bands;
mod clouds;
mod far;
#[cfg(test)]
pub(crate) mod prints;
mod pump;
mod slot;
pub use bands::{GroundQuantity, SheetBands};
pub(crate) use far::{Active, quarter};
pub use pump::Loading;

#[derive(Clone)]
struct Tile {
    page: far::Page,
    // None for a print on untouched ground. It must not create a solver
    // edit, a stock balance or a coarse approximation of the generator.
    archive: Option<Arc<Archive>>,
    reliefs: Shapes,
    fine: Option<Arc<FineBox>>,
    prints: Option<crate::imprint::Saved>,
}

impl Tile {
    fn scuff(prints: Option<crate::imprint::Saved>) -> Self {
        Self {
            page: Default::default(),
            archive: None,
            reliefs: Default::default(),
            fine: None,
            prints,
        }
    }

    fn difference(&self) -> crate::Inventory {
        self.archive
            .as_ref()
            .map_or_else(Default::default, |a| a.difference())
    }
}

// The tick captures neighbours and shares fine columns. Reconstruction
// and quantisation run on the writer. An early wake can do its own work
// without waiting for an encoder that might be blocked on disk.
#[derive(Clone, Default)]
struct Shapes {
    stored: leaf::Reliefs,
    live: Arc<[(Key, leaf::Slope)]>,
}

impl Shapes {
    fn resolve(&self) -> leaf::Reliefs {
        let mut result = self.stored.clone();
        for (key, slope) in self.live.iter() {
            if let Some(shape) = slope.relief(*key) {
                result.insert(*key, Arc::new(shape));
            }
        }
        result
    }
}

/// In a permanently refined box the author supplies the fine cells themselves.
/// Their mean can differ from the value at the centre of the coarse cell.
#[derive(serde::Serialize, serde::Deserialize)]
struct FineBox {
    baseline: crate::Inventory,
    split: leaf::Split,
    leaves: BTreeMap<Key, (Shared<Vec<GroundCell>>, Rubble)>,
}

// The print clock counts time and rain while a tile is away. Keep one
// pair for the world so a shower need not dirty every sleeping tile.
const PRINT_CLOCK: Address = Address::flat(0, [0, 0, 1]);
const QUEUE: usize = 1;
const CACHE: usize = 8;
const PAGE_CACHE_BYTES: usize = 4 * 1024 * 1024;
const SLOT_INTERVAL: Duration = Duration::from_secs(1);
// Generated columns kept for comparison across successive edits.
const ORIGINAL_BYTES: usize = 96 << 20;

struct State {
    pending: KeyMap<Tile>,
    clock: Option<[f64; 2]>,
    air: Option<clouds::Snapshot>,
    ledger: balance::Transfer,
    recent: std::collections::VecDeque<(Key, Tile)>,
    error: Option<String>,
    busy: bool,
    next_due: Option<Instant>,
}

impl State {
    fn remember(&mut self, key: Key, tile: &Tile) {
        self.recent.retain(|(k, _)| *k != key);
        if self.recent.len() == CACHE {
            self.recent.pop_front();
        }
        self.recent.push_back((key, tile.clone()));
    }

    fn fail(&mut self, error: io::Error) {
        if self.error.is_none() {
            eprintln!("Ground store stopped writing: {error}");
            self.air = None;
            self.error = Some(error.to_string());
        }
    }
    fn check(&self) -> io::Result<()> {
        self.error
            .as_ref()
            .map_or(Ok(()), |e| Err(io::Error::other(e.clone())))
    }
}

enum Work {
    Attached,
    Dirty,
    Flush(mpsc::Sender<()>),
}

// Coalesce automatic saves of a local slot while the previous publication
// is still recent. An explicit flush or a closing channel cuts the wait short.
fn next_work(
    rx: &mpsc::Receiver<Work>,
    after: Option<Instant>,
    closing: &AtomicBool,
) -> Option<Work> {
    let mut job = rx.recv().ok()?;
    if let Some(due) = after {
        while matches!(job, Work::Dirty)
            && let Some(wait) = due.checked_duration_since(Instant::now())
            && let Ok(next) = rx.recv_timeout(wait)
        {
            job = next;
        }
    }
    // A slot that is leaving will send the final live sheets and a
    // flush. An earlier save may have used the whole interval already.
    // If the last read fails, disconnection still delivers pending edits.
    if closing.load(Ordering::Relaxed) {
        while matches!(job, Work::Dirty)
            && let Ok(next) = rx.recv()
        {
            job = next;
        }
    }
    Some(job)
}

struct Writer {
    #[cfg(test)]
    disk: Mutex<()>,
    db: WorldStore,
    cloud_band: oxel_chunks::Band,
    site: Site,
    state: Mutex<State>,
    closing: AtomicBool,
}

#[derive(Default)]
struct Writing {
    originals: KeyMap<Box<bands::Original>>,
    bytes: usize,
    space: slot::Space,
}

fn address([x, z]: Key) -> Address {
    Address::flat(0, [x, z, 0])
}

impl Writer {
    fn keys(&self, stop: &AtomicBool) -> io::Result<Vec<Key>> {
        let mut keys = Vec::new();
        let start = self
            .db
            .at(0)?
            .ok_or_else(|| invalid("missing first world commit"))?;
        self.db.walk(start.root, self.db.head()?.root, |a| {
            check_open(stop)?;
            if clouds::owns(a) || a == PRINT_CLOCK {
                return Ok(());
            }
            let [x, z, _] = a.ijh();
            if a != address([x, z]) {
                return Err(invalid("foreign ground tile"));
            }
            keys.push([x, z]);
            Ok(())
        })?;
        keys.sort_unstable();
        keys.dedup();
        Ok(keys)
    }

    fn commit(
        &self,
        dirty: &[(Key, Tile)],
        ledger: balance::Transfer,
        clock: Option<[f64; 2]>,
        air: Option<(&mut clouds::Cursor, clouds::Snapshot)>,
        writing: &mut Writing,
    ) -> io::Result<()> {
        let originals = &mut writing.originals;
        let parent = self.db.head()?;
        let sources = ledger.supplies();
        let mut saved = Vec::with_capacity(dirty.len());
        let mut pruned = false;
        for (key, tile) in dirty {
            if tile.archive.is_none() {
                saved.push((address(*key), bands::scuff(tile)?));
                continue;
            }
            if let Some(base) = originals.get(key) {
                saved.push((address(*key), bands::encode(base, tile)?));
                continue;
            }
            let base = bands::Original::new(&self.site.tile(*key));
            saved.push((address(*key), bands::encode(&base, tile)?));
            // Compare actual compressed sizes. A long active batch can
            // still leave plenty of room for the sleeping part of a trail.
            if !pruned && writing.bytes + base.bytes() > ORIGINAL_BYTES {
                pruned = true;
                originals.retain(|k, cold| {
                    if dirty.binary_search_by_key(k, |(key, _)| *key).is_ok() {
                        true
                    } else {
                        writing.bytes -= cold.bytes();
                        false
                    }
                });
            }
            if writing.bytes + base.bytes() <= ORIGINAL_BYTES {
                writing.bytes += base.bytes();
                originals.insert(*key, Box::new(base));
            }
        }
        let mut edits = Vec::new();
        for (a, new) in &saved {
            let old = self.db.read_cube(parent.root, *a)?;
            for (&band, bytes) in new {
                if old.get(&band) != Some(bytes) {
                    edits.push(Edit {
                        address: *a,
                        band,
                        values: Some(bytes),
                    });
                }
            }
            for &band in old.keys() {
                if !new.contains_key(&band) {
                    edits.push(Edit {
                        address: *a,
                        band,
                        values: None,
                    });
                }
            }
        }
        let clock = clock
            .map(|stamp| postcard::to_allocvec(&stamp))
            .transpose()
            .map_err(invalid)?;
        if let Some(bytes) = &clock {
            edits.push(Edit {
                address: PRINT_CLOCK,
                band: bands::PRINTS,
                values: Some(bytes),
            });
        }
        let mut writes = Vec::new();
        let advance = if let Some((cursor, snapshot)) = air {
            let next = self.cloud_edits(parent.root, cursor, snapshot, &mut writes)?;
            edits.extend(writes.iter().map(|(address, bytes)| Edit {
                address: *address,
                band: self.cloud_band,
                values: bytes.as_deref(),
            }));
            Some((cursor, next))
        } else {
            None
        };
        if !edits.is_empty() || !sources.is_empty() {
            let root = self.db.prepare(parent, &edits, &sources)?;
            writing.space.make_room(
                &self.db,
                parent.version,
                root.bytes(),
                self.closing.load(Ordering::Relaxed),
            )?;
            self.db.publish(root)?;
        }
        if let Some((cursor, next)) = advance {
            *cursor = next;
        }
        Ok(())
    }

    fn run(&self, rx: mpsc::Receiver<Work>) {
        let mut cursor = clouds::Cursor::default();
        let mut writing = Writing::default();
        let mut after = None;
        while let Some(job) = next_work(&rx, after, &self.closing) {
            #[cfg(test)]
            let _gate = self.disk.lock().expect("disk gate");
            if matches!(job, Work::Attached)
                && let Err(error) = writing.space.idle(&self.db)
            {
                self.state.lock().expect("store lock").fail(error);
            }
            // A signal covers all current dirty keys. Another change while
            // this snapshot is being written leaves its own signal behind.
            let (mut dirty, ledger, clock, air) = {
                let mut state = self.state.lock().expect("store lock");
                let dirty = if state.error.is_some() {
                    vec![]
                } else {
                    state.pending.iter().map(|(&k, t)| (k, t.clone())).collect()
                };
                let air = state.air.take().filter(|_| state.error.is_none());
                let clock = state.clock.take().filter(|_| state.error.is_none());
                if !dirty.is_empty() || air.is_some() || clock.is_some() {
                    state.busy = true;
                    if self.db.capacity().is_some() {
                        let due = Instant::now() + SLOT_INTERVAL;
                        after = Some(due);
                        state.next_due = Some(due);
                    }
                }
                (dirty, std::mem::take(&mut state.ledger), clock, air)
            };
            dirty.sort_unstable_by_key(|(k, _)| *k);
            if !dirty.is_empty() || air.is_some() || clock.is_some() {
                let result = self.commit(
                    &dirty,
                    ledger,
                    clock,
                    air.map(|snapshot| (&mut cursor, snapshot)),
                    &mut writing,
                );
                let mut state = self.state.lock().expect("store lock");
                state.busy = false;
                if let Err(error) = result {
                    after = None;
                    state.next_due = None;
                    state.fail(error);
                } else {
                    for (key, tile) in &dirty {
                        if state
                            .pending
                            .get(key)
                            .is_some_and(|t| Arc::ptr_eq(&t.page, &tile.page))
                        {
                            state.pending.remove(key);
                            state.remember(*key, tile);
                        }
                    }
                }
            }
            if let Work::Flush(done) = job {
                let _ = done.send(());
            } else if after.is_some_and(|due| Instant::now() < due)
                && !self.closing.load(Ordering::Relaxed)
                && let Err(error) = writing.space.idle(&self.db)
            {
                self.state.lock().expect("store lock").fail(error);
            }
        }
    }
}

// Edits include changes too small to draw, seepage and changes handed
// up from a leaf even when its mean did not move. A leaf can also open
// or close without changing that mean.
#[derive(PartialEq)]
struct Revision {
    edits: u64,
    stamp: u64,
    level: usize,
    weather: Option<(u64, u64)>,
    covered: CellMask,
}

impl From<&Patch> for Revision {
    fn from(t: &Patch) -> Self {
        Self {
            edits: t.edits,
            stamp: t.stamp,
            level: t.level,
            weather: t.sky.as_ref().and_then(Since::revision),
            covered: t.covered,
        }
    }
}

pub(super) struct Store {
    writer: Arc<Writer>,
    close_error: Option<Box<dyn FnOnce(io::Error) + Send + Sync>>,
    tx: Option<mpsc::SyncSender<Work>>,
    task: Option<thread::JoinHandle<()>>,
    far: far::Index,
    scuffs: std::collections::BTreeSet<Key>,
    air: clouds::Air,
    clock: Option<[f64; 2]>,
    // Sheets that left while a dirty neighbour was waiting for its detail.
    // They can be read immediately, but cannot be published on their own.
    staged: KeyMap<Tile>,
    // A coarse preview cannot reconstruct the onset of individual drips.
    // Keep a reference to the exact sheet for the duration of its heat row.
    held: KeyMap<Tile>,
    amounts: KeyMap<balance::Amounts>,
    captured: KeyMap<Revision>,
    deferred_live: bool,
    pub(super) candidates: Vec<usize>,
    reads: pump::Reads,
    stats: Loading,
    waits: std::sync::atomic::AtomicU64,
}

fn check_open(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    Ok(())
}

impl Store {
    fn open(site: Site, path: &Path, world: u64, seed: u64, generator: u32) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let (db, cloud_band) = clouds::open(path, world, seed, generator)?;
        Self::from_db(site, db, cloud_band, &AtomicBool::new(false))
    }

    fn from_db(
        site: Site,
        db: WorldStore,
        cloud_band: oxel_chunks::Band,
        stop: &AtomicBool,
    ) -> io::Result<Self> {
        let writer = Arc::new(Writer {
            #[cfg(test)]
            disk: Mutex::new(()),
            db,
            cloud_band,
            site,
            closing: AtomicBool::new(false),
            state: Mutex::new(State {
                pending: KeyMap::default(),
                clock: None,
                air: None,
                ledger: Default::default(),
                recent: Default::default(),
                error: None,
                busy: false,
                next_due: None,
            }),
        });
        let mut far = far::Index::default();
        let mut scuffs = std::collections::BTreeSet::new();
        let mut amounts = KeyMap::default();
        let head = writer.db.head()?;
        let clock = writer
            .db
            .read(head.root, PRINT_CLOCK, bands::PRINTS)?
            .map(|bytes| {
                let mut input = &bytes[..];
                let clock: [f64; 2] = crate::checkpoint::take(&mut input)?;
                if !input.is_empty() || !clock.into_iter().all(f64::is_finite) {
                    return Err(invalid("invalid print clock"));
                }
                Ok(clock)
            })
            .transpose()?;
        for k in writer.keys(stop)? {
            check_open(stop)?;
            let prefix = writer
                .db
                .read_prefix(head.root, address(k), far::BAND.step)?;
            if bands::is_scuff(&prefix) {
                scuffs.insert(k);
                continue;
            }
            let summary = far::Far::read(&writer.site, k, prefix)?;
            amounts.insert(k, balance::count(&summary.land.difference())?);
            far.put(k, Arc::new(std::sync::OnceLock::from(summary)));
        }
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let reads = pump::Reads::start(writer.clone())?;
        let reader = writer.clone();
        let task = thread::Builder::new()
            .name("ground saves".into())
            .spawn(move || reader.run(rx))?;
        Ok(Self {
            writer,
            close_error: None,
            tx: Some(tx),
            task: Some(task),
            far,
            scuffs,
            air: clouds::Air::default(),
            clock,
            staged: Default::default(),
            held: Default::default(),
            amounts,
            captured: Default::default(),
            deferred_live: false,
            candidates: Vec::new(),
            reads,
            stats: Loading::default(),
            waits: Default::default(),
        })
    }

    pub(super) fn complete(&self, key: Key) -> bool {
        !self.reads.active.contains_key(&key)
    }

    /// Whether the background writer can start a live-only commit now without
    /// overwriting a still-pending snapshot or waiting out `SLOT_INTERVAL`.
    fn writer_ready(&self) -> bool {
        let state = self.writer.state.lock().expect("store lock");
        state.error.is_some()
            || (!state.busy
                && state.pending.is_empty()
                && state.next_due.is_none_or(|due| Instant::now() >= due))
    }

    fn read(&self, key: Key) -> io::Result<Option<Tile>> {
        if let Some(t) = self.held.get(&key).or_else(|| self.staged.get(&key)) {
            return Ok(Some(t.clone()));
        }
        if self.far.get(key).is_none() && !self.scuffs.contains(&key) {
            return Ok(None);
        }
        {
            let state = self.writer.state.lock().expect("store lock");
            if let Some(t) = state.pending.get(&key) {
                return Ok(Some(t.clone()));
            }
            if let Some((_, t)) = state.recent.iter().find(|(k, _)| *k == key) {
                return Ok(Some(t.clone()));
            }
        }
        self.waits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let db = &self.writer.db;
        let data = db.read_head_cube(address(key))?;
        if data.is_empty() {
            return Ok(None);
        }
        let tile = bands::decode(&self.writer.site, key, data)?;
        let mut state = self.writer.state.lock().expect("store lock");
        state.remember(key, &tile);
        Ok(Some(tile))
    }

    fn send(&self, work: Work) -> io::Result<()> {
        self.tx
            .as_ref()
            .expect("writer is live")
            .send(work)
            .map_err(|_| io::Error::other("ground writer exited"))
    }

    // Keep the solver's balance independently of the writer's encoded
    // stock. Coalescing A -> B and B -> C also combines both transfers.
    fn batch(&mut self, tiles: Vec<(Key, Tile)>, frame: balance::Frame, clock: Option<[f64; 2]>) {
        if tiles.is_empty()
            && self.staged.is_empty()
            && frame.is_empty()
            && !self.air.due()
            && clock.is_none()
        {
            return;
        }
        let mut ledger = balance::Transfer::default();
        let mut batch = std::mem::take(&mut self.staged);
        batch.extend(tiles);
        if batch.len() != frame.len()
            || frame
                .iter()
                .any(|(key, stocks)| batch.get(key).is_none_or(|t| t.difference() != *stocks))
        {
            self.writer
                .state
                .lock()
                .expect("store lock")
                .fail(invalid("incomplete ground frame"));
            self.staged = batch;
            return;
        }
        for (key, stocks) in frame {
            let now = match balance::count(&stocks) {
                Ok(n) => n,
                Err(e) => {
                    self.writer.state.lock().expect("store lock").fail(e);
                    self.staged = batch;
                    return;
                }
            };
            let was = self.amounts.insert(key, now).unwrap_or_default();
            ledger.change(was, now);
        }
        {
            let mut state = self.writer.state.lock().expect("store lock");
            state.ledger.include(ledger);
            if clock.is_some() {
                self.clock = clock;
                state.clock = clock;
            }
            // A notification covers the ground and wind from the same frame.
            if let Some(air) = self.air.take().filter(|_| state.error.is_none()) {
                state.air = Some(air);
            }
            for (key, tile) in batch {
                if tile.archive.is_some() {
                    self.scuffs.remove(&key);
                    self.far.put(key, tile.page.clone());
                } else if tile.prints.is_some() {
                    self.scuffs.insert(key);
                } else {
                    self.scuffs.remove(&key);
                }
                state.recent.retain(|(k, _)| *k != key);
                if state.pending.insert(key, tile).is_some() {
                    self.stats.merged += 1;
                }
            }
            // Keep subsequent edits in memory if this disk has failed.
            if state.error.is_some() {
                return;
            }
        }
        match self
            .tx
            .as_ref()
            .expect("writer running")
            .try_send(Work::Dirty)
        {
            Ok(()) => {}
            Err(mpsc::TrySendError::Full(_)) => self.stats.coalesced += 1,
            Err(mpsc::TrySendError::Disconnected(_)) => self
                .writer
                .state
                .lock()
                .expect("store lock")
                .fail(io::Error::other("ground writer exited")),
        }
    }

    fn flush(&self) -> io::Result<()> {
        self.waits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.send(Work::Flush(tx))?;
        rx.recv()
            .map_err(|_| io::Error::other("ground writer exited"))?;
        self.writer.state.lock().expect("store lock").check()
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(task) = self.task.take()
            && task.join().is_err()
        {
            eprintln!("Ground writer failed");
        }
    }
}

impl Store {
    pub(super) fn record_activation(&mut self, elapsed: std::time::Duration) {
        self.stats.activation_time += elapsed;
    }

    pub(super) fn record_retirement(&mut self, elapsed: std::time::Duration) {
        self.stats.save_time += elapsed;
    }

    pub(super) fn retain_reads(&mut self, keep: impl FnMut(&Key, &pump::Read) -> bool) {
        let mut keep = keep;
        self.reads.active.retain(|key, read| keep(key, read));
    }
}

impl Atlas {
    pub(super) fn finish_reads(&mut self) {
        if let Err(error) = self.arrive(false) {
            self.store
                .as_ref()
                .expect("attached")
                .writer
                .state
                .lock()
                .expect("store lock")
                .fail(error);
        }
    }

    pub(crate) fn stored(&self, key: Key) -> bool {
        self.store
            .as_ref()
            .is_some_and(|s| s.far.get(key).is_some())
    }

    /// Whether a mesh can get this square from the site and the
    /// captured weather alone. The revision window can lose the last
    /// edit of a sleeping tile. Look in the actual slot index instead.
    pub(crate) fn generated(&self, at: Location, half_m: f64) -> bool {
        let Some(store) = &self.store else {
            return false;
        };
        if self.ids.contains_key(&tile(at.cell)) {
            return false;
        }
        // Include neighbours for normals and for interpolation on
        // centre lines, as well as the entire distant height integral.
        let span = 1 + (half_m / CELL).ceil() as i128;
        let [lo, hi] = [-span, span].map(|by| tile(at.cell.map(|v| v + by)));
        let inside = |key: Key| (0..2).all(|i| (lo[i]..=hi[i]).contains(&key[i]));
        let area = (hi[0] - lo[0] + 1) * (hi[1] - lo[1] + 1);
        let occupied = if area <= (self.patches.len() + store.held.len()) as i128 {
            (lo[0]..=hi[0]).any(|x| {
                (lo[1]..=hi[1])
                    .any(|z| self.ids.contains_key(&[x, z]) || store.held.contains_key(&[x, z]))
            })
        } else {
            self.ids
                .keys()
                .chain(store.held.keys())
                .copied()
                .any(inside)
        };
        !occupied
            && store.far.within(lo, hi).next().is_none()
            && !self.dormant.intersects(lo, hi)
            && !self.drifts.intersects(lo, hi)
            && (self.weather.is_some() || !self.climate.intersects(lo, hi))
    }

    pub(crate) fn archived(&self, key: Key) -> Option<Arc<Archive>> {
        self.dormant
            .get(&key)
            .cloned()
            .or_else(|| {
                self.store
                    .as_ref()?
                    .held
                    .get(&key)
                    .and_then(|t| t.archive.clone())
            })
            .or_else(|| self.store.as_ref()?.distant(key))
    }

    pub(super) fn wake_tile(&mut self, key: Key) -> Option<Arc<Archive>> {
        if let Some(a) = self.dormant.remove(&key) {
            return Some(a);
        }
        let store = self.store.as_mut()?;
        let start = std::time::Instant::now();
        let tile = store.wake(key);
        store.stats.load_time += start.elapsed();
        if tile.is_some() && !store.complete(key) {
            self.imprints.preview(key);
        }
        let tile = tile?;
        self.imprints.load(key, tile.prints, CellMask::default());
        self.reliefs
            .extend(tile.reliefs.resolve().iter().map(|(&k, v)| (k, v.clone())));
        tile.archive
    }

    fn shapes(&self, key: Key) -> Shapes {
        let mut stored = leaf::Reliefs::default();
        let mut live = Vec::new();
        let span = 1 << self.split.0;
        for z in 0..span {
            for x in 0..span {
                let k = add(key.map(|v| v << self.split.0), x, z);
                if let Some(&i) = self.leaf_ids.get(&k) {
                    live.push((k, self.snapshot_shape(&self.leaves[i])));
                } else if let Some(shape) = self.reliefs.get(&k) {
                    stored.insert(k, shape.clone());
                }
            }
        }
        Shapes {
            stored,
            live: live.into(),
        }
    }

    // The sky can trigger a save between movement passes. Visit all
    // patches then, including ground altered since the last move.
    fn sleep_tiles(&mut self, tiles: Vec<(Key, Arc<Archive>)>, moved: bool) {
        self.save_tiles(tiles, moved, 0..self.patches.len());
    }

    pub(super) fn save_tiles(
        &mut self,
        tiles: Vec<(Key, Arc<Archive>)>,
        moved: bool,
        candidates: impl Iterator<Item = usize>,
    ) {
        // A cut stays awake for seconds. Submit changes as the driver moves
        // so the first retirement does not have to copy that entire trail.
        if !moved
            && tiles.is_empty()
            && self
                .store
                .as_ref()
                .is_none_or(|s| !s.deferred_live && s.staged.is_empty() && !s.air.due())
        {
            return;
        }
        if self.store.is_none() {
            for (key, archive) in tiles {
                self.dormant.insert(key, archive);
            }
            return;
        }
        if tiles.is_empty() {
            let store = self.store.as_mut().expect("attached");
            if store.staged.is_empty() && !store.air.due() && !store.writer_ready() {
                store.deferred_live = true;
                return;
            }
        }
        let start = std::time::Instant::now();
        let blocked = self
            .store
            .as_ref()
            .expect("attached")
            .reads
            .active
            .iter()
            .any(|(k, read)| {
                let t = &self.patches[self.ids[k]];
                read.dirty(t) || self.imprints.dirty(*k)
            });
        let live = if blocked {
            vec![]
        } else {
            self.changed_slots(candidates)
        };
        let measured = (!blocked)
            .then(|| self.measure(&live, tiles.iter().map(|(k, a)| (*k, a.difference()))));
        let batch: Vec<_> = tiles
            .into_iter()
            .map(|(key, archive)| {
                let reliefs = self.shapes(key);
                for k in reliefs.stored.keys() {
                    self.reliefs.remove(k);
                }
                (
                    key,
                    Tile {
                        page: Default::default(),
                        archive: Some(archive),
                        reliefs,
                        fine: None,
                        prints: self.imprints.capture(key),
                    },
                )
            })
            .collect();
        let store = self.store.as_mut().expect("attached");
        for (key, tile) in &batch {
            store.captured.remove(key);
            if self.climate.held(*key) {
                store.held.insert(*key, tile.clone());
            }
        }
        if let Some((frame, sheets)) = measured {
            store.deferred_live = false;
            // The neighbour receiving a retiring tile's water can still
            // be live. Publish both sheets in the same root.
            self.publish(&live, batch, frame, sheets);
        } else {
            if moved {
                store.deferred_live = true;
            }
            for (key, tile) in batch {
                store.far.put(key, tile.page.clone());
                store.staged.insert(key, tile);
            }
        }
        self.store.as_mut().expect("attached").stats.save_time += start.elapsed();
    }

    pub(crate) fn sleeping_keys(&self) -> Vec<Key> {
        let mut keys: Vec<_> = self.dormant.keys().collect();
        if let Some(store) = &self.store {
            keys.extend(store.far.keys().filter(|k| !self.ids.contains_key(k)));
        }
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    // A portable checkpoint and a switch back to an in-memory world are
    // explicit requests for the entire world. The running tick never does this.
    pub(super) fn sleeping(&self) -> io::Result<(Places<Arc<Archive>>, leaf::Reliefs)> {
        self.gather(|_, _| {})
    }

    fn gather(
        &self,
        mut prints: impl FnMut(Key, crate::imprint::Saved),
    ) -> io::Result<(Places<Arc<Archive>>, leaf::Reliefs)> {
        let mut dormant = self.dormant.clone();
        let mut reliefs = self.reliefs.clone();
        if let Some(store) = &self.store {
            if !store.reads.active.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "finish loading ground before checkpointing",
                ));
            }
            for key in store.far.keys().chain(store.scuffs.iter().copied()) {
                if !self.ids.contains_key(&key)
                    && let Some(t) = store.read(key)?
                {
                    if let Some(archive) = t.archive {
                        dormant.insert(key, archive);
                        reliefs.extend(t.reliefs.resolve().iter().map(|(&k, v)| (k, v.clone())));
                    }
                    if let Some(saved) = t.prints
                        && self.imprints.stamp(key).is_none()
                    {
                        prints(key, saved);
                    }
                }
            }
        }
        Ok((dormant, reliefs))
    }

    fn changed_live(&self) -> Vec<usize> {
        self.changed_slots(0..self.patches.len())
    }

    fn changed_slots(&self, slots: impl Iterator<Item = usize>) -> Vec<usize> {
        let store = self.store.as_ref().expect("attached");
        let changed =
            |t: &Patch| t.altered && store.captured.get(&t.key) != Some(&Revision::from(t));
        slots
            .filter(|&i| {
                let t = &self.patches[i];
                if !t.altered || store.reads.active.contains_key(&t.key) {
                    return false;
                }
                // A leaf stores its shape relative to the neighbouring slope.
                // Rebuild it also when a neighbour changed or just retired.
                let new_slope = || {
                    t.covered.any()
                        && [[1, 0], [-1, 0], [0, 1], [0, -1]]
                            .into_iter()
                            .any(|[x, z]| {
                                self.ids
                                    .get(&add(t.key, x, z))
                                    .is_none_or(|&j| changed(&self.patches[j]))
                            })
                };
                changed(t) || new_slope() || self.imprints.dirty(t.key)
            })
            .collect()
    }

    fn publish(
        &mut self,
        live: &[usize],
        mut batch: Vec<(Key, Tile)>,
        mut frame: balance::Frame,
        sheets: Vec<Arc<Archive>>,
    ) {
        batch.reserve(live.len());
        for (&i, archive) in live.iter().zip(sheets) {
            let t = &self.patches[i];
            let fine = self.site.is_fine().then(|| {
                Arc::new(FineBox {
                    baseline: t.baseline,
                    split: self.split,
                    leaves: self
                        .leaves
                        .iter()
                        .enumerate()
                        .filter(|(_, l)| self.split.host(l.key) == t.key)
                        .map(|(i, l)| {
                            // The solver can defer a tiny change of water or
                            // snow above this leaf until the next contact.
                            let cells = if l.heard == t.edits {
                                l.data.clone()
                            } else {
                                (0..SIDE * SIDE)
                                    .map(|j| self.leaf_cell(i, j))
                                    .collect::<Vec<_>>()
                                    .into()
                            };
                            (l.key, (cells, l.rubble.clone()))
                        })
                        .collect(),
                })
            });
            let reliefs = if fine.is_some() {
                Default::default()
            } else {
                self.shapes(t.key)
            };
            batch.push((
                t.key,
                Tile {
                    page: Default::default(),
                    archive: Some(archive),
                    reliefs,
                    fine,
                    prints: self.imprints.capture(t.key),
                },
            ));
        }
        // Changes to physical tiles were captured above, including
        // deletion of a last print. A boot can also leave a mark on bare
        // rock. Store just those prints on their generated tile.
        let store = self.store.as_mut().expect("attached");
        let scuffs: Vec<_> = self
            .imprints
            .dirty_tiles()
            .filter(|&k| store.far.get(k).is_none() && store.complete(k))
            .collect();
        for key in scuffs {
            frame.insert(key, Default::default());
            batch.push((key, Tile::scuff(self.imprints.capture(key))));
        }
        let now = self.imprints.clock();
        let clock = (store.clock != Some(now)
            && (store.clock.is_some()
                || batch.iter().any(|(_, t)| t.prints.is_some())
                || store.staged.values().any(|t| t.prints.is_some())))
        .then_some(now);
        store.batch(batch, frame, clock);
        for &i in live {
            let t = &self.patches[i];
            store.captured.insert(t.key, Revision::from(t));
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.store.is_none() {
            return Ok(());
        }
        self.arrive(true)?;
        let store = self.store.as_mut().expect("attached");
        store.captured.clear();
        store.deferred_live = false;
        store.air.force();
        // A long underside can reach past the last resident tile. At
        // the barrier, merge any such mark with its actual sleeping sheet.
        let outside: Vec<_> = self
            .imprints
            .dirty_tiles()
            .filter(|k| !self.ids.contains_key(k) && store.far.get(*k).is_some())
            .collect();
        let mut overhang = Vec::new();
        for key in outside {
            let mut tile = store
                .read(key)?
                .ok_or_else(|| invalid("missing ground below print"))?;
            self.imprints.load(key, tile.prints, CellMask::default());
            tile.prints = self.imprints.capture(key);
            tile.page = Default::default();
            if let Some(retained) = store.held.get_mut(&key) {
                retained.prints = tile.prints.clone();
            } else {
                overhang.push((key, tile));
            }
        }
        // A durable slot is usable without the running simulation's
        // clock. Book the exact tail on private copies. Saving must not
        // advance the live draw order or activate a single solver face.
        let mut held: Vec<_> = store.held.iter().map(|(&k, t)| (k, t.clone())).collect();
        held.sort_unstable_by_key(|&(key, _)| key);
        let (clock, serial) = (&self.climate, self.serial);
        crate::workers::each(&mut held, 4, |_, (key, tile)| {
            tile.page = Default::default();
            let interval = clock.interval(*key);
            let archive = Arc::make_mut(tile.archive.as_mut().expect("retained snow"));
            let sheet = archive
                .exact
                .as_mut()
                .expect("retained snow has exact columns");
            for cell in &mut sheet.data {
                interval.advance(cell);
            }
            // The writer independently adds the original cells in row
            // order. Applying a summed transfer would round differently.
            let stocks = crate::Inventory::from_cells(&sheet.data, CELL * CELL);
            let [ice, liquid] = clock.initial_snow(*key);
            sheet.difference.snow_swe_m3 = stocks.snow_swe_m3 - ice;
            sheet.difference.snow_liquid_m3 = stocks.snow_liquid_m3 - liquid;
            archive.stamp = serial;
        });
        held.extend(overhang);
        let live = self.changed_live();
        let (frame, sheets) = self.measure(&live, held.iter().map(|(k, t)| (*k, t.difference())));
        self.publish(&live, held, frame, sheets);
        self.store.as_ref().expect("attached").flush()
    }
}

impl crate::Domain {
    /// Attach a set of persistent ground changes to the same authored site.
    /// A tile already edited in this session wins over the disk copy.
    /// The world's ID, seed and generator revision must match on every open.
    pub fn open_store(
        &mut self,
        path: impl AsRef<Path>,
        world: u64,
        seed: u64,
        generator: u32,
    ) -> io::Result<()> {
        let map = &mut self.bed.map;
        if map.store.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "a world is open",
            ));
        }
        let store = Store::open(map.site.clone(), path.as_ref(), world, seed, generator)?;
        self.attach_store(store, &AtomicBool::new(false))
    }

    fn attach_store(&mut self, mut store: Store, stop: &AtomicBool) -> io::Result<()> {
        let map = &mut self.bed.map;
        let mut found = Vec::new();
        for (i, t) in map.patches.iter().enumerate() {
            check_open(stop)?;
            if !t.altered
                && let Some(tile) = store.read(t.key)?
            {
                if let Some(fine) = &tile.fine
                    && (fine.baseline != t.baseline
                        || fine.split != map.split
                        || fine.leaves.iter().any(|(&k, (data, rubble))| {
                            map.split.host(k) != t.key
                                || !map.leaf_ids.contains_key(&k)
                                || data.len() != SIDE * SIDE
                                || !rubble.fits(SIDE * SIDE)
                        }))
                {
                    return Err(invalid("different fine ground in this box"));
                }
                found.push((i, tile));
            }
        }
        // From here on the restored patches belong to this world.
        check_open(stop)?;
        if store.writer.db.capacity().is_some() {
            // The queue is still empty. The writer may now collect old
            // roots, and its wake also covers any first edits that race it.
            store.send(Work::Attached)?;
        }
        // A slot may reopen with its original patches still in memory.
        map.site.beds.get_or_insert_with(Default::default);
        map.imprints.attach(store.clock, self.bed.trace.time);
        found.retain_mut(|(i, t)| {
            map.imprints
                .load(map.patches[*i].key, t.prints.take(), CellMask::default());
            t.archive.is_some()
        });
        if !found.is_empty() {
            let serial = map.serial + 1;
            map.serial = serial;
            map.geometry += 1;
            map.replan = true;
            let mut changed = BTreeMap::new();
            for (i, tile) in found {
                let t = &mut map.patches[i];
                let mut next = Patch::load(
                    t.key,
                    &map.site,
                    t.level,
                    tile.archive,
                    climate::Interval::default(),
                    map.weather.as_ref(),
                    t.active,
                );
                changed.insert(t.key, tile.fine);
                next.baseline = t.baseline;
                next.covered = t.covered;
                next.active = t.active;
                next.near = t.near;
                next.since(serial);
                *t = next;
                map.reliefs
                    .extend(tile.reliefs.resolve().iter().map(|(&k, v)| (k, v.clone())));
            }
            for i in 0..map.leaves.len() {
                let k = map.leaves[i].key;
                if let Some(fine) = changed.get(&map.split.host(k)) {
                    let mut leaf = map.make_leaf(k);
                    if let Some((data, rubble)) = fine.as_ref().and_then(|f| f.leaves.get(&k)) {
                        leaf.data = data.clone();
                        leaf.rubble = rubble.clone();
                    }
                    map.leaves[i] = leaf;
                }
            }
            map.weave += 1;
        }
        // Convert any changes made before the switch with the old archive's
        // own decoder. The decoded amount is now the starting balance.
        let mut prior = Vec::new();
        for (key, a) in std::mem::take(&mut map.dormant).iter() {
            let mut t = Patch::new(key, &map.site, 0);
            a.clone().restore(&mut t);
            let mut archive = Archive::exact(&mut t);
            Arc::get_mut(&mut archive).expect("fresh").sky = a.sky.clone();
            let reliefs = map.shapes(key);
            for k in reliefs.stored.keys() {
                map.reliefs.remove(k);
            }
            prior.push((
                key,
                Tile {
                    page: Default::default(),
                    archive: Some(archive),
                    reliefs,
                    fine: None,
                    prints: map.imprints.capture(key),
                },
            ));
        }
        for (key, tile) in &prior {
            if map.climate.held(*key) {
                store.held.insert(*key, tile.clone());
            }
        }
        map.exact_retirement = true;
        map.store = Some(store);
        map.serial += 1;
        if !prior.is_empty() {
            let live = map.changed_live();
            let (frame, sheets) =
                map.measure(&live, prior.iter().map(|(k, t)| (*k, t.difference())));
            map.publish(&live, prior, frame, sheets);
        }
        self.id = Self::next_id();
        Ok(())
    }

    pub fn store_enabled(&self) -> bool {
        self.bed.map.store.is_some()
    }

    /// Wait for a durable root including edits under the player.
    pub fn flush_store(&mut self) -> io::Result<()> {
        self.bed.map.flush()
    }

    /// Continue in memory, keeping the current ground and leaving the saved
    /// world on disk. This can take memory proportional to the explored world.
    pub fn close_store(&mut self) -> io::Result<()> {
        if !self.store_enabled() {
            return Ok(());
        }
        self.flush_store()?;
        let map = &mut self.bed.map;
        let mut cold = Vec::new();
        (map.dormant, map.reliefs) = map.gather(|key, prints| cold.push((key, prints)))?;
        for (key, prints) in cold {
            map.imprints.load(key, Some(prints), CellMask::default());
        }
        map.store = None;
        map.imprints.detach();
        map.serial += 1;
        map.exact_retirement = false;
        self.id = Self::next_id();
        Ok(())
    }
}

impl Atlas {
    pub(crate) fn finish_store(&mut self) {
        let Some(store) = &self.store else { return };
        if store.writer.db.capacity().is_some() {
            store.writer.closing.store(true, Ordering::Relaxed);
        }
        if let Err(e) = self.flush() {
            eprintln!("Could not finish saving ground: {e}");
            if let Some(report) = self.store.as_mut().and_then(|s| s.close_error.take()) {
                report(e);
            }
        }
        self.store = None;
        self.imprints.detach();
    }
}

impl Drop for Atlas {
    fn drop(&mut self) {
        self.finish_store();
    }
}

#[test]
fn a_deferred_change_above_a_permanent_leaf_is_saved() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let make = || {
        crate::Domain::new_box_of(
            crate::Cells::Halved(1),
            |_: [f64; 2]| crate::Column {
                water_level: Some(0.2),
                ..Default::default()
            },
            [[-1., -1.], [1., 1.]],
        )
    };
    let path = dir.path().join("fine");
    let mut w = make();
    w.open_store(&path, 1, 2, 3)?;
    let map = &mut w.bed.map;
    let l = map.leaf_ids[&[0, 0]];
    let p = map.ids[&[0, 0]];
    let patch = &mut map.patches[p];
    patch.data[0].env.water.depth += 0.00005;
    patch.touch_cell(map.serial, 0);
    let visible = map.leaf_cell(l, 0);
    assert_ne!(
        visible.env.water.depth,
        map.leaves[l].data[0].env.water.depth
    );
    drop(w);
    let mut other = make();
    other.open_store(&path, 1, 2, 3)?;
    let map = &other.bed.map;
    assert_eq!(map.leaf_cell(map.leaf_ids[&[0, 0]], 0), visible);
    Ok(())
}

#[test]
fn closing_and_explicit_saves_do_not_wait_for_the_slot_timer() {
    let (sender, rx) = mpsc::channel();
    let active = AtomicBool::new(false);
    let later = Some(Instant::now() + Duration::from_secs(60));
    let (done, _) = mpsc::channel();
    sender.send(Work::Dirty).unwrap();
    sender.send(Work::Dirty).unwrap();
    sender.send(Work::Flush(done)).unwrap();
    assert!(matches!(
        next_work(&rx, later, &active),
        Some(Work::Flush(_))
    ));
    sender.send(Work::Dirty).unwrap();
    drop(sender);
    assert!(matches!(next_work(&rx, later, &active), Some(Work::Dirty)));
    assert!(next_work(&rx, later, &active).is_none());
}

#[test]
fn successive_saves_compare_against_the_same_generated_ground() -> io::Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = Arc::new(AtomicUsize::default());
    let count = calls.clone();
    let site = Site::new(Arc::new(move |_: [f64; 2]| {
        count.fetch_add(1, Ordering::Relaxed);
        crate::Column::default()
    }));
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("edits");
    let key = [-8, 25];
    let mut patch = Patch::new(key, &site, 0);
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site.clone(), &path, 7, 42, 1)?);
    for depth in [0.5, 0.125, 0.] {
        patch.data[53].env.water.depth = depth;
        let saved = Archive::exact(&mut patch);
        calls.store(0, Ordering::Relaxed);
        map.sleep_tiles(vec![(key, saved)], false);
        map.flush()?;
        if depth < 0.5 {
            assert_eq!(calls.load(Ordering::Relaxed), 0);
        }
        let writer = &map.store.as_ref().unwrap().writer;
        let bands = writer.db.read_head_cube(address(key))?;
        let tile = bands::decode(&site, key, bands)?;
        assert_eq!(
            tile.archive.as_ref().unwrap().exact.as_ref().unwrap().data[53]
                .env
                .water
                .depth,
            depth
        );
    }
    Ok(())
}

#[test]
fn a_long_trail_reuses_the_unchanged_start_of_each_tile() -> io::Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = Arc::new(AtomicUsize::default());
    let count = calls.clone();
    let site = Site::new(Arc::new(move |_: [f64; 2]| {
        count.fetch_add(1, Ordering::Relaxed);
        crate::Column::default()
    }));
    let mut patch = Patch::new([0, 0], &site, 0);
    let sheet = Archive::exact(&mut patch);
    let dir = tempfile::tempdir()?;
    let store = Store::open(site, &dir.path().join("trail"), 7, 42, 1)?;
    let mut writing = Writing::default();
    let dirty: Vec<_> = (-512..512)
        .map(|x| {
            let tile = Tile {
                page: Default::default(),
                archive: Some(sheet.clone()),
                reliefs: Default::default(),
                fine: None,
                prints: None,
            };
            ([x, 0], tile)
        })
        .collect();
    // The middle save omits sleeping tiles. At exit the last interval
    // of heat brings them back into the batch.
    for (round, group) in [&dirty[..], &dirty[256..], &dirty[..]]
        .into_iter()
        .enumerate()
    {
        calls.store(0, Ordering::Relaxed);
        store
            .writer
            .commit(group, Default::default(), None, None, &mut writing)?;
        let visits = calls.load(Ordering::Relaxed);
        if round == 0 {
            assert!(visits > 0);
        } else {
            assert_eq!(visits, 0);
        }
    }
    assert_eq!(store.writer.db.head()?.version, 1);
    Ok(())
}

#[test]
fn a_stopped_disk_cannot_hold_up_either_side_of_a_tick() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slow");
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
    let key = [-101, 7];
    let mut t = Patch::new(key, &site, 0);
    t.data[53].env.water.depth = 0.5;
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site.clone(), &path, 7, 42, 1)?);
    map.sleep_tiles(vec![(key, Archive::exact(&mut t))], false);
    map.flush()?;
    let writer = map.store.as_ref().unwrap().writer.clone();
    writer.state.lock().unwrap().recent.clear();
    // Pause both workers before I/O. Receipt of any synchronous reply in
    // the following section would now be impossible.
    let gate = writer.disk.lock().unwrap();
    let at = map.ensure(key, 0);
    assert_eq!(map.patches[at].data[53].env.water.depth, 0.5 / 64.);
    // Edit a single unrelated column while the fine water is in flight.
    let pit = &mut map.patches[at];
    pit.data[0].layer.bed -= 0.125;
    pit.data[0].sync();
    pit.rubble.breaks(0, 0., 0.1);
    // The authentic water was all in column 53. The provisional
    // water in column 0 must leave when the detail returns.
    let mut cut = t.data[0];
    cut.layer.bed -= 0.125;
    cut.sync();
    let other = [1, 0];
    let mut edited = Patch::new(other, &site, 0);
    for i in 1..=64 {
        edited.data[17].layer.rut = f64::from(i) / 2048.;
        map.sleep_tiles(vec![(other, Archive::exact(&mut edited))], false);
    }
    let store = map.store.as_ref().unwrap();
    assert_eq!(store.stats.requests, 1);
    assert!(store.stats.coalesced > 0);
    assert!(store.stats.merged > 0);
    assert_eq!(
        store
            .read(other)?
            .unwrap()
            .archive
            .unwrap()
            .exact
            .as_ref()
            .unwrap()
            .data[17],
        edited.data[17]
    );
    assert_eq!(store.waits.load(std::sync::atomic::Ordering::Relaxed), 1);
    drop(gate);
    map.flush()?;
    assert_eq!(map.patches[at].data[53], t.data[53]);
    assert_eq!(map.patches[at].data[0], cut);
    assert_eq!(map.patches[at].data[1], t.data[1]);
    assert_eq!(map.patches[at].rubble.broken(0, 0.), 0.1);
    drop(map);
    drop(writer);
    let store = Store::open(site, &path, 7, 42, 1)?;
    let restored = store.read(key)?.unwrap();
    let e = restored.archive.as_ref().unwrap().exact.as_ref().unwrap();
    assert_eq!(e.data[0], cut);
    assert_eq!(e.data[1], t.data[1]);
    assert_eq!(e.rubble.broken(0, 0.), 0.1);
    assert_eq!(
        store
            .read(other)?
            .unwrap()
            .archive
            .unwrap()
            .exact
            .as_ref()
            .unwrap()
            .data[17],
        edited.data[17]
    );
    Ok(())
}

#[test]
fn a_leaf_made_before_the_read_gets_its_saved_rut() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("shapes");
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
    let open = || -> io::Result<Atlas> {
        let mut map = Atlas::new(site.clone());
        map.store = Some(Store::open(site.clone(), &path, 7, 42, 1)?);
        Ok(map)
    };
    let key = [48, -2];
    let mut map = open()?;
    assert_eq!(map.refine([key]), 1);
    let leaf = &mut map.leaves[0];
    for (i, change) in [(0, -0.125), (1, 0.125)] {
        leaf.data[i].layer.bed += change;
        leaf.data[i].sync();
    }
    map.patches[0].altered = true;
    map.flush()?;
    drop(map);
    for visit in 0..2 {
        let mut map = open()?;
        let writer = map.store.as_ref().unwrap().writer.clone();
        let gate = writer.disk.lock().unwrap();
        assert_eq!(map.refine([key]), 1);
        let bed = map.leaves[0].data[0].layer.bed;
        if visit == 0 {
            // A second cut in this leaf while the first one is on disk.
            let leaf = &mut map.leaves[0];
            for (i, change) in [(4, -0.0625), (5, 0.0625)] {
                leaf.data[i].layer.bed += change;
                leaf.data[i].sync();
            }
            leaf.touch(map.serial);
            map.hand_up(0);
            let [x, z] = map.split.host(key);
            map.activate_around(Location::at_cell((x + 5) * 16, z * 16));
            assert!(map.leaf_ids.contains_key(&key));
        }
        drop(gate);
        map.flush()?;
        let leaf = &map.leaves[map.leaf_ids[&key]];
        assert!((leaf.data[0].layer.bed - bed + 0.125).abs() < 1e-4);
        assert!((leaf.data[4].layer.bed - bed + 0.0625).abs() < 1e-4);
    }
    Ok(())
}

#[test]
fn a_coasting_current_survives_a_cancelled_visit_during_a_read() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
        height: -1.,
        water_level: Some(0.),
        ..Default::default()
    }));
    let key = [40, 0];
    let at = Location::at_cell(key[0] * SIDE as i128, 0);
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site, &dir.path().join("lake"), 7, 42, 1)?);
    map.exact_retirement = true;
    let k = map.ensure(key, 0);
    let t = &mut map.patches[k];
    for c in &mut t.data {
        c.env.water.vx = 0.04;
    }
    t.pace.trail.free = true;
    t.calm = Patch::AWAKE;
    t.touch_water(1, CellMask::ALL);
    map.activate_around(Location::ZERO);
    assert!(map.drifts.get(&key).is_some());
    map.flush()?;
    let writer = map.store.as_ref().unwrap().writer.clone();
    writer.state.lock().unwrap().recent.clear();
    let gate = writer.disk.lock().unwrap();
    map.set_centres(&[at]);
    map.activate_around(Location::ZERO);
    assert!(map.store.as_ref().unwrap().reads.active.contains_key(&key));
    map.set_centres(&[]);
    map.activate_around(Location::ZERO);
    drop(gate);
    map.flush()?;
    let k = map.ensure(key, 0);
    assert!((map.patches[k].data[0].env.water.vx - 0.04).abs() < 1e-12);
    Ok(())
}

#[test]
fn clean_reads_leave_the_window_even_if_the_disk_stops() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(
        site.clone(),
        &dir.path().join("travel"),
        7,
        42,
        1,
    )?);
    let mut patch = Patch::new([0, 0], &site, 0);
    patch.data[19].layer.rut = 0.01;
    let archive = Archive::exact(&mut patch);
    map.sleep_tiles((0..96).map(|i| ([i, 0], archive.clone())).collect(), false);
    map.flush()?;
    let writer = map.store.as_ref().unwrap().writer.clone();
    writer.state.lock().unwrap().recent.clear();
    let gate = writer.disk.lock().unwrap();
    for sky in [false, true] {
        if sky {
            use oxel_sky::{Planet, Sky, Spell, Stations};
            let sky = Sky::new(
                Planet::earth(),
                Default::default(),
                0.,
                Spell::fair(0., 18.),
            );
            map.begin_weather(Stations::new(&sky, [0., 1.]).first().clone());
        }
        for i in (0..96).step_by(6) {
            map.activate_around(Location::at_cell(16 * i, 0));
            let store = map.store.as_ref().unwrap();
            assert!(store.reads.active.len() <= 19);
            assert!(map.patches.len() <= 361);
            assert!(writer.state.lock().unwrap().pending.is_empty());
        }
    }
    drop(gate);
    Ok(())
}

#[test]
fn observer_and_replacement_survive_a_cold_promotion() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("observer");
    let make = || crate::Domain::new_empty(|_: [f64; 2]| crate::Column::default());
    let at = Location::at_cell(1600, 0);
    let adjacent = add(at.cell, 1, 0);
    let mut w = make();
    w.open_store(&path, 1, 42, 1)?;
    let dry = w.physics_cell(at.cell);
    let mut wet = dry;
    wet.env.water.depth = 0.5;
    assert!(w.replace_cells(&[(at.cell, wet), (adjacent, wet)]));
    drop(w);

    let mut w = make();
    w.open_store(&path, 1, 42, 1)?;
    let map = &mut w.bed.map;
    let writer = map.store.as_ref().unwrap().writer.clone();
    let gate = writer.disk.lock().unwrap();
    map.activate(Location::ZERO, at);
    map.activate(Location::at_cell(32, 0), at);
    assert!(
        map.store
            .as_ref()
            .unwrap()
            .reads
            .active
            .contains_key(&tile(at.cell))
    );
    assert!(w.replace_cells(&[(at.cell, dry)]));
    let cursor = w.visit_edits(0, |_, _| {});
    drop(gate);
    w.flush_store()?;
    let mut seen = None;
    w.visit_edits(cursor, |k, c| {
        if k == adjacent {
            seen = Some(c)
        }
    });
    assert_eq!(seen, Some(wet));
    assert_eq!(w.physics_cell(at.cell), dry);
    drop(w);
    drop(writer);
    let mut w = make();
    w.open_store(&path, 1, 42, 1)?;
    w.bed.map.ensure(tile(at.cell), 0);
    w.flush_store()?;
    assert_eq!(w.physics_cell(at.cell), dry);
    assert_eq!(w.physics_cell(adjacent), wet);
    Ok(())
}

#[test]
fn a_cut_during_loading_keeps_the_slope_across_a_late_neighbour() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slope");
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
    let open = || -> io::Result<Atlas> {
        let mut map = Atlas::new(site.clone());
        map.store = Some(Store::open(site.clone(), &path, 7, 42, 1)?);
        Ok(map)
    };
    let mut map = open()?;
    let mut ramp = Vec::new();
    for x in [0, 1] {
        let key = [x, 0];
        let mut t = Patch::new(key, &site, 0);
        for (i, c) in t.data.iter_mut().enumerate() {
            c.layer.bed = (x as usize * SIDE + i % SIDE) as f64 / 8.;
            c.sync();
        }
        ramp.push((key, Archive::exact(&mut t)));
    }
    map.sleep_tiles(ramp, false);
    map.flush()?;
    drop(map);
    let mut map = open()?;
    let key = [1, 0];
    let writer = map.store.as_ref().unwrap().writer.clone();
    let gate = writer.disk.lock().unwrap();
    assert_eq!(map.refine([key]), 1);
    let leaf = &mut map.leaves[0];
    for (i, change) in [(0, -0.125), (1, 0.125)] {
        leaf.data[i].layer.bed += change;
        leaf.data[i].sync();
    }
    leaf.touch(map.serial);
    map.hand_up(0);
    drop(gate);
    map.flush()?;
    let interior = map.leaves[0].data[4].layer.bed;
    assert!((interior - (10. - 0.25) / 8.).abs() < 1e-8);
    map.ensure([1, 0], 0);
    map.flush()?;
    let data = &map.leaves[0].data;
    assert!((data[14].layer.bed - (15. - 0.25) / 8.).abs() < 1e-8);
    assert!((data[0].layer.bed - (8. - 0.25) / 8. + 0.125).abs() < 1e-8);
    Ok(())
}

#[test]
fn a_flood_keeps_crossing_a_guard_when_the_last_donor_sleeps() -> io::Result<()> {
    use crate::{Column, Domain, LONGEST_TICK};
    let dir = tempfile::tempdir()?;
    let mut world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: if (0. ..4. * TILE).contains(&x) && (0. ..TILE).contains(&z) {
            0.
        } else {
            2.
        },
        hardness: 1.,
        ..Default::default()
    });
    world.open_store(dir.path().join("channel"), 7, 42, 1)?;
    // A pulse has just entered the first half of a previously dry
    // receiver. Its upstream neighbour no longer requests this guard.
    let map = &mut world.bed.map;
    let key = [0, 0];
    let k = map.ensure(key, 0);
    let t = &mut map.patches[k];
    for row in t.data.chunks_mut(SIDE) {
        for c in &mut row[..SIDE / 2] {
            c.env.water.depth = 0.25;
            c.env.water.vx = 1.;
        }
    }
    t.wet = true;
    t.front = TILE / 2.;
    t.touch_water(1, CellMask::ALL);
    let volume = world.inventory().water_equivalent_m3();
    let away = Location::new(300., 0., 0.);
    let gauge = Location::new(2.5 * TILE, 0., 0.5 * TILE);
    assert_eq!(world.sample(gauge).liquid, 0.);
    world.step_empty(LONGEST_TICK, away);
    assert!(world.active_pitch(Location::ZERO).is_some());
    let mut passed = false;
    for _ in 1..75 {
        world.step_empty(LONGEST_TICK, away);
        passed |= world.sample(gauge).liquid > 0.01;
    }
    assert!(passed, "the pulse stopped when its donor left");
    assert!((world.inventory().water_equivalent_m3() - volume).abs() < 1e-10);
    world.close_store()
}

#[test]
fn a_cold_shore_keeps_its_level_while_the_reader_is_busy() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slope");
    let site = Site::new(Arc::new(|[x, _]: [f64; 2]| crate::Column {
        height: 0.1 * x,
        hardness: 1.,
        ..Default::default()
    }));
    let key = [-1, 0];
    let mut t = Patch::new(key, &site, 0);
    for cell in &mut t.data {
        let w = &mut cell.env.water;
        w.depth = (-0.06 - w.bed).max(0.);
        w.cargo[5] = w.depth / 8.;
    }
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site.clone(), &path, 7, 42, 1)?);
    map.sleep_tiles(vec![(key, Archive::exact(&mut t))], false);
    map.flush()?;
    drop(map);
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site, &path, 7, 42, 1)?);
    let writer = map.store.as_ref().unwrap().writer.clone();
    let gate = writer.disk.lock().unwrap();
    let check = |map: &Atlas| {
        for (i, c) in t.data.iter().enumerate() {
            let w = map.full(t.point(i).cell).env.water;
            let expected = &c.env.water;
            assert!((w.depth - expected.depth).abs() < 1e-12, "cell {i}: {w:?}");
            assert!((w.cargo[5] - expected.cargo[5]).abs() < 1e-12);
        }
    };
    check(&map);
    let k = map.ensure(key, 0);
    check(&map);
    // An edit while loading is relative to that same sloping preview.
    map.patches[k].data[0].env.water.depth += 0.02;
    map.patches[k].touch_cell(map.serial, 0);
    drop(gate);
    map.flush()?;
    let actual = &map.patches[k].data;
    assert!((actual[0].env.water.depth - t.data[0].env.water.depth - 0.02).abs() < 1e-12);
    assert_eq!(actual[1..], t.data[1..]);
    Ok(())
}

#[test]
fn closing_a_busy_slot_takes_the_last_snapshot_once() {
    let closing = AtomicBool::new(true);
    let (sender, rx) = mpsc::channel();
    let (done, _) = mpsc::channel();
    sender.send(Work::Dirty).expect("previous tick");
    sender.send(Work::Dirty).expect("last frame");
    sender.send(Work::Flush(done)).expect("final flush");
    assert!(matches!(
        next_work(&rx, None, &closing),
        Some(Work::Flush(_))
    ));
    // If loading the last sheets failed, there is no final flush. The
    // original signal must still cover the queued edits on disconnection.
    sender.send(Work::Dirty).expect("pending frame");
    drop(sender);
    assert!(matches!(next_work(&rx, None, &closing), Some(Work::Dirty)));
    assert!(next_work(&rx, None, &closing).is_none());
}

#[test]
fn busy_writer_defers_live_captures_until_ready_or_retirement() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paced");
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
        water_level: Some(1.),
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    }));
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site.clone(), &path, 3, 2, 1)?);
    let writer = map.store.as_ref().unwrap().writer.clone();
    let gate = writer.disk.lock().unwrap();

    let left = [-1, 0];
    let right = [0, 0];
    let slot = map.ensure(right, 0);
    let mut donor = Patch::new(left, &site, 0);
    let mut recipient = site.tile(right)[0];

    // First live cut captures into pending because the writer is idle.
    map.patches[slot].data[1].layer.bed -= 0.05;
    map.patches[slot].data[1].sync();
    map.patches[slot].touch_cell(1, 1);
    map.sleep_tiles(vec![], true);
    assert_eq!(map.store.as_ref().unwrap().stats.merged, 0);

    // Twenty further live edits while the writer is stalled must defer rather
    // than repeatedly cloning and overwriting pending.
    for step in 2..=21 {
        map.patches[slot].data[1].layer.bed -= 0.005;
        map.patches[slot].data[1].sync();
        map.patches[slot].touch_cell(step, 1);
        map.sleep_tiles(vec![], true);
    }
    assert_eq!(map.store.as_ref().unwrap().stats.merged, 0);
    assert!(map.store.as_ref().unwrap().deferred_live);

    // Retiring a donor tile that transferred stock to the live recipient must
    // still capture both sides immediately so they publish in one root.
    donor.data[15].env.water.depth -= 1. / 32.;
    donor.data[15].layer.soil[1] -= 1. / 64.;
    donor.data[15].sync();
    recipient.env.water.depth += 1. / 32.;
    recipient.layer.soil[1] += 1. / 64.;
    recipient.sync();
    map.patches[slot].data[0] = recipient;
    map.patches[slot].touch_cell(22, 0);
    map.sleep_tiles(vec![(left, Archive::exact(&mut donor))], false);
    assert!(!map.store.as_ref().unwrap().deferred_live);
    assert_eq!(map.store.as_ref().unwrap().stats.merged, 1);

    let expected_bed = map.patches[slot].data[1].layer.bed;
    drop(gate);
    map.store.as_ref().unwrap().flush()?;
    let head = writer.db.head()?;
    assert_eq!(head.version, 1);
    let saved_left = bands::decode(&site, left, writer.db.read_cube(head.root, address(left))?)?;
    let saved_right = bands::decode(
        &site,
        right,
        writer.db.read_cube(head.root, address(right))?,
    )?;
    assert_eq!(
        saved_left
            .archive
            .as_ref()
            .unwrap()
            .exact
            .as_ref()
            .unwrap()
            .data[15],
        donor.data[15]
    );
    assert_eq!(
        saved_right
            .archive
            .as_ref()
            .unwrap()
            .exact
            .as_ref()
            .unwrap()
            .data[0],
        recipient
    );
    assert_eq!(
        saved_right
            .archive
            .as_ref()
            .unwrap()
            .exact
            .as_ref()
            .unwrap()
            .data[1]
            .layer
            .bed,
        expected_bed
    );

    // A deferred edit made during a cooldown is still captured as soon as the
    // writer becomes ready even without further movement, and at forced close.
    {
        let mut state = writer.state.lock().unwrap();
        state.next_due = Some(Instant::now() + Duration::from_secs(60));
    }
    map.patches[slot].data[2].layer.bed -= 0.25;
    map.patches[slot].data[2].sync();
    map.patches[slot].touch_cell(23, 2);
    map.sleep_tiles(vec![], true);
    assert!(map.store.as_ref().unwrap().deferred_live);
    // Once the cooldown expires, a non-moving tick flushes the deferred capture.
    {
        let mut state = writer.state.lock().unwrap();
        state.next_due = Some(Instant::now());
    }
    map.sleep_tiles(vec![], false);
    assert!(!map.store.as_ref().unwrap().deferred_live);
    map.store.as_ref().unwrap().flush()?;
    let after_stop = writer.db.head()?;
    assert_eq!(after_stop.version, 2);
    let saved_after = bands::decode(
        &site,
        right,
        writer.db.read_cube(after_stop.root, address(right))?,
    )?;
    assert_eq!(
        saved_after
            .archive
            .as_ref()
            .unwrap()
            .exact
            .as_ref()
            .unwrap()
            .data[2]
            .layer
            .bed,
        map.patches[slot].data[2].layer.bed
    );

    // Forced close during an active cooldown never loses a deferred edit.
    {
        let mut state = writer.state.lock().unwrap();
        state.next_due = Some(Instant::now() + Duration::from_secs(60));
    }
    map.patches[slot].data[3].layer.bed -= 0.375;
    map.patches[slot].data[3].sync();
    map.patches[slot].touch_cell(24, 3);
    let final_bed = map.patches[slot].data[3].layer.bed;
    map.sleep_tiles(vec![], true);
    assert!(map.store.as_ref().unwrap().deferred_live);
    drop(writer);
    map.finish_store();
    drop(map);

    let reopened = Store::open(site, &path, 3, 2, 1)?;
    let restored = reopened.read(right)?.expect("saved before close");
    assert_eq!(
        restored
            .archive
            .as_ref()
            .unwrap()
            .exact
            .as_ref()
            .unwrap()
            .data[3]
            .layer
            .bed,
        final_bed
    );
    Ok(())
}
