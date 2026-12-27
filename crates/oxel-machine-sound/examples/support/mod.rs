//! Leave quiet takes alone. Use one gain for the entire file to preserve the
//! attack and the difference between the two ears. The game mix is unchanged.
pub fn write(path: &std::path::Path, samples: &mut [f32]) -> Result<(), oxel_audio::AudioError> {
    let power = samples
        .iter()
        .map(|&x| f64::from(x) * f64::from(x))
        .sum::<f64>();
    let rms = (power / samples.len().max(1) as f64).sqrt();
    // -20 dBFS RMS at most. Never raise the level of a distant source.
    if rms > 0.1 {
        for sample in &mut *samples {
            *sample *= (0.1 / rms) as f32;
        }
    }
    oxel_audio::wav::write(path, samples)
}
