//! Several bolts that press one plate on one base: a wheel on its hub, a pair
//! of flanges with a gasket. Only a nut that somebody turns has contacts. The
//! others hold the plate as springs, and when all of it stands still nothing
//! is computed at all.
use crate::bolts::bed::{Bed, Sheet};
use crate::bolts::cluster::{Cluster, steps_in};
use crate::bolts::contact::{Pile, Point};
use crate::bolts::flex::{Flex, Ring};
use crate::bolts::hex::Hex;
use crate::bolts::joint::{Bolt, Joint, STEEL};
use crate::bolts::law::{Face, Hold, Law, Post, Still};
use crate::bolts::part::{Mass, Part, Six, first, last, six, speed_at};
use crate::bolts::tool::Held;
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::{PI, TAU};

/// Two equal flanges with a gasket between them.
#[derive(Clone, Copy, Debug)]
pub struct Flange {
    pub ring: Ring,
    pub joint: Joint,
    pub bolts: usize,
    /// Radius of the bolt circle.
    pub circle: f64,
    pub gasket: [f64; 2],
    pub sheet: Sheet,
    /// How far the bolts stand out of the upper flange.
    pub stands: f64,
}
/// A lower flange that sits loose round a pipe, under the lip in which the pipe
/// ends. The bolts are fixed in it. All heights count from the top of the lip.
#[derive(Clone, Copy, Debug)]
pub struct Lap {
    /// Radii of the pipe and of the hole of the ring.
    pub pipe: f64,
    pub bore: f64,
    /// Thickness of the lip.
    pub lip: f64,
    /// Radius and height of the four places, along X and Z, onto which the ring
    /// falls when nothing holds it.
    pub stop: (f64, f64),
}
/// A wheel that sits on a hub with cone nuts.
#[derive(Clone, Copy, Debug)]
pub struct Hub {
    pub joint: Joint,
    pub bolts: usize,
    pub circle: f64,
    /// Radii of the face that the wheel lies on. The inner one is that of the
    /// spigot in the middle, whose height and play follow.
    pub face: [f64; 2],
    pub spigot: f64,
    pub play: f64,
    /// Mass of the wheel, its moments of inertia across and along the axis,
    /// and how far out its centre lies.
    pub wheel: f64,
    pub inertia: [f64; 2],
    pub out: f64,
    pub stands: f64,
}

/// A bolt of an assembly and what is on it.
#[derive(Clone, Debug)]
pub struct Nut {
    pub joint: Joint,
    pub bolt: Bolt,
    /// The link that takes the place of the contacts.
    pub still: usize,
    /// Turn since the start, rad, positive about the way out of the bolt.
    pub turned: f64,
    last: f64,
    sits: Sits,
    /// Its six flats as the tools have left them, in its own axes.
    pub outline: Vec<V>,
    /// Share by which its corners are gone, as it was when a tool last left it.
    pub worn: f64,
    /// Since when it has not moved, s.
    calm: f64,
    /// It is not on its bolt.
    pub gone: bool,
    /// The bolt as a peg in its hole, for a plate that slides or hangs on it.
    peg: usize,
}
impl Nut {
    /// Somebody looks how round it is by now.
    pub(crate) fn look(&mut self) {
        self.worn = crate::bolts::mesh::worn(&self.joint, &self.outline);
    }
}
/// What has come off since the last look, for somebody else to throw.
#[derive(Clone, Copy, Debug)]
pub struct Loose {
    /// This nut, or the plate.
    pub nut: Option<usize>,
    /// The bolt broke, and its end is still in the nut.
    pub stub: bool,
    /// Was the tool or hand still on this nut at release?
    pub held: bool,
    pub part: Part,
}
/// How a nut sat when it lost its contacts, so that it wakes up the same.
#[derive(Clone, Copy, Debug)]
struct Sits {
    /// Place and turn on its bolt, in the axes of the end of the bolt.
    bolt: (V, Q),
    /// And in its seat, in the axes of the plate.
    seat: (V, Q),
    /// Pull then, how far the plate was bent up, and how much deeper the nut
    /// sinks into its seat and the thread into the nut, m/N.
    pull: f64,
    lift: f64,
    give: [f64; 2],
}
pub struct Assembly {
    pub all: Cluster,
    pub base: usize,
    /// What the bolts are fixed in: the base, or a ring that they hold.
    pub foot: usize,
    pub plate: usize,
    /// What lies between them.
    pub bed: usize,
    pub nuts: Vec<Nut>,
    /// Whoever holds the tools. He does not stand on the base.
    pub(crate) hand: usize,
    /// How hard bare fingers turn, as a share of what most people can, and how
    /// fast, rad/s.
    pub(crate) fingers: [f64; 2],
    /// Axial pull of fingers drawing a loosened nut off its thread, N.
    pub(crate) draw: f64,
    /// The link by which a hand holds the ring up.
    lifts: Option<usize>,
    /// Height of the ring's middle under the lip.
    high: f64,
    pub loose: Vec<Loose>,
    /// The plate as it was built, and how far it has to go to be free.
    start: (Part, f64),
    pub(crate) held: Option<Held>,
    pub(crate) calm: f64,
    /// What stands on the plate for good, in its axes: where a tool cannot go.
    pub posts: Vec<Post>,
}

