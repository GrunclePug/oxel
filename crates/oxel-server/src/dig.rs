//! Two shovels at a cube boundary. The world generator supplies 20 kg of
//! soil per cell. Each band stores signed changes in grams, in hierarchical order.
use crate::host::Wire;
use crate::join::{connection, exchange, fetch, logged, publication, read_head, refine};
use anyhow::{Context, Result, ensure};
use oxel_chunks::{
    Address, Band, Brick, BrickId, Commit, DIFF, Diff, Edit, Header, Layout, Merge, Prepared,
    Quantity, Record, Slice, Time, WorldStore,
};
use crate::net::{Proposal, loopback::Datagram};
use std::path::Path;

const WORLD: u64 = 2;
const GENERATOR: u32 = 1;
const SOIL: u16 = 2;
type Movement = [Vec<u8>; 2];
const FINE: Band = Band {
    quantity: SOIL,
    step: 1,
};
const COARSE: Band = Band {
    quantity: SOIL,
    step: 2,
};
const SCHEMA: [Quantity; 1] = [Quantity {
    id: SOIL,
    merge: Merge::Add,
}];
const MASS: i64 = 20_000;
const PIT: u32 = 6;
const PILE: u32 = 7;
const CELLS: usize = 8 * 8;
const FINE_CELLS: usize = CELLS - CELLS / 4;

pub fn open(root: &Path) -> Result<WorldStore> {
    Ok(WorldStore::open(root, WORLD, 71, GENERATOR, &SCHEMA)?)
}

pub fn instrumented(
    path: &Path,
    delay: std::time::Duration,
) -> Result<(WorldStore, std::sync::Arc<crate::sync::Probe>)> {
    let file = redb::backends::FileBackend::new(std::fs::File::create_new(path)?);
    let probe = std::sync::Arc::new(crate::sync::Probe::default());
    let backend = crate::sync::Slow {
        file,
        delay,
        probe: probe.clone(),
    };
    let store = WorldStore::open_with_backend(backend, WORLD, 71, GENERATOR, &SCHEMA)?;
    Ok((store, probe))
}

pub fn address(handle: u32) -> Address {
    Address::flat(12, [i128::from(handle), 0, 0])
}

fn shovel(handle: u32) -> Slice {
    let x = if handle == PIT { 7 } else { 0 };
    Slice {
        start: [x, 3, 0],
        end: [x + 1, 4, 1],
        step: [1; 3],
    }
}

fn cell(handle: u32) -> usize {
    let layout = Layout::new([8, 8, 1], 8, 8).expect("fixed soil grid");
    layout
        .index(shovel(handle).start)
        .expect("inside shovel grid")
        - CELLS / 4
}

fn band(store: &WorldStore, at: Commit, handle: u32) -> Result<Vec<u8>> {
    let bytes = store
        .read(at.root, address(handle), FINE)?
        .context("missing band")?;
    ensure!(bytes.len() == FINE_CELLS * 8, "wrong band size");
    Ok(bytes)
}

fn change(bytes: &[u8], handle: u32) -> i64 {
    i64::from_le_bytes(bytes.as_chunks::<8>().0[cell(handle)])
}

fn balance(store: &WorldStore, at: Commit) -> Result<[i64; 2]> {
    let mut result = [0; 2];
    for (i, handle) in [PIT, PILE].into_iter().enumerate() {
        result[i] = MASS
            .checked_add(change(&band(store, at, handle)?, handle))
            .context("soil overflow")?;
    }
    Ok(result)
}

/// Give all eight cubes distinct contents, conserving the generated amount.
fn prepare(store: &WorldStore) -> Result<Commit> {
    let mut bands = Vec::new();
    for h in 0..8 {
        for (b, len) in [(COARSE, CELLS / 4), (FINE, FINE_CELLS)] {
            let mut bytes = vec![0; 8 * len];
            let moved = i64::from(h + 1);
            bytes[..8].copy_from_slice(&moved.to_le_bytes());
            bytes[8..16].copy_from_slice(&(-moved).to_le_bytes());
            bands.push((h, b, bytes));
        }
    }
    let edits: Vec<_> = bands
        .iter()
        .map(|(h, b, bytes)| Edit {
            address: address(*h),
            band: *b,
            values: Some(bytes),
        })
        .collect();
    Ok(store.commit(store.head()?, &edits, &[])?)
}

