//! Integrate sound power over a line or area on the world thread. The
//! average arrival direction shortens as the source surrounds the head.
//! Use the remaining power for independent sound in the two ears.
use crate::{Falloff, Listener, ambience::Tape, spatial::ear_gains};
use glam::{DVec3, Vec3};

#[derive(Default, Clone, Copy)]
pub struct Source {
    power: [f32; 2],
    arrival: Vec3,
    speed: f32,
    covered: f32,
}

impl Source {
    pub fn add(&mut self, listener: &Listener, at: DVec3, amplitude: f32, speed: f32) {
        self.part(listener, at, amplitude, speed, 0.);
    }

    /// A patch of independent emitters. Amplitude scales with the square
    /// root of the emitting area, before distance and screening.
    pub fn part(&mut self, listener: &Listener, at: DVec3, amplitude: f32, speed: f32, cover: f32) {
        if !speed.is_finite() || !amplitude.is_finite() || amplitude <= 0. || !at.is_finite() {
            return;
        }
        let gains = ear_gains(
            listener,
            at,
            &Falloff {
                reference: 4.,
                max: 125.,
                ..Default::default()
            },
        );
        let gain = amplitude * libm::powf(10., -0.6 * cover);
        let direction = (at - listener.pos).normalize_or_zero().as_vec3();
        for (ear, gain) in self.power.iter_mut().zip(gains.map(|g| g * gain)) {
            let power = gain * gain;
            *ear += power;
            self.speed += speed * power;
            self.arrival += direction * power;
            self.covered += cover * power;
        }
    }

    /// Split at the nearest point so even a long bank has a sample by
    /// the listener. Level is given per square root metre of line.
    pub fn line(
        &mut self,
        listener: &Listener,
        ends: [DVec3; 2],
        level: f32,
        speed: f32,
        mut screen: impl FnMut(DVec3) -> f32,
    ) {
        let [a, b] = ends;
        let along = (b - a).normalize_or_zero();
        let nearest = a + along * (listener.pos - a).dot(along).clamp(0., a.distance(b));
        for end in ends {
            let length = end.distance(nearest).min(125.);
            let count = (length / 2.).ceil() as usize;
            if count == 0 {
                continue;
            }
            let step = (end - nearest).normalize_or_zero() * (length / count as f64);
            for i in 0..count {
                let at = nearest + step * (i as f64 + 0.5);
                self.part(
                    listener,
                    at,
                    level * (step.length() as f32).sqrt(),
                    speed,
                    screen(at),
                );
            }
        }
    }
}

pub(crate) struct Rustle {
    target: [f32; 4],
    level: [f32; 4],
    streams: [Tape; 3],
    gain: f32,
    tone: f32,
    velocity: f32,
    step: f32,
    cover: f32,
    blocked: f32,
    screened: [f32; 2],
}

impl Rustle {
    pub fn new(bank: &'static [u8], gain: f32, seed: usize) -> Self {
        Self {
            streams: std::array::from_fn(|i| Tape::new(bank, 3 * seed + i)),
            gain,
            target: [0.; 4],
            level: [0.; 4],
            tone: 0.,
            velocity: 0.,
            step: 0.,
            cover: 0.,
            blocked: 0.,
            screened: [0.; 2],
        }
    }

    pub fn tune(&mut self, source: Source) {
        let total = source.power.iter().sum::<f32>().max(1e-10);
        let direct = (source.arrival.length() / total).min(1.);
        self.blocked = source.covered / total;
        let diffuse = (1. - direct * direct).sqrt();
        for side in 0..2 {
            let level = source.power[side].sqrt().min(0.65) * self.gain;
            self.target[side] = direct * level;
            self.target[2 + side] = diffuse * level;
        }
    }

