//! Two lanes on a flat test bed. Each live publication contains the changed
//! rectangles. The persisted band contains the latest heights in millimetres.
use anyhow::{Context, Result, ensure};
use oxel_chunks::{
    Address, Band, Brick, BrickId, Commit, DIFF, Diff, Edit, Header, Merge, Prepared, Quantity,
    Record, Slice, Time, WorldStore,
};
use oxel_ground::{CELL, Column, Domain, Geology, Location, Material, TestBed};
use std::path::Path;

const SIDE: usize = 16;
const CELLS: usize = SIDE * SIDE;
pub const COUNT: usize = 24;
const WORLD: u64 = 1;
const GENERATOR: u32 = 1;
const HEIGHT: Quantity = Quantity {
    id: 1,
    merge: Merge::Replace,
};
const BAND: Band = Band {
    quantity: HEIGHT.id,
    step: 1,
};

pub fn open(path: &Path) -> Result<WorldStore> {
    Ok(WorldStore::open(path, WORLD, 71, GENERATOR, &[HEIGHT])?)
}

pub fn bed() -> TestBed {
    TestBed {
        material: Material::Mud,
        depth: 0.8,
        moisture: 0.9,
        ..TestBed::default()
    }
}

fn address(slot: usize) -> Address {
    Address::flat(5, [(slot % 2) as i128 - 1, (slot / 2) as i128 - 1, 0])
}

fn slot_of([x, z]: [i128; 2]) -> Option<(usize, usize)> {
    let side = SIDE as i128;
    let (i, j) = (x.div_euclid(side), z.div_euclid(side));
    if !(-1..=0).contains(&i) || !(-1..COUNT as i128 / 2 - 1).contains(&j) {
        return None;
    }
    Some((
        ((j + 1) * 2 + i + 1) as usize,
        (z.rem_euclid(side) * side + x.rem_euclid(side)) as usize,
    ))
}

fn centre(slot: usize, cell: usize) -> Location {
    let [i, j, _] = address(slot).ijh();
    Location::at_cell(
        i * SIDE as i128 + (cell % SIDE) as i128,
        j * SIDE as i128 + (cell / SIDE) as i128,
    )
    .translated([CELL * 0.5, 0., CELL * 0.5])
}

#[derive(Clone, PartialEq, Eq)]
pub struct Strip([[i16; CELLS]; COUNT]);

impl Default for Strip {
    fn default() -> Self {
        Self([[0; CELLS]; COUNT])
    }
}

fn indices(s: Slice) -> impl Iterator<Item = usize> {
    (s.start[1]..s.end[1])
        .flat_map(move |z| (s.start[0]..s.end[0]).map(move |x| z as usize * SIDE + x as usize))
}

impl Strip {
    pub fn sample(world: &Domain) -> Result<Self> {
        Self::sample_with(0, |p| world.sample(p).height)
    }

    /// Capacity runs need the physical floor only. A picture also asks for
    /// normals, weather, imprints and relief at each one of these centres.
    pub fn sample_at(world: &Domain, offset: i128) -> Result<Self> {
        Self::sample_with(offset, |p| world.physics_cell(p.cell).env.water.bed)
    }

    fn sample_with(offset: i128, height: impl Fn(Location) -> f64) -> Result<Self> {
        let mut next = Self::default();
        for (slot, cube) in next.0.iter_mut().enumerate() {
            for (cell, h) in cube.iter_mut().enumerate() {
                let mut point = centre(slot, cell);
                point.cell[0] += offset * SIDE as i128;
                let mm = (height(point) * 1000.).round();
                ensure!(
                    (-32768.0..=32767.0).contains(&mm),
                    "height outside strip format"
                );
                *h = mm as i16;
            }
        }
        Ok(next)
    }

