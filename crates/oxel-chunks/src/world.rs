//! Durable snapshots for the world authority and partial local caches.
//! Every call here belongs on a worker. All readers use a single read transaction.
use crate::{
    Address, Band, BandChange, Commit, Digest, Edit, Object, Quantity, Record, Supply, Version,
    base, digest,
    object::{chart, invalid},
    tree::{self, Objects},
};
use redb::{Database, ReadableDatabase, ReadableTable, ReadableTableMetadata, TableDefinition};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io,
    path::Path,
};

mod slot;
pub use slot::{WORLD_FILE_VERSION, put_aside_store};

const OBJECTS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("objects-v1");
const ROOTS: TableDefinition<u64, &[u8]> = TableDefinition::new("roots-v1");

// An old tree-only row has a plain edit count and no source count.
// No slice can contain 2^63 edits. Tag rows carrying a live frame.
const LIVE: u64 = 1 << 63;

fn bytes(
    table: &impl ReadableTable<&'static [u8], &'static [u8]>,
    id: Digest,
) -> io::Result<Option<Vec<u8>>> {
    let Some(row) = table.get(id.as_slice()).map_err(io::Error::other)? else {
        return Ok(None);
    };
    if digest(row.value()) != id {
        return Err(invalid("object digest mismatch"));
    }
    Ok(Some(row.value().to_vec()))
}
fn load(
    table: &impl ReadableTable<&'static [u8], &'static [u8]>,
    id: Digest,
) -> io::Result<Object> {
    Object::decode(
        &bytes(table, id)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing object"))?,
    )
}

fn commit_at(version: u64, data: &[u8]) -> io::Result<Commit> {
    let (head, _) = data
        .split_first_chunk::<64>()
        .ok_or_else(|| invalid("missing commit"))?;
    let [parent, root] = *head.as_chunks::<32>().0.first_chunk().expect("two digests");
    Ok(Commit {
        version,
        parent,
        root,
    })
}
fn head(table: &impl ReadableTable<u64, &'static [u8]>) -> io::Result<Commit> {
    let (v, data) = table
        .last()
        .map_err(io::Error::other)?
        .ok_or_else(|| invalid("missing world head"))?;
    commit_at(v.value(), data.value())
}
fn header(c: Commit) -> Vec<u8> {
    [c.parent, c.root].as_flattened().to_vec()
}

pub struct WorldStore {
    db: Database,
    identity: Object,
    capacity: Option<std::sync::Arc<slot::Capacity>>,
}
/// Staged work contains only the paths and values touched by this step.
/// Recheck its parent in the write transaction before making any of it visible.
pub struct Prepared {
    base: Commit,
    result: Commit,
    objects: Objects,
    metadata: Vec<u8>,
}
impl Prepared {
    pub fn result(&self) -> Commit {
        self.result
    }
    /// Compare at the same version after an uncertain disk write. This
    /// distinguishes equal end states with different sources or changed bands.
    pub fn receipt(&self) -> Digest {
        digest(&self.metadata)
    }
    pub fn bytes(&self) -> usize {
        self.metadata.len() + self.objects.values().map(Vec::len).sum::<usize>()
    }
}

impl WorldStore {
    /// A live world with the same commits and balance checks as a file.
    /// Its acknowledgements carry no persistence guarantee.
    pub fn memory(world: u64, seed: u64, generator: u32, schema: &[Quantity]) -> io::Result<Self> {
        Self::open_with_backend(
            redb::backends::InMemoryBackend::new(),
            world,
            seed,
            generator,
            schema,
        )
    }

    /// Supply exclusive storage, for example to delay or fail syncs in a rig.
    /// Only an empty backend receives a new world. Existing roots must match.
    pub fn open_with_backend(
        backend: impl redb::StorageBackend,
        world: u64,
        seed: u64,
        generator: u32,
        schema: &[Quantity],
    ) -> io::Result<Self> {
        Self::connect(world, seed, generator, schema, false, |_| {
            let empty = backend.len()? == 0;
            let db = Database::builder()
                .create_with_backend(backend)
                .map_err(io::Error::other)?;
            Ok((db, empty))
        })
    }

    /// A fast open trusts a locally maintained file. Run open_checked on a
    /// copy after external damage, before trying to read or repair it.
    pub fn open(
        path: impl AsRef<Path>,
        world: u64,
        seed: u64,
        generator: u32,
        schema: &[Quantity],
    ) -> io::Result<Self> {
        Self::start(path.as_ref(), world, seed, generator, schema, false, None)
    }

    /// Use a fixed page-cache budget even when a world grows on every tick.
    pub fn open_bounded(
        path: impl AsRef<Path>,
        world: u64,
        seed: u64,
        generator: u32,
        schema: &[Quantity],
        cache_bytes: usize,
    ) -> io::Result<Self> {
        Self::start(
            path.as_ref(),
            world,
            seed,
            generator,
            schema,
            false,
            Some(cache_bytes),
        )
    }

