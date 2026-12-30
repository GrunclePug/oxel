//! Surface and subsurface inventory, independent of tile scale and observers.
use crate::{BED_DRAG_CF, Cell, STONE_ROUGH, Spray, bed_drag, bed_velocity_factor, silt::MOVES};

pub use oxel_soil::{BULK_DENSITY as BULK_KG_M3, pores::WATER_DENSITY};
use oxel_soil::{Layer, grading::surface, pores};
pub const GRAIN_KG_M3: f64 = 2650.;
/// Water in the ground that moves less than this counts as still, m/s: 4 mm in
/// an hour. Emptier pores let ever less through and never quite stop.
pub const STILL_SEEPAGE: f64 = 1e-6;
pub(crate) const HEAT_ICE: f64 = 2100.;
use oxel_systems::GRAVITY as G;

/// water.bed is the complete solid surface elevation including snow. All
/// stocks are extensive depths [m] per horizontal area. cargo[0..4] is air
/// and optically active sand/silt/clay grain volume. cargo[4..16] is
/// mineral-major loose-equivalent depth by size. Only the latter adds mass.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default, Debug, PartialEq)]
pub struct Column {
    pub water: Cell<16>,
    /// Immersed solid volume per area [m]. Add to water.bed for the
    /// Riemann reconstruction only. Never count as water or soil.
    pub displacement: f64,
    /// Displacement-weighted incident surface elevation [m] for the
    /// buried portion of a sloping footprint. Set alongside every positive
    /// displacement, including at zero or negative surface elevations.
    pub displacement_level_m: Option<f64>,
    /// Prior occupancy for incident free-surface reconstruction.
    pub previous_displacement: f64,
    /// Loose-equivalent depths of gravel, sand, dirt and mud, respectively.
    pub soil: [f64; 4],
    /// All water that can move in the pores.
    pub pore_water: f64,
    /// The part of it that is still on its way down to the water table.
    pub soak: f64,
    /// Depth that this part has reached [m].
    pub front: f64,
    /// Share of the pores that is full anyway, 0 to 1. This water clings to the
    /// grains and is no stock, below the water table as well.
    pub damp: f64,
    pub snow_depth: f64,
    /// Solid snow water equivalent, exclusive of liquid.
    pub snow_swe: f64,
    pub snow_liquid: f64,
    pub snow_temp_c: f64,
    /// Horizontal velocity of solid snow and retained liquid [X,Z m/s].
    pub snow_velocity: [f64; 2],
    /// How much shorter loads have made the snow [m]. See `oxel_soil::snow`
    /// for this and the next three. Travels in proportion to the ice.
    pub snow_pressed_m: f64,
    /// Bonds as a share of what they reach in weeks, at the time below.
    pub snow_bond: f64,
    /// Time [s] up to which the growth of the bonds is booked.
    pub snow_rested_s: f64,
    /// Diameter of the grains [m].
    pub snow_grain_m: f64,
    /// Prescribed bed shear [Pa] in addition to fluid drag. Wheel impulses
    /// on water are already represented in the depth-averaged velocity.
    pub stress_pa: f64,
    pub compaction: f64,
    /// Height [m] at which a flow over the bare ground below the soil would reach
    /// zero speed. Zero is smoother than anything built, see [`Self::roughness`].
    pub bare_rough: f64,
}

/// [`Column::bare_rough`] of solid rock. A straight channel cut in rock has a
/// Manning number of 0.025, USGS WSP 2339, table 1, which is a stress on the bed of
/// 0.0484 (z/h)^⅓ ρu². Ledges wider than a cell are part of the ground itself.
pub const ROCK_ROUGH: f64 = 2e-3;
/// [`Column::bare_rough`] of pavement. Gutters of smooth and of rough asphalt have
/// 0.013 and 0.016, FHWA HEC-22 as told by the hydraulic manual of Texas, which is
/// 0.04 and 0.14 mm.
pub const PAVEMENT_ROUGH: f64 = 1e-4;
/// Flat sand of 0.3 mm has a twelfth of its grains.
const FLAT_SAND_ROUGH: f64 = 2.5e-5;
/// Roughness of dunes over the depth of the water, and that at sea in metres.
/// Gilbert's three flows over dunes, 0.44 to 0.47 m/s and 28 to 58 mm deep, have
/// 0.20 to 0.29 % of their depth. That cannot go on at sea, where HR Wallingford
/// SR 360 has 6 mm for rippled sand.
const DUNES: [f64; 2] = [0.0026, 6e-3];
/// Sand lies in dunes that grow with the depth of the water, until a fast flow
/// planes them off. Gilbert saw them go at 0.63 m/s.
#[inline(always)]
pub(crate) fn dunes(depth: f64, speed: f64) -> f64 {
    const SPEED: [f64; 2] = [0.47, 0.63];
    let least = |a: f64, b: f64| if a < b { a } else { b };
    let left = least((SPEED[1] - speed) / (SPEED[1] - SPEED[0]), 1.);
    let left = if left > 0. { left } else { 0. };
    left * least(DUNES[0] * depth, DUNES[1])
}
/// Snow and ice have that of seven flows 0.2 to 0.4 m deep in a channel on a glacier,
/// with a friction factor of 0.30 ± 0.12, Ogier et al. 2021, The Cryosphere 15, 5133,
/// table 3. We found no measurement of water on snow alone.
const ICE_ROUGH: f64 = 1.3e-2;

