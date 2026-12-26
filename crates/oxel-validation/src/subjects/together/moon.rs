//! A moon in the lake: run the same experiments at 1.62 and 9.81 m/s² through the
//! shared gravity port (`world.ports().gravity`) and check the laws of similarity
//! between them, plus a live switch from 9.81 to 1.62 and back while things rest.
use super::Lines;
use crate::{Bench, tick, ticks};
use glam::DVec3;
use oxel_boat::Boat;
use oxel_bodies::{Bodies, Pose, Shape, Solid};
use oxel_ground::{
    Column, Controls, Domain, Immersion, Location,
    systems::{Field, GRAVITY},
};
use oxel_vehicle::rigid::{FREE_TRAVEL, RADIUS as WHEEL_RADIUS, WIDTH as WHEEL_WIDTH};
use oxel_walker::{Intent, Person};

const EARTH: f64 = GRAVITY;
const MOON: f64 = 1.62;
const RATIO: f64 = MOON / EARTH;

fn set_gravity(world: &mut Domain, g: f64) {
    let port = world.ports().gravity;
    *world.graph_mut().edit(&port) = Field::new(move |_, _, _| [0., -g, 0.]);
}

fn asphalt(_: [f64; 2]) -> Column {
    Column {
        asphalt: 1.,
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    }
}

/// Time for a 1 m cube to fall 5 m onto asphalt, s.
fn crate_fall(g: f64) -> f64 {
    let mut world = Domain::new_box(asphalt, [[-2., -2.], [2., 2.]]);
    set_gravity(&mut world, g);
    let bodies = Bodies::join(&mut world);
    let slot = bodies.add(
        &mut world,
        Solid::new(Shape::cuboid([0.5; 3]), 100.),
        Pose::at(Location::new(0., 5.5, 0.)),
    );
    let mut prev_y = 5.5;
    let target = 0.52;
    for i in 1..=ticks(5.) {
        world.step_empty(tick(), Location::ZERO);
        let y = bodies
            .pose(&world, slot)
            .expect("crate exists")
            .at
            .relative_to(Location::ZERO)[1];
        if y <= target {
            let frac = ((prev_y - target) / (prev_y - y).max(1e-9)).clamp(0., 1.);
            return (f64::from(i - 1) + frac) * tick();
        }
        prev_y = y;
    }
    f64::NAN
}

/// Static spring sag (m), total wheel load (N), and locked-wheel braking distance (m)
/// from 40 km/h on dry asphalt.
fn pickup_runs(g: f64) -> [f64; 3] {
    let mut world = Domain::new_with_pickup(asphalt);
    set_gravity(&mut world, g);
    let parked = Controls {
        brake: true,
        ..Controls::default()
    };
    for _ in 0..ticks(2.5) {
        world.step(tick(), parked);
    }
    let pose = world.pose();
    let sag = pose
        .wheels
        .iter()
        .map(|w| FREE_TRAVEL - w.travel)
        .sum::<f64>()
        / 4.;
    let load: f64 = pose.wheels.iter().map(|w| w.load).sum();

    let target = 40. / 3.6;
    let drive = Controls {
        throttle: 1.,
        four_wheel_drive: true,
        ..Controls::default()
    };
    let mut reached = false;
    for _ in 0..ticks(25.) {
        world.step(tick(), drive);
        if world.pose().velocity[2] >= target {
            reached = true;
            break;
        }
    }
    if !reached {
        return [sag, load, f64::NAN];
    }
    let p0 = world.pose();
    let z0 = p0.position.relative_to(Location::ZERO)[2];
    let v0 = p0.velocity[2];
    let mut z1 = f64::NAN;
    for _ in 0..ticks(35.) {
        world.step(tick(), parked);
        let p = world.pose();
        if p.velocity[2] <= 0.1 {
            z1 = p.position.relative_to(Location::ZERO)[2];
            break;
        }
    }
    let way = (z1 - z0) * (target / v0).powi(2);
    [sag, load, way]
}

/// Speed of a small gravity wave on 1 m of still water, m/s.
fn wave_speed(g: f64) -> f64 {
    let channel = |[_, z]: [f64; 2]| Column {
        hardness: 1.,
        joints: 0.,
        water_level: Some(1.0 + 0.04 * (-((z - 3.) / 1.5).powi(2)).exp()),
        ..Column::default()
    };
    let mut world = Domain::new_box(channel, [[-0.5, -1.], [0.5, 22.]]);
    set_gravity(&mut world, g);
    world.set_restless(true);
    let gauges = [7.0, 15.0];
    let mut best = [[0., f64::NEG_INFINITY]; 2];
    for i in 1..=ticks(12.) {
        world.step_empty(tick(), Location::ZERO);
        let t = f64::from(i) * tick();
        for (slot, z) in best.iter_mut().zip(gauges) {
            let h = world.sample(Location::new(0., 0., z)).liquid;
            if h > slot[1] {
                *slot = [t, h];
            }
        }
    }
    (gauges[1] - gauges[0]) / (best[1][0] - best[0][0])
}

