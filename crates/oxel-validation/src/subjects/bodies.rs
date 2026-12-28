//! Things that float, sink, fall and slide, from `oxel-bodies`.
use crate::{Bench, Rig, tick, ticks};
use oxel_bodies::{Bodies, Joint, Link, Part, Pose, Shape, Solid, rapier::prelude as engine};
use oxel_ground::{CELL, Column, Controls, Domain, Location, systems::Slot};
use std::f64::consts::PI;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "bodies/floating-sphere",
        "Kramer et al. 2021, Energies 14, 269, supplement, first of four runs each",
        floating_sphere,
    ),
    Rig::new(
        "bodies/heave-of-a-cylinder",
        "Ito 1977, MIT M.S. thesis, fig. 6, 1721.1 record a8b53891, digitised to 0.01 of the release",
        heave_of_a_cylinder,
    ),
    Rig::new(
        "bodies/roll-of-a-box",
        "Park et al. 2024, J. Ocean Eng. Technol. 38 (6), fig. 6 and tables 8 and 9, 10.26748/KSOE.2024.080",
        roll_of_a_box,
    ),
    Rig::new(
        "bodies/bow-wave-of-a-post",
        "Keough et al. 2016, 20th Australasian Fluid Mech. Conf., fig. 7 and its table",
        bow_wave_of_a_post,
    ),
    Rig::new(
        "bodies/sinking-stone",
        "Krumins 1972, NASA CR-126742, table I; Wieselsberger 1922, NACA TN 121, fig. 3, drag of spheres",
        sinking_stone,
    ),
    Rig::new(
        "bodies/slide-into-water",
        "Evers, Hager and Boes 2019, J. Waterway Port Coastal Ocean Eng. 145 (3), test 043 in eq. 6 to 12",
        slide_into_water,
    ),
    Rig::new(
        "bodies/ship-wake",
        "Rabaud and Moisy 2013, Phys. Rev. Lett. 110, 214503, 37 ships seen from the air",
        ship_wake,
    ),
    Rig::new(
        "bodies/drop-into-sand",
        "Calvetti and di Prisco 2012, Geotechnique, 10.1680/geot.9.P.036, fig. 8, loose sand from Calvetti et al. 2005",
        drop_into_sand,
    ),
    Rig::new(
        "bodies/slope-and-stack",
        "Coulomb friction, and what stands stands",
        slope_and_stack,
    ),
    Rig::new(
        "bodies/steep-slope-cobbles",
        "A sliding stone stays above solid rock",
        steep_slope_cobbles,
    ),
    Rig::new(
        "bodies/momentum",
        "What the water gets the body loses",
        momentum,
    ),
    Rig::new(
        "bodies/car-in-a-flood",
        "Smith, Modra, Tucker and Cox 2017, UNSW Water Research Laboratory TR 2017/07, tables 5-3 and 5-4",
        car_in_a_flood,
    ),
    Rig::new(
        "bodies/surface-friction",
        "Sliding ranges after Evans et al. 1976, Roberts 1981, Bowden 1953, Potyondy 1961 and Murase 1984",
        surface_friction,
    ),
];

