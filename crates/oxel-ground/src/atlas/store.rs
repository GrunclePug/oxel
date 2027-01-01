//! The atlas owns hot patches. Each dirty tile has one pending copy until
//! the writer publishes its revision. A single wake can cover many changes.
use super::*;
use crate::checkpoint::invalid;
use oxel_chunks::{Address, Edit, WorldStore};
use std::{
    collections::BTreeSet,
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
pub use pump::{Loading, REVEAL_S};

pub(super) struct PreviewPage(far::Page);

pub(super) fn preview_page(
    page: &PreviewPage,
    site: &Site,
    key: Key,
) -> (Arc<Archive>, Vec<GroundCell>) {
    page.0
        .get()
        .expect("published far overview")
        .preview_with_base(site, key)
}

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

    fn memory_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.archive.as_ref().map_or(0, |a| a.memory_bytes())
            + self.reliefs.memory_bytes()
            + self.fine.as_ref().map_or(0, |f| f.memory_bytes())
            + self.prints.as_ref().map_or(0, |p| p.memory_bytes())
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
    fn memory_bytes(&self) -> usize {
        let stored: usize = self
            .stored
            .values()
            .map(|r| std::mem::size_of::<Key>() + r.memory_bytes())
            .sum();
        let live: usize = self
            .live
            .iter()
            .map(|(_, s)| std::mem::size_of::<Key>() + s.memory_bytes())
            .sum();
        stored + live
    }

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

impl FineBox {
    fn memory_bytes(&self) -> usize {
        let leaves: usize = self
            .leaves
            .values()
            .map(|(cells, rubble)| {
                std::mem::size_of::<Key>()
                    + cells.len() * std::mem::size_of::<GroundCell>()
                    + rubble.memory_bytes()
            })
            .sum();
        std::mem::size_of::<Self>() + leaves
    }
}

// Metadata for the whole world. Ground tiles are at height zero. Previous
// readers already skip this address when looking for changed terrain.
// PRINTS (step 2) holds the print clock, one time/rain pair for the world.
// WORLD_RECORD (step 4) holds a little-endian version followed by opaque
// bytes owned by the application. Both use the existing metadata quantity
// so opening a slot does not require changing its immutable schema.
const WORLD_METADATA: Address = Address::flat(0, [0, 0, 1]);
const WORLD_RECORD: oxel_chunks::Band = oxel_chunks::Band {
    quantity: 0,
    step: 4,
};
const QUEUE: usize = 1;
const CACHE: usize = 8;
const PAGE_CACHE_BYTES: usize = 4 * 1024 * 1024;
const SLOT_INTERVAL: Duration = Duration::from_secs(1);
// Generated columns kept for comparison across successive edits.
const ORIGINAL_BYTES: usize = 96 << 20;
// Merge this much new staged ground while the writer is busy.
const STAGED_BYTES: usize = 32 << 20;
// Hard cap on uncommitted staged + pending bytes before a tick may wait
// for the disk. At 60–80 km/h on the Divide (~25 retiring tiles/s × ~72 KiB
// ≈ 108–180 MiB/min), 512 MiB absorbs 3–5 minutes of a stalled disk
// without blocking a simulation step.
const HARD_PENDING_BYTES: usize = 512 << 20;

struct State {
    pending: KeyMap<Tile>,
    pending_bytes: usize,
    clock: Option<[f64; 2]>,
    air: Option<clouds::Snapshot>,
    record: Option<Vec<u8>>,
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

    fn fail(&mut self, error: impl std::fmt::Display) {
        if self.error.is_none() {
            eprintln!("Ground store stopped writing: {error}");
            self.air = None;
            self.record = None;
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
    #[cfg(test)]
    deliver: Mutex<Option<pump::Deliver>>,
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
    record: Option<Vec<u8>>,
}

fn address([x, z]: Key) -> Address {
    Address::flat(0, [x, z, 0])
}

impl Writer {
    fn prefixes(
        &self,
        root: oxel_chunks::Digest,
        stop: &AtomicBool,
    ) -> io::Result<Vec<(Key, bands::Bands)>> {
        let mut entries = Vec::new();
        let start = self
            .db
            .at(0)?
            .ok_or_else(|| invalid("missing first world commit"))?;
        self.db.walk_prefixes(
            start.root,
            root,
            far::BAND.step,
            |a| {
                check_open(stop)?;
                if clouds::owns(a) || a == WORLD_METADATA {
                    return Ok(false);
                }
                let [x, z, _] = a.ijh();
                if a != address([x, z]) {
                    return Err(invalid("foreign ground tile"));
                }
                Ok(true)
            },
            |a, prefix| {
                let [x, z, _] = a.ijh();
                entries.push(([x, z], prefix));
                Ok(())
            },
        )?;
        entries.sort_unstable_by_key(|(k, _)| *k);
        Ok(entries)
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
                address: WORLD_METADATA,
                band: bands::PRINTS,
                values: Some(bytes),
            });
        }
        let record = writing.record.take();
        if let Some(bytes) = &record {
            edits.push(Edit {
                address: WORLD_METADATA,
                band: WORLD_RECORD,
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
                writing.record = state.record.take().filter(|_| state.error.is_none());
                if !dirty.is_empty() || air.is_some() || clock.is_some() || writing.record.is_some()
                {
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
            if !dirty.is_empty() || air.is_some() || clock.is_some() || writing.record.is_some() {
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
                            if let Some(removed) = state.pending.remove(key) {
                                state.pending_bytes =
                                    state.pending_bytes.saturating_sub(removed.memory_bytes());
                            }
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
    staged: KeyMap<Tile>,
    // A replacement can hide a gain followed by a loss, or vice versa.
    staged_reversals: KeyMap<u16>,
    staged_bytes: usize,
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
    stats: Loading,
    waits: Arc<std::sync::atomic::AtomicU64>,
    wait_ns: std::sync::atomic::AtomicU64,
    #[cfg(test)]
    measurements: std::sync::atomic::AtomicUsize,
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
            #[cfg(test)]
            deliver: Mutex::new(None),
            db,
            cloud_band,
            site,
            closing: AtomicBool::new(false),
            state: Mutex::new(State {
                pending: KeyMap::default(),
                pending_bytes: 0,
                clock: None,
                air: None,
                record: None,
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
            .read(head.root, WORLD_METADATA, bands::PRINTS)?
            .map(|bytes| {
                let mut input = &bytes[..];
                let clock: [f64; 2] = crate::checkpoint::take(&mut input)?;
                if !input.is_empty() || !clock.into_iter().all(f64::is_finite) {
                    return Err(invalid("invalid print clock"));
                }
                Ok(clock)
            })
            .transpose()?;
        enum Opened {
            Scuff,
            Far(far::Far, balance::Amounts),
        }
        struct Prefix {
            key: Key,
            bands: Option<bands::Bands>,
            result: Option<io::Result<Opened>>,
        }
        let mut items: Vec<Prefix> = writer
            .prefixes(head.root, stop)?
            .into_iter()
            .map(|(key, bands)| Prefix {
                key,
                bands: Some(bands),
                result: None,
            })
            .collect();
        let failed = AtomicBool::new(false);
        crate::workers::each(&mut items, 8, |_, item| {
            if failed.load(Ordering::Relaxed) {
                return;
            }
            if let Err(e) = check_open(stop) {
                failed.store(true, Ordering::Relaxed);
                item.result = Some(Err(e));
                return;
            }
            let prefix = item.bands.take().expect("prefix");
            let parsed = if bands::is_scuff(&prefix) {
                Ok(Opened::Scuff)
            } else {
                far::Far::read(&writer.site, item.key, prefix).and_then(|summary| {
                    let counts = balance::count(&summary.land.difference())?;
                    Ok(Opened::Far(summary, counts))
                })
            };
            if parsed.is_err() {
                failed.store(true, Ordering::Relaxed);
            }
            item.result = Some(parsed);
        });
        check_open(stop)?;
        if failed.load(Ordering::Relaxed) {
            if let Some(err) = items
                .into_iter()
                .find_map(|item| item.result.and_then(Result::err))
            {
                return Err(err);
            }
            return Err(io::ErrorKind::Interrupted.into());
        }
        for item in items {
            match item.result.expect("opened prefix")? {
                Opened::Scuff => {
                    scuffs.insert(item.key);
                }
                Opened::Far(summary, counts) => {
                    amounts.insert(item.key, counts);
                    far.put(item.key, Arc::new(std::sync::OnceLock::from(summary)));
                }
            }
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
            record: None,
            in_record_frame: false,
            clock,
            staged: Default::default(),
            staged_reversals: Default::default(),
            staged_bytes: 0,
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

    pub(super) fn complete(&self, key: Key) -> bool {
        !self.reads.active.contains_key(&key)
    }

    fn record_wait(&self, began: Instant) {
        let ns = began.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        self.wait_ns.fetch_add(ns, Ordering::Relaxed);
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, State> {
        let began = Instant::now();
        let guard = self.writer.state.lock().expect("store lock");
        self.record_wait(began);
        guard
    }

    pub(super) fn physical_complete(&self, key: Key) -> bool {
        self.reads.active.get(&key).is_none_or(|r| !r.is_physical())
    }

    /// Whether the background writer can start a new commit now without
    /// overwriting a still-pending snapshot or waiting out `SLOT_INTERVAL`.
    pub(super) fn writer_ready(&self) -> bool {
        let state = self.lock_state();
        state.error.is_some()
            || (!state.busy
                && state.pending.is_empty()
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
        let Some(others) = links.remove(&key) else {
            return;
        };
        for other in others {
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
        let staged = self.staged.get(&key).map(Tile::difference);
        let mut moves = self.staged_reversals.get(&key).copied().unwrap_or_default();
        for sheet in staged.iter().chain([stocks]) {
            let Ok(now) = balance::count(sheet) else {
                return u16::MAX;
            };
            for (i, (a, b)) in was.into_iter().zip(now).enumerate() {
                if b > a {
                    moves |= 1 << i;
                } else if b < a {
                    moves |= 1 << (i + 8);
                }
            }
            was = now;
        }
        moves
    }

    fn warn_limit(&mut self) {
        if !self.warned_limit {
            self.warned_limit = true;
            eprintln!(
                "Ground store reached {:.1} MiB hard limit, waiting for disk",
                self.hard_limit as f64 / (1 << 20) as f64
            );
        }
    }

    fn wait_at_limit(&mut self) {
        self.warn_limit();
        if let Err(error) = self.flush() {
            self.lock_state().fail(error);
        }
    }

    fn stage(&mut self, key: Key, tile: Tile) {
        self.reads.preview.remove(&key);
        if tile.archive.is_some() {
            self.scuffs.remove(&key);
            self.far.put(key, tile.page.clone());
        }
        let added = tile.memory_bytes();
        if let Some(old) = self.staged.insert(key, tile) {
            self.staged_bytes = self.staged_bytes.saturating_sub(old.memory_bytes());
        }
        self.staged_bytes = self.staged_bytes.saturating_add(added);
    }

    fn read(&self, key: Key) -> io::Result<Option<Tile>> {
        if let Some(t) = self.held.get(&key).or_else(|| self.staged.get(&key)) {
            return Ok(Some(t.clone()));
        }
        if self.far.get(key).is_none() && !self.scuffs.contains(&key) {
            return Ok(None);
        }
        {
            let state = self.lock_state();
            if let Some(t) = state.pending.get(&key) {
                return Ok(Some(t.clone()));
            }
            if let Some((_, t)) = state.recent.iter().find(|(k, _)| *k == key) {
                return Ok(Some(t.clone()));
            }
        }
        self.waits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let began = Instant::now();
        let db = &self.writer.db;
        let data = match db.read_head_cube(address(key)) {
            Ok(data) => data,
            Err(error) => {
                self.record_wait(began);
                return Err(error);
            }
        };
        if data.is_empty() {
            self.record_wait(began);
            return Ok(None);
        }
        let tile = match bands::decode(&self.writer.site, key, data) {
            Ok(tile) => tile,
            Err(error) => {
                self.record_wait(began);
                return Err(error);
            }
        };
        let mut state = self.writer.state.lock().expect("store lock");
        state.remember(key, &tile);
        drop(state);
        self.record_wait(began);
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
            && frame.is_empty()
            && !self.air.due()
            && self.record.is_none()
            && clock.is_none()
            && (self.staged.is_empty()
                || self.staged_bytes + self.lock_state().pending_bytes < self.hard_limit)
        {
            return;
        }
        let mut batch = std::mem::take(&mut self.staged);
        self.staged_bytes = 0;
        batch.extend(tiles);
        // Make room before admitting a batch that would exceed the cap.
        // Only a sheet in this frame can replace an older pending version.
        let drain = {
            let state = self.lock_state();
            !state.pending.is_empty()
                && state.error.is_none()
                && batch.iter().fold(state.pending_bytes, |bytes, (k, t)| {
                    let replaced = state.pending.get(k).filter(|_| frame.contains_key(k));
                    bytes - replaced.map_or(0, Tile::memory_bytes) + t.memory_bytes()
                }) > self.hard_limit
        };
        if drain {
            self.wait_at_limit();
        }
        // A frame excludes unpublished transfers to or from a preview.
        // Leave those retirements available to the next visit.
        if !self.reads.active.is_empty() {
            for (key, tile) in batch.extract_if(|k, _| !frame.contains_key(k)) {
                self.stage(key, tile);
            }
        }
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
            for (key, tile) in batch {
                self.stage(key, tile);
            }
            return;
        }
        // A bad count leaves the entire frame staged against the old root.
        let mut counts = Vec::with_capacity(frame.len());
        for (key, stocks) in frame {
            let now = match balance::count(&stocks) {
                Ok(n) => n,
                Err(e) => {
                    self.writer.state.lock().expect("store lock").fail(e);
                    for (key, tile) in batch {
                        self.stage(key, tile);
                    }
                    return;
                }
            };
            counts.push((key, now));
        }
        let mut ledger = balance::Transfer::default();
        for (key, now) in counts {
            let was = self.amounts.insert(key, now).unwrap_or_default();
            ledger.change(was, now);
        }
        let mut dropped = Vec::new();
        let mut queued = !batch.is_empty() || clock.is_some();
        let full;
        {
            let began = Instant::now();
            let mut state = self.writer.state.lock().expect("store lock");
            self.record_wait(began);
            state.ledger.include(ledger);
            if clock.is_some() {
                self.clock = clock;
                state.clock = clock;
            }
            if self.record.is_some() && state.error.is_none() {
                state.record = self.record.take();
                queued = true;
            }
            // A notification covers the ground and wind from the same frame.
            if let Some(air) = self.air.take().filter(|_| state.error.is_none()) {
                state.air = Some(air);
                queued = true;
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
                Self::unlink_transfer(&mut self.transfer_links, key);
                self.staged_reversals.remove(&key);
                // A prefetch may still be reading the previous root.
                self.reads.preview.remove(&key);
                state.recent.retain(|(k, _)| *k != key);
                let added = tile.memory_bytes();
                if let Some(old) = state.pending.insert(key, tile) {
                    state.pending_bytes = state.pending_bytes.saturating_sub(old.memory_bytes());
                    self.stats.merged += 1;
                    dropped.push(old);
                }
                state.pending_bytes = state.pending_bytes.saturating_add(added);
            }
            // Keep subsequent edits in memory if this disk has failed.
            if state.error.is_some() {
                drop(state);
                drop(dropped);
                return;
            }
            // A first frame, including its live neighbours, can itself fill
            // the budget. Drain it before the simulation takes another step.
            full = state.pending_bytes + self.staged_bytes >= self.hard_limit;
        }
        drop(dropped);
        if full {
            self.wait_at_limit();
            return;
        }
        if !queued {
            return;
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
                .lock_state()
                .fail(io::Error::other("ground writer exited")),
        }
    }

    /// Bring a reader to the last complete transaction. A cloud snapshot
    /// can span several reads, so its root must survive until the last one.
    fn before_read(&self) -> io::Result<()> {
        let state = self.lock_state();
        state.check()?;
        if state.busy
            || !state.pending.is_empty()
            || state.air.is_some()
            || state.clock.is_some()
            || state.record.is_some()
        {
            drop(state);
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&self) -> io::Result<()> {
        let began = Instant::now();
        self.waits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        let result = self
            .send(Work::Flush(tx))
            .and_then(|()| {
                rx.recv()
                    .map_err(|_| io::Error::other("ground writer exited"))
            })
            .and_then(|()| self.writer.state.lock().expect("store lock").check());
        self.record_wait(began);
        result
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
        self.reads.active.retain(|key, read| {
            if keep(key, read) {
                return true;
            }
            self.deferred_live |= read.blocked_save;
            // A clean return may be reading a still-unpublished sheet.
            // Its transfer survives the visit until that sheet publishes.
            if !self.staged.contains_key(key) {
                Self::unlink_transfer(&mut self.transfer_links, *key);
            }
            // A reply may have arrived since the start of activation.
            read.report_error(&self.writer);
            false
        });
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
        let now = self.now;
        let store = self.store.as_mut()?;
        let start = std::time::Instant::now();
        let tile = store.wake(key, now);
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

    pub(super) fn wake_tile_plan(
        &mut self,
        key: Key,
    ) -> (Option<Arc<Archive>>, Option<PreviewPage>) {
        if let Some(a) = self.dormant.remove(&key) {
            return (Some(a), None);
        }
        let now = self.now;
        let Some(store) = self.store.as_mut() else {
            return (None, None);
        };
        let start = std::time::Instant::now();
        let plan = store.wake_plan(key, now);
        store.stats.load_time += start.elapsed();
        match plan {
            pump::Wake::None => (None, None),
            pump::Wake::Preview(page) => (None, Some(PreviewPage(page))),
            pump::Wake::Ready(tile) => {
                self.imprints.load(key, tile.prints, CellMask::default());
                self.reliefs
                    .extend(tile.reliefs.resolve().iter().map(|(&k, v)| (k, v.clone())));
                (tile.archive, None)
            }
        }
    }

    pub(super) fn finish_preview_wake(&mut self, key: Key, initial: Arc<Archive>) {
        if let Some(store) = self.store.as_mut() {
            store.set_preview_initial(key, initial);
            if !store.complete(key) {
                self.imprints.preview(key);
            }
        }
    }

    fn shapes(&self, key: Key) -> Shapes {
        if self.leaf_ids.is_empty() && self.reliefs.is_empty() {
            return Shapes::default();
        }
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

    /// Publish deferred live edits or staged retirements as soon as the writer
    /// becomes ready, even if the driver stopped moving and no replan occurs.
    pub(super) fn drain_deferred(&mut self) {
        if self
            .store
            .as_ref()
            .is_some_and(|s| s.deferred_live && s.writer_ready())
        {
            self.sleep_tiles(Vec::new(), false);
        }
    }

    // A wide grade pools soil across its footprint. A cut and its fill can
    // be separated by unchanged ground, with no intervening edit to follow.
    pub(crate) fn note_grade(&mut self, sheets: &BTreeSet<usize>) {
        let Some(store) = &mut self.store else { return };
        let mut touched = sheets.iter().filter_map(|&i| {
            let (t, key) = if let Some(t) = self.patches.get(i) {
                (t, t.key)
            } else {
                let leaf = &self.leaves[i - self.patches.len()];
                (leaf, self.split.host(leaf.key))
            };
            (t.altered && t.stamp == self.serial).then_some(key)
        });
        if let Some(first) = touched.next() {
            for k in touched {
                store.link_transfer(first, k);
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
        let mut blocking_reads = Vec::new();
        let mut held_bytes = 0;
        let mut group = Vec::new();
        let mut stack = Vec::new();
        for &key in previews {
            stack.push(key);
            group.clear();
            while let Some(k) = stack.pop() {
                let Some((moves, preview)) = changed.remove(&k) else {
                    continue;
                };
                group.push((k, moves, preview));
                if let Some(links) = store.transfer_links.get(&k) {
                    stack.extend(links.iter().copied().filter(|p| changed.contains_key(p)));
                }
                for z in -1..=1 {
                    for x in -1..=1 {
                        let next = add(k, x, z);
                        if changed.contains_key(&next) {
                            stack.push(next);
                        }
                    }
                }
            }
            while let Some(i) = group.iter().position(|&(_, _, preview)| preview) {
                let (root, mut moves, _) = group.swap_remove(i);
                let start = blocking_reads.len();
                let before = held_bytes;
                let mut hold = |k, preview| {
                    // A stock-neutral intermediate tile may publish now.
                    // Keep the two ends connected across further saves.
                    store.link_transfer(root, k);
                    if preview {
                        blocking_reads.push(k);
                    }
                    frame.remove(&k);
                    if let Some(tile) = retiring.get(&k).or_else(|| store.staged.get(&k)) {
                        held_bytes += tile.memory_bytes();
                    }
                };
                hold(root, true);
                loop {
                    let prior = moves;
                    group.retain(|&(k, other, preview)| {
                        if moves.swap_bytes() & other == 0 {
                            return true;
                        }
                        moves |= other;
                        hold(k, preview);
                        false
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
        // A cut stays awake for seconds. Submit changes as the driver moves
        // so the first retirement does not have to copy that entire trail.
        if !moved
            && tiles.is_empty()
            && self
                .store
                .as_ref()
                .is_none_or(|s| !s.deferred_live && !s.air.due())
        {
            return;
        }
        if self.store.is_none() {
            for (key, archive) in tiles {
                self.dormant.insert(key, archive);
            }
            return;
        }
        let store = self.store.as_mut().expect("attached");
        let air_due = store.air.due();
        if store.in_record_frame && tiles.is_empty() {
            store.deferred_live |= moved || air_due;
            return;
        }
        let ready = store.staged_bytes >= store.hard_limit || store.writer_ready();
        if tiles.is_empty() && !ready && !air_due {
            if moved {
                self.store.as_mut().expect("attached").deferred_live = true;
            }
            return;
        }
        let start = std::time::Instant::now();
        let mut previews: Vec<_> = self
            .store
            .as_mut()
            .expect("attached")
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
            // Keep both directions until publication. The replacement's
            // net change alone can have the same sign as its donor's.
            if store.staged.contains_key(key) {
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
        if store.in_record_frame {
            // Retired keys must already be available for a lookup this
            // tick. Only the publication waits for the rest of the frame.
            store.deferred_live = true;
            for (key, tile) in batch {
                store.stage(key, tile);
            }
            if store.staged_bytes + store.lock_state().pending_bytes >= store.hard_limit {
                store.wait_at_limit();
            }
            store.stats.save_time += start.elapsed();
            return;
        }
        let held = store.record.is_some() && store.reads.active.values().any(|r| r.blocked_save);
        if held || (!ready && !air_due) {
            // Charge only the new sheet for each retiring key. If the two
            // tables together are full, merge before deciding whether to wait.
            let staged = batch.iter().fold(store.staged_bytes, |bytes, (k, t)| {
                bytes - store.staged.get(k).map_or(0, Tile::memory_bytes) + t.memory_bytes()
            });
            if (held || staged.saturating_sub(store.staged_at_merge) < store.staged_limit)
                && staged + store.lock_state().pending_bytes < store.hard_limit
            {
                // A record is indivisible from its frame. Leave all live
                // revisions and the clock alone until the last missing
                // sheet arrives. Keep incoming retirements for that retry.
                store.deferred_live = !held && (store.deferred_live || moved || !batch.is_empty());
                for (key, tile) in batch {
                    store.stage(key, tile);
                }
                store.stats.save_time += start.elapsed();
                return;
            }
        }
        if held {
            // As with transfers, only the hard memory cap can force a read
            // before the usual reveal time. Retain the frame on I/O error.
            store.warn_limit();
            let mut reads: Vec<_> = store
                .reads
                .active
                .iter()
                .filter_map(|(&k, r)| r.blocked_save.then_some(k))
                .collect();
            reads.sort_unstable();
            if let Err(error) = self.arrive_keys(reads, Instant::now()) {
                let store = self.store.as_mut().expect("attached");
                store.lock_state().fail(error);
                for (key, tile) in batch {
                    store.stage(key, tile);
                }
                return;
            }
            let store = self.store.as_ref().expect("attached");
            previews.retain(|&k| !store.complete(k));
        }
        // A previously held frame can extend beyond this move's candidates.
        let mut live = if self.store.as_ref().expect("attached").record.is_some() {
            self.changed_live()
        } else {
            self.changed_slots(candidates)
        };
        let (frame, sheets, shapes) = loop {
            let (mut frame, sheets, shapes) =
                self.measure(&live, batch.iter().map(|(k, t)| (*k, t.difference())));
            if previews.is_empty() || frame.is_empty() {
                break (frame, sheets, shapes);
            }
            let reads = self.defer_transfers(&mut frame, &previews, &batch);
            let store = self.store.as_mut().expect("attached");
            if reads.is_empty() || store.lock_state().error.is_some() {
                break (frame, sheets, shapes);
            }
            // A writer barrier alone cannot drain these sheets. Resolve
            // just the reads tying up staged bytes, then capture both sides.
            store.warn_limit();
            drop((frame, sheets, shapes));
            if let Err(error) = self.arrive_keys(reads, Instant::now()) {
                // The failed session still owns every incoming retirement.
                self.store
                    .as_ref()
                    .expect("attached")
                    .lock_state()
                    .fail(error);
            }
            live = self.changed_live();
            let store = self.store.as_ref().expect("attached");
            previews.retain(|&k| !store.complete(k));
        };
        self.store.as_mut().expect("attached").deferred_live = false;
        // The neighbour receiving a retiring tile's water can still
        // be live. Publish both sheets in the same root.
        self.publish(&live, batch.into_iter().collect(), frame, sheets, shapes);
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
        shapes: Vec<Shapes>,
    ) {
        batch.reserve(live.len());
        for ((&i, archive), reliefs) in live.iter().zip(sheets).zip(shapes) {
            let t = &self.patches[i];
            if !frame.contains_key(&t.key) {
                continue;
            }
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
            self.store
                .as_mut()
                .expect("attached")
                .captured
                .insert(t.key, Revision::from(t));
        }
        // A boot can leave a mark on generated ground. A new physical
        // tile waiting for its donor also has no saved page yet. Keep its
        // prints with the transfer instead of publishing them as bare scuffs.
        let store = self.store.as_mut().expect("attached");
        let scuffs: Vec<_> = self
            .imprints
            .dirty_tiles()
            .filter(|&k| {
                store.far.get(k).is_none()
                    && store.complete(k)
                    && self.ids.get(&k).is_none_or(|&i| !self.patches[i].altered)
            })
            .collect();
        for key in scuffs {
            frame.insert(key, Default::default());
            batch.push((key, Tile::scuff(self.imprints.capture(key))));
        }
        let now = self.imprints.clock();
        let clock = (store.clock != Some(now)
            && (store.clock.is_some()
                || batch.iter().any(|(_, t)| t.prints.is_some())
                || store
                    .staged
                    .iter()
                    .any(|(k, t)| t.prints.is_some() && frame.contains_key(k))))
        .then_some(now);
        store.batch(batch, frame, clock);
        store.staged_at_merge = store.staged_bytes;
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.store.is_none() {
            return Ok(());
        }
        if self.store.as_ref().is_some_and(|s| s.in_record_frame) {
            return Err(invalid("cannot flush an unfinished world record"));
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
        let (frame, sheets, shapes) =
            self.measure(&live, held.iter().map(|(k, t)| (*k, t.difference())));
        self.publish(&live, held, frame, sheets, shapes);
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
        store.opened = self.bed.trace.time;
        let map = &mut self.bed.map;
        let fine_site = map.site.is_fine();
        let mut found = Vec::new();
        let mut to_read = Vec::new();
        let mut deferred = Vec::new();
        {
            let state = store.writer.state.lock().expect("store lock");
            for (i, t) in map.patches.iter().enumerate() {
                check_open(stop)?;
                if t.altered {
                    continue;
                }
                if let Some(tile) = store.held.get(&t.key).or_else(|| store.staged.get(&t.key)) {
                    found.push((i, tile.clone(), None));
                    continue;
                }
                if store.far.get(t.key).is_none() && !store.scuffs.contains(&t.key) {
                    continue;
                }
                if let Some(tile) = state.pending.get(&t.key).or_else(|| {
                    state
                        .recent
                        .iter()
                        .find(|(k, _)| *k == t.key)
                        .map(|(_, v)| v)
                }) {
                    found.push((i, tile.clone(), None));
                } else if t.level == 0
                    || fine_site
                    // A wall or a boat stood in the water there. An older record does not
                    // say so, nor how much that displaced, and a trough beside a quay would
                    // run over the yard behind.
                    || (store.far.get(t.key).and_then(|page| page.get()))
                        .is_some_and(|far| far.stands)
                {
                    to_read.push((i, t.key));
                } else {
                    deferred.push((i, t.key, t.level));
                }
            }
        }
        if !to_read.is_empty() {
            struct Decoded {
                index: usize,
                key: Key,
                bands: Option<bands::Bands>,
                result: Option<io::Result<(Tile, Option<Vec<GroundCell>>)>>,
            }
            store
                .waits
                .fetch_add(to_read.len() as u64, Ordering::Relaxed);
            let addresses: Vec<_> = to_read.iter().map(|(_, k)| address(*k)).collect();
            let raw = store
                .writer
                .db
                .read_head_cubes(&addresses, || check_open(stop))?;
            let mut decoded: Vec<Decoded> = to_read
                .into_iter()
                .zip(raw)
                .filter(|(_, data)| !data.is_empty())
                .map(|((index, key), data)| Decoded {
                    index,
                    key,
                    bands: Some(data),
                    result: None,
                })
                .collect();
            let failed = AtomicBool::new(false);
            crate::workers::each(&mut decoded, 4, |_, item| {
                if failed.load(Ordering::Relaxed) {
                    return;
                }
                if let Err(e) = check_open(stop) {
                    failed.store(true, Ordering::Relaxed);
                    item.result = Some(Err(e));
                    return;
                }
                let bands = item.bands.take().expect("cube bands");
                let res = bands::decode_with_base(&store.writer.site, item.key, bands);
                if res.is_err() {
                    failed.store(true, Ordering::Relaxed);
                }
                item.result = Some(res);
            });
            check_open(stop)?;
            if failed.load(Ordering::Relaxed) {
                if let Some(err) = decoded
                    .into_iter()
                    .find_map(|item| item.result.and_then(Result::err))
                {
                    return Err(err);
                }
                return Err(io::ErrorKind::Interrupted.into());
            }
            let mut state = store.writer.state.lock().expect("store lock");
            for item in decoded {
                let (tile, base) = item.result.expect("decoded")?;
                state.remember(item.key, &tile);
                found.push((item.index, tile, base));
            }
        }
        found.sort_unstable_by_key(|(i, _, _)| *i);
        for (i, tile, _) in &found {
            let t = &map.patches[*i];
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
            map.imprints
                .load(map.patches[*i].key, t.prints.take(), CellMask::default());
            t.archive.is_some()
        });
        if !deferred.is_empty() {
            // Coarse outer tiles start from their step-eight overview and stream
            // exact bands beside the first ticks, nearest level first.
            deferred.sort_unstable_by_key(|&(_, key, level)| (level, key));
            struct DeferredPreview {
                index: usize,
                key: Key,
                level: usize,
                page: far::Page,
                out: Option<(Arc<Archive>, Vec<GroundCell>)>,
            }
            let mut previews = Vec::new();
            let mut scuffs = Vec::new();
            for (index, key, level) in deferred {
                if let Some(page) = store.far.get(key).cloned() {
                    let _ = store.overview(key, &page);
                    previews.push(DeferredPreview {
                        index,
                        key,
                        level,
                        page,
                        out: None,
                    });
                } else {
                    scuffs.push((index, key, level));
                }
            }
            let writer_site = &store.writer.site;
            crate::workers::each(&mut previews, 4, |_, item| {
                item.out = Some(
                    item.page
                        .get()
                        .expect("published far overview")
                        .preview_with_base(writer_site, item.key),
                );
            });
            // Stagger deferred outer rings deterministically by level (`RING_STAGGER_S`
            // = 62.5 ms per coarser ring past level 1) so open_store does not refine
            // every deferred tile on a single tick.
            let due_for = |level: usize| {
                map.now + REVEAL_S + pump::RING_STAGGER_S * level.saturating_sub(1) as f64
            };
            for item in previews {
                let (archive, base) = item.out.expect("preview built");
                let weather_joined = map.weather.is_some() && map.patches[item.index].active;
                store.defer_attach(
                    item.key,
                    Some(archive.clone()),
                    weather_joined,
                    due_for(item.level),
                );
                map.imprints.preview(item.key);
                found.push((
                    item.index,
                    Tile {
                        page: item.page,
                        archive: Some(archive),
                        reliefs: Default::default(),
                        fine: None,
                        prints: None,
                    },
                    Some(base),
                ));
            }
            for (index, key, level) in scuffs {
                let weather_joined = map.weather.is_some() && map.patches[index].active;
                store.defer_attach(key, None, weather_joined, due_for(level));
            }
            found.sort_unstable_by_key(|(i, _, _)| *i);
        }
        if !found.is_empty() {
            struct Built {
                index: usize,
                key: Key,
                level: usize,
                active: bool,
                tile: Option<Tile>,
                base: Option<Vec<GroundCell>>,
                out: Option<(Patch, Option<Arc<FineBox>>, Shapes)>,
            }
            let serial = map.serial + 1;
            map.serial = serial;
            map.geometry += 1;
            map.replan = true;
            let site = &map.site;
            let weather = map.weather.as_ref();
            let mut built: Vec<Built> = found
                .into_iter()
                .map(|(index, tile, base)| {
                    let t = &map.patches[index];
                    Built {
                        index,
                        key: t.key,
                        level: t.level,
                        active: t.active,
                        tile: Some(tile),
                        base,
                        out: None,
                    }
                })
                .collect();
            crate::workers::each(&mut built, 4, |_, item| {
                let tile = item.tile.take().expect("stored tile");
                let archive = tile.archive.expect("retained archive");
                let next = Patch::load_with_base(
                    item.key,
                    site,
                    item.level,
                    (Some(archive), item.base.take()),
                    climate::Interval::default(),
                    weather,
                    item.active,
                );
                item.out = Some((next, tile.fine, tile.reliefs));
            });
            let mut changed = BTreeMap::new();
            for item in built {
                let (mut next, fine, reliefs) = item.out.expect("loaded patch");
                let t = &mut map.patches[item.index];
                changed.insert(t.key, fine);
                next.baseline = t.baseline;
                next.covered = t.covered;
                next.active = t.active;
                next.near = t.near;
                next.since(serial);
                *t = next;
                map.reliefs
                    .extend(reliefs.resolve().iter().map(|(&k, v)| (k, v.clone())));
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
            let (frame, sheets, shapes) =
                map.measure(&live, prior.iter().map(|(k, t)| (*k, t.difference())));
            map.publish(&live, prior, frame, sheets, shapes);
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
        if store.in_record_frame {
            return Err(invalid("nested world record"));
        }
        store.in_record_frame = true;
        let record = step(self);
        let Some(store) = &mut self.bed.map.store else {
            return Err(invalid("world store closed during step"));
        };
        store.in_record_frame = false;
        match record {
            Err(error) => {
                store.lock_state().fail(&error);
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
        if store.lock_state().error.is_some() {
            return;
        }
        let mut next = store.record.take().unwrap_or_default();
        next.clear();
        next.extend_from_slice(&version.to_le_bytes());
        next.extend_from_slice(bytes);
        store.record = Some(next);
        self.bed.map.sleep_tiles(Vec::new(), true);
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
        let result = store
            .writer
            .db
            .read_head_cube(WORLD_METADATA)
            .and_then(|mut cube| {
                cube.remove(&WORLD_RECORD)
                    .map(|bytes| {
                        let (header, body) = bytes
                            .split_first_chunk::<4>()
                            .ok_or_else(|| invalid("missing world record version"))?;
                        read(self, u32::from_le_bytes(*header), body)
                    })
                    .transpose()
            });
        if let Err(error) = &result {
            store.lock_state().fail(error);
        }
        result
    }

    /// Cumulative wall time spent waiting on the ground store writer or
    /// synchronous disk reads.
    pub fn store_wait_time(&self) -> Duration {
        self.bed.map.store.as_ref().map_or(Duration::ZERO, |s| {
            Duration::from_nanos(s.wait_ns.load(Ordering::Relaxed))
        })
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
        site.forget();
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
    let store = Store::open(site.clone(), &dir.path().join("trail"), 7, 42, 1)?;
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
        site.forget();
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
    assert_eq!(store.staged.len(), 1);
    assert_eq!(store.stats.merged, 0);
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

    // Retiring a donor tile while the writer is busy stages the donor without
    // re-capturing live tiles, and publishes both sides together once ready.
    donor.data[15].env.water.depth -= 1. / 32.;
    donor.data[15].layer.soil[1] -= 1. / 64.;
    donor.data[15].sync();
    recipient.env.water.depth += 1. / 32.;
    recipient.layer.soil[1] += 1. / 64.;
    recipient.sync();
    map.patches[slot].data[0] = recipient;
    map.patches[slot].touch_cell(22, 0);
    map.sleep_tiles(vec![(left, Archive::exact(&mut donor))], false);
    assert!(map.store.as_ref().unwrap().deferred_live);
    assert!(map.store.as_ref().unwrap().staged.contains_key(&left));
    assert_eq!(map.store.as_ref().unwrap().stats.merged, 0);

    let expected_bed = map.patches[slot].data[1].layer.bed;
    drop(gate);
    map.store.as_ref().unwrap().flush()?;
    assert_eq!(writer.db.head()?.version, 1);
    map.sleep_tiles(vec![], false);
    assert!(!map.store.as_ref().unwrap().deferred_live);
    assert!(map.store.as_ref().unwrap().staged.is_empty());
    map.store.as_ref().unwrap().flush()?;
    let head = writer.db.head()?;
    assert_eq!(head.version, 2);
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
    assert_eq!(after_stop.version, 3);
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

#[test]
fn parallel_store_open_matches_saved_ground_and_stops_on_close() -> io::Result<()> {
    use std::sync::atomic::AtomicUsize;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("parallel-open");
    let make = |calls: Arc<AtomicUsize>, trip: Option<(usize, Arc<AtomicBool>)>| {
        crate::Domain::new_empty(move |p: [f64; 2]| {
            let n = calls.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some((at, flag)) = &trip
                && n >= *at
            {
                flag.store(true, Ordering::Relaxed);
            }
            let h = 0.03 * p[0] - 0.02 * p[1];
            crate::Column {
                height: h,
                soil: [0.1, 0.25, 0.2, 0.15],
                water_level: (p[0] > 20.).then_some(h + 0.35),
                snow_depth: if p[1] > 10. { 0.18 } else { 0. },
                steepest: 0.05,
                ..Default::default()
            }
        })
    };

    let mut source = make(Arc::default(), None);
    source.open_slot(&path, 9, 42, 1, 64 << 20)?;
    let near_resident: Vec<Key> = (-1_i128..=1)
        .flat_map(|x| (-1_i128..=1).map(move |z| [x, z]))
        .collect();
    let outer_resident: Vec<Key> = (-2_i128..=2)
        .flat_map(|x| (-2_i128..=2).map(move |z| [x, z]))
        .filter(|&[x, z]| x.abs() == 2 || z.abs() == 2)
        .collect();
    let distant: Vec<Key> = (20..44).map(|x| [x, 0]).collect();
    for (idx, &key) in near_resident.iter().chain(&outer_resident).enumerate() {
        let slot = source.bed.map.ensure(key, 0);
        let t = &mut source.bed.map.patches[slot];
        let cell = (idx * 7) % (SIDE * SIDE);
        t.data[cell].layer.bed -= 0.12 + 0.005 * idx as f64;
        t.data[cell].layer.rut += 0.04;
        t.data[cell].sync();
        t.rubble.0[cell] = 0.03;
        t.touch_cell(1, cell);
    }
    for &key in &outer_resident {
        let slot = source.bed.map.ids[&key];
        source.bed.map.patches[slot].adapt(1);
    }
    let mut sleeping = Vec::new();
    for (idx, &key) in distant.iter().enumerate() {
        let mut t = Patch::new(key, &source.bed.map.site, 0);
        let cell = (idx * 11) % (SIDE * SIDE);
        t.data[cell].layer.bed += 0.08 + 0.002 * idx as f64;
        t.data[cell].env.water.depth += 0.05;
        t.data[cell].sync();
        sleeping.push((key, Archive::exact(&mut t)));
    }
    source.bed.map.sleep_tiles(sleeping, false);
    // Flush resident and distant ground, then capture expected state.
    source.flush_store()?;
    let snapshot = |domain: &crate::Domain, keys: &[Key]| {
        keys.iter()
            .map(|&key| {
                let slot = domain.bed.map.ids[&key];
                let t = &domain.bed.map.patches[slot];
                (
                    key,
                    (
                        t.data.to_vec(),
                        postcard::to_allocvec(&t.rubble).unwrap(),
                        t.baseline,
                    ),
                )
            })
            .collect::<BTreeMap<Key, (Vec<GroundCell>, Vec<u8>, crate::Inventory)>>()
    };
    let expected_near = snapshot(&source, &near_resident);
    let expected_outer = snapshot(&source, &outer_resident);
    let expected_far: BTreeMap<Key, (balance::Amounts, Vec<GroundCell>)> = {
        let store = source.bed.map.store.as_ref().unwrap();
        distant
            .iter()
            .map(|&key| {
                let far = store.far.get(key).unwrap().get().unwrap();
                let cells = far.land.exact.as_ref().unwrap().data.to_vec();
                (key, (store.amounts[&key], cells))
            })
            .collect()
    };
    drop(source);

    // Measure exact single-corner and single-tile generator cost for this site.
    let probe_calls = Arc::new(AtomicUsize::new(0));
    let probe = make(probe_calls.clone(), None);
    probe.bed.map.site.forget();
    probe_calls.store(0, Ordering::Relaxed);
    let _ = probe.bed.map.site.initial(Location::ZERO.cell);
    let per_corner = probe_calls.swap(0, Ordering::Relaxed);
    let _ = probe.bed.map.site.tile([0, 0]);
    let per_tile = probe_calls.swap(0, Ordering::Relaxed);
    assert!(per_corner > 0 && per_tile > 0, "nothing counts here");
    let total_tiles = near_resident.len() + outer_resident.len() + distant.len();
    let far_calls = total_tiles * 4 * per_corner;
    let expected_open_calls = far_calls + (near_resident.len() + outer_resident.len()) * per_tile;

    // Reopening restores inner level-0 tiles synchronously, defers outer
    // level>0 tiles to background reads, and generates each tile at most once.
    let calls = Arc::new(AtomicUsize::new(0));
    let mut reopened = make(calls.clone(), None);
    for &key in &near_resident {
        reopened.bed.map.ensure(key, 0);
    }
    for &key in &outer_resident {
        reopened.bed.map.ensure(key, 1);
    }
    reopened.bed.map.site.forget();
    calls.store(0, Ordering::Relaxed);
    reopened.open_slot(&path, 9, 42, 1, 64 << 20)?;
    let generated = calls.load(Ordering::Relaxed);
    // Background reader threads may already be decoding deferred outer tiles;
    // the all-level-0 reopen below verifies exact single-generation counts.
    let loading = reopened.loading();
    assert_eq!(loading.waits, near_resident.len() as u64);
    assert_eq!(loading.pending_reads, outer_resident.len());
    for (key, (cells, rubble, baseline)) in &expected_near {
        let slot = reopened.bed.map.ids[key];
        let t = &reopened.bed.map.patches[slot];
        assert_eq!(*t.data, *cells);
        assert_eq!(postcard::to_allocvec(&t.rubble).unwrap(), *rubble);
        assert_eq!(t.baseline, *baseline);
    }
    {
        let store = reopened.bed.map.store.as_ref().unwrap();
        for (key, (amounts, cells)) in &expected_far {
            assert_eq!(store.amounts[key], *amounts);
            let far = store.far.get(*key).unwrap().get().unwrap();
            assert_eq!(*far.land.exact.as_ref().unwrap().data, *cells);
        }
    }
    // Flushing completes all deferred outer tiles bit for bit.
    reopened.flush_store()?;
    assert_eq!(reopened.loading().pending_reads, 0);
    for (key, (cells, rubble, baseline)) in &expected_outer {
        let slot = reopened.bed.map.ids[key];
        let t = &reopened.bed.map.patches[slot];
        assert_eq!(*t.data, *cells);
        assert_eq!(postcard::to_allocvec(&t.rubble).unwrap(), *rubble);
        assert_eq!(t.baseline, *baseline);
    }
    drop(reopened);

    // With all tiles at level 0 (no background reader threads), generator calls
    // match 4 corners per far tile plus exactly one tile per resident patch.
    let exact_calls = Arc::new(AtomicUsize::new(0));
    let mut all_near = make(exact_calls.clone(), None);
    for &key in near_resident.iter().chain(&outer_resident) {
        all_near.bed.map.ensure(key, 0);
    }
    all_near.bed.map.site.forget();
    exact_calls.store(0, Ordering::Relaxed);
    all_near.open_slot(&path, 9, 42, 1, 64 << 20)?;
    let actual_exact = exact_calls.load(Ordering::Relaxed);
    assert_eq!(
        actual_exact, expected_open_calls,
        "reopening generated {actual_exact} columns, expected {expected_open_calls}"
    );
    assert!(generated <= expected_open_calls + outer_resident.len() * per_tile);
    drop(all_near);

    // Stopping mid-open inside Store::from_db AND inside attach_store returns
    // Interrupted and leaves the world unattached and unmodified.
    for trip_at in [per_corner * 2, far_calls + per_tile] {
        let calls = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let mut cancelled = make(calls.clone(), Some((trip_at, stop.clone())));
        for &key in &near_resident {
            cancelled.bed.map.ensure(key, 0);
        }
        for &key in &outer_resident {
            cancelled.bed.map.ensure(key, 1);
        }
        let before: BTreeMap<Key, Vec<GroundCell>> = near_resident
            .iter()
            .chain(&outer_resident)
            .map(|&key| {
                let slot = cancelled.bed.map.ids[&key];
                (key, cancelled.bed.map.patches[slot].data.to_vec())
            })
            .collect();
        cancelled.bed.map.site.forget();
        calls.store(0, Ordering::Relaxed);
        stop.store(false, Ordering::Relaxed);
        let err = cancelled
            .open_slot_until(&path, 9, 42, 1, 64 << 20, &stop)
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert!(!cancelled.store_enabled());
        assert!(
            calls.load(Ordering::Relaxed) < actual_exact,
            "trip at {trip_at} did not stop early"
        );
        for (&key, cells) in &before {
            let slot = cancelled.bed.map.ids[&key];
            assert_eq!(*cancelled.bed.map.patches[slot].data, *cells);
        }
    }
    Ok(())
}

#[test]
fn staged_retirements_defer_live_captures_and_stay_reachable() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("staged");
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
        water_level: Some(1.),
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    }));
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site.clone(), &path, 3, 2, 1)?);
    let left = [-1, 0];
    let right = [0, 0];

    // Commit v1 on disk with an initial cut in `left`.
    let mut donor = Patch::new(left, &site, 0);
    donor.data[15].layer.bed -= 0.1;
    donor.data[15].sync();
    map.sleep_tiles(vec![(left, Archive::exact(&mut donor))], false);
    map.flush()?;
    let writer = map.store.as_ref().unwrap().writer.clone();
    assert_eq!(writer.db.head()?.version, 1);

    // Put `right` live and establish a cooldown so the writer is not ready.
    let slot = map.ensure(right, 0);
    map.driver = right;
    map.replan = false;
    {
        let mut state = writer.state.lock().unwrap();
        state.next_due = Some(Instant::now() + Duration::from_secs(60));
    }

    // Balanced water + soil transfer from retiring `left` (v2) to live `right` (v2).
    let mut donor_v2 = Patch::new(left, &site, 0);
    donor_v2.data[15].layer.bed -= 0.25;
    donor_v2.data[15].env.water.depth -= 1. / 32.;
    donor_v2.data[15].layer.soil[1] -= 1. / 64.;
    donor_v2.data[15].sync();
    let mut recipient_v2 = site.tile(right)[0];
    recipient_v2.env.water.depth += 1. / 32.;
    recipient_v2.layer.soil[1] += 1. / 64.;
    recipient_v2.sync();
    map.patches[slot].data[0] = recipient_v2;
    map.patches[slot].touch_cell(2, 0);

    map.sleep_tiles(vec![(left, Archive::exact(&mut donor_v2))], false);
    {
        let store = map.store.as_ref().unwrap();
        assert!(
            store.staged.contains_key(&left),
            "retiring tile while writer is cooling must stage instead of publishing"
        );
        assert!(store.deferred_live);
        assert_eq!(store.stats.merged, 0);
        // Disk still holds v1; picture, client list and reader all see staged v2.
        assert_eq!(writer.db.head()?.version, 1);
        assert_eq!(
            store
                .read(left)?
                .unwrap()
                .archive
                .unwrap()
                .exact
                .as_ref()
                .unwrap()
                .data[15],
            donor_v2.data[15]
        );
    }
    assert!(map.sleeping_keys().contains(&left));
    let preview = map.archived(left).expect("staged tile visible to picture");
    assert!(
        (preview.difference().water_m3 - donor_v2.data[15].env.water.depth * CELL * CELL
            + 1. * CELL * CELL)
            .abs()
            < 1e-6
    );

    // Driving back wakes on the staged v2 preview and reveals the staged v2
    // state at `REVEAL_S` without hitting disk (never older disk v1).
    let waits_before = map.store.as_ref().unwrap().waits.load(Ordering::Relaxed);
    let woken = map.ensure(left, 0);
    assert!(!map.store.as_ref().unwrap().complete(left));
    map.now += REVEAL_S;
    map.finish_reads();
    assert!(map.store.as_ref().unwrap().complete(left));
    assert_eq!(
        map.store.as_ref().unwrap().waits.load(Ordering::Relaxed),
        waits_before
    );
    assert_eq!(map.patches[woken].data[15], donor_v2.data[15]);
    // A further live edit in `left` (v3) then publishes with `right` once ready.
    map.patches[woken].data[15].layer.bed -= 0.125;
    map.patches[woken].data[15].sync();
    map.patches[woken].touch_cell(3, 15);
    let expected_left_v3 = map.patches[woken].data[15];

    {
        let mut state = writer.state.lock().unwrap();
        state.next_due = Some(Instant::now());
    }
    map.replan = false;
    map.activate_around(Location::ZERO);
    assert!(map.store.as_ref().unwrap().staged.is_empty());
    assert!(!map.store.as_ref().unwrap().deferred_live);
    map.store.as_ref().unwrap().flush()?;
    let head = writer.db.head()?;
    assert_eq!(head.version, 2);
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
        expected_left_v3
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
        recipient_v2
    );
    Ok(())
}

#[test]
fn killing_between_staging_and_publishing_keeps_balanced_disk_and_publishes_after_interval()
-> io::Result<()> {
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
        water_level: Some(1.),
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    }));
    let left = [-1, 0];
    let right = [0, 0];

    if let Ok(path) = std::env::var("OXEL_STAGE_CRASH_CHILD") {
        let mut map = Atlas::new(site.clone());
        let (db, _) = WorldStore::open_slot(&path, 3, 2, 1, &clouds::schema(), 1 << 20, 64 << 20)?;
        let stop = AtomicBool::new(false);
        map.store = Some(Store::from_db(site.clone(), db, clouds::CLOUD, &stop)?);
        let slot = map.ensure(right, 0);
        // Commit balanced v1.
        let mut donor = Patch::new(left, &site, 0);
        donor.data[15].env.water.depth -= 1. / 32.;
        donor.data[15].sync();
        map.patches[slot].data[0].env.water.depth += 1. / 32.;
        map.patches[slot].data[0].sync();
        map.patches[slot].touch_cell(1, 0);
        map.sleep_tiles(vec![(left, Archive::exact(&mut donor))], false);
        map.flush()?;
        let writer = map.store.as_ref().unwrap().writer.clone();
        {
            let mut state = writer.state.lock().unwrap();
            assert!(
                state.next_due.is_some(),
                "slot commit must arm SLOT_INTERVAL cooldown"
            );
            state.next_due = Some(Instant::now() + Duration::from_secs(60));
        }

        // Inside SLOT_INTERVAL cooldown, perform balanced v2 and retire `left`.
        let mut donor_v2 = donor;
        donor_v2.data[15].env.water.depth -= 1. / 16.;
        donor_v2.data[15].layer.soil[1] -= 1. / 32.;
        donor_v2.data[15].sync();
        map.patches[slot].data[0].env.water.depth += 1. / 16.;
        map.patches[slot].data[0].layer.soil[1] += 1. / 32.;
        map.patches[slot].data[0].sync();
        map.patches[slot].touch_cell(2, 0);
        map.sleep_tiles(vec![(left, Archive::exact(&mut donor_v2))], false);
        assert!(
            map.store.as_ref().unwrap().staged.contains_key(&left),
            "v2 retirement must be staged during SLOT_INTERVAL"
        );
        // Hard crash between staging and publishing (no Drop, no flush).
        std::process::exit(137);
    }

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("crash-slot");
    let status = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "atlas::store::killing_between_staging_and_publishing_keeps_balanced_disk_and_publishes_after_interval",
            "--nocapture",
        ])
        .env("OXEL_STAGE_CRASH_CHILD", &path)
        .status()?;
    assert_eq!(status.code(), Some(137), "crash child status: {status:?}");

    // Reopen after crash: v1 is intact and balanced, neither half of v2 leaked.
    let (db, _) = WorldStore::open_slot(&path, 3, 2, 1, &clouds::schema(), 1 << 20, 64 << 20)?;
    let stop = AtomicBool::new(false);
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::from_db(site.clone(), db, clouds::CLOUD, &stop)?);
    let writer = map.store.as_ref().unwrap().writer.clone();
    let head = writer.db.head()?;
    assert_eq!(head.version, 1);
    let saved_left = bands::decode(&site, left, writer.db.read_cube(head.root, address(left))?)?;
    let saved_right = bands::decode(
        &site,
        right,
        writer.db.read_cube(head.root, address(right))?,
    )?;
    let water_left = saved_left
        .archive
        .as_ref()
        .unwrap()
        .exact
        .as_ref()
        .unwrap()
        .data[15]
        .env
        .water
        .depth;
    let water_right = saved_right
        .archive
        .as_ref()
        .unwrap()
        .exact
        .as_ref()
        .unwrap()
        .data[0]
        .env
        .water
        .depth;
    assert!((water_left - (1. - 1. / 32.)).abs() < 1e-12);
    assert!((water_right - (1. + 1. / 32.)).abs() < 1e-12);
    assert!((water_left + water_right - 2.).abs() < 1e-12);

    // Durability window: a staged retirement during cooldown or while busy
    // publishes on the first non-moving tick once ready, with no extra wait.
    let slot = map.ensure(right, 0);
    map.arrive(true)?;
    map.driver = right;
    map.replan = false;
    {
        let mut state = writer.state.lock().unwrap();
        state.busy = true;
        state.next_due = Some(Instant::now() + Duration::from_secs(60));
    }
    let mut donor_v2 = Patch::new(left, &site, 0);
    donor_v2.data[15].env.water.depth -= 3. / 32.;
    donor_v2.data[15].sync();
    map.patches[slot].data[0].env.water.depth = 1. + 3. / 32.;
    map.patches[slot].data[0].sync();
    map.patches[slot].touch_cell(2, 0);
    map.sleep_tiles(vec![(left, Archive::exact(&mut donor_v2))], false);
    assert!(map.store.as_ref().unwrap().staged.contains_key(&left));
    assert_eq!(writer.db.head()?.version, 1);

    // Writer finishes and cooldown expires: one non-moving activate publishes v2.
    {
        let mut state = writer.state.lock().unwrap();
        state.busy = false;
        state.next_due = Some(Instant::now());
    }
    map.replan = false;
    map.activate_around(Location::ZERO);
    assert!(map.store.as_ref().unwrap().staged.is_empty());
    map.store.as_ref().unwrap().flush()?;
    let head2 = writer.db.head()?;
    assert_eq!(head2.version, 2);
    let saved_left2 = bands::decode(&site, left, writer.db.read_cube(head2.root, address(left))?)?;
    let saved_right2 = bands::decode(
        &site,
        right,
        writer.db.read_cube(head2.root, address(right))?,
    )?;
    assert!(
        (saved_left2
            .archive
            .as_ref()
            .unwrap()
            .exact
            .as_ref()
            .unwrap()
            .data[15]
            .env
            .water
            .depth
            - (1. - 3. / 32.))
            .abs()
            < 1e-12
    );
    assert!(
        (saved_right2
            .archive
            .as_ref()
            .unwrap()
            .exact
            .as_ref()
            .unwrap()
            .data[0]
            .env
            .water
            .depth
            - (1. + 3. / 32.))
            .abs()
            < 1e-12
    );
    Ok(())
}

#[test]
fn staged_retirements_merge_without_waiting_while_disk_stalls() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("no-wait-stall");
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
        water_level: Some(1.),
        ..Default::default()
    }));
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site.clone(), &path, 3, 2, 1)?);
    let writer = map.store.as_ref().unwrap().writer.clone();

    let make = |x: i128| {
        let mut t = Patch::new([x, 0], &site, 0);
        t.data[0].layer.bed -= 0.01 * (x as f64 + 1.);
        t.data[0].sync();
        ([x, 0], Archive::exact(&mut t))
    };
    let one_bytes = make(0).1.memory_bytes();
    assert!(one_bytes > 0);
    {
        let store = map.store.as_mut().unwrap();
        store.staged_limit = one_bytes * 3;
        store.hard_limit = one_bytes * 32;
    }

    // Hold the disk gate across both `staged_limit` cycles (with a bounded
    // safety timeout so a blocking regression fails quickly without deadlocking).
    // Every `sleep_tiles` call must merge into `pending` without waiting.
    const SAFETY_HOLD: Duration = Duration::from_secs(2);
    const MAX_NONBLOCKING: Duration = Duration::from_millis(200);
    let (locked_tx, locked_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let writer_bg = writer.clone();
    let holder = thread::spawn(move || {
        let _hold = writer_bg.disk.lock().unwrap();
        let _ = locked_tx.send(());
        let _ = release_rx.recv_timeout(SAFETY_HOLD);
    });
    locked_rx.recv().unwrap();
    {
        let mut state = writer.state.lock().unwrap();
        state.busy = true;
        state.next_due = Some(Instant::now() + Duration::from_secs(60));
    }

    // First cycle: tiles 0..=2 hit `staged_limit` and publish into empty `pending`.
    for x in 0..=2 {
        let began = Instant::now();
        map.sleep_tiles(vec![make(x)], false);
        assert!(
            began.elapsed() < MAX_NONBLOCKING,
            "tile {x} waited {:?} while disk gate was held",
            began.elapsed()
        );
    }
    {
        let store = map.store.as_ref().unwrap();
        assert!(store.staged.is_empty());
        assert_eq!(store.waits.load(Ordering::Relaxed), 0);
        assert_eq!(writer.state.lock().unwrap().pending.len(), 3);
    }

    // Second cycle: `pending` is non-empty and the disk gate is still held.
    // Also transfer water across a retiring-to-live border so both sides must
    // merge into the same pending root with zero waits.
    let live_slot = map.ensure([6, 0], 0);
    map.patches[live_slot].data[0].env.water.depth += 0.125;
    map.patches[live_slot].touch_water(1, CellMask::ALL);
    let mut border = Patch::new([5, 0], &site, 0);
    border.data[15].env.water.depth -= 0.125;
    border.data[15].sync();
    let border_archive = Archive::exact(&mut border);

    let mut worst_call = Duration::ZERO;
    for (key, archive) in [make(3), make(4), ([5, 0], border_archive)] {
        let began = Instant::now();
        map.sleep_tiles(vec![(key, archive)], false);
        worst_call = worst_call.max(began.elapsed());
    }
    assert!(
        worst_call < MAX_NONBLOCKING,
        "sleep_tiles below hard_limit blocked for {worst_call:?} (disk held up to {SAFETY_HOLD:?})"
    );
    {
        let store = map.store.as_ref().unwrap();
        assert!(store.staged.is_empty());
        assert_eq!(store.staged_bytes, 0);
        assert_eq!(store.waits.load(Ordering::Relaxed), 0);
        assert!(!store.warned_limit);
        let state = writer.state.lock().unwrap();
        assert_eq!(state.pending.len(), 7);
        assert!(state.pending.contains_key(&[5, 0]));
        assert!(state.pending.contains_key(&[6, 0]));
    }
    writer.state.lock().unwrap().busy = false;
    let _ = release_tx.send(());
    holder.join().unwrap();

    // The slot opens again only when the last handle to its database is gone.
    drop(writer);
    map.finish_store();
    let reopened = Store::open(site, &path, 3, 2, 1)?;
    let mut water_delta = 0.;
    for x in 0..=6 {
        let saved = reopened.read([x, 0])?.expect("every merged tile durable");
        if x <= 4 {
            let bed = saved.archive.as_ref().unwrap().exact.as_ref().unwrap().data[0]
                .layer
                .bed;
            assert!((bed + 0.01 * (x as f64 + 1.)).abs() < 1e-12);
        } else {
            water_delta += saved.difference().water_m3;
        }
    }
    assert!(
        water_delta.abs() < 1e-12,
        "border transfer across merged batch must close: {water_delta}"
    );
    Ok(())
}

#[test]
fn staged_retirements_wait_only_at_hard_pending_limit() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("hard-limit");
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column::default()));
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site.clone(), &path, 3, 2, 1)?);
    let writer = map.store.as_ref().unwrap().writer.clone();

    let make = |x: i128| {
        let mut t = Patch::new([x, 0], &site, 0);
        t.data[0].layer.bed -= 0.01 * (x as f64 + 1.);
        t.data[0].sync();
        ([x, 0], Archive::exact(&mut t))
    };
    let one_bytes = make(0).1.memory_bytes();
    assert!(one_bytes > 0);
    {
        let store = map.store.as_mut().unwrap();
        store.staged_limit = one_bytes * 2;
        store.hard_limit = one_bytes * 6;
    }

    const HOLD: Duration = Duration::from_millis(120);
    let (locked_tx, locked_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let writer_bg = writer.clone();
    let holder = thread::spawn(move || {
        let _hold = writer_bg.disk.lock().unwrap();
        let _ = locked_tx.send(());
        let _ = release_rx.recv();
    });
    locked_rx.recv().unwrap();
    {
        let mut state = writer.state.lock().unwrap();
        state.busy = true;
        state.next_due = Some(Instant::now() + Duration::from_secs(60));
    }

    // Two full `staged_limit` merges (4 tiles in `pending`) stay below `hard_limit`
    // and never wait.
    for x in 0..=3 {
        let began = Instant::now();
        map.sleep_tiles(vec![make(x)], false);
        assert!(began.elapsed() < HOLD / 2);
    }
    {
        let store = map.store.as_ref().unwrap();
        assert_eq!(store.waits.load(Ordering::Relaxed), 0);
        assert!(!store.warned_limit);
        assert_eq!(writer.state.lock().unwrap().pending.len(), 4);
    }

    // Tile 4 stages (projected = 5 < 6). Tile 5 hits `hard_limit` (projected = 6):
    // `save_tiles` logs once and blocks on `store.flush()` for the fixed disk hold.
    map.sleep_tiles(vec![make(4)], false);
    assert_eq!(map.store.as_ref().unwrap().waits.load(Ordering::Relaxed), 0);
    writer.state.lock().unwrap().busy = false;
    let waits = map.store.as_ref().unwrap().waits.clone();
    let done = Arc::new(AtomicBool::new(false));
    let done_bg = done.clone();
    let releaser = thread::spawn(move || {
        while waits.load(Ordering::Relaxed) == 0 && !done_bg.load(Ordering::Relaxed) {
            thread::yield_now();
        }
        if waits.load(Ordering::Relaxed) > 0 {
            thread::sleep(HOLD);
        }
        let _ = release_tx.send(());
    });
    let began = Instant::now();
    map.sleep_tiles(vec![make(5)], false);
    let waited = began.elapsed();
    done.store(true, Ordering::Relaxed);
    releaser.join().unwrap();
    holder.join().unwrap();

    assert!(
        waited >= HOLD - Duration::from_millis(20),
        "hard-limit flush should wait for the {HOLD:?} disk hold, took {waited:?}"
    );
    {
        let store = map.store.as_ref().unwrap();
        assert!(store.staged.is_empty());
        assert_eq!(store.waits.load(Ordering::Relaxed), 1);
        assert!(store.warned_limit);
        let recorded = Duration::from_nanos(store.wait_ns.load(Ordering::Relaxed));
        assert!(
            recorded >= HOLD - Duration::from_millis(20),
            "recorded store wait {recorded:?} must include the {HOLD:?} stall"
        );
    }
    map.flush()?;
    for x in 0..=5 {
        let saved = map
            .store
            .as_ref()
            .unwrap()
            .read([x, 0])?
            .expect("every retired tile durable");
        let bed = saved.archive.as_ref().unwrap().exact.as_ref().unwrap().data[0]
            .layer
            .bed;
        assert!((bed + 0.01 * (x as f64 + 1.)).abs() < 1e-12);
    }
    Ok(())
}

#[test]
fn stalled_pending_and_staged_tiles_all_save_on_quit() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("quit-after-stall");
    let site = Site::new(Arc::new(|_: [f64; 2]| crate::Column {
        water_level: Some(1.),
        ..Default::default()
    }));
    let mut map = Atlas::new(site.clone());
    map.store = Some(Store::open(site.clone(), &path, 3, 2, 1)?);
    let writer = map.store.as_ref().unwrap().writer.clone();

    let make_bed = |x: i128| {
        let mut t = Patch::new([x, 0], &site, 0);
        t.data[0].layer.bed -= 0.02 * (x as f64 + 1.);
        t.data[0].sync();
        ([x, 0], Archive::exact(&mut t))
    };
    let one_bytes = make_bed(0).1.memory_bytes();
    {
        let store = map.store.as_mut().unwrap();
        store.staged_limit = one_bytes * 2;
        store.hard_limit = one_bytes * 32;
    }

    let (locked_tx, locked_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let writer_bg = writer.clone();
    let holder = thread::spawn(move || {
        let _hold = writer_bg.disk.lock().unwrap();
        let _ = locked_tx.send(());
        let _ = release_rx.recv();
    });
    locked_rx.recv().unwrap();
    {
        let mut state = writer.state.lock().unwrap();
        state.busy = true;
        state.next_due = Some(Instant::now() + Duration::from_secs(60));
    }

    // Put tiles 0..=1 into `pending` (via `staged_limit`), tile 2 into `staged`
    // (below `staged_limit`), and edit a live neighbour `[3, 0]` that received
    // water from staged tile `[2, 0]`.
    map.sleep_tiles(vec![make_bed(0), make_bed(1)], false);
    let live_slot = map.ensure([3, 0], 0);
    map.patches[live_slot].data[0].env.water.depth += 0.25;
    map.patches[live_slot].touch_water(1, CellMask::ALL);
    let mut staged_tile = Patch::new([2, 0], &site, 0);
    staged_tile.data[15].env.water.depth -= 0.25;
    staged_tile.data[15].sync();
    map.sleep_tiles(vec![([2, 0], Archive::exact(&mut staged_tile))], false);
    {
        let store = map.store.as_ref().unwrap();
        assert_eq!(store.waits.load(Ordering::Relaxed), 0);
        assert_eq!(store.staged.len(), 1);
        assert_eq!(writer.state.lock().unwrap().pending.len(), 2);
    }

    // Release the disk shortly after quit begins so `finish_store` drains
    // `pending`, `staged`, and the live border neighbour into one durable root.
    writer.state.lock().unwrap().busy = false;
    let releaser = thread::spawn(move || {
        thread::sleep(Duration::from_millis(60));
        let _ = release_tx.send(());
    });
    map.finish_store();
    releaser.join().unwrap();
    holder.join().unwrap();
    drop(writer);

    let reopened = Store::open(site, &path, 3, 2, 1)?;
    let mut water_delta = 0.;
    for x in 0..=3 {
        let saved = reopened
            .read([x, 0])?
            .expect("tile saved on quit after stall");
        if x <= 1 {
            let bed = saved.archive.as_ref().unwrap().exact.as_ref().unwrap().data[0]
                .layer
                .bed;
            assert!((bed + 0.02 * (x as f64 + 1.)).abs() < 1e-12);
        } else {
            water_delta += saved.difference().water_m3;
        }
    }
    assert!(
        water_delta.abs() < 1e-12,
        "staged + live border transfer must balance on quit: {water_delta}"
    );
    Ok(())
}

#[test]
fn saved_drive_matches_across_reply_timing() -> io::Result<()> {
    use std::sync::Condvar;

    #[derive(Clone, Copy)]
    enum Mode {
        Immediate,
        Delayed,
        Reordered,
        Late,
    }

    struct HeldReply {
        key: Key,
        result: io::Result<Tile>,
        reply: Arc<std::sync::OnceLock<io::Result<Tile>>>,
        ready_tick: usize,
    }

    struct HeldState {
        tick: usize,
        held: Vec<HeldReply>,
    }

    struct Controller {
        state: Arc<(Mutex<HeldState>, Condvar)>,
    }

    impl Controller {
        fn new(mode: Mode) -> (Self, pump::Deliver) {
            let state = Arc::new((
                Mutex::new(HeldState {
                    tick: 0,
                    held: Vec::new(),
                }),
                Condvar::new(),
            ));
            let inner = state.clone();
            let hook: pump::Deliver = Arc::new(move |key, result, reply| {
                let (lock, cv) = &*inner;
                let mut guard = lock.lock().unwrap();
                let tick = guard.tick;
                match mode {
                    Mode::Immediate => {
                        let _ = reply.set(result);
                    }
                    Mode::Delayed => {
                        guard.held.push(HeldReply {
                            key,
                            result,
                            reply,
                            ready_tick: tick + 3,
                        });
                    }
                    Mode::Reordered => {
                        // Reverse-key staggered release: odd keys arrive earlier than even keys.
                        let extra = if (key[0] + key[1]).rem_euclid(2) == 0 {
                            3
                        } else {
                            1
                        };
                        guard.held.push(HeldReply {
                            key,
                            result,
                            reply,
                            ready_tick: tick + extra,
                        });
                    }
                    Mode::Late => {
                        // Delayed past REVEAL_S (0.25 s = 7.5 ticks at 30 Hz).
                        guard.held.push(HeldReply {
                            key,
                            result,
                            reply,
                            ready_tick: tick + 12,
                        });
                    }
                }
                cv.notify_all();
            });
            (Self { state }, hook)
        }

        fn advance_and_release(&self, tick: usize, mode: Mode, store: &Store) {
            let (lock, cv) = &*self.state;
            let deadline = Instant::now() + Duration::from_secs(10);
            if matches!(mode, Mode::Immediate) {
                // Wait until all currently sent reads have finished in immediate mode.
                let mut guard = lock.lock().unwrap();
                guard.tick = tick;
                while store
                    .reads
                    .active
                    .values()
                    .chain(store.reads.preview.values())
                    .any(|r| r.reply_pending())
                    && Instant::now() < deadline
                {
                    let (g, _) = cv.wait_timeout(guard, Duration::from_millis(2)).unwrap();
                    guard = g;
                }
                return;
            }
            // Wait until every active read already sent to the reader has reached
            // the delivery buffer before advancing `tick`, so OS scheduling jitter
            // cannot push a `Delayed`/`Reordered` reply past `REVEAL_S`.
            let mut guard = lock.lock().unwrap();
            if matches!(mode, Mode::Delayed | Mode::Reordered) {
                while store
                    .reads
                    .active
                    .iter()
                    .any(|(&k, r)| r.reply_pending() && !guard.held.iter().any(|h| h.key == k))
                    && Instant::now() < deadline
                {
                    let (g, _) = cv.wait_timeout(guard, Duration::from_millis(2)).unwrap();
                    guard = g;
                }
            }
            guard.tick = tick;
            if matches!(mode, Mode::Reordered) {
                guard.held.sort_by_key(|a| std::cmp::Reverse(a.key));
            }
            let mut rest = Vec::new();
            for item in guard.held.drain(..) {
                if item.ready_tick <= tick {
                    let _ = item.reply.set(item.result);
                } else {
                    rest.push(item);
                }
            }
            guard.held = rest;
        }

        fn release_all(&self) {
            let (lock, _) = &*self.state;
            let mut guard = lock.lock().unwrap();
            for item in guard.held.drain(..) {
                let _ = item.reply.set(item.result);
            }
        }
    }

    #[derive(Clone, Debug, PartialEq)]
    struct StepTrace {
        tick: usize,
        active_tiles: usize,
        dynamic_tiles: usize,
        refreshed_cells: usize,
        transferred_m3: u64,
        moved_snow_m3: u64,
        snow_swe_m3: u64,
        water_m3: u64,
        snow_steps: usize,
        pos_cell: [i128; 2],
        pos_local: [u64; 3],
        rot: [u64; 4],
    }

    let terrain = |[x, z]: [f64; 2]| {
        let slope = 0.015 * z + 0.008 * x.sin();
        let puddle = (z - 12.).abs() < 6. && x.abs() < 8.;
        crate::Column {
            height: slope,
            soil: [0., 0.15, 0.25, 0.],
            moisture: 0.25,
            water_level: puddle.then_some(slope + 0.04),
            snow_depth: if !puddle { 0.10 } else { 0. },
            snow_density: 260.,
            steepest: 0.,
            ..Default::default()
        }
    };

    let dt = 1. / 30.;
    let dir = tempfile::tempdir()?;
    let seed_path = dir.path().join("seed");
    {
        let mut seed = crate::Domain::new_with_pickup(terrain);
        seed.open_store(&seed_path, 116, 42, 1)?;
        seed.set_weather(0., 3., false);
        for tick in 0..75 {
            seed.step(
                dt,
                crate::Controls {
                    throttle: if tick < 65 { 0.85 } else { 0. },
                    brake: tick >= 65,
                    four_wheel_drive: true,
                    ..Default::default()
                },
            );
        }
        seed.close_store()?;
    }

    let copy_slot = |from: &Path, to: &Path| -> io::Result<()> {
        if from.is_dir() {
            std::fs::create_dir_all(to)?;
            for entry in std::fs::read_dir(from)? {
                let entry = entry?;
                let src = entry.path();
                let dst = to.join(entry.file_name());
                if src.is_dir() {
                    std::fs::create_dir_all(&dst)?;
                    for sub in std::fs::read_dir(&src)? {
                        let sub = sub?;
                        std::fs::copy(sub.path(), dst.join(sub.file_name()))?;
                    }
                } else {
                    std::fs::copy(&src, &dst)?;
                }
            }
        } else {
            std::fs::copy(from, to)?;
        }
        Ok(())
    };

    struct RunOut {
        traces: Vec<StepTrace>,
        saved: Vec<(Key, Vec<u64>)>,
        stats: Loading,
        inv_before: crate::Inventory,
        inv_after: crate::Inventory,
    }

    let run = |name: &str, mode: Mode| -> io::Result<RunOut> {
        let slot = dir.path().join(name);
        copy_slot(&seed_path, &slot)?;
        let mut world = crate::Domain::new_with_pickup(terrain);
        world.open_store(&slot, 116, 42, 1)?;
        world.set_weather(0., 3., false);
        let inv_before = world.inventory();
        let (ctrl, hook) = Controller::new(mode);
        let writer = world.bed.map.store.as_ref().unwrap().writer.clone();
        *writer.deliver.lock().unwrap() = Some(hook);
        if !matches!(mode, Mode::Immediate) {
            writer.state.lock().unwrap().recent.clear();
        }
        let waits_before = world.loading().waits;
        let mut traces = Vec::with_capacity(120);
        for tick in 0..120 {
            if let Some(store) = world.bed.map.store.as_ref() {
                ctrl.advance_and_release(tick, mode, store);
            }
            // Second observer pans ahead, moves away during turnaround, then returns.
            let obs_z = if tick < 55 {
                10. + 0.45 * tick as f64
            } else if tick < 75 {
                80.
            } else {
                35. - 0.5 * (tick - 75) as f64
            };
            world.set_observers(&[Location::new(3.5, 0., obs_z)]);
            let controls = if tick < 55 {
                crate::Controls {
                    throttle: 0.8,
                    four_wheel_drive: true,
                    ..Default::default()
                }
            } else if tick < 75 {
                crate::Controls {
                    brake: true,
                    four_wheel_drive: true,
                    ..Default::default()
                }
            } else {
                crate::Controls {
                    throttle: -0.65,
                    four_wheel_drive: true,
                    ..Default::default()
                }
            };
            world.step(dt, controls);
            // Simulate writer timing divergence at turnaround: in delayed/reordered
            // runs, clear recent cache so returning tiles read from disk, while
            // immediate keeps staged/recent tiles in memory.
            if tick == 70 && !matches!(mode, Mode::Immediate) {
                if !matches!(mode, Mode::Late) {
                    ctrl.release_all();
                }
                world
                    .bed
                    .map
                    .store
                    .as_ref()
                    .unwrap()
                    .writer
                    .state
                    .lock()
                    .unwrap()
                    .recent
                    .clear();
            }
            assert_eq!(
                world.loading().waits,
                waits_before,
                "{name} tick {tick}: simulation tick waited on disk I/O"
            );
            let d = world.diagnostics();
            let p = world.pose();
            traces.push(StepTrace {
                tick,
                active_tiles: d.active_tiles,
                dynamic_tiles: d.dynamic_tiles,
                refreshed_cells: d.refreshed_cells,
                transferred_m3: d.transferred_m3.to_bits(),
                moved_snow_m3: d.moved_snow_m3.to_bits(),
                snow_swe_m3: d.snow_swe_m3.to_bits(),
                water_m3: d.water_m3.to_bits(),
                snow_steps: d.snow_steps,
                pos_cell: p.position.cell,
                pos_local: p.position.local.map(f64::to_bits),
                rot: p.orientation.map(f64::to_bits),
            });
        }
        let stats = world.loading();
        ctrl.release_all();
        *writer.deliver.lock().unwrap() = None;
        world.flush_store()?;
        let inv_after = world.inventory();
        world.close_store()?;
        let (dormant, _) = world.bed.map.sleeping()?;
        let mut saved: Vec<(Key, Vec<u64>)> = dormant
            .iter()
            .map(|(k, a)| {
                let words = a
                    .exact
                    .as_ref()
                    .map(|e| {
                        e.data
                            .iter()
                            .flat_map(|c| {
                                [
                                    c.layer.bed.to_bits(),
                                    c.env.water.depth.to_bits(),
                                    c.env.snow_swe.to_bits(),
                                    c.layer.rut.to_bits(),
                                ]
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                (k, words)
            })
            .collect();
        saved.sort_unstable_by_key(|(k, _)| *k);
        Ok(RunOut {
            traces,
            saved,
            stats,
            inv_before,
            inv_after,
        })
    };

    let imm = run("immediate", Mode::Immediate)?;
    let del = run("delayed", Mode::Delayed)?;
    let reo = run("reordered", Mode::Reordered)?;
    let late = run("late", Mode::Late)?;

    assert_eq!(imm.stats.late_reads, 0, "immediate had late reads");
    assert_eq!(
        del.stats.late_reads, 0,
        "delayed within REVEAL_S had late reads"
    );
    assert_eq!(
        reo.stats.late_reads, 0,
        "reordered within REVEAL_S had late reads"
    );
    assert!(
        late.stats.late_reads > 0,
        "late mode must record late_reads > 0: {:?}",
        late.stats
    );
    assert!(!late.saved.is_empty());
    // Conserved world totals must balance even when replies arrive late past `due`.
    assert!(
        (late.inv_after.water_equivalent_m3() - late.inv_before.water_equivalent_m3()).abs() < 1e-4,
        "late mode water imbalance: before={} after={}",
        late.inv_before.water_equivalent_m3(),
        late.inv_after.water_equivalent_m3()
    );
    for k in 0..4 {
        assert!(
            (late.inv_after.minerals_m3[k] - late.inv_before.minerals_m3[k]).abs() < 1e-4,
            "late mode mineral {k} imbalance: before={} after={}",
            late.inv_before.minerals_m3[k],
            late.inv_after.minerals_m3[k]
        );
    }

    for (label, other) in [("delayed", &del), ("reordered", &reo)] {
        if let Some((a, b)) = imm
            .traces
            .iter()
            .zip(other.traces.iter())
            .find(|(a, b)| a != b)
        {
            panic!(
                "first divergence immediate vs {label} at tick {}:\n  immediate: {a:?}\n  {label}: {b:?}",
                a.tick
            );
        }
        assert_eq!(
            imm.saved.len(),
            other.saved.len(),
            "saved tile count differed vs {label}"
        );
        for ((ka, wa), (kb, wb)) in imm.saved.iter().zip(other.saved.iter()) {
            assert_eq!(
                (ka, wa),
                (kb, wb),
                "saved ground differed at {ka:?} vs {label}"
            );
        }
    }
    Ok(())
}

#[test]
fn periodic_and_cloud_saves_do_not_install_before_due() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("due");
    let site = |_: [f64; 2]| crate::Column::default();
    let key = [40, 0];
    let target = Location::at_cell(key[0] * SIDE as i128, 0);
    {
        let mut w = crate::Domain::new_empty(site);
        w.open_store(&path, 116, 42, 1)?;
        let slot = w.bed.map.ensure(key, 0);
        w.bed.map.patches[slot].data[53].layer.bed -= 0.25;
        w.bed.map.patches[slot].data[53].sync();
        w.bed.map.patches[slot].data[53].env.water.depth = 0.5;
        w.bed.map.patches[slot].touch_water(1, CellMask::ALL);
        w.close_store()?;
    }

    // Subcase A: periodic save and cloud save before `due` leave the tile on
    // its preview; advancing simulated time past `REVEAL_S` installs it at
    // the same elapsed time across 30, 60 and 144 Hz.
    for hz in [30u32, 60, 144] {
        let copy = dir.path().join(format!("due-{hz}"));
        std::fs::copy(&path, &copy)?;
        let mut w = crate::Domain::new_empty(site);
        w.open_store(&copy, 116, 42, 1)?;
        let dt = 1. / f64::from(hz);
        w.step_empty(dt, target);
        // Wait for background reader so the reply IS ready in memory before `due`.
        let deadline = Instant::now() + Duration::from_secs(5);
        while w
            .bed
            .map
            .store
            .as_ref()
            .unwrap()
            .reads
            .active
            .get(&key)
            .is_some_and(pump::Read::reply_pending)
            && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(1));
        }
        // Trigger a periodic save and a cloud save while still before `due`.
        w.bed.map.sleep_tiles(Vec::new(), true);
        w.bed.map.store.as_mut().unwrap().air.force_due();
        w.save_clouds(None);
        w.bed.map.drain_deferred();
        assert!(
            !w.bed.map.store.as_ref().unwrap().complete(key),
            "{hz} Hz: periodic/cloud save installed tile before due"
        );
        let preview_bed = w.bed.map.patches[w.bed.map.ids[&key]].data[53].layer.bed;
        assert!(
            (preview_bed + 0.25 / 64.).abs() < 1e-6,
            "{hz} Hz: expected step-8 preview before due, got bed={preview_bed}"
        );

        // Advance past REVEAL_S -> installs at elapsed time ~REVEAL_S (not a tick count).
        let mut elapsed = 0.;
        let mut installed_at = None;
        for _ in 0..((REVEAL_S / dt).ceil() as usize + 2) {
            w.step_empty(dt, target);
            elapsed += dt;
            if w.bed.map.store.as_ref().unwrap().complete(key) {
                installed_at = Some(elapsed);
                break;
            }
        }
        let at_s = installed_at.expect("tile did not install after REVEAL_S");
        assert!(
            at_s + 1e-9 >= REVEAL_S && at_s <= REVEAL_S + dt + 1e-9,
            "{hz} Hz: installed at {at_s:.4} s instead of REVEAL_S={REVEAL_S}"
        );
        let cell = w.bed.map.patches[w.bed.map.ids[&key]].data[53];
        assert!(
            (cell.layer.bed + 0.25).abs() < 1e-6
                && cell.env.water.depth > 0.5 / 64.
                && (w.inventory().water_equivalent_m3() - 0.5 * CELL * CELL).abs() < 1e-6,
            "{hz} Hz: exact ground did not install after due: bed={} depth={} inv={}",
            cell.layer.bed,
            cell.env.water.depth,
            w.inventory().water_equivalent_m3()
        );
        w.close_store()?;
    }

    // Subcase B: explicit flush_store() before `due` DOES install immediately.
    {
        let copy = dir.path().join("due-flush");
        std::fs::copy(&path, &copy)?;
        let mut w = crate::Domain::new_empty(site);
        w.open_store(&copy, 116, 42, 1)?;
        w.step_empty(1. / 60., target);
        assert!(!w.bed.map.store.as_ref().unwrap().complete(key));
        w.flush_store()?;
        assert!(w.bed.map.store.as_ref().unwrap().complete(key));
        let cell = w.bed.map.patches[w.bed.map.ids[&key]].data[53];
        assert!(
            (cell.layer.bed + 0.25).abs() < 1e-6
                && cell.env.water.depth > 0.1
                && (w.inventory().water_equivalent_m3() - 0.5 * CELL * CELL).abs() < 1e-6,
            "explicit flush_store did not install exact ground: bed={} depth={}",
            cell.layer.bed,
            cell.env.water.depth
        );
        w.close_store()?;
    }
    // A world record waits for edits made to a preview in its frame.
    {
        let mut w = crate::Domain::new_empty(site);
        w.open_store(&path, 116, 42, 1)?;
        w.step_empty(1. / 60., target);
        let map = &mut w.bed.map;
        let tile = &mut map.patches[map.ids[&key]];
        tile.data[2].layer.bed -= 0.125;
        tile.data[2].sync();
        tile.touch_cell(map.serial, 2);
        // An independent exact sheet must not escape the same frame.
        let separate = [74, 1];
        let i = map.ensure(separate, 0);
        map.patches[i].data[7].layer.bed -= 0.35;
        map.patches[i].data[7].sync();
        map.patches[i].touch_cell(map.serial, 7);
        let store = map.store.as_ref().unwrap();
        store.flush()?;
        let before = store.writer.db.head()?;
        w.save_world_record(1, b"edited");
        let store = w.bed.map.store.as_ref().unwrap();
        store.flush()?;
        assert!(!store.complete(key));
        assert_eq!(store.writer.db.head()?, before);
        assert!(
            !store
                .writer
                .db
                .read_head_cube(WORLD_METADATA)?
                .contains_key(&WORLD_RECORD)
        );
        w.flush_store()?;
        drop(w);
        let mut w = crate::Domain::new_empty(site);
        w.open_store(&path, 116, 42, 1)?;
        assert_eq!(
            w.load_world_record(|_, _, bytes| Ok(bytes.to_vec()))?,
            Some(b"edited".to_vec())
        );
        w.step_empty(1. / 60., target);
        w.flush_store()?;
        let bed = w.bed.map.patches[w.bed.map.ids[&key]].data[2].layer.bed;
        assert!((bed + 0.125).abs() < 1e-5, "edited bed {bed}");
        let map = &mut w.bed.map;
        let i = map.ensure(separate, 0);
        map.arrive(true)?;
        let bed = map.patches[i].data[7].layer.bed;
        assert!((bed + 0.35).abs() < 1e-5, "independent bed {bed}");
    }
    Ok(())
}

#[test]
fn preview_edits_survive_and_balance_on_reveal() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let dt = 1. / 60.;
    let steps_to_reveal = (REVEAL_S / dt).ceil() as usize + 2;

    // 1. Real rolling pickup tyre rut on a waking stored tile between wake and due.
    {
        let path = dir.path().join("rut");
        let soil = |_: [f64; 2]| crate::Column {
            soil: [0., 0.35, 0., 0.],
            moisture: 0.2,
            steepest: 0.,
            ..Default::default()
        };
        let key = [0, 14];
        {
            let mut seed = crate::Domain::new_empty(soil);
            seed.open_store(&path, 116, 42, 1)?;
            let slot = seed.bed.map.ensure(key, 0);
            // Distinct non-uniform edit on one corner so preview differs from exact.
            seed.bed.map.patches[slot].data[0].layer.soil[1] -= 0.1;
            seed.bed.map.patches[slot].data[0].sync();
            seed.bed.map.patches[slot].touch(1);
            seed.close_store()?;
        }
        let mut w = crate::Domain::new_with_pickup(soil);
        // Narrow active window so the rolling truck enters `key` within REVEAL_S of wake.
        let near = crate::Reach {
            x: TILE,
            z: TILE,
            ..Default::default()
        };
        w.set_resolution(crate::Resolution {
            adaptive: true,
            fine: near,
            half: near,
            quarter: near,
            eighth: near,
        });
        w.open_store(&path, 116, 42, 1)?;
        let before_inv = w.inventory();
        let mut rut_while_preview = false;
        let mut revealed = false;
        for _ in 0..360 {
            w.step(
                dt,
                crate::Controls {
                    throttle: 0.9,
                    four_wheel_drive: true,
                    ..Default::default()
                },
            );
            let pending = !w.bed.map.store.as_ref().unwrap().complete(key);
            if pending
                && let Some(&slot) = w.bed.map.ids.get(&key)
                && w.bed.map.patches[slot]
                    .data
                    .iter()
                    .any(|c| c.layer.rut > 1e-4 && c.layer.passes > 0.)
            {
                rut_while_preview = true;
            }
            if rut_while_preview && !pending {
                revealed = true;
                break;
            }
        }
        assert!(
            rut_while_preview && revealed,
            "expected real tyre rut before reveal and install after due \
             (rut_while_preview={rut_while_preview}, revealed={revealed})"
        );
        // Keep the tile resident or check it directly: its tyre rut AND corner cut both survive.
        let slot = w.bed.map.ensure(key, 0);
        let max_rut = w.bed.map.patches[slot]
            .data
            .iter()
            .map(|c| c.layer.rut)
            .fold(0., f64::max);
        assert!(max_rut > 1e-4, "tyre rut lost on reveal: max_rut={max_rut}");
        assert!(
            (w.bed.map.patches[slot].data[0].layer.soil[1] - 0.25).abs() < 0.02,
            "saved corner edit lost on reveal: {}",
            w.bed.map.patches[slot].data[0].layer.soil[1]
        );
        let after_inv = w.inventory();
        for k in 0..4 {
            assert!(
                (after_inv.minerals_m3[k] - before_inv.minerals_m3[k]).abs() < 1e-5,
                "mineral {k} imbalance after rut reveal: before={} after={}",
                before_inv.minerals_m3[k],
                after_inv.minerals_m3[k]
            );
        }
        w.flush_store()?;
        w.close_store()?;
    }

    // 2. Dug soil on a waking stored tile between wake and due.
    {
        let path = dir.path().join("dig");
        let soil = |_: [f64; 2]| crate::Column {
            soil: [0., 0.5, 0., 0.],
            moisture: 0.15,
            steepest: 0.,
            ..Default::default()
        };
        let key = [20, 0];
        let at = Location::at_cell(key[0] * SIDE as i128 + 8, 8);
        {
            let mut seed = crate::Domain::new_empty(soil);
            seed.open_store(&path, 116, 42, 1)?;
            let slot = seed.bed.map.ensure(key, 0);
            seed.bed.map.patches[slot].data[0].layer.soil[1] -= 0.15;
            seed.bed.map.patches[slot].data[0].sync();
            seed.bed.map.patches[slot].touch(1);
            seed.close_store()?;
        }
        let mut w = crate::Domain::new_empty(soil);
        w.open_store(&path, 116, 42, 1)?;
        w.step_empty(dt, at);
        assert!(!w.bed.map.store.as_ref().unwrap().complete(key));
        let before_inv = w.inventory();
        let before_h = w.sample(at).height;
        w.brush(
            at,
            crate::Brush {
                tool: crate::Tool::Excavate,
                radius: 0.45,
                strength: 1.0,
                ..Default::default()
            },
            dt,
        );
        let dug_h = w.sample(at).height;
        assert!(before_h - dug_h > 0.005, "brush did not excavate");
        assert!(!w.bed.map.store.as_ref().unwrap().complete(key));
        for _ in 0..steps_to_reveal {
            w.step_empty(dt, at);
        }
        assert!(w.bed.map.store.as_ref().unwrap().complete(key));
        let after_h = w.sample(at).height;
        assert!(
            before_h - after_h > 0.004,
            "dug soil lost on reveal: before={before_h} dug={dug_h} after={after_h}"
        );
        let after_inv = w.inventory();
        let expected_sand = before_inv.minerals_m3[1] + w.diagnostics().edit_minerals_m3[1];
        assert!(
            (after_inv.minerals_m3[1] - expected_sand).abs() < 1e-6,
            "sand balance error after dig reveal: got {} expected {expected_sand}",
            after_inv.minerals_m3[1]
        );
        w.flush_store()?;
        w.close_store()?;
    }

    // 3. Moving water on a waking stored tile between wake and due.
    {
        let path = dir.path().join("water");
        let sloped = |[x, _]: [f64; 2]| crate::Column {
            height: 0.05 * x,
            soil: [0.; 4],
            steepest: 0.,
            ..Default::default()
        };
        let key = [20, 0];
        let at = Location::at_cell(key[0] * SIDE as i128 + 10, 8);
        {
            let mut seed = crate::Domain::new_empty(sloped);
            seed.open_store(&path, 116, 42, 1)?;
            let slot = seed.bed.map.ensure(key, 0);
            seed.bed.map.patches[slot].data[0].env.water.depth = 0.2;
            seed.bed.map.patches[slot].touch_water(1, CellMask::ALL);
            seed.close_store()?;
        }
        let mut w = crate::Domain::new_empty(sloped);
        w.open_store(&path, 116, 42, 1)?;
        w.step_empty(dt, at);
        assert!(!w.bed.map.store.as_ref().unwrap().complete(key));
        let before_water = w.inventory().water_equivalent_m3();
        w.brush(
            at,
            crate::Brush {
                tool: crate::Tool::PourWater,
                radius: 0.6,
                strength: 1.5,
                ..Default::default()
            },
            0.05,
        );
        assert!(w.diagnostics().edit_water_m3 > 1e-4);
        // Step halfway to reveal so water is actively flowing on the preview, then past reveal.
        for _ in 0..steps_to_reveal {
            w.step_empty(dt, at);
        }
        assert!(w.bed.map.store.as_ref().unwrap().complete(key));
        let expected_water = before_water + w.diagnostics().edit_water_m3;
        let after_water = w.inventory().water_equivalent_m3();
        assert!(
            (after_water - expected_water).abs() < 1e-6,
            "water balance error after reveal: got {after_water} expected {expected_water}"
        );
        assert!(w.diagnostics().transferred_m3 > 0., "water did not move");
        w.flush_store()?;
        w.close_store()?;
    }
    Ok(())
}

#[test]
fn open_and_rescue_load_exact_ground_without_dropping_vehicle() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("place");
    // Firm rock base with a sharp 0.5 m step in one half of the target tile so
    // the step-8 preview differs from exact cell height by ~0.25 m without
    // soft-sand wheel sinkage masking small height shifts.
    let rock = |_: [f64; 2]| crate::Column {
        soil: [0.; 4],
        steepest: 0.,
        ..Default::default()
    };
    let spot = Location::at_cell(24 * SIDE as i128 + 10, 8);
    let spot_key = tile(spot.cell);
    {
        let mut seed = crate::Domain::new_empty(rock);
        seed.open_store(&path, 116, 42, 1)?;
        let slot = seed.bed.map.ensure(spot_key, 0);
        for z in 0..SIDE {
            for x in 0..SIDE / 2 {
                let i = z * SIDE + x;
                seed.bed.map.patches[slot].data[i].layer.bed -= 0.5;
                seed.bed.map.patches[slot].data[i].sync();
            }
        }
        seed.bed.map.patches[slot].touch(1);
        let origin_slot = seed.bed.map.ensure([0, 0], 0);
        for i in 0..32 {
            seed.bed.map.patches[origin_slot].data[i].layer.bed -= 0.4;
            seed.bed.map.patches[origin_slot].data[i].sync();
        }
        seed.bed.map.patches[origin_slot].touch(1);
        seed.close_store()?;
    }

    let dt = 1. / 60.;
    let before_reveal = (REVEAL_S / dt).floor() as usize - 2;
    let across_reveal = 6usize;
    let brake = crate::Controls {
        brake: true,
        ..Default::default()
    };

    // 1. Opening a world at an edited site: level-0 is synchronous in attach_store.
    let mut w = crate::Domain::new_with_pickup(rock);
    w.open_store(&path, 116, 42, 1)?;
    assert!(w.bed.map.store.as_ref().unwrap().complete([0, 0]));
    w.relocate(Location::ZERO, 0.);
    // Step right up to just before REVEAL_S (while outer tiles are still previews),
    // then step across REVEAL_S as outer tiles reveal.
    for _ in 0..before_reveal {
        w.step(dt, brake);
    }
    let y0 = w.pose().position.local[1];
    for _ in 0..across_reveal {
        w.step(dt, brake);
    }
    let y1 = w.pose().position.local[1];
    assert!(
        (y1 - y0).abs() < 0.002,
        "pickup moved {:.4} m across outer reveal after open",
        y1 - y0
    );

    // 2. Rescue / relocate onto a retired edited tile: load_ground_at loads exact ring.
    w.bed
        .map
        .store
        .as_ref()
        .unwrap()
        .writer
        .state
        .lock()
        .unwrap()
        .recent
        .clear();
    w.relocate(spot, 0.);
    assert!(
        w.bed.map.store.as_ref().unwrap().complete(spot_key),
        "relocate left placement tile on preview"
    );
    for _ in 0..before_reveal {
        w.step(dt, brake);
    }
    let y2 = w.pose().position.local[1];
    for _ in 0..across_reveal {
        w.step(dt, brake);
    }
    let y3 = w.pose().position.local[1];
    assert!(
        (y3 - y2).abs() < 0.002,
        "pickup moved {:.4} m across reveal after relocate/rescue",
        y3 - y2
    );
    w.close_store()?;
    Ok(())
}
