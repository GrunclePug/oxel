//! The donor and the pickup have different cylinder counts. Match two
//! crank turns to two crank turns, never one exhaust pulse to another.
use crate::motor::{Cycle, noise};

static DATA: oxel_audio::Recording =
    oxel_audio::Recording::new(include_bytes!("../engines/chevy.bank"));

pub(super) fn prepare() {
    DATA.prepare();
}

fn word(i: usize) -> usize {
    let data = DATA.bytes();
    u16::from_le_bytes([data[i], data[i + 1]]) as usize
}

#[derive(Clone, Copy, Default)]
struct Grain {
    index: usize,
    samples: &'static [u8],
    half: usize,
}

impl Grain {
    fn get(index: usize) -> Self {
        let i = 4 + 8 * index;
        let start = word(i + 4) + (word(i + 6) << 16);
        Self {
            index,
            samples: &DATA.bytes()[start..],
            half: word(i + 2),
        }
    }

    fn sample(self, phase: f32) -> f32 {
        let p = phase * self.half as f32;
        let n = (p as usize).min(2 * self.half - 1);
        let decode = |i: usize| {
            let a = self.samples[i] as i8 as f32;
            a * a.abs() / (46. * 46.)
        };
        let a = decode(n);
        a + (decode(n + 1) - a) * (p - n as f32)
    }
}

#[derive(Default)]
pub(super) struct Player {
    pair: [Grain; 2],
    previous: usize,
    turn: u64,
    rpm: f32,
    burn: f32,
    overlap: f32,
    low: f32,
    starter: f32,
    fan: f32,
    jet: f32,
    hiss: f32,
}

impl Player {
    fn next(&mut self, rpm: f32, coast: bool, seed: &mut u32) {
        let old = self.pair[1];
        // The new grain reaches full weight after another two turns.
        // On a fast lift the crank can lose 200 rpm in that time.
        let loss = (self.rpm - rpm).clamp(0., 0.25 * rpm);
        self.rpm = rpm;
        let rpm = if coast || old.index >= word(0) {
            rpm - loss
        } else {
            rpm
        };
        let (a, b) = if coast {
            (word(0), word(0) + word(2))
        } else {
            (0, word(0))
        };
        let rate = |i: usize| word(4 + i * 8) as f32;
        let mut lo = a;
        let mut hi = b;
        while lo < hi {
            let mid = (lo + hi) / 2;
            if rate(mid) < rpm {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        // Compare nearby overlaps only once per cycle. Prefer a matching
        // pressure wave, with enough variation to leave a steady note alive.
        let mut tail = [0.; 48];
        if old.half != 0 {
            for (j, sample) in tail.iter_mut().enumerate() {
                *sample = old.sample(1. + j as f32 / 48.);
            }
        }
        let mut best = f32::NEG_INFINITY;
        let mut chosen = old;
        for i in lo.saturating_sub(8).max(a)..(lo + 8).min(b) {
            if old.half != 0 && (i == old.index || i == self.previous || i == self.pair[0].index) {
                continue;
            }
            let g = Grain::get(i);
            let mut score = noise(seed) * 0.23 - 3. * (rate(i) - rpm).abs() / rpm.max(600.);
            let mut shared = 0.;
            if old.half != 0 {
                for (j, sample) in tail.iter().enumerate() {
                    let t = j as f32 / 48.;
                    shared += sample * g.sample(t);
                }
                shared /= 48.;
                score += shared;
            }
            if score > best {
                chosen = g;
                best = score;
                // When crossing between takes, the two pressures can be
                // unrelated. For two unrelated waves, half of each costs
                // 3 dB. Bring the midpoint back up by a factor of sqrt(2).
                self.overlap = if coast || old.index >= word(0) {
                    4. * (std::f32::consts::SQRT_2 - 1.) * (1. - shared).clamp(0., 1.)
                } else {
                    0.
                };
            }
        }
        self.previous = self.pair[0].index;
        self.pair = [old, chosen];
    }

    pub fn sample(&mut self, phase: f64, hz: f32, load: f32, c: Cycle, seed: &mut u32) -> [f32; 3] {
        let cycle = phase / 6.;
        let turn = cycle as u64;
        let t = ((cycle - turn as f64) as f32).min(0.9999998);
        let rpm = hz * 20.;
        let coast = c.coasting && !c.starter && rpm >= 820.;
        let cut = if c.starter || !c.coasting { c.cut } else { 0. };
        if self.pair[1].half == 0 {
            self.next(rpm, coast, seed);
            self.burn = 1. - cut;
        }
        if self.turn != turn || self.pair[0].half == 0 {
            self.next(rpm, coast, seed);
            self.turn = turn;
        }
        let [a, b] = self.pair;
        let fade = t * t * (3. - 2. * t);
        // On the starter and the open-throttle limiter, missing charges
        // quiet the exhaust but leave the pinion and fan turning.
        self.burn += 0.005 * (1. - cut - self.burn);
        let note = a.sample(1. + t) * (1. - fade) + b.sample(t) * fade;
        let pressure =
            note * (1. + self.overlap * fade * (1. - fade)) * (0.055 + 0.945 * self.burn);
        self.low += 0.041 * (pressure - self.low);
        self.starter += 0.007 * (f32::from(c.starter) - self.starter);
        let pinion = (phase * 40.).fract() as f32;
        let whirr = self.starter * (0.16 * (pinion - 0.5) + 0.08 * noise(seed));
        // Let each pulse open the turbulent wake. Two different stream
        // widths keep the fan softer than the jet at the tailpipe.
        self.jet += 0.002 * ((c.jet / 220.).min(1.) - self.jet);
        self.hiss += 0.412 * (noise(seed) - self.hiss);
        self.fan += 0.11 * (noise(seed) - self.fan);
        let flow = (0.065 + 0.11 * self.jet) * (0.35 + pressure.abs().min(2.)) * self.hiss;
        let fan = 0.028 * (rpm / 2300.).min(1.) * self.fan;
        let intake = 0.063 * (load + c.induction).min(1.) * self.hiss;
        [
            0.16 * pressure + 0.13 * self.low + flow,
            (0.009 + 0.09 * load) * (pressure - self.low) + intake,
            0.10 * self.low + whirr + fan,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_recorded_ranges_are_sorted_and_never_repeat_a_grain() {
        for (a, b) in [(0, word(0)), (word(0), word(0) + word(2))] {
            let mut rpm = 0;
            for i in a..b {
                let g = Grain::get(i);
                assert!(g.half > 0 && 2 * g.half < g.samples.len());
                let next = word(4 + 8 * i);
                assert!(next >= rpm);
                rpm = next;
            }
        }
        let mut player = Player::default();
        let mut seed = 731;
        for rpm in [150., 600., 920., 1375., 3000., 5500., 7200.] {
            for _ in 0..80 {
                player.next(rpm, rpm == 1375., &mut seed);
                assert_ne!(player.pair[0].index, player.pair[1].index);
            }
        }
    }
}