/// Equilibrium displaced volume (m³) and vertical heave period (s) of a boat in a lake.
fn boat_bob(g: f64) -> [f64; 2] {
    let lake = |_: [f64; 2]| Column {
        height: -3.0,
        hardness: 1.,
        joints: 0.,
        water_level: Some(0.),
        ..Column::default()
    };
    let mut world = Domain::new_box(lake, [[-8., -8.], [8., 8.]]);
    set_gravity(&mut world, g);
    let mut boat = Boat::landing_craft(Location::new(0., 0., 0.), 0.);
    let step = |world: &mut Domain, boat: &mut Boat| {
        let at = boat.pose().at;
        world.step_among(tick(), Controls::default(), Some(at), &mut [boat]);
    };
    for _ in 0..ticks(4.) {
        step(&mut world, &mut boat);
    }
    let draught = boat.vessel.wet.volume;
    let y_eq = boat.pose().at.relative_to(Location::ZERO)[1];
    // Drop from a fixed 0.3 m above equilibrium: potential energy scales with g,
    // so the plunge depth is independent of g and stays awake past the first rebound.
    boat.vessel.body.at.y += 0.3;
    boat.push(boat.pose().at, DVec3::ZERO);
    let mut prev_vy = 0.;
    let mut trough: Option<(f64, f64)> = None;
    let mut period = f64::NAN;
    for i in 1..=ticks(14.) {
        step(&mut world, &mut boat);
        let y = boat.pose().at.relative_to(Location::ZERO)[1];
        let vy = boat.pose().velocity.y;
        match trough {
            None => {
                if y < y_eq - 0.01 && prev_vy < 0. && vy >= 0. {
                    let frac = -prev_vy / (vy - prev_vy).max(1e-9);
                    trough = Some(((f64::from(i - 1) + frac) * tick(), y));
                }
            }
            Some((t_low, y_low)) => {
                if y > y_low + 0.005 && prev_vy > 0. && vy <= 0. {
                    let frac = prev_vy / (prev_vy - vy).max(1e-9);
                    let t_high = (f64::from(i - 1) + frac) * tick();
                    period = 2. * (t_high - t_low);
                    break;
                }
            }
        }
        prev_vy = vy;
    }
    [draught, period]
}

/// Final slope (height over base radius) of a dry sand column that collapses under gravity.
fn sand_slope(g: f64) -> f64 {
    let column = |[x, z]: [f64; 2]| {
        let sand = if x.hypot(z) <= 0.35 { 0.7 } else { 0. };
        Column {
            height: sand,
            soil: [0., sand, 0., 0.],
            moisture: 0.,
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        }
    };
    let mut world = Domain::new_box(column, [[-2.5, -2.5], [2.5, 2.5]]);
    set_gravity(&mut world, g);
    for _ in 0..ticks(8.) {
        world.step_empty(tick(), Location::ZERO);
    }
    let peak = world.sample(Location::ZERO).height;
    let edge = (0..120)
        .map(|i| 0.02 * f64::from(i))
        .take_while(|&r| world.sample(Location::new(r, 0., 0.)).height > 5e-3)
        .last()
        .unwrap_or(0.);
    peak / edge
}

