//! Tread breakup and still-air motion. The inventory remains loose-equivalent
//! mineral volume. Drag and contact see the area and radius of the fragments,
//! never a sphere made by compressing all the cargo into a single object.
use super::*;
use crate::grading;

/// Occupied bounds of one released tread sector in SI units. Axle and
/// increasing-angle tangent are unit vectors in the body's inertial frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct TreadRelease {
    pub omega: f64,
    pub radius: f64,
    pub extent: [f64; 2], // occupied arc length, width
    pub axle: [f64; 3],
    pub tangent: [f64; 3],
    pub stress_pa: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Packet {
    pub(super) radius: f64,
    pub(super) count: f64,
    pub(super) mineral_area: [f64; 4],
    pub(super) strip: [f64; 3],
    pub(super) arc: [f64; 3],
    pub(super) sigma_speed: [f64; 3],
    pub(super) spread: [f64; 3],
    /// Random velocity in m/s and the distance it has led to in m.
    pub(super) scatter: [f64; 2],
}

const AIR_DENSITY: f64 = 1.225;
const AIR_VISCOSITY: f64 = 1.81e-5;
pub(super) const SAND_M: f64 = 0.00085;

// Lu, Wu & Tan (2007), Fig. 5a and 5c. Use separate measured
// pendular and capillary regimes at 45% porosity (silty) and 40%
// (medium). Extend the medium-sand capillary scale toward gravel.
// Silty sand is a bulk strength proxy for the two fine stocks. The
// elastoplastic cohesion of a true clay was not measured by this rig.
pub(super) fn tensile(moisture: f64, diameter: f64) -> f64 {
    let s = if moisture.is_finite() {
        moisture.clamp(0., 1.)
    } else {
        0.
    };
    if diameter < 0.000451 {
        return if s <= 0.2 {
            1448. * s / 0.2
        } else if s <= 0.9 {
            1448. + (930. - 1448.) * (s - 0.2) / 0.7
        } else {
            930. * (1. - s) / 0.1
        };
    }
    let pa = if s <= 0.3 {
        450. * s / 0.3
    } else if s <= 0.9 {
        450. + (890. - 450.) * (s - 0.3) / 0.6
    } else {
        890. * (1. - s) / 0.1
    };
    pa * (0.000451 / diameter)
}

fn sphere_drag(speed: f64, r: f64, per_kg: f64) -> (f64, f64) {
    let scale = 2. * r * AIR_DENSITY / AIR_VISCOSITY;
    let re = speed * scale;
    let a = 24. / scale;
    let b = a * 0.15 * re.powf(0.681);
    let c = 0.407 * speed * re / (re + 8710.);
    let w = 0.5 * AIR_DENSITY * PI * r * r * per_kg;
    (
        w * (a + b + c),
        w * (0.681 * b + (1. + 8710. / (re + 8710.)) * c),
    )
}

/// Deceleration per unit speed in 1/s of a ball in still air.
pub fn air_drag_rate(speed: f64, radius: f64, density: f64) -> f64 {
    let kg = density * 4. / 3. * PI * radius.powi(3);
    if kg > 0. {
        sphere_drag(speed, radius, 1. / kg).0
    } else {
        0.
    }
}

impl Grain {
    /// Break a sector mechanically at detachment. A hemispherical fragment
    /// pulled by its flat face requires 2*rho*a*r/3 tensile traction. The
    /// largest survivable fragment is limited also by the available layer.
    /// Each mineral contributes surface independently. Combine via the
    /// Sauter radius (same volume and projected area), not a count mean.
    pub fn from_tread(&mut self, tread: TreadRelease) {
        // Legacy single-stock callers describe a filled rectangle. World
        // releases supply direct acceleration and occupied area below.
        let area = tread.extent[0] * tread.extent[1];
        let a = if tread.stress_pa > 0. {
            tread.stress_pa * area / self.mass()
        } else {
            tread.omega.powi(2) * tread.radius
        };
        self.from_tread_loading(tread, a, area);
    }

