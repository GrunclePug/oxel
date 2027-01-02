//! Four wheels in the water at once. Each works on copies of the columns that it comes
//! to, as they were before any wheel moved them, and all write theirs back in turn. So no
//! wheel comes first, and four threads do it in the time of one.
use crate::{
    CELL,
    contact::{Coupling, Plunge, plunge},
    workers,
};
use oxel_hydro::{self as water, Column, Sheet, SplashDomain, Spray, WaterDomain, WheelMemory};
use oxel_systems::ground::{Ground, Immersion, Reaction, Surface};
use oxel_vehicle::{Road, Tread};

/// Columns in one piece of memory. The laws tell columns apart by where they lie, so
/// none may move while a wheel is at work.
const ROOM: usize = 64;
const SLOTS: usize = crate::atlas::SIDE * crate::atlas::SIDE;

fn recycle_rooms(pool: &mut Vec<Vec<Vec<Cell>>>, mut rooms: Vec<Vec<Cell>>) {
    if rooms.is_empty() {
        return;
    }
    rooms.iter_mut().for_each(Vec::clear);
    pool.push(rooms);
}

/// A column for one wheel.
pub(crate) struct Cell {
    /// Tile and cell in there.
    place: (usize, usize),
    /// Earlier column in this slot, if the wheel straddles a tile boundary.
    previous: usize,
    changed: bool,
    area: f64,
    /// It had water when somebody looked.
    stirred: bool,
    column: Column,
}
enum Thrown {
    Drop(Spray),
    Sheet(Spray, Sheet),
}
/// The water as one wheel finds it and leaves it.
struct Shallows<'a> {
    bed: &'a Coupling,
    wheel: usize,
    memory: WheelMemory,
    rooms: Vec<Vec<Cell>>,
    /// Index of the active chunk in `rooms` (recycled chunks may remain empty past it).
    active_room: usize,
    #[cfg(test)]
    allocated: usize,
    /// Most wheels reach less than a tile. Start at the known column
    /// in that position on any tile, then check the complete address.
    slots: [usize; SLOTS],
    thrown: Vec<Thrown>,
    did: Option<(Immersion, Plunge)>,
}
/// What is left to do once all wheels are through.
struct Wake {
    memory: WheelMemory,
    /// Each column that it looked at, with what it holds now if that is something else.
    rooms: Vec<Vec<Cell>>,
    #[cfg(test)]
    allocated: usize,
    thrown: Vec<Thrown>,
    did: Option<(Immersion, Plunge)>,
}

impl WaterDomain for Shallows<'_> {
    fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut Column, f64)> {
        let at = self.bed.origin.translated([x, 0., z]);
        let place = self.bed.map.index(at.cell)?;
        let slot = &mut self.slots[place.1];
        let mut found = *slot;
        while found != usize::MAX {
            let c = &self.rooms[found / ROOM][found % ROOM];
            if c.place == place {
                break;
            }
            found = c.previous;
        }
        let (r, i) = if found != usize::MAX {
            (found / ROOM, found % ROOM)
        } else {
            if self
                .rooms
                .get(self.active_room)
                .is_none_or(|room| room.len() == ROOM)
            {
                if self.rooms.get(self.active_room).is_some() {
                    self.active_room += 1;
                }
                if self.active_room == self.rooms.len() {
                    #[cfg(test)]
                    {
                        self.allocated += 1;
                    }
                    self.rooms.push(Vec::with_capacity(ROOM));
                }
            }
            let tile = &self.bed.map.patches[place.0];
            let r = self.active_room;
            let i = self.rooms[r].len();
            self.rooms[r].push(Cell {
                place,
                previous: std::mem::replace(slot, r * ROOM + i),
                changed: false,
                area: tile.area(),
                stirred: false,
                column: tile.data[place.1].env,
            });
            (r, i)
        };
        let c = &mut self.rooms[r][i];
        c.stirred |= c.column.water.depth > 0.;
        Some((&mut c.column, c.area))
    }
    fn water_lattice(&self) -> Option<[f64; 3]> {
        Some([CELL * 0.5, CELL * 0.5, CELL])
    }
    fn eject(&mut self, drop: Spray) -> bool {
        self.thrown.push(Thrown::Drop(drop));
        true
    }
}
impl SplashDomain for Shallows<'_> {
    fn launch(&mut self, water: Spray, sheet: Sheet) {
        self.thrown.push(Thrown::Sheet(water, sheet));
    }
}
impl Ground for Shallows<'_> {
    fn gravity(&self) -> f64 {
        self.bed.gravity()
    }
    fn sample(&self, x: f64, z: f64) -> Surface {
        self.bed.sample(x, z)
    }
}
impl Road for Shallows<'_> {
    fn oncoming_water(&mut self, r: Immersion) -> [f64; 2] {
        if self.bed.wet_near {
            water::oncoming(&r, self)
        } else {
            [0.; 2]
        }
    }
    fn immerse_tread(&mut self, r: Immersion, tread: &Tread, spin: f64) -> Reaction {
        assert_eq!(
            r.wheel,
            Some(self.wheel),
            "a wheel meets the water once, as itself"
        );
        if !self.bed.wet_near {
            self.memory = WheelMemory::default();
            return Reaction::default();
        }
        let mut memory = std::mem::take(&mut self.memory);
        let done = plunge(&r, Some((tread, spin)), &mut memory, self);
        self.memory = memory;
        let reaction = Reaction {
            impulse: done.0.impulse,
            moment: done.0.moment,
        };
        self.did = Some((r, done));
        reaction
    }
}
impl Shallows<'_> {
    fn leave(mut self) -> Wake {
        let mutated = self
            .did
            .as_ref()
            .is_some_and(|(_, (r, _))| r.displaced_m3 > 0. || r.spray_m3 > 0.);
        if mutated {
            for c in self.rooms.iter_mut().flatten() {
                c.changed = c.column != self.bed.map.patches[c.place.0].data[c.place.1].env;
            }
        }
        Wake {
            memory: self.memory,
            rooms: self.rooms,
            #[cfg(test)]
            allocated: self.allocated,
            thrown: self.thrown,
            did: self.did,
        }
    }
}

