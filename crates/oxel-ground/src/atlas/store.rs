//! The atlas owns hot patches. Each dirty tile has one pending copy until
//! the writer publishes its revision. A single wake can cover many changes.
use super::*;
use crate::{checkpoint::invalid, workers};
use oxel_chunks::{Address, Band, Edit, WorldStore};
use std::{
    collections::{BTreeSet, VecDeque},
    io,
    path::Path,
    sync::{
        MutexGuard, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
mod balance;
mod bands;
mod clouds;
mod far;
mod pump;
mod slot;
#[cfg(test)]
pub(crate) mod tests;
pub use bands::{GroundQuantity, SheetBands};
pub(super) use far::Page as PreviewPage;
pub(crate) use far::{Active, quarter};
pub use pump::{Loading, REVEAL_S};

pub(super) fn preview_page(
    page: &PreviewPage,
    site: &Site,
    key: Key,
) -> (Arc<Archive>, Vec<GroundCell>) {
    page.get()
        .expect("published far overview")
        .preview(site, key)
}

#[derive(Clone, Default)]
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
    /// The index lists it, but the disk has nothing for it.
    fn is_missing(&self) -> bool {
        self.archive.is_none() && self.prints.is_none()
    }

    fn difference(&self) -> crate::Inventory {
        let archive = self.archive.as_ref();
        archive.map_or_else(Default::default, |a| a.difference())
    }

    fn memory_bytes(&self) -> usize {
        size_of::<Self>()
            + self.archive.as_ref().map_or(0, |a| a.memory_bytes())
            + self.reliefs.memory_bytes()
            + self.fine.as_ref().map_or(0, |f| f.memory_bytes())
            + self.prints.as_ref().map_or(0, |p| p.memory_bytes())
    }
}

// The tick captures neighbours and shares fine columns. Reconstruction
// and quantisation run on the writer, or on an early wake, which cannot
// wait for an encoder that might be blocked on disk.
#[derive(Clone, Default)]
struct Shapes {
    stored: leaf::Reliefs,
    live: Arc<[(Key, leaf::Slope)]>,
}

impl Shapes {
    fn memory_bytes(&self) -> usize {
        let stored = self.stored.values().map(|r| r.memory_bytes());
        let live = self.live.iter().map(|(_, s)| s.memory_bytes());
        stored.chain(live).map(|n| size_of::<Key>() + n).sum()
    }

    fn resolve(&self) -> BTreeMap<Key, Arc<leaf::Relief>> {
        let mut result = BTreeMap::clone(&self.stored);
        let live = self.live.iter();
        result.extend(live.filter_map(|(k, slope)| Some((*k, Arc::new(slope.relief(*k)?)))));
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

impl FineBox {
    fn memory_bytes(&self) -> usize {
        let leaves = self.leaves.values();
        let leaf = |(cells, rubble): &(Shared<Vec<GroundCell>>, Rubble)| {
            size_of::<Key>() + size_of_val(&***cells) + rubble.memory_bytes()
        };
        size_of::<Self>() + leaves.map(leaf).sum::<usize>()
    }
}

// Metadata for the whole world. Ground tiles are at height zero. Previous
// readers already skip this address when looking for changed terrain.
// PRINTS (step 2) holds the print clock, one time/rain pair for the world.
// WORLD_RECORD (step 4) holds a little-endian version followed by opaque
// bytes owned by the application. Both use the existing metadata quantity
// so opening a slot does not require changing its immutable schema.
const WORLD_METADATA: Address = Address::flat(0, [0, 0, 1]);
const WORLD_RECORD: Band = Band {
    quantity: 0,
    step: 4,
};
/// Tiles kept after they were read or written.
const CACHE: usize = 8;
const PAGE_CACHE_BYTES: usize = 4 * 1024 * 1024;
const SLOT_INTERVAL: Duration = Duration::from_secs(1);
// Generated columns kept for comparison across successive edits.
const ORIGINAL_BYTES: usize = 96 << 20;
// Merge this much new staged ground while the writer is busy.
const STAGED_BYTES: usize = 32 << 20;
// Hard cap on uncommitted staged + pending bytes before a tick may wait
// for the disk. At 60–80 km/h on the Divide (~25 retiring tiles/s × ~72 KiB
// ≈ 108–180 MiB/min), 512 MiB absorbs 3–5 minutes of a stalled disk.
const HARD_PENDING_BYTES: usize = 512 << 20;

/// Sheets with the memory they hold.
#[derive(Default)]
struct Sheets {
    tiles: KeyMap<Tile>,
    bytes: usize,
}

impl Sheets {
    fn put(&mut self, key: Key, tile: Tile) -> Option<Tile> {
        self.bytes = self.with([(&key, &tile)]);
        self.tiles.insert(key, tile)
    }

    /// The memory with these too. One that replaces another is charged alone.
    fn with<'a>(&self, tiles: impl IntoIterator<Item = (&'a Key, &'a Tile)>) -> usize {
        tiles.into_iter().fold(self.bytes, |bytes, (k, t)| {
            bytes + t.memory_bytes() - self.tiles.get(k).map_or(0, Tile::memory_bytes)
        })
    }
}

/// What the next root gets beside its sheets.
#[derive(Default)]
struct Outbox {
    ledger: balance::Transfer,
    clock: Option<[f64; 2]>,
    air: Option<clouds::Snapshot>,
    record: Option<Vec<u8>>,
}

impl Outbox {
    fn is_empty(&self) -> bool {
        self.clock.is_none() && self.air.is_none() && self.record.is_none()
    }
}

#[derive(Default)]
struct State {
    pending: Sheets,
    out: Outbox,
    recent: VecDeque<(Key, Tile)>,
    error: Option<String>,
    busy: bool,
    next_due: Option<Instant>,
}

impl State {
    fn find(&self, key: Key) -> Option<&Tile> {
        let recent = self.recent.iter().find(|(k, _)| *k == key);
        let pending = self.pending.tiles.get(&key);
        pending.or(recent.map(|(_, t)| t))
    }

    fn remember(&mut self, key: Key, tile: &Tile) {
        self.recent.retain(|(k, _)| *k != key);
        if self.recent.len() == CACHE {
            self.recent.pop_front();
        }
        self.recent.push_back((key, tile.clone()));
    }

    fn fail(&mut self, error: impl std::fmt::Display) {
        if self.error.is_none() {
            eprintln!("Ground store stopped writing: {error}");
            (self.out.air, self.out.record) = (None, None);
            self.error = Some(error.to_string());
        }
    }

    fn check(&self) -> io::Result<()> {
        let error = self.error.clone().map(io::Error::other);
        error.map_or(Ok(()), Err)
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
    while matches!(job, Work::Dirty)
        && let Some(wait) = after.and_then(|due| due.checked_duration_since(Instant::now()))
        && let Ok(next) = rx.recv_timeout(wait)
    {
        job = next;
    }
    // A slot that is leaving will send the final live sheets and a flush.
    // If the last read fails, disconnection still delivers pending edits.
    while closing.load(Relaxed)
        && matches!(job, Work::Dirty)
        && let Ok(next) = rx.recv()
    {
        job = next;
    }
    Some(job)
}

struct Writer {
    #[cfg(test)]
    disk: Mutex<()>,
    #[cfg(test)]
    deliver: Mutex<Option<pump::Deliver>>,
    db: WorldStore,
    cloud_band: Band,
    site: Site,
    state: Mutex<State>,
    closing: AtomicBool,
}

/// What the writer keeps from one root to the next.
#[derive(Default)]
struct Writing {
    originals: KeyMap<Box<bands::Original>>,
    bytes: usize,
    /// Whether those outside of the batch have been let go for this root.
    pruned: bool,
    space: slot::Space,
    clouds: clouds::Cursor,
}

impl Writing {
    fn encode(
        &mut self,
        site: &Site,
        dirty: &[(Key, Tile)],
        (key, tile): &(Key, Tile),
    ) -> io::Result<bands::Bands> {
        if tile.archive.is_none() {
            return bands::scuff(tile);
        }
        if let Some(base) = self.originals.get(key) {
            return bands::encode(base, tile);
        }
        let base = bands::Original::new(&site.tile(*key));
        let saved = bands::encode(&base, tile)?;
        // A long active batch can still leave plenty of room for the
        // sleeping part of a trail.
        if !self.pruned && self.bytes + base.bytes() > ORIGINAL_BYTES {
            self.pruned = true;
            let hot = |k: &Key| dirty.binary_search_by_key(k, |(key, _)| *key).is_ok();
            self.originals.retain(|k, _| hot(k));
            self.bytes = self.originals.values().map(|o| o.bytes()).sum();
        }
        if self.bytes + base.bytes() <= ORIGINAL_BYTES {
            self.bytes += base.bytes();
            self.originals.insert(*key, Box::new(base));
        }
        Ok(saved)
    }
}

/// Sheets, shapes of leaves and prints of everything that is not resident.
type Asleep = (
    Places<Arc<Archive>>,
    leaf::Reliefs,
    Vec<(Key, crate::imprint::Saved)>,
);

/// New bytes for a band, or none to take it away.
type Change = (Address, Band, Option<Vec<u8>>);

fn address([x, z]: Key) -> Address {
    Address::flat(0, [x, z, 0])
}

impl Writer {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("store lock")
    }

    fn first(&self) -> io::Result<oxel_chunks::Commit> {
        let first = self.db.at(0)?;
        first.ok_or_else(|| invalid("missing first world commit"))
    }

    fn load(&self, key: Key) -> io::Result<Tile> {
        let data = self.db.read_head_cube(address(key))?;
        if data.is_empty() {
            return Ok(Tile::default());
        }
        bands::decode(&self.site, key, data).map(|(tile, _)| tile)
    }

    fn prefixes(
        &self,
        root: oxel_chunks::Digest,
        stop: &AtomicBool,
    ) -> io::Result<Vec<(Key, bands::Bands)>> {
        let mut entries = Vec::new();
        let ground = |a: Address| {
            check_open(stop)?;
            let [x, z, _] = a.ijh();
            if clouds::owns(a) || a == WORLD_METADATA {
                Ok(false)
            } else if a == address([x, z]) {
                Ok(true)
            } else {
                Err(invalid("foreign ground tile"))
            }
        };
        let start = self.first()?.root;
        self.db
            .walk_prefixes(start, root, far::BAND.step, ground, |a, prefix| {
                let [x, z, _] = a.ijh();
                entries.push(([x, z], prefix));
                Ok(())
            })?;
        entries.sort_unstable_by_key(|(k, _)| *k);
        Ok(entries)
    }

    fn commit(&self, dirty: &[(Key, Tile)], out: Outbox, work: &mut Writing) -> io::Result<()> {
        let parent = self.db.head()?;
        let sources = out.ledger.supplies();
        work.pruned = false;
        let mut edits: Vec<Change> = Vec::new();
        for row in dirty {
            let (at, new) = (address(row.0), work.encode(&self.site, dirty, row)?);
            let old = self.db.read_cube(parent.root, at)?;
            let gone = old.keys().filter(|b| !new.contains_key(b)).copied();
            let gone: Vec<_> = gone.collect();
            let fresh = new.into_iter().filter(|(band, v)| old.get(band) != Some(v));
            edits.extend(fresh.map(|(band, v)| (at, band, Some(v))));
            edits.extend(gone.into_iter().map(|band| (at, band, None)));
        }
        if let Some(stamp) = out.clock {
            let bytes = postcard::to_allocvec(&stamp).map_err(invalid)?;
            edits.push((WORLD_METADATA, bands::PRINTS, Some(bytes)));
        }
        if let Some(bytes) = out.record {
            edits.push((WORLD_METADATA, WORLD_RECORD, Some(bytes)));
        }
        let clouds = out
            .air
            .map(|air| self.cloud_edits(parent.root, &work.clouds, air, &mut edits))
            .transpose()?;
        if !edits.is_empty() || !sources.is_empty() {
            let edits: Vec<_> = edits
                .iter()
                .map(|(address, band, values)| Edit {
                    address: *address,
                    band: *band,
                    values: values.as_deref(),
                })
                .collect();
            let root = self.db.prepare(parent, &edits, &sources)?;
            let closing = self.closing.load(Relaxed);
            work.space
                .make_room(&self.db, parent.version, root.bytes(), closing)?;
            self.db.publish(root)?;
        }
        if let Some(next) = clouds {
            work.clouds = next;
        }
        Ok(())
    }

    fn run(&self, rx: mpsc::Receiver<Work>) {
        let mut work = Writing::default();
        let mut after = None;
        let idle = |space: &mut slot::Space| {
            if let Err(error) = space.idle(&self.db) {
                self.state().fail(error);
            }
        };
        while let Some(job) = next_work(&rx, after, &self.closing) {
            #[cfg(test)]
            let _gate = self.disk.lock().expect("disk gate");
            if matches!(job, Work::Attached) {
                idle(&mut work.space);
            }
            // A signal covers all current dirty keys. Another change while
            // this snapshot is being written leaves its own signal behind.
            let (mut dirty, mut out) = (Vec::new(), Outbox::default());
            {
                let mut state = self.state();
                if state.error.is_none() {
                    dirty.extend(state.pending.tiles.iter().map(|(&k, t)| (k, t.clone())));
                    out = std::mem::take(&mut state.out);
                }
                state.busy = !dirty.is_empty() || !out.is_empty();
                if state.busy && self.db.capacity().is_some() {
                    after = Some(Instant::now() + SLOT_INTERVAL);
                    state.next_due = after;
                }
            }
            if !dirty.is_empty() || !out.is_empty() {
                dirty.sort_unstable_by_key(|(k, _)| *k);
                let result = self.commit(&dirty, out, &mut work);
                let mut state = self.state();
                state.busy = false;
                if let Err(error) = result {
                    (after, state.next_due) = (None, None);
                    state.fail(error);
                } else {
                    for (key, tile) in &dirty {
                        let pending = &mut state.pending;
                        let same = |t: &Tile| Arc::ptr_eq(&t.page, &tile.page);
                        if pending.tiles.get(key).is_some_and(same) {
                            pending.tiles.remove(key);
                            pending.bytes -= tile.memory_bytes();
                            state.remember(*key, tile);
                        }
                    }
                }
            }
            if let Work::Flush(done) = job {
                let _ = done.send(());
            } else if after.is_some_and(|due| Instant::now() < due) && !self.closing.load(Relaxed) {
                idle(&mut work.space);
            }
        }
    }
}

// Edits include changes too small to draw, seepage and changes handed
// up from a leaf even when its mean did not move. A leaf can also open
// or close without changing that mean.
type Revision = (u64, u64, usize, Option<(u64, u64)>, CellMask);

fn revision(t: &Patch) -> Revision {
    let weather = t.sky.as_ref().and_then(Since::revision);
    (t.edits, t.stamp, t.level, weather, t.covered)
}

pub(super) struct Store {
    writer: Arc<Writer>,
    close_error: Option<Box<dyn FnOnce(io::Error) + Send + Sync>>,
    tx: Option<mpsc::SyncSender<Work>>,
    task: Option<thread::JoinHandle<()>>,
    far: far::Index<far::Page>,
    scuffs: BTreeSet<Key>,
    air: clouds::Air,
    record: Option<Vec<u8>>,
    /// A step can both lift soil and retire its tile before the caller
    /// has the matching state. Hold publication through that interval.
    in_record_frame: bool,
    clock: Option<[f64; 2]>,
    // Sheets that left while a dirty neighbour was waiting for its detail
    // or while the writer was busy or inside `SLOT_INTERVAL`.
    // They can be read immediately, but publish together with live neighbours.
    staged: Sheets,
    // A replacement can hide a gain followed by a loss, or vice versa.
    staged_reversals: KeyMap<u16>,
    // Transfers held for a preview already triggered a merge. Only net
    // growth triggers the next one, but all bytes count at the hard limit.
    staged_at_merge: usize,
    staged_limit: usize,
    hard_limit: usize,
    warned_limit: bool,
    // A coarse preview cannot reconstruct the onset of individual drips.
    // Keep a reference to the exact sheet for the duration of its heat row.
    held: KeyMap<Tile>,
    amounts: KeyMap<balance::Amounts>,
    transfer_links: KeyMap<BTreeSet<Key>>,
    captured: KeyMap<Revision>,
    // A busy writer can become ready between steps. Work waiting for
    // saved detail is rearmed by the corresponding read instead.
    deferred_live: bool,
    pub(super) candidates: Vec<usize>,
    reads: pump::Reads,
    /// World time at which it was opened, s.
    opened: f64,
    pub(super) stats: Loading,
    waits: Arc<AtomicU64>,
    wait_ns: AtomicU64,
    #[cfg(test)]
    measurements: AtomicU64,
}

fn check_open(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Relaxed) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    Ok(())
}

/// Like [`workers::map`], until one fails or `stop` is set.
fn map_until<T: Send, R: Send>(
    items: Vec<T>,
    min_len: usize,
    stop: &AtomicBool,
    body: impl Fn(T) -> io::Result<R> + Sync,
) -> io::Result<Vec<R>> {
    let failed = AtomicBool::new(false);
    let found = workers::map(items, min_len, |item| {
        (!failed.load(Relaxed)).then(|| {
            let result = check_open(stop).and_then(|()| body(item));
            failed.fetch_or(result.is_err(), Relaxed);
            result
        })
    });
    check_open(stop)?;
    found.into_iter().flatten().collect()
}

impl Store {
    fn from_db(
        site: Site,
        db: WorldStore,
        cloud_band: Band,
        stop: &AtomicBool,
    ) -> io::Result<Self> {
        let writer = Arc::new(Writer {
            #[cfg(test)]
            disk: Mutex::default(),
            #[cfg(test)]
            deliver: Mutex::default(),
            db,
            cloud_band,
            site,
            closing: AtomicBool::new(false),
            state: Mutex::default(),
        });
        let (mut far, mut scuffs) = (far::Index::default(), BTreeSet::new());
        let mut amounts = KeyMap::default();
        let head = writer.db.head()?;
        let clock = writer.db.read(head.root, WORLD_METADATA, bands::PRINTS)?;
        let clock = clock
            .map(|bytes| {
                let mut input = &bytes[..];
                let clock: [f64; 2] = crate::checkpoint::take(&mut input)?;
                if !input.is_empty() || !clock.into_iter().all(f64::is_finite) {
                    return Err(invalid("invalid print clock"));
                }
                Ok(clock)
            })
            .transpose()?;
        let prefixes = writer.prefixes(head.root, stop)?;
        let opened = map_until(prefixes, 8, stop, |(key, prefix)| {
            if bands::is_scuff(&prefix) {
                return Ok((key, None));
            }
            let far = far::Far::read(&writer.site, key, prefix)?;
            let counts = balance::count(&far.land.difference())?;
            Ok((key, Some((far, counts))))
        })?;
        for (key, summary) in opened {
            if let Some((summary, counts)) = summary {
                amounts.insert(key, counts);
                far.put(key, Arc::new(OnceLock::from(summary)));
            } else {
                scuffs.insert(key);
            }
        }
        // One waiting signal covers whatever changes until it is taken.
        let (tx, rx) = mpsc::sync_channel(1);
        let reads = pump::Reads::start(writer.clone())?;
        let saver = writer.clone();
        let task = thread::Builder::new()
            .name("ground saves".into())
            .spawn(move || saver.run(rx))?;
        Ok(Self {
            writer,
            close_error: None,
            tx: Some(tx),
            task: Some(task),
            far,
            scuffs,
            air: Default::default(),
            record: None,
            in_record_frame: false,
            clock,
            staged: Default::default(),
            staged_reversals: Default::default(),
            staged_at_merge: 0,
            staged_limit: STAGED_BYTES,
            hard_limit: HARD_PENDING_BYTES,
            warned_limit: false,
            held: Default::default(),
            amounts,
            transfer_links: Default::default(),
            captured: Default::default(),
            deferred_live: false,
            candidates: Vec::new(),
            reads,
            opened: f64::NEG_INFINITY,
            stats: Loading::default(),
            waits: Default::default(),
            wait_ns: Default::default(),
            #[cfg(test)]
            measurements: Default::default(),
        })
    }

    fn complete(&self, key: Key) -> bool {
        !self.reads.active.contains_key(&key)
    }

    /// Whether the slot has anything for a tile.
    fn knows(&self, key: Key) -> bool {
        self.far.get(key).is_some() || self.scuffs.contains(&key)
    }

    /// Take a missing tile off the index. Its ground stays as it was made, and the next
    /// save of it starts from there.
    fn forget(&mut self, key: Key) {
        self.far.remove(key);
        self.scuffs.remove(&key);
        self.amounts.remove(&key);
    }

    fn timed<T>(&self, work: impl FnOnce() -> T) -> T {
        let began = Instant::now();
        let result = work();
        let ns = began.elapsed().as_nanos() as u64;
        self.wait_ns.fetch_add(ns, Relaxed);
        result
    }

    /// Everything for which a caller waits on the disk goes through here.
    fn waited<T>(&self, work: impl FnOnce() -> T) -> T {
        self.waits.fetch_add(1, Relaxed);
        self.timed(work)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.timed(|| self.writer.state())
    }

    /// Memory of all that has not reached the disk.
    fn unsaved(&self) -> usize {
        self.staged.bytes + self.state().pending.bytes
    }

    /// Whether the background writer can start a new commit now without
    /// overwriting a still-pending snapshot or waiting out `SLOT_INTERVAL`.
    fn writer_ready(&self) -> bool {
        let state = self.state();
        state.error.is_some()
            || (!state.busy
                && state.pending.tiles.is_empty()
                && state.next_due.is_none_or(|due| Instant::now() >= due))
    }

    // Grading and an atomic replacement can move material beyond one face.
    // Keep those edges until the participating sheets have been published.
    fn link_transfer(&mut self, a: Key, b: Key) {
        if distance(a, b) > 1 {
            self.transfer_links.entry(a).or_default().insert(b);
            self.transfer_links.entry(b).or_default().insert(a);
        }
    }

    fn unlink_transfer(links: &mut KeyMap<BTreeSet<Key>>, key: Key) {
        for other in links.remove(&key).into_iter().flatten() {
            if let Some(peers) = links.get_mut(&other) {
                peers.remove(&key);
                if peers.is_empty() {
                    links.remove(&other);
                }
            }
        }
    }

    // The low byte marks stocks gained and the high byte marks stocks lost.
    // Swapping bytes matches a gain to a loss of the same mineral or of
    // water in any phase. Count a transfer out of a staged sheet even when
    // it still holds more than it did at the last publication.
    fn movements(&self, key: Key, stocks: &crate::Inventory) -> u16 {
        let mut was = self.amounts.get(&key).copied().unwrap_or_default();
        let staged = self.staged.tiles.get(&key).map(Tile::difference);
        let mut moves = self.staged_reversals.get(&key).copied().unwrap_or_default();
        for sheet in staged.iter().chain([stocks]) {
            let Ok(now) = balance::count(sheet) else {
                return u16::MAX;
            };
            for (i, (a, b)) in was.into_iter().zip(now).enumerate() {
                moves |= u16::from(b > a) << i | u16::from(b < a) << (i + 8);
            }
            was = now;
        }
        moves
    }

    fn warn_limit(&mut self) {
        if !std::mem::replace(&mut self.warned_limit, true) {
            eprintln!(
                "Ground store reached {:.1} MiB hard limit, waiting for disk",
                self.hard_limit as f64 / (1 << 20) as f64
            );
        }
    }

    fn wait_at_limit(&mut self) {
        self.warn_limit();
        if let Err(error) = self.flush() {
            self.state().fail(error);
        }
    }

    fn stage(&mut self, tiles: impl IntoIterator<Item = (Key, Tile)>) {
        for (key, tile) in tiles {
            self.reads.preview.remove(&key);
            if tile.archive.is_some() {
                self.scuffs.remove(&key);
                self.far.put(key, tile.page.clone());
            }
            self.staged.put(key, tile);
        }
    }

    /// A tile that is still in memory, whether on its way to the disk or from it.
    fn cached(&self, key: Key) -> Option<Tile> {
        let own = self.held.get(&key).or_else(|| self.staged.tiles.get(&key));
        own.cloned().or_else(|| self.state().find(key).cloned())
    }

    fn read(&self, key: Key) -> io::Result<Option<Tile>> {
        if let Some(tile) = self.cached(key) {
            return Ok(Some(tile));
        }
        if !self.knows(key) {
            return Ok(None);
        }
        let tile = self.waited(|| self.writer.load(key))?;
        if tile.is_missing() {
            return Ok(None);
        }
        self.state().remember(key, &tile);
        Ok(Some(tile))
    }

    fn send(&self, work: Work) -> io::Result<()> {
        let sent = self.tx.as_ref().expect("writer is live").send(work);
        sent.map_err(|_| io::Error::other("ground writer exited"))
    }

    // Keep the solver's balance independently of the writer's encoded
    // stock. Coalescing A -> B and B -> C also combines both transfers.
    fn batch(&mut self, tiles: Vec<(Key, Tile)>, frame: balance::Frame, clock: Option<[f64; 2]>) {
        if tiles.is_empty()
            && frame.is_empty()
            && !self.air.due()
            && self.record.is_none()
            && clock.is_none()
            && (self.staged.tiles.is_empty() || self.unsaved() < self.hard_limit)
        {
            return;
        }
        let mut batch = std::mem::take(&mut self.staged).tiles;
        batch.extend(tiles);
        // A frame excludes unpublished transfers to or from a preview.
        // Leave those retirements available to the next visit.
        if !self.reads.active.is_empty() {
            self.stage(batch.extract_if(|k, _| !frame.contains_key(k)));
        }
        // Make room before admitting a batch that would exceed the cap.
        let drain = {
            let state = self.state();
            !state.pending.tiles.is_empty()
                && state.error.is_none()
                && state.pending.with(&batch) + self.staged.bytes > self.hard_limit
        };
        if drain {
            self.wait_at_limit();
        }
        // A bad count leaves the entire frame staged against the old root.
        let whole = batch.len() == frame.len()
            && (frame.iter())
                .all(|(key, stocks)| batch.get(key).is_some_and(|t| t.difference() == *stocks));
        let mut counts = Vec::with_capacity(frame.len());
        let counted = if whole {
            frame.iter().try_for_each(|(&key, stocks)| {
                counts.push((key, balance::count(stocks)?));
                Ok(())
            })
        } else {
            Err(invalid("incomplete ground frame"))
        };
        if let Err(error) = counted {
            self.state().fail(error);
            return self.stage(batch);
        }
        let mut ledger = balance::Transfer::default();
        for (key, now) in counts {
            ledger.change(self.amounts.insert(key, now).unwrap_or_default(), now);
        }
        let mut queued = !batch.is_empty() || clock.is_some();
        for (&key, tile) in &batch {
            if tile.archive.is_some() {
                self.far.put(key, tile.page.clone());
            }
            if tile.archive.is_none() && tile.prints.is_some() {
                self.scuffs.insert(key);
            } else {
                self.scuffs.remove(&key);
            }
            Self::unlink_transfer(&mut self.transfer_links, key);
            self.staged_reversals.remove(&key);
            // A prefetch may still be reading the previous root.
            self.reads.preview.remove(&key);
        }
        self.clock = clock.or(self.clock);
        // The last owner of a replaced sheet frees it after the lock.
        let mut dropped = Vec::new();
        let writer = self.writer.clone();
        let mut state = self.timed(|| writer.state());
        state.out.ledger.include(ledger);
        state.out.clock = clock.or(state.out.clock);
        // Keep subsequent edits in memory if this disk has failed.
        let failed = state.error.is_some();
        // A notification covers the ground and wind from the same frame.
        let air = self.air.take();
        if !failed {
            queued |= air.is_some() || self.record.is_some();
            state.out.air = air.or(state.out.air.take());
            state.out.record = self.record.take().or(state.out.record.take());
        }
        for (key, tile) in batch {
            state.recent.retain(|(k, _)| *k != key);
            dropped.extend(state.pending.put(key, tile));
        }
        let bytes = state.pending.bytes + self.staged.bytes;
        drop(state);
        self.stats.merged += dropped.len() as u64;
        if failed {
            return;
        }
        // A first frame, including its live neighbours, can itself fill
        // the budget. Drain it before the simulation takes another step.
        if bytes >= self.hard_limit {
            return self.wait_at_limit();
        }
        let tx = self.tx.as_ref().expect("writer is live");
        match queued.then(|| tx.try_send(Work::Dirty)) {
            Some(Err(mpsc::TrySendError::Full(_))) => self.stats.coalesced += 1,
            Some(Err(_)) => self.state().fail("ground writer exited"),
            _ => {}
        }
    }

    /// Bring a reader to the last complete transaction. A cloud snapshot
    /// can span several reads, so its root must survive until the last one.
    fn before_read(&self) -> io::Result<()> {
        let state = self.state();
        state.check()?;
        let clean = !state.busy && state.pending.tiles.is_empty() && state.out.is_empty();
        drop(state);
        if clean { Ok(()) } else { self.flush() }
    }

    fn flush(&self) -> io::Result<()> {
        self.waited(|| {
            let (tx, rx) = mpsc::channel();
            self.send(Work::Flush(tx))?;
            rx.recv()
                .map_err(|_| io::Error::other("ground writer exited"))?;
            self.writer.state().check()
        })
    }

    pub(super) fn retain_reads(&mut self, mut keep: impl FnMut(&Key, &pump::Read) -> bool) {
        self.reads.active.retain(|key, read| {
            if keep(key, read) {
                return true;
            }
            self.deferred_live |= read.blocked_save;
            // A clean return may be reading a still-unpublished sheet.
            // Its transfer survives the visit until that sheet publishes.
            if !self.staged.tiles.contains_key(key) {
                Self::unlink_transfer(&mut self.transfer_links, *key);
            }
            // A reply may have arrived since the start of activation.
            read.report_error(&self.writer);
            false
        });
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.tx.take();
        if self.task.take().is_some_and(|task| task.join().is_err()) {
            eprintln!("Ground writer failed");
        }
    }
}

impl Atlas {
    fn attached(&mut self) -> &mut Store {
        self.store.as_mut().expect("attached")
    }

    /// Keeps the first failure for the next durability barrier.
    fn note(&mut self, result: io::Result<()>) -> bool {
        result
            .map_err(|error| self.attached().state().fail(error))
            .is_ok()
    }

    pub(super) fn finish_reads(&mut self) {
        let result = self.arrive(false);
        self.note(result);
    }

    pub(crate) fn stored(&self, key: Key) -> bool {
        let store = self.store.as_ref();
        store.is_some_and(|s| s.far.get(key).is_some())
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
        let area = (hi[0] - lo[0] + 1) * (hi[1] - lo[1] + 1);
        let occupied = if area <= (self.patches.len() + store.held.len()) as i128 {
            let here = |k: Key| self.ids.contains_key(&k) || store.held.contains_key(&k);
            (lo[0]..=hi[0]).any(|x| (lo[1]..=hi[1]).any(|z| here([x, z])))
        } else {
            let mut keys = self.ids.keys().chain(store.held.keys());
            keys.any(|key| (0..2).all(|i| (lo[i]..=hi[i]).contains(&key[i])))
        };
        !occupied
            && store.far.within(lo, hi).next().is_none()
            && !self.dormant.intersects(lo, hi)
            && !self.drifts.intersects(lo, hi)
            && (self.weather.is_some() || !self.climate.intersects(lo, hi))
    }

    pub(crate) fn archived(&self, key: Key) -> Option<Arc<Archive>> {
        self.dormant.get(&key).cloned().or_else(|| {
            let store = self.store.as_ref()?;
            let held = store.held.get(&key).and_then(|t| t.archive.clone());
            held.or_else(|| store.distant(key))
        })
    }

    fn shapes(&self, key: Key) -> Shapes {
        if self.leaf_ids.is_empty() && self.reliefs.is_empty() {
            return Shapes::default();
        }
        let mut stored = leaf::Reliefs::default();
        let mut live = Vec::new();
        let span = 1 << self.split.0;
        for i in 0..span * span {
            let k = add(key.map(|v| v << self.split.0), i % span, i / span);
            if let Some(&i) = self.leaf_ids.get(&k) {
                live.push((k, self.snapshot_shape(&self.leaves[i])));
            } else if let Some(shape) = self.reliefs.get(&k) {
                stored.insert(k, shape.clone());
            }
        }
        let live = live.into();
        Shapes { stored, live }
    }

    /// Take what belongs to a sheet that leaves.
    fn retire(&mut self, key: Key, archive: Arc<Archive>) -> Tile {
        let reliefs = self.shapes(key);
        for k in reliefs.stored.keys() {
            self.reliefs.remove(k);
        }
        Tile {
            // A whole default sheet would take memory only to be thrown away.
            page: Default::default(),
            archive: Some(archive),
            reliefs,
            fine: None,
            prints: self.imprints.capture(key),
        }
    }

    // The sky can trigger a save between movement passes. Visit all
    // patches then, including ground altered since the last move.
    fn sleep_tiles(&mut self, tiles: Vec<(Key, Arc<Archive>)>, moved: bool) {
        self.save_tiles(tiles, moved, 0..self.patches.len());
    }

    /// Publish deferred live edits or staged retirements as soon as the writer
    /// becomes ready, even if the driver stopped moving and no replan occurs.
    pub(super) fn drain_deferred(&mut self) {
        let store = self.store.as_ref();
        if store.is_some_and(|s| s.deferred_live && s.writer_ready()) {
            self.sleep_tiles(Vec::new(), false);
        }
    }

    // A wide grade pools soil across its footprint. A cut and its fill can
    // be separated by unchanged ground, with no intervening edit to follow.
    pub(crate) fn note_grade(&mut self, sheets: &BTreeSet<usize>) {
        let Some(store) = &mut self.store else { return };
        let mut first = None;
        for &i in sheets {
            let (t, key) = self.patches.get(i).map_or_else(
                || {
                    let leaf = &self.leaves[i - self.patches.len()];
                    (leaf, self.split.host(leaf.key))
                },
                |t| (t, t.key),
            );
            if t.altered && t.stamp == self.serial {
                store.link_transfer(*first.get_or_insert(key), key);
            }
        }
    }

    // A transfer can cross several sheets before the next save. Find the
    // connected edits first, including corners and still-live recipients.
    // Then follow the stocks exchanged within each set. An independent rut
    // or a puddle beside a cut can go to the writer immediately.
    fn defer_transfers(
        &mut self,
        frame: &mut balance::Frame,
        previews: &[Key],
        retiring: &KeyMap<Tile>,
    ) -> Vec<Key> {
        let store = self.store.as_mut().expect("attached");
        let mut changed: KeyMap<_> = frame
            .iter()
            .map(|(&key, stocks)| (key, (store.movements(key, stocks), false)))
            .collect();
        for &key in previews {
            let t = &self.patches[self.ids[&key]];
            let mut stocks = crate::Inventory::from_cells(&t.data, t.area());
            stocks.offset_bed(&t.baseline, -1.);
            changed.insert(key, (store.movements(key, &stocks), true));
        }
        let (mut blocking_reads, mut held_bytes) = (Vec::new(), 0);
        let (mut group, mut stack) = (Vec::new(), Vec::new());
        for &key in previews {
            stack.push(key);
            group.clear();
            while let Some(k) = stack.pop() {
                let Some((moves, preview)) = changed.remove(&k) else {
                    continue;
                };
                group.push((k, moves, preview));
                let links = store.transfer_links.get(&k).into_iter().flatten().copied();
                let around = (0..9).map(|i| add(k, i % 3 - 1, i / 3 - 1));
                stack.extend(links.chain(around).filter(|p| changed.contains_key(p)));
            }
            while let Some(i) = group.iter().position(|&(_, _, preview)| preview) {
                let (root, mut moves, _) = group.swap_remove(i);
                let (start, before) = (blocking_reads.len(), held_bytes);
                let mut hold = |k, preview| {
                    // A stock-neutral intermediate tile may publish now.
                    // Keep the two ends connected across further saves.
                    store.link_transfer(root, k);
                    if preview {
                        blocking_reads.push(k);
                    }
                    frame.remove(&k);
                    let sheet = retiring.get(&k).or_else(|| store.staged.tiles.get(&k));
                    held_bytes += sheet.map_or(0, Tile::memory_bytes);
                };
                hold(root, true);
                loop {
                    let prior = moves;
                    group.retain(|&(k, other, preview)| {
                        let apart = moves.swap_bytes() & other == 0;
                        if !apart {
                            moves |= other;
                            hold(k, preview);
                        }
                        apart
                    });
                    if prior == moves {
                        break;
                    }
                }
                if before == held_bytes {
                    blocking_reads.truncate(start);
                }
            }
        }
        if held_bytes < store.hard_limit {
            blocking_reads.clear();
        }
        blocking_reads
    }

    pub(super) fn save_tiles(
        &mut self,
        tiles: Vec<(Key, Arc<Archive>)>,
        moved: bool,
        candidates: impl Iterator<Item = usize>,
    ) {
        let Some(store) = &mut self.store else {
            for (key, archive) in tiles {
                self.dormant.insert(key, archive);
            }
            return;
        };
        // A cut stays awake for seconds. Submit changes as the driver moves
        // so the first retirement does not have to copy that entire trail.
        let air_due = store.air.due();
        let in_frame = store.in_record_frame;
        if tiles.is_empty() && (in_frame || !moved && !air_due && !store.deferred_live) {
            store.deferred_live |= moved || air_due;
            return;
        }
        let ready = store.staged.bytes >= store.hard_limit || store.writer_ready();
        if tiles.is_empty() && !ready && !air_due {
            store.deferred_live |= moved;
            return;
        }
        let start = Instant::now();
        let mut previews: Vec<_> = store
            .reads
            .active
            .iter_mut()
            .filter_map(|(&k, read)| {
                // A new impression on a cold scuff also belongs to the
                // frame, even if this read no longer has a resident patch.
                read.blocked_save |= self.imprints.dirty(k);
                let t = &self.patches[*self.ids.get(&k)?];
                let dirty = read.dirty(t) || (!read.is_physical() && t.altered);
                read.blocked_save |= dirty;
                dirty.then_some(k)
            })
            .collect();
        previews.sort_unstable();
        let batch: KeyMap<_> = tiles
            .into_iter()
            .map(|(key, archive)| (key, self.retire(key, archive)))
            .collect();
        let store = self.store.as_mut().expect("attached");
        for (key, tile) in &batch {
            store.captured.remove(key);
            // Keep both directions until publication. The replacement's
            // net change alone can have the same sign as its donor's.
            if store.staged.tiles.contains_key(key) {
                let moves = store.movements(*key, &tile.difference());
                let reversed = moves & moves.swap_bytes();
                if reversed != 0 {
                    store.staged_reversals.insert(*key, reversed);
                }
            }
            if self.climate.held(*key) {
                store.held.insert(*key, tile.clone());
            }
        }
        let held = store.record.is_some() && store.reads.active.values().any(|r| r.blocked_save);
        // Charge only the new sheet for each retiring key. If the two
        // tables together are full, merge before deciding whether to wait.
        let staged = store.staged.with(&batch);
        let room = staged + store.state().pending.bytes < store.hard_limit
            && (held || staged.saturating_sub(store.staged_at_merge) < store.staged_limit);
        if in_frame || room && (held || !ready && !air_due) {
            // A record is indivisible from its frame. Leave all live
            // revisions and the clock alone until the last missing sheet
            // arrives. Retired keys must already be available for a lookup.
            let live = store.deferred_live || moved || !batch.is_empty();
            store.deferred_live = in_frame || !held && live;
            store.stage(batch);
            if store.unsaved() >= store.hard_limit {
                store.wait_at_limit();
            }
            store.stats.save_time += start.elapsed();
            return;
        }
        if held {
            // As with transfers, only the hard memory cap can force a read
            // before the usual reveal time. Retain the frame on I/O error.
            store.warn_limit();
            let reads = store.reads.active.iter();
            let reads = reads.filter_map(|(&k, r)| r.blocked_save.then_some(k));
            let reads = reads.collect();
            let result = self.arrive_keys(reads, Instant::now());
            if !self.note(result) {
                return self.attached().stage(batch);
            }
            previews.retain(|&k| !self.attached().complete(k));
        }
        // A previously held frame can extend beyond this move's candidates.
        let mut live = if self.attached().record.is_some() {
            self.changed_live()
        } else {
            self.changed_slots(candidates)
        };
        let (frame, sheets) = loop {
            let retiring = batch.iter().map(|(k, t)| (*k, t.difference()));
            let (mut frame, sheets) = self.measure(&live, retiring);
            if previews.is_empty() || frame.is_empty() {
                break (frame, sheets);
            }
            let reads = self.defer_transfers(&mut frame, &previews, &batch);
            if reads.is_empty() || self.attached().state().error.is_some() {
                break (frame, sheets);
            }
            // A writer barrier alone cannot drain these sheets. Resolve
            // just the reads tying up staged bytes, then capture both sides.
            self.attached().warn_limit();
            drop(sheets);
            // The failed session still owns every incoming retirement.
            let result = self.arrive_keys(reads, Instant::now());
            self.note(result);
            live = self.changed_live();
            previews.retain(|&k| !self.attached().complete(k));
        };
        self.attached().deferred_live = false;
        // The neighbour receiving a retiring tile's water can still
        // be live. Publish both sheets in the same root.
        self.publish(&live, batch.into_iter().collect(), frame, sheets);
        self.attached().stats.save_time += start.elapsed();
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
        let (dormant, reliefs, _) = self.gather()?;
        Ok((dormant, reliefs))
    }

    fn gather(&self) -> io::Result<Asleep> {
        let (mut dormant, mut reliefs) = (self.dormant.clone(), self.reliefs.clone());
        let mut prints = Vec::new();
        if let Some(store) = &self.store {
            if !store.reads.active.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "finish loading ground before checkpointing",
                ));
            }
            let keys = store.far.keys().chain(store.scuffs.iter().copied());
            for key in keys.filter(|k| !self.ids.contains_key(k)) {
                let t = store.read(key)?.unwrap_or_default();
                if let Some(archive) = t.archive {
                    dormant.insert(key, archive);
                    reliefs.extend(t.reliefs.resolve());
                }
                let cold = self.imprints.stamp(key).is_none();
                prints.extend(t.prints.filter(|_| cold).map(|saved| (key, saved)));
            }
        }
        Ok((dormant, reliefs, prints))
    }

    fn changed_live(&self) -> Vec<usize> {
        self.changed_slots(0..self.patches.len())
    }

    fn changed_slots(&self, slots: impl Iterator<Item = usize>) -> Vec<usize> {
        let store = self.store.as_ref().expect("attached");
        let changed = |t: &Patch| t.altered && store.captured.get(&t.key) != Some(&revision(t));
        // A leaf stores its shape relative to the neighbouring slope.
        // Rebuild it also when a neighbour changed or just retired.
        let new_slope = |t: &Patch| {
            let mut beside = [[1, 0], [-1, 0], [0, 1], [0, -1]].into_iter();
            t.covered.any()
                && beside.any(|[x, z]| {
                    let id = self.ids.get(&add(t.key, x, z));
                    id.is_none_or(|&j| changed(&self.patches[j]))
                })
        };
        let wanted = |&i: &usize| {
            let t = &self.patches[i];
            t.altered
                && store.complete(t.key)
                && (changed(t) || new_slope(t) || self.imprints.dirty(t.key))
        };
        slots.filter(wanted).collect()
    }

    fn publish(
        &mut self,
        live: &[usize],
        mut batch: Vec<(Key, Tile)>,
        mut frame: balance::Frame,
        sheets: Vec<Tile>,
    ) {
        let store = self.store.as_mut().expect("attached");
        batch.reserve(live.len());
        for (&i, mut tile) in live.iter().zip(sheets) {
            let t = &self.patches[i];
            if frame.contains_key(&t.key) {
                tile.prints = self.imprints.capture(t.key);
                store.captured.insert(t.key, revision(t));
                batch.push((t.key, tile));
            }
        }
        // A boot can leave a mark on generated ground. A new physical
        // tile waiting for its donor also has no saved page yet. Keep its
        // prints with the transfer instead of publishing them as bare scuffs.
        let generated = |&k: &Key| {
            let altered = |&i: &usize| self.patches[i].altered;
            store.far.get(k).is_none()
                && store.complete(k)
                && !self.ids.get(&k).is_some_and(altered)
        };
        let scuffs: Vec<_> = self.imprints.dirty_tiles().filter(generated).collect();
        for key in scuffs {
            frame.insert(key, Default::default());
            let prints = self.imprints.capture(key);
            batch.push((
                key,
                Tile {
                    prints,
                    ..Default::default()
                },
            ));
        }
        let now = self.imprints.clock();
        let staged = store.staged.tiles.iter();
        let mut printed = (batch.iter().map(|(_, t)| t)).chain(
            staged
                .filter(|(k, _)| frame.contains_key(*k))
                .map(|(_, t)| t),
        );
        let ticks = store.clock.is_some() || printed.any(|t| t.prints.is_some());
        let clock = (ticks && store.clock != Some(now)).then_some(now);
        store.batch(batch, frame, clock);
        store.staged_at_merge = store.staged.bytes;
    }

    fn flush(&mut self) -> io::Result<()> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        if store.in_record_frame {
            return Err(invalid("cannot flush an unfinished world record"));
        }
        self.arrive(true)?;
        let store = self.store.as_mut().expect("attached");
        store.captured.clear();
        store.deferred_live = false;
        store.air.force();
        // A long underside can reach past the last resident tile. At
        // the barrier, merge any such mark with its actual sleeping sheet.
        let outside = |k: &Key| !self.ids.contains_key(k) && store.far.get(*k).is_some();
        let outside: Vec<_> = self.imprints.dirty_tiles().filter(outside).collect();
        let mut overhang = Vec::new();
        for key in outside {
            let Some(mut tile) = store.read(key)? else {
                store.forget(key);
                continue;
            };
            self.imprints
                .load(key, tile.prints.take(), CellMask::default());
            tile.prints = self.imprints.capture(key);
            tile.page = Default::default();
            if let Some(retained) = store.held.get_mut(&key) {
                retained.prints = tile.prints;
            } else {
                overhang.push((key, tile));
            }
        }
        // A durable slot is usable without the running simulation's
        // clock. Book the exact tail on private copies. Saving must not
        // advance the live draw order or activate a single solver face.
        let mut held: Vec<_> = store.held.iter().map(|(&k, t)| (k, t.clone())).collect();
        let (clock, serial) = (&self.climate, self.serial);
        workers::each(&mut held, 4, |_, (key, tile)| {
            tile.page = Default::default();
            let interval = clock.interval(*key);
            let archive = Arc::make_mut(tile.archive.as_mut().expect("retained snow"));
            let sheet = archive.exact.as_mut().expect("retained exact columns");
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
        self.publish_all(held);
        self.attached().flush()
    }

    /// Publish these with everything that changed.
    fn publish_all(&mut self, tiles: Vec<(Key, Tile)>) {
        let live = self.changed_live();
        let retiring = tiles.iter().map(|(k, t)| (*k, t.difference()));
        let (frame, sheets) = self.measure(&live, retiring);
        self.publish(&live, tiles, frame, sheets);
    }

    pub(crate) fn finish_store(&mut self) {
        let Some(store) = &self.store else { return };
        let slot = store.writer.db.capacity().is_some();
        store.writer.closing.store(slot, Relaxed);
        if let Err(e) = self.flush() {
            eprintln!("Could not finish saving ground: {e}");
            if let Some(report) = self.attached().close_error.take() {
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
        self.open_with(path.as_ref(), &AtomicBool::new(false), |path| {
            let (db, band) = clouds::open(path, world, seed, generator)?;
            Ok((db, band, ()))
        })
    }

    fn open_with<T>(
        &mut self,
        path: &Path,
        stop: &AtomicBool,
        open: impl FnOnce(&Path) -> io::Result<(WorldStore, Band, T)>,
    ) -> io::Result<T> {
        if self.store_enabled() {
            let kind = io::ErrorKind::AlreadyExists;
            return Err(io::Error::new(kind, "a world is open"));
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let (db, band, previous) = open(path)?;
        let store = Store::from_db(self.bed.map.site.clone(), db, band, stop)?;
        self.attach_store(store, stop)?;
        Ok(previous)
    }

    fn attach_store(&mut self, mut store: Store, stop: &AtomicBool) -> io::Result<()> {
        store.opened = self.bed.trace.time;
        let map = &mut self.bed.map;
        let (mut exact, mut deferred) = (Vec::new(), Vec::new());
        for (i, t) in map.patches.iter().enumerate() {
            if t.altered || !store.knows(t.key) {
                continue;
            }
            // A wall or a boat stood in the water there. An older record does not
            // say so, nor how much that displaced, and a trough beside a quay would
            // run over the yard behind.
            if t.level == 0 || map.site.is_fine() || store.stands(t.key) {
                exact.push((i, t.key));
            } else {
                deferred.push((t.level, t.key, i, store.far.get(t.key).cloned()));
            }
        }
        store.waits.fetch_add(exact.len() as u64, Relaxed);
        let addresses: Vec<_> = exact.iter().map(|(_, k)| address(*k)).collect();
        let db = &store.writer.db;
        let raw = db.read_head_cubes(&addresses, || check_open(stop))?;
        let rows = exact.into_iter().zip(raw);
        let (items, missing): (Vec<_>, Vec<_>) = rows.partition(|(_, bands)| !bands.is_empty());
        for ((_, key), _) in missing {
            store.forget(key);
        }
        let site = &store.writer.site;
        let mut found = map_until(items, 4, stop, |((i, key), bands)| {
            let (tile, base) = bands::decode(site, key, bands)?;
            Ok((i, tile, base))
        })?;
        for (i, tile, _) in &found {
            let t = &map.patches[*i];
            store.state().remember(t.key, tile);
            let whole = |(&k, (data, rubble)): (&Key, &(Shared<Vec<_>>, Rubble))| {
                map.split.host(k) == t.key
                    && map.leaf_ids.contains_key(&k)
                    && data.len() == SIDE * SIDE
                    && rubble.fits(SIDE * SIDE)
            };
            if let Some(fine) = &tile.fine
                && (fine.baseline != t.baseline
                    || fine.split != map.split
                    || !fine.leaves.iter().all(whole))
            {
                return Err(invalid("different fine ground in this box"));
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
        found.retain_mut(|(i, t, _)| {
            let key = map.patches[*i].key;
            map.imprints.load(key, t.prints.take(), CellMask::default());
            t.archive.is_some()
        });
        // Coarse outer tiles start from their step-eight overview and stream
        // exact bands beside the first ticks, nearest level first.
        // Ground goes before tiles that only have prints.
        deferred.sort_unstable_by_key(|(level, key, _, page)| (page.is_none(), *level, *key));
        let site = &store.writer.site;
        let previews = workers::map(deferred, 4, |(level, key, i, page)| {
            let preview = page.as_ref().map(|page| preview_page(page, site, key));
            (level, key, i, page, preview)
        });
        for (level, key, i, page, preview) in previews {
            let (archive, base) = preview.unzip();
            let joined = map.weather.is_some() && map.patches[i].active;
            let due = map.now + REVEAL_S + pump::RING_STAGGER_S * level.saturating_sub(1) as f64;
            store.defer_attach(key, archive.clone(), joined, due);
            if let Some(page) = page {
                map.imprints.preview(key);
                let tile = Tile {
                    page,
                    archive,
                    ..Default::default()
                };
                found.push((i, tile, base));
            }
        }
        if !found.is_empty() {
            map.serial += 1;
            map.geometry += 1;
            map.replan = true;
            let built = workers::map(found, 4, |(i, tile, base)| {
                let t = &map.patches[i];
                let mut next = Patch::load_with_base(
                    t.key,
                    &map.site,
                    t.level,
                    (tile.archive, base),
                    climate::Interval::default(),
                    map.weather.as_ref(),
                    t.active,
                );
                next.baseline = t.baseline;
                next.covered = t.covered;
                next.active = t.active;
                next.near = t.near;
                next.since(map.serial);
                (i, next, tile.fine, tile.reliefs.resolve())
            });
            let mut changed = KeyMap::default();
            for (i, next, fine, reliefs) in built {
                changed.insert(next.key, fine);
                map.patches[i] = next;
                map.reliefs.extend(reliefs);
            }
            for i in 0..map.leaves.len() {
                let k = map.leaves[i].key;
                if let Some(fine) = changed.get(&map.split.host(k)) {
                    let mut leaf = map.make_leaf(k);
                    if let Some((data, rubble)) = fine.as_ref().and_then(|f| f.leaves.get(&k)) {
                        (leaf.data, leaf.rubble) = (data.clone(), rubble.clone());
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
            let tile = map.retire(key, archive);
            if map.climate.held(key) {
                store.held.insert(key, tile.clone());
            }
            prior.push((key, tile));
        }
        map.exact_retirement = true;
        map.store = Some(store);
        map.serial += 1;
        if !prior.is_empty() {
            map.publish_all(prior);
        }
        self.id = Self::next_id();
        Ok(())
    }

    pub fn store_enabled(&self) -> bool {
        self.bed.map.store.is_some()
    }

    /// Run a step which may change the record and its ground together.
    /// A terrain activation inside the step may retire a tile, but it
    /// cannot publish it beside yesterday's version of the record.
    pub fn with_world_record(
        &mut self,
        step: impl FnOnce(&mut Self) -> io::Result<Option<(u32, Vec<u8>)>>,
    ) -> io::Result<()> {
        let Some(store) = &mut self.bed.map.store else {
            return step(self).map(|_| ());
        };
        if std::mem::replace(&mut store.in_record_frame, true) {
            return Err(invalid("nested world record"));
        }
        let record = step(self);
        let Some(store) = &mut self.bed.map.store else {
            return Err(invalid("world store closed during step"));
        };
        store.in_record_frame = false;
        match record {
            Err(error) => {
                store.state().fail(&error);
                return Err(error);
            }
            Ok(Some((version, bytes))) => self.save_world_record(version, &bytes),
            Ok(None) if store.deferred_live => self.bed.map.sleep_tiles(Vec::new(), true),
            Ok(None) => {}
        }
        Ok(())
    }

    /// Commit an application record with the ground. The writer coalesces
    /// successive changes while the preceding transaction is in flight.
    pub fn save_world_record(&mut self, version: u32, bytes: &[u8]) {
        let Some(store) = &mut self.bed.map.store else {
            return;
        };
        if store.state().error.is_none() {
            store.record = Some([&version.to_le_bytes(), bytes].concat());
            self.bed.map.sleep_tiles(Vec::new(), true);
        }
    }

    /// Read the application record on arrival. A failed read or invalid
    /// payload stops the writer. Both the ground and the unreadable
    /// record on disk remain at the same revision.
    pub fn load_world_record<T>(
        &mut self,
        read: impl FnOnce(&Self, u32, &[u8]) -> io::Result<T>,
    ) -> io::Result<Option<T>> {
        let Some(store) = &self.bed.map.store else {
            return Ok(None);
        };
        if store.record.is_some() {
            self.flush_store()?;
        } else {
            store.before_read()?;
        }
        let store = self.bed.map.store.as_ref().expect("attached");
        let cube = store.writer.db.read_head_cube(WORLD_METADATA);
        let result = cube.and_then(|mut cube| {
            let Some(bytes) = cube.remove(&WORLD_RECORD) else {
                return Ok(None);
            };
            let (header, body) = bytes
                .split_first_chunk()
                .ok_or_else(|| invalid("missing world record version"))?;
            read(self, u32::from_le_bytes(*header), body).map(Some)
        });
        if let Err(error) = &result {
            store.state().fail(error);
        }
        result
    }

    /// Cumulative wall time spent waiting on the ground store writer or
    /// synchronous disk reads.
    pub fn store_wait_time(&self) -> Duration {
        let store = self.bed.map.store.as_ref();
        Duration::from_nanos(store.map_or(0, |s| s.wait_ns.load(Relaxed)))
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
        let prints;
        (map.dormant, map.reliefs, prints) = map.gather()?;
        for (key, prints) in prints {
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
