//! Signed 800 m cubes in the wind chart. Ground occupies flat level zero.
//! The clock and live wakes share one commit with the cubes they stirred.
use super::{WorldStore, Writer, bands, invalid};
use oxel_chunks::{Address, Band, Merge, Quantity};
use oxel_sky::{
    billows::{
        Engines, Wakes,
        bricks::{Changes, Key, MAX_KEYS},
    },
    outlook::Clouds,
};
use std::{
    collections::BTreeSet,
    io,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) const CLOUD: Band = Band {
    quantity: 0x4300,
    step: 1,
};
// Outside the payload codec's signed cube range (±2^48).
const CLOCK: Address = Address::flat(1, [0, 0, 1 << 49]);
const VERSION: u8 = 2;

fn address(key: Key) -> Address {
    Address::flat(1, key.map(i128::from))
}

pub(super) fn owns(a: Address) -> bool {
    a == CLOCK
        || (a == Address::flat(1, a.ijh()) && a.ijh().iter().all(|i| i.unsigned_abs() <= 1 << 48))
}

pub(super) fn schema() -> Vec<Quantity> {
    let mut schema = bands::schema();
    schema.push(Quantity {
        id: CLOUD.quantity,
        merge: Merge::Replace,
    });
    schema
}

fn clock(header: &[u8]) -> io::Result<([f64; 3], Wakes)> {
    let ((version, stamp), body) =
        postcard::take_from_bytes::<(u8, [f64; 3])>(header).map_err(|_| invalid("cloud clock"))?;
    let (wakes, tail) = match version {
        1 => postcard::take_from_bytes::<Engines>(body).map(|(jets, rest)| (jets.into(), rest)),
        VERSION => postcard::take_from_bytes::<Wakes>(body),
        _ => return Err(invalid("unknown cloud format")),
    }
    .map_err(|_| invalid("cloud trails"))?;
    if !tail.is_empty() {
        return Err(invalid("trailing cloud data"));
    }
    Ok((stamp, wakes))
}

pub(super) fn open(
    path: &Path,
    world: u64,
    seed: u64,
    generator: u32,
) -> io::Result<(WorldStore, Band)> {
    let open = |schema: &[Quantity]| {
        WorldStore::open_bounded(
            path,
            world,
            seed,
            generator,
            schema,
            super::PAGE_CACHE_BYTES,
        )
    };
    let mut schema = schema();
    match open(&schema) {
        Ok(db) => Ok((db, CLOUD)),
        // A schema is part of an immutable world identity. In a pre-cloud
        // world use its existing Replace metadata band on the air level only.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            schema.pop();
            Ok((
                open(&schema).map_err(|_| e)?,
                Band {
                    quantity: 0,
                    step: 1,
                },
            ))
        }
        Err(e) => Err(e),
    }
}

#[derive(Default)]
pub(super) struct Cursor {
    source: Option<Arc<()>>,
    generation: u64,
    keys: BTreeSet<Key>,
}

impl Writer {
    fn cloud_keys(&self, root: oxel_chunks::Digest) -> io::Result<BTreeSet<Key>> {
        let start = self
            .db
            .at(0)?
            .ok_or_else(|| invalid("missing first world commit"))?;
        let mut keys = BTreeSet::new();
        self.db.changes(
            start.root,
            root,
            address([i64::MIN; 3]),
            address([i64::MAX; 3]),
            |c| {
                if c.band != self.cloud_band || !owns(c.address) {
                    return Err(invalid("unknown cloud band or address"));
                }
                if c.address != CLOCK {
                    keys.insert(c.address.ijh().map(|i| i as i64));
                    if keys.len() > MAX_KEYS {
                        return Err(invalid("too many cloud cubes"));
                    }
                }
                Ok(())
            },
        )?;
        Ok(keys)
    }

