//! A slot may start a fresh world only after preserving its previous occupant.
//! A strict authority open must instead reject any mismatch.
use super::*;
mod recovery;
use redb::{BackendError, DatabaseError, StorageBackend, StorageError, backends::FileBackend};
use std::{
    fs,
    ops::Bound::Unbounded,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

/// Version one had no file marker. Objects and network frames have independent versions.
pub const WORLD_FILE_VERSION: u32 = 2;
pub(super) const FORMAT: TableDefinition<u8, &[u8]> = TableDefinition::new("oxel-world");

pub(super) fn marker(root: Digest) -> [u8; 36] {
    let mut bytes = [0; 36];
    bytes[..4].copy_from_slice(&WORLD_FILE_VERSION.to_le_bytes());
    bytes[4..].copy_from_slice(&root);
    bytes
}

pub(super) fn matches(db: &impl ReadableDatabase, root: Digest) -> io::Result<bool> {
    let tx = db.begin_read().map_err(io::Error::other)?;
    let table = match tx.open_table(FORMAT) {
        Ok(table) => table,
        Err(redb::TableError::Storage(e)) => return Err(io::Error::other(e)),
        Err(_) => return Ok(false),
    };
    Ok(table
        .get(0)
        .map_err(io::Error::other)?
        .is_some_and(|v| v.value() == marker(root)))
}

fn regular(path: &Path) -> io::Result<Option<File>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(m) if !m.is_file() => Err(invalid("expected a regular world file")),
        Ok(_) => File::options().read(true).write(true).open(path).map(Some),
    }
}

// Request a whole-file lock, including redb's reserved range, before a
// rename or a capped session. It stays held until the handle is dropped.
fn exclusive(file: File) -> io::Result<FileBackend> {
    let backend = FileBackend::new(file);
    if !backend.try_lock_range(Unbounded, Unbounded)? {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "world is already open",
        ));
    }
    Ok(backend)
}

// Lock a stable name across the probe and the rename. A lock only on the
// old inode would allow a second opener to rotate its replacement.
fn claim(path: &Path) -> io::Result<File> {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(name)?;
    file.try_lock()?;
    Ok(file)
}

fn backup(path: &Path) -> io::Result<PathBuf> {
    for i in 1..=u32::MAX {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".previous-{i}"));
        let old = PathBuf::from(name);
        // Hard links never replace a previous backup or require a second
        // world's worth of free space. On unsupported volumes fail closed.
        match fs::hard_link(path, &old) {
            Ok(()) => return Ok(old),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free world backup name"))
}

/// Start fresh only after closing the active slot. Return the preserved file.
pub fn put_aside_store(path: impl AsRef<Path>) -> io::Result<Option<PathBuf>> {
    let path = path.as_ref();
    if !path.try_exists()? {
        return Ok(None);
    }
    let _slot = claim(path)?;
    let Some(file) = regular(path)? else {
        return Ok(None);
    };
    let _world = exclusive(file)?;
    let old = backup(path)?;
    fs::remove_file(path)?;
    Ok(Some(old))
}

#[derive(Debug)]
pub(super) struct Capacity {
    _slot: File,
    bytes: AtomicU64,
    ceiling: AtomicU64,
}

#[derive(Debug)]
struct Limited {
    file: FileBackend,
    capacity: Arc<Capacity>,
}

impl Limited {
    fn check(&self, end: u64) -> Result<(), BackendError> {
        if end > self.capacity.ceiling.load(Relaxed) && end > self.capacity.bytes.load(Relaxed) {
            return Err(
                io::Error::new(io::ErrorKind::StorageFull, "world save limit reached").into(),
            );
        }
        Ok(())
    }
}

// This backend holds an exclusive lock before redb sees it.
impl StorageBackend for Limited {
    fn len(&self) -> Result<u64, BackendError> {
        self.file.len()
    }
    fn read(&self, at: u64, out: &mut [u8]) -> Result<(), BackendError> {
        self.file.read(at, out)
    }
    fn sync_data(&self) -> Result<(), BackendError> {
        self.file.sync_data()
    }
    fn set_len(&self, n: u64) -> Result<(), BackendError> {
        self.check(n)?;
        self.file.set_len(n)?;
        self.capacity.bytes.store(n, Relaxed);
        Ok(())
    }
    fn write(&self, at: u64, data: &[u8]) -> Result<(), BackendError> {
        let end = at.saturating_add(data.len() as u64);
        self.check(end)?;
        self.file.write(at, data)?;
        self.capacity.bytes.fetch_max(end, Relaxed);
        Ok(())
    }
    fn close(&self) -> Result<(), BackendError> {
        self.file.close()
    }
}