#[derive(Default, Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Forcing {
    pub air_temp_c: f64,
    pub rain_mps: f64,
    /// Precipitation expressed as liquid-equivalent depth per second.
    pub snowfall_mps: f64,
    /// Absorbed radiation, positive into the pack.
    pub solar_wm2: f64,
    /// Bulk convective heat transfer coefficient [W/(m² K)].
    pub heat_transfer_wm2k: f64,
    /// Wind 10 m up [m/s]. It packs snow while it falls.
    pub wind_mps: f64,
    /// Simulation time [s] at the end of the step.
    pub time_s: f64,
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct Exchange {
    pub precipitation_m: f64,
    /// Net surface-to-pore transfer [m]. Expelled water is negative.
    pub infiltration_m: f64,
    pub melt_m: f64,
    pub refreeze_m: f64,
    pub soil_to_water_m: [f64; 4],
    pub bed_impulse_ns_m2: [f64; 2],
    pub heat_j_m2: f64,
    pub unused_heat_j_m2: f64,
}

pub(crate) fn impulse_fraction(m: f64, vx: f64, vz: f64, impulse: [f64; 2]) -> f64 {
    let old = [vx, vz];
    let mut share: f64 = 1.;
    for (&u, j) in old.iter().zip(impulse) {
        if j != 0. {
            share = share.min(((5.5 * j.signum() - u) * m / j).max(0.));
        }
    }
    share
}

/// Shields threshold on a level sand bed, per unit water density.
#[inline]
fn critical_shear(diameter: f64, gravity: f64) -> f64 {
    let relative = GRAIN_KG_M3 / WATER_DENSITY - 1.;
    0.05 * relative * gravity * diameter
}

impl Column {
    /// Largest absolute grade covered by [`Self::still_on_mild_bed`].
    pub const MILD_GRADE: f64 = 0.25;

    /// In water at least 100 grains deep the logarithmic drag is below
    /// 1/200. On a grade of at most 1 in 4 the threshold is still above
    /// half its level value. Most of a wake is weaker.
    #[inline]
    pub fn still_on_mild_bed(&self, diameter: f64, gravity: f64) -> bool {
        let w = &self.water;
        let speed2 = w.vx * w.vx + w.vz * w.vz;
        w.depth >= 100. * diameter && speed2 <= 100. * critical_shear(diameter, gravity)
    }

    /// Loose sand rolling over a metre of bed per second, m²/s, along
    /// X or Z. The signed fall is positive towards the positive axis.
    /// Adapted from Smart in doi:10.1080/02626660109492804, eqs. 23–24.
    /// Use the measured current in place of Manning's equilibrium speed,
    /// one grain size (diameter in m), and the published exponent 0.8
    /// up to its limit of 18% grade. Do not extrapolate to cliffs. Gravity
    /// is that of the place, m/s².
    pub fn bed_load(&self, axis: usize, fall: f64, diameter: f64, gravity: f64) -> f64 {
        if !diameter.is_finite() || diameter <= 0. || !fall.is_finite() {
            return 0.;
        }
        let w = &self.water;
        let u = [w.vx, w.vz][axis];
        let speed2 = w.vx * w.vx + w.vz * w.vz;
        let relative = GRAIN_KG_M3 / WATER_DENSITY - 1.;
        // Shields number on level sand, corrected for the submerged
        // angle of repose. Only local skin friction starts the grains.
        let critical = critical_shear(diameter, gravity);
        if self.soil[1] <= 0. || self.snow_depth > 0. || w.depth <= 0. || u == 0. {
            return 0.;
        }
        if fall.abs() <= Self::MILD_GRADE && self.still_on_mild_bed(diameter, gravity) {
            return 0.;
        }
        let drag = bed_drag(w.depth, diameter / 12.);
        let pull = drag * speed2;
        let down = fall * u.signum();
        let critical = critical * (1. - down / oxel_soil::FLOWING_SAND).max(0.) / 1_f64.hypot(down);
        if pull <= critical {
            return 0.;
        }
        // The slope drives transport once grains roll. A current on a
        // level bed still has its friction slope. In steady uniform flow
        // pull and g h S are equal. Both stresses here are per density.
        let slope = down.max(pull / (gravity * w.depth)).min(0.18);
        let stress = (gravity * w.depth * slope).max(pull);
        let flux = 4. * stress * (1. - critical / pull) * slope.powf(0.8) / (relative * gravity);
        let packing = BULK_KG_M3[1] / GRAIN_KG_M3;
        let sand = self.soil[1] / self.soil.iter().sum::<f64>();
        u * sand * (flux / packing).min(w.depth)
    }

