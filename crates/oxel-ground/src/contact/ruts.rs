//! What one wheel or one boot leaves behind on each kind of ground.
use crate::{CELL, Column, Contact, Controls, Domain, Location};
use oxel_vehicle::rigid::{CORNER_WEIGHT, Carriage, Drive, GRAVITY};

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
fn drive(bed: Column, dt: f64, [speed, slip]: [f64; 2], passes: usize) -> Track {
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
}
