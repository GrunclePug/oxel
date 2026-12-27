//! Gravity and contact sources for one mobile snow layer. SI, Y-up.
//! The world applies a single donor limiter to geometrical volume and advects
//! all extensive stocks using the same donor fraction. This module owns no
//! heat, phase change, pressure ejection, history or spatial storage.
use super::{Change, Face, G, dot, stream};

mod age;
mod bonds;
mod loft;
mod press;
pub use age::{STIFFENS, SnowAgeParams, new_density};
pub use bonds::{SnowBondParams, broken, broken_with, grown, grown_with};
pub use loft::{SnowLoftParams, Torn};
pub use press::{Press, SnowPressParams};

pub const ICE: f64 = 917.;
/// Grains of new snow and of snow that rested in the cold, m.
pub const GRAIN_M: f64 = 0.3e-3;

/// One column of snow. Everything that makes one kind differ from another is in here:
/// how dense it is, how much of that a load has done, and its bonds, water, warmth and
/// grains.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Snow {
    /// Elevation of the mineral surface (m).
    pub bed: f64,
    /// Snow thickness, ice water equivalent and retained liquid (m).
    pub depth: f64,
    pub swe: f64,
    pub liquid: f64,
    /// Degrees Celsius.
    pub temperature: f64,
    /// Horizontal depth-averaged velocity (m/s, XZ).
    pub velocity: [f64; 2],
    /// How much shorter loads have made it, m. It remembers them: snow packed to
    /// 300 kg/m³ is far harder than snow that settled to it.
    pub pressed: f64,
    /// Strength of the bonds as a share of what they reach in weeks. Anything below
    /// that of just broken snow counts as that.
    pub bond: f64,
    /// Diameter of the grains, m. Anything below [`GRAIN_M`] counts as that.
    pub grain: f64,
}

/// Signed geometrical volume, pressure forces and face geometry.
pub use super::Flux;

// Rounded grains, Willibald et al. (2020), Table 2 and Figure 4.
// We resolve incipient shear over one optical grain diameter.
const DIAMETER: f64 = 2. * 0.00026;
const SLIDES_DEG: f64 = 19.7 + 8.3;
/// A heap comes to rest five degrees flatter than the slope that gives way, so that slope
/// is fitted to the heaps and not taken from them.
const COLD_DEG: f64 = SLIDES_DEG + 5.;
const WARM_DEG: f64 = 10.5;
/// Snow slides freely once its speed would carry it as high as it is deep, or this high
/// in m. With the width of a grain instead, heaps at -2 °C came out as flat as at -22,
/// and with 10 cm those of broken snow ran out. From 20 cm up all heaps come out the same
/// at steps from 1/240 to 1/15 s, but with 30 cm a pillar of new snow as high as a person
/// stopped where it stood.
const SLIPS_M: f64 = 0.2;
/// Bits of new or broken snow hook into each other and stand this much steeper than round
/// old grains: 45 degrees at -20 °C, 47 at -12 and 55 at -3.5 (Kuroiwa and others 1967, in
/// Willibald and others 2020, fig. 4, https://doi.org/10.1017/jog.2020.36).
const BITS_DEG: f64 = 16.;
const ACTIVATION_K: f64 = 1.2 / 8.617_333_262e-5;

fn thermal_gain(celsius: f64) -> f64 {
    // Reference the observed RG endpoints directly. The printed precision
    // of the Arrhenius prefactor and exponent loses several degrees.
    if celsius <= -30. {
        return 0.;
    }
    if celsius >= -2. {
        return 1.;
    }
    let t = 273.15 + celsius;
    let warm = 271.15;
    let cold = 243.15;
    let y = (ACTIVATION_K * (1. / warm - 1. / t)).exp();
    let lo = (ACTIVATION_K * (1. / warm - 1. / cold)).exp();
    (y - lo) / (1. - lo)
}

impl Snow {
    const CHECKPOINT_MAGIC: [u8; 4] = *b"OXSN";
    const CHECKPOINT_VERSION: u32 = 1;

