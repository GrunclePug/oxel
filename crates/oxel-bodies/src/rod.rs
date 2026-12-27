//! Slender things that sway, bend, break and stand in the ground: poles, posts, boards.
//!
//! A [`Rod`] is one rigid body until its material gives way. What runs into it, its weight
//! and its own inertia bend it. Where the stress of that is more than it bears it breaks,
//! and both parts are bodies from then on that can break again. Steel turns there and hangs
//! on, wood hangs by a few fibres. One that stands in the ground leans on a spring in its
//! foot until either the soil or the rod gives way, whichever is weaker.
use crate::Surface;
use crate::solid::{Part, Shape, Solid};
use oxel_soil::Profile;
use oxel_systems::Vec3;
use rapier3d_f64::prelude as engine;
use std::{f64::consts::PI, sync::Arc};

/// What a rod is made of.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Stuff {
    /// kg/m³.
    pub density: f64,
    /// Young's modulus, Pa.
    pub stiffness: f64,
    /// Stress of bending at which it gives way, Pa.
    pub strength: f64,
    /// By how much more or less it bears from place to place: knots, flaws.
    pub varies: f64,
    /// Share of the moment that it still bears where it gave way.
    pub holds: f64,
    /// How far it turns there until it comes apart, rad. With 0 it does so at once.
    pub tears: f64,
    /// Share of the critical damping with which it stops to sway. All of these are guesses.
    pub damping: f64,
    /// The face of the rod and of pieces that break off it.
    pub surface: Surface,
    /// Against another body.
    pub friction: f64,
}
impl Stuff {
    /// Dry pine with its knots. Clear pine bears 60 to 90 MPa (Wood Handbook 2021, table
    /// 5-3), sawn wood of class C24 no less than 24 (EN 338). The fibres that hang on are a
    /// guess.
    pub const WOOD: Self = Self {
        surface: Surface::Wood,
        density: 480.,
        stiffness: 10e9,
        strength: 50e6,
        varies: 0.2,
        holds: 0.1,
        tears: 0.2,
        damping: 0.05,
        friction: 0.45,
    };
    /// S235 yields at 235 MPa (EN 10025), and a tube bears a quarter more until all of its
    /// wall does. How far it folds until it tears is a guess.
    pub const STEEL: Self = Self {
        surface: Surface::Steel,
        density: 7850.,
        stiffness: 210e9,
        strength: 290e6,
        varies: 0.03,
        holds: 0.9,
        tears: 2.2,
        damping: 0.02,
        friction: 0.35,
    };
    /// C25 cracks at 3.5 to 4 MPa in bending (EN 1992-1-1). Two thin bars hold the parts of
    /// a post for a while, how long is a guess.
    pub const CONCRETE: Self = Self {
        surface: Surface::Stone,
        density: 2400.,
        stiffness: 31e9,
        strength: 4e6,
        varies: 0.15,
        holds: 0.5,
        tears: 0.7,
        damping: 0.05,
        friction: 0.6,
    };
    /// Polycarbonate, of which the poles beside a piste are: 2.3 GPa and 65 MPa in all data
    /// sheets. It folds and hardly ever tears.
    pub const PLASTIC: Self = Self {
        surface: Surface::Plastic,
        density: 1200.,
        stiffness: 2.3e9,
        strength: 80e6,
        varies: 0.03,
        holds: 0.9,
        tears: 2.8,
        damping: 0.08,
        friction: 0.35,
    };
}

/// What one sees where a rod is cut across.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Section {
    /// Half of its size along X and Z, m. Of a round one the first counts.
    pub half: [f64; 2],
    pub round: bool,
    /// Thickness of a hollow one, m.
    pub wall: Option<f64>,
}
impl Section {
    pub fn round(radius: f64) -> Self {
        Self {
            half: [radius; 2],
            round: true,
            wall: None,
        }
    }
    pub fn tube(radius: f64, wall: f64) -> Self {
        Self {
            wall: Some(wall),
            ..Self::round(radius)
        }
    }
    pub fn board(half: [f64; 2]) -> Self {
        Self {
            half,
            round: false,
            wall: None,
        }
    }
    /// Of the outline less that of the hollow.
    fn less(&self, of: impl Fn([f64; 2]) -> f64) -> f64 {
        let hollow = self.wall.map(|w| self.half.map(|h| (h - w).max(0.)));
        of(self.half) - hollow.map_or(0., of)
    }
    /// m².
    pub fn area(&self) -> f64 {
        let share = if self.round { PI } else { 4. };
        self.less(|[a, b]| share * a * b)
    }
    /// Its second moment against bending along X and along Z, m⁴.
    pub fn second(&self) -> [f64; 2] {
        let share = if self.round { PI / 4. } else { 4. / 3. };
        [0, 1].map(|k| self.less(|half| share * half[k].powi(3) * half[1 - k]))
    }
    /// Moment over the stress at its edge, m³.
    pub fn modulus(&self) -> [f64; 2] {
        let second = self.second();
        [0, 1].map(|k| second[k] / self.half[k])
    }
}

