//! Finite-volume state and conservative 2:1 restriction and prolongation.
//! A coarsened tile retains the displaced fine subcells as a residual basis.
use crate::shared::Shared;
use crate::{Material, TerrainSample};
use oxel_hydro::Column;
use oxel_hydro::Relief;
use oxel_soil::{Layer, Profile, Strata};
use std::{borrow::Borrow, sync::Arc};
type Water = oxel_hydro::Cell<16>;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct GroundCell {
    pub substrate: [f64; 2],
    pub layer: Layer,
    pub env: Column,
    pub asphalt: f64,
    /// As in [`Column`](crate::Column), and the next one too.
    pub turf: [f64; 4],
    pub crowns: f64,
    pub snow_drift: [f64; 2],
}
/// Metres of soil taken or laid on that leave a third of the plants.
const SWARD: f64 = 0.03;
impl GroundCell {
    /// What becomes of the plants when so many metres of soil go or come. Many thin
    /// layers do the same as a thick one.
    pub(crate) fn tear(&mut self, depth: f64) {
        if self.turf != [0.; 4] && depth > 0. {
            let left = (-depth / SWARD).exp();
            self.turf = self
                .turf
                .map(|t| if t * left < 1e-3 { 0. } else { t * left });
        }
    }
    /// The reported surface layer uses a fixed 50 mm support, consistent
    /// with the depth convention in the SMAP Handbook, rather than the whole
    /// mobile column. This is a reporting scale, not a fitted capillary law.
    /// Never alter the pore-water mass to obtain a surface moisture value.
    #[inline]
    pub fn surface_moisture(&self, exchange: &oxel_hydro::Exchange) -> f64 {
        if self.env.pore_water <= 0. {
            return self.layer.moisture;
        }
        let depth = Layer {
            soil: self.env.soil,
            compaction: self.env.compaction,
            ..Default::default()
        }
        .depth();
        let fraction = 0.05 / depth.max(0.05);
        self.env
            .wetness_after_surface(self.layer.moisture, exchange, fraction)
    }
    /// The ground below, to ask for its strength at any depth.
    pub fn profile(&self) -> Profile {
        let (e, h) = (&self.env, self.layer.depth());
        let water = e.ground_water();
        // Water on the ground presses on that in the pores once they meet.
        let table = if water <= 0. {
            f64::INFINITY
        } else if water < h * (1. - 1e-9) {
            h - water
        } else {
            -e.water.depth
        };
        let pond = if table >= 0. { e.water.depth } else { 0. };
        Profile {
            damp: e.damp,
            wetted: e.wetted(),
            table,
            rock: self.substrate,
            load: (e.snow_swe + e.snow_liquid + pond) * oxel_hydro::WATER_DENSITY * oxel_soil::G,
            ..Profile::new(self.layer)
        }
    }
    /// Metres of water in the pores down to a depth: what is still sinking, and
    /// ground water.
    #[inline]
    pub fn pores_above(&self, depth: f64) -> [f64; 2] {
        let e = &self.env;
        if e.pore_water <= 0. {
            return [0.; 2];
        }
        let (h, ground) = (self.layer.depth(), e.ground_water());
        // Fresh water is spread over the depth it reached. Ground water lies below.
        let fresh = if e.front > 0. {
            e.soak * (depth / e.front).min(1.)
        } else {
            0.
        };
        let drowned = (depth - (h - ground)).max(0.);
        [
            fresh,
            if drowned > 0. {
                (e.pore_water - e.soak) * (drowned / ground).min(1.)
            } else {
                0.
            },
        ]
    }
    /// Whether its pores are so full that kneading squeezes the water in them.
    pub fn is_soaked(&self) -> bool {
        self.layer.moisture.max(self.env.damp) > Strata::FULL
            || self.env.pore_water > Strata::FULL * self.env.pore_capacity()
    }
    /// To which height the water in the ground would rise, or that of the rock.
    pub fn water_height(&self) -> f64 {
        let (h, water) = (self.layer.depth(), self.env.ground_water());
        if water >= h * (1. - 1e-9) {
            return self.env.water.bed + self.env.water.depth;
        }
        // What is shut in all the way up carries the soil above it and falls as that does.
        self.layer.bed + if self.is_soaked() { h } else { water }
    }
    #[inline]
    pub fn sync(&mut self) {
        self.env.soil = self.layer.soil;
        self.env.compaction = self.layer.compaction;
        self.env.bare_rough = if self.asphalt > 0.5 {
            oxel_hydro::PAVEMENT_ROUGH
        } else if self.substrate[1] > 0. {
            oxel_hydro::ROCK_ROUGH
        } else {
            0.
        };
        self.env.water.bed = self.layer.height() + self.env.snow_depth;
    }
    /// Whether all that moves on from here to other cells is a number, and no stock is
    /// less than nothing. The share of such a one that a finer cell gets is no number.
    pub(crate) fn is_sound(&self) -> bool {
        let (l, e) = (&self.layer, &self.env);
        let w = &e.water;
        let stocks = [
            w.depth,
            e.pore_water,
            e.snow_swe,
            e.snow_liquid,
            e.snow_depth,
        ];
        if l.soil
            .iter()
            .chain(&stocks)
            .chain(&w.cargo)
            .any(|v| *v < 0.)
            || l.firmness < 0.
        {
            return false;
        }
        // Nothing times a number is nothing, and times anything else it is no number.
        let sum = |all: &[f64]| all.iter().map(|v| 0. * v).sum::<f64>();
        let mut all = sum(&l.soil)
            + sum(&l.velocity)
            + sum(&l.travel)
            + sum(&e.snow_velocity)
            + sum(&self.snow_drift)
            + sum(&w.cargo);
        all += sum(&[
            l.bed,
            l.moisture,
            l.compaction,
            l.passes,
            l.rut,
            l.confinement,
            l.firmness,
            w.bed,
            w.depth,
            w.vx,
            w.vz,
        ]);
        all += sum(&[
            e.pore_water,
            e.soak,
            e.front,
            e.damp,
            e.displacement,
            e.stress_pa,
        ]);
        all += sum(&[
            e.snow_depth,
            e.snow_swe,
            e.snow_liquid,
            e.snow_temp_c,
            e.snow_pressed_m,
            e.snow_bond,
            e.snow_grain_m,
            e.snow_rested_s,
        ]);
        all == 0.
    }
    /// Take a share of the snow away, and return its ice in m of water. The water in
    /// it stays. The last ice takes all that is left of the depth along, whatever the
    /// share rounds to: a depth without ice has no density.
    pub(crate) fn lift_snow(&mut self, share: f64) -> f64 {
        let e = &mut self.env;
        let all = e.snow_swe;
        let left = all - all * share.min(1.);
        if left > 0. {
            let keep = left / all;
            e.snow_swe = left;
            e.snow_depth *= keep;
            e.snow_pressed_m *= keep;
            return all - left;
        }
        (e.snow_swe, e.snow_depth, e.snow_pressed_m) = (0., 0., 0.);
        (
            e.snow_bond,
            e.snow_grain_m,
            e.snow_rested_s,
            e.snow_velocity,
        ) = (0., 0., 0., [0.; 2]);
        self.snow_drift = [0.; 2];
        all
    }
    #[inline]
    pub fn density(&self) -> f64 {
        if self.env.snow_depth > 0. {
            1000. * self.env.snow_swe / self.env.snow_depth
        } else {
            150.
        }
    }
    #[inline]
    pub fn surface(&self) -> TerrainSample {
        let l = &self.layer;
        let e = &self.env;
        let material = if l.loose_depth() > 1e-12 {
            l.fractions()
        } else {
            [1., 0., 0., 0.]
        };
        TerrainSample {
            height: e.water.bed,
            water: (e.water.depth + e.displacement).max(0.),
            normal: [0., 1., 0.],
            asphalt: self.asphalt,
            turf: self.turf,
            crowns: self.crowns,
            water_normal: [0., 1., 0.],
            bedrock: l.bed,
            material,
            soil: l.soil,
            liquid: e.water.depth,
            sediment: e.sediment(),
            transport: l.travel,
            overburden: l.depth(),
            snow: e.snow_depth,
            snow_density: self.density(),
            snow_swe: e.snow_swe,
            moisture: l.moisture,
            flow: if e.water.depth > 0. {
                [e.water.vx, e.water.vz]
            } else {
                [0.; 2]
            },
            compaction: l.compaction,
            firmness: l.firmness,
            rut: l.rut,
            snow_transport: self.snow_drift,
            phase: [0.; 2],
            substrate: self.substrate,
            passes: l.passes,
            label_normal: [0., 1., 0.],
            weather: 0.,
        }
    }
}
impl TerrainSample {
    /// Median diameter of exposed stones, in metres.
    pub fn gravel_d50(&self) -> f64 {
        oxel_soil::grading::surface(self.soil).d50
    }