/// A nut goes over to the cheap form after this time without a move, and the
/// whole assembly after the longer one, s.
const NUT_RESTS: f64 = 0.1;
const ALL_REST: f64 = 0.5;
/// What counts as a move, m/s, and at a centimetre for turning.
const MOVES: f64 = 2e-6;

/// Middle of hole `i` of `n`.
fn hole(i: usize, n: usize, circle: f64) -> (f64, V) {
    let angle = TAU * i as f64 / n as f64;
    (angle, V::new(angle.sin(), 0., angle.cos()) * circle)
}

impl Assembly {
    fn new(plate: Part, flex: Option<Flex>, bed: Law) -> Self {
        let mut all = Cluster::default();
        let start = (plate, 0.);
        let (base, plate) = (all.add(Part::fixed()), all.add(plate));
        let hand = all.add(Part::fixed());
        all.flex = flex;
        let bed = all.link(plate, base, bed);
        Self {
            hand,
            start,
            all,
            base,
            foot: base,
            lifts: None,
            high: 0.,
            plate,
            bed,
            nuts: vec![],
            loose: vec![],
            held: None,
            fingers: [1., crate::bolts::tool::SPIN],
            draw: crate::bolts::tuning::Hand::default().draw,
            calm: 0.,
            posts: vec![],
        }
    }
    /// A bolt through the plate, `thick` there, whose nut stands `above` it.
    fn bolt(&mut self, joint: &Joint, angle: f64, hole: V, above: f64, stands: f64, thick: f64) {
        let all = &mut self.all;
        let there = all.parts[self.plate].place(hole);
        let foot = all.parts[self.foot].own(there);
        self.start.1 = all.parts[self.base].own(there).y + stands;
        let bore = [-thick, 0.].into_iter().flat_map(|y| {
            (0..8).map(move |i| {
                let (sin, cos) = (f64::from(i) * PI / 4.).sin_cos();
                hole + V::new(sin * 0.5 * joint.hole, y, cos * 0.5 * joint.hole)
            })
        });
        let peg = all.link(
            self.plate,
            self.foot,
            Law::Face(Face {
                at: V::new(foot.x, 0., foot.z),
                up: V::Y,
                radius: 0.5 * joint.size.d,
                cone: (0., -1.),
                // It only has to carry the plate, and gives as a bolt that bends.
                pile: Pile::new(bore, 1e7, 0.15),
                tall: [f64::NEG_INFINITY, foot.y + stands],
                rub: 0.15,
                shank: None,
            }),
        );
        let bolt = all.bolt(joint, self.foot, self.plate, hole, above);
        all.thread_mut(&bolt).end = stands;
        let mut still = Still::default();
        still.grip = hole;
        let still = all.link(self.plate, self.foot, Law::Still(still));
        if let Some(flex) = &all.flex {
            let lifts = flex.lifts(angle, hole.x.hypot(hole.z));
            all.links[bolt.seat].lifts.clone_from(&lifts);
            all.links[still].lifts = lifts;
        }
        all.links[still].off = true;
        self.nuts.push(Nut {
            joint: *joint,
            bolt,
            still,
            turned: 0.,
            last: all.angle(&bolt),
            outline: Hex::outline(joint.flats, joint.height),
            worn: 0.,
            sits: Sits {
                bolt: (V::ZERO, Q::IDENTITY),
                seat: (V::ZERO, Q::IDENTITY),
                pull: 0.,
                lift: 0.,
                give: [0.; 2],
            },
            calm: 0.,
            gone: false,
            peg,
        });
        self.settle(self.nuts.len() - 1);
    }
    /// The faces touch the gasket, and the nuts stand a millimetre above.
    pub fn flange(f: &Flange) -> Self {
        let mut out = Self::pair(f);
        out.bolts(f, 1e-3);
        out
    }
    /// The same with a lower flange that only the bolts hold up. Somebody has
    /// spun the nuts on until they touched.
    pub fn lapped(f: &Flange, lap: &Lap) -> Self {
        let mut out = Self::pair(f);
        out.ring(f, lap);
        out.bolts(f, 2e-5);
        out
    }
    /// The base with the gasket and the plate.
    fn pair(f: &Flange) -> Self {
        let mean = 0.5 * (f.gasket[0] + f.gasket[1]);
        let flex = Flex::new(1, &f.ring, f.bolts, mean);
        let mut bed = Bed::new(f.sheet, V::ZERO, f.gasket[0], f.gasket[1], 24, Some(&flex));
        let (r, thick) = (f.ring, f.ring.thick);
        for p in &mut bed.pieces {
            p.at.y = -0.5 * thick;
        }
        let mass = r.metal.density * PI * (r.outer * r.outer - r.inner * r.inner) * thick;
        let along = 0.5 * mass * (r.outer * r.outer + r.inner * r.inner);
        let inertia = V::new(0.5 * along, along, 0.5 * along);
        let plate = Part::new(
            V::Y * (f.sheet.thick + 0.5 * thick),
            Q::IDENTITY,
            Mass::Own(mass, inertia),
        );
        Self::new(plate, Some(flex), Law::Bed(bed))
    }
    fn bolts(&mut self, f: &Flange, above: f64) {
        let thick = f.ring.thick;
        for i in 0..f.bolts {
            let (angle, at) = hole(i, f.bolts, f.circle);
            let top = at + V::Y * 0.5 * thick;
            self.bolt(&f.joint, angle, top, above, f.stands, thick);
        }
    }
    /// The lower flange below the lip. Nothing but contacts and the bolts acts
    /// on it.
    fn ring(&mut self, f: &Flange, lap: &Lap) {
        let (r, half) = (f.ring, 0.5 * f.ring.thick);
        let (inner, outer) = (lap.bore, r.outer);
        let shank = PI / 4. * f.joint.size.d.powi(2) * (f.joint.grip + f.stands);
        let steel = r.metal.density;
        let mass = steel * PI * (outer * outer - inner * inner) * r.thick;
        let bolts = steel * shank * f.bolts as f64;
        let along = 0.5 * mass * (outer * outer + inner * inner) + bolts * f.circle * f.circle;
        let across = 0.5 * along + bolts * (0.5 * f.joint.grip).powi(2);
        let place = V::NEG_Y * (lap.lip + half);
        let own = Mass::Own(mass + bolts, V::new(across, along, across));
        let ring = self.all.add(Part::new(place, Q::IDENTITY, own));
        self.foot = ring;
        let round = |radius: f64, y: f64, n: usize| {
            (0..n).map(move |i| {
                let (sin, cos) = (TAU * i as f64 / n as f64).sin_cos();
                V::new(radius * sin, y, radius * cos)
            })
        };
        let face = |at: V, up: V, points: Vec<V>, stiff: f64| Face {
            at,
            up,
            radius: 0.,
            cone: (1., 0.),
            pile: Pile::new(points, stiff, 0.15),
            tall: [f64::NEG_INFINITY, f64::INFINITY],
            rub: 0.15,
            shank: None,
        };
        // It presses on the lip from below, ...
        let [a, b] = [inner, f.gasket[1]];
        let far = |share: f64| a + share * (b - a);
        let points: Vec<_> = round(far(0.2), half, 12)
            .chain(round(far(0.9), half, 12))
            .collect();
        let stiff = STEEL * PI * (b * b - a * a) / half / points.len() as f64;
        let under = face(V::NEG_Y * lap.lip, V::NEG_Y, points, stiff);
        self.all.link(ring, self.base, Law::Face(under));
        // ... slides on the pipe, ...
        let points = round(inner, half, 12).chain(round(inner, -half, 12));
        let mut pipe = face(V::ZERO, V::Y, points.collect(), 1e7);
        (pipe.radius, pipe.cone) = (lap.pipe, (0., -1.));
        self.all.link(ring, self.base, Law::Face(pipe));
        // ... and falls on what stands in its way.
        let (radius, high) = lap.stop;
        let points = round(radius, high, 4).collect();
        let stop = face(V::NEG_Y * half, V::NEG_Y, points, 1e7);
        self.all.link(self.base, ring, Law::Face(stop));
        // As stiff as an arm, and no stronger.
        let mut arm = Hold::new(place, Q::IDENTITY, V::new(2e3, 4e3, 2e3), [20., 60.]);
        (arm.most, arm.damps) = ([crate::bolts::tool::ARM, 20.], 0.02);
        let arm = self.all.link(ring, self.hand, Law::Hold(arm));
        self.all.links[arm].off = true;
        (self.lifts, self.high) = (Some(arm), place.y);
    }
    /// How far the ring hangs below its place under the lip, m.
    pub fn sunk(&self) -> f64 {
        if self.foot == self.base {
            return 0.;
        }
        let [base, ring] = [self.base, self.foot].map(|i| &self.all.parts[i]);
        self.high - base.own(ring.at).y
    }
    /// A hand lifts the ring by this speed at most, m/s, and holds it under the
    /// lip, or lets go.
    pub fn lift(&mut self, speed: Option<f64>, dt: f64) {
        let Some(link) = self.lifts else { return };
        let now = self.high - self.sunk();
        let was = self.all.links[link].off;
        if was && speed.is_none() {
            return;
        }
        self.calm = 0.;
        if was {
            // One spring for a nut that stands still holds a tilt, too. A loose nut
            // does not, and it would keep the hand from raising the ring.
            (0..self.nuts.len()).for_each(|i| self.wake(i));
        }
        self.all.links[link].off = speed.is_none();
        // It bears the weight, too.
        let ring = &mut self.all.parts[self.foot];
        let bears = if speed.is_some() { ring.weight() } else { 0. };
        ring.force = six(-self.all.gravity * bears, V::ZERO);
        let (Law::Hold(arm), Some(speed)) = (&mut self.all.links[link].law, speed) else {
            return;
        };
        let from = if was { now } else { arm.at.y };
        // The hand does not run ahead of what it lifts.
        let next = (from + speed * dt).min(now + 0.04).min(self.high + 5e-4);
        arm.at = V::Y * next;
    }
    pub fn is_lifted(&self) -> bool {
        self.lifts.is_some_and(|l| !self.all.links[l].off)
    }
    /// The wheel stands on its spigot and touches the face.
    pub fn wheel(w: &Hub) -> Self {
        let own = |at: V| at - V::Y * w.out;
        let ring = |r: f64, y: f64| {
            (0..12).map(move |i| {
                let (sin, cos) = (f64::from(i) * PI / 6.).sin_cos();
                V::new(r * sin, y, r * cos)
            })
        };
        let [inner, outer] = w.face;
        let far = |share: f64| inner + share * (outer - inner);
        let points = ring(far(0.2), 0.).chain(ring(far(0.9), 0.)).map(own);
        // The cones under the nuts already have the give of the clamped metal.
        // What is left is that of a disc as thick as half of the grip.
        let stiff = STEEL * PI * (outer * outer - inner * inner) / (0.5 * w.joint.grip);
        let face = |points: Vec<V>, stiff: f64, cone, radius, tall| {
            let stiff = stiff / points.len() as f64;
            Law::Face(Face {
                at: V::ZERO,
                up: V::Y,
                radius,
                cone,
                pile: Pile::new(points, stiff, 0.15),
                tall,
                rub: 0.15,
                shank: None,
            })
        };
        let any = [f64::NEG_INFINITY, f64::INFINITY];
        let flat = face(points.collect(), stiff, (1., 0.), 0., any);
        let [across, along] = w.inertia;
        let mass = Mass::Own(w.wheel, V::new(across, along, across));
        let wheel = Part::new(V::Y * w.out, Q::IDENTITY, mass);
        let mut out = Self::new(wheel, None, flat);
        let bore = ring(inner + w.play, 0.).chain(ring(inner + w.play, 0.5 * w.spigot));
        let peg = face(
            bore.map(own).collect(),
            STEEL * w.spigot,
            (0., -1.),
            inner,
            [f64::NEG_INFINITY, w.spigot],
        );
        out.all.link(out.plate, out.base, peg);
        for i in 0..w.bolts {
            let (angle, at) = hole(i, w.bolts, w.circle);
            let at = own(at + V::Y * w.joint.grip);
            out.bolt(&w.joint, angle, at, 1e-3, w.stands, w.joint.grip);
        }
        out
    }