/// A world with a few bodies in it.
struct Lab {
    world: Domain,
    bodies: Bodies,
}
impl Lab {
    fn new(mut world: Domain) -> Self {
        let bodies = Bodies::join(&mut world);
        Self { world, bodies }
    }
    /// Still water over rock in a box between two corners.
    fn tank(corners: [[f64; 2]; 2], deep: f64) -> Self {
        let ground = move |_: [f64; 2]| Column {
            hardness: 1.,
            joints: 0.,
            water_level: Some(deep),
            ..Column::default()
        };
        Self::new(Domain::new_box(ground, corners))
    }
    fn add(&mut self, solid: Solid, at: [f64; 3]) -> Slot {
        self.put(solid, Pose::at(Location::new(at[0], at[1], at[2])))
    }
    fn put(&mut self, solid: Solid, pose: Pose) -> Slot {
        self.bodies.add(&mut self.world, solid, pose)
    }
    fn run(&mut self, seconds: f64) {
        for _ in 0..ticks(seconds) {
            self.world.step_empty(tick(), Location::ZERO);
        }
    }
    /// Of the origin of a solid.
    fn at(&self, body: Slot) -> [f64; 3] {
        self.bodies
            .pose(&self.world, body)
            .expect("no body leaves the lab")
            .at
            .relative_to(Location::ZERO)
    }
    fn speed(&self, body: Slot) -> [f64; 3] {
        let [x, y, z, ..] = self
            .bodies
            .state(&self.world, body)
            .expect("no body leaves the lab")
            .twist;
        [x, y, z]
    }
    fn lead(&mut self, body: Slot, velocity: [f64; 3]) {
        self.bodies
            .lead(&mut self.world, body, Some([velocity, [0.; 3]]));
    }
    /// Surface over the bed of a tank.
    fn level(&self, x: f64, z: f64) -> f64 {
        self.world.sample(Location::new(x, 0., z)).water
    }
    /// A joint to a post outside the tank that keeps only these ways fixed.
    fn guide(&mut self, body: Slot, post: Slot, locked: engine::JointAxesMask) -> Link {
        let [post_at, at] = [post, body].map(|b| {
            self.bodies
                .pose(&self.world, b)
                .expect("no body leaves the lab")
        });
        let mut joint = engine::GenericJoint::new(locked);
        joint.local_frame1.translation = engine::Vector::from_array(at.at.relative_to(post_at.at));
        joint.local_frame1.rotation = engine::Rotation::from_array(at.turn);
        self.bodies
            .link(&mut self.world, post, body, Joint::from(joint))
    }
    fn post(&mut self, x: f64, z: f64) -> Slot {
        self.add(Solid::new(Shape::cuboid([0.5; 3]), 1e6), [x, 0.5, z])
    }
}

/// Why what swings or sails in the water loses too much or too little to its waves.
const LONG_WAVES: &str = "water in one layer makes long waves only, and these are short";

/// Where a series turns, as time and value. `tick` is the time between two points.
fn turns(series: &[f64], tick: f64) -> Vec<[f64; 2]> {
    let turned = |w: &[f64]| (w[1] - w[0]) * (w[1] - w[2]) > 0.;
    // The first point is where it is let go.
    let all = series
        .windows(3)
        .enumerate()
        .filter(|(i, w)| *i > 0 && turned(w));
    // The top of the parabola through the three points around it.
    let top = |w: &[f64]| 0.5 * (w[2] - w[0]) / (2. * w[1] - w[0] - w[2]);
    all.map(|(i, w)| {
        let past = top(w);
        [
            ((i + 1) as f64 + past) * tick,
            w[1] + 0.25 * past * (w[2] - w[0]),
        ]
    })
    .collect()
}
/// The time and value of the `n`th turn.
fn turn(turns: &[[f64; 2]], n: usize) -> [f64; 2] {
    turns.get(n).copied().unwrap_or([f64::NAN; 2])
}

/// A ball of 30 cm that swims half under water is let go from above. It bobs, and the
/// rings it makes take its energy away.
fn floating_sphere(bench: &mut Bench) {
    const DEEP: f64 = 0.9;
    // Height at the start, the second crest after it and its time, picked from the
    // series. Four runs differ by 0.3 % of the first height. A crest is flat,
    // so its time is good to 5 ms.
    for (start, second, time) in [
        (0.0292, 0.0097, 1.524),
        (0.0903, 0.0308, 1.550),
        (0.1494, 0.0550, 1.602),
    ] {
        let mut lab = Lab::tank([[-20. * CELL; 2], [20. * CELL; 2]], DEEP);
        let ball = lab.add(
            Solid::new(Shape::ball(0.15), 500.).weighing(7.056),
            [0., DEEP + start, 0.],
        );
        let post = lab.post(0., -5.);
        let held = lab.guide(ball, post, engine::JointAxesMask::all());
        // By then the water has made room for it.
        lab.run(2.);
        lab.bodies.unlink(&mut lab.world, held);
        let mut heights = vec![start];
        for _ in 0..ticks(110. / 60.) {
            lab.run(tick());
            heights.push(lab.at(ball)[1] - DEEP);
        }
        let mm = 1e3 * start;
        // The first turn is a trough.
        let crest = turn(&turns(&heights, tick()), 3);
        bench
            .near(
                &format!("time of two swings, let go {mm:.0} mm high"),
                "s",
                crest[0],
                time,
                0.02,
            )
            .gap("the water that swings along is that of fast swings at every pace");
        bench
            .near(
                &format!("height left after two swings, let go {mm:.0} mm high"),
                "1",
                crest[1] / start,
                second / start,
                0.02,
            )
            .gap("the flow beside a body is of first order and eats the swing");
        let points = heights
            .iter()
            .enumerate()
            .map(|(i, h)| [i as f64 * tick(), *h]);
        bench.curve(&format!("{mm:.0} mm"), ["time s", "height m"], points);
    }
    // Water of the same mass as the ball fills half of it.
    let mut lab = Lab::tank([[-6. * CELL; 2], [6. * CELL; 2]], DEEP);
    let ball = lab.add(Solid::new(Shape::ball(0.15), 500.), [0.05, DEEP, 0.02]);
    lab.run(8.);
    // What it displaces lifts the level of the tank, less the water that it took out of
    // it when it was put there. That is all of it since nothing that is put into water
    // makes a wave, and before it was none.
    let level = (2. / 3. * PI * f64::powi(0.15, 3) + lab.world.diagnostics().edit_water_m3)
        / (12. * CELL).powi(2);
    let rest = lab.at(ball)[1] - DEEP - level;
    bench
        .near("height at rest over the middle", "mm", 1e3 * rest, 0., 2.)
        .must();
}

