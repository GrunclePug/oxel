//! The proof watches two lanes of a flat mud track. Only surface heights are
//! persisted. The region file is temporary until the chunks writer is ready.
use anyhow::{Context, Result, ensure};
use oxel_chunks::{Address, Brick, BrickId, Header, Record, Time};
use oxel_ground::{CELL, Column, Domain, Geology, Location, Material, TestBed};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

const SIDE: usize = 16;
const CELLS: usize = SIDE * SIDE;
pub const COUNT: usize = 24;
const WORLD: u64 = 1;
const GENERATOR: u32 = 1;
// The quantity and codec are local to this fixture's generator.
const HEIGHT: BrickId = BrickId {
    quantity: 1,
    index: 0,
};
const MM: u16 = 1;

pub fn bed() -> TestBed {
    TestBed {
        material: Material::Mud,
        depth: 0.8,
        moisture: 0.9,
        ..TestBed::default()
    }
}

fn address(slot: usize) -> Address {
    Address::flat(0, [(slot % 2) as i128 - 1, (slot / 2) as i128 - 1, 0])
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

#[derive(Clone)]
pub struct Cube {
    pub version: u64,
    pub bytes: Vec<u8>,
    heights: [i16; CELLS],
}

impl Cube {
    fn encode(&mut self, header: Header) -> Result<()> {
        let mut bytes = [0; 2 * CELLS];
        for (dst, h) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(self.heights) {
            dst.copy_from_slice(&h.to_le_bytes());
        }
        let brick = Brick {
            id: HEIGHT,
            codec: MM,
            bytes: &bytes,
        };
        let bricks = if self.heights == [0; CELLS] {
            &[][..]
        } else {
            std::slice::from_ref(&brick)
        };
        Record::encode(header, bricks, &mut self.bytes)
            .map_err(|e| anyhow::anyhow!("encode: {e:?}"))?;
        self.version = header.version;
        Ok(())
    }
}

#[derive(Clone)]
pub struct Strip {
    pub cubes: [Cube; COUNT],
    latest: u64,
}

impl Default for Strip {
    fn default() -> Self {
        Self {
            cubes: std::array::from_fn(|_| Cube {
                version: 0,
                bytes: Vec::with_capacity(612),
                heights: [0; CELLS],
            }),
            latest: 0,
        }
    }
}

impl Strip {
    pub fn sample(&mut self, world: &Domain, now_ms: u32) -> Result<()> {
        let at = Time(0).after(f64::from(now_ms) * 0.001);
        // The two columns are interleaved in memory. Issue versions in
        // Address order (all rows on the left before those on the right).
        for slot in (0..COUNT).step_by(2).chain((1..COUNT).step_by(2)) {
            let cube = &mut self.cubes[slot];
            let mut heights = [0; CELLS];
            for (cell, h) in heights.iter_mut().enumerate() {
                let mm = (world.sample(centre(slot, cell)).height * 1000.).round();
                ensure!(
                    (-32768.0..=32767.0).contains(&mm),
                    "height outside strip format"
                );
                *h = mm as i16;
            }
            if cube.heights != heights {
                cube.heights = heights;
                self.latest = self
                    .latest
                    .checked_add(1)
                    .context("world versions exhausted")?;
                cube.encode(Header {
                    world: WORLD,
                    generator: GENERATOR,
                    address: address(slot),
                    version: self.latest,
                    at,
                })?;
            }
        }
        Ok(())
    }

    /// A complete replacement may leap over versions lost in transit.
    pub fn install(&mut self, bytes: &[u8]) -> Result<usize> {
        let record = Record::parse(bytes).map_err(|e| anyhow::anyhow!("record: {e:?}"))?;
        let h = record.header();
        ensure!(
            h.world == WORLD && h.generator == GENERATOR && record.minor() == 0,
            "foreign record"
        );
        let slot = (0..COUNT)
            .find(|&s| address(s) == h.address)
            .context("outside strip")?;
        let cube = &mut self.cubes[slot];
        if h.version <= cube.version {
            return Ok(slot);
        }
        let mut heights = [0; CELLS];
        let mut bricks = record.bricks();
        if let Some(b) = bricks.next() {
            ensure!(
                b.id == HEIGHT
                    && b.codec == MM
                    && b.bytes.len() == CELLS * 2
                    && bricks.next().is_none(),
                "invalid height brick"
            );
            for (height, pair) in heights.iter_mut().zip(b.bytes.as_chunks::<2>().0.iter()) {
                *height = i16::from_le_bytes([pair[0], pair[1]]);
            }
        }
        cube.heights = heights;
        cube.bytes.clear();
        cube.bytes.extend_from_slice(bytes);
        cube.version = h.version;
        self.latest = self.latest.max(h.version);
        Ok(slot)
    }

    pub fn records(&self) -> impl Iterator<Item = &Cube> {
        self.cubes.iter().filter(|c| c.version > 0)
    }

    /// Require evidence away from the spawn, on both sides of the track.
    pub fn ruts(&self) -> [i16; 2] {
        let mut depths = [0; 2];
        for (slot, cube) in self.cubes.iter().enumerate().skip(4) {
            for &h in &cube.heights {
                depths[slot % 2] = depths[slot % 2].max(h.saturating_neg());
            }
        }
        depths
    }

    pub fn restored_ground(&self) -> Result<Domain> {
        let world = Domain::new_empty(self.clone());
        let mut observed = Self::default();
        observed.sample(&world, 0)?;
        ensure!(
            observed.ruts().iter().all(|&h| h >= 10),
            "loaded ground has no wheel tracks"
        );
        let worst = self
            .cubes
            .iter()
            .zip(&observed.cubes)
            .flat_map(|(a, b)| a.heights.iter().zip(b.heights))
            .map(|(&a, b)| a.abs_diff(b))
            .max()
            .unwrap_or_default();
        ensure!(worst == 0, "ground query changed by {worst} mm on reload");
        Ok(world)
    }

    pub fn write(&self, mut out: impl Write) -> Result<()> {
        out.write_all(&[self.records().count() as u8])?;
        for c in self.records() {
            out.write_all(&(c.bytes.len() as u16).to_le_bytes())?;
            out.write_all(&c.bytes)?;
        }
        Ok(())
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut file = File::create_new(path)?;
        self.write(&mut file)?;
        file.sync_all()?;
        Ok(())
    }

    pub fn read(mut input: impl Read) -> Result<Self> {
        let mut strip = Self::default();
        let mut count = [0];
        input.read_exact(&mut count)?;
        ensure!(usize::from(count[0]) <= COUNT, "region too large");
        let mut buf = [0; oxel_net::loopback::MAX];
        let mut prev = None;
        for _ in 0..count[0] {
            let mut len = [0; 2];
            input.read_exact(&mut len)?;
            let payload = buf
                .get_mut(..usize::from(u16::from_le_bytes(len)))
                .context("oversized record")?;
            input.read_exact(payload)?;
            let slot = strip.install(payload)?;
            ensure!(prev < Some(slot), "duplicate or unordered address");
            prev = Some(slot);
        }
        ensure!(input.read(&mut [0])? == 0, "trailing region data");
        Ok(strip)
    }
}

/// Give the next server physical terrain to query again. Reconstructing pore
/// water and displaced mass needs the ground archive, beyond this height proof.
impl Geology for Strip {
    fn column(&self, cell: [i128; 2]) -> Column {
        let mut column = bed().column(cell);
        if let Some((slot, n)) = slot_of(cell) {
            column.height += f64::from(self.cubes[slot].heights[n]) / 1000.;
        }
        column
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(slot: usize, version: u64, mm: i16) -> Vec<u8> {
        let mut strip = Strip::default();
        let cube = &mut strip.cubes[slot];
        cube.heights[0] = mm;
        cube.encode(Header {
            world: WORLD,
            generator: GENERATOR,
            address: address(slot),
            version,
            at: Time(0),
        })
        .unwrap();
        std::mem::take(&mut cube.bytes)
    }

    #[test]
    fn strip_addresses_round_trip_across_negative_boundaries() {
        for s in 0..COUNT {
            for n in 0..CELLS {
                assert_eq!(slot_of(centre(s, n).cell), Some((s, n)));
            }
        }
        assert!(slot_of([i128::MAX, 0]).is_none());
    }

    #[test]
    fn a_newer_cube_does_not_hide_a_delayed_neighbour_or_revive_a_reset() -> Result<()> {
        let mut s = Strip::default();
        s.install(&patch(5, 812, -70))?;
        s.install(&patch(4, 799, -50))?;
        assert_eq!(s.ruts(), [50, 70]);
        s.install(&patch(5, 813, 0))?;
        s.install(&patch(5, 812, -70))?;
        assert_eq!(s.ruts(), [50, 0]);
        let mut data = Vec::new();
        s.write(&mut data)?;
        let restored = Strip::read(data.as_slice())?;
        assert_eq!(restored.latest, 813);
        assert_eq!(restored.ruts(), [50, 0]);
        assert_eq!(restored.cubes[5].bytes.len(), 88);
        Ok(())
    }

    #[test]
    fn refuse_damaged_or_partial_regions() -> Result<()> {
        let mut s = Strip::default();
        s.install(&patch(4, 1, -60))?;
        let mut data = Vec::new();
        s.write(&mut data)?;
        assert_eq!(data.len(), 615);
        for n in 0..data.len() {
            assert!(Strip::read(&data[..n]).is_err());
        }
        data[120] ^= 1;
        assert!(Strip::read(data.as_slice()).is_err());
        assert!(Strip::read(&[1, 255, 255][..]).is_err());
        Ok(())
    }
}