    /// Seed the volatile tree once, before ticks start. Every later frame,
    /// even one without a height change, advances its own sequence.
    pub fn live(&self) -> Result<WorldStore> {
        let live = WorldStore::memory(WORLD, 71, GENERATOR, &[HEIGHT])?;
        let initial = Strip::default();
        if *self != initial {
            let frames = self.changes(&initial, 0, 1, 0)?;
            let batch = self.prepare(
                &initial,
                &live,
                live.head()?,
                frames.iter().map(|(_, v)| v.as_slice()),
            )?;
            live.publish(batch)?;
        }
        Ok(live)
    }

    pub fn queue(&self, old: &Self, now: u32, saves: &mut crate::save::Saves) {
        for slot in self.changed(old) {
            let values = if self.0[slot] == [0; CELLS] {
                Vec::new()
            } else {
                self.0[slot].iter().flat_map(|h| h.to_le_bytes()).collect()
            };
            saves.change(now, address(slot), BAND, values);
        }
    }

    pub fn save(disk: &WorldStore, base: Commit, edits: &[Edit<'_>], now: u32) -> Result<Prepared> {
        let old = Self::load(disk, base)?;
        let mut next = old.clone();
        for edit in edits {
            let slot = (0..COUNT)
                .find(|&s| address(s) == edit.address)
                .context("unknown height cube")?;
            ensure!(edit.band == BAND, "unknown height band");
            let data = edit.values.unwrap_or(&[0; CELLS * 2]);
            ensure!(data.len() == CELLS * 2, "wrong height size");
            next.0[slot] = data
                .as_chunks::<2>()
                .0
                .try_into()
                .map(|a: &[[u8; 2]; CELLS]| a.map(i16::from_le_bytes))?;
        }
        let frames = next.changes(&old, base.version, base.version + 1, now)?;
        next.prepare(&old, disk, base, frames.iter().map(|(_, b)| b.as_slice()))
    }

    fn changed<'a>(&'a self, old: &'a Self) -> impl Iterator<Item = usize> + 'a {
        (0..COUNT).filter(|&s| self.0[s] != old.0[s])
    }

    pub fn prepare<'a>(
        &self,
        old: &Self,
        disk: &WorldStore,
        base: Commit,
        records: impl Iterator<Item = &'a [u8]>,
    ) -> Result<Prepared> {
        let bands: Vec<_> = self
            .changed(old)
            .map(|s| {
                let bytes: Vec<_> = self.0[s].iter().flat_map(|h| h.to_le_bytes()).collect();
                (s, bytes)
            })
            .collect();
        if bands.is_empty() {
            ensure!(records.count() == 0, "unexpected slices");
            return Ok(disk.prepare(base, &[], &[])?);
        }
        let edits: Vec<_> = bands
            .iter()
            .map(|(s, bytes)| Edit {
                address: address(*s),
                band: BAND,
                values: (self.0[*s] != [0; CELLS]).then_some(bytes.as_slice()),
            })
            .collect();
        let records: Vec<_> = records.collect();
        Ok(disk.prepare_live(base, &edits, &[], &records)?)
    }

    pub fn changes(
        &self,
        old: &Self,
        before: u64,
        after: u64,
        now: u32,
    ) -> Result<Vec<(usize, Vec<u8>)>> {
        self.changes_at(old, before, after, u64::from(now) * 1000, 0)
    }

