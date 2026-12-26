//! What any body leaves on the water that it moves over: a push of a known shape goes
//! along at a steady speed, with a square of its own and the water of the world around
//! it, as a boat has them. Theory gives all of its waves at once, from the first moment.
use crate::{Bench, Rig};
use glam::{DVec2, DVec3};
use num_complex::Complex64;
use oxel_boat::waves::Patch;
use oxel_ground::swell::{CELLS, Swell, Waves};
use oxel_systems::Location;
use rayon::prelude::*;
use rustfft::FftPlanner;
use std::f64::consts::PI;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "wake/waves-of-a-push",
        "Kelvin 1887; Havelock 1908, Proc. R. Soc. A 81, 398",
        waves,
    )
    .slow(),
    Rig::new(
        "wake/where-they-are-highest",
        "Darmon, Benzaquen and Raphael 2014, J. Fluid Mech. 738, R3, eq. 4.11 and fig. 2",
        highest,
    )
    .slow(),
    Rig::new(
        "wake/two-that-cross",
        "low waves add up, Airy 1845",
        crossing,
    )
    .slow(),
    Rig::new(
        "wake/any-step",
        "the step length may not change the waves",
        steps,
    )
    .slow(),
];

const G: f64 = 9.81;
const RHO: f64 = 1000.;
/// Size of the push in m: its pressure falls off as exp(-(pi r / b)^2), as in Darmon.
const B: f64 = 4.;
/// How deep it presses the water down in its middle once that rests, m.
const SINKS: f64 = 0.3;
const DEEP: f64 = 60.;

/// A push that starts at time 0 and goes along one line, m/s.
#[derive(Clone, Copy)]
struct Push {
    from: DVec2,
    speed: DVec2,
}
impl Push {
    fn at(&self, time: f64) -> DVec2 {
        self.from + self.speed * time
    }
    /// How fast it is for its size, U / sqrt(g b).
    fn along(froude: f64) -> Self {
        Self {
            from: DVec2::ZERO,
            speed: DVec2::new(froude * (G * B).sqrt(), 0.),
        }
    }
}

/// The water of the engine: the world and the square of each push.
struct Lake {
    world: Swell,
    squares: Vec<Patch>,
}
impl Lake {
    /// After `time` seconds in steps of `h`.
    fn after(pushes: &[Push], time: f64, h: f64) -> Self {
        let place = |p: DVec2| DVec3::new(p.x, 0., p.y);
        let squares = pushes
            .iter()
            .map(|p| Patch::new(64, CELLS[0], place(p.from)))
            .collect();
        let mut lake = Self {
            world: Swell::default(),
            squares,
        };
        let ticks = (time / h).round() as usize;
        for k in 0..ticks {
            let now = k as f64 * h;
            for (push, square) in pushes.iter().zip(&mut lake.squares) {
                if lake.world.open() {
                    square.share(&mut lake.world, 0, [0; 2], place(push.at(now)));
                }
                // Strips across it, each with its load in newtons.
                let middle = place(push.at(now + 0.5 * h));
                let (strips, wide) = (24, 0.05 * B);
                for i in 0..strips * strips {
                    let off = DVec2::new((i % strips) as f64, (i / strips) as f64)
                        - 0.5 * (strips - 1) as f64;
                    let off = off * wide;
                    let sinks = SINKS * (-(PI / B).powi(2) * off.length_squared()).exp();
                    square.press(
                        middle + place(off),
                        DVec3::X * 0.5 * wide,
                        [RHO * G * sinks * wide * wide, 0.],
                    );
                }
                square.follow(place(push.at(now + h)), DVec3::ZERO, h, DEEP);
            }
            lake.world.follow(h, &|_| DEEP);
        }
        lake
    }
    fn height(&self, at: DVec2) -> f64 {
        let place = Location::default().translated([at.x, 0., at.y]);
        self.world.at(place).height
            + self
                .squares
                .iter()
                .map(|s| s.surface(at.x, at.y))
                .sum::<f64>()
    }
}

