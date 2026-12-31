//! What a vehicle is made of. Every number that shapes how it drives is here, and
//! nothing else about it is: change one, hand the build to
//! [`Vehicle::rebuild`](crate::Vehicle::rebuild), and it drives that way from the
//! next step on. Metres, kilograms and seconds, in the axes of its body: +Z ahead,
//! +Y up, and +X to the left, from the centre of mass of all that its springs carry.
use crate::{TyreKind, fleet::pickup};
use oxel_burn::{gears::Gears, piston::Make};
use oxel_systems::{
    STANDARD_GRAVITY,
    math::*,
    params,
    params::{Ranged, Spec, Walk, unit},
};
use std::sync::Arc;

/// The most wheels that a vehicle can have.
pub const MOST_WHEELS: usize = 8;

/// Several numbers with one range, each with a name of its own in the menu.
macro_rules! named {
    ($($(#[$about:meta])* $name:ident: $count:literal = $words:expr;)*) => {$(
        $(#[$about])*
        #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
        pub struct $name(pub [f64; $count]);
        impl std::ops::Deref for $name {
            type Target = [f64; $count];
            fn deref(&self) -> &Self::Target {
                &self.0
            }
        }
        impl Ranged for $name {
            fn walk(&mut self, made: &Self, spec: &'static Spec, to: &mut Walk<'_>) {
                const WORDS: [&str; $count] = $words;
                for ((now, made), word) in self.0.iter_mut().zip(&made.0).zip(WORDS) {
                    to.group(word, |to| now.walk(made, spec, to));
                }
            }
        }
    )*};
}
named! {
    /// Over its nose, round, and onto its side.
    Axes: 3 = ["pitch", "yaw", "roll"];
    /// Where the air comes from.
    Sides: 3 = ["from the side", "from above", "from ahead"];
    /// What a body lies on.
    Shell: 2 = ["on ground", "on snow"];
    /// While a spring is squeezed, and on its way back.
    Damping: 2 = ["compression", "rebound"];
    /// What a wheel rolls on.
    Grounds: 5 = ["gravel", "sand", "dirt", "mud", "snow"];
    /// Of a tyre on top of the ground, and how much more once it has sunk in.
    Slip: 2 = ["on top", "more when sunk in"];
    /// How far somebody has it open.
    Throttle: 2 = ["throttle closed", "throttle open"];
}

type BuildName = &'static str;

/// A vehicle as data.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Build {
    #[serde(deserialize_with = "crate::state::build_name")]
    pub name: BuildName,
    pub body: Body,
    /// One for each wheel, those of an axle one after the other: 1, 2, 3, 4, 6 or 8.
    pub mounts: Vec<Mount>,
    pub axles: Vec<Axle>,
    /// What joins the springs of two wheels.
    pub bars: Vec<Bar>,
    pub grips: Grips,
    pub steering: Steering,
    pub aids: Aids,
    pub engine: Arc<Make>,
    pub gears: Arc<Gears>,
    /// m/s from which the engine gets no more fuel.
    pub governed: f64,
    /// Who keeps it upright, where its wheels do not.
    pub rider: Option<Rider>,
}
impl PartialEq for Build {
    fn eq(&self, o: &Self) -> bool {
        let hangs = (&self.mounts, &self.axles, &self.bars);
        (&self.body, &self.grips) == (&o.body, &o.grips)
            && hangs == (&o.mounts, &o.axles, &o.bars)
            && (self.steering, self.aids, self.governed) == (o.steering, o.aids, o.governed)
            && self.rider == o.rider
            && Arc::ptr_eq(&self.engine, &o.engine)
            && Arc::ptr_eq(&self.gears, &o.gears)
    }
}

params! {
    /// All that its springs carry.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
    pub struct Body {
        /// Of all that its springs carry.
        pub mass: f64 = 1500., "mass" [20.0..=1e5, "kg", 10.];
        /// How hard it is to turn: over its nose, round, and onto its side. More mass makes
        /// it more by itself, and about one axis it is never more than about the others together.
        pub inertia: Axes = Axes([2700., 3000., 600.]), "inertia" [1.0..=1e6, "kg m²", 10.];
        /// Places on it that can touch the ground.
        pub points: Vec<Vec3> = vec![];
        /// Its shell as boxes between two corners each, for whatever runs into it.
        pub shell: Vec<[Vec3; 2]> = vec![];
        /// What of its shell begins above this height, and what below, a trunk meets as one
        /// box each. On a car it is where the windows begin.
        pub belt: f64 = 0.;
        /// What of it the water carries.
        pub floats: Vec<Float> = vec![];
        /// End of the exhaust pipe.
        pub pipe: Vec3 = [0.; 3];
        /// Lower lip of the engine air inlet, in body coordinates.
        pub intake: Vec3 = [0.; 3];
        /// How much air it holds up: from the side, from above and from ahead.
        pub areas: Sides = Sides([5., 8., 1.]), "drag area" [0.0..=100., "m²", 0.05];
        /// Where the air pushes.
        pub middle: Vec3 = [0.; 3];
        /// Friction of its shell on the ground, and on snow.
        pub slides: Shell = Shell([0.5, 0.15]), "friction of the shell" [0.0..=2., "", 0.05];
    }
}
/// A closed cylinder that lies across the body.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Float {
    pub at: Vec3,
    pub radius: f64,
    pub width: f64,
}

