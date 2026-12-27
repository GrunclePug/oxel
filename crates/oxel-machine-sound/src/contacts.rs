//! One-shot physical impacts: footsteps, knocks, stones against a floorpan,
//! splashes and hull slaps. One mono voice at 48 kHz; callers pool and
//! spatialize voices.

use std::f32::consts::TAU;

use crate::motor::{RATE, noise};

const MODES: usize = 8;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Material {
    Boot,
    Rubber,
    Gravel,
    #[default]
    Asphalt,
    Sand,
    Dirt,
    Mud,
    Snow,
    Wood,
    Crate,
    Metal,
    Car,
    Rock,
    Water,
    Hull,
    Floor,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Contact {
    /// Normal contact impulse, N·s. Zero or non-finite leaves the voice quiet.
    pub impulse: f32,
    /// Effective impacting mass, kg. Zero derives mass from impulse / speed.
    pub mass: f32,
    /// Relative normal closing speed, m/s.
    pub speed: f32,
    /// Relative tangential (sliding or scuffing) speed, m/s.
    pub tangent: f32,
    /// Colliding materials (order-independent).
    pub materials: [Material; 2],
    /// Surface moisture fraction, 0 (dry) to 1 (saturated).
    pub wetness: f32,
    /// Characteristic grain or stone diameter, m. Zero uses the material default.
    pub grain_m: f32,
    /// Reduced contact radius, m. Zero when the shape is unknown.
    pub radius: f32,
}

#[derive(Clone, Copy)]
struct MatSpec {
    /// Estimated contact modulus in GPa.
    stiffness: f32,
    ref_mass: f32,
    structural: bool,
    radiance: f32,
    default_grain_m: f32,
    granularity: f32,
    /// Estimated resonances (Hz, decay in seconds, relative pressure).
    modes: [(f32, f32, f32); 4],
}

const fn mat(
    stiffness: f32,
    ref_mass: f32,
    structural: bool,
    radiance: f32,
    default_grain_m: f32,
    granularity: f32,
    modes: [(f32, f32, f32); 4],
) -> MatSpec {
    MatSpec {
        stiffness,
        ref_mass,
        structural,
        radiance,
        default_grain_m,
        granularity,
        modes,
    }
}

fn spec(material: Material) -> MatSpec {
    match material {
        Material::Boot | Material::Rubber => mat(
            0.35,
            2.5,
            false,
            0.50,
            0.0,
            0.0,
            [
                (78.0, 0.032, 0.55),
                (148.0, 0.020, 0.45),
                (310.0, 0.011, 0.28),
                (680.0, 0.006, 0.16),
            ],
        ),
        Material::Gravel => mat(
            15.0,
            0.025,
            true,
            0.40,
            0.0187,
            1.0,
            [
                (115.0, 0.024, 0.35),
                (420.0, 0.010, 0.25),
                (1180.0, 0.005, 0.22),
                (2750.0, 0.003, 0.18),
            ],
        ),
        Material::Asphalt => mat(
            18.0,
            50.0,
            true,
            0.55,
            0.004,
            0.12,
            [
                (95.0, 0.026, 0.50),
                (265.0, 0.014, 0.38),
                (840.0, 0.007, 0.30),
                (2150.0, 0.004, 0.24),
            ],
        ),
        Material::Sand => mat(
            0.25,
            0.005,
            true,
            0.32,
            0.0012,
            0.95,
            [
                (68.0, 0.028, 0.45),
                (165.0, 0.014, 0.26),
                (410.0, 0.006, 0.12),
                (980.0, 0.003, 0.06),
            ],
        ),
        Material::Dirt => mat(
            0.40,
            20.0,
            true,
            0.46,
            0.010,
            0.58,
            [
                (74.0, 0.035, 0.55),
                (185.0, 0.018, 0.35),
                (470.0, 0.008, 0.18),
                (1050.0, 0.004, 0.09),
            ],
        ),
        Material::Mud => mat(
            0.08,
            15.0,
            true,
            0.40,
            0.016,
            0.45,
            [
                (62.0, 0.038, 0.52),
                (142.0, 0.022, 0.36),
                (320.0, 0.012, 0.20),
                (640.0, 0.007, 0.10),
            ],
        ),
        Material::Snow => mat(
            0.12,
            5.0,
            true,
            0.34,
            0.005,
            0.92,
            [
                (72.0, 0.024, 0.36),
                (210.0, 0.012, 0.22),
                (620.0, 0.006, 0.16),
                (1650.0, 0.003, 0.12),
            ],
        ),
        Material::Wood => mat(
            10.0,
            3.0,
            false,
            0.95,
            0.0,
            0.0,
            [
                (185.0, 0.075, 0.58),
                (440.0, 0.052, 0.54),
                (842.0, 0.030, 0.42),
                (1445.0, 0.016, 0.26),
            ],
        ),
        Material::Crate => mat(
            7.0,
            12.0,
            false,
            1.05,
            0.0,
            0.0,
            [
                (118.0, 0.105, 0.65),
                (262.0, 0.078, 0.60),
                (515.0, 0.045, 0.46),
                (990.0, 0.022, 0.32),
            ],
        ),
        Material::Metal => mat(
            120.0,
            4.0,
            false,
            1.15,
            0.0,
            0.0,
            [
                (360.0, 0.320, 0.48),
                (767.0, 0.260, 0.56),
                (1321.0, 0.190, 0.52),
                (2102.0, 0.120, 0.42),
            ],
        ),
        Material::Car => mat(
            40.0,
            350.0,
            true,
            1.05,
            0.012,
            0.0,
            [
                (68.0, 0.140, 0.72),
                (162.0, 0.110, 0.58),
                (425.0, 0.068, 0.44),
                (1080.0, 0.036, 0.30),
            ],
        ),
        Material::Rock => mat(
            60.0,
            1.5,
            false,
            0.72,
            0.016,
            0.18,
            [
                (390.0, 0.022, 0.38),
                (1080.0, 0.014, 0.46),
                (2340.0, 0.008, 0.44),
                (4450.0, 0.004, 0.32),
            ],
        ),
        Material::Water => mat(
            0.05,
            5.0,
            true,
            0.40,
            0.0,
            0.0,
            [
                (82.0, 0.065, 0.50),
                (168.0, 0.045, 0.38),
                (340.0, 0.025, 0.22),
                (690.0, 0.014, 0.12),
            ],
        ),
        Material::Hull => mat(
            12.0,
            180.0,
            true,
            1.10,
            0.0,
            0.0,
            [
                (84.0, 0.220, 0.70),
                (158.0, 0.165, 0.62),
                (288.0, 0.105, 0.48),
                (545.0, 0.055, 0.34),
            ],
        ),
        Material::Floor => mat(
            55.0,
            15.0,
            true,
            1.00,
            0.0,
            0.0,
            [
                (135.0, 0.085, 0.54),
                (395.0, 0.062, 0.52),
                (960.0, 0.038, 0.48),
                (2280.0, 0.022, 0.40),
            ],
        ),
    }
}

fn pole(hz: f32) -> f32 {
    1.0 - libm::expf(-TAU * hz.clamp(5.0, 20_000.0) / RATE)
}

fn decay(seconds: f32) -> f32 {
    libm::expf(-1.0 / (seconds.max(0.0005) * RATE))
}

/// Coupled-form damped resonator: exact pole radius and frequency across the
/// audio band, unconditionally stable for 0 < r < 1.
#[derive(Default, Clone, Copy)]
struct Mode {
    re: f32,
    im: f32,
    a: f32,
    b: f32,
    gain: f32,
}

impl Mode {
    fn configure(&mut self, hz: f32, decay_s: f32, gain: f32) {
        let hz = hz.clamp(28.0, 16_000.0);
        let tau = decay_s.clamp(0.0015, 1.5);
        let omega = TAU * hz / RATE;
        let r = libm::expf(-1.0 / (tau * RATE));
        self.a = r * libm::cosf(omega);
        self.b = r * libm::sinf(omega);
        self.gain = gain;
        self.re = 0.0;
        self.im = 0.0;
    }

    fn sample(&mut self, exc: f32) -> f32 {
        let re = self.a * self.re - self.b * self.im;
        let im = self.b * self.re + self.a * self.im + self.gain * exc;
        self.re = re;
        self.im = im;
        if exc == 0.0 && self.re.abs() + self.im.abs() < 1e-9 {
            self.re = 0.0;
            self.im = 0.0;
        }
        self.re
    }

    fn energy(&self) -> f32 {
        self.re * self.re + self.im * self.im
    }
}

/// Two low-pass poles suppress hiss above the contact band.
#[derive(Default, Clone, Copy)]
struct Band {
    edge: f32,
    lp: f32,
    hp: f32,
    lp_a: f32,
    hp_a: f32,
}

impl Band {
    fn configure(&mut self, low_hz: f32, high_hz: f32) {
        let lo = low_hz.clamp(20.0, 14_000.0);
        let hi = high_hz.clamp(lo * 1.25, 18_000.0);
        self.hp_a = pole(lo);
        self.lp_a = pole(hi);
        self.edge = 0.;
        self.lp = 0.0;
        self.hp = 0.0;
    }

    fn sample(&mut self, x: f32) -> f32 {
        self.edge += self.lp_a * (x - self.edge);
        self.lp += self.lp_a * (self.edge - self.lp);
        self.hp += self.hp_a * (self.lp - self.hp);
        let y = self.lp - self.hp;
        if x == 0.0 && self.edge.abs() + self.lp.abs() + self.hp.abs() < 1e-9 {
            self.edge = 0.;
            self.lp = 0.0;
            self.hp = 0.0;
        }
        y
    }

    fn is_active(&self) -> bool {
        self.edge != 0. || self.lp != 0.0 || self.hp != 0.0
    }
}

/// Smooth rise-and-decay envelope normalized to `peak`.
#[derive(Default, Clone, Copy)]
struct Bloom {
    drive: f32,
    level: f32,
    drive_decay: f32,
    level_decay: f32,
    scale: f32,
}

impl Bloom {
    fn configure(&mut self, rise_s: f32, fall_s: f32, peak: f32) {
        if peak <= 1e-6 {
            *self = Self::default();
            return;
        }
        let tau_a = rise_s.clamp(0.001, 0.25);
        let tau_b = fall_s.clamp(tau_a * 1.35, 0.65);
        let ratio = tau_b / tau_a;
        self.drive = 1.0;
        self.level = 0.0;
        self.drive_decay = decay(tau_a);
        self.level_decay = decay(tau_b);
        self.scale = peak * libm::powf(ratio, 1.0 / (ratio - 1.0)) / (tau_a * RATE);
    }

    fn sample(&mut self) -> f32 {
        if self.drive == 0.0 && self.level == 0.0 {
            return 0.0;
        }
        self.level = self.level * self.level_decay + self.drive * self.scale;
        self.drive *= self.drive_decay;
        if self.drive < 1e-7 {
            self.drive = 0.0;
        }
        if self.drive == 0.0 && self.level < 1e-7 {
            self.level = 0.0;
        }
        self.level
    }

    fn is_active(&self) -> bool {
        self.drive > 0.0 || self.level > 0.0
    }
}

#[derive(Default, Clone, Copy)]
struct GrainPulse {
    fast: f32,
    slow: f32,
}

/// Statistical short-contact granular bank across three Hertz sieve classes
/// (D16, D50, D84), avoiding isolated sine voices.
#[derive(Default, Clone, Copy)]
struct Grains {
    pulses: [GrainPulse; 3],
    poles: [f32; 3],
    env: f32,
    decay: f32,
    bloom: Bloom,
    rate_scale: f32,
    amp_scale: f32,
    band: Band,
    #[cfg(test)]
    hits: u32,
}

impl Grains {
    fn sample(&mut self, seed: &mut u32) -> f32 {
        let total_env = self.env + self.bloom.sample();
        self.env *= self.decay;
        if self.env < 1e-7 {
            self.env = 0.0;
        }

        let rate = total_env * self.rate_scale;
        let mut forces = [0.0; 3];
        if rate > 1e-6 && (noise(seed) + 1.0) * 0.5 < rate {
            let rank = noise(seed);
            let bin = if rank < -0.5 {
                0
            } else if rank < 0.5 {
                1
            } else {
                2
            };
            // A lifting sole unloads the last stones as well as displacing
            // fewer of them. Otherwise late grains sound like new steps.
            let force = noise(seed);
            let weight = [0.55, 0.85, 1.25][bin];
            let norm = 1.0 / libm::sqrtf(self.poles[bin].max(0.1));
            forces[bin] = force
                * force.abs()
                * weight
                * norm
                * total_env.min(1.)
                * libm::sqrtf(rate.max(1.0));
            #[cfg(test)]
            {
                self.hits += 1;
            }
        }

        let mut strike = 0.0;
        for ((pulse, force), p) in self.pulses.iter_mut().zip(forces).zip(self.poles) {
            if force == 0.0 && pulse.fast.abs() + pulse.slow.abs() < 1e-9 {
                pulse.fast = 0.0;
                pulse.slow = 0.0;
                continue;
            }
            pulse.fast += p * (force - pulse.fast);
            pulse.slow += p * (pulse.fast - pulse.slow);
            strike += pulse.slow;
        }

        if strike == 0.0 && !self.band.is_active() {
            return 0.0;
        }
        self.amp_scale * self.band.sample(strike)
    }

    fn is_active(&self) -> bool {
        self.env > 0.0
            || self.bloom.is_active()
            || self.band.is_active()
            || self
                .pulses
                .iter()
                .any(|p| p.fast.abs() + p.slow.abs() > 1e-9)
    }
}

/// Turbulent water wash, spray mist and subordinate stochastic bubble cloud.
#[derive(Default, Clone, Copy)]
struct Splash {
    mud: bool,
    wash_env: Bloom,
    wash_low: Band,
    wash_high: Band,
    surge: f32,
    drops: f32,
    wash_low_gain: f32,
    wash_high_gain: f32,
    bubble_env: f32,
    bubble_decay: f32,
    bubble_rate: f32,
    bubble_hz_lo: f32,
    bubble_hz_hi: f32,
    bubble_gain: f32,
    bubbles: [Mode; 2],
    next_bubble: usize,
}

impl Splash {
    fn sample(&mut self, seed: &mut u32) -> f32 {
        let env = self.wash_env.sample();
        let mut out = 0.0;
        if env > 0.0 {
            let n = noise(seed);
            self.surge += 0.0025 * (noise(seed) - self.surge);
            // Small jets break at different times. Mud releases fewer,
            // longer spurts as air escapes from the hole left by a boot.
            let mud = self.mud;
            let rate = if mud { 19. } else { 85. };
            if noise(seed) + 1. < 2. * rate / RATE {
                self.drops += 1. + 0.6 * noise(seed);
            }
            self.drops *= if mud { 0.998 } else { 0.993 };
            let driven = n * env * (1.0 + 12.0 * self.surge).clamp(0.25, 2.);
            out += self.wash_low_gain * self.wash_low.sample(driven)
                + self.wash_high_gain
                    * self
                        .wash_high
                        .sample(driven * (0.54 + 1.3 * self.drops.min(2.)));
        } else {
            if self.wash_low.is_active() {
                out += self.wash_low_gain * self.wash_low.sample(0.0);
            }
            if self.wash_high.is_active() {
                out += self.wash_high_gain * self.wash_high.sample(0.0);
            }
        }

        let mut trigger = [0.0; 2];
        if self.bubble_env > 0.0 {
            let p = self.bubble_rate * self.bubble_env;
            if (noise(seed) + 1.0) * 0.5 < p {
                let u = (noise(seed) + 1.0) * 0.5;
                let hz = self.bubble_hz_lo * libm::powf(self.bubble_hz_hi / self.bubble_hz_lo, u);
                let dur = 0.007 + 0.014 * (1.0 - u);
                let amp =
                    self.bubble_gain * self.bubble_env * (0.4 + 0.6 * (noise(seed) + 1.0) * 0.5);
                let slot = self.next_bubble;
                self.bubbles[slot].configure(hz, dur, amp);
                trigger[slot] = 1.0;
                self.next_bubble = 1 - slot;
            }
            self.bubble_env *= self.bubble_decay;
            if self.bubble_env < 1e-7 {
                self.bubble_env = 0.0;
            }
        }
        out += self.bubbles[0].sample(trigger[0]) + self.bubbles[1].sample(trigger[1]);
        out
    }

    fn is_active(&self) -> bool {
        self.wash_env.is_active()
            || self.wash_low.is_active()
            || self.wash_high.is_active()
            || self.bubble_env > 0.0
            || self.bubbles[0].energy() + self.bubbles[1].energy() > 1e-11
    }
}

#[derive(Default, Clone, Copy)]
struct NoiseBurst {
    env: f32,
    decay: f32,
    gain: f32,
    band: Band,
}

impl NoiseBurst {
    fn configure(&mut self, low_hz: f32, high_hz: f32, dur_s: f32, env: f32, gain: f32) {
        self.band.configure(low_hz, high_hz);
        self.decay = decay(dur_s);
        self.env = env;
        self.gain = gain;
    }

    fn sample(&mut self, seed: &mut u32) -> f32 {
        if self.env > 0.0 {
            let y = self.gain * self.band.sample(noise(seed) * self.env);
            self.env *= self.decay;
            if self.env < 1e-7 {
                self.env = 0.0;
            }
            y
        } else if self.band.is_active() {
            self.gain * self.band.sample(0.0)
        } else {
            0.0
        }
    }

    fn is_active(&self) -> bool {
        self.env > 0.0 || self.band.is_active()
    }
}

#[derive(Default, Clone, Copy)]
struct VoiceState {
    age: u32,
    max_samples: u32,
    pulse_len: u32,
    pulse_pos: u32,
    pulse_norm: f32,
    pulse_rough: f32,
    modes: [Mode; MODES],
    hit: NoiseBurst,
    scrape: NoiseBurst,
    grains: Grains,
    splash: Splash,
    dc: f32,
    carry: f32,
    last_out: f32,
}

/// One mono impact voice at 48 kHz.
pub struct Impact {
    seed: u32,
    active: bool,
    state: VoiceState,
}

impl Impact {
    pub fn new(seed: u32) -> Self {
        Self {
            seed: (seed ^ 0x9e37_79b9).max(1),
            active: false,
            state: VoiceState::default(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn strike(&mut self, contact: Contact) {
        if !(contact.impulse.is_finite()
            && contact.mass.is_finite()
            && contact.speed.is_finite()
            && contact.tangent.is_finite()
            && contact.wetness.is_finite()
            && contact.radius.is_finite()
            && contact.grain_m.is_finite())
        {
            return;
        }
        if contact.impulse <= 0.0 {
            return;
        }

        // Canonical pair ordering makes [a, b] and [b, a] bit-identical.
        let (a, b) = if (contact.materials[0] as u8) <= (contact.materials[1] as u8) {
            (contact.materials[0], contact.materials[1])
        } else {
            (contact.materials[1], contact.materials[0])
        };
        let sa = spec(a);
        let sb = spec(b);

        let impulse = contact.impulse.clamp(1e-5, 1.0e6);
        let default_mass = sa.ref_mass.min(sb.ref_mass).max(1e-3);
        let raw_mass = contact.mass.max(0.0);
        let raw_speed = contact.speed.abs();
        let (mass, speed) = match (raw_mass > 0.0, raw_speed > 0.0) {
            (true, true) => (raw_mass, raw_speed),
            (false, true) => (impulse / raw_speed, raw_speed),
            (true, false) => (raw_mass, impulse / raw_mass),
            (false, false) => (default_mass, impulse / default_mass),
        };
        let mass = mass.clamp(0.001, 1.0e5);
        let speed = speed.clamp(0.05, 200.0);
        let tangent = contact.tangent.abs().clamp(0.0, 200.0);
        let wetness = contact.wetness.clamp(0.0, 1.0);

        let eff_speed = libm::sqrtf(speed * speed + 0.35 * tangent * tangent);
        let level = 0.95 * libm::tanhf(0.24 * libm::powf(impulse * eff_speed, 0.25));

        let has = |m: Material| a == m || b == m;
        let is_water = has(Material::Water);
        let is_hull_slap = is_water && has(Material::Hull);
        let is_boot = has(Material::Boot);
        let is_mud = has(Material::Mud);
        let is_snow = has(Material::Snow);
        let is_sand = has(Material::Sand);
        let is_gravel = has(Material::Gravel);
        let is_panel = has(Material::Floor)
            || has(Material::Car)
            || has(Material::Metal)
            || has(Material::Hull);
        let stone_on_panel = is_gravel && is_panel && mass < 0.5;

        let carry = if self.active {
            self.state.last_out
        } else {
            0.0
        };
        self.state = VoiceState {
            carry,
            max_samples: (2.4 * RATE) as u32,
            ..VoiceState::default()
        };
        self.active = true;

        // Effective Hertz contact stiffness (series compliance) and duration.
        let rock = spec(Material::Rock);
        let eff_sa = if stone_on_panel && a == Material::Gravel {
            rock
        } else {
            sa
        };
        let eff_sb = if stone_on_panel && b == Material::Gravel {
            rock
        } else {
            sb
        };
        let e_eff = (eff_sa.stiffness * eff_sb.stiffness) / (eff_sa.stiffness + eff_sb.stiffness);
        let tc = if is_hull_slap {
            (0.0028 * libm::powf(speed, -0.22)).clamp(0.0012, 0.0040)
        } else if is_water {
            (0.0085 * libm::powf(mass.min(50.0), 0.15) * libm::powf(speed, -0.2))
                .clamp(0.0040, 0.014)
        } else {
            // Hertz (1882), elastic contact. Use the tip radius of a
            // rounded edge when the simulation supplies no curvature.
            let radius = if contact.radius > 0. {
                contact.radius
            } else {
                0.03
            };
            let compliance = mass / (e_eff * 1e9);
            (2.87 * libm::powf(compliance * compliance / (radius * speed), 0.2))
                .clamp(0.00018, 0.014)
        };
        let pulse_len = ((tc * RATE) + 0.5).clamp(8.0, 672.0) as u32;
        let hardness = (e_eff / (e_eff + 4.0)).clamp(0.05, 1.0);
        self.state.pulse_len = pulse_len;
        self.state.pulse_norm = 12.0 / pulse_len as f32;
        self.state.pulse_rough = (0.22 + 0.40 * hardness) * (1.0 - 0.30 * wetness);

        // Configure 8 material-dependent inharmonic body modes.
        let pitch_scale = |s: MatSpec| -> f32 {
            let raw = libm::powf(s.ref_mass / mass, 0.16);
            if s.structural {
                raw.clamp(0.86, 1.16)
            } else {
                raw.clamp(0.60, 1.58)
            }
        };

        let mut raw_modes = [(100.0, 0.01, 0.0); MODES];
        if is_hull_slap {
            let hull = spec(Material::Hull);
            let ps = pitch_scale(hull);
            for (dst, &(hz, tau, w)) in raw_modes[..4].iter_mut().zip(&hull.modes) {
                *dst = (hz * ps, tau, w * hull.radiance);
            }
            raw_modes[4] = (780.0 * ps, 0.036, 0.26 * hull.radiance);
            raw_modes[5] = (1190.0 * ps, 0.022, 0.18 * hull.radiance);
            raw_modes[6] = (72.0, 0.070, 0.48 * 0.55);
            raw_modes[7] = (148.0, 0.048, 0.34 * 0.55);
        } else {
            let pa = pitch_scale(eff_sa);
            let pb = pitch_scale(eff_sb) * if a == b { 1.41 } else { 1.0 };
            let damp_a = is_water && a != Material::Water;
            let damp_b = is_water && b != Material::Water;
            for (dst, &(hz, tau, w)) in raw_modes[..4].iter_mut().zip(&eff_sa.modes) {
                let (t_mul, w_mul) = if damp_a { (0.35, 0.30) } else { (1.0, 1.0) };
                *dst = (hz * pa, tau * t_mul, w * eff_sa.radiance * w_mul);
            }
            for (dst, &(hz, tau, w)) in raw_modes[4..].iter_mut().zip(&eff_sb.modes) {
                let (t_mul, w_mul) = if damp_b { (0.35, 0.30) } else { (1.0, 1.0) };
                *dst = (hz * pb, tau * t_mul, w * eff_sb.radiance * w_mul);
            }
        }

        let mut sum_sq = 0.0;
        for mode in &mut raw_modes {
            mode.0 *= 1.0 + 0.045 * noise(&mut self.seed);
            mode.1 *= 1.0 - 0.25 * wetness * (mode.0 / (mode.0 + 1200.0));
            mode.2 *= 1.0 + 0.18 * noise(&mut self.seed);
            sum_sq += mode.2 * mode.2;
        }
        let pair_rad = if is_hull_slap {
            1.05
        } else {
            0.5 * (eff_sa.radiance + eff_sb.radiance)
        };
        let modal_scale = if stone_on_panel {
            0.23
        } else if has(Material::Car) || has(Material::Crate) {
            0.43
        } else if is_water && !is_hull_slap {
            0.42
        } else {
            0.58
        };
        let inv_norm = if sum_sq > 1e-8 {
            level * modal_scale * pair_rad / libm::sqrtf(sum_sq)
        } else {
            0.0
        };
        for (dst, &(hz, tau, w)) in self.state.modes.iter_mut().zip(&raw_modes) {
            dst.configure(hz, tau, w * inv_norm);
        }

        // Direct contact transient and tangential scrape noise.
        if is_hull_slap {
            self.state
                .hit
                .configure(320.0, 5200.0, 0.020, 1.0, 1.25 * level);
        } else if is_water {
            self.state
                .hit
                .configure(180.0, 2400.0, 0.026, 1.0, 0.55 * level);
        } else {
            let wood = has(Material::Wood) || has(Material::Crate);
            let attack = if stone_on_panel {
                2.2
            } else if has(Material::Crate) || has(Material::Car) {
                1.15
            } else if wood {
                0.24
            } else {
                0.65 + 0.75 * hardness
            };
            let lo = 200.0 + 500.0 * hardness;
            let hi = if has(Material::Crate) {
                2450.
            } else {
                1600.0 + 4800.0 * hardness
            } * (1.0 - 0.42 * wetness);
            let dur = (tc * 2.8 + 0.004).clamp(0.004, 0.032);
            self.state.hit.configure(lo, hi, dur, 1.0, attack * level);
        }
        if tangent > 0.08 && !is_water {
            let slide = tangent / (tangent + 2.5);
            let dur = (0.030 + 0.095 * slide).clamp(0.025, 0.14);
            let lo = 350.0 + 450.0 * hardness;
            let hi = (2200.0 + 4200.0 * hardness) * (1.0 - 0.45 * wetness);
            self.state
                .scrape
                .configure(lo, hi, dur, slide, (0.70 + 0.80 * hardness) * level);
        }

        // Statistical granular micro-contact bank.
        let mut gran = if stone_on_panel {
            0.45
        } else {
            sa.granularity.max(sb.granularity)
        };
        if !is_water
            && ((has(Material::Car) && has(Material::Rock))
                || (has(Material::Rock) && tangent > 0.5))
        {
            gran = gran.max(0.32);
        }
        if gran > 0.05 && !is_water {
            let default_d = if sa.granularity >= sb.granularity && sa.default_grain_m > 0.0 {
                sa.default_grain_m
            } else if sb.default_grain_m > 0.0 {
                sb.default_grain_m
            } else {
                0.015
            };
            let grain_m = if contact.grain_m > 0.0 {
                contact.grain_m.clamp(0.0005, 0.25)
            } else {
                default_d
            };
            let g = &mut self.state.grains;
            g.poles = crate::gravel::Gravel::poles(2. * eff_speed, grain_m);

            let (base_lo, base_hi) = if is_sand {
                (620.0, 2450.0)
            } else if is_snow {
                (420.0, 2750.0)
            } else if is_mud {
                (200.0, 1500.0)
            } else if is_gravel && !stone_on_panel {
                (560.0, 4250.0)
            } else if has(Material::Dirt) {
                (360.0, 2600.0)
            } else {
                (850.0, 5800.0)
            };
            let size_tilt = libm::powf(default_d / grain_m, 0.25).clamp(0.65, 1.35);
            g.band.configure(
                base_lo * (1.0 - 0.20 * wetness),
                base_hi * size_tilt * (1.0 - 0.50 * wetness),
            );

            let density = (0.0187 / grain_m).clamp(0.35, 4.0);
            let slide = tangent / (tangent + 2.0);
            g.rate_scale = 0.032 * gran * density * (1.0 + 0.35 * slide);
            let base_dur = if stone_on_panel {
                0.018
            } else if is_snow {
                0.045
            } else if is_gravel {
                0.068
            } else if is_sand {
                0.075
            } else {
                0.055
            } + 0.045 * slide;
            g.env = 0.85;
            g.decay = decay(base_dur);
            if is_boot && gran > 0.35 {
                if is_snow {
                    g.bloom.configure(0.018, 0.042, 0.72);
                } else {
                    g.bloom.configure(0.025, 0.075, 0.78);
                }
            }
            let wet_dry = if is_mud { 1.0 } else { 1.0 - 0.52 * wetness };
            g.amp_scale = (2.5 * gran * wet_dry * level) / libm::sqrtf(density);
        }

        // Fluid splash, hull chine wash, mud squelch or wet surface film.
        let sp = &mut self.state.splash;
        sp.mud = is_mud && !is_water;
        if is_hull_slap {
            let fall = 0.22 + 0.16 * level;
            sp.wash_env.configure(0.018, fall, 0.58 * level);
            sp.wash_low.configure(240.0, 1450.0);
            sp.wash_high.configure(1450.0, 5600.0);
            sp.wash_low_gain = 1.45;
            sp.wash_high_gain = 0.90;
            sp.bubble_env = 0.75 * level;
            sp.bubble_decay = decay(fall);
            sp.bubble_rate = 24.0 / RATE;
            sp.bubble_hz_lo = 420.0;
            sp.bubble_hz_hi = 2100.0;
            sp.bubble_gain = 0.09;
        } else if is_water {
            let rise = (0.010 + 0.014 * (mass / (mass + 10.0))).clamp(0.010, 0.024);
            let fall = (0.14 + 0.26 * level).clamp(0.14, 0.42);
            sp.wash_env.configure(rise, fall, 0.72 * level);
            sp.wash_low.configure(210.0, 1400.0);
            sp.wash_high.configure(1350.0, 5000.0);
            sp.wash_low_gain = 1.55;
            sp.wash_high_gain = 0.83;
            sp.bubble_env = level;
            sp.bubble_decay = decay(fall * 0.95);
            sp.bubble_rate = 38.0 / RATE;
            sp.bubble_hz_lo = 420.0;
            sp.bubble_hz_hi = 2400.0;
            sp.bubble_gain = 0.13;
        } else if is_mud {
            let rise = if is_boot { 0.024 } else { 0.010 };
            let fall = 0.068 + 0.045 * wetness;
            sp.wash_env
                .configure(rise, fall, (0.38 + 0.32 * wetness) * level);
            sp.wash_low.configure(170.0, 1100.0);
            sp.wash_high.configure(1100.0, 5200.0);
            sp.wash_low_gain = 1.40;
            sp.wash_high_gain = 0.70;
            sp.bubble_env = (0.55 + 0.45 * wetness) * level;
            sp.bubble_decay = decay(0.075);
            sp.bubble_rate = 22.0 / RATE;
            sp.bubble_hz_lo = 180.0;
            sp.bubble_hz_hi = 620.0;
            sp.bubble_gain = 0.08;
        } else if wetness > 0.12 {
            sp.wash_env
                .configure(0.005, 0.038 + 0.035 * wetness, 0.34 * wetness * level);
            sp.wash_low.configure(240.0, 1300.0);
            sp.wash_high.configure(1050.0, 2300.0);
            sp.wash_low_gain = 1.15;
            sp.wash_high_gain = 0.28;
        }
    }

    /// One mono sample at 48 kHz.
    pub fn sample(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let st = &mut self.state;
        st.age += 1;

        let exc = if st.pulse_pos < st.pulse_len {
            let u = (st.pulse_pos as f32 + 0.5) / st.pulse_len as f32;
            let tail = 1.0 - u;
            let shape = st.pulse_norm * u * tail * tail;
            st.pulse_pos += 1;
            shape * (1.0 + st.pulse_rough * noise(&mut self.seed))
        } else {
            0.0
        };

        let mut body = 0.0;
        let mut mode_energy = 0.0;
        for mode in &mut st.modes {
            body += mode.sample(exc);
            mode_energy += mode.energy();
        }

        let raw = body
            + st.hit.sample(&mut self.seed)
            + st.scrape.sample(&mut self.seed)
            + st.grains.sample(&mut self.seed)
            + st.splash.sample(&mut self.seed);

        st.dc += 0.002 * (raw - st.dc);
        if raw == 0.0 && st.dc.abs() < 1e-8 {
            st.dc = 0.0;
        }
        let out = 0.95 * libm::tanhf(raw - st.dc) + st.carry;
        st.carry *= 0.90;
        if st.carry.abs() < 1e-7 {
            st.carry = 0.0;
        }
        let bounded = out.clamp(-0.99, 0.99);
        st.last_out = bounded;

        let still_running = st.age < st.max_samples
            && (st.pulse_pos < st.pulse_len
                || mode_energy > 1e-11
                || st.hit.is_active()
                || st.scrape.is_active()
                || st.grains.is_active()
                || st.splash.is_active()
                || st.carry != 0.0
                || st.dc.abs() > 1e-7);

        if !still_running {
            self.state = VoiceState::default();
            self.active = false;
        }

        bounded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(seed: u32, contact: Contact, samples: usize) -> Vec<f32> {
        let mut impact = Impact::new(seed);
        impact.strike(contact);
        (0..samples).map(|_| impact.sample()).collect()
    }

    fn rms(pcm: &[f32]) -> f32 {
        let energy: f32 = pcm.iter().map(|s| s * s).sum();
        libm::sqrtf(energy / pcm.len().max(1) as f32)
    }

    fn peak(pcm: &[f32]) -> f32 {
        pcm.iter().copied().map(f32::abs).fold(0.0, f32::max)
    }

    /// Parseval mean-squared angular frequency proxy: sum((s[i]-s[i-1])^2) / sum(s[i]^2).
    fn brightness(pcm: &[f32]) -> f32 {
        let energy: f32 = pcm.iter().map(|s| s * s).sum();
        if energy <= 1e-12 {
            return 0.0;
        }
        let diff: f32 = pcm.windows(2).map(|w| (w[1] - w[0]) * (w[1] - w[0])).sum();
        diff / energy
    }

    fn step_on(surface: Material) -> Contact {
        Contact {
            impulse: 18.0,
            mass: 3.0,
            speed: 1.5,
            tangent: 0.3,
            materials: [Material::Boot, surface],
            ..Contact::default()
        }
    }

    #[test]
    fn idle_and_invalid_contacts_stay_silent() {
        for seed in [0, 1, 0x9e37_79b9] {
            let mut impact = Impact::new(seed);
            assert!(!impact.is_active());
            for _ in 0..256 {
                assert_eq!(impact.sample(), 0.0);
            }
        }
        let bad = [
            Contact::default(),
            Contact {
                impulse: 0.0,
                mass: 5.0,
                speed: 3.0,
                materials: [Material::Wood, Material::Rock],
                ..Contact::default()
            },
            Contact {
                impulse: -4.0,
                mass: 5.0,
                speed: 3.0,
                materials: [Material::Metal, Material::Rock],
                ..Contact::default()
            },
            Contact {
                impulse: f32::NAN,
                mass: 5.0,
                speed: 3.0,
                ..Contact::default()
            },
            Contact {
                impulse: 10.0,
                mass: f32::INFINITY,
                speed: 3.0,
                ..Contact::default()
            },
            Contact {
                impulse: 10.0,
                speed: f32::NAN,
                ..Contact::default()
            },
            Contact {
                impulse: 10.0,
                wetness: f32::NAN,
                ..Contact::default()
            },
        ];
        for c in bad {
            let mut impact = Impact::new(9);
            impact.strike(c);
            assert!(!impact.is_active(), "expected silence for {c:?}");
            for _ in 0..128 {
                assert_eq!(impact.sample(), 0.0);
            }
        }
    }

    #[test]
    fn deterministic_bounded_zero_alloc_and_order_independent() {
        let cases = [
            step_on(Material::Gravel),
            step_on(Material::Asphalt),
            step_on(Material::Sand),
            step_on(Material::Dirt),
            step_on(Material::Mud),
            step_on(Material::Snow),
            step_on(Material::Wood),
            step_on(Material::Water),
            Contact {
                impulse: 35.0,
                mass: 12.0,
                speed: 2.8,
                materials: [Material::Crate, Material::Wood],
                ..Contact::default()
            },
            Contact {
                impulse: 9.0,
                mass: 3.0,
                speed: 3.0,
                materials: [Material::Metal, Material::Metal],
                ..Contact::default()
            },
            Contact {
                impulse: 2100.0,
                mass: 350.0,
                speed: 6.0,
                tangent: 2.0,
                materials: [Material::Car, Material::Rock],
                ..Contact::default()
            },
            Contact {
                impulse: 0.18,
                mass: 0.015,
                speed: 12.0,
                materials: [Material::Rock, Material::Floor],
                grain_m: 0.015,
                ..Contact::default()
            },
            Contact {
                impulse: 0.18,
                mass: 0.015,
                speed: 12.0,
                materials: [Material::Gravel, Material::Floor],
                grain_m: 0.015,
                ..Contact::default()
            },
            Contact {
                impulse: 10.0,
                mass: 2.0,
                speed: 5.0,
                materials: [Material::Rock, Material::Water],
                ..Contact::default()
            },
            Contact {
                impulse: 540.0,
                mass: 180.0,
                speed: 3.0,
                materials: [Material::Hull, Material::Water],
                ..Contact::default()
            },
        ];

        let limit = 3 * RATE as usize;
        let stats = allocation_counter::measure(|| {
            for (idx, contact) in cases.into_iter().enumerate() {
                let mut impact = Impact::new(100 + idx as u32);
                impact.strike(contact);
                assert!(impact.is_active(), "case {idx} inactive after strike");
                let mut max_abs = 0.0_f32;
                let mut energy = 0.0_f32;
                let mut active_samples = 0_usize;
                for _ in 0..limit {
                    let s = impact.sample();
                    assert!(
                        s.is_finite() && s.abs() < 1.0,
                        "out of bounds {s} in case {idx}"
                    );
                    max_abs = max_abs.max(s.abs());
                    energy += s * s;
                    active_samples += 1;
                    if !impact.is_active() {
                        break;
                    }
                }
                assert!(!impact.is_active(), "case {idx} never deactivated");
                assert!(active_samples < limit, "case {idx} ran too long");
                assert!(max_abs > 0.02, "case {idx} too quiet: peak {max_abs}");
                assert!(energy > 0.001, "case {idx} too little energy: {energy}");
                assert_eq!(impact.sample(), 0.0);
            }
        });
        assert_eq!(stats.count_total, 0);

        let stone = Contact {
            impulse: 0.2,
            mass: 0.015,
            speed: 13.0,
            materials: [Material::Rock, Material::Floor],
            ..Contact::default()
        };
        let swapped = Contact {
            materials: [Material::Floor, Material::Rock],
            ..stone
        };
        let a = render(77, stone, 4800);
        assert_eq!(a, render(77, stone, 4800));
        assert_eq!(a, render(77, swapped, 4800));

        // Re-striking an active voice stays bounded and finishes cleanly.
        let mut voice = Impact::new(5);
        voice.strike(cases[9]);
        for _ in 0..600 {
            let s = voice.sample();
            assert!(s.is_finite() && s.abs() < 1.0);
        }
        assert!(voice.is_active());
        voice.strike(cases[14]);
        for _ in 0..limit {
            let s = voice.sample();
            assert!(s.is_finite() && s.abs() < 1.0);
            if !voice.is_active() {
                break;
            }
        }
        assert!(!voice.is_active());
    }

    #[test]
    fn levels_scale_with_impulse_and_speed() {
        let wood = |impulse| Contact {
            impulse,
            mass: 3.0,
            speed: 2.0,
            materials: [Material::Wood, Material::Wood],
            ..Contact::default()
        };
        let light = render(12, wood(0.2), 12_000);
        let medium = render(12, wood(5.0), 12_000);
        let heavy = render(12, wood(60.0), 12_000);
        assert!(rms(&light) < rms(&medium) && rms(&medium) < rms(&heavy));
        assert!(peak(&light) < peak(&medium) && peak(&medium) < peak(&heavy));

        let stone = |speed: f32| Contact {
            impulse: 0.015 * speed,
            mass: 0.015,
            speed,
            materials: [Material::Rock, Material::Floor],
            ..Contact::default()
        };
        assert!(rms(&render(13, stone(15.0), 9600)) > 1.3 * rms(&render(13, stone(3.0), 9600)));

        let extreme = render(
            14,
            Contact {
                impulse: 1.0e6,
                mass: 50_000.0,
                speed: 150.0,
                tangent: 50.0,
                materials: [Material::Car, Material::Rock],
                ..Contact::default()
            },
            24_000,
        );
        assert!(extreme.iter().all(|s| s.is_finite() && s.abs() < 1.0));
        assert!(peak(&extreme) > 0.5);
    }

    #[test]
    fn timbre_separates_materials_and_gravel_avoids_isolated_notes() {
        let knock = |materials| Contact {
            impulse: 9.0,
            mass: 3.0,
            speed: 3.0,
            materials,
            ..Contact::default()
        };
        let metal = render(21, knock([Material::Metal, Material::Metal]), 24_000);
        let wood = render(21, knock([Material::Wood, Material::Wood]), 24_000);
        let crate_box = render(21, knock([Material::Crate, Material::Wood]), 24_000);
        assert!(brightness(&metal) > 1.5 * brightness(&crate_box));
        let metal_tail = rms(&metal[5760..14_400]) / rms(&metal[..5760]).max(1e-6);
        let wood_tail = rms(&wood[5760..14_400]) / rms(&wood[..5760]).max(1e-6);
        assert!(
            metal_tail > 2.0 * wood_tail,
            "metal {metal_tail} vs wood {wood_tail}"
        );

        let stone_floor = render(
            22,
            Contact {
                impulse: 0.18,
                mass: 0.015,
                speed: 12.0,
                materials: [Material::Rock, Material::Floor],
                ..Contact::default()
            },
            12_000,
        );
        let boot_dirt = render(22, step_on(Material::Dirt), 12_000);
        assert!(brightness(&stone_floor) > 2.5 * brightness(&boot_dirt));

        let hull_slap = render(
            23,
            Contact {
                impulse: 540.0,
                mass: 180.0,
                speed: 3.0,
                materials: [Material::Hull, Material::Water],
                ..Contact::default()
            },
            24_000,
        );
        let rock_splash = render(
            23,
            Contact {
                impulse: 10.0,
                mass: 2.0,
                speed: 5.0,
                materials: [Material::Rock, Material::Water],
                ..Contact::default()
            },
            24_000,
        );
        let dry_step = render(23, step_on(Material::Asphalt), 24_000);
        assert!(rms(&hull_slap[7200..19_200]) > 0.01);
        assert!(rms(&rock_splash[7200..19_200]) > 0.01);
        assert!(rms(&dry_step[7200..19_200]) < 0.002);
        assert!(rms(&hull_slap[..1920]) > rms(&rock_splash[..1920]));

        // Gravel step: many micro-contacts, no isolated narrowband tone.
        let mut gravel = Impact::new(0xf109_0d41);
        gravel.strike(step_on(Material::Gravel));
        const N: usize = 240;
        let angle = TAU / N as f32;
        let window: [f32; N] = std::array::from_fn(|i| 0.5 - 0.5 * libm::cosf(i as f32 * angle));
        let mut notes = 0_usize;
        for _ in 0..36 {
            let frame = window.map(|w| w * gravel.sample());
            let power: [f32; 20] = std::array::from_fn(|k| {
                let coeff = 2.0 * libm::cosf((k + 1) as f32 * angle);
                let (mut a, mut b) = (0.0_f32, 0.0_f32);
                for x in frame {
                    (a, b) = (x + coeff * a - b, a);
                }
                a * a + b * b - coeff * a * b
            });
            let total: f32 = power.iter().sum();
            let top = power[2..14].iter().copied().fold(0.0, f32::max);
            if total > 1e-6 && top > 0.45 * total {
                notes += 1;
            }
        }
        assert!(
            gravel.state.grains.hits >= 40,
            "only {} grain hits",
            gravel.state.grains.hits
        );
        assert!(
            notes < 8,
            "{notes} of 36 gravel step frames dominated by a tone"
        );
    }

    #[test]
    fn contact_parameters_shift_timbre_and_energy() {
        let dry = render(31, step_on(Material::Gravel), 14_400);
        let wet = render(
            31,
            Contact {
                wetness: 1.0,
                ..step_on(Material::Gravel)
            },
            14_400,
        );
        assert!(brightness(&wet) < 0.8 * brightness(&dry));

        let light_wood = render(
            32,
            Contact {
                impulse: 4.0,
                mass: 0.4,
                speed: 2.0,
                materials: [Material::Wood, Material::Wood],
                ..Contact::default()
            },
            14_400,
        );
        let heavy_wood = render(
            32,
            Contact {
                impulse: 4.0,
                mass: 20.0,
                speed: 2.0,
                materials: [Material::Wood, Material::Wood],
                ..Contact::default()
            },
            14_400,
        );
        assert!(brightness(&heavy_wood) < 0.7 * brightness(&light_wood));

        let normal_drop = render(
            33,
            Contact {
                impulse: 30.0,
                mass: 12.0,
                speed: 2.5,
                tangent: 0.0,
                materials: [Material::Crate, Material::Asphalt],
                ..Contact::default()
            },
            14_400,
        );
        let sliding_drop = render(
            33,
            Contact {
                impulse: 30.0,
                mass: 12.0,
                speed: 2.5,
                tangent: 4.5,
                materials: [Material::Crate, Material::Asphalt],
                ..Contact::default()
            },
            14_400,
        );
        assert!(rms(&sliding_drop) > 1.15 * rms(&normal_drop));

        let mut fine = Impact::new(34);
        fine.strike(Contact {
            grain_m: 0.008,
            ..step_on(Material::Gravel)
        });
        let fine_pcm: Vec<f32> = (0..14_400).map(|_| fine.sample()).collect();

        let mut coarse = Impact::new(34);
        coarse.strike(Contact {
            grain_m: 0.045,
            ..step_on(Material::Gravel)
        });
        let coarse_pcm: Vec<f32> = (0..14_400).map(|_| coarse.sample()).collect();

        assert!(coarse.state.grains.hits < fine.state.grains.hits);
        assert!(brightness(&coarse_pcm) < 0.8 * brightness(&fine_pcm));
    }
}
