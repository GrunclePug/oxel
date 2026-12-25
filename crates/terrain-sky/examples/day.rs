//! Prints two days over a place, hour by hour:
//! `cargo run -p terrain-sky --example day -- [latitude] [day of the year] [mean C] [rain mm/h]`.
use terrain_sky::{Planet, Site, Sky, Spell, ground::ZERO};

fn main() {
    let given: Vec<f64> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let or = |i: usize, usual: f64| given.get(i).copied().unwrap_or(usual);
    let site = Site {
        latitude: or(0, 45.),
        ..Site::default()
    };
    let mut spell = Spell::fair(0., or(2, 18.));
    let begun = std::time::Instant::now();
    let mut sky = Sky::new(Planet::earth(), site, or(1, 200.) * 86_400., spell);
    println!("settled in {:?}", begun.elapsed());
    println!(
        "hour  sun  beam   sky  glow  ground   air   30 m  wind towards  humid  base  see km  rain  snow"
    );
    for hour in 0..48 {
        // Rain comes on the second afternoon.
        let wet = (36..42).contains(&hour);
        spell.rain = if wet { or(3, 5.) / 3600. } else { 0. };
        spell.cloud = if wet { 1. } else { 0.2 };
        sky.step(&spell, 3600.);
        let m = sky.moment();
        println!(
            "{:4} {:5.2} {:5.0} {:5.0} {:5.0}  {:6.1} {:6.1} {:6.1} {:5.1} {:6.2}  {:5.2} {:6.0} {:6.1} {:5.1} {:5.1}",
            (hour + 1) % 24,
            m.light.sun[1],
            m.light.beam,
            m.light.sky,
            m.light.glow,
            m.surface - ZERO,
            m.t[0] - ZERO,
            m.t[3] - ZERO,
            m.wind.speed,
            m.wind.towards,
            m.q[0] / terrain_sky::ground::saturated(m.t[0], m.pressure),
            m.base,
            3.9e-3 / m.haze,
            m.rain * 3600.,
            m.snow * 3600.
        );
    }
}
