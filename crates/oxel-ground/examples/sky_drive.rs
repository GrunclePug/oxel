//! Kilometres under a sky at 15 m/s: what the ground costs and what it keeps.
//! `sky_drive <degrees C> <mm/h> <pace, or -1 for the weather without a sky> <minutes>`
use oxel_ground::sky::{Planet, Site, Sky, Spell};
use oxel_ground::{Column, Domain, Location};
use std::time::Instant;

fn main() {
    let args = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("a number"));
    let &[celsius, mm, pace, minutes] = &args.collect::<Vec<f64>>()[..] else {
        panic!("degrees C, mm/h, pace, minutes");
    };
    let mut w = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 2. * (x / 11.).sin() + 1.5 * (z / 17.).cos() + 6. * (z / 190.).sin(),
        soil: [0., 0.1, 0.4, 0.1],
        moisture: 0.4,
        ..Column::default()
    });
    let (rain, cloud) = (mm / 3600., if mm > 0. { 1. } else { 0.1 });
    let spell = Spell {
        cloud,
        rain,
        ..Spell::fair(0., celsius)
    };
    if pace >= 0. {
        w.set_sky(
            Sky::new(Planet::earth(), Site::default(), 60.4 * 86_400., spell),
            pace,
        );
    } else {
        w.set_weather(mm / 3.6e6, celsius, false);
    }
    let mut at = Location::ZERO;
    for minute in 1..=minutes as usize {
        let (now, mut sums) = (Instant::now(), vec![(0f64, 0f64, String::new()); 12]);
        for _ in 0..3600 {
            at = at.translated([0.05, 0., 0.245]);
            w.step_empty(1. / 60., at);
            for (sum, s) in sums.iter_mut().zip(w.graph().systems()) {
                *sum = (sum.0 + s.last_us / 3600., sum.1.max(s.last_us), s.name);
            }
        }
        let (tiles, kept, bytes) = w.residency();
        let (ms, mb, here) = (
            now.elapsed().as_secs_f64() / 3.6,
            bytes as f64 / 1e6,
            w.sample(at),
        );
        println!(
            "{:.1} km: {ms:.2} ms, {tiles} tiles, {kept} kept, {mb:.1} MB, {:.1e} m3 off, snow {:.3} m, wet {:.2}",
            minute as f64 * 0.9,
            w.inventory().water_equivalent_m3(),
            here.snow,
            here.moisture,
        );
        let slow = sums.iter().filter(|s| s.0 > 100.);
        let slow = slow.map(|(mean, most, name)| format!("{name} {mean:.0} ({most:.0}) us"));
        println!("    {}", slow.collect::<Vec<_>>().join(", "));
    }
}
