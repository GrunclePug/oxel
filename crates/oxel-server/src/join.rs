//! A joining client asks for missing objects by hash. One wave batches all
//! sibling requests. The server can include several levels of tree metadata
//! per reply, but never guesses which value bands a client needs.
use crate::host::Wire;
use anyhow::{Context, Result, ensure};
use oxel_chunks::{Commit, Digest, Object, WorldStore};
use crate::net::loopback::{Conditions, Datagram, Link, MAX};
use crate::net::{Fetch, Publication};
use std::collections::{BTreeMap, BTreeSet};

const HOP_MS: u32 = 50;

pub fn connection() -> Result<Wire> {
    seat(0)
}
pub fn seat(id: u8) -> Result<Wire> {
    Wire::admit(
        Conditions {
            one_way_ms: 0,
            lose_every: None,
        },
        id,
    )
}

pub fn exchange(link: &mut Link, bytes: &[u8]) -> Result<Datagram> {
    link.ordered(0, bytes)?;
    link.receive(0).context("lost ordered message")
}

fn hop(link: &mut Link, now: u32, bytes: &[u8]) -> Result<Datagram> {
    link.ordered(now, bytes)?;
    ensure!(link.receive(now + HOP_MS - 1).is_none(), "early packet");
    link.receive(now + HOP_MS).context("lost join packet")
}

pub fn publication(head: Commit, slices: usize) -> Publication {
    Publication {
        version: head.version,
        root: head.root,
        parent: head.parent,
        slices: slices as u32,
    }
}

pub fn read_head(packet: &Datagram, slices: u32) -> Result<Commit> {
    let h = Publication::parse(packet.bytes()).context("invalid head")?;
    ensure!(h.slices == slices, "invalid slice count");
    Ok(Commit {
        root: h.root,
        parent: h.parent,
        version: h.version,
    })
}

/// Read back the exact live bytes. Peers can receive cubes in different
/// distance order, so compare sorted records after a process restart.
pub fn logged(store: &WorldStore, head: Commit) -> Result<Vec<Vec<u8>>> {
    let mut records = Vec::new();
    let present = store.live(head, |record| {
        records.push(record.bytes().to_vec());
        Ok(())
    })?;
    ensure!(present, "missing live records");
    records.sort_unstable();
    Ok(records)
}

#[derive(Default, Debug)]
pub struct Transfer {
    pub up: u64,
    pub down: u64,
    pub rounds: usize,
    pub bands: usize,
}

/// A short-lived grant starts at one server-selected subtree. Learn links
/// only from its verified descendants. No scan of unrelated tree branches.
struct Grant {
    seat: u8,
    visible: BTreeSet<Digest>,
    remaining: usize,
}

impl Grant {
    fn issue(seat: u8, root: Digest) -> Self {
        Self {
            seat,
            visible: BTreeSet::from([root]),
            remaining: 8192,
        }
    }

    fn read(&mut self, store: &WorldStore, id: Digest) -> Result<(Vec<u8>, Object)> {
        ensure!(self.visible.contains(&id), "outside grant");
        self.remaining = self
            .remaining
            .checked_sub(1)
            .context("join allowance exhausted")?;
        let raw = store.object(id)?.context("missing object")?;
        let object = Object::decode(&raw)?;
        self.visible.extend(object.links());
        ensure!(self.visible.len() <= 65_536, "oversized grant");
        Ok((raw, object))
    }
}

fn respond(
    server: &WorldStore,
    request: &[u8],
    grant: &mut Grant,
    wire: &mut Wire,
    received: &mut BTreeMap<Digest, Vec<u8>>,
    now: u32,
) -> Result<()> {
    ensure!(
        request.len() <= MAX && wire.seat == grant.seat,
        "invalid session"
    );
    let (&levels, hashes) = request.split_first().context("empty fetch")?;
    let (ids, tail) = hashes.as_chunks::<32>();
    ensure!(
        tail.is_empty() && !ids.is_empty() && levels <= 4,
        "invalid fetch"
    );
    // Zero asks to follow a cached path without returning its metadata.
    if levels == 0 {
        for &id in ids {
            grant.read(server, id)?;
        }
        return Ok(());
    }
    ensure!(
        ids.iter().all(|id| grant.visible.contains(id)),
        "outside grant"
    );
    let mut stack: Vec<_> = ids.iter().map(|&id| (id, levels)).collect();
    while let Some((id, depth)) = stack.pop() {
        let (raw, object) = grant.read(server, id)?;
        if depth > 1 && matches!(object, Object::Root { .. } | Object::Node { .. }) {
            stack.extend(object.links().into_iter().map(|child| (child, depth - 1)));
        }
        let mut message = id.to_vec();
        message.extend(raw);
        ensure!(message.len() <= MAX, "test object exceeds packet budget");
        let packet = hop(&mut wire.down, now, &message)?;
        let (id, bytes) = packet
            .bytes()
            .split_first_chunk::<32>()
            .context("short object")?;
        ensure!(oxel_chunks::digest(bytes) == *id, "damaged reply");
        received.insert(*id, bytes.to_vec());
    }
    Ok(())
}

