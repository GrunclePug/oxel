//! A private copy of the actual sheets under the tyres, including the fine
//! leaves. The predictor presses the local soil. Displaced grains stay in
//! escrow until the next authoritative cut replaces the whole prediction.
use crate::rig::Car;
use anyhow::{Result, ensure};
use oxel_ground::{
    CELL, Contact, Domain, Ground, GroundCell, Location, Road, SheetBands,
    systems::ground::{Strength, Surface},
};
use oxel_soil::Load;
use std::{cell::Cell, sync::Arc};

// Revision 2 covered two incompatible Inventory layouts. The current one
// omits the five amounts formerly held on tyres.
pub(crate) const SOIL_VERSION: u16 = 3;

// A leaf is half the width of a regular tile on the open mud bed.
const BLOCK: f64 = CELL * 8.;
type Key = [i32; 2];

fn key(x: f64, z: f64) -> Key {
    [x, z].map(|v| (v / BLOCK).floor() as i32)
}

#[derive(Clone, PartialEq)]
struct Sheet {
    first: [f64; 2],
    pitch: f64,
    n: usize,
    cells: Arc<[GroundCell]>,
}

#[derive(Clone, PartialEq)]
pub struct Track {
    low: Key,
    columns: usize,
    table: Vec<usize>,
    sheets: Vec<Sheet>,
    offset: [f64; 2],
    displaced: [f64; 4],
}

impl Track {
    pub fn capture(world: &Domain, cars: &[Car]) -> Result<Self> {
        // The script stays on a straight lane. Cover hull, tread shoulders
        // and 200 ms of forward travel even on a missed update.
        let mut low = [i32::MAX; 2];
        let mut high = [i32::MIN; 2];
        for car in cars {
            let p = car.motion().pos;
            let [x, z] = key(p.x, p.z);
            low = [low[0].min(x - 3), low[1].min(z - 4)];
            high = [high[0].max(x + 3), high[1].max(z + 6)];
        }
        let columns = (high[0] - low[0] + 1) as usize;
        let rows = (high[1] - low[1] + 1) as usize;
        ensure!(
            columns * rows <= 512,
            "pickups have left the prediction island"
        );
        let mut table = Vec::with_capacity(columns * rows);
        let mut sheets = Vec::<Sheet>::new();
        for z in low[1]..=high[1] {
            for x in low[0]..=high[0] {
                let point = Location::new(
                    (f64::from(x) + 0.5) * BLOCK,
                    0.,
                    (f64::from(z) + 0.5) * BLOCK,
                );
                let Some((centre, pitch, cells)) = world.contact_patch(point) else {
                    // The leading edge can run outside the resident sheets.
                    // Ask the same world for its dormant or generated rows.
                    let lo = [i128::from(x) * 8, i128::from(z) * 8];
                    table.push(sheets.len());
                    sheets.push(Sheet {
                        first: [x, z].map(|v| f64::from(v) * BLOCK + 0.5 * CELL),
                        pitch: CELL,
                        n: 8,
                        cells: (0..64)
                            .map(|i| world.physics_cell([lo[0] + i % 8, lo[1] + i / 8]))
                            .collect(),
                    });
                    continue;
                };
                let [a, _, b] = centre.relative_to(Location::ZERO);
                let first = [a, b];
                let id = sheets
                    .iter()
                    .position(|s| s.first == first && s.pitch == pitch)
                    .unwrap_or_else(|| {
                        sheets.push(Sheet {
                            first,
                            pitch,
                            n: cells.len().isqrt(),
                            cells: cells.into(),
                        });
                        sheets.len() - 1
                    });
                table.push(id);
            }
        }
        Ok(Self {
            low,
            columns,
            table,
            sheets,
            offset: [0.; 2],
            displaced: [0.; 4],
        })
    }

