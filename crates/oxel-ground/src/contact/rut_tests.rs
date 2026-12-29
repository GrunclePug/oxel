//! What one wheel or one boot leaves behind on each kind of ground.
use crate::{CELL, Column, Contact, Controls, Domain, Location, Marks};
use oxel_systems::ground::Ground;
use oxel_systems::params::{Board, Order, Tuned, Value};
use oxel_vehicle::rigid::{CORNER_WEIGHT, Carriage, Drive, GRAVITY, RADIUS};

/// Width in m of the finer cells under a load.
const FINE: f64 = CELL / 2.;

fn trough(soil: [f64; 4], moisture: f64, compaction: f64) -> Column {
    Column {
        soil: soil.map(|v| 0.8 * v),
        moisture,
        compaction,
        hardness: 0.95,
        ..Column::default()
    }
}
fn gravel() -> Column {
    trough([0.88, 0.1, 0.02, 0.], 0.05, 0.4)
}
fn sand() -> Column {
    trough([0.016, 0.956, 0.028, 0.], 0.02, 0.18)
}
fn wet_sand() -> Column {
    Column {
        water_level: Some(-0.25),
        ..trough([0.016, 0.956, 0.028, 0.], 0.7, 0.18)
    }
}
fn dirt() -> Column {
    trough([0.06, 0.1, 0.84, 0.], 0.12, 0.4)
}
fn mud() -> Column {
    Column {
        water_level: Some(-0.1),
        ..trough([0.04, 0.06, 0.25, 0.65], 0.85, 0.)
    }
}
/// Two centimetres of packed gravel on rock.
fn rolled() -> Column {
    trough([0.025, 0., 0., 0.], 0.1, 0.6)
}

/// The mean surface across a track against the ground before, m.
#[derive(Debug)]
struct Track {
    across: Vec<[f64; 2]>,
    /// How much more loose soil there is than before, m³.
    gained: f64,
}
impl Track {
    fn depth(&self) -> f64 {
        -self.across.iter().map(|v| v[1]).fold(0., f64::min)
    }
    fn shoulder(&self) -> f64 {
        self.across.iter().map(|v| v[1]).fold(0., f64::max)
    }
    /// Width in m of what rises to half of the shoulder and more, on one side.
    fn wide(&self) -> f64 {
        let half = 0.5 * self.shoulder();
        0.5 * FINE * self.across.iter().filter(|v| v[1] > half).count() as f64
    }
}

const HALF: f64 = 1.4;
fn heights(w: &Domain, along: [f64; 2]) -> Vec<[f64; 2]> {
    let n = (HALF / FINE) as i32 - 1;
    let rows = ((along[1] - along[0]) / FINE) as i32;
    (-n..n)
        .map(|i| (f64::from(i) + 0.5) * FINE)
        .map(|x| {
            let at = |k: i32| Location::new(x, 0., along[0] + (f64::from(k) + 0.5) * FINE);
            let sum: f64 = (0..rows).map(|k| w.sample(at(k)).height).sum();
            [x, sum / f64::from(rows)]
        })
        .collect()
}

