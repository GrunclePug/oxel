//! Bake dry exhaust pressure. The remaining acoustic path lives in the player.
mod dyno;
mod fleet;
mod gas;

use fleet::{Engine, FLEET};
use rustfft::{FftPlanner, num_complex::Complex64 as C};
use std::{
    f64::consts::{PI, TAU},
    fs, io,
    path::Path,
};

fn polar(radius: f64, angle: f64) -> C {
    let (sin, cos) = libm::sincos(angle);
    C::new(radius * cos, radius * sin)
}

fn spectrum(mut pressure: Vec<f64>, cycles: usize, count: usize) -> Vec<C> {
    let period = pressure.len() / (cycles + 1);
    let n = period * cycles;
    // End the last cycle at the same crank angle in the warm-up take.
    for i in 0..period {
        let fade = 0.5 - 0.5 * libm::cos(PI * i as f64 / (period - 1) as f64);
        pressure[n + i] += fade * (pressure[i] - pressure[n + i]);
    }
    let mut wave: Vec<_> = pressure[period..].iter().map(|&p| C::new(p, 0.)).collect();
    FftPlanner::new().plan_fft_forward(n).process(&mut wave);
    // Include pressure rate as in the dyno microphone model. The
    // effective time constant is shorter here since the pipe and
    // outlet radiation are applied separately during playback.
    for (k, z) in wave.iter_mut().take(n.div_ceil(8)).enumerate() {
        *z *= C::new(1., 0.0004 * TAU * k as f64 * dyno::RATE as f64 / n as f64);
    }
    let firing = cycles * count;
    let shift = -libm::atan2(wave[firing].im, wave[firing].re) / firing as f64;
    let frames = n.div_ceil(4);
    wave.truncate(frames);
    for (k, z) in wave.iter_mut().take(frames.div_ceil(2)).enumerate() {
        let hz = k as f64 * dyno::RATE as f64 / n as f64;
        let high_pass = hz * hz / (hz * hz + 32. * 32.);
        let low_pass = 1. / (1. + libm::pow(hz / 3200., 8.)).sqrt();
        *z *= polar(high_pass * low_pass, shift * k as f64);
    }
    wave
}

fn track(mut wave: Vec<C>, shift: f64) -> Vec<i16> {
    let n = wave.len();
    for k in 1..n.div_ceil(2) {
        wave[k] *= polar(1., k as f64 * shift);
        wave[n - k] = wave[k].conj();
    }
    if n.is_multiple_of(2) {
        wave[n / 2] = C::default();
    }
    FftPlanner::new().plan_fft_inverse(n).process(&mut wave);
    let rms = (wave.iter().map(|z| z.re * z.re).sum::<f64>() / n as f64).sqrt();
    let peak = wave.iter().map(|z| z.re.abs()).fold(0., f64::max);
    assert!(rms.is_finite() && rms > 0.);
    let scale = (0.19 / rms).min(0.98 / peak) * 32767.;
    wave.iter().map(|z| (z.re * scale).round() as i16).collect()
}

type Orders = Vec<C>;

// One rotation per cylinder leaves the main firing order in phase.
// Pick both layers together, rewarding agreement on the half orders
// between consecutive speeds as well as across the pedal travel.
fn align(pair: &[Vec<C>; 2], cycles: usize, count: usize, previous: &mut [Orders; 2]) -> [f64; 2] {
    let step = TAU / (cycles * count) as f64;
    let candidates = pair.each_ref().map(|wave| {
        let mut orders: Orders = (1..=63)
            .step_by(2)
            .take_while(|k| k * cycles < wave.len().div_ceil(2))
            .map(|k| wave[cycles * k])
            .collect();
        let norm = orders.iter().map(C::norm_sqr).sum::<f64>().sqrt();
        assert!(norm > 0., "no half orders to align");
        for z in &mut orders {
            *z /= norm;
        }
        (0..count)
            .map(|i| {
                orders
                    .iter()
                    .enumerate()
                    .map(|(j, z)| {
                        z * polar(1., (2 * j + 1) as f64 * cycles as f64 * step * i as f64)
                    })
                    .collect::<Orders>()
            })
            .collect::<Vec<_>>()
    });
    let dot = |x: &Orders, y: &Orders| x.iter().zip(y).map(|(a, b)| (a.conj() * b).re).sum::<f64>();
    let mut best = f64::NEG_INFINITY;
    let mut choice = [0, 0];
    for (i, a) in candidates[0].iter().enumerate() {
        for (j, b) in candidates[1].iter().enumerate() {
            let score = dot(a, b) + dot(a, &previous[0]) + dot(b, &previous[1]);
            if score > best {
                best = score;
                choice = [i, j];
            }
        }
    }
    *previous = std::array::from_fn(|i| candidates[i][choice[i]].clone());
    choice.map(|i| i as f64 * step)
}

fn bake(engine: &Engine) -> Vec<u8> {
    let count = engine.firing.len();
    let mut bank = Vec::new();
    let mut previous = [vec![], vec![]];
    for &rpm in engine.speeds {
        let cycles = (f64::from(rpm) / 80.).round() as usize;
        let pair = [false, true]
            .map(|open| spectrum(dyno::capture(engine, rpm, open, cycles), cycles, count));
        let [a, b] = align(&pair, cycles, count, &mut previous);
        let [off, on] = pair;
        let frames = u16::try_from(off.len()).expect("frame count fits the bank header");
        bank.extend(rpm.to_le_bytes());
        bank.extend([cycles as u8, count as u8]);
        bank.extend(frames.to_le_bytes());
        for (x, y) in track(off, a).into_iter().zip(track(on, b)) {
            bank.extend(x.to_le_bytes());
            bank.extend(y.to_le_bytes());
        }
    }
    bank
}

fn main() -> io::Result<()> {
    let folder = std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../oxel-machine-sound/engines")
        });
    let mut total = 0;
    for engine in FLEET {
        let bank = bake(&engine);
        total += bank.len();
        println!("{} {} bytes", engine.name, bank.len());
        fs::write(folder.join(format!("{}.pcm", engine.name)), bank)?;
    }
    println!("{total} bytes");
    Ok(())
}

#[cfg(test)]
mod tests;
