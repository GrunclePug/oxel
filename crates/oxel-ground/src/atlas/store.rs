//! The normal atlas owns hot patches. A bounded hand-off keeps the newest
//! retiring copy readable until the writer publishes its root.
use super::*;
use crate::checkpoint::invalid;
use oxel_chunks::{Address, Edit, WorldStore};
use std::{io, path::Path, sync::mpsc, thread};
mod bands;
pub use bands::{GroundQuantity, SheetBands};

#[derive(Clone)]
struct Tile {
    archive: Arc<Archive>,
    reliefs: leaf::Reliefs,
    fine: Option<Arc<FineBox>>,
}

/// In a permanently refined box the author supplies the fine cells themselves.
/// Their mean can differ from the value at the centre of the coarse cell.
#[derive(serde::Serialize, serde::Deserialize)]
struct FineBox {
    baseline: crate::Inventory,
    split: leaf::Split,
    leaves: BTreeMap<Key, (Shared<Vec<GroundCell>>, Rubble)>,
}

const QUEUE: usize = 16;
const CACHE: usize = 8;
const PAGE_CACHE_BYTES: usize = 4 * 1024 * 1024;

struct State {
    pending: KeyMap<Tile>,
    recent: std::collections::VecDeque<(Key, Tile)>,
    error: Option<String>,
}

