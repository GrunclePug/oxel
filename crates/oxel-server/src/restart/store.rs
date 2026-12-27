//! A complete tick enters the same background writer as the ground. Keep
//! each actor at a stable address even when it crosses a tile boundary.
use crate::{rollback::road::SOIL_VERSION, save::Saves};
use anyhow::{Result, ensure};
use miniz_oxide::{deflate::compress_to_vec_zlib, inflate::decompress_to_vec_zlib_with_limit};
use oxel_chunks::{Address, Band, Commit, Digest, Merge, Quantity, WorldStore, digest};
use std::{collections::BTreeMap, path::Path};

pub const CLOCK: u16 = 2;
pub const RIG: u16 = 3;
pub const SOIL: u16 = 4;
pub const BOAT: u16 = 5;
pub const PERSON: u16 = 6;
pub const THING: u16 = 7;
pub const PICTURE: u16 = 8;
const PAGE: usize = 64 * 1024;

pub fn mover(kind: u16) -> bool {
    matches!(kind, RIG | BOAT | PERSON | THING)
}

fn page_size(kind: u16) -> usize {
    match kind {
        SOIL => 256 * 1024,
        RIG => PAGE,
        _ => 2048,
    }
}

fn limit(kind: u16) -> usize {
    if kind == SOIL { 512 << 20 } else { 64 << 20 }
}
fn pack(kind: u16, bytes: &[u8]) -> Vec<u8> {
    if bytes.is_empty() {
        vec![]
    } else {
        compress_to_vec_zlib(bytes, if kind == RIG { 4 } else { 1 })
    }
}

/// A shorter replacement retires *all* old tail pages, even on the first save
/// after restarting with no previous rows in RAM.
pub fn pages(
    db: &WorldStore,
    cut: Commit,
    kind: u16,
    slot: usize,
    bytes: &[u8],
    mut emit: impl FnMut(Address, Band, Vec<u8>),
) -> Result<()> {
    ensure!(bytes.len() <= limit(kind), "oversized state");
    let size = page_size(kind);
    for (i, data) in bytes.chunks(size).enumerate() {
        emit(address(kind, slot, i), band(kind), pack(kind, data));
    }
    for i in bytes.len().div_ceil(size)..=limit(kind) / size {
        let a = address(kind, slot, i);
        if db.read(cut.root, a, band(kind))?.is_none() {
            break;
        }
        emit(a, band(kind), vec![]);
    }
    Ok(())
}

pub fn open(path: &Path) -> Result<WorldStore> {
    let schema = [CLOCK, RIG, SOIL, BOAT, PERSON, THING, PICTURE].map(|id| Quantity {
        id,
        merge: Merge::Replace,
    });
    // Domain checkpoints and road sheets both embed Inventory. Check its
    // revision in the generated root before reading either kind of row.
    Ok(WorldStore::open(
        path,
        2,
        71,
        u32::from(SOIL_VERSION),
        &schema,
    )?)
}

fn address(kind: u16, slot: usize, page: usize) -> Address {
    Address::flat(5, [slot as i128, page as i128, i128::from(kind)])
}

fn band(quantity: u16) -> Band {
    Band { quantity, step: 1 }
}

pub fn read(db: &WorldStore, cut: Commit, kind: u16, slot: usize) -> Result<Vec<u8>> {
    let size = page_size(kind);
    let mut bytes = Vec::new();
    for i in 0..=limit(kind) / size {
        let Some(page) = db.read(cut.root, address(kind, slot, i), band(kind))? else {
            break;
        };
        let page = decompress_to_vec_zlib_with_limit(&page, size)
            .map_err(|_| anyhow::anyhow!("invalid compressed page"))?;
        ensure!(!page.is_empty(), "empty page");
        bytes.extend_from_slice(&page);
        if page.len() < size {
            break;
        }
    }
    ensure!(
        !bytes.is_empty() && bytes.len() <= limit(kind),
        "missing or oversized row {kind}/{slot}"
    );
    Ok(bytes)
}

fn page(data: &[u8], i: usize, size: usize) -> &[u8] {
    let tail = data.get(i * size..).unwrap_or_default();
    &tail[..tail.len().min(size)]
}

#[derive(Default)]
pub struct Rows(pub BTreeMap<(u16, usize), Vec<u8>>);

impl Rows {
    pub fn fingerprint(&self) -> Digest {
        let mut ids = vec![];
        for (&(kind, slot), data) in &self.0 {
            ids.extend(kind.to_le_bytes());
            ids.extend((slot as u64).to_le_bytes());
            ids.extend(digest(data));
        }
        digest(&ids)
    }

