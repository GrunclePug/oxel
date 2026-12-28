//! Which number a texel should hold its weight in.
//!
//! `cargo run --release -p oxel-coat --example formats`
//!
//! Every format goes through the same three trials against `f64`: dust that falls on
//! thick mud a little at a time, a film of water that runs around a closed ring, and
//! drops that land on one texel in another order, as they do on many processors.
use oxel_coat::STEP;

/// kg/m² there and back. `dice` from 0 to 1 decides about what lies between two steps.
struct Format {
    name: &'static str,
    bytes: usize,
    keep: fn(f64, f64) -> f64,
}
/// Keep so many bits of a number behind its first one, as a float of that size does.
fn float(v: f64, bits: i32) -> f64 {
    if v == 0. {
        return 0.;
    }
    let step = 2f64.powi(v.abs().log2().floor() as i32 - bits);
    (v / step).round() * step
}
const FULL: f64 = STEP * 16_777_216.;
const FORMATS: [Format; 5] = [
    Format {
        name: "16-bit float",
        bytes: 2,
        keep: |v, _| float(v, 10),
    },
    Format {
        name: "16-bit whole",
        bytes: 2,
        keep: |v, dice| (v / (FULL / 65_536.) + dice).floor() * (FULL / 65_536.),
    },
    Format {
        name: "16-bit root",
        bytes: 2,
        keep: |v, dice| {
            ((v / FULL).sqrt() * 65_535. + dice).floor().powi(2) * (FULL / 65_535f64.powi(2))
        },
    },
    Format {
        name: "24-bit whole",
        bytes: 3,
        keep: |v, dice| (v / STEP + dice).floor() * STEP,
    },
    Format {
        name: "32-bit float",
        bytes: 4,
        keep: |v, _| float(v, 23),
    },
];

/// Dice that are the same every time.
struct Dice(u64);
impl Dice {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f64 / 16_777_216.
    }
}

/// 200 g/m² of dust in ten thousand parts on 10 kg/m² of mud. Returns how much of it
/// is there in the end.
fn dust(f: &Format) -> f64 {
    let mut dice = Dice(1);
    let mut mud = (f.keep)(10., 0.5);
    let before = mud;
    for _ in 0..10_000 {
        // What falls is rounded, and so is the sum.
        let part = (f.keep)(2e-5, dice.next());
        mud = (f.keep)(mud + part, 0.5);
    }
    (mud - before) / 0.2
}

/// A film that runs around a ring of 256 texels for a minute, thick ones faster.
/// Returns the change of the total and the error of the film against `f64`, both as
/// shares.
fn ring(f: &Format) -> [f64; 2] {
    let start: Vec<f64> = (0..256).map(|i| if i < 64 { 0.25 } else { 0.02 }).collect();
    let mut dice = Dice(2);
    let mut run = |keep: &dyn Fn(f64, f64) -> f64| {
        let mut film: Vec<f64> = start.iter().map(|v| keep(*v, 0.5)).collect();
        let before: f64 = film.iter().sum();
        for _ in 0..3600 {
            let flows: Vec<f64> = film
                .iter()
                .map(|h| keep(h * (2800. * h * h / 60. / 0.01).min(0.5), dice.next()))
                .collect();
            for i in 0..256 {
                // One side loses what the other gains, each in its own number.
                film[i] = keep(film[i] - flows[i], 0.5);
                film[(i + 1) % 256] = keep(film[(i + 1) % 256] + flows[i], 0.5);
            }
        }
        let after: f64 = film.iter().sum();
        (film, after / before - 1.)
    };
    let (exact, _) = run(&|v, _| v);
    let (film, drift) = run(&f.keep);
    let off: f64 = film.iter().zip(&exact).map(|(a, b)| (a - b).abs()).sum();
    [drift, off / exact.iter().sum::<f64>()]
}

/// A thousand drops on one texel, there and back in order. Whether both sums agree in
/// every bit.
fn orders(f: &Format) -> bool {
    let mut dice = Dice(3);
    let drops: Vec<f64> = (0..1000)
        .map(|_| (f.keep)(0.02 * dice.next(), 0.5))
        .collect();
    let sum = |a: f64, b: &f64| (f.keep)(a + b, 0.5);
    drops.iter().fold(0., sum) == drops.iter().rev().fold(0., sum)
}

fn main() {
    println!(
        "| Format | Bytes | Dust that stays | Change of the total | Error of the film | Any order |"
    );
    println!("| --- | --- | --- | --- | --- | --- |");
    for f in &FORMATS {
        let [drift, off] = ring(f);
        println!(
            "| {} | {} | {:.1} % | {drift:.1e} | {:.2} % | {} |",
            f.name,
            f.bytes,
            100. * dust(f),
            100. * off,
            if orders(f) { "yes" } else { "no" },
        );
    }
}
