//! Places on real planets, the frames that a ship passes through and its way
//! between planets, against flown flights and tracked satellites. The targets
//! live in `crates/oxel-space/data/expected.json`.
use crate::{Bench, Rig, Targets, tick, ticks};
use glam::{DQuat, DVec2, DVec3};
use oxel_space::{
    Course, Free, Globe, Orbit, Planet, Shape, Sky, Stand, direction,
    ode::{Ode, Segment, read},
};
use oxel_systems::{CELL, Location, Time};
use std::{
    collections::{HashMap, HashSet},
    f64::consts::TAU,
    hint::black_box,
    sync::{Arc, LazyLock},
};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "space/charts-of-the-earth",
        "NIMA TR8350.2, 2000, WGS 84, https://gis-lab.info/docs/nima-tr8350.2-wgs84fin.pdf",
        charts,
    )
    .slow(),
    Rig::new(
        "space/once-around-a-planet",
        "Dead reckoning on a great circle",
        once_around,
    ),
    Rig::new(
        "space/weight-on-the-earth",
        "NIMA TR8350.2, 2000, WGS 84, https://gis-lab.info/docs/nima-tr8350.2-wgs84fin.pdf",
        weight,
    ),
    Rig::new(
        "space/ascent-in-two-frames",
        "The same flight in three ways",
        ascent,
    ),
    Rig::new(
        "space/water-that-waits",
        "The same loads in two orders",
        waiting,
    ),
    Rig::new(
        "space/freiberg-1831",
        "Reich 1831, in Roehner 2011, https://arxiv.org/abs/1112.5408",
        freiberg,
    ),
    Rig::new("space/two-in-one-bubble", "Two separate orbits", bubble),
    Rig::new(
        "space/satellites",
        "CelesTrak elements 1999 to 2026, https://celestrak.org/NORAD/elements/",
        satellites,
    ),
    Rig::new(
        "space/ten-years-in-low-orbit",
        "Bookkeeping of energy",
        ten_years,
    ),
    Rig::new(
        "space/moon-from-2026-on",
        "JPL Horizons, DE441, https://ssd.jpl.nasa.gov/api/horizons.api",
        moon,
    ),
    Rig::new(
        "space/moon-for-18-years",
        "NASA Moon fact sheet and JPL Horizons, https://nssdc.gsfc.nasa.gov/planetary/factsheet/moonfact.html",
        nodes,
    ),
    Rig::new(
        "space/planets-for-a-century",
        "Bookkeeping of energy",
        century,
    ),
    Rig::new(
        "space/apollo-11",
        "Apollo by the Numbers, NASA SP-4029, 2000, table Translunar Injection",
        apollo,
    ),
];

pub(super) static TARGETS: LazyLock<Targets> =
    LazyLock::new(|| Targets::read(include_str!("../../../../oxel-space/data/expected.json")));
static SKY: LazyLock<Arc<Sky>> = LazyLock::new(|| Arc::new(Sky::solar()));
const EARTH: usize = 2;
const MOON: usize = 3;
const DAY: f64 = 86400.;

fn earth() -> &'static Planet {
    SKY.planet(EARTH)
}

/// Even numbers from 0 to 1 (splitmix64).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }
    fn direction(&mut self) -> DVec3 {
        let z = 2. * self.next() - 1.;
        let (s, c) = (TAU * self.next()).sin_cos();
        let r = (1. - z * z).sqrt();
        DVec3::new(r * c, r * s, z)
    }
}
fn most(all: impl IntoIterator<Item = f64>) -> f64 {
    all.into_iter().fold(0., f64::max)
}

