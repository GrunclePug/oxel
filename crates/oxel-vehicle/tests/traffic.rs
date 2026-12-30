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

#[derive(Clone, Copy, Debug)]
enum Run {
    Full,
    Far,
    Changes,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    Coast,
    Power,
}
fn drive(mut v: Vehicle, mut road: Lane, run: Run, start: Start) -> [f64; 3] {
    v = v.put(0., 0., 0., &road);
    if start == Start::Coast {
        // Enter the bend at 30 km/h, coast to its exit, then accelerate.
        v.step(1. / 60., Controls::default(), &mut road);
        v.velocity = [0., 0., 30. / 3.6];
        for w in &mut v.wheels {
            w.omega = v.velocity[2] / (w.mount.tyre.radius - w.deflection);
        }
        v.sync_wheels();
    }
    let mut way = 0.;
    let mut heading = 0.;
    let mut far = 0.0_f64;
    let mut time = 0.0_f64;
    let mut i = 0;
    while time < 60. {
        let input = Controls {
            throttle: if start == Start::Coast && time < 4. {
                0.
            } else if time < 8. {
                0.50
            } else if time < 30. {
                0.74
            } else {
                0.55
            },
            steer: match start {
                Start::Coast if (0.5..3.5).contains(&time) => 0.12,
                Start::Power if (1.0..6.0).contains(&time) => 0.1,
                _ => 0.,
            },
            ..Default::default()
        };
        let dt = [0.014_f64, 0.021, 0.015][i % 3].min(60. - time);
        let detail = match run {
            Run::Full => Detail::Full,
            Run::Far => Detail::Far,
            Run::Changes => {
                if [2., 16., 26., 39., 49.]
                    .iter()
                    .filter(|&&t| time >= t)
                    .count()
                    % 2
                    == 1
                {
                    Detail::Far
                } else {
                    Detail::Full
                }
            }
        };
        let at = v.position;
        let yaw = v.yaw();
        v.step_at(detail, dt, input, &mut road);
        if v.detail() == Detail::Far {
            far += dt;
        }
        way += norm(sub(v.position, at));
        let turn = v.yaw() - yaw;
        heading += turn.sin().atan2(turn.cos());
        i += 1;
        time += dt;
    }
    let values = [way, norm(v.velocity), heading.to_degrees()];
    eprintln!(
        "DRIVE {} {} {run:?} {:.4} {:.4} {:.4} far={:.2} fuel={:.4}",
        v.build.name, road.surface.material, values[0], values[1], values[2], far, v.power.fuel_kg
    );
    match run {
        Run::Full => assert_eq!(far, 0.),
        // Collapsible cover may require full contact at entry.
        Run::Far => assert!(far > 59.9),
        Run::Changes => assert!((far - 38.).abs() < 0.1),
    }
    assert!(v.is_sound());
    values
}

#[test]
#[ignore = "60 s comparison of three vehicles over four proving beds"]
fn compare_detail() {
    let builds = [fleet::pickup(), fleet::sedan(), fleet::sixwheeler()];
    std::thread::scope(|scope| {
        for build in builds {
            for material in [0, 1, 4, 5] {
                let v = Vehicle::new(build.clone());
                scope.spawn(move || {
                    let road = lane(material, &v);
                    let full = drive(v.clone(), road, Run::Full, Start::Coast);
                    assert_eq!(
                        full[1] < 0.1,
                        material == 4 && std::sync::Arc::ptr_eq(&v.build, &fleet::sedan())
                    );
                    let values = [Run::Far, Run::Changes]
                        .map(|run| drive(v.clone(), road, run, Start::Coast));
                    for values in values {
                        assert_eq!(full[1] < 0.1, values[1] < 0.1);
                        for ((a, b), resolution) in
                            full.into_iter().zip(values).zip([0.1, 0.01, 0.1])
                        {
                            assert!(
                                (a - b).abs() <= (a.abs() * 0.1).max(resolution),
                                "{a} vs {b}"
                            );
                        }
                    }
                });
            }
        }
    });
}

fn compare_powered(v: Vehicle, road: Lane) {
    let full = drive(v.clone(), road, Run::Full, Start::Power);
    assert!(full[2] > 10.);
    for run in [Run::Far, Run::Changes] {
        let values = drive(v.clone(), road, run, Start::Power);
        for (a, b) in full.into_iter().zip(values) {
            assert!(
                (a - b).abs() <= a.abs() * 0.1,
                "{} {run:?}: {a} vs {b}",
                v.build.name
            );
        }
    }
}