    /// Radial detachment acceleration (m/s²) and actual occupied area
    /// (m²) before release. Neither snow stock nor empty tread bins are
    /// counted as an additional acceleration of the minerals.
    pub fn from_tread_loading(&mut self, tread: TreadRelease, a: f64, area: f64) {
        self.packet = Packet::default();
        let [length, width] = tread.extent;
        let m = self.mass();
        if !(m > 0. && length > 0. && width > 0. && tread.radius > 0. && area > 0. && a >= 0.)
            || ![
                m,
                length,
                width,
                tread.radius,
                tread.omega,
                tread.stress_pa,
                area,
                a,
            ]
            .into_iter()
            .chain(tread.axle)
            .chain(tread.tangent)
            .all(f64::is_finite)
        {
            self.resolve_residue();
            return;
        }
        let loose = self.volume();
        let thickness = loose / area;
        let size_limit = 0.5 * thickness.min(length).min(width);
        let widths = self.diameters();
        let mut volume = 0.;
        let mut area_factor = 0.;
        for (i, diameter) in widths.into_iter().enumerate() {
            if self.volumes[i] <= 0. {
                continue;
            }
            let stress = tensile(self.moisture, diameter);
            let primary = 0.5 * diameter;
            let bulk = BULK_DENSITY[i];
            // A single grain has no intergrain voids. The surface
            // contribution to effective density decays as r0/r, the
            // ratio of grain to aggregate length. Thus rho(r)*r is
            // affine and the tensile bound can be solved explicitly.
            let excess = (measured::QUARTZ_DENSITY - bulk) * primary;
            let bound = if a > 0. {
                (1.5 * stress / a - excess) / bulk
            } else {
                size_limit
            };
            let r = size_limit.min(bound).max(primary);
            let density = bulk + excess / r;
            let v = (self.volumes[i] / loose) * (bulk / density);
            volume += v;
            area_factor += v / r;
            self.packet.mineral_area[i] = v / r;
        }
        if volume <= 0. {
            return;
        }
        // Less than one grain represents fractional projected occupancy.
        // Do not shrink its physical radius or drag time with the inventory.
        let radius = volume / area_factor;
        let count = loose * (0.75 / PI * volume / radius.powi(3));
        self.packet.mineral_area = self.packet.mineral_area.map(|a| a / area_factor);
        self.packet.radius = radius;
        self.packet.count = count;
        if count <= 1. {
            return;
        }
        self.packet.strip = mul(tread.axle, width);
        self.packet.arc = mul(tread.tangent, length);
        // Velocity gradient along a rotating occupied arc. Std. deviation
        // of an interval of length L is L/sqrt(12). No random side impulse.
        self.packet.sigma_speed = mul(
            cross(tread.axle, self.packet.arc),
            tread.omega / 12_f64.sqrt(),
        );
    }

    pub(super) fn diameters(&self) -> [f64; 4] {
        // Hydro's independently represented silt and clay classes.
        // Retain the measured dry sand stock before suspension.
        [
            grading::surface(self.volumes).d50,
            SAND_M,
            0.000056,
            0.000008,
        ]
    }

    /// Blast can act on an arbitrarily small positive remnant. Below
    /// one primary grain the inventory specifies its occupation, not
    /// the diameter of a new size class. Calculate area per unit mass
    /// first so the last representable positive volume is retained.
    pub(super) fn resolve_residue(&mut self) {
        if self.packet.radius > 0. {
            return;
        }
        let m = self.mass();
        // A median is not a lower sieve cut. A detached 20 mm stone
        // can exist below the exposed 47 mm median on the coarse bar.
        // Use the no. 4 (4.75 mm) separation for gravel remnants only.
        const GRAVEL_CUT: f64 = 0.00475;
        if m <= 0. || m >= measured::QUARTZ_DENSITY * (PI / 6.) * GRAVEL_CUT.powi(3) {
            return;
        }
        let mut d = self.diameters();
        d[0] = GRAVEL_CUT;
        let area: [f64; 4] =
            std::array::from_fn(|i| (self.volumes[i] * BULK_DENSITY[i] / m) * (2. / d[i]));
        let sum = total(area);
        if !(sum > 0. && sum.is_finite()) {
            return;
        }
        let r = 1. / sum;
        let one = measured::QUARTZ_DENSITY * (4. * PI / 3.) * r.powi(3);
        if m < one {
            self.packet.radius = r;
            self.packet.count = m / one;
            self.packet.mineral_area = area.map(|s| s / sum);
        }
    }