fn transfer(pit: &mut [u8], pile: &mut [u8], grams: i64) -> Result<()> {
    ensure!(grams > 0, "empty shovel");
    for (handle, bytes, delta) in [(PIT, pit, -grams), (PILE, pile, grams)] {
        let next = change(bytes, handle)
            .checked_add(delta)
            .context("soil overflow")?;
        ensure!(
            (-MASS..=i64::MAX - MASS).contains(&next),
            "insufficient stock or room"
        );
        bytes.as_chunks_mut::<8>().0[cell(handle)] = next.to_le_bytes();
    }
    Ok(())
}

/// Both halves are staged at one parent. Chunks also checks the sum of all
/// Add edits per quantity, including transfers across the boundary.
fn stage(store: &WorldStore, parent: Commit, grams: i64) -> Result<(Prepared, Movement)> {
    ensure!(grams > 0, "empty shovel");
    let mut pit = band(store, parent, PIT)?;
    let mut pile = band(store, parent, PILE)?;
    transfer(&mut pit, &mut pile, grams)?;
    let edits = [
        Edit {
            address: address(PIT),
            band: FINE,
            values: Some(&pit),
        },
        Edit {
            address: address(PILE),
            band: FINE,
            values: Some(&pile),
        },
    ];
    let version = parent.version.checked_add(1).context("version full")?;
    let values = [(-grams).to_le_bytes(), grams.to_le_bytes()];
    let mut records = [Vec::new(), Vec::new()];
    for (out, (handle, quantity, diff)) in records.iter_mut().zip(sides(parent, &values)) {
        let header = Header {
            world: WORLD,
            generator: GENERATOR,
            address: address(handle),
            version,
            at: Time(0).after(version as f64 * 0.1),
        };
        let mut payload = Vec::new();
        diff.encode(&mut payload)?;
        let brick = Brick {
            id: BrickId { quantity, index: 0 },
            codec: DIFF,
            bytes: &payload,
        };
        Record::encode(header, &[brick], out).map_err(|e| anyhow::anyhow!("soil: {e:?}"))?;
    }
    let batch = store.prepare_live(parent, &edits, &[], &[&records[0], &records[1]])?;
    Ok((batch, records))
}

fn sides(parent: Commit, values: &[[u8; 8]; 2]) -> [(u32, u16, Diff<'_>); 2] {
    [PIT, PILE].map(|handle| {
        (
            handle,
            SOIL,
            Diff {
                before: parent.version,
                merge: Merge::Add,
                slice: shovel(handle),
                values: &values[(handle - PIT) as usize],
            },
        )
    })
}

/// The session fixes the world and maps two short handles to cube addresses.
/// Each proposal and each live update carries exactly two one-cell slices.
fn slices(parent: Commit, action: u64, grams: i64) -> Result<Vec<u8>> {
    ensure!(grams > 0, "positive load required");
    let values = [(-grams).to_le_bytes(), grams.to_le_bytes()];
    let edits = sides(parent, &values);
    let proposal = Proposal {
        action,
        edits: &edits,
    };
    let mut bytes = proposal.action.to_le_bytes().to_vec();
    bytes.extend(parent.root);
    for (handle, quantity, diff) in proposal.edits {
        bytes.extend(handle.to_le_bytes());
        bytes.extend(quantity.to_le_bytes());
        let mut data = Vec::new();
        diff.encode(&mut data)?;
        bytes.extend((data.len() as u16).to_le_bytes());
        bytes.extend(data);
    }
    Ok(bytes)
}

fn parse(mut bytes: &[u8], parent: Commit) -> Result<(u64, i64)> {
    fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N]> {
        let (head, rest) = bytes.split_first_chunk().context("truncated dig")?;
        *bytes = rest;
        Ok(*head)
    }
    let action = u64::from_le_bytes(take(&mut bytes)?);
    ensure!(take::<32>(&mut bytes)? == parent.root, "wrong parent");
    let mut amount = [0; 2];
    for (n, handle) in [PIT, PILE].into_iter().enumerate() {
        ensure!(
            u32::from_le_bytes(take(&mut bytes)?) == handle
                && u16::from_le_bytes(take(&mut bytes)?) == SOIL,
            "wrong handle or quantity"
        );
        let len = usize::from(u16::from_le_bytes(take(&mut bytes)?));
        let (body, rest) = bytes.split_at_checked(len).context("truncated slice")?;
        let diff = Diff::parse(body)?;
        ensure!(
            diff.before == parent.version
                && diff.merge == Merge::Add
                && diff.slice == shovel(handle),
            "wrong base, rule or box"
        );
        amount[n] = i64::from_le_bytes(diff.values.try_into()?);
        bytes = rest;
    }
    let [debit, credit] = amount;
    ensure!(
        bytes.is_empty() && credit > 0 && debit == -credit,
        "unbalanced dig"
    );
    Ok((action, credit))
}

