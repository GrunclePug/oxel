//! Distant wind in foliage and around narrow fittings. Combine powers
//! before playback so the cost at the ears is independent of tree count.
use crate::{Falloff, Listener, live::low_pass, spatial_gains};
use glam::DVec3;

#[derive(Default, Clone, Copy)]
pub struct Source {
    power: [f32; 2],
    speed: f32,
}

impl Source {
    pub fn add(&mut self, listener: &Listener, at: DVec3, amplitude: f32, speed: f32) {
        if !speed.is_finite() || !amplitude.is_finite() || amplitude <= 0. {
            return;
        }
        let gains = spatial_gains(
            listener,
            at,
            &Falloff {
                reference: 4.,
                max: 125.,
                ..Default::default()
            },
        );
        for (ear, gain) in self.power.iter_mut().zip(gains) {
            let power = (gain * amplitude).powi(2);
            *ear += power;
            self.speed += speed * power;
        }
    }
}

#[derive(Default)]
pub(crate) struct Rustle {
    seed: u32,
    target: [f32; 2],
    level: [f32; 2],
    band: f32,
    low: f32,
    high: f32,
    tone: f32,
    velocity: f32,
    step: f32,
}
impl Rustle {
    pub fn tune(&mut self, source: Source, i: usize) {
        if self.seed == 0 {
            self.seed = 0xb257_8451 ^ (i as u32 + 1) * 14791;
        }
        self.target = source.power.map(|x| x.sqrt().min(0.65));
        let speed = source.speed / source.power.iter().sum::<f32>().max(1e-10);
        self.band = low_pass([2100., 5300., 1400.][i]);
        // Vortex shedding across a roughly 9 mm wire.
        self.step = if i == 2 {
            (speed * 0.2 / 0.009).clamp(55., 1500.) * std::f32::consts::TAU
                / crate::SAMPLE_RATE as f32
        } else {
            0.
        };
    }

    pub fn mix(&mut self, out: &mut [f32; 2]) {
        if self.level == [0.; 2] && self.target == [0.; 2] {
            return;
        }
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        let noise = self.seed as i32 as f32 / 2147483648.;
        self.low += self.band * (noise - self.low);
        self.high += 0.037 * (self.low - self.high);
        let mut pressure = self.low - self.high;
        if self.step > 0. {
            self.velocity = 0.997 * self.velocity - self.step * self.tone + 0.014 * noise;
            self.tone += self.step * self.velocity;
            pressure += self.tone;
        }
        for (i, x) in out.iter_mut().enumerate() {
            self.level[i] += 0.0005 * (self.target[i] - self.level[i]);
            if self.level[i] < 1e-8 && self.target[i] == 0. {
                self.level[i] = 0.;
            }
            *x += self.level[i] * pressure;
        }
    }
}