impl State {
    fn fail(&mut self, error: io::Error) {
        if self.error.is_none() {
            eprintln!("Ground store stopped writing: {error}");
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
    Save(Key, Tile),
    Flush(mpsc::Sender<()>),
}

struct Writer {
    db: WorldStore,
    site: Site,
    state: Mutex<State>,
}

fn address([x, z]: Key) -> Address {
    Address::flat(0, [x, z, 0])
}

impl Writer {
    fn keys(&self) -> io::Result<Vec<Key>> {
        let mut keys: Vec<_> = self
            .state
            .lock()
            .expect("store lock")
            .pending
            .keys()
            .copied()
            .collect();
        let start = self
            .db
            .at(0)?
            .ok_or_else(|| invalid("missing first world commit"))?;
        self.db.walk(start.root, self.db.head()?.root, |a| {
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

    fn commit(&self, key: Key, tile: &Tile) -> io::Result<()> {
        let parent = self.db.head()?;
        let address = address(key);
        let old = self.db.read_cube(parent.root, address)?;
        let new = bands::encode(&self.site, key, tile)?;
        let mut edits = Vec::new();
        for (&band, bytes) in &new {
            if old.get(&band) != Some(bytes) {
                edits.push(Edit {
                    address,
                    band,
                    values: Some(bytes),
                });
            }
        }
        for &band in old.keys() {
            if !new.contains_key(&band) {
                edits.push(Edit {
                    address,
                    band,
                    values: None,
                });
            }
        }
        if !edits.is_empty() {
            self.db.commit(parent, &edits, &[])?;
        }
        Ok(())
    }

    fn run(&self, rx: mpsc::Receiver<Work>) {
        for job in rx {
            match job {
                Work::Save(key, tile) => {
                    if self.state.lock().expect("store lock").error.is_some() {
                        continue;
                    }
                    let result = self.commit(key, &tile);
                    let mut state = self.state.lock().expect("store lock");
                    if let Err(error) = result {
                        state.fail(error);
                    } else if state
                        .pending
                        .get(&key)
                        .is_some_and(|t| Arc::ptr_eq(&t.archive, &tile.archive))
                    {
                        state.pending.remove(&key);
                    }
                }
                Work::Flush(done) => {
                    let _ = done.send(());
                }
            }
        }
    }
}

/// A negative lookup needs no I/O. Collisions in this fixed-size filter cost
/// a tree lookup. The tree is authoritative even after the filter fills up.
struct Filter(Box<[u64]>);
impl Filter {
    fn bit(key: Key) -> (usize, u64) {
        use std::hash::{BuildHasher, BuildHasherDefault};
        let hash = BuildHasherDefault::<keys::KeyHasher>::default().hash_one(key);
        ((hash as usize >> 6) & 65535, 1 << (hash & 63))
    }
    fn insert(&mut self, key: Key) {
        let (i, bit) = Self::bit(key);
        self.0[i] |= bit;
    }
    fn contains(&self, key: Key) -> bool {
        let (i, bit) = Self::bit(key);
        self.0[i] & bit != 0
    }
}

pub(super) struct Store {
    writer: Arc<Writer>,
    tx: Option<mpsc::SyncSender<Work>>,
    task: Option<thread::JoinHandle<()>>,
    filter: Filter,
}

impl Store {
    fn open(site: Site, path: &Path, world: u64, seed: u64, generator: u32) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let writer = Arc::new(Writer {
            db: WorldStore::open_bounded(
                path,
                world,
                seed,
                generator,
                &bands::schema(),
                PAGE_CACHE_BYTES,
            )?,
            site,
            state: Mutex::new(State {
                pending: KeyMap::default(),
                recent: Default::default(),
                error: None,
            }),
        });
        let mut filter = Filter(vec![0; 65536].into_boxed_slice());
        for k in writer.keys()? {
            filter.insert(k);
        }
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let reader = writer.clone();
        let task = thread::Builder::new()
            .name("ground saves".into())
            .spawn(move || reader.run(rx))?;
        Ok(Self {
            writer,
            tx: Some(tx),
            task: Some(task),
            filter,
        })
    }

    fn read(&self, key: Key) -> io::Result<Option<Tile>> {
        if !self.filter.contains(key) {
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
        let db = &self.writer.db;
        let data = db.read_cube(db.head()?.root, address(key))?;
        if data.is_empty() {
            return Ok(None);
        }
        let tile = bands::decode(&self.writer.site, key, data)?;
        let mut state = self.writer.state.lock().expect("store lock");
        if state.recent.len() == CACHE {
            state.recent.pop_front();
        }
        state.recent.push_back((key, tile.clone()));
        Ok(Some(tile))
    }

    fn get(&self, key: Key) -> Option<Tile> {
        self.read(key).unwrap_or_else(|e| {
            self.writer.state.lock().expect("store lock").fail(e);
            None
        })
    }

    fn send(&self, work: Work) -> io::Result<()> {
        self.tx
            .as_ref()
            .expect("writer is live")
            .send(work)
            .map_err(|_| io::Error::other("ground writer exited"))
    }

    fn save(&mut self, key: Key, tile: Tile) {
        self.filter.insert(key);
        {
            let mut state = self.writer.state.lock().expect("store lock");
            state.recent.retain(|(k, _)| *k != key);
            state.pending.insert(key, tile.clone());
            // Keep subsequent edits in memory if this disk has failed.
            if state.error.is_some() {
                return;
            }
        }
        if let Err(e) = self.send(Work::Save(key, tile)) {
            self.writer.state.lock().expect("store lock").fail(e);
        }
    }

    fn flush(&self) -> io::Result<()> {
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

impl Atlas {
    pub(crate) fn stored(&self, key: Key) -> bool {
        self.store.as_ref().is_some_and(|s| s.filter.contains(key))
    }

    pub(crate) fn archived(&self, key: Key) -> Option<Arc<Archive>> {
        self.dormant
            .get(&key)
            .cloned()
            .or_else(|| Some(self.store.as_ref()?.get(key)?.archive))
    }

    pub(super) fn wake_tile(&mut self, key: Key) -> Option<Arc<Archive>> {
        if let Some(a) = self.dormant.remove(&key) {
            return Some(a);
        }
        let tile = self.store.as_ref()?.get(key)?;
        self.reliefs
            .extend(tile.reliefs.iter().map(|(&k, v)| (k, v.clone())));
        Some(tile.archive)
    }

    fn shapes(&self, key: Key) -> leaf::Reliefs {
        let mut shapes = leaf::Reliefs::default();
        for (&k, v) in self
            .reliefs
            .iter()
            .filter(|(k, _)| self.split.host(**k) == key)
        {
            shapes.insert(k, v.clone());
        }
        for t in self.leaves.iter().filter(|t| self.split.host(t.key) == key) {
            shapes.remove(&t.key);
            if let Some(shape) = self.shape_of(t) {
                shapes.insert(t.key, Arc::new(shape));
            }
        }
        shapes
    }

    pub(super) fn sleep_tile(&mut self, key: Key, archive: Arc<Archive>) {
        if self.store.is_none() {
            self.dormant.insert(key, archive);
            return;
        }
        let reliefs = self.shapes(key);
        for k in reliefs.keys() {
            self.reliefs.remove(k);
        }
        self.store.as_mut().expect("attached").save(
            key,
            Tile {
                archive,
                reliefs,
                fine: None,
            },
        );
    }

    pub(crate) fn sleeping_keys(&self) -> Vec<Key> {
        let mut keys: Vec<_> = self.dormant.keys().collect();
        if let Some(store) = &self.store {
            match store.writer.keys() {
                Ok(more) => keys.extend(more.into_iter().filter(|k| !self.ids.contains_key(k))),
                Err(e) => store.writer.state.lock().expect("store lock").fail(e),
            }
        }
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    // A portable checkpoint and a switch back to an in-memory world are
    // explicit requests for the entire world. The running tick never does this.
    pub(super) fn sleeping(&self) -> io::Result<(Places<Arc<Archive>>, leaf::Reliefs)> {
        let mut dormant = self.dormant.clone();
        let mut reliefs = self.reliefs.clone();
        if let Some(store) = &self.store {
            for key in store.writer.keys()? {
                if !self.ids.contains_key(&key)
                    && let Some(t) = store.read(key)?
                {
                    dormant.insert(key, t.archive);
                    reliefs.extend(t.reliefs.iter().map(|(&k, v)| (k, v.clone())));
                }
            }
        }
        Ok((dormant, reliefs))
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.store.is_none() {
            return Ok(());
        }
        for t in &self.patches {
            if !t.altered {
                continue;
            }
            let archive = Archive::exact(&mut t.clone());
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
            self.store.as_mut().expect("attached").save(
                t.key,
                Tile {
                    archive,
                    reliefs,
                    fine,
                },
            );
        }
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
        let mut store = Store::open(map.site.clone(), path.as_ref(), world, seed, generator)?;
        let mut found = Vec::new();
        for (i, t) in map.patches.iter().enumerate() {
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
                    Some(tile.archive),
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
                    .extend(tile.reliefs.iter().map(|(&k, v)| (k, v.clone())));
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
        for (key, a) in std::mem::take(&mut map.dormant).iter() {
            let mut t = Patch::new(key, &map.site, 0);
            a.clone().restore(&mut t);
            let mut archive = Archive::exact(&mut t);
            Arc::get_mut(&mut archive).expect("fresh").sky = a.sky.clone();
            let reliefs = map.shapes(key);
            for k in reliefs.keys() {
                map.reliefs.remove(k);
            }
            store.save(
                key,
                Tile {
                    archive,
                    reliefs,
                    fine: None,
                },
            );
        }
        map.exact_retirement = true;
        map.store = Some(store);
        self.id = Self::next_id();
        Ok(())
    }

    pub fn store_enabled(&self) -> bool {
        self.bed.map.store.is_some()
    }

    /// Wait for a durable root including edits under the player. At ordinary
    /// retirement only sleeping tiles go to the writer.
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
        (map.dormant, map.reliefs) = map.sleeping()?;
        map.store = None;
        map.exact_retirement = false;
        Ok(())
    }
}

impl Drop for Atlas {
    fn drop(&mut self) {
        if let Err(e) = self.flush() {
            eprintln!("Could not finish saving ground: {e}");
        }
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
