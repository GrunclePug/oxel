//! Loose-equivalent solid cargo in tread coordinates. Material may only
//! enter or leave by a transfer the ground has actually accepted.
use super::*;
use crate::rigid::dynamics::{Motion, hub_row};
use crate::rigid::sizes::Row;
use std::{
    ops::Range,
    sync::{Mutex, PoisonError},
};

// One adjoining left/right lug pair per transport sector. Individual cells
// retain their own inventories even when detached grains form one parcel.
pub(super) const SECTORS: usize = 28;
const PER_SECTOR: usize = N / SECTORS;
const BANDS: usize = 4;
const BAND: usize = ACROSS / BANDS;
// A surface film may retain one radius of the 4 mm reference clasts.
// This layer is distinct from the volume between blocks.
const FILM: f64 = 0.002;
const SOLID_DENSITY: f64 = 2648.572459187976;
const SAND: f64 = 0.00085;
// Upper sieve size of the fine stock and a packed-snow reference grain.
const FINES: f64 = 0.000075;
const ICE: f64 = 0.001;
const MECHANICAL_SNOW_DENSITY: f64 = 550.;
const DTHETA: f64 = TAU / AROUND as f64;

/// The cylinder on which a tread lies.
#[derive(Clone, Copy)]
struct Ring {
    radius: f64,
    width: f64,
    /// Of one bin in m².
    area: f64,
}
impl Ring {
    /// Where on it the middle of an attachment of this mass is, from the axle.
    fn arm(&self, a: &Attachment, mass: f64) -> Vec3 {
        let (s, c) = (a.row / mass * DTHETA).sin_cos();
        [
            (a.col / mass / ACROSS as f64 - 0.5) * self.width,
            -self.radius * c,
            -self.radius * s,
        ]
    }
    /// Along and across.
    fn extent(&self, a: &Attachment) -> [f64; 2] {
        [
            (a.last[0] - a.first[0] + 1) as f64 * DTHETA * self.radius,
            (a.last[1] - a.first[1] + 1) as f64 * self.width / ACROSS as f64,
        ]
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default, Debug, PartialEq)]
pub(super) struct Sector {
    kg: [f64; 4],
    moisture_mass: f64,
    gravel_width_mass: f64,
    snow: f64,
    snow_volume: f64,
    heat: f64,
    filled: f64,
    // One bonded sector, with independently receivable mineral and snow
    // payloads. Count a shared attachment area once when testing failure.
    area: f64,
    minerals: Attachment,
    ice: Attachment,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Default, Debug, PartialEq)]
struct Attachment {
    row: f64,
    col: f64,
    area: f64,
    first: [u16; 2],
    last: [u16; 2],
}
impl Attachment {
    /// A bonded patch cannot fly off while part of it is under the tyre.
    fn touches(&self, phase: f64, half: f64) -> bool {
        let start = f64::from(self.first[0]) * DTHETA;
        let end = (f64::from(self.last[0]) + 1.) * DTHETA;
        let arc = ((start + end) * 0.5 - phase).rem_euclid(TAU);
        arc.min(TAU - arc) < half + (end - start) * 0.5
    }

    fn accumulate(&mut self, k: usize, mass: f64, area: f64, bin_area: f64) {
        if mass == 0. {
            return;
        }
        let bin = [(k / ACROSS) as u16, (k % ACROSS) as u16];
        self.row += mass * (bin[0] as f64 + 0.5);
        self.col += mass * (bin[1] as f64 + 0.5);
        if self.area == 0. {
            self.first = bin;
            self.last = bin;
        } else {
            for (axis, pos) in bin.into_iter().enumerate() {
                self.first[axis] = self.first[axis].min(pos);
                self.last[axis] = self.last[axis].max(pos);
            }
        }
        self.area += area.min(bin_area);
    }
}
impl Sector {
    fn phases(&self) -> [(f64, Attachment); 2] {
        [(self.kg.iter().sum(), self.minerals), (self.snow, self.ice)]
    }
    fn add(&mut self, other: Self) {
        for (dest, src) in self.kg.iter_mut().zip(other.kg) {
            *dest += src;
        }
        self.moisture_mass += other.moisture_mass;
        self.gravel_width_mass += other.gravel_width_mass;
        self.snow += other.snow;
        self.snow_volume += other.snow_volume;
        self.heat += other.heat;
        self.filled += other.filled;
        self.area += other.area;
    }
    fn mass(&self) -> f64 {
        self.kg.iter().sum::<f64>() + self.snow
    }
    fn cargo(&self, i: usize) -> Cargo {
        let soil = self.kg.iter().sum::<f64>();
        Cargo {
            wheel: i,
            mineral_kg: self.kg,
            snow_kg: self.snow,
            moisture: ratio(self.moisture_mass, soil),
            snow_density: ratio(self.snow, self.snow_volume),
            snow_temperature: ratio(self.heat, self.snow),
            ..Default::default()
        }
    }
}