fn charts(bench: &mut Bench) {
    let globe = &earth().globe;
    let scale = (0..globe.charts()).flat_map(|k| {
        let c = globe.chart(globe.first() + k);
        (0..4).flat_map(move |side| {
            (0..=8)
                .map(move |s| (c.scale(c.place(globe.edge(k, side, f64::from(s) / 8.))) - 1.).abs())
        })
    });
    bench.target(&TARGETS, "p-scale", most(scale));
    let mut rng = Rng(7);
    let round = (0..1_000_000).map(|_| {
        let p = globe.shape.point(rng.direction(), rng.next() * 1e4 - 200.);
        globe.point(globe.place(p)).distance(p)
    });
    bench.target(&TARGETS, "p-round", most(round));

    let (mut swap, mut turn_most, mut energy) = (0_f64, 0_f64, 0_f64);
    for _ in 0..1_000_000 {
        let k = (rng.next() * f64::from(globe.charts())) as u32;
        let chart = globe.chart(globe.first() + k);
        // Just over the edge.
        let a = chart.place(globe.edge(k, (rng.next() * 4.) as usize, rng.next()));
        let out = DVec2::new(a.cell[0] as f64, a.cell[1] as f64).normalize() * 0.3;
        let a = Location {
            local: [a.local[0], 300., a.local[2]],
            ..a
        }
        .translated([out.x, 0., out.y]);
        let b = globe.home(a);
        if a.chart == b.chart {
            continue;
        }
        swap = swap.max(globe.point(a).distance(globe.point(b)));
        // Only a turn about the vertical remains between the two.
        let turn = globe.axes(b).inverse() * globe.axes(a);
        let degrees = (2. * turn.y.atan2(turn.w)).to_degrees();
        // Squares look the same after a quarter turn.
        turn_most = turn_most.max(((degrees / 90. - (degrees / 90.).round()) * 90.).abs());
        let change = |v: DVec3| ((turn * v).length_squared() / v.length_squared() - 1.).abs();
        energy = most([
            energy,
            change(DVec3::new(21., -0.4, 21.4)),
            change(DVec3::new(0.3, 1.1, -0.2)),
            turn.x.hypot(turn.z),
        ]);
    }
    bench.target(&TARGETS, "p-swap", swap);
    bench.target(&TARGETS, "p-turn", turn_most);
    bench.target(&TARGETS, "f-energy", energy);
}

/// Drives once around on a great circle, knows only the chart, the cell, the
/// rest and the heading, and looks for its rut.
fn once_around(bench: &mut Bench) {
    let size = 6371e3;
    let ball = Globe::new(
        0,
        Shape {
            radius: size,
            flat: 0.,
        },
    );
    struct Car {
        at: Location,
        heading: DVec2,
        crossings: usize,
    }
    let step = |car: &mut Car, metres: f64| {
        let base = DVec2::new(car.at.cell[0] as f64, car.at.cell[1] as f64) * CELL
            + DVec2::new(car.at.local[0], car.at.local[2]);
        // Straight ahead on the ground is slightly curved on the lattice.
        let rate = |d: DVec2, t: DVec2| {
            let p = base + d;
            let k = 1. + p.length_squared() / (4. * size * size);
            let bend = p / (2. * size * size);
            (t * k, -(bend - t * bend.dot(t)))
        };
        let (o, t, h) = (DVec2::ZERO, car.heading, metres);
        let (a1, b1) = rate(o, t);
        let (a2, b2) = rate(a1 * h / 2., t + b1 * h / 2.);
        let (a3, b3) = rate(a2 * h / 2., t + b2 * h / 2.);
        let (a4, b4) = rate(a3 * h, t + b3 * h);
        let d = (a1 + 2. * a2 + 2. * a3 + a4) * h / 6.;
        car.at = car.at.translated([d.x, 0., d.y]);
        car.heading = (t + (b1 + 2. * b2 + 2. * b3 + b4) * h / 6.).normalize();
        let home = ball.home(car.at);
        if home.chart != car.at.chart {
            let ahead = ball.axes(car.at) * DVec3::new(car.heading.x, 0., car.heading.y);
            let v = ball.axes(home).inverse() * ahead;
            (car.at, car.heading) = (home, DVec2::new(v.x, v.z).normalize());
            car.crossings += 1;
        }
    };
    let start = ball.place(DVec3::new(0.55, -0.42, 0.72).normalize() * size);
    let mut car = Car {
        at: start,
        heading: DVec2::new(0.82, -0.57).normalize(),
        crossings: 0,
    };
    // Stop 20 m before the next border.
    let mut before = (car.at, car.heading);
    while car.crossings == 0 {
        before = (car.at, car.heading);
        step(&mut car, 20.);
    }
    car = Car {
        at: before.0,
        heading: before.1,
        crossings: 0,
    };
    let home = ball.point(car.at);
    let wheel = |car: &mut Car| {
        let mut cells = vec![];
        for _ in 0..2000 {
            step(car, 0.02);
            for w in -8..=8 {
                let side = DVec2::new(-car.heading.y, car.heading.x) * (f64::from(w) * 0.34 / 16.);
                let p = ball.home(car.at.translated([side.x, 0., side.y]));
                cells.push((p.chart, p.cell));
            }
        }
        cells
    };
    let mut ground: HashMap<_, f64> = HashMap::new();
    for (i, at) in wheel(&mut car).into_iter().enumerate() {
        *ground.entry(at).or_default() += 1e-3 / (1. + i as f64);
    }
    let around = TAU * size - 40.;
    let steps = (around / 5.) as usize;
    for _ in 0..steps {
        step(&mut car, 5.);
    }
    step(&mut car, around - steps as f64 * 5.);
    bench.target(&TARGETS, "p-trip", ball.point(car.at).distance(home));
    let found: HashSet<_> = wheel(&mut car)
        .into_iter()
        .filter(|at| ground.contains_key(at))
        .collect();
    bench.target(&TARGETS, "p-rut", found.len() as f64 / ground.len() as f64);
    let charts = ground.keys().map(|k| k.0).collect::<HashSet<_>>().len();
    bench
        .within("charts that hold the rut", "1", charts as f64, 2. ..=4.)
        .must();
}