/// A round bar half under water is pushed down by a sixth of its thickness. The tank
/// is as wide as the bar is long. Six times as large, so all times are √6 longer.
fn heave_of_a_cylinder(bench: &mut Bench) {
    const LARGER: f64 = 6.;
    let (radius, deep) = (0.0762 * LARGER, 1.219 * LARGER);
    let wide = 4. * CELL;
    // Nothing comes back from its ends before the last turn.
    let mut lab = Lab::tank([[-24., 0.], [24., wide]], deep);
    // It reaches over the walls, so that all of its water is between them.
    let half = 0.5 * wide + 0.2;
    let bar = Solid::new(Shape::Cylinder { radius, half }, 500.)
        .weighing(500. * PI * radius * radius * wide);
    let down = 0.0254 * LARGER;
    let lies =
        Pose::at(Location::new(0.02, deep - down, 0.5 * wide)).turned([1., 0., 0.], 0.5 * PI);
    let bar = lab.put(bar, lies);
    let post = lab.post(0., -4.);
    let held = lab.guide(bar, post, engine::JointAxesMask::all());
    lab.run(2.);
    lab.bodies.unlink(&mut lab.world, held);
    // An air bearing let it move up and down and no other way. Up is an axis of
    // the bar that lies across it.
    lab.guide(
        bar,
        post,
        engine::JointAxesMask::all() - engine::JointAxesMask::LIN_Z,
    );
    let mut heights = vec![1.];
    for _ in 0..ticks(200. / 60.) {
        lab.run(tick());
        heights.push((deep - lab.at(bar)[1]) / down);
    }
    // Let go, it may sink by a hair before it rises. That is not a swing.
    let mut turns = turns(&heights, tick() / LARGER.sqrt());
    turns.retain(|t| t[0] > 0.1);
    // Read to 0.1 of a unit of 88 ms and to 0.01 of the first height.
    for (n, time, left) in [(0, 0.342, 0.61), (1, 0.650, 0.30), (3, 1.251, 0.11)] {
        let [at, height] = turn(&turns, n);
        // Its waves are short ones. The long ones of the world leave at another
        // pace and take a third of what is left with each swing, not 0.4.
        let late = bench.near(&format!("time of turn {}", n + 1), "s", at, time, 0.02);
        if n < 3 {
            late.gap(LONG_WAVES);
        }
        bench
            .near(
                &format!("height left at turn {}", n + 1),
                "1",
                height.abs(),
                left,
                0.03,
            )
            .gap(LONG_WAVES);
    }
    let points = heights
        .iter()
        .enumerate()
        .map(|(i, h)| [i as f64 * tick() / LARGER.sqrt(), *h]);
    bench.curve("heave", ["time s", "height over the first"], points);
}

