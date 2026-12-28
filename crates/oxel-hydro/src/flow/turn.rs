//! One chunk in one step: the faces that it works out, and what it gets.
//!
//! A chunk goes through its whole work at once, so that all of it stays close to
//! the processor. The faces themselves live only that long, in the memory of the
//! thread. What stays is what its own cells get and what crosses to others.
use super::chunk::{Chunk, empty};
use super::kernel::{CELLS, Drift, FACES, Faces, Field, Kernel, Mixing, Pair, SIDE, Slit, TRACE};
use super::lift::Waves;
use super::ties::{self, Ties};
use super::{Cargo, Cells, DRAIN};
use oxel_systems::{Due, Step};
use std::cell::RefCell;

/// Everything that a step reads and does not change.
pub struct World<'a> {
    pub cell: f64,
    pub chunks: &'a [Option<Box<Chunk>>],
    pub ties: &'a [Ties],
    pub kernel: Kernel,
    pub waves: bool,
    pub shear: bool,
}
impl<'a> World<'a> {
    pub fn chunk(&self, slot: u32) -> &'a Chunk {
        self.chunks[slot as usize]
            .as_deref()
            .expect("ties are renewed when it goes")
    }
}
/// What crosses a face to the cell of another chunk, for as long as the face runs.
#[derive(Clone, Copy)]
pub struct Cross {
    /// m³.
    volume: f64,
    /// Over the density, m³ m/s, along the axis and across it.
    push: f64,
    aside: f64,
    /// Index in the outgoing loads, or usize::MAX on a clean face.
    load: usize,
}
/// What a chunk has for others, in the order of [`ties::Link::first`].
#[derive(Default)]
pub struct Out {
    /// Seconds for which each link runs.
    pub links: Vec<f64>,
    crosses: Vec<Cross>,
    /// Loads that go along, m³, where any do.
    loads: Vec<Cargo>,
    /// Pressure impulses in face order, drained before collection.
    pub(super) presses: Vec<super::Press>,
}
/// The part of the step for which the water of each cell of a chunk runs, by the
/// slot of the chunk, where some cell would lose too much.
pub type Shares = [Option<Box<[f64; CELLS]>>];

pub struct Turn {
    pub slot: u32,
    /// Whether it works out faces in this step, and whether its own time is over.
    pub works: bool,
    pub due: Option<Due>,
    /// Seconds for which it works them out.
    pub dt: f64,
    pub slept: bool,
    pub slits: Vec<Slit>,
    /// Once waves have speeds of their own.
    pub waves: Option<Box<Waves>>,
    pub out: Out,
    /// The chunk, while it changes.
    pub chunk: Option<Box<Chunk>>,
    pub volume: [f64; CELLS],
    pub push: Pair,
    /// What leaves each cell.
    pub lost: [f64; CELLS],
    /// What drifts in each cell afterwards, over its area, if it `carries` anything.
    /// It changes places with the load of the chunk.
    pub cargo: Option<Box<[Cargo; CELLS]>>,
    pub carries: bool,
    pub share: Option<Box<[f64; CELLS]>>,
    pub moved: Cells,
    /// The longest step from now on.
    pub step: Step,
    pub crossed: f64,
    /// It has yet to go through the step, or once more since water had to be held
    /// back.
    pub again: bool,
}
impl Default for Turn {
    fn default() -> Self {
        let none = [0.; CELLS];
        Self {
            slot: 0,
            works: false,
            due: None,
            dt: 0.,
            slept: false,
            slits: vec![],
            waves: None,
            out: Out::default(),
            chunk: None,
            volume: none,
            push: [none; 2],
            lost: none,
            cargo: None,
            carries: false,
            share: None,
            moved: Cells::default(),
            step: Step::new(0),
            crossed: 0.,
            again: false,
        }
    }
}

/// What a thread needs while it works on a chunk.
struct Scratch {
    field: Field,
    faces: [Faces; 2],
    lean: Pair,
    /// Seconds that each face runs times its width.
    time: [[f64; FACES]; 2],
    /// Between the middles of the cells beside a face, and how high the water stands
    /// in it if it is a slit.
    apart: [f64; FACES],
    open: [f64; FACES],
    /// Water that changes places over each face, m³.
    mix: [[f64; FACES]; 2],
}
impl Default for Scratch {
    fn default() -> Self {
        Self {
            field: Field::default(),
            faces: Default::default(),
            lean: [[0.; CELLS]; 2],
            time: [[0.; FACES]; 2],
            apart: [0.; FACES],
            open: [f64::NAN; FACES],
            mix: [[0.; FACES]; 2],
        }
    }
}
thread_local! {
    static SCRATCH: RefCell<Box<Scratch>> = RefCell::default();
}