fn weight(bench: &mut Bench) {
    let at = |latitude: f64| {
        let up = direction(latitude, 0.);
        let g = earth().weight(earth().shape().point(up, 0.));
        (g.length(), (g.cross(up).length() / g.length()).asin())
    };
    bench.target(&TARGETS, "g-equator", at(0.).0);
    bench.target(&TARGETS, "g-45", at(45.).0);
    bench.target(&TARGETS, "g-pole", at(90.).0);
    bench.target(
        &TARGETS,
        "g-plumb",
        most((0..=90).map(|d| at(f64::from(d)).1)),
    );
    let level = Planet::level_j2(earth().shape(), earth().gm, earth().turning.spin());
    bench
        .near(
            "bulge of the pull that makes the seas of the Earth level",
            "1",
            level,
            1.0826298e-3,
            3e-6,
        )
        .must();
}

/// Position, speed, attitude and spin.
type Motion = (DVec3, DVec3, DQuat, DVec3);

/// A powered ascent, 600 s at 240 Hz, in the frame of the ground, in the free
/// one, and in both by turns.
fn ascent(bench: &mut Bench) {
    let earth = earth();
    let globe = &earth.globe;
    let pad = globe.place(
        globe
            .shape
            .point(DVec3::new(0.5, -0.6, 0.45).normalize(), 12.),
    );
    let start = Stand::new(globe.chart(pad.chart), pad);
    // Up first, then over towards the east, in the axes of the sky at 0 s.
    let first = earth.turn(Time(0), 0.);
    let up = first * start.axes * DVec3::Y;
    let east = (earth.pole().cross(up)).normalize();
    let push = |t: f64| {
        let lean = ((t - 15.) / 400.).clamp(0., 1.) * 1.45;
        (up * lean.cos() + east * lean.sin()) * (12.5 + t * 0.02)
    };
    let mut worst = (0_f64, 0_f64);
    let dt = tick() / 4.;
    let mut fly = |ground: usize, free: usize| {
        let mut stand = start;
        let mut g = (DVec3::ZERO, DVec3::ZERO);
        let mut f = earth.to_free(first, start.origin, DVec3::ZERO);
        let mut on_ground = ground > 0;
        let mut left = if on_ground { ground } else { free };
        for i in 0..4 * ticks(600.) {
            let t = f64::from(i) * dt;
            let turn = |t: f64| earth.turn(Time(0), t);
            if left == 0 {
                if on_ground {
                    let (p, v) = (stand.out(g.0), stand.axes * g.1);
                    f = earth.to_free(turn(t), p, v);
                    let back = earth.to_ground(turn(t), f.0, f.1);
                    worst = (
                        worst.0.max(p.distance(back.0)),
                        worst.1.max(v.distance(back.1)),
                    );
                } else {
                    // A new anchor straight below, as for a landing elsewhere.
                    let (p, v) = earth.to_ground(turn(t), f.0, f.1);
                    stand = Stand::below(globe.chart(globe.place(p).chart), p);
                    g = (stand.inside(p), stand.axes.inverse() * v);
                    let back = earth.to_free(turn(t), stand.out(g.0), stand.axes * g.1);
                    worst = (
                        worst.0.max(f.0.distance(back.0)),
                        worst.1.max(f.1.distance(back.1)),
                    );
                }
                on_ground = !on_ground;
                left = if on_ground { ground } else { free };
            }
            left -= 1;
            if on_ground {
                let force = |p: DVec3, t: f64| {
                    let push = turn(t).inverse() * push(t);
                    stand.axes.inverse() * (earth.weight(stand.out(p)) + push)
                };
                // The turning ground bends every path the same way, so the
                // bend is a turn of the velocity and costs no energy.
                let bend = DQuat::from_scaled_axis(stand.axes.inverse() * earth.spin() * -dt);
                let v = bend * (g.1 + force(g.0, t) * (dt / 2.));
                let p = g.0 + v * dt;
                g = (p, bend * v + force(p, t + dt) * (dt / 2.));
            } else {
                let pull = |p: DVec3| earth.pull_with(p, earth.pole());
                let v = f.1 + (pull(f.0) + push(t)) * (dt / 2.);
                let p = f.0 + v * dt;
                f = (p, v + (pull(p) + push(t + dt)) * (dt / 2.));
            }
        }
        if on_ground {
            earth
                .to_free(earth.turn(Time(0), 600.), stand.out(g.0), stand.axes * g.1)
                .0
        } else {
            f.0
        }
    };
    let second = 4 * ticks(1.) as usize;
    let ends = [fly(0, usize::MAX), fly(usize::MAX, 0), fly(second, second)];
    let gap = most([
        ends[0].distance(ends[1]),
        ends[0].distance(ends[2]),
        ends[1].distance(ends[2]),
    ]);
    bench.target(&TARGETS, "f-jump", worst.0);
    bench.target(&TARGETS, "f-speed", worst.1);
    bench.target(&TARGETS, "f-path", gap);

    // From one stand to the next with everything a body has.
    let mut rng = Rng(5);
    let there = earth
        .to_ground(earth.turn(Time(0), 600.), ends[0], DVec3::ZERO)
        .0;
    let far = Stand::below(globe.owner_at(globe.shape.normal(there).0), there);
    let state: Motion = (
        rng.direction() * 90.,
        rng.direction() * 30.,
        DQuat::from_scaled_axis(rng.direction()),
        rng.direction(),
    );
    let (p, v, q, w) = start.hand_over(&far, state.0, state.1, state.2, state.3);
    let back = far.hand_over(&start, p, v, q, w);
    let off = most([
        state.0.distance(back.0),
        state.1.distance(back.1),
        state.2.angle_between(back.2),
        state.3.distance(back.3),
    ]);
    bench
        .within(
            "a body handed to a stand 1700 km away and back, m, m/s, rad",
            "1",
            off,
            0. ..=1e-6,
        )
        .must();
}