/// A box as long as the tank is wide is tilted and let go. Four times as large, so
/// all times are twice as long.
fn roll_of_a_box(bench: &mut Bench) {
    const LARGER: f64 = 4.;
    let [across, high, draft, deep, along] = [0.3, 0.2, 0.056, 0.28, 0.595].map(|v| v * LARGER);
    let wide = (along / CELL).round() * CELL;
    // Tilt, and the tilt after one swing and after two, read to 0.3 degrees.
    for (tilt, one, two) in [(5.54, 4.6, 3.9), (10.89, 7.6, 5.6), (22.43, 10.5, 6.5)] {
        let mut lab = Lab::tank([[-12., 0.], [12., wide]], deep);
        // Two bars give it its centre 0.104 over the keel and its 0.12 of gyration.
        let bar = |x: f64| {
            let form = Shape::cuboid([0.01 * LARGER, 0.01 * LARGER, 0.25 * wide]);
            Part::new(form, 1000.)
                .at([x * LARGER, 0.104 * LARGER - 0.5 * high, 0.])
                .ballast()
        };
        let form = Shape::cuboid([0.5 * across, 0.5 * high, 0.5 * wide + 0.2]);
        let solid = Solid::of([Part::new(form, 0.01), bar(0.12), bar(-0.12)])
            .weighing(1000. * across * draft * wide);
        let floats = Location::new(0.02, deep - draft + 0.5 * high, 0.5 * wide);
        let body = lab.put(
            solid,
            Pose::at(floats).turned([0., 0., 1.], tilt * PI / 180.),
        );
        let post = lab.post(0., -4.);
        let held = lab.guide(body, post, engine::JointAxesMask::all());
        lab.run(2.);
        lab.bodies.unlink(&mut lab.world, held);
        use engine::JointAxesMask as Axes;
        lab.guide(body, post, Axes::LIN_Z | Axes::ANG_X | Axes::ANG_Y);
        let mut tilts = vec![tilt];
        for _ in 0..ticks(310. / 60.) {
            lab.run(tick());
            let [_, _, z, w] = lab
                .bodies
                .pose(&lab.world, body)
                .expect("the body is still there")
                .turn;
            tilts.push(2. * z.atan2(w) * 180. / PI);
        }
        let turns = turns(&tilts, tick() / LARGER.sqrt());
        let name = |what: &str| format!("{what}, let go at {tilt} degrees");
        bench.near(
            &name("time of two swings"),
            "s",
            turn(&turns, 3)[0],
            2.35,
            0.02 * 2.35,
        );
        // Real waves of this pace are short and take little away. The long ones
        // of the world take more, and all of it at small tilts.
        let why = if tilt > 20. {
            "no bilge-vortex eddy damping in oxel-bodies/water.rs at large roll"
        } else {
            LONG_WAVES
        };
        bench
            .near(
                &name("tilt after one swing"),
                "deg",
                turn(&turns, 1)[1],
                one,
                0.3,
            )
            .gap(why);
        bench
            .near(
                &name("tilt after two swings"),
                "deg",
                turn(&turns, 3)[1],
                two,
                0.3,
            )
            .gap(why);
        let points = tilts
            .iter()
            .enumerate()
            .map(|(i, h)| [i as f64 * tick() / LARGER.sqrt(), *h]);
        bench.curve(&format!("{tilt} degrees"), ["time s", "tilt deg"], points);
    }
}

/// A round post goes through still water at a walking pace and piles it up in front.
fn bow_wave_of_a_post(bench: &mut Bench) {
    const DEEP: f64 = 1.5;
    // Four times as thick as the one in the tank. The pile rises to v²/2g and "does
    // not depend on the thickness". At 2 m/s it was 19.9 cm, with 0.55 cm of
    // swaying, and 10 % lower than v²/2g is the furthest that their fit allows.
    let speed = 2.;
    let pile = speed * speed / (2. * 9.81);
    let radius = 0.432;
    let mut lab = Lab::tank([[-6., -3.], [6., 11.]], DEEP);
    let post = lab.add(
        Solid::new(Shape::Cylinder { radius, half: 0.9 }, 1000.),
        [0., 0.95, 0.],
    );
    let mut curve = vec![];
    for i in 0..ticks(5.) {
        // Two seconds to get up to speed, so that the tank does not rock.
        lab.lead(post, [0., 0., speed * (f64::from(i) * tick() / 2.).min(1.)]);
        lab.run(tick());
        let place = lab.at(post)[2];
        let at = |z: f64| lab.level(0.5 * CELL, place + z) - DEEP;
        let high = (0..10)
            .map(|k| at(radius + 0.1 * f64::from(k)))
            .fold(f64::MIN, f64::max);
        curve.push([f64::from(i) * tick(), high]);
    }
    let late = &curve[ticks(3.) as usize..];
    let got = late.iter().map(|p| p[1]).sum::<f64>() / late.len() as f64;
    bench.within(
        "height of the pile in front of it",
        "m",
        got,
        0.9 * pile..=1.03 * pile,
    );
    bench.curve("pile", ["time s", "height m"], curve);
}