/// Peak height above the water of a wheel splash (m) and terminal fall speed of
/// large drops (> 2 mm) falling 20+ m from a high trough (m/s).
fn splash_and_drops(g: f64) -> [f64; 2] {
    const SHELF: f64 = 30.0;
    const DEEP: f64 = 0.20;
    const SPEED: f64 = 5.5;
    let trough = |[x, _]: [f64; 2]| {
        let ax = x.abs();
        if ax <= 0.5 {
            Column {
                height: SHELF,
                hardness: 1.,
                joints: 0.,
                water_level: Some(SHELF + DEEP),
                ..Column::default()
            }
        } else if ax <= 0.75 {
            Column {
                height: SHELF + DEEP + 0.20,
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            }
        } else {
            Column {
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            }
        }
    };
    let mut world = Domain::new_box(trough, [[-8., -1.], [8., 6.]]);
    set_gravity(&mut world, g);
    let mut top = 0_f64;
    let mut speeds = vec![];
    let roll_ticks = ticks(0.6);
    for i in 0..ticks(11.) {
        if i < roll_ticks {
            let z = f64::from(i) * tick() * SPEED;
            let place = Location::new(0., SHELF, z);
            world.step_with(tick(), place, |ground, origin, dt| {
                let at = place.relative_to(origin);
                let dt = dt / 4.;
                for k in 0..4 {
                    ground.immerse(Immersion {
                        wheel: Some(0),
                        position: [
                            at[0],
                            at[1] + WHEEL_RADIUS,
                            at[2] + SPEED * dt * (f64::from(k) + 0.5),
                        ],
                        velocity: [0., 0., SPEED],
                        axle: [1., 0., 0.],
                        forward: [0., 0., 1.],
                        up: [0., 1., 0.],
                        omega: SPEED / WHEEL_RADIUS,
                        radius: WHEEL_RADIUS,
                        width: WHEEL_WIDTH,
                        dt,
                        ..Immersion::default()
                    });
                }
            });
        } else {
            world.step_empty(tick(), Location::new(0., SHELF, 3.));
        }
        for q in world.particles().iter().filter(|q| q.water && !q.haze) {
            let y = q.position.relative_to(Location::ZERO)[1];
            top = top.max(y - (SHELF + DEEP));
            if y < 10. && f64::from(q.drop_diameter) >= 0.002 && q.velocity[1] < 0. {
                speeds.push(-q.velocity[1]);
            }
        }
    }
    speeds.sort_by(f64::total_cmp);
    let fall = if speeds.is_empty() {
        f64::NAN
    } else {
        speeds[(speeds.len() * 9) / 10]
    };
    [top, fall]
}

/// Walk-to-run transition speed (m/s) and standing jump hip rise (m) of a person
/// stepped inside a `Domain` (reading gravity from the world).
fn person_runs(g: f64) -> [f64; 2] {
    let mut world = Domain::new_box(asphalt, [[-2., -2.], [2., 40.]]);
    set_gravity(&mut world, g);
    let mut who = Person::new(Location::ZERO, 0.);
    who.build.pace = [0.5; 2];
    who.intent = Intent {
        go: [0., 1.],
        run: true,
        ..Intent::default()
    };
    let step = |world: &mut Domain, who: &mut Person| {
        let at = who.at();
        world.step_among(tick(), Controls::default(), Some(at), &mut [who]);
    };
    for _ in 0..ticks(1.5) {
        step(&mut world, &mut who);
    }
    while !who.runs() && who.build.pace[0] < 5. {
        who.build.pace = [who.build.pace[0] + 0.02; 2];
        for _ in 0..ticks(0.1) {
            step(&mut world, &mut who);
        }
    }
    let transition = who.velocity()[2];

    let mut world = Domain::new_box(asphalt, [[-2., -2.], [2., 2.]]);
    set_gravity(&mut world, g);
    let mut who = Person::new(Location::ZERO, 0.);
    for _ in 0..ticks(0.5) {
        step(&mut world, &mut who);
    }
    let rest = who.hips().relative_to(Location::ZERO)[1];
    who.intent.jump = true;
    let mut peak = rest;
    for _ in 0..ticks(5.) {
        step(&mut world, &mut who);
        peak = peak.max(who.hips().relative_to(Location::ZERO)[1]);
    }
    [transition, peak - rest]
}