    /// Compare with the last row handed off, including pages of a row
    /// that shrank. The worker compares again with the durable parent.
    pub fn queue(&self, old: &Rows, now: u32, saves: &mut Saves) -> [usize; 8] {
        let mut sent = [0; 8];
        for (&key, data) in &self.0 {
            let (kind, slot) = key;
            let size = page_size(kind);
            let before = old.0.get(&key).map_or(&[][..], Vec::as_slice);
            for i in 0..data.len().max(before.len()).div_ceil(size) {
                let next = page(data, i, size);
                let was = page(before, i, size);
                if next != was {
                    // Compress each changed page independently. A shorter
                    // result cannot shift a different page in the tree.
                    let packed = pack(kind, next);
                    sent[usize::from(kind)] += packed.len();
                    saves.change(now, address(kind, slot, i), band(kind), packed);
                }
            }
        }
        for (&key, data) in &old.0 {
            let (kind, slot) = key;
            let size = page_size(kind);
            if !self.0.contains_key(&key) {
                for i in 0..data.len().div_ceil(size) {
                    saves.change(now, address(kind, slot, i), band(kind), vec![]);
                }
            }
        }
        sent
    }
}

#[test]
fn a_shorter_row_retires_tail_pages_and_keeps_the_pinned_root() -> Result<()> {
    use std::sync::Arc;
    let dir = tempfile::tempdir()?;
    let db = Arc::new(open(&dir.path().join("world"))?);
    let mut old = Rows::default();
    old.0.insert((RIG, 0), vec![11; PAGE * 3]);
    old.0.insert((THING, 1), vec![23; page_size(THING)]);
    let mut saves = Saves::new(db.clone())?;
    old.queue(&Rows::default(), 0, &mut saves);
    let full = saves.drain()?;
    let mut next = Rows::default();
    next.0.insert((RIG, 0), vec![11; PAGE]);
    let mut saves = Saves::new(db.clone())?;
    next.queue(&old, 1000, &mut saves);
    let (short, w) = saves.finish()?;
    assert_eq!((w.bands, w.payload), (3, 0));
    assert_eq!(read(&db, short, RIG, 0)?, next.0[&(RIG, 0)]);
    assert!(read(&db, short, THING, 1).is_err());
    assert_eq!(read(&db, full, RIG, 0)?, old.0[&(RIG, 0)]);
    assert_eq!(read(&db, full, THING, 1)?, old.0[&(THING, 1)]);
    Ok(())
}

#[test]
fn changing_one_byte_rewrites_one_page_even_when_its_length_changes() -> Result<()> {
    use std::sync::Arc;
    let dir = tempfile::tempdir()?;
    let db = Arc::new(open(&dir.path().join("world"))?);
    let mut old = Rows::default();
    old.0.insert((RIG, 5), vec![0; PAGE * 4]);
    let mut saves = Saves::new(db.clone())?;
    old.queue(&Rows::default(), 0, &mut saves);
    let first = saves.drain()?;
    let mut next = Rows(old.0.clone());
    next.0.get_mut(&(RIG, 5)).unwrap()[PAGE + 5] = 1;
    let mut saves = Saves::new(db.clone())?;
    next.queue(&old, 1000, &mut saves);
    let (second, written) = saves.finish()?;
    assert_eq!(written.bands, 1);
    assert!(written.payload < PAGE);
    assert_eq!(read(&db, first, RIG, 5)?, old.0[&(RIG, 5)]);
    assert_eq!(read(&db, second, RIG, 5)?, next.0[&(RIG, 5)]);
    Ok(())
}

#[test]
fn reject_the_old_inventory_before_reading_any_pages() -> Result<()> {
    // The same generator covered both sizes of Inventory. Reproduce the
    // original identity, including the old quantity numbers.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old");
    let old = || {
        WorldStore::open(
            &path,
            2,
            71,
            1,
            &[2, 3, 4, 5, 6, 7, 8].map(|id| Quantity {
                id,
                merge: Merge::Replace,
            }),
        )
    };
    let db = old()?;
    let cut = db.commit(
        db.head()?,
        &[oxel_chunks::Edit {
            address: address(SOIL, 0, 0),
            band: band(SOIL),
            values: Some(b"unreadable ground page"),
        }],
        &[],
    )?;
    drop(db);
    assert!(
        open(&path).is_err(),
        "opened a world with unversioned inventory"
    );
    assert_eq!(old()?.head()?, cut);
    Ok(())
}