params! {
    /// How a wheel hangs on the body.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Mount {
        /// Middle of the wheel straight ahead, at the upper end of its way.
        pub at: Vec3 = [0.; 3];
        /// Where it goes from there as its spring opens, a unit vector.
        pub way: Vec3 = DOWN;
        /// What it turns about when it is steered: a place on that axis, and a unit vector
        /// along it that points up.
        pub pivot: Vec3 = [0.; 3];
        /// See `pivot`.
        pub kingpin: Vec3 = Y;
        /// Its share of the angle of the steering. Less than nothing turns it the other
        /// way, and with 0 it stays straight.
        pub steers: f64 = 0., "steers" [-1.0..=1., unit::PERCENT, 0.05];
        /// A coil with its damper, for each wheel.
        pub spring: Spring = Spring::default(), "spring";
        /// Of each wheel.
        pub tyre: Tyre = Tyre::default(), "tyre";
        /// Of a wheel with all that goes up and down with it.
        pub mass: f64 = 60., "wheel mass" [1.0..=2000., "kg", 1.];
        /// How hard a wheel is to turn about its axle.
        pub inertia: f64 = 5., "wheel inertia" [0.05..=1000., "kg m²", 0.05];
        /// The most that the brake of a wheel holds.
        pub brake: f64 = 3000., "brake" [0.0..=5e4, "N m", 50.];
        /// What the bearings, the seals, the pads and the gears that turn with a wheel take with
        /// the brake released. The loss of its tyre was measured together with it, so this shows
        /// only on a wheel that carries next to nothing. Not saved: rows are read by position, and
        /// those of older worlds have nothing here. See `state::decode`.
        #[serde(skip)]
        pub drags: f64 = 8., "turns against" [0.0..=200., "N m", 0.1];
        /// How much of the water that the wheel throws an arch over it carries along.
        pub arch: f64 = 1., "wheel arch" [0.0..=1., unit::PERCENT, 0.05];
    }
}
impl Tyre {
    /// What it presses the ground with in Pa under this gravity: its patch grows with the root
    /// of the load, and so does the pressure.
    pub(crate) fn pressing(&self, gravity: f64) -> f64 {
        self.presses * (gravity / STANDARD_GRAVITY).sqrt()
    }
}
impl Mount {
    fn check(&self) -> Result<(), &'static str> {
        let unit = |v: Vec3| (norm(v) - 1.).abs() < 1e-6;
        if !(unit(self.way) && self.way[1] < 0. && unit(self.kingpin) && self.kingpin[1] > 0.) {
            return Err("a spring pushes its wheel down and a kingpin points up, both one long");
        }
        let s = &self.spring;
        let gives = [s.rate, s.damping[0], s.damping[1]];
        if !(s.shortest <= s.longest && gives.iter().all(|&v| v > 0.)) {
            return Err("a spring has a way, a rate and a damper");
        }
        let t = &self.tyre;
        let [round, wide] = [0, 1].map(|k| t.rim[0][k] + t.rim[1][k]);
        let sizes = [
            t.stiffness,
            t.inflation,
            t.presses,
            t.corners,
            t.pulls,
            t.relaxes,
            t.light,
            t.core,
            round,
            wide,
        ];
        let within = t.core < t.radius && round < t.radius && wide < 0.5 * t.width;
        if !(sizes.iter().all(|&v| v > 0.) && within && (0. ..0.5 * t.width).contains(&t.flat)) {
            return Err("a tyre has air, and its rim inside it");
        }
        Ok(())
    }
    /// Newtons on the ground below it while the vehicle stands.
    pub fn load(&self) -> f64 {
        // A fork that leans also bears on its sides.
        (self.spring.carries / -self.way[1] + self.mass) * STANDARD_GRAVITY
    }
    /// How far its tyre is pressed flat then, m.
    pub fn squeezed(&self) -> f64 {
        self.load() / self.tyre.stiffness
    }
    /// Its middle at a turn of the steering of its own and before the spring opens.
    pub(crate) fn arm(&self, steer: f64) -> Vec3 {
        if self.at == self.pivot {
            return self.at;
        }
        add(
            self.pivot,
            about(self.kingpin, sub(self.at, self.pivot), steer),
        )
    }
    pub(crate) fn axle(&self, steer: f64) -> Vec3 {
        self.turned(X, steer)
    }
    /// A direction of the wheel when it stands straight, at a turn of the steering.
    pub(crate) fn turned(&self, v: Vec3, steer: f64) -> Vec3 {
        about(self.kingpin, v, steer)
    }
}
fn rises([low, high]: [f64; 2]) -> bool {
    0. < low && low < high
}
/// A vector turned about a unit one (Rodrigues).
fn about(axis: Vec3, v: Vec3, by: f64) -> Vec3 {
    let (s, c) = by.sin_cos();
    let along = dot(axis, v) * (1. - c);
    add(
        add(scale(v, c), scale(cross(axis, v), s)),
        scale(axis, along),
    )
}

