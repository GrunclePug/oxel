//! Area integrals on the rotating, loaded tread. A waterline crosses
//! fractional rows during one mechanical step. Point sampling aliases
//! entire grooves at wheel speeds commensurate with the substep rate.
use super::*;
use std::f64::consts::TAU;
use terrain_systems::GRAVITY;

/// Physical tread at the mechanical midpoint pose. Row zero starts at local -Y
/// and rows advance towards -Z. Columns run from -axle to +axle.
/// The callback returns open depth (recess minus load), in metres.
/// The vehicle already mirrors the left tyres into their physical axes.
pub struct TreadSurface<'a> {
    pub spin: f64,
    pub around: usize,
    pub across: usize,
    pub opening: &'a dyn Fn(usize, usize) -> f64,
}

#[derive(Clone, Copy)]
pub(super) struct Passage<'a> {
    pub tread: &'a TreadSurface<'a>,
    pub index: u64,
    pub strip: usize,
    pub strips: usize,
}

impl Passage<'_> {
    /// Add the golden-ratio conjugate modulo one in Q64. Decouple the
    /// inlet mixture from both tyre row order and the angular quadrature.
    pub fn donor_phase(self) -> f64 {
        let n = self
            .index
            .wrapping_mul(self.strips as u64)
            .wrapping_add(self.strip as u64);
        let fraction = n.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (fraction >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// Rotate by the fractional parts of the roots of 2, 3 and 7 in Q64, and by those
    /// of 11, 13 and 17. Each wet stroke, strip and outlet branch has a pair of sizes,
    /// and one of the two, independent of the wheel angle and donor quadratures.
    pub fn sizes(self, tail: bool) -> [f64; 2] {
        let turned = |[stroke, strip, branch]: [u64; 3]| {
            let phase = self
                .index
                .wrapping_add(1)
                .wrapping_mul(stroke)
                .wrapping_add((self.strip as u64).wrapping_mul(strip))
                .wrapping_add(u64::from(tail) * branch);
            (phase >> 11) as f64 / (1_u64 << 53) as f64
        };
        [
            turned([
                0x6a09_e667_f3bc_c909,
                0xbb67_ae85_84ca_a73b,
                0xa54f_f53a_5f1d_36f1,
            ]),
            turned([
                0x510e_527f_ade6_82d1,
                0x9b05_688c_2b3e_6c1f,
                0x1f83_d9ab_fb41_bd6b,
            ]),
        ]
    }

    /// Stratify across the width. The van der Corput ordinate visits
    /// each of 2^n subdivisions once per 2^n successive wet strokes.
    /// Use an odd permutation on the second stratum so successive
    /// high and low angles are not geometrically locked together.
    pub fn ordinate(self, tail: bool) -> f64 {
        let n = (self.index / self.strips as u64).wrapping_add(1);
        let bin = if tail { n.wrapping_mul(3) } else { n };
        let ordinate = (bin.reverse_bits() >> 11) as f64 / (1_u64 << 53) as f64;
        let strip = (self.strip + self.index as usize % self.strips) % self.strips;
        (strip as f64 + ordinate) / self.strips as f64
    }
}

/// Pocket water balance for one rising strip. Liquid is supplied by
/// hydrostatic head and by squeeze flow between the lands and the bed.
pub(super) struct Film {
    supported: f64,
    drained: f64,
    gap: f64,
    depth: f64,
    centre_rise: f64,
}

impl Film {
    pub fn new(
        q: &Immersion,
        spin: f64,
        up: f64,
        angle: f64,
        gap: f64,
        depth: f64,
        rise_speed: f64,
    ) -> Self {
        let (s, c) = angle.sin_cos();
        let mean_cos = s / angle;
        let head = (q.radius * up * (mean_cos - c)).clamp(0., depth);
        let outward = spin * spin * q.radius + GRAVITY * up * mean_cos;
        let rise = angle / spin.abs();
        Self {
            supported: (GRAVITY * head / outward).min((2. * GRAVITY * head).sqrt() * 2. * rise),
            drained: (0.5 * outward).sqrt() * rise,
            gap: gap.max(0.),
            depth,
            centre_rise: rise_speed,
        }
    }

    pub fn capacity(&self, length: f64) -> f64 {
        (length - self.gap).max(0.)
    }

    pub fn fraction(&self, capacity: f64) -> f64 {
        if capacity > self.depth {
            self.depth / capacity
        } else {
            1.
        }
    }

    pub fn retained(&self, length: f64, fraction: f64) -> f64 {
        let held = self.supported.min(length);
        let sealed = self.capacity(length) * fraction;
        // d(excess)/dt = -sqrt(2 a excess).
        let remaining = ((sealed - held).max(0.).sqrt() - self.drained).max(0.);
        held + remaining * remaining
    }
}

/// Equivalent rectangular support of the outgoing liquid. Match the
/// first and second moments of the liquid flux in axial position.
pub(super) struct Mouth {
    pub water: f64,
    pub length: f64,
    pub offset: f64,
    pub width: f64,
}

impl TreadSurface<'_> {
    pub(super) fn sweep(
        &self,
        q: &Immersion,
        rim: V,
        ds: f64,
        sweep: f64,
        film: Film,
    ) -> Option<Mouth> {
        if self.around == 0
            || self.across == 0
            || !self.spin.is_finite()
            || !sweep.is_finite()
            || sweep <= 0.
        {
            return None;
        }
        let theta = (-dot(rim, q.forward)).atan2(-dot(rim, q.up));
        let count = self.around as f64;
        let rows = count * (sweep / TAU);
        let start = (theta - self.spin - 0.5 * sweep).rem_euclid(TAU) * (count / TAU);
        let full = (rows / count).floor();
        let end = start + rows.rem_euclid(count);
        let dx = q.width / self.across as f64;
        let axis = dot(rim, q.axle);
        let left = (axis - 0.5 * ds + 0.5 * q.width) / dx;
        let right = (axis + 0.5 * ds + 0.5 * q.width) / dx;
        let first = start.floor() as usize;
        // Each repeated revolution visits exactly the same bins.
        let last = if full > 0. {
            first + self.around
        } else {
            (end.ceil() as usize).min(first + self.around)
        };
        let mut mass = 0.;
        let mut path = 0.;
        let mut moment = 0.;
        let mut square = 0.;
        let bins = (left.floor() as usize)..(right.ceil() as usize).min(self.across);
        // Chassis roll changes the rise speed across a strip. Use the
        // same local velocity for a partly exposed pocket as for a full row.
        let rise_per_bin = cross(q.angular_velocity, q.axle)[1] * dx;
        for j in first..last {
            let y = j as f64;
            let portion = |u: f64| ((u + 1.).min(end) - u.max(start)).max(0.);
            let weight = full + portion(y) + portion(y + count);
            let row = j % self.around;
            let bin = |i: usize| {
                let d = (self.opening)(row, i);
                let d = if d.is_finite() {
                    d.clamp(0., q.lug_height)
                } else {
                    0.
                };
                let a = (i as f64).max(left);
                let b = (i as f64 + 1.).min(right);
                (d, b - a, 0.5 * (a + b - left - right))
            };
            // Integrate actual available void volume across the lands of
            // this row. Divide the trapped film among connected pockets
            // in proportion to capacity. A near-zero bevel must not consume
            // as much water as a deep groove. Row exposure never dilutes
            // its separation threshold, even across a fractional step.
            let fill = if film.depth < film.capacity(q.lug_height) {
                let mut demand = 0.;
                for i in bins.clone() {
                    let (d, span, _) = bin(i);
                    demand += span * film.capacity(d);
                }
                film.fraction(demand * dx / ds)
            } else {
                1.
            };
            for i in bins.clone() {
                let (d, span, x) = bin(i);
                if d <= 0. {
                    continue;
                }
                let liquid = film.retained(d, fill);
                let rise = (film.centre_rise + rise_per_bin * x).max(0.);
                if WATER_DENSITY * rise * rise * liquid < SURFACE_TENSION {
                    continue;
                }
                let w = weight * span * liquid;
                mass += w;
                path += w * d;
                moment += w * x;
                square += w * (x * x + span * span / 12.);
            }
        }
        if mass <= 0. {
            return None;
        }
        let center = moment / mass;
        Some(Mouth {
            water: mass * (dx / ds) / rows,
            length: path / mass,
            offset: center * dx,
            width: dx * (12. * (square / mass - center * center).max(0.)).sqrt(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_multi_turn_aperture_resolves_the_wrapped_row_once_per_pass() {
        let q = Immersion {
            radius: 0.44,
            width: 0.34,
            lug_height: 0.02,
            up: [0., 1., 0.],
            axle: [1., 0., 0.],
            forward: [0., 0., 1.],
            ..Default::default()
        };
        let film = || Film {
            supported: 0.1,
            drained: 0.,
            gap: 0.,
            depth: 0.3,
            centre_rise: 2.,
        };
        // One groove in the first and last rows. After two revolutions
        // the extra half row straddles the periodic seam equally.
        let step = TAU / 448.;
        let sweep = 2. * TAU + step / 2.;
        let surface = TreadSurface {
            around: 448,
            across: 32,
            spin: 0.,
            opening: &|j, i| {
                if i == 5 && (j == 0 || j == 447) {
                    q.lug_height
                } else {
                    0.
                }
            },
        };
        let m = surface
            .sweep(&q, [0., -q.radius, 0.], q.width, sweep, film())
            .unwrap();
        let expected = q.lug_height * 4.5 / (896.5 * 32.);
        assert!((m.water / expected - 1.).abs() < 1e-12);
        assert!((m.offset - (-0.5 + 5.5 / 32.) * q.width).abs() < 1e-13);
        assert!((m.width - q.width / 32.).abs() < 1e-13);
    }
}