fn ratio(x: f64, y: f64) -> f64 {
    if y > 0. { x / y } else { 0. }
}
fn mix(value: f32, old: f64, new: f64, added: f64) -> f32 {
    if added <= 0. {
        value
    } else {
        ((old * value as f64 + added * new) / (old + added)) as f32
    }
}
impl TreadCell {
    fn accept(&mut self, r: &Cargo, share: f64, gravel: f64) {
        let old = self.mineral_kg.iter().sum::<f64>();
        let soil = share * r.mineral_kg.iter().sum::<f64>();
        self.moisture = mix(self.moisture, old, r.moisture, soil);
        self.gravel_d50_m = mix(
            self.gravel_d50_m,
            self.mineral_kg[0],
            gravel,
            share * r.mineral_kg[0],
        );
        for (kg, got) in self.mineral_kg.iter_mut().zip(r.mineral_kg) {
            *kg += share * got;
        }
        let snow = share * r.snow_kg;
        if snow > 0. {
            self.snow_temperature = mix(
                self.snow_temperature,
                self.snow_kg,
                r.snow_temperature,
                snow,
            );
            // Mix specific volumes. Dividing a subnormal mass by a bulk
            // density before normalizing could underflow to zero volume.
            let total = self.snow_kg + snow;
            let specific = ratio(self.snow_kg / total, self.snow_density as f64)
                + (snow / total) / r.snow_density;
            self.snow_kg = total;
            self.snow_density = (1. / specific) as f32;
        }
    }
    fn refresh(&mut self, rho: [f64; 4], s: &mut Sector, k: usize, bin: f64) {
        let soil = self.mineral_kg.iter().sum::<f64>();
        let mass = soil + self.snow_kg;
        if self.mineral_kg[0] == 0. {
            self.gravel_d50_m = 0.;
        }
        if mass == 0. {
            self.depth_m = 0.;
            self.film_m = 0.;
            self.coverage = 0.;
            self.snow_temperature = 0.;
            self.snow_density = 0.;
            self.moisture = 0.;
            return;
        }
        let ice = ratio(self.snow_kg, self.snow_density as f64);
        let mut volume = ice;
        for ((d, m), density) in s.kg.iter_mut().zip(self.mineral_kg).zip(rho) {
            *d += m;
            volume += ratio(m, density);
        }
        if self.snow_kg == 0. {
            self.snow_temperature = 0.;
            self.snow_density = 0.;
        }
        if soil == 0. {
            self.moisture = 0.;
        }
        let recess = self.recess_m as f64;
        self.depth_m = (volume / bin) as f32;
        self.film_m = (self.depth_m - self.recess_m).max(0.);
        self.coverage = (volume / (bin * (recess + FILM))).min(1.) as f32;
        s.filled += volume.min(recess * bin);
        s.heat += self.snow_temperature as f64 * self.snow_kg;
        s.snow += self.snow_kg;
        s.snow_volume += ice;
        s.moisture_mass += self.moisture as f64 * soil;
        if self.mineral_kg[0] > 0. && !(self.gravel_d50_m.is_finite() && self.gravel_d50_m > 0.) {
            self.gravel_d50_m = DEFAULT_GRAVEL_D50 as f32;
        }
        let diameter = self.gravel_d50_m as f64;
        s.gravel_width_mass += diameter * self.mineral_kg[0];
        // Sparse grains cannot claim a whole bin's bridge force. A sphere
        // projects 3/(2 rho_s D) square metres per kg. Overlapping grains
        // saturate the available rubber area within this bin only.
        let minerals = ratio(self.mineral_kg[0], diameter)
            + self.mineral_kg[1] / SAND
            + (self.mineral_kg[2] + self.mineral_kg[3]) / FINES;
        let mineral_area = 1.5 * minerals / SOLID_DENSITY;
        let snow_area = 1.5 * self.snow_kg / (917. * ICE);
        s.minerals.accumulate(k, soil, mineral_area, bin);
        s.ice.accumulate(k, self.snow_kg, snow_area, bin);
        s.area += (mineral_area + snow_area).min(bin);
    }
}

