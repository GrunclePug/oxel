use super::*;
use gas::{ATM, Flame, Gas};

#[test]
fn a_closed_pair_conserves_mass_and_energy_even_when_flow_reverses() {
    let mut a = Gas::new(0.0005, 4. * ATM, 900.);
    let mut b = Gas::new(0.001, ATM, 400.);
    let mass = a.mass + b.mass;
    let energy = a.energy + b.energy;
    let moved = b.flow(&mut a, 0.001, 1. / dyno::RATE as f64);
    assert!(moved < 0.);
    assert!(a.pressure() < 4. * ATM && b.pressure() > ATM);
    a.flow(&mut b, 0.001, 1.);
    assert!((a.pressure() - b.pressure()).abs() < 1e-8);
    assert!((a.mass + b.mass - mass).abs() < 1e-15);
    assert!((a.energy + b.energy - energy).abs() < 1e-10);
}

#[test]
fn the_flame_releases_the_charge_only_once() {
    let mut flame = Flame::ignite(0.0005, 0.7);
    let heat: f64 = (0..100).map(|_| flame.advance(0.001, 0.08, 0.015)).sum();
    assert!((900. ..950.).contains(&heat));
    assert_eq!(flame.advance(0.001, 0.08, 0.015), 0.);
}

#[test]
fn steady_firings_pressurize_the_runner_more_under_load() {
    let levels = [false, true].map(|open| {
        let trace = dyno::capture(&FLEET[0], 3000, open, 8);
        let levels: Vec<_> = trace
            .as_chunks::<{ dyno::RATE * 120 / 3000 }>()
            .0
            .iter()
            .map(|cycle| {
                let mean = cycle.iter().sum::<f64>() / cycle.len() as f64;
                (cycle.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / cycle.len() as f64)
                    .sqrt()
            })
            .collect();
        let mean = levels.iter().sum::<f64>() / levels.len() as f64;
        assert!(
            levels.iter().all(|level| (level / mean - 1.).abs() < 0.15),
            "{levels:?}"
        );
        mean
    });
    assert!(levels[1] > 1.5 * levels[0], "{levels:?}");
}

#[test]
fn the_fleet_fits_the_bank_budget() {
    let mut bytes = 0;
    for engine in FLEET {
        let count = engine.firing.len();
        assert_eq!(engine.primaries.len(), count);
        assert_eq!(engine.filling.len(), count);
        assert!((1..=count).all(|i| engine.firing.contains(&i)));
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../oxel-machine-sound/engines")
            .join(format!("{}.pcm", engine.name));
        let bank = fs::read(file).unwrap();
        let mut rest = bank.as_slice();
        for &rpm in engine.speeds {
            let cycles = engine.cycles(rpm);
            let period = dyno::RATE * 120 / usize::from(rpm);
            assert_eq!(period * usize::from(rpm), dyno::RATE * 120);
            let frames = (period * cycles).div_ceil(4);
            let [a, b, c, d, e, f] = rest.first_chunk::<6>().expect("bank header");
            assert_eq!(u16::from_le_bytes([*a, *b]), rpm, "{}", engine.name);
            assert_eq!(
                (usize::from(*c), usize::from(*d)),
                (cycles, count),
                "{}",
                engine.name
            );
            assert_eq!(
                usize::from(u16::from_le_bytes([*e, *f])),
                frames,
                "{}",
                engine.name
            );
            rest = &rest[6 + 4 * frames..];
        }
        assert!(rest.is_empty(), "trailing data in {}", engine.name);
        bytes += bank.len();
    }
    assert!(bytes < 3_000_000, "{bytes} bytes");
}

#[test]
fn a_constant_pressure_stays_constant_during_crank_ripple() {
    let mut out = [0.; 7];
    let boundaries = [0., 0.55, 1.8, 2., 4.45, 5.6, 6.1, 7.];
    for pair in boundaries.windows(2) {
        dyno::integrate(&mut out, pair[0], pair[1], 420.);
    }
    for sample in out {
        assert!((sample - 420.).abs() < 1e-10);
    }
}
