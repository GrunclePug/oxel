//! Rolling, sliding and loose grains from the loaded contact patches.

use super::gravel::{D50, Gravel};
use super::motor::{RATE, follow, noise};
use super::{
    Chain, Footprint,
    passage::{Bike, Tread},
};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Road {
    /// Rolling and sliding speeds in m/s.
    pub speed: f32,
    pub slip: f32,
    /// Fractions of normal load on asphalt, gravel, sand, dirt, mud and
    /// snow. An airborne vehicle has zero load on every surface.
    pub weight: [f32; 6],
    /// Median exposed stone width in metres. Zero uses the vehicle road default.
    pub gravel_d50_m: f32,
    /// Fraction of water across the loaded contacts, from dry to saturated.
    pub wetness: f32,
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
    gravel: Gravel,
    mud: Tread,
    bike: Bike,
    poles: [f32; 3],
    patch: f32,
    lumps: f32,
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
            gravel: Gravel::default(),
            mud: Tread::default(),
            bike: Bike::default(),
            poles: [0.; 3],
            patch: 0.,
            lumps: 0.,
            filtered: 0.0,
            mean: 0.0,
        }
    }

    #[cfg(test)]
    fn tune(&mut self, road: Road) {
        self.contacts(road, &[], None);
    }
    pub fn contacts(&mut self, road: Road, feet: &[Footprint], chain: Option<Chain>) {
        if !(road.speed.is_finite()
            && road.slip.is_finite()
            && road.wetness.is_finite()
            && road.gravel_d50_m.is_finite()
            && road.weight.into_iter().all(f32::is_finite))
        {
            self.mud = Tread::default();
            self.bike = Bike::default();
            self.target = Road {
                gravel_d50_m: D50,
                ..Road::default()
            };
            return;
        }
        self.target.speed = road.speed.abs().min(150.0);
        self.target.slip = road.slip.abs().min(150.0);
        self.target.weight = road.weight.map(|w| w.clamp(0.0, 1.0));
        self.target.wetness = road.wetness.clamp(0., 1.);
        self.mud.tune(&self.target, feet, self.seed);
        // Recorded clods have their own tails, also after a wheel lifts.
        self.target.weight[4] = 0.;
        self.bike.tune(&mut self.target, chain, self.seed);
        if self.target.weight[1] > 0. {
            self.target.gravel_d50_m = if road.gravel_d50_m > 0. {
                road.gravel_d50_m.clamp(0.005, 0.08)
            } else {
                D50
            };
            self.poles = Gravel::poles(
                self.target.speed.max(self.target.slip),
                self.target.gravel_d50_m,
            );
            if self.road.weight[1] == 0. {
                self.gravel = Gravel::default();
                self.road.gravel_d50_m = self.target.gravel_d50_m;
            }
        }
    }

    /// Four low-pass taps split a common roughness signal into rumble,
    /// scrub and hiss. Approximate corner frequencies 40, 230, 975, 3900 Hz.
    fn texture(&mut self) -> [f32; 4] {
        let roughness = noise(&mut self.seed);
        for (band, pole) in self.bands.iter_mut().zip([0.005, 0.03, 0.12, 0.4]) {
            *band += pole * (roughness - *band);
        }
        let [slow, low, mid, high] = self.bands;
        [
            1.3 * (low - slow),
            0.63 * (mid - low),
            0.44 * (high - mid),
            0.28 * (roughness - high),
        ]
    }

    // Changes in compaction across a patch modulate several bands at
    // once. Lumps accumulate and crumble over the next few centimetres.
    fn texture_gain(&mut self, speed: f32) -> (f32, f32) {
        let n = noise(&mut self.seed);
        let travel = speed / RATE;
        let pole = (travel / 0.32).min(1.);
        self.patch += pole * (n - self.patch);
        let density = 12. * travel;
        if (n + 1.) * 0.5 < density {
            self.lumps += 1.;
        }
        self.lumps *= 1. - (travel / 0.055).min(1.);
        let gain = (1. + 20. * self.patch).clamp(0.25, 2.);
        (gain, self.lumps.min(3.))
    }

    /// One mono sample at 48 kHz.
    pub fn drive(&mut self) -> f32 {
        self.bike.drive()
    }

    pub fn sample(&mut self) -> f32 {
        let r = &mut self.road;
        follow(&mut r.speed, self.target.speed);
        follow(&mut r.slip, self.target.slip);
        for (w, target) in r.weight.iter_mut().zip(self.target.weight) {
            follow(w, target);
        }
        let [asphalt, gravel, sand, dirt, _, snow] = r.weight;
        let speed = r.speed;
        let slip = (r.slip - 0.18).max(0.0);
        let load: f32 = r.weight.iter().sum();
        if (speed < 0.001 && slip == 0.0) || load == 0.0 {
            self.gravel = Gravel::default();
            self.lumps = 0.;
            self.patch = 0.;
            return self.output(0.0) + self.mud.sample() + self.bike.tyre();
        }
        follow(&mut r.wetness, self.target.wetness);
        let wet = r.wetness;
        let [rumble, scrub, hiss, spray] = self.texture();
        let distance = speed + slip;
        let roll = 1.65 * distance / (distance + 10.0);
        let skid = slip / (slip + 3.0);
        let (patch, lumps) = self.texture_gain(speed.max(slip));
        // Tread blocks 35 mm apart. Small pitch changes break up the
        // steady whine as rubber catches and releases against stone.
        let tread = self
            .tread
            .sample(speed / 0.035 * (1.0 + 0.6 * rumble + 0.07 * (patch - 1.)));
        let squeal = self.squeal.sample(680.0 + 530.0 * skid + 840.0 * rumble);
        let hard = (0.32 * rumble + 0.53 * scrub + 0.17 * spray + 0.32 * hiss + 0.011 * tread)
            * (0.45 + 0.55 * patch)
            + wet * patch * (0.34 * hiss + 0.74 * spray);
        let slide =
            (1. - 0.82 * wet) * (0.19 * squeal + 0.63 * hiss) + wet * (0.52 * spray + 0.35 * scrub);
        let loose = if gravel > 0. {
            follow(&mut self.road.gravel_d50_m, self.target.gravel_d50_m);
            self.gravel
                .sample(&mut self.seed, &self.road, skid, self.poles)
        } else {
            0.
        };
        // Fines shear continuously. Larger clods release in bursts, and
        // water damps the trailing scrape. Snow fractures through the crust.
        let shear = patch * (1. - 0.48 * wet);
        let fine = 0.14 * rumble + 0.47 * scrub + shear * (0.59 * hiss - 0.12 * spray);
        let earth = 0.23 * rumble
            + (0.49 + 0.49 * lumps) * (0.39 * scrub + shear * (0.62 * hiss + 0.21 * spray));
        let crust =
            0.37 * rumble + (0.55 + 0.46 * lumps) * (0.63 * scrub + 0.18 * hiss + 0.06 * spray);
        let rolling = asphalt * hard + gravel * loose + sand * fine + dirt * earth + snow * crust;
        let sliding = asphalt * slide
            + sand * shear * (0.6 * hiss + 0.62 * spray)
            + dirt * (0.52 * scrub + 0.56 * shear * hiss)
            + snow * (0.59 * crust + 0.38 * shear * spray);
        self.output(roll * rolling + skid * sliding) + self.mud.sample() + self.bike.tyre()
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
                assert!(s.abs() < 1.0, "{s} at {:?}", tyres.road);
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

    fn rolling(speed: f32) -> Road {
        Road {
            speed,
            weight: [0., 1., 0., 0., 0., 0.],
            ..Default::default()
        }
    }

    #[test]
    fn gravel_crunches_without_isolated_notes() {
        // A bubble lasts only a few milliseconds. Looking for a fixed
        // frequency over a whole drive would miss every one of them.
        let mut tyres = Tyres::new(0xf109_0d41);
        tyres.tune(rolling(15.));
        const N: usize = 240;
        let angle = std::f32::consts::TAU / N as f32;
        let window: [f32; N] = std::array::from_fn(|i| 0.5 - 0.5 * libm::cosf(i as f32 * angle));
        let mut notes = 0;
        for _ in 0..600 {
            let frame = window.map(|w| w * tyres.sample());
            let power: [f32; 20] = std::array::from_fn(|k| {
                let coeff = 2. * libm::cosf((k + 1) as f32 * angle);
                let (mut a, mut b) = (0., 0.);
                for x in frame {
                    (a, b) = (x + coeff * a - b, a);
                }
                a * a + b * b - coeff * a * b
            });
            let peak = power[2..14].iter().copied().fold(0., f32::max);
            if peak > 0.36 * power.iter().sum::<f32>() {
                notes += 1;
            }
        }
        println!("{notes} tone-dominated frames of 600");
        assert!(notes < 30, "{notes} of 600 frames dominated by a tone");
    }

    #[test]
    fn rolling_gravel_leaves_room_for_the_engine() {
        let mut tyres = Tyres::new(0xf109_0d41);
        tyres.tune(rolling(15.));
        let mut low = 0.;
        let mut bass = 0.;
        let mut total = 0.;
        let mut edge = 0.;
        let mut last = 0.;
        for _ in 0..48_000 {
            let s = tyres.sample();
            low += 0.032 * (s - low); // 250 Hz
            bass += low * low;
            total += s * s;
            edge += (s - last) * (s - last);
            last = s;
        }
        println!(
            "low fraction {}, first difference {}",
            bass / total,
            edge / total
        );
        assert!(bass < 0.32 * total && edge > 0.055 * total);
    }

    #[test]
    fn gravel_contacts_follow_distance_and_grading() {
        for speed in [5., 15., 25.] {
            let mut tyres = Tyres::new(86);
            tyres.tune(rolling(speed));
            energy(&mut tyres);
            let start = tyres.gravel.hits;
            energy(&mut tyres);
            let per_metre = (tyres.gravel.hits - start) as f32 / (0.5 * speed);
            println!("{speed} m/s, {per_metre:.1} contacts per metre");
            assert!(
                (380.0..480.0).contains(&per_metre),
                "{speed} m/s, {per_metre} per metre"
            );
            tyres.tune(Road {
                gravel_d50_m: 0.04,
                ..rolling(speed)
            });
            let start = tyres.gravel.hits;
            energy(&mut tyres);
            let coarse = (tyres.gravel.hits - start) as f32 / (0.5 * speed);
            assert!(coarse < 0.65 * per_metre && coarse > 160.);
        }
    }

    #[test]
    fn gravel_changes_do_not_step_the_wave_at_a_tick() {
        let mut dry = Tyres::new(15);
        let mut changed = Tyres::new(15);
        for tyres in [&mut dry, &mut changed] {
            tyres.tune(rolling(15.));
        }
        for _ in 0..800 {
            assert_eq!(dry.sample(), changed.sample());
        }
        changed.tune(Road {
            wetness: 1.,
            gravel_d50_m: 0.045,
            ..rolling(15.)
        });
        let step = (dry.sample() - changed.sample()).abs();
        assert!(step < 0.001, "step {step}");
    }

    #[test]
    fn water_on_asphalt_adds_spray_and_quiets_the_skid() {
        let render = |wetness, slip| {
            let mut tyres = Tyres::new(123);
            tyres.tune(Road {
                wetness,
                slip,
                speed: 15.,
                weight: [1., 0., 0., 0., 0., 0.],
                ..Road::default()
            });
            let mut edge = 0.;
            let mut sum = 0.;
            let mut last = 0.;
            for _ in 0..48_000 {
                let x = tyres.sample();
                edge += (x - last) * (x - last);
                last = x;
                sum += x * x;
            }
            (sum, edge)
        };
        assert!(render(1., 0.).1 > 2. * render(0., 0.).1);
        assert!(render(1., 10.).0 < render(0., 10.).0);
    }

    #[test]
    fn entering_wet_gravel_does_not_soak_the_other_wheels_in_one_sample() {
        let mut tyres = Tyres::new(8);
        tyres.tune(Road {
            speed: 12.,
            weight: [1., 0., 0., 0., 0., 0.],
            ..Default::default()
        });
        energy(&mut tyres);
        tyres.tune(Road {
            speed: 12.,
            weight: [0.5, 0.5, 0., 0., 0., 0.],
            wetness: 0.5,
            ..Default::default()
        });
        tyres.sample();
        assert!(tyres.road.wetness < 0.01);
        energy(&mut tyres);
        assert!(tyres.road.wetness > 0.49);
    }

    #[test]
    fn wet_stones_lose_treble() {
        let treble = |wetness| {
            let mut tyres = Tyres::new(1);
            tyres.tune(Road {
                wetness,
                ..rolling(15.)
            });
            let mut last = 0.;
            let mut sum = 0.;
            for _ in 0..24_000 {
                let s = tyres.sample();
                sum += (s - last) * (s - last);
                last = s;
            }
            sum
        };
        assert!(treble(1.) < 0.5 * treble(0.));
    }

    #[test]
    fn gravel_level_tracks_motion_at_any_tick_rate_without_allocating() {
        let render = |hz| {
            let mut tyres = Tyres::new(134);
            let mut sum = 0.;
            let stats = allocation_counter::measure(|| {
                for tick in 0..2 * hz {
                    let t = (tick as f32 + 0.5) / hz as f32;
                    let mut road = rolling(5. + 10. * t);
                    road.slip = 8. * (1. - t).max(0.);
                    tyres.tune(road);
                    for _ in 0..48_000 / hz {
                        let s = tyres.sample();
                        sum += s * s;
                    }
                }
            });
            assert_eq!(stats.count_total, 0);
            sum
        };
        let reference = render(240);
        for hz in [15, 30, 60, 120] {
            let db = 10. * libm::log10f(render(hz) / reference);
            println!("{hz} ticks/s, {db:.3} dB from 240 ticks/s");
            assert!(db.abs() < 0.5, "{hz} ticks/s changed level by {db} dB");
        }
    }
}