/// The same water by theory. Every wave is a swing that the push drives in its own beat.
struct Theory {
    heights: Vec<f64>,
}
impl Theory {
    const SIDE: usize = 2048;
    fn after(push: Push, time: f64) -> Self {
        let n = Self::SIDE;
        let wide = n as f64 * CELLS[0];
        let area = PI * (B / PI).powi(2);
        let side = |i: usize| if i <= n / 2 { i as f64 } else { i as f64 - n as f64 } * 2. * PI / wide;
        let wave = |i: usize| {
            let k = DVec2::new(side(i % n), side(i / n));
            let long = k.length();
            if long == 0. {
                return Complex64::default();
            }
            let sinks =
                SINKS * area * (-(long * B / (2. * PI)).powi(2)).exp() / (CELLS[0] * CELLS[0]);
            let own = (G * long * (long * DEEP).tanh()).sqrt();
            // Beside the few waves that are driven just in their own beat.
            let beat = k.dot(push.speed) + 1e-7;
            let swing = Complex64::cis(-beat * time) - (own * time).cos()
                + Complex64::i() * (beat / own) * (own * time).sin();
            swing
                * Complex64::cis(-k.dot(push.from))
                * (-sinks * own * own / (own * own - beat * beat))
        };
        let mut waves: Vec<Complex64> = (0..n * n).into_par_iter().map(wave).collect();
        let fft = FftPlanner::new().plan_fft_inverse(n);
        for _ in 0..2 {
            waves
                .par_chunks_exact_mut(n)
                .for_each(|row| fft.process(row));
            waves = (0..n * n)
                .into_par_iter()
                .map(|i| waves[i % n * n + i / n])
                .collect();
        }
        Self {
            heights: waves.iter().map(|w| w.re / (n * n) as f64).collect(),
        }
    }
    /// On the lattice of the cells, their corners.
    fn at(&self, [x, z]: [i64; 2]) -> f64 {
        let n = Self::SIDE as i64;
        self.heights[(z.rem_euclid(n) * n + x.rem_euclid(n)) as usize]
    }
}

/// Places behind a push that goes along x, from one distance to another and as far to
/// the sides as its waves go.
fn behind(end: DVec2, from: f64, to: f64) -> impl Iterator<Item = [i64; 2]> {
    let cell = |v: f64| (v / CELLS[0]).round() as i64;
    (cell(end.x - to)..cell(end.x - from))
        .step_by(2)
        .flat_map(move |x| {
            let wide = 0.45 * (end.x - x as f64 * CELLS[0]);
            (cell(end.y - wide)..=cell(end.y + wide))
                .step_by(2)
                .map(move |z| [x, z])
        })
}
fn place(cell: [i64; 2]) -> DVec2 {
    DVec2::new(cell[0] as f64, cell[1] as f64) * CELLS[0]
}
/// Size of the waves over those they should be, and what is left of the difference.
fn compare(
    got: impl Fn([i64; 2]) -> f64,
    real: impl Fn([i64; 2]) -> f64,
    places: impl Iterator<Item = [i64; 2]>,
) -> [f64; 2] {
    let [mut ours, mut theirs, mut off] = [0f64; 3];
    for p in places {
        let (a, b) = (got(p), real(p));
        ours += a * a;
        theirs += b * b;
        off += (a - b) * (a - b);
    }
    [(ours / theirs).sqrt(), (off / theirs).sqrt()]
}

/// Seconds until its wake is this long.
fn until(push: Push, long: f64) -> f64 {
    (long / push.speed.x * 60.).round() / 60.
}

fn waves(bench: &mut Bench) {
    // Slow as a boat that pushes its water aside, and fast as one that planes. The waves
    // of the slow one follow it at half its speed, so they reach half as far.
    let bands = [
        (0.5, vec![[15., 60.], [60., 100.]]),
        (2., vec![[15., 60.], [60., 120.], [120., 200.]]),
    ];
    let runs: Vec<_> = bands
        .into_par_iter()
        .map(|(froude, bands)| {
            let push = Push::along(froude);
            let time = until(push, 210.);
            let (lake, real) = (
                Lake::after(&[push], time, 1. / 60.),
                Theory::after(push, time),
            );
            let far = |[from, to]: [f64; 2]| {
                (
                    from,
                    to,
                    compare(
                        |p| lake.height(place(p)),
                        |p| real.at(p),
                        behind(push.at(time), from, to),
                    ),
                )
            };
            (froude, bands.into_iter().map(far).collect::<Vec<_>>())
        })
        .collect();
    for (froude, bands) in runs {
        for (from, to, [size, off]) in bands {
            bench.near(&format!("height of the waves {from} to {to} m behind it over that by theory, Froude number {froude}"), "1", size, 1., 0.05).must();
            bench
                .within(
                    &format!("what they miss of them, Froude number {froude}, {from} to {to} m"),
                    "1",
                    off,
                    0. ..=0.2,
                )
                .must();
        }
    }
}