    /// Leave these fractions of each mineral in flight after interception.
    /// Each captured fragment takes its projected area with it. The ones
    /// that missed still have the same representative radius.
    pub fn retain_fragments(&mut self, left: [f64; 4]) {
        let volumes = std::array::from_fn(|i| self.volumes[i] * left[i]);
        if volumes == self.volumes {
            return;
        }
        self.volumes = volumes;
        if self.packet.radius > 0. {
            let area = std::array::from_fn(|i| self.packet.mineral_area[i] * left[i]);
            let share = total(area);
            self.packet.count *= share;
            self.packet.mineral_area = if share > 0. {
                area.map(|a| a / share)
            } else {
                [0.; 4]
            };
        }
    }

    /// Equivalent count giving the actual projected area N*pi*r².
    pub fn solid_count(&self) -> f64 {
        if self.packet.radius > 0. {
            self.packet.count
        } else {
            1.
        }
    }
    pub fn solid_radius(&self) -> f64 {
        if self.packet.radius > 0. {
            self.packet.radius
        } else {
            self.radius()
        }
    }
    /// Normalized projections in G/S/D/M order. For a release these
    /// are the same V_i/r_i terms as the combined Sauter radius. A
    /// single undivided clod has one common radius, hence volume shares.
    pub fn mineral_area(&self) -> [f64; 4] {
        if self.packet.radius > 0. {
            return self.packet.mineral_area;
        }
        let v = self.volume();
        if v > 0. {
            self.volumes.map(|h| h / v)
        } else {
            [0.; 4]
        }
    }

    pub fn spread_m(&self) -> [f64; 3] {
        self.packet.spread
    }
    /// One standard deviation in metres of the random spread since launch.
    pub fn scatter_m(&self) -> f64 {
        self.packet.scatter[1]
    }
    pub fn source_strip_m(&self) -> [f64; 3] {
        self.packet.strip
    }
    pub fn source_arc_m(&self) -> [f64; 3] {
        self.packet.arc
    }
    /// The patch over which its pieces are spread by now, as two sides, and the
    /// deviation of the chance on top of that.
    pub fn patch(&self) -> ([[f64; 3]; 2], f64) {
        let arc = add(self.packet.arc, mul(self.packet.spread, 12_f64.sqrt()));
        ([self.packet.strip, arc], self.packet.scatter[1])
    }
    /// Something has pushed the pieces together into this patch.
    pub fn squeeze(&mut self, [strip, arc]: [[f64; 3]; 2], scatter: f64) {
        self.packet.strip = strip;
        self.packet.arc = arc;
        self.packet.scatter[1] = scatter;
        (self.packet.spread, self.packet.sigma_speed) = ([0.; 3], [0.; 3]);
    }
    pub fn panel_restitution(&self) -> f64 {
        self.restitution(true, self.moisture)
    }
    pub(super) fn displacement_volume(&self) -> f64 {
        if self.packet.radius > 0. {
            // Water occupies connected pores in these permeable
            // fragments. Buoyancy only displaces solid mineral volume.
            self.mass() / measured::QUARTZ_DENSITY
        } else {
            self.volume()
        }
    }

    // Brown & Lawler (2003), Eq. 19 for a sphere. Return the coefficient
    // of v and its derivative with respect to log speed. Keeping u*Cd
    // together gives the Stokes limit at zero velocity.
    pub(super) fn air_rate(&self, speed: f64, r: f64) -> (f64, f64) {
        sphere_drag(speed, r, self.solid_count() / self.mass())
    }

    /// Exponential path integrals of v and gravity for a frozen drag
    /// coefficient. Use the series for the second integral at small t.
    #[inline]
    fn moments(rate: f64, t: f64) -> (f64, f64, f64) {
        let b = t * rate;
        if b < 1e-5 {
            let q = t * t * (0.5 - b * (1. / 6. - b / 24.));
            let s = t - rate * q;
            return (1. - rate * s, s, q);
        }
        let d = (-b).exp_m1();
        let s = -d / rate;
        (1. + d, s, (t - s) / rate)
    }