/// A straight rod along Y. Its axes and its origin are those of the whole that it was once
/// part of, so that whoever draws it knows which part it is.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Rod {
    pub stuff: Stuff,
    pub section: Section,
    /// From where to where along Y it goes, m.
    pub span: [f64; 2],
    /// Whether it broke off at its lower and at its upper end.
    pub torn: [bool; 2],
    /// Things that are fixed to it, such as the board of a sign. They bend it and do not
    /// break.
    pub bears: Vec<Part>,
    /// For whoever draws it. All parts keep it.
    pub mark: u32,
    /// Where its weak places are.
    pub seed: u32,
    /// What its lower end is cast into.
    pub foot: Option<Foot>,
    /// Optional alternating collision lane (0 or 1) so modular bays whose rods reach into
    /// adjacent bays meet themselves, vehicles and ground without pinching neighbours.
    pub lane: Option<u8>,
}
/// A round lump of concrete around the lower end of a rod, m. The soil holds it as well as
/// it holds a pile of that width. It touches nothing until all of it is out of the ground.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Foot {
    pub radius: f64,
    pub deep: f64,
}
/// Places along a rod at which its stress is known.
pub(crate) const PLACES: usize = 16;
/// Nothing breaks off that is shorter than this many times its thickness.
const STUB: f64 = 3.;