impl Turn {
    /// The sums are of an earlier step until [`Self::work`].
    pub fn begin(&mut self, slot: u32, works: bool, due: Option<Due>) {
        (self.slot, self.works, self.due) = (slot, works, due);
        (self.share, self.again) = (None, true);
        self.out.links.clear();
    }
    /// Work out its faces, what they bring its own cells and what they have for
    /// others. With `shares` for the second time.
    pub fn work(&mut self, world: &World, shares: Option<&Shares>) {
        (self.volume, self.push, self.lost) = ([0.; CELLS], [[0.; CELLS]; 2], [0.; CELLS]);
        (self.moved, self.carries) = (Cells::default(), false);
        self.out.crosses.clear();
        self.out.loads.clear();
        if self.works {
            SCRATCH.with_borrow_mut(|scratch| self.solve(world, shares, scratch));
        }
    }
    fn solve(&mut self, world: &World, shares: Option<&Shares>, scratch: &mut Scratch) {
        let World {
            cell,
            chunks,
            kernel,
            waves,
            ..
        } = *world;
        let (me, ties) = (world.chunk(self.slot), &world.ties[self.slot as usize]);
        let width = me.width(cell);
        let Scratch {
            field,
            faces,
            lean,
            time,
            apart,
            open,
            mix,
        } = scratch;
        let mut lifted = self.waves.take().filter(|_| waves);
        let field = if let Some(w) = &mut lifted {
            if shares.is_none() {
                (kernel.act)(w, self.dt);
            }
            (kernel.faces)(&w.field, width, self.dt, &mut self.slits, faces, lean);
            (kernel.add)(&w.field, &w.pull, width, faces);
            &w.field
        } else {
            me.ask(ties, chunks, field, &mut self.slits);
            (kernel.faces)(field, width, self.dt, &mut self.slits, faces, lean);
            &*field
        };
        // From rates to amounts, for as long as each face runs.
        let own = if self.due.is_some() {
            self.dt * width
        } else {
            0.
        };
        let area = own * width;
        lean.iter_mut().flatten().for_each(|v| *v *= area);
        let drifts = |slot: u32| world.chunk(slot).cargo.is_some();
        let mixes = drifts(self.slot) || ties.links.iter().any(|l| drifts(l.slot));
        for axis in 0..2 {
            let time = &mut time[axis];
            time.fill(own);
            ties.dark[axis]
                .iter()
                .for_each(|&f| time[usize::from(f)] = 0.);
            for (link, runs) in ties.links.iter().zip(&self.out.links) {
                let ties = link.faces[axis].iter();
                ties.for_each(|t| time[usize::from(t.face)] = runs * width);
            }
            faces[axis].scale(time);
            if mixes || world.shear {
                // The middle of a wider cell is further away.
                apart.fill(width);
                for link in ties.links.iter() {
                    let other = cell * f64::from(1_u32 << link.level);
                    let ties = link.faces[axis].iter();
                    ties.for_each(|t| apart[usize::from(t.face)] = 0.5 * (width + other));
                }
                let slits = || self.slits.iter().filter(|s| usize::from(s.axis) == axis);
                slits().for_each(|s| open[usize::from(s.face)] = s.open);
                let face = &mut faces[axis];
                let mut mixing = Mixing {
                    flux: &face.flux,
                    aside: &mut face.aside,
                    shear: world.shear,
                    time,
                    apart,
                    open,
                    area: width * width,
                };
                (kernel.stir)(field, &mut mixing, axis, &mut mix[axis]);
                slits().for_each(|s| open[usize::from(s.face)] = f64::NAN);
            }
            if let Some(shares) = shares {
                faces[axis].scale(&self.held(axis, ties, &faces[axis], time, shares));
            }
        }
        (kernel.sum)(
            faces,
            lean,
            &mut self.volume,
            &mut self.push,
            &mut self.lost,
        );
        for link in ties.links.iter() {
            for (f, ties) in faces.iter().zip(&link.faces) {
                self.out.crosses.extend(ties.iter().map(|tie| {
                    let k = usize::from(tie.face);
                    let into = if tie.behind { 1. } else { -1. };
                    Cross {
                        volume: into * f.flux[k],
                        push: f.push[usize::from(tie.behind)][k],
                        aside: into * f.aside[k],
                        load: usize::MAX,
                    }
                }));
            }
        }
        if mixes {
            self.carry(world, me, ties, faces, mix);
        }
        self.waves = lifted;
    }
    /// The part of its time for which each face runs.
    fn held(
        &self,
        axis: usize,
        ties: &Ties,
        faces: &Faces,
        time: &[f64; FACES],
        shares: &Shares,
    ) -> [f64; FACES] {
        let share = |slot: u32, cell: usize| shares[slot as usize].as_ref().map_or(1., |s| s[cell]);
        let mut part = [1.; FACES];
        for (f, part) in part.iter_mut().enumerate().filter(|(f, _)| time[*f] > 0.) {
            let [front, back] = ties::beside(axis, f);
            if let Some(cell) = if faces.flux[f] >= 0. { front } else { back } {
                *part = share(self.slot, cell);
            }
        }
        for link in ties.links.iter() {
            for tie in &link.faces[axis] {
                let f = usize::from(tie.face);
                let theirs = (faces.flux[f] < 0.) == tie.behind;
                let own = ties::beside(axis, f)[usize::from(!tie.behind)];
                part[f] = if theirs {
                    share(link.slot, tie.cell.into())
                } else {
                    own.map_or(1., |i| share(self.slot, i))
                };
            }
        }
        part
    }