    pub fn changes_at(
        &self,
        old: &Self,
        before: u64,
        after: u64,
        time_us: u64,
        offset: i128,
    ) -> Result<Vec<(usize, Vec<u8>)>> {
        let mut records = Vec::new();
        for s in self.changed(old) {
            let mut slice = Slice {
                start: [16, 16, 0],
                end: [0, 0, 1],
                step: [1; 3],
            };
            for n in 0..CELLS {
                if self.0[s][n] != old.0[s][n] {
                    for (i, x) in [n % SIDE, n / SIDE].into_iter().enumerate() {
                        slice.start[i] = slice.start[i].min(x as u32);
                        slice.end[i] = slice.end[i].max(x as u32 + 1);
                    }
                }
            }
            let values: Vec<_> = indices(slice)
                .flat_map(|n| self.0[s][n].to_le_bytes())
                .collect();
            let mut payload = Vec::new();
            Diff {
                before,
                merge: HEIGHT.merge,
                slice,
                values: &values,
            }
            .encode(&mut payload)?;
            let header = Header {
                world: WORLD,
                generator: GENERATOR,
                address: {
                    let [x, z, h] = address(s).ijh();
                    Address::flat(5, [x + offset, z, h])
                },
                version: after,
                at: Time(0).after(time_us as f64 / 1e6),
            };
            let brick = Brick {
                id: BrickId {
                    quantity: HEIGHT.id,
                    index: 0,
                },
                codec: DIFF,
                bytes: &payload,
            };
            let mut bytes = Vec::new();
            Record::encode(header, &[brick], &mut bytes)
                .map_err(|e| anyhow::anyhow!("height: {e:?}"))?;
            records.push((s, bytes));
        }
        Ok(records)
    }

    /// Stage all slices on a private copy. A gap or malformed rectangle
    /// leaves the old view intact.
    pub fn apply<'a>(
        &self,
        before: u64,
        after: u64,
        records: impl Iterator<Item = &'a [u8]>,
    ) -> Result<Self> {
        self.apply_at(before, after, records, 0)
    }

    pub fn apply_at<'a>(
        &self,
        before: u64,
        after: u64,
        records: impl Iterator<Item = &'a [u8]>,
        offset: i128,
    ) -> Result<Self> {
        let mut next = self.clone();
        let mut seen = [false; COUNT];
        for bytes in records {
            let record = Record::parse(bytes).map_err(|e| anyhow::anyhow!("height: {e:?}"))?;
            let h = record.header();
            ensure!(
                h.world == WORLD
                    && h.generator == GENERATOR
                    && h.version == after
                    && after > before
                    && record.minor() == 0,
                "wrong world or version"
            );
            let slot = (0..COUNT)
                .find(|&s| {
                    let [x, z, h0] = address(s).ijh();
                    Address::flat(5, [x + offset, z, h0]) == h.address
                })
                .context("outside strip")?;
            ensure!(!seen[slot], "duplicate cube");
            seen[slot] = true;
            let mut bricks = record.bricks();
            let brick = bricks.next().context("missing height")?;
            ensure!(
                brick.id.index == 0 && bricks.next().is_none(),
                "bad brick count"
            );
            let d = HEIGHT.check(brick)?;
            let s = d.slice;
            ensure!(
                d.before == before
                    && s.step == [1; 3]
                    && s.end[0] <= 16
                    && s.end[1] <= 16
                    && s.end[2] == 1
                    && d.values.len() == 2 * indices(s).count(),
                "wrong base or bounds"
            );
            for (n, pair) in indices(s).zip(d.values.as_chunks::<2>().0) {
                next.0[slot][n] = i16::from_le_bytes(*pair);
            }
        }
        Ok(next)
    }

    pub fn load(disk: &WorldStore, at: Commit) -> Result<Self> {
        let mut strip = Self::default();
        for (slot, cube) in strip.0.iter_mut().enumerate() {
            if let Some(bytes) = disk.read(at.root, address(slot), BAND)? {
                ensure!(bytes.len() == 2 * CELLS, "bad height band");
                for (h, pair) in cube.iter_mut().zip(bytes.as_chunks::<2>().0) {
                    *h = i16::from_le_bytes(*pair);
                }
            }
        }
        Ok(strip)
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.0
            .iter()
            .flatten()
            .flat_map(|h| h.to_le_bytes())
            .collect()
    }

    pub fn ruts(&self) -> [i16; 2] {
        let mut depths = [0; 2];
        for (slot, cube) in self.0.iter().enumerate().skip(4) {
            for &h in cube {
                depths[slot % 2] = depths[slot % 2].max(h.saturating_neg());
            }
        }
        depths
    }
}

impl Geology for Strip {
    fn temperature(&self) -> f64 {
        bed().temperature()
    }