/// One wheel of the pickup rolls over a bed at this speed and slip, there and back as
/// often as it passes.
fn drive(bed: Column, dt: f64, how: [f64; 2], passes: usize) -> Track {
    drive_with(Marks::default(), bed, dt, how, passes)
}
fn drive_with(marks: Marks, bed: Column, dt: f64, [speed, slip]: [f64; 2], passes: usize) -> Track {
    // It starts at zero and goes the other way at a speed below that.
    let ahead = speed.signum();
    let ends = [-1.1 * ahead, 5. * ahead];
    let corners = [[-HALF, ends[0].min(ends[1])], [HALF, ends[0].max(ends[1])]];
    let mut w = Domain::new_box_with_wheel(
        move |_: [f64; 2]| bed,
        corners,
        Carriage::held(CORNER_WEIGHT, 0., 0.),
    );
    w.set_imprints_enabled(false);
    w.set_marks(marks);
    let run = |w: &mut Domain, carriage: Carriage, seconds: f64| {
        *w.carriage_mut().unwrap() = carriage;
        for _ in 0..(seconds / dt).round() as usize {
            w.step(dt, Controls::default());
        }
    };
    run(&mut w, Carriage::held(CORNER_WEIGHT, 0., 0.), 0.4);
    let along = if ahead > 0. { [0.7, 2.8] } else { [-2.8, -0.7] };
    let volume = |w: &Domain| w.inventory().minerals_m3.iter().sum::<f64>();
    let (before, soil) = (heights(&w, along), volume(&w));
    let axle = speed.abs() * (1. - slip.max(0.));
    for k in 0..passes {
        let way = if k % 2 == 0 { ahead } else { -ahead };
        let mut c = Carriage::slipping(CORNER_WEIGHT, speed.abs(), slip);
        if let Drive::Held(v) = &mut c.travel {
            *v *= way;
        }
        if let Drive::Held(v) = &mut c.spin {
            *v *= way;
        }
        run(&mut w, c, 3.8 / axle);
    }
    run(&mut w, Carriage::held(CORNER_WEIGHT, 0., 0.), 1.);
    let across: Vec<_> = heights(&w, along)
        .into_iter()
        .zip(before)
        .map(|(a, b)| [a[0], a[1] - b[1]])
        .collect();
    Track {
        across,
        gained: volume(&w) - soil,
    }
}

/// One step of somebody of 80 kg.
fn step(bed: Column, dt: f64) -> Track {
    let mut w = Domain::new_box(move |_: [f64; 2]| bed, [[-HALF, -1.4], [HALF, 1.4]]);
    let along = [-FINE, FINE];
    let volume = |w: &Domain| w.inventory().minerals_m3.iter().sum::<f64>();
    let (before, soil) = (heights(&w, along), volume(&w));
    let load = 80. * GRAVITY;
    for tick in 0..(1.6 / dt).round() as usize {
        let stands = (tick as f64) * dt < 0.6;
        w.step_with(dt, Location::ZERO, |ground, origin, dt| {
            if !stands {
                return;
            }
            let [x, _, z] = Location::ZERO.relative_to(origin);
            let bed = ground.sample(x, z);
            ground.apply(Contact {
                wheel: Some(20),
                point: [x, bed.height, z],
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                impulse: [0., -load * dt, 0.],
                normal_load: load,
                pressure: load / (0.3 * 0.1),
                length: 0.3,
                width: 0.1,
                dt,
                ..Contact::default()
            });
        });
    }
    let across: Vec<_> = heights(&w, along)
        .into_iter()
        .zip(before)
        .map(|(a, b)| [a[0], a[1] - b[1]])
        .collect();
    Track {
        across,
        gained: volume(&w) - soil,
    }
}

/// How deep a road tyre sits at last that rolls with this slip under a load in N, m.
fn sits(bed: Column, dt: f64, [speed, slip]: [f64; 2], load: f64) -> f64 {
    let still = Carriage::held(load, 0., 0.);
    let mut w = Domain::new_box_with_wheel(move |_: [f64; 2]| bed, [[-1., -1.], [1., 3.]], still);
    w.set_imprints_enabled(false);
    let hub = w.pose().wheels[0].position.local[1];
    let controls = Controls {
        tyre: crate::TyreKind::Highway,
        ..Controls::default()
    };
    (0..(0.5 / dt).round() as usize).for_each(|_| w.step(dt, controls));
    *w.carriage_mut().unwrap() = Carriage::slipping(load, speed, slip);
    let (mut sum, mut actual, mut count) = (0., 0., 0.);
    for tick in 0..(1.2 / dt).round() as usize {
        w.step(dt, controls);
        if tick as f64 * dt > 0.8 {
            let wheel = &w.pose().wheels[0];
            sum += hub - wheel.position.local[1] - wheel.compression;
            actual += wheel.slip;
            count += 1.;
        }
    }
    // Until the wheel ploughs a wedge and its load fluctuates, the
    // prescribed travel and spin should give the skid we asked for.
    if slip.abs() <= 0.2 {
        let measured = actual / count;
        assert!((measured - slip).abs() < 0.01, "{measured} at slip {slip}");
    }
    sum / count
}

