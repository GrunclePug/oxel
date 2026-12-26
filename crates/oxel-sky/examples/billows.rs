//! Lets clouds grow in some weather, and says what they are like and how long they take.
//!
//! ```sh
//! cargo run --release -p oxel-sky --example billows -- to=target/billows
//! cargo run --release -p oxel-sky --example billows -- cover=0.4 + cover=0.4 "small heaps=900"
//! ```
//!
//! `+` goes on to other weather. Each word sets one thing: `kind` one of `fair`, `half`,
//! `grey`, `rain` and `showers`, then `cover`, `rain` in mm/h, `showers`, `t`, `base`,
//! `sunlight` and `firm` for the weather, `side`, `cell`, `minutes` and `threads` for the
//! run, or any parameter of [`Habit`] by its name. With `to` it leaves pictures there, as
//! grey PGM files: from above, and cut through. Without a kind come all five.
use oxel_sky::billows::{Billows, DROPS, Flock, Habit, Order, Shape};
use oxel_systems::params::{self, Tuned, Value};
use std::{fs, path::Path, time::Instant};

struct Try {
    name: String,
    order: Order,
    habit: Tuned<Habit>,
    shape: Shape,
    minutes: usize,
    threads: usize,
    to: Option<String>,
}

fn kind(name: &str) -> Order {
    let fair = Order::default();
    let rains = |mm: f64, showers: f64| Order {
        rain: mm / 3600.,
        showers,
        ..fair
    };
    match name {
        "fair" => fair,
        "half" => Order { cover: 0.5, ..fair },
        "grey" => Order {
            cover: 1.,
            sunlight: 150.,
            ..fair
        },
        "rain" => Order {
            cover: 1.,
            sunlight: 60.,
            ..rains(4., 0.)
        },
        "showers" => Order {
            cover: 0.5,
            firm: 0.002,
            ..rains(6., 1.)
        },
        other => panic!("no kind of weather is called {other}"),
    }
}

fn main() -> std::io::Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let (mut shared, mut tries) = (Vec::new(), Vec::new());
    for (i, words) in words.split(|w| w == "+").enumerate() {
        // What stands before the first `+` without a kind goes for all.
        if i == 0 && !words.iter().any(|w| w.starts_with("kind=")) {
            shared = words.to_vec();
        } else {
            tries.push(words.to_vec());
        }
    }
    if tries.is_empty() {
        tries = ["fair", "half", "grey", "rain", "showers"]
            .map(|k| vec![format!("kind={k}")])
            .to_vec();
    }
    for own in tries {
        let mut all = shared.clone();
        all.extend(own);
        run(&read(&all))?;
    }
    Ok(())
}

fn read(words: &[String]) -> Try {
    let mut it = Try {
        name: words.join(" "),
        order: Order::default(),
        habit: Tuned::new(Habit::default()),
        shape: Shape::default(),
        minutes: 30,
        threads: 4,
        to: None,
    };
    let wide = it.shape.width();
    // The kind first, and the rest changes it.
    let mut words: Vec<_> = words
        .iter()
        .map(|w| w.split_once('=').expect("name=value"))
        .collect();
    words.sort_by_key(|(name, _)| *name != "kind");
    for (name, value) in words {
        let x = || value.parse::<f64>().expect("a number");
        match name {
            "kind" => it.order = kind(value),
            "to" => it.to = Some(value.into()),
            "cover" => it.order.cover = x(),
            "rain" => it.order.rain = x() / 3600.,
            "showers" => it.order.showers = x(),
            "t" => it.order.t = x(),
            "base" => it.order.base = x(),
            "sunlight" => it.order.sunlight = x(),
            "firm" => it.order.firm = x(),
            "side" => {
                it.shape.side = x() as usize;
                it.shape.cell = wide / x();
            }
            "cell" => it.shape.cell = x(),
            "minutes" => it.minutes = x() as usize,
            "threads" => it.threads = x() as usize,
            _ => {
                let set = params::Order::Set(name.into(), Value::Number(x()));
                let faults = set.obey(&mut it.habit);
                assert!(faults.is_empty(), "{}", faults[0]);
            }
        }
    }
    it
}

fn run(it: &Try) -> std::io::Result<()> {
    let shape = it.shape;
    let mut flock = Flock::new(shape, it.threads);
    let moist = |[x, y]: [f64; 2]| (x / 900.).sin() * (y / 1300. + (x / 2100.).sin()).cos();
    println!("{}", it.name);
    let begin = Instant::now();
    flock.live(0., &it.order, &it.habit, moist, &[], |_| ());
    let first = begin.elapsed().as_secs_f64();
    let begin = Instant::now();
    for minute in 0..=it.minutes {
        let (w, new) = flock.live(60., &it.order, &it.habit, moist, &[], Billows::whole);
        assert!(!new);
        if minute % 5 == 0 {
            println!(
                "  {minute:3} min: cover {:.2}, {:4.0} g/m2, {:4.0} to {:4.0} m, {:4.1} m/s up, {:.1} mm/h",
                w.cover,
                1e3 * w.water,
                w.base,
                w.top,
                w.rises,
                3600. * w.rain
            );
        }
    }
    let more = begin.elapsed().as_secs_f64() / (3 * (it.minutes + 1)) as f64;
    println!(
        "  first after {first:.2} s, then {:.0} ms a step",
        1e3 * more
    );
    let Some(to) = &it.to else {
        return Ok(());
    };
    fs::create_dir_all(to)?;
    let look = |air: &Billows| pictures(it, air, to);
    flock.live(1., &it.order, &it.habit, moist, &[], look).0
}

/// From above and cut through.
fn pictures(it: &Try, air: &Billows, to: &str) -> std::io::Result<()> {
    let shape = it.shape;
    let (n, area) = (shape.side, shape.side * shape.side);
    let grey = |depth: f32| (255. * (1. - (-0.15 * depth).exp())) as u8;
    let mut above = vec![0f32; area];
    for (k, level) in air.air().chunks(area).enumerate() {
        let high = (shape.height(k as f64 + 1.) - shape.height(k as f64)) as f32;
        for (sum, cell) in above.iter_mut().zip(level) {
            *sum += high * air.takes(cell, k);
        }
    }
    let name = |of: &str| {
        let plain = |c: char| {
            if c.is_alphanumeric() || c == '.' {
                c
            } else {
                '-'
            }
        };
        let words = it.name.split(' ').filter(|w| !w.starts_with("to="));
        let name: String = words
            .collect::<Vec<_>>()
            .join("-")
            .chars()
            .map(plain)
            .collect();
        Path::new(to).join(format!("{name}-{of}.pgm"))
    };
    picture(&name("above"), n, above.into_iter().map(grey))?;
    // Every 50 m of height, the highest first.
    let rows = (0..100).rev().flat_map(|row| {
        let k = shape.level(50. * f64::from(row) + 25.) as usize;
        let line = &air.air()[k * area + n / 2 * n..][..n];
        line.iter()
            .map(|c| (255. * (c[DROPS] / 1.5e-3).min(1.)) as u8)
    });
    picture(&name("cut"), n, rows)
}

fn picture(path: &Path, width: usize, grey: impl Iterator<Item = u8>) -> std::io::Result<()> {
    let grey: Vec<u8> = grey.collect();
    let mut bytes = format!("P5 {width} {} 255\n", grey.len() / width).into_bytes();
    bytes.extend(grey);
    fs::write(path, bytes)
}