params! {
    /// A coil with its damper and a piece of rubber at the end of its way. Travel counts
    /// from the upper end of the way, so a wheel that hangs free has the most of it.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Spring {
        /// What it holds up when its travel is the one at rest. More of it lifts the body.
        pub carries: f64 = pickup::SPRING.carries, "load" [1.0..=1e4, "kg", 5.];
        /// Way of the wheel from its upper end to where it is at rest.
        pub stands: f64 = pickup::SPRING.stands, "travel at rest" [0.0..=1., unit::CENTIMETRE, 0.005];
        /// The upper end of its way.
        pub shortest: f64 = pickup::SPRING.shortest, "upper end" [-0.3..=0.12, unit::CENTIMETRE, 0.005];
        /// The lower end of its way, where the wheel hangs in the air.
        pub longest: f64 = pickup::SPRING.longest, "lower end" [0.12..=1.5, unit::CENTIMETRE, 0.005];
        /// How stiff the coil is.
        pub rate: f64 = pickup::SPRING.rate, "stiffness" [500.0..=1e6, "N/m", 500.];
        /// The damper, for each m/s: first as the wheel comes up, and then as it goes down.
        pub damping: Damping = pickup::SPRING.damping, "damping" [20.0..=1e5, "N s/m", 50.];
        /// How stiff the rubber at the upper end is.
        pub rubber: f64 = pickup::SPRING.rubber, "bump stop stiffness" [0.0..=5e6, "N/m", 5e3];
        /// The last part of its way, on which that rubber is squeezed.
        pub cushion: f64 = pickup::SPRING.cushion, "bump stop length" [0.0..=0.3, unit::CENTIMETRE, 0.005];
    }
}
impl Spring {
    /// Newtons that push the wheel down.
    pub fn force(&self, travel: f64) -> f64 {
        let held = self.carries * STANDARD_GRAVITY;
        held + self.rate * (self.stands - travel) + self.rubber * self.squeezed(travel)
    }
    fn squeezed(&self, travel: f64) -> f64 {
        (self.shortest + self.cushion - travel).max(0.)
    }
    /// Travel at which it pushes no more.
    pub fn free(&self) -> f64 {
        self.stands + self.carries * STANDARD_GRAVITY / self.rate
    }
    /// J in the coil and its rubber, zero when it hangs free.
    pub fn energy(&self, travel: f64) -> f64 {
        let squeezed = self.squeezed(travel);
        0.5 * (self.rate * (travel - self.free()).powi(2) + self.rubber * squeezed * squeezed)
    }
    /// N per m/s at this speed of the travel.
    pub fn damps(&self, rate: f64) -> f64 {
        self.damping[usize::from(rate > 0.)]
    }
}

/// The rubber fitted to each axle. Width alone cannot identify a mould.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreadDesign {
    Pickup,
    AdventureFront,
    AdventureRear,
    BuggyFront,
    BuggyRear,
    Cargo,
    Rally,
    Sedan,
    Trailer,
}

params! {
    /// A tyre on its rim.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Tyre {
        /// Its stock tread.
        pub design: TreadDesign = pickup::TYRE.design;
        /// From the axle to the tread.
        pub radius: f64 = pickup::TYRE.radius;
        /// Of its tread.
        pub width: f64 = pickup::TYRE.width;
        /// Its outline is the sum of two ellipses. This is the first one: how far from the
        /// axle its crown begins to bend down, and half the width of what is flat. A small
        /// `core` makes the tyre of a motorcycle, a large one that of a car.
        pub core: f64 = pickup::TYRE.core;
        /// See `core`.
        pub flat: f64 = pickup::TYRE.flat;
        /// The same two for the metal inside, radii first.
        pub rim: [[f64; 2]; 2] = pickup::TYRE.rim;
        /// How hard it is to press flat. Less air makes it softer.
        pub stiffness: f64 = pickup::TYRE.stiffness, "stiffness" [2e4..=3e6, "N/m", 5e3];
        /// As a share of what stops the wheel from swinging on it.
        pub damping: f64 = pickup::TYRE.damping, "damping" [0.0..=1.5, unit::PERCENT, 0.05];
        /// Of its air. The more, the faster it can go before it floats up on water.
        pub inflation: f64 = pickup::TYRE.inflation, "pressure" [2e4..=1e6, unit::BAR, 1e4];
        /// What it presses the ground with under the load that it stands with. Less of it
        /// sinks in less.
        pub presses: f64 = pickup::TYRE.presses, "ground pressure" [5e3..=1e6, unit::KILOPASCAL, 1e3];
        /// How hard it pushes sideways on a hard road for each radian of slip angle, over its
        /// load. With little of it the steering feels soft.
        pub corners: f64 = pickup::TYRE.corners, "cornering stiffness" [2.0..=60., "1/rad", 0.5];
        /// The same along, for each share of the speed by which it slips.
        pub pulls: f64 = pickup::TYRE.pulls, "pulling stiffness" [2.0..=80., "", 0.5];
        /// Damping relative to critical damping when the tread is at rest.
        pub calms: f64 = pickup::TYRE.calms, "tread damping" [0.0..=1., unit::PERCENT, 0.01];
        /// Minimum gravity used to scale the damping near weightlessness.
        pub light: f64 = pickup::TYRE.light, "damping gravity floor" [0.01..=2., "m/s²", 0.01];
        /// The way that it rolls until most of that push is there.
        pub relaxes: f64 = pickup::TYRE.relaxes, "relaxation length" [0.05..=2., "m", 0.05];
        /// Push to the side of a wheel that leans, over its load and the tangent of its lean.
        pub cambers: f64 = pickup::TYRE.cambers, "camber thrust" [0.0..=1.5, unit::PERCENT, 0.05];
        /// How much of its grip it loses under more than the load that it stands with: twice
        /// the load divides it by two to the power of this.
        pub tires: f64 = pickup::TYRE.tires, "loses grip under load" [0.0..=0.6, "", 0.01];
        /// What rolling on a hard road takes, as a share of the load.
        pub loss: f64 = pickup::TYRE.loss, "rolling resistance" [0.0..=0.3, unit::PERCENT, 0.001];
    }
}
impl Tyre {
    pub(crate) fn rubber(&self) -> [(f64, f64); 2] {
        [
            (self.core, self.flat),
            (self.radius - self.core, self.width * 0.5 - self.flat),
        ]
    }
    pub(crate) fn metal(&self) -> [(f64, f64); 2] {
        self.rim.map(|[radius, half]| (radius, half))
    }
    /// How far it can be pressed in before nothing of it is left to give way.
    pub(crate) fn deepest(&self) -> f64 {
        0.5 * self.radius
    }
}