    /// Serialize this snow column's complete solver state with exact IEEE-754 floating-point bits.
    pub fn checkpoint(&self) -> std::io::Result<Vec<u8>> {
        Ok(crate::codec::encode(
            Self::CHECKPOINT_MAGIC,
            Self::CHECKPOINT_VERSION,
            [
                self.bed,
                self.depth,
                self.swe,
                self.liquid,
                self.temperature,
                self.velocity[0],
                self.velocity[1],
                self.pressed,
                self.bond,
                self.grain,
            ],
        ))
    }

    /// Restore this snow column's exact solver state from bytes produced by [`Self::checkpoint`].
    pub fn restore(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let [
            bed,
            depth,
            swe,
            liquid,
            temperature,
            vx,
            vz,
            pressed,
            bond,
            grain,
        ] = crate::codec::decode(Self::CHECKPOINT_MAGIC, Self::CHECKPOINT_VERSION, bytes)?;
        *self = Self {
            bed,
            depth,
            swe,
            liquid,
            temperature,
            velocity: [vx, vz],
            pressed,
            bond,
            grain,
        };
        Ok(())
    }

    #[inline]
    fn thickness(&self) -> f64 {
        if self.swe > 0. {
            self.depth.max(0.)
        } else {
            0.
        }
    }

    #[inline]
    pub fn mass_per_area(&self) -> f64 {
        1000. * (self.swe + self.liquid)
    }

    /// Fraction of the pack free to leave a cell of this area (m²). What
    /// lodges in the hollows of the bed stays, as with minerals, and so does
    /// less than one grain above it.
    #[inline]
    pub fn mobile_share(&self, area: f64) -> f64 {
        let free = self.thickness() - super::LODGED_M;
        if free <= 0. {
            return 0.;
        }
        let share = free / self.depth;
        let grain = 917. * std::f64::consts::FRAC_PI_6 * DIAMETER * DIAMETER * DIAMETER;
        if share * self.swe * 1000. * area >= grain {
            share
        } else {
            0.
        }
    }

    #[inline]
    pub fn courant_rate(&self, dx: f64) -> f64 {
        if self.depth <= 0. || self.swe <= 0. || dx <= 0. {
            return 0.;
        }
        (dot(self.velocity, self.velocity).sqrt() + (G * self.depth).sqrt()) / dx
    }

    /// Sparse surface grains lose normal kinetic energy in impacts with
    /// the exposed bed. Use the same random-asperity closure as minerals.
    /// Ice rebound on ice is 0.60 at -5 C and 0.90 at -20 C (Kobayashi,
    /// 1972). Transfer to mineral ground and linear interpolation between
    /// those endpoints are model assumptions. Dense snow shields the bed.
    #[inline]
    fn encounter_rate(&self) -> f64 {
        let tau = self.swe * (1500. / (917. * DIAMETER));
        if tau >= -f64::EPSILON.ln() || self.velocity == [0.; 2] {
            return 0.;
        }
        let e = 0.6 + 0.02 * (-self.temperature - 5.).clamp(0., 15.);
        let k = (-tau).exp() * (1. - e * e) / (8. * DIAMETER);
        k * dot(self.velocity, self.velocity).sqrt()
    }

    #[inline]
    fn transported_speed(&self, n: [f64; 2], dt: f64) -> f64 {
        let v = dot(self.velocity, n);
        if v == 0. {
            return 0.;
        }
        // Integral of u(t)=u0/(1+k*|u0|*t) over the donor path.
        let b = dt * self.encounter_rate();
        if b > 0. { v * (b.ln_1p() / b) } else { v }
    }

    #[inline]
    fn after_impacts(&self, dt: f64) -> [f64; 2] {
        let b = dt * self.encounter_rate();
        self.velocity.map(|v| v / (1. + b))
    }

    /// Yamanoi & Endo (2002), equations 3, 8 and 9. theta is in volume
    /// percent. Strength is a shear-frame measurement on *intact* snow.
    /// Use the measured range, never extrapolate it to solid ice.
    pub fn intact_shear_pa(&self) -> f64 {
        self.intact_shear_pa_with(&SnowBondParams::default())
    }

