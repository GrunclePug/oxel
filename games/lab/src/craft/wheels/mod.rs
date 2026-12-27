//! Vehicles of `oxel-vehicle` beside the pickup of the world. Each is a guest that moves
//! itself: the ground gives way to its wheels, its springs move, and somebody sits in it
//! while the player drives. The table below ties each build to its card.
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
    Build, Detail, Vehicle, fleet,
    rigid::{Lent, Parking, Power},
    traffic::Candidate,
    tuning::Tuning,
};
use rig::Rig;
use std::sync::{Arc, LazyLock};

pub const CREDIT: &str = include_str!("../../../../../crates/oxel-vehicle/assets/ATTRIBUTION.md");

/// What one kind of vehicle is.
#[derive(Clone, Copy)]
struct Sort {
    key: &'static str,
    build: fn() -> Arc<Build>,
    /// Where the build counts from in the axes of the model.
    middle: [f64; 3],
    /// Made by the builders under `tools/vehicles`. Without one it is drawn from its numbers.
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
        keys: &[egui::Key::B],
        help: &[("Handbrake", "B")],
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
/// Each entry binds its card, model joints and physics. The same key names the
/// asset, the build and the entry in replays. Leave eight tracks per vehicle.
macro_rules! road_fleet {
    ($($card:ident, $kind:ident, $key:ident, $middle:ident, $first:literal, $sits:ident,
       $label:literal, $range:literal, $lift:literal, $hooks:expr, {$($overrides:tt)*};)*) => {
        $(
            static $kind: LazyLock<Kind> = LazyLock::new(|| Kind::new(Sort {
                key: stringify!($key),
                build: fleet::$key,
                middle: fleet::$middle,
                model: Some(include_bytes!(concat!(
                    "../../../../../crates/oxel-vehicle/assets/", stringify!($key), ".glb"
                ))),
                first: $first,
                sits: rig::Sits::$sits,
            }));
            pub const $card: Card = Card {
                $($overrides)*
                ..card(stringify!($key), $label, $range, $lift,
                    || Box::new(Rolls::new(&$kind)), || $kind.shapes(), $hooks)
            };
        )*
        #[cfg(test)]
        fn kinds() -> impl Iterator<Item = &'static Kind> {
            [$(&*$kind),*].into_iter()
        }
    };
}

const fn bonnet(at: [f64; 3]) -> Eye {
    Eye {
        name: "Bonnet",
        at,
        down: 0.,
    }
}

// Positions in a card are relative to the sprung centre, unlike the joints.
const fn sedan_at(x: f64, y: f64, z: f64) -> [f64; 3] {
    let [a, b, c] = fleet::SEDAN_MIDDLE;
    [x - a, y - b, z - c]
}