struct Seat {
    can_dig: bool,
    at: u32,
    last: u64,
}

struct Site {
    store: WorldStore,
    seats: [Seat; 2],
}

impl Site {
    fn new(path: &Path) -> Result<Self> {
        Self::from_store(open(path)?)
    }

    fn from_store(store: WorldStore) -> Result<Self> {
        prepare(&store)?;
        Ok(Self {
            store,
            seats: std::array::from_fn(|_| Seat {
                can_dig: true,
                at: PIT,
                last: 0,
            }),
        })
    }

    fn decide(
        &self,
        parent: Commit,
        stock: i64,
        packets: [Option<(u8, Datagram)>; 2],
    ) -> Result<(i64, [Option<u64>; 2])> {
        let mut moved = 0;
        let mut ids = [None; 2];
        for (i, request) in packets.iter().enumerate() {
            let Some((sender, request)) = request else {
                continue;
            };
            if usize::from(*sender) != i {
                continue;
            }
            let seat = &self.seats[i];
            // A bad proposal cannot veto another seat's valid transfer.
            if !seat.can_dig || seat.at != PIT {
                continue;
            }
            let Ok((id, grams)) = parse(request.bytes(), parent) else {
                continue;
            };
            if id <= seat.last || grams > 5000 || grams > stock - moved {
                continue;
            }
            ids[i] = Some(id);
            moved += grams;
        }
        ensure!(moved > 0, "no accepted proposal");
        Ok((moved, ids))
    }

    fn accept(&mut self, ids: [Option<u64>; 2]) {
        for (seat, id) in self.seats.iter_mut().zip(ids) {
            if let Some(id) = id {
                seat.last = id;
            }
        }
    }

    // Live play uses the in-memory store. The disk conformance test retains every root.
    fn commit(&mut self, packets: [Option<(u8, Datagram)>; 2]) -> Result<(Commit, Movement)> {
        let parent = self.store.head()?;
        let [stock, _] = balance(&self.store, parent)?;
        let (moved, ids) = self.decide(parent, stock, packets)?;
        let (batch, update) = stage(&self.store, parent, moved)?;
        let head = self.store.publish(batch)?;
        self.accept(ids);
        Ok((head, update))
    }
}

fn propose(wire: &mut Wire, cache: &WorldStore, action: u64, grams: i64) -> Result<(u8, Datagram)> {
    Ok((
        wire.seat,
        exchange(&mut wire.up, &slices(cache.head()?, action, grams)?)?,
    ))
}

fn live(
    wire: &mut Wire,
    cache: &WorldStore,
    head: Commit,
    update: &Movement,
    server: &WorldStore,
) -> Result<()> {
    let header = exchange(&mut wire.down, &publication(head, 2).encode())?;
    let target = read_head(&header, 2)?;
    let debit = exchange(&mut wire.down, &update[0])?;
    let credit = exchange(&mut wire.down, &update[1])?;
    let parent = cache.head()?;
    if target.version <= parent.version {
        return Ok(());
    }
    if target.parent != parent.root || target.version != parent.version + 1 {
        fetch(server, cache, 4)?;
        return Ok(());
    }
    // Recreate both canonical records from the credit and the exact base.
    // Reject any other debit, coordinate, time, schema or source of material.
    let record = Record::parse(credit.bytes()).map_err(|e| anyhow::anyhow!("soil: {e:?}"))?;
    let brick = record.bricks().next().context("empty credit")?;
    let grams = i64::from_le_bytes(SCHEMA[0].check(brick)?.values.try_into()?);
    let (batch, expected) = stage(cache, parent, grams)?;
    ensure!(
        debit.bytes() == expected[0] && credit.bytes() == expected[1],
        "different live transfer"
    );
    ensure!(batch.result() == target, "wrong live root");
    cache.publish(batch)?;
    Ok(())
}