    pub fn road<const CACHE: bool>(&mut self, origin: Location) -> ContactRoad<'_, CACHE> {
        let [x, _, z] = origin.relative_to(Location::ZERO);
        self.offset = [x, z];
        ContactRoad {
            track: self,
            samples: [const { Cell::new(None) }; ENTRIES],
        }
    }

    // The generator supplies the untouched sheets. The displaced stock is
    // part of the soil balance even where the road has gone flat again.
    pub fn encode(&self, generated: &Self) -> Result<Vec<u8>> {
        ensure!(
            self.table == generated.table
                && self.low == generated.low
                && self.columns == generated.columns
                && self.sheets.len() == generated.sheets.len(),
            "different road layout"
        );
        let mut changed = vec![];
        for (i, (s, g)) in self
            .sheets
            .iter()
            .zip(&generated.sheets)
            .enumerate()
            .filter(|(_, (s, g))| !Arc::ptr_eq(&s.cells, &g.cells))
        {
            ensure!(
                s.first == g.first && s.pitch == g.pitch,
                "different road geometry"
            );
            let bands = SheetBands::between(&g.cells, &s.cells, s.pitch)?;
            if !bands.unchanged() {
                changed.push((i, bands));
            }
        }
        Ok(oxel_ground::systems::state::encode(
            *b"SOIL",
            SOIL_VERSION,
            &(self.displaced, changed),
        )?)
    }

    pub fn decode(bytes: &[u8], generated: &Self) -> Result<Self> {
        type Sheets = Vec<(usize, SheetBands)>;
        let (displaced, changed): ([f64; 4], Sheets) =
            oxel_ground::systems::state::decode(*b"SOIL", SOIL_VERSION, bytes)?;
        let mut track = generated.clone();
        track.displaced = displaced;
        let mut last = None;
        for (i, cells) in changed {
            ensure!(
                last.is_none_or(|j| j < i) && i < track.sheets.len(),
                "unknown or repeated sheet"
            );
            let s = &mut track.sheets[i];
            s.cells = cells.apply(&s.cells, s.pitch)?;
            last = Some(i);
        }
        Ok(track)
    }

    pub fn cells(&self) -> usize {
        self.sheets.iter().map(|s| s.cells.len()).sum()
    }

    fn index(&self, x: f64, z: f64) -> (usize, usize) {
        let x = x + self.offset[0];
        let z = z + self.offset[1];
        let [i, j] = key(x, z);
        let column = (i - self.low[0]) as usize;
        let row = (j - self.low[1]) as usize;
        assert!(
            column < self.columns && row < self.table.len() / self.columns,
            "outside predicted sheets"
        );
        let id = self.table[row * self.columns + column];
        let s = &self.sheets[id];
        // Subtracting the sheet origin first can round a contact just
        // below zero onto the first cell of the next sheet. Find the
        // signed world cells first, including at a refinement boundary.
        let cell = |x: f64| (x / s.pitch).floor() as i64;
        let a = (cell(x) - cell(s.first[0])) as usize;
        let b = (cell(z) - cell(s.first[1])) as usize;
        assert!(a < s.n && b < s.n, "bad sheet lookup");
        (id, b * s.n + a)
    }

    fn cell(&self, x: f64, z: f64) -> &GroundCell {
        let (id, i) = self.index(x, z);
        &self.sheets[id].cells[i]
    }

    pub fn changed(&self, other: &Self) -> bool {
        self.sheets != other.sheets
    }

    pub fn inventory(&self) -> [f64; 4] {
        let mut sums = self.displaced;
        for s in &self.sheets {
            for c in s.cells.iter() {
                for (sum, depth) in sums.iter_mut().zip(c.layer.soil) {
                    *sum += depth * s.pitch * s.pitch;
                }
            }
        }
        sums
    }
}