    pub fn dominant(self) -> Material {
        if self.snow > 0.004 {
            return Material::Snow;
        }
        if self.asphalt > 0.5 {
            return Material::Asphalt;
        }
        mineral(self.material)
    }
}
pub(crate) fn mineral(a: [f64; 4]) -> Material {
    let mut highest = 0;
    for k in 1..4 {
        if a[k] > a[highest] {
            highest = k;
        }
    }
    [
        Material::Gravel,
        Material::Sand,
        Material::Dirt,
        Material::Mud,
    ][highest]
}

fn strain_capacity(layer: Layer) -> f64 {
    let full = Layer {
        compaction: 1.,
        ..layer
    };
    (full.loose_depth() - full.depth()).max(0.)
}
/// How packed soils are together, each by what it can still give way.
pub(crate) fn packed(layers: impl Iterator<Item = Layer>) -> f64 {
    let (mut capacity, mut compressed) = (0., 0.);
    for l in layers {
        let k = strain_capacity(l);
        capacity += k;
        compressed += k * l.compaction;
    }
    if capacity > 0. {
        (compressed / capacity).clamp(0., 1.)
    } else {
        0.
    }
}

/// Volume, enthalpy, both horizontal momenta and all transported species
/// are averaged per unit area. Geometric rock cannot move during remeshing.
fn restrict<C: Borrow<GroundCell>>(c: &[C; 4], dx: f64) -> GroundCell {
    let mut q = GroundCell::default();
    let mut mass = 0.;
    let mut capacity = 0.;
    let mut measured_displacement = 0.;
    let mut moment = 0.;
    for (ordinal, s) in c.iter().map(Borrow::borrow).enumerate() {
        let m = s.layer.mass_per_area() * 0.25;
        let k = strain_capacity(s.layer) * 0.25;
        let h = s.env.water.depth * 0.25;
        let ice = s.env.snow_swe * 0.25;
        mass += m;
        capacity += k;
        q.asphalt += 0.25 * s.asphalt;
        for (dst, property) in q.substrate.iter_mut().zip(s.substrate) {
            *dst += 0.25 * property;
        }
        (0..4).for_each(|k| q.turf[k] += 0.25 * s.turf[k]);
        q.crowns += 0.25 * s.crowns;
        q.layer.bed += 0.25 * s.layer.bed;
        q.layer.moisture += 0.25 * s.layer.moisture;
        q.layer.rut += 0.25 * s.layer.rut;
        q.layer.compaction += k * s.layer.compaction;
        q.layer.passes += 0.25 * s.layer.passes;
        q.layer.confinement += 0.25 * s.layer.confinement;
        q.layer.firmness += 0.25 * s.layer.firmness;
        for i in 0..4 {
            q.layer.soil[i] += 0.25 * s.layer.soil[i];
        }
        // Reference positions are x - travel. The centre moves during a
        // reduction, so averaging the displacements alone loses the centroid.
        let offset = [
            if ordinal & 1 == 0 {
                dx * 0.5
            } else {
                -dx * 0.5
            },
            if ordinal & 2 == 0 {
                dx * 0.5
            } else {
                -dx * 0.5
            },
        ];
        q.layer.travel[0] += m * (s.layer.travel[0] + offset[0]);
        q.layer.travel[1] += m * (s.layer.travel[1] - s.layer.height());
        q.layer.travel[2] += m * (s.layer.travel[2] + offset[1]);
        for i in 0..2 {
            q.layer.velocity[i] += m * s.layer.velocity[i];
        }
        if ice > 0. || s.env.snow_depth > 0. || s.env.snow_liquid > 0. || s.env.snow_pressed_m > 0.
        {
            for i in 0..2 {
                q.snow_drift[i] += ice * (s.snow_drift[i] + offset[i]);
                q.env.snow_velocity[i] += (ice + 0.25 * s.env.snow_liquid) * s.env.snow_velocity[i];
            }
            q.env.snow_depth += 0.25 * s.env.snow_depth;
            q.env.snow_swe += ice;
            q.env.snow_pressed_m += 0.25 * s.env.snow_pressed_m;
            q.env.snow_liquid += 0.25 * s.env.snow_liquid;
            q.env.snow_temp_c += ice * s.env.snow_temp_c;
            q.env.snow_bond += ice * s.env.snow_bond;
            q.env.snow_grain_m += ice * s.env.snow_grain_m;
            if ice > 0. {
                q.env.snow_rested_s = q.env.snow_rested_s.max(s.env.snow_rested_s);
            }
        }
        q.env.pore_water += 0.25 * s.env.pore_water;
        q.env.soak += 0.25 * s.env.soak;
        q.env.front += 0.25 * s.env.front;
        q.env.damp += 0.25 * s.env.damp;
        q.env.stress_pa += 0.25 * s.env.stress_pa;
        q.env.displacement += 0.25 * s.env.displacement;
        if let Some(level) = s
            .env
            .displacement_level_m
            .filter(|_| s.env.displacement > 0.)
        {
            measured_displacement += s.env.displacement;
            moment += s.env.displacement * level;
        }
        q.env.previous_displacement += 0.25 * s.env.previous_displacement;
        let w = &mut q.env.water;
        if h > 0. {
            w.depth += h;
            w.vx += h * s.env.water.vx;
            w.vz += h * s.env.water.vz;
        }
        for i in 0..16 {
            w.cargo[i] += 0.25 * s.env.water.cargo[i];
        }
    }
    q.env.displacement_level_m =
        (measured_displacement > 0.).then_some(moment / measured_displacement);
    if capacity > 0. {
        q.layer.compaction = (q.layer.compaction / capacity).clamp(0., 1.);
    }
    if mass > 0. {
        q.layer.travel = q.layer.travel.map(|v| v / mass);
        q.layer.travel[1] += q.layer.height();
        q.layer.velocity = q.layer.velocity.map(|v| v / mass);
    }
    if q.env.snow_swe > 0. {
        q.env.snow_velocity = q
            .env
            .snow_velocity
            .map(|v| v / (q.env.snow_swe + q.env.snow_liquid));
        q.env.snow_temp_c /= q.env.snow_swe;
        q.env.snow_bond /= q.env.snow_swe;
        q.env.snow_grain_m /= q.env.snow_swe;
        q.snow_drift = q.snow_drift.map(|v| v / q.env.snow_swe);
    }
    let w = &mut q.env.water;
    if w.depth > 0. {
        w.vx /= w.depth;
        w.vz /= w.depth;
    }
    q.sync();
    q
}
pub(crate) fn distribute(old: f64, mean: f64, target: f64) -> f64 {
    if target < mean {
        old * (target / mean)
    } else {
        old + (target - mean)
    }
}
pub(crate) fn saturate(old: f64, mean: f64, target: f64) -> f64 {
    if target < mean {
        old * (target / mean)
    } else if mean < 1. {
        old + (1. - old) * ((target - mean) / (1. - mean))
    } else {
        1.
    }
}

