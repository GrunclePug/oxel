//! A pickup that stands still costs nothing. Once it has moved less than anyone
//! could see for half a second, it stays exactly as it is until somebody
//! drives it, pushes it or changes the ground around it. The ground goes on
//! bearing its weight.
//!
//! One that stands in water goes on holding it back and feels its push, but only once
//! in a tick. The ground takes that push until it changes by more than it can hide.
use crate::{
    CELL, Location,
    atlas::{SIDE, add, tile},
    contact::Coupling,
    ground::GroundCell,
};
use oxel_systems::{GRAVITY, math::rotate};
use oxel_vehicle::{Build, Controls, Vehicle, build::MOST_WHEELS};
use std::sync::Arc;

/// Seconds that it has to stand still.
const WINDOW: f64 = 0.5;
/// How far any part of it may creep in that time, in metres. Loose ground gives
/// way ever more slowly under a load, so what is left out is a millimetre.
const CREEP: f64 = 1e-4;
/// What its brakes and the ground hold it against, in m/s²: a push of some 15 N.
const NUDGE: f64 = 6e-3;
/// By how much the push of the water may change, in N and N m, before it moves again. Its
/// springs give way by 1 mm under so much, and its brakes hold it.
const LAPS: f64 = 100.;
/// Half the length of the pickup and a bit, in metres. It feels no ground
/// further away.
const REACH: f64 = 3.5;

/// Where all of its parts are.
#[derive(Clone, Copy, PartialEq)]
struct Pose {
    origin: Location,
    position: [f64; 3],
    turn: [f64; 4],
    /// Turning, steering and travel of each wheel.
    wheels: [[f64; 3]; MOST_WHEELS],
}
impl Pose {
    fn of(bed: &Coupling, truck: &Vehicle) -> Self {
        Self {
            origin: bed.origin,
            position: truck.position,
            turn: truck.orientation,
            wheels: std::array::from_fn(|i| {
                let wheel = truck.wheels.get(i);
                wheel.map_or([0.; 3], |w| [w.spin, w.steer, w.travel])
            }),
        }
    }
    /// How far its parts are from there, in metres.
    fn moved(&self, from: &Self) -> f64 {
        if self.origin != from.origin {
            return f64::INFINITY;
        }
        let far = |a: &[f64], b: &[f64]| most(a.iter().zip(b).map(|(a, b)| a - b));
        let wheels = self.wheels.iter().zip(&from.wheels).map(|(a, b)| far(a, b));
        // Half an angle about an axis, at the bumper.
        let turned = 2. * REACH * far(&self.turn, &from.turn);
        wheels.fold(far(&self.position, &from.position).max(turned), f64::max)
    }
}

fn most(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(0., |most, v| most.max(v.abs()))
}
/// The fastest of its parts, in m/s.
fn speed(truck: &Vehicle) -> f64 {
    let turns = truck.angular_velocity.map(|v| v * REACH);
    let wheels = truck.wheels.iter().flat_map(|w| [w.omega, w.travel_rate]);
    most(truck.velocity.into_iter().chain(turns).chain(wheels))
}
/// The ground takes the last of its motion.
fn halt(bed: &mut Coupling, truck: &mut Vehicle) {
    let [x, y, z] = truck.momenta().0;
    bear(bed, [x, y, z, 0., 0., 0.]);
    (truck.velocity, truck.angular_velocity) = ([0.; 3], [0.; 3]);
    for w in &mut truck.wheels {
        (w.velocity, w.omega, w.travel_rate) = ([0.; 3], 0., 0.);
    }
}

struct Watch {
    /// Any change makes it move again.
    controls: Controls,
    build: Arc<Build>,
    pose: Pose,
    /// Seconds since, and what the ground had borne by then, in N s.
    seconds: f64,
    borne: [f64; 6],
    parked: Option<Rest>,
}
struct Rest {
    /// The last tick that it took part in, by the world's count.
    tick: u64,
    /// The ground under it, and up to which revision nobody changed that.
    under: Vec<[f64; 3]>,
    serial: u64,
    /// What the ground bears in a second.
    load: [f64; 6],
    /// It stands in water, which pushed like this in its second tick here, in N and N m.
    /// In the first one it still settles after the short steps before.
    wet: bool,
    push: [f64; 6],
    ticks: u32,
}

fn borne(bed: &Coupling) -> [f64; 6] {
    let ([a, b, c], [d, e, f]) = (bed.trace.ground_impulse_ns, bed.trace.ground_normal_ns);
    [a, b, c, d, e, f]
}
fn bear(bed: &mut Coupling, load: [f64; 6]) {
    for k in 0..3 {
        bed.trace.ground_impulse_ns[k] += load[k];
        bed.trace.ground_normal_ns[k] += load[k + 3];
    }
}

