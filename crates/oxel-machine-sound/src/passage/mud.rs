//! Compression, sealing and shear. The marks on the bed provide depth and
//! contact area. A film of free water lets air into a withdrawing print.
use super::{Choices, Overlap, Passage};
use crate::{
    Footprint,
    motor::{RATE, noise},
    tyres::Road,
};
use oxel_audio::live::{
    calls::Kind,
    impacts::{Mud, MudAction},
};

#[derive(Default)]
pub(crate) struct Earth {
    firm: Choices,
    soft: Choices,
    suck: Choices,
    spray: Choices,
    roll: Choices,
}

struct Mix {
    soft: f32,
    seal: f32,
    spatter: f32,
    rate: f32,
}

impl Mix {
    fn new(m: Mud) -> Self {
        // Volume under the patch. A sole sunk one centimetre displaces
        // roughly a third of a litre. Thicker plugs move more slowly.
        let litres = 1000. * m.area.min(0.4) * m.sunk.clamp(0., 0.25);
        let plug = litres / (0.24 + litres);
        let wet = ((m.wetness - 0.30) / 0.63).clamp(0., 1.);
        let free = m.water.max(0.) / (0.008 + m.water.max(0.));
        let speed = m.speed / (1. + m.speed);
        Self {
            soft: wet * (0.64 + 0.36 * plug),
            seal: wet * (0.16 + 0.84 * plug) * (1. - 0.84 * free),
            spatter: wet * (0.23 + 0.77 * free) * (0.25 + 0.75 * speed),
            rate: 1.02 + 0.17 * speed - 0.21 * plug,
        }
    }
}

impl Earth {
    pub fn sound(&mut self, m: Mud, serial: u64) -> Option<Passage> {
        if ![m.area, m.load, m.sunk, m.speed, m.water, m.wetness]
            .into_iter()
            .all(f32::is_finite)
            || m.area <= 0.
            || m.speed <= 0.
        {
            return None;
        }
        let mut seed = ((serial as u32).wrapping_mul(0x9e37_79b9)
            ^ m.speed.to_bits()
            ^ m.sunk.to_bits().rotate_left(17))
        .max(1);
        let mut p = Passage::default();
        let mix = Mix::new(m);
        let rate = mix.rate + 0.058 * noise(&mut seed);
        // Boot, skid or body. A light load can still pull a plug out
        // at toe-off, when the reaction has nearly fallen to zero.
        let size = (m.area.min(0.4) / 0.032).sqrt();
        let speed = m.speed.min(20.);
        let strength = (size * speed * (0.35 + m.load.clamp(0., 4000.) / 800.)).sqrt();
        let gain = (0.69 + 0.035 * noise(&mut seed)) * strength / (0.68 + strength);
        if m.action == MudAction::Pull {
            if mix.seal > 0. {
                // Wet earth stretches before the cavity vents. Use the
                // time to withdraw the embedded part, up to a tenth second.
                let release = (m.sunk.max(0.) / speed).min(0.1);
                let take = self.soft.draw(Kind::MudChurn, &mut seed);
                p.add(take, gain * 0.58 * mix.seal.sqrt(), rate, 0.);
                let take = self.suck.draw(Kind::MudPull, &mut seed);
                p.add(take, gain * 1.08 * mix.seal.sqrt(), rate, release);
            }
        } else {
            let firm = if m.action == MudAction::Press {
                self.firm.draw(Kind::MudPress, &mut seed)
            } else {
                self.roll.draw(Kind::Tread, &mut seed)
            };
            p.add(firm, gain * (1. - mix.soft).sqrt(), rate, 0.);
            if mix.soft > 0. {
                let take = self.soft.draw(Kind::MudChurn, &mut seed);
                p.add(take, gain * mix.soft.sqrt(), rate, 0.006);
            }
        }
        if mix.spatter > 0. {
            let take = self.spray.draw(Kind::MudSpatter, &mut seed);
            let delay = (m.sunk.max(0.) / speed).min(0.12) + 0.04;
            p.add(
                take,
                gain * mix.spatter,
                1. + 0.10 * noise(&mut seed),
                delay,
            );
        }
        (p.count != 0).then_some(p)
    }
}

