//! Vehicles of `oxel-vehicle` beside the pickup of the world. Each is a guest that moves
//! itself: the ground gives way to its wheels, its springs move, and somebody sits in it
//! while the player drives. A new one is a [`Sort`] and a card.
mod model;
mod rig;
pub mod seat;

use super::{
    Camera, Card, Craft, Engine, Eye, Helm, Shape, Shown, Switch,
    bumps::{Mover, Moves},
    coats::Coated,
};
use oxel_ground::{
    Controls, Domain, Ground, Guest, Location, Road,
    systems::{
        Body, Push,
        params::{Params, Tuned},
        pieces::Pieces,
    },
};
use oxel_vehicle::{
    Build, Vehicle, fleet,
    rigid::{GRAVITY, Lent, Power},
    tuning::Tuning,
};
use rig::Rig;
use std::sync::{Arc, LazyLock};

pub const CREDIT: &str = include_str!("../../../../../crates/oxel-vehicle/assets/ATTRIBUTION.md");

/// What one kind of vehicle is.
#[derive(Clone, Copy)]
struct Sort {
    build: fn() -> Arc<Build>,
    /// Where the build counts from in the axes of the model.
    middle: [f64; 3],
    /// Made by `tools/vehicles/convert.py`. Without one it is drawn from its numbers.
    model: Option<&'static [u8]>,
    /// The ground knows its wheels by the numbers from here on.
    first: usize,
    sits: rig::Sits,
}

/// The view of whoever drives it.
const fn seat(name: &'static str, at: [f64; 3]) -> Eye {
    Eye {
        name,
        at,
        down: 0.1,
    }
}
const fn card(
    key: &'static str,
    label: &'static str,
    range: f64,
    lift: f64,
    build: fn() -> Box<dyn Craft>,
    shapes: fn() -> Vec<Shape>,
    hooks: &'static [[f64; 3]],
) -> Card {
    Card {
        key,
        label,
        stick: ["Throttle, reverse", "Steer", "Brake"],
        keys: &[],
        help: &[],
        camera: Camera {
            range,
            lift,
            behind: true,
        },
        eyes: &[],
        reach: 5.,
        only: None,
        build,
        shapes,
        hooks,
        switches: &[],
        bench: false,
    }
}
pub const MOTORCYCLE: Card = Card {
    eyes: &[seat("Rider", [0., 0.8, -0.03])],
    stick: ["Throttle, back", "Lean", "Brake"],
    ..card(
        "motorcycle",
        "Motorcycle",
        5.2,
        0.35,
        || Box::new(Rolls::new(&BIKE)),
        || BIKE.shapes(),
        &[[0., -0.3, 0.6], [0., 0., -0.9]],
    )
};
pub const BUGGY: Card = Card {
    eyes: &[seat("Seat", [0.32, 0.865, -0.03])],
    switches: &[Switch::Lock],
    ..card(
        "buggy",
        "Buggy",
        7.5,
        0.4,
        || Box::new(Rolls::new(&RAIL)),
        || RAIL.shapes(),
        &[[0., 0.05, 2.35], [0., 0.1, -1.8]],
    )
};
pub const SIXWHEELER: Card = Card {
    eyes: &[seat("Cab", [0.42, 0.865, 1.115])],
    switches: &[Switch::FourWheels, Switch::LowRange, Switch::Lock],
    ..card(
        "sixwheeler",
        "Six-wheeler",
        10.,
        0.8,
        || Box::new(Rolls::new(&SIX)),
        || SIX.shapes(),
        &[[0., -0.4, 2.8], [0., -0.4, -2.5]],
    )
};
pub const RALLY: Card = Card {
    eyes: &[
        Eye {
            name: "Bonnet",
            at: [0., 0.65, 0.5],
            down: 0.,
        },
        seat("Cab", [0.33, 0.735, -0.32]),
    ],
    switches: &[Switch::Lock],
    ..card(
        "rally",
        "Rally car",
        7.,
        0.45,
        || Box::new(Rolls::new(&GRAVEL)),
        || GRAVEL.shapes(),
        &[[0., -0.15, 1.95], [0., -0.1, -1.95]],
    )
};