/// How four cells share the water that their mean gained.
#[derive(Clone, Copy)]
pub(crate) enum Gain {
    /// It came from the side and fills them up to one level.
    Level,
    /// It fell on them or rose out of the ground, as much on each. On a slope the
    /// lowest one must not get all of it.
    Even,
    /// Somebody knows how much each of them has now.
    Split([f64; 4]),
}
/// Whether any field that can alter the solid bed or snow profile changed.
fn solids_changed(q: &GroundCell, before: &GroundCell) -> bool {
    let (e, old, l, b) = (&q.env, &before.env, &q.layer, &before.layer);
    (*l != Layer {
        moisture: l.moisture,
        ..*b
    }) || e.snow_depth != old.snow_depth
        || e.snow_swe != old.snow_swe
        || e.snow_temp_c != old.snow_temp_c
        || q.snow_drift != before.snow_drift
        || e.snow_velocity != old.snow_velocity
        || e.snow_liquid != old.snow_liquid
        || e.snow_pressed_m != old.snow_pressed_m
        || e.snow_bond != old.snow_bond
        || e.snow_rested_s != old.snow_rested_s
        || e.snow_grain_m != old.snow_grain_m
}

/// Advance the retained subcell residuals with the actual change on their
/// parent. Do not re-randomise fine structure, pressure history or deposits.
fn expand(mut c: [&mut GroundCell; 4], q: &GroundCell, before: &GroundCell, dx: f64, gain: Gain) {
    if before == q {
        return;
    }
    let e = &q.env;
    let old = &before.env;
    let l = &q.layer;
    let b = &before.layer;
    // Infiltration alone changes scalar wetness, not the soil mass centroids.
    let solids = solids_changed(q, before);
    for v in &mut c {
        let s = &mut v.env;
        s.stress_pa = distribute(s.stress_pa, old.stress_pa, e.stress_pa);
        s.pore_water = distribute(s.pore_water, old.pore_water, e.pore_water);
        s.soak = distribute(s.soak, old.soak, e.soak).min(s.pore_water);
        s.front = distribute(s.front, old.front, e.front);
        s.damp = saturate(s.damp, old.damp, e.damp);
        s.displacement = distribute(s.displacement, old.displacement, e.displacement);
        if s.displacement == 0. {
            s.displacement_level_m = None;
        } else if old.displacement != e.displacement
            || old.displacement_level_m != e.displacement_level_m
        {
            s.displacement_level_m = e.displacement_level_m;
        }
        s.previous_displacement = distribute(
            s.previous_displacement,
            old.previous_displacement,
            e.previous_displacement,
        );
        v.layer.moisture = saturate(v.layer.moisture, b.moisture, l.moisture);
        if !solids {
            continue;
        }
        for i in 0..4 {
            v.layer.soil[i] = distribute(v.layer.soil[i], b.soil[i], l.soil[i]);
        }
        v.layer.passes = distribute(v.layer.passes, b.passes, l.passes);
        v.layer.confinement = distribute(v.layer.confinement, b.confinement, l.confinement);
        v.layer.firmness = distribute(v.layer.firmness, b.firmness, l.firmness);
        v.layer.rut = distribute(v.layer.rut, b.rut, l.rut);
        s.snow_swe = distribute(s.snow_swe, old.snow_swe, e.snow_swe);
        // Melt water stays in the ice that holds it, and bare ground has none.
        let ice = if e.snow_swe > 0. {
            s.snow_swe / e.snow_swe
        } else {
            1.
        };
        s.snow_liquid = if e.snow_liquid < old.snow_liquid {
            distribute(s.snow_liquid, old.snow_liquid, e.snow_liquid)
        } else {
            s.snow_liquid + ice * (e.snow_liquid - old.snow_liquid)
        };
        s.snow_depth = distribute(s.snow_depth, old.snow_depth, e.snow_depth);
        s.snow_pressed_m = distribute(s.snow_pressed_m, old.snow_pressed_m, e.snow_pressed_m);
        if s.snow_swe == 0. {
            s.snow_depth = 0.;
            s.snow_bond = 0.;
            s.snow_grain_m = 0.;
            s.snow_rested_s = 0.;
            s.snow_velocity = [0.; 2];
            s.snow_pressed_m = 0.;
            v.snow_drift = [0.; 2];
        } else if e.snow_rested_s != old.snow_rested_s {
            s.snow_rested_s = e.snow_rested_s;
        }
    }
    if solids {
        let mean = packed(c.iter().map(|v| v.layer));
        for v in &mut c {
            v.layer.compaction = saturate(v.layer.compaction, mean, l.compaction);
            v.sync();
        }
        let packed = restrict(&c, dx);
        for v in &mut c {
            // The centroid of a mass distribution can shift when a stationary
            // mantle is wetted, eroded or receives suspended grains. Only a
            // transported parent label implies movement of the retained bed.
            if v.layer.loose_depth() == 0. {
                v.layer.travel = [0.; 3];
            } else if l.travel != b.travel {
                for i in 0..3 {
                    v.layer.travel[i] += l.travel[i] - packed.layer.travel[i];
                }
            }
            for i in 0..2 {
                if v.layer.loose_depth() > 0. {
                    v.layer.velocity[i] += l.velocity[i] - packed.layer.velocity[i];
                } else {
                    v.layer.velocity[i] = 0.;
                }
                if v.env.snow_swe > 0. && q.snow_drift != before.snow_drift {
                    v.snow_drift[i] += q.snow_drift[i] - packed.snow_drift[i];
                }
                if v.env.snow_swe > 0. {
                    v.env.snow_velocity[i] += e.snow_velocity[i] - packed.env.snow_velocity[i];
                }
            }
            if v.env.snow_swe > 0. {
                v.env.snow_bond = saturate(v.env.snow_bond, packed.env.snow_bond, e.snow_bond);
                v.env.snow_grain_m =
                    distribute(v.env.snow_grain_m, packed.env.snow_grain_m, e.snow_grain_m);
                v.env.snow_temp_c =
                    -distribute(-v.env.snow_temp_c, -packed.env.snow_temp_c, -e.snow_temp_c);
            }
        }
    }
    let water = &e.water;
    if *water == old.water {
        return;
    }
    let mut lowest = f64::INFINITY;
    let mut sum = 0.;
    let mut wet = 0;
    for v in &c {
        let w = &v.env.water;
        lowest = lowest.min(w.bed);
        if w.depth > 0. {
            sum += w.depth + w.bed;
            wet += 1;
        }
    }
    let level = if wet > 0 { sum / wet as f64 } else { lowest };
    let rains = matches!(gain, Gain::Even) && water.depth > old.water.depth;
    let residual: [f64; 4] = std::array::from_fn(|i| {
        let w = &c[i].env.water;
        if w.depth > 0. || rains {
            w.depth
        } else {
            (level - w.bed).min(0.)
        }
    });
    // Project onto the nonnegative simplex using the previous head. Removing
    // one dry sibling at a time reaches the exact active set in <=4 trials.
    let mut shift = water.depth - old.water.depth;
    if wet != 4 || residual.iter().any(|&r| r + shift < 0.) {
        shift = f64::INFINITY;
        for _ in 0..4 {
            let mut n = 0;
            let mut s = 0.;
            for d in residual {
                if d + shift >= 0. {
                    s += d;
                    n += 1;
                }
            }
            if n == 0 {
                break;
            }
            let next = (water.depth * 4. - s) / n as f64;
            if next == shift {
                break;
            }
            shift = next;
        }
    }
    let mut sum = 0.;
    let mut big = 0;
    for i in 0..4 {
        let h = if let Gain::Split(volumes) = gain {
            volumes[i]
        } else if water.depth == 0. {
            0.
        } else {
            (residual[i] + shift).max(0.)
        };
        c[i].env.water.depth = h;
        if h > c[big].env.water.depth {
            big = i;
        }
        sum += h;
    }
    c[big].env.water.depth = (c[big].env.water.depth + (4. * water.depth - sum)).max(0.);
    let mut mean = [0.; 2];
    if water.depth > 0. {
        for v in &c {
            let w = &v.env.water;
            let weight = w.depth / water.depth * 0.25;
            mean[0] += weight * w.vx;
            mean[1] += weight * w.vz;
        }
    }
    for lane in 0..16 {
        let target = water.cargo[lane] * 4.;
        if target == 0. && old.water.cargo[lane] == 0. {
            continue;
        }
        let mut remain = 0.;
        for v in &c {
            if v.env.water.depth > 0. {
                remain += v.env.water.cargo[lane];
            }
        }
        for v in &mut c {
            let w = &mut v.env.water;
            let weight = if water.depth > 0. {
                (w.depth / water.depth) * 0.25
            } else {
                0.25
            };
            w.cargo[lane] = if water.depth > 0. && w.depth == 0. {
                0.
            } else if target < remain {
                w.cargo[lane] * (target / remain)
            } else if water.depth == 0. {
                target * weight
            } else {
                w.cargo[lane] + (target - remain) * weight
            };
        }
    }
    for v in c {
        let w = &mut v.env.water;
        if w.depth > 0. {
            w.vx += water.vx - mean[0];
            w.vz += water.vz - mean[1];
        } else {
            w.vx = 0.;
            w.vz = 0.;
        }
    }
}