/// In a tyre print blocks enter and peel away at opposite edges. Several
/// tyres share the vehicle's acoustic centre. Keep departures separate.
#[derive(Default)]
pub(crate) struct Tread {
    earth: Earth,
    pressed: [Option<Mud>; 6],
    running: Option<Roll>,
    bursts: Overlap,
    left: f32,
    seed: u32,
}

struct Roll {
    mix: Mix,
    gain: f32,
    // Fraction of a new strip cleared per sample, and time over the patch.
    advance: f32,
    delay: f32,
}

impl Tread {
    pub fn tune(&mut self, road: &Road, feet: &[Footprint], seed: u32) {
        if self.seed == 0 {
            self.seed = seed.max(1);
        }
        let mut patch = Mud {
            action: MudAction::Shear,
            load: 0.,
            area: 0.,
            speed: 0.,
            sunk: 0.,
            water: 0.,
            wetness: 0.,
        };
        let (mut length, mut slip) = (0., 0.);
        for (old, f) in self.pressed.iter_mut().zip(feet) {
            let load = f.load * (1. - f.afloat).clamp(0., 1.);
            if f.material != 4
                || load <= 0.
                || ![
                    load, f.length, f.width, f.speed, f.slip, f.sunk, f.water, f.wetness,
                ]
                .into_iter()
                .all(f32::is_finite)
            {
                if let Some(mut m) = old.take() {
                    m.action = MudAction::Pull;
                    m.speed = (0.34 * m.speed).clamp(0.15, 3.);
                    if let Some(p) = self.earth.sound(m, u64::from(self.seed)) {
                        self.bursts.add(p);
                    }
                }
                continue;
            }
            let m = Mud {
                action: MudAction::Shear,
                load,
                area: (f.width * f.length).clamp(0.002, 0.2),
                speed: f.speed.abs().max(f.slip.abs()),
                sunk: f.sunk,
                water: f.water,
                wetness: f.wetness,
            };
            *old = Some(m);
            patch.load += load;
            patch.area += load * m.area;
            patch.speed += load * m.speed;
            patch.sunk += load * m.sunk;
            patch.water += load * m.water;
            patch.wetness += load * m.wetness;
            length += load * f.length;
            slip += load * f.slip.abs();
        }
        if patch.load > 0. {
            patch.area /= patch.load;
            patch.speed /= patch.load;
            patch.sunk /= patch.load;
            patch.water /= patch.load;
            patch.wetness /= patch.load;
            length /= patch.load;
            slip /= patch.load;
        } else {
            // Hand-authored roads can supply the surface without wheels.
            patch.area = 0.035;
            patch.wetness = road.wetness;
            patch.speed = road.speed.max(road.slip);
            slip = road.slip;
            length = 0.2;
        }
        let speed = patch.speed.min(80.);
        if road.weight[4] <= 0. || speed < 0.04 {
            self.running = None;
            self.left = 0.;
            return;
        }
        let skid = slip / (3. + slip);
        let span = length.clamp(0.06, 0.45);
        self.running = Some(Roll {
            mix: Mix::new(patch),
            gain: road.weight[4].sqrt() * (speed / (4. + speed)).sqrt() * (0.51 + 0.44 * skid),
            advance: speed / ((span + 0.084 * speed) * RATE),
            delay: (span / speed).min(0.15),
        });
    }

