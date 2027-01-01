//! What a player holds: fingers, a spanner, an impact driver. A tool is a body
//! that touches the nut, and a hand can only do so much.
use crate::bolts::assembly::Assembly;
use crate::bolts::contact::Pile;
use crate::bolts::hex::{Dogs, Hex, Jaws};
use crate::bolts::law::{Hold, Law, Post, Posts, Turn};
use crate::bolts::part::{Mass, Part, speed_at};
use crate::bolts::tuning::Machine;
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::{PI, TAU};

/// One arm across a spanner, N. Thirty men reached 39.5 N m, SD 13.3, on one
/// of 241 mm (Mital and Channaveeraiah 1988, as a review quotes it).
pub const ARM: f64 = 165.;
/// How fast a hand moves with it, m/s.
pub const HAND: f64 = 0.4;

/// The most that bare fingers put on a nut, N m. On round knobs of 13 to 25 mm
/// it grows with the width, 15 N for smooth ones and 32 N for knurled ones
/// (Sharp 1962, 45 men). The flats of a nut are taken to lie halfway.
pub fn fingers(flats: f64) -> f64 {
    23. * flats
}
/// How fast they spin it, rad/s: three grips a second (a time standard, not a
/// measurement), of a third of a turn each.
pub const SPIN: f64 = TAU;

/// An open end or a ring on a handle.
#[derive(Clone, Copy, Debug)]
pub struct Spanner {
    /// Width across the jaws, thickness of the head, and whether it is open.
    pub wide: f64,
    pub thick: f64,
    pub open: bool,
    /// From the nut to the hand.
    pub length: f64,
    pub mass: f64,
    /// How far the handle stands off the head.
    pub lift: f64,
}
impl Spanner {
    /// The usual one for a nut this wide across its flats. ISO 691 gives the
    /// opening 0.05 to 0.30 mm of play at 18 mm, and makers give it 12 times
    /// its width as length.
    pub fn new(flats: f64, open: bool) -> Self {
        Self {
            wide: flats + 0.01 * flats,
            thick: if open { 0.36 } else { 0.6 } * flats,
            open,
            length: 11. * flats,
            mass: 0.11 * (flats / 0.018).powi(3),
            lift: 0.,
        }
    }
    /// The same with a cranked handle that stands off by this much.
    pub fn cranked(self, lift: f64) -> Self {
        Self { lift, ..self }
    }
    /// The same with a longer handle, such as a wheel brace.
    pub fn long(self, length: f64) -> Self {
        Self {
            mass: self.mass * length / self.length,
            length,
            ..self
        }
    }
}

/// How long hammer and anvil are busy with one blow, s.
const DWELL: f64 = 1e-3;
/// Share of a no-load blow period spent climbing the ball cam after rebound.
/// Adds a quarter-period so the blow rate under load reaches four fifths
/// (ter Braack & Margolis 2026, Machines 14:213: 32/s under load for 42/s free).
const RECOCK: f64 = 0.25;
/// Rebound catch angle for the ball cam, rad.
const CATCH: f64 = 0.2;