#[test]
#[ignore = "60 s powered bend from rest, also with a different snow law"]
fn powered_snow_turn() {
    let mut soil = SoilParams::default();
    for pressure in [soil.snow_press.packs_pa, 150e3] {
        soil.snow_press.packs_pa = pressure;
        let v = Vehicle::new(fleet::sedan());
        let road = lane_with(5, &v, &soil);
        compare_powered(v, road);
    }
}

#[test]
#[ignore = "60 s powered bend from rest with linked driven axles"]
fn powered_mud_turn() {
    let v = Vehicle::new(fleet::pickup());
    let road = lane(4, &v);
    compare_powered(v, road);
}

#[test]
#[ignore = "60 s powered bend from rest with a driven tandem on snow and mud"]
fn powered_tandem_turn() {
    for material in [5, 4] {
        let v = Vehicle::new(fleet::sixwheeler());
        let road = lane(material, &v);
        compare_powered(v, road);
    }
}

#[test]
fn linked_axles_keep_one_shaft_speed_and_leave_slip_work_in_a_turn() {
    for (build, material) in [(fleet::sixwheeler(), 5), (fleet::pickup(), 4)] {
        let v = Vehicle::new(build);
        let mut road = lane(material, &v);
        let mut v = v.put(0., 0., 0., &road);
        // Four seconds into the powered bend, the tandem is scrubbing
        // sideways but its drive is well short of spinning on the spot.
        for i in 0..240 {
            let input = Controls {
                throttle: 0.5,
                steer: if i < 60 { 0. } else { 0.1 },
                ..Default::default()
            };
            let dt = [0.014, 0.021, 0.015][i % 3];
            v.step_at(Detail::Far, dt, input, &mut road);
        }
        assert_eq!(v.detail(), Detail::Far);
        let shaft = (v.wheels[0].omega + v.wheels[1].omega) * 0.5;
        for [left, right] in v.wheels.as_chunks::<2>().0 {
            let mean = (left.omega + right.omega) * 0.5;
            assert!((mean - shaft).abs() < 1e-9, "{mean} vs {shaft}");
        }
        for (w, &(slip, work)) in v.wheels.iter().zip(&road.tracks) {
            let rim = w.omega * (w.mount.tyre.radius - w.deflection);
            assert!((slip - (rim - w.patch_speed.hub)).abs() < 1e-9);
            assert!(slip > 0.01 && work > 0., "slip {slip}, work {work}");
        }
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
fn braking_does_not_split_a_pressure_step() {
    let mut road = Count::default();
    road.surface.material = 1;
    let mut lot = oxel_vehicle::traffic::Lot::default();
    for brake in [false, true, false] {
        let v = Vehicle::new(fleet::sixwheeler());
        lot.add(
            v,
            Controls {
                brake,
                ..Default::default()
            },
            Detail::Far,
        );
    }
    lot.step(1. / 60., &mut road);
    assert_eq!((road.batches, road.tracks), (1, 18));
    let mut v = Vehicle::new(fleet::sixwheeler());
    v.step_at(Detail::Far, 1. / 60., Controls::default(), &mut road);
    assert_eq!((road.batches, road.tracks), (2, 24));
}

#[test]
fn one_read_per_axle_and_one_print_per_tyre() {
    let mut road = Count::default();
    road.surface.material = 1;
    for build in [fleet::pickup(), fleet::sedan(), fleet::sixwheeler()] {
        let mut v = Vehicle::new(build);
        road.reads.set(0);
        road.bearing = 0.;
        road.tracks = 0;
        v.step_at(Detail::Far, 0.02, Controls::default(), &mut road);
        assert_eq!(v.detail(), Detail::Far);
        assert_eq!(road.reads.get(), v.build.axles.len());
        assert_eq!(road.tracks, v.wheels.len());
        assert_eq!(road.samples.get(), 0);
        assert!((road.bearing - v.mass() * v.gravity * 0.02).abs() < 1e-5);
    }
}

#[test]
fn sleep_until_a_driver_or_the_road_wakes_a_vehicle() {
    use oxel_vehicle::traffic::Lot;
    let mut group = Lot::default();
    let mut road = Count::default();
    let template = Vehicle::default();
    let brake = Controls {
        brake: true,
        ..Controls::default()
    };
    for i in 0..1000 {
        let mut v = template.clone();
        v.first = 4 * i;
        v.translate([i as f64 * 4., 0., 0.]);
        group.add(v, brake, Detail::Far);
    }
    let dt = 1. / 60.;
    for _ in 0..120 {
        if group.step(dt, &mut road) == 0 {
            break;
        }
    }
    let counts = (road.reads.get(), road.samples.get(), road.tracks);
    assert_eq!(group.step(dt, &mut road), 0);
    assert_eq!(counts, (road.reads.get(), road.samples.get(), road.tracks));
    group.drive(
        501,
        Controls {
            throttle: 1.,
            ..Controls::default()
        },
        Detail::Full,
    );
    assert_eq!(group.step(dt, &mut road), 1);
    assert_eq!(group.get(501).detail(), Detail::Full);
    road.surface.height += 0.04;
    group.disturbed(&road);
    assert_eq!(group.step(dt, &mut road), 1000);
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
fn a_drop_an_overturn_or_a_ford_stays_in_full_detail() {
    use oxel_systems::math::{Z, turn};
    for (lift, roll, depth) in [
        (0.30, 0., 0.),
        (1., 0., 0.),
        (0., std::f64::consts::PI, 0.),
        (0., 0., 0.3),
    ] {
        let mut v = Vehicle::default();
        let mut road = lane(0, &v);
        road.surface.water_depth = depth;
        v.translate([0., lift, 0.]);
        v.orientation = turn(Z, roll);
        let mut reference = v.clone();
        let mut same = road;
        v.step_at(Detail::Far, 0.02, Controls::default(), &mut road);
        reference.step(0.02, Controls::default(), &mut same);
        assert_eq!(v.detail(), Detail::Full);
        assert!(v == reference);
    }
}

#[test]
#[ignore = "wall time, run alone on an idle worker"]
fn cost_of_traffic() {
    use oxel_vehicle::traffic::Lot;
    use std::{hint::black_box, time::Instant};
    let mut lot = Lot::default();
    let mut asleep = Lot::default();
    let mut road = Count::default();
    road.surface.material = 1;
    let builds = [fleet::pickup(), fleet::sedan(), fleet::sixwheeler()];
    let dt = 1. / 60.;
    let mut reads = 0;
    let mut writes = 0;
    for i in 0..1200 {
        let mut v = Vehicle::new(builds[i % 3].clone());
        v.first = 8 * i;
        v.translate([i as f64 * 5., 0., 0.]);
        if i < 200 {
            reads += v.build.axles.len();
            writes += v.wheels.len();
            lot.add(
                v,
                Controls {
                    throttle: 0.65,
                    steer: 0.01,
                    ..Default::default()
                },
                Detail::Far,
            );
        } else {
            asleep.add(
                v,
                Controls {
                    brake: true,
                    ..Default::default()
                },
                Detail::Far,
            );
        }
    }
    assert_eq!(lot.step(dt, &mut road), 200);
    assert_eq!(road.reads.get(), reads);
    assert_eq!(road.tracks, writes);
    assert_eq!(road.samples.get(), 0);
    for _ in 0..120 {
        if asleep.step(dt, &mut road) == 0 {
            break;
        }
    }
    assert_eq!(asleep.step(dt, &mut road), 0);
    for _ in 0..120 {
        lot.step(dt, &mut road);
    }
    let before = lot.get(99).position;
    let mut driving = [0.; 21];
    let mut parked = [0.; 21];
    for (a, b) in driving.iter_mut().zip(&mut parked) {
        let start = Instant::now();
        for _ in 0..100 {
            assert_eq!(black_box(&mut lot).step(dt, &mut road), 200);
        }
        *a = start.elapsed().as_secs_f64() * 1e6 / 100.;
        let start = Instant::now();
        for _ in 0..100_000 {
            assert_eq!(black_box(&mut asleep).step(dt, &mut road), 0);
        }
        *b = start.elapsed().as_secs_f64() * 1e9 / 100_000.;
    }
    driving.sort_by(f64::total_cmp);
    parked.sort_by(f64::total_cmp);
    let way = norm(sub(lot.get(99).position, before));
    assert!(way > 100.);
    assert!((0..200).all(|i| lot.get(i).detail() == Detail::Far && lot.get(i).speed() > 1.));
    eprintln!(
        "200 moving, {reads} axle reads, {writes} tracks, {way:.1} m displacement, median {:.1} us, p95 {:.1} us. 1000 parked, median {:.1} ns",
        driving[10], driving[19], parked[10]
    );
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
fn completing_in_reverse_still_books_tracks_in_order_and_preserves_handles() {
    use oxel_vehicle::traffic::Lot;
    #[derive(Default)]
    struct Reverse(Vec<usize>, Vec<usize>);
    impl Ground for Reverse {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                material: 1,
                ..Default::default()
            }
        }
    }
    impl Road for Reverse {
        fn support(&mut self, _: &Vehicle) {
            self.1.push(self.0.len());
        }
        fn traffic<T: Send>(&self, entries: &mut [T], run: impl Fn(&Self, &mut T) + Sync) {
            for e in entries.iter_mut().rev() {
                run(self, e);
            }
        }
        fn track(&mut self, c: oxel_systems::ground::Contact) {
            self.0.push(c.wheel.expect("a track has a wheel"));
        }
    }
    let mut lot = Lot::default();
    let mut road = Reverse::default();
    let add = |lot: &mut Lot, id: usize, brake| {
        let v = Vehicle {
            first: id * 4,
            ..Default::default()
        };
        assert_eq!(
            lot.add(
                v,
                Controls {
                    brake,
                    ..Default::default()
                },
                Detail::Far
            ),
            id
        );
    };
    add(&mut lot, 0, true);
    add(&mut lot, 1, false);
    add(&mut lot, 2, true);
    let h = 1. / 60.;
    assert_eq!(lot.step(h, &mut road), 3);
    assert_eq!(road.0, (0..12).collect::<Vec<_>>());
    for _ in 0..120 {
        lot.step(h, &mut road);
    }
    assert_eq!(lot.step(h, &mut road), 1);
    add(&mut lot, 3, false);
    assert_eq!(lot.step(h, &mut road), 2);
    lot.wake(0);
    road.0.clear();
    assert_eq!(lot.step(h, &mut road), 3);
    assert_eq!(road.0, (0..8).chain(12..16).collect::<Vec<_>>());
    // A drop rejects the far request for id 2. Its sequential support
    // pass sees the two lower IDs, before id 3 submits its contacts.
    lot.wake(2).translate([0., 1., 0.]);
    road.0.clear();
    lot.step(h, &mut road);
    assert_eq!(road.1, [8]);
    for id in 0..4 {
        assert_eq!(lot.get(id).first, id * 4);
    }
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
fn prepared_substeps_deliver_the_same_loads_in_order() {
    use oxel_systems::ground::{Contact, Immersion, Reaction};
    #[derive(Default, Debug, PartialEq)]
    struct Log {
        turns: Vec<f64>,
        water: Vec<Immersion>,
        loads: Vec<Contact>,
    }
    impl Ground for Log {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                water_depth: 0.1,
                ..Default::default()
            }
        }
        fn immerse(&mut self, request: Immersion) -> Reaction {
            self.water.push(request);
            Reaction::default()
        }
        fn apply(&mut self, contact: Contact) {
            self.loads.push(contact);
        }
    }
    impl Road for Log {
        fn turns(&mut self, _: &Vehicle, dt: f64) {
            self.turns.push(dt);
        }
    }
    let input = Controls {
        throttle: 0.7,
        steer: 0.2,
        ..Default::default()
    };
    for build in fleet::all() {
        let mut one = Vehicle::new(build);
        let mut two = one.clone();
        let mut serial = Log::default();
        let mut split = Log::default();
        for dt in [1. / 60., 0., 1. / 77., 1. / 15.] {
            one.step(dt, input, &mut serial);
            if let Some(mut step) = two.begin_full(dt, input, &mut split) {
                while let Some(mid) = step.prepare(&mut split) {
                    let before = split.loads.len();
                    let view = &split;
                    let solved = std::thread::scope(|s| {
                        s.spawn(move || mid.solve(view))
                            .join()
                            .expect("wheel solve")
                    });
                    assert_eq!(before, split.loads.len());
                    solved.deliver(&mut split);
                }
            }
            assert_eq!(serial, split);
            assert_eq!(one, two);
        }
        assert!(!split.loads.is_empty() && !split.water.is_empty());
        assert_eq!(split.turns.len(), 4 + 4 + 16);
    }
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