    pub fn sample(&mut self) -> f32 {
        if let Some(roll) = &self.running {
            self.left -= roll.advance;
            if self.left <= 0. {
                self.left += 1. + 0.30 * noise(&mut self.seed);
                let mut p = Passage::default();
                let mix = &roll.mix;
                let gain = roll.gain * (1. + 0.15 * noise(&mut self.seed));
                let rate = mix.rate + 0.09 * noise(&mut self.seed);
                let take = self.earth.roll.draw(Kind::Tread, &mut self.seed);
                p.add(take, gain * (1. - 0.9 * mix.soft).sqrt(), rate, 0.);
                if mix.soft > 0. {
                    let take = self.earth.soft.draw(Kind::MudChurn, &mut self.seed);
                    p.add(take, gain * mix.soft.sqrt(), rate, 0.);
                    if noise(&mut self.seed) < mix.seal - mix.spatter {
                        let take = self.earth.suck.draw(Kind::MudPull, &mut self.seed);
                        p.add(take, gain * mix.seal.sqrt(), rate, roll.delay);
                    } else {
                        let take = self.earth.spray.draw(Kind::MudSpatter, &mut self.seed);
                        p.add(take, gain * mix.spatter, rate, roll.delay);
                    }
                }
                self.bursts.add(p);
            }
        }
        self.bursts.sample()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sticky() -> Mud {
        Mud {
            action: MudAction::Pull,
            load: 550.,
            speed: 1.2,
            sunk: 0.04,
            area: 0.032,
            water: 0.,
            wetness: 0.88,
        }
    }

    #[test]
    fn a_deep_seal_pulls_harder_until_it_floods() {
        let m = sticky();
        let deep = Mix::new(m);
        let dry = Mix::new(Mud { wetness: 0.34, ..m });
        let shallow = Mix::new(Mud { sunk: 0.002, ..m });
        let flood = Mix::new(Mud { water: 0.031, ..m });
        assert!(deep.seal > 3. * dry.seal && deep.seal > 1.7 * shallow.seal);
        assert!(deep.seal > 2. * flood.seal && flood.spatter > 2. * deep.spatter);
        assert!(shallow.rate > deep.rate);
        let mut earth = Earth::default();
        for bad in [
            Mud { speed: 0., ..m },
            Mud {
                load: f32::NAN,
                ..m
            },
            Mud { area: 0., ..m },
        ] {
            assert!(earth.sound(bad, 2).is_none());
        }
        let lift = earth.sound(m, 3).unwrap();
        assert!(
            lift.count == 3
                && lift.layers[1].start > 0
                && lift.layers[1].start < lift.layers[2].start
        );
    }

    #[test]
    fn a_wheel_pulls_once_on_leaving_and_never_just_on_stopping() {
        // The actual sample timeline is the same under differently sized
        // simulation steps, including the fractional block at 144 Hz.
        let render = |hz: usize| {
            let mut tread = Tread::default();
            let mut pressures = Vec::new();
            for i in 0..4 * hz {
                let speed = if i < hz { 3.2 } else { 0. };
                let loaded = i < 2 * hz;
                let road = Road {
                    speed,
                    wetness: 0.9,
                    weight: [0., 0., 0., 0., f32::from(loaded), 0.],
                    ..Default::default()
                };
                let foot = Footprint {
                    speed,
                    material: 4,
                    load: if loaded { 2400. } else { 0. },
                    width: 0.22,
                    length: 0.18,
                    sunk: 0.036,
                    wetness: 0.9,
                    ..Default::default()
                };
                tread.tune(&road, &[foot], 55);
                for _ in i * 48_000 / hz..(i + 1) * 48_000 / hz {
                    pressures.push(tread.sample());
                }
            }
            pressures
        };
        let v = render(60);
        assert!(v[..48000].iter().any(|x| x.abs() > 0.005));
        assert!(v[91200..96000].iter().all(|&x| x == 0.));
        assert!(v[96000..120000].iter().any(|x| x.abs() > 0.005));
        assert!(v[144000..].iter().all(|&x| x == 0.));
        for hz in [30, 144] {
            assert!(v == render(hz), "{hz} Hz");
        }
    }
}