params! {
    /// Friction of rubber on each kind of ground. Where the ground says itself how much
    /// shear it bears, that counts instead.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Grips {
        /// Bend the tread on a hard road before it begins to slide.
        pub compliant: bool = true, "tyre flex";
        /// On a dry road. With it the pickup stops from 60 mph in 141 ft and holds 0.78 g,
        /// where testers of such trucks on off-road tyres find 130 to 145 ft and 0.72 to 0.77 g.
        pub road: f64 = 0.88, "road" [0.02..=3., "", 0.02];
        /// How much less it is on a wet road.
        pub wet: f64 = 0.2, "lost on a wet road" [0.0..=0.9, unit::PERCENT, 0.02];
        /// On gravel.
        pub gravel: f64 = 0.65, "gravel" [0.02..=3., "", 0.02];
        /// On sand.
        pub sand: f64 = 0.58, "sand" [0.02..=3., "", 0.02];
        /// On dirt.
        pub dirt: f64 = 0.67, "dirt" [0.02..=3., "", 0.02];
        /// In mud.
        pub mud: f64 = 0.36, "mud" [0.02..=3., "", 0.02];
        /// On snow.
        pub snow: f64 = 0.38, "snow" [0.02..=3., "", 0.02];
        /// How much less it is on snow that has become ice.
        pub ice: f64 = 0.25, "lost on ice" [0.0..=0.37, "", 0.01];
        /// Of chains, on snow and on ice alike.
        pub chains: f64 = 0.53, "chains" [0.02..=3., "", 0.02];
        /// What rolling takes as a share of the load, on gravel, sand, dirt, mud and snow.
        pub drag: Grounds = Grounds([0.04, 0.11, 0.045, 0.13, 0.]), "rolling resistance" [0.0..=0.6, unit::PERCENT, 0.005];
        /// Grip of each [`TyreKind`] relative to the off-road tyre on the same ground:
        /// road, dry soil, wet soil, snow. A smooth highway tread holds best on a hard
        /// road, where tall blocks squirm, and worst in mud, where only open lugs reach
        /// through the film. Phenomenological: the order and rough size follow tyre tests,
        /// not one measured set.
        pub kinds: [[f64; 4]; 5] = [
            [1.06, 0.88, 0.65, 0.75],
            [1.03, 0.96, 0.85, 1.],
            [1.; 4],
            [0.92, 1.04, 1.2, 0.95],
            [0.75, 1.04, 1.15, 1.],
        ];
    }
}
impl Grips {
    pub(crate) fn kind(&self, tyre: TyreKind) -> [f64; 4] {
        self.kinds[tyre as usize]
    }
}

/// Wheels that share a differential.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Axle {
    /// Its first wheel, and how many it has: one or two.
    pub first: usize,
    pub wheels: usize,
    pub drives: Drives,
}
params! {
    #[derive(serde::Serialize, serde::Deserialize, Debug, Default)]
    pub enum Drives {
        /// They only roll.
        #[default]
        Never = "never",
        /// Once the driver asks for all wheels.
        Asked = "with four-wheel drive",
        Always = "always",
    }
}
impl Axle {
    pub(crate) fn all(&self) -> std::ops::Range<usize> {
        self.first..self.first + self.wheels
    }
    pub(crate) fn pulls(&self, asked: bool) -> bool {
        self.drives == Drives::Always || asked && self.drives == Drives::Asked
    }
}

/// A rod that twists when one of two wheels comes up more than the other. It holds a
/// body level in corners. One that pushes the other way joins the two axles of a bogie:
/// where it takes half the rate of their springs, a beam between them turns freely and
/// both always carry the same.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub wheels: [usize; 2],
    /// N at each of them for every metre between their travels.
    pub rate: f64,
}