/// Complete caches can stop at any object already present. Only use this
/// path for clients that have never omitted finer bands, or finished refining.
pub fn fetch(server: &WorldStore, cache: &WorldStore, levels: u8) -> Result<Transfer> {
    download(server, cache, levels, None)
}

/// A partial cache already has proofs for finer bands. Inspect those proofs
/// locally when approaching, even if the root itself has not changed.
pub fn refine(server: &WorldStore, cache: &WorldStore, step: u32) -> Result<Transfer> {
    ensure!(step.is_power_of_two(), "bad step");
    download(server, cache, 4, Some(step))
}

fn links(object: &Object, step: Option<u32>) -> Vec<Digest> {
    if let (Some(step), Object::Cube { bands, .. }) = (step, object) {
        return bands
            .iter()
            .filter_map(|(b, id)| (b.step >= step).then_some(*id))
            .collect();
    }
    object.links()
}

fn download(
    server: &WorldStore,
    cache: &WorldStore,
    levels: u8,
    step: Option<u32>,
) -> Result<Transfer> {
    let mut wire = Wire::new(Conditions {
        one_way_ms: HOP_MS,
        lose_every: None,
    })?;
    let pinned = server.head()?;
    let advertisement = publication(pinned, 0).encode();
    let mut grant = Grant::issue(wire.seat, pinned.root);
    let mut parents = BTreeMap::new();
    let mut followed = BTreeSet::new();
    let target = read_head(&hop(&mut wire.down, 0, &advertisement)?, 0)?;
    let mut now = HOP_MS;
    let mut need = BTreeSet::from([target.root]);
    let mut stats = Transfer::default();
    // A bounded proof world fits in one import. An interrupted join leaves
    // either the previous coverage or a complete set for the requested step.
    let mut incoming = BTreeMap::new();
    while !need.is_empty() {
        let mut missing = Vec::new();
        while let Some(id) = need.pop_first() {
            if incoming.contains_key(&id) {
                continue;
            }
            match cache.object(id)? {
                None => missing.push(id),
                Some(raw) if step.is_some() => {
                    for child in links(&Object::decode(&raw)?, step) {
                        parents.insert(child, id);
                        need.insert(child);
                    }
                }
                Some(_) => {}
            }
        }
        if missing.is_empty() {
            break;
        }
        stats.rounds += 1;
        let mut wave = BTreeMap::new();
        let mut paths = Vec::new();
        for &id in &missing {
            let mut path = Vec::new();
            let mut node = id;
            while let Some(&parent) = parents.get(&node) {
                if !followed.insert(parent) {
                    break;
                }
                path.push(parent);
                node = parent;
            }
            paths.extend(path.into_iter().rev());
        }
        for batch in paths.chunks((MAX - 1) / 32) {
            let mut path = vec![0];
            path.extend(batch.as_flattened());
            let packet = hop(&mut wire.up, now, &path)?;
            respond(
                server,
                packet.bytes(),
                &mut grant,
                &mut wire,
                &mut wave,
                now + HOP_MS,
            )?;
        }
        for batch in missing.chunks((MAX - 1) / 32) {
            let fetch = Fetch {
                objects: batch,
                levels,
            };
            let mut request = vec![fetch.levels];
            request.extend(fetch.objects.as_flattened());
            let packet = hop(&mut wire.up, now, &request)?;
            respond(
                server,
                packet.bytes(),
                &mut grant,
                &mut wire,
                &mut wave,
                now + HOP_MS,
            )?;
        }
        now += 2 * HOP_MS;
        for (id, raw) in wave {
            if incoming.contains_key(&id) || cache.object(id)?.is_some() {
                continue;
            }
            let object = Object::decode(&raw)?;
            stats.bands += usize::from(matches!(object, Object::Values(_)));
            need.extend(links(&object, step));
            incoming.insert(id, raw);
        }
    }
    if !incoming.is_empty() {
        let batch: Vec<_> = incoming
            .iter()
            .map(|(id, bytes)| (*id, bytes.as_slice()))
            .collect();
        cache.import_many(&batch)?;
    }
    cache.adopt(target)?;
    ensure!(cache.head()? == target, "join root differs");
    stats.up = wire.up.traffic().bytes;
    stats.down = wire.down.traffic().bytes;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_root_is_still_on_disk_but_outside_the_grant() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = crate::dig::open(&dir.path().join("server"))?;
        let old = store.head()?;
        let new = store.commit(
            old,
            &[oxel_chunks::Edit {
                address: crate::dig::address(7),
                band: oxel_chunks::Band {
                    quantity: 2,
                    step: 1,
                },
                values: Some(&[0; 512]),
            }],
            &[],
        )?;
        let mut grant = Grant::issue(0, new.root);
        let mut wire = connection()?;
        let mut wave = BTreeMap::new();
        let mut bytes = vec![4];
        bytes.extend(new.root);
        bytes.extend(old.root);
        let packet = exchange(&mut wire.up, &bytes)?;
        assert!(respond(&store, packet.bytes(), &mut grant, &mut wire, &mut wave, 0).is_err());
        assert!(wave.is_empty());
        assert_eq!(wire.down.traffic().bytes, 0);
        assert!(store.object(old.root)?.is_some());
        Ok(())
    }
}