/// Round stones sink to the bottom of a pond.
fn sinking_stone(bench: &mut Bench) {
    const STONE: f64 = 2650.;
    // Weight in water against drag. The pebble runs at a Reynolds number of 10 000,
    // where Krumins has 0.40, and 0.39 to 0.41 from 4000 on. The engine has its
    // drag from Wieselsberger, so this one is held out and the second is not: at
    // 75 000 he has 0.48, and his points lie within 0.03 of that.
    for (radius, drag, spread) in [(0.0065, 0.4_f64, 0.04), (0.025, 0.48, 0.035)] {
        let mut lab = Lab::tank([[-0.7; 2], [0.7; 2]], 3.);
        let stone = lab.add(Solid::new(Shape::ball(radius), STONE), [0., 2.8, 0.]);
        let mut curve = vec![];
        while lab.at(stone)[1] > 0.3 && curve.len() < ticks(20.) as usize {
            lab.run(tick());
            curve.push([curve.len() as f64 * tick(), -lab.speed(stone)[1]]);
        }
        let speed = (8. / 3. * radius * 9.81 * (STONE / 1000. - 1.) / drag).sqrt();
        let mm = 2e3 * radius;
        let got = curve.last().expect("the stone sinks for at least a tick")[1];
        let sinks = bench.near(
            &format!("sinking speed of a ball of {mm} mm"),
            "m/s",
            got,
            speed,
            spread * speed,
        );
        if radius > 0.01 {
            sinks.fitted();
        }
        bench.curve(&format!("{mm} mm"), ["time s", "speed m/s"], curve);
    }
}

/// A sack of 20 kg slides down a bank of 60 degrees into water of 40 cm and sends out
/// a wave.
fn slide_into_water(bench: &mut Bench) {
    const DEEP: f64 = 0.4;
    // 50 cm wide, 6 cm thick and 50 cm long.
    let (speed, down) = (2.38, 60_f64.to_radians());
    let along = [0., -down.sin(), down.cos()];
    let mut lab = Lab::tank([[-2.8, 0.], [2.8, 6.]], DEEP);
    let sack = Solid::new(Shape::cuboid([0.25, 0.03, 0.25]), 1330.);
    let front = 0.05 / down.sin() + 0.25;
    let start = Location::new(0., DEEP + front * down.sin(), 0.3 - front * down.cos());
    let sack = lab.put(sack, Pose::at(start).turned([1., 0., 0.], down));
    // The bank itself is left out. The sack stops on the bottom.
    let places = [1.45, 2.65];
    let mut crests = [0_f64; 2];
    let mut curve = vec![];
    for i in 1..=ticks(3.) {
        let moves = lab.at(sack)[1] > 0.25;
        lab.lead(
            sack,
            if moves {
                along.map(|v| v * speed)
            } else {
                [0.; 3]
            },
        );
        lab.run(tick());
        let high = places.map(|z| lab.level(0., z) - DEEP);
        for (c, h) in crests.iter_mut().zip(high) {
            *c = c.max(h);
        }
        curve.push([f64::from(i) * tick(), high[0]]);
    }
    // Their equation for this run, 2 and 5 depths beyond the edge of the splash.
    // Nine in ten of 209 000 points lie between 45 % below it and 25 % above.
    for ((z, got), mm) in places.iter().zip(crests).zip([14.2, 7.5]) {
        bench.within(
            &format!("first crest {z} m away"),
            "mm",
            1e3 * got,
            0.55 * mm..=1.25 * mm,
        );
    }
    bench.curve("1.45 m away", ["time s", "height m"], curve);
}

