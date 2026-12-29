//! Only a local terrain slot can forget intermediate ticks. A host chooses
//! its own pins for connected players, replays and transfers.
use super::*;
use std::path::PathBuf;

const HISTORY: u64 = 64;

#[derive(Default)]
pub(super) struct Space {
    collected_at: u64,
    written: u64,
}

impl Space {
    // Don't put an optional sweep in front of a save. Once the next
    // allocation can fill a quarter of the slot, collect more often.
    fn due(&self, version: u64, bytes: u64, limit: u64, incoming: u64, closing: bool) -> bool {
        let growth = bytes.saturating_sub(self.collected_at);
        let pressure = incoming.saturating_mul(4);
        let next = bytes.saturating_add(pressure);
        // A collection rewrites pages across the file. Leave it to the
        // next visit if even doubling the projected use fits this slot.
        version > 1
            && (!closing || next > limit / 2)
            && next >= limit / 4
            && (self.collected_at == 0
                || growth > limit / 64
                || pressure >= limit - bytes
                || self.written >= 32 << 20
                || version.is_multiple_of(HISTORY))
    }

    fn collect(&mut self, db: &WorldStore, bytes: u64) -> io::Result<()> {
        let generated = db
            .at(0)?
            .ok_or_else(|| invalid("missing generated world"))?;
        db.collect(&[generated])?;
        self.collected_at = bytes;
        self.written = 0;
        Ok(())
    }

    fn idle_due(&self, db: &WorldStore, bytes: u64) -> io::Result<bool> {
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
        Ok((large && self.written >= 32 << 20)
            || (version > age && db.at(version - age)?.is_some()))
    }

    // Check after attachment and in the quiet part of the save interval.
    // The disk still remembers old roots across a series of short visits.
    pub(super) fn idle(&mut self, db: &WorldStore) -> io::Result<()> {
        if let Some((bytes, _)) = db.capacity()
            && self.idle_due(db, bytes)?
        {
            self.collect(db, bytes)?;
        }
        Ok(())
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
        if bytes > limit || incoming as u64 > limit {
            return Err(io::Error::new(
                io::ErrorKind::StorageFull,
                "world save limit reached",
            ));
        }
        if self.due(version, bytes, limit, incoming as u64, closing) {
            self.collect(db, bytes)?;
        }
        self.written = self.written.saturating_add(incoming as u64);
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
        if self.store_enabled() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "a world is open",
            ));
        }
        let path = path.as_ref();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let (db, previous) = WorldStore::open_slot_until(
            path,
            world,
            seed,
            generator,
            &clouds::schema(),
            // A wet trail touches thousands of scattered pages at once.
            // Keep up to one quarter of the slot in memory while it is open.
            (
                (limit_bytes / 4).clamp(PAGE_CACHE_BYTES as u64, 256 << 20) as usize,
                limit_bytes,
            ),
            stop,
        )?;
        let store = Store::from_db(self.bed.map.site.clone(), db, clouds::CLOUD, stop)?;
        self.attach_store(store, stop)?;
        Ok(previous)
    }

    pub fn set_store_limit(&mut self, bytes: u64) -> io::Result<()> {
        let store = self
            .bed
            .map
            .store
            .as_ref()
            .ok_or_else(|| invalid("no open world"))?;
        store.writer.db.set_limit(bytes)
    }

    /// Report a failure of the last automatic flush to the next map, even
    /// when the simulation and its writer are shut down on another thread.
    pub fn on_store_close_error(&mut self, report: impl FnOnce(io::Error) + Send + Sync + 'static) {
        if let Some(store) = self.bed.map.store.as_mut() {
            store.close_error = Some(Box::new(report));
        }
    }

    /// First failed background save or read. A failed session keeps its
    /// unsaved tiles in memory and reports failure at each durability barrier.
    pub fn store_error(&self) -> Option<String> {
        let store = self.bed.map.store.as_ref()?;
        store.writer.state.lock().expect("store lock").error.clone()
    }
}

#[test]
fn the_former_inventory_is_put_aside_before_reading_tiles() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let mut previous = clouds::schema();
    previous.retain(|q| q.id != far::BAND.quantity);
    drop(WorldStore::open(&path, 4, 2, 1, &previous)?);
    let bytes = std::fs::read(&path)?;
    let mut world = crate::Domain::new_empty(|_: [f64; 2]| crate::Column::default());
    let backup = world.open_slot(&path, 4, 2, 1, 16_000_000)?.unwrap();
    assert_eq!(std::fs::read(backup)?, bytes);
    world.close_store()?;
    assert!(world.open_slot(&path, 4, 2, 1, 16_000_000)?.is_none());
    Ok(())
}