/// All of it in one table, for a change of the laws: `RUTS_HZ` ticks a second.
#[test]
#[ignore = "prints what a wheel and a boot leave on each ground"]
fn table() {
    let hz = std::env::var("RUTS_HZ").map_or(60., |v| v.parse().unwrap());
    let beds = [
        ("rolled", rolled()),
        ("gravel", gravel()),
        ("dirt", dirt()),
        ("sand", sand()),
        ("wet sand", wet_sand()),
        ("mud", mud()),
    ];
    for (name, bed) in beds {
        for (what, t) in [
            ("rolling", drive(bed, 1. / hz, [3.5, 0.02], 2)),
            ("slipping", drive(bed, 1. / hz, [8., 0.6], 1)),
            ("boot", step(bed, 1. / hz)),
        ] {
            println!(
                "{hz} Hz, {name}, {what}: rut {:.2} cm, shoulder {:.2} cm, {:.2} m wide",
                100. * t.depth(),
                100. * t.shoulder(),
                t.wide()
            );
        }
    }
}

#[test]
fn soil_pressed_aside_lies_beside_a_track_as_a_low_broad_swell() {
    for (name, bed) in [
        ("sand", sand()),
        ("gravel", gravel()),
        ("wet sand", wet_sand()),
        ("mud", mud()),
    ] {
        let t = drive(bed, 1. / 60., [3.5, 0.02], 2);
        let ratio = t.shoulder() / t.depth();
        assert!((0.1..0.4).contains(&ratio), "{name}: {ratio} of the rut");
        assert!(t.wide() > 2. * CELL, "{name}: {} m wide", t.wide());
        assert!(t.gained.abs() < 1e-9, "{name}: {} m³ of soil", t.gained);
        let braked = drive(bed, 1. / 60., [1.5, -0.94], 1).gained;
        assert!(braked.abs() < 1e-9, "{name}, braked: {braked} m³ of soil");
    }
}
#[test]
fn what_a_boot_presses_out_lies_beside_the_boot() {
    let t = step(sand(), 1. / 60.);
    let [at, _] = *t
        .across
        .iter()
        .max_by(|a, b| a[1].total_cmp(&b[1]))
        .unwrap();
    assert!(at.abs() < 0.15, "a ridge {at} m from the middle of a boot");
    assert!(t.shoulder() < 0.5 * t.depth(), "{t:?}");
}
#[test]
fn a_thin_cover_of_gravel_on_rock_stays_level() {
    // At a steady pace, when the wheels spin and when they are locked.
    for motion in [[3.5, 0.02], [8., 0.6], [3.5, -0.94]] {
        let wheel = drive(rolled(), 1. / 60., motion, 2);
        let most = wheel.depth().max(wheel.shoulder());
        assert!(most < 0.005, "{motion:?}: {most} m");
    }
    let boot = step(rolled(), 1. / 60.);
    let most = boot.depth().max(boot.shoulder());
    assert!(most < 0.002, "a boot: {most} m");
    // Where the same gravel is deep, both leave a mark.
    let deep = [
        drive(gravel(), 1. / 60., [3.5, 0.02], 2).depth(),
        step(gravel(), 1. / 60.).depth(),
    ];
    assert!(deep[0] > 0.005 && deep[1] > 0.002, "{deep:?}");
}
/// The bed of the rig `tyre/braked-to-a-stop-on-dry-sand`.
fn dry_sand() -> Column {
    Column {
        soil: [0., 0.6, 0., 0.],
        compaction: 0.2,
        moisture: 0.01,
        ..Column::default()
    }
}
#[test]
fn a_nearly_locked_wheel_digs_itself_into_sand() {
    // Smith and Turnage 1975, table II, test 7. Use the same allowance
    // as the instrumented soil bin around 0.1173 of the diameter.
    for hz in [30., 60., 144.] {
        let depth = sits(dry_sand(), 1. / hz, [1.5, -0.94], 9205.) / (2. * RADIUS);
        assert!(
            (0.1006..0.134).contains(&depth),
            "{hz} Hz, {depth} of the diameter"
        );
    }
}
#[test]
fn a_brake_digs_little_until_the_wheel_nearly_locks() {
    // What skid adds to the depth of a rolling wheel, over what it adds at 94 %. The least and
    // the most in the eight runs on dry sand that went so far (Smith and Turnage 1975, table II).
    for hz in [30., 60., 144.] {
        let depth = |skid: f64| sits(dry_sand(), 1. / hz, [1.5, -skid], 9205.);
        let rolling = depth(0.);
        let whole = depth(0.94) - rolling;
        for (skid, least, most, sinkage) in [
            (0.2, 0., 0.043, 0.0064),
            (0.45, 0.103, 0.28, 0.029),
            (0.71, 0.601, 0.744, 0.0763),
        ] {
            let share = (depth(skid) - rolling) / whole;
            // The rig leaves 0.005 of the diameter and a tenth of the depth as room. Here two
            // depths are compared, and at 94 % skid had added 0.114 of the diameter.
            let room = 0.005_f64.hypot(0.005 + 0.1 * sinkage) / 0.114;
            assert!(
                (least - room..most + room).contains(&share),
                "{hz} Hz, {share} at skid {skid}, measured {least} to {most}"
            );
        }
    }
}
#[test]
fn a_rut_is_as_deep_at_any_tick() {
    for (name, bed, motion) in [
        ("mud", mud(), [3.5, 0.02]),
        ("slip in mud", mud(), [8., 0.6]),
        ("slip in sand", sand(), [8., 0.6]),
        ("skid in sand", sand(), [1.5, -0.94]),
    ] {
        let ruts = [15., 60., 240.].map(|hz| drive(bed, 1. / hz, motion, 1).depth());
        let [low, high] = [f64::min, f64::max].map(|f| ruts.into_iter().reduce(f).unwrap());
        assert!(high < 1.1 * low, "{name}: {ruts:?}");
    }
    // A thin layer of soil on rock is held between the two while it gives way.
    for (name, soil) in [
        ("gravel", [0.88, 0.1, 0.02, 0.]),
        ("dirt", [0.06, 0.1, 0.84, 0.]),
    ] {
        let bed = trough(soil.map(|v| 0.05 * v), 0.12, 0.4);
        let prints = [15., 60., 240.].map(|hz| step(bed, 1. / hz).depth());
        let [low, high] = [f64::min, f64::max].map(|f| prints.into_iter().reduce(f).unwrap());
        assert!(
            low > 5e-4 && high < 1.1 * low,
            "a boot on thin {name}: {prints:?}"
        );
    }
}
#[test]
fn a_wheel_leaves_the_same_backwards_as_forwards() {
    // Spinning, and nearly locked. The cells lie the same way in both, so little differs.
    for [speed, slip] in [[8., 0.6], [1.5, -0.94]] {
        let [ahead, back] = [speed, -speed].map(|v| drive(sand(), 1. / 60., [v, slip], 1));
        for [a, b] in [
            [ahead.depth(), back.depth()],
            [ahead.shoulder(), back.shoulder()],
        ] {
            assert!(
                (a / b - 1.).abs() < 0.1,
                "slip {slip}: {a} m ahead and {b} m back"
            );
        }
    }
}
#[test]
fn a_locked_wheel_at_rest_does_not_dig() {
    // A parked pickup creeps by hairs. It would sink for ever if each of them dug.
    let mut w = Domain::new_box_with_wheel(
        |_: [f64; 2]| sand(),
        [[-HALF, -1.1], [HALF, 1.1]],
        Carriage::held(CORNER_WEIGHT, 0., 0.),
    );
    w.set_imprints_enabled(false);
    (0..60).for_each(|_| w.step(1. / 60., Controls::default()));
    let dug = w.diagnostics().dug_m3;
    *w.carriage_mut().unwrap() = Carriage::held(CORNER_WEIGHT, 1e-3, 0.);
    (0..300).for_each(|_| w.step(1. / 60., Controls::default()));
    assert_eq!(w.diagnostics().dug_m3, dug);
}

