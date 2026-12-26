//! A bench that a player can work at: which nut, which tool, how hard. It is a
//! system in the graph of a world, and what comes off it is thrown into that
//! world. It knows no key, no window and no renderer.
use crate::assembly::{Assembly, Loose};
use crate::carry::Carried;
use crate::mesh::worn;
use crate::part::{Mass, last, six, speed_at};
use crate::scene::{Exhibit, Thing};
use crate::tool::{ARM, HAND, Tool, fingers};
use glam::{DQuat as Q, DVec3 as V};
use oxel_bodies::{Bodies, Pose, Solid};
use oxel_ground::{Domain, Location};
use oxel_systems::{Body, Io, Keep, Next, Port, Slot, Span, Step, Tape};
use std::f64::consts::{PI, TAU};
use std::sync::{Arc, Mutex};

/// What the player wants. Hand it over before every tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hands {
    /// 1 tightens, -1 loosens, and less is a slower finger on the trigger or a
    /// weaker arm.
    pub turn: f64,
    /// Both arms.
    pub hard: bool,
    /// How far fingers lean the nut, rad, about two axes across the bolt.
    pub lean: [f64; 2],
    /// Pull the plate off, once all nuts are gone.
    pub pull: bool,
    /// These count for one tick. The nut so many places further round, the tool
    /// so many places further in the box, and: put a nut on the bolt that has
    /// none, or the plate on its base.
    pub next: i32,
    pub tool: i32,
    pub put: bool,
}

/// The work on one bench. It lives in a port of the world.
pub struct Bench {
    pub kind: Exhibit,
    pub on: Carried,
    pub nut: usize,
    pub tool: usize,
    hands: Hands,
    /// Force of the arm now, N. It takes a while to pull hard.
    force: f64,
    /// Where the handle was when this stroke began, and how long the spanner is
    /// still off the nut on its way back, s.
    from: f64,
    back: f64,
    /// Since when nobody has done anything, s.
    idle: f64,
    /// Most torque of this pull, N m, for the reading.
    most: f64,
}
/// The spanner goes back after this much of a turn, and takes this long.
const STROKE: f64 = PI / 3.;
const BACK: f64 = 0.35;
/// An arm needs this long to pull as hard as it can, s.
const SWELL: f64 = 1.5;
/// A tool stays on the nut for this long after the last push, s.
const LINGER: f64 = 1.;
/// So fast do hands lift a plate, m/s. The engine for loose bodies presses out
/// about 2 mm a tick, and nuts that lie on the plate have to keep up.
const LIFT: f64 = 0.1;
/// They put it right within about this long, s.
const STEADY: f64 = 0.06;
/// A push of fingers along the bolt, N.
const PRESS: f64 = 5.;

