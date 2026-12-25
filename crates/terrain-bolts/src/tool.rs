//! What a player holds: fingers, a spanner, an impact driver. A tool is a body
//! that touches the nut, and a hand can only do so much.
use crate::assembly::Assembly;
use crate::hex::{Dogs, Hex, Jaws};
use crate::law::{Hold, Law, Turn};
use crate::part::{Mass, Part};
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
        }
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
        Self {
            wide: 1.01 * flats,
            hammer: 100e-6,
            anvil: 10.5e-6 + 8e-6,
            stiff: 7.2e3,
            rate: 30.,
            jumps: 3.,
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
/// A tool that is on a nut.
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
        let hand = Law::Turn(Turn::new(0., fingers(self.nuts[i].joint.flats)));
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
        self.all.parts[held.part].force = crate::part::six(up * -force, V::ZERO);
        if let Law::Hold(hold) = &mut self.all.links[held.hold].law {
            hold.turn = Q::from_scaled_axis(lean);
        }
        self.calm = 0.;
    }
    /// Puts a tool on nut `i`. Its handle points to `towards`, an angle from +Z
    /// to +X about the bolt, or as close to it as the flats allow.
    pub fn take(&mut self, tool: Tool, i: usize, towards: f64) {
        if self.nuts[i].gone {
            return;
        }
        if matches!(tool, Tool::Fingers) {
            return self.grasp(i);
        }
        self.leave();
        self.wake(i);
        let (at, turn) = self.nut(i);
        let joint = self.nuts[i].joint;
        let base = self.all.parts[self.base];
        let up = base.turn * V::Y;
        let own = base.turn.conjugate() * (turn * V::Z);
        let corner = own.x.atan2(own.z);
        let sixth = PI / 3.;
        let angle = corner + ((towards - corner) / sixth).round() * sixth;
        let straight = base.turn * Q::from_rotation_y(angle);
        let (part, jaws) = match tool {
            Tool::Fingers => unreachable!("they have been dealt with"),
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
        let all = &mut self.all;
        let part = all.add(part);
        let outline = std::mem::take(&mut self.nuts[i].outline);
        let hex = Hex::new(jaws, outline, joint.flats, joint.height, joint.nut);
        let hex = all.link(self.nuts[i].bolt.nut, part, Law::Hex(hex));
        // The hand keeps the head on the nut and level.
        let grips = |all: &mut crate::Cluster, part: usize, grip: V, side: f64, level: f64| {
            let mut hold = Hold::new(
                base.own(at),
                Q::IDENTITY,
                V::new(side, 2e3, side),
                [0., level],
            );
            hold.grip = grip;
            all.link(part, self.hand, Law::Hold(hold))
        };
        let hold = grips(all, part, jaws.at, 5e3, 20.);
        let (mut hammer, mut dogs) = (None, usize::MAX);
        let hand = match tool {
            Tool::Fingers => unreachable!("they have been dealt with"),
            Tool::Spanner(s) => {
                let grip = jaws.at + V::Z * s.length;
                all.link(part, self.hand, Law::Turn(Turn::push(grip, V::X)))
            }
            Tool::Driver(d) => {
                let inertia = V::new(1e-3, d.hammer, 1e-3);
                let weight = Part::new(at + up * 0.05, straight, Mass::Own(0.18, inertia));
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
        self.held = Some(Held {
            tool,
            nut: i,
            part,
            hammer,
            hex,
            hold,
            hand,
            dogs,
            trigger: 0.,
        });
    }
    /// The hand puts the tool away. The nut keeps the marks.
    pub fn leave(&mut self) {
        let Some(held) = self.held.take() else { return };
        if let Law::Hex(hex) = &self.all.links[held.hex].law {
            self.nuts[held.nut].outline = hex.points().collect();
        }
        if held.is_fingers(held.nut) {
            self.weigh(held.part, -0.1);
            self.all.parts[held.part].force = [0.; 6];
            self.all.links.truncate(held.hex);
            self.calm = 0.;
            return;
        }
        // The tool came last, so nobody else's place changes.
        self.all.links.truncate(held.hex);
        self.all.parts.truncate(held.part);
        self.calm = 0.;
    }
    pub fn tool(&self) -> Option<&Held> {
        self.held.as_ref()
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
            hand.speed = held.trigger * SPIN;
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
        let turn = crate::part::last(force) - nut.at.cross(crate::part::first(force));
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

    /// The hand goes where the nut goes, and its owner walks with the base.
    pub(crate) fn follow(&mut self) {
        let Some(held) = &self.held else { return };
        let base = self.all.parts[self.base];
        let hand = &mut self.all.parts[self.hand];
        (hand.at, hand.turn, hand.momentum) = (base.at, base.turn, base.twist());
        if matches!(held.tool, Tool::Fingers) {
            return;
        }
        let at = self.all.parts[self.base].own(self.nut(held.nut).0);
        let last = self.all.links.len();
        for link in &mut self.all.links[held.hold..last] {
            if let Law::Hold(hold) = &mut link.law {
                hold.at = at;
            }
        }
        // It also bears the weight, or the tool would hang on the nut.
        let down = self.all.gravity;
        for part in &mut self.all.parts[held.part..] {
            part.force = crate::part::six(-down * part.weight(), V::ZERO);
        }
    }
    /// The motor drives the hammer slowly while it pushes, and the spring
    /// throws it once it runs free. How fast follows from the number of blows:
    /// half a turn between two of them, from rest. When it springs back from
    /// the anvil, the ball cam catches it within a few degrees, and what it had
    /// is lost.
    pub(crate) fn trigger(&mut self) {
        let Some(held) = &self.held else { return };
        let Tool::Driver(d) = held.tool else { return };
        let how = held.trigger;
        let hammer = held.hammer.map_or(V::ZERO, |h| self.all.parts[h].spin());
        let back = how * hammer.dot(self.all.parts[held.part].turn * V::Y) < 0.;
        let Law::Dogs(dogs) = &mut self.all.links[held.dogs].law else {
            return;
        };
        let rate = d.rate * how.abs().max(1e-3);
        let flight = (1. / rate - DWELL).max(DWELL);
        if how != 0. {
            dogs.way = how.signum();
        }
        let (speed, most) = if !dogs.flies {
            (PI * rate, 1.5 * d.jumps)
        } else if dogs.gap <= 0. {
            (PI * rate, 0.5 * d.jumps)
        } else {
            let fast = TAU / flight;
            let energy = 0.5 * d.hammer * fast * fast;
            if back {
                (0., energy / 0.2)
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
        let (Some(hammer), Some(link)) = (held.hammer, self.all.links.get(held.dogs)) else {
            return f64::INFINITY;
        };
        let Law::Dogs(dogs) = &link.law else {
            return f64::INFINITY;
        };
        dogs.wants(&self.all.parts[held.part], &self.all.parts[hammer])
    }
}