/// A ship leaves the ground while an impulse, a couple and some water wait for
/// it. Deliver them and then change the frame, or the other way round.
fn waiting(bench: &mut Bench) {
    let earth = earth();
    let (m, wet) = (20e3, 200.);
    let lift = DVec3::new(0.5, -0.6, 0.45).normalize();
    let (p, v, w) = (
        earth.shape().point(lift, 40.),
        DVec3::new(3., -2., 6.),
        DVec3::new(0.02, 0.05, -0.03),
    );
    let (hit, jet) = (DVec3::new(2., 1., -3.), DVec3::new(4e3, -7e3, 9e3));
    let couple = DVec3::new(800., -300., 500.);
    let (from, spray) = (DVec3::new(-1., 3., 1.5), DVec3::new(12., 5., -9.));
    let inertia = |q: DQuat, w: DVec3| q * ((q.inverse() * w) * DVec3::new(2.1e5, 1.8e5, 2.4e5));
    // Water that joins adds its share about the new common centre.
    let share = m * wet / (m + wet);
    let deliver =
        |q: DQuat, v: DVec3, w: DVec3, jet: DVec3, turn: DVec3, from: DVec3, spray: DVec3| {
            let speed = (m * v + jet + wet * spray) / (m + wet);
            (
                speed,
                inertia(q, w) + turn + share * from.cross(spray - v),
                from * wet / (m + wet),
            )
        };
    let r = earth.turn(Time(0), 4321.);
    let whole = |from: DVec3, w: DVec3| share * from.cross(w.cross(from));
    // On the ground first. Its spin leaves out the turn of the planet.
    let (v1, l1, c1) = deliver(
        DQuat::IDENTITY,
        v,
        w,
        jet,
        hit.cross(jet) + couple,
        from,
        spray,
    );
    let first = earth.to_free(r, p + c1, v1).1;
    let spin = earth.spin();
    let first_spin = r * (l1 + inertia(DQuat::IDENTITY, spin) + whole(from, spin));
    // In the free frame first: an impulse turns, a speed also gains the ground's.
    let free = earth.to_free(r, p, v).1;
    let water = earth.to_free(r, p + from, spray).1;
    let (then, then_spin, _) = deliver(
        r,
        free,
        r * (w + spin),
        r * jet,
        r * (hit.cross(jet) + couple),
        r * from,
        water,
    );
    let error = (first.distance(then) / then.length())
        .max(first_spin.distance(then_spin) / then_spin.length());
    bench.target(&TARGETS, "f-waiting", error);
}