    /// Begin a full pass over ALL bodies, including those leaving water.
    pub fn begin_contact(&mut self) {
        self.previous_displacement = std::mem::take(&mut self.displacement);
        self.displacement_level_m = None;
    }
    pub fn head(&self) -> f64 {
        self.water.bed + self.water.depth + self.displacement
    }
    pub fn standing(&self) -> Standing {
        Standing {
            bed: self.water.bed,
            depth: self.water.depth,
            body: self.displacement,
            level: self.displacement_level_m,
        }
    }
    pub fn hydraulic_bed(&self) -> f64 {
        self.water.bed + self.displacement
    }

    pub fn water_equivalent(&self) -> f64 {
        self.water.depth + self.pore_water + self.snow_swe + self.snow_liquid
    }

    pub fn sediment(&self) -> [f64; 4] {
        let h = self.water.depth;
        if h > 0. {
            std::array::from_fn(|k| self.water.cargo[k] / h)
        } else {
            [0.; 4]
        }
    }

    /// Actual horizontal impulse [N s] to the surface. Callers of this
    /// interface apply its negative to the vehicle or moving mineral.
    pub fn add_impulse(&mut self, area: f64, impulse: [f64; 2]) -> [f64; 2] {
        let w = &mut self.water;
        let m = WATER_DENSITY * area * w.depth;
        if m < 1e-12 || !m.is_finite() || !impulse.iter().all(|v| v.is_finite()) {
            return [0.; 2];
        }
        let old = [w.vx, w.vz];
        // A film cannot absorb an arbitrary finite impulse. Allocate a
        // common fraction so the accepted vector cannot reverse work.
        let share = impulse_fraction(m, old[0], old[1], impulse);
        w.vx += share * impulse[0] / m;
        w.vz += share * impulse[1] / m;
        [(w.vx - old[0]) * m, (w.vz - old[1]) * m]
    }

    /// Proportional withdrawal with horizontal momentum and all 16 loads.
    pub fn lift(&mut self, area: f64, volume: f64) -> Spray {
        let w = &mut self.water;
        if !(area > 0. && volume > 0. && w.depth > 0.) {
            return Spray::default();
        }
        let next = (w.depth - volume / area).max(0.);
        let dh = w.depth - next;
        if dh * area == 0. {
            return Spray::default();
        }
        let f = dh / w.depth;
        let mut p = Spray {
            volume: dh * area,
            velocity: [w.vx, 0., w.vz],
            ..Spray::default()
        };
        for (a, b) in p.cargo.iter_mut().zip(&mut w.cargo) {
            let retained = *b - *b * f;
            *a = (*b - retained) * area;
            *b = retained;
        }
        w.depth = next;
        if w.depth == 0. {
            w.vx = 0.;
            w.vz = 0.;
        }
        p
    }

    pub fn land(&mut self, area: f64, p: Spray) {
        if !(p.volume > 0. && area > 0.) {
            return;
        }
        let w = &mut self.water;
        let d = p.volume / area;
        // The smallest subnormal volume may have no representable depth
        // on the receiving chart. Do not evaluate 0/0 on a dry bed.
        if d == 0. {
            return;
        }
        let h = w.depth + d;
        let share = d / h;
        w.vx += (p.velocity[0] - w.vx) * share;
        w.vz += (p.velocity[2] - w.vz) * share;
        w.depth = h;
        for (b, a) in w.cargo.iter_mut().zip(p.cargo) {
            *b += a / area;
        }
        // The impinging jet drives a vertical hydraulic head; its
        // pressure-volume work bounds how much air it can entrain.
        let head = p.velocity[1].min(0.).powi(2) / (2. * G);
        w.cargo[0] += ((h - w.cargo[0]).max(0.) * share) * (head / (head + h));
    }

    /// Add already detached mineral. The caller debits the source mass.
    pub fn suspend(&mut self, mineral: usize, depth: f64) {
        if !(depth > 0. && depth.is_finite() && mineral < 4) {
            return;
        }
        for (k, f) in GRADING[mineral].into_iter().enumerate() {
            self.water.cargo[4 + mineral * 3 + k] += depth * f;
            self.water.cargo[1 + k] += depth * f * BULK_KG_M3[mineral] / GRAIN_KG_M3;
        }
    }

    /// Add grains by mineral and size, as `cargo[4..16]` holds them, in m. The caller
    /// debits their source.
    pub fn stir_in(&mut self, grains: [f64; 12]) {
        for (k, depth) in grains.into_iter().enumerate() {
            self.water.cargo[4 + k] += depth;
            self.water.cargo[1 + k % 3] += depth * BULK_KG_M3[k / 3] / GRAIN_KG_M3;
        }
    }

    /// Add a depth in metres at rest. The receiving column keeps its
    /// horizontal momentum and all of its transported material.
    pub fn water_input(&mut self, d: f64) {
        if !d.is_finite() || d <= 0. {
            return;
        }
        let w = &mut self.water;
        let dilution = w.depth / (w.depth + d);
        w.depth += d;
        w.vx *= dilution;
        w.vz *= dilution;
    }

