//! A repeatable drive over fresh ground. Take the plate and snow readings
//! once from a real column and repeat it, so neither solver benefits from
//! running in a previous wheel's tracks. Track retention has its own test.
use oxel_soil::{Layer, SoilParams, snow::Snow};
use oxel_systems::ground::Strength;
use oxel_systems::{
    ground::{Ground, Surface},
    math::{norm, sub},
};
use oxel_vehicle::build::MOST_WHEELS;
use oxel_vehicle::rigid::PLATE_PRESSURES;
use oxel_vehicle::{Controls, Detail, Road, Vehicle, fleet, rigid::bed::Bed};

#[derive(Clone, Copy)]
struct Lane {
    surface: Surface,
    bed: Option<Bed>,
    loaded: f64,
    work: f64,
    tracks: [(f64, f64); MOST_WHEELS],
}
impl Ground for Lane {
    fn sample(&self, _: f64, _: f64) -> Surface {
        self.surface
    }
    fn loaded(&self, _: f64, _: f64, _: f64, _: f64) -> f64 {
        self.loaded
    }
}
impl Road for Lane {
    fn track(&mut self, c: oxel_systems::ground::Contact) {
        self.tracks[c.wheel.expect("tyre track")] = (c.slip_speed, c.work);
    }

    fn loading(&self, _: f64, _: f64, _: f64, _: f64) -> f64 {
        self.work
    }
    fn bed(&self, _: f64, _: f64, _: f64) -> Option<Bed> {
        self.bed
    }
}

fn lane(material: u32, v: &Vehicle) -> Lane {
    lane_with(material, v, &SoilParams::default())
}

fn lane_with(material: u32, v: &Vehicle, soil: &SoilParams) -> Lane {
    let t = &v.wheels[0].mount.tyre;
    let mut surface = Surface {
        material,
        ..Default::default()
    };
    let mut work = 0.;
    let mut loaded = 0.;
    let bed = match material {
        0 => None,
        5 => {
            surface.snow_depth = 0.12;
            surface.snow_density = 260.;
            let snow = Snow {
                depth: surface.snow_depth,
                swe: surface.snow_density * surface.snow_depth / 1000.,
                temperature: -5.,
                ..Default::default()
            };
            let [sunk, press] =
                snow.gives_with(t.presses, t.width, &soil.snow_press, &soil.snow_bonds);
            loaded = -sunk;
            work = press;
            None
        }
        _ => {
            surface.moisture = if material == 4 { 0.7 } else { 0.05 };
            surface.soil_depth = 0.5;
            let mut layer = Layer {
                moisture: surface.moisture,
                ..Default::default()
            };
            layer.soil[material as usize - 1] = surface.soil_depth;
            let plates = PLATE_PRESSURES.map(|p| {
                let r = layer.strength_with(p, t.width, soil);
                Strength {
                    sinkage: r.sinkage,
                    shear_pa: r.shear_pa,
                    shear_length: r.shear_length,
                    rolling: r.rolling,
                }
            });
            Bed::from_plates(PLATE_PRESSURES, plates)
        }
    };
    Lane {
        surface,
        bed,
        loaded,
        work,
        tracks: [(0., 0.); MOST_WHEELS],
    }
}

#[derive(Default)]
struct Count {
    batches: usize,
    reads: std::cell::Cell<usize>,
    tracks: usize,
    samples: std::cell::Cell<usize>,
    bearing: f64,
    impulse: [f64; 3],
    surface: Surface,
}
impl Ground for Count {
    fn sample(&self, _: f64, _: f64) -> Surface {
        self.samples.set(self.samples.get() + 1);
        self.surface
    }
}
impl Road for Count {
    fn coarse(&self, _: f64, _: f64, _: f64, _: f64) -> (Surface, Option<Bed>, f64, f64) {
        self.reads.set(self.reads.get() + 1);
        (self.surface, None, self.surface.height, 0.)
    }
    fn tracks(&mut self, prints: &mut dyn Iterator<Item = (oxel_systems::ground::Contact, bool)>) {
        self.batches += 1;
        for (c, soft) in prints {
            if soft {
                self.track(c);
            } else {
                self.pavement(c);
            }
        }
    }
    fn track(&mut self, c: oxel_systems::ground::Contact) {
        self.tracks += 1;
        self.bearing -= c.impulse[1];
        for (a, b) in self.impulse.iter_mut().zip(c.impulse) {
            *a += b;
        }
    }
}