/// An impact driver with a socket on it.
#[derive(Clone, Copy, Debug)]
pub struct Driver {
    pub wide: f64,
    /// Moments of inertia of the hammer, and of anvil and socket, kg m^2.
    pub hammer: f64,
    pub anvil: f64,
    /// Torsion of both dogs, square drive and socket, N m/rad.
    pub stiff: f64,
    /// Blows a second once it strikes. Under load it reaches four fifths.
    pub rate: f64,
    /// Torque at which the cam lets the hammer jump, N m.
    pub jumps: f64,
}
impl Driver {
    /// A cordless one of the 300 N m class on its lowest step, as Makita gives
    /// it for the DTW300: 1800, 2600 or 3400 blows a minute. The anvil is that
    /// of ter Braack and Margolis 2026, Machines 14:213, who assumed it too,
    /// with a socket of 40 g. The torsion is that of a half inch square, 40 mm
    /// long. The hammer is fitted to one reading, the torque that the lowest
    /// step reaches on M12. Where the cam lets go is a guess.
    pub fn new(flats: f64) -> Self {
        Self::configured(1.01 * flats, &Machine::default())
    }
    pub(crate) fn configured(wide: f64, m: &Machine) -> Self {
        Self {
            wide,
            hammer: m.hammer,
            anvil: m.anvil,
            stiff: m.stiff,
            rate: m.blows,
            jumps: m.jumps,
        }
    }
    pub fn at(self, rate: f64) -> Self {
        Self { rate, ..self }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Tool {
    /// Bare fingers on the nut itself.
    Fingers,
    Spanner(Spanner),
    Driver(Driver),
}
impl Tool {
    /// Points on its skin that can run into something, in the axes of its body.
    fn skin(&self, jaws: &Jaws, height: f64) -> Vec<V> {
        let mut out = vec![];
        let mut round = |middle: V, radius: f64, from: usize| {
            out.extend((from..=16 - from).map(|k| {
                let (sin, cos) = (k as f64 * PI / 8.).sin_cos();
                middle + V::new(sin, 0., -cos) * radius
            }));
        };
        match self {
            Self::Fingers => {}
            Self::Spanner(s) => {
                // Nothing is ahead of an open end.
                let from = if s.open { 3 } else { 0 };
                for y in jaws.tall {
                    round(jaws.at + V::Y * y, 0.8 * s.wide, from);
                }
                let steps = (s.length / 0.012) as usize;
                out.extend((2..=steps).flat_map(|k| {
                    let along = k as f64 / steps as f64;
                    let lift = s.lift * (along / 0.2).min(1.);
                    [(-1., -1.), (1., -1.), (-1., 1.), (1., 1.)].map(|(x, y)| {
                        let half = V::new(0.3 * x * s.wide, 0.15 * y * s.wide, 0.);
                        jaws.at + half + V::new(0., lift, along * s.length)
                    })
                }));
            }
            Self::Driver(d) => {
                for y in [-0.5 * height, 2. * height] {
                    round(V::Y * y, 0.72 * d.wide, 0);
                }
            }
        }
        out
    }
}
/// A hand takes out what swings within this time, s.
const STEADY: f64 = 0.02;
/// A tool in a hand, on a nut or on its way.
pub struct Held {
    pub tool: Tool,
    pub nut: usize,
    /// The body that touches the nut, and the hammer.
    pub part: usize,
    pub hammer: Option<usize>,
    hex: usize,
    hold: usize,
    hand: usize,
    dogs: usize,
    /// What it runs into, and the link that knows of it.
    clears: usize,
    /// The hand goes along with the nut, and lets the tool turn about it.
    rides: bool,
    /// Where the trigger is, -1 to 1.
    trigger: f64,
}

impl Held {
    pub(crate) fn is_fingers(&self, i: usize) -> bool {
        self.nut == i && matches!(self.tool, Tool::Fingers)
    }
}

impl Assembly {
    /// Fingers on nut `i`. They keep it over its bolt, but it may slip about
    /// and lean, and they weigh something.
    fn grasp(&mut self, i: usize) {
        self.leave();
        self.wake(i);
        let nut = self.nuts[i].bolt.nut;
        self.weigh(nut, 0.1);
        let shank = self.all.shank(&self.nuts[i].bolt);
        let hold = Hold::new(shank.end, Q::IDENTITY, V::new(300., 0., 300.), [0., 2.]);
        let hold = self.all.link(nut, self.hand, Law::Hold(hold));
        let hand = Law::Turn(Turn::new(
            0.,
            self.fingers[0] * fingers(self.nuts[i].joint.flats),
        ));
        let hand = self.all.link(nut, self.hand, hand);
        self.held = Some(Held {
            tool: Tool::Fingers,
            nut: i,
            part: nut,
            hammer: None,
            hex: hold,
            hold,
            hand,
            dogs: usize::MAX,
            clears: usize::MAX,
            rides: true,
            trigger: 0.,
        });
    }
    /// So much more moves with this part, at the speed that it has.
    fn weigh(&mut self, part: usize, more: f64) {
        let p = &mut self.all.parts[part];
        let (speed, spin) = (p.speed(), p.spin());
        if let Mass::Own(mass, about) = &mut p.mass {
            *mass += more;
            *about += V::splat(1e-4 * more);
        }
        p.set(speed, spin);
    }
    /// Fingers press the nut on, N, or pull with less than nothing, and lean it
    /// by this much about the axes of the base, rad.
    pub fn press(&mut self, force: f64, lean: V) {
        let Some(held) = &self.held else { return };
        if !matches!(held.tool, Tool::Fingers) {
            return;
        }
        let up = self.all.parts[self.base].turn * V::Y;
        self.all.parts[held.part].force = crate::bolts::part::six(up * -force, V::ZERO);
        if let Law::Hold(hold) = &mut self.all.links[held.hold].law {
            hold.turn = Q::from_scaled_axis(lean);
        }
        self.calm = 0.;
    }
    /// The way of a handle closest to `towards`, an angle from +Z to +X about
    /// the bolt, at which a tool fits the flats of nut `i`.
    pub fn fits(&self, i: usize, towards: f64) -> f64 {
        let back = self.all.parts[self.base].turn.conjugate();
        let own = back * (self.nut(i).1 * V::Z);
        let (corner, sixth) = (own.x.atan2(own.z), PI / 3.);
        corner + ((towards - corner) / sixth).round() * sixth
    }
    /// How far nut `i` leans, seen from the base. A flange that hangs on one
    /// last nut hangs askew, and a tool has to lean with it.
    pub fn leans(&self, i: usize) -> Q {
        let back = self.all.parts[self.base].turn.conjugate();
        Q::from_rotation_arc(V::Y, back * (self.nut(i).1 * V::Y))
    }
    /// Puts a tool on nut `i`. Its handle points to `towards`, or as close to
    /// it as the flats allow.
    pub fn take(&mut self, tool: Tool, i: usize, towards: f64) {
        if self.nuts[i].gone {
            return;
        }
        if matches!(tool, Tool::Fingers) {
            return self.grasp(i);
        }
        let at = self.all.parts[self.base].own(self.nut(i).0);
        self.bring(tool, i, at, self.fits(i, towards));
        self.guide(None);
    }
    /// A hand comes with a tool for nut `i`. The middle of its jaws is at `at`
    /// and its handle points to the angle `way`, both seen from the base.
    pub fn bring(&mut self, tool: Tool, i: usize, at: V, way: f64) {
        self.leave();
        if self.nuts[i].gone {
            return;
        }
        self.wake(i);
        let joint = self.nuts[i].joint;
        let base = self.all.parts[self.base];
        let up = base.turn * V::Y;
        let own = at;
        let at = base.place(own);
        let straight = base.turn * Q::from_rotation_y(way);
        let (mut part, jaws) = match tool {
            Tool::Fingers => unreachable!("they are on the nut or nowhere"),
            Tool::Spanner(s) => {
                // Half of its weight is in the head.
                let far = 0.35 * s.length;
                let across = s.mass * (0.3 * s.length).powi(2);
                let inertia = V::new(across, across, 0.02 * across);
                let jaws = Jaws {
                    at: V::Z * -far,
                    wide: s.wide,
                    tall: [-0.5 * s.thick, 0.5 * s.thick],
                    open: s.open.then_some(0.55 * s.wide),
                };
                let place = at + straight * (V::Z * far);
                (Part::new(place, straight, Mass::Own(s.mass, inertia)), jaws)
            }
            Tool::Driver(d) => {
                let jaws = Jaws {
                    at: V::ZERO,
                    wide: d.wide,
                    tall: [-joint.height, joint.height],
                    open: None,
                };
                // The hand feels the whole machine, but only the anvil turns.
                let inertia = V::new(1e-3, d.anvil, 1e-3);
                (Part::new(at, straight, Mass::Own(0.3, inertia)), jaws)
            }
        };
        let twist = base.twist();
        part.set(speed_at(&twist, part.at), base.spin());
        let all = &mut self.all;
        let part = all.add(part);
        let outline = std::mem::take(&mut self.nuts[i].outline);
        let hex = Hex::new(jaws, outline, joint.flats, joint.height, joint.nut);
        let hex = all.link(self.nuts[i].bolt.nut, part, Law::Hex(hex));
        // The hand keeps the head where it wants it, and level.
        let grips =
            |all: &mut crate::bolts::Cluster, part: usize, grip: V, side: f64, level: f64| {
                let turn = Q::from_rotation_y(way);
                let mut hold = Hold::new(own, turn, V::new(side, 2e3, side), [0., level]);
                (hold.grip, hold.damps) = (grip, STEADY);
                all.link(part, self.hand, Law::Hold(hold))
            };
        let hold = grips(all, part, jaws.at, 5e3, 20.);
        let (mut hammer, mut dogs) = (None, usize::MAX);
        let hand = match tool {
            Tool::Fingers => unreachable!("they are on the nut or nowhere"),
            Tool::Spanner(s) => {
                let grip = jaws.at + V::Z * s.length;
                all.link(part, self.hand, Law::Turn(Turn::push(grip, V::X)))
            }
            Tool::Driver(d) => {
                let inertia = V::new(1e-3, d.hammer, 1e-3);
                let mut weight = Part::new(at + up * 0.05, straight, Mass::Own(0.18, inertia));
                weight.set(speed_at(&twist, weight.at), base.spin());
                let weight = all.add(weight);
                hammer = Some(weight);
                grips(all, weight, V::Y * -0.05, 5e4, 200.);
                dogs = all.link(
                    part,
                    weight,
                    Law::Dogs(Dogs::new(1., d.stiff, d.jumps, [d.anvil, d.hammer])),
                );
                all.link(weight, self.hand, Law::Turn(Turn::new(0., 0.)))
            }
        };
        let pile = Pile::new(tool.skin(&jaws, joint.height), 2e5, 0.15);
        let clears = Law::Posts(Posts {
            posts: vec![],
            pile,
        });
        let clears = all.link(part, self.plate, clears);
        self.held = Some(Held {
            tool,
            nut: i,
            part,
            hammer,
            hex,
            hold,
            hand,
            dogs,
            clears,
            rides: false,
            trigger: 0.,
        });
    }
    /// The hand moves the jaws to this place with the handle at this angle,
    /// both seen from the base. With nothing it stays on the nut, and leaves
    /// the angle to whoever pushes the handle.
    pub fn guide(&mut self, to: Option<(V, f64)>) {
        let Some(held) = &mut self.held else { return };
        if matches!(held.tool, Tool::Fingers) {
            return;
        }
        self.calm = 0.;
        held.rides = to.is_none();
        let nut = held.nut;
        let (first, driver) = (held.hold, held.hammer.is_some());
        let leans = self.leans(nut);
        for (k, link) in self.all.links[first..].iter_mut().enumerate() {
            let Law::Hold(hold) = &mut link.law else {
                continue;
            };
            if let Some((at, way)) = to {
                (hold.at, hold.turn) = (at, leans * Q::from_rotation_y(way));
            }
            // A hand turns the head only on its way, and never the hammer.
            let steers = to.is_some() && k == 0;
            hold.twist[0] = match (steers, driver) {
                (false, _) => 0.,
                (true, false) => 40.,
                (true, true) => 0.2,
            };
        }
    }
    /// Where the middle of the jaws is and where the handle points, from the base.
    pub fn jaws(&self) -> Option<(V, f64)> {
        let held = self.held.as_ref()?;
        let Law::Hex(hex) = &self.all.links[held.hex].law else {
            return None;
        };
        let (base, part) = (&self.all.parts[self.base], &self.all.parts[held.part]);
        let way = base.turn.conjugate() * (part.turn * V::Z);
        Some((base.own(part.place(hex.jaws.at)), way.x.atan2(way.z)))
    }
    /// It has run into a neighbour, the pipe or the flange.
    pub fn is_blocked(&self) -> bool {
        let link = self
            .held
            .as_ref()
            .and_then(|h| self.all.links.get(h.clears));
        matches!(link.map(|l| &l.law), Some(Law::Posts(p)) if p.pile.count() > 0)
    }
    /// What stands about nut `i`, in the axes of the plate.
    fn posts(&self, i: usize, out: &mut Vec<Post>) {
        out.clear();
        out.extend(&self.posts);
        let plate = &self.all.parts[self.plate];
        for (k, nut) in self.nuts.iter().enumerate().filter(|(k, _)| *k != i) {
            let joint = &nut.joint;
            let (tip, along) = self.end(k);
            let end = self.all.thread(&nut.bolt).end;
            let shank = self.all.shank(&nut.bolt);
            // The rest of a torn bolt is too short to be in the way.
            if !shank.metal.is_some_and(|m| m.broken()) {
                out.push(Post {
                    top: plate.own(tip + along * V::Y * end),
                    radius: 0.5 * joint.size.d,
                    tall: end + 0.01,
                });
            }
            if !nut.gone {
                let (at, turn) = self.nut(k);
                out.push(Post {
                    top: plate.own(at + turn * V::Y * 0.5 * joint.height),
                    radius: 0.5 * joint.flats,
                    tall: joint.height,
                });
            }
        }
    }
    /// The hand puts the tool away. The nut keeps the marks.
    pub fn leave(&mut self) {
        let Some(held) = self.held.take() else { return };
        if let Law::Hex(hex) = &self.all.links[held.hex].law {
            let nut = &mut self.nuts[held.nut];
            nut.outline = hex.points().collect();
            nut.look();
        }
        if held.is_fingers(held.nut) {
            self.weigh(held.part, -0.1);
            self.all.parts[held.part].force = [0.; 6];
            self.all.links.truncate(held.hex);
            self.calm = 0.;
            return;
        }
        let nut = self.nuts[held.nut].bolt.nut;
        self.all.parts[nut].force = [0.; 6];
        // The tool came last, so nobody else's place changes.
        self.all.links.truncate(held.hex);
        self.all.parts.truncate(held.part);
        self.calm = 0.;
    }
    pub fn tool(&self) -> Option<&Held> {
        self.held.as_ref()
    }
    /// Change the actual moving parts as well as the motor settings.
    /// Their momenta stay the same through an inertia change.
    pub(crate) fn tune_driver(&mut self, to: &Machine) {
        let Some(held) = &mut self.held else { return };
        let Tool::Driver(d) = &mut held.tool else {
            return;
        };
        *d = Driver::configured(d.wide, to);
        let Some(hammer) = held.hammer else { return };
        for (index, spin) in [(held.part, d.anvil), (hammer, d.hammer)] {
            if let Mass::Own(_, moments) = &mut self.all.parts[index].mass {
                moments.y = spin;
            }
        }
        if let Law::Dogs(dogs) = &mut self.all.links[held.dogs].law {
            dogs.tune(d.stiff, d.jumps, [d.anvil, d.hammer]);
        }
    }
    /// The hand pushes the end of the spanner with this force, N, at this
    /// speed at most, m/s. Positive turns the nut from +Z to +X, which loosens
    /// a right-hand thread. No arm is stronger than [`ARM`], but two are.
    pub fn push(&mut self, force: f64, speed: f64) {
        let Some(held) = &self.held else { return };
        self.calm = 0.;
        if let (Tool::Spanner(_), Law::Turn(hand)) = (held.tool, &mut self.all.links[held.hand].law)
        {
            (hand.speed, hand.most) = (speed * force.signum(), force.abs());
        }
    }
    /// Pulls the trigger of the driver, -1 to 1, with the same sign, or turns
    /// the fingers.
    pub fn squeeze(&mut self, how: f64) {
        if let Some(held) = &mut self.held {
            held.trigger = how.clamp(-1., 1.);
            self.calm = 0.;
        }
        if let Some(held) = self.held.as_ref().filter(|h| h.is_fingers(h.nut))
            && let Law::Turn(hand) = &mut self.all.links[held.hand].law
        {
            hand.speed = held.trigger * self.fingers[1];
        }
        self.trigger();
    }
    /// Torque of the tool on its nut about the bolt, N m.
    pub fn torque(&self) -> f64 {
        let Some(held) = &self.held else { return 0. };
        if let (Tool::Fingers, Law::Turn(hand)) = (held.tool, &self.all.links[held.hand].law) {
            return hand.gives;
        }
        let nut = &self.all.parts[self.nuts[held.nut].bolt.nut];
        let force = &self.all.links[held.hex].force;
        let turn = crate::bolts::part::last(force) - nut.at.cross(crate::bolts::part::first(force));
        (nut.turn * V::Y).dot(turn)
    }
    /// Blows of the driver since it was put on.
    pub fn blows(&self) -> u32 {
        let dogs = self.held.as_ref().and_then(|h| self.all.links.get(h.dogs));
        match dogs.map(|l| &l.law) {
            Some(Law::Dogs(d)) => d.blows,
            _ => 0,
        }
    }

    /// Whether the hand turns the tool into a right-hand thread now.
    pub(crate) fn tightens(&self) -> bool {
        let Some(held) = &self.held else { return false };
        match (held.tool, &self.all.links[held.hand].law) {
            (Tool::Driver(_), _) => held.trigger < 0.,
            (_, Law::Turn(hand)) => hand.most > 0. && hand.speed < 0.,
            _ => false,
        }
    }
    /// Whether the hand turns the tool out of a right-hand thread now.
    fn loosens(&self) -> bool {
        let Some(held) = &self.held else { return false };
        match (held.tool, &self.all.links[held.hand].law) {
            (Tool::Driver(_), _) => held.trigger > 0.,
            (_, Law::Turn(hand)) => hand.most > 0. && hand.speed > 0.,
            _ => false,
        }
    }
    /// The hand goes where the nut goes, and its owner walks with the base.
    pub(crate) fn follow(&mut self) {
        let base = self.all.parts[self.base];
        let hand = &mut self.all.parts[self.hand];
        (hand.at, hand.turn, hand.momentum) = (base.at, base.turn, base.twist());
        let Some(held) = &self.held else { return };
        let (first, rides, fingers) = (held.hold, held.rides, matches!(held.tool, Tool::Fingers));
        let (nut, part, clears) = (held.nut, held.part, held.clears);
        if fingers {
            // They are where the bolt is, which may hang in a loose ring.
            let end = self.all.shank(&self.nuts[nut].bolt).end;
            let end = base.own(self.all.parts[self.foot].place(end));
            if let Law::Hold(hold) = &mut self.all.links[first].law {
                hold.at = end;
            }
            return;
        }
        if rides {
            let (at, leans) = (base.own(self.nut(nut).0), self.leans(nut));
            for link in &mut self.all.links[first..] {
                if let Law::Hold(hold) = &mut link.law {
                    (hold.at, hold.turn) = (at, leans);
                }
            }
        }
        if let Law::Posts(law) = &mut self.all.links[clears].law {
            let mut posts = std::mem::take(&mut law.posts);
            self.posts(nut, &mut posts);
            if let Law::Posts(law) = &mut self.all.links[clears].law {
                law.posts = posts;
            }
        }
        // Somebody who turns a nut loose also draws it off. The last thread
        // only lifts it to the end of the bolt.
        let up = base.turn * V::Y * if self.loosens() { self.draw } else { 0. };
        self.all.parts[self.nuts[nut].bolt.nut].force = crate::bolts::part::six(up, V::ZERO);
        // The hand bears the weight, or the tool would hang on the nut.
        let down = self.all.gravity;
        for part in &mut self.all.parts[part..] {
            part.force = crate::bolts::part::six(-down * part.weight(), V::ZERO);
        }
    }
    /// The motor drives the hammer slowly while it pushes, and the spring
    /// throws it once it runs free. How fast follows from the number of blows:
    /// half a turn between two of them, from rest. When it springs back from
    /// the anvil, the ball cam catches it within a few degrees and re-cocks
    /// over [`RECOCK`] of a cycle before releasing it for the next blow.
    pub(crate) fn trigger(&mut self) {
        let Some(held) = &self.held else { return };
        let Tool::Driver(d) = held.tool else { return };
        let how = held.trigger;
        if how == 0. {
            if let Law::Turn(motor) = &mut self.all.links[held.hand].law {
                (motor.speed, motor.most) = (0., 0.);
            }
            return;
        }
        let Law::Dogs(dogs) = &mut self.all.links[held.dogs].law else {
            return;
        };
        let rate = d.rate * how.abs().max(1e-3);
        let flight = (1. / rate - DWELL).max(DWELL);
        let recock = RECOCK / rate;
        dogs.way = how.signum();
        // Hold the rebound brake only for the cam re-cock window. Braking
        // torque `energy / CATCH` stops even a full-speed rebound in a quarter
        // of `recock`, so releasing on elapsed time alone avoids both the
        // asymptotic `0⁻` stall and holding the brake against bench motion.
        let back = dogs.since + 1e-9 < recock;
        let (speed, most) = if !dogs.flies {
            (PI * rate, 1.5 * d.jumps)
        } else if dogs.gap <= 0. {
            (PI * rate, 0.5 * d.jumps)
        } else {
            let fast = TAU / flight;
            let energy = 0.5 * d.hammer * fast * fast;
            if back {
                (0., energy / CATCH)
            } else {
                (1.5 * fast, energy / PI)
            }
        };
        if let Law::Turn(motor) = &mut self.all.links[held.hand].law {
            (motor.speed, motor.most) = (speed * how.signum(), most);
        }
    }
    /// The longest step that sees a blow as it is.
    pub(crate) fn stride(&self) -> f64 {
        let Some(held) = &self.held else {
            return f64::INFINITY;
        };
        let spin = self.all.parts[self.nuts[held.nut].bolt.nut].spin().length();
        // A nut flung free by a blow turns fast enough to overshoot the thread
        // crest in a full step.
        let turn = if self.loosens() && spin > 160. {
            0.3 / spin
        } else {
            f64::INFINITY
        };
        let (Some(hammer), Some(link)) = (held.hammer, self.all.links.get(held.dogs)) else {
            return turn;
        };
        let Law::Dogs(dogs) = &link.law else {
            return turn;
        };
        let (anvil, ham, hand) = (
            &self.all.parts[held.part],
            &self.all.parts[hammer],
            &self.all.parts[self.hand],
        );
        let ham_spin = dogs.way * (ham.turn * V::Y).dot(ham.spin() - hand.spin());
        let accel = match (held.tool, &self.all.links[held.hand].law) {
            (Tool::Driver(d), Law::Turn(motor)) if motor.speed * dogs.way > 0. => {
                let share = ((motor.speed.abs() - ham_spin) / Turn::SOFT).clamp(0., 1.);
                share * motor.most / d.hammer
            }
            _ => 0.,
        };
        let mut step = dogs.wants(anvil, ham, accel).min(turn);
        // Land on the end of cam re-cocking so coarser caller steps do not
        // overshoot the release time and drift the blow rate.
        if let Tool::Driver(d) = held.tool
            && held.trigger != 0.
            && dogs.flies
            && dogs.gap > 0.
        {
            let rate = d.rate * held.trigger.abs().max(1e-3);
            let recock = RECOCK / rate;
            if dogs.since + 1e-9 < recock {
                step = step.min(recock - dogs.since);
            }
        }
        step
    }
}