#[derive(Default)]
pub(crate) struct Parked(Option<Watch>);
impl Parked {
    /// Whether it can stay as it is in this tick. The ground then bears it, and has let go
    /// of the water that it held back before, or the pickup holds it back anew.
    pub fn stays(
        &mut self,
        bed: &mut Coupling,
        truck: &mut Vehicle,
        controls: Controls,
        dt: f64,
    ) -> bool {
        let Some(watch) = &mut self.0 else {
            return false;
        };
        let Some(rest) = &mut watch.parked else {
            return false;
        };
        // The waves of the last tick have pushed it as well.
        let nudge = if rest.wet { LAPS / truck.mass() } else { NUDGE };
        let same = watch.controls == controls
            && Arc::ptr_eq(&watch.build, &truck.build)
            && watch.pose == Pose::of(bed, truck)
            && speed(truck) < nudge * dt
            && rest.tick + 1 == bed.trace.tick
            && (untouched(bed, truck, rest.serial)
                || alike(&rest.under, &under(bed, truck), rest.wet));
        if !same {
            self.0 = None;
            return false;
        }
        rest.tick += 1;
        rest.serial = bed.map.serial;
        let mut calm = true;
        if rest.wet {
            halt(bed, truck);
            truck.wade(dt, bed);
            let ([a, b, c], [d, e, f]) = truck.momenta();
            let now = [a, b, c, d, e, f].map(|v| v / dt);
            rest.ticks += 1;
            if rest.ticks <= 2 {
                rest.push = now;
            }
            calm = bed.trace.displaced_m3 > 0.
                && now.iter().zip(rest.push).all(|(a, b)| (a - b).abs() < LAPS);
        } else {
            // Somebody else may have held water back.
            bed.begin_guests();
        }
        // The ground bears what the water leaves over. Between them they hold all of its
        // weight, whatever small waves ran under it while it was watched.
        let mut bears: [f64; 6] =
            std::array::from_fn(|k| rest.load[k] - if k < 3 { rest.push[k] } else { 0. });
        if rest.wet {
            bears[1] = -GRAVITY * truck.mass();
        }
        bear(bed, bears.map(|v| v * dt));
        halt(bed, truck);
        if !calm {
            self.0 = None;
        }
        true
    }
    /// It has done its tick. Park it if it has stood still for long enough.
    pub fn watch(&mut self, bed: &mut Coupling, truck: &mut Vehicle, controls: Controls, dt: f64) {
        let pose = Pose::of(bed, truck);
        let never = truck.carriage.is_some() || bed.map.restless;
        let still = |w: &&mut Watch| {
            let same = w.controls == controls && Arc::ptr_eq(&w.build, &truck.build);
            same && pose.moved(&w.pose) < CREEP
        };
        let Some(watch) = self.0.as_mut().filter(|_| !never).filter(still) else {
            let borne = borne(bed);
            self.0 = (!never).then_some(Watch {
                controls,
                build: truck.build.clone(),
                pose,
                seconds: 0.,
                borne,
                parked: None,
            });
            return;
        };
        watch.seconds += dt;
        if watch.seconds < WINDOW {
            return;
        }
        let now = borne(bed);
        let load = std::array::from_fn(|k| (now[k] - watch.borne[k]) / watch.seconds);
        halt(bed, truck);
        watch.pose = Pose::of(bed, truck);
        watch.parked = Some(Rest {
            tick: bed.trace.tick,
            under: under(bed, truck),
            serial: bed.map.serial,
            load,
            wet: bed.trace.displaced_m3 > 0.,
            push: [0.; 6],
            ticks: 0,
        });
    }
}