impl Keep for Bench {
    fn keep(&mut self, tape: &mut Tape) {
        tape.refuse("the bench of a Domain cannot be saved yet");
    }
}
impl Bench {
    fn new(kind: Exhibit, on: Carried) -> Self {
        Self {
            kind,
            on,
            nut: 0,
            tool: 1,
            hands: Hands::default(),
            force: 0.,
            from: 0.,
            back: 0.,
            idle: 0.,
            most: 0.,
        }
    }
    fn held(&self) -> Tool {
        self.kind.tools()[self.tool].1
    }
    /// Angle of the tool about the bolt, from +Z to +X of the assembly.
    fn angle(&self) -> Option<f64> {
        let all = &self.on.all;
        let way = all.all.parts[all.tool()?.part].turn * V::Z;
        Some(way.x.atan2(way.z))
    }
    /// The hands do their part of a tick.
    fn work(&mut self, dt: f64) {
        let Hands {
            turn, lean, hard, ..
        } = self.hands;
        let (i, tool, home) = (self.nut, self.held(), self.kind.stroke());
        let bare = self.on.all.is_bare() || self.on.all.nuts[i].gone;
        if turn == 0. || bare {
            (self.force, self.idle) = (0., self.idle + dt);
            let all = &mut self.on.all;
            all.push(0., HAND);
            all.squeeze(0.);
            if self.idle > LINGER || bare {
                all.leave();
            }
            return;
        }
        self.idle = 0.;
        if self.back > 0. {
            self.back -= dt;
            return;
        }
        // The first half of the stroke lies before the handle's best place.
        let start = home + 0.5 * STROKE * turn.signum();
        let all = &mut self.on.all;
        if all.tool().is_none_or(|t| t.nut != i) {
            all.take(tool, i, start);
            (self.force, self.most) = (0., 0.);
            self.from = self.angle().unwrap_or(0.);
        }
        let all = &mut self.on.all;
        match tool {
            Tool::Fingers => {
                all.press(
                    if turn > 0. { PRESS } else { -0.2 * PRESS },
                    V::new(lean[0], 0., lean[1]),
                );
                all.squeeze(-turn);
            }
            Tool::Driver(_) => all.squeeze(-turn),
            Tool::Spanner(_) => {
                let most = ARM * if hard { 2. } else { 1. };
                self.force = (self.force + most * dt / SWELL).min(most * turn.abs());
                all.push(-self.force * turn.signum(), HAND);
                let gone = self.angle().unwrap_or(self.from) - self.from;
                let gone = (gone + PI).rem_euclid(TAU) - PI;
                if gone.abs() > STROKE {
                    self.on.all.leave();
                    (self.back, self.force) = (BACK, 0.);
                }
            }
        }
        self.most = self.most.max(self.on.all.torque().abs());
    }
    /// Nobody does anything, and nothing moves.
    fn rests(&self) -> bool {
        let none = Hands {
            lean: self.hands.lean,
            hard: self.hands.hard,
            ..Hands::default()
        };
        self.hands == none && self.on.all.is_asleep() && self.on.all.tool().is_none()
    }
    /// Nuts that are on their bolts.
    fn nuts(&self) -> usize {
        self.on.all.nuts.iter().filter(|n| !n.gone).count()
    }
    /// Three short facts: the pull of this bolt, the torque, and what comes of
    /// it all.
    pub fn gauges(&self) -> Vec<(&'static str, String)> {
        let all = &self.on.all;
        let pull = all.tension(self.nut);
        let joint = &all.nuts[self.nut].joint;
        let torque = match (self.held(), all.tool()) {
            // What a torque wrench would say, since blows are too short to read.
            (Tool::Driver(_), _) => pull * joint.arms().iter().sum::<f64>(),
            (_, Some(_)) => all.torque().abs(),
            _ => self.most,
        };
        let whole = if all.is_bare() {
            "off".into()
        } else {
            match (self.kind, all.gasket()) {
                (Exhibit::Flange, Some(bed)) => format!("{:.0} bar", tight(bed.weakest()) * 1e-5),
                _ => {
                    let at = all.all.parts[all.plate].at;
                    format!("{:.2} mm", at.x.hypot(at.z) * 1e3)
                }
            }
        };
        vec![
            ("Pull", format!("{:.1} kN", pull.max(0.) * 1e-3 + 0.)),
            ("Torque", format!("{torque:.0} N m")),
            (
                if self.kind == Exhibit::Wheel {
                    "Off centre"
                } else {
                    "Tight to"
                },
                whole,
            ),
        ]
    }
}
/// The pressure up to which a fibre sheet pressed like this stays tight, Pa:
/// it wants to be seated with 11 MPa, and then twice the pressure inside
/// (ASME VIII, appendix 2, compressed fibre, from memory).
fn tight(press: f64) -> f64 {
    if press < 11e6 { 0. } else { 0.5 * press }
}

/// Something to draw: a place in [`crate::scene::shapes`], and where it is.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub shape: usize,
    pub at: Location,
    /// Its axes in the world, x, y, z, w.
    pub turn: [f64; 4],
}

/// A bench in a world.
pub struct Works {
    bench: Port<Bench>,
    bodies: Bodies,
    /// The body that carries it. The system looks at it too.
    stand: Arc<Mutex<Slot>>,
    /// What came off: the body, whether it is the plate, and its shape.
    thrown: Vec<(Slot, bool, usize)>,
    /// Where the stand's body has the plate. What lies on it goes along.
    plate: Option<V>,
    kind: Exhibit,
    /// How often the whole bench was put somewhere. Nothing may be drawn on its
    /// way between the ticks before and after.
    pub placed: u64,
}
/// So many loose nuts lie about at most. The oldest goes first.
const LITTER: usize = 24;