    pub fn open_checked(
        path: impl AsRef<Path>,
        world: u64,
        seed: u64,
        generator: u32,
        schema: &[Quantity],
    ) -> io::Result<Self> {
        Self::start(path.as_ref(), world, seed, generator, schema, true, None)
    }
    fn start(
        path: &Path,
        world: u64,
        seed: u64,
        generator: u32,
        schema: &[Quantity],
        check: bool,
        cache_bytes: Option<usize>,
    ) -> io::Result<Self> {
        Self::connect(world, seed, generator, schema, check, |_| {
            let mut builder = Database::builder();
            if let Some(bytes) = cache_bytes {
                builder.set_cache_size(bytes);
            }
            if check || path.try_exists()? {
                let db = builder
                    .set_check_integrity_on_open(check)
                    .open(path)
                    .map_err(io::Error::other)?;
                Ok((db, false))
            } else {
                let file = File::create_new(path)?;
                let db = builder
                    .create_with_backend(redb::backends::FileBackend::new(file))
                    .map_err(io::Error::other)?;
                Ok((db, true))
            }
        })
    }
    fn connect(
        world: u64,
        seed: u64,
        generator: u32,
        schema: &[Quantity],
        check: bool,
        open: impl FnOnce(Digest) -> io::Result<(Database, bool)>,
    ) -> io::Result<Self> {
        let mut schema = schema.to_vec();
        schema.sort_by_key(|q| q.id);
        let identity = Object::Root {
            world,
            seed,
            generator,
            schema,
            trees: BTreeMap::new(),
        };
        let encoded = identity.encode()?;
        let root = digest(&encoded);
        let (db, empty) = open(root)?;
        if empty {
            Self::initialise(&db, &encoded)?;
        }
        if !slot::matches(&db, root)? {
            return Err(invalid("world file version or identity mismatch"));
        }
        let store = Self {
            db,
            identity,
            capacity: None,
        };
        let tx = store.db.begin_read().map_err(io::Error::other)?;
        let roots = tx.open_table(ROOTS).map_err(io::Error::other)?;
        let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
        store.root(&table, head(&roots)?.root)?;
        if check {
            for entry in table.iter().map_err(io::Error::other)? {
                let (k, v) = entry.map_err(io::Error::other)?;
                if digest(v.value()) != k.value() {
                    return Err(invalid("damaged object"));
                }
                Object::decode(v.value())?;
            }
        }
        Ok(store)
    }
    fn initialise(db: &Database, encoded: &[u8]) -> io::Result<()> {
        let c = Commit {
            version: 0,
            parent: [0; 32],
            root: digest(encoded),
        };
        let mut tx = db.begin_write().map_err(io::Error::other)?;
        tx.set_two_phase_commit(true);
        tx.open_table(slot::FORMAT)
            .map_err(io::Error::other)?
            .insert(0, slot::marker(c.root).as_slice())
            .map_err(io::Error::other)?;
        tx.open_table(OBJECTS)
            .map_err(io::Error::other)?
            .insert(c.root.as_slice(), encoded)
            .map_err(io::Error::other)?;
        tx.open_table(ROOTS)
            .map_err(io::Error::other)?
            .insert(0, header(c).as_slice())
            .map_err(io::Error::other)?;
        tx.commit().map_err(io::Error::other)
    }
    fn root(
        &self,
        table: &impl ReadableTable<&'static [u8], &'static [u8]>,
        id: Digest,
    ) -> io::Result<BTreeMap<[u8; 2], Digest>> {
        let mut object = load(table, id)?;
        let Object::Root { trees, .. } = &mut object else {
            return Err(invalid("wrong root type"));
        };
        let trees = std::mem::take(trees);
        if object != self.identity {
            return Err(invalid("world, seed, generator or schema mismatch"));
        }
        Ok(trees)
    }

    pub(crate) fn rule(&self, quantity: u16) -> io::Result<crate::Merge> {
        let Object::Root { schema, .. } = &self.identity else {
            unreachable!()
        };
        let i = schema
            .binary_search_by_key(&quantity, |q| q.id)
            .map_err(|_| invalid("unknown quantity"))?;
        Ok(schema[i].merge)
    }