params! {
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Steering {
        /// How far the wheels turn to each side.
        pub lock: f64 = 0.56, "lock" [0.02..=1.4, unit::DEGREE, unit::DEGREE.one];
        /// How fast they turn.
        pub rate: f64 = 1., "speed" [0.05..=20., unit::DEGREE_PER_SECOND, 5. * unit::DEGREE.one];
        /// 0 turns all wheels by the same angle. All of it turns each to the circle that it
        /// runs on, so that none scrubs in a tight bend.
        pub circles: f64 = 1., "share of Ackermann" [-1.0..=2., unit::PERCENT, 0.05];
        /// Those circles have their centre abeam of a place so many metres ahead of the
        /// origin.
        pub about: f64 = 0.;
        /// Below the first of these speeds the driver uses all of the lock. Above the second
        /// one they turn a wheel only so far past the way it goes, for more would only
        /// scrub.
        pub walks: [f64; 2] = [4., 12.];
        /// How far past the way that it goes the driver turns a wheel at speed. They can
        /// always steer against a slide.
        pub slips: f64 = 0.22, "angle at speed" [0.01..=1.5, unit::DEGREE, unit::DEGREE.one];
    }
}
impl Steering {
    /// The angle that a driver who asks for `share` of the lock gives the wheels, while
    /// the front ones go `way` rad to the left of straight ahead at a speed.
    pub(crate) fn asks(&self, share: f64, way: f64, speed: f64) -> f64 {
        let full = share.clamp(-1., 1.) * self.lock;
        let [walks, runs] = self.walks;
        let t = ((speed - walks) / (runs - walks)).clamp(0., 1.);
        let free = self.slips + (2. * self.lock) * (1. - t * t * (3. - 2. * t));
        // Near a stand no wheel goes anywhere in particular.
        let way = way * (speed / walks).min(1.);
        let held = full.clamp(way - free, way + free);
        held.clamp(-self.lock, self.lock)
    }
    /// Where a wheel points when the steering stands at an angle.
    pub(crate) fn turns(&self, angle: f64, first: &Mount, m: &Mount) -> f64 {
        let alike = angle * m.steers;
        if self.circles == 0. || m.steers == 0. {
            return alike;
        }
        // The angle is that of a wheel in the middle of the first axle.
        let bend = angle.tan() / (first.at[2] - self.about);
        let own = (bend * (m.at[2] - self.about)).atan2(1. - bend * m.at[0]);
        alike + self.circles * (own - alike)
    }
}
params! {
    /// Systems fitted to the actual vehicle. See DRIVING.md.
    #[derive(serde::Serialize, serde::Deserialize, Debug, Default)]
    pub enum Equipment {
        #[default]
        Mechanical = "mechanical",
        Abs = "anti-lock brakes",
        Traction = "anti-lock and traction control",
    }
}
params! {
    /// What helps the driver.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Aids {
        /// What remains with driving help set to some.
        pub fitted: Equipment = Equipment::Mechanical, "factory equipment";
        /// Time from the first full press to the second. Zero disables the gesture.
        pub double_tap: f64 = 0.4, "double tap" [0.0..=1., "s", 0.01];
        /// The pedal counts as floored from here.
        pub floor: f64 = 0.95, "full pedal" [0.6..=1., unit::PERCENT, 0.01];
        /// Lift this far back towards idle between taps.
        pub lifted: f64 = 0.15, "pedal released" [0.0..=0.5, unit::PERCENT, 0.01];
        /// How long an unattended vehicle must stay still. Zero keeps it awake.
        pub sleep_after: f64 = 1.5, "park after" [0.0..=10., "s", 0.1];
        /// Maximum drift in m/s or rotation in rad/s while settling.
        pub still: f64 = 0.01, "parking speed" [0.001..=0.05, "m/s", 0.001];
        /// Rise or fall of a support or depth of water that wakes it.
        pub wake_depth: f64 = 0.002, "wake depth" [0.0001..=0.01, "m", 0.0001];
        /// Change of moisture under a tyre that wakes it.
        pub wake_moisture: f64 = 0.01, "wake moisture" [0.001..=0.2, unit::PERCENT, 0.001];
        /// Change of load on a tyre that wakes it.
        pub wake_mass: f64 = 0.1, "wake load" [0.01..=1., "kg", 0.01];
        /// They let go of a wheel that is about to lock.
        pub holds_free: bool = true, "anti-lock brakes";
        /// They let go of a wheel at the first slip, and at so much more once it has sunk in:
        /// loose ground only brakes well once the tyre ploughs, so an off-road valve waits
        /// longer there.
        pub slip: Slip = Slip([0.15, 0.55]), "anti-lock slip" [0.02..=3., unit::PERCENT, 0.01];
        /// How deep a wheel has sunk in once they wait all of that.
        pub ploughs: f64 = 0.02, "anti-lock depth" [0.001..=0.5, unit::CENTIMETRE, 0.005];
        /// They do nothing below the first of these speeds and all from the second one on.
        pub walks: [f64; 2] = [2., 4.];
        /// Traction control brakes the faster wheel of a driven axle, and the open
        /// differential then gives the other one the same torque. This much for each rad/s
        /// between them.
        pub catches: f64 = 150., "traction control" [0.0..=3000., "N m s", 10.];
        /// The difference that a tight corner explains, which it lets be.
        pub corner: f64 = 5., "traction control allows" [0.0..=50., "rad/s", 0.5];
        /// The most of the brake that traction control uses.
        pub share: f64 = 0.5, "traction control brakes" [0.0..=1., unit::PERCENT, 0.05];
        /// Reduce drive on loose ground even when both sides spin together.
        pub limits_spin: bool = false, "loose ground traction control";
        /// Tolerated excess tread speed when pulling away, then as a fraction of speed.
        pub launch: f64 = 0.7, "launch slip" [0.05..=5., "m/s", 0.05];
        /// Tolerated slip once rolling.
        pub overspeed: f64 = 0.3, "drive slip" [0.05..=1., unit::PERCENT, 0.01];
        /// Share of sideslip the driver steers into while running straight.
        pub corrects: f64 = 0.8, "countersteer on loose ground" [0.0..=1., unit::PERCENT, 0.05];
        /// Forward speed below which lateral motion needs less correction.
        pub slide_speed: f64 = 2., "countersteer speed floor" [0.1..=10., "m/s", 0.1];
        /// The share of the pedal by which the gears change while the driver has all help and
        /// drives with keys. A key has only a floored pedal, and nobody takes every gear to
        /// its limit. A second quick press does.
        pub unhurried: f64 = 1., "revs before a shift" [0.0..=1., unit::PERCENT, 0.05];
        /// Times idle speed below which an engine without gas stops creeping.
        pub idle_release: f64 = 1.5, "release at idle" [1.0..=3., "×", 0.05];
        /// Until the brakes take hold all the way, and let go.
        pub bites: f64 = 0.15, "brake delay" [0.0..=2., "s", 0.05];
        /// Up to this speed it takes a gear against the way that it rolls. Above it the pedal
        /// for the other direction brakes.
        pub turns_back: f64 = 1.5, "takes reverse below" [0.0..=20., unit::KMH, 1. / 3.6];
        /// The low range goes in below this speed. Makers ask for 3 to 8 km/h.
        pub creeps: f64 = 2.5, "takes low range below" [0.0..=40., unit::KMH, 1. / 3.6];
        /// What an engine that drew water needs in the open until it runs again.
        pub dries: f64 = 2., "dries in" [0.0..=60., "s", 0.5];
    }
}