/// What the dashboard shows of an engine.
pub fn engine(power: &Power) -> Engine {
    Engine {
        turns: power.drive.crank,
        limit: power.make.limit,
        gear: Some(power.drive.gear),
        stalled: !power.drive.motor.fires,
    }
}

/// A kind with its drawn parts.
struct Kind {
    sort: Sort,
    rig: Rig,
}
impl Kind {
    fn new(sort: Sort) -> Self {
        let rig = Rig::new(&(sort.build)(), sort.middle, sort.model);
        Self { sort, rig }
    }
    fn shapes(&self) -> Vec<Shape> {
        self.rig.shapes()
    }
}
macro_rules! model {
    ($name:literal) => {
        Some(include_bytes!(concat!(
            "../../../../../crates/oxel-vehicle/assets/",
            $name,
            ".glb"
        )))
    };
}
/// All kinds, in the order of the statics below.
const fn sorts() -> [Sort; 4] {
    use rig::Sits::*;
    [
        Sort {
            build: fleet::motorcycle,
            middle: fleet::MOTORCYCLE_MIDDLE,
            model: model!("motorcycle"),
            first: 8,
            sits: Astride,
        },
        Sort {
            build: fleet::buggy,
            middle: fleet::BUGGY_MIDDLE,
            model: model!("buggy"),
            first: 16,
            sits: Inside,
        },
        Sort {
            build: fleet::sixwheeler,
            middle: fleet::SIXWHEELER_MIDDLE,
            model: model!("sixwheeler"),
            first: 24,
            sits: Inside,
        },
        Sort {
            build: fleet::rally,
            middle: fleet::RALLY_MIDDLE,
            model: model!("rally"),
            first: 32,
            sits: Inside,
        },
    ]
}
static BIKE: LazyLock<Kind> = LazyLock::new(|| Kind::new(sorts()[0]));
static RAIL: LazyLock<Kind> = LazyLock::new(|| Kind::new(sorts()[1]));
static SIX: LazyLock<Kind> = LazyLock::new(|| Kind::new(sorts()[2]));
static GRAVEL: LazyLock<Kind> = LazyLock::new(|| Kind::new(sorts()[3]));

/// One of them in the world.
struct Rolls {
    kind: &'static Kind,
    with: Vehicle,
    /// What the menu can turn, and what of it the vehicle has already.
    tuned: Tuned<Tuning>,
    fitted: u64,
    /// What its places count from. It follows the vehicle.
    origin: Location,
    controls: Controls,
    /// Somebody sits in it.
    manned: bool,
    placed: u64,
    solid: Pieces,
    /// Seconds of the last step.
    dt: f64,
    /// Seconds for which it has not moved, and how high the ground lay under its wheels.
    still: f64,
    beds: [f64; 8],
}
/// It sleeps after so many seconds, once it is slower than this in m/s and rad/s, and wakes
/// up when the ground under a wheel moves by so many metres.
const SLEEPS: f64 = 1.5;
const CREEPS: f64 = 0.01;
const SHIFTS: f64 = 0.002;
impl Rolls {
    fn new(kind: &'static Kind) -> Self {
        let build = (kind.sort.build)();
        let solid = build.pieces();
        Self {
            kind,
            tuned: Tuned::new(Tuning::of(&build)),
            fitted: 0,
            with: Vehicle {
                first: kind.sort.first,
                coated: true,
                ..Vehicle::new(build)
            },
            origin: Location::ZERO,
            controls: Controls::default(),
            manned: false,
            placed: 0,
            solid,
            dt: 1. / 60.,
            still: 0.,
            beds: [0.; 8],
        }
    }
    /// Count how long it has stood still with nobody in it.
    fn settle(&mut self, road: &mut dyn Road, dt: f64) {
        let v = &mut self.with;
        let moves = v
            .speed()
            .max(oxel_ground::systems::math::norm(v.angular_velocity));
        let falls = !v.chassis_grounded && v.wheels.iter().all(|w| !w.grounded);
        if self.manned || moves > CREEPS || falls {
            self.still = 0.;
            return;
        }
        self.still += dt;
        if self.still >= SLEEPS {
            (v.velocity, v.angular_velocity) = ([0.; 3], [0.; 3]);
            for (w, bed) in v.wheels.iter_mut().zip(&mut self.beds) {
                (w.velocity, w.omega, w.travel_rate) = ([0.; 3], 0., 0.);
                let here = road.sample(w.position[0], w.position[2]);
                *bed = here.height + self.origin.local[1];
            }
        }
    }
    fn at(&self) -> Location {
        self.origin.translated(self.with.position)
    }
}
/// The ground as it lies around a place, for somebody who only looks.
struct Lies<'a>(&'a Domain, Location);
impl Ground for Lies<'_> {
    fn sample(&self, x: f64, z: f64) -> oxel_ground::systems::ground::Surface {
        let here = self.0.sample(self.1.translated([x, 0., z]));
        oxel_ground::systems::ground::Surface {
            height: here.height - self.1.local[1],
            water_depth: here.water,
            ..Default::default()
        }
    }
}
impl Road for Lies<'_> {}

