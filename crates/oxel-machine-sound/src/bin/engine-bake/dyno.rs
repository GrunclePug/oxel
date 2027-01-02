use crate::{
    fleet::Engine,
    gas::{ATM, Flame, Gas, area_per_scfm},
};
use std::f64::consts::{PI, TAU};

pub const RATE: usize = 44100;

struct Step {
    volume: f64,
    intake: f64,
    exhaust: f64,
}

fn valve(degrees: f64, duration: f64, lift: f64, flow: [f64; 7]) -> f64 {
    // Harmonic lobe. Duration is measured at 50 thousandths of an inch.
    let x = degrees * libm::acos(2. * 0.00127 / lift - 1.) / (duration * 0.5);
    if x.abs() >= PI {
        return 0.;
    }
    let index = 0.5 * (1. + libm::cos(x)) * lift / 0.00127;
    let i = index as usize;
    flow[i] + (flow[i + 1] - flow[i]) * index.fract()
}

fn cycle(engine: &Engine, bore: f64, period: usize) -> Vec<Step> {
    let swept = PI * bore * bore * bore / 4.;
    let area = area_per_scfm(28. * 249.089);
    (0..period)
        .map(|i| {
            // Slider-crank with a rod 1.6 strokes long and a square bore.
            let angle = 720. * i as f64 / period as f64;
            let (s, c) = libm::sincos(angle.to_radians());
            let stroke = 2.1 - 0.5 * c - (1.6 * 1.6 - 0.25 * s * s).sqrt();
            Step {
                volume: swept * (stroke + 1. / (engine.compression - 1.)),
                intake: area
                    * valve(
                        angle - 476.,
                        210.,
                        0.0069,
                        [0., 50., 80., 125., 160., 190., 210.],
                    ),
                exhaust: area
                    * valve(
                        angle - 244.,
                        190.,
                        0.0065,
                        [0., 50., 80., 110., 130., 150., 160.],
                    ),
            }
        })
        .collect()
}

struct Cylinder {
    chamber: Gas,
    runner: Gas,
    head: usize,
    offset: usize,
    delay: usize,
    gain: f64,
    fresh: f64,
    flame: Flame,
}

fn cylinders(engine: &Engine, steps: &[Step]) -> Vec<Cylinder> {
    let count = engine.firing.len();
    engine
        .firing
        .iter()
        .enumerate()
        .map(|(j, &number)| {
            let i = number - 1;
            let head = i % engine.collectors.len();
            let length = engine.primaries[i] + engine.collectors[head];
            let phase = if count == 2 {
                j as f64 * 270. / 720.
            } else {
                j as f64 / count as f64
            };
            let offset = (phase * steps.len() as f64).round() as usize;
            let initial = steps[(steps.len() - offset) % steps.len()].volume;
            Cylinder {
                chamber: Gas::new(initial, ATM, 363.),
                runner: Gas::new(
                    0.00005 + 0.001008 * (0.254 + engine.primaries[i]),
                    ATM,
                    600.,
                ),
                head,
                offset,
                delay: (length * RATE as f64 / 530.).round() as usize,
                gain: engine.filling[i] * libm::exp(-0.32 * length),
                fresh: 0.,
                flame: Flame::default(),
            }
        })
        .collect()
}

// Subtract the mean brake torque. The remaining indicated work changes
// flywheel energy inside each cycle. Normalize the time for two turns to
// the dyno set point so that every loop spans an exact number of firings.
fn flywheel(work: &[f64], timings: &mut [f64], inertia: f64, rpm: f64) {
    let mean = work.iter().sum::<f64>() / work.len() as f64;
    let mut energy = 0.;
    for (time, w) in timings.iter_mut().zip(work) {
        energy += w - mean;
        *time = energy;
    }
    let centre = timings.iter().sum::<f64>() / timings.len() as f64;
    let omega = TAU * rpm / 60.;
    let nominal = 0.5 * inertia * omega * omega;
    for dt in &mut *timings {
        let fraction = 1. + (*dt - centre) / nominal;
        assert!(fraction > 0., "flywheel stalls at {rpm} rpm");
        *dt = fraction.sqrt().recip();
    }
    let scale = (120. / rpm) / timings.iter().sum::<f64>();
    for dt in timings {
        *dt *= scale;
    }
}

