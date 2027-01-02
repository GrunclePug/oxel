//! Dyno loops in pairs, the throttle shut and wide open at each speed.
//! All pairs share a clock in firings. Even a silent band stays in phase
//! through a long sweep, with no work for the bands outside the mix.
use oxel_audio::Recording;
use std::{f32::consts::FRAC_PI_2, sync::OnceLock};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    #[default]
    Pickup,
    Rally,
    Sedan,
    Motorcycle,
    Buggy,
    SixWheeler,
    Outboard,
}

impl Engine {
    fn bands(self) -> &'static [Band] {
        match self {
            Self::Pickup => PICKUP.bands(),
            Self::Rally => RALLY.bands(),
            Self::Sedan => SEDAN.bands(),
            Self::Motorcycle => MOTORCYCLE.bands(),
            Self::Buggy => BUGGY.bands(),
            Self::SixWheeler => SIX_WHEELER.bands(),
            Self::Outboard => OUTBOARD.bands(),
        }
    }

    pub(super) fn sample(self, hz: f32, load: f32, phase: f64) -> f32 {
        let bands = self.bands();
        let upper = bands.partition_point(|b| b.hz <= hz);
        let weights = equal_power(load);
        let low = bands[upper.saturating_sub(1)];
        let a = low.sample(phase, weights);
        if upper == 0 || upper == bands.len() || hz == low.hz {
            return a;
        }
        let high = bands[upper];
        let [left, right] = equal_power((hz - low.hz) / (high.hz - low.hz));
        a * left + high.sample(phase, weights) * right
    }
}

fn equal_power(fraction: f32) -> [f32; 2] {
    if fraction <= 0. {
        return [1., 0.];
    }
    if fraction >= 1. {
        return [0., 1.];
    }
    // Both angles lie in the first quadrant. Expand around the midpoint
    // so that the largest argument is pi/4, even during a fast sweep.
    let x = FRAC_PI_2 * (fraction - 0.5);
    let z = x * x;
    let sin = x * (1. + z * (-1. / 6. + z * (1. / 120. - z / 5040.)));
    let cos = 1. + z * (-0.5 + z * (1. / 24. + z * (-1. / 720. + z / 40320.)));
    let k = std::f32::consts::FRAC_1_SQRT_2;
    [(cos - sin) * k, (cos + sin) * k]
}

#[derive(Clone, Copy)]
struct Band {
    hz: f32,
    firings: f64,
    frames_per_firing: f64,
    frames: &'static [[u8; 4]],
}

impl Band {
    fn sample(self, phase: f64, [off, on]: [f32; 2]) -> f32 {
        let n = self.frames.len();
        // Phase counts forward from zero. Subtract whole loops before
        // scaling so a wrap lands exactly on the first frame.
        let loops = (phase / self.firings) as i64;
        let pos = (phase - loops as f64 * self.firings) * self.frames_per_firing;
        let i = (pos as usize).min(n - 1);
        let mix = |[a, b, c, d]: [u8; 4]| {
            f32::from(i16::from_le_bytes([a, b])) * off + f32::from(i16::from_le_bytes([c, d])) * on
        };
        let a = mix(self.frames[i]);
        let b = mix(self.frames[if i + 1 == n { 0 } else { i + 1 }]);
        (a + (b - a) * (pos - i as f64) as f32) / 32768.
    }
}

// The bank is immutable and shared across worlds. Check the index at build
// time so a missing frame can never reach the audio thread.
const fn index<const N: usize>(mut bytes: &'static [u8]) -> [Band; N] {
    let mut bands = [Band {
        hz: 0.,
        firings: 0.,
        frames_per_firing: 0.,
        frames: &[],
    }; N];
    let mut i = 0;
    while i < N {
        let ([a, b, c, d, e, f], rest) = bytes.split_first_chunk::<6>().expect("band header");
        let rpm = u16::from_le_bytes([*a, *b]);
        let cycles = *c;
        let cylinders = *d;
        let len = u16::from_le_bytes([*e, *f]) as usize;
        let (samples, tail) = rest.split_at(len * 4);
        let hz = rpm as f32 * cylinders as f32 / 120.;
        assert!(cycles > 0 && len > 1 && hz > 0.);
        assert!(i == 0 || hz > bands[i - 1].hz);
        bands[i] = Band {
            hz,
            firings: cycles as f64 * cylinders as f64,
            frames_per_firing: len as f64 / (cycles as f64 * cylinders as f64),
            frames: samples.as_chunks().0,
        };
        bytes = tail;
        i += 1;
    }
    assert!(bytes.is_empty());
    bands
}

// Validate the embedded loops at build time. The live mixer uses the
// same index over the copy made on the loading thread.
struct Dyno<const N: usize> {
    data: Recording,
    embedded: [Band; N],
    live: OnceLock<[Band; N]>,
}

impl<const N: usize> Dyno<N> {
    const fn new(bytes: &'static [u8]) -> Self {
        Self {
            data: Recording::new(bytes),
            embedded: index(bytes),
            live: OnceLock::new(),
        }
    }

    fn prepare(&'static self) {
        self.live.get_or_init(|| index(self.data.prepare()));
    }

    fn bands(&self) -> &[Band] {
        self.live.get().unwrap_or(&self.embedded)
    }
}

static PICKUP: Dyno<8> = Dyno::new(include_bytes!("../engines/pickup.pcm"));
static SEDAN: Dyno<8> = Dyno::new(include_bytes!("../engines/sedan.pcm"));
static RALLY: Dyno<7> = Dyno::new(include_bytes!("../engines/rally.pcm"));
static MOTORCYCLE: Dyno<7> = Dyno::new(include_bytes!("../engines/motorcycle.pcm"));
static BUGGY: Dyno<7> = Dyno::new(include_bytes!("../engines/buggy.pcm"));
static SIX_WHEELER: Dyno<7> = Dyno::new(include_bytes!("../engines/sixwheeler.pcm"));
static OUTBOARD: Dyno<7> = Dyno::new(include_bytes!("../engines/outboard.pcm"));

pub(super) fn prepare() {
    PICKUP.prepare();
    SEDAN.prepare();
    RALLY.prepare();
    MOTORCYCLE.prepare();
    BUGGY.prepare();
    SIX_WHEELER.prepare();
    OUTBOARD.prepare();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_loops_play_the_same_frames_from_their_own_storage() {
        fn check<const N: usize>(dyno: &Dyno<N>) {
            for (band, raw) in dyno.bands().iter().zip(&dyno.embedded) {
                assert_eq!(band.frames, raw.frames);
                assert!(!std::ptr::eq(band.frames, raw.frames));
            }
        }
        prepare();
        check(&PICKUP);
        check(&SEDAN);
        check(&RALLY);
        check(&MOTORCYCLE);
        check(&BUGGY);
        check(&SIX_WHEELER);
        check(&OUTBOARD);
    }

    #[test]
    fn both_axes_keep_power_and_hit_their_endpoints() {
        assert_eq!(equal_power(0.), [1., 0.]);
        assert_eq!(equal_power(1.), [0., 1.]);
        for i in 0..=100 {
            let fraction = i as f32 / 100.;
            let [a, b] = equal_power(fraction);
            let (sin, cos) = libm::sincosf(FRAC_PI_2 * fraction);
            assert!((a - cos).abs() < 1e-6 && (b - sin).abs() < 1e-6);
            assert!((a * a + b * b - 1.).abs() < 1e-6);
        }
    }
}