    fn read_clouds(&self, sky: &Clouds) -> io::Result<Option<Arc<Changes>>> {
        let root = self.db.head()?.root;
        let keys = self.cloud_keys(root)?;
        let Some(header) = self.db.read(root, CLOCK, self.cloud_band)? else {
            return if keys.is_empty() {
                Ok(None)
            } else {
                Err(invalid("missing cloud clock"))
            };
        };
        if header.len() > 32 * 1024 {
            return Err(invalid("oversize cloud clock"));
        }
        let (stamp, wakes) = clock(&header)?;
        let mut air =
            Changes::resume(stamp, wakes, sky).ok_or_else(|| invalid("invalid cloud wake"))?;
        let bricks = Arc::make_mut(&mut air.bricks);
        for key in keys {
            let bytes = self
                .db
                .read(root, address(key), self.cloud_band)?
                .ok_or_else(|| invalid("missing cloud cube"))?;
            bricks
                .restore(key, &bytes)
                .ok_or_else(|| invalid("invalid cloud cube"))?;
        }
        Ok(Some(Arc::new(air)))
    }

    pub(super) fn cloud_edits(
        &self,
        root: oxel_chunks::Digest,
        cursor: &Cursor,
        snapshot: Snapshot,
        writes: &mut Vec<(Address, Option<Vec<u8>>)>,
    ) -> io::Result<Cursor> {
        let band = self.cloud_band;
        let previous;
        let keys = if cursor.source.is_none() {
            previous = self.cloud_keys(root)?;
            &previous
        } else {
            &cursor.keys
        };
        let mut next = Cursor::default();
        if let Some(air) = snapshot.0 {
            let same = cursor
                .source
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(s, &air.source));
            let since = if same && cursor.generation <= air.bricks.generation() {
                cursor.generation
            } else {
                0
            };
            next.source = Some(air.source.clone());
            next.generation = air.bricks.generation();
            next.keys.extend(air.bricks.keys());
            let header = postcard::to_allocvec(&(VERSION, air.stamp(), &air.wakes))
                .map_err(|_| invalid("cloud clock"))?;
            if self.db.read(root, CLOCK, band)?.as_ref() != Some(&header) {
                writes.push((CLOCK, Some(header)));
            }
            for (key, _) in air.bricks.changed_since(since) {
                let mut bytes = Vec::new();
                air.bricks.write(key, &mut bytes);
                let at = address(key);
                if self.db.read(root, at, band)?.as_ref() != Some(&bytes) {
                    writes.push((at, Some(bytes)));
                }
            }
        } else if self.db.read(root, CLOCK, band)?.is_some() {
            writes.push((CLOCK, None));
        }
        for &key in keys.difference(&next.keys) {
            writes.push((address(key), None));
        }
        Ok(next)
    }
}

// None inside a submitted snapshot means that the player changed skies.
pub(super) struct Snapshot(Option<Arc<Changes>>);

struct Sent {
    at: Instant,
    source: Arc<()>,
    generation: u64,
    live: bool,
}

impl Sent {
    // Clock-only changes can wait for a flush. Save the last live puff's
    // disappearance even when it left the cloud layer without a deposit.
    fn due(&self, air: &Changes) -> bool {
        !Arc::ptr_eq(&self.source, &air.source)
            || self.at.elapsed() >= Duration::from_secs(5)
                && (self.live
                    || self.generation != air.bricks.generation()
                    || air.wakes.puffs().next().is_some())
    }
}

#[derive(Default)]
pub(super) struct Air {
    latest: Option<Snapshot>,
    sent: Option<Sent>,
    read_failed: bool,
}

impl Air {
    pub(super) fn due(&self) -> bool {
        self.latest.as_ref().is_some_and(|snapshot| {
            snapshot
                .0
                .as_ref()
                .zip(self.sent.as_ref())
                .is_none_or(|(air, last)| last.due(air))
        })
    }

    pub(super) fn force(&mut self) {
        if self.latest.is_some() {
            self.sent = None;
        }
    }

    #[cfg(test)]
    pub(super) fn force_due(&mut self) {
        self.latest.get_or_insert(Snapshot(None));
        self.sent = None;
    }

    pub(super) fn take(&mut self) -> Option<Snapshot> {
        let snapshot = self.latest.take()?;
        self.sent = snapshot.0.as_ref().map(|air| Sent {
            at: Instant::now(),
            source: air.source.clone(),
            generation: air.bricks.generation(),
            live: air.wakes.puffs().next().is_some(),
        });
        Some(snapshot)
    }
}

