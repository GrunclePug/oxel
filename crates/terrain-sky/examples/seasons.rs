//! Makes `data/earth-*.f32`, with which [`terrain_sky::passing::earth`] begins:
//! the weather of the Earth in the middle of each season, after a year and more.
//! Again after every change to the weather or its climate, 20 minutes:
//! `cargo run --release --example seasons -p terrain-sky`. It goes on from the
//! file `target/seasons.f64` when it was stopped.
use std::{fs, time::Instant};
use terrain_sky::{Orbit, Planet, Weather};

const STEP: f64 = Weather::LONGEST;

fn main() {
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/data");
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/seasons.f64");
    let Orbit { year, .. } = Planet::earth().orbit;
    let mut weather = Weather::earth().starting(0.75 * year);
    if let Ok(bytes) = fs::read(kept) {
        let state = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| f64::from_le_bytes(*b));
        assert!(
            weather.go_on(&state.collect::<Vec<_>>()),
            "a state of these cells"
        );
    }
    let mut saved = Instant::now();
    // The first winter settles, and so does the year after it.
    for (name, at) in [
        ("january", 2.125),
        ("april", 2.375),
        ("july", 2.625),
        ("october", 2.875),
    ] {
        if weather.time() > at * year {
            continue;
        }
        while weather.time() + STEP <= at * year {
            weather.step(STEP);
            if saved.elapsed().as_secs() > 120 {
                let bytes = weather.state().into_iter().flat_map(f64::to_le_bytes);
                fs::write(kept, bytes.collect::<Vec<u8>>()).expect("a file to go on from");
                println!(
                    "day {:.0}, {:.2} K",
                    weather.time() / 86_400.,
                    weather.books().temperature
                );
                saved = Instant::now();
            }
        }
        let bytes = weather
            .state()
            .into_iter()
            .flat_map(|x| (x as f32).to_le_bytes());
        fs::write(
            format!("{data}/earth-{name}.f32"),
            bytes.collect::<Vec<u8>>(),
        )
        .expect("a file");
        println!("{name}: {:.2} K", weather.books().temperature);
    }
}
