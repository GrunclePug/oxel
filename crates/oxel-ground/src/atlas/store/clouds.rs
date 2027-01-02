//! Signed 800 m cubes in the wind chart. Ground occupies flat level zero.
//! The clock and live wakes share one commit with the cubes they stirred.
use super::{Address, Band, Change, WorldStore, Writer, bands, invalid};
use oxel_chunks::{Digest, Merge, Quantity};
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

pub(super) fn address(key: Key) -> Address {
    Address::flat(1, key.map(i128::from))
}

pub(super) fn owns(a: Address) -> bool {
    let near = a.ijh().iter().all(|i| i.unsigned_abs() <= 1 << 48);
    a == CLOCK || near && a == Address::flat(1, a.ijh())
}

pub(super) fn schema() -> Vec<Quantity> {
    let mut schema = bands::schema();
    schema.push(Quantity {
        id: CLOUD.quantity,
        merge: Merge::Replace,
    });
    schema
}

pub(super) fn clock(header: &[u8]) -> io::Result<([f64; 3], Wakes)> {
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
    let cache = super::PAGE_CACHE_BYTES;
    let open =
        |schema: &[Quantity]| WorldStore::open_bounded(path, world, seed, generator, schema, cache);
    match open(&schema()) {
        // A schema is part of an immutable world identity. In a pre-cloud
        // world use its existing Replace metadata band on the air level only.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            Ok((open(&bands::schema()).map_err(|_| e)?, bands::META))
        }
        result => Ok((result?, CLOUD)),
    }
}

/// The air that the last root holds.
#[derive(Default)]
pub(super) struct Cursor {
    air: Option<(Arc<()>, u64)>,
    keys: BTreeSet<Key>,
}

impl Writer {
    fn cloud_keys(&self, root: Digest) -> io::Result<BTreeSet<Key>> {
        let mut keys = BTreeSet::new();
        let [low, high] = [i64::MIN, i64::MAX].map(|i| address([i; 3]));
        self.db.changes(self.first()?.root, root, low, high, |c| {
            if c.band != self.cloud_band || !owns(c.address) {
                return Err(invalid("unknown cloud band or address"));
            }
            if c.address != CLOCK {
                keys.insert(c.address.ijh().map(|i| i as i64));
            }
            if keys.len() > MAX_KEYS {
                return Err(invalid("too many cloud cubes"));
            }
            Ok(())
        })?;
        Ok(keys)
    }

    pub(super) fn read_clouds(&self, sky: &Clouds) -> io::Result<Option<Arc<Changes>>> {
        let root = self.db.head()?.root;
        let keys = self.cloud_keys(root)?;
        let header = match self.db.read(root, CLOCK, self.cloud_band)? {
            None if keys.is_empty() => return Ok(None),
            header => header.ok_or_else(|| invalid("missing cloud clock"))?,
        };
        if header.len() > 32 * 1024 {
            return Err(invalid("oversize cloud clock"));
        }
        let (stamp, wakes) = clock(&header)?;
        let mut air =
            Changes::resume(stamp, wakes, sky).ok_or_else(|| invalid("invalid cloud wake"))?;
        let bricks = Arc::make_mut(&mut air.bricks);
        for key in keys {
            let bytes = self.db.read(root, address(key), self.cloud_band)?;
            let bytes = bytes.ok_or_else(|| invalid("missing cloud cube"))?;
            bricks
                .restore(key, &bytes)
                .ok_or_else(|| invalid("invalid cloud cube"))?;
        }
        Ok(Some(Arc::new(air)))
    }

    /// Adds what differs from the air of the last root.
    pub(super) fn cloud_edits(
        &self,
        root: Digest,
        last: &Cursor,
        Snapshot(air): Snapshot,
        edits: &mut Vec<Change>,
    ) -> io::Result<Cursor> {
        let band = self.cloud_band;
        let mut next = Cursor::default();
        let mut gone = match last.air {
            Some(_) => last.keys.clone(),
            None => self.cloud_keys(root)?,
        };
        let mut put = |at, bytes: Option<Vec<u8>>| {
            if self.db.read(root, at, band)? != bytes {
                edits.push((at, band, bytes));
            }
            io::Result::Ok(())
        };
        let header = air.as_ref().map(|air| {
            postcard::to_allocvec(&(VERSION, air.stamp(), &air.wakes))
                .map_err(|_| invalid("cloud clock"))
        });
        put(CLOCK, header.transpose()?)?;
        if let Some(air) = air {
            let now = air.bricks.generation();
            let since = last
                .air
                .as_ref()
                .filter(|(s, _)| Arc::ptr_eq(s, &air.source));
            let since = since.map_or(0, |&(_, since)| if since <= now { since } else { 0 });
            next.air = Some((air.source.clone(), now));
            next.keys.extend(air.bricks.keys());
            for (key, _) in air.bricks.changed_since(since) {
                let mut bytes = Vec::new();
                air.bricks.write(key, &mut bytes);
                put(address(key), Some(bytes))?;
            }
        }
        gone.retain(|key| !next.keys.contains(key));
        for key in gone {
            put(address(key), None)?;
        }
        Ok(next)
    }
}

// None inside a submitted snapshot means that the player changed skies.
pub(super) struct Snapshot(pub(super) Option<Arc<Changes>>);

pub(super) struct Sent {
    pub(super) at: Instant,
    source: Arc<()>,
    generation: u64,
    live: bool,
}

impl Sent {
    // Clock-only changes can wait for a flush. Save the last live puff's
    // disappearance even when it left the cloud layer without a deposit.
    pub(super) fn due(&self, air: &Changes) -> bool {
        !Arc::ptr_eq(&self.source, &air.source)
            || self.at.elapsed() >= Duration::from_secs(5)
                && (self.live
                    || self.generation != air.bricks.generation()
                    || air.wakes.puffs().next().is_some())
    }
}

#[derive(Default)]
pub(super) struct Air {
    pub(super) latest: Option<Snapshot>,
    pub(super) sent: Option<Sent>,
    read_failed: bool,
}

impl Air {
    pub(super) fn due(&self) -> bool {
        self.latest.as_ref().is_some_and(|Snapshot(air)| {
            let sent = air.as_ref().zip(self.sent.as_ref());
            sent.is_none_or(|(air, last)| last.due(air))
        })
    }

    pub(super) fn force(&mut self) {
        if self.latest.is_some() {
            self.sent = None;
        }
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
        // Keep the unreadable snapshot intact while ground saves continue.
        let store = self.bed.map.store.as_mut();
        let Some(store) = store.filter(|s| !s.air.read_failed) else {
            return;
        };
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
            store.before_read()?;
        }
        let store = self.bed.map.attached();
        let result = store.writer.read_clouds(sky);
        store.air.read_failed = result.is_err();
        result
    }
}
