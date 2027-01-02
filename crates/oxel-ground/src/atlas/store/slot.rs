//! Only a local terrain slot can forget intermediate ticks. A host chooses
//! its own pins for connected players, replays and transfers.
use super::*;
use std::path::PathBuf;

const HISTORY: u64 = 64;
/// Bytes written after which the old roots of a slot are worth a sweep.
const SWEEP_BYTES: u64 = 32 << 20;

#[derive(Default)]
pub(super) struct Space {
    pub(super) collected_at: u64,
    pub(super) written: u64,
}

impl Space {
    // Don't put an optional sweep in front of a save. Once the next
    // allocation can fill a quarter of the slot, collect more often.
    pub(super) fn due(
        &self,
        version: u64,
        bytes: u64,
        limit: u64,
        incoming: u64,
        closing: bool,
    ) -> bool {
        let pressure = incoming.saturating_mul(4);
        let next = bytes.saturating_add(pressure);
        // A collection rewrites pages across the file. Leave it to the
        // next visit if even doubling the projected use fits this slot.
        version > 1
            && (!closing || next > limit / 2)
            && next >= limit / 4
            && (self.collected_at == 0
                || bytes.saturating_sub(self.collected_at) > limit / 64
                || pressure >= limit - bytes
                || self.written >= SWEEP_BYTES
                || version.is_multiple_of(HISTORY))
    }

    pub(super) fn collect(&mut self, db: &WorldStore, bytes: u64) -> io::Result<()> {
        let generated = db.at(0)?;
        db.collect(&[generated.ok_or_else(|| invalid("missing generated world"))?])?;
        (self.collected_at, self.written) = (bytes, 0);
        Ok(())
    }

    pub(super) fn idle_due(&self, db: &WorldStore, bytes: u64) -> io::Result<bool> {
        let version = db.head()?.version;
        // A large world can have several short visits' worth of changes
        // but a fresh in-memory counter. Two old roots are enough to start
        // reclaiming those pages before the next round of automatic saves.
        let large = bytes >= 128 << 20;
        let age = if large && self.written == 0 {
            2
        } else {
            HISTORY
        };
        Ok(
            large && self.written >= SWEEP_BYTES
                || version > age && db.at(version - age)?.is_some(),
        )
    }

    // Check after attachment and in the quiet part of the save interval.
    // The disk still remembers old roots across a series of short visits.
    pub(super) fn idle(&mut self, db: &WorldStore) -> io::Result<()> {
        match db.capacity() {
            Some((bytes, _)) if self.idle_due(db, bytes)? => self.collect(db, bytes),
            _ => Ok(()),
        }
    }

    pub(super) fn make_room(
        &mut self,
        db: &WorldStore,
        version: u64,
        incoming: usize,
        closing: bool,
    ) -> io::Result<()> {
        let Some((bytes, limit)) = db.capacity() else {
            return Ok(());
        };
        let incoming = incoming as u64;
        if bytes.max(incoming) > limit {
            let kind = io::ErrorKind::StorageFull;
            return Err(io::Error::new(kind, "world save limit reached"));
        }
        if self.due(version, bytes, limit, incoming, closing) {
            self.collect(db, bytes)?;
        }
        self.written += incoming;
        Ok(())
    }
}

impl crate::Domain {
    /// Open this map's local slot. A previous format or another world moves
    /// aside intact and its path is returned. Ordinary I/O errors propagate.
    pub fn open_slot(
        &mut self,
        path: impl AsRef<Path>,
        world: u64,
        seed: u64,
        generator: u32,
        limit_bytes: u64,
    ) -> io::Result<Option<PathBuf>> {
        self.open_slot_until(path, world, seed, generator, limit_bytes, &Arc::default())
    }

    /// As `open_slot`, with a stop flag for a world still on its opening
    /// screen. Interruption leaves the domain unattached and unmodified.
    /// Once the slot is attached the flag has no effect on saves.
    pub fn open_slot_until(
        &mut self,
        path: impl AsRef<Path>,
        world: u64,
        seed: u64,
        generator: u32,
        limit_bytes: u64,
        stop: &Arc<AtomicBool>,
    ) -> io::Result<Option<PathBuf>> {
        // A wet trail touches thousands of scattered pages at once.
        // Keep up to one quarter of the slot in memory while it is open.
        let cache = (limit_bytes / 4).clamp(PAGE_CACHE_BYTES as u64, 256 << 20) as usize;
        let room = (cache, limit_bytes);
        self.open_with(path.as_ref(), stop, |path| {
            let schema = clouds::schema();
            WorldStore::open_slot_until(path, world, seed, generator, &schema, room, stop)
                .map(|(db, previous)| (db, clouds::CLOUD, previous))
        })
    }

    pub fn set_store_limit(&mut self, bytes: u64) -> io::Result<()> {
        let store = self.bed.map.store.as_ref();
        let store = store.ok_or_else(|| invalid("no open world"))?;
        store.writer.db.set_limit(bytes)
    }

    /// Report a failure of the last automatic flush to the next map, even
    /// when the simulation and its writer are shut down on another thread.
    pub fn on_store_close_error(&mut self, report: impl FnOnce(io::Error) + Send + Sync + 'static) {
        if let Some(store) = &mut self.bed.map.store {
            store.close_error = Some(Box::new(report));
        }
    }

    /// First failed background save or read. A failed session keeps its
    /// unsaved tiles in memory and reports failure at each durability barrier.
    pub fn store_error(&self) -> Option<String> {
        let store = self.bed.map.store.as_ref()?;
        store.writer.state().error.clone()
    }
}