/// Height, water and moisture of the ground every other cell below it.
fn under(bed: &Coupling, truck: &Vehicle) -> Vec<[f64; 3]> {
    let step = |i: i32| f64::from(i) * 2. * CELL;
    let points = (-12..=12).flat_map(|z| (-4..=4).map(move |x| [step(x), 0., step(z)]));
    let centre = bed.origin.translated(truck.position);
    points
        .map(|p| centre.translated(rotate(truck.orientation, p)))
        .map(|p| {
            let read = |of: fn(&GroundCell) -> f64| bed.map.bilinear(p, of);
            [
                read(|c| c.env.water.bed),
                read(|c| c.env.water.depth),
                read(|c| c.layer.moisture),
            ]
        })
        .collect()
}
/// Whether that would leave it standing as it stands. In water its push tells.
fn alike(a: &[[f64; 3]], b: &[[f64; 3]], wet: bool) -> bool {
    let near = |a: f64, b: f64, most: f64| (a - b).abs() < most;
    a.iter().zip(b).all(|(a, b)| {
        near(a[0], b[0], CREEP) && (wet || near(a[1], b[1], CREEP)) && near(a[2], b[2], 0.01)
    })
}
/// Whether all ground around it is as it was in that tick.
fn untouched(bed: &Coupling, truck: &Vehicle, serial: u64) -> bool {
    let corner = |r: f64| {
        tile(
            bed.origin
                .translated(truck.position)
                .translated([r, 0., r])
                .cell,
        )
    };
    let (low, high) = (corner(-REACH), corner(REACH));
    let across = (2. * REACH / (SIDE as f64 * CELL)).ceil() as i128;
    (0..=across)
        .flat_map(|z| (0..=across).map(move |x| (x, z)))
        .all(|(x, z)| {
            let key = add(low, x, z);
            if (0..2).any(|k| key[k] > high[k]) {
                return true;
            }
            bed.map
                .ids
                .get(&key)
                .is_some_and(|&i| bed.map.patches[i].stamp <= serial)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Domain};
    use oxel_systems::{Io, Next, Push, Span, Step};

    const TICK: f64 = 1. / 60.;
    const STEPS: [f64; 3] = [1. / 72., TICK, 1. / 144.];
    fn drive(throttle: f64) -> crate::Controls {
        crate::Controls {
            throttle,
            brake: throttle == 0.,
            ..Default::default()
        }
    }
    fn field(soil: [f64; 4]) -> Domain {
        Domain::new_with_pickup(move |[x, z]: [f64; 2]| Column {
            height: 0.03 * (0.4 * x).sin() * (0.3 * z).cos(),
            soil,
            ..Default::default()
        })
    }
    fn run(world: &mut Domain, seconds: f64, controls: crate::Controls) {
        run_at(TICK, world, seconds, controls);
    }
    fn run_at(dt: f64, world: &mut Domain, seconds: f64, controls: crate::Controls) {
        (0..(seconds / dt).round() as usize).for_each(|_| world.step(dt, controls));
    }
    fn ticks_since_a_change(world: &Domain) -> u64 {
        let here = tile(world.pose().position.cell);
        let near = |t: &&crate::atlas::Patch| crate::atlas::distance(t.key, here) < 4;
        world.bed.map.serial
            - world
                .bed
                .map
                .patches
                .iter()
                .filter(near)
                .map(|t| t.stamp)
                .max()
                .unwrap()
    }

    #[test]
    fn a_parked_pickup_rests_and_the_ground_bears_it() {
        for (soil, dt) in [[0., 0.4, 0., 0.], [0., 0., 0.4, 0.], [0.; 4]]
            .into_iter()
            .zip(STEPS)
        {
            let (mut world, mut awake) = (field(soil), field(soil));
            awake.set_restless(true);
            for w in [&mut world, &mut awake] {
                run_at(dt, w, 2., drive(0.6));
                run_at(dt, w, 12., drive(0.));
            }
            let (pose, borne) = (world.pose(), world.diagnostics().ground_impulse_ns);
            run_at(dt, &mut world, 10., drive(0.));
            run_at(dt, &mut awake, 10., drive(0.));
            assert_eq!(world.pose().position, pose.position);
            let now = world.diagnostics().ground_impulse_ns;
            let load = (borne[1] - now[1]) / 10.;
            let weight = 9.81 * world.truck.mass();
            assert!(
                (load / weight - 1.).abs() < 0.002,
                "{soil:?}: bears {load} N of {weight} N"
            );
            let apart = world.pose().position.relative_to(awake.pose().position);
            let apart = apart.iter().fold(0_f64, |a, v| a.max(v.abs()));
            eprintln!(
                "{soil:?} at {dt:.4} s: {apart:.1e} m apart, bears {:.5} of it",
                load / weight
            );
            assert!(
                apart < 1e-3,
                "{soil:?}: {apart} m from one that never rests"
            );
        }
    }

    #[test]
    #[ignore = "known failure: stands on its limit and misses it on some processors"]
    fn wind_does_not_keep_it_awake() {
        use rayon::prelude::*;
        // On dirt some wheels hop for good between two places of contact (roughly
        // 1 in 12 starts), and which ones changes with the last bit of a law.
        for (soil, least) in [([0., 0.4, 0., 0.], 8), ([0., 0., 0.4, 0.], 6), ([0.; 4], 8)] {
            let rests = |k: i32| {
                let mut world = Domain::new_with_pickup(move |_: [f64; 2]| Column {
                    soil,
                    ..Default::default()
                });
                world.set_wind(crate::Wind {
                    speed: 10.,
                    towards: 0.4,
                    roughness: 0.01,
                });
                run(&mut world, 2., drive(0.4 + 0.05 * f64::from(k)));
                run(&mut world, 10., drive(0.));
                let was = world.pose().position;
                run(&mut world, 1., drive(0.));
                world.pose().position == was
            };
            let rest = (0..8).into_par_iter().filter(|&k| rests(k)).count();
            assert!(rest >= least, "{soil:?}: {rest} of 8 rest");
        }
    }

    /// In a ford it parks as soon as the water is calm. It goes on holding water back, bed
    /// and water bear all of it together, and a wave gets it moving.
    #[test]
    fn it_parks_in_still_water_and_a_wave_wakes_it() {
        for dt in [1. / 60., 1. / 30.] {
            let ford = |_: [f64; 2]| Column {
                height: -0.3,
                water_level: Some(0.),
                ..Column::default()
            };
            let mut world = Domain::new_with_pickup(ford);
            run_at(dt, &mut world, 2., drive(0.4));
            run_at(dt, &mut world, 20., drive(0.));
            let (pose, was) = (world.pose(), world.diagnostics());
            let ticks = (3. / dt) as usize;
            let stood = (0..ticks)
                .filter(|_| {
                    let before = world.pose().position;
                    world.step(dt, drive(0.));
                    world.pose().position == before
                })
                .count();
            let now = world.diagnostics();
            let went = world.pose().position.relative_to(pose.position);
            println!("at {dt:.4} s it stood in {stood} of {ticks} ticks and went {went:?} m");
            // The last waves get it moving for a moment now and then.
            assert!(
                stood as f64 > 0.8 * ticks as f64,
                "it still moves at {dt:.4} s"
            );
            assert!(
                went.iter().all(|v| v.abs() < 5e-4),
                "it went {went:?} m at {dt:.4} s"
            );
            assert!(
                now.displaced_m3 > 0.05 && (now.displaced_m3 / was.displaced_m3 - 1.).abs() < 0.01
            );
            let of = |d: &crate::Diagnostics| d.immersion_impulse_ns[1] - d.ground_impulse_ns[1];
            let (load, weight) = (
                (of(&now) - of(&was)) / (ticks as f64 * dt),
                9.81 * world.truck.mass(),
            );
            assert!(
                (load / weight - 1.).abs() < 0.002,
                "bed and water bear {load} N of {weight} N"
            );
            let pour = crate::Brush {
                tool: crate::Tool::PourWater,
                radius: 2.,
                strength: 3.,
                ..Default::default()
            };
            for _ in 0..30 {
                world.brush(pose.position.translated([4., 0., 0.]), pour, dt);
                world.step(dt, drive(0.));
            }
            run_at(dt, &mut world, 1., drive(0.));
            assert!(
                world.pose().position != pose.position,
                "a wave as high as its wheels leaves it alone"
            );
        }
    }

    #[test]
    fn whatever_acts_on_it_makes_it_move_again() {
        let parked = || {
            let mut world = field([0., 0.5, 0., 0.]);
            run(&mut world, 8., drive(0.));
            assert!(ticks_since_a_change(&world) > 60);
            world
        };
        let moved = |world: &Domain, from: Location| {
            let [x, y, z] = world.pose().position.relative_to(from);
            [x.hypot(z), y]
        };
        // The player.
        let mut world = parked();
        let from = world.pose().position;
        run(&mut world, 1.5, drive(1.));
        assert!(moved(&world, from)[0] > 1.);
        // A push from another system.
        let mut world = parked();
        let from = world.pose().position;
        let pushes = world.ports().pushes.clone();
        world.graph_mut().add("shove", Step::new(0), |w| {
            let gives = w.gives(&pushes);
            move |io: &Io, over: Span| {
                let six = [0., 0., 40_000. * over.dt(), 0., 0., 0.];
                io.give(&gives).give(
                    Domain::PICKUP,
                    0,
                    Push {
                        six,
                        ..Default::default()
                    },
                    over,
                );
                Next::Again
            }
        });
        run(&mut world, 1., drive(0.));
        assert!(moved(&world, from)[0] > 0.05, "{:?}", moved(&world, from));
        // A hole that somebody digs under it.
        let mut world = parked();
        let from = world.pose().position;
        let dig = crate::Brush {
            tool: crate::Tool::Excavate,
            radius: 4.,
            ..Default::default()
        };
        for _ in 0..30 {
            world.brush(from, dig, TICK);
            world.step(TICK, drive(0.));
        }
        assert!(moved(&world, from)[1] < -0.05, "{:?}", moved(&world, from));
        // And a tow.
        let mut world = parked();
        world.relocate(Location::new(30., 0., 12.), 1.);
        run(&mut world, 1., drive(0.));
        assert!(ticks_since_a_change(&world) == 0);
    }
}