    /// What it has afterwards, to begin with.
    fn begin_load(&mut self, me: &Chunk) -> &mut [Cargo; CELLS] {
        let next = self.cargo.get_or_insert_with(empty);
        if !std::mem::replace(&mut self.carries, true) {
            match &me.cargo {
                Some(now) => next.copy_from_slice(&**now),
                None => next.fill(Cargo::default()),
            }
        }
        next
    }
    /// What the water takes along over its faces, and what mixes.
    fn carry(
        &mut self,
        world: &World,
        me: &Chunk,
        ties: &Ties,
        faces: &[Faces; 2],
        mix: &[[f64; FACES]; 2],
    ) {
        let per = 1. / me.width(world.cell).powi(2);
        // On a shorter neighbour's turn only the shared faces run.
        // Leave the interior and its load in place.
        if let Some(cargo) = &me.cargo
            && self.due.is_some()
        {
            let drift = Drift {
                faces,
                mix,
                mine: &me.mine.0,
                depth: &me.depths(),
                cargo,
                per,
            };
            let mut moved = [0; SIDE];
            (world.kernel.carry)(&drift, self.begin_load(me), &mut moved);
            self.moved.join(&Cells(moved));
        }
        for (k, link) in ties.links.iter().enumerate() {
            let other = world.chunk(link.slot);
            if self.out.links[k] <= 0. || me.cargo.is_none() && other.cargo.is_none() {
                continue;
            }
            let mut at = link.first as usize;
            for axis in 0..2 {
                for tie in &link.faces[axis] {
                    let f = usize::from(tie.face);
                    let i = ties::beside(axis, f)[usize::from(!tie.behind)].expect("it is mine");
                    let (own, it) = ((me, i), (other, usize::from(tie.cell)));
                    // How much of each concentration goes towards the back.
                    let (front, back, way) = if tie.behind {
                        (own, it, -1.)
                    } else {
                        (it, own, 1.)
                    };
                    let (q, mixes) = (faces[axis].flux[f], mix[axis][f]);
                    let (out, into) = (q.max(0.) + mixes, mixes - q.min(0.));
                    fn part(volume: f64, (c, i): (&Chunk, usize)) -> (f64, &Cargo) {
                        match c.cargo(i) {
                            Some(load) if volume != 0. => (volume / c.depth(i), load),
                            _ => (0., &[0.; 16]),
                        }
                    }
                    let ((out, front), (into, back)) = (part(out, front), part(into, back));
                    let face = at;
                    at += 1;
                    if out == 0. && into == 0. {
                        continue;
                    }
                    let sum = (world.kernel.cross)([out, into], [front, back], TRACE / per);
                    // Clean water crosses long before any sediment does. Keep
                    // the same sparse boundary on both sides of the face.
                    if sum.iter().any(|v| *v != 0.) {
                        let got = &mut self.begin_load(me)[i];
                        got.iter_mut()
                            .zip(&sum)
                            .for_each(|(g, s)| *g += way * per * s);
                        self.moved.set(i);
                        self.out.crosses[face].load = self.out.loads.len();
                        self.out.loads.push(sum);
                    }
                }
            }
        }
    }

