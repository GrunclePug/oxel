//! The old scene files save no edits. A cube's one band holds the positions
//! where the game requested it. Several entities may need the same cube.
use super::SaveFile;
use oxel_chunks::{Address, Band, Digest, Edit, Merge, Quantity, WorldStore, digest};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

const REQUIRED: Band = Band {
    quantity: 1,
    step: 1,
};
const SCHEMA: [Quantity; 1] = [Quantity {
    id: REQUIRED.quantity,
    merge: Merge::Replace,
}];

fn world(file: &SaveFile) -> u64 {
    let hash = digest(file.game.as_bytes());
    u64::from_le_bytes(*hash.first_chunk().expect("32-byte digest"))
}

fn path(slot: &Path, file: &SaveFile) -> PathBuf {
    slot.with_file_name(format!(
        "world-{:016x}-{:016x}.redb",
        world(file),
        file.rng.seed()
    ))
}

pub(super) fn open(slot: &Path, file: &SaveFile) -> io::Result<WorldStore> {
    WorldStore::open(path(slot, file), world(file), file.rng.seed(), 1, &SCHEMA)
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid required cube list")
}

pub(super) fn required(store: &WorldStore, root: Digest) -> io::Result<Vec<Address>> {
    let generated = store.at(0)?.ok_or_else(invalid)?;
    let mut ordered = Vec::new();
    store.walk(generated.root, root, |address| {
        let bytes = store.read(root, address, REQUIRED)?.ok_or_else(invalid)?;
        let (positions, tail) = bytes.as_chunks::<8>();
        if !tail.is_empty() {
            return Err(invalid());
        }
        ordered.extend(
            positions
                .iter()
                .map(|&index| (u64::from_le_bytes(index), address)),
        );
        Ok(())
    })?;
    ordered.sort_unstable_by_key(|&(index, _)| index);
    ordered
        .into_iter()
        .enumerate()
        .map(|(i, (index, address))| (index == i as u64).then_some(address).ok_or_else(invalid))
        .collect()
}

pub(super) fn publish(slot: &Path, file: &SaveFile) -> io::Result<Digest> {
    publish_to(&open(slot, file)?, &file.chunks)
}

fn publish_to(store: &WorldStore, chunks: &[Address]) -> io::Result<Digest> {
    let parent = store.head()?;
    let before = required(store, parent.root)?;
    if before == chunks {
        return Ok(parent.root);
    }
    // Empty the bands of cubes the next tick no longer needs.
    let mut bands: BTreeMap<_, _> = before.into_iter().map(|a| (a, Vec::new())).collect();
    for (index, &address) in chunks.iter().enumerate() {
        bands
            .entry(address)
            .or_default()
            .extend_from_slice(&(index as u64).to_le_bytes());
    }
    let edits: Vec<_> = bands
        .iter()
        .map(|(&address, positions)| Edit {
            address,
            band: REQUIRED,
            values: (!positions.is_empty()).then_some(positions.as_slice()),
        })
        .collect();
    let root = store.commit(parent, &edits, &[])?.root;
    if required(store, root)? != chunks {
        return Err(invalid());
    }
    Ok(root)
}

pub(super) fn load(slot: &Path, file: &SaveFile, root: Digest) -> io::Result<Vec<Address>> {
    if path(slot, file).try_exists()?
        && let Ok(store) = open(slot, file)
        && store.object(root)?.is_some()
    {
        return required(&store, root);
    }
    // A copy may be alone, on read-only storage or next to another history.
    // Accept its portable list only if it reconstructs the pinned root.
    let store = WorldStore::memory(world(file), file.rng.seed(), 1, &SCHEMA)?;
    if publish_to(&store, &file.chunks)? != root {
        return Err(invalid());
    }
    Ok(file.chunks.clone())
}