    #[inline]
    fn layer(&self) -> Layer {
        Layer {
            soil: self.soil,
            compaction: self.compaction,
            ..Layer::default()
        }
    }

    /// Height [m] above the bed at which the speed of a flow over it would reach
    /// zero. It is a thirtieth of the bumps of the bed.
    pub fn roughness(&self) -> f64 {
        let w = &self.water;
        let [fixed, sandy] = self.bumps();
        fixed + sandy * dunes(w.depth, (w.vx * w.vx + w.vz * w.vz).sqrt())
    }
    /// The part of [`Self::roughness`] that does not know the flow, and the share of
    /// the bed that lies in [`dunes`].
    ///
    /// Gravel has that of its armour, [`STONE_ROUGH`]. Soil and mud have those of
    /// sea beds of mud, sand and gravel, and of mud, HR Wallingford SR 360, table 1.
    /// Bare ground has [`Self::bare_rough`], but is no smoother than a laboratory
    /// flume bed, ν/9u for a friction speed u of 4 cm/s (HR Wallingford TR 137, eq. 36).
    pub fn bumps(&self) -> [f64; 2] {
        // What lies on top hides the bumps below once it is as thick as they are
        // high, and has none higher than itself.
        let cover = |below: [f64; 2], thick: f64, own: [f64; 2]| {
            let most = thick * STONE_ROUGH;
            let fixed = own[0].min(most);
            let own = [fixed, own[1].min((most - fixed) / DUNES[1])];
            let hides = (thick / (30. * below[0])).min(1.);
            [0, 1].map(|k| below[k] + (own[k] - below[k]) * hides)
        };
        let mut rough = [self.bare_rough.max(3e-6), 0.];
        let soil: f64 = self.soil.iter().sum();
        if soil > 0. {
            let [gravel, sand, dirt, mud] = self.soil;
            let mut own = 3e-4 * dirt + 2e-4 * mud + FLAT_SAND_ROUGH * sand;
            if gravel > 0. {
                own += gravel * STONE_ROUGH * surface(self.soil).d84;
            }
            rough = cover(rough, soil, [own / soil, sand / soil]);
        }
        if self.snow_depth > 0. {
            rough = cover(rough, self.snow_depth, [ICE_ROUGH, 0.]);
        }
        rough
    }

    /// Share of the pores that water which moves can fill, in metres. What clings
    /// to the grains leaves no room, but nearly full pores still take a little.
    pub fn pore_capacity(&self) -> f64 {
        self.pores() * (1. - self.damp.clamp(0., 1.)).max(0.02)
    }
    /// All pores, in metres.
    fn pores(&self) -> f64 {
        let l = self.layer();
        (l.depth() - l.mass_per_area() / GRAIN_KG_M3).max(0.)
    }

    /// The existing moisture factor includes water bound to the mineral.
    /// Occupy the same fraction of its remaining unsaturated range as
    /// the fraction of available pore volume filled during this step.
    #[inline]
    pub fn wetness_after(&self, previous_moisture: f64, exchange: &Exchange) -> f64 {
        self.wetness_after_surface(previous_moisture, exchange, 1.)
    }

    /// Contact conditioning for the upper fraction of a homogeneous
    /// layer. Mobile storage fills from below, new infiltration enters
    /// through the exposed slice. The actual pore stock is unchanged.
    #[inline]
    pub fn wetness_after_surface(
        &self,
        previous_moisture: f64,
        exchange: &Exchange,
        surface_fraction: f64,
    ) -> f64 {
        let old = previous_moisture.clamp(0., 1.);
        let added = exchange.infiltration_m;
        if self.pore_water <= 0. || !surface_fraction.is_finite() || surface_fraction <= 0. {
            return old;
        }
        let capacity = self.pore_capacity();
        let support = capacity * surface_fraction.min(1.);
        if support <= 0. {
            return old;
        }
        if self.pore_water >= capacity {
            return 1.;
        }
        // New sediment can arrive in the same step as compaction
        // expels liquid. Use the resulting pore saturation as a lower
        // bound, even if that step's signed infiltration is negative.
        let bound = if added > 0. {
            let available = support.min(capacity - self.pore_water + added);
            old + (1. - old) * (added / available).min(1.)
        } else {
            old
        };
        let top_water = (self.pore_water - (capacity - support)).max(0.);
        bound.max((top_water / support).min(1.))
    }

    /// Height of the ground water over the rock [m].
    #[inline]
    pub fn ground_water(&self) -> f64 {
        let capacity = self.pore_capacity();
        if capacity > 0. {
            self.layer().depth() * ((self.pore_water - self.soak) / capacity).clamp(0., 1.)
        } else {
            0.
        }
    }
    /// Depth that fresh water has reached, and how full it makes the pores.
    pub fn wetted(&self) -> [f64; 2] {
        let h = self.layer().depth();
        if self.soak <= 0. || self.front <= 0. || h <= 0. {
            return [0.; 2];
        }
        let added = self.soak * h / (self.pores() * self.front);
        [self.front, (self.damp + added).min(1.)]
    }

