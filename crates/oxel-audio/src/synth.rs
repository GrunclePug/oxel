//! Sounds made from a text recipe: tones and noise, shaped and filtered.
//!
//! A recipe is RON, so sound effects and ambient loops are authored and
//! diffed like every other asset:
//!
//! ```ron
//! Synth(
//!     seconds: 0.12,
//!     layers: [
//!         Layer(source: Noise(seed: 7), envelope: Envelope(attack: 0.002, hold: 0.0, release: 0.11),
//!               gain: 0.8, lowpass: Some(900.0)),
//!     ],
//! )
//! ```

use serde::Deserialize;

use crate::sound::Sound;
use crate::{AudioError, SAMPLE_RATE};

/// Longest sound a recipe may make, seconds.
pub const MAX_SECONDS: f32 = 60.0;

/// A sound recipe: layers summed, rendered at [`SAMPLE_RATE`].
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Synth {
    /// Length in seconds, 0..=60.
    pub seconds: f32,
    /// The layers, summed.
    pub layers: Vec<Layer>,
    /// Gain on the sum.
    #[serde(default = "one")]
    pub gain: f32,
    /// For loops: seconds of the end crossfaded into the start, so the seam
    /// doesn't click. 0 for one-shots.
    #[serde(default)]
    pub loop_fade: f32,
}

/// One voice of a recipe.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    /// What it sounds like.
    pub source: Source,
    /// How loud it is over time.
    pub envelope: Envelope,
    /// Peak gain.
    #[serde(default = "one")]
    pub gain: f32,
    /// One-pole low-pass cutoff, Hz.
    #[serde(default)]
    pub lowpass: Option<f32>,
    /// One-pole high-pass cutoff, Hz.
    #[serde(default)]
    pub highpass: Option<f32>,
}

/// A layer's signal.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub enum Source {
    /// A sine at `hz`, gliding exponentially to `end_hz` over the sound when given.
    Sine {
        /// Start frequency, Hz.
        hz: f32,
        /// End frequency, Hz.
        #[serde(default)]
        end_hz: Option<f32>,
    },
    /// White noise from a seeded generator.
    Noise {
        /// The generator's seed.
        seed: u64,
    },
}

/// Linear attack to the peak, hold, then linear release to silence; seconds.
/// Past the three the layer is silent.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    /// Rise time.
    pub attack: f32,
    /// Time at the peak.
    pub hold: f32,
    /// Fall time.
    pub release: f32,
}

impl Envelope {
    /// Gain at `t` seconds.
    fn at(&self, t: f32) -> f32 {
        if t < self.attack {
            return t / self.attack;
        }
        let t = t - self.attack;
        if t < self.hold {
            return 1.0;
        }
        let t = t - self.hold;
        if t < self.release {
            1.0 - t / self.release
        } else {
            0.0
        }
    }
}

fn one() -> f32 {
    1.0
}