impl Wake {
    fn write(mut self, wheel: usize, bed: &mut Coupling) {
        #[cfg(test)]
        {
            bed.wade_allocs += self.allocated;
        }
        for room in &mut self.rooms {
            for c in room.drain(..) {
                let (t, i) = c.place;
                bed.water_contact(t);
                let tile = &mut bed.map.patches[t];
                if c.stirred {
                    // Reading a wet column is not a wave. Patch::moor compares
                    // the final displacement once all wheels have passed.
                    tile.stir_cell(bed.map.serial, i);
                    tile.wet = true;
                }
                if c.changed {
                    tile.data[i].env = c.column;
                }
            }
        }
        recycle_rooms(&mut bed.wade_rooms, self.rooms);
        for thrown in self.thrown {
            match thrown {
                Thrown::Drop(drop) => {
                    bed.debris.splash(bed.origin, drop);
                }
                Thrown::Sheet(water, sheet) => bed.debris.launch(bed.origin, water, sheet),
            }
        }
        *bed.remembers(Some(wheel)) = self.memory;
        if let Some((request, done)) = self.did {
            bed.book(&request, &done);
        }
    }
}

/// Let each wheel `meet` the water by its place on the vehicle, whose first one has the
/// number `first`. From the first wheel that reads a previous wheel's
/// changes, run in order. Its new path can touch different columns.
pub(crate) fn all<T: Send, const N: usize>(
    bed: &mut Coupling,
    first: usize,
    meet: impl Fn(&mut dyn Road, usize) -> T + Sync,
) -> [T; N] {
    let staged = bed
        .wet_near
        .then(|| std::array::from_fn::<_, N, _>(|_| bed.wade_rooms.pop().unwrap_or_default()));
    let wheel = |i: usize, rooms: Vec<Vec<Cell>>| {
        let mut pool = Shallows {
            bed,
            wheel: first + i,
            memory: bed.memory.get(first + i).copied().unwrap_or_default(),
            rooms,
            active_room: 0,
            #[cfg(test)]
            allocated: 0,
            slots: [usize::MAX; SLOTS],
            thrown: vec![],
            did: None,
        };
        let answer = meet(&mut pool, i);
        (answer, pool.leave())
    };
    let met: [_; N] = match staged {
        Some(rooms) if bed.allow_nested_workers() => workers::few_in(rooms, wheel),
        Some(rooms) => {
            let mut rooms = rooms.into_iter();
            std::array::from_fn(|i| wheel(i, rooms.next().unwrap_or_default()))
        }
        None => std::array::from_fn(|i| wheel(i, Vec::new())),
    };
    // A gauge can read a column without changing it. A later wheel
    // that reads an earlier one's work must see its new velocity too.
    let mut taken = Vec::<(usize, crate::atlas::CellMask)>::new();
    let mut again = false;
    let mut wheels = met.into_iter().enumerate();
    std::array::from_fn(|_| {
        let (i, (answer, wake)) = wheels.next().expect("as many as there are answers");
        if !again && !taken.is_empty() {
            again = wake.rooms.iter().flatten().any(|c| {
                let (tile, cell) = c.place;
                taken
                    .iter()
                    .any(|(k, mask)| *k == tile && mask.contains(cell))
            });
        }
        if again {
            #[cfg(test)]
            {
                bed.wade_allocs += wake.allocated;
            }
            recycle_rooms(&mut bed.wade_rooms, wake.rooms);
            return meet(bed, i);
        }
        for c in wake.rooms.iter().flatten().filter(|c| c.changed) {
            let (tile, cell) = c.place;
            if let Some((_, mask)) = taken.iter_mut().find(|(k, _)| *k == tile) {
                mask.mark(cell);
            } else {
                let mut mask = crate::atlas::CellMask::default();
                mask.mark(cell);
                taken.push((tile, mask));
            }
        }
        wake.write(first + i, bed);
        answer
    })
}