impl Rod {
    pub fn new(stuff: Stuff, section: Section, length: f64) -> Self {
        Self {
            stuff,
            section,
            span: [0., length],
            torn: [false; 2],
            bears: vec![],
            mark: 0,
            seed: 0,
            foot: None,
            lane: None,
        }
    }
    pub fn laned(self, lane: u8) -> Self {
        Self {
            lane: Some(lane % 3),
            ..self
        }
    }
    pub fn cast(self, foot: Foot) -> Self {
        Self {
            foot: Some(foot),
            ..self
        }
    }
    pub fn bearing(mut self, part: impl Into<Part>) -> Self {
        self.bears.push(part.into());
        self
    }
    pub fn marked(self, mark: u32) -> Self {
        Self { mark, ..self }
    }
    pub fn seeded(self, seed: u32) -> Self {
        Self { seed, ..self }
    }
    pub fn length(&self) -> f64 {
        self.span[1] - self.span[0]
    }
    /// Half of its length and of its width, m.
    pub(crate) fn reach(&self) -> [f64; 2] {
        let [a, b] = self.section.half;
        let wide = if self.section.round { a } else { a.hypot(b) };
        [(0.5 * self.length()).max(wide), wide]
    }
    /// How wide the soil feels it, m.
    pub(crate) fn wide(&self) -> f64 {
        let [a, b] = self.section.half;
        2. * self.foot.map_or(a.min(b), |foot| foot.radius)
    }
    /// How far its lower end has to be over the ground until nothing of it is below, m.
    pub(crate) fn clears(&self) -> f64 {
        let [a, b] = self.section.half;
        self.foot.map_or(0.5 * a.min(b), |foot| foot.radius)
    }
    /// kg/m.
    pub fn line(&self) -> f64 {
        self.stuff.density * self.section.area()
    }
    fn part(&self, [low, high]: [f64; 2]) -> Part {
        let half = 0.5 * (high - low);
        let [a, b] = self.section.half;
        let (shape, density) = if self.section.round {
            let core = (half - a).max(1e-4);
            // A capsule keeps the rod's length and mass while colliding analytically with
            // triangles and other rods instead of running GJK on curved rims.
            let volume = PI * a * a * (2. * core + 4. / 3. * a);
            (
                Shape::Capsule {
                    radius: a,
                    half: core,
                },
                self.line() * (high - low) / volume,
            )
        } else {
            (Shape::cuboid([a, half, b]), self.line() / (4. * a * b))
        };
        // What is hollow weighs less and shuts in as much water as the air in it keeps out.
        Part::new(shape, density).at([0., low + half, 0.])
    }
    /// The body that it makes. What lies below `buried` touches nothing.
    pub(crate) fn solid(&self, buried: Option<f64>) -> Solid {
        let [low, high] = self.span;
        let line = buried.map_or(low, |b| b.clamp(low, high - 1e-3));
        let own = (line > low + 1e-3)
            .then(|| self.part([low, line]).ballast())
            .into_iter()
            .chain([self.part([line, high])]);
        let foot =
            self.foot.map(|Foot { radius, deep }| {
                let half = 0.5 * deep;
                let lump = Part::new(Shape::Cylinder { radius, half }, Stuff::CONCRETE.density)
                    .at([0., low + half, 0.]);
                if buried.is_some() {
                    lump.ballast()
                } else {
                    lump
                }
            });
        let own = own.chain(foot);
        Solid::of(own.chain(self.bears.iter().cloned()))
            .rubbing(self.stuff.friction)
            .surface(self.stuff.surface)
    }
    pub(crate) fn place(&self, i: usize) -> f64 {
        self.span[0] + self.length() * (i as f64 + 0.5) / PLACES as f64
    }
    /// Stress that it bears at a place, Pa. The same place is as weak in every part of it.
    fn bears_at(&self, y: f64) -> f64 {
        let mut h = (y * 25.).round() as i64 as u64 ^ (u64::from(self.seed) << 32);
        for _ in 0..2 {
            h = (h ^ (h >> 31)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        let noise = (h >> 40) as f64 / (1_u64 << 23) as f64 - 1.;
        self.stuff.strength * (1. + self.stuff.varies * noise)
    }
    /// How fast it swings by itself, rad/s, held at one end `free` m away from the other or
    /// not at all (Blevins 1979, table 8-1).
    pub(crate) fn swings(&self, free: f64, held: bool) -> f64 {
        let [a, b] = self.section.second();
        let share = if held { 3.52 } else { 22.4 };
        share / (free * free) * (self.stuff.stiffness * a.min(b) / self.line()).sqrt()
    }
    /// Saw across the middle without duplicating fittings or the foot.
    pub fn halves(&self) -> [Self; 2] {
        self.cut(self.span[0] + 0.5 * self.length())
    }
    /// Both parts of it after it broke at a place.
    pub(crate) fn cut(&self, y: f64) -> [Self; 2] {
        let part = |end: usize| {
            let mut one = self.clone();
            one.span[1 - end] = y;
            one.torn[1 - end] = true;
            one.bears.retain(|p| (p.at[1] > y) == (end == 1));
            one.foot = one.foot.filter(|_| end == 0);
            one
        };
        [part(0), part(1)]
    }
}

/// Something that pushes a rod: where, in its axes, and with how many N.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Load {
    pub at: Vec3,
    pub force: Vec3,
}

/// A rod in the world.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Frail {
    pub rod: Arc<Rod>,
    /// The moment that its fibres feel at each place, along X and Z, N m.
    pub felt: [[f64; 2]; PLACES],
    #[serde(skip)]
    pub root: Option<Root>,
    /// The part below touches nothing yet, because it has only just left the ground.
    pub buried: Option<f64>,
}
/// How a rod stands in the ground.
pub(crate) struct Root {
    /// Where its lower end is.
    pub toe: oxel_ground::Location,
    /// How it lies without a load. Soil that gives way changes it.
    pub rest: engine::Rotation,
    /// Where along the rod the ground begins.
    pub line: f64,
    /// Moment that the soil bears, N m, and what it takes to lean by one rad.
    pub most: f64,
    pub stiff: f64,
    pub socket: engine::RigidBodyHandle,
    pub joint: engine::ImpulseJointHandle,
}
impl Frail {
    pub fn new(rod: Arc<Rod>) -> Self {
        Self {
            rod,
            felt: [[0.; 2]; PLACES],
            root: None,
            buried: None,
        }
    }
    /// What bends it over one step of `h` s: `loads`, and `pull` along X and Z on each kg at
    /// its origin and more of it for each metre up, which is gravity less how it gains speed.
    /// The answer is where it breaks, if it does.
    ///
    /// A blow is over long before the rod has bent. So its fibres feel the mean over the
    /// time in which it swings, and it does not matter how short the steps are.
    pub fn bend(&mut self, loads: &[Load], pull: [[f64; 2]; 2], h: f64) -> Option<f64> {
        let rod = &*self.rod;
        let [low, high] = rod.span;
        let line = self.root.as_ref().map(|r| r.line.clamp(low, high));
        let pace = rod.swings(high - line.unwrap_or(low), line.is_some());
        let share = -(-h * pace).exp_m1();
        let (kg, modulus) = (rod.line(), rod.section.modulus());
        let stub = STUB * 2. * rod.section.half[0].max(rod.section.half[1]);
        let (first, last) = (line.map_or(low + stub, |l| l + 0.02), high - stub);
        let mut worst: Option<(f64, f64)> = None;
        for (i, felt) in self.felt.iter_mut().enumerate() {
            let y = rod.place(i);
            let mut now = [0.; 2];
            for (k, axis) in [0, 2].into_iter().enumerate() {
                now[k] = (loads.iter())
                    .filter(|l| l.at[1] > y)
                    .map(|l| l.force[axis] * (l.at[1] - y))
                    .sum();
                // All that is above it, from there to the end.
                let up = high - y;
                let [here, more] = [pull[0][k] + pull[1][k] * y, pull[1][k]];
                now[k] += kg * up * up * (0.5 * here + more * up / 3.);
                for part in rod.bears.iter().filter(|p| p.at[1] > y) {
                    let own = pull[0][k] + pull[1][k] * part.at[1];
                    now[k] += part.mass() * own * (part.at[1] - y);
                }
                felt[k] += (now[k] - felt[k]) * share;
            }
            let [a, b] = [0, 1].map(|k| felt[k] / modulus[k]);
            let used = a.hypot(b) / rod.bears_at(y);
            if used > 1. && (first..last).contains(&y) && worst.is_none_or(|w| used > w.0) {
                worst = Some((used, y));
            }
        }
        worst.map(|w| w.1)
    }
    /// Whether it still feels something.
    pub fn is_bent(&self) -> bool {
        let [a, b] = self.rod.section.modulus();
        let most = a.min(b) * self.rod.stuff.strength;
        let felt = |m: &[f64; 2]| m[0].hypot(m[1]) > 1e-3 * most;
        self.felt.iter().any(felt)
    }
}