/// A boat draws its wake over deep water. The arms stand at the same angle behind
/// every boat that is not planing.
fn ship_wake(bench: &mut Bench) {
    const DEEP: f64 = 3.;
    const LONG: f64 = 2.5;
    // A Froude number of 0.4 over the length of the hull. From 0.5 on wakes get narrower.
    let speed = 0.4 * (9.81 * LONG).sqrt();
    let mut lab = Lab::tank([[-4.2, -2.], [4.2, 13.]], DEEP);
    let hull = Solid::new(
        Shape::Cylinder {
            radius: 0.35,
            half: 0.5 * LONG,
        },
        500.,
    );
    let hull = lab.put(
        hull,
        Pose::at(Location::new(0., DEEP, 0.)).turned([1., 0., 0.], 0.5 * PI),
    );
    lab.lead(hull, [0.; 3]);
    lab.run(3.);
    let mut time = 0.;
    while lab.at(hull)[2] < 11. {
        lab.lead(hull, [0., 0., speed * f64::min(time / 2., 1.)]);
        time += tick();
        lab.run(tick());
    }
    // The arms begin at the bow. Look for the highest water from one to three
    // hulls behind it.
    let bow = lab.at(hull)[2] + LONG / 2.;
    let mut arms = vec![];
    for k in 0..36 {
        let back = 1.2 * LONG + f64::from(k) * CELL;
        let high = |x: f64| lab.level(x, bow - back);
        let across = (0..28).map(|i| (f64::from(i) + 0.5) * CELL);
        let top = across
            .max_by(|a, b| high(*a).total_cmp(&high(*b)))
            .expect("there are 28 places across");
        arms.push([back, (top / back).atan().to_degrees()]);
    }
    let real = arms.iter().filter(|a| (a[1] - 18.6).abs() < 2. * 1.8);
    // Twice their spread to either side, so all but a few of real ships.
    bench
        .within(
            "share of the wake that is highest at 15 to 22 degrees",
            "1",
            real.count() as f64 / arms.len() as f64,
            0.9..=1.,
        )
        .gap(LONG_WAVES);
    bench.curve(
        "highest water",
        ["behind the bow m", "off the track deg"],
        arms,
    );
}

/// A concrete ball of 850 kg falls on two metres of loose dry sand.
fn drop_into_sand(bench: &mut Bench) {
    let sand = |_: [f64; 2]| Column {
        soil: [0., 2., 0., 0.],
        ..Column::default()
    };
    // Height of the fall and depth of the pit, m, read to 0.01 m off the figure.
    // No drop was repeated. Their fit, 0.6 m times the third root of the height
    // over 20 m, leaves the points by up to 0.05 m.
    for (height, depth) in [(5., 0.35), (10., 0.50), (18.6, 0.60)] {
        let mut lab = Lab::new(Domain::new_box(sand, [[-2.25; 2], [2.25; 2]]));
        let ball = Solid::new(Shape::ball(0.45), 2230.).weighing(850.);
        let speed = f64::sqrt(2. * 9.81 * (height - 0.05));
        let at = Pose::at(Location::new(0.03, 0.5, 0.02));
        let ball = lab
            .bodies
            .throw(&mut lab.world, ball, at, [0., -speed, 0.], [0.; 3]);
        let mut curve = vec![];
        for i in 1..=ticks(1.5) {
            lab.run(tick());
            curve.push([f64::from(i) * tick(), 0.45 - lab.at(ball)[1]]);
        }
        let got = curve.last().expect("the ball falls for at least a tick")[1];
        // One table of plates stands for sand of any density. The same ball went
        // 0.15 to 0.23 m into a dense one.
        let pit = bench.near(
            &format!("depth after a fall of {height} m"),
            "m",
            got,
            depth,
            0.05,
        );
        if height > 5. {
            pit.gap("one table of plates stands for sand of any density, loose or dense");
        }
        bench.curve(&format!("{height} m"), ["time s", "depth m"], curve);
    }
}

/// A block on a slope of rock slides as its friction says, or stays, and a tower
/// of crates stands.
fn slope_and_stack(bench: &mut Bench) {
    let steep = 25_f64.to_radians();
    for (friction, moves) in [(0.2, true), (0.5, false)] {
        let slope = move |[_, z]: [f64; 2]| Column {
            height: 5. - z * steep.tan(),
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        };
        let mut lab = Lab::new(Domain::new_box(slope, [[-1., -1.], [1., 9.]]));
        let up = 0.2 / steep.cos() + 1e-3;
        let block = Solid::new(Shape::cuboid([0.3, 0.2, 0.3]), 500.).rubbing(friction);
        let block = lab.put(
            block,
            Pose::at(Location::new(0.03, 5. + up, 0.)).turned([1., 0., 0.], steep),
        );
        lab.run(1.5);
        let [_, y, z] = lab.speed(block);
        let speed = y.hypot(z);
        if moves {
            // A whole number of steps, which need not add up to 1.5 s.
            let elapsed = f64::from(ticks(1.5)) * tick();
            let law = 9.81 * (steep.sin() - friction * steep.cos()) * elapsed;
            bench
                .near(
                    "speed after 1.5 s on 25 degrees, friction 0.2",
                    "m/s",
                    speed,
                    law,
                    0.02 * law,
                )
                .must();
        } else {
            bench
                .near("speed on 25 degrees, friction 0.5", "m/s", speed, 0., 1e-3)
                .must();
        }
    }
    let ground = |_: [f64; 2]| Column {
        soil: [0., 0., 0.4, 0.],
        ..Column::default()
    };
    let mut lab = Lab::new(Domain::new_box(ground, [[-1.5; 2], [1.5; 2]]));
    let crate_ = Solid::new(Shape::cuboid([0.4, 0.3, 0.4]), 400.);
    let up = |i: i32| 0.31 + 0.601 * f64::from(i);
    let tower: Vec<Slot> = (0..8)
        .map(|i| lab.add(crate_.clone(), [0.02, up(i), 0.03]))
        .collect();
    lab.run(4.);
    let [x, _, z] = lab.at(tower[7]);
    bench
        .near(
            "lean of a tower of eight crates on dirt",
            "mm",
            1e3 * (x - 0.02).hypot(z - 0.03),
            0.,
            20.,
        )
        .must();
    let awake = lab.bodies.awake(&lab.world);
    bench
        .near("bodies awake after 4 s", "1", awake as f64, 0., 0.)
        .must();
}