road_fleet! {
    MOTORCYCLE, BIKE, motorcycle, MOTORCYCLE_MIDDLE, 8, Astride,
    "Motorcycle", 5.2, 0.35, &[[0., -0.3, 0.6], [0., 0., -0.9]], {
        eyes: &[seat("Rider", [0., 0.8, -0.03])],
        stick: ["Throttle, back", "Lean", "Brake"],
    };
    BUGGY, RAIL, buggy, BUGGY_MIDDLE, 16, Inside,
    "Buggy", 7.5, 0.4, &[[0., 0.05, 2.35], [0., 0.1, -1.8]], {
        eyes: &[seat("Seat", [0.32, 0.865, -0.03])],
        switches: &[Switch::Lock],
    };
    SIXWHEELER, SIX, sixwheeler, SIXWHEELER_MIDDLE, 24, Inside,
    "Six-wheeler", 10., 0.8, &[[0., -0.4, 2.8], [0., -0.4, -2.5]], {
        eyes: &[seat("Cab", [0.42, 0.865, 1.115])],
        switches: &[Switch::FourWheels, Switch::LowRange, Switch::Lock],
    };
    RALLY, GRAVEL, rally, RALLY_MIDDLE, 32, Inside,
    "Rally car", 7., 0.45, &[[0., -0.15, 1.95], [0., -0.1, -1.95]], {
        eyes: &[bonnet([0., 0.65, 0.5]), seat("Cab", [0.33, 0.735, -0.32])],
        switches: &[Switch::Lock],
    };
    SEDAN, SALOON, sedan, SEDAN_MIDDLE, 40, Inside,
    "Sedan", 7.2, 0.42, &[sedan_at(-0.45, 0.33, 2.16), sedan_at(0.45, 0.35, -2.31)], {
        switches: &[Switch::Tyres],
        eyes: &[
            bonnet(sedan_at(0., 1., 1.04)),
            seat("Cab", sedan_at(0.375, 1.196, -0.11)),
        ],
    };
}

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
    parking: Parking,
    detail: Detail,
}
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
                ..Vehicle::new(build)
            },
            origin: Location::ZERO,
            controls: Controls::default(),
            manned: false,
            placed: 0,
            solid,
            dt: 1. / 60.,
            parking: Parking::default(),
            detail: Detail::Full,
        }
    }
    /// Give its place in metres from here.
    fn stand(&mut self, origin: Location) {
        self.with.translate(self.origin.relative_to(origin));
        self.origin = origin;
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
    fn follow(&mut self, pose: &oxel_server::Pose, age: f64, amount: f64) -> f64 {
        let velocity = glam::DVec3::from(pose.velocity);
        let turn = glam::DQuat::from_array(pose.turn);
        let shift = |from| (glam::DVec3::from(pose.at.relative_to(from)) + velocity * age) * amount;
        let delta = shift(self.at());
        self.with.translate(delta.to_array());
        self.with.velocity = glam::DVec3::from(self.with.velocity)
            .lerp(velocity, amount)
            .to_array();
        self.with.orientation = glam::DQuat::from_array(self.with.orientation)
            .slerp(turn, amount)
            .to_array();
        self.with.sync_wheels();
        if amount == 1. {
            for (wheel, (at, q)) in self.with.wheels.iter_mut().zip(&pose.hubs) {
                wheel.position = at.relative_to(self.origin);
                wheel.orientation = *q;
            }
        }
        self.manned = true;
        delta.length()
    }
    fn place(&mut self, world: &mut Domain, at: Location, heading: f64) {
        self.origin = at;
        self.with.position = [0.; 3];
        self.with.relocate(0., 0., heading, &Lies(world, at));
        world.let_go(self.with.first);
        self.placed += 1;
        self.parking.wake();
    }
    fn recover(&mut self, world: &mut Domain, _: Location, heading: f64) {
        let [x, z] = self.with.dry(&Lies(world, self.origin));
        self.place(world, self.origin.translated([x, 0., z]), heading);
    }
    fn steer(&mut self, helm: Option<&Helm>, _: f64) {
        self.detail = Detail::Full;
        self.manned = helm.is_some();
        if self.manned {
            self.parking.wake();
        }
        // Whoever gets out pulls the brake.
        self.controls = match helm {
            Some(helm) => helm.controls,
            None => Controls {
                throttle: 0.,
                steer: 0.,
                brake: true,
                handbrake: false,
                ..self.controls
            },
        };
    }
    fn act(&mut self, world: &mut Domain, dt: f64) {
        self.dt = dt;
        if self.tuned.news(&mut self.fitted) {
            self.with.rebuild(self.tuned.build());
            self.parking.wake();
        }
        if self.parking.asleep() {
            return;
        }
        let at = self.at();
        let above = (at.local[1] - world.sample(at).height).max(0.);
        let graph = world.graph();
        self.with.air = graph.look(&world.ports().air).at(at, above, graph.now());
    }
    fn traffic(&mut self) -> Option<Candidate<'_>> {
        if self.manned {
            return None;
        }
        Some(Candidate {
            at: self.at(),
            vehicle: &self.with,
            asleep: self.parking.asleep(),
            next: &mut self.detail,
        })
    }
    fn moves(&mut self) -> Moves<'_> {
        Moves::Itself(self)
    }
    fn params(&mut self) -> Option<&mut dyn Params> {
        Some(&mut self.tuned)
    }
    fn wears(&mut self, _: &mut Domain, coats: &[Option<Arc<Coated>>]) {
        let (body, all) = self.kind.rig.weigh_parts(
            &self.with,
            rig::Shows {
                manned: self.manned,
            },
            coats,
        );
        self.with.body_wears(oxel_vehicle::CoatLoad {
            kg: body.kg,
            first: body.first,
            second: body.second,
        });
        for (wheel, (load, full)) in all.iter().enumerate().take(self.with.wheels.len()) {
            self.with.wears(
                wheel,
                oxel_vehicle::CoatLoad {
                    kg: load.kg,
                    first: load.first,
                    second: load.second,
                },
                *full,
            );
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
            lights: self.kind.rig.lights(v, at, self.manned),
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
                Card::find(self.kind.sort.key).expect("every kind has a card in the fleet"),
                at,
            )
        }
    }
}
impl Guest for Rolls {
    fn at(&self) -> Location {
        Rolls::at(self)
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        if self.detail == Detail::Far {
            return;
        }
        for wheel in &self.with.wheels {
            hold(self.origin.translated(wheel.position));
        }
    }
    fn undisturbed(&mut self, road: &dyn Road, origin: Location) -> bool {
        self.stand(origin);
        let asleep = self.parking.asleep();
        let rests = self.parking.rests(&self.with, road);
        if asleep && !rests {
            self.detail = Detail::Full;
        }
        rests
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!("it asks for the road in `drive`")
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.stand(origin);
        self.with
            .step_at(self.detail, dt, self.controls.into(), &mut Lent(road));
        if !self.manned {
            self.parking.settle(&mut self.with, road, dt);
        }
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
                if falls { -v.gravity * self.dt } else { 0. },
                0.,
                0.,
                0.,
                0.,
            ],
        };
        vec![(body, self.solid.clone())]
    }
    fn shove(&mut self, _: usize, push: Push) {
        if push.six == [0.; 6] {
            return;
        }
        self.detail = Detail::Full;
        self.parking.wake();
        let [x, y, z, a, b, c] = push.six;
        self.with.apply_wrench([x, y, z], [a, b, c]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Column;

    #[test]
    fn distant_sleeper_skips_fine_ground_and_wakes_in_full_on_a_push() {
        const DT: f64 = 1. / 60.;
        let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
        let mut car = Rolls::new(&SALOON);
        let at = Location::new(100., 0., 0.);
        car.place(&mut world, at, 0.);
        let step = |world: &mut Domain, car: &mut Rolls| {
            world.step_among(DT, Controls::default(), Some(Location::ZERO), &mut [car]);
        };
        for _ in 0..480 {
            car.steer(None, DT);
            car.act(&mut world, DT);
            car.detail = Detail::Far;
            step(&mut world, &mut car);
            if car.parking.asleep() {
                break;
            }
        }
        assert!(car.parking.asleep());
        assert_eq!(car.with.detail(), Detail::Far);
        assert_eq!(world.active_pitch(at), None);
        step(&mut world, &mut car);
        assert_eq!(world.guest_steps(), 0);
        car.detail = Detail::Full;
        step(&mut world, &mut car);
        assert_eq!(world.guest_steps(), 0);
        car.shove(
            0,
            Push {
                six: [0., 0., car.with.mass(), 0., 0., 0.],
                ..Default::default()
            },
        );
        step(&mut world, &mut car);
        assert_eq!(car.with.detail(), Detail::Full);
        assert!(car.with.speed() > 0.1);
    }

    #[test]
    fn a_parked_one_sleeps_until_somebody_pushes_it_or_the_ground_gives_way() {
        const DT: f64 = 1. / 60.;
        for kind in kinds() {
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
            assert!(craft.parking.asleep(), "{name} finds no rest");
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
            assert!(craft.parking.asleep(), "{name} finds no rest again");
            let wheel = craft.origin.translated(craft.with.wheels[0].position);
            world.brush(
                wheel,
                oxel_ground::Brush {
                    tool: oxel_ground::Tool::PourSoil,
                    ..Default::default()
                },
                0.25,
            );
            world.step_among(DT, Controls::default(), Some(craft.at()), &mut [&mut craft]);
            assert!(!craft.parking.asleep(), "{name} sleeps under a mound");
            assert!(craft.with.speed() > 0., "{name} woke without stepping");
        }
    }
}