#[test]
fn returns_to_the_same_support_without_bouncing_or_refuelling() {
    for build in [fleet::pickup(), fleet::sedan(), fleet::sixwheeler()] {
        let mut v = Vehicle::new(build);
        let mut road = lane(0, &v);
        v.wears(0, oxel_vehicle::CoatLoad::mass(1.), 0.4);
        let coat = v.wheels[0].coating_kg;
        let input = Controls {
            throttle: 0.6,
            steer: 0.01,
            ..Default::default()
        };
        for _ in 0..300 {
            v.step_at(Detail::Far, 1. / 60., input, &mut road);
        }
        assert!(v.speed() > 1.);
        assert!(v.power.fuel_kg > 0.);
        for detail in [
            Detail::Full,
            Detail::Far,
            Detail::Full,
            Detail::Far,
            Detail::Full,
        ] {
            let before = v.clone();
            let dt = 1. / 120.;
            v.step_at(detail, dt, input, &mut road);
            assert_eq!(v.detail(), detail);
            assert!(v.power.fuel_kg >= before.power.fuel_kg);
            assert!(
                v.velocity[1].abs() < 0.1,
                "{} y speed {}",
                v.build.name,
                v.velocity[1]
            );
            assert!(
                norm(sub(v.velocity, before.velocity)) < dt * v.gravity,
                "{} speed {:?} -> {:?}",
                v.build.name,
                before.velocity,
                v.velocity
            );
            assert!((v.angular_velocity[1] - before.angular_velocity[1]).abs() < 0.1);
            assert!((v.position[1] - before.position[1]).abs() < 0.002);
            assert!(v.wheels.iter().all(|w| w.grounded));
            assert_eq!(v.wheels[0].coating_kg, coat);
        }
    }
}

#[test]
fn a_locked_free_axle_cannot_spin_up_instantly_on_release() {
    let mut v = Vehicle::new(fleet::sedan());
    let mut road = lane(0, &v);
    let h = 1. / 240.;
    for _ in 0..720 {
        v.step_at(
            Detail::Far,
            h,
            Controls {
                throttle: 0.8,
                ..Default::default()
            },
            &mut road,
        );
    }
    for _ in 0..90 {
        v.step_at(
            Detail::Far,
            h,
            Controls {
                handbrake: true,
                ..Default::default()
            },
            &mut road,
        );
    }
    assert_eq!(v.detail(), Detail::Full);
    assert!(v.speed() > 2.);
    assert!(v.wheels.last().expect("rear axle").omega.abs() < 1.);
    let mut reference = v.clone();
    reference.step(h, Controls::default(), &mut road);
    v.step_at(Detail::Far, h, Controls::default(), &mut road);
    assert!(v == reference);
}

#[test]
fn compressing_deep_mud_is_not_a_drop_through_air() {
    let mut car = Vehicle::new(fleet::sedan());
    let mut mud = lane(4, &car);
    let layer = Layer {
        soil: [0., 0., 0., 0.5],
        moisture: mud.surface.moisture,
        ..Default::default()
    };
    let m = &car.wheels[0].mount;
    mud.loaded = -layer.slurry_yield(m.tyre.presses, m.tyre.width);
    assert!(-mud.loaded > m.spring.longest - m.spring.stands + m.squeezed());
    let y = car.position[1];
    car.step_at(Detail::Far, 1. / 60., Controls::default(), &mut mud);
    assert_eq!(car.detail(), Detail::Far);
    assert!(car.position[1] < y && car.position[1] > y + mud.loaded);
}

#[test]
fn switching_during_a_skid_does_not_spin_the_locked_wheels_back_up() {
    use oxel_vehicle::DrivingHelp;
    for hz in [15, 60, 240] {
        let dt = 1. / hz as f64;
        let mut road = Count::default();
        let mut v = Vehicle::default();
        let brake = Controls {
            brake: true,
            help: DrivingHelp::Off,
            ..Default::default()
        };
        for _ in 0..6 * hz {
            v.step_at(
                Detail::Far,
                dt,
                Controls {
                    throttle: 0.8,
                    ..Default::default()
                },
                &mut road,
            );
        }
        let mut turn = v.clone();
        for _ in 0..hz / 2 {
            v.step(dt, brake, &mut road);
        }
        let before = v.speed();
        assert!(v.wheels.iter().all(|w| w.omega.abs() < 1.));
        v.step_at(Detail::Far, dt, brake, &mut road);
        assert_eq!(v.detail(), Detail::Far);
        assert!(v.speed() < before);
        for w in &v.wheels {
            let reach = w.normal_load * v.build.grips.road * w.mount.tyre.radius * dt / w.inertia();
            assert!(w.omega.abs() < 1. + reach);
        }
        let mixed = Controls {
            steer: 1.,
            brake: true,
            ..Default::default()
        };
        for _ in 0..5 * hz {
            let old = turn.velocity;
            let drag = 0.5 * turn.air.density() * turn.build.body.areas[2] * turn.speed().powi(2)
                / turn.mass();
            turn.step_at(Detail::Far, dt, mixed, &mut road);
            assert!(
                norm(sub(old, turn.velocity))
                    <= dt * (turn.gravity * turn.build.grips.road + drag + 1e-6)
            );
        }
    }
}