/// SplitMix64: small, seeded, and the same everywhere.
fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Synth {
    /// Parses a recipe.
    ///
    /// # Errors
    ///
    /// [`AudioError::Synth`] with the line and column of a syntax error.
    pub fn from_ron(text: &str) -> Result<Self, AudioError> {
        ron::from_str(text).map_err(|e| AudioError::Synth(e.to_string()))
    }

    fn check(&self) -> Result<(), AudioError> {
        let bad = |what: String| Err(AudioError::Synth(what));
        if !(self.seconds > 0.0 && self.seconds <= MAX_SECONDS) {
            return bad(format!(
                "seconds {} is outside 0..={MAX_SECONDS}",
                self.seconds
            ));
        }
        if !(0.0..=self.seconds / 2.0).contains(&self.loop_fade) {
            return bad(format!(
                "loop_fade {} is over half the sound",
                self.loop_fade
            ));
        }
        if self.layers.is_empty() {
            return bad("no layers".into());
        }
        if !self.gain.is_finite() {
            return bad("gain isn't finite".into());
        }
        let nyquist = SAMPLE_RATE as f32 / 2.0;
        let hz_ok = |hz: f32| hz > 0.0 && hz < nyquist;
        for (i, l) in self.layers.iter().enumerate() {
            let e = l.envelope;
            if ![e.attack, e.hold, e.release]
                .iter()
                .all(|t| *t >= 0.0 && *t <= MAX_SECONDS)
            {
                return bad(format!(
                    "layer {i}: envelope times must be 0..={MAX_SECONDS}"
                ));
            }
            if !l.gain.is_finite() {
                return bad(format!("layer {i}: gain isn't finite"));
            }
            let mut freqs = vec![l.lowpass, l.highpass];
            if let Source::Sine { hz, end_hz } = l.source {
                freqs.push(Some(hz));
                freqs.push(end_hz);
            }
            if !freqs.into_iter().flatten().all(hz_ok) {
                return bad(format!(
                    "layer {i}: frequencies must be inside 0..{nyquist} Hz"
                ));
            }
        }
        Ok(())
    }

    /// Renders the recipe to a mono sound at [`SAMPLE_RATE`].
    ///
    /// # Errors
    ///
    /// [`AudioError::Synth`] for a length, envelope, gain or frequency out of range.
    pub fn render(&self) -> Result<Sound, AudioError> {
        self.check()?;
        let rate = SAMPLE_RATE as f32;
        // Narrowing to whole frames: at most 60 s * 48000.
        let n = (self.seconds * rate).round() as usize;
        let fade = (self.loop_fade * rate).round() as usize;
        let total = n + fade;
        let mut out = vec![0.0f32; total.max(1)];
        let dt = 1.0 / f64::from(SAMPLE_RATE);
        for l in &self.layers {
            let mut rng = match l.source {
                Source::Noise { seed } => seed,
                Source::Sine { .. } => 0,
            };
            let mut phase = 0.0f64;
            let lp = l
                .lowpass
                .map(|hz| 1.0 - libm::expf(-core::f32::consts::TAU * hz / rate));
            let hp = l
                .highpass
                .map(|hz| 1.0 - libm::expf(-core::f32::consts::TAU * hz / rate));
            let (mut lp_state, mut hp_state) = (0.0f32, 0.0f32);
            for (i, o) in out.iter_mut().enumerate() {
                // Narrowing to f32: times within a minute.
                let t = (i as f64 * dt) as f32;
                let mut s = match l.source {
                    Source::Sine { hz, end_hz } => {
                        let f = match end_hz {
                            Some(end) => {
                                let k = (t / self.seconds).min(1.0);
                                hz * libm::powf(end / hz, k)
                            }
                            None => hz,
                        };
                        let s = libm::sin(core::f64::consts::TAU * phase) as f32;
                        phase = (phase + f64::from(f) * dt).fract();
                        s
                    }
                    Source::Noise { .. } => {
                        // The top 24 bits as a uniform value in -1..1.
                        let bits =
                            u32::try_from(splitmix(&mut rng) >> 40).expect("24 bits fit u32");
                        bits as f32 / 8_388_608.0 - 1.0
                    }
                };
                if let Some(a) = lp {
                    lp_state += a * (s - lp_state);
                    s = lp_state;
                }
                if let Some(a) = hp {
                    hp_state += a * (s - hp_state);
                    s -= hp_state;
                }
                *o += s * l.gain * l.envelope.at(t);
            }
        }
        if fade > 0 {
            // The tail past `n` fades out across the start as the start fades in.
            for i in 0..fade {
                let w = i as f32 / fade as f32;
                out[i] = out[i] * w + out[n + i] * (1.0 - w);
            }
            out.truncate(n);
        }
        for s in &mut out {
            *s *= self.gain;
        }
        Sound::new(SAMPLE_RATE, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checksum;

    const STEP: &str = "Synth(
        seconds: 0.12,
        layers: [
            Layer(source: Noise(seed: 7), envelope: Envelope(attack: 0.002, hold: 0.0, release: 0.11),
                  gain: 0.8, lowpass: Some(900.0)),
        ],
    )";

    #[test]
    fn parses_and_renders_the_same_bits() {
        let s = Synth::from_ron(STEP).unwrap();
        let a = s.render().unwrap();
        assert_eq!(a.samples().len(), 5760);
        assert_eq!(a, s.render().unwrap());
        // Rises, then falls to silence by the end of the envelope.
        let peak = a.samples().iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.05 && peak < 1.0, "{peak}");
        assert!(a.samples()[5600..].iter().all(|x| x.abs() < 0.01));
        // Another seed is another noise.
        let other = Synth::from_ron(&STEP.replace("seed: 7", "seed: 8")).unwrap();
        assert_ne!(
            checksum(a.samples()),
            checksum(other.render().unwrap().samples())
        );
    }

    #[test]
    fn sine_has_its_frequency() {
        let s = Synth {
            seconds: 1.0,
            layers: vec![Layer {
                source: Source::Sine {
                    hz: 100.0,
                    end_hz: None,
                },
                envelope: Envelope {
                    attack: 0.0,
                    hold: 1.0,
                    release: 0.0,
                },
                gain: 1.0,
                lowpass: None,
                highpass: None,
            }],
            gain: 1.0,
            loop_fade: 0.0,
        };
        let a = s.render().unwrap();
        // 100 Hz: 200 sign changes a second (rising ones counted: 100).
        let rising = a
            .samples()
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        assert!((99..=100).contains(&rising), "{rising}");
        assert!((a.samples()[120] - 1.0).abs() < 1e-6, "quarter period peak");
    }

    #[test]
    fn loop_seam_is_smooth() {
        let s = Synth::from_ron(
            "Synth(seconds: 1.0, loop_fade: 0.1, layers: [
                Layer(source: Noise(seed: 3), envelope: Envelope(attack: 0.0, hold: 2.0, release: 0.0),
                      lowpass: Some(200.0)),
            ])",
        )
        .unwrap();
        let a = s.render().unwrap();
        let x = a.samples();
        assert_eq!(x.len(), 48_000);
        // The jump from the last sample to the first is no bigger than any step inside.
        let biggest = x.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        let seam = (x[0] - x[x.len() - 1]).abs();
        assert!(seam <= biggest, "{seam} > {biggest}");
    }

    #[test]
    fn rejects_bad_recipes() {
        let cases = [
            "Synth(seconds: 0.0, layers: [Layer(source: Noise(seed: 1), envelope: Envelope(attack: 0.0, hold: 0.0, release: 0.0))])",
            "Synth(seconds: 61.0, layers: [Layer(source: Noise(seed: 1), envelope: Envelope(attack: 0.0, hold: 0.0, release: 0.0))])",
            "Synth(seconds: 1.0, layers: [])",
            "Synth(seconds: 1.0, loop_fade: 0.6, layers: [Layer(source: Noise(seed: 1), envelope: Envelope(attack: 0.0, hold: 0.0, release: 0.0))])",
            "Synth(seconds: 1.0, layers: [Layer(source: Sine(hz: 30000.0), envelope: Envelope(attack: 0.0, hold: 0.0, release: 0.0))])",
            "Synth(seconds: 1.0, layers: [Layer(source: Noise(seed: 1), lowpass: Some(-1.0), envelope: Envelope(attack: 0.0, hold: 0.0, release: 0.0))])",
            "Synth(seconds: 1.0, layers: [Layer(source: Noise(seed: 1), envelope: Envelope(attack: -1.0, hold: 0.0, release: 0.0))])",
        ];
        for c in cases {
            let r = Synth::from_ron(c).and_then(|s| s.render());
            assert!(r.is_err(), "{c}");
        }
        assert!(Synth::from_ron("Synth(seconds: 1.0, layerz: [])").is_err());
    }
}