    /// Intact snow shear strength using caller-supplied bond parameters, Pa.
    pub fn intact_shear_pa_with(&self, p: &SnowBondParams) -> f64 {
        if self.depth <= 0. || self.swe <= 0. {
            return 0.;
        }
        let rho = (1000. * self.swe / self.depth).clamp(50., 500.);
        let theta = 100. * self.liquid / self.depth;
        9.40e-4 * rho.powf(2.91) * (-p.wet * theta).exp()
    }

    /// Static stress divided by the column's weight per horizontal area. Broken snow has
    /// the slope of a heap, and bonds let it stand as steep as they can carry.
    pub fn rest_slope(&self) -> f64 {
        self.rest_slope_with(&SnowBondParams::default())
    }

    /// Static rest slope using caller-supplied bond parameters.
    pub fn rest_slope_with(&self, p: &SnowBondParams) -> f64 {
        if self.depth <= 0. || self.swe <= 0. {
            return 0.;
        }
        let bits = 1. - self.coarse_with(p);
        let angle = COLD_DEG + WARM_DEG * thermal_gain(self.temperature) + BITS_DEG * bits;
        let loose = angle.to_radians().tan();
        let whole = self.whole_with(p);
        if whole <= 0. {
            return loose;
        }
        let yield_pa = whole * self.intact_shear_pa_with(p);
        // Once the deposit is thinner than a layer of grains, bond area
        // decreases with inventory. A solid ice sphere presents 3/(2ρD)
        // m²/kg. Factor the ratio first to avoid a singular shear/weight
        // from applying a full square metre of bonds to a speck of ice.
        let ice = 1000. * self.swe;
        let covered_per_mass = -(-ice * (1.5 / (917. * DIAMETER))).exp_m1() / self.mass_per_area();
        loose.max(yield_pa / G * covered_per_mass)
    }

    /// Its thickness as far as it pushes on the layer beside it. A bank that stands by its
    /// own strength does not lean on what lies at its foot, which only feels the slope
    /// of the ground. With the push of a liquid, loose snow in a pit ran at 28 m/s
    /// against the wall across from the bank and never came to rest. It loses that
    /// strength as it slips. When all of it was gone at any speed above zero, a heap
    /// stood or ran out by how much a step slows it: 45° at 1/60 s, 20° at 1/240 s.
    fn leans_on_with(&self, foot: &Snow, spacing: f64, p: &SnowBondParams) -> f64 {
        let (h, low) = (self.thickness(), foot.thickness());
        let above = self.bed + h - foot.bed - low;
        if above <= 0. || above > spacing * self.rest_slope_with(p) {
            return h;
        }
        let stands = h.min(low).max(foot.bed + low - self.bed);
        stands + self.slip() * (h - stands)
    }

    /// How far it has come from standing, 0, to sliding freely, 1.
    #[inline]
    fn slip(&self) -> f64 {
        let f = dot(self.velocity, self.velocity) / (G * self.depth.clamp(DIAMETER, SLIPS_M));
        if f >= 1. {
            1.
        } else {
            f * (3. - 2. * f.sqrt())
        }
    }

    #[inline]
    fn basal_slope_with(&self, p: &SnowBondParams) -> f64 {
        if self.swe <= 0. || self.depth <= 0. {
            return 0.;
        }
        // The dynamic end point is independent of temperature and
        // packing once shear has broken the contact network.
        let slip = self.slip();
        if slip >= 1. {
            return SLIDES_DEG.to_radians().tan();
        }
        let rest = self.rest_slope_with(p);
        // Broken bonds leave geometric interlocking alone. The cold
        // rounded-grain tangent is inside the measured 0.22..0.55 dynamic
        // chute range of Platzer et al. (2007). This is not a chute fit.
        let sliding = SLIDES_DEG.to_radians().tan().min(rest);

        (1. - slip) * rest + slip * sliding
    }
}

