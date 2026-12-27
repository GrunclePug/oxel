//! Rolling, sliding and loose grains from the loaded contact patches.

use super::motor::{RATE, Ring, follow, noise};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Road {
    /// Rolling and sliding speeds in m/s.
    pub speed: f32,
    pub slip: f32,
    /// Fractions of normal load on asphalt, gravel, sand, dirt, mud and
    /// snow. An airborne vehicle has zero load on every surface.
    pub weight: [f32; 6],
}

#[derive(Default)]
struct Tone(f32);

impl Tone {
    fn sample(&mut self, hz: f32) -> f32 {
        self.0 += hz / RATE;
        if self.0 >= 1.0 {
            self.0 -= 1.0;
        }
        // Round off the corners of a triangle to leave a few odd harmonics.
        let x = 4.0 * (self.0 - 0.5).abs() - 1.0;
        x * (1.5 - 0.5 * x * x)
    }
}

pub struct Tyres {
    target: Road,
    road: Road,
    seed: u32,
    bands: [f32; 4],
    tread: Tone,
    squeal: Tone,
    stone: Ring,
    clod: Ring,
    snow: Ring,
    filtered: f32,
    mean: f32,
}

impl Tyres {
    pub fn new(seed: u32) -> Self {
        Self {
            target: Road::default(),
            road: Road::default(),
            seed: (seed ^ 0x243f_6a88).max(1),
            bands: [0.0; 4],
            tread: Tone::default(),
            squeal: Tone::default(),
            stone: Ring::default(),
            clod: Ring::default(),
            snow: Ring::default(),
            filtered: 0.0,
            mean: 0.0,
        }
    }

    pub fn tune(&mut self, road: Road) {
        if !(road.speed.is_finite()
            && road.slip.is_finite()
            && road.weight.into_iter().all(f32::is_finite))
        {
            self.target = Road::default();
            return;
        }
        self.target.speed = road.speed.abs().min(150.0);
        self.target.slip = road.slip.abs().min(150.0);
        self.target.weight = road.weight.map(|w| w.clamp(0.0, 1.0));
    }

    /// Four low-pass taps split a common roughness signal into rumble,
    /// scrub and hiss. Approximate corner frequencies 40, 230, 975, 3900 Hz.
    fn texture(&mut self) -> [f32; 3] {
        let roughness = noise(&mut self.seed);
        for (band, pole) in self.bands.iter_mut().zip([0.005, 0.03, 0.12, 0.4]) {
            *band += pole * (roughness - *band);
        }
        let [slow, low, mid, high] = self.bands;
        [1.3 * (low - slow), 0.63 * (mid - low), 0.44 * (high - mid)]
    }

    /// Random spacing in metres makes the event rate follow the ground
    /// travelled, including the distance dug out by a spinning tyre.
    fn grains(&mut self, travel: f32) -> f32 {
        let [_, gravel, _, dirt, mud, snow] = self.road.weight;
        let stones = gravel + 0.26 * dirt;
        let clods = mud + 0.47 * dirt;
        let chance = (noise(&mut self.seed) + 1.0) * 0.5;
        let stone_end = 7.0 * stones * travel;
        let clod_end = stone_end + 2.0 * clods * travel;
        if chance < stone_end {
            let hz = 1550.0 + 1120.0 * noise(&mut self.seed);
            let force = 0.19 + 0.15 * noise(&mut self.seed);
            self.stone.strike(hz, 0.0025, force);
        } else if chance < clod_end {
            let hz = 170.0 + 90.0 * noise(&mut self.seed);
            let force = 0.17 + 0.12 * noise(&mut self.seed);
            self.clod.strike(hz, 0.011, force);
        } else if chance < clod_end + 4.0 * snow * travel {
            let hz = 640.0 + 230.0 * noise(&mut self.seed);
            self.snow.strike(hz, 0.008, 0.09);
        }
        self.stone.sample() + self.clod.sample() + self.snow.sample()
    }

    /// One mono sample at 48 kHz.
    pub fn sample(&mut self) -> f32 {
        let r = &mut self.road;
        follow(&mut r.speed, self.target.speed);
        follow(&mut r.slip, self.target.slip);
        for (w, target) in r.weight.iter_mut().zip(self.target.weight) {
            follow(w, target);
        }
        let [asphalt, gravel, sand, dirt, mud, snow] = r.weight;
        let speed = r.speed;
        let slip = (r.slip - 0.18).max(0.0);
        let load: f32 = r.weight.iter().sum();
        if (speed < 0.001 && slip == 0.0) || load == 0.0 {
            self.stone = Ring::default();
            self.clod = Ring::default();
            self.snow = Ring::default();
            return self.output(0.0);
        }
        let [rumble, scrub, hiss] = self.texture();
        let distance = speed + slip;
        let roll = 1.65 * distance / (distance + 10.0);
        let skid = slip / (slip + 3.0);
        let grains = self.grains(distance / RATE) * load;
        // Tread blocks 35 mm apart. Small pitch changes break up the
        // steady whine as rubber catches and releases against stone.
        let tread = self.tread.sample(speed / 0.035 * (1.0 + 0.6 * rumble));
        let squeal = self.squeal.sample(680.0 + 530.0 * skid + 840.0 * rumble);
        let hard = 0.68 * rumble + 0.39 * scrub + 0.043 * tread;
        let loose = 0.57 * rumble + 0.42 * scrub + 0.18 * hiss;
        let fine = 0.21 * rumble + 0.43 * scrub + 0.55 * hiss;
        let earth = 0.79 * rumble + 0.24 * scrub;
        let wet = 0.44 * rumble + 0.26 * hiss;
        let crust = 0.65 * scrub + 0.21 * hiss;
        let rolling =
            asphalt * hard + gravel * loose + sand * fine + dirt * earth + mud * wet + snow * crust;
        let sliding = asphalt * (0.23 * squeal + 0.67 * hiss)
            + (gravel + sand + dirt + mud + snow) * (0.8 * scrub + 0.54 * hiss);
        self.output(roll * (rolling + grains) + skid * sliding)
    }

    // Dull the very highest frequencies and remove the pressure offset
    // from the repeated positive impacts, particularly on soft mud.
    fn output(&mut self, pressure: f32) -> f32 {
        self.filtered += 0.34 * (pressure - self.filtered);
        self.mean += 0.0014 * (self.filtered - self.mean);
        if pressure == 0.0 && self.filtered.abs() + self.mean.abs() < 1e-7 {
            self.filtered = 0.0;
            self.mean = 0.0;
        }
        self.filtered - self.mean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn energy(tyres: &mut Tyres) -> f32 {
        (0..24_000)
            .map(|_| {
                let s = tyres.sample();
                assert!(s.abs() < 1.0);
                s * s
            })
            .sum::<f32>()
            / 24_000.0
    }

    #[test]
    fn every_surface_rolls_and_slides_but_airborne_wheels_fade_to_silence() {
        for i in 0..6 {
            let mut tyres = Tyres::new(8);
            let mut road = Road::default();
            road.weight[i] = 1.0;
            tyres.tune(road);
            assert_eq!(energy(&mut tyres), 0.0);
            road.speed = 15.0;
            tyres.tune(road);
            let rolling = energy(&mut tyres);
            assert!(rolling > 0.001);
            road.slip = 10.0;
            tyres.tune(road);
            assert!(energy(&mut tyres) > 1.5 * rolling);
            road.weight[i] = 0.0;
            tyres.tune(road);
            energy(&mut tyres);
            assert_eq!(tyres.sample(), 0.0);
        }
    }
}