/// The same rights and transfer law in play. Only startup and shutdown
/// touch the store directly. Three transfers overlap the first publication.
fn during_save(path: &Path) -> Result<()> {
    let mut site = Site::from_store(WorldStore::memory(WORLD, 71, GENERATOR, &SCHEMA)?)?;
    let (disk, probe) = instrumented(path, std::time::Duration::from_millis(50))?;
    let start = prepare(&disk)?;
    ensure!(site.store.head()? == start, "different initial worlds");
    let mut saves = crate::save::Saves::new(std::sync::Arc::new(disk))?;
    probe.arm();
    let mut head = start;
    let mut a = connection()?;
    let mut b = crate::join::seat(1)?;
    for action in 1..=4 {
        let now = 950 + action as u32 * 50;
        let packets = [
            Some((a.seat, exchange(&mut a.up, &slices(head, action, 3000)?)?)),
            Some((b.seat, exchange(&mut b.up, &slices(head, action, 2000)?)?)),
        ];
        (head, _) = site.commit(packets)?;
        for cube in [PIT, PILE] {
            saves.change(now, address(cube), FINE, band(&site.store, head, cube)?);
        }
        saves.tick(now);
    }
    let durable = saves.drain()?;
    let syncs = probe.finish();
    ensure!(
        syncs > 0 && durable.root == head.root,
        "different live and durable worlds"
    );
    let disk = open(path)?;
    ensure!(
        durable.version == start.version + 2
            && disk.head()? == durable
            && balance(&disk, durable)? == [0, 2 * MASS],
        "incomplete dig after drain"
    );
    println!("Background dig: four live transfers, two durable saves, 0 + 40000 g on restart");
    Ok(())
}