    /// Free, dry arc up to the first waterline or solid hit. The Stokes
    /// part is integrated analytically even when the viscous response
    /// is much shorter than a tick. Resolve only changes of the nonlinear
    /// part with substeps. The velocity and displacement use one path.
    pub(super) fn dry_arc(
        &mut self,
        r: f64,
        n: [f64; 3],
        gap: f64,
        time: f64,
    ) -> (f64, bool, [f64; 3]) {
        let v0 = self.velocity;
        let speed = dot3(v0, v0).sqrt();
        let (rate, nonlinear) = self.air_rate(speed, r);
        let mut dt = if time * nonlinear > 0.06 {
            0.06 / nonlinear
        } else {
            time
        };
        let (f, s, _) = Self::moments(rate, 0.5 * dt);
        let mid = add(mul(v0, f), [0., -G * s, 0.]);
        let speed2 = dot3(mid, mid);
        let (lambda, derivative) = self.air_rate(speed2.sqrt(), r);
        let vn = dot3(v0, n);
        let altitude = |t| {
            let (_, s, q) = Self::moments(lambda, t);
            gap + vn * s - G * n[1] * q
        };
        let hit = altitude(dt) <= 0.;
        if hit {
            // g_n>0, so there is only one downward crossing. Starting
            // at zero with outward velocity locates the return, not t=0.
            let mut lo = 0.;
            for _ in 0..42 {
                let t = 0.5 * (lo + dt);
                if altitude(t) > 0. {
                    lo = t;
                } else {
                    dt = t;
                }
            }
        }
        let (f, s, q) = Self::moments(lambda, dt);
        self.position = add(self.position, add(mul(v0, s), [0., -G * q, 0.]));
        self.velocity = add(mul(v0, f), [0., -G * s, 0.]);
        self.rotate(dt);
        // Linearize drag about the mean trajectory for the signed
        // one-sigma displacement caused by the release arc gradient.
        if self.packet.sigma_speed != [0.; 3] {
            let initial = self.packet.sigma_speed;
            let longitudinal = if speed2 > 0. {
                mul(mid, dot3(mid, initial) / speed2)
            } else {
                [0.; 3]
            };
            let (a, b, _) = Self::moments(lambda + derivative, dt);
            self.packet.spread = add(
                self.packet.spread,
                add(mul(initial, s), mul(longitudinal, b - s)),
            );
            self.packet.sigma_speed = add(mul(initial, f), mul(longitudinal, a - f));
        }
        let [u, x] = self.packet.scatter;
        self.packet.scatter = [u * f, x + u * s];
        let air = mul(add(sub(v0, self.velocity), [0., -G * dt, 0.]), self.mass());
        (dt, hit, air)
    }

    /// Free flight through still air with nothing in the way. Returns the
    /// impulse on the air in N s.
    pub fn fly(&mut self, time: f64) -> [f64; 3] {
        self.resolve_residue();
        let from = self.position;
        let r = self.solid_radius();
        let mut air = [0.; 3];
        let mut left = time;
        while left > 1e-12 && self.mass() > 0. {
            let (t, _, j) = self.dry_arc(r, [0., 1., 0.], f64::INFINITY, left);
            air = add(air, j);
            left -= t;
        }
        self.travel = add(self.travel, sub(self.position, from));
        air
    }

    pub(super) fn interrupt_spread(&mut self) {
        self.packet.sigma_speed = [0.; 3];
    }

    // Used only in the finite-width waterline band or during contact.
    pub(super) fn air_kick(&mut self, r: f64, dry: f64, dt: f64) -> [f64; 3] {
        if dry <= 0. || dt <= 0. || self.velocity == [0.; 3] {
            return [0.; 3];
        }
        let before = self.velocity;
        let speed = dot3(before, before).sqrt();
        let rate = self.air_rate(speed, r).0 * dry;
        let middle = speed * (-0.5 * dt * rate).exp();
        self.velocity = mul(before, (-dt * self.air_rate(middle, r).0 * dry).exp());
        mul(sub(before, self.velocity), self.mass())
    }

    /// As step_coupled, with still-air drag outside the submerged part
    /// of each fragment. Return the opposite impulse ON AIR, in N s.
    pub fn step_atmosphere(
        &mut self,

        g: Ground,
        dt: f64,
        exchange: impl FnMut([f64; 2]) -> [f64; 2],
    ) -> (bool, [f64; 3]) {
        self.resolve_residue();
        self.step_plane::<true>(g, dt, exchange)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silty_and_medium_sand_follow_their_own_tensile_measurements() {
        for (d, s, pa) in [
            (0.000106, 0.2, 1448.),
            (0.000106, 0.9, 930.),
            (0.000451, 0.3, 450.),
            (0.000451, 0.9, 890.),
        ] {
            assert!((tensile(s, d) - pa).abs() < 1e-9);
            assert_eq!(tensile(0., d), 0.);
            assert_eq!(tensile(1., d), 0.);
        }
    }
}