/// The horizontal centre offset includes the tangential shift at 2:1
/// faces. Evaluate on old columns. Do not limit pressure with the volume.
#[inline]
pub fn flux_between(a: &Snow, b: &Snow, face: Face, center_delta: [f64; 2], dt: f64) -> Flux {
    flux_between_with(a, b, face, center_delta, dt, &SnowBondParams::default())
}

/// Snow face flux using caller-supplied bond parameters.
#[inline]
pub fn flux_between_with(
    a: &Snow,
    b: &Snow,
    face: Face,
    center_delta: [f64; 2],
    dt: f64,
    p: &SnowBondParams,
) -> Flux {
    if dt <= 0. || face.length <= 0. || face.distance <= 0. {
        return Flux::default();
    }
    let lip = a.bed.max(b.bed);
    let ha = (a.thickness() - (lip - a.bed)).max(0.);
    let hb = (b.thickness() - (lip - b.bed)).max(0.);
    let oa = if ha > 0. { ha / a.thickness() } else { 0. };
    let ob = if hb > 0. { hb / b.thickness() } else { 0. };
    let geometry = Flux {
        face,
        center_delta,
        open: [
            if a.thickness() == 0. && a.bed >= b.bed {
                1.
            } else {
                oa
            },
            if b.thickness() == 0. && b.bed >= a.bed {
                1.
            } else {
                ob
            },
        ],
        ..Default::default()
    };
    if ha == 0. && hb == 0. {
        return geometry;
    }
    let ua = a.transported_speed(face.normal, dt);
    let ub = b.transported_speed(face.normal, dt);
    // Contact speed is weighted by communicating mass. An infinitesimal
    // moving sheet cannot entrain half of a neighbouring stationary bank.
    let speed = stream::contact_mean(ua, ub, oa * a.mass_per_area(), ob * b.mass_per_area());
    // Nor can a film that slides away pull a bank along that stands. It drew a trickle
    // out of it for minutes.
    let speed = if speed >= 0. {
        speed.min(ua.max(0.))
    } else {
        speed.max(ub.min(0.))
    };
    let mut rate = speed * if speed >= 0. { ha } else { hb };
    let head = ha - hb;
    // Even cold loose grains cannot pass below this slope. Avoid
    // evaluating the full bonding law for these strictly static faces.
    if head.abs() > face.distance * COLD_DEG.to_radians().tan() {
        let donor = if head > 0. { a } else { b };
        let spacing = dot(center_delta, center_delta).sqrt();
        let excess = (head.abs() - spacing * donor.rest_slope_with(p)).max(0.);
        if excess > 0. {
            let gradient = head / face.distance;
            let wave = (G * ha.max(hb) / (1. + gradient * gradient / 3.)).sqrt();
            rate += 0.5 * head.signum() * wave * excess;
        }
    }
    // Both halves feel the same signed pressure gradient. A height drop
    // outside the communicating layer adds no fictitious static pressure.
    let force = 0.5 * G * head * face.length;
    Flux {
        volume: rate * face.length * dt,
        force_a: face.normal.map(|n| n * force * a.mass_per_area() * oa),
        force_b: face.normal.map(|n| n * force * b.mass_per_area() * ob),
        ..geometry
    }
}

/// Update the advected velocity after applying donor-limited mass and
/// momentum. Scale the force by min(1,new_mass/old_mass) on depletion so
/// removing material cannot amplify the pressure impulse on its residue.
pub fn advance(snow: &mut Snow, area: f64, dt: f64, force: [f64; 2]) {
    advance_with(snow, area, dt, force, &SnowBondParams::default());
}

