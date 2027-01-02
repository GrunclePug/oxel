//! Vehicles of `oxel-vehicle` beside the pickup of the world. Each is a guest that moves
//! itself: the ground gives way to its wheels, its springs move, and somebody sits in it
//! while the player drives. The table below ties each build to its card.
use oxel_scene_render::vehicle::{self as models, Kind, rig};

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
    Detail, Vehicle, fleet,
    rigid::{Lent, Parking, Power},
    traffic::Candidate,
    tuning::Tuning,
};
use std::sync::Arc;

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
    ($($card:ident, $first:literal,
       $label:literal, $range:literal, $lift:literal, $hooks:expr, {$($overrides:tt)*};)*) => {
        $(
            pub const $card: Card = Card {
                $($overrides)*
                ..card(models::$card.key, $label, $range, $lift,
                    || Box::new(Rolls::new(&models::$card, $first)), || models::$card.rig().shapes(), $hooks)
            };
        )*
        #[cfg(test)]
        fn kinds() -> impl Iterator<Item = (&'static Kind, usize)> {
            [$((&models::$card, $first)),*].into_iter()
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
    MOTORCYCLE, 8,
    "Motorcycle", 5.2, 0.35, &[[0., -0.3, 0.6], [0., 0., -0.9]], {
        eyes: &[seat("Rider", [0., 0.8, -0.03])],
        stick: ["Throttle, paddle back", "Lean", "Brake"],
        help: &[("Rear brake", "B"), ("Step off, then lift or push", "E    F")],
    };
    BUGGY, 16,
    "Buggy", 7.5, 0.4, &[[0., 0.05, 2.35], [0., 0.1, -1.8]], {
        eyes: &[seat("Seat", [0.32, 0.865, -0.03])],
        switches: &[Switch::Lock],
    };
    SIXWHEELER, 24,
    "Six-wheeler", 10., 0.8, &[[0., -0.4, 2.8], [0., -0.4, -2.5]], {
        eyes: &[seat("Cab", [0.42, 0.865, 1.115])],
        switches: &[Switch::FourWheels, Switch::LowRange, Switch::Lock],
    };
    RALLY, 32,
    "Rally car", 7., 0.45, &[[0., -0.15, 1.95], [0., -0.1, -1.95]], {
        eyes: &[bonnet([0., 0.65, 0.5]), seat("Cab", [0.33, 0.735, -0.32])],
        switches: &[Switch::Lock],
    };
    SEDAN, 40,
    "Sedan", 7.2, 0.42, &[sedan_at(-0.45, 0.33, 2.16), sedan_at(0.45, 0.35, -2.31)], {
        switches: &[Switch::Tyres],
        eyes: &[
            bonnet(sedan_at(0., 1., 1.04)),
            seat("Cab", sedan_at(0.375, 1.196, -0.11)),
        ],
    };
}

impl Shown {
    pub(super) fn driven(mut self, power: &Power, fallen: bool) -> Self {
        self.engine = Some(Engine {
            turns: power.drive.crank,
            limit: power.make.limit,
            gear: Some(power.drive.gear),
            stalled: !power.drive.motor.fires,
        });
        self.engine_note = if fallen {
            Some(("Bike down · E", "Step off with E, then pick it up with F"))
        } else if power.draining() {
            Some(("Draining", "Draining · restarts automatically"))
        } else if power.drowned() {
            Some(("Intake flooded", "Intake flooded · R to recover"))
        } else if !power.drive.motor.fires && power.drive.motor.pedal.starter {
            Some(("Starting", "Starting engine"))
        } else {
            None
        };
        self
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
    /// Its engine has run, or has been stopped before the first look at it.
    settled: bool,
    by_hand: oxel_walker::motorcycle::Hold,
    impact: oxel_walker::motorcycle::Impact,
    leaving: Option<&'static Card>,
    parting: oxel_walker::motorcycle::Parting,
    placed: u64,
    /// With somebody in it, and without.
    solid: [Pieces; 2],
    /// Seconds of the last step.
    dt: f64,
    parking: Parking,
    detail: Detail,
    /// Steps that the solver of the vehicle has worked out.
    #[cfg(test)]
    solved: usize,
}
impl Rolls {
    fn new(kind: &'static Kind, first: usize) -> Self {
        let build = kind.build();
        let solid = [build.pieces(), build.pieces_alone()];
        Self {
            kind,
            tuned: Tuned::new(Tuning::of(&build)),
            fitted: 0,
            with: Vehicle {
                first,
                ..Vehicle::new(build)
            },
            origin: Location::ZERO,
            controls: Controls::default(),
            manned: false,
            by_hand: Default::default(),
            impact: Default::default(),
            settled: false,
            leaving: None,
            parting: Default::default(),
            placed: 0,
            solid,
            dt: 1. / 60.,
            parking: Parking::default(),
            detail: Detail::Full,
            #[cfg(test)]
            solved: 0,
        }
    }
    fn load(&mut self, coats: &[Option<Arc<Coated>>], rider: oxel_coat::Load) {
        let (mut body, all) = self.kind.rig().weigh_parts(
            &self.with,
            rig::Shows {
                manned: self.manned,
            },
            |i| coats.get(i)?.as_ref().map(|coat| coat.weigh()),
        );
        body.add(&rider);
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
    /// Give its place in metres from here.
    fn stand(&mut self, origin: Location) {
        self.with.translate(self.origin.relative_to(origin));
        self.origin = origin;
    }
    fn at(&self) -> Location {
        self.origin.translated(self.with.position)
    }
}
/// Nobody gets off one that goes faster, m/s. Below that they brake first.
const ROLLS: f64 = 8.;

/// The ground as it lies around a place, for somebody who only looks.
struct Lies<'a>(&'a Domain, Location);
impl Ground for Lies<'_> {
    fn sample(&self, x: f64, z: f64) -> oxel_ground::systems::ground::Surface {
        let here = self.0.sample(self.1.translated([x, 0., z]));
        oxel_ground::systems::ground::Surface {
            height: here.height - self.1.local[1],
            water_depth: here.water,
            normal: here.normal,
            ..Default::default()
        }
    }
}
impl Road for Lies<'_> {}

impl Craft for Rolls {
    fn rider(&mut self) -> Option<&mut oxel_walker::skeleton::Stature> {
        self.with.stance.as_mut().map(|s| &mut s.person)
    }
    fn leave_for(&mut self, next: &'static Card) -> bool {
        if self.parting.lets_go(&self.with) {
            self.leaving = None;
            if self.with.stance.is_some() {
                if !next.is_person() && !self.with.can_dismount() {
                    self.by_hand.drops();
                }
                self.with.release_rider();
                self.manned = false;
            }
            return true;
        }
        self.leaving = Some(next);
        false
    }
    fn dismount(&self) -> Option<&'static Card> {
        self.leaving.filter(|_| self.parting.lets_go(&self.with))
    }
    fn off(&self) -> Option<f64> {
        let stands = self.with.stance.is_some() && !self.with.needs_lift();
        stands.then(|| self.by_hand.off(&self.with))
    }
    fn steps_off(&mut self, side: f64) {
        self.by_hand.steps_off(&self.with, side);
    }
    fn can_mount(&self) -> bool {
        !self.with.needs_lift()
    }
    fn lost(&self, world: &Domain) -> bool {
        self.by_hand.lost(&self.with, world.sample(self.at()).water)
    }
    fn guide(&mut self, who: Option<&mut oxel_walker::Person>, helm: &Helm, dt: f64) {
        let Some(who) = who else {
            self.by_hand.rest(&mut self.with, dt);
            return;
        };
        let here = self.at();
        self.by_hand.guide(
            who,
            &mut self.with,
            here,
            helm.controls.into(),
            helm.tapped.has(egui::Key::F),
            dt,
        );
        if self.by_hand.active() {
            self.parking.wake();
            self.detail = Detail::Full;
        }
    }
    fn claims(&self, who: &oxel_walker::Person) -> bool {
        let lies = self.with.needs_lift() && who.hands == [None; 2];
        self.by_hand.active() || lies && oxel_walker::motorcycle::Hold::reaches(who, self.at())
    }
    fn says(&self) -> Option<&'static str> {
        self.by_hand.says().map(|why| why.line())
    }

    fn spill(&mut self) -> Option<oxel_walker::motorcycle::Spill> {
        if !self.manned {
            return None;
        }
        let at = self.at();
        let spill = self.impact.release(at, &mut self.with, self.dt)?;
        self.manned = false;
        self.leaving = None;
        Some(spill)
    }
    fn seat_rider(&mut self, world: &Domain, dt: f64) {
        self.with.follow_rider(&Lies(world, self.origin), dt);
    }

    fn follow(&mut self, pose: &oxel_server::Pose, age: f64, amount: f64) -> f64 {
        // The host knows how it stands, also where somebody parked it.
        self.settled = true;
        let velocity = glam::DVec3::from(pose.velocity);
        let turn = glam::DQuat::from_array(pose.turn);
        let shift = |from| (glam::DVec3::from(pose.at.relative_to(from)) + velocity * age) * amount;
        let delta = shift(self.at());
        self.with.follow_to(delta.to_array());
        self.with.velocity = glam::DVec3::from(self.with.velocity)
            .lerp(velocity, amount)
            .to_array();
        self.with.orientation = glam::DQuat::from_array(self.with.orientation)
            .slerp(turn, amount)
            .to_array();
        self.with.sync_wheels();
        self.with.follow_stand(f64::from(pose.stand) / 255.);
        if amount == 1. {
            for (wheel, (at, q)) in self.with.wheels.iter_mut().zip(&pose.hubs) {
                wheel.position = at.relative_to(self.origin);
                wheel.orientation = *q;
                if self.with.stance.is_some() {
                    // The wheel pose on the wire already includes the fork.
                    // A roll about the axle cannot change its direction.
                    use glam::{DQuat, DVec3};
                    let local = turn.inverse() * DQuat::from_array(*q);
                    let axis = DVec3::from(wheel.mount.kingpin).normalize();
                    let normal = DVec3::X - axis * axis.x;
                    let axle = local * DVec3::X;
                    wheel.steer = axis.dot(normal.cross(axle)).atan2(normal.dot(axle));
                    let roll = DQuat::from_axis_angle(axis, -wheel.steer) * local;
                    let change = roll * DQuat::from_rotation_x(-wheel.spin);
                    wheel.spin += change.to_scaled_axis().x;
                }
            }
        }
        self.manned = true;
        delta.length()
    }
    fn place(&mut self, world: &mut Domain, at: Location, heading: f64) {
        world.load_ground_at(at);
        self.origin = at;
        self.with.position = [0.; 3];
        self.with.relocate(0., 0., heading, &Lies(world, at));
        self.by_hand = Default::default();
        self.settled = false;
        self.leaving = None;
        world.let_go(self.with.first);
        self.placed += 1;
        self.parking.wake();
    }
    fn lay(&mut self, [lean, nose]: [f64; 2], above: f64, bars: f64) {
        use glam::DQuat;
        let tilt = DQuat::from_rotation_z(-lean) * DQuat::from_rotation_x(nose);
        self.with.position[1] += above;
        self.with.wheels[0].steer = bars;
        self.with.orientation = (DQuat::from_array(self.with.orientation) * tilt).to_array();
        self.with.sync_wheels();
        // It was dropped, nobody parked it.
        self.settled = true;
        self.with.power.stop();
    }
    fn recover(&mut self, world: &mut Domain, _: Location, heading: f64) {
        if self.with.needs_lift() && !self.lost(world) {
            self.by_hand.refuse();
            return;
        }
        let ground = Lies(world, self.origin);
        let [x, z] = self.with.dry(&ground);
        let heading = self.with.faces([x, z], heading, &ground);
        self.place(world, self.origin.translated([x, 0., z]), heading);
    }
    fn steer(&mut self, helm: Option<&Helm>, dt: f64) {
        self.detail = Detail::Full;
        self.manned = helm.is_some();
        if self.manned && self.with.stance.is_some() {
            self.impact.begin(&self.with);
        } else {
            self.impact = Default::default();
        }
        let wants = self.leaving.is_some() && self.manned;
        self.parting.step(wants, &self.with, dt);
        if self.manned {
            self.parking.wake();
            self.by_hand.ridden(&self.with, dt);
            self.with.lead_bars(None);
            self.with.side_stand(self.leaving.is_some());
        }
        if !std::mem::replace(&mut self.settled, true) && !self.manned {
            self.with.power.stop();
            self.with.rest_on_stand();
        }
        // Whoever gets out pulls the brake.
        self.controls = match helm {
            Some(helm) if self.leaving.is_some() => Controls {
                throttle: 0.,
                steer: 0.,
                brake: true,
                ..helm.controls
            },
            Some(helm) => helm.controls,
            None => Controls {
                throttle: 0.,
                steer: 0.,
                brake: self.with.stance.is_none() || self.with.stand_shoe().is_some(),
                handbrake: false,
                engine_off: true,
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
        // Whoever rests in water costs no solver, and has to hold fine ground for the water.
        if self.manned || self.parking.is_soaked() {
            self.detail = Detail::Full;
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
        self.load(coats, oxel_coat::Load::default());
    }
    fn dressed(&mut self, _: &mut Domain, shown: &Shown) {
        let rider = match (&shown.rider_coats, shown.seated.first()) {
            (Some(parts), Some(pose)) => {
                let inverse = glam::DQuat::from_array(self.with.orientation).inverse();
                super::coats::person_load(parts, pose, inverse)
            }
            _ => oxel_coat::Load::default(),
        };
        self.load(shown.coats.as_deref().unwrap_or_default(), rider);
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
            // They stop a motorcycle before they get off.
            rolls: v.speed()
                > if v.stance.is_some() {
                    ROLLS
                } else {
                    super::STEP_OUT
                },
            lights: self.kind.rig().lights(v, at, self.manned),
            parts: self.kind.rig().parts(
                v,
                rig::Shows {
                    manned: self.manned,
                },
                at,
            ),
            contacts: self.kind.rig().treads(v).collect(),
            down: v.needs_lift(),
            seated: self
                .manned
                .then(|| self.kind.rig().driver(v, at, self.kind.sits))
                .into_iter()
                .collect(),
            ..Shown::new(
                Card::find(self.kind.key).expect("every kind has a card in the fleet"),
                at,
            )
        }
        .driven(&v.power, v.fallen)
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
        if let Some(shoe) = self.with.stand_shoe() {
            hold(self.origin.translated(shoe));
        }
    }
    fn undisturbed(&mut self, road: &dyn Road, origin: Location) -> bool {
        self.stand(origin);
        let asleep = self.parking.asleep();
        let rests = self.parking.rests(&self.with, road);
        if asleep && !self.parking.asleep() {
            self.detail = Detail::Full;
        }
        rests
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!("it asks for the road in `drive`")
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.stand(origin);
        if self.detail == Detail::Full && self.parking.wades(&mut self.with, road, dt) {
            return;
        }
        #[cfg(test)]
        {
            self.solved += 1;
        }
        self.with
            .step_at(self.detail, dt, self.controls.into(), &mut Lent(road));
        if self.manned {
            return;
        }
        // Far away it holds back no water.
        if self.with.detail() == Detail::Full {
            self.parking.settle_wet(&mut self.with, road, dt);
        } else {
            self.parking.settle(&mut self.with, road, dt);
        }
    }
}
impl crate::craft::bumps::OnDeck for Rolls {}
impl Mover for Rolls {
    fn solid(&mut self) -> Vec<(Body, Pieces)> {
        vec![(
            oxel_bodies::bumps::vehicle_body(&self.with, self.at(), self.dt),
            self.solid[usize::from(!self.manned)].clone(),
        )]
    }
    fn shove(&mut self, _: usize, push: Push) {
        if oxel_bodies::bumps::shove_vehicle(&mut self.with, &mut self.parking, push) {
            self.detail = Detail::Full;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Column;
    #[test]
    fn the_rider_lowers_the_stand_before_leaving() {
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
            let mut bike = Rolls::new(&models::MOTORCYCLE, 8);
            bike.place(&mut world, Location::ZERO, 0.);
            let helm = Helm::default();
            let step = |world: &mut Domain, bike: &mut Rolls, input: Option<&Helm>| {
                bike.steer(input, dt);
                bike.act(world, dt);
                world.step_among(dt, Controls::default(), Some(bike.at()), &mut [bike]);
            };
            for _ in 0..hz {
                step(&mut world, &mut bike, Some(&helm));
            }
            assert!(!bike.leave_for(&crate::craft::person::CARD));
            let mut t = 0.;
            while bike.dismount().is_none() && t < 2. {
                step(&mut world, &mut bike, Some(&helm));
                assert!(bike.manned && bike.with.mass() > 270.);
                t += dt;
            }
            let next = bike.dismount().expect("stand down before dismount");
            assert!(next.is_person() && bike.leave_for(next));
            // The stroke of the stand, and the weight across to it.
            assert!((0.3..1.2).contains(&t), "{hz} Hz: {t} s");
            assert!(bike.with.stand_shoe().is_some());
            for _ in 0..4 * hz {
                step(&mut world, &mut bike, None);
            }
            assert!(
                bike.with.stand_load() > 100. && !bike.with.fallen,
                "at {hz} Hz {:?}",
                bike.with.lean()
            );
            assert_eq!(bike.with.feet(), [0.; 2]);
            for _ in 0..3 * hz {
                step(&mut world, &mut bike, Some(&helm));
            }
            let lean = bike.with.lean()[0];
            assert!(
                bike.with.stand_shoe().is_none() && !bike.with.fallen && lean.abs() < 0.1,
                "remounted at {hz} Hz, lean {lean}"
            );
        }
    }

    #[test]
    fn distant_sleeper_skips_fine_ground_and_wakes_in_full_on_a_push() {
        const DT: f64 = 1. / 60.;
        let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
        let mut car = Rolls::new(&models::SEDAN, 40);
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
        for (kind, first) in kinds() {
            let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
            let mut craft = Rolls::new(kind, first);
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

    /// On the Lake two cars and a motorcycle stood in a puddle, and each took the solver as
    /// long as one that drives.
    #[test]
    fn a_parked_one_rests_in_a_puddle_and_holds_its_water_back() {
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            for (kind, first) in kinds() {
                let mut world = Domain::new_empty(|_: [f64; 2]| Column {
                    hardness: 1.,
                    joints: 0.,
                    water_level: Some(0.12),
                    ..Column::default()
                });
                let mut craft = Rolls::new(kind, first);
                craft.place(&mut world, Location::ZERO, 0.);
                let policy = oxel_vehicle::traffic::Traffic::default();
                let mut run = |craft: &mut Rolls, seconds: i32, away: f64| {
                    for _ in 0..seconds * hz {
                        let player = craft.at().translated([away, 0., 0.]);
                        craft.steer(None, dt);
                        policy.choose(&[(player, [0.; 3])], &mut [craft.traffic()]);
                        craft.act(&mut world, dt);
                        world.step_among(dt, Controls::default(), Some(player), &mut [craft]);
                    }
                    world.diagnostics().displaced_m3
                };
                let name = craft.with.build.name;
                run(&mut craft, 10, 0.);
                assert!(craft.parking.asleep(), "{hz} Hz: {name} finds no rest");
                let at = craft.at();
                let held = run(&mut craft, 3, 0.);
                assert!(held > 0., "{hz} Hz: the water closes over the {name}");
                assert!(craft.parking.asleep(), "{hz} Hz: {name} wakes by itself");
                assert_eq!(craft.at(), at, "{hz} Hz: {name} moves in its sleep");
                // The player drives away. Far off, the simpler solver takes no water, so
                // it handed over to the full one in every step.
                craft.solved = 0;
                let held = run(&mut craft, 1, 100.);
                assert!(held > 0., "{hz} Hz: the water closes over the far {name}");
                assert_eq!(craft.solved, 0, "{hz} Hz: {name} is solved in its sleep");
                assert_eq!(craft.at(), at, "{hz} Hz: {name} moves far away");
                let push = 2. * craft.with.mass();
                craft.shove(
                    0,
                    Push {
                        six: [0., 0., push, 0., 0., 0.],
                        ..Default::default()
                    },
                );
                run(&mut craft, 1, 0.);
                assert_ne!(craft.at(), at, "{hz} Hz: {name} sleeps through a push");
            }
        }
    }
}

#[cfg(test)]
mod beside_tests;
#[cfg(test)]
mod handling_tests;

#[cfg(test)]
mod riding_coats;
#[cfg(test)]
mod spills;