#[test]
fn standing_wheel_on_saturated_mud_liquefies_nothing_while_shearing_remoulds() {
    let soaked = trough([0., 0., 0., 1.], 1., 0.);
    let volume = |w: &Domain| w.inventory().minerals_m3.iter().sum::<f64>();
    let broken_sum = |w: &Domain| -> f64 {
        w.bed
            .map
            .patches
            .iter()
            .chain(&w.bed.map.leaves)
            .map(|p| {
                p.data
                    .iter()
                    .enumerate()
                    .map(|(i, c)| p.rubble.broken(i, c.layer.height()))
                    .sum::<f64>()
            })
            .sum()
    };
    let max_runs = |w: &Domain| -> f64 {
        w.bed
            .map
            .patches
            .iter()
            .chain(&w.bed.map.leaves)
            .flat_map(|p| (0..p.data.len()).map(|i| p.rubble.runs(i)))
            .fold(0_f64, f64::max)
    };
    let mut w = Domain::new_box_with_wheel(
        move |_: [f64; 2]| soaked,
        [[-HALF, -1.1], [HALF, 1.1]],
        Carriage::held(CORNER_WEIGHT, 0., 0.),
    );
    w.set_imprints_enabled(false);
    let initial = volume(&w);
    // Settle under vertical load, then clear any settling rubble and verify that
    // holding the wheel stationary with zero slip liquefies nothing.
    (0..120).for_each(|_| w.step(1. / 60., Controls::default()));
    for p in w.bed.map.patches.iter_mut().chain(&mut w.bed.map.leaves) {
        p.rubble.stop_all();
    }
    let broken_before = broken_sum(&w);
    (0..60).for_each(|_| w.step(1. / 60., Controls::default()));
    let runs = max_runs(&w);
    let broken_after = broken_sum(&w);
    assert_eq!(runs, 0., "standing wheel liquefied mud: {runs} m");
    assert!(
        (broken_after - broken_before).abs() < 1e-3,
        "standing wheel broke intact mud: {broken_before} -> {broken_after}"
    );
    // Active shearing remoulds saturated mud while conserving mineral volume.
    *w.carriage_mut().unwrap() = Carriage::slipping(CORNER_WEIGHT, 1., 0.6);
    (0..30).for_each(|_| w.step(1. / 60., Controls::default()));
    let max_broken = w
        .bed
        .map
        .patches
        .iter()
        .chain(&w.bed.map.leaves)
        .flat_map(|p| {
            p.data
                .iter()
                .enumerate()
                .map(|(i, c)| p.rubble.broken(i, c.layer.height()))
        })
        .fold(0_f64, f64::max);
    assert!(
        max_broken > 0.05,
        "shearing wheel did not remould mud: {max_broken} m"
    );
    assert!(
        (volume(&w) - initial).abs() < 1e-9,
        "mineral volume drifted: {initial} -> {}",
        volume(&w)
    );
}