    /// Newly deposited underwater sediment forms inside water, so its newly added pore
    /// capacity encloses water from the column above, symmetric with scour expelling pores.
    /// Returns the depth of water absorbed into pores [m].
    pub fn absorb_deposit_pores(&mut self, cap_before: f64) -> f64 {
        let cap_after = self.pore_capacity();
        if cap_after <= cap_before || self.water.depth <= 0. {
            return 0.;
        }
        let solid = self.water.cargo[1] + self.water.cargo[2] + self.water.cargo[3];
        let keep = solid / CLOSE_PACKING;
        let fill = (cap_after - cap_before)
            .min((self.water.depth - keep).max(0.))
            .min((cap_after - self.pore_water).max(0.));
        if fill <= 0. {
            return 0.;
        }
        self.water.depth -= fill;
        if self.water.depth == 0. {
            self.water.vx = 0.;
            self.water.vz = 0.;
        }
        self.pore_water += fill;
        self.soak += fill;
        let h = self.layer().depth();
        if h > 0. && cap_after > 0. {
            self.join(h, cap_after / h);
        }
        fill
    }

    fn expel_pores(&mut self, capacity: f64, e: &mut Exchange) {
        if self.pore_water > capacity {
            let out = self.pore_water - capacity;
            self.water_input(out);
            self.pore_water = capacity;
            e.infiltration_m -= out;
        }
        if self.pore_water >= capacity {
            // Full from top to bottom, it is all ground water.
            (self.soak, self.front) = (0., 0.);
        }
    }

    /// Water enters as fast as gravity and the pull of the dry soil below its
    /// front take it (Green and Ampt).
    fn infiltrate_with(&mut self, dt: f64, e: &mut Exchange, pore_params: &pores::PoreParams) {
        let capacity = self.pore_capacity();
        self.expel_pores(capacity, e);
        if self.water.depth <= 0. || self.pore_water >= capacity {
            return;
        }
        let layer = self.layer();
        let parts = layer.fractions();
        let speed = pores::conductivity(parts);
        let free = capacity / layer.depth();
        // dF/dt = K (1 + pull / F), solved for the end of the step.
        let pull = (pores::front_suction_with(parts, pore_params) + self.water.depth) * free;
        let before = self.front * free;
        let gravity = before + speed * dt;
        let after = 0.5 * (gravity + (gravity * gravity + 4. * speed * dt * pull).sqrt());
        let dh = (after - before)
            .min(self.water.depth)
            .min(capacity - self.pore_water);
        self.pore_water += dh;
        self.soak += dh;
        self.water.depth -= dh;
        e.infiltration_m += dh;
        self.join(layer.depth(), free);
    }
    /// The front goes at least as deep as its water fills the pores. Where they
    /// are full from the top to the ground water, that begins at the top now.
    fn join(&mut self, h: f64, free: f64) {
        let dry = h - self.ground_water();
        self.front = self.front.max(self.soak / free).min(dry);
        if self.front <= 0. || self.front >= dry && self.soak >= free * dry {
            (self.soak, self.front) = (0., 0.);
        }
    }
    /// The weather put `water` metres into the pores, or took them. What is on
    /// its way down goes first.
    pub fn moisten(&mut self, water: f64) {
        let (h, capacity) = (self.layer().depth(), self.pore_capacity());
        let water = water.max(-self.pore_water);
        self.pore_water += water;
        self.soak = (self.soak + water).clamp(0., self.pore_water);
        if water > 0. && capacity > 0. {
            self.join(h, capacity / h);
        } else if self.soak <= 0. {
            self.front = 0.;
        }
    }
    /// Fresh water sinks on towards the ground water, ever more slowly as it
    /// spreads. A step of a second is short enough. False once it is as good as
    /// still, see [`STILL_SEEPAGE`].
    pub fn percolate(&mut self, dt: f64) -> bool {
        let layer = self.layer();
        let (h, capacity) = (layer.depth(), self.pore_capacity());
        if self.soak <= 0. || capacity <= 0. {
            (self.soak, self.front) = (0., 0.);
            return false;
        }
        let parts = layer.fractions();
        let speed = pores::conductivity(parts);
        let free = capacity / h;
        self.join(h, free);
        if self.soak <= 0. {
            return false;
        }
        let dry = h - self.ground_water();
        let share = self.damp + self.soak * h / (self.pores() * self.front);
        // What was in the pores before stays. Only the rest is on its way.
        let flow = speed * (pores::partly(parts, share) - pores::partly(parts, self.damp));
        if flow < STILL_SEEPAGE {
            return false;
        }
        if self.front < dry {
            // Under a pond the soil behind the front stays full.
            if self.water.depth <= 0. {
                self.front = (self.front * (1. + flow * dt / self.soak)).min(dry);
            }
        } else {
            self.soak = (self.soak - flow * dt).max(0.);
            self.front = self.front.min(h - self.ground_water());
        }
        true
    }
}