/// Lean at which the soil gives way, rad. Short piles bear all they can once their head has
/// moved by a tenth of their width (Broms 1964).
const GIVES: f64 = 0.012;
/// What the ground does to a rod that stands in it so deep: the moment that it bears about
/// the lower end, N m. The passive wedge of grains is three times as wide as the rod, and
/// cohesive soil flows around it at nine times its cohesion, less near the surface (Broms
/// 1964, Lateral Resistance of Piles, both parts). `cover` is snow on the soil, m.
pub(crate) fn bears(soil: &Profile, cover: f64, depth: f64, wide: f64) -> f64 {
    const SLICES: usize = 8;
    let strata = soil.strata();
    let thick = depth / SLICES as f64;
    let slice = |i: usize| {
        let below = (i as f64 + 0.5) * thick;
        let z = below - cover;
        if z <= 0. {
            return 0.;
        }
        let here = strata.at(z);
        let sine = here.friction / (1. + here.friction * here.friction).sqrt();
        let passive = (1. + sine) / (1. - sine);
        let around = 2. + 7. * (z / (3. * wide)).min(1.);
        let push = 3. * passive * here.stress.max(0.) + around * here.cohesion;
        push * wide * thick * (depth - below)
    };
    (0..SLICES).map(slice).sum()
}
/// What it takes to lean a rod by one rad that the soil holds with a moment of `most`, N m.
/// It bends on the way, as if somebody pushed halfway up.
pub(crate) fn stiffness(rod: &Rod, above: f64, most: f64) -> f64 {
    let [a, b] = rod.section.second();
    let bends = 3. * rod.stuff.stiffness * a.min(b) / (0.5 * above).max(0.05);
    1. / (1. / bends + GIVES / most.max(1e-6))
}