/// Metres east of the plumb line after a fall in a vacuum.
fn freiberg(bench: &mut Bench) {
    let earth = earth();
    let up = direction(50.9, 0.);
    let turn = |t: f64| earth.turn(Time(0), t);
    let (mut p, mut v) = earth.to_free(turn(0.), earth.shape().point(up, 158.5), DVec3::ZERO);
    let pull = |p: DVec3| earth.pull_with(p, earth.pole());
    let (mut t, dt) = (0., 1e-4);
    let east = loop {
        let half = v + pull(p) * (dt / 2.);
        p += half * dt;
        v = half + pull(p) * (dt / 2.);
        t += dt;
        let q = earth.to_ground(turn(t), p, v).0;
        if earth.shape().normal(q).1 <= 0. {
            break q.y;
        }
    };
    bench.target(&TARGETS, "f-reich", east);
}

/// Two bodies 100 m apart, stepped by their distance alone, against two
/// separate exact orbits around the Earth alone.
fn bubble(bench: &mut Bench) {
    let pull = |p: DVec3| earth().pull_with(p, earth().pole());
    let far = 6795.5e3;
    let speed = (earth().gm / far).sqrt();
    let (a, v) = (
        DVec3::new(far, 0., 0.),
        DVec3::new(0., speed * 0.62, speed * 0.785),
    );
    let (mut d, mut w) = (DVec3::new(60., 64., -48.), DVec3::new(0.05, -0.08, 0.03));
    let rate = |_: f64, y: &[f64; 6]| {
        let g = pull(DVec3::from_slice(y));
        [y[3], y[4], y[5], g.x, g.y, g.z]
    };
    let scale = |_: &[f64; 6]| [1e-7, 1e-7, 1e-7, 1e-10, 1e-10, 1e-10];
    let end = 5574.;
    let main = Ode::new(0., [a.x, a.y, a.z, v.x, v.y, v.z], 10.).record(&rate, &scale, end);
    let (b, u) = (a + d, v + w);
    let mut other = Ode::new(0., [b.x, b.y, b.z, u.x, u.y, u.z], 10.);
    other.run(&rate, &scale, end);
    let centre = |t: f64| DVec3::from_slice(&read(&main, t));
    let dt = tick() / 4.;
    let mut c = centre(0.);
    for i in 0..(end / dt) as usize {
        let half = w + (pull(c + d) - pull(c)) * (dt / 2.);
        d += half * dt;
        c = centre((i + 1) as f64 * dt);
        w = half + (pull(c + d) - pull(c)) * (dt / 2.);
    }
    bench.target(
        &TARGETS,
        "f-bubble",
        (c + d).distance(DVec3::from_slice(&other.y)),
    );
}

