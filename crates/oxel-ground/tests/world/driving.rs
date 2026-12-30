//! What a driver notices on deep, soft ground.
use oxel_ground::{Controls, Domain, Location, Material, TestBed, TyreKind};

const DT: f64 = 1. / 60.;

fn bed(material: Material, depth: f64, moisture: f64) -> TestBed {
    TestBed {
        material,
        depth,
        moisture,
        snow_density: 100.,
        step_z: f64::INFINITY,
        ..Default::default()
    }
}
fn settled(bed: TestBed) -> Domain {
    let mut d = Domain::on_test_bed(bed);
    for _ in 0..60 {
        d.step(
            DT,
            Controls {
                brake: true,
                ..Default::default()
            },
        );
    }
    d
}
fn along(d: &Domain) -> f64 {
    d.pose().position.relative_to(Location::ZERO)[2]
}
/// Lowest bed height across the track at z.
fn low(d: &Domain, z: f64) -> f64 {
    let heights = (-60..=60).map(|i| d.sample(Location::new(f64::from(i) * 0.025, 0., z)).height);
    heights.fold(f64::INFINITY, f64::min)
}

#[test]
fn a_foot_of_fresh_snow_gives_way_and_lets_the_truck_through() {
    // Uncompacted snow in front of a sunk tyre stood like a kerb and
    // stopped the truck dead at every throttle.
    let mut d = settled(bed(Material::Snow, 0.3, 0.));
    let start = along(&d);
    for _ in 0..300 {
        d.step(
            DT,
            Controls {
                throttle: 0.5,
                tyre: TyreKind::AllTerrain,
                ..Default::default()
            },
        );
    }
    assert!(along(&d) - start > 8., "moved {} m", along(&d) - start);
    let rut = -low(&d, 0.5 * (along(&d) + start));
    assert!(
        (0.15..0.26).contains(&rut),
        "rut of {rut} m in 0.3 m of snow"
    );
}

#[test]
fn a_truck_pulls_away_up_a_slight_slope_of_fresh_snow() {
    // Lugs cut into the snow that their own tyre had just packed while the wheel already
    // rolled, so it dug itself in at any throttle.
    for throttle in [0.3, 1.] {
        let mut d = settled(TestBed {
            grade: 3_f64.to_radians().tan(),
            ..bed(Material::Snow, 0.3, 0.)
        });
        let start = along(&d);
        for _ in 0..240 {
            d.step(
                DT,
                Controls {
                    throttle,
                    tyre: TyreKind::AllTerrain,
                    ..Default::default()
                },
            );
        }
        assert!(
            along(&d) - start > 6.,
            "moved {} m at a throttle of {throttle}",
            along(&d) - start
        );
    }
}

#[test]
fn a_truck_that_cannot_pull_away_digs_into_fresh_snow() {
    let grade = 7_f64.to_radians().tan();
    let mut d = settled(TestBed {
        grade,
        ..bed(Material::Snow, 0.3, 0.)
    });
    let axle = |d: &Domain| {
        let [_, y, z] = d.pose().wheels[2].position.relative_to(Location::ZERO);
        y - z * grade
    };
    let before = axle(&d);
    for _ in 0..240 {
        d.step(
            DT,
            Controls {
                throttle: 1.,
                four_wheel_drive: false,
                tyre: TyreKind::AllTerrain,
                ..Default::default()
            },
        );
    }
    let sunk = before - axle(&d);
    assert!(
        (0.05..0.15).contains(&sunk),
        "the axle went down by {sunk} m"
    );
}