/// A joint that holds a turn like a spring and gives way for good above a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crease {
    pub stiff: f64,
    pub most: f64,
    /// How far it may still turn, rad.
    pub left: f64,
}
/// Puts the springs into a joint. `heavy` is the inertia that swings on them, kg m².
pub(crate) fn spring(
    joint: &mut engine::GenericJoint,
    stiff: f64,
    most: f64,
    (damping, heavy): (f64, f64),
) {
    let damper = 2. * damping * (stiff * heavy).sqrt();
    for axis in [
        engine::JointAxis::AngX,
        engine::JointAxis::AngY,
        engine::JointAxis::AngZ,
    ] {
        joint.set_motor_model(axis, engine::MotorModel::ForceBased);
        joint.set_motor_position(axis, 0., stiff, damper);
        joint.set_motor_max_force(axis, most);
    }
}
/// How far something has turned from rest beyond what its spring bears: the turn by which
/// its rest follows, and by how many rad.
pub(crate) fn flows(
    rest: engine::Rotation,
    now: engine::Rotation,
    stiff: f64,
    most: f64,
) -> Option<(engine::Rotation, f64)> {
    let off = (now * rest.inverse()).to_scaled_axis();
    let (far, bears) = (off.length(), most / stiff);
    (far > bears).then(|| {
        let more = far - bears;
        (engine::Rotation::from_scaled_axis(off * (more / far)), more)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cantilever under a load that stays breaks at its foot once the stress there is what
    /// it bears, and not before.
    #[test]
    fn a_steady_pull_breaks_a_rod_where_the_law_says() {
        let stuff = Stuff {
            varies: 0.,
            ..Stuff::WOOD
        };
        let rod = Arc::new(Rod::new(stuff, Section::board([0.02, 0.03]), 2.));
        // b h²/6 with 6 cm across and 4 cm along the pull.
        let modulus = 0.06 * 0.04 * 0.04 / 6.;
        assert!((rod.section.modulus()[0] / modulus - 1.).abs() < 1e-12);
        let first = rod.place(0);
        let law = stuff.strength * modulus / (2. - first);
        for h in [1. / 240., 1. / 1000.] {
            for (share, breaks) in [(0.99, false), (1.02, true)] {
                let mut one = Frail::new(rod.clone());
                one.root = Some(Root {
                    toe: oxel_ground::Location::ZERO,
                    rest: engine::Rotation::IDENTITY,
                    line: 0.,
                    most: f64::INFINITY,
                    stiff: 1.,
                    socket: engine::RigidBodyHandle::invalid(),
                    joint: engine::ImpulseJointHandle::invalid(),
                });
                let load = Load {
                    at: [0., 2., 0.],
                    force: [share * law, 0., 0.],
                };
                let broke = (0..(2. / h) as usize).find_map(|_| one.bend(&[load], [[0.; 2]; 2], h));
                assert_eq!(broke, breaks.then_some(first), "{share} at {h} s");
            }
        }
    }
    /// A rod that nobody holds and that is pushed in its middle feels nothing at its ends,
    /// and in the middle an eighth of the push times its length.
    #[test]
    fn a_free_rod_is_bent_by_its_own_inertia() {
        let rod = Arc::new(Rod::new(Stuff::WOOD, Section::round(0.02), 2.));
        let push = 50.;
        let gains = push / (rod.line() * 2.);
        let mut one = Frail::new(rod.clone());
        let load = Load {
            at: [0., 1., 0.],
            force: [push, 0., 0.],
        };
        (0..5000).for_each(|_| _ = one.bend(&[load], [[-gains, 0.], [0.; 2]], 1e-3));
        let (end, middle) = (one.felt[0][0], one.felt[PLACES / 2][0]);
        assert!(
            end.abs() < 0.01 * push && (middle.abs() / (push * 2. / 8.) - 1.).abs() < 0.13,
            "{end} {middle}"
        );
    }
    /// Short piles in sand: `0.5 g D L³ K` about the toe (Broms 1964).
    #[test]
    fn sand_holds_a_stake_as_broms_says() {
        let layer = oxel_soil::Layer {
            soil: [0., 2., 0., 0.],
            moisture: 0.,
            ..Default::default()
        };
        let soil = Profile::new(layer);
        let here = soil.at(0.3);
        let sine = here.friction / (1. + here.friction * here.friction).sqrt();
        let law = 0.5 * here.density * 9.81 * 0.05 * 0.6_f64.powi(3) * (1. + sine) / (1. - sine);
        let got = bears(&soil, 0., 0.6, 0.05);
        assert!((got / law - 1.).abs() < 0.1, "{got} and not {law} N m");
    }
}