fn compatible(file: &File, root: Digest, cache: usize, stop: &Arc<AtomicBool>) -> io::Result<bool> {
    if file.metadata()?.len() == 0 {
        return Ok(false);
    }
    // Check unknown files without ever letting redb write to their storage.
    let db = Database::builder()
        .set_cache_size(cache)
        .set_check_integrity_on_open(true)
        .open_read_only_with_backend(recovery::Preview::new(file, stop)?);
    match db {
        Ok(db) => matches(&db, root),
        Err(DatabaseError::RepairAborted) => recovery::probe(file, root, cache, stop),
        Err(
            DatabaseError::UpgradeRequired(_) | DatabaseError::Storage(StorageError::Corrupted(_)),
        ) => Ok(false),
        Err(DatabaseError::Storage(StorageError::Io(e)))
            if matches!(
                e.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(io::Error::other(e)),
    }
}

impl WorldStore {
    /// Open a local save slot with a hard file length ceiling. An incompatible
    /// world is kept alongside it. I/O failures and busy files stay in place.
    pub fn open_slot(
        path: impl AsRef<Path>,
        world: u64,
        seed: u64,
        generator: u32,
        schema: &[Quantity],
        cache_bytes: usize,
        limit_bytes: u64,
    ) -> io::Result<(Self, Option<PathBuf>)> {
        Self::open_slot_until(
            path,
            world,
            seed,
            generator,
            schema,
            (cache_bytes, limit_bytes),
            &Arc::default(),
        )
    }

    /// As `open_slot`, with (cache bytes, file limit) and a stop flag
    /// for the initial scan. Set it once to interrupt verification.
    /// It cannot cancel any write to a live world.
    pub fn open_slot_until(
        path: impl AsRef<Path>,
        world: u64,
        seed: u64,
        generator: u32,
        schema: &[Quantity],
        (cache_bytes, limit_bytes): (usize, u64),
        stop: &Arc<AtomicBool>,
    ) -> io::Result<(Self, Option<PathBuf>)> {
        let path = path.as_ref();
        if stop.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let mut staged = None;
        let mut occupied = None;
        let capacity = Arc::new(Capacity {
            _slot: claim(path)?,
            bytes: AtomicU64::new(0),
            ceiling: AtomicU64::new(limit_bytes),
        });
        let mut store = Self::connect(world, seed, generator, schema, false, |root| {
            let check = |file: &File| {
                let result = compatible(file, root, cache_bytes, stop);
                // A cancelled scan is neither a bad file nor a mismatched
                // identity. Never replace the occupant on this path.
                if stop.load(Relaxed) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                result
            };
            let current = match regular(path)? {
                None => None,
                Some(f) if check(&f)? => Some(exclusive(f)?),
                Some(f) => {
                    occupied = Some(exclusive(f)?);
                    None
                }
            };
            let empty = current.is_none();
            let file = match current {
                Some(file) => file,
                None => {
                    let temp =
                        tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
                    let file = exclusive(temp.as_file().try_clone()?)?;
                    staged = Some(temp);
                    file
                }
            };
            capacity.bytes.store(file.len()?, Relaxed);
            let db = Database::builder()
                .set_cache_size(cache_bytes)
                .create_with_backend(Limited {
                    file,
                    capacity: capacity.clone(),
                })
                .map_err(io::Error::other)?;
            Ok((db, empty))
        })?;
        // Publish only a complete, readable database. A failed initial
        // allocation must leave the old slot and all backups untouched.
        let mut previous = None;
        if let Some(temp) = staged {
            if stop.load(Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if occupied.is_some() {
                previous = Some(backup(path)?);
                temp.persist(path).map_err(|e| e.error)?;
            } else {
                temp.persist_noclobber(path).map_err(|e| e.error)?;
            }
        }
        store.capacity = Some(capacity);
        Ok((store, previous))
    }

    /// Current file length and configured ceiling. Lowering the ceiling never
    /// truncates a committed world, and prevents further growth immediately.
    pub fn capacity(&self) -> Option<(u64, u64)> {
        self.capacity
            .as_ref()
            .map(|c| (c.bytes.load(Relaxed), c.ceiling.load(Relaxed)))
    }

    pub fn set_limit(&self, bytes: u64) -> io::Result<()> {
        let c = self
            .capacity
            .as_ref()
            .ok_or_else(|| invalid("world is not a save slot"))?;
        c.ceiling.store(bytes, Relaxed);
        Ok(())
    }
}
