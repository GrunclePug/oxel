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

/// A column for one wheel.
struct Cell {
    /// Tile and cell in there.
    place: (usize, usize),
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
    thrown: Vec<Thrown>,
    did: Option<(Immersion, Plunge)>,
}
/// What is left to do once all wheels are through.
struct Wake {
    memory: WheelMemory,
    /// Each column that it looked at, with what it holds now if that is something else.
    cells: Vec<Cell>,
    /// Where those that changed lie, in order.
    changed: Vec<(usize, usize)>,
    thrown: Vec<Thrown>,
    did: Option<(Immersion, Plunge)>,
}

impl WaterDomain for Shallows<'_> {
    fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut Column, f64)> {
        let at = self.bed.origin.translated([x, 0., z]);
        let place = self.bed.map.index(at.cell)?;
        let known = self
            .rooms
            .iter()
            .enumerate()
            .find_map(|(r, room)| Some((r, room.iter().position(|c| c.place == place)?)));
        let (r, i) = known.unwrap_or_else(|| {
            if self.rooms.last().is_none_or(|room| room.len() == ROOM) {
                self.rooms.push(Vec::with_capacity(ROOM));
            }
            let tile = &self.bed.map.patches[place.0];
            let r = self.rooms.len() - 1;
            self.rooms[r].push(Cell {
                place,
                area: tile.area(),
                stirred: false,
                column: tile.data[place.1].env,
            });
            (r, self.rooms[r].len() - 1)
        });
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
    fn leave(self) -> Wake {
        let was = |c: &Cell| &self.bed.map.patches[c.place.0].data[c.place.1].env;
        let cells: Vec<_> = self.rooms.into_iter().flatten().collect();
        let mut changed: Vec<_> = cells
            .iter()
            .filter(|c| c.column != *was(c))
            .map(|c| c.place)
            .collect();
        changed.sort_unstable();
        Wake {
            memory: self.memory,
            cells,
            changed,
            thrown: self.thrown,
            did: self.did,
        }
    }
}

impl Wake {
    fn write(self, wheel: usize, bed: &mut Coupling) {
        for c in self.cells {
            let (t, i) = c.place;
            let tile = &mut bed.map.patches[t];
            tile.contacted = true;
            if c.stirred {
                // Reading a wet column is not a wave. Patch::moor compares
                // the final displacement once all wheels have passed.
                tile.stir_cell(bed.map.serial, i);
                tile.wet = true;
            }
            if self.changed.binary_search(&c.place).is_ok() {
                tile.data[i].env = c.column;
            }
        }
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
/// number `first`. Two wheels that change the same column
/// both take from it or push it, so the later one of them meets it again after the other,
/// and so does whoever comes after that one.
pub(crate) fn all<T: Send, const N: usize>(
    bed: &mut Coupling,
    first: usize,
    meet: impl Fn(&mut dyn Road, usize) -> T + Sync,
) -> [T; N] {
    let wheel = |i: usize| {
        let mut pool = Shallows {
            bed,
            wheel: first + i,
            memory: bed.memory.get(first + i).copied().unwrap_or_default(),
            rooms: vec![],
            thrown: vec![],
            did: None,
        };
        let answer = meet(&mut pool, i);
        (answer, pool.leave())
    };
    let met: [_; N] = if bed.wet_near {
        workers::few(wheel)
    } else {
        std::array::from_fn(wheel)
    };
    let mut taken: Vec<(usize, usize)> = vec![];
    let mut again = false;
    let mut wheels = met.into_iter().enumerate();
    std::array::from_fn(|_| {
        let (i, (answer, wake)) = wheels.next().expect("as many as there are answers");
        again |= wake.changed.iter().any(|place| taken.contains(place));
        if again {
            return meet(bed, i);
        }
        taken.extend(&wake.changed);
        wake.write(first + i, bed);
        answer
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::{Scenario, open};

    /// Water of half a metre after four wheels at `places` went through it for one step,
    /// at once or one after the other, with the impulse on each of them.
    fn waded(places: [[f64; 2]; 4], at_once: bool) -> (Vec<Column>, [[f64; 3]; 4], f64) {
        let mut w = open(Scenario::Rollover, 42);
        let tread = w.tread(0).clone();
        let bed = &mut w.bed;
        for tile in &mut bed.map.patches {
            tile.wet = true;
            for cell in &mut tile.data {
                *cell = Default::default();
                cell.env.water.depth = 0.5;
            }
        }
        let dt = 1. / 240.;
        let meet = |g: &mut dyn Road, i: usize| {
            let [x, z] = places[i];
            let request = Immersion {
                wheel: Some(i),
                position: [x, 0.4, z],
                velocity: [0., 0., 6.],
                axle: [1., 0., 0.],
                up: [0., 1., 0.],
                forward: [0., 0., 1.],
                dt,
                omega: 14.,
                radius: 0.44,
                width: 0.34,
                lug_height: 0.025,
                void_fraction: 0.6,
                ..Default::default()
            };
            g.immerse_tread(request, &tread, 0.).impulse
        };
        let pushed = if at_once {
            bed.wade(0, dt, meet)
        } else {
            std::array::from_fn(|i| meet(bed, i))
        };
        let columns = bed
            .map
            .patches
            .iter()
            .flat_map(|t| t.data.iter().map(|c| c.env))
            .collect();
        (columns, pushed, bed.debris.water())
    }

    #[test]
    fn wheels_in_the_same_water_take_it_one_after_the_other() {
        let apart = [[-0.8, 1.5], [0.8, 1.5], [-0.8, -1.5], [0.8, -1.5]];
        let close = [[0., 0.], [0.1, 0.2], [0.8, -1.5], [0.7, -1.4]];
        for places in [apart, close] {
            let (at_once, one_by_one) = (waded(places, true), waded(places, false));
            assert!(
                at_once.1.iter().all(|push| *push != [0.; 3]),
                "{places:?}: a wheel felt nothing"
            );
            assert_eq!(at_once.1, one_by_one.1, "{places:?}");
            assert_eq!(at_once.2, one_by_one.2, "{places:?}");
            assert!(at_once.0 == one_by_one.0, "{places:?}: not the same water");
        }
    }
}