impl Works {
    /// Puts a bench on the ground at `at`, its front towards `heading`, from
    /// +Z towards +X.
    pub fn new(
        world: &mut Domain,
        bodies: &Bodies,
        kind: Exhibit,
        at: Location,
        heading: f64,
    ) -> Self {
        let ports = world.ports();
        let all = kind.build();
        let plate = plate(&all);
        let solid = kind.stand(plate, kind.bolts());
        let seat = kind.seat();
        let own = (seat.0 - V::from_array(solid.centre_of_mass()), seat.1);
        let bench = Bench::new(kind, Carried::new(all, own));
        let name = format!("bench {}", world.graph().systems().len());
        let bench = world.graph_mut().port(name.clone(), "", bench);
        let slot = bodies.add(world, solid, ground(world, at, heading));
        let stand = Arc::new(Mutex::new(slot));
        let (port, seen) = (bench.clone(), stand.clone());
        world.graph_mut().add(name, Step::new(0), move |w| {
            // The arm pushes before the bodies move.
            w.rank(Domain::TOUCH - 1);
            let bench = w.writes(&port);
            let sense = seen.clone();
            let bodies = w.senses(
                &ports.bodies,
                move |all| {
                    all.last(*sense.lock().expect("no holder of the lock panicked"))
                        .map(|b| b[0].twist)
                },
                |was, is| was != is,
            );
            let (gravity, pushes) = (w.reads(&ports.gravity), w.gives(&ports.pushes));
            move |io: &Io, over: Span| {
                let slot = *seen.lock().expect("no holder of the lock panicked");
                let Some(body) = io.read(&bodies).last(slot).map(|b| b[0]) else {
                    return Next::Sleep;
                };
                let mut bench = io.write(&bench);
                bench.work(over.dt());
                bench.haul(over.dt());
                let down = io.read(&gravity).at(body.at, 0., over.from);
                let push = bench.on.step(&body, V::from_array(down), over.dt());
                if let Some(push) = push {
                    io.give(&pushes).give(slot, 0, push, over);
                }
                if bench.rests() {
                    Next::Sleep
                } else {
                    Next::Again
                }
            }
        });
        Self {
            bench,
            bodies: bodies.clone(),
            stand,
            thrown: vec![],
            plate,
            kind,
            placed: 0,
        }
    }
    fn slot(&self) -> Slot {
        *self.stand.lock().expect("no holder of the lock panicked")
    }
    /// The body that carries it.
    pub fn body(&self, world: &Domain) -> Option<Body> {
        self.bodies.state(world, self.slot())
    }
    /// Everything as new, here.
    pub fn place(&mut self, world: &mut Domain, at: Location, heading: f64) {
        self.placed += 1;
        for (slot, ..) in self.thrown.drain(..) {
            self.bodies.remove(world, slot);
        }
        let all = self.kind.build();
        let own = self.bench(world).on.own;
        *world.graph_mut().edit(&self.bench) = Bench::new(self.kind, Carried::new(all, own));
        let pose = ground(world, at, heading);
        self.swap(world, pose, [[0.; 3]; 2]);
    }
    /// The stand gets the weight of what is on it now.
    fn swap(&mut self, world: &mut Domain, pose: Pose, [speed, spin]: [[f64; 3]; 2]) {
        let nuts = {
            let bench = self.bench(world);
            let (plate, nuts) = (plate(&bench.on.all), bench.nuts());
            drop(bench);
            self.plate = plate;
            nuts
        };
        let solid = self.kind.stand(self.plate, nuts);
        let seat = self.kind.seat();
        let own = (seat.0 - V::from_array(solid.centre_of_mass()), seat.1);
        world.graph_mut().edit(&self.bench).on.own = own;
        self.bodies.remove(world, self.slot());
        let slot = self.bodies.throw(world, solid, pose, speed, spin);
        *self.stand.lock().expect("no holder of the lock panicked") = slot;
    }
    pub fn bench<'w>(&'w self, world: &'w Domain) -> impl std::ops::Deref<Target = Bench> + 'w {
        world.graph().look(&self.bench)
    }
    /// Before every tick, also when nobody works here. What came off in the
    /// last one is a body of the world from now on.
    pub fn hands(&mut self, world: &mut Domain, hands: Hands) {
        self.tidy(world);
        let (rests, was) = {
            let bench = self.bench(world);
            (bench.rests(), bench.hands)
        };
        if rests && hands == was {
            return;
        }
        let mut found = None;
        let put = {
            let mut bench = world.graph_mut().edit(&self.bench);
            let bench = &mut *bench;
            bench.hands = hands;
            let nuts = bench.on.all.nuts.len() as i32;
            if hands.next != 0 || hands.tool != 0 {
                bench.on.all.leave();
                (bench.back, bench.force, bench.most) = (0., 0., 0.);
                bench.nut = (bench.nut as i32 + hands.next).rem_euclid(nuts) as usize;
                bench.tool = (bench.tool as i32 + hands.tool).rem_euclid(4) as usize;
            }
            let (all, i) = (&mut bench.on.all, bench.nut);
            let put = hands.put && (all.is_bare() || all.nuts[i].gone);
            if put {
                found = Some(all.is_bare());
                if all.is_bare() {
                    all.mount();
                } else {
                    all.fit(i);
                    // Only fingers start a nut.
                    bench.tool = 0;
                    all.take(Tool::Fingers, i, 0.);
                    bench.idle = -4.;
                }
            }
            put
        };
        if !put {
            return;
        }
        // It is the last one that lies about, so that no other moves up a place.
        let whole = |t: &(Slot, bool, usize)| {
            t.1 == (found == Some(true)) && t.2 != Thing::Torn.shape(self.kind)
        };
        if let Some(k) = self.thrown.iter().rposition(whole) {
            let (slot, ..) = self.thrown.remove(k);
            self.bodies.remove(world, slot);
        }
        self.weigh(world);
    }
    /// The stand is as heavy as what is on it.
    fn weigh(&mut self, world: &mut Domain) {
        let (Some(pose), Some(body)) = (self.bodies.pose(world, self.slot()), self.body(world))
        else {
            return;
        };
        let [a, b, c, d, e, f] = body.twist;
        self.swap(world, pose, [[a, b, c], [d, e, f]]);
    }
    /// Throws what has come off into the world.
    fn tidy(&mut self, world: &mut Domain) {
        let (none, plate) = {
            let all = &self.bench(world).on.all;
            (all.loose.is_empty(), plate(all))
        };
        if none {
            let went = plate.zip(self.plate).map(|(is, was)| is.distance(was));
            if went > Some(1e-3) {
                self.weigh(world);
            }
            return;
        }
        let Some(body) = self.body(world) else { return };
        let loose = std::mem::take(&mut world.graph_mut().edit(&self.bench).on.all.loose);
        for loose in loose {
            let part = loose.part;
            let (thing, (at, turn), [speed, spin]) = {
                let on = &self.bench(world).on;
                let (place, axes) = (on.place(&body, part.at, part.turn), on.base(&body).1);
                let arm = V::from_array(place.0.relative_to(body.at));
                let speed = speed_at(&body.twist, arm) + axes * part.speed();
                let spin = last(&body.twist) + axes * part.spin();
                (self.bench(world).thing(&loose), place, [speed, spin])
            };
            let plate = loose.nut.is_none();
            let solid: Solid = self.kind.loose(plate, part.weight());
            let pose = Pose {
                at,
                turn: turn.to_array(),
            };
            // An engine for crates cannot follow what a driver flings away.
            let spin = spin.clamp_length_max(60.);
            let slot = self
                .bodies
                .throw(world, solid, pose, speed.to_array(), spin.to_array());
            self.thrown.push((slot, plate, thing.shape(self.kind)));
        }
        while self.thrown.iter().filter(|t| !t.1).count() > LITTER {
            let old = self.thrown.iter().position(|t| !t.1).unwrap_or(0);
            let (slot, ..) = self.thrown.remove(old);
            self.bodies.remove(world, slot);
        }
        self.weigh(world);
    }
    /// Everything to draw, after a tick. A thing stays at its place in the list
    /// for as long as it has its shape, so two ticks can be blended by place.
    pub fn pieces(&self, world: &Domain) -> Vec<Piece> {
        let mut out = vec![];
        let mut put = |shape: usize, at: Location, turn: Q| {
            let turn = turn.to_array();
            out.push(Piece { shape, at, turn });
        };
        let (Some(pose), Some(body)) = (self.bodies.pose(world, self.slot()), self.body(world))
        else {
            return out;
        };
        put(
            Thing::Stand.shape(self.kind),
            pose.at,
            Q::from_array(pose.turn),
        );
        let bench = self.bench(world);
        let seen = |(thing, at, turn): (Thing, V, Q)| {
            let (at, turn) = bench.on.place(&body, at, turn);
            (thing.shape(self.kind), at, turn)
        };
        // The plate, then the nuts, on the bench or just off it or lying about.
        let on = bench.things().into_iter().map(&seen);
        let off = |plate: bool| {
            let lie = self.thrown.iter().filter(move |t| t.1 == plate);
            let lie = lie.filter_map(|(slot, _, shape)| {
                let pose = self.bodies.pose(world, *slot)?;
                Some((*shape, pose.at, Q::from_array(pose.turn)))
            });
            let fresh = bench.on.all.loose.iter();
            let fresh = fresh.filter(move |l| l.nut.is_none() == plate);
            lie.chain(fresh.map(|l| seen((bench.thing(l), l.part.at, l.part.turn))))
        };
        let tool = bench.tool_at().map(seen);
        for (shape, at, turn) in off(true).chain(on).chain(off(false)).chain(tool) {
            put(shape, at, turn);
        }
        out
    }
}
/// Middle of the plate, seen from the base, while it is on.
fn plate(all: &Assembly) -> Option<V> {
    let [base, plate] = [all.base, all.plate].map(|i| all.all.parts[i]);
    (!plate.off).then(|| base.own(plate.at))
}
/// Where the stand stands if its middle is there.
fn ground(world: &Domain, at: Location, heading: f64) -> Pose {
    let mut at = at;
    at.local[1] = world.sample(at).height + 1e-3;
    Pose::at(at).turned([0., 1., 0.], heading)
}