impl Tread {
    /// The five dimensions implied by the mould and this bin's inventory.
    /// Use exactly the same arithmetic as rebuild, without touching sector sums.
    pub(crate) fn surface(
        &self,
        mould: &Mould,
        right: bool,
        i: usize,
        mut c: TreadCell,
    ) -> [f32; 5] {
        let clean = &mould.clean(self.kind, right).cells[i];
        c.recess_m = clean.recess_m;
        c.refresh(self.bulk, &mut Sector::default(), i, self.bin_area());
        [
            clean.relief_m,
            clean.recess_m,
            c.depth_m,
            c.film_m,
            c.coverage,
        ]
    }

    fn ring(&self) -> Ring {
        Ring {
            radius: self.radius,
            width: self.width,
            area: self.bin_area(),
        }
    }
    fn rebuild(&mut self, dirty: [bool; SECTORS], wheel: usize, w: &mut Wheel) {
        let ring = self.ring();
        self.revision = self.revision.wrapping_add(1).max(1);
        let mut total = Sector::default();
        self.distribution = Distribution::default();
        for (j, changed) in dirty.into_iter().enumerate() {
            if changed {
                self.sector_revision[j] = self.revision;
                let block = &mut self.sectors[j];
                *block = Sector::default();
                let start = j * PER_SECTOR;
                for (k, c) in self.cells[start..start + PER_SECTOR].iter_mut().enumerate() {
                    c.refresh(self.bulk, block, k + start, ring.area);
                }
            }
            let s = self.sectors[j];
            total.add(s);
            for (m, a) in s.phases() {
                if m > 0. {
                    self.distribution.add_mass(m, ring.arm(&a, m));
                }
            }
        }
        let (h, f) = self.kind.tread();
        w.coverage = (total.filled / (N as f64 * ring.area * h * f)).clamp(0., 1.);
        w.coating_kg = total.mass();
        w.cargo = total.cargo(wheel);
    }
}

// Exchange uses the actual changing inertia, including centrifugal
// imbalance. A freely detached sector is already co-moving, so it must
// leave the velocity of the remaining wheel unchanged.
#[derive(Default)]
struct Flux {
    linear: Vec3,
    moment: Vec3,
    move_mass: Vec3,
}
impl Flux {
    fn record(&mut self, w: &Wheel, p: &Cargo, sign: f64) {
        let dm = sign * (p.mineral_kg.iter().sum::<f64>() + p.snow_kg);
        let relative = scale(sub(p.velocity, w.velocity), dm);
        let arm = sub(p.point, w.position);
        self.linear = add(self.linear, relative);
        self.moment = add(self.moment, cross(arm, relative));
        self.move_mass = add(self.move_mass, scale(arm, dm));
    }
    fn finish(&mut self, w: &Wheel, body_rate: Vec3, delta: Distribution) {
        let axis = rotate(w.orientation, X);
        let rotation = add(body_rate, scale(axis, w.omega - dot(axis, body_rate)));
        let delta = delta.world(w);
        self.linear = sub(self.linear, cross(rotation, delta.first));
        self.moment = sub(self.moment, delta.moment(rotation));
        self.move_mass = sub(self.move_mass, delta.first);
    }
}