    pub fn wire(&mut self, source: Source) {
        self.tune(source);
        let speed = source.speed / source.power.iter().sum::<f32>().max(1e-10);
        // Vortex shedding across a roughly 9 mm wire.
        self.step = (speed * 0.2 / 0.009).clamp(55., 1500.) * std::f32::consts::TAU
            / crate::SAMPLE_RATE as f32;
    }

    pub fn mix(&mut self, out: &mut [f32; 2]) {
        if self.level == [0.; 4] && self.target == [0.; 4] {
            return;
        }
        for (gain, target) in self.level.iter_mut().zip(self.target) {
            *gain += 0.0005 * (target - *gain);
            if *gain < 1e-8 && target == 0. {
                *gain = 0.;
            }
        }
        self.cover += 0.0005 * (self.blocked - self.cover);
        if self.cover < 1e-8 {
            self.cover = 0.;
        }
        let mut common = self.streams[0].sample();
        if self.step > 0. {
            self.velocity = 0.997 * self.velocity - self.step * self.tone + 0.035 * common;
            self.tone += self.step * self.velocity;
            common += self.tone;
        }
        for (i, x) in out.iter_mut().enumerate() {
            let side = self.streams[i + 1].sample();
            let sample = self.level[i] * common + self.level[i + 2] * side;
            self.screened[i] += 0.09942 * (sample - self.screened[i]);
            *x += sample + self.cover * (self.screened[i] - sample);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_single_patch_at_the_side_reaches_both_ears() {
        for side in [0, 1] {
            let mut patch = Source::default();
            let offset = [DVec3::NEG_X, DVec3::X][side] * 4.;
            patch.add(&Listener::default(), offset, 1., 3.);
            assert!((patch.power.iter().sum::<f32>() - 1.).abs() < 1e-6);
            let ratio = patch.power[side] / patch.power[1 - side];
            assert!((2. ..6.).contains(&ratio), "{:?}", patch.power);
        }
    }

    #[test]
    fn a_river_surrounds_a_near_ear_and_shrinks_in_the_distance() {
        let river = |z, mask: bool| {
            let mut s = Source::default();
            s.line(
                &Listener::default(),
                [DVec3::new(-18., 0., z), DVec3::new(18., 0., z)],
                0.03,
                2.,
                |p| f32::from(mask && p.x > 0.),
            );
            let mut r = Rustle::new(crate::ambience::RIVER.bytes(), 1., 0);
            r.tune(s);
            r.target
        };
        let near = river(-1., false);
        let far = river(-90., false);
        assert!(near[2] > near[0] && far[2] < 0.2 * far[0]);
        assert!(near[2] > 10. * far[0]);
        let hidden = river(-1., true);
        // Half a bank behind a screen still reaches the far ear.
        let ratio = hidden[0] / hidden[1];
        assert!((1.4..2.2).contains(&ratio), "{ratio}");
        let power = |levels: [f32; 4]| levels.iter().map(|x| x * x).sum::<f32>();
        // Half at full power and half behind 12 dB of cover.
        assert!((power(hidden) / power(near) - 0.532).abs() < 0.001);
    }

    #[test]
    fn a_wide_bank_keeps_separate_sound_in_each_ear_across_joins() {
        let mut bank = Source::default();
        bank.line(
            &Listener::default(),
            [DVec3::new(-18., 0., -1.), DVec3::new(18., 0., -1.)],
            0.03,
            2.,
            |_| 0.,
        );
        let mut river = Rustle::new(crate::ambience::RIVER.bytes(), 1., 6);
        river.tune(bank);
        // Play for longer than the take. A copy of the same sound in
        // both ears would collapse a whole section of river to a point.
        for _ in 0..48 {
            let (mut left, mut right, mut both) = (0., 0., 0.);
            for _ in 0..crate::SAMPLE_RATE {
                let mut out = [0.; 2];
                river.mix(&mut out);
                let [l, r] = out;
                left += l * l;
                right += r * r;
                both += l * r;
            }
            assert!(both.abs() < 0.6 * (left * right).sqrt());
        }
    }
}
