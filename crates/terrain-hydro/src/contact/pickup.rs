//! Four-cell source inventory for a wetted groove. Partition in volume
//! coordinates so each outgoing group uses its own water momentum,
//! gravitational work, kinetic energy, and composition.
use super::*;
use terrain_systems::GRAVITY;

#[derive(Default, Clone, Copy)]
pub(super) struct Water {
    pub volume: f64,
    pub cargo: [f64; 16],
    pub momentum: V,
    pub yaw: f64,
    pub kinetic: f64,
    pub potential: f64,
    pub drawdown: f64,
}

pub(super) struct Pickup {
    points: [V; 4],
    donors: [Water; 4],
    accepted: [f64; 4],
}

impl Pickup {
    pub fn measure(domain: &mut impl WaterDomain, position: V, swept_m2: f64, groove: f64) -> Self {
        // Preview all four debits. Only publish them if the world accepts
        // the cohort. There is no undo via land(), which would entrain air.
        let mut points = lattice(domain.water_lattice(), position);
        // A clamped chart or a coarse recipient can alias several fine
        // addresses. Resolve the cache first, then combine exposures before
        // calculating a single depth debit for each physical donor.
        for [x, w, z] in points {
            if w > 0. {
                let _ = domain.water_cell(x, z);
            }
        }
        let mut ids = [std::ptr::null(); 4];
        for i in 0..4 {
            let [x, w, z] = points[i];
            if w <= 0. {
                continue;
            }
            let Some((c, _)) = domain.water_cell(x, z) else {
                continue;
            };
            let id = std::ptr::from_ref(&*c);
            if let Some(j) = ids[..i].iter().position(|&other| other == id) {
                points[j][1] += w;
                points[i][1] = 0.;
            } else {
                ids[i] = id;
            }
        }
        let mut donors = [Water::default(); 4];
        for (i, [x, w, z]) in points.into_iter().enumerate() {
            if w <= 0. {
                continue;
            }
            let Some((c, area)) = domain.water_cell(x, z) else {
                continue;
            };
            let h = c.water.depth;
            if h <= 0. {
                continue;
            }
            // Solve dh/dA = -min(h,groove)/area for swept area A. A tread
            // picks up the entire available film only in the limit A >> area.
            let exposure = swept_m2 * w / area;
            let full = ((h - groove) / groove).clamp(0., exposure);
            let dh = groove * full - (h - groove * full) * (-(exposure - full)).exp_m1();
            let mut prospective = *c;
            let part = prospective.lift(area, dh * area);
            if part.volume <= 0. {
                continue;
            }
            let mass = part.volume * WATER_DENSITY;
            let offset = [x - position[0], 0., z - position[2]];
            donors[i] = Water {
                volume: part.volume,
                cargo: part.cargo,
                momentum: mul(part.velocity, mass),
                yaw: mass * cross(offset, part.velocity)[1],
                kinetic: 0.5 * mass * dot(part.velocity, part.velocity),
                // Energy relative to the mouth. A fractional withdrawal f
                // lowers the stock centroid by half its actual layer thickness.
                potential: mass * GRAVITY * (c.water.bed + h - position[1]),
                drawdown: 0.5 * mass * GRAVITY * (h - prospective.water.depth),
            };
        }
        Self {
            points,
            donors,
            accepted: [0.; 4],
        }
    }

    pub fn whole(&self) -> Water {
        self.take([1.; 4])
    }

    /// Wrap a band of the outlet distribution onto the donor-volume
    /// interval. Each element is the fraction of that donor to withdraw.
    /// Integrating adjacent bands partitions every donor exactly once.
    pub fn fractions(&self, start: Option<f64>, lo: f64, hi: f64, total: f64) -> [f64; 4] {
        let Some(start) = start else {
            return [hi - lo; 4];
        };
        let mut offset = 0.;
        let first = (start + lo).fract() * total;
        let last = first + (hi - lo) * total;
        std::array::from_fn(|i| {
            let width = self.donors[i].volume;
            if width <= 0. {
                return 0.;
            }
            let intersection = |x: f64| (last.min(x + width) - first.max(x)).max(0.);
            let amount = intersection(offset) + intersection(offset + total);
            offset += width;
            (amount / width).min(1. - self.accepted[i])
        })
    }

    pub fn take(&self, fractions: [f64; 4]) -> Water {
        let mut mix = Water::default();
        for (i, f) in fractions.into_iter().enumerate() {
            if f <= 0. {
                continue;
            }
            let a = &self.donors[i];
            mix.volume += f * a.volume;
            mix.momentum = add(mix.momentum, mul(a.momentum, f));
            mix.yaw += f * a.yaw;
            mix.kinetic += f * a.kinetic;
            mix.potential += f * a.potential;
            // Energy lost between previous fraction p and p+f:
            // proportional to (p+f)²-p².
            mix.drawdown += f * (2. * self.accepted[i] + f) * a.drawdown;
            for (dst, src) in mix.cargo.iter_mut().zip(&a.cargo) {
                *dst += f * src;
            }
        }
        mix
    }

    pub fn accept(&mut self, fractions: [f64; 4], weight: f64) {
        for (total, f) in self.accepted.iter_mut().zip(fractions) {
            *total = (*total + f * weight).min(1.);
        }
    }

    pub fn publish(self, domain: &mut impl WaterDomain) {
        for (i, [x, _, z]) in self.points.into_iter().enumerate() {
            let volume = self.donors[i].volume * self.accepted[i];
            if volume > 0. {
                let (c, area) = domain.water_cell(x, z).expect("stable launch stencil");
                c.lift(area, volume);
            }
        }
    }
}