impl crate::Domain {
    /// Release the previous tick before updating the trail. Between saves
    /// the writer need not force a copy of every live puff on every tick.
    pub fn update_clouds(&mut self, air: &mut Arc<Changes>, step: impl FnOnce(&mut Changes)) {
        if let Some(store) = &mut self.bed.map.store {
            store.air.latest = None;
        }
        step(Arc::make_mut(air));
        self.save_clouds(Some(air));
    }

    /// Publish the latest air to the same writer as the ground. Coalesce
    /// ticks between autosaves. Explicit flush and world exit always drain it.
    pub fn save_clouds(&mut self, changes: Option<&Arc<Changes>>) {
        let Some(store) = &mut self.bed.map.store else {
            return;
        };
        // Keep the unreadable snapshot intact while ground saves continue.
        if store.air.read_failed {
            return;
        }
        store.air.latest = Some(Snapshot(changes.cloned()));
        if store.air.due() {
            // Include live changes and respect incomplete ground reads even
            // when it is the sky, not a moving observer, that triggered a save.
            self.bed.map.sleep_tiles(Vec::new(), true);
        }
    }

    /// Restore one complete snapshot relative to the new weather sample.
    pub fn load_clouds(&mut self, sky: &Clouds) -> io::Result<Option<Arc<Changes>>> {
        let Some(store) = &self.bed.map.store else {
            return Ok(None);
        };
        if store.air.latest.is_some() {
            self.flush_store()?;
        } else {
            let needs_flush = {
                let state = store.writer.state.lock().expect("store lock");
                state.busy
                    || !state.pending.is_empty()
                    || state.air.is_some()
                    || state.clock.is_some()
                    || state.error.is_some()
            };
            if needs_flush {
                store.flush()?;
            }
        }
        let store = self.bed.map.store.as_mut().expect("attached");
        let result = store.writer.read_clouds(sky);
        store.air.read_failed = result.is_err();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Domain, Location};
    use oxel_chunks::Edit;
    use oxel_sky::billows::Habit;

    fn world() -> Domain {
        Domain::new_empty(|_: [f64; 2]| Column::default())
    }

    fn air(sky: &Clouds, x: f64) -> Arc<Changes> {
        let at = Location::new(x, 3000., 0.);
        let blow = sky.blow(at, [0., -4e6, 0.], 60., [9e10, 1500.]);
        let mut air = Changes::new(sky.pattern.age() - 21.);
        air.step(sky, &Habit::default(), 1., &[blow]);
        assert!(air.bricks.keys().next().is_some());
        Arc::new(air)
    }

    fn cubes(air: &Changes) -> std::collections::BTreeMap<Key, Vec<u8>> {
        air.bricks
            .keys()
            .map(|key| {
                let mut bytes = Vec::new();
                assert!(air.bricks.write(key, &mut bytes));
                (key, bytes)
            })
            .collect()
    }

    #[test]
    fn version_one_exhaust_survives_the_addition_of_smoke() -> io::Result<()> {
        let puff = (
            [1_f64, 2., 3000.],
            3_f64,
            [0_f64; 2],
            false,
            5_f64,
            [0_f64; 3],
            10_f64,
            0_f64,
            1_f64,
            None::<f64>,
        );
        let row = (vec![puff], [1_f64, 2., 3000.], 0.1_f64, true);
        let mut bytes =
            postcard::to_allocvec(&(1_u8, [0_f64; 3], vec![row], Vec::<()>::new())).unwrap();
        let (stamp, wakes) = clock(&bytes)?;
        let air = Changes::resume(stamp, wakes, &world().clouds()).unwrap();
        let puff = air.wakes.puffs().next().unwrap();
        assert_eq!(puff.at, [1., 2., 3000.]);
        assert_eq!(puff.haze(), 0.);
        bytes.push(0);
        assert!(clock(&bytes).is_err());
        Ok(())
    }

