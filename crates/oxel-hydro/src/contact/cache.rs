//! A mechanical stroke asks the same few dozen columns for geometry,
//! waterline, shear, momentum and spray. Resolve each lattice address only
//! once, then publish the modified cells together before the next stroke.
use super::*;
use std::cell::Cell;

const SIDE: usize = 16;
const HALF: f64 = (SIDE / 2) as f64;
struct Record {
    x: f64,
    z: f64,
    id: *const Column,
    column: Column,
    area: f64,
}

// Wheels and hulls come by a hundred times a tick. Each thread keeps the room that
// their columns need.
thread_local!(static ROOM: Cell<Vec<Record>> = const { Cell::new(Vec::new()) });

struct Local<'a, T> {
    domain: &'a mut T,
    grid: V,
    first: [f64; 2],
    slots: [u16; SIDE * SIDE],
    records: Vec<Record>,
}

impl<T: WaterDomain> WaterDomain for Local<'_, T> {
    fn water_lattice(&self) -> Option<V> {
        Some(self.grid)
    }
    #[inline(always)]
    fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut Column, f64)> {
        let dx = self.grid[2];
        let (u, v) = ((x - self.first[0]) / dx, (z - self.first[1]) / dx);
        // Nearly every question is about a column that is here.
        let side = 0. ..SIDE as f64;
        if side.contains(&u) && side.contains(&v) {
            let slot = self.slots[v as usize * SIDE + u as usize];
            if slot != 0 {
                let r = &mut self.records[slot as usize - 1];
                return Some((&mut r.column, r.area));
            }
        }
        self.fetch(u, v)
    }
    fn eject(&mut self, drop: Spray) -> bool {
        self.domain.eject(drop)
    }
}
impl<T: WaterDomain> Local<'_, T> {
    /// A column that is not here yet, or that does not belong here.
    #[inline(never)]
    fn fetch(&mut self, u: f64, v: f64) -> Option<(&mut Column, f64)> {
        let dx = self.grid[2];
        let (ix, iz) = (u.floor(), v.floor());
        if !ix.is_finite() || !iz.is_finite() {
            return None;
        }
        // Use the same slot centre on read and writeback. Repeating floor
        // on the original sensor in another chart can turn ties at a cell
        // boundary into two independent copies of one physical column.
        let x = self.first[0] + (ix + 0.5) * dx;
        let z = self.first[1] + (iz + 0.5) * dx;
        if !(0. ..SIDE as f64).contains(&ix) || !(0. ..SIDE as f64).contains(&iz) {
            let (c, area) = self.domain.water_cell(x, z)?;
            let id = std::ptr::from_ref(&*c);
            return match self.records.iter_mut().find(|r| r.id == id) {
                Some(r) => Some((&mut r.column, r.area)),
                None => Some((c, area)),
            };
        }
        let slot = &mut self.slots[iz as usize * SIDE + ix as usize];
        if *slot == 0 {
            let (c, area) = self.domain.water_cell(x, z)?;
            // A coarse recipient can cover multiple fine slots. Update it
            // in place. Clamped charts can alias even at the same spacing.
            if (area - dx * dx).abs() > 1e-12 * dx * dx {
                return Some((c, area));
            }
            let id = std::ptr::from_ref(&*c);
            if let Some(i) = self.records.iter().position(|r| r.id == id) {
                *slot = (i + 1) as u16;
            } else {
                self.records.push(Record {
                    x,
                    z,
                    id,
                    column: *c,
                    area,
                });
                *slot = self.records.len() as u16;
            }
        }
        let r = &mut self.records[*slot as usize - 1];
        Some((&mut r.column, r.area))
    }
}

/// A domain with no registered lattice must still map square cells to
/// stable, distinct columns. Locate the two actual boundaries of the hub
/// cell. Assuming that the origin is the corner loses half a cell on odd
/// grids. Gameplay registers the lattice and never probes these addresses.
#[cold]
fn locate(q: &Immersion, domain: &mut impl WaterDomain) -> Option<V> {
    let [mut x, _, mut z] = q.position;
    if domain.water_cell(x, z).is_none() {
        // The hub may be just outside a finite chart even as the rim
        // reaches across its edge. Any interior column fixes its phase.
        let span = |a: f64| q.radius * (1. - a * a).max(0.).sqrt() + q.width * 0.5 * a.abs();
        let rx = span(q.axle[0]);
        let rz = span(q.axle[2]);
        let offsets = [0., -0.5, 0.5, -1., 1.];
        (x, z) = offsets
            .into_iter()
            .flat_map(|a| offsets.into_iter().map(move |b| (x + a * rx, z + b * rz)))
            .find(|&(px, pz)| domain.water_cell(px, pz).is_some())?;
    }
    let (c, area) = domain.water_cell(x, z)?;
    let id = std::ptr::from_mut(c);
    let dx = area.sqrt();
    let mut center = [x, z, dx];
    for (i, coord) in center[..2].iter_mut().enumerate() {
        let mut lo = 0.;
        let mut hi = dx;
        for _ in 0..53 {
            let mid = 0.5 * (lo + hi);
            let (px, pz) = if i == 0 { (x + mid, z) } else { (x, z + mid) };
            if domain
                .water_cell(px, pz)
                .is_some_and(|(c, _)| std::ptr::from_mut(c) == id)
            {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        *coord += hi - 0.5 * dx;
        if coord.abs() < 1e-12 * dx {
            *coord = 0.;
        }
    }
    Some(center)
}

pub(super) fn run(
    q: Immersion,
    memory: &mut WheelMemory,
    domain: &mut impl WaterDomain,
    surface: Option<&TreadSurface<'_>>,
) -> Reaction {
    let Some(grid) = domain.water_lattice().or_else(|| locate(&q, domain)) else {
        *memory = WheelMemory::default();
        return Reaction::default();
    };
    let [ox, oz, d] = grid;
    if !(d.is_finite() && d > 0. && ox.is_finite() && oz.is_finite()) {
        *memory = WheelMemory::default();
        return Reaction::default();
    }
    let start = |x: f64, o: f64| {
        let corner = o - 0.5 * d;
        corner + d * (((x - corner) / d).floor() - HALF)
    };
    let first = [start(q.position[0], ox), start(q.position[2], oz)];
    let mut region = Local {
        domain,
        grid,
        first,
        slots: [0; SIDE * SIDE],
        records: ROOM.take(),
    };
    let out = solve(q, memory, &mut region, surface);
    let mut records = region.records;
    // `solve` never mutates any column when no volume was displaced and no spray was ejected.
    if out.displaced_m3 > 0. || out.spray_m3 > 0. {
        for r in records.drain(..) {
            let (c, _) = region
                .domain
                .water_cell(r.x, r.z)
                .expect("contact lattice changed during stroke");
            *c = r.column;
        }
    } else {
        records.clear();
    }
    ROOM.set(records);
    out
}