pub fn proof() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    during_save(&root.join("background"))?;
    let mut server = Site::new(&root.join("host"))?;
    let a = open(&root.join("a"))?;
    let mut first = connection()?;
    fetch(&server.store, &a, 1)?;
    let original = server.store.head()?;
    {
        let b = open(&root.join("b"))?;
        let coarse = refine(&server.store, &b, 2)?;
        ensure!(
            coarse.bands == 8 && b.read(original.root, address(PIT), COARSE)?.is_some(),
            "bad coarse coverage"
        );
        ensure!(
            b.read(original.root, address(PIT), FINE).is_err(),
            "fine band arrived early"
        );
        drop(b);
        let b = open(&root.join("b"))?;
        let fine = refine(&server.store, &b, 1)?;
        ensure!(
            fine.bands == 8 && fine.rounds == 1,
            "refinement resent coarse samples"
        );
        ensure!(balance(&b, original)? == [MASS; 2], "wrong refined balance");
        println!(
            "Refine: {} coarse bands, then {} fine bands ({} B down in one round trip)",
            coarse.bands, fine.bands, fine.down
        );
    }
    for (id, grams) in [(1, 3000), (2, 2000)] {
        let edits = propose(&mut first, &a, id, grams)?;
        let (head, update) = server.commit([Some(edits), None])?;
        live(&mut first, &a, head, &update, &server.store)?;
    }
    let b = open(&root.join("b"))?;
    ensure!(b.head()? == original, "lost offline cache");
    let warm = fetch(&server.store, &b, 1)?;
    let cold = fetch(&server.store, &open(&root.join("cold"))?, 1)?;
    ensure!(
        warm.bands == 2 && warm.down < cold.down && balance(&b, b.head()?)? == [15_000, 25_000],
        "unexpected transfers {warm:?} {cold:?}"
    );
    println!(
        "Rejoin: {} B up + {} B down for {} bands vs {} B up + {} B down cold ({} bands)",
        warm.up, warm.down, warm.bands, cold.up, cold.down, cold.bands
    );
    let mut second = crate::join::seat(1)?;
    let one = propose(&mut first, &a, 3, 3000)?;
    let two = propose(&mut second, &b, 1, 2000)?;
    let (head, update) = server.commit([Some(one), Some(two)])?;
    for (wire, cache) in [(&mut first, a), (&mut second, b)] {
        live(wire, &cache, head, &update, &server.store)?;
        ensure!(
            balance(&cache, head)? == [10_000, 30_000],
            "different committed soil"
        );
    }
    ensure!(
        balance(&server.store, original)? == [MASS; 2],
        "old snapshot changed"
    );
    drop(server);
    let saved = open(&root.join("host"))?;
    let mut sent = update;
    sent.sort_unstable();
    ensure!(logged(&saved, head)? == sent, "changed live dig on disk");
    let [pit, pile] = balance(&saved, saved.head()?)?;
    ensure!([pit, pile] == [10_000, 30_000], "soil mismatch");
    println!(
        "Concurrent dig: 3000 + 2000 g, pit {pit} g, pile {pile} g, total {} g after reopening version {}",
        pit + pile,
        head.version
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_an_unbalanced_border_even_if_the_host_forgets() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let server = Site::new(&dir.path().join("host"))?;
        let before = server.store.head()?;
        let mut bytes = band(&server.store, before, PIT)?;
        bytes.as_chunks_mut::<8>().0[cell(PIT)] = (-1000_i64).to_le_bytes();
        let debit = Edit {
            address: address(PIT),
            band: FINE,
            values: Some(&bytes),
        };
        assert!(server.store.commit(before, &[debit], &[]).is_err());
        assert_eq!(server.store.head()?, before);
        assert_eq!(balance(&server.store, before)?, [MASS; 2]);
        Ok(())
    }

    #[test]
    fn reject_stale_overdrawn_and_unauthorised_edits_atomically() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut host = Site::new(&dir.path().join("host"))?;
        let mut wire = connection()?;
        let start = host.store.head()?;
        for (right, at, grams) in [(false, PIT, 1000), (true, 0, 1000), (true, PIT, 5001)] {
            host.seats[0].can_dig = right;
            host.seats[0].at = at;
            let proposal = propose(&mut wire, &host.store, 1, grams)?;
            assert!(host.commit([Some(proposal), None]).is_err());
        }
        assert!(stage(&host.store, start, MASS + 1).is_err());
        assert_eq!(host.store.head()?, start);
        let old = propose(&mut wire, &host.store, 2, 1000)?;
        let first = propose(&mut wire, &host.store, 1, 1000)?;
        let (after, _) = host.commit([Some(first), None])?;
        assert!(host.commit([Some(old), None]).is_err());
        let retry = propose(&mut wire, &host.store, 1, 1000)?;
        assert!(host.commit([Some(retry), None]).is_err());
        assert_eq!(host.store.head()?, after);
        Ok(())
    }

    #[test]
    fn one_bad_seat_cannot_stop_a_dig_and_a_missed_commit_recovers() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut host = Site::new(&dir.path().join("host"))?;
        let cache = open(&dir.path().join("client"))?;
        let mut wire = connection()?;
        fetch(&host.store, &cache, 1)?;
        let bad = propose(&mut wire, &cache, 1, 5001)?;
        let mut second = crate::join::seat(1)?;
        let good = propose(&mut second, &cache, 1, 3000)?;
        let (mut head, update) = host.commit([Some(bad), Some(good)])?;
        assert_eq!([host.seats[0].last, host.seats[1].last], [0, 1]);
        let old = cache.head()?;
        head.root[0] ^= 1;
        assert!(live(&mut wire, &cache, head, &update, &host.store).is_err());
        assert_eq!(cache.head()?, old);
        let good = propose(&mut second, &host.store, 2, 2000)?;
        let (head, update) = host.commit([None, Some(good)])?;
        live(&mut wire, &cache, head, &update, &host.store)?;
        assert_eq!(cache.head()?, head);
        assert_eq!(balance(&cache, head)?, [15_000, 25_000]);
        Ok(())
    }

    #[test]
    fn rejoin_and_dig_together() -> Result<()> {
        proof()
    }
}