/// A satellite around the Earth alone, in axes with the pole as Z.
#[expect(
    clippy::type_complexity,
    reason = "returns ODE with rate and scale closures"
)]
fn alone(
    y: [f64; 6],
    exact: f64,
) -> (
    Ode<6>,
    impl Fn(f64, &[f64; 6]) -> [f64; 6],
    impl Fn(&[f64; 6]) -> [f64; 6],
) {
    let rate = |_: f64, y: &[f64; 6]| {
        let a = earth().pull(DVec3::from_slice(y));
        [y[3], y[4], y[5], a.x, a.y, a.z]
    };
    let scale = move |y: &[f64; 6]| {
        let [r, v] = [0, 3].map(|i| DVec3::from_slice(&y[i..]).length() * exact);
        [r, r, r, v, v, v]
    };
    (Ode::new(0., y, 30.), rate, scale)
}
/// Minutes between ascending nodes and degrees per day the plane turns, for a
/// satellite whose semi-major axis averages `mean`.
fn plane(mean: f64, tilt: f64, round: f64) -> (f64, f64) {
    let gm = earth().gm;
    let begin = |a: f64| -> [f64; 6] {
        let (s, c) = tilt.to_radians().sin_cos();
        let r = a * (1. - round);
        let v = (gm * (2. / r - 1. / a)).sqrt();
        [r, 0., 0., 0., v * c, v * s]
    };
    let fly = |a: f64, end: f64| {
        let (mut ode, rate, scale) = alone(begin(a), 1e-12);
        ode.record(&rate, &scale, end)
    };
    let turn = TAU * (mean.powi(3) / gm).sqrt();
    let axis = |y: [f64; 6]| {
        1. / (2. / DVec3::from_slice(&y).length()
            - DVec3::from_slice(&y[3..]).length_squared() / gm)
    };
    let average = |a: f64| {
        let path = fly(a, turn * 10.);
        (0..4000)
            .map(|i| axis(read(&path, f64::from(i) / 4000. * turn * 10.)))
            .sum::<f64>()
            / 4000.
    };
    let mut a = mean;
    for _ in 0..4 {
        a += mean - average(a);
    }
    let mut nodes = vec![];
    for s in fly(a, 10. * DAY) {
        if s.at(s.t)[2] < 0. && s.at(s.end())[2] >= 0. {
            let (mut lo, mut hi) = (s.t, s.end());
            for _ in 0..60 {
                let mid = (lo + hi) / 2.;
                if s.at(mid)[2] < 0. {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            let y = s.at(lo);
            nodes.push((lo, y[1].atan2(y[0])));
        }
    }
    let ((t0, a0), (t1, a1)) = (nodes[0], nodes[nodes.len() - 1]);
    (
        (t1 - t0) / (nodes.len() - 1) as f64 / 60.,
        (a1 - a0).to_degrees() / (t1 - t0) * DAY,
    )
}
fn satellites(bench: &mut Bench) {
    let (period, node) = plane(6795.53e3, 51.6326, 0.00069);
    bench.target(&TARGETS, "o-iss-period", period);
    bench.target(&TARGETS, "o-iss-node", node);
    bench.target(
        &TARGETS,
        "o-lageos1",
        plane(12270.01e3, 109.8387, 0.00445).1,
    );
    bench.target(&TARGETS, "o-lageos2", plane(12162.07e3, 52.6378, 0.01384).1);
}

fn low_orbit() -> Free {
    let (s, c) = 51.6326_f64.to_radians().sin_cos();
    let v = (earth().gm / 6795.53e3).sqrt();
    let turn = DQuat::from_rotation_arc(DVec3::Z, earth().pole());
    Free {
        about: EARTH,
        p: turn * DVec3::X * 6795.53e3,
        v: turn * DVec3::new(0., v * c, v * s),
    }
}

fn ten_years(bench: &mut Bench) {
    let begin = low_orbit();
    let y = [
        begin.p.x, begin.p.y, begin.p.z, begin.v.x, begin.v.y, begin.v.z,
    ];
    let energy = |y: &[f64; 6]| {
        let (p, v, e) = (DVec3::from_slice(y), DVec3::from_slice(&y[3..]), earth());
        let (r, s) = (p.length(), p.z / p.length());
        // With the bulge, which is part of the energy that a coast keeps.
        0.5 * v.length_squared()
            - e.gm / r * (1. - e.j2 * (e.shape().radius / r).powi(2) * (1.5 * s * s - 0.5))
    };
    let (mut ode, rate, scale) = alone(y, 1e-11);
    ode.run(&rate, &scale, 3652.5 * DAY);
    bench.target(
        &TARGETS,
        "o-leo-years",
        2. * 6795.53e3_f64.powi(2) * (energy(&ode.y) - energy(&y)) / earth().gm,
    );

    // Asked for a frame at a time by a slow clock, and in one go by a fast one,
    // with the pull of the Sun and all planets.
    let sky = SKY.clone();
    let mut slow = Course::new(sky.clone(), Time(0), begin);
    let mut sum = 0.;
    for i in 0..200_000 {
        slow.reach(f64::from(i) * tick());
        sum += slow.at(f64::from(i) * tick()).p.x;
    }
    black_box(sum);
    slow.reach(DAY);
    let mut fast = Course::new(sky, Time(0), begin);
    fast.reach(10. * DAY);
    bench.target(&TARGETS, "o-warp", slow.at(DAY).p.distance(fast.at(DAY).p));
    fast.reach(365. * DAY);
    let orbit = Orbit::of(&SKY, fast.at(365. * DAY));
    bench
        .near(
            "height of that orbit after a year, over that at the start",
            "1",
            orbit.axis / 6795.53e3,
            1.,
            2e-3,
        )
        .must();
}

fn moon(bench: &mut Bench) {
    // The Moon 27, 365 and 1826 days later, km.
    const LATER: [(&str, i64, [f64; 3]); 3] = [
        (
            "o-moon-27d",
            27,
            [
                1.749039464374412e5,
                2.820604178117961e5,
                1.583036078592402e5,
            ],
        ),
        (
            "o-moon-1y",
            365,
            [
                -3.558664989671228e5,
                -1.343756267695283e5,
                -9.25790037979722e4,
            ],
        ),
        (
            "o-moon-5y",
            1826,
            [3.782123650831482e5, 8.146549668290779e4, 6.5848671682908e4],
        ),
    ];
    let sky = Sky::solar();
    for (id, day, km) in LATER {
        let p = sky.path(MOON, Time(day * 86400 * Time::SECOND), 0.).0;
        bench.target(&TARGETS, id, p.distance(DVec3::from_array(km) * 1e3) / 1e3);
    }
    let path = sky.integrate(&mut sky.beginning(), 730. * DAY);
    let at = |t: f64| Time(0).after(t);
    let mut rng = Rng(3);
    let gap = (0..20_000).map(|_| at(rng.next() * 730. * DAY)).map(|t| {
        sky.path(MOON, t, 0.)
            .0
            .distance(sky.read_state(&read(&path, t.seconds()), MOON))
    });
    bench.target(&TARGETS, "o-store", most(gap));
}

fn nodes(bench: &mut Bench) {
    let end = 18.6 * 365.25 * DAY;
    let path = SKY.integrate(&mut SKY.beginning(), end);
    let moon = |t: f64| SKY.read_state(&read(&path, t), MOON);
    // Mean motion from the angle in the mean orbit plane, a full turn of the
    // nodes long so that the tilt averages out.
    let ends = |s: &Segment<60>| moon(s.t).cross(moon(s.end()));
    let pole = path.iter().map(ends).sum::<DVec3>().normalize();
    let x = pole.any_orthonormal_vector();
    let z = pole.cross(x);
    let (mut angle, mut last) = (0_f64, None::<f64>);
    let (mut near, mut far, mut seen) = (vec![], vec![], [0_f64; 3]);
    let (mut t, mut times) = (0., vec![]);
    while t < end {
        let m = moon(t);
        let a = m.dot(z).atan2(m.dot(x));
        if let Some(b) = last {
            angle += (a - b + TAU * 1.5).rem_euclid(TAU) - TAU / 2.;
        }
        last = Some(a);
        times.push((t, angle));
        seen = [seen[1], seen[2], m.length()];
        if seen[0] > 0. && seen[1] < seen[0] && seen[1] < seen[2] {
            near.push(seen[1] / 1e3);
        }
        if seen[0] > 0. && seen[1] > seen[0] && seen[1] > seen[2] {
            far.push(seen[1] / 1e3);
        }
        t += 7200.;
    }
    // The slope of a straight line through all angles.
    let n = times.len() as f64;
    let (mt, ma) = times
        .iter()
        .fold((0., 0.), |s, p| (s.0 + p.0 / n, s.1 + p.1 / n));
    let (top, base) = times.iter().fold((0., 0.), |s, p| {
        (s.0 + (p.0 - mt) * (p.1 - ma), s.1 + (p.0 - mt).powi(2))
    });
    bench.target(&TARGETS, "o-moon-month", TAU / (top / base) / DAY);
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    bench.target(&TARGETS, "o-moon-perigee", mean(&near));
    bench.target(&TARGETS, "o-moon-apogee", mean(&far));
}

fn century(bench: &mut Bench) {
    let gm: Vec<f64> = SKY.planets().iter().map(|p| p.gm).collect();
    let energy = |y: &[f64; 60]| {
        let mut e = 0.;
        for i in 0..gm.len() {
            e += 0.5 * gm[i] * DVec3::from_slice(&y[30 + 3 * i..]).length_squared();
            for j in 0..i {
                e -= gm[i] * gm[j]
                    / DVec3::from_slice(&y[3 * i..]).distance(DVec3::from_slice(&y[3 * j..]));
            }
        }
        e
    };
    let mut ode = SKY.beginning();
    let start = energy(&ode.y);
    let mut worst = 0_f64;
    for year in 1..=100 {
        SKY.integrate(&mut ode, f64::from(year) * 365.25 * DAY);
        worst = worst.max((energy(&ode.y) / start - 1.).abs());
    }
    bench.target(&TARGETS, "o-sys-years", worst);
}

/// Apollo 11 after its injection burn: Moon and Sun from Horizons for
/// 1969-07-16 16:22:52.78 TDB, the craft from Apollo by the Numbers, turned
/// into J2000 axes.
fn apollo(bench: &mut Bench) {
    const CRAFT: [f64; 6] = [
        6369.667551e3,
        1759.599048e3,
        1175.250825e3,
        -2065.82848,
        9094.66025,
        5513.75915,
    ];
    const LUNA: [f64; 6] = [
        -2.960223735276954e8,
        2.427472189658142e8,
        1.280891933666873e8,
        -6.470840088473641e2,
        -6.397561276539432e2,
        -3.550194402881098e2,
    ];
    const SUN: [f64; 6] = [
        -6.273354534704295e10,
        1.270720847141747e11,
        5.510260110321841e10,
        -2.665755553601443e4,
        -1.11828015877369e4,
        -4.850326222689764e3,
    ];
    // The sky of that day: Sun, Earth and Moon.
    let state = |y: &[f64; 6]| (DVec3::from_slice(y), DVec3::from_slice(&y[3..]));
    let start = |parent, y: [f64; 6]| oxel_space::Start {
        parent,
        position: state(&y).0,
        velocity: state(&y).1,
    };
    let bare = |i: usize| Planet {
        air: None,
        ..SKY.planet(i).clone()
    };
    let sky = Arc::new(Sky::new(vec![
        (bare(0), start(None, SUN)),
        (bare(EARTH), start(Some(0), [0.; 6])),
        (bare(MOON), start(Some(1), LUNA)),
    ]));
    let (earth, luna) = (1, 2);
    let gm = sky.planet(luna).gm;
    let fly = |extra: f64| {
        let (p, v) = state(&CRAFT);
        let mut course = Course::new(
            sky.clone(),
            Time(0),
            Free {
                about: earth,
                p,
                v: v * (1. + extra / v.length()),
            },
        );
        course.reach(3.6 * DAY);
        // From the Moon, whatever it is counted from.
        let from_moon = |t: f64| {
            let s = course.at(t);
            let (p, v) = sky.between(s.about, luna, Time(0), t);
            (s.p - p, s.v - v, s.about)
        };
        let (mut lo, mut hi) = (2. * DAY, course.known().min(3.6 * DAY));
        for _ in 0..60 {
            let mid = (lo + hi) / 2.;
            let (r, v, _) = from_moon(mid);
            if r.dot(v) < 0. { lo = mid } else { hi = mid }
        }
        let (r, v, about) = from_moon(lo);
        (
            r.length() / 1e3 - 1738.,
            lo,
            0.5 * v.length_squared() - gm / r.length(),
            about,
        )
    };
    let (mut a, mut b) = (0., 1.);
    let (mut fa, mut fb) = (fly(0.).0 - 1659.9, fly(1.).0 - 1659.9);
    for _ in 0..12 {
        if fb == fa || fb.abs() < 1e-6 {
            break;
        }
        let c = b - fb * (b - a) / (fb - fa);
        (a, fa, b, fb) = (b, fb, c, fly(c).0 - 1659.9);
    }
    let (_, t, energy, about) = fly(b);
    bench.target(&TARGETS, "o-apollo-speed", b);
    bench.target(
        &TARGETS,
        "o-apollo-time",
        2. + (50. * 60. + 13.03 + t) / 3600.,
    );
    bench
        .within(
            "planet that the craft is counted from when it arrives, the Moon is 2",
            "1",
            about as f64,
            2. ..=2.,
        )
        .must();
    let r = (1738. + 113.9) * 1e3;
    let (high, low) = (1738. + 314.3, 1738. + 111.1);
    let arrive = (2. * (energy + gm / r)).sqrt();
    let stay = (gm * (2. / r - 2. / ((high + low) * 1e3))).sqrt();
    bench.target(&TARGETS, "o-apollo-loi", arrive - stay);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Targets in `crates/oxel-space/data/expected.json` that no rig reads yet, by prefix.
    const LATER: [(&str, &str); 9] = [
        (
            "o-store-time",
            "times on a clock belong in a benchmark of their own",
        ),
        ("p-seam-", "no validation rig tests patch borders yet"),
        ("p-shore-", "no validation rig tests patch shorelines yet"),
        ("p-corner-", "no validation rig tests cube-corner seams yet"),
        ("p-sand-", "no validation rig tests sand across patches yet"),
        (
            "v-",
            "renderer precision targets live outside headless rigs",
        ),
        ("s-left", "no station-keeping rig yet"),
        ("s-dock", "no orbital docking rig yet"),
        ("w-", "lunar walking is tested separately in person/moon"),
    ];

    #[test]
    fn every_target_is_read_or_waits_for_a_reason() {
        let space = include_str!("space.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap_or("");
        let rigs = [space, include_str!("ship.rs")].concat();
        for id in TARGETS.ids() {
            let read = rigs.contains(&format!("\"{id}\""));
            let later = LATER.iter().any(|(prefix, _)| id.starts_with(prefix));
            assert!(read != later, "{id} is read: {read}, and later: {later}");
        }
    }
}