impl Craft for Rolls {
    fn place(&mut self, world: &mut Domain, at: Location, heading: f64) {
        self.origin = at;
        self.with.position = [0.; 3];
        self.with.relocate(0., 0., heading, &Lies(world, at));
        world.let_go(self.with.first);
        self.placed += 1;
        self.still = 0.;
    }
    fn recover(&mut self, world: &mut Domain, _: Location, heading: f64) {
        let [x, z] = self.with.dry(&Lies(world, self.origin));
        self.place(world, self.origin.translated([x, 0., z]), heading);
    }
    fn steer(&mut self, helm: Option<&Helm>, _: f64) {
        self.manned = helm.is_some();
        if self.manned {
            self.still = 0.;
        }
        // Whoever gets out pulls the brake.
        self.controls = match helm {
            Some(helm) => helm.controls,
            None => Controls {
                throttle: 0.,
                steer: 0.,
                brake: true,
                ..self.controls
            },
        };
    }
    fn act(&mut self, world: &mut Domain, dt: f64) {
        self.dt = dt;
        if self.tuned.news(&mut self.fitted) {
            self.with.rebuild(self.tuned.build());
            self.still = 0.;
        }
        let at = self.at();
        let above = (at.local[1] - world.sample(at).height).max(0.);
        let graph = world.graph();
        self.with.air = graph.look(&world.ports().air).at(at, above, graph.now());
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::Itself(self)
    }
    fn params(&mut self) -> Option<&mut dyn Params> {
        Some(&mut self.tuned)
    }
    fn wears(&mut self, _: &mut Domain, coats: &[Option<Arc<Coated>>]) {
        let mut all = [[0f64; 2]; 8];
        for (part, wheel) in self.kind.rig.rolling() {
            let Some(coat) = coats.get(part).and_then(Option::as_ref) else {
                continue;
            };
            let [kg, full] = coat.rides();
            all[wheel] = [all[wheel][0] + kg, all[wheel][1].max(full)];
        }
        for (wheel, [kg, full]) in all.iter().enumerate().take(self.with.wheels.len()) {
            self.with.wears(wheel, *kg, *full);
        }
    }
    fn source<'a>(&'a self, _: &'a Domain) -> Option<crate::sound::Source<'a>> {
        Some(crate::sound::Source::Road(&self.with))
    }
    fn show(&self, _: &Domain) -> Shown {
        let v = &self.with;
        let at = self.at();
        Shown {
            turn: v.orientation,
            velocity: v.velocity,
            placed: self.placed,
            rolls: v.speed() > super::STEP_OUT,
            parts: self.kind.rig.parts(
                v,
                rig::Shows {
                    manned: self.manned,
                },
                at,
            ),
            seated: self
                .manned
                .then(|| self.kind.rig.driver(v, at, self.kind.sort.sits))
                .into_iter()
                .collect(),
            engine: Some(engine(&v.power)),
            ..Shown::new(
                Card::find(self.card()).expect("every kind has a card in the fleet"),
                at,
            )
        }
    }
}
impl Rolls {
    fn card(&self) -> &'static str {
        let own = std::ptr::from_ref(self.kind);
        [
            (&BIKE, MOTORCYCLE.key),
            (&RAIL, BUGGY.key),
            (&SIX, SIXWHEELER.key),
            (&GRAVEL, RALLY.key),
        ]
        .into_iter()
        .find(|(kind, _)| std::ptr::eq(own, &raw const ***kind))
        .map_or(MOTORCYCLE.key, |(_, key)| key)
    }
}
impl Guest for Rolls {
    fn at(&self) -> Location {
        Rolls::at(self)
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        for wheel in &self.with.wheels {
            hold(self.origin.translated(wheel.position));
        }
    }
    fn rests(&self, ground: &dyn Ground, origin: Location) -> bool {
        if self.still < SLEEPS {
            return false;
        }
        self.with.wheels.iter().zip(&self.beds).all(|(w, bed)| {
            let [x, _, z] = self.origin.translated(w.position).relative_to(origin);
            let here = ground.sample(x, z);
            let rose = here.height + origin.local[1] - bed;
            here.water_depth < SHIFTS && rose.abs() < SHIFTS
        })
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!("it asks for the road in `drive`")
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        let moved = self.origin.relative_to(origin);
        self.with.translate(moved);
        self.origin = origin;
        if self.still >= SLEEPS {
            // Something woke it up.
            self.still = 0.;
        }
        self.with.step(dt, self.controls.into(), &mut Lent(road));
        self.settle(road, dt);
    }
}
impl Mover for Rolls {
    fn solid(&mut self) -> Vec<(Body, Pieces)> {
        let v = &self.with;
        let ([x, y, z], [a, b, c]) = (v.velocity, v.angular_velocity);
        let falls = !v.chassis_grounded && v.wheels.iter().all(|w| !w.grounded);
        let body = Body {
            at: self.at(),
            turn: v.orientation,
            twist: [x, y, z, a, b, c],
            mobility: v.mobility(),
            free: [
                0.,
                if falls { -GRAVITY * self.dt } else { 0. },
                0.,
                0.,
                0.,
                0.,
            ],
        };
        vec![(body, self.solid.clone())]
    }
    fn shove(&mut self, _: usize, push: Push) {
        self.still = 0.;
        let [x, y, z, a, b, c] = push.six;
        self.with.apply_wrench([x, y, z], [a, b, c]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Column;

    #[test]
    fn a_parked_one_sleeps_until_somebody_pushes_it_or_the_ground_gives_way() {
        const DT: f64 = 1. / 60.;
        for kind in [&BIKE, &RAIL, &SIX, &GRAVEL] {
            let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
            let mut craft = Rolls::new(kind);
            craft.place(&mut world, Location::ZERO, 0.);
            let mut run = |craft: &mut Rolls, seconds: f64| {
                for _ in 0..(seconds / DT) as usize {
                    craft.steer(None, DT);
                    craft.act(&mut world, DT);
                    world.step_among(DT, Controls::default(), Some(craft.at()), &mut [craft]);
                }
            };
            let name = craft.with.build.name;
            run(&mut craft, 8.);
            assert!(craft.still >= SLEEPS, "{name} finds no rest");
            let at = craft.at();
            run(&mut craft, 1.);
            assert_eq!(craft.at(), at, "{name} moves in its sleep");
            let push = 2. * craft.with.mass();
            craft.shove(
                0,
                Push {
                    six: [0., 0., push, 0., 0., 0.],
                    ..Default::default()
                },
            );
            run(&mut craft, 0.1);
            assert!(craft.with.speed() > 0.1, "{name} sleeps through a push");
            run(&mut craft, 8.);
            assert!(craft.still >= SLEEPS, "{name} finds no rest again");
            craft.beds[0] -= 0.01;
            run(&mut craft, DT);
            assert!(craft.still < SLEEPS, "{name} hangs over a hole");
        }
    }
}