// A crank step spans [start, end) in audio frames. Integrate the
// pressure over its overlap with each frame, even when a slow part
// of the rotation covers several frames.
pub(super) fn integrate(out: &mut [f64], mut start: f64, end: f64, value: f64) {
    while start < end {
        let index = start as usize;
        let next = ((index + 1) as f64).min(end);
        out[index] += value * (next - start);
        start = next;
    }
}

pub fn capture(engine: &Engine, rpm: u16, open: bool, cycles: usize) -> Vec<f64> {
    let period = RATE * 120 / usize::from(rpm);
    assert_eq!(period * usize::from(rpm), RATE * 120);
    let speed = f64::from(rpm);
    let count = engine.firing.len();
    let bore = libm::cbrt(0.004 * engine.litres / (PI * count as f64));
    let face = PI * bore * bore / 4.;
    let steps = cycle(engine, bore, period);
    let mut cylinders = cylinders(engine, &steps);
    let radius: f64 = if count > 4 { 0.026 } else { 0.022 };
    let mut collectors: Vec<_> = engine
        .collectors
        .iter()
        .map(|l| Gas::new(PI * radius * radius * l, ATM, 600.))
        .collect();
    let port = area_per_scfm(1.5 * 3386.39);
    let advance = 25.
        + 5. * ((speed - 1000.) / 1000.).clamp(0., 1.)
        + 10. * ((speed - 2000.) / 1000.).clamp(0., 1.);
    let spark = period - (advance * period as f64 / 720.).round() as usize;
    let flame_speed = 2. + 1.6 * 2. * bore * speed / 60.;
    let intake = Gas::new(1., ATM * if open { 1. } else { 0.38 }, 300.);
    let outside = Gas::new(1., ATM, 298.);
    let mut work = vec![0.; period];
    let mut timings = vec![1. / RATE as f64; period];
    let warm = 8;
    let mut pressure = vec![0.; (warm + cycles + 1) * period + RATE / 100];
    let mut seed = 17_u32;
    for turn in 0..warm + cycles + 1 {
        let mut clock: f64 = 0.;
        work.fill(0.);
        for (i, &dt) in timings.iter().enumerate() {
            let next = if i + 1 == period {
                period as f64
            } else {
                clock + dt * RATE as f64
            };
            for cylinder in &mut cylinders {
                let k = (period + i - cylinder.offset) % period;
                let step = &steps[k];
                let gas = &mut cylinder.chamber;
                work[i] += gas.resize(step.volume);
                let height = gas.volume / face;
                let walls = 2. * face + PI * bore * height;
                gas.energy += (363. - gas.temperature()) * walls * 100. * dt;
                if k == spark {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let scatter = f64::from(seed) / f64::from(u32::MAX) - 0.5;
                    cylinder.flame = Flame::ignite(cylinder.fresh, 0.72 + scatter * 0.05);
                    cylinder.fresh = 0.;
                }
                gas.energy += cylinder.flame.advance(flame_speed * dt, bore, height);
                let mut supply = intake;
                let added = supply.flow(gas, step.intake, dt);
                if added > 0. {
                    cylinder.fresh += added;
                } else {
                    cylinder.fresh *= gas.mass / (gas.mass - added);
                }
                let runner = &mut cylinder.runner;
                let lost = gas.flow(runner, step.exhaust, dt);
                // Both valves can be open. Exhaust carries away the
                // same proportion of fresh charge as the rest of the gas.
                if lost > 0. {
                    cylinder.fresh *= gas.mass / (gas.mass + lost);
                }
                runner.flow(&mut collectors[cylinder.head], 200. * port, dt);
                let start = turn * period + cylinder.delay;
                let value = (runner.pressure() - ATM) * cylinder.gain;
                integrate(&mut pressure[start..], clock, next, value);
            }
            for head in &mut collectors {
                let mut sink = outside;
                head.flow(&mut sink, 1000. * port, dt);
            }
            clock = next;
        }
        if turn == warm - 2 {
            flywheel(&work, &mut timings, engine.inertia, speed);
        }
    }
    pressure[warm * period..(warm + cycles + 1) * period].to_vec()
}
