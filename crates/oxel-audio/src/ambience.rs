//! Play long sections of field recordings at their original speed. The
//! random stream only chooses where the next section starts and ends.
use crate::SAMPLE_RATE;

use crate::Recording;

pub(super) static GUSTS: Recording = Recording::new(include_bytes!("../recordings/gusts.bank"));
pub(super) static FIELD: Recording = Recording::new(include_bytes!("../recordings/field.bank"));
pub(super) static LEAVES: Recording = Recording::new(include_bytes!("../recordings/leaves.bank"));
pub(super) static GRASS: Recording = Recording::new(include_bytes!("../recordings/grass.bank"));
pub(super) static BROOK: Recording = Recording::new(include_bytes!("../recordings/brook.bank"));
pub(super) static RIVER: Recording = Recording::new(include_bytes!("../recordings/river.bank"));
pub(super) static ROCKS: Recording = Recording::new(include_bytes!("../recordings/rocks.bank"));
pub(super) static SHORE: Recording = Recording::new(include_bytes!("../recordings/shore.bank"));
pub(super) static RAIN: Recording = Recording::new(include_bytes!("../recordings/rain.bank"));
pub(super) static POND: Recording = Recording::new(include_bytes!("../recordings/pond.bank"));

const ALL: [&Recording; 10] = [
    &GUSTS, &FIELD, &LEAVES, &GRASS, &BROOK, &RIVER, &ROCKS, &SHORE, &RAIN, &POND,
];

pub(super) fn prepare() {
    for recording in ALL {
        recording.prepare();
    }
}

pub(super) struct Tape {
    data: &'static [u8],
    seed: u32,
    rate: usize,
    at: usize,
    next: usize,
    left: usize,
    stride: u8,
    fraction: f32,
    frames: u8,
    pressure: f32,
    step: f32,
}

impl Tape {
    pub fn new(bank: &'static [u8], lane: usize) -> Self {
        let stride = bank[0];
        let data = &bank[1..];
        let rate = SAMPLE_RATE as usize / usize::from(stride);
        // Direct sound and the two diffuse sides start a third of a take
        // apart. Stagger their first joins as well.
        Self {
            data,
            seed: 0xb257_8451 ^ ((lane as u32 + 1) * 14791) ^ data.len() as u32,
            rate,
            at: lane % 3 * data.len() / 3,
            next: 0,
            left: (6 + lane % 3) * rate,
            stride,
            fraction: 1. / f32::from(stride),
            frames: 0,
            pressure: 0.,
            step: 0.,
        }
    }

    fn random(&mut self, range: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as usize % range
    }

    fn read(&mut self) -> f32 {
        let fade = 2 * self.rate;
        if self.left == fade {
            // A section lasts 6–9 s, including the two-second overlap.
            // Start after this section or at least nine seconds back.
            // A gust must not immediately answer itself.
            let longest = 9 * self.rate;
            let room = self.data.len() - longest;
            self.next = (self.at + fade + self.random(room - fade - longest)) % room;
        }
        let decode = |i: usize| {
            let x = self.data[i] as i8 as f32;
            x * x.abs() / (24. * 24.)
        };
        let mut x = decode(self.at);
        self.at += 1;
        if self.left <= fade {
            let t = (fade - self.left) as f32 / fade as f32;
            let b = t * t * (3. - 2. * t);
            let a = 1. - b;
            x = (a * x + b * decode(self.next)) / (a * a + b * b).sqrt();
            self.next += 1;
        }
        self.left -= 1;
        if self.left == 0 {
            self.at = self.next;
            self.left = 4 * self.rate + self.random(3 * self.rate);
        }
        x
    }

    pub fn sample(&mut self) -> f32 {
        if self.frames == 0 {
            self.frames = self.stride;
            self.step = (self.read() - self.pressure) * self.fraction;
        }
        self.frames -= 1;
        self.pressure += self.step;
        self.pressure
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_join_preserves_the_old_wave_then_follows_a_different_section() {
        for recording in ALL {
            let bank = recording.bytes();
            let mut tape = Tape::new(bank, 2);
            assert!(tape.data.len() >= 24 * tape.rate);
            let pressure = |i: usize| {
                let x = bank[i + 1] as i8 as f32;
                x * x.abs() / (24. * 24.)
            };
            let mut previous = None;
            for _ in 0..8 {
                // Skip the single-head portion and check both joins.
                let fade = 2 * tape.rate;
                tape.at += tape.left - fade;
                tape.left = fade;
                let old = tape.at;
                assert_eq!(tape.read(), pressure(old));
                let next = tape.next - 1;
                assert!(next >= old + fade || next + 9 * tape.rate <= old);
                assert_ne!(Some(next), previous);
                previous = Some(next);
                while tape.left > 1 {
                    assert!(tape.read().is_finite());
                }
                assert!((tape.read() - pressure(next + fade - 1)).abs() < 0.0001);
                assert_eq!(tape.read(), pressure(next + fade));
            }
        }
    }
}