/// Restrict four finer cell references directly without copying them first.
pub(crate) fn restrict_four(cells: [&GroundCell; 4], pitch: f64) -> GroundCell {
    restrict(&cells, pitch)
}

/// The mean of a square of finer cells, row by row, as [`restrict`] does it
/// for each halving of the pitch in metres.
pub(crate) fn merge(cells: &[GroundCell], pitch: f64) -> GroundCell {
    let n = cells.len().isqrt();
    match n {
        1 => cells[0],
        2 => restrict(&[&cells[0], &cells[1], &cells[2], &cells[3]], pitch),
        _ => merge(
            &(0..n * n / 4)
                .map(|i| restrict(&children(i, n / 2).map(|k| &cells[k]), pitch))
                .collect::<Vec<_>>(),
            2. * pitch,
        ),
    }
}
/// Change a square of finer cells as their mean changed, and keep its shape.
pub(crate) fn spread(
    cells: &mut [GroundCell],
    pitch: f64,
    next: &GroundCell,
    before: &GroundCell,
    gain: Gain,
) {
    if next == before {
        return;
    }
    let before = cut(cells.iter_mut(), next, before);
    divide(cells, pitch, next, &before, gain);
}
/// The same for four of them, wherever they lie.
pub(crate) fn spread_four(
    mut four: [&mut GroundCell; 4],
    pitch: f64,
    next: &GroundCell,
    before: &GroundCell,
    gain: Gain,
) {
    if next == before {
        return;
    }
    let before = cut(four.iter_mut().map(|c| &mut **c), next, before);
    expand(four, next, &before, pitch, gain);
}
/// Give the finer cells the rock and the pavement of the next mean, and tell what that
/// was with them.
fn cut<'a>(
    cells: impl Iterator<Item = &'a mut GroundCell>,
    next: &GroundCell,
    before: &GroundCell,
) -> GroundCell {
    // Tools cut rock and pave. Nothing else moves the solid bed.
    let rock = next.layer.bed - before.layer.bed;
    let paved = next.asphalt != before.asphalt || next.substrate != before.substrate;
    let mut before = *before;
    let torn = next.turf != before.turf || next.crowns != before.crowns;
    if rock != 0. || paved || torn {
        // Each keeps the share of its own that the mean keeps.
        let left = |now: f64, was: f64| if was > 0. { now / was } else { 0. };
        let turf: [f64; 4] = std::array::from_fn(|k| left(next.turf[k], before.turf[k]));
        let crowns = left(next.crowns, before.crowns);
        for v in cells {
            v.layer.bed += rock;
            if torn {
                (0..4).for_each(|k| v.turf[k] = (v.turf[k] * turf[k]).min(1.));
                v.crowns = (v.crowns * crowns).min(1.);
            }
            if paved {
                v.asphalt = next.asphalt;
                v.substrate = next.substrate;
            }
            v.sync();
        }
        before.layer.bed = next.layer.bed;
        (before.asphalt, before.substrate) = (next.asphalt, next.substrate);
        (before.turf, before.crowns) = (next.turf, next.crowns);
        before.sync();
    }
    before
}
fn divide(
    cells: &mut [GroundCell],
    pitch: f64,
    next: &GroundCell,
    before: &GroundCell,
    gain: Gain,
) {
    // Nearly all squares are of four cells, and thousands of them follow in a tick.
    if let Ok(four) = <&mut [GroundCell; 4]>::try_from(&mut *cells) {
        return expand(four.each_mut(), next, before, pitch, gain);
    }
    let n = cells.len().isqrt();
    if n == 1 {
        cells[0] = *next;
        return;
    }
    let half = n / 2;
    let place = |q: usize, j: usize| (q % 2 * half + j % half) + n * (q / 2 * half + j / half);
    let mut quarters: [Vec<GroundCell>; 4] =
        std::array::from_fn(|q| (0..half * half).map(|j| cells[place(q, j)]).collect());
    let old = std::array::from_fn(|q| merge(&quarters[q], pitch));
    let mut now = old;
    expand(now.each_mut(), next, before, pitch * half as f64, gain);
    for (q, quarter) in quarters.iter_mut().enumerate() {
        if now[q] != old[q] {
            divide(quarter, pitch, &now[q], &old[q], gain);
        }
        for (j, c) in quarter.iter().enumerate() {
            cells[place(q, j)] = *c;
        }
    }
}

