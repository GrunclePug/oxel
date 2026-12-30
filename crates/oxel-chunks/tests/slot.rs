#![cfg(feature = "disk")]
use oxel_chunks::{
    Address, Band, Edit, Merge, Quantity, WORLD_FILE_VERSION, WorldStore, put_aside_store,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const SCHEMA: [Quantity; 1] = [Quantity {
    id: 7,
    merge: Merge::Replace,
}];
const LIMIT: u64 = 16_000_000;

fn open(path: &Path) -> io::Result<(WorldStore, Option<PathBuf>)> {
    WorldStore::open_slot(path, 3, 7, 1, &SCHEMA, 1 << 20, LIMIT)
}

fn write(db: &WorldStore, data: &[u8]) -> io::Result<()> {
    db.commit(
        db.head()?,
        &[Edit {
            address: Address::flat(0, [42, 0, 0]),
            band: Band {
                quantity: 7,
                step: 1,
            },
            values: Some(data),
        }],
        &[],
    )?;
    Ok(())
}

#[test]
fn a_busy_slot_cannot_be_replaced_or_reset() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let (db, old) = open(&path)?;
    assert!(old.is_none());
    write(&db, b"home")?;
    assert!(open(&path).is_err());
    assert!(WorldStore::open(&path, 3, 7, 1, &SCHEMA).is_err());
    assert!(put_aside_store(&path).is_err());
    assert_eq!(fs::read_dir(dir.path())?.count(), 2); // World and its stable lock.
    let head = db.head()?;
    drop(db);
    let db = WorldStore::open(&path, 3, 7, 1, &SCHEMA)?;
    assert_eq!(db.head()?, head);
    assert!(put_aside_store(&path).is_err());
    drop(db);
    let (db, old) = open(&path)?;
    assert!(old.is_none());
    assert_eq!(db.head()?, head);
    drop(db);
    let previous = put_aside_store(&path)?.expect("old world");
    assert!(put_aside_store(&path)?.is_none());
    assert_eq!(open(&previous)?.0.head()?, head);
    Ok(())
}

#[test]
fn incompatible_files_are_preserved_byte_for_byte() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let first = dir.path().join("slot.previous-1");
    fs::write(&first, b"do not replace")?;
    let mut kept = vec![(first, b"do not replace".to_vec())];
    for data in [vec![], b"foreign".to_vec(), vec![42; 1024 * 1024]] {
        fs::write(&path, &data)?;
        let (db, old) = open(&path)?;
        assert_eq!(db.head()?.version, 0);
        kept.push((old.expect("foreign file"), data));
        drop(db);
        fs::remove_file(&path)?;
    }
    for version in [None, Some(1), Some(WORLD_FILE_VERSION + 1)] {
        drop(open(&path)?);
        let db = redb::Database::open(&path).map_err(io::Error::other)?;
        let tx = db.begin_write().map_err(io::Error::other)?;
        let format = redb::TableDefinition::<u8, &[u8]>::new("oxel-world");
        if let Some(version) = version {
            let mut row = [0u8; 36];
            row[..4].copy_from_slice(&version.to_le_bytes());
            tx.open_table(format)
                .map_err(io::Error::other)?
                .insert(0, row.as_slice())
                .map_err(io::Error::other)?;
        } else {
            tx.delete_table(format).map_err(io::Error::other)?;
        }
        tx.commit().map_err(io::Error::other)?;
        drop(db);
        let bytes = fs::read(&path)?;
        let (_, old) = open(&path)?;
        kept.push((old.expect("version mismatch"), bytes));
    }
    let foreign = fs::read(&path)?;
    let (_, old) = WorldStore::open_slot(&path, 3, 8, 1, &SCHEMA, 1 << 20, LIMIT)?;
    kept.push((old.expect("wrong seed"), foreign));
    for (old, bytes) in kept {
        assert_eq!(fs::read(old)?, bytes);
    }
    Ok(())
}