/// Live gravity change (9.81 -> 1.62 -> 9.81) with a parked pickup on the shore,
/// a sleeping boat on a pond, and a floating crate on the pond.
fn live_switch() -> Lines {
    let shore_and_pond = |[x, z]: [f64; 2]| {
        if x.abs() <= 7. && (1. ..=11.).contains(&z) {
            Column {
                height: -3.0,
                hardness: 1.,
                joints: 0.,
                water_level: Some(0.),
                ..Column::default()
            }
        } else {
            Column {
                height: 0.5,
                asphalt: 1.,
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            }
        }
    };
    let mut world = Domain::new_with_pickup(shore_and_pond);
    world.relocate(Location::new(0., 0.5, -4.), 0.);
    let bodies = Bodies::join(&mut world);
    let crate_slot = bodies.add(
        &mut world,
        Solid::new(Shape::cuboid([0.4; 3]), 500.),
        Pose::at(Location::new(4., 0., 6.)),
    );
    let mut boat = Boat::landing_craft(Location::new(-4., 0., 6.), 0.);
    let parked = Controls {
        brake: true,
        ..Controls::default()
    };
    let step = |world: &mut Domain, boat: &mut Boat| {
        world.step_among(tick(), parked, None, &mut [boat]);
    };

    // Phase 1: settle at Earth gravity until both boat and crate are asleep.
    for i in 0..ticks(18.) {
        step(&mut world, &mut boat);
        if i >= ticks(2.) && boat.rests() && bodies.rests(&world, crate_slot) {
            break;
        }
    }
    let boat_slept = boat.rests();
    let crate_slept = bodies.rests(&world, crate_slot);
    let truck_y0 = world.pose().position.relative_to(Location::ZERO)[1];
    let boat_y0 = boat.pose().at.relative_to(Location::ZERO)[1];
    let crate_y0 = bodies
        .pose(&world, crate_slot)
        .expect("crate exists")
        .at
        .relative_to(Location::ZERO)[1];

    // Phase 2: switch to Moon gravity. Check waking within the first 0.5 s so a
    // splash wave from the crate 8 m away cannot wake the boat by itself.
    set_gravity(&mut world, MOON);
    let mut truck_rise = 0_f64;
    let mut boat_woke = false;
    let mut crate_woke = false;
    let mut max_vy = 0_f64;
    let early = ticks(0.5);
    for i in 0..ticks(4.) {
        step(&mut world, &mut boat);
        let tp = world.pose();
        let bp = boat.pose();
        let cs = bodies.state(&world, crate_slot).expect("crate exists");
        truck_rise = truck_rise.max(tp.position.relative_to(Location::ZERO)[1] - truck_y0);
        if i < early {
            boat_woke |= !boat.rests();
            crate_woke |= !bodies.rests(&world, crate_slot);
        }
        max_vy = max_vy
            .max(tp.velocity[1].abs())
            .max(bp.velocity.y.abs())
            .max(cs.twist[1].abs());
    }
    let crate_moon_err = (bodies
        .pose(&world, crate_slot)
        .expect("crate exists")
        .at
        .relative_to(Location::ZERO)[1]
        - crate_y0)
        .abs();

    // Phase 3: switch back to Earth gravity and settle.
    set_gravity(&mut world, EARTH);
    for _ in 0..ticks(6.) {
        step(&mut world, &mut boat);
        let tp = world.pose();
        let bp = boat.pose();
        let cs = bodies.state(&world, crate_slot).expect("crate exists");
        max_vy = max_vy
            .max(tp.velocity[1].abs())
            .max(bp.velocity.y.abs())
            .max(cs.twist[1].abs());
    }
    let truck_err = (world.pose().position.relative_to(Location::ZERO)[1] - truck_y0).abs();
    let boat_err = (boat.pose().at.relative_to(Location::ZERO)[1] - boat_y0).abs();
    let crate_err = (bodies
        .pose(&world, crate_slot)
        .expect("crate exists")
        .at
        .relative_to(Location::ZERO)[1]
        - crate_y0)
        .abs();
    let back_err = truck_err.max(boat_err).max(crate_err);

    vec![Box::new(move |b| {
        b.within(
            "switch to 1.62: parked pickup rises on its springs",
            "m",
            truck_rise,
            0.06..=0.22,
        )
        .must()
        .gap("oxel-vehicle, oxel-ground: pickup ignores live gravity change on ports.gravity");
        b.near(
            "switch to 1.62: sleeping boat wakes",
            "1",
            f64::from(u8::from(boat_slept && boat_woke)),
            1.,
            0.,
        )
        .must()
        .gap("oxel-boat, oxel-ground: sleeping boat does not wake on a live gravity change");
        b.near(
            "switch to 1.62: floating crate wakes",
            "1",
            f64::from(u8::from(crate_slept && crate_woke)),
            1.,
            0.,
        )
        .must();
        b.within(
            "switch to 1.62: floating crate keeps its draught",
            "mm",
            1e3 * crate_moon_err,
            0. ..=50.,
        )
        .must()
        .gap("oxel-bodies: buoyancy in oxel-bodies/water.rs uses constant 9.81 while weight uses ports.gravity");
        b.within(
            "switch 9.81 -> 1.62 -> 9.81: fastest vertical jump",
            "m/s",
            max_vy,
            0. ..=0.8,
        )
        .must()
        .gap("oxel-bodies: mismatched 9.81 buoyancy launches the floating crate when gravity drops to 1.62");
        b.within(
            "switch back to 9.81: height off from before",
            "mm",
            1e3 * back_err,
            0. ..=30.,
        )
        .must();
    })]
}