// Provisional texture distributions in the absence of sieve curves for
// authored ground. Gravel's coarse class is kept out of ordinary suspension
// by the gravel threshold. Clods enter as their parent material.
const GRADING: [[f64; 3]; 4] = [
    [1., 0., 0.],
    [0.95, 0.04, 0.01],
    [0.4, 0.4, 0.2],
    [0.05, 0.55, 0.4],
];
/// Sand, silt and clay in water, m.
pub const DIAMETER: [f64; 3] = [0.00025, 0.000056, 0.000008];
/// The shares of these sizes in gravel, sand, dirt and mud.
pub fn grading(mineral: usize) -> [f64; 3] {
    GRADING[mineral]
}

/// Ferguson and Church (2004), Eq. 4, natural sand coefficients, SI.
pub fn fall_speed(diameter: f64, kinematic_viscosity: f64) -> f64 {
    let rg = (GRAIN_KG_M3 / WATER_DENSITY - 1.) * G;
    let d = diameter;
    rg * d * d / (18. * kinematic_viscosity + (0.75 * rg * d * d * d).sqrt())
}

/// Size of the flocs that clay forms in water that comes to rest, m, by assumption: a
/// little above the 0.16 mm from which on one speaks of large ones (Manning and Dyer 1999).
/// They sink at 1.2 mm/s, and those of fresh water at 0.3 to 2.
const FLOC: f64 = 1.8e-4;
/// Speed in m/s at which each of [`DIAMETER`] sinks in still water. Grains of clay stick
/// to each other and sink as flocs, twenty times as fast as one by one (Strom and
/// Keyvani 2011, for flocs of fractal dimension 2, with 20 for their shape where a single
/// grain has 18).
pub fn settling() -> [f64; 3] {
    let [sand, silt, clay] = DIAMETER;
    [
        fall_speed(sand, 1e-6),
        fall_speed(silt, 1e-6),
        fall_speed(clay, 1e-6) * FLOC / clay * 18. / 20.,
    ]
}

/// van Rijn suspended-load potential divided by discharge. Input is
/// mean velocity and the equivalent mean speed at incipient entrainment.
pub fn equilibrium_fraction(d: f64, h: f64, speed: f64, threshold: f64) -> f64 {
    if h <= 0. || speed <= threshold {
        return 0.;
    }
    let rg = (GRAIN_KG_M3 / WATER_DENSITY - 1.) * G;
    let dst = d * (rg / 1e-12).cbrt();
    0.012 * ((speed - threshold) / (rg * d).sqrt()).powf(2.4) * (d / h) * dst.powf(-0.6)
}

// These quantities depend only on authored grain diameters. The
// transport factor is the direct law at unit excess speed and depth,
// leaving just one fractional power per erodible mineral per cell.
struct Rates {
    potential: [f64; 3],
    settling: [f64; 3],
    /// What comes off the bed comes grain by grain.
    lifting: [f64; 3],
}
static RATES: std::sync::LazyLock<Rates> = std::sync::LazyLock::new(|| Rates {
    potential: DIAMETER.map(|d| equilibrium_fraction(d, 1., 1., 0.)),
    settling: settling(),
    lifting: DIAMETER.map(|d| fall_speed(d, 1e-6)),
});

/// A share of the water that nobody can see, a gram of silt in 400 m³.
const LAST: f64 = 1e-9;
/// Close-packing volume fraction cap for suspended solids in water.
const CLOSE_PACKING: f64 = 0.6;

