//! What can be tuned on a vehicle while it drives: every number of its [`Build`] that a
//! player may want to turn, its engine and its gears.
//!
//! ```
//! use oxel_systems::params::{Order, Tuned, Value};
//! use oxel_vehicle::{Vehicle, fleet, tuning::Tuning};
//!
//! let mut car = Vehicle::new(fleet::rally());
//! let mut tuned = Tuned::new(Tuning::of(&car.build));
//! let order = Order::Set("engine/power".into(), Value::Number(2.));
//! assert!(order.obey(&mut tuned).is_empty());
//! // It goes on from where it is.
//! car.rebuild(tuned.build());
//! assert_eq!(car.power.make.size, 2. * fleet::rally().engine.size);
//! ```
use crate::build::{Axes, Axle, Bar, Build, Drives, Mount, Throttle, TreadDesign, possible};
use oxel_burn::{
    gears::{Coupling, Gears},
    piston::{Make, rpm},
};
use oxel_systems::{
    params,
    params::{Part, Ranged, Spec, Unit, Walk, unit},
};
use std::sync::Arc;

params! {
    /// An engine, by what a driver feels of it.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Engine {
        /// Beside that of the engine as it was made. More power comes from a larger engine,
        /// which is heavier to turn, with a clutch that holds more.
        pub power: f64 = 1., "power" [0.05..=20., unit::PERCENT, 0.05];
        /// Its turns without a load.
        pub idle: f64 = rpm(600.), "idle speed" [rpm(300.)..=rpm(2500.), unit::RPM, rpm(50.)];
        /// It never turns faster than this.
        pub limit: f64 = rpm(5800.), "speed limit" [rpm(2600.)..=rpm(2e4), unit::RPM, rpm(100.)];
        /// Of crank and flywheel. With little of it the engine jumps at the pedal and stalls
        /// easily.
        pub inertia: f64 = 0.25, "inertia" [0.002..=10., "kg m²", 0.005];
        /// From here on its valves hold back the air, so that it gets weaker. An engine for
        /// races has it far up.
        pub breathes: f64 = rpm(3500.), "breathes freely up to" [rpm(1000.)..=rpm(2e4), unit::RPM, rpm(100.)];
        /// Fuel beside what its air can burn, with the throttle wide open. Above 1 it is
        /// lean.
        pub mixture: f64 = 0.88, "air to fuel" [0.6..=1.2, "", 0.01];
        /// Of its starter as it takes hold.
        pub starter: f64 = 160., "starter" [0.0..=2e3, "N m", 10.];
        /// It gets no more fuel above this speed of the vehicle.
        pub governed: f64 = 45., "top speed" [1.0..=200., unit::KMH, 5. / 3.6];
    }
}
params! {
    /// A gearbox, its clutch or its converter.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Gearbox {
        /// Turns of the engine for one of the shaft behind the box, in each gear.
        pub ratios: Ratios = Ratios(vec![]), "gear";
        /// The same in reverse.
        pub reverse: f64 = 3., "reverse" [0.2..=20., "", 0.05];
        /// Turns of that shaft for one of the wheels. More pulls harder and is slower.
        pub axle: f64 = 3.2, "final drive" [0.3..=40., "", 0.05];
        /// How much slower and stronger the wheels turn in low range.
        pub low: f64 = 1., "low range" [1.0..=10., "", 0.05];
        /// Turns of the engine at which it takes the next gear, first with a closed throttle
        /// and then with an open one.
        pub shifts: Throttle = Throttle([rpm(1700.), rpm(5500.)]), "shifts up at" [rpm(800.)..=rpm(2e4), unit::RPM, rpm(100.)];
        /// It takes the gear below at this share of them.
        pub drops: f64 = 0.48, "shifts down at" [0.1..=0.9, unit::PERCENT, 0.01];
        /// From one gear to the next.
        pub takes: f64 = 0.4, "shift time" [0.0..=3., "s", 0.05];
        /// Somebody opens a clutch to shift. An automatic goes on pulling.
        pub cuts: bool = false, "clutch opens to shift";
        /// The most that the clutch holds, or the plates that bridge a converter.
        pub holds: f64 = 600., "clutch" [5.0..=2e4, "N m", 10.];
    }
}

/// One for each gear.
#[derive(Clone, Debug, PartialEq)]
pub struct Ratios(pub Vec<f64>);
impl Part for Ratios {
    fn walk(&mut self, made: &Self, _: &'static Spec, to: &mut Walk<'_>) {
        static GEAR: Spec = Spec::new(
            "gear",
            "Turns of the engine for one of the shaft behind the box.",
        )
        .within(&(0.1..=20.))
        .shown(Unit { sign: "", one: 1. }, 0.05);
        for (i, (now, made)) in self.0.iter_mut().zip(&made.0).enumerate() {
            to.group(i + 1, |to| now.walk(made, &GEAR, to));
        }
    }
}

