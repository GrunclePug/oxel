//! Integrate sound power over a line or area on the world thread. The
//! average arrival direction shortens as the source surrounds the head.
//! Use the remaining power for independent sound in the two ears.
use crate::{Falloff, Listener, live::low_pass, spatial_gains};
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
        let gains = spatial_gains(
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

#[derive(Default)]
struct Stream {
    low: f32,
    high: f32,
    screened: f32,
}
impl Stream {
    fn sample(&mut self, seed: &mut u32, band: f32, cover: f32) -> f32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        let noise = *seed as i32 as f32 / 2147483648.;
        self.low += band * (noise - self.low);
        self.high += 0.023 * (self.low - self.high);
        let sample = self.low - self.high;
        self.screened += 0.09942 * (sample - self.screened);
        sample + cover * (self.screened - sample)
    }
}

#[derive(Default)]
pub(crate) struct Rustle {
    seed: u32,
    target: [f32; 4],
    level: [f32; 4],
    band: f32,
    streams: [Stream; 3],
    tone: f32,
    velocity: f32,
    step: f32,
    cover: f32,
    blocked: f32,
}
impl Rustle {
    pub fn tune(&mut self, source: Source, i: usize) {
        if self.seed == 0 {
            self.seed = 0xb257_8451 ^ ((i as u32 + 1) * 14791);
        }
        let total = source.power.iter().sum::<f32>().max(1e-10);
        let direct = (source.arrival.length() / total).min(1.);
        self.blocked = source.covered / total;
        let diffuse = (1. - direct * direct).sqrt();
        for side in 0..2 {
            let level = source.power[side].sqrt().min(0.65);
            self.target[side] = direct * level;
            self.target[2 + side] = diffuse * level;
        }
        let speed = source.speed / total;
        self.band = low_pass([2100., 5300., 1400., 1050., 4300., 650., 3350.][i]);
        // Vortex shedding across a roughly 9 mm wire.
        self.step = if i == 2 {
            (speed * 0.2 / 0.009).clamp(55., 1500.) * std::f32::consts::TAU
                / crate::SAMPLE_RATE as f32
        } else {
            0.
        };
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
        let mut common = self.streams[0].sample(&mut self.seed, self.band, self.cover);
        if self.step > 0. {
            self.velocity = 0.997 * self.velocity - self.step * self.tone + 0.035 * common;
            self.tone += self.step * self.velocity;
            common += self.tone;
        }
        for (i, x) in out.iter_mut().enumerate() {
            let side = self.streams[i + 1].sample(&mut self.seed, self.band, self.cover);
            *x += self.level[i] * common + self.level[i + 2] * side;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            let mut r = Rustle::default();
            r.tune(s, 3);
            r.target
        };
        let near = river(-1., false);
        let far = river(-90., false);
        assert!(near[2] > near[0] && far[2] < 0.2 * far[0]);
        assert!(near[2] > 10. * far[0]);
        let hidden = river(-1., true);
        assert!(hidden[0] > 2. * hidden[1]);
    }
}