/// Velocity update using caller-supplied bond parameters.
pub fn advance_with(snow: &mut Snow, area: f64, dt: f64, force: [f64; 2], p: &SnowBondParams) {
    if dt <= 0. || area <= 0. {
        return;
    }
    let mass = area * snow.mass_per_area();
    if mass <= 0. || snow.swe <= 0. || snow.depth <= 0. {
        snow.velocity = [0.; 2];
        return;
    }
    snow.velocity = snow.after_impacts(dt);
    let next = [
        snow.velocity[0] + dt * force[0] / mass,
        snow.velocity[1] + dt * force[1] / mass,
    ];
    let speed = next[0].hypot(next[1]);
    let arrest = G * dt * snow.basal_slope_with(p);
    snow.velocity = if speed <= arrest {
        [0.; 2]
    } else {
        next.map(|v| v * (1. - arrest / speed))
    };
}

/// Accumulate one endpoint, including faces whose transport is zero.
/// Scratch is shared with the mineral step. Start at Change::default().
#[inline]
pub fn add_force(stress: &mut Change, a: &Snow, b: &Snow, f: &Flux, first: bool) {
    add_force_with(stress, a, b, f, first, &SnowBondParams::default());
}

/// Accumulate one endpoint using caller-supplied bond parameters.
#[inline]
pub fn add_force_with(
    stress: &mut Change,
    a: &Snow,
    b: &Snow,
    f: &Flux,
    first: bool,
    p: &SnowBondParams,
) {
    let (this, other) = if first { (a, b) } else { (b, a) };
    let spacing = dot(f.center_delta, f.center_delta).sqrt();
    stream::add_force(
        stress,
        *f,
        first,
        b.bed - a.bed,
        other.leans_on_with(this, spacing, p),
    );
}

/// Full stencil update. Old state supplies pressure and geometric slopes.
/// New state already contains advected mass and specific momentum. The
/// layer is isotropic. Never apply the mineral fabric tensor to snow.
pub fn advance_resolved(old: &Snow, snow: &mut Snow, area: f64, dt: f64, stress: Change) {
    advance_resolved_with(old, snow, area, dt, stress, &SnowBondParams::default());
}

/// Full stencil update using caller-supplied bond parameters.
pub fn advance_resolved_with(
    old: &Snow,
    snow: &mut Snow,
    area: f64,
    dt: f64,
    mut stress: Change,
    p: &SnowBondParams,
) {
    if dt <= 0. || area <= 0. {
        return;
    }
    let previous = old.mass_per_area();
    let now = snow.mass_per_area();
    if now <= 0. || snow.depth <= 0. || snow.swe <= 0. {
        snow.velocity = [0.; 2];
        return;
    }
    let source = stress.resolve(area, previous, 1., old.thickness());
    if snow.velocity == [0.; 2] {
        let low = G * COLD_DEG.to_radians().tan() * area * now.max(previous);
        if dot(source.force, source.force) <= low * low {
            return;
        }
    }
    let mass = area * now.max(previous);
    let impulse = if mass > 0. {
        source.force.map(|f| dt * f / mass)
    } else {
        [0.; 2]
    };
    snow.velocity = snow.after_impacts(dt);
    snow.velocity = stress.project(
        &source,
        snow.velocity,
        impulse,
        G * dt * snow.basal_slope_with(p),
        area.sqrt(),
        dt,
    );
}