    pub fn head(&self) -> io::Result<Commit> {
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        head(&tx.open_table(ROOTS).map_err(io::Error::other)?)
    }
    pub fn at(&self, v: Version) -> io::Result<Option<Commit>> {
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let roots = tx.open_table(ROOTS).map_err(io::Error::other)?;
        roots
            .get(v)
            .map_err(io::Error::other)?
            .map(|row| commit_at(v, row.value()))
            .transpose()
    }
    pub fn receipt(&self, version: Version) -> io::Result<Option<Digest>> {
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let roots = tx.open_table(ROOTS).map_err(io::Error::other)?;
        Ok(roots
            .get(version)
            .map_err(io::Error::other)?
            .map(|v| digest(v.value())))
    }
    pub fn object(&self, id: Digest) -> io::Result<Option<Vec<u8>>> {
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        bytes(&tx.open_table(OBJECTS).map_err(io::Error::other)?, id)
    }
    pub fn read(&self, root: Digest, address: Address, band: Band) -> io::Result<Option<Vec<u8>>> {
        self.with_band(root, address, band, <[u8]>::to_vec)
    }
    /// Read the complete set of quantities at one address in a single transaction.
    /// An untouched address has no bands and is supplied by the generator.
    pub fn read_cube(&self, root: Digest, address: Address) -> io::Result<BTreeMap<Band, Vec<u8>>> {
        self.read_prefix(root, address, 1)
    }
    /// Read the bands at the requested step and all wider steps. Missing
    /// finer objects in a partial cache do not prevent this read.
    pub fn read_prefix(
        &self,
        root: Digest,
        address: Address,
        step: u32,
    ) -> io::Result<BTreeMap<Band, Vec<u8>>> {
        self.prefix(Some(root), address, step)
    }
    /// Pin the head and the cube in one transaction across history collection.
    pub fn read_head_cube(&self, address: Address) -> io::Result<BTreeMap<Band, Vec<u8>>> {
        self.prefix(None, address, 1)
    }
    /// Pin the head and read every requested cube in one transaction across
    /// history collection. `check` runs before each address and may stop early.
    pub fn read_head_cubes(
        &self,
        addresses: &[Address],
        mut check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<Vec<BTreeMap<Band, Vec<u8>>>> {
        if addresses.is_empty() {
            return Ok(Vec::new());
        }
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
        let root = head(&tx.open_table(ROOTS).map_err(io::Error::other)?)?.root;
        let forest = self.root(&table, root)?;
        let mut out = Vec::with_capacity(addresses.len());
        for &address in addresses {
            check()?;
            let bands = tree::bands(|id| load(&table, id), &forest, address)?
                .unwrap_or_default()
                .into_iter()
                .map(|(band, id)| {
                    let Object::Values(bytes) = load(&table, id)? else {
                        return Err(invalid("expected band values"));
                    };
                    Ok((band, bytes))
                })
                .collect::<io::Result<BTreeMap<_, _>>>()?;
            out.push(bands);
        }
        Ok(out)
    }
    fn prefix(
        &self,
        root: Option<Digest>,
        address: Address,
        step: u32,
    ) -> io::Result<BTreeMap<Band, Vec<u8>>> {
        if !step.is_power_of_two() {
            return Err(invalid("invalid prefix step"));
        }
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
        let root = match root {
            Some(r) => r,
            None => head(&tx.open_table(ROOTS).map_err(io::Error::other)?)?.root,
        };
        let bands = tree::bands(|id| load(&table, id), &self.root(&table, root)?, address)?;
        bands
            .unwrap_or_default()
            .into_iter()
            .filter(|(band, _)| band.step >= step)
            .map(|(band, id)| {
                let Object::Values(bytes) = load(&table, id)? else {
                    return Err(invalid("expected band values"));
                };
                Ok((band, bytes))
            })
            .collect()
    }
    /// Borrow the verified payload straight from the read transaction.
    /// A renderer may fill its upload allocation here with no staging Vec.
    pub fn with_band<T>(
        &self,
        root: Digest,
        address: Address,
        band: Band,
        read: impl FnOnce(&[u8]) -> T,
    ) -> io::Result<Option<T>> {
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
        let Some(id) = tree::bands(|id| load(&table, id), &self.root(&table, root)?, address)?
            .and_then(|bands| bands.get(&band).copied())
        else {
            return Ok(None);
        };
        let row = table
            .get(id.as_slice())
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing band"))?;
        if digest(row.value()) != id {
            return Err(invalid("damaged band"));
        }
        Ok(Some(read(Object::payload(row.value())?)))
    }
    pub fn walk(
        &self,
        old: Digest,
        new: Digest,
        mut visit: impl FnMut(Address) -> io::Result<()>,
    ) -> io::Result<()> {
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
        tree::difference(
            |id| load(&table, id),
            &self.root(&table, old)?,
            &self.root(&table, new)?,
            None,
            |address, _, _| visit(address),
        )
    }

    /// Visit every address that differs between `old` and `new`, reading bands
    /// at `step` and wider for each wanted address in one read transaction and
    /// one tree pass.
    pub fn walk_prefixes(
        &self,
        old: Digest,
        new: Digest,
        step: u32,
        mut want: impl FnMut(Address) -> io::Result<bool>,
        mut visit: impl FnMut(Address, BTreeMap<Band, Vec<u8>>) -> io::Result<()>,
    ) -> io::Result<()> {
        if !step.is_power_of_two() {
            return Err(invalid("invalid prefix step"));
        }
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
        tree::difference(
            |id| load(&table, id),
            &self.root(&table, old)?,
            &self.root(&table, new)?,
            None,
            |address, _, after| {
                if !want(address)? {
                    return Ok(());
                }
                let bands = after
                    .into_iter()
                    .filter(|(band, _)| band.step >= step)
                    .map(|(band, id)| {
                        let Object::Values(bytes) = load(&table, id)? else {
                            return Err(invalid("expected band values"));
                        };
                        Ok((band, bytes))
                    })
                    .collect::<io::Result<BTreeMap<_, _>>>()?;
                visit(address, bands)
            },
        )
    }

    /// Visit net band changes in an inclusive box on one chart and level.
    /// Skips equal subtrees, prunes disjoint octants and never fetches values.
    /// Order is octree traversal, then quantity and coarsest step first.
    /// Pin both roots until the recipient has fetched any missing objects.
    pub fn changes(
        &self,
        old: Digest,
        new: Digest,
        low: Address,
        high: Address,
        mut visit: impl FnMut(BandChange) -> io::Result<()>,
    ) -> io::Result<()> {
        let bounds = tree::Bounds::new(low, high)?;
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
        tree::difference(
            |id| load(&table, id),
            &self.root(&table, old)?,
            &self.root(&table, new)?,
            Some(bounds),
            |address, before, after| {
                for band in before
                    .keys()
                    .chain(after.keys())
                    .copied()
                    .collect::<BTreeSet<_>>()
                {
                    let before = before.get(&band).copied();
                    let after = after.get(&band).copied();
                    if before != after {
                        visit(BandChange {
                            address,
                            band,
                            before,
                            after,
                        })?;
                    }
                }
                Ok(())
            },
        )
    }
    /// Compute the new root without holding a writer lock. The changes list
    /// names bands in the resulting snapshot, without duplicating their bytes.
    pub fn prepare(
        &self,
        parent: Commit,
        edits: &[Edit<'_>],
        sources: &[Supply],
    ) -> io::Result<Prepared> {
        self.stage(parent, edits, sources, false)
    }
    fn stage(
        &self,
        parent: Commit,
        edits: &[Edit<'_>],
        sources: &[Supply],
        live: bool,
    ) -> io::Result<Prepared> {
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        if head(&tx.open_table(ROOTS).map_err(io::Error::other)?)? != parent {
            return Err(invalid("stale parent"));
        }
        let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
        let mut next = self.identity.clone();
        let Object::Root { schema, trees, .. } = &mut next else {
            unreachable!()
        };
        *trees = self.root(&table, parent.root)?;
        let mut objects = tree::build(|id| load(&table, id), schema, trees, edits, sources)?;
        let result = Commit {
            version: parent
                .version
                .checked_add(1)
                .ok_or_else(|| invalid("version full"))?,
            parent: parent.root,
            root: tree::stage(&mut objects, next),
        };
        let mut metadata = header(result);
        metadata.extend((edits.len() as u64 | if live { LIVE } else { 0 }).to_le_bytes());
        for edit in edits {
            metadata.extend(chart(edit.address));
            for v in edit.address.ijh() {
                metadata.extend(v.to_le_bytes());
            }
            metadata.extend(edit.band.quantity.to_le_bytes());
            metadata.extend(edit.band.step.to_le_bytes());
        }
        if live {
            metadata.extend((sources.len() as u64).to_le_bytes());
        }
        for s in sources {
            metadata.extend(s.quantity.to_le_bytes());
            metadata.extend(s.source.to_le_bytes());
            metadata.extend(s.amount.to_le_bytes());
        }
        Ok(Prepared {
            base: parent,
            result,
            objects,
            metadata,
        })
    }
    /// Also retain the server's small, law-validated slice deltas. These
    /// must cover exactly the edited cube/quantity pairs in this commit.
    /// Older or distant readers can always join by comparing roots instead.
    pub fn prepare_live(
        &self,
        parent: Commit,
        edits: &[Edit<'_>],
        sources: &[Supply],
        records: &[&[u8]],
    ) -> io::Result<Prepared> {
        let mut p = self.stage(parent, edits, sources, true)?;
        let mut removals = BTreeMap::<Address, BTreeSet<Band>>::new();
        for e in edits {
            if e.values.is_none() {
                removals.entry(e.address).or_default().insert(e.band);
            }
        }
        let mut resets = BTreeSet::new();
        let Object::Root {
            world,
            generator,
            schema,
            ..
        } = &self.identity
        else {
            unreachable!()
        };
        let changed = edits
            .iter()
            .map(|e| (e.address, e.band.quantity))
            .collect::<BTreeSet<_>>();
        let mut seen = BTreeSet::new();
        let mut addresses = BTreeSet::new();
        let mut time = None;
        for &bytes in records {
            let r = Record::parse(bytes).map_err(|_| invalid("invalid live record"))?;
            let h = r.header();
            if h.world != *world
                || h.generator != *generator
                || h.version != p.result.version
                || (r.bricks().next().is_some() && base(r)? != parent.version)
                || time.is_some_and(|at| at != h.at)
                || !addresses.insert(h.address)
            {
                return Err(invalid("mixed live commits"));
            }
            time = Some(h.at);
            if r.bricks().next().is_none() {
                resets.insert(h.address);
            }
            for b in r.bricks() {
                let i = schema
                    .binary_search_by_key(&b.id.quantity, |q| q.id)
                    .map_err(|_| invalid("unknown live quantity"))?;
                schema[i].check(b)?;
                seen.insert((h.address, b.id.quantity));
            }
            let length = u32::try_from(bytes.len()).map_err(|_| invalid("record too large"))?;
            p.metadata.extend(length.to_le_bytes());
            p.metadata.extend(bytes);
        }
        if !resets.is_empty() {
            let tx = self.db.begin_read().map_err(io::Error::other)?;
            let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
            let trees = self.root(&table, parent.root)?;
            if edits
                .iter()
                .any(|e| e.values.is_some() && resets.contains(&e.address))
            {
                return Err(invalid("reset with values"));
            }
            for a in resets {
                let old = tree::bands(|id| load(&table, id), &trees, a)?
                    .ok_or_else(|| invalid("reset of absent cube"))?;
                let removed = removals
                    .get(&a)
                    .ok_or_else(|| invalid("expected deletions"))?;
                if !old.keys().all(|key| removed.contains(key)) {
                    return Err(invalid("incomplete reset"));
                }
                // A uniform ray brick has only a header and one value, but
                // its reset always names the full six-band replacement.
                for &band in removed {
                    if !old.contains_key(&band)
                        && (self.rule(band.quantity)? != crate::Merge::RayReplace
                            || !old.contains_key(&Band { step: 32, ..band }))
                    {
                        return Err(invalid("reset of absent band"));
                    }
                }
                seen.extend(removed.iter().map(|b| (a, b.quantity)));
            }
        }
        if seen != changed {
            return Err(invalid("incomplete live commit"));
        }
        Ok(p)
    }

    /// Visit the exact OXCB buffers used to publish a step. False means
    /// there is no live frame, so a reader needs the tree.
    pub fn live(
        &self,
        c: Commit,
        mut visit: impl FnMut(Record<'_>) -> io::Result<()>,
    ) -> io::Result<bool> {
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let roots = tx.open_table(ROOTS).map_err(io::Error::other)?;
        let row = roots
            .get(c.version)
            .map_err(io::Error::other)?
            .ok_or_else(|| invalid("missing commit"))?;
        let data = row.value();
        if commit_at(c.version, data)? != c {
            return Err(invalid("wrong live commit"));
        }
        let mut tail = &data[64..];
        if tail.is_empty() {
            return Ok(false);
        }
        for width in [56, 20] {
            let (count, rest) = tail
                .split_first_chunk()
                .ok_or_else(|| invalid("short change list"))?;
            let mut n = u64::from_le_bytes(*count);
            if width == 56 {
                if n & LIVE == 0 {
                    return Ok(false);
                }
                n &= !LIVE;
            }
            tail = usize::try_from(n)
                .ok()
                .and_then(|n| n.checked_mul(width))
                .and_then(|n| rest.get(n..))
                .ok_or_else(|| invalid("change list length"))?;
        }
        let present = !tail.is_empty();
        while !tail.is_empty() {
            let (length, rest) = tail
                .split_first_chunk()
                .ok_or_else(|| invalid("record length"))?;
            let (bytes, next) = rest
                .split_at_checked(u32::from_le_bytes(*length) as usize)
                .ok_or_else(|| invalid("short record"))?;
            let r = Record::parse(bytes).map_err(|_| invalid("broken live record"))?;
            if r.header().version != c.version
                || (r.bricks().next().is_some() && base(r)?.checked_add(1) != Some(c.version))
            {
                return Err(invalid("wrong record version"));
            }
            visit(r)?;
            tail = next;
        }
        Ok(present)
    }

    /// On I/O error close all owners and reopen. Check the prepared receipt
    /// at its version before retrying. The final sync may have lost its reply.
    pub fn publish(&self, p: Prepared) -> io::Result<Commit> {
        let mut tx = self.db.begin_write().map_err(io::Error::other)?;
        tx.set_two_phase_commit(true);
        {
            let mut roots = tx.open_table(ROOTS).map_err(io::Error::other)?;
            if head(&roots)? != p.base {
                return Err(invalid("stale parent"));
            }
            let mut table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
            for (id, data) in p.objects {
                let exists = table
                    .get(id.as_slice())
                    .map_err(io::Error::other)?
                    .map(|v| v.value() == data);
                if exists == Some(false) {
                    return Err(invalid("damaged existing object"));
                }
                if exists.is_none() {
                    table
                        .insert(id.as_slice(), data.as_slice())
                        .map_err(io::Error::other)?;
                }
            }
            roots
                .insert(p.result.version, p.metadata.as_slice())
                .map_err(io::Error::other)?;
        }
        tx.commit().map_err(io::Error::other)?;
        Ok(p.result)
    }
    pub fn commit(
        &self,
        parent: Commit,
        edits: &[Edit<'_>],
        sources: &[Supply],
    ) -> io::Result<Commit> {
        self.publish(self.prepare(parent, edits, sources)?)
    }

    pub fn import(&self, id: Digest, data: &[u8]) -> io::Result<()> {
        self.import_many(&[(id, data)])
    }
    /// Batch received objects to share a sync. A partial cache is fine.
    pub fn import_many(&self, objects: &[(Digest, &[u8])]) -> io::Result<()> {
        let mut tx = self.db.begin_write().map_err(io::Error::other)?;
        tx.set_two_phase_commit(true);
        {
            let mut table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
            for &(id, data) in objects {
                if digest(data) != id {
                    return Err(invalid("bad object digest"));
                }
                Object::decode(data)?;
                table
                    .insert(id.as_slice(), data)
                    .map_err(io::Error::other)?;
            }
        }
        tx.commit().map_err(io::Error::other)
    }
    /// Only for a client cache after the server has authenticated the commit.
    /// Missing descendants cause NotFound on access, never generated values.
    pub fn adopt(&self, c: Commit) -> io::Result<()> {
        let mut tx = self.db.begin_write().map_err(io::Error::other)?;
        tx.set_two_phase_commit(true);
        {
            let mut roots = tx.open_table(ROOTS).map_err(io::Error::other)?;
            let old = head(&roots)?;
            if old == c {
                return Ok(());
            }
            if c.version <= old.version || (c.version == old.version + 1 && c.parent != old.root) {
                return Err(invalid("wrong cache head"));
            }
            self.root(&tx.open_table(OBJECTS).map_err(io::Error::other)?, c.root)?;
            roots
                .insert(c.version, header(c).as_slice())
                .map_err(io::Error::other)?;
        }
        tx.commit().map_err(io::Error::other)
    }

    /// Give pages without content back to the file system. Rewrites much of
    /// the file, so call it while nobody plays.
    pub fn compact(&mut self) -> io::Result<()> {
        self.db
            .compact(Default::default())
            .map(|_| ())
            .map_err(io::Error::other)
    }

    /// Run off the tick, between import batches. Keep the current head and
    /// every explicit pin. A parent reference alone does not pin history.
    pub fn collect(&self, keep: &[Commit]) -> io::Result<usize> {
        let mut tx = self.db.begin_write().map_err(io::Error::other)?;
        tx.set_two_phase_commit(true);
        let removed = {
            let mut roots = tx.open_table(ROOTS).map_err(io::Error::other)?;
            let mut table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
            let current = head(&roots)?;
            let mut todo = vec![current.root];
            let mut versions = BTreeSet::from([current.version]);
            for &c in keep {
                let v = roots
                    .get(c.version)
                    .map_err(io::Error::other)?
                    .ok_or_else(|| invalid("unknown pin"))?;
                if commit_at(c.version, v.value())? != c {
                    return Err(invalid("wrong pin"));
                }
                versions.insert(c.version);
                todo.push(c.root);
            }
            let mut seen = BTreeSet::new();
            while let Some(id) = todo.pop() {
                if seen.insert(id)
                    && let Some(row) = bytes(&table, id)?
                {
                    todo.extend(Object::decode(&row)?.links());
                }
            }
            roots
                .retain(|v, _| versions.contains(&v))
                .map_err(io::Error::other)?;
            let n = table.len().map_err(io::Error::other)?;
            table
                .retain(|k, _| k.first_chunk().is_some_and(|k: &Digest| seen.contains(k)))
                .map_err(io::Error::other)?;
            n - table.len().map_err(io::Error::other)?
        };
        tx.commit().map_err(io::Error::other)?;
        Ok(removed as usize)
    }
}

impl WorldStore {
    pub(super) fn ray_links(
        &self,
        root: Digest,
        a: Address,
        q: u16,
    ) -> io::Result<Vec<(Band, Digest)>> {
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
        let bands = tree::bands(|id| load(&table, id), &self.root(&table, root)?, a)?;
        Ok(bands
            .into_iter()
            .flatten()
            .filter(|(band, _)| band.quantity == q)
            .collect())
    }

    /// Open a chart window by reading tree nodes and seven-byte bounds only.
    pub fn rays(
        &self,
        c: Commit,
        origin: Address,
        radius: [u32; 3],
        pitch: f32,
        quantity: u16,
    ) -> io::Result<crate::RayCache> {
        crate::ray_store::check(self, c, quantity)?;
        if radius.into_iter().any(|r| r >= 1 << 19) || !pitch.is_finite() || pitch <= 0. {
            return Err(invalid("ray chart extent"));
        }
        let mut scene = crate::RayScene::new(origin, pitch, c.version);
        scene.quantity = quantity;
        let mut cache = crate::RayCache::open(scene, c, radius);
        let tx = self.db.begin_read().map_err(io::Error::other)?;
        let table = tx.open_table(OBJECTS).map_err(io::Error::other)?;
        let roots = self.root(&table, c.root)?;
        let mut todo = roots
            .get(&chart(origin))
            .copied()
            .into_iter()
            .collect::<Vec<_>>();
        let bounds = tree::Bounds::around(origin, radius);
        while let Some(id) = todo.pop() {
            match load(&table, id)? {
                Object::Node {
                    prefix,
                    bit,
                    children,
                } => {
                    for (octant, child) in children {
                        if bounds.intersects(prefix, bit, octant) {
                            todo.push(child);
                        }
                    }
                }
                Object::Cube { address, bands } if chart(address) == chart(origin) => {
                    if bounds.contains(address.ijh())
                        && let Some((_, id)) = bands
                            .iter()
                            .find(|(b, _)| b.quantity == quantity && b.step == 32)
                    {
                        let Object::Values(bounds) = load(&table, *id)? else {
                            return Err(invalid("ray index object"));
                        };
                        cache.index(address, &bounds)?;
                    }
                }
                _ => return Err(invalid("invalid ray tree")),
            }
        }
        Ok(cache)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Merge;
    use redb::{BackendError, StorageBackend, backends::FileBackend};
    use std::{
        fs::File,
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
    };

    #[derive(Debug)]
    struct Limited {
        file: FileBackend,
        full: Arc<AtomicBool>,
        syncs: Arc<AtomicUsize>,
        crash: bool,
    }
    impl StorageBackend for Limited {
        fn len(&self) -> Result<u64, BackendError> {
            self.file.len()
        }
        fn read(&self, off: u64, out: &mut [u8]) -> Result<(), BackendError> {
            self.file.read(off, out)
        }
        fn set_len(&self, len: u64) -> Result<(), BackendError> {
            self.file.set_len(len)
        }
        fn sync_data(&self) -> Result<(), BackendError> {
            self.file.sync_data()?;
            if self.syncs.fetch_sub(1, Ordering::Relaxed) == 1 {
                if self.crash {
                    std::process::exit(37);
                }
                return Err(io::Error::other("lost sync acknowledgement").into());
            }
            Ok(())
        }
        fn write(&self, off: u64, bytes: &[u8]) -> Result<(), BackendError> {
            if self.full.load(Ordering::Relaxed) {
                return Err(io::Error::from(io::ErrorKind::StorageFull).into());
            }
            self.file.write(off, bytes)
        }
    }

    #[test]
    fn failed_commit_reopens_at_an_atomic_boundary() {
        for lost_ack in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("world");
            let full = Arc::new(AtomicBool::new(false));
            let syncs = Arc::new(AtomicUsize::new(usize::MAX));
            let backend = Limited {
                syncs: syncs.clone(),
                crash: false,
                file: FileBackend::new(File::create_new(&path).unwrap()),
                full: full.clone(),
            };
            let schema = [Quantity {
                id: 1,
                merge: Merge::Replace,
            }];
            let store = WorldStore::open_with_backend(backend, 11, 0, 12, &schema).unwrap();
            let address = Address::flat(2, [0; 3]);
            let band = Band {
                quantity: 1,
                step: 1,
            };
            let one = store
                .commit(
                    store.head().unwrap(),
                    &[Edit {
                        address,
                        band,
                        values: Some(&[1]),
                    }],
                    &[],
                )
                .unwrap();
            let two = store
                .prepare(
                    one,
                    &[Edit {
                        address,
                        band,
                        values: Some(&[2]),
                    }],
                    &[],
                )
                .unwrap();
            let receipt = two.receipt();
            let expected = if lost_ack {
                syncs.store(2, Ordering::Relaxed);
                two.result()
            } else {
                full.store(true, Ordering::Relaxed);
                one
            };
            assert!(store.publish(two).is_err());
            drop(store);
            let recovered = WorldStore::open(&path, 11, 0, 12, &schema).unwrap();
            assert_eq!(recovered.head().unwrap(), expected);
            assert_eq!(recovered.receipt(2).unwrap(), lost_ack.then_some(receipt));
            assert_eq!(
                recovered.read(one.root, address, band).unwrap().unwrap(),
                [1]
            );
            assert_eq!(
                recovered
                    .read(expected.root, address, band)
                    .unwrap()
                    .unwrap(),
                [expected.version as u8]
            );
        }
    }

    #[test]
    fn a_crash_mid_collection_keeps_the_committed_world() -> io::Result<()> {
        const VAR: &str = "OXEL_TEST_CRASH_IN_COLLECTION";
        let schema = [Quantity {
            id: 7,
            merge: Merge::Replace,
        }];
        if let Some(path) = std::env::var_os(VAR) {
            let syncs = Arc::new(AtomicUsize::new(usize::MAX));
            let backend = Limited {
                file: FileBackend::new(File::options().read(true).write(true).open(path)?),
                full: Arc::default(),
                syncs: syncs.clone(),
                crash: true,
            };
            let db = WorldStore::open_with_backend(backend, 11, 0, 12, &schema)?;
            let origin = db.at(0)?.unwrap();
            // Stop after the first durable write, before the second
            // phase of collection. No destructors can finish the job.
            syncs.store(1, Ordering::Relaxed);
            db.collect(&[origin])?;
            panic!("the interrupted collection returned");
        }
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("slot");
        let open = || WorldStore::open_slot(&path, 11, 0, 12, &schema, 1 << 20, 16_000_000);
        let (db, _) = open()?;
        let origin = db.head()?;
        let address = Address::flat(0, [-4, 7, 0]);
        let band = Band {
            quantity: 7,
            step: 1,
        };
        for i in 1..=5 {
            db.commit(
                db.head()?,
                &[Edit {
                    address,
                    band,
                    values: Some(&[i; 4096]),
                }],
                &[],
            )?;
        }
        let head = db.head()?;
        drop(db);
        let status = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "world::tests::a_crash_mid_collection_keeps_the_committed_world",
            ])
            .env(VAR, &path)
            .status()?;
        assert_eq!(status.code(), Some(37));
        let (db, old) = open()?;
        assert!(old.is_none());
        assert_eq!(db.head()?, head);
        assert_eq!(db.at(0)?, Some(origin));
        assert_eq!(db.read(head.root, address, band)?.unwrap(), [5; 4096]);
        db.collect(&[origin])?;
        assert!(db.at(1)?.is_none());
        assert_eq!(db.read(head.root, address, band)?.unwrap(), [5; 4096]);
        Ok(())
    }

    #[test]
    fn walk_prefixes_and_read_head_cubes_match_single_reads_and_stop() -> io::Result<()> {
        let schema = [Quantity {
            id: 7,
            merge: Merge::Replace,
        }];
        let dir = tempfile::tempdir()?;
        let db = WorldStore::open(dir.path().join("batch"), 11, 0, 12, &schema)?;
        let origin = db.head()?;
        let kept = [Address::flat(0, [-2, 3, 0]), Address::flat(0, [5, -1, 0])];
        let skipped = Address::flat(1, [0, 0, 0]);
        let absent = Address::flat(0, [99, 99, 0]);
        let edits = [
            Edit {
                address: kept[0],
                band: Band {
                    quantity: 7,
                    step: 1,
                },
                values: Some(b"fine0"),
            },
            Edit {
                address: kept[0],
                band: Band {
                    quantity: 7,
                    step: 8,
                },
                values: Some(b"far0"),
            },
            Edit {
                address: kept[1],
                band: Band {
                    quantity: 7,
                    step: 16,
                },
                values: Some(b"top1"),
            },
            Edit {
                address: skipped,
                band: Band {
                    quantity: 7,
                    step: 8,
                },
                values: Some(b"skip"),
            },
        ];
        let head = db.commit(origin, &edits, &[])?;
        let mut batched = BTreeMap::new();
        db.walk_prefixes(
            origin.root,
            head.root,
            8,
            |a| Ok(a != skipped),
            |a, bands| {
                batched.insert(a, bands);
                Ok(())
            },
        )?;
        let mut single = BTreeMap::new();
        for a in kept {
            single.insert(a, db.read_prefix(head.root, a, 8)?);
        }
        assert_eq!(batched, single);

        let query = [kept[0], absent, kept[1]];
        let batch_cubes = db.read_head_cubes(&query, || Ok(()))?;
        let single_cubes: Vec<_> = query
            .into_iter()
            .map(|a| db.read_head_cube(a))
            .collect::<io::Result<_>>()?;
        assert_eq!(batch_cubes, single_cubes);

        let mut seen = 0;
        let stopped = db.read_head_cubes(&query, || {
            seen += 1;
            if seen == 2 {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "stop"));
            }
            Ok(())
        });
        assert_eq!(stopped.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(seen, 2);
        Ok(())
    }
}