#[test]
fn deep_mud_takes_the_tyre_in_and_squeezes_out_beside_it() {
    let mut d = settled(bed(Material::Mud, 0.8, 0.9));
    let volume = |d: &Domain| d.inventory().minerals_m3.iter().sum::<f64>();
    let before = volume(&d);
    while along(&d) < 14. && d.diagnostics().time < 30. {
        let pull = 0.2 * (4. - d.pose().velocity[2]);
        d.step(
            DT,
            Controls {
                throttle: pull.clamp(0., 0.6),
                tyre: TyreKind::Mud,
                ..Default::default()
            },
        );
    }
    let across = |x: f64| d.sample(Location::new(x, 0., 7.)).height;
    let berm = (-60..=60)
        .map(|i| across(f64::from(i) * 0.025))
        .fold(0., f64::max);
    assert!(low(&d, 7.) < -0.03, "rut of {} m", -low(&d, 7.));
    assert!(
        berm > 0.01,
        "saturated mud cannot pack down, berm of {berm} m"
    );
    assert!((volume(&d) - before).abs() < 1e-9);
}

#[test]
fn a_floored_truck_works_itself_out_of_deep_mud() {
    // Its wheels spin at first. What they dig out counted neither as rut nor as
    // drag, so each wheel climbed the wall of its own hole for ever.
    let mut d = settled(bed(Material::Mud, 0.8, 0.9));
    let began = d.diagnostics().time;
    while d.pose().velocity[2] < 10. {
        d.step(
            DT,
            Controls {
                throttle: 1.,
                tyre: TyreKind::Mud,
                ..Default::default()
            },
        );
        let took = d.diagnostics().time - began;
        assert!(took < 10.8, "{} m/s after {took} s", d.pose().velocity[2]);
    }
}

#[test]
fn wheelspin_digs_a_hole_and_piles_the_soil_behind_it() {
    let hole = |tyre| {
        let mut d = settled(TestBed {
            grade: 0.3,
            ..bed(Material::Sand, 1., 0.03)
        });
        let before = d.inventory().minerals_m3[1];
        let fresh = Domain::on_test_bed(TestBed {
            grade: 0.3,
            ..bed(Material::Sand, 1., 0.03)
        });
        let start = |z: f64| fresh.sample(Location::new(0., 0., z)).height;
        // Rear wheels only against a braced front axle.
        let c = Controls {
            throttle: 1.,
            four_wheel_drive: false,
            tyre,
            ..Default::default()
        };
        let mut slip: f64 = 0.;
        for _ in 0..90 {
            d.step(DT, c);
            slip = slip.max(d.pose().wheels[2].slip);
        }
        assert!(slip > 0.5, "slips by {slip}");
        assert!((d.inventory().minerals_m3[1] - before).abs() < 1e-9);
        // Against the plane of the slope: a hole below the tyre, a heap behind it.
        let wheel = d.pose().wheels[2].position.relative_to(Location::ZERO);
        let above = |back: f64| {
            let z = wheel[2] - back;
            d.sample(Location::new(wheel[0], 0., z)).height - start(z)
        };
        let under = above(0.);
        let behind = (4..12)
            .map(|i| above(f64::from(i) * 0.14))
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            under < -0.03 && behind > 0.01,
            "{tyre:?}: bed {under} m under the wheel, {behind} m behind it"
        );
        d.diagnostics().dug_m3
    };
    let (road, mud) = (hole(TyreKind::Highway), hole(TyreKind::Mud));
    assert!(road > 0.001, "moved {road} m³");
    assert!(
        mud > 2. * road,
        "open lugs moved {mud} m³ against {road} m³"
    );
}