/// Apparent optical cover inferred from a fresh 160 kg/m³ snowfall over
/// a dark platform, Perovich (2007), Fig. 3, approximately 550 nm. This
/// interpolates *apparent albedo*, not measured direct transmission. For
/// a projected tile, average this quantity after evaluating each cell.
#[inline]
pub fn opacity(swe_m: f64) -> f64 {
    // Optical resistance proportional to ice mass. Solve the rational
    // response at 5 mm with the bare and deepest measurements as anchors.
    const HALF_MASS: f64 = 0.8 * (0.934 - 0.588) / (0.588 - 0.165);
    let mass = 1000. * swe_m.max(0.);
    // Close smoothly between the end of rapid growth (100 mm) and
    // the deepest sample (147 mm). No transmission through an opaque
    // bank and no artificial mass added by the renderer.
    if mass >= 23.52 {
        return 1.;
    }
    let x = ((mass - 16.) / (23.52 - 16.)).max(0.);
    (mass + HALF_MASS * x * x * (3. - 2. * x)) / (mass + HALF_MASS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_snow_bits_eq(a: &Snow, b: &Snow) {
        assert_eq!(a.bed.to_bits(), b.bed.to_bits());
        assert_eq!(a.depth.to_bits(), b.depth.to_bits());
        assert_eq!(a.swe.to_bits(), b.swe.to_bits());
        assert_eq!(a.liquid.to_bits(), b.liquid.to_bits());
        assert_eq!(a.temperature.to_bits(), b.temperature.to_bits());
        assert_eq!(a.velocity[0].to_bits(), b.velocity[0].to_bits());
        assert_eq!(a.velocity[1].to_bits(), b.velocity[1].to_bits());
        assert_eq!(a.pressed.to_bits(), b.pressed.to_bits());
        assert_eq!(a.bond.to_bits(), b.bond.to_bits());
        assert_eq!(a.grain.to_bits(), b.grain.to_bits());
    }

    #[test]
    fn snow_checkpoint_roundtrips_exact_bits_and_rejects_corrupt_inputs() {
        let original = Snow {
            bed: 4.125,
            depth: 0.483_21,
            swe: 0.132_95,
            liquid: 0.004_12,
            temperature: -4.75,
            velocity: [0.312_5, -0.0],
            pressed: 0.118_75,
            bond: 0.642_19,
            grain: 0.000_82,
        };
        let bytes = original.checkpoint().unwrap();
        let mut restored = Snow::default();
        restored.restore(&bytes).unwrap();
        assert_snow_bits_eq(&original, &restored);

        let snapshot = restored;
        let truncated = &bytes[..bytes.len() - 1];
        assert_eq!(
            restored.restore(truncated).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        let mut bad_magic = bytes.clone();
        bad_magic[3] = b'Z';
        assert_eq!(
            restored.restore(&bad_magic).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        let mut bad_version = bytes.clone();
        bad_version[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(
            restored.restore(&bad_version).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        assert_snow_bits_eq(&snapshot, &restored);

        // Codec pins IEEE-754 bit-exact roundtrip including non-finite payloads.
        let special = Snow {
            bed: f64::INFINITY,
            depth: f64::NEG_INFINITY,
            swe: f64::from_bits(0x7ff8_0000_0000_1234),
            liquid: -0.0,
            temperature: f64::from_bits(0xfff8_0000_0000_5678),
            velocity: [f64::INFINITY, f64::NEG_INFINITY],
            pressed: 0.0,
            bond: 1.0,
            grain: GRAIN_M,
        };
        let special_bytes = special.checkpoint().unwrap();
        let mut special_out = Snow::default();
        special_out.restore(&special_bytes).unwrap();
        assert_snow_bits_eq(&special, &special_out);
    }

    #[test]
    fn snow_checkpoint_matches_uninterrupted_run_for_120_ticks() {
        let dx = 0.14;
        let area = dx * dx;
        let dt = 1. / 60.;
        let face = Face {
            normal: [1., 0.],
            length: dx,
            distance: dx,
        };
        let step_drift = |cols: &mut [Snow; 5], tick: usize| {
            if tick == 8 || tick == 72 {
                cols[2].press(Press {
                    pascals: 45e3,
                    covered: 0.75,
                    width: 0.26,
                    passes: 0.5,
                    dt,
                });
            }
            for s in cols.iter_mut() {
                // Sintering bond growth and viscous settling must stay bit-exact across restore.
                s.rest_under(250., 60.);
            }
            let old = *cols;
            let mut stress = [Change::default(); 5];
            let mut fluxes = [Flux::default(); 4];
            for i in 0..4 {
                fluxes[i] = flux_between(&old[i], &old[i + 1], face, [dx, 0.], dt);
                add_force(&mut stress[i], &old[i], &old[i + 1], &fluxes[i], true);
                add_force(&mut stress[i + 1], &old[i], &old[i + 1], &fluxes[i], false);
            }
            let mut out = [0.; 5];
            for (i, f) in fluxes.iter().enumerate() {
                if f.volume > 0. {
                    out[i] += f.volume;
                } else {
                    out[i + 1] -= f.volume;
                }
            }
            let limit = |i: usize| {
                let avail = old[i].mobile_share(area) * old[i].depth * area;
                if out[i] > avail && out[i] > 0. {
                    avail / out[i]
                } else {
                    1.
                }
            };
            let mut mom = old.map(|s| s.velocity.map(|v| v * s.mass_per_area() * area));
            for (i, flux) in fluxes.iter().enumerate() {
                let share = if flux.volume >= 0. {
                    limit(i)
                } else {
                    limit(i + 1)
                };
                let dv = flux.volume * share;
                if dv == 0. {
                    continue;
                }
                let (donor, recv) = if dv > 0. { (i, i + 1) } else { (i + 1, i) };
                let vol = old[donor].depth * area;
                if vol <= 0. {
                    continue;
                }
                let frac = (dv.abs() / vol).min(1.);
                let d_depth = old[donor].depth * frac;
                let d_swe = old[donor].swe * frac;
                let d_liq = old[donor].liquid * frac;
                let d_pressed = old[donor].pressed * frac;
                let d_mass = old[donor].mass_per_area() * area * frac;
                let recv_mass = cols[recv].mass_per_area() * area;
                cols[donor].depth -= d_depth;
                cols[donor].swe -= d_swe;
                cols[donor].liquid -= d_liq;
                cols[donor].pressed -= d_pressed;
                cols[recv].depth += d_depth;
                cols[recv].swe += d_swe;
                cols[recv].liquid += d_liq;
                cols[recv].pressed += d_pressed;
                let total_mass = recv_mass + d_mass;
                if total_mass > 0. {
                    let w = d_mass / total_mass;
                    cols[recv].temperature += (old[donor].temperature - cols[recv].temperature) * w;
                    cols[recv].bond += (old[donor].bond - cols[recv].bond) * w;
                    cols[recv].grain += (old[donor].grain - cols[recv].grain) * w;
                }
                for k in 0..2 {
                    let dm = old[donor].velocity[k] * d_mass;
                    mom[donor][k] -= dm;
                    mom[recv][k] += dm;
                }
            }
            for i in 0..5 {
                let mass = cols[i].mass_per_area() * area;
                cols[i].velocity = if mass > 0. {
                    mom[i].map(|p| p / mass)
                } else {
                    [0.; 2]
                };
                advance_resolved(&old[i], &mut cols[i], area, dt, stress[i]);
            }
        };

        let mut continuous: [Snow; 5] = std::array::from_fn(|i| Snow {
            bed: 2.0 - 0.16 * i as f64,
            depth: 0.55 - 0.06 * i as f64,
            swe: 0.14 - 0.015 * i as f64,
            liquid: 0.002 * i as f64,
            temperature: -7.5 + 0.8 * i as f64,
            velocity: [0.25, 0.],
            pressed: 0.03 * i as f64,
            bond: 0.35 + 0.05 * i as f64,
            grain: GRAIN_M * (1. + 0.25 * i as f64),
        });
        for tick in 0..30 {
            step_drift(&mut continuous, tick);
        }
        let saved: Vec<Vec<u8>> = continuous.iter().map(|c| c.checkpoint().unwrap()).collect();
        let mut restored = [Snow::default(); 5];
        for (col, bytes) in restored.iter_mut().zip(&saved) {
            col.restore(bytes).unwrap();
        }
        for tick in 30..150 {
            step_drift(&mut continuous, tick);
            step_drift(&mut restored, tick);
            for (a, b) in continuous.iter().zip(&restored) {
                assert_snow_bits_eq(a, b);
            }
        }
        // Bonds must have grown and mass must have flowed down the drift.
        assert!(
            continuous[0].bond > 0.355,
            "expected sintering bond growth above 0.35, got {}",
            continuous[0].bond
        );
        assert!(
            continuous[4].depth > 0.31,
            "expected snow advection into lowest cell, got {}",
            continuous[4].depth
        );
    }
}