fn mineral_exchange(c: &mut Column, dt: f64, stress: f64, e: &mut Exchange) {
    let w = &mut c.water;
    let soil = c.soil.iter().sum::<f64>();
    let wet = w.depth > 1e-8;
    let grains = &*RATES;
    let exposed = soil > 0. && c.snow_depth <= 0.;
    let mobile = wet && exposed && stress > MOVES[1];
    let mut target = [[0.; 3]; 4];
    if mobile {
        let mut potential = 0.;
        let speed = (stress / (WATER_DENSITY * BED_DRAG_CF)).sqrt();
        for (j, critical) in MOVES.into_iter().enumerate() {
            if c.soil[j] <= 0. || stress <= critical {
                continue;
            }
            let threshold = (critical / (WATER_DENSITY * BED_DRAG_CF)).sqrt();
            let fraction = (speed - threshold).max(0.).powf(2.4) * (c.soil[j] / soil) / w.depth;
            for (k, scale) in grains.potential.iter().enumerate() {
                let q = scale * GRADING[j][k] * fraction;
                target[j][k] = q;
                potential += q;
            }
        }
        // No dilute suspension law above close packing.
        if potential > CLOSE_PACKING {
            for t in target.iter_mut().flatten() {
                *t *= CLOSE_PACKING / potential;
            }
        }
    }
    let mut optical = [0.; 3];
    let mut before = [0.; 3];
    let (mut rates, mut lifts) = ([0.; 3], [0.; 3]);
    for k in 0..3 {
        for (j, rho) in BULK_KG_M3.into_iter().enumerate() {
            before[k] += w.cargo[4 + 3 * j + k] * rho / GRAIN_KG_M3;
        }
        [rates[k], lifts[k]] = [grains.settling[k], grains.lifting[k]].map(|speed| {
            if wet {
                -(-speed * dt / w.depth).exp_m1()
            } else {
                1.
            }
        });
    }
    // A film would be full at once, however little time it has. But water only tears off so
    // much from a square metre in a second.
    let most = crate::silt::torn_off(stress);
    for (j, rho) in BULK_KG_M3.into_iter().enumerate() {
        let load = &mut w.cargo[4 + j * 3..7 + j * 3];
        let mut delta = [0.; 3];
        let mut request = 0.;
        for k in 0..3 {
            let equilibrium = target[j][k] * w.depth * GRAIN_KG_M3 / rho;
            // The last grains settle at once, or the water would never be clear.
            let last = equilibrium == 0. && load[k] < LAST * w.depth;
            delta[k] = if last {
                -load[k]
            } else {
                let lacks = equilibrium - load[k];
                lacks * if lacks > 0. { lifts[k] } else { rates[k] }
            };
            request += delta[k].max(0.);
        }
        let gives = c.soil[j].min(most[j] * dt / rho * c.soil[j] / soil.max(f64::MIN_POSITIVE));
        let share = if request > gives { gives / request } else { 1. };
        for k in 0..3 {
            let change = if delta[k] > 0. {
                delta[k] * share
            } else {
                delta[k]
            };
            load[k] += change;
            e.soil_to_water_m[j] += change;
            optical[k] += load[k] * rho / GRAIN_KG_M3;
        }
        c.soil[j] = (c.soil[j] - e.soil_to_water_m[j]).max(0.);
    }
    // Freezing or infiltration can remove the carrier faster than the
    // settling velocity removes solids. Return excess grains to their
    // own bed species, with the same mixture as the remaining load.
    let solid = optical.iter().sum::<f64>();
    if solid > CLOSE_PACKING * w.depth {
        let keep = CLOSE_PACKING * w.depth / solid;
        for j in 0..4 {
            let mut deposited = 0.;
            for lane in &mut w.cargo[4 + 3 * j..7 + 3 * j] {
                let rest = *lane * keep;
                deposited += *lane - rest;
                *lane = rest;
            }
            e.soil_to_water_m[j] -= deposited;
            c.soil[j] += deposited;
        }
        optical = optical.map(|stock| stock * keep);
    }
    for k in 0..3 {
        let remaining = (w.cargo[k + 1] - before[k]).max(0.) * (1. - rates[k]);
        w.cargo[k + 1] = optical[k]
            + if remaining < LAST * w.depth {
                0.
            } else {
                remaining
            };
    }
}