params! {
    /// Who sits on two wheels and keeps them upright. All they have for that is the
    /// handlebar, and near a stand their feet.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct Rider {
        /// The farthest lean that they ask for.
        pub leans: f64 = 0.80, "lean" [0.05..=1.2, unit::DEGREE, unit::DEGREE.one];
        /// How much of the grip under them they dare to use for a lean.
        pub trusts: f64 = 0.85, "trust in the grip" [0.05..=1.5, unit::PERCENT, 0.05];
        /// How fast they bring a lean about.
        pub quick: f64 = 4.5, "quickness" [0.5..=12., "rad/s", 0.1];
        /// How well they damp it. With little of it they sway.
        pub calm: f64 = 0.9, "calm" [0.1..=3., unit::PERCENT, 0.05];
        /// They ease the throttle until the front wheel comes up no further than this.
        pub lifts: f64 = 0.25, "wheelie" [0.01..=1.5, unit::DEGREE, unit::DEGREE.one];
        /// And as the rear wheel spins: from the first of these shares of the speed on, until
        /// none is left at the second. A wheel that spins holds nothing sideways.
        pub spins: [f64; 2] = [0.15, 0.6];
        /// How much of the throttle they close on ground that keeps the wheels in the air, over
        /// the share of the time that these are there.
        pub minds: f64 = 1., "eases on rough ground" [0.0..=3., "", 0.1];
        /// With this much swing at most they turn their trunk against a machine that tips over,
        /// also in a jump. Back on the ground they have to straighten up again.
        pub throws: f64 = 15., "swing of the body" [0.0..=60., "N m s", 1.];
        /// Below this speed they put a foot down.
        pub stands: f64 = 2.5, "foot down below" [0.3..=8., unit::KMH, 1. / 3.6];
        /// Below this one a foot goes out when the machine tips over.
        pub dabs: f64 = 9., "foot out below" [0.3..=15., unit::KMH, 1. / 3.6];
        /// Where a foot comes down from the centre of mass, to the left.
        pub foot: Vec3 = [0.38, -0.85, -0.07];
        /// What a leg bears.
        pub leg: f64 = 900., "strength of a leg" [1.0..=1e4, "N", 50.];
        /// What of the mass of the body is theirs. Where the machine does not get on they stand
        /// up on both feet and walk it, and then it only carries itself.
        pub weighs: f64 = 75., "weight" [1.0..=200., "kg", 1.];
        /// How hard they push it along then, as far as their boots hold, and lift it.
        pub paddles: f64 = 300., "push of the feet" [0.0..=600., "N", 10.];
        /// Where they plant their boots ahead of their normal stance to lift the bars.
        pub stride: f64 = 0.25, "step forward" [0.0..=0.4, unit::CENTIMETRE, 0.01];
        /// How far past the direction of travel they steer to shear loose ground.
        pub shear_angle: f64 = 0.12, "steering slip on soil" [0.0..=0.4, unit::DEGREE, unit::DEGREE.one];
        /// Share of the usual lean they risk while the ground gives way.
        pub trail: f64 = 0.55, "lean on loose ground" [0.1..=1., unit::PERCENT, 0.05];
        /// The rider walks the machine up to this speed.
        pub pace: f64 = 1.5, "walking speed" [0.3..=3., unit::KMH, 0.5 / 3.6];
        /// How far below a level road the boots can still find a foothold.
        pub reach: f64 = 0.3, "extra leg reach" [0.0..=0.45, unit::CENTIMETRE, 0.01];
        /// Throttle demand at which they push as hard as they can.
        pub effort: f64 = 0.3, "full push at" [0.05..=1., unit::PERCENT, 0.05];
        /// How much of the machine and rider the boots can support together.
        pub lift: f64 = 0.7, "weight on the boots" [0.0..=0.9, unit::PERCENT, 0.05];
        /// Below this speed they use their feet more and the bars less to balance.
        pub crawls: f64 = 2., "balances by steering above" [0.2..=5., "m/s", 0.05];
        /// Lean towards the foot which supports a stopped bike.
        pub leans_on: f64 = 0.025, "resting lean" [0.0..=0.15, unit::DEGREE, 0.005];
        /// How hard the leg pushes back compared with the weight that tips the machine.
        pub holds: f64 = 3., "leg stiffness" [1.0..=8., "", 0.05];
        /// Lean beyond the bend at which a foot comes out.
        pub tips: f64 = 0.06, "foot out from" [0.005..=0.5, unit::DEGREE, 0.005];
        /// Share of rear grip allowed for the throttle.
        pub pulls: f64 = 0.85, "grip for drive" [0.05..=1., unit::PERCENT, 0.05];
        /// Maximum multiple of the expected pull they try before the rear breaks loose.
        pub boldest: f64 = 4., "launch effort" [1.0..=8., "", 0.05];
        /// Share of grip they try to use even on a steep slope.
        pub tries: f64 = 0.5, "minimum launch effort" [0.0..=1., unit::PERCENT, 0.05];
        /// Time over which they remember a wheel leaving the ground.
        pub rough: f64 = 1., "memory of bumps" [0.05..=5., "s", 0.05];
        /// How much time airborne reduces their trust in the next bend.
        pub caution: f64 = 0.8, "caution on bumps" [0.0..=1., unit::PERCENT, 0.05];
        /// Speed at which they stop trying to launch.
        pub goes: f64 = 4., "launch up to" [0.2..=10., "m/s", 0.05];
        /// How hard the rider can turn the machine against their upper body.
        pub trunk: f64 = 250., "body torque" [0.0..=500., "N m", 5.];
        /// Time to bring the upper body back above the machine.
        pub rights: f64 = 0.8, "straightening time" [0.05..=3., "s", 0.05];
        /// Share of the load kept on the front wheel in a bend.
        pub steers: f64 = 0.7, "front load" [0.0..=1., unit::PERCENT, 0.05];
        /// Lean at which they need all of that load.
        pub cares: f64 = 0.25, "full front load at" [0.01..=1., unit::DEGREE, 0.05];
        /// Share of spare grip they count on to stop a lean.
        pub stops: f64 = 0.25, "balance reserve" [0.01..=1., unit::PERCENT, 0.05];
        /// How much a radian of rear slide counts beside a spinning wheel.
        pub swings: f64 = 1.5, "sensitivity to a slide" [0.0..=5., "", 0.05];
        /// Share of the available grip they ask of the front tyre at most.
        pub most: f64 = 0.95, "steering grip" [0.05..=1., unit::PERCENT, 0.05];
        /// Below this speed they judge spin by the excess tread speed alone.
        pub rolls: f64 = 3., "wheelspin reference speed" [0.1..=10., "m/s", 0.05];
        /// Share of brakes dragging when the machine lies on its side.
        pub drags: f64 = 0.03, "fallen brake drag" [0.0..=1., unit::PERCENT, 0.01];
        /// How far ahead the rider anticipates a rising front wheel.
        pub anticipation: f64 = 0.2, "wheelie reaction" [0.0..=1., "s", 0.01];
        /// How much of the spare pull to try before closing the throttle.
        pub reserve: f64 = 0.9, "target pull" [0.1..=1., unit::PERCENT, 0.01];
        /// Minimum opening before accounting for a spinning or lifted wheel.
        pub opening: f64 = 0.05, "minimum opening" [0.0..=1., unit::PERCENT, 0.01];
        /// How quickly the rider opens.
        pub opens: f64 = 3., "opens" [0.1..=30., "1/s", 0.1];
        /// How quickly the rider closes.
        pub closes: f64 = 12., "closes" [0.1..=30., "1/s", 0.1];
        /// How quickly the rider tries harder.
        pub tries_harder: f64 = 1.5, "tries harder" [0.1..=30., "1/s", 0.1];
        /// How quickly the rider lets go.
        pub lets_go: f64 = 6., "lets go" [0.1..=30., "1/s", 0.1];
        /// How quickly the rider stands up.
        pub stands_up: f64 = 1.5, "stands up" [0.1..=30., "1/s", 0.1];
        /// How quickly the rider sits down.
        pub sits_down: f64 = 3., "sits down" [0.1..=30., "1/s", 0.1];
        /// Engine speed relative to the coupled speed at which the rider eases off.
        pub flares: f64 = 1.2, "eases at" [1.0..=3., "", 0.05];
        /// Additional speed ratio at which the throttle closes completely.
        pub flare_span: f64 = 0.4, "flare range" [0.05..=2., "", 0.05];
        /// Length of the contact on the ground.
        pub sole: f64 = oxel_systems::person::boot::SOLE[0], "sole length" [0.1..=0.4, "m", 0.01];
        /// Width of the contact on the ground.
        pub boot: f64 = oxel_systems::person::boot::SOLE[1], "sole width" [0.04..=0.2, "m", 0.01];
        /// Beyond this lean, lying on the frame trips the ignition switch.
        pub falls: f64 = 1.1, "falls from" [0.3..=1.5, unit::DEGREE, unit::DEGREE.one];
        /// How fast they push it back with their feet.
        pub backs: f64 = 1., "walks back at" [0.1..=5., unit::KMH, 0.5 / 3.6];
        /// What their hands, trunk and feet do, and when.
        #[serde(skip)]
        pub ways: crate::ways::Ways = crate::ways::Ways::default(), "how they ride";
    }
}