/// Drop the nose of a pickup on deep beach sand. A 14 m/s impact once
/// punched through metres of dry cover at the body contact points.
#[test]
fn landing_on_dry_sand_does_not_pump_the_aquifer() {
    let beach = |_: [f64; 2]| oxel_ground::Column {
        height: 0.985,
        soil: [0.05, 3.43, 0., 0.],
        compaction: 0.13,
        moisture: 0.105,
        water_level: Some(0.),
        ..Default::default()
    };
    for hz in [30, 60, 144] {
        let mut d = Domain::new_with_pickup(beach);
        d.relocate(Location::ZERO, 0.);
        d.correct_pickup(|_, truck| {
            truck.translate([0., 0.60, 0.]);
            truck.orientation = glam::DQuat::from_rotation_x(0.21).to_array();
            truck.velocity = [0., -14., 5.];
            truck.sync_wheels();
        });
        let mut rut = 0_f64;
        let mut wet = 0_f64;
        let before = d.inventory().water_equivalent_m3();
        for _ in 0..hz / 2 {
            d.step(
                1. / f64::from(hz),
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
            for x in -12..=12 {
                for z in -14..=24 {
                    let c = d.physics_cell([x, z]);
                    rut = rut.max(c.layer.rut);
                    wet = wet.max(c.env.water.depth);
                }
            }
        }
        let balance = d.inventory().water_equivalent_m3() - before;
        assert!(
            rut > 0.02 && rut < 0.9 && wet < 1e-6,
            "{hz} Hz, {rut} m rut and {wet} m of water"
        );
        assert!(balance.abs() < 1e-7, "lost water {balance}");
    }
}

/// Take the sand out down to 2 cm below sea level. Compare the first
/// quarter-second of inflow across four faces with the Darcy discharge
/// for a two-metre aquifer in clean sand (11.78 cm/h).
#[test]
fn a_cut_into_the_water_table_seeps_at_the_rate_of_sand() {
    use oxel_ground::CELL;
    let sand = |[x, z]: [f64; 2]| {
        let cut = (0. ..CELL).contains(&x) && (0. ..CELL).contains(&z);
        let height = if cut { -0.02 } else { 0.02 };
        oxel_ground::Column {
            height,
            soil: [0., 2. + height, 0., 0.],
            moisture: 0.1,
            water_level: Some(height.min(0.)),
            ..Default::default()
        }
    };
    let rise = 4. * (11.78 / 360_000.) * 2. * 0.02 * 0.25 / CELL.powi(2);
    for hz in [30, 60, 144] {
        let mut basin = Domain::new_box(sand, [[-2. * CELL; 2], [3. * CELL; 2]]);
        let before = basin.inventory().water_equivalent_m3();
        let first = basin.physics_cell([0, 0]).env;
        for _ in 0..hz / 3 {
            basin.step_empty(1. / f64::from(hz), Location::ZERO);
        }
        let next = basin.physics_cell([0, 0]).env;
        let gained = next.pore_water - first.pore_water + next.water.depth;
        assert!(
            (gained - rise).abs() < 0.01 * rise,
            "{hz} Hz, {gained} m instead of {rise} m"
        );
        assert!((basin.inventory().water_equivalent_m3() - before).abs() < 1e-9);
    }
}

/// A rider's boot gives its load without measuring its own penetration.
/// The sand must still yield under that pressure.
#[test]
fn a_boot_with_no_measured_sinkage_still_presses_sand() {
    let mut world = Domain::new_empty(|_: [f64; 2]| oxel_ground::Column {
        soil: [0., 0.8, 0., 0.],
        moisture: 0.1,
        ..Default::default()
    });
    let at = Location::ZERO;
    let load = 750.;
    world.step_with(DT, at, |ground, origin, dt| {
        ground.apply(oxel_ground::Contact {
            point: at.relative_to(origin),
            normal: [0., 1., 0.],
            forward: [0., 0., 1.],
            impulse: [0., -load * dt, 0.],
            normal_load: load,
            pressure: load / (0.25 * 0.1),
            length: 0.25,
            width: 0.1,
            dt,
            ..Default::default()
        });
    });
    let rut = world.physics_cell([0, 0]).layer.rut;
    assert!(rut > 0., "no footprint under {load} N");
}

mod mud_trucks {
    use super::*;
    use oxel_ground::{Guest, VehicleControls};
    use oxel_systems::ground::{Ground, Surface};
    use oxel_vehicle::{Build, DrivingHelp, Road, TyreKind as RigTyre, Vehicle, fleet};
    use std::sync::Arc;

    fn aired_down() -> Arc<Build> {
        use oxel_systems::params::{Order, Tuned, Value};
        use oxel_vehicle::tuning::Tuning;

        let mut tuned = Tuned::new(Tuning::of(&fleet::sixwheeler()));
        let order = Order::Set("air down for mud".into(), Value::Switch(true));
        assert!(order.obey(&mut tuned).is_empty());
        tuned.build()
    }

    struct SampleRoad<'a>(&'a Domain);
    impl Ground for SampleRoad<'_> {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let s = self.0.sample(Location::new(x, 0., z));
            Surface {
                height: s.height,
                normal: s.normal,
                ..Default::default()
            }
        }
    }
    impl Road for SampleRoad<'_> {}

    struct Rig {
        origin: Location,
        vehicle: Vehicle,
        controls: VehicleControls,
    }
    impl Guest for Rig {
        fn at(&self) -> Location {
            self.origin.translated(self.vehicle.position)
        }
        fn first_wheel(&self) -> Option<usize> {
            Some(self.vehicle.first)
        }
        fn supports(&self, hold: &mut dyn FnMut(Location)) {
            for w in &self.vehicle.wheels {
                hold(self.origin.translated(w.position));
            }
        }
        fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
            unreachable!()
        }
        fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, VehicleControls)> {
            self.vehicle.translate(self.origin.relative_to(origin));
            self.origin = origin;
            Some((&mut self.vehicle, self.controls))
        }
    }

    fn drive(
        build: Arc<Build>,
        tyre: RigTyre,
        grade: f64,
        water: f64,
        hz: u32,
        z: f64,
    ) -> (f64, f64) {
        let dt = 1. / f64::from(hz);
        let name = build.name;
        let mut d = Domain::new_empty(TestBed {
            grade,
            water,
            ..bed(Material::Mud, 0.8, 1.0)
        });
        let mut v = Vehicle {
            first: 4,
            ..Vehicle::new(build)
        };
        v = v.put(0., z, 0., &SampleRoad(&d));
        let mut rig = Rig {
            origin: Location::ZERO,
            vehicle: v,
            controls: VehicleControls {
                brake: true,
                four_wheel_drive: true,
                low_gear: true,
                diff_lock: true,
                tyre,
                help: DrivingHelp::Full,
                ..Default::default()
            },
        };
        for _ in 0..hz {
            d.step_among(dt, Controls::default(), Some(rig.at()), &mut [&mut rig]);
        }
        let start = rig.at().relative_to(Location::ZERO)[2];
        rig.controls.brake = false;
        rig.controls.throttle = if water > 0. { 0.35 } else { 1. };
        let seconds = if water > 0. { 3 } else { 8 };
        let mut last = start;
        for second in 0..seconds {
            if second == seconds - 2 {
                last = rig.at().relative_to(Location::ZERO)[2];
            }
            for _ in 0..hz {
                d.step_among(dt, Controls::default(), Some(rig.at()), &mut [&mut rig]);
            }
        }
        let end = rig.at().relative_to(Location::ZERO)[2];
        let (distance, progress) = (end - start, end - last);
        println!(
            "{name} {tyre:?} z={z:.4} grade={grade} water={water} {hz} Hz: {distance:.3} m, last two seconds {progress:.3} m"
        );
        assert!(rig.vehicle.power.is_low());
        assert!(!rig.vehicle.power.drowned());
        (distance, progress)
    }

    // Judge bogging by progress over two seconds. A single sample of
    // velocity catches the truck rocking against the lip of the rut.
    fn check(
        build: Arc<Build>,
        tyre: RigTyre,
        grade: f64,
        water: f64,
        distance: std::ops::Range<f64>,
        progress: std::ops::Range<f64>,
    ) {
        let runs = [30, 60, 144].map(|hz| drive(build.clone(), tyre, grade, water, hz, 0.));
        for (way, last) in runs {
            assert!(
                distance.contains(&way) && progress.contains(&last),
                "{}: {runs:?}",
                build.name
            );
            // When bogged, compare within one footprint. In motion,
            // compare with the 60 Hz drive to five percent.
            let tolerance = if last.abs() < 1. {
                0.4
            } else {
                0.05 * runs[1].0
            };
            assert!(
                (way - runs[1].0).abs() < tolerance,
                "{}: {runs:?}",
                build.name
            );
        }
    }

    /// Climbs that spend time breaking out of their starting rut depend on where
    /// the tyres sit within one cell. The six-wheeler scatters by 0.4 to 0.7 m of
    /// 10 m over the starts at any rate, too much for a few of them to tell the
    /// rates apart. A pickup that breaks out late gets half as far as from the next
    /// start, and which start that is depends on the last digit of the processor's
    /// mathematics. So the ranges hold for the means over nine starts, and no start
    /// may bog or stay under a third of the way. At most one start may differ by a
    /// quarter of the way between two rates. The means of the others agree to five
    /// percent, or to three times the error that their scatter leaves if that is more,
    /// up to eight percent.
    fn check_mean(
        build: Arc<Build>,
        tyre: RigTyre,
        grade: f64,
        water: f64,
        distance: std::ops::Range<f64>,
        progress: std::ops::Range<f64>,
    ) {
        const STARTS: u32 = 9;
        let n = f64::from(STARTS);
        let climb = &|hz| {
            let climbs: Vec<(f64, f64)> = (0..STARTS)
                .map(|k| {
                    let z = ((f64::from(k) + 0.5) / n - 0.5) * oxel_ground::CELL;
                    drive(build.clone(), tyre, grade, water, hz, z)
                })
                .collect();
            let mean = climbs.iter().map(|c| c.0).sum::<f64>() / n;
            let last = climbs.iter().map(|c| c.1).sum::<f64>() / n;
            assert!(
                distance.contains(&mean)
                    && progress.contains(&last)
                    && climbs.iter().all(|c| c.1 > 1. && c.0 > distance.start / 3.),
                "{} {hz} Hz: {mean}, {last} of {climbs:?}",
                build.name
            );
            climbs.iter().map(|c| c.0).collect::<Vec<f64>>()
        };
        let runs = std::thread::scope(|scope| {
            [30, 60, 144]
                .map(|hz| scope.spawn(move || climb(hz)))
                .map(|run| run.join().expect("every start climbs"))
        });
        // The same start at two rates, so what a start does at both cancels out.
        // One start of the nine may break out late at one of them. The others have
        // to agree without it, or a late start would hide a fault of all of them.
        let middle = runs[1].iter().sum::<f64>() / n;
        for run in &runs {
            let mut apart: Vec<f64> = run.iter().zip(&runs[1]).map(|(a, b)| a - b).collect();
            apart.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
            let late = apart.iter().filter(|d| d.abs() > 0.25 * middle).count();
            apart.pop();
            let rest = n - 1.;
            let mean = apart.iter().sum::<f64>() / rest;
            let spread = apart.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / (rest - 1.);
            let limit = (3. * (spread / rest).sqrt()).clamp(0.05 * middle, 0.08 * middle);
            println!("{}: {late} late, {mean:.3} of {limit:.3} m", build.name);
            assert!(
                late <= 1 && mean.abs() < limit,
                "{}: {late} late, {mean} of {limit}: {runs:?}",
                build.name
            );
        }
    }

    #[test]
    fn pickup_bogs_on_all_terrain_tyres() {
        check(
            fleet::pickup(),
            RigTyre::AllTerrain,
            0.14,
            0.,
            1.2..2.5,
            -0.5..1.,
        );
    }
    #[test]
    fn a_bogged_pickup_agrees_across_rates() {
        // Check sensitivity to 1e-12 m perturbations and cell phase across rates
        // (GrunclePug/oxel#128): every start stays bogged and agrees within 0.4 m.
        for z0 in [0., 1e-12, -oxel_ground::CELL / 3., oxel_ground::CELL / 3.] {
            let runs = [30, 60, 144]
                .map(|hz| drive(fleet::pickup(), RigTyre::AllTerrain, 0.14, 0., hz, z0));
            for (way, last) in runs {
                assert!(
                    (0.8..3.).contains(&way) && (-0.5..1.).contains(&last),
                    "z0={z0}: {runs:?}"
                );
                assert!((way - runs[1].0).abs() < 0.4, "z0={z0}: {runs:?}");
            }
        }
    }
    #[test]
    fn six_driven_wheels_pull_through_on_all_terrain_tyres() {
        check_mean(
            aired_down(),
            RigTyre::AllTerrain,
            0.14,
            0.,
            7.5..12.,
            3.0..5.5,
        );
    }
    #[test]
    fn pickup_climbs_on_open_lugs() {
        for hz in [30, 60, 144] {
            let (way, last) = drive(fleet::pickup(), RigTyre::Mud, 0.14, 0., hz, 0.);
            assert!(
                (12.0..19.).contains(&way) && (4.5..10.).contains(&last),
                "{hz} Hz: {way}, {last}"
            );
        }
    }

    #[test]
    fn pickup_lug_climb_agrees_across_rates() {
        // GrunclePug/oxel#120.
        // One start of nine breaks out late and gets 6 to 11 m, the others 12 to 18 m.
        check_mean(fleet::pickup(), RigTyre::Mud, 0.14, 0., 12.0..18., 4.5..10.);
    }
    #[test]
    fn six_wheeler_climbs_on_open_lugs() {
        check(aired_down(), RigTyre::Mud, 0.14, 0., 27.0..35., 10.0..16.);
    }
    #[test]
    fn pickup_fords_flooded_mud() {
        check(fleet::pickup(), RigTyre::Mud, 0., 0.55, 2.0..2.6, 1.5..2.5);
    }
    #[test]
    fn six_wheeler_fords_flooded_mud() {
        check(aired_down(), RigTyre::Mud, 0., 0.55, 4.1..5.1, 3.5..5.);
    }
}