#[test]
fn thin_saturated_mud_keeps_whole_column_momentum_across_rates() {
    let thin_mud = Column {
        soil: [0., 0., 0., 0.025],
        moisture: 1.,
        compaction: 0.,
        hardness: 0.95,
        ..Column::default()
    };
    for hz in [30_u32, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut w = Domain::new_box_with_wheel(
            move |_: [f64; 2]| thin_mud,
            [[-HALF, -1.1], [HALF, 1.1]],
            Carriage::slipping(CORNER_WEIGHT, 0.2, 0.25),
        );
        w.set_imprints_enabled(false);
        let initial: f64 = w.inventory().minerals_m3.iter().sum();
        let mut peak = 0_f64;
        let mut mobilised = 0_usize;
        for _ in 0..(hz / 2) {
            w.step(dt, Controls::default());
            for p in w.bed.map.patches.iter().chain(&w.bed.map.leaves) {
                for (i, c) in p.data.iter().enumerate() {
                    let runs = p.rubble.runs(i);
                    let depth = c.layer.depth();
                    if runs > 0. && depth > 0. {
                        mobilised += 1;
                        let v = c.layer.top(runs).velocity;
                        peak = peak.max(v[0].hypot(v[1]));
                    }
                }
            }
        }
        assert!(
            mobilised > 0 && peak > 0. && peak < 1.0,
            "{hz} Hz thin saturated mud speed out of range: mobilised={mobilised}, peak={peak:.3} m/s"
        );
        let after: f64 = w.inventory().minerals_m3.iter().sum();
        assert!(
            (after - initial).abs() < 1e-9,
            "{hz} Hz mineral volume drifted: {initial} -> {after}"
        );
    }
}