#[test]
fn a_wet_trail_releases_old_roots_before_the_next_large_allocation() {
    let mut space = Space::default();
    let limit = 512_000_000;
    let small = 68 << 20;
    let larger = 136 << 20;
    let incoming = 6 << 20;
    assert!(!space.due(17, small, limit, incoming, false));
    assert!(space.due(18, larger, limit, incoming, false));
    space.collected_at = larger;
    assert!(!space.due(19, larger, limit, incoming, false));
    space.written = 6 * incoming;
    assert!(space.due(24, larger, limit, incoming, false));
}

#[test]
fn pressure_releases_intermediate_ticks_before_the_first_64() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut world = crate::Domain::new_empty(|_: [f64; 2]| crate::Column {
        soil: [0., 0.35, 0., 0.],
        ..Default::default()
    });
    world.open_slot(dir.path().join("slot"), 4, 2, 1, 16_000_000)?;
    for _ in 0..3 {
        world.brush(
            Location::ZERO,
            crate::Brush {
                tool: crate::Tool::Excavate,
                ..Default::default()
            },
            0.1,
        );
        world.flush_store()?;
    }
    let writer = &world.bed.map.store.as_ref().unwrap().writer;
    let head = writer.db.head()?;
    assert!(head.version >= 2 && head.version < 64);
    let (bytes, _) = writer.db.capacity().unwrap();
    writer.db.set_limit(bytes * 3)?;
    Space::default().make_room(&writer.db, head.version, 1000, false)?;
    assert_eq!(writer.db.head()?, head);
    assert!(writer.db.at(0)?.is_some());
    assert!(writer.db.at(1)?.is_none());
    writer.db.set_limit(16_000_000)?;
    Ok(())
}

#[test]
fn closing_a_busy_slot_leaves_optional_collection_for_next_time() {
    let space = Space {
        collected_at: 142_610_432,
        written: 35_000_000,
    };
    let bytes = 213_409_792;
    let incoming = 6 << 20;
    let limit = 750_000_000;
    assert!(space.due(177, bytes, limit, incoming, false));
    assert!(!space.due(177, bytes, limit, incoming, true));
    assert!(space.due(177, bytes, bytes + 15_000_000, incoming, true));
}

#[test]
fn a_recently_collected_slot_does_not_sweep_on_the_first_edit() {
    let space = Space::default();
    assert!(!space.due(109, 284_692_480, 2_000_000_000, 14 << 20, false));
}

#[test]
fn a_wet_drive_reclaims_history_in_the_pause_between_saves() -> io::Result<()> {
    let db = WorldStore::memory(4, 2, 1, &clouds::schema())?;
    for tick in 1..=3 {
        let clock = postcard::to_allocvec(&[f64::from(tick), 0.]).unwrap();
        db.commit(
            db.head()?,
            &[Edit {
                address: PRINT_CLOCK,
                band: bands::PRINTS,
                values: Some(&clock),
            }],
            &[],
        )?;
    }
    let mut space = Space::default();
    // A 272 MiB file doubled after just 49 MiB of changes. Check the
    // retained roots on arrival and the bytes between automatic saves.
    let bytes = 272 << 20;
    assert!(space.idle_due(&db, bytes)?);
    assert!(!space.idle_due(&db, 68 << 20)?);
    space.collect(&db, bytes)?;
    assert!(!space.idle_due(&db, bytes)?);
    space.written = 3 * (11 << 20);
    assert!(space.idle_due(&db, bytes)?);
    Ok(())
}

#[test]
fn short_visits_cannot_keep_every_old_root_alive() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let mut last = None;
    for tick in 1..=67 {
        let mut world = crate::Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        let (db, old) =
            WorldStore::open_slot(&path, 4, 2, 1, &clouds::schema(), 1 << 20, 16_000_000)?;
        assert!(old.is_none());
        let stop = AtomicBool::new(false);
        let store = Store::from_db(world.bed.map.site.clone(), db, clouds::CLOUD, &stop)?;
        assert_eq!(store.clock, last);
        // The preview may still be cancelled. Even a barrier here must
        // leave its history alone. Then stall the writer through the real
        // attachment and the next tick's hand-off.
        store.flush()?;
        let writer = store.writer.clone();
        let gate = writer.disk.lock().unwrap();
        world.attach_store(store, &stop)?;
        let store = world.bed.map.store.as_mut().unwrap();
        store.writer.closing.store(true, Ordering::Relaxed);
        last = Some([f64::from(tick), 0.]);
        store.batch(Vec::new(), Default::default(), last);
        let waiting = writer.state.lock().unwrap().clock;
        let first = writer.db.at(1)?;
        drop(gate);
        assert_eq!(waiting, last);
        if tick == 66 {
            assert!(first.is_some());
        }
        store.flush()?;
        let db = &store.writer.db;
        assert_eq!(db.head()?.version, tick as u64);
        assert!(db.at(0)?.is_some());
        if tick == 67 {
            assert!(db.at(1)?.is_none());
        }
        world.bed.map.store.take();
    }
    Ok(())
}