    /// Add what others have for it, and see whether anything moves and whether a
    /// cell would run dry. `out` finds what a chunk has.
    pub fn collect<'a>(&mut self, world: &World, out: impl Fn(u32) -> Option<&'a Out>) {
        let me = world.chunk(self.slot);
        let area = me.width(world.cell).powi(2);
        for &(owner, k) in &world.ties[self.slot as usize].inbound {
            let Some(out) =
                out(owner).filter(|o| o.links.get(k as usize).is_some_and(|open| *open > 0.))
            else {
                continue;
            };
            let link = &world.ties[owner as usize].links[k as usize];
            let mut at = link.first as usize;
            for axis in 0..2 {
                for tie in &link.faces[axis] {
                    let (i, cross) = (usize::from(tie.cell), &out.crosses[at]);
                    self.volume[i] += cross.volume;
                    self.lost[i] -= cross.volume.min(0.);
                    self.push[axis][i] += cross.push;
                    self.push[1 - axis][i] += cross.aside;
                    if let Some(load) = out.loads.get(cross.load) {
                        let way = if tie.behind { 1. } else { -1. };
                        let got = &mut self.begin_load(me)[i];
                        got.iter_mut()
                            .zip(load)
                            .for_each(|(g, s)| *g += way / area * s);
                        self.moved.set(i);
                    }
                    at += 1;
                }
            }
        }
        self.measure(me, area);
    }
    fn measure(&mut self, me: &Chunk, area: f64) {
        if me.mine != Cells::ALL {
            for i in (0..CELLS).filter(|&i| !me.mine.has(i)) {
                (
                    self.volume[i],
                    self.push[0][i],
                    self.push[1][i],
                    self.lost[i],
                ) = (0., 0., 0., 0.);
            }
        }
        let depth = me.depths();
        let mut most = 0_f64;
        for row in 0..SIDE {
            let mut moved = 0;
            for k in 0..SIDE {
                let i = row * SIDE + k;
                let any = (self.volume[i] != 0.)
                    | (self.push[0][i] != 0.)
                    | (self.push[1][i] != 0.)
                    | (self.lost[i] != 0.);
                moved |= u16::from(any) << k;
                let share = self.lost[i] - DRAIN * depth[i] * area;
                most = if share > most { share } else { most };
            }
            self.moved.0[row] |= moved;
        }
        self.share = (most > 0.).then(|| {
            Box::new(std::array::from_fn(|i| match self.lost[i] {
                lost if lost > 0. => (DRAIN * depth[i] * area / lost).min(1.),
                _ => 1.,
            }))
        });
    }
    /// Change the chunk.
    pub fn book(&mut self, cell: f64, kernel: Kernel, waves: bool, brakes: bool) {
        let mut chunk = self.chunk.take().expect("it gets something");
        if let Some(w) = self.waves.as_ref().filter(|_| self.due.is_some() && waves) {
            chunk.keep(&w.new);
        }
        // Who slept knows its state at this very moment.
        if self.due.is_some() || self.slept {
            let dt = if self.due.is_some() { self.dt } else { 0. };
            if self.moved.any() || chunk.waits() {
                chunk.take(self, kernel, cell, dt, brakes);
            }
        } else if self.moved.any() {
            chunk.wait(self, cell);
        }
        self.crossed = self.lost.iter().sum();
        if self.moved.any() {
            self.step = chunk.pace(cell, kernel);
        }
        self.chunk = Some(chunk);
    }
}

#[test]
fn a_clean_seam_between_loaded_chunks_needs_no_cargo() {
    use super::Place;
    let mut flow = super::speed::sea(2);
    let mut load = Cargo::default();
    load[4] = 0.01;
    for x in 0..2 {
        for z in 0..2 {
            let place = Place {
                level: 0,
                key: [x, z],
            };
            flow.load(place, [(8 * SIDE + 8, load)]);
        }
    }
    // In one short advance the load is still well inside each chunk.
    flow.advance(flow.now().after(0.025), &super::Alone);
    assert!(flow.turns.iter().any(|t| !t.out.crosses.is_empty()));
    assert!(flow.turns.iter().all(|t| t.out.loads.is_empty()));
}