/// A sliding contact has a leading edge and no spinning axle. On loose
/// ground it pushes a bank that way. Only a fast skid lifts grains clear.
#[test]
fn a_sliding_sole_pushes_sand_out_in_front_and_can_throw_it() {
    use oxel_ground::systems::math::{Y, Z, scale};
    use oxel_ground::{Column, Contact, Domain, Location, Medium, Underside};

    for hz in [30, 60, 144] {
        for speed in [-5_f64, -1., 1., 5.] {
            let mut world = Domain::new_box(
                |_: [f64; 2]| Column {
                    soil: [0., 0.5, 0., 0.],
                    moisture: 0.2,
                    compaction: 0.2,
                    ..Default::default()
                },
                [[-2., -3.], [2., 3.]],
            );
            let inventory = world.inventory();
            let dt = 1. / f64::from(hz);
            let raised = |z: f64| world.sample(Location::new(0., 0., z)).height;
            let start = raised(0.);
            let (length, width) = (0.15, 0.11);
            let boot = Underside::block(length, width);
            let mut air = 0;
            let mut forward = 0.;
            let count = (1. / (speed.abs() * dt)).round() as usize;
            let mut z = 0.;
            for k in 0..count {
                z = speed * dt * k as f64;
                let at = Location::new(0., start - 0.04, z);
                world.step_with(dt, at, |ground, origin, dt| {
                    let load = 500.;
                    let friction = 0.5 * load * speed.signum();
                    ground.apply_shape(
                        Contact {
                            wheel: Some(8),
                            point: at.relative_to(origin),
                            normal: Y,
                            forward: Z,
                            impulse: scale([0., -load, friction], dt),
                            normal_load: load,
                            pressure: load / (length * width),
                            length,
                            width,
                            dt,
                            slip_speed: speed,
                            hub_speed: speed.abs(),
                            sinkage: 0.04,
                            work: friction * speed * dt,
                            ..Contact::default()
                        },
                        &boot,
                    );
                });
                for dust in world
                    .particles()
                    .iter()
                    .filter(|p| p.within == Medium::Air && p.solid_radius > 0.)
                {
                    air += 1;
                    forward += f64::from(dust.pace[2]) * speed.signum();
                }
            }
            let after = world.inventory();
            assert!((inventory.minerals_m3[1] - after.minerals_m3[1]).abs() < 1e-9);
            assert!((inventory.water_equivalent_m3() - after.water_equivalent_m3()).abs() < 1e-9);
            if speed.abs() > 2. {
                assert!(
                    air > 0 && forward > 0.,
                    "{speed} m/s at {hz} Hz: {air} airborne grains, forward {forward}"
                );
            } else {
                assert_eq!(air, 0, "a slow skid threw sand");
                let bank = (1..5)
                    .map(|i| {
                        let x = z + speed.signum() * f64::from(i) * 0.1;
                        world.sample(Location::new(0., 0., x)).height - start
                    })
                    .fold(0_f64, f64::max);
                assert!(bank > 0.001, "no bank ahead at {speed} m/s, {hz} Hz");
            }
        }
    }
}