fn children(i: usize, n: usize) -> [usize; 4] {
    let a = (i / n) * 4 * n + 2 * (i % n);
    [a, a + 1, a + 2 * n, a + 2 * n + 1]
}
fn child_pitch(n: usize) -> f64 {
    crate::atlas::TILE / (2 * n) as f64
}
pub fn compress(src: &[GroundCell], n: usize) -> Vec<GroundCell> {
    (0..n * n)
        .map(|i| restrict(&children(i, n).map(|k| src[k]), child_pitch(n)))
        .collect()
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Residual {
    pub pixels: Shared<Vec<GroundCell>>,
    pub mean: Shared<Vec<GroundCell>>,
}
#[cfg(all(test, feature = "store"))]
thread_local! {
    pub(crate) static GROUP_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Residual {
    /// Integrate nonlinear material exchange on the retained columns. The
    /// coarse solver still owns lateral transport and its step size. Restrict
    /// precisely those groups whose fine state changed and keep the stored
    /// reference consistent for later refinement and mesh queries.
    pub fn transform(
        parent: &mut GroundCell,
        i: usize,
        n: usize,
        levels: &mut [Self],
        shapes: &mut [Arc<Relief>],
        f: &mut impl FnMut(&mut GroundCell, usize) -> bool,
    ) -> bool {
        let Some((r, lower)) = levels.split_last_mut() else {
            return f(parent, i);
        };
        let (shape, prev) = shapes.split_last_mut().expect("a shape for each level");
        let mut group = r.group(i, n, parent, shape);
        let indices = children(i, n);
        let mut changed = false;
        let mut relief = false;
        for (child, k) in group.iter_mut().zip(indices) {
            let old_bed = child.env.water.bed;
            changed |= Self::transform(child, k, n * 2, lower, prev, f);
            relief |= child.env.water.bed != old_bed;
        }
        if changed {
            *parent = restrict(&group, child_pitch(n));
            r.mean[i] = *parent;
            for (k, v) in indices.into_iter().zip(group) {
                r.pixels[k] = v;
            }
            if relief || !lower.is_empty() {
                let bed = |k: usize| r.pixels[k].env.water.bed;
                Arc::make_mut(shape).update(
                    i,
                    bed,
                    parent.env.water.bed,
                    prev.last().map(|s| &**s),
                );
            }
        }
        changed
    }

    /// The bed of each fine column, in row order. A distant square
    /// needs all the siblings of a cell and can descend together.
    #[cfg(feature = "store")]
    pub(crate) fn beds(
        i: usize,
        cell: &GroundCell,
        levels: &[Self],
        shapes: &[Arc<Relief>],
        beds: &mut [f64; crate::atlas::SIDE * crate::atlas::SIDE],
    ) {
        let Some((r, lower)) = levels.split_last() else {
            beds[i] = cell.env.water.bed;
            return;
        };
        let n = crate::atlas::SIDE >> levels.len();
        let group =
            solids_changed(cell, &r.mean[i]).then(|| r.group(i, n, cell, &shapes[lower.len()]));
        for (j, k) in children(i, n).into_iter().enumerate() {
            let child = group.as_ref().map_or_else(|| &r.pixels[k], |four| &four[j]);
            Self::beds(k, child, lower, shapes, beds);
        }
    }

    pub fn group(
        &self,
        i: usize,
        n: usize,
        current: &GroundCell,
        shape: &Relief,
    ) -> [GroundCell; 4] {
        #[cfg(all(test, feature = "store"))]
        GROUP_READS.set(GROUP_READS.get() + 1);
        let mut a = children(i, n).map(|k| self.pixels[k]);
        let changed = current.env.water.depth != self.mean[i].env.water.depth;
        let gain = if changed && n < 8 {
            Gain::Split(shape.split(i, current.env.water.depth))
        } else {
            Gain::Level
        };
        expand(a.each_mut(), current, &self.mean[i], child_pitch(n), gain);
        a
    }
    pub fn promote(
        mut self,
        src: &[GroundCell],
        n: usize,
        shape: &Relief,
    ) -> Shared<Vec<GroundCell>> {
        for (i, s) in src.iter().enumerate() {
            if s == &self.mean[i] {
                continue;
            }
            let mut a = self.group(i, n, s, shape);
            if s.env.water != self.mean[i].env.water {
                refill(&mut a, src, i, n, shape);
            }
            for (k, v) in children(i, n).into_iter().zip(a) {
                self.pixels[k] = v;
            }
        }
        self.pixels
    }
}
/// Water that covers wide cell `i` goes on between those beside it. What the finer cells
/// kept are waves that have long run on, and one level in each wide cell would leave
/// steps, which are waves as well.
fn refill(four: &mut [GroundCell; 4], src: &[GroundCell], i: usize, n: usize, shape: &Relief) {
    let covered = |i: usize| {
        let e = &src[i].env;
        let covers = e.water.depth > 0. && !shape.partially_wet(i, e.water.depth);
        (covers && e.displacement == 0.).then_some(&e.water)
    };
    let Some(here) = covered(i) else { return };
    let beside = [
        [
            (!i.is_multiple_of(n)).then(|| i - 1),
            (i % n + 1 < n).then_some(i + 1),
        ],
        [i.checked_sub(n), (i + n < n * n).then_some(i + n)],
    ]
    .map(|k| k.map(|k| covered(k?)));
    // Change over half of the way from one of the four to the next, along both axes. At the
    // edge of the tile nobody says whether a slope goes on, so only that of a gentle wave
    // does.
    let quarter = |of: &dyn Fn(&Water) -> f64, gentle: f64| {
        beside.map(|b| {
            let own = of(here);
            0.25 * match b.map(|w| w.map(of)) {
                [Some(a), Some(b)] => crate::atlas::leaf::slope(a, own, b),
                [Some(a), None] => (own - a).clamp(-gentle, gentle),
                [None, Some(b)] => (b - own).clamp(-gentle, gentle),
                [None, None] => 0.,
            }
        })
    };
    let line = |[x, z]: [f64; 2]| [-x - z, x - z, z - x, x + z];
    let bed = four.iter().map(|c| c.env.water.bed).sum::<f64>() / 4.;
    let level = four.each_ref().map(|c| here.depth + bed - c.env.water.bed);
    let gentle = 0.1 * here.depth;
    let tilt = line(quarter(&|w| w.bed + w.depth, gentle));
    let mut depth: [f64; 4] = std::array::from_fn(|k| level[k] + tilt[k]);
    // Too thin for such a slope.
    if depth.iter().any(|h| *h <= 0.) {
        depth = level;
    }
    if depth.iter().any(|h| *h <= 0.) {
        return;
    }
    let swift = 0.1 * (oxel_systems::GRAVITY * here.depth).sqrt();
    let speed = [quarter(&|w| w.vx, swift), quarter(&|w| w.vz, swift)].map(line);
    let push = speed.map(|v| {
        let all: f64 = v.iter().zip(depth).map(|(v, h)| v * h).sum();
        all / (4. * here.depth)
    });
    for (k, c) in four.iter_mut().enumerate() {
        let w = &mut c.env.water;
        w.depth = depth[k];
        w.vx = here.vx + speed[0][k] - push[0];
        w.vz = here.vz + speed[1][k] - push[1];
        w.cargo = here.cargo.map(|v| v * (depth[k] / here.depth));
    }
}

#[cfg(test)]
mod transfer_tests {
    use super::*;
    #[test]
    fn a_measured_zero_waterline_survives_restriction() {
        let mut family = [GroundCell::default(); 4];
        for (c, (h, z)) in family.iter_mut().zip([
            (0.25, Some(0.)),
            (0.75, Some(-0.5)),
            (0.125, None),
            (0., Some(100.)),
        ]) {
            c.env.displacement = h;
            c.env.displacement_level_m = z;
        }
        let q = restrict(&family, 0.25);
        assert_eq!(q.env.displacement_level_m, Some(-0.375));
        assert_eq!(q.env.displacement, 1.125 / 4.);
        family[0].env.displacement_level_m = None;
        family[1].env.displacement_level_m = None;
        assert_eq!(restrict(&family, 0.25).env.displacement_level_m, None);
    }
    #[test]
    fn reduction_preserves_the_absolute_label_of_a_single_mobile_grain() {
        let mut c = [GroundCell::default(); 4];
        c[1].layer.soil[1] = 0.14;
        c[1].layer.travel = [0.03, 0.012, -0.04];
        c[1].env.snow_depth = 0.2;
        c[1].env.snow_swe = 0.03;
        c[1].snow_drift = [-0.11, 0.21];
        c[1].sync();
        let q = compress(&c, 1)[0];
        let dx = crate::atlas::TILE / 2.;
        assert!((q.layer.travel[0] - (0.03 - dx * 0.5)).abs() < 1e-14);
        assert!((q.layer.travel[2] - (-0.04 + dx * 0.5)).abs() < 1e-14);
        assert!(
            (q.layer.travel[1] - (0.012 + q.layer.height() - c[1].layer.height())).abs() < 1e-14
        );
        assert!((q.snow_drift[0] - (-0.11 - dx * 0.5)).abs() < 1e-14);
    }
}

#[cfg(test)]
mod residual_tests {
    use super::*;
    #[test]
    fn no_snow_is_left_without_ice() {
        // One part in 2^53 less than all of it rounds to all of the ice and leaves a
        // depth. Its density was no number, and neither was anything made of it.
        let nearly = 1. - 0.5_f64.powi(53);
        for swe in [1e-3, 3.7e-6, 8.1e-6, 1e-18, 5e-324] {
            for share in [nearly, 1. - 1e-15, 1., 7., f64::INFINITY] {
                let mut c = GroundCell::default();
                (c.env.snow_swe, c.env.snow_depth, c.env.snow_pressed_m) = (swe, 3. * swe, swe);
                let ice = c.lift_snow(share);
                assert!(ice > 0. && ice + c.env.snow_swe == swe);
                assert_eq!(
                    c.env.snow_swe == 0.,
                    c.env.snow_depth == 0.,
                    "{swe} and {share}"
                );
                assert!(c.density().is_finite());
            }
        }
    }
    #[test]
    fn deposition_on_a_sparse_paved_crest_is_not_a_horizontal_translation() {
        let mut a = [GroundCell::default(); 4];
        let dx = crate::CELL * 2.;
        for (i, v) in a.iter_mut().enumerate() {
            v.layer.bed = 2.0 + 0.05 * i as f64;
            if i == 0 {
                v.layer.soil[1] = 1e-9;
            }
            v.sync();
        }
        let q = restrict(&a, dx);
        let mut next = q;
        next.layer.soil[1] += 1e-7;
        next.sync();
        expand(a.each_mut(), &next, &q, dx, Gain::Level);
        for v in &a {
            assert!(
                v.layer.travel[0].abs() + v.layer.travel[2].abs() < 1e-11,
                "settling on a fixed slope moved a mineral horizontally: {:?}",
                v.layer.travel
            );
        }
        assert!((restrict(&a, dx).layer.soil[1] - next.layer.soil[1]).abs() < 1e-14);
    }
    #[test]
    fn snow_momentum_uses_retained_liquid_as_well_as_solid_mass() {
        let mut a = [GroundCell::default(); 4];
        for (i, v) in a.iter_mut().enumerate().skip(1) {
            v.env.snow_depth = 0.2;
            v.env.snow_swe = 0.04;
            v.env.snow_liquid = i as f64 * 0.00035;
            v.env.snow_velocity = [i as f64, 1. - i as f64];
            v.sync();
        }
        let baseline = restrict(&a, crate::CELL);
        let mut next = baseline;
        next.env.snow_velocity = [0.31, -0.87];
        for point in [baseline, next] {
            if point == next {
                expand(a.each_mut(), &next, &baseline, crate::CELL, Gain::Level);
            }
            for k in 0..2 {
                let momentum = a
                    .iter()
                    .map(|c| (c.env.snow_swe + c.env.snow_liquid) * c.env.snow_velocity[k])
                    .sum::<f64>();
                assert!(
                    (momentum
                        - 4. * (point.env.snow_swe + point.env.snow_liquid)
                            * point.env.snow_velocity[k])
                        .abs()
                        < 1e-14
                );
            }
            assert_eq!(a[0].env.snow_velocity, [0.; 2]);
        }
    }
    #[test]
    fn load_history_follows_the_remaining_ice() {
        let mut a = [GroundCell::default(); 4];
        for (i, v) in a.iter_mut().enumerate().skip(1) {
            v.env.snow_depth = i as f64 * 0.1;
            v.env.snow_swe = i as f64 * 0.03;
            v.env.snow_bond = 0.1 * i as f64;
            v.env.snow_rested_s = 4. + i as f64;
            v.sync();
        }
        let q = restrict(&a, crate::CELL);
        assert!((q.env.snow_bond - 1.4 / 6.).abs() < 1e-12);
        assert_eq!(q.env.snow_rested_s, 7.);
        let mut next = q;
        next.env.snow_bond += 0.2;
        next.env.snow_rested_s = 20.;
        expand(a.each_mut(), &next, &q, crate::CELL, Gain::Level);
        for (i, v) in a.iter().enumerate() {
            if i == 0 {
                assert_eq!(v.env.snow_bond, 0.);
                assert_eq!(v.env.snow_rested_s, 0.);
            } else {
                assert!(v.env.snow_bond > 0.1 * i as f64 && v.env.snow_bond < 1.);
                assert_eq!(v.env.snow_rested_s, 20.);
            }
        }
        assert!((restrict(&a, crate::CELL).env.snow_bond - next.env.snow_bond).abs() < 1e-12);
    }
}