    /// Whether this nut has contacts now.
    pub fn is_awake(&self, i: usize) -> bool {
        !self.all.parts[self.nuts[i].bolt.nut].off
    }
    /// Nothing moves, and a step costs nothing.
    pub fn is_asleep(&self) -> bool {
        self.calm >= ALL_REST
    }
    /// Something has moved it.
    pub fn stir(&mut self) {
        self.calm = 0.;
    }
    /// Sum of mass times place, and mass, of all that has contacts now, the
    /// tools aside.
    pub(crate) fn weight(&self) -> (V, f64) {
        let tools = match &self.held {
            Some(held) if !held.is_fingers(held.nut) => held.part,
            _ => self.all.parts.len(),
        };
        let own = self.all.parts[..tools].iter().filter(|p| !p.off);
        own.fold((V::ZERO, 0.), |(sum, all), p| {
            (sum + p.at * p.weight(), all + p.weight())
        })
    }
    /// How fast a nut turns on its bolt, rad/s.
    pub fn spin(&self, i: usize) -> f64 {
        if !self.is_awake(i) {
            return 0.;
        }
        let [nut, base] = [self.nuts[i].bolt.nut, self.foot].map(|p| &self.all.parts[p]);
        (base.turn * V::Y).dot(nut.spin() - base.spin())
    }
    /// Pull of a bolt, N.
    pub fn tension(&self, i: usize) -> f64 {
        let nut = &self.nuts[i];
        if nut.gone {
            0.
        } else if self.is_awake(i) {
            self.all.shank(&nut.bolt).tension()
        } else {
            self.spring(i).pull
        }
    }
    pub fn tensions(&self) -> Vec<f64> {
        (0..self.nuts.len()).map(|i| self.tension(i)).collect()
    }
    fn spring(&self, i: usize) -> &Still {
        match &self.all.links[self.nuts[i].still].law {
            Law::Still(s) => s,
            _ => unreachable!("a nut keeps its spring there"),
        }
    }
    pub fn gasket(&self) -> Option<&Bed> {
        match &self.all.links[self.bed].law {
            Law::Bed(b) => Some(b),
            _ => None,
        }
    }
    /// Place and turn of the nut, awake or not.
    pub fn nut(&self, i: usize) -> (V, Q) {
        self.sitting(i)[0]
    }
    /// Place and turn of the end of the bolt.
    pub fn end(&self, i: usize) -> (V, Q) {
        self.sitting(i)[1]
    }
    fn sitting(&self, i: usize) -> [(V, Q); 2] {
        let nut = &self.nuts[i];
        let (b, sits) = (nut.bolt, &nut.sits);
        if self.is_awake(i) {
            return [b.nut, b.tip].map(|p| (self.all.parts[p].at, self.all.parts[p].turn));
        }
        if nut.gone {
            // The bolt alone, wherever what it is fixed in lies.
            let (foot, shank) = (&self.all.parts[self.foot], self.all.shank(&b));
            let end = foot.place(shank.end + V::Y * shank.set[0]);
            return [(end, foot.turn * Q::from_rotation_y(shank.set[1])); 2];
        }
        let ((at, turn), pull) = (sits.bolt, self.spring(i).pull);
        if pull <= 0. || sits.pull <= 0. {
            // The nut goes with its bolt. If anything pulls, the plate came up
            // to it since it was left.
            let (base, shank) = (&self.all.parts[self.foot], self.all.shank(&b));
            let stretch = shank.set[0] + pull / shank.stiff[1][1];
            let end = base.place(shank.end + V::Y * stretch);
            let round = base.turn * Q::from_rotation_y(shank.set[1]);
            return [(end + round * at, round * turn), (end, round)];
        }
        // It sits in its seat, and with more pull all of it lies deeper.
        let (plate, more) = (&self.all.parts[self.plate], pull - sits.pull);
        let sinks = self.all.lift(b.seat) - sits.lift - more * sits.give[0];
        let place = plate.place(sits.seat.0 + V::Y * sinks);
        let round = plate.turn * sits.seat.1;
        let tip = round * turn.conjugate();
        let end = place - tip * (at + V::Y * more * sits.give[1]);
        [(place, round), (end, tip)]
    }