    #[test]
    fn deferred_air_retries_at_rest_and_a_failed_writer_releases_it() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut w = world();
        w.open_store(dir.path().join("deferred"), 1, 2, 3)?;
        let sky = w.clouds();
        let first = air(&sky, 1.);
        let store = w.bed.map.store.as_mut().unwrap();
        let writer = store.writer.clone();
        let gate = writer.disk.lock().unwrap();
        // The read that held up publication has finished without a tile moving.
        store.air.latest = Some(Snapshot(Some(first.clone())));
        w.bed.map.sleep_tiles(Vec::new(), false);
        {
            let mut state = writer.state.lock().unwrap();
            assert!(state.air.is_some());
            state.fail(io::Error::other("disk full"));
        }
        drop(gate);
        assert_eq!(Arc::strong_count(&first), 1);
        let next = air(&sky, 2.);
        w.save_clouds(Some(&next));
        assert_eq!(Arc::strong_count(&next), 1);
        assert!(w.flush_store().is_err());
        Ok(())
    }

    #[test]
    fn one_dirty_signal_publishes_the_air_and_the_ground_in_one_root() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut w = world();
        w.open_store(dir.path().join("shared"), 1, 2, 3)?;
        let sky = w.clouds();
        let writer = w.bed.map.store.as_ref().unwrap().writer.clone();
        let before = writer.db.head()?;
        let key = [-1, 0];
        let i = w.bed.map.ensure(key, 0);
        let gate = writer.disk.lock().unwrap();
        let mut last = None;
        for x in [-5000., 5000.] {
            let map = &mut w.bed.map;
            map.serial += 1;
            let patch = &mut map.patches[i];
            patch.data[0].env.water.depth += 0.125;
            patch.touch_cell(map.serial, 0);
            last = Some(air(&sky, x));
            w.save_clouds(last.as_ref());
        }
        drop(gate);
        let store = w.bed.map.store.as_ref().unwrap();
        store.flush()?;
        let after = writer.db.head()?;
        assert_eq!(after.version, before.version + 1);
        assert_eq!(after.parent, before.root);
        let saved = writer
            .db
            .read_cube(after.root, super::super::address(key))?;
        let tile = bands::decode(&writer.site, key, saved)?;
        let mut patch = super::super::Patch::new(key, &writer.site, 0);
        tile.archive.unwrap().restore(&mut patch);
        assert_eq!(patch.data[0].env.water.depth, 0.25);
        assert_eq!(
            cubes(&writer.read_clouds(&sky)?.unwrap()),
            cubes(&last.unwrap())
        );
        Ok(())
    }

    #[test]
    fn changed_cubes_live_wakes_and_clock_reopen_together() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("air");
        let mut w = world();
        w.open_store(&path, 1, 2, 3)?;
        let mut sky = w.clouds();
        assert!(w.load_clouds(&sky)?.is_none());
        sky.pattern.drift([15., -10.], 48.);
        let mut a = air(&sky, -5000.);
        w.save_clouds(Some(&a));
        w.flush_store()?;
        let last = w.bed.map.store.as_mut().unwrap().air.sent.as_mut().unwrap();
        last.at -= Duration::from_secs(6);
        assert!(!last.due(&a));
        let at = Location::new(1250., 3200., -2020.);
        let jet = sky.blow(at, [0., -4e6, 0.], 25., [1.2e10, 550.]);
        sky.pattern.drift([15., -10.], 0.2);
        use oxel_sky::billows::Cargo;
        let fire = sky.blow(at, [0.; 3], 3., [1e6, 0.]);
        let wash = sky.blow(at, [0., 500., 0.], 10., [0.; 2]);
        Arc::make_mut(&mut a).stir(
            &sky,
            &Habit::default(),
            0.2,
            [
                (jet, Cargo::Exhaust),
                (fire, Cargo::Smoke(0.1)),
                (wash, Cargo::Dust(0.4)),
            ]
            .into_iter(),
        );
        assert!(a.wakes.puffs().any(|p| p.haze() > 0.));
        assert!(a.wakes.puffs().any(|p| p.haze() < 0.));
        assert!(a.wakes.puffs().next().is_some());
        assert!(last.due(&a));
        last.at = Instant::now();
        w.save_clouds(Some(&a));
        drop(w); // A final tick between autosaves must survive exit.
        let mut w = world();
        assert!(w.open_store(&path, 1, 3, 3).is_err());
        w.open_store(&path, 1, 2, 3)?;
        let mut fresh = w.clouds();
        let mut b = w.load_clouds(&fresh)?.unwrap();
        b.align(&mut fresh);
        assert_eq!(sky.within(at), fresh.within(at));
        assert_eq!(a.stamp(), b.stamp());
        assert!(a.wakes.puffs().eq(b.wakes.puffs()));
        assert_eq!(cubes(&a), cubes(&b));
        fresh.pattern.drift([15., -10.], 21.);
        Arc::make_mut(&mut b).step(&fresh, &Habit::default(), 21., &[]);
        assert!(b.wakes.puffs().next().is_none());
        assert!(b.bricks.keys().count() > a.bricks.keys().count());
        w.save_clouds(Some(&b));
        assert_eq!(cubes(&b), cubes(&w.load_clouds(&fresh)?.unwrap()));
        let c = air(&fresh, 40_000.);
        w.save_clouds(Some(&c));
        assert_eq!(cubes(&c), cubes(&w.load_clouds(&fresh)?.unwrap()));
        w.save_clouds(None);
        assert!(w.load_clouds(&fresh)?.is_none());
        Ok(())
    }

    #[test]
    fn pre_cloud_world_can_keep_air_and_reject_a_broken_cube() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("old");
        drop(WorldStore::open(&path, 1, 2, 3, &bands::schema())?);
        let mut w = world();
        w.open_store(&path, 1, 2, 3)?;
        let sky = w.clouds();
        let a = air(&sky, -5000.);
        w.save_clouds(Some(&a));
        w.close_store()?;
        w.open_store(&path, 1, 2, 3)?;
        assert_eq!(cubes(&a), cubes(&w.load_clouds(&sky)?.unwrap()));
        let writer = &w.bed.map.store.as_ref().unwrap().writer;
        let edit = Edit {
            address: address(a.bricks.keys().next().unwrap()),
            band: writer.cloud_band,
            values: Some(&[1, 2, 3]),
        };
        writer.db.commit(writer.db.head()?, &[edit], &[])?;
        assert!(w.load_clouds(&sky).is_err());
        w.save_clouds(None);
        assert_eq!(
            w.load_clouds(&sky).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        Ok(())
    }

    #[test]
    fn opening_a_slot_loads_clouds_without_waiting_for_background_collection() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("air-slot");
        let mut w = world();
        w.open_slot(&path, 1, 2, 3, 64 << 20)?;
        let sky = w.clouds();
        let a = air(&sky, -5000.);
        w.save_clouds(Some(&a));
        w.flush_store()?;
        drop(w);

        let mut w = world();
        w.open_slot(&path, 1, 2, 3, 64 << 20)?;
        let writer = w.bed.map.store.as_ref().unwrap().writer.clone();
        let gate = writer.disk.lock().unwrap();
        // Queue a background attachment check behind the locked disk gate,
        // mirroring a large slot collecting old roots right after open.
        w.bed
            .map
            .store
            .as_ref()
            .unwrap()
            .send(super::super::Work::Attached)?;
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let read_sky = sky.clone();
        let reader = std::thread::spawn(move || {
            let loaded = w.load_clouds(&read_sky);
            let _ = done_tx.send(());
            (w, loaded)
        });
        let finished = done_rx.recv_timeout(Duration::from_secs(1)).is_ok();
        drop(gate);
        let (mut w, loaded) = reader.join().unwrap();
        assert!(
            finished,
            "load_clouds waited for background slot collection"
        );
        assert_eq!(cubes(&loaded?.unwrap()), cubes(&a));

        // Saving new clouds or clearing them still flushes before reading back.
        let b = air(&sky, 40_000.);
        w.save_clouds(Some(&b));
        assert_eq!(cubes(&w.load_clouds(&sky)?.unwrap()), cubes(&b));
        w.save_clouds(None);
        assert!(w.load_clouds(&sky)?.is_none());
        Ok(())
    }
}
