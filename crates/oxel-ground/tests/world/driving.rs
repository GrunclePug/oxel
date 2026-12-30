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
