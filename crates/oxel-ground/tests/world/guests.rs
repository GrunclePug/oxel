//! Vehicles that come to a world beside the pickup that belongs to it.
use oxel_ground::{Column, Controls, Domain, Guest, Location, Road, systems::ground::Ground};
use oxel_vehicle::{Vehicle, fleet, rigid::Lent};

const DT: f64 = 1. / 60.;
/// Metres of water over a level bed of rock.
const DEEP: f64 = 0.55;

struct Drives {
    v: Vehicle,
    origin: Location,
    input: oxel_vehicle::Controls,
}
impl Drives {
    /// A buggy at rest at a place.
    fn at(x: f64, z: f64) -> Self {
        let build = fleet::buggy();
        let mut v = Vehicle::new(build);
        v.first = 16;
        v.translate([x, 0., z]);
        Self {
            v,
            origin: Location::ZERO,
            input: brake(),
        }
    }

    fn motorcycle(speed: f64) -> Self {
        let mut v = Vehicle::new(fleet::motorcycle());
        v.first = 16;
        v.velocity[2] = speed;
        for w in &mut v.wheels {
            w.omega = speed / (w.mount.tyre.radius - w.deflection);
        }
        v.sync_wheels();
        Self {
            v,
            origin: Location::ZERO,
            input: oxel_vehicle::Controls {
                tyre: oxel_vehicle::TyreKind::AllTerrain,
                ..brake()
            },
        }
    }

    fn ride(&mut self, world: &mut Domain, dt: f64) {
        world.step_among(dt, Controls::default(), Some(self.at()), &mut [self]);
    }
}
impl Guest for Drives {
    fn at(&self) -> Location {
        self.origin.translated(self.v.position)
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!("it asks for the road")
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.v.translate(self.origin.relative_to(origin));
        self.origin = origin;
        self.v.step(dt, self.input, &mut Lent(road));
    }
}
fn brake() -> oxel_vehicle::Controls {
    Controls {
        brake: true,
        ..Default::default()
    }
    .into()
}
fn pool(_: [f64; 2]) -> Column {
    Column {
        water_level: Some(DEEP),
        ..Default::default()
    }
}
fn run(world: &mut Domain, seconds: f64, guests: &mut [&mut (dyn Guest + Send)]) {
    for _ in 0..(seconds / DT).round() as usize {
        let stand = Controls {
            brake: true,
            ..Default::default()
        };
        world.step_among(DT, stand, Some(Location::ZERO), guests);
    }
}
/// Level of the water at a place.
fn level(world: &Domain, x: f64, z: f64) -> f64 {
    let here = world.sample(Location::new(x, 0., z));
    here.height + here.water
}

// A coefficient on an undeformable plane will not show the time and
// travel needed for a tyre to mobilise the shear strength of the bed.
fn dirt(_: [f64; 2]) -> Column {
    Column {
        soil: [0.06, 0.1, 0.84, 0.].map(|share| share * 0.8),
        moisture: 0.03,
        compaction: 0.4,
        hardness: 0.95,
        ..Default::default()
    }
}

#[test]
fn the_motorcycle_starts_on_the_grounds_gravel_and_reverses_on_dirt() {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        for reverse in [false, true] {
            let mut world = Domain::new_empty(move |xz| {
                if reverse {
                    dirt(xz)
                } else {
                    Column {
                        soil: [0.02, 0., 0., 0.],
                        moisture: 0.1,
                        compaction: 0.6,
                        hardness: 0.95,
                        ..Default::default()
                    }
                }
            });
            let mut bike = Drives::motorcycle(0.);
            for _ in 0..hz {
                bike.ride(&mut world, dt);
            }
            bike.input.throttle = if reverse { -1. } else { 1. };
            bike.input.brake = false;
            for _ in 0..2 * hz {
                bike.ride(&mut world, dt);
                assert!(!bike.v.fallen);
            }
            let moved = bike.at().relative_to(Location::ZERO)[2];
            if reverse {
                assert_eq!(bike.v.power.drive.gear, 0);
                assert!(moved < -0.3, "{hz} Hz, only {moved} m in reverse");
            } else {
                assert!(bike.v.velocity[2] > 4., "{hz} Hz, only {moved} m in first");
            }
        }
    }
}

#[test]
fn the_motorcycle_rider_walks_a_spinning_rear_out_of_a_rut() {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        // A shallow waterlogged hollow under the rear wheel, firm
        // ground within reach to either side of it.
        let mut world = Domain::new_empty(|[x, z]: [f64; 2]| {
            let hollow = (1. - (x / 0.3).powi(2) - ((z + 0.75) / 0.5).powi(2)).max(0.);
            Column {
                height: -0.11 * hollow,
                soil: [0.04, 0.06, 0.25, 0.65].map(|share| share * 0.8),
                moisture: 0.85,
                hardness: 0.95,
                water_level: Some(-0.1),
                ..Default::default()
            }
        });
        let mut bike = Drives::motorcycle(0.);
        for _ in 0..hz {
            bike.ride(&mut world, dt);
        }
        bike.input.throttle = 1.;
        bike.input.brake = false;
        let mut walked = 0.;
        let mut bank = 0_f64;
        for _ in 0..4 * hz {
            bike.ride(&mut world, dt);
            if bike.v.feet().into_iter().all(|f| f > 0.95) {
                walked += bike.v.feels.walks * dt;
            }
            bank = bank.max(bike.v.lean()[0].abs().to_degrees());
        }
        let moved = bike.at().relative_to(Location::ZERO)[2];
        assert!(
            moved > 0.85 && bank < 20. && walked > 0.2,
            "{hz} Hz, advanced {moved} m, banked {bank}°, pushed for {walked} s"
        );
    }
}