    fn column(&self, cell: [i128; 2]) -> Column {
        let mut column = bed().column(cell);
        if let Some((slot, n)) = slot_of(cell) {
            column.height += f64::from(self.0[slot][n]) / 1000.;
        }
        column
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wait_for_both_neighbours_and_recover_a_skipped_commit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session = crate::Session::new(dir.path(), 30)?;
        let first = session.host.frame;
        let mut next = Strip::default();
        next.0[4][0] = -20;
        next.0[5][0] = 20;
        let changes = next.changes(&session.host.strip, first.version, first.version + 1, 0)?;
        let live = &session.host.live;
        let head = live.publish(next.prepare(
            &session.host.strip,
            live,
            first,
            changes.iter().map(|(_, b)| b.as_slice()),
        )?)?;
        session.host.frame = head;
        session.host.strip = next.clone();
        session.wires[0]
            .places
            .ordered(0, &crate::join::publication(head, 2).encode())?;
        session.wires[0].places.ordered(0, &changes[0].1)?;
        session.receive_updates(15)?;
        assert_eq!(session.viewers[0].frame, first);
        assert!(session.viewers[0].strip == Strip::default());
        session.wires[0].places.ordered(20, &changes[1].1)?;
        session.receive_updates(35)?;
        assert_eq!(session.viewers[0].frame, head);
        assert!(session.viewers[0].strip == next);

        // The second player never received that transaction.
        let mut final_strip = next.clone();
        final_strip.0[4][1] = -30;
        let changes = final_strip.changes(&next, head.version, head.version + 1, 50)?;
        let live = &session.host.live;
        let last = live.publish(final_strip.prepare(
            &next,
            live,
            head,
            changes.iter().map(|(_, b)| b.as_slice()),
        )?)?;
        session.host.frame = last;
        session.host.strip = final_strip.clone();
        session.wires[1]
            .places
            .ordered(50, &crate::join::publication(last, 1).encode())?;
        session.wires[1].places.ordered(50, &changes[0].1)?;
        session.receive_updates(65)?;
        assert_eq!(session.viewers[1].frame, last);
        assert!(session.viewers[1].strip == final_strip);
        Ok(())
    }

    #[test]
    fn capacity_floor_keeps_both_sides_of_a_tile_edge() -> Result<()> {
        let mut floor = Strip::default();
        floor.0[0][255] = -41;
        floor.0[1][240] = 39;
        floor.0[2][15] = -28;
        floor.0[3][0] = 21;
        let world = Domain::new_empty(floor.clone());
        assert!(Strip::sample_at(&world, 0)? == floor);
        let changes = floor.changes_at(&Strip::default(), 0, 1, 83_333, 0)?;
        assert_eq!(changes.len(), 4);
        for (_, record) in changes {
            assert_eq!(
                Record::parse(&record).unwrap().header().at,
                Time(0).after(0.083333)
            );
        }
        assert!(Strip::sample_at(&world, 512)? == Strip::default());
        Ok(())
    }

    #[test]
    fn negative_cells_and_rectangles_round_trip() -> Result<()> {
        for s in 0..COUNT {
            for n in 0..CELLS {
                assert_eq!(slot_of(centre(s, n).cell), Some((s, n)));
            }
        }
        let old = Strip::default();
        let mut next = old.clone();
        next.0[4][33] = -63;
        next.0[5][17] = -65;
        let changes = next.changes(&old, 8, 9, 100)?;
        let packets = || changes.iter().map(|(_, b)| b.as_slice());
        assert!(old.apply(8, 9, packets())? == next);
        assert!(old.apply(7, 9, packets()).is_err());
        let mut damaged = changes[1].1.clone();
        damaged[30] ^= 1;
        assert!(
            old.apply(8, 9, [changes[0].1.as_slice(), &damaged].into_iter())
                .is_err()
        );
        assert_eq!(old.ruts(), [0; 2]);
        Ok(())
    }
}