#[test]
fn deep_creeping_saturated_mud_keeps_speed_and_books_momentum() {
    let deep_mud = trough([0., 0., 0., 1.], 1., 0.);
    let apply = |creep: f64, pressure: f64, slip_speed: f64, target_sinkage: Option<f64>| {
        let mut w = Domain::new_box(move |_: [f64; 2]| deep_mud, [[-0.7; 2], [0.7; 2]]);
        let (b, dt) = (&mut w.bed, 1. / 60.);
        let under_tyre = |p: &crate::atlas::Patch, i: usize| {
            let at = p.point(i).relative_to(Location::ZERO);
            at[0].abs() <= 0.13 && at[2].abs() <= 0.125
        };
        let mut before_p = 0_f64;
        for p in b.map.patches.iter_mut().chain(&mut b.map.leaves) {
            let area = p.area();
            p.rubble.stop_all();
            for i in 0..p.data.len() {
                if under_tyre(p, i) && p.data[i].layer.depth() > 0.5 {
                    p.data[i].layer.velocity = [creep, 0.];
                    before_p += p.data[i].layer.mass_per_area() * area * creep;
                }
            }
        }
        let before_mobile = b.trace.mobile_ns[0];
        let before_substrate = b.trace.substrate_ns[0];
        let mut point = Location::ZERO.relative_to(b.origin);
        point[1] = b.map.height(Location::ZERO) - b.origin.local[1];
        b.apply(Contact {
            wheel: Some(0),
            point,
            normal: [0., 1., 0.],
            forward: [0., 0., 1.],
            impulse: [0., -3000. * dt, 0.],
            normal_load: 3000.,
            pressure,
            slip_speed,
            length: 0.25,
            width: 0.26,
            sinkage: target_sinkage.unwrap_or(0.01),
            target_sinkage,
            dt,
            ..Default::default()
        });
        let mut max_runs = 0_f64;
        let mut max_vx = 0_f64;
        let mut max_unsplit_vx = 0_f64;
        let mut after_p = 0_f64;
        let mut split_cells = 0_usize;
        for p in b.map.patches.iter().chain(&b.map.leaves) {
            let area = p.area();
            for (i, c) in p.data.iter().enumerate() {
                after_p += c.layer.mass_per_area() * area * c.layer.velocity[0];
                if !under_tyre(p, i) {
                    continue;
                }
                let runs = p.rubble.runs(i);
                let depth = c.layer.depth();
                if runs > 0. && depth > 0.5 {
                    split_cells += 1;
                    max_runs = max_runs.max(runs);
                    let vx = c.layer.top(runs).velocity[0];
                    assert!(vx >= -1e-12, "creep={creep} reversed top speed: {vx}");
                    max_vx = max_vx.max(vx);
                } else if depth > 0.5 {
                    max_unsplit_vx = max_unsplit_vx.max(c.layer.velocity[0]);
                }
            }
        }
        let d_mobile = b.trace.mobile_ns[0] - before_mobile;
        let d_substrate = b.trace.substrate_ns[0] - before_substrate;
        let p_err = (after_p - before_p - d_mobile).abs();
        let sum_err = (d_mobile + d_substrate).abs();
        (
            split_cells,
            max_runs,
            max_vx,
            max_unsplit_vx,
            d_substrate,
            p_err,
            sum_err,
        )
    };
    let (still_cells, still_runs, _, _, _, _, _) = apply(0., 1e4, 2.0, None);
    assert!(still_cells > 0 && still_runs > 0. && still_runs < 0.4);
    for creep in [1e-9, 0.05, 0.5] {
        let (cells, max_runs, max_vx, _, booked, p_err, sum_err) = apply(creep, 1e4, 2.0, None);
        assert_eq!(cells, still_cells, "creep={creep} changed split count");
        assert!(
            (max_runs - still_runs).abs() < 1e-12,
            "creep={creep} jumped rubble depth: {max_runs} vs {still_runs}"
        );
        assert!(
            max_vx > 0. && max_vx <= creep * (1. + 1e-12),
            "creep={creep} did not preserve top speed without amplification: {max_vx}"
        );
        assert!(
            booked > 0.,
            "creep={creep} did not book lower-bed momentum to substrate: {booked}"
        );
        assert!(
            p_err <= 1e-9 * creep.max(1.),
            "creep={creep} column momentum mismatch vs trace: {p_err}"
        );
        assert!(
            sum_err <= 1e-12,
            "creep={creep} mobile_ns + substrate_ns not conserved: {sum_err}"
        );
    }
    // Sub-lodged shear (`0 < active <= LODGED_M`) must leave `runs == 0`
    // without attenuating the unsplit column's speed.
    let (cells, _, _, unsplit_vx, _, p_err, sum_err) = apply(0.5, 1e4, 1e-3, Some(0.));
    assert_eq!(cells, 0, "sub-lodged shear should not split deep mud");
    assert!(
        unsplit_vx > 0.3,
        "sub-lodged shear attenuated unsplit column speed to {unsplit_vx}"
    );
    assert!(p_err <= 1e-9 && sum_err <= 1e-12);
}