/// A line of stones slides across cell and tile edges and onto level rock.
/// Each flat foot has more than four corners. The downhill rim starts buried.
fn steep_slope_cobbles(bench: &mut Bench) {
    let slope = 32_f64.to_radians();
    let bank = move |[x, _]: [f64; 2]| Column {
        height: slope.tan() * x.max(-1.),
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    };
    let mut lab = Lab::new(Domain::new_box(bank, [[-6., -2.], [1., 2.]]));
    let stones = [6, 8, 10].map(|sides| {
        let ring = |y: f64, r: f64| {
            (0..sides).map(move |k| {
                let (s, c) = (2. * PI * f64::from(k) / f64::from(sides)).sin_cos();
                [r * c, y, r * s]
            })
        };
        let points = ring(-0.03, 0.11).chain(ring(0.03, 0.06)).collect();
        let stone = Solid::new(Shape::Hull { points }, 2650.).rubbing(0.25);
        let z = 0.5 * f64::from(sides - 8);
        let start = Pose::at(Location::new(0., 0.02, z)).turned([0., 0., 1.], slope + 0.24);
        lab.bodies
            .throw(&mut lab.world, stone, start, [-0.5, 0., 0.], [0.; 3])
    });
    let mut buried = 0_f64;
    for _ in 0..ticks(1.5) {
        lab.run(tick());
        for stone in stones {
            let [x, y, z] = lab.at(stone);
            buried = buried.max(lab.world.sample(Location::new(x, y, z)).height - y);
        }
    }
    bench
        .near("deepest centre below the bank", "m", buried, 0., 0.)
        .must();
    let least = stones
        .into_iter()
        .map(|stone| -lab.at(stone)[0])
        .fold(f64::INFINITY, f64::min);
    bench
        .within("least travel downhill", "m", least, 1. ..=f64::INFINITY)
        .must();
}

/// A log is thrown flat into still water. Until its waves reach a wall, the water
/// has all the momentum that the log has lost.
fn momentum(bench: &mut Bench) {
    const DEEP: f64 = 1.;
    let half = 24. * CELL;
    let mut lab = Lab::tank([[-half; 2], [half; 2]], DEEP);
    let log = Solid::new(Shape::cuboid([0.3, 0.2, 0.5]), 600.);
    let mass = log.mass();
    let at = Pose::at(Location::new(-0.8, DEEP + 0.3, 0.02));
    let log = lab
        .bodies
        .throw(&mut lab.world, log, at, [3., 0., 0.], [0.; 3]);
    let water = |lab: &Lab| {
        let cells = (-24..24).flat_map(|i| (-24..24).map(move |j| [i, j]));
        let push = cells.map(|c| {
            let [x, z] = c.map(|v| (f64::from(v) + 0.5) * CELL);
            let s = lab.world.sample(Location::new(x, 0., z));
            1000. * CELL * CELL * s.liquid * s.flow[0]
        });
        push.sum::<f64>()
    };
    let mut curve = vec![];
    let mut lost = 0.;
    for i in 1..=ticks(0.85) {
        lab.run(tick());
        lost = mass * (3. - lab.speed(log)[0]);
        curve.push([f64::from(i) * tick(), water(&lab) - lost]);
    }
    bench
        .within("momentum that the log lost", "N s", lost, 20.0..=3. * mass)
        .must();
    // While it brakes, the push of the waves reaches the log a tick later.
    let left = curve.last().expect("the log floats for at least a tick")[1];
    bench
        .near(
            "what is missing after 0.85 s, over it",
            "1",
            left / lost,
            0.,
            0.01,
        )
        .must();
    bench.curve("water less log", ["time s", "N s"], curve);
}