/// The ball can have a history before the heel lands within the same
/// few cells. Use the rider's actual contact halves on a uniform strip
/// and lower the heel into a print already held by the ball.
#[test]
fn the_heel_can_join_the_ball_of_a_supporting_boot() {
    use oxel_ground::systems::math::{Y, Z, scale};
    use oxel_ground::{Column, Contact, Ground, Road, Underside, systems::ground::Surface};
    use oxel_vehicle::{Vehicle, fleet};

    #[derive(Default)]
    struct Soles(Vec<(Contact, Underside)>);
    impl Ground for Soles {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface::default()
        }
        fn apply_shape(&mut self, c: Contact, s: &Underside) {
            self.0.push((c, s.clone()));
        }
    }
    impl Road for Soles {}
    let mut soles = Soles::default();
    let mut rider = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &soles);
    rider.first = 8;
    rider.stance.as_mut().unwrap().person.height = 1.92;
    for _ in 0..180 {
        soles.0.clear();
        rider.step(
            DT,
            oxel_vehicle::Controls {
                brake: true,
                ..Default::default()
            },
            &mut soles,
        );
    }
    let front = soles
        .0
        .iter()
        .max_by(|a, b| a.0.point[2].total_cmp(&b.0.point[2]))
        .unwrap();
    let back = soles
        .0
        .iter()
        .min_by(|a, b| a.0.point[2].total_cmp(&b.0.point[2]))
        .unwrap();
    assert!(
        front.0.point[2] - back.0.point[2] > 0.12,
        "only one boot patch"
    );

    let mut world = Domain::new_empty(|_: [f64; 2]| Column {
        soil: [0., 0., 0.35, 0.],
        ..Default::default()
    });
    let mut heel = [0.; 2];
    for (stage, low) in heel.iter_mut().enumerate() {
        for _ in 0..3 {
            world.step_with(DT, Location::ZERO, |ground, origin, dt| {
                for (side, (c, shape)) in [front, back].into_iter().take(stage + 1).enumerate() {
                    let z = if side == 0 {
                        0.5 * c.length
                    } else {
                        -0.5 * c.length
                    };
                    let load = 200.;
                    ground.apply_shape(
                        Contact {
                            wheel: c.wheel,
                            length: c.length,
                            width: c.width,
                            point: Location::new(0., -0.02, z).relative_to(origin),
                            impulse: scale(Y, -load * dt),
                            normal: Y,
                            forward: Z,
                            pressure: load / (c.width * c.length),
                            normal_load: load,
                            dt,
                            ..Default::default()
                        },
                        shape,
                    );
                }
            });
        }
        let under = |z| world.imprints().relief(Location::new(0.017, 0., z));
        assert!(under(0.04) < -0.003, "no ball at stage {stage}");
        *low = under(-0.11);
    }
    assert!(
        heel[0] > -0.001 && heel[1] < -0.003,
        "heel before and after landing {heel:?}"
    );
}
