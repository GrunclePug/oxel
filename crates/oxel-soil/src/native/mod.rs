//! Body-local conservative granular dynamics for the native domain.
//!
//! Mineral inventories are *loose-equivalent* metres. Compaction shortens
//! the column without consuming mass. Transfers are integrated volumes, SI.
//! No globals, clocks, camera data or external FFI symbols are required.
mod bank;
mod contact;
mod depth;
pub mod grading;
mod grain;
pub mod measured;
mod plate;
pub mod plough;
pub mod pores;
pub mod snow;
mod stream;
pub use bank::{wedge, Grip, Slice, Wedge};
pub use contact::{Load, Rut, Strength, FLOWING_SAND};
pub use depth::{Profile, Soil, Strata};
pub use grain::{
    air_drag_rate, bearing_pressure, collide_all, crush_pressure, largest_spinning, shards,
    throw_of_dice, Grain, Ground, Shard, TreadRelease,
};
pub use plate::{Plate, THROWS};
pub use stream::{
    advance, advance_held, exchange, fade, flux, flux_between, flux_held, Change, Face, Flux,
};

pub const G: f64 = 9.80665;
/// Bulk mass per loose m³ by mineral, in gravel, sand, dirt, mud order.
/// Water above and in the pores is accounted separately by hydro.
pub const BULK_DENSITY: [f64; 4] = [1680., 1590., 1410., 1280.];
/// Projected area per unit mass of a representative spherical clast.
/// pi*D^2/4 divided by rho*pi*D^3/6. At optical thickness tau =
/// m/A times this value, the exposed fraction of bed is exp(-tau).
const CROSS_SECTION: f64 = 1.5 / (measured::QUARTZ_DENSITY * measured::DIAMETER_M);
/// Mass of the representative grain, the smallest unit of a loose layer.
const GRAIN_KG: f64 = measured::QUARTZ_DENSITY
    * std::f64::consts::FRAC_PI_6
    * measured::DIAMETER_M
    * measured::DIAMETER_M
    * measured::DIAMETER_M;
/// Loose depth [m] that lodges in the hollows of a rough bed. Up to this much
/// stays put on any slope: a dusting on a rock face, not a layer that flows.
pub const LODGED_M: f64 = 1e-4;
/// Max volume strain from loose to traffic-dense pack. The sand endpoints
/// correspond to quartz solids fractions 0.60 and 0.64.
const PACKING: [f64; 4] = [0.055, 0.0625, 0.17, 0.23];

#[derive(Debug, Default, Copy, Clone, PartialEq)]
pub struct Layer {
    pub bed: f64,
    pub soil: [f64; 4],
    pub velocity: [f64; 2],
    /// Current location minus material label, m in the body frame.
    pub travel: [f64; 3],
    pub moisture: f64,
    pub compaction: f64,
    pub passes: f64,
    pub rut: f64,
    /// Area-weighted normal stress memory of a compressive loading path (Pa).
    pub confinement: f64,
}

#[inline]
fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
#[inline]
fn weighted(a: [f64; 4], b: [f64; 4]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}
#[inline]
fn total(a: [f64; 4]) -> f64 {
    a[0] + a[1] + a[2] + a[3]
}

