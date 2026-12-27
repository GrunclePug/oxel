//! Aggregate stone contacts. Three size classes share the tyre, so that
//! increasing the number of contacts never requires extra voices.
use crate::Road;
use crate::motor::{RATE, follow, noise};

pub(super) const D50: f32 = 0.0187;

#[derive(Default)]
struct Pulse {
    fast: f32,
    slow: f32,
    pole: f32,
}

impl Pulse {
    // Two cascaded integrators round each impulse. A new hit adds to
    // everything still ringing in this size class.
    fn sample(&mut self, impulse: f32, pole: f32) -> f32 {
        follow(&mut self.pole, pole);
        if impulse == 0. && self.fast.abs() + self.slow.abs() < 1e-12 {
            self.fast = 0.;
            self.slow = 0.;
            return 0.;
        }
        self.fast += self.pole * (impulse - self.fast);
        self.slow += self.pole * (self.fast - self.slow);
        self.slow
    }
}

#[derive(Default)]
pub(super) struct Gravel {
    pulses: [Pulse; 3],
    cluster: f32,
    drift: f32,
    tread: f32,
    casing: f32,
    bottom: f32,
    grit: f32,
    shoulder: f32,
    fines: f32,
    scratch: f32,
    scatter: f32,
    #[cfg(test)]
    pub hits: u32,
}

impl Gravel {
    pub fn poles(speed: f32, d: f32) -> [f32; 3] {
        // Hertz (1882), elastic sphere against a bed. Substituting
        // m = pi*rho*d³/6, rho = 2650 kg/m³, effective modulus 15 GPa,
        // gives t = 0.00507 d v^(-1/5). Take 10% of travel speed normal
        // to the local facets. Five filter time constants span the pulse.
        let samples = RATE * 0.00507 * d * libm::powf((speed * 0.1).max(0.1), -0.2);
        // Count quantiles around D50, after Buffin-Bélanger et al. (2006),
        // River Lune Table 1 (D16, D50, D84 = 10, 17, 33 mm).
        [10. / 17., 1., 33. / 17.].map(|scale| 1. - libm::expf(-5. / (samples * scale)))
    }

    pub fn sample(&mut self, seed: &mut u32, road: &Road, skid: f32, poles: [f32; 3]) -> f32 {
        // About eight exposed contact lines across the tread. Coarse
        // stone leaves fewer contacts per metre.
        let density = (8. / road.gravel_d50_m).clamp(220., 800.);
        let rate = road.speed.max(road.slip) * density / RATE;
        let mut forces = [0.; 3];
        // Above one contact per sample, combine their independent energies.
        if (noise(seed) + 1.) * 0.5 < rate {
            let rank = noise(seed);
            let bin = if rank < -0.5 {
                0
            } else if rank < 0.5 {
                1
            } else {
                2
            };
            let force = noise(seed);
            forces[bin] = force * force.abs() * [0.5, 0.82, 1.27][bin] * rate.max(1.).sqrt();
            #[cfg(test)]
            {
                self.hits += 1;
            }
        }
        let mut strike = 0.;
        for ((pulse, force), pole) in self.pulses.iter_mut().zip(forces).zip(poles) {
            strike += pulse.sample(force, pole);
        }

        // A patch of loose stones gives several sharp breaks in succession.
        // Correlate the bands over the passage of the patch and over the
        // longer variations in compaction along the road.
        let pace = (road.speed.max(road.slip) / 15.).clamp(0.55, 1.7);
        self.cluster += 0.003 * pace * (noise(seed) - self.cluster);
        self.drift += 0.0003 * (noise(seed) - self.drift);
        let crunch = (1. + 19. * self.cluster + 54. * self.drift).clamp(0.19, 1.85);

        // Low, broad response of the casing to changes in ground height.
        self.tread += 0.024 * (noise(seed) - self.tread);
        self.casing += 0.017 * (self.tread - self.casing);
        self.bottom += 0.005 * (self.casing - self.bottom);
        let body = (self.casing - self.bottom) * (0.29 + 0.71 * crunch) * (1. + 0.22 * skid);

        // Shorter stone-on-stone path through the shoulder. Sliding frees
        // more fines and water softens their edges.
        self.grit += 0.29 * (strike - self.grit);
        self.shoulder += 0.155 * (self.grit - self.shoulder);
        let sharp = self.grit - self.shoulder;
        // The fragments continue to drag after each blow. Sum the energy
        // of their independent scratches with a 17 ms release.
        self.fines += 0.0012 * (strike * strike - self.fines);
        if self.fines < 1e-12 {
            self.fines = 0.;
        }
        self.scratch += 0.65 * (noise(seed) - self.scratch);
        // Small fragments escape in separate clusters. Their treble
        // persists across gaps in the larger stone impacts.
        self.scatter += 0.0015 * pace * (noise(seed) - self.scatter);
        let fragments = (0.34 + 29. * self.scatter).clamp(0.04, 1.1);
        let drag = self.scratch * self.fines.sqrt() * (fragments + 1.1 * skid);
        // The fines can still scrape while a larger patch unloads.
        let scrape = sharp * (1. + 0.72 * skid) * crunch + drag * (0.33 + 0.67 * crunch);
        0.59 * body + 0.58 * (1. - 0.55 * road.wetness) * scrape / (rate + 0.02).sqrt()
    }
}