fn transport<const W: usize>(v: &mut Vehicle, changes: [Flux; W]) {
    // A ground transfer maps the pressure witness to bins across the
    // patch. Translate the new mass centre by that first-moment difference.
    let offset = changes.iter().fold([0.; 3], |a, t| add(a, t.move_mass));
    let shift = scale(offset, 1. / v.mass());
    let p = changes.iter().fold(v.momenta().0, |a, t| add(a, t.linear));
    let cm = scale(p, 1. / v.mass());
    let mut row = Row::<W>::ZERO;
    for (i, t) in changes.into_iter().enumerate() {
        let w = &v.wheels[i];
        let torque = add(t.moment, cross(t.move_mass, sub(w.velocity, cm)));
        let delta = hub_row(
            i,
            w,
            inverse(v.orientation, t.linear),
            inverse(v.orientation, torque),
        );
        row.take(1., &delta);
    }
    v.position = add(v.position, shift);
    let mut motion = Motion::from_body(v);
    motion.impulse(&row);
    motion.stop_limits(v, v.travels());
    motion.store(v);
}

// A wetting sphere against neutral rubber has pull pi*gamma*D. Divide
// by pi*D^2/4. The meniscus occupancy envelope is an assumption between
// the dry and submerged limits. Pore saturation is a volume fraction.
fn bridge_pa(diameter: f64, sat: f64) -> f64 {
    ratio(4. * 0.072, diameter) * (4. * sat * (1. - sat))
}
fn bond_pa(f: [f64; 4], rho: [f64; 4], wet: f64, gravel: f64) -> f64 {
    let sat = wet.clamp(0., 1.);
    if sat == 0. {
        return 0.;
    }
    let coarse = f[0] * bridge_pa(gravel, sat) + f[1] * bridge_pa(SAND, sat);
    let fines = f[2] + f[3];
    if fines == 0. {
        return coarse;
    }
    let dry = f[2] * rho[2] + f[3] * rho[3];
    if dry <= 0. {
        return coarse;
    }
    let water = sat * 1000. * (fines / dry - 1. / SOLID_DENSITY).max(0.);
    coarse + fines * adhesion::fines_pa(f[3] * rho[3] / dry, water)
}