#[test]
fn a_parked_car_cannot_turn_downhill_while_detail_is_far() {
    struct Hill;
    impl Ground for Hill {
        fn sample(&self, _: f64, z: f64) -> Surface {
            Surface {
                height: 0.2 * z,
                normal: oxel_systems::math::unit_or([0., 1., -0.2], [0., 1., 0.]),
                ..Default::default()
            }
        }
    }
    impl Road for Hill {}
    let mut v = Vehicle::spawn(0., 0., 0.55, &Hill);
    let brake = Controls {
        brake: true,
        ..Default::default()
    };
    for _ in 0..120 {
        v.step_at(Detail::Far, 1. / 60., brake, &mut Hill);
    }
    let yaw = v.yaw();
    let position = v.position;
    for _ in 0..600 {
        v.step_at(Detail::Far, 1. / 60., brake, &mut Hill);
    }
    assert_eq!(v.detail(), Detail::Far);
    assert!((v.yaw() - yaw).abs() < 1e-8);
    assert!(norm(sub(position, v.position)) < 1e-5);
}

#[test]
fn the_ground_takes_the_suspensions_momentum_on_entry() {
    let mut car = Vehicle::default();
    let mut road = Count::default();
    road.surface.material = 1;
    for w in &mut car.wheels {
        w.travel_rate = 0.3;
        w.grounded = true;
    }
    car.sync_wheels();
    let before = car.momenta().0;
    let dt = 1. / 60.;
    car.step_at(Detail::Far, dt, Controls::default(), &mut road);
    assert_eq!(car.detail(), Detail::Far);
    let after = car.momenta().0;
    let external = [0., -car.mass() * car.gravity * dt, 0.];
    let expected = sub(external, sub(after, before));
    assert!(
        norm(sub(expected, road.impulse)) < 1e-7,
        "{expected:?} vs {:?}",
        road.impulse
    );
}

#[test]
fn distant_soft_tyres_carry_the_axle_load_past_the_crown() {
    let mut build = fleet::sixwheeler();
    for m in &mut std::sync::Arc::make_mut(&mut build).mounts {
        m.tyre.stiffness = 140_000.;
    }
    let v = Vehicle::new(build);
    let mut road = lane(0, &v);
    for hz in [30, 60, 144] {
        let mut truck = v.clone().put(0., 0., 0., &road);
        truck.step_at(
            Detail::Far,
            1. / f64::from(hz),
            Controls::default(),
            &mut road,
        );
        assert_eq!(truck.detail(), Detail::Far);
        for w in &truck.wheels {
            let tyre = w.mount.tyre;
            let expected = w.normal_load / tyre.stiffness;
            assert!(expected > tyre.radius - tyre.core);
            assert!(
                (w.deflection - expected).abs() < 1e-12,
                "{hz} Hz, {} vs {expected}",
                w.deflection
            );
        }
    }
}

#[test]
fn low_range_lets_the_tread_clear_mud_with_help_on() {
    use oxel_vehicle::DrivingHelp;
    for detail in [Detail::Full, Detail::Far] {
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let run = |help, limits_spin, low_gear| {
                let mut build = fleet::sixwheeler();
                std::sync::Arc::make_mut(&mut build).aids.limits_spin = limits_spin;
                let truck = Vehicle::new(build);
                let mut road = lane(4, &truck);
                let mut truck = truck.put(0., 0., 0., &road);
                let mut controls = Controls {
                    help,
                    low_gear,
                    diff_lock: true,
                    ..Default::default()
                };
                truck.step_at(detail, dt, controls, &mut road);
                assert_eq!(truck.power.is_low(), low_gear);
                controls.throttle = 1.;
                for _ in 0..hz {
                    truck.step_at(detail, dt, controls, &mut road);
                }
                assert_eq!(truck.detail(), detail);
                truck.power.fuel_kg
            };
            for help in [DrivingHelp::Full, DrivingHelp::Some, DrivingHelp::Off] {
                assert_eq!(
                    run(help, true, true),
                    run(help, false, true),
                    "{detail:?} {help:?} {hz}"
                );
            }
            assert_ne!(
                run(DrivingHelp::Full, true, false),
                run(DrivingHelp::Full, false, false),
                "{detail:?} {hz}"
            );
        }
    }
}

#[test]
fn low_range_keeps_the_selected_countersteer() {
    for detail in [Detail::Full, Detail::Far] {
        for hz in [30, 60, 144] {
            let mut build = fleet::sixwheeler();
            std::sync::Arc::make_mut(&mut build).aids.corrects = 1.;
            let truck = Vehicle::new(build);
            let mut road = lane(4, &truck);
            let mut truck = truck.put(0., 0., 0., &road);
            let mut controls = Controls {
                low_gear: true,
                ..Default::default()
            };
            let dt = 1. / f64::from(hz);
            truck.step_at(detail, dt, controls, &mut road);
            assert!(truck.power.is_low());
            truck.velocity = [1., 0., 2.];
            controls.throttle = 1.;
            truck.step_at(detail, dt, controls, &mut road);
            assert_eq!(truck.detail(), detail);
            assert!(truck.wheels[0].steer > 0., "{detail:?} {hz} Hz");
        }
    }
}