/// Water rises around the parked pickup until its wheels carry nothing. A small
/// car of 1.05 t floated in 56 cm of water, and an off-road car of 2.48 t with its
/// floor 50 cm over the road in 97 cm. The pickup has 1.65 t and stands between them.
fn car_in_a_flood(bench: &mut Bench) {
    let carried = |deep: f64| {
        let road = move |_: [f64; 2]| Column {
            hardness: 1.,
            joints: 0.,
            water_level: (deep > 0.).then_some(deep),
            ..Column::default()
        };
        let mut world = Domain::new_with_pickup(road);
        let brake = Controls {
            brake: true,
            ..Controls::default()
        };
        // The water lifts it at once and it bobs for four seconds.
        for _ in 0..ticks(if deep > 0. { 4. } else { 1. }) {
            world.step(tick(), brake);
        }
        let mut sum = 0.;
        let count = ticks(0.5);
        for _ in 0..count {
            world.step(tick(), brake);
            sum += world.pose().wheels.iter().map(|w| w.load).sum::<f64>() / f64::from(count);
        }
        sum
    };
    let dry = carried(0.);
    let mut curve = vec![[0., 1.]];
    let mut floats = f64::INFINITY;
    for deep in [0.40, 0.56, 0.75, 0.90, 0.97, 1.05, 1.15, 1.25] {
        let share = carried(deep) / dry;
        curve.push([deep, share]);
        if share < 0.02 {
            floats = deep;
            break;
        }
    }
    bench.within("depth in which the pickup floats", "m", floats, 0.56..=0.97);
    bench.curve("load on the wheels", ["depth m", "share"], curve);
}

/// Three shoes slide side by side at 3 m/s. A fixed bed isolates sliding
/// from the work of pushing a furrow through snow or clay. The ranges set
/// the model, so these readings count as fits.
fn surface_friction(bench: &mut Bench) {
    use oxel_bodies::Surface::*;
    for (face, temp, ranges) in [
        (Ice, 0., [0.05..=0.10, 0.02..=0.05, 0.10..=0.15]),
        (Ice, -20., [0.08..=0.12, 0.05..=0.10, 0.25..=0.35]),
        (Snow, -5., [0.10..=0.20, 0.08..=0.15, 0.22..=0.35]),
        (Mud, 10., [0.14..=0.22, 0.12..=0.18, 0.18..=0.25]),
        (Wood, 10., [0.20..=0.25, 0.20..=0.25, 0.35..=0.45]),
    ] {
        let mut lab = Lab::tank([[-2.; 2], [2.; 2]], 0.);
        lab.world.set_weather(0., temp, false);
        let bed = Solid::new(Shape::cuboid([1.5, 0.1, 1.5]), 500.)
            .surface(face)
            .wet(if face == Wood { 1. } else { 0. });
        lab.bodies.lay(
            &mut lab.world,
            bed,
            Pose::at(Location::new(0., 0.5, 0.)),
            true,
        );
        let shoes = [(Wood, -0.8), (Steel, 0.), (Rubber, 0.8)].map(|(surface, z)| {
            let shoe = Solid::new(Shape::cuboid([0.3, 0.05, 0.25]), 500.).surface(surface);
            let at = Pose::at(Location::new(-0.5, 0.65, z));
            let body = lab
                .bodies
                .throw(&mut lab.world, shoe, at, [3., 0., 0.], [0.; 3]);
            (surface, body)
        });
        lab.run(0.4);
        let elapsed = f64::from(ticks(0.4)) * tick();
        for ((shoe, body), range) in shoes.into_iter().zip(ranges) {
            let mu = (3. - lab.speed(body)[0]) / (oxel_systems::GRAVITY * elapsed);
            let wet = if face == Wood { "wet " } else { "" };
            bench
                .within(
                    &format!("{shoe:?} on {wet}{face:?} at {temp} °C"),
                    "1",
                    mu,
                    range,
                )
                .fitted();
        }
    }
}