/// Angle from the track at which the waves are highest, degrees.
fn angle(push: Push, time: f64, from: f64, step: f64, height: impl Fn(DVec2) -> f64) -> f64 {
    let end = push.at(time);
    // Highest one on each ray over a stretch that holds some waves of any kind.
    let ray = |degrees: f64| {
        let along = DVec2::from_angle(PI - degrees.to_radians());
        (0..400)
            .map(|i| {
                let r = from + step * f64::from(i);
                height(end + along * r) * r.sqrt()
            })
            .fold(0f64, |m, h| m.max(h.abs()))
    };
    (0..250)
        .map(|i| 0.1 * f64::from(i))
        .map(|d| (d, ray(d)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .expect("there are 250 rays")
        .0
}
fn highest(bench: &mut Bench) {
    // Below 0.7 the crests are highest where they end, which is Kelvin's angle, and for
    // very fast ones the paper has a formula for just this push. In between the whole
    // theory has to say it.
    let kelvin = (1f64 / 3.).asin().to_degrees();
    let mach = (1. / (40f64.powf(0.25) * PI.sqrt() * 3.)).to_degrees();
    let runs: Vec<_> = [
        (0.5, Some(kelvin), 1.5),
        (2., None, 0.4),
        (3., Some(mach), 0.4),
    ]
    .into_par_iter()
    .map(|(froude, real, spread)| {
        let push = Push::along(froude);
        let time = until(push, 210.);
        let lake = Lake::after(&[push], time, 1. / 60.);
        let theory = Theory::after(push, time);
        let round = |v: f64| (v / CELLS[0]).round() as i64;
        // At Fr = 0.5 the group speed is U/2, so after 210 m the steady wake ends near 105 m.
        let (from, step) = if froude < 1. { (50., 0.1) } else { (110., 0.2) };
        let real = real.unwrap_or_else(|| {
            angle(push, time, from, step, |at| {
                theory.at([round(at.x), round(at.y)])
            })
        });
        (
            froude,
            real,
            spread,
            angle(push, time, from, step, |at| lake.height(at)),
        )
    })
    .collect();
    for (froude, real, spread, got) in runs {
        bench.near(
            &format!("angle of the highest waves from the track, Froude number {froude}"),
            "degrees",
            got,
            real,
            spread,
        );
    }
}

fn crossing(bench: &mut Bench) {
    // The second goes over the wake of the first, square to it and 60 m from its start.
    let first = Push {
        from: DVec2::ZERO,
        speed: DVec2::new(8., 0.),
    };
    let second = Push {
        from: DVec2::new(60., -70.),
        speed: DVec2::new(0., 8.),
    };
    let time = 16.;
    let runs: Vec<Lake> = [vec![first, second], vec![first], vec![second]]
        .into_par_iter()
        .map(|p| Lake::after(&p, time, 1. / 60.))
        .collect();
    let square = |x: [i64; 2], z: [i64; 2]| {
        (x[0]..x[1])
            .step_by(2)
            .flat_map(move |x| (z[0]..z[1]).step_by(2).map(move |z| [x, z]))
    };
    let cell = |v: f64| (v / CELLS[0]).round() as i64;
    for (what, x, z) in [
        ("where they cross", [35., 85.], [-25., 25.]),
        ("beyond, where they have parted", [85., 110.], [-20., 20.]),
    ] {
        let places = square(x.map(cell), z.map(cell));
        let sum = |p| runs[1].height(place(p)) + runs[2].height(place(p));
        let [size, off] = compare(|p| runs[0].height(place(p)), sum, places);
        bench
            .near(
                &format!("height of the waves of both over the sum of each alone, {what}"),
                "1",
                size,
                1.,
                0.03,
            )
            .must();
        bench
            .within(
                &format!("what the sum misses of them, {what}"),
                "1",
                off,
                0. ..=0.05,
            )
            .must();
    }
}

fn steps(bench: &mut Bench) {
    let push = Push::along(1.);
    let time = until(push, 120.);
    let rates = [60., 15., 30., 240.];
    let runs: Vec<Lake> = rates
        .into_par_iter()
        .map(|rate| Lake::after(&[push], time, 1. / rate))
        .collect();
    for (rate, run) in rates.into_iter().zip(&runs).skip(1) {
        let [size, off] = compare(
            |p| run.height(place(p)),
            |p| runs[0].height(place(p)),
            behind(push.at(time), 15., 110.),
        );
        bench
            .near(
                &format!("height of the waves at {rate} steps a second over those at 60"),
                "1",
                size,
                1.,
                0.03,
            )
            .must();
        bench
            .within(
                &format!("what they miss of them at {rate} steps a second"),
                "1",
                off,
                0. ..=0.1,
            )
            .must();
    }
}