#[test]
fn refused_growth_preserves_the_last_root() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let (db, _) = open(&path)?;
    write(&db, b"before")?;
    let before = db.head()?;
    let (bytes, limit) = db.capacity().unwrap();
    assert_eq!(limit, LIMIT);
    db.set_limit(bytes)?;
    assert!(write(&db, &vec![1; bytes as usize + 1]).is_err());
    drop(db);
    assert!(fs::metadata(&path)?.len() <= bytes);
    let (db, old) = open(&path)?;
    assert!(old.is_none());
    assert_eq!(db.head()?, before);
    write(&db, b"more")?;
    Ok(())
}

#[test]
fn a_crash_after_commit_reopens_the_same_slot() -> io::Result<()> {
    const VAR: &str = "OXEL_SLOT_CRASH_PATH";
    if let Some(path) = std::env::var_os(VAR) {
        let (db, _) = open(Path::new(&path))?;
        write(&db, b"before exit")?;
        std::process::exit(37);
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let status = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", "a_crash_after_commit_reopens_the_same_slot"])
        .env(VAR, &path)
        .status()?;
    assert_eq!(status.code(), Some(37));
    let other = dir.path().join("other");
    fs::copy(&path, &other)?;
    let before = fs::read(&other)?;
    let (_, backup) = WorldStore::open_slot(&other, 3, 8, 1, &SCHEMA, 1 << 20, LIMIT)?;
    assert!(fs::read(backup.expect("different seed"))? == before);
    let (db, old) = open(&path)?;
    assert!(old.is_none());
    assert_eq!(db.head()?.version, 1);
    Ok(())
}

#[test]
fn failed_initialisation_leaves_the_previous_slot_in_place() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let (db, _) = open(&path)?;
    write(&db, b"resident")?;
    let head = db.head()?;
    drop(db);
    let before = fs::read(&path)?;
    assert!(WorldStore::open_slot(&path, 99, 0, 0, &SCHEMA, 1 << 20, 65_536).is_err());
    assert!(fs::read(&path)? == before);
    assert_eq!(fs::read_dir(dir.path())?.count(), 2);
    assert_eq!(open(&path)?.0.head()?, head);
    Ok(())
}

#[test]
fn only_one_open_can_replace_a_foreign_slot() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    fs::write(&path, b"foreign")?;
    let start = std::sync::Barrier::new(12);
    let winners = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..12)
            .map(|_| {
                s.spawn(|| {
                    start.wait();
                    open(&path)
                })
            })
            .collect();
        jobs.into_iter()
            .filter_map(|j| j.join().unwrap().ok())
            .collect::<Vec<_>>()
    });
    assert_eq!(winners.len(), 1);
    assert_eq!(fs::read(winners[0].1.as_ref().unwrap())?, b"foreign");
    Ok(())
}

#[test]
fn closing_during_open_never_replaces_the_existing_slot() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let (db, _) = open(&path)?;
    write(&db, b"trail")?;
    let head = db.head()?;
    drop(db);
    let before = fs::read(&path)?;
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    // A different seed would normally move this slot aside.
    let result = WorldStore::open_slot_until(&path, 3, 8, 1, &SCHEMA, (1 << 20, LIMIT), &stop);
    assert!(matches!(result, Err(e) if e.kind() == io::ErrorKind::Interrupted));
    assert!(fs::read(&path)? == before);
    assert_eq!(fs::read_dir(dir.path())?.count(), 2);
    assert_eq!(open(&path)?.0.head()?, head);
    Ok(())
}

#[test]
fn closing_after_verification_still_publishes_the_last_write() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slot");
    let stop = std::sync::Arc::default();
    let (db, _) = WorldStore::open_slot_until(&path, 3, 7, 1, &SCHEMA, (1 << 20, LIMIT), &stop)?;
    write(&db, b"before")?;
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    write(&db, b"last edit")?;
    let head = db.head()?;
    drop(db);
    let (reopened, old) = open(&path)?;
    assert!(old.is_none());
    assert_eq!(reopened.head()?, head);
    Ok(())
}