// Wheel scans revisit one cell at the same tyre pressure from many
// directions. Cache only within this vehicle step, keyed by all inputs.
// A collision just evicts one result. Pressing the cell invalidates it.
const ENTRIES: usize = 1024;
#[derive(Clone, Copy)]
struct Loaded {
    cell: (usize, usize),
    pressure: f64,
    width: f64,
    height: f64,
}
pub struct ContactRoad<'a, const CACHE: bool> {
    track: &'a mut Track,
    samples: [Cell<Option<Loaded>>; ENTRIES],
}
fn slot((sheet, i): (usize, usize)) -> usize {
    (sheet * 131 + i) % ENTRIES
}
impl<const CACHE: bool> Ground for ContactRoad<'_, CACHE> {
    fn height(&self, x: f64, z: f64) -> f64 {
        self.track.cell(x, z).env.water.bed
    }
    fn sample(&self, x: f64, z: f64) -> Surface {
        let cell = self.track.cell(x, z);
        let dx = self.height(x - CELL, z) - self.height(x + CELL, z);
        let dz = self.height(x, z - CELL) - self.height(x, z + CELL);
        let normal = glam::DVec3::new(dx, 2. * CELL, dz).normalize().to_array();
        Surface {
            height: cell.env.water.bed,
            normal,
            material: 4,
            moisture: cell.layer.moisture,
            compaction: cell.layer.compaction,
            soil_depth: cell.layer.depth(),
            ..Surface::default()
        }
    }
    fn loaded(&self, x: f64, z: f64, p: f64, w: f64) -> f64 {
        let cell = self.track.index(x, z);
        let entry = &self.samples[slot(cell)];
        if CACHE
            && let Some(s) = entry.get()
            && s.cell == cell
            && s.pressure == p
            && s.width == w
        {
            return s.height;
        }
        let c = &self.track.sheets[cell.0].cells[cell.1];
        let height = c.env.water.bed - c.layer.slurry_yield(p, w);
        if CACHE {
            entry.set(Some(Loaded {
                cell,
                pressure: p,
                width: w,
                height,
            }));
        }
        height
    }
    fn rut(&self, x: f64, z: f64) -> f64 {
        self.track.cell(x, z).layer.rut
    }
    fn strength(&self, x: f64, z: f64, p: f64, w: f64) -> Option<Strength> {
        let c = self.track.cell(x, z);
        let s = c.layer.strength_with_bed(p, w, c.substrate);
        Some(Strength {
            shear_pa: s.shear_pa,
            shear_length: s.shear_length,
            sinkage: s.sinkage,
            rolling: s.rolling,
        })
    }

    fn apply(&mut self, c: Contact) {
        if c.normal_load <= 0. || c.width <= 0. || c.length <= 0. {
            return;
        }
        let [x, _, z] = c.point;
        let (id, index) = self.track.index(x, z);
        if CACHE {
            self.samples[slot((id, index))].set(None);
        }
        let sheet = &mut self.track.sheets[id];
        let area = sheet.pitch * sheet.pitch;
        let cell = &mut Arc::make_mut(&mut sheet.cells)[index];
        let share = (area / (c.width * c.length)).min(1.);
        let load = Load {
            pressure: c.pressure,
            width: c.width,
            length: c.length,
            exposure: c.hub_speed.abs() * c.dt / c.length,
            target_sinkage: c.target_sinkage,
            impulse: [c.impulse[0] * share, c.impulse[2] * share],
            reach: Some(c.sinkage),
            dt: c.dt,
        };
        let rut = cell.layer.press_slipping(load, area, c.slip_speed.abs());
        for (sum, d) in self.track.displaced.iter_mut().zip(rut.displaced) {
            *sum += d;
        }
        cell.sync();
    }
}
impl<const CACHE: bool> Road for ContactRoad<'_, CACHE> {
    fn bed(&self, x: f64, z: f64, width: f64) -> Option<oxel_vehicle::rigid::bed::Bed> {
        use oxel_vehicle::rigid::{PLATE_PRESSURES, bed::Bed};
        let c = self.track.cell(x, z);
        if c.layer.slurry() > 0.5 {
            return None;
        }
        let [a, b] = PLATE_PRESSURES;
        let plates = [
            self.strength(x, z, a, width)?,
            self.strength(x, z, b, width)?,
        ];
        Some(Bed {
            rut: c.layer.rut,
            sand: c.layer.dry_sand(),
            ..Bed::from_plates(PLATE_PRESSURES, plates)?
        })
    }
}

#[test]
fn a_prediction_can_reach_beyond_resident_ground() -> Result<()> {
    let world = Domain::new_empty(crate::strip::bed());
    let car = Car::new(0, -432., 965.);
    let at = Location::new(-432., 0., 965.);
    assert!(world.contact_patch(at).is_none());
    let track = Track::capture(&world, &[car])?;
    assert_eq!(*track.cell(-432., 965.), world.physics_cell(at.cell));
    Ok(())
}

#[test]
fn the_last_cell_below_zero_belongs_to_the_previous_sheet() -> Result<()> {
    let world = Domain::new_empty(crate::strip::bed());
    let track = Track::capture(&world, &[Car::new(0, 0., 0.)])?;
    // Contact from the two-pickup rollback. Subtracting the first cell
    // centre used to map both coordinates to 16 in a 16 by 16 sheet.
    let (x, z) = (-8.958881905183547e-17, -1.7499424742131168e-16);
    let (id, i) = track.index(x, z);
    assert_eq!(i, track.sheets[id].cells.len() - 1);
    let (other, j) = track.index(0., 0.);
    assert_ne!(id, other);
    assert_eq!(j, 0);
    let (east, k) = track.index(0., z);
    assert_ne!(east, id);
    let n = track.sheets[east].n;
    assert_eq!(k, (n - 1) * n);
    Ok(())
}

#[test]
fn reject_the_old_inventory_even_on_an_unchanged_road() -> Result<()> {
    let world = Domain::new_empty(crate::strip::bed());
    let track = Track::capture(&world, &[Car::new(0, 0., 0.)])?;
    // Without changed sheets, the old and new payloads are identical.
    let empty = Vec::<(usize, SheetBands)>::new();
    let old = oxel_ground::systems::state::encode(*b"SOIL", 2, &(track.displaced, empty))?;
    assert!(Track::decode(&old, &track).is_err());
    let current = track.encode(&track)?;
    assert!(Track::decode(&current, &track)? == track);
    Ok(())
}
