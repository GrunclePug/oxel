//! The pickup and the twin have different firing intervals. Follow whole
//! 720° cycles of each donor, including the two unequal gaps of the twin.
use crate::{
    Engine,
    motor::{Cycle, noise},
};

static CHEVY: oxel_audio::Recording =
    oxel_audio::Recording::new(include_bytes!("../engines/chevy.bank"));
static TWIN: oxel_audio::Recording =
    oxel_audio::Recording::new(include_bytes!("../engines/twin.bank"));

pub(super) fn prepare() {
    CHEVY.prepare();
    TWIN.prepare();
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Bank {
    Pickup,
    Twin,
}

impl Bank {
    pub(super) fn for_engine(engine: Engine) -> Option<Self> {
        match engine {
            Engine::Pickup => Some(Self::Pickup),
            Engine::Motorcycle => Some(Self::Twin),
            _ => None,
        }
    }

    fn data(self) -> &'static [u8] {
        match self {
            Self::Pickup => CHEVY.bytes(),
            Self::Twin => TWIN.bytes(),
        }
    }

    pub fn rpm(self, hz: f32) -> f32 {
        hz * match self {
            Self::Pickup => 20.,
            Self::Twin => 60.,
        }
    }

    pub fn idle(self) -> f32 {
        match self {
            Self::Pickup => 600.,
            Self::Twin => 1300.,
        }
    }
}

fn word(data: &[u8], i: usize) -> usize {
    u16::from_le_bytes([data[i], data[i + 1]]) as usize
}

#[derive(Clone, Copy, Default)]
struct Grain {
    index: usize,
    samples: &'static [u8],
    half: usize,
}

impl Grain {
    fn get(data: &'static [u8], index: usize) -> Self {
        let word = |i| word(data, i);
        let i = 4 + 8 * index;
        let start = word(i + 4) + (word(i + 6) << 16);
        Self {
            index,
            samples: &data[start..],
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
    fn next(&mut self, bank: Bank, rpm: f32, coast: bool, seed: &mut u32) {
        let data = bank.data();
        let word = |i| word(data, i);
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
        // At redline there are only lower-pitched candidates. Keep enough
        // cycles in reach even when the twin runs above the donor's peak.
        let span = if bank == Bank::Twin && lo == b { 24 } else { 8 };
        for i in lo.saturating_sub(span).max(a)..(lo + span).min(b) {
            if old.half != 0 && (i == old.index || i == self.previous || i == self.pair[0].index) {
                continue;
            }
            let g = Grain::get(data, i);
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
                self.overlap = if bank == Bank::Twin || coast || old.index >= word(0) {
                    4. * (std::f32::consts::SQRT_2 - 1.) * (1. - shared).clamp(0., 1.)
                } else {
                    0.
                };
            }
        }
        self.previous = self.pair[0].index;
        self.pair = [old, chosen];
    }

    pub fn sample(
        &mut self,
        bank: Bank,
        phase: f64,
        hz: f32,
        load: f32,
        c: Cycle,
        seed: &mut u32,
    ) -> [f32; 3] {
        let cycle = phase
            / match bank {
                Bank::Pickup => 6.,
                Bank::Twin => 2.,
            };
        let turn = cycle as u64;
        let t = ((cycle - turn as f64) as f32).min(0.9999998);
        let rpm = bank.rpm(hz);
        let coast = c.coasting
            && !c.starter
            && rpm
                >= match bank {
                    Bank::Pickup => 820.,
                    Bank::Twin => 1650.,
                };
        let cut = if c.starter || !c.coasting { c.cut } else { 0. };
        if self.pair[1].half == 0 {
            self.next(bank, rpm, coast, seed);
            self.burn = 1. - cut;
        }
        if self.turn != turn || self.pair[0].half == 0 {
            self.next(bank, rpm, coast, seed);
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
        if bank == Bank::Twin {
            // The road microphone already contains the rush of intake
            // air. Give the rider more of that edge when the throttle opens.
            let edge = pressure - self.low;
            return [
                0.178 * pressure + 0.118 * self.low,
                (0.025 + 0.106 * load + 0.039 * c.induction) * edge,
                0.083 * self.low + 0.012 * pressure,
            ];
        }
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
        for bank in [Bank::Pickup, Bank::Twin] {
            let data = bank.data();
            let word = |i| word(data, i);
            for (a, b) in [(0, word(0)), (word(0), word(0) + word(2))] {
                let mut rpm = 0;
                for i in a..b {
                    let g = Grain::get(data, i);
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
                    player.next(bank, rpm, rpm == 1375., &mut seed);
                    assert_ne!(player.pair[0].index, player.pair[1].index);
                }
            }
        }
    }

    // Firing order is audible at idle. Compare both unequal gaps with a
    // 360° interval, at the actual pressure output of the player.
    #[test]
    fn the_twin_at_idle_has_a_270_degree_gap_then_450() {
        let mut player = Player::default();
        let mut seed = 783;
        let period = 4320; // two crank turns at 1333.3 rpm
        let mut wave = Vec::new();
        for frame in 0..period * 90 {
            let sample = player.sample(
                Bank::Twin,
                2. * frame as f64 / period as f64,
                48_000. * 2. / period as f32,
                0.1,
                Cycle::default(),
                &mut seed,
            );
            wave.push(sample[0]);
        }
        let corr = |lag: usize| {
            let pair = wave.iter().zip(wave.iter().skip(lag));
            let (xx, xy, yy) = pair.fold((0., 0., 0.), |(a, b, c), (&x, &y)| {
                (a + x * x, b + x * y, c + y * y)
            });
            xy / (xx * yy).sqrt()
        };
        let even = corr(period / 2);
        assert!(corr(period * 3 / 8) > even + 0.16);
        assert!(corr(period * 5 / 8) > even + 0.16);
        assert!(corr(period) < 0.998);
    }
}