/// What of an inertia a body can have: whatever is far from one axis is far from one of the
/// others too. A body with more would tumble faster and faster.
pub(crate) fn possible([x, y, z]: Vec3) -> Vec3 {
    [x.min(y + z), y.min(x + z), z.min(x + y)]
}
impl Build {
    /// Foremost and rearmost by the mounts on the frame. Differential
    /// records may be in any order. A checked build has at least one axle.
    pub(crate) fn end_axles(&self) -> [&Axle; 2] {
        let z = |a: &Axle| self.mounts[a.first].at[2];
        let mut front = &self.axles[0];
        let mut rear = front;
        for axle in &self.axles[1..] {
            if z(axle) > z(front) {
                front = axle;
            }
            if z(axle) < z(rear) {
                rear = axle;
            }
        }
        [front, rear]
    }
    /// Whether the solver can take it: a count of wheels that it knows, each of them on
    /// one axle, and numbers that it can divide by.
    pub fn check(&self) -> Result<(), &'static str> {
        let n = self.mounts.len();
        if !matches!(n, 1..=4 | 6 | 8) {
            return Err("a vehicle has 1, 2, 3, 4, 6 or 8 wheels");
        }
        let mut axles = [0_u8; 8];
        for a in &self.axles {
            if !(1..=2).contains(&a.wheels) || a.first >= n || a.wheels > n - a.first {
                return Err("an axle has one or two of the wheels");
            }
            for i in a.all() {
                axles[i] += 1;
            }
        }
        if axles[..n].iter().any(|&a| a != 1) {
            return Err("a wheel is on one axle");
        }
        if self.bars.iter().flat_map(|b| b.wheels).any(|w| w >= n) {
            return Err("a bar joins two of the wheels");
        }
        let heavy = self.body.inertia.iter().chain([&self.body.mass]);
        let turns = self.mounts.iter().flat_map(|m| [&m.mass, &m.inertia]);
        if heavy.chain(turns).any(|v| !(v.is_finite() && *v > 0.)) {
            return Err("every mass and inertia is more than nothing");
        }
        if self.body.inertia.0 != possible(self.body.inertia.0) {
            return Err("a body has no more inertia about one axis than about the others together");
        }
        self.mounts.iter().try_for_each(Mount::check)?;
        self.check_controls()
    }
    fn check_controls(&self) -> Result<(), &'static str> {
        let Steering {
            lock,
            rate,
            circles,
            about,
            walks,
            ..
        } = self.steering;
        if !((0. ..1.5).contains(&lock) && rate >= 0. && rises(walks)) {
            return Err("steering has a lock below a right angle, a speed and two limits");
        }
        if circles != 0. && self.mounts[0].at[2] == about {
            return Err("the circles have their centre behind the first axle");
        }
        let Aids { ploughs, walks, .. } = self.aids;
        if !(ploughs > 0. && rises(walks)) {
            return Err("the anti-lock valve has a depth and two speeds");
        }
        let aids = self.aids;
        if !(aids.lifted >= 0.
            && aids.lifted < aids.floor
            && aids.floor <= 1.
            && aids.double_tap >= 0.)
        {
            return Err("the second press needs a release below full throttle and a time");
        }
        if !(self.aids.launch > 0. && self.aids.overspeed > 0.) {
            return Err("traction control needs positive launch and rolling slip");
        }
        let Gears {
            ratios, coupling, ..
        } = &*self.gears;
        let turns = ratios.iter().all(|&r| r > 0.);
        let couples = coupling.slips.len() > 1 && coupling.keeps > 0.;
        if ratios.is_empty() || !turns || !couples {
            return Err("a gearbox has a gear and a coupling");
        }
        let Some(r) = &self.rider else {
            return Ok(());
        };
        let [front, rear] = self.mounts[..] else {
            return Err("somebody balances on two wheels");
        };
        let sizes = [
            r.leans,
            r.trusts,
            r.quick,
            r.lifts,
            r.stands,
            r.dabs,
            r.foot[0],
            r.leg,
            r.weighs,
            r.pace,
            r.effort,
            r.backs,
            r.calm,
            r.crawls,
            r.tips,
            r.rough,
            r.goes,
            r.rights,
            r.cares,
            r.rolls,
            r.flare_span,
        ];
        let sizes = sizes.iter().all(|&v| v > 0.)
            // The sole is sampled on a grid when fitting a saved rider.
            && (0.01..=0.5).contains(&r.sole)
            && (0.01..=0.5).contains(&r.boot)
            && r.minds >= 0.
            && r.throws >= 0.
            && r.boldest >= 1.
            && r.trunk >= 0.
            && r.holds >= 0.
            && r.most >= 0.
            && r.stops >= 0.;
        if front.at[2] <= rear.at[2] || !rises(r.spins) || !sizes {
            return Err("a rider has the first wheel in front and a foot on the left");
        }
        Ok(())
    }
    /// Height of its origin over a hard, level road while it stands.
    pub fn height(&self) -> f64 {
        let rests = |m: &Mount| {
            let [_, y, _] = m.at;
            -(y + m.way[1] * m.spring.stands) + m.tyre.radius - m.squeezed()
        };
        self.mounts
            .iter()
            .map(rests)
            .fold(f64::NEG_INFINITY, f64::max)
    }
    /// Half the length and half the width of what can run into things, m.
    pub fn reach(&self) -> f64 {
        let far = |p: &Vec3| norm([p[0], 0., p[2]]);
        let points = self.body.points.iter().map(far);
        let wheels = self.mounts.iter().map(|m| far(&m.at) + m.tyre.radius);
        points.chain(wheels).fold(0., f64::max)
    }
}