impl Layer {
    #[inline]
    pub fn loose_depth(&self) -> f64 {
        total(self.soil)
    }
    /// Loose depth free to leave a cell of this area. What lodges in the
    /// hollows of the bed stays, and so does less than one grain above it.
    fn mobile_depth(&self, area: f64) -> f64 {
        let free = self.loose_depth() - LODGED_M;
        let grain = GRAIN_KG * self.loose_depth();
        if free > 0. && free * weighted(self.soil, BULK_DENSITY) * area >= grain {
            free
        } else {
            0.
        }
    }
    #[inline]
    pub fn depth(&self) -> f64 {
        self.loose_depth() - self.compaction.clamp(0., 1.) * weighted(self.soil, PACKING)
    }
    /// Maximum gravity-wave plus advective rate in inverse seconds. For
    /// the two-dimensional update restrict the current substep to 0.4/rate.
    #[inline]
    pub fn courant_rate(&self, dx: f64) -> f64 {
        let h = self.depth();
        if h <= 0. {
            return 0.;
        }
        (dot(self.velocity, self.velocity).sqrt() + (G * h).sqrt()) / dx
    }
    #[inline]
    pub fn height(&self) -> f64 {
        self.bed + self.depth()
    }
    #[inline]
    pub fn mass_per_area(&self) -> f64 {
        weighted(self.soil, BULK_DENSITY)
    }
    #[inline]
    pub fn density(&self) -> f64 {
        let h = self.depth();
        if h > 0. {
            self.mass_per_area() / h
        } else {
            0.
        }
    }
    /// The top of it as a layer of its own, on the rest as its bed. Whatever
    /// momentum the column has is in there. A load that it remembers stays below.
    pub fn top(&self, depth: f64) -> Self {
        let h = self.depth();
        if depth >= h {
            return *self;
        }
        let share = (depth / h).max(0.);
        Self {
            bed: self.bed + h - depth.max(0.),
            soil: self.soil.map(|d| d * share),
            velocity: if share > 0. {
                self.velocity.map(|v| v / share)
            } else {
                [0.; 2]
            },
            confinement: 0.,
            ..*self
        }
    }
    /// Put its [`top`](Self::top) back after something happened to that.
    pub fn retop(&mut self, was: &Self, now: &Self) {
        if now == was {
            return;
        }
        // A top that is all of the column but for a last bit is all of it. Below it
        // there would be nothing, or less than that, whatever the share rounds to.
        let share = was.depth() / self.depth();
        let below = Self {
            soil: self.soil.map(|d| d * (1. - share)),
            velocity: [0.; 2],
            ..*self
        };
        let (under, over) = (below.mass_per_area(), now.mass_per_area());
        if was.bed == self.bed || !(share < 1. && under > 0.) {
            *self = Self {
                bed: self.bed,
                ..*now
            };
            return;
        }
        let (a, b) = (under / (under + over), over / (under + over));
        let mix = |x: f64, y: f64| x * a + y * b;
        let packs = |l: &Self| weighted(l.soil, PACKING);
        let (height, full) = (self.height(), packs(&below) + packs(now));
        let compaction = if full > 0. {
            (below.compaction * packs(&below) + now.compaction * packs(now)) / full
        } else {
            0.
        };
        *self = Self {
            bed: self.bed,
            soil: std::array::from_fn(|k| below.soil[k] + now.soil[k]),
            velocity: now.velocity.map(|v| v * b),
            travel: std::array::from_fn(|k| mix(below.travel[k], now.travel[k])),
            moisture: mix(below.moisture, now.moisture),
            compaction,
            passes: mix(below.passes, now.passes),
            rut: mix(below.rut, now.rut),
            confinement: mix(below.confinement, now.confinement),
        };
        // Heights of the labels, not of the surface, are what mixes.
        self.travel[1] += self.height() - mix(height, now.height());
    }
    #[inline]
    pub fn fractions(&self) -> [f64; 4] {
        let h = self.loose_depth();
        if h > 0. {
            self.soil.map(|x| x / h)
        } else {
            [0.; 4]
        }
    }

    /// Mix by retained mass (momentum) and compressible volume (packing).
    /// Receiver is at its final horizontal coordinate. Travel already
    /// includes the incoming parcel's flight or entrainment displacement.
    pub fn deposit(&mut self, volume: [f64; 4], area: f64, velocity: [f64; 2], travel: [f64; 3]) {
        self.deposit_moist(volume, area, velocity, travel, 0.);
    }

    /// Direct volume placement. The material is referenced to the previous
    /// exposed face. For a clod in flight use settle for exact vertical phase.
    pub fn deposit_moist(
        &mut self,
        volume: [f64; 4],
        area: f64,
        velocity: [f64; 2],
        travel: [f64; 3],
        moisture: f64,
    ) {
        let before = self.height();
        let added = weighted(volume, BULK_DENSITY);
        if area <= 0. || !area.is_finite() || added <= 0. || !added.is_finite() {
            return;
        }
        let old = self.mass_per_area() * area;
        let share = added / (old + added);
        let shortened = weighted(self.soil, PACKING) * self.compaction;
        for (depth, v) in self.soil.iter_mut().zip(volume) {
            *depth += v / area;
        }
        let capacity = weighted(self.soil, PACKING);
        self.compaction = if capacity > 0. {
            (shortened / capacity).clamp(0., 1.)
        } else {
            0.
        };
        for (k, u) in self.velocity.iter_mut().enumerate() {
            *u += (velocity[k] - *u) * share;
        }
        for (k, x) in self.travel.iter_mut().enumerate() {
            *x += (travel[k] - *x) * share;
        }
        self.travel[1] += self.height() - before;
        self.moisture += (moisture - self.moisture) * share;
        self.confinement *= 1. - share;
        self.fill_rut(self.height() - before, share);
    }

    /// Soil that came in raised the surface by `rise` in m. It fills the rut, and
    /// what lies in it is as fresh as before the wheels. `share` of all soil here
    /// is new.
    fn fill_rut(&mut self, rise: f64, share: f64) {
        let left = (self.rut - rise.max(0.)).max(0.);
        self.passes *= if self.rut > 0. {
            left / self.rut
        } else {
            1. - share
        };
        self.rut = left;
    }

    /// So many loose metres of each mineral leave the layer. A volume that is made of
    /// all there is and then divided by the area again can be more than that by a last
    /// bit, and soil that is less than nothing is no soil.
    pub fn lose(&mut self, metres: [f64; 4]) {
        let before = self.height();
        for (depth, gone) in self.soil.iter_mut().zip(metres) {
            *depth = (*depth - gone).max(0.);
        }
        self.travel[1] += self.height() - before;
    }

    pub fn settle(&mut self, grain: &Grain, area: f64) {
        let mut travel = grain.travel;
        travel[1] += self.height() - grain.position[1];
        self.deposit_moist(
            grain.volumes,
            area,
            [grain.velocity[0], grain.velocity[2]],
            travel,
            grain.moisture,
        );
    }
}