    /// Somebody turns nut `i` at this speed, rad/s, with no more than this
    /// torque, or lets go.
    pub fn turn(&mut self, i: usize, how: Option<(f64, f64)>) {
        if how.is_some() {
            self.wake(i);
        }
        let bolt = self.nuts[i].bolt;
        self.all.turn(&bolt, how);
    }
    /// The friction of all threads and faces below the nuts from now on.
    pub fn rubs(&mut self, rub: f64) {
        for i in 0..self.nuts.len() {
            if self.nuts[i].joint.rub == [rub; 2] {
                continue;
            }
            self.nuts[i].joint.rub = [rub; 2];
            let b = self.nuts[i].bolt;
            self.all.thread_mut(&b).pile.rub = rub;
            let seat = self.all.seat_mut(&b);
            (seat.rub, seat.pile.rub) = (rub, rub);
            // What held it before may not hold it now.
            self.wake(i);
        }
    }
    /// Contacts for this nut again, with the pull that is in the bolt.
    pub fn wake(&mut self, i: usize) {
        self.calm = 0.;
        self.nuts[i].calm = 0.;
        if self.is_awake(i) || self.nuts[i].gone {
            return;
        }
        let (b, still) = (self.nuts[i].bolt, self.nuts[i].still);
        let share = self.spring(i).pull / self.nuts[i].sits.pull.max(f64::MIN_POSITIVE);
        let sitting = self.sitting(i);
        let all = &mut self.all;
        for link in [b.shank, b.thread, b.seat] {
            all.links[link].off = false;
        }
        all.links[still].off = true;
        let base = all.parts[self.foot].twist();
        for (part, (at, turn)) in [b.nut, b.tip].into_iter().zip(sitting) {
            let p = &mut all.parts[part];
            (p.at, p.turn, p.off) = (at, turn, false);
            p.set(speed_at(&base, at), last(&base));
        }
        // Friction that the smaller pull no longer holds is gone.
        let share = share.min(1.);
        let seat = &mut all.seat_mut(&b).pile;
        seat.points.iter_mut().for_each(|p| p.ease(share));
        let thread = &mut all.thread_mut(&b).pile;
        thread.points.iter_mut().for_each(|p| p.ease(share));
        self.nuts[i].last = self.angle(i);
    }
    /// The nut stands still, so one spring can hold what its contacts hold.
    fn settle(&mut self, i: usize) {
        let (all, b, still) = (&mut self.all, self.nuts[i].bolt, self.nuts[i].still);
        let (base, plate) = (all.parts[self.foot], all.parts[self.plate]);
        let (nut, tip) = (all.parts[b.nut], all.parts[b.tip]);
        let lift = all.lift(b.seat);
        let grip = all.seat(&b).at;
        let place = plate.place(grip);
        let force = all.links[b.seat].force.map(|x| -x);
        let turn = last(&force) - place.cross(first(&force));
        let back = base.turn.conjugate();
        let shank = all.shank(&b);
        // Bolt, teeth and seat one behind the other. A seat without a load has
        // no stiffness yet, and none is needed: without a pull nothing acts.
        let up = base.turn * V::Y;
        let soft = [&all.seat(&b).pile, &all.thread(&b).pile].map(|p| 1. / p.hard(up));
        let give = 1. / shank.stiff[1][1] + soft[0] + soft[1];
        let mut stiff = shank.stiff;
        stiff[1][1] = if give.is_finite() { 1. / give } else { 0. };
        let mut at = Still::place(&plate, &base, grip, lift);
        let (sin, cos) = self.nuts[i].joint.slant();
        let rub = all.seat(&b).pile.rub;
        let mut now = six(back * first(&force), back * turn);
        if stiff[1][1] == 0. {
            // The plate can come up to where the nut is. On a rigid plate
            // (e.g. a wheel hub with conical nuts), an unloaded nut holds no
            // bending moment; keeping `shank.stiff` tilt terms would load
            // loose nuts during tightening and snap the plate when woken.
            let joint = &self.nuts[i].joint;
            let seat = base.own(nut.at).y - 0.5 * joint.height;
            if all.flex.is_none() {
                for k in [3, 5] {
                    stiff[k] = [0.; 6];
                    for row in &mut stiff {
                        row[k] = 0.;
                    }
                }
            }
            stiff[1][1] = 1. / (1. / shank.stiff[1][1] + 1. / joint.plates());
            (at[1], now) = (seat, [0.; 6]);
        }
        let mut held = Still::default();
        (held.grip, held.force, held.at, held.stiff) = (grip, now, at, stiff);
        let side = (cos + rub * sin) / (sin - rub * cos).max(0.1);
        held.holds = [side, self.nuts[i].joint.seat_arm()];
        (held.pull, held.twist, held.share) = ((-now[1]).max(0.), -now[4], 1.);
        self.nuts[i].sits = Sits {
            bolt: (tip.own(nut.at), tip.turn.conjugate() * nut.turn),
            seat: (plate.own(nut.at), plate.turn.conjugate() * nut.turn),
            pull: held.pull,
            lift,
            give: if held.pull > 0. { soft } else { [0.; 2] },
        };
        all.links[still].law = Law::Still(held);
        all.links[still].off = false;
        for link in [b.shank, b.thread, b.seat] {
            all.links[link].off = true;
        }
        for part in [b.nut, b.tip] {
            all.parts[part].off = true;
        }
    }
    /// Puts a nut on the end of bolt `i`, for fingers to start it. A bolt that
    /// broke is a new one. The nut that was there is gone.
    pub fn fit(&mut self, i: usize) {
        if self.is_bare() {
            return;
        }
        if self.held.as_ref().is_some_and(|h| h.nut == i) {
            self.leave();
        }
        if !self.nuts[i].gone {
            self.wake(i);
            self.take_off(i);
        }
        self.all.links[self.nuts[i].peg].off = false;
        let (b, joint) = (self.nuts[i].bolt, self.nuts[i].joint);
        let all = &mut self.all;
        let end = all.thread(&b).end;
        if all.shank(&b).metal.is_some_and(|m| m.broken()) {
            let mut shank = joint.shank();
            shank.end = all.shank(&b).end;
            all.links[b.shank].law = Law::Shank(shank);
        }
        let mut seat = joint.seat(all.seat(&b).at);
        seat.shank = Some(b.shank);
        all.links[b.seat].law = Law::Face(seat);
        let mut thread = joint.engaged();
        thread.end = end;
        all.links[b.thread].law = Law::Thread(thread);
        for link in [b.shank, b.thread, b.seat] {
            all.links[link].off = false;
        }
        let base = all.parts[self.foot];
        let shank = all.shank(&b);
        let round = base.turn * Q::from_rotation_y(shank.set[1]);
        let tip = base.place(shank.end + V::Y * shank.set[0]);
        let nut = tip + round * V::Y * (end + 0.5 * joint.height + 0.2e-3);
        for (part, at) in [(b.tip, tip), (b.nut, nut)] {
            let p = &mut all.parts[part];
            (p.at, p.turn, p.off, p.force) = (at, round, false, [0.; 6]);
            p.set(speed_at(&base.twist(), at), base.spin());
        }
        let nut = &mut self.nuts[i];
        nut.outline = Hex::outline(joint.flats, joint.height);
        nut.worn = 0.;
        (nut.gone, nut.turned, nut.calm) = (false, 0., 0.);
        self.nuts[i].last = self.angle(i);
        self.calm = 0.;
    }
    /// Whether an awake nut is past the last thread, or on a broken bolt.
    fn is_off(&self, i: usize) -> bool {
        let (nut, all) = (&self.nuts[i], &self.all);
        let own = all.parts[nut.bolt.tip].own(all.parts[nut.bolt.nut].at);
        let end = all.thread(&nut.bolt).end + 0.5 * nut.joint.height;
        // Fingers may hold it a little above the end.
        let fingers = self.held.as_ref().is_some_and(|h| h.is_fingers(i));
        let far = if fingers { 0.5 * nut.joint.size.d } else { 0. };
        own.y > end + far + 0.3e-3
            || own.x.hypot(own.z) > 0.5 * nut.joint.size.d
            || all.shank(&nut.bolt).metal.is_some_and(|m| m.broken())
    }
    /// It is no longer part of this. Returns it as it moves now.
    fn take_off(&mut self, i: usize) -> Loose {
        let b = self.nuts[i].bolt;
        let stub = self.all.shank(&b).metal.is_some_and(|m| m.broken());
        let mut part = self.all.parts[b.nut];
        part.force = [0.; 6];
        if stub {
            let tip = &self.all.parts[b.tip];
            if let (Mass::Own(mass, about), Mass::Own(more, _)) = (&mut part.mass, tip.mass) {
                *mass += more;
                *about *= *mass / (*mass - more);
            }
            (0..6).for_each(|k| part.momentum[k] += tip.momentum[k]);
        }
        for link in [b.shank, b.thread, b.seat, b.turn, self.nuts[i].still] {
            self.all.links[link].off = true;
        }
        for part in [b.nut, b.tip] {
            self.all.parts[part].off = true;
        }
        self.nuts[i].gone = true;
        self.all.links[self.nuts[i].peg].off = stub || self.is_bare();
        Loose {
            nut: Some(i),
            stub,
            held: false,
            part,
        }
    }
    /// The plate has left.
    pub fn is_bare(&self) -> bool {
        self.all.parts[self.plate].off
    }
    /// The plate goes once no nut holds it and it is past the last bolt.
    fn let_go(&mut self) {
        let (base, plate) = (self.all.parts[self.base], self.all.parts[self.plate]);
        let far = base.own(plate.at).y - self.start.0.at.y;
        // With the bolts down there, it only has to come off the gasket.
        let high = (self.start.1 - self.sunk()).max(2e-3);
        if self.is_bare() || far < high || self.nuts.iter().any(|n| !n.gone) {
            return;
        }
        for link in &mut self.all.links {
            link.off |= link.on == self.plate || link.from == self.plate;
        }
        self.all.parts[self.plate].off = true;
        self.loose.push(Loose {
            nut: None,
            stub: false,
            held: false,
            part: plate,
        });
    }
    /// The plate is back on its base, without nuts.
    pub fn mount(&mut self) {
        if !self.is_bare() {
            return;
        }
        let base = self.all.parts[self.base];
        let plate = &mut self.all.parts[self.plate];
        *plate = self.start.0;
        (plate.at, plate.turn) = (base.place(plate.at), base.turn * plate.turn);
        plate.set(speed_at(&base.twist(), plate.at), base.spin());
        if let Some(flex) = &mut self.all.flex {
            flex.now.fill([0.; 6]);
            flex.speed.fill([0.; 6]);
        }
        let seats: Vec<_> = self.nuts.iter().map(|n| n.bolt.seat).collect();
        let stills = self.nuts.iter().map(|n| n.still);
        let not: Vec<_> = seats.into_iter().chain(stills).collect();
        for (i, link) in self.all.links.iter_mut().enumerate() {
            if link.on == self.plate && !not.contains(&i) {
                link.off = false;
                if let Law::Face(face) = &mut link.law {
                    face.pile.points.iter_mut().for_each(Point::leave);
                }
            }
        }
        self.calm = 0.;
    }
    /// Angle of the nut about its bolt, seen from the base.
    fn angle(&self, i: usize) -> f64 {
        let base = self.all.parts[self.foot].turn;
        let x = base.conjugate() * (self.all.parts[self.nuts[i].bolt.nut].turn * V::Z);
        x.x.atan2(x.z)
    }
    /// Whether a hand or a tool is on the nut.
    fn is_held(&self, i: usize) -> bool {
        let nut = self.nuts[i].bolt.nut;
        self.all.links.iter().any(|l| {
            !l.off
                && (l.on == nut || l.from == nut)
                && matches!(l.law, Law::Hold(_) | Law::Turn(_) | Law::Hex(_))
        })
    }
    /// A force on the plate from outside about its centre, N and N m.
    pub fn load(&mut self, force: Six) {
        self.all.parts[self.plate].force = force;
        self.calm = 0.;
    }