// Reject constituents that cannot even hold one grain at the bottom.
// A grain embedded in cohesive paste can use its matrix stress. Removed
// classes remain on the ground. Surviving classes retain their original
// share of the donor volume, even if only the wet fines can travel.
fn attachable(
    mut f: [f64; 4],
    rho: [f64; 4],
    wet: f64,
    gravel: f64,
    demand: f64,
    height: f64,
) -> ([f64; 4], f64) {
    if gravel > height + FILM {
        f[0] = 0.;
    }
    let mut share = f.iter().sum::<f64>();
    for (i, d) in [gravel, SAND, FINES].into_iter().enumerate() {
        if share <= 0. {
            break;
        }
        if f[i] == 0. && (i != 2 || f[3] == 0.) {
            continue;
        }
        let traction = bond_pa(f, rho, wet, gravel) / share;
        if traction < demand * (2. / 3.) * SOLID_DENSITY * d {
            f[i] = 0.;
            if i == 2 {
                f[3] = 0.;
            }
            share = f.iter().sum();
        }
    }
    let force = bond_pa(f, rho, wet, gravel);
    (f, force)
}
fn snow_bond_pa(density: f64) -> f64 {
    // Packed snow can be caught between blocks. A grain-neck scale
    // capillary estimate is provisional pending frost pull-off tests.
    2. * 0.072 / 0.0005 * (density / MECHANICAL_SNOW_DENSITY).clamp(0., 1.)
}
fn bond(sector: Sector, rho: [f64; 4]) -> f64 {
    let v = std::array::from_fn(|i| ratio(sector.kg[i], rho[i]));
    let vol = v.iter().sum::<f64>() + sector.snow_volume;
    if vol == 0. {
        return 0.;
    }
    let c = sector.cargo(0);
    bond_pa(
        v.map(|x| x / vol),
        rho,
        c.moisture,
        ratio(sector.gravel_width_mass, sector.kg[0]),
    ) + sector.snow_volume / vol * snow_bond_pa(c.snow_density)
}
/// What one band of a tread got in a step, on its way to the cells.
struct Load {
    band: usize,
    /// First row, and the width of the gravel.
    start: isize,
    gravel: f64,
    /// How much there is room for in all its cells, and where in [`Loads`] it says how
    /// much in each of them and what came.
    available: f64,
    plan: Range<usize>,
    accepts: Range<usize>,
}
/// What all bands of a tread got.
#[derive(Default)]
struct Loads {
    bands: Vec<Load>,
    plans: Vec<f64>,
    accepts: Vec<Cargo>,
    /// Of the minerals.
    density: [f64; 4],
}
impl Loads {
    fn fill(&self, grid: &mut Tread, dirty: &mut [bool; SECTORS]) {
        if self.density.iter().all(|d| *d > 0.) {
            grid.bulk = self.density;
        }
        for load in &self.bands {
            for (n, row) in self.plans[load.plan.clone()]
                .as_chunks::<BAND>()
                .0
                .iter()
                .enumerate()
            {
                let j = (load.start + n as isize).rem_euclid(AROUND as isize) as usize;
                for (a, part) in row.iter().enumerate().filter(|(_, part)| **part > 0.) {
                    let k = j * ACROSS + load.band * BAND + a;
                    for accepted in &self.accepts[load.accepts.clone()] {
                        grid.cells[k].accept(accepted, part / load.available, load.gravel);
                    }
                    dirty[k / PER_SECTOR] = true;
                }
            }
        }
    }
}
struct Passage {
    wheel: usize,
    tyre: TyreKind,
    size: Tyre,
    dt: f64,
    axle: Vec3,
    body_rate: Vec3,
    phase: f64,
    half: f64,
    turns: f64,
    rate: f64,
    contact: bool,
}
impl Passage {
    fn new(v: &Vehicle, i: usize, dt: f64) -> Self {
        let w = &v.wheels[i];
        let size = w.mount.tyre;
        let axle = rotate(v.orientation, w.local_axle());
        let rate = w.omega - dot(axle, v.angular_velocity);
        let arm = inverse(w.orientation, sub(w.point, w.position));
        let phase = (-arm[2]).atan2(-arm[1]);
        let half = (w.length * 0.5 / size.radius).clamp(0., 1.).asin();
        // A tyre that lies on its side does not touch with its tread.
        let on_tread = arm[1].hypot(arm[2]) > 0.386 * size.radius;
        let contact = w.grounded && w.pressure > 0. && half > 0. && on_tread;
        let turns = if contact {
            rate.abs() * dt / (2. * half)
        } else {
            0.
        };
        Self {
            wheel: v.first + i,
            tyre: v.tyre,
            size,
            dt,
            axle,
            body_rate: v.angular_velocity,
            phase,
            half,
            turns,
            rate,
            contact,
        }
    }
    /// What the ground lets go to the tread, band by band.
    fn pickup(&self, w: &Wheel, grid: &Tread, g: &mut impl Road, flux: &mut Flux) -> Loads {
        let mut loads = Loads::default();
        if !self.contact {
            return loads;
        }
        let Tyre {
            radius,
            width,
            stiffness,
            ..
        } = self.size;
        let area = grid.bin_area();
        let density = g.mineral_density();
        loads.density = density;
        let lateral = unit_or(
            sub(self.axle, scale(w.normal, dot(w.normal, self.axle))),
            self.axle,
        );
        let forward = cross(lateral, w.normal);
        // Lugs fill all along the contact. From below the axle alone they would
        // dig a groove there, and a standing tyre sinks into it and fills them more.
        let parts = (w.length / (width / BANDS as f64)).ceil().max(1.) as usize;
        let span = self.half / DTHETA;
        let start = (self.phase / DTHETA - span).floor() as isize;
        let end = (self.phase / DTHETA + span).ceil() as isize;
        let contact_rate = (-dot(w.velocity, w.normal)).max(0.) * self.dt;
        let demand = g.gravity() + radius * w.omega.powi(2);
        let h = self.tyre.tread().0;
        for i in 0..BANDS {
            let x = width * ((i as f64 + 0.5) / BANDS as f64 - 0.5);
            let point = add(w.point, scale(lateral, x));
            let surface = g.sample(point[0], point[2]);
            let snow = surface.snow_depth > 0.0001;
            let mut request = Cargo {
                wheel: self.wheel,
                point,
                take: true,
                ..Default::default()
            };
            let mut gravel = 0.;
            let (traction, depth) = if snow {
                if !(0.0..MECHANICAL_SNOW_DENSITY).contains(&surface.snow_density)
                    || surface.snow_density == 0.
                {
                    continue;
                }
                request.snow_kg = surface.snow_density;
                (snow_bond_pa(surface.snow_density), surface.snow_depth)
            } else {
                if surface.soil_depth <= 0. || surface.moisture <= 0. {
                    continue;
                }
                let Some(f) = g.mineral_fractions(point[0], point[2]) else {
                    continue;
                };
                if f[0] > 0. {
                    gravel = g.gravel_d50(point[0], point[2]);
                    if !(gravel.is_finite() && gravel > 0.) {
                        gravel = DEFAULT_GRAVEL_D50;
                    }
                }
                let (f, pull) = attachable(f, density, surface.moisture, gravel, demand, h);
                request.mineral_kg = std::array::from_fn(|k| f[k] * density[k]);
                (pull, surface.soil_depth)
            };
            if traction <= 0. {
                continue;
            }
            // Attachment competes with weight over the local layer and
            // compression is bounded by the applied pressure. Integrate
            // passage and radial closure over time, independent of tick rate.
            let rho = request.snow_kg + request.mineral_kg.iter().sum::<f64>();
            // The tyre must accelerate an incoming layer with it even
            // before the nearest release sector has cleared the contact.
            // Do not take more than the layer can carry at the bottom.
            let pull_limit = traction / (rho * demand);
            let load_limit = w.normal_load / stiffness;
            let probability = traction / (traction + rho * g.gravity() * h) * w.pressure
                / (w.pressure + traction);
            let dose = probability * (self.turns + contact_rate / h);
            if dose <= 0. {
                continue;
            }
            // At the two patch boundaries only part of a bin enters the
            // force footprint during a step.
            let mut available = 0.;
            let (cells, first) = ((end - start) as usize * BAND, loads.plans.len());
            if first == 0 {
                loads.bands.reserve(BANDS);
                loads.plans.reserve(BANDS * cells);
                loads.accepts.reserve(BANDS * parts);
            }
            loads.plans.resize(first + cells, 0.);
            let plan = &mut loads.plans[first..];
            for r in start..end {
                let theta = (r as f64 + 0.5) * DTHETA - self.phase;
                let overlap = ((self.half - theta.abs()) / DTHETA + 0.5).clamp(0., 1.);
                let fill = -(-dose * overlap).exp_m1();
                let j = r.rem_euclid(AROUND as isize) as usize;
                for a in 0..BAND {
                    let cell = &grid.cells[j * ACROSS + i * BAND + a];
                    let limit = (cell.recess_m as f64 + FILM)
                        .min(pull_limit)
                        .min(load_limit);
                    let room = (limit - cell.depth_m as f64).clamp(0., depth);
                    let proposed = room * fill * area;
                    plan[(r - start) as usize * BAND + a] = proposed;
                    available += proposed;
                }
            }
            if available <= 0. {
                loads.plans.truncate(first);
                continue;
            }
            let share = available / parts as f64;
            for kg in &mut request.mineral_kg {
                *kg *= share;
            }
            request.snow_kg *= share;
            let came = loads.accepts.len();
            for n in 0..parts {
                let along = w.length * ((n as f64 + 0.5) / parts as f64 - 0.5);
                request.point = add(point, scale(forward, along));
                let accepted = g.exchange(request);
                if accepted.mineral_kg == [0.; 4] && accepted.snow_kg == 0. {
                    continue;
                }
                flux.record(w, &accepted, 1.);
                loads.accepts.push(accepted);
            }
            if loads.accepts.len() == came {
                loads.plans.truncate(first);
                continue;
            }
            let (plan, accepts) = (first..first + cells, came..loads.accepts.len());
            loads.bands.push(Load {
                band: i,
                start,
                gravel,
                available,
                plan,
                accepts,
            });
        }
        loads
    }
    fn release(
        &self,
        w: &Wheel,
        t: &mut Tread,
        g: &mut impl Road,
        flux: &mut Flux,
        dirty: &mut [bool; SECTORS],
    ) {
        let ring = t.ring();
        let Ring { radius, width, .. } = ring;
        for (j, s) in t.sectors.iter().copied().enumerate() {
            let mass = s.mass();
            if mass <= 0. {
                continue;
            }
            // Pull-off is decided for the whole bonded lug. Retain that
            // stress on both packets, while using the area actually occupied
            // by each constituent to compute its available thickness.
            let theta = (s.minerals.row + s.ice.row) / mass * DTHETA;
            let (sn, cs) = theta.sin_cos();
            let mean_radial = rotate(w.orientation, [0., -cs, -sn]);
            let radial = w.omega.powi(2) * radius
                + if w.grounded {
                    g.gravity() * dot(mean_radial, DOWN)
                } else {
                    0.
                };
            let demand = radial * mass;
            let mut paid = Cargo::default();
            for (phase, (phase_mass, area)) in s.phases().into_iter().enumerate() {
                if phase_mass <= 0. {
                    continue;
                }
                let theta = area.row / phase_mass * DTHETA;
                let (sn, cs) = theta.sin_cos();
                let dir = rotate(w.orientation, [0., -cs, -sn]);
                let arm = add(
                    scale(dir, radius),
                    scale(
                        self.axle,
                        (area.col / phase_mass / ACROSS as f64 - 0.5) * width,
                    ),
                );
                let mut packet = s.cargo(self.wheel);
                if phase == 0 {
                    packet.snow_kg = 0.;
                    packet.snow_density = 0.;
                    packet.snow_temperature = 0.;
                } else {
                    packet.mineral_kg = [0.; 4];
                    packet.moisture = 0.;
                }
                // The attachment centre is the mass point used in the inertia
                // tensor. Advect its full momentum to the receiving bed, which
                // then absorbs the normal component for a direct smear.
                let rotation = add(self.body_rate, scale(self.axle, self.rate));
                packet.point = add(w.position, arm);
                packet.velocity = add(w.velocity, cross(rotation, arm));
                let arc = (theta - self.phase).rem_euclid(TAU);
                let contact = self.contact && arc.min(TAU - arc) < self.half;
                let share = if contact {
                    let [round, bead] = w.mount.tyre.rim;
                    let rim = round[0] + bead[0];
                    // Flex at each entry and exit strains the lug root. Press
                    // dislodged material into the bed, including on pavement.
                    let strain = w.deflection / (radius - rim);
                    let bed = g.sample(w.point[0], w.point[2]);
                    if bed.soil_depth > 0. && bed.moisture > 0. || bed.snow_depth > 0.0001 {
                        continue;
                    }
                    let flex = 2. * strain * self.turns;
                    if flex <= 0. {
                        continue;
                    }
                    packet.contact = true;
                    let released = -(-flex).exp_m1();
                    if 1. - released == 1. {
                        // The donor cannot represent a decrement this small.
                        continue;
                    }
                    // Close out the last representable grains on the receiving
                    // bed when the next share would be below normal precision.
                    if phase_mass * released < f64::MIN_POSITIVE {
                        1.
                    } else {
                        released
                    }
                } else {
                    // In free fall the gravitational and frame accelerations
                    // cancel. On a loaded wheel the bottom releases first.
                    // Releasing by the centre alone lets the same lug
                    // refill and shed once per step as its trailing edge
                    // rolls out. Wait for the last occupied bin to clear.
                    if self.contact && area.touches(self.phase, self.half) {
                        continue;
                    }
                    if radial <= 0. || demand <= bond(s, t.bulk) * s.area {
                        continue;
                    }
                    packet.source_omega = w.omega;
                    packet.source_radius = radius;
                    packet.source_axle = self.axle;
                    packet.source_tangent = cross(self.axle, dir);
                    packet.source_extent = ring.extent(&area);
                    packet.source_acceleration = radial;
                    packet.source_area = area.area;
                    packet.source_stress_pa = ratio(demand, s.area);
                    // Cohesive pull-off is a loss of the bond. Continuously
                    // shaving the excess force instead would emit another
                    // infinitesimal parcel at each increase in angular speed.
                    1.
                };
                if share <= 0. {
                    continue;
                }
                for kg in &mut packet.mineral_kg {
                    *kg *= share;
                }
                packet.snow_kg *= share;
                let accepted = g.exchange(packet);
                flux.record(w, &accepted, -1.);
                if phase == 0 {
                    paid.mineral_kg = accepted.mineral_kg;
                } else {
                    paid.snow_kg = accepted.snow_kg;
                }
            }
            if paid.mineral_kg == [0.; 4] && paid.snow_kg == 0. {
                continue;
            }
            let keep: [f64; 4] =
                std::array::from_fn(|k| 1. - ratio(paid.mineral_kg[k], s.kg[k]).clamp(0., 1.));
            let snow = 1. - ratio(paid.snow_kg, s.snow).clamp(0., 1.);
            for c in &mut t.cells[j * PER_SECTOR..(j + 1) * PER_SECTOR] {
                for (m, f) in c.mineral_kg.iter_mut().zip(keep) {
                    *m *= f;
                }
                c.snow_kg *= snow;
            }
            dirty[j] = true;
        }
    }
}