/// Somebody turns each number of the menu to both of its ends.
#[test]
fn no_end_of_a_parameter_breaks_a_rut() {
    let mut board = Board::default();
    board.read(&mut Tuned::new(Marks::default()));
    assert!(board.rows.len() == 6 && board.astray().next().is_none());
    let usual = drive(sand(), 1. / 60., [2., 0.4], 1);
    std::thread::scope(|s| {
        for row in &board.rows {
            let usual = &usual;
            s.spawn(move || {
                for end in row.spec.range {
                    let mut marks = Tuned::new(Marks::default());
                    let turn = Order::Set(row.path.clone(), Value::Number(end));
                    assert_eq!(turn.obey(&mut marks), []);
                    for slip in [0.4, -0.7] {
                        let t = drive_with(*marks, sand(), 1. / 60., [2., slip], 1);
                        let (path, depth, gained) = (&row.path, t.depth(), t.gained);
                        assert!(
                            depth < 0.3 && t.shoulder() < 0.3 && gained.abs() < 0.02,
                            "{path} at {end}, slip {slip}: {depth} m, {gained} m³"
                        );
                    }
                    if row.path == "width of the sides" {
                        let turned = drive_with(*marks, sand(), 1. / 60., [2., 0.4], 1);
                        let more = turned.shoulder() > usual.shoulder();
                        assert_eq!(more, end < 5., "{} m", turned.shoulder());
                    }
                }
            });
        }
    });
}