impl Engine {
    fn of(make: &Make, governed: f64) -> Self {
        Self {
            power: 1.,
            idle: make.idle,
            limit: make.limit,
            inertia: make.inertia,
            breathes: rpm(1000.) * make.chokes[1],
            mixture: make.rich,
            starter: make.starter[0],
            governed,
        }
    }
    fn make(&self, like: &Make) -> Make {
        let k = self.power;
        Make {
            size: k * like.size,
            manifold: k * like.manifold,
            throttle: k * like.throttle,
            block: k * like.block,
            cooler: k * like.cooler,
            inertia: k * self.inertia,
            starter: [k * self.starter, like.starter[1]],
            idle: self.idle,
            limit: self.limit,
            chokes: [like.chokes[0], self.breathes / rpm(1000.)],
            rich: self.mixture,
            ..like.clone()
        }
    }
}
impl Gearbox {
    fn of(gears: &Gears) -> Self {
        let g = gears.clone();
        Self {
            ratios: Ratios(g.ratios),
            reverse: g.reverse,
            axle: g.axle,
            low: g.low,
            shifts: Throttle(g.shifts),
            drops: g.drops,
            takes: g.takes,
            cuts: g.cuts,
            holds: g.coupling.grip[1],
        }
    }
    /// For an engine that is `power` times as strong.
    fn make(&self, like: &Gears, power: f64) -> Gears {
        let coupling = &like.coupling;
        let [grows, _] = coupling.grip;
        let slips = coupling.slips.iter();
        Gears {
            ratios: self.ratios.0.clone(),
            reverse: self.reverse,
            axle: self.axle,
            low: self.low,
            shifts: self.shifts.0,
            drops: self.drops,
            takes: self.takes,
            cuts: self.cuts,
            coupling: Coupling {
                // The torque that it passes on goes with one over the square of K.
                slips: slips
                    .map(|&[at, k, more]| [at, k / power.sqrt(), more])
                    .collect(),
                grip: [power * grows, power * self.holds],
                ..coupling.clone()
            },
        }
    }
}

/// A build with all that can be tuned on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tuning {
    build: Build,
    engine: Engine,
    gearbox: Gearbox,
    /// Of its body as it was made, kg.
    mass: f64,
    air_down: bool,
}
impl Tuning {
    pub fn of(build: &Build) -> Self {
        Self {
            engine: Engine::of(&build.engine, build.governed),
            gearbox: Gearbox::of(&build.gears),
            mass: build.body.mass,
            air_down: false,
            build: build.clone(),
        }
    }
    /// The build as it is tuned now.
    pub fn build(&self) -> Arc<Build> {
        let mut build = self.build.clone();
        if self.air_down {
            crate::fleet::air_down(&mut build.mounts);
        }
        build.engine = Arc::new(self.engine.make(&build.engine));
        build.gears = Arc::new(self.gearbox.make(&build.gears, self.engine.power));
        build.governed = self.engine.governed;
        let more = build.body.mass / self.mass;
        build.body.inertia = Axes(possible(build.body.inertia.map(|i| i * more)));
        Arc::new(build)
    }
}
impl Part for Tuning {
    fn walk(&mut self, made: &Self, spec: &'static Spec, to: &mut Walk<'_>) {
        to.group("engine", |to| self.engine.walk(&made.engine, spec, to));
        to.group("gearbox", |to| self.gearbox.walk(&made.gearbox, spec, to));
        if made
            .build
            .mounts
            .iter()
            .all(|m| m.tyre.design == TreadDesign::Cargo)
        {
            static AIR: Spec = Spec::new(
                "air down for mud",
                "Fit 0.5 bar tyres on all axles for slow travel on soft ground. Switch off to restore the pressure, stiffness and damping sliders.",
            );
            to.group(AIR.name, |to| self.air_down.walk(&made.air_down, &AIR, to));
        }
        let (now, made) = (&mut self.build, &made.build);
        to.group("body", |to| now.body.walk(&made.body, spec, to));
        for (i, axle) in now.axles.iter_mut().enumerate() {
            let name = Place(i, made.axles.len(), axle.wheels);
            to.group(name, |to| {
                drives(&mut axle.drives, made.axles[i].drives, to);
                wheels(axle, &mut now.mounts, &made.mounts, to);
                for (bar, made) in now.bars.iter_mut().zip(&made.bars) {
                    if bar.wheels.iter().all(|w| axle.all().contains(w)) {
                        rod(bar, made, to);
                    }
                }
            });
        }
        to.group("steering", |to| {
            now.steering.walk(&made.steering, spec, to);
            if now.rider.is_none() {
                speeds(&mut now.steering.walks, &made.steering.walks, &STEERING, to);
            }
        });
        to.group("grip", |to| now.grips.walk(&made.grips, spec, to));
        to.group("driver aids", |to| {
            now.aids.walk(&made.aids, spec, to);
            speeds(&mut now.aids.walks, &made.aids.walks, &ABS, to);
        });
        if let (Some(now), Some(made)) = (&mut now.rider, &made.rider) {
            to.group("rider", |to| {
                now.walk(made, spec, to);
                // Keep the two thresholds ordered even when both are turned to an end.
                static EASE: Spec = Spec::new(
                    "ease at wheelspin",
                    "Slip at which the rider starts closing the throttle.",
                )
                .within(&(0.01..=0.35))
                .shown(unit::PERCENT, 0.01);
                static CUT: Spec = Spec::new(
                    "cut at wheelspin",
                    "Slip at which they pull the clutch all the way.",
                )
                .within(&(0.36..=1.5))
                .shown(unit::PERCENT, 0.01);
                for (i, threshold) in [&EASE, &CUT].into_iter().enumerate() {
                    to.group(threshold.name, |to| {
                        now.spins[i].walk(&made.spins[i], threshold, to)
                    });
                }
            });
        }
    }
}