    /// Goes on by any span, in as many steps as it needs.
    pub fn step(&mut self, span: f64) {
        self.step_budget(span, usize::MAX);
    }
    /// Goes on by up to `span`, stopping before starting a new substep once
    /// `self.all.cost >= stop`. Returns how much time was advanced.
    pub(crate) fn step_budget(&mut self, span: f64, stop: usize) -> f64 {
        let n = steps_in(span);
        let h = span / n as f64;
        let mut done = 0.;
        for _ in 0..n {
            let got = self.advance(h, stop);
            done += got;
            if got + 1e-12 < h || self.all.cost >= stop {
                break;
            }
        }
        if done + 1e-12 >= span { span } else { done }
    }
    fn advance(&mut self, h: f64, stop: usize) -> f64 {
        if self.is_asleep() {
            return h;
        }
        if !self.all.pending.is_empty() {
            let done = self.all.drain(stop);
            if self.all.pending.is_empty() {
                self.trigger();
                self.settle_after(done);
            }
            return done;
        }
        self.follow();
        let (mut left, mut done) = (h, 0.);
        while left > 1e-12 {
            let now = self.stride().min(left);
            let got = self.all.step_budget(now, stop);
            done += got;
            left -= got;
            if self.all.pending.is_empty() {
                self.trigger();
            }
            if !self.all.pending.is_empty() || self.all.cost >= stop {
                break;
            }
        }
        if left <= 1e-12 && self.all.pending.is_empty() {
            done = h;
        }
        if done > 0. {
            self.settle_after(done);
        }
        done
    }
    fn settle_after(&mut self, done: f64) {
        self.let_go();
        let base = self.all.parts[self.base].twist();
        let moves = |p: &Part| {
            let twist = p.twist();
            let past: Six = std::array::from_fn(|i| twist[i] - base[i]);
            speed_at(&past, p.at)
                .length()
                .max(0.01 * last(&past).length())
                > MOVES
        };
        let mut calm = self.is_bare() || !moves(&self.all.parts[self.plate]);
        calm &= self.foot == self.base || !moves(&self.all.parts[self.foot]);
        for i in 0..self.nuts.len() {
            if self.nuts[i].gone {
                continue;
            }
            if self.is_awake(i) {
                if self.is_off(i) {
                    // Nothing is left to hold on to.
                    let held = self.held.as_ref().is_some_and(|h| h.nut == i);
                    if held {
                        self.leave();
                    }
                    let mut loose = self.take_off(i);
                    loose.held = held;
                    self.loose.push(loose);
                    calm = false;
                    continue;
                }
                let now = self.angle(i);
                let nut = &mut self.nuts[i];
                nut.turned += (now - nut.last + PI).rem_euclid(TAU) - PI;
                nut.last = now;
                let still = !moves(&self.all.parts[nut.bolt.nut]);
                nut.calm = if still { nut.calm + done } else { 0. };
                calm &= still;
                if nut.calm >= NUT_RESTS && !self.is_held(i) {
                    self.settle(i);
                }
            } else {
                let held = self.spring(i);
                // A nut without a pull lets the plate slide below it.
                if held.share < 1. && held.pull > 100. {
                    self.wake(i);
                    calm = false;
                }
            }
        }
        calm &= !(0..self.nuts.len()).any(|i| self.is_awake(i));
        self.calm = if calm { self.calm + done } else { 0. };
    }
}