impl Bench {
    fn thing(&self, loose: &Loose) -> Thing {
        match loose.nut {
            None => Thing::Plate,
            Some(_) if loose.stub => Thing::Torn,
            Some(i) => self.nut_shape(i),
        }
    }
    fn nut_shape(&self, i: usize) -> Thing {
        let nut = &self.on.all.nuts[i];
        let gone = worn(&nut.joint, &nut.outline);
        Thing::Nut(u8::from(gone > 0.25) + u8::from(gone > 0.75))
    }
    /// The plate and all that is on the bench, in the axes of its base.
    fn things(&self) -> Vec<(Thing, V, Q)> {
        let all = &self.on.all;
        let mut out = vec![];
        if !all.is_bare() {
            let plate = &all.all.parts[all.plate];
            out.push((Thing::Plate, plate.at, plate.turn));
        }
        if self.kind == Exhibit::Flange {
            out.push((Thing::Gasket, V::ZERO, Q::IDENTITY));
        }
        for (i, nut) in all.nuts.iter().enumerate() {
            let angle = TAU * i as f64 / all.nuts.len() as f64;
            let foot = V::new(angle.sin(), 0., angle.cos()) * self.kind.circle();
            let torn = all.all.shank(&nut.bolt).metal.is_some_and(|m| m.broken());
            let thing = if torn { Thing::Stump } else { Thing::Bolt };
            let bolt = (thing, foot, Q::from_rotation_y(angle));
            // The bolt once more keeps the place of a nut that is gone.
            let nut = if nut.gone {
                bolt
            } else {
                let (at, turn) = all.nut(i);
                (self.nut_shape(i), at, turn)
            };
            out.extend([bolt, nut]);
        }
        out
    }
    /// The tool on its nut, or on its way back, or waiting there.
    fn tool_at(&self) -> Option<(Thing, V, Q)> {
        let all = &self.on.all;
        if all.nuts[self.nut].gone || all.is_bare() {
            return None;
        }
        let thing = Thing::Tool(self.tool as u8);
        if let Tool::Fingers = self.held() {
            return None;
        }
        if let Some(held) = all.tool() {
            let part = &all.all.parts[held.part];
            return Some((thing, part.at, part.turn));
        }
        let (at, turn) = all.nut(self.nut);
        let corner = turn * V::Z;
        let corner = corner.x.atan2(corner.z);
        let way = if self.hands.turn < 0. { -1. } else { 1. };
        // While it goes back it is lifted off, and lies there again at the end.
        let share = (self.back / BACK).clamp(0., 1.);
        let home = self.kind.stroke() + way * STROKE * (0.5 - share);
        let sixth = PI / 3.;
        let fits = corner + ((home - corner) / sixth).round() * sixth;
        let angle = if share > 0. { home } else { fits };
        let round = Q::from_rotation_y(angle);
        let high = (PI * share).sin().max(0.) * 1.5 * self.kind.joint().height;
        let far = match self.held() {
            Tool::Spanner(s) => V::Z * 0.35 * s.length,
            _ => V::ZERO,
        };
        Some((thing, at + round * far + V::Y * high, round))
    }
    /// Two hands on the rim take the weight of the plate, hold it level and draw
    /// it off. Left to hang it would cant, and stick on its spigot.
    fn haul(&mut self, dt: f64) {
        let all = &mut self.on.all;
        let free = !all.is_bare() && all.nuts.iter().all(|n| n.gone);
        if !free || !self.hands.pull {
            return;
        }
        let plate = all.all.parts[all.plate];
        let Mass::Own(mass, about) = plate.mass else {
            return;
        };
        let two = 2. * ARM;
        // As if the hands felt what they do within the step, however long.
        let draw = (LIFT - plate.speed().y) * mass / (STEADY + dt);
        let lift = V::Y * draw.clamp(-two, two) - all.all.gravity * mass;
        let level = (plate.turn * V::Y).cross(V::Y) - (2. * STEADY + dt) * plate.spin();
        let level = level * about.x / (STEADY + dt).powi(2);
        let level = level.clamp_length_max(two * self.kind.rim());
        all.load(six(lift, level));
    }
    /// The most that fingers put on this nut, N m.
    pub fn grip(&self) -> f64 {
        fingers(self.kind.joint().flats)
    }
}
