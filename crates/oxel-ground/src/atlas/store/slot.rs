//! Only a local terrain slot can forget intermediate ticks. A host chooses
//! its own pins for connected players, replays and transfers.
use super::*;
use std::path::PathBuf;

impl Writer {
    pub(super) fn make_room(&self, version: u64, incoming: usize) -> io::Result<()> {
        let Some((bytes, limit)) = self.db.capacity() else {
            return Ok(());
        };
        if bytes > limit || incoming as u64 > limit {
            return Err(io::Error::new(
                io::ErrorKind::StorageFull,
                "world save limit reached",
            ));
        }
        // Leave working room for copy-on-write pages. Collect on the
        // first crossing, subsequent growth and large incoming batches.
        // In a stable file also trim every 64 published revisions.
        use std::sync::atomic::Ordering::Relaxed;
        let last = self.collected_at.load(Relaxed);
        let growth = bytes.saturating_sub(last);
        let pressure = (incoming as u64).saturating_mul(4);
        if version > 1
            && bytes.saturating_add(pressure) >= limit / 4
            && (last == 0
                || growth > limit / 64
                || pressure >= limit - bytes
                || version.is_multiple_of(64))
        {
            let generated = self
                .db
                .at(0)?
                .ok_or_else(|| invalid("missing generated world"))?;
            self.db.collect(&[generated])?;
            self.collected_at.store(bytes, Relaxed);
        }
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
        let (db, previous) = WorldStore::open_slot(
            path,
            world,
            seed,
            generator,
            &clouds::schema(),
            // A wet trail touches thousands of scattered pages at once.
            // Keep up to one quarter of the slot in memory while it is open.
            (limit_bytes / 4).clamp(PAGE_CACHE_BYTES as u64, 256 << 20) as usize,
            limit_bytes,
        )?;
        self.attach_store(Store::from_db(
            self.bed.map.site.clone(),
            db,
            clouds::CLOUD,
        )?)?;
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
    writer.make_room(head.version, 1000)?;
    assert_eq!(writer.db.head()?, head);
    assert!(writer.db.at(0)?.is_some());
    assert!(writer.db.at(1)?.is_none());
    writer.db.set_limit(16_000_000)?;
    Ok(())
}