impl Vehicle {
    pub(in crate::rigid) fn exchange_stock<const W: usize>(&mut self, g: &mut impl Road, h: f64) {
        if self.coated {
            return;
        }
        // The ground gives and takes for one wheel after the other. Then each tread
        // puts its own in order.
        let gone: [_; W] = std::array::from_fn(|i| self.trade(i, g, h));
        if gone.iter().all(Trade::is_nothing) {
            return;
        }
        let (body_rate, first) = (self.angular_velocity, self.first);
        let slots = self.treads.iter_mut().zip(&self.moulds);
        let mut wheels = self.wheels.iter_mut().zip(slots).zip(gone).map(Some);
        let wheels: [_; W] = std::array::from_fn(|_| Mutex::new(wheels.next().flatten()));
        let changes: [_; W] = g.wheels(|_, i| {
            let mut wheel = wheels[i].lock().unwrap_or_else(PoisonError::into_inner);
            let ((w, (slots, mould)), gone) = wheel.take()?;
            gone.settle(first + i, w, slots, mould, body_rate)
        });
        drop(wheels);
        if changes.iter().any(Option::is_some) {
            transport(self, changes.map(Option::unwrap_or_default));
        }
    }
    /// All that one wheel leaves on the ground and takes from it.
    fn trade(&mut self, i: usize, g: &mut impl Road, h: f64) -> Trade {
        let pass = Passage::new(self, i, h);
        let w = &self.wheels[i];
        let clean = self.moulds[i].clean(self.tyre, w.right());
        let slots = &mut self.treads[i];
        let (mut change, mut dirty) = (Flux::default(), [false; SECTORS]);
        if let Some(t) = slots {
            if t.kind != self.tyre {
                for (c, b) in t.cells.iter_mut().zip(&clean.cells) {
                    c.recess_m = b.recess_m;
                }
                t.kind = self.tyre;
                dirty.fill(true);
            }
            pass.release(w, t, g, &mut change, &mut dirty);
        }
        let loads = pass.pickup(w, slots.as_deref().unwrap_or(clean), g, &mut change);
        Trade {
            tyre: self.tyre,
            change,
            dirty,
            loads,
        }
    }
}

struct Trade {
    tyre: TyreKind,
    change: Flux,
    dirty: [bool; SECTORS],
    loads: Loads,
}
impl Trade {
    fn is_nothing(&self) -> bool {
        self.loads.bands.is_empty() && !self.dirty.contains(&true)
    }
    /// Put the loads in the cells and add up what sticks to the wheel now. None if
    /// nothing has changed there.
    fn settle(
        mut self,
        number: usize,
        w: &mut Wheel,
        slots: &mut Option<Box<Tread>>,
        mould: &Mould,
        body_rate: Vec3,
    ) -> Option<Flux> {
        if !self.loads.bands.is_empty() {
            let clean = || Box::new(mould.clean(self.tyre, w.right()).clone());
            let grid = slots.get_or_insert_with(clean);
            self.loads.fill(grid, &mut self.dirty);
        }
        if !self.dirty.contains(&true) {
            return None;
        }
        let t = slots.as_mut()?;
        let old = t.distribution;
        t.rebuild(self.dirty, number, w);
        self.change
            .finish(w, body_rate, t.distribution.difference(old));
        Some(self.change)
    }
}

#[cfg(test)]
#[path = "stock_test.rs"]
mod tests;