// Non-overlapping ranges keep both ramps rising even at the ends of the sliders.
static STEERING: [Spec; 2] = [
    Spec::new(
        "full lock below",
        "Until here the driver uses all the available steering.",
    )
    .within(&(0.1..=8.))
    .shown(unit::KMH, 1. / 3.6),
    Spec::new(
        "limit above",
        "Here the steering reaches its limit for a fast road.",
    )
    .within(&(8.1..=60.))
    .shown(unit::KMH, 1. / 3.6),
];
static ABS: [Spec; 2] = [
    Spec::new(
        "anti-lock starts",
        "Slower than this the brakes can hold a wheel still.",
    )
    .within(&(0.1..=3.))
    .shown(unit::KMH, 1. / 3.6),
    Spec::new(
        "anti-lock fully on",
        "From here the valve enforces the whole slip limit.",
    )
    .within(&(3.1..=15.))
    .shown(unit::KMH, 1. / 3.6),
];
fn speeds(now: &mut [f64; 2], made: &[f64; 2], pair: &'static [Spec; 2], to: &mut Walk<'_>) {
    for (i, spec) in pair.iter().enumerate() {
        to.group(spec.name, |to| now[i].walk(&made[i], spec, to));
    }
}

/// What an axle is called: its number, of how many, and how many wheels it has.
struct Place(usize, usize, usize);
impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self(i, all, wheels) = *self;
        let what = if wheels == 1 { "wheel" } else { "axle" };
        match (i, all) {
            (0, _) => write!(f, "front {what}"),
            (i, _) if i + 1 == all => write!(f, "rear {what}"),
            (_, 3) => write!(f, "middle {what}"),
            _ => write!(f, "{what} {}", i + 1),
        }
    }
}
fn drives(now: &mut Drives, made: Drives, to: &mut Walk<'_>) {
    static DRIVES: Spec = Spec::new("driven", "Whether the engine turns these wheels.");
    to.group(DRIVES.name, |to| now.walk(&made, &DRIVES, to));
}
fn rod(now: &mut Bar, made: &Bar, to: &mut Walk<'_>) {
    static BAR: Spec = Spec::new(
        "anti-roll bar",
        "Pushes against one wheel coming up more than the other. It holds the body level in a \
         bend.",
    )
    .within(&(0.0..=5e5))
    .shown(NEWTON_PER_METRE, 500.);
    to.group(BAR.name, |to| now.rate.walk(&made.rate, &BAR, to));
}
const NEWTON_PER_METRE: Unit = Unit {
    sign: "N/m",
    one: 1.,
};
/// Those of one axle are alike but for their side.
fn wheels(axle: &Axle, now: &mut [Mount], made: &[Mount], to: &mut Walk<'_>) {
    static WHEEL: Spec = Spec::new("", "");
    let (first, others) = now[axle.all()].split_at_mut(1);
    let was = first[0];
    first[0].walk(&made[axle.first], &WHEEL, to);
    if first[0] == was {
        return;
    }
    for other in others {
        *other = Mount {
            at: other.at,
            pivot: other.pivot,
            way: other.way,
            kingpin: other.kingpin,
            ..first[0]
        };
    }
}