/// Apply local sources after a conservative face advance. This operator
/// has no viewer or vehicle dependency. Each terrain scale uses SI time.
pub fn advance_column(c: &mut Column, f: Forcing, dt: f64) -> Exchange {
    advance(c, f, dt, true, &oxel_soil::SoilParams::default())
}
/// Apply local sources using caller-supplied soil parameters.
pub fn advance_column_with(
    c: &mut Column,
    f: Forcing,
    dt: f64,
    soil: &oxel_soil::SoilParams,
) -> Exchange {
    advance(c, f, dt, true, soil)
}
/// The same for water that a [`crate::flow::Flow`] runs, which also brakes it.
pub fn exchange_column(c: &mut Column, f: Forcing, dt: f64) -> Exchange {
    advance(c, f, dt, false, &oxel_soil::SoilParams::default())
}
/// The same for water that a [`crate::flow::Flow`] runs, using caller-supplied soil parameters.
pub fn exchange_column_with(
    c: &mut Column,
    f: Forcing,
    dt: f64,
    soil: &oxel_soil::SoilParams,
) -> Exchange {
    advance(c, f, dt, false, soil)
}
fn advance(
    c: &mut Column,
    f: Forcing,
    dt: f64,
    brakes: bool,
    soil: &oxel_soil::SoilParams,
) -> Exchange {
    let mut e = Exchange::default();
    if !dt.is_finite() || dt <= 0. {
        return e;
    }
    let rain = f.rain_mps.max(0.) * dt;
    e.precipitation_m = rain + dt * f.snowfall_mps.max(0.);
    let (snow0, bed0) = (c.snow_depth, c.water.bed);
    let mut w0 = [c.water.vx * c.water.depth, c.water.vz * c.water.depth];
    c.water_input(rain);
    if c.snow_swe > 0. || c.snow_liquid > 0. || f.snowfall_mps > 0. {
        c.weather_snow_with(f, dt, &mut e, &soil.snow_age, &soil.snow_bonds);
        // Freezing and drainage exchange momentum with the mobile
        // pack. Only infiltration and drag transfer it to the bed.
        w0 = [c.water.vx * c.water.depth, c.water.vz * c.water.depth];
    }
    if c.snow_swe <= 0. {
        c.snow_pressed_m = 0.;
        c.snow_bond = 0.;
        c.snow_rested_s = 0.;
        c.snow_grain_m = 0.;
        c.snow_velocity = [0.; 2];
    }
    if c.water.depth > 0. || c.pore_water > 0. {
        c.infiltrate_with(dt, &mut e, &soil.pores);
    }
    let mut stress = c.stress_pa.max(0.);
    if c.water.vx != 0. || c.water.vz != 0. {
        let rough = if brakes { c.roughness() } else { 0. };
        let w = &mut c.water;
        let kept = if brakes {
            bed_velocity_factor(w.depth, rough, w.vx, w.vz, dt)
        } else {
            1.
        };
        // Only the grains themselves count here, not the dunes and stones they form.
        let pull = bed_drag(w.depth, FLAT_SAND_ROUGH).min(BED_DRAG_CF);
        stress += pull * WATER_DENSITY * (w.vx * w.vx + w.vz * w.vz) * kept;
        (w.vx, w.vz) = (w.vx * kept, w.vz * kept);
    }
    let w = &mut c.water;
    e.bed_impulse_ns_m2 = [
        (w0[0] - w.vx * w.depth) * WATER_DENSITY,
        (w0[1] - w.vz * w.depth) * WATER_DENSITY,
    ];
    if c.stress_pa > 0. {
        c.stress_pa *= (-dt / 0.4).exp();
    }
    if w.cargo[0] > 0. {
        w.cargo[0] = (w.cargo[0] * (-dt / 0.55).exp()).min(w.depth);
        // The last bubbles. Nobody keeps an account of air.
        if w.cargo[0] < LAST * w.depth {
            w.cargo[0] = 0.;
        }
    }
    w.bed = bed0 + (c.snow_depth - snow0);
    if stress > MOVES[1] || w.cargo[1..].iter().any(|x| *x > 0.) {
        let cap0 = c.pore_capacity();
        let initial = c.layer().depth();
        mineral_exchange(c, dt, stress, &mut e);
        c.water.bed += c.layer().depth() - initial;
        let cap1 = c.pore_capacity();
        if c.pore_water > cap1 {
            // Scour removes pore space along with the bed. Water expelled
            // at rest dilutes the current without changing its momentum.
            c.expel_pores(cap1, &mut e);
        } else if cap1 > cap0 && c.water.depth > 0. && e.infiltration_m >= 0. {
            let (vx, vz) = (c.water.vx, c.water.vz);
            let fill = c.absorb_deposit_pores(cap0);
            if fill > 0. {
                e.bed_impulse_ns_m2[0] += fill * vx * WATER_DENSITY;
                e.bed_impulse_ns_m2[1] += fill * vz * WATER_DENSITY;
                e.infiltration_m += fill;
            }
        }
    }
    e
}

/// What stands in a column of water, as its neighbours see it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Standing {
    /// Elevation of the ground below it.
    pub bed: f64,
    /// Water and body, each as a volume over the area.
    pub depth: f64,
    pub body: f64,
    /// Level of the water that the body displaces, if anybody measured it.
    pub level: Option<f64>,
}
/// Resolve only the pressure and its signed first vertical moment on bodies
/// between two columns, for the pre-brake prediction and for the water itself.
pub fn standing_pressure(a: &Standing, b: &Standing) -> (f64, f64) {
    if a.body == 0. && b.body == 0. {
        return (0., 0.);
    }
    let state = |c: &Standing| [c.bed, c.depth, 0., c.body];
    let left = state(a);
    let right = state(b);
    // Sea level is a valid observation. A missing gauge cannot imply
    // water beneath a completely dry, manually constructed obstruction.
    let level = |c: &Standing| {
        let head = c.bed + c.depth + c.body;
        if c.body == 0. {
            Some(head)
        } else {
            c.level.map(|stage| stage.min(head))
        }
    };
    let (Some(l), Some(r)) = (level(a), level(b)) else {
        return crate::body_pressure_moment(left, right);
    };
    let stage = l.min(r);
    // A bare bank at or above stage does not cancel the pressure
    // *below* stage on the opposite terrain. The integral clips itself.
    crate::supported_body_pressure_moment(left, right, stage)
}
#[inline]
pub fn column_pressure_moment(a: &Column, b: &Column) -> (f64, f64) {
    standing_pressure(&a.standing(), &b.standing())
}

/// Physical column face of the world. Axis 0 is X and 1 is Z.
/// Rates use only liquid. The returned couple is about the bed datum.
#[inline]
pub fn column_occupied_face(a: &Column, b: &Column, axis: usize) -> (crate::Face, f64, f64) {
    let u = [a.water.vx, a.water.vz][axis];
    let v = [b.water.vx, b.water.vz][axis];
    if a.displacement == 0. && b.displacement == 0. {
        return (
            crate::face(a.water.bed, a.water.depth, u, b.water.bed, b.water.depth, v),
            0.,
            0.,
        );
    }
    let step = (b.water.bed - a.water.bed) + (b.displacement - a.displacement);
    let rates = crate::face(0., a.water.depth, u, step, b.water.depth, v);
    let (f, m) = column_pressure_moment(a, b);
    (rates, f, m)
}