pub fn moon_in_the_lake(bench: &mut Bench) {
    let pair = |f: fn(f64) -> f64| rayon::join(|| f(EARTH), || f(MOON));
    let pair2 = |f: fn(f64) -> [f64; 2]| rayon::join(|| f(EARTH), || f(MOON));
    let pair3 = |f: fn(f64) -> [f64; 3]| rayon::join(|| f(EARTH), || f(MOON));

    let (((t_e, t_m), (p_e, p_m)), ((w_e, w_m), (b_e, b_m))) = rayon::join(
        || rayon::join(|| pair(crate_fall), || pair3(pickup_runs)),
        || rayon::join(|| pair(wave_speed), || pair2(boat_bob)),
    );
    let (((s_e, s_m), (d_e, d_m)), ((u_e, u_m), switch)) = rayon::join(
        || rayon::join(|| pair(sand_slope), || pair2(splash_and_drops)),
        || rayon::join(|| pair2(person_runs), live_switch),
    );

    let inv_sqrt = (1. / RATIO).sqrt();
    let sqrt = RATIO.sqrt();
    let inv = 1. / RATIO;

    bench
        .near(
            "crate falling 5 m: time at 1.62 over 9.81",
            "1",
            t_m / t_e,
            inv_sqrt,
            0.08,
        )
        .must();
    bench
        .near(
            "pickup braking from 40 km/h: way at 1.62 over 9.81",
            "1",
            p_m[2] / p_e[2],
            inv,
            0.9,
        )
        .must()
        .gap("oxel-vehicle, oxel-ground: pickup does not read gravity from world.ports().gravity");
    bench
        .near(
            "pickup parked: spring sag at 1.62 over 9.81",
            "1",
            p_m[0] / p_e[0],
            RATIO,
            0.03,
        )
        .must()
        .gap("oxel-vehicle, oxel-ground: pickup does not read gravity from world.ports().gravity");
    bench
        .near(
            "pickup parked: load on ground at 1.62 over 9.81",
            "1",
            p_m[1] / p_e[1],
            RATIO,
            0.02,
        )
        .must()
        .gap("oxel-vehicle, oxel-ground: pickup does not read gravity from world.ports().gravity");
    bench
        .near(
            "wave on 1 m of water: speed at 1.62 over 9.81",
            "1",
            w_m / w_e,
            sqrt,
            0.04,
        )
        .must()
        .gap("oxel-hydro, oxel-ground: shallow-water flow uses constant 9.81 instead of ports.gravity");
    bench
        .near(
            "boat in a lake: draught at 1.62 over 9.81",
            "1",
            b_m[0] / b_e[0],
            1.,
            0.05,
        )
        .must();
    bench
        .within(
            "boat in a lake: bob period on Earth",
            "s",
            b_e[1],
            1.5..=6.0,
        )
        .must();
    bench
        .near(
            "boat in a lake: bob period at 1.62 over 9.81",
            "1",
            b_m[1] / b_e[1],
            inv_sqrt,
            0.35,
        )
        .must()
        .gap("oxel-boat, oxel-ground: boat does not read ground.gravity()");
    bench
        .near(
            "heap of dry sand: slope at 1.62 over 9.81",
            "1",
            s_m / s_e,
            1.,
            0.1,
        )
        .must();
    bench
        .near(
            "large water drops: fall speed at 1.62 over 9.81",
            "1",
            d_m[1] / d_e[1],
            sqrt,
            0.08,
        )
        .must()
        .gap("oxel-hydro, oxel-ground: drop fall speed in oxel-hydro/spray.rs uses constant 9.81");
    bench
        .near(
            "person: walk-to-run speed at 1.62 over 9.81",
            "1",
            u_m[0] / u_e[0],
            sqrt,
            0.1,
        )
        .must()
        .gap("oxel-walker, oxel-ground: Person keeps self.gravity instead of reading ground.gravity()");
    bench
        .within(
            "person: jump height at 1.62 over 9.81",
            "1",
            u_m[1] / u_e[1],
            3.5..=9.5,
        )
        .must()
        .gap("oxel-walker, oxel-ground: Person keeps self.gravity instead of reading ground.gravity()");
    bench
        .within(
            "thrown splash: peak height at 1.62 over 9.81",
            "1",
            d_m[0] / d_e[0],
            3.5..=6.8,
        )
        .must()
        .gap("oxel-hydro, oxel-ground: thrown water parcels use constant 9.81 instead of ports.gravity");
    switch.into_iter().for_each(|line| line(bench));
}
