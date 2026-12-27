//! Centre-panned listening fixtures. Match whole takes with a constant
//! gain, leaving extra room for sharp transients. Mono PCM16 for browsers.
use oxel_audio::SAMPLE_RATE;
use std::{io, path::Path};

pub fn write(file: &Path, samples: &mut [f32]) -> io::Result<()> {
    let n = samples.len();
    for (i, s) in samples.iter_mut().enumerate() {
        *s *= (i.min(n - 1 - i) as f32 / (0.02 * SAMPLE_RATE as f32)).min(1.);
    }
    let rms = (samples
        .iter()
        .map(|&s| f64::from(s) * f64::from(s))
        .sum::<f64>()
        / n as f64)
        .sqrt();
    let peak = samples.iter().copied().map(f32::abs).fold(0., f32::max);
    assert!(rms.is_finite() && rms > 0.);
    let gain = (0.1 / rms as f32).min(0.98 / peak);
    let bytes = u32::try_from(2 * n).expect("short listening fixture");
    let mut out = Vec::with_capacity(44 + 2 * n);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16_u32.to_le_bytes());
    out.extend(1_u16.to_le_bytes());
    out.extend(1_u16.to_le_bytes());
    out.extend(SAMPLE_RATE.to_le_bytes());
    out.extend((2 * SAMPLE_RATE).to_le_bytes());
    out.extend(2_u16.to_le_bytes());
    out.extend(16_u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for &sample in samples.iter() {
        out.extend(((sample * gain * 32767.).round() as i16).to_le_bytes());
    }
    std::fs::write(file, out)
}
