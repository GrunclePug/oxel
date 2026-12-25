//! Prints how showers cross a place, every two minutes of a summer afternoon:
//! `cargo run -p terrain-sky --example shower -- [number of the pattern]`.
use terrain_sky::{Planet, Site, Sky, Spell, ground::ZERO};

fn main() {
    let number = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1);
    let spell = Spell {
        cloud: 0.4,
        rain: 1. / 3600.,
        showers: 1.,
        wind: [9., 4.],
        firm: 0.002,
        ..Spell::fair(0., 21.)
    };
    let mut sky = Sky::new(
        Planet::earth(),
        Site::default(),
        200.5 * 86_400.,
        Spell { rain: 0., ..spell },
    );
    sky.shuffle(number);
    let begun = std::time::Instant::now();
    let mut lines = 0;
    for step in 0..15 * 60 {
        sky.step(&spell, 16.);
        let m = sky.moment();
        if step % 8 == 0 && (lines > 0 || m.rain > 0. || m.wind.speed > 7.) {
            lines += 1;
            println!(
                "{:5.0} s  rain {:5.1} mm/h  wind {:4.1} m/s towards {:5.2}  {:5.1} C  cloud {:4.2}  sun {:4.0}  sees {:5.1} km",
                step as f64 * 16.,
                (m.rain + m.snow) * 3600.,
                m.wind.speed,
                m.wind.towards,
                m.t[0] - ZERO,
                m.cloud,
                m.light.level(),
                3.9e-3 / m.haze
            );
        }
        if lines > 60 {
            break;
        }
    }
    println!("{:?} a step", begun.elapsed() / 900);
}