/// With gas that holds the speed, and with so much that the rear wheel spins. Nobody closes the
/// throttle for the player, so that bend is wider and leans less.
#[test]
fn the_motorcycle_can_hold_a_bend_on_deformable_dirt() {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        for (gas, least) in [(0.2, 10.), (0.45, 5.)] {
            for speed in [8., 15.] {
                let mut world = Domain::new_empty(dirt);
                let mut bike = Drives::motorcycle(speed);
                bike.input.brake = false;
                bike.input.throttle = gas;
                let text = format!("{hz} Hz, {speed} m/s, gas {gas}");
                for i in 0..3 * hz {
                    if i * 10 >= 3 * hz {
                        bike.input.steer = 0.75;
                    }
                    bike.ride(&mut world, dt);
                    let bank = bike.v.lean()[0].to_degrees();
                    assert!(!bike.v.chassis_grounded && !bike.v.fallen, "{text}");
                    if i > 2 * hz {
                        assert!((least..25.).contains(&bank), "{text}: {bank}°");
                    }
                }
                let (yaw, goes) = (bike.v.yaw(), bike.v.speed());
                assert!(
                    yaw > 0.25 && goes > 0.75 * speed,
                    "{text}: turned by {yaw} rad, {goes} m/s"
                );
            }
        }
    }
}

/// Each holds back the water where it stands itself. What the other one holds back is no
/// push for it.
#[test]
fn two_that_stand_in_one_pool_stand_as_each_does_alone() {
    let mut alone = Domain::new_with_pickup(pool);
    run(&mut alone, 3., &mut []);
    let mut empty = Domain::new_empty(pool);
    let mut single = Drives::at(3.5, 0.);
    run(&mut empty, 3., &mut [&mut single]);

    let mut both = Domain::new_with_pickup(pool);
    let mut other = Drives::at(3.5, 0.);
    run(&mut both, 3., &mut [&mut other]);
    let off = both.pose().position.relative_to(alone.pose().position);
    assert!(
        off.iter().all(|x| x.abs() < 0.01),
        "the pickup is {off:?} off"
    );
    let off = other.at().relative_to(single.at());
    assert!(
        off.iter().all(|x| x.abs() < 0.01),
        "the buggy is {off:?} off"
    );
}

#[test]
fn one_that_is_set_down_elsewhere_or_leaves_makes_no_hole_and_no_wave() {
    let mut world = Domain::new_empty(pool);
    let mut guest = Drives::at(0., 0.);
    run(&mut world, 2., &mut [&mut guest]);
    world.let_go(guest.v.first);
    guest = Drives::at(12., 0.);
    run(&mut world, 3., &mut [&mut guest]);
    for (x, z) in [(0., 0.), (1., 1.5), (-1., -1.5)] {
        let off = level(&world, x, z) - DEEP;
        assert!(off.abs() < 0.03, "{off} m at {x}, {z}");
    }
    // Nobody has to say that it is gone for good.
    run(&mut world, 3., &mut []);
    for (x, z) in [(12., 0.), (13., 1.5), (11., -1.5)] {
        let off = level(&world, x, z) - DEEP;
        assert!(off.abs() < 0.03, "{off} m at {x}, {z}");
    }
}

#[test]
fn the_motorcycle_ploughs_mud_under_the_frame_in_a_slide() {
    use oxel_ground::{
        CELL,
        systems::math::{Z, turn},
    };
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut world = Domain::new_empty(|_| Column {
            height: 0.,
            soil: [0., 0., 0., 0.4],
            moisture: 0.75,
            steepest: 0.,
            ..Column::default()
        });
        let mut bike = Drives::motorcycle(9.);
        bike.v.orientation = turn(Z, -1.3);
        bike.v.angular_velocity = [0., 0., -1.2];
        bike.v.position[1] = 0.65;
        bike.v.velocity = [2., 0., 9.];
        bike.v.sync_wheels();
        bike.input = oxel_vehicle::Controls {
            engine_off: true,
            tyre: oxel_vehicle::TyreKind::AllTerrain,
            ..Default::default()
        };
        for _ in 0..hz {
            bike.ride(&mut world, dt);
            assert_eq!(bike.v.feet(), [0.; 2]);
        }
        let mut volume = 0.;
        let mut deep = 0_f64;
        let mut high = 0_f64;
        let mut heap = 0_f64;
        for i in -10..50 {
            for j in -12..114 {
                let point =
                    Location::new((f64::from(i) + 0.5) * CELL, 0., (f64::from(j) + 0.5) * CELL);
                let ground = world.sample(point);
                deep = deep.max(-ground.height);
                high = high.max(ground.height);
                let change = ground.soil.iter().sum::<f64>() - 0.4;
                volume += (-change).max(0.) * CELL * CELL;
                heap += change.max(0.) * CELL * CELL;
            }
        }
        println!(
            "{hz} Hz, cut {volume:.6} m³, pushed {heap:.6} m³, depth {deep:.3} m, heave {high:.3} m, grains {}",
            world.particles().len()
        );
        // An 8 cm wide guard cutting a 2 cm groove for five metres
        // sweeps eight litres. A slide bears on more than one guard.
        assert!(volume > 0.008 && heap > 0.004 && deep > 0.015);
    }
}
