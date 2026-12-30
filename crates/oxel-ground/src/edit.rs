//! Explicit local external sources. Tools never act through the camera mesh.
//!
//! External volume accounting (`Diagnostics::edit_water_m3`, `edit_minerals_m3`,
//! `edit_rock_m3`) records exact net additions (negative for removals) in
//! `O(touched cells)` time:
//! - `edit_water_m3`: free surface water, solid snow SWE, retained snow liquid,
//!   and soil pore water (m³ water equivalent).
//! - `edit_minerals_m3`: loose-equivalent bed minerals plus suspended sediment
//!   (m³, gravel/sand/dirt/mud). Internal transfers (`Grade` between cells and
//!   `Blast` from bed into `Debris`) count each parcel once and contribute zero
//!   net external mineral volume.
//! - `edit_rock_m3`: physical rigid-bed (`layer.bed`) volume changes (m³),
//!   isolated from loose mineral, snow and water exchanges.
//!
//! Fate of existing stocks during paving (`Material::Asphalt`):
//! - Paving places physical asphalt on top of the current mineral surface
//!   (`layer.bed = old_layer_height + height`), seals/removes any active loose
//!   granular mantle, its pore water, and any overlying snowpack so no active
//!   granular or snow layer remains above the pavement, and sets continuous hard
//!   pavement backing (`asphalt = 1`, `substrate = [1, 0]`). Removed loose soil
//!   and snow/pore water are debited from `edit_minerals_m3` and `edit_water_m3`;
//!   the full rigid-bed rise is credited to `edit_rock_m3`. Surface water (with
//!   its momentum and suspended sediment) stays above the raised bed to drain.
//! - Subsequently placing or grading loose minerals onto pavement clears
//!   `asphalt = 0` so contact engages the granular cover while preserving
//!   `substrate = [1, 0]` for hard pavement backing underneath thin layers.
mod clod;
pub use clod::Clod;
use oxel_systems::GRAVITY;

use crate::{
    Brush, CELL, Diagnostics, Location, Material, Tool,
    atlas::{
        Atlas, Key, add,
        leaf::{Split, Spot},
    },
    contact::Coupling,
    ground::GroundCell,
};
use oxel_soil::{BULK_DENSITY, Layer, TreadRelease, snow::Snow, throw_of_dice};
use std::{collections::BTreeSet, f64::consts::PI};

#[derive(Clone, Copy)]
struct Stocks {
    water: f64,
    snow_swe: f64,
    snow_liquid: f64,
    pore_water: f64,
    soil: [f64; 4],
    suspended: [f64; 12],
    bed: f64,
}

impl Stocks {
    #[inline]
    fn of(s: &GroundCell) -> Self {
        let mut suspended = [0.; 12];
        suspended.copy_from_slice(&s.env.water.cargo[4..16]);
        Self {
            water: s.env.water.depth,
            snow_swe: s.env.snow_swe,
            snow_liquid: s.env.snow_liquid,
            pore_water: s.env.pore_water,
            soil: s.layer.soil,
            suspended,
            bed: s.layer.bed,
        }
    }

    #[inline]
    fn record_delta(before: Self, after: Self, area: f64, trace: &mut Diagnostics) {
        trace.edit_water_m3 += ((after.water - before.water)
            + (after.snow_swe - before.snow_swe)
            + (after.snow_liquid - before.snow_liquid)
            + (after.pore_water - before.pore_water))
            * area;
        for j in 0..4 {
            let k = 3 * j;
            let dsusp = (after.suspended[k] - before.suspended[k])
                + (after.suspended[k + 1] - before.suspended[k + 1])
                + (after.suspended[k + 2] - before.suspended[k + 2]);
            trace.edit_minerals_m3[j] += ((after.soil[j] - before.soil[j]) + dsusp) * area;
        }
        trace.edit_rock_m3 += (after.bed - before.bed) * area;
    }
}

#[inline]
fn add_rest_water(s: &mut GroundCell, depth: f64, wet: &mut bool) {
    if depth <= 0. {
        return;
    }
    let w = &mut s.env.water;
    let old = w.depth;
    w.depth += depth;
    if w.depth > 0. {
        w.vx *= old / w.depth;
        w.vz *= old / w.depth;
        *wet = true;
    }
}

#[inline]
pub(crate) fn expel_excess_pores(s: &mut GroundCell, wet: &mut bool) {
    s.sync();
    let cap = s.env.pore_capacity();
    if s.env.pore_water > cap {
        let out = s.env.pore_water - cap;
        s.env.pore_water = cap;
        (s.env.soak, s.env.front) = (0., 0.);
        add_rest_water(s, out, wet);
    }
}

#[inline]
fn clear_snow(s: &mut GroundCell) {
    s.env.snow_depth = 0.;
    s.env.snow_swe = 0.;
    s.env.snow_liquid = 0.;
    s.env.snow_temp_c = 0.;
    s.env.snow_velocity = [0.; 2];
    s.env.snow_pressed_m = 0.;
    s.env.snow_bond = 0.;
    s.env.snow_grain_m = 0.;
    s.env.snow_rested_s = 0.;
    s.snow_drift = [0.; 2];
}

/// Soil of a moisture comes to lie on a column. The old surface is inside now,
/// so the two mix in how damp the column is. Its water lies deeper than before.
fn bury(s: &mut GroundCell, added: [f64; 4], moisture: f64) {
    let (old, new) = (s.layer.loose_depth(), added.iter().sum::<f64>());
    if old + new > 0. {
        s.env.damp += (moisture - s.env.damp) * new / (old + new);
    }
    if s.env.soak > 0. {
        s.env.front += new;
    }
}

/// What a cut took out of a column, per square metre.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Taken {
    /// Loose metres of each mineral.
    pub soil: [f64; 4],
    /// How wet that soil is.
    pub moisture: f64,
    /// Metres of water: from the pores, and as ice and liquid from the snow.
    pub pore_water: f64,
    pub snow_swe: f64,
    pub snow_liquid: f64,
    /// Of that snow, °C and m.
    pub snow_temperature: f64,
    pub snow_grain: f64,
    /// Metres that the surface went down.
    pub depth: f64,
}

impl GroundCell {
    /// Take the top off, snow first and then soil, down to a depth in metres or
    /// to the rock. The water in that soil goes along, and what lies deeper
    /// stays where it is.
    pub(crate) fn cut(&mut self, depth: f64) -> Taken {
        let mut taken = Taken::default();
        let snow = self.env.snow_depth.min(depth);
        if snow > 0. {
            let share = snow / self.env.snow_depth;
            taken.snow_swe = self.env.snow_swe * share;
            taken.snow_liquid = self.env.snow_liquid * share;
            taken.snow_temperature = self.env.snow_temp_c;
            taken.snow_grain = self.env.snow_grain_m;
            if share >= 1. {
                clear_snow(self);
            } else {
                taken.snow_swe = self.lift_snow(share);
                self.env.snow_liquid -= taken.snow_liquid;
            }
            taken.depth = snow;
        }
        self.cut_soil(depth - snow, taken)
    }
    /// Take soil alone, from under the snow if there is any.
    pub(crate) fn cut_soil(&mut self, depth: f64, mut taken: Taken) -> Taken {
        let h = self.layer.depth();
        let cut = depth.max(0.).min(h);
        if cut <= 0. {
            self.sync();
            return taken;
        }
        let share = cut / h;
        taken.depth += cut;
        taken.moisture = if cut > 0.05 {
            self.env.damp.max(self.env.wetted()[1])
        } else {
            self.layer.moisture
        };
        let [fresh, deep] = self.pores_above(cut);
        let e = &mut self.env;
        taken.pore_water = (fresh + deep).min(e.pore_water);
        e.pore_water -= taken.pore_water;
        e.soak = (e.soak - fresh).max(0.).min(e.pore_water);
        e.front = (e.front - cut).max(0.);
        taken.soil = self.layer.soil.map(|q| q * share);
        self.layer.soil = self.layer.soil.map(|q| q - q * share);
        self.layer.travel[1] -= cut;
        if share >= 1. || self.layer.loose_depth() == 0. {
            taken.pore_water += self.env.pore_water;
            self.dry_out();
            self.layer = Layer {
                bed: self.layer.bed,
                ..Layer::default()
            };
        } else {
            self.layer.loosen(cut);
            // What comes to light was as wet as the soil down there.
            self.sync();
            self.layer.moisture = self.profile().filled(0.05);
        }
        self.sync();
        taken
    }
    /// Put a share of the soil that a cut took down here, with the water in it.
    pub(crate) fn heap(&mut self, taken: &Taken, share: f64, moved: [f64; 2], wet: &mut bool) {
        let soil = taken.soil.map(|v| v * share);
        bury(self, soil, taken.moisture);
        let [x, y, z] = self.layer.travel;
        self.layer.deposit_moist(
            soil,
            1.,
            [0.; 2],
            [x + moved[0], y, z + moved[1]],
            taken.moisture,
        );
        self.env.pore_water += taken.pore_water * share;
        expel_excess_pores(self, wet);
        self.sync();
    }
    /// No soil is left to hold water.
    fn dry_out(&mut self) {
        (self.env.pore_water, self.env.soak, self.env.front) = (0., 0., 0.);
    }
}

fn place(
    s: &mut GroundCell,
    material: Material,
    height: f64,
    moisture: f64,
    now: f64,
    soil: &oxel_soil::SoilParams,
) {
    if height <= 0. {
        return;
    }
    match material {
        Material::Snow => {
            let added = height * 0.15;
            if added <= 0. {
                return;
            }
            let retained = s.env.snow_swe / (s.env.snow_swe + added);
            let pack0 = s.env.snow_swe + s.env.snow_liquid;
            let vel_scale = pack0 / (pack0 + added);
            s.env.snow_velocity = s.env.snow_velocity.map(|u| u * vel_scale);
            s.snow_drift = s.snow_drift.map(|d| d * retained);
            let depth = height;
            s.env.cover_with_params(
                &Snow {
                    swe: added,
                    depth,
                    ..Default::default()
                },
                now,
                &soil.snow_age,
                &soil.snow_bonds,
            );
        }
        Material::Asphalt => {
            let top = s.layer.height() + height;
            s.layer = Layer {
                bed: top,
                ..Layer::default()
            };
            s.dry_out();
            clear_snow(s);
            s.asphalt = 1.;
            (s.turf, s.crowns) = ([0.; 4], 0.);
            s.substrate = [1., 0.];
        }
        m => {
            let mut v = [0.; 4];
            v[m as usize - 1] = height;
            bury(s, v, moisture);
            s.layer
                .deposit_moist(v, 1., [0.; 2], s.layer.travel, moisture);
            s.asphalt = 0.;
            s.tear(height);
        }
    }
}

/// Area in a disk below a rectangular quadrant [0,x] × [0,z]. Signed
/// extension makes finite differences exact for all four quadrants.
fn sector(x: f64, z: f64, r: f64) -> f64 {
    let a = x.abs().min(r);
    let b = z.abs().min(r);
    let edge = a.min((r * r - b * b).max(0.).sqrt());
    let integral = |q: f64| 0.5 * (q * (r * r - q * q).max(0.).sqrt() + r * r * (q / r).asin());
    x.signum() * z.signum() * (b * edge + integral(a) - integral(edge))
}

oxel_systems::params! {
    /// Terrain brush refinement and blast cadence parameters.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct EditParams {
        /// Maximum brush radius that refines cells to fine leaves, m.
        pub fine_brush_m: f64 = 2., "fine brush radius" [0.25..=6.0, "m", 0.25];
        /// Interval between discrete blast shots, s.
        pub shot_s: f64 = 1. / 60., "blast shot interval" [0.004..=0.2, "s", 0.004];
    }
}

/// The cells that a tool reaches: address, place and share under it.
struct Reach {
    grid: Split,
    cells: Vec<(Key, f64, f64, f64)>,
    /// The sheets they lie in.
    sheets: BTreeSet<usize>,
}

impl Reach {
    fn spot(&self, map: &Atlas, k: Key) -> Spot {
        map.spot_in(self.grid, k)
            .expect("every tile in reach was loaded")
    }
    fn close(&self, map: &mut Atlas) {
        self.sheets.iter().for_each(|&t| map.close(t));
        map.hand_all_down();
    }
}

/// `solid` when the tool changes the shape of the ground and not just how
/// much water stands on it.
fn cells(map: &mut Atlas, at: Location, r: f64, solid: bool) -> Reach {
    let grid = if solid && r <= EditParams::default().fine_brush_m {
        map.split
    } else {
        Split(0)
    };
    map.serial += 1;
    map.edit(at, r + CELL);
    if grid.0 > 0 {
        map.refine(grid.under(at, [r + 0.5 * CELL; 2], [0., 1.]));
    }
    let (pitch, first) = (grid.pitch(), grid.at(at));
    let half = pitch / 2.;
    let n = (r / pitch).ceil() as i128 + 1;
    // A resident tile may straddle a wall. A deposit can start on either
    // side, but the footprint must stay on the same side as the tool.
    let walls = if grid.0 == 0 {
        map.site.walls()
    } else {
        map.site
            .corners()
            .map(|corners| corners.map(|p| grid.at(p)))
    };
    let inside = |k: Key| {
        walls.is_some_and(|[low, high]| {
            (0..2).all(|axis| (low[axis]..high[axis]).contains(&k[axis]))
        })
    };
    let from_inside = inside(first);
    let mut list = Vec::new();
    for z in -n..=n {
        for x in -n..=n {
            let k = add(first, x, z);
            if inside(k) != from_inside {
                continue;
            }
            let [dx, _, dz] = grid.centre(k).relative_to(at);
            if (dx.abs() - half).max(0.).hypot((dz.abs() - half).max(0.)) >= r {
                continue;
            }
            let area = if (dx.abs() + half).hypot(dz.abs() + half) <= r {
                pitch * pitch
            } else {
                sector(dx + half, dz + half, r) + sector(dx - half, dz - half, r)
                    - sector(dx - half, dz + half, r)
                    - sector(dx + half, dz - half, r)
            };
            let w = (area / (pitch * pitch)).clamp(0., 1.);
            if w > 0. {
                list.push((k, dx, dz, w));
            }
        }
    }
    let sheets = list
        .iter()
        .filter_map(|c| map.spot_in(grid, c.0))
        .map(|s| s.sheet)
        .collect();
    let reach = Reach {
        grid,
        cells: list,
        sheets,
    };
    for &t in &reach.sheets {
        if let Some(i) = t.checked_sub(map.patches.len()) {
            map.hand_down(i);
        }
    }
    reach
}

impl Coupling {
    pub fn release(&mut self, at: Location, r: f64, h: f64, m: Material) {
        if !(r > 0.
            && h > 0.
            && r.is_finite()
            && h.is_finite()
            && at.local.iter().all(|v| v.is_finite()))
        {
            return;
        }
        let at = at.translated([0., 0., 0.]);
        let reach = cells(&mut self.map, at, r, true);
        let (serial, now) = (self.map.serial, self.map.now);
        for &(k, _, _, w) in &reach.cells {
            let dh = w * h;
            if dh <= 0. {
                continue;
            }
            let Spot { sheet, cell: i } = reach.spot(&self.map, k);
            let tile = self.map.sheet_mut(sheet);
            let area = tile.area();
            let s = &mut tile.data[i];
            let before = Stocks::of(s);
            let thick = s.layer.depth();
            place(s, m, dh, 0., now, &self.soil);
            s.sync();
            let added = s.layer.depth() - thick;
            Stocks::record_delta(before, Stocks::of(s), area, &mut self.trace);
            tile.touch_cell(serial, i);
            if m == Material::Snow {
                tile.disturb_snow(i);
            } else {
                tile.disturb(i);
                tile.heap(i, added);
            }
        }
        reach.close(&mut self.map);
    }

    pub fn paint(&mut self, at: Location, b: Brush, dt: f64) -> [f64; 2] {
        let mut lofted = [0.; 2];
        if b.tool == Tool::Drive
            || !(dt > 0.
                && b.radius > 0.
                && b.strength > 0.
                && dt.is_finite()
                && b.radius.is_finite()
                && b.strength.is_finite()
                && at.local.iter().all(|v| v.is_finite()))
        {
            return lofted;
        }
        if b.tool != Tool::Blast {
            self.stroke(at, b, dt, &mut lofted);
            return lofted;
        }
        let shot_s = EditParams::default().shot_s;
        self.shots += dt / shot_s;
        while self.shots > 1. - 1e-9 {
            self.shots = (self.shots - 1.).max(0.);
            self.debris.emission_offset = (dt - self.shots * shot_s).max(0.);
            self.stroke(at, b, shot_s, &mut lofted);
        }
        self.debris.emission_offset = 0.;
        lofted
    }

    fn stroke(&mut self, at: Location, b: Brush, dt: f64, lofted: &mut [f64; 2]) {
        let moisture = if b.tool == Tool::PourSoil {
            if !b.moisture.is_finite() {
                return;
            }
            b.moisture.clamp(0., 1.)
        } else {
            0.
        };
        let at = at.translated([0., 0., 0.]);
        // Every lump of a blast flies by itself, so it takes larger ones.
        let reach = cells(
            &mut self.map,
            at,
            b.radius,
            !matches!(b.tool, Tool::PourWater | Tool::Blast),
        );
        if b.tool == Tool::Grade {
            self.grade(&reach, dt * b.strength);
            reach.close(&mut self.map);
            return;
        }
        let r = b.radius;
        let (serial, now) = (self.map.serial, self.map.now);
        for &(k, x, z, w) in &reach.cells {
            let d = x.hypot(z);
            let envelope = (1. - (d / (r + 0.5 * CELL)).powi(2)).max(0.);
            let dh = dt * w * b.strength * envelope;
            if dh <= 0. {
                continue;
            }
            let Spot { sheet, cell: i } = reach.spot(&self.map, k);
            let tile = self.map.sheet_mut(sheet);
            let area = tile.area();
            let origin = tile.point(i);
            let s = &mut tile.data[i];
            match b.tool {
                Tool::PourWater => {
                    // Added rain is at rest. No inherited momentum or sediment.
                    let before = Stocks::of(s);
                    add_rest_water(s, dh, &mut tile.wet);
                    s.sync();
                    Stocks::record_delta(before, Stocks::of(s), area, &mut self.trace);
                    tile.touch_cell(serial, i);
                }
                Tool::PourSoil => {
                    let before = Stocks::of(s);
                    let thick = s.layer.depth();
                    place(s, b.material, dh, moisture, now, &self.soil);
                    s.sync();
                    let added = s.layer.depth() - thick;
                    Stocks::record_delta(before, Stocks::of(s), area, &mut self.trace);
                    tile.touch_cell(serial, i);
                    if b.material == Material::Snow {
                        tile.disturb_snow(i);
                    } else {
                        tile.disturb(i);
                        tile.heap(i, added);
                    }
                }
                Tool::Excavate => {
                    let before = Stocks::of(s);
                    let snow = s.env.snow_depth.min(dh);
                    let rem = dh - snow;
                    let h = s.layer.depth();
                    let cut_soil = h.min(rem);
                    s.cut(dh);
                    s.tear(rem);
                    let stripped = rem > h && s.asphalt != 0.;
                    if stripped {
                        s.asphalt = 0.;
                    }
                    // The pit goes on into the rock. Fractured rock rips out
                    // at half the pace of soil, sound rock at a fifth.
                    let cut_rock = (rem - cut_soil) * (0.5 - 0.3 * s.substrate[0].clamp(0., 1.));
                    s.layer.bed -= cut_rock;
                    if snow > 0. || cut_soil > 0. || cut_rock > 0. || stripped {
                        s.sync();
                        Stocks::record_delta(before, Stocks::of(s), area, &mut self.trace);
                        tile.touch_cell(serial, i);
                        if snow > 0. {
                            tile.disturb_snow(i);
                        }
                        if cut_soil > 0. || cut_rock > 0. || stripped {
                            tile.disturb(i);
                        }
                    }
                }
                Tool::Blast => {
                    // Kinetic energy is from the external tool. Available loose
                    // volume and the ballistic pool both bound detachment.
                    // Detached volume moves into Debris (internal transfer, counted once).
                    let v = (dh * area).min(s.layer.loose_depth() * area);
                    let radius = (v * 0.75 / PI).cbrt();
                    let u = (2. * GRAVITY * b.strength * envelope).sqrt();
                    let a = d.max(0.5 * CELL);
                    // Ground gives way unevenly, so ejecta leave in rays
                    // and clumps and not as one sheet.
                    let seed = self.debris.number();
                    let [push, turn, lift] = [0, 1, 2].map(|k| 0.35 * throw_of_dice(seed, k));
                    let velocity = [
                        u * (x / a * (1. + push) - z / a * turn),
                        u * (1. + lift),
                        u * (z / a * (1. + push) + x / a * turn),
                    ];
                    let p = [0., s.env.water.bed + radius, 0.];
                    let water = crate::jets::water_of(s);
                    if let Some(g) = s.layer.detach(v, area, p, velocity) {
                        // Track the suspended fraction of what was detached.
                        // Debris remains the sole owner of the mineral mass.
                        if s.env.water.depth <= 0. && s.env.snow_swe <= 0. {
                            let fine = crate::debris::fines(water);
                            let kg = (0..4)
                                .map(|k| g.volumes[k] * BULK_DENSITY[k] * fine[k])
                                .sum::<f64>();
                            lofted[0] += kg;
                            lofted[1] += kg * g.velocity[1];
                        }
                        s.tear(v / area);
                        // The blast fades outward over the crater, which
                        // turns and stretches each lump at that rate.
                        let tread = TreadRelease {
                            omega: u / b.radius,
                            radius: b.radius,
                            extent: [CELL; 2],
                            axle: [z / a, 0., -x / a],
                            tangent: [0., 1., 0.],
                            stress_pa: 0.,
                        };
                        self.debris.blast(origin, g, tread, area, 0.25);
                        expel_excess_pores(s, &mut tile.wet);
                        tile.touch_cell(serial, i);
                        tile.disturb(i);
                    }
                }
                _ => unreachable!(),
            }
        }
        reach.close(&mut self.map);
    }

    // Pair high and low cells. Transfer loose volume, horizontal soil momentum,
    // moisture, and proportional pore water without creating a second source of
    // minerals when an underlying rock shelf limits a cut.
    fn grade(&mut self, reach: &Reach, max_change: f64) {
        if reach.cells.is_empty() || !(max_change > 0. && max_change.is_finite()) {
            return;
        }
        let serial = self.map.serial;
        let mut rows: Vec<_> = reach
            .cells
            .iter()
            .map(|&(k, _, _, w)| {
                let Spot { sheet: t, cell: i } = reach.spot(&self.map, k);
                let s = self.map.sheet(t).data[i];
                (t, i, s.env.water.bed, w, s.layer.depth())
            })
            .collect();
        rows.sort_by(|a, b| a.2.total_cmp(&b.2));
        let total_w: f64 = rows.iter().map(|v| v.3).sum();
        if total_w <= 0. || total_w.is_nan() {
            return;
        }
        let mean = rows.iter().map(|v| v.2 * v.3).sum::<f64>() / total_w;

        let mut demand = 0.;
        let mut last_receiver = None;
        for (idx, &(_, _, h, w, _)) in rows.iter().enumerate() {
            if h < mean {
                let d = (mean - h).min(max_change) * w;
                if d > 0. {
                    demand += d;
                    last_receiver = Some(idx);
                }
            }
        }
        let Some(last_receiver) = last_receiver else {
            return;
        };

        let mut pool = [0.; 4];
        let mut pore_pool = 0.;
        let mut mass_pool = 0.;
        let mut momentum_pool = [0.; 2];
        let mut moisture_pool = 0.;

        for &(t, i, h, w, depth) in &rows {
            if h <= mean || depth <= 0. {
                continue;
            }
            let cut = (h - mean).min(max_change).min(depth) * w;
            if cut <= 0. {
                continue;
            }
            let tile = self.map.sheet_mut(t);
            let s = &mut tile.data[i];
            let f = (cut / depth).clamp(0., 1.);
            let mut removed = [0.; 4];
            if f >= 1. {
                removed = s.layer.soil;
                let mass = s.layer.mass_per_area();
                mass_pool += mass;
                momentum_pool[0] += mass * s.layer.velocity[0];
                momentum_pool[1] += mass * s.layer.velocity[1];
                moisture_pool += mass * s.layer.moisture;
                s.layer = Layer {
                    bed: s.layer.bed,
                    ..Layer::default()
                };
                pore_pool += s.env.pore_water;
                s.dry_out();
            } else {
                for (j, q) in s.layer.soil.iter_mut().enumerate() {
                    let v = *q * f;
                    removed[j] = v;
                    *q -= v;
                }
                let mass = removed
                    .iter()
                    .zip(BULK_DENSITY)
                    .map(|(v, rho)| v * rho)
                    .sum::<f64>();
                mass_pool += mass;
                momentum_pool[0] += mass * s.layer.velocity[0];
                momentum_pool[1] += mass * s.layer.velocity[1];
                moisture_pool += mass * s.layer.moisture;
                s.layer.travel[1] -= cut;
                let dpore = s.env.pore_water * f;
                pore_pool += dpore;
                s.env.pore_water -= dpore;
                s.env.soak *= 1. - f;
                if s.layer.loose_depth() == 0. {
                    s.layer = Layer {
                        bed: s.layer.bed,
                        ..Layer::default()
                    };
                    pore_pool += s.env.pore_water;
                    s.dry_out();
                } else {
                    s.layer.loosen(cut);
                }
            }
            for (bin, v) in pool.iter_mut().zip(removed) {
                *bin += v;
            }
            s.tear(cut);
            expel_excess_pores(s, &mut tile.wet);
            tile.touch_cell(serial, i);
            tile.disturb(i);
        }
        if mass_pool <= 0. {
            return;
        }

        let vel_pool = [momentum_pool[0] / mass_pool, momentum_pool[1] / mass_pool];
        let moisture = (moisture_pool / mass_pool).clamp(0., 1.);
        let mut rem_soil = pool;
        let mut rem_pore = pore_pool;

        for (idx, &(t, i, h, w, _)) in rows.iter().enumerate() {
            if h >= mean {
                continue;
            }
            let d = (mean - h).min(max_change) * w;
            if d <= 0. {
                continue;
            }
            let (amt, dpore) = if idx == last_receiver {
                let a = rem_soil;
                let p = rem_pore;
                rem_soil = [0.; 4];
                rem_pore = 0.;
                (a, p)
            } else {
                let weight = d / demand;
                let mut a = [0.; 4];
                for j in 0..4 {
                    a[j] = (pool[j] * weight).min(rem_soil[j]);
                    rem_soil[j] -= a[j];
                }
                let p = (pore_pool * weight).min(rem_pore);
                rem_pore -= p;
                (a, p)
            };
            let tile = self.map.sheet_mut(t);
            let s = &mut tile.data[i];
            if amt.iter().any(|&v| v > 0.) {
                let was = s.layer.depth();
                s.layer
                    .deposit_moist(amt, 1., vel_pool, s.layer.travel, moisture);
                s.asphalt = 0.;
                s.tear(amt.iter().sum());
                let rose = s.layer.depth() - was;
                tile.rubble.breaks(i, s.layer.height(), rose);
            }
            if dpore > 0. {
                s.env.pore_water += dpore;
            }
            expel_excess_pores(s, &mut tile.wet);
            tile.touch_cell(serial, i);
            tile.disturb(i);
        }
        #[cfg(feature = "store")]
        self.map.note_grade(&reach.sheets);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::Scenario;

    #[test]
    fn deposits_stop_at_the_box_even_inside_a_resident_tile() {
        let mut w = crate::Domain::new_box(
            |_: [f64; 2]| crate::Column::default(),
            [[-2. * CELL; 2], [2. * CELL; 2]],
        );
        w.release_column(Location::ZERO, 1., 0.1, Material::Snow);
        let snow = |k| w.physics_cell(k).env.snow_depth;
        assert!((snow([-2, 1]) - 0.1).abs() < 1e-6);
        assert_eq!(snow([2, 0]), 0.);
        assert_eq!(snow([0, -3]), 0.);
        let added = 16. * CELL * CELL * 0.1 * 0.15;
        assert!((w.diagnostics().edit_water_m3 - added).abs() < 1e-9);
        // A second pour centred on the apron must leave the box alone.
        let outside = Location::new(2.5 * CELL, 0., 0.5 * CELL);
        w.release_column(outside, 1.5 * CELL, 0.2, Material::Snow);
        assert!((w.physics_cell([2, 0]).env.snow_depth - 0.2).abs() < 1e-6);
        assert!((w.physics_cell([1, 0]).env.snow_depth - 0.1).abs() < 1e-6);
    }

    /// A second of each tool does the same at any number of ticks, and a blast throws
    /// as many lumps.
    #[test]
    fn a_tool_works_by_the_second_and_not_by_the_tick() {
        let at = Location::new(2., 0., 2.);
        let works = |tool, ticks: u32| {
            let mut w = crate::divide::open(Scenario::ProvingGround, 42);
            let before = w.sample(at).height;
            let brush = Brush {
                tool,
                strength: 0.4,
                radius: 1.,
                ..Default::default()
            };
            for _ in 0..ticks {
                w.bed.paint(at, brush, 0.2 / f64::from(ticks));
            }
            let thrown: f64 = w.bed.debris.minerals().iter().sum();
            [
                w.sample(at).height - before,
                thrown,
                w.bed.debris.aloft.pieces as f64,
            ]
        };
        for tool in [Tool::Excavate, Tool::PourSoil, Tool::Blast] {
            let [usual, slow, fast] = [12, 3, 48].map(|n| works(tool, n));
            assert!(
                usual.iter().any(|v| v.abs() > 0.002),
                "{tool:?} did {usual:?}"
            );
            for other in [slow, fast] {
                for (a, b) in other.iter().zip(usual) {
                    assert!(
                        (a - b).abs() <= 1e-9 + 0.03 * b.abs(),
                        "{tool:?}: {other:?} against {usual:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn grade_conserves_soil_momentum_minerals_pore_water_and_clears_receiver_asphalt() {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        let at = Location::new(2.0, 0., 2.0);
        let r = 0.65;
        w.bed.map.split = Split(0);
        let list = cells(&mut w.bed.map, at, r, true).cells;
        assert!(list.len() >= 16);

        // Set up half high moving wet sand cells and half low bare-asphalt cells.
        let mut init_minerals = [0.; 4];
        let mut init_water = 0.;
        let mut init_momentum = [0.; 2];
        let mut init_bed = 0.;
        for (idx, &(k, _, _, _)) in list.iter().enumerate() {
            let (t, i) = w.bed.map.index(k).unwrap();
            let tile = &mut w.bed.map.patches[t];
            let area = tile.area();
            let s = &mut tile.data[i];
            *s = GroundCell::default();
            if idx % 2 == 0 {
                s.layer.bed = 1.0;
                s.layer.soil = [0.05, 0.45, 0.10, 0.0];
                s.layer.velocity = [0.8, -0.5];
                s.layer.moisture = 0.6;
                s.sync();
                s.env.pore_water = 0.5 * s.env.pore_capacity();
            } else {
                s.layer.bed = 1.0;
                s.asphalt = 1.;
                s.substrate = [1., 0.];
                s.sync();
            }
            let cell = *s;
            tile.touch(w.bed.map.serial);
            let m = cell.layer.mass_per_area() * area;
            init_momentum[0] += m * cell.layer.velocity[0];
            init_momentum[1] += m * cell.layer.velocity[1];
            for j in 0..4 {
                init_minerals[j] += cell.layer.soil[j] * area;
            }
            init_water += cell.env.water_equivalent() * area;
            init_bed += cell.layer.bed * area;
        }

        w.bed.paint(
            at,
            Brush {
                tool: Tool::Grade,
                radius: r,
                strength: 4.0,
                ..Default::default()
            },
            0.05,
        );

        let mut end_minerals = [0.; 4];
        let mut end_water = 0.;
        let mut end_momentum = [0.; 2];
        let mut end_bed = 0.;
        let mut covered_paved = 0usize;
        for (idx, &(k, _, _, _)) in list.iter().enumerate() {
            let (t, i) = w.bed.map.index(k).unwrap();
            let tile = &w.bed.map.patches[t];
            let area = tile.area();
            let s = &tile.data[i];
            assert!(
                s.env.pore_water <= s.env.pore_capacity() + 1e-14,
                "pore water exceeded capacity after Grade"
            );
            let m = s.layer.mass_per_area() * area;
            end_momentum[0] += m * s.layer.velocity[0];
            end_momentum[1] += m * s.layer.velocity[1];
            for j in 0..4 {
                end_minerals[j] += s.layer.soil[j] * area;
            }
            end_water += s.env.water_equivalent() * area;
            end_bed += s.layer.bed * area;
            if idx % 2 == 1 && s.layer.loose_depth() > 0. {
                assert_eq!(
                    s.asphalt, 0.,
                    "graded soil on asphalt must clear asphalt flag"
                );
                assert_eq!(
                    s.substrate,
                    [1., 0.],
                    "graded soil on asphalt must keep backing"
                );
                covered_paved += 1;
            }
        }
        assert!(covered_paved > 0);
        for j in 0..4 {
            assert!((end_minerals[j] - init_minerals[j]).abs() < 1e-13);
        }
        assert!((end_water - init_water).abs() < 1e-13);
        assert!((end_momentum[0] - init_momentum[0]).abs() < 1e-11);
        assert!((end_momentum[1] - init_momentum[1]).abs() < 1e-11);
        assert_eq!(end_bed, init_bed);
        assert_eq!(w.bed.trace.edit_water_m3, 0.);
        assert_eq!(w.bed.trace.edit_minerals_m3, [0.; 4]);
        assert_eq!(w.bed.trace.edit_rock_m3, 0.);
    }

    #[test]
    fn paving_and_excavate_preserve_turbid_water_momentum_and_track_all_reservoirs() {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        let at = Location::at_cell(5, 5).translated([CELL * 0.5, 0., CELL * 0.5]);
        w.bed.map.split = Split(0);
        let list = cells(&mut w.bed.map, at, 0.05, true).cells;
        assert_eq!(list.len(), 1);
        let (k, _, _, _) = list[0];
        let (t, i) = w.bed.map.index(k).unwrap();
        let area = w.bed.map.patches[t].area();
        {
            let tile = &mut w.bed.map.patches[t];
            let s = &mut tile.data[i];
            *s = GroundCell::default();
            s.layer.bed = 1.2;
            s.layer.soil = [0.04, 0.30, 0.06, 0.0];
            s.layer.compaction = 0.8;
            s.sync();
            s.env.pore_water = 0.05;
            s.env.snow_depth = 0.20;
            s.env.snow_swe = 0.03;
            s.env.snow_liquid = 0.004;
            s.env.snow_velocity = [0.6, -0.4];
            s.env.water.depth = 0.18;
            s.env.water.vx = 1.25;
            s.env.water.vz = -0.75;
            s.env.suspend(1, 0.012);
            s.sync();
            tile.wet = true;
            tile.touch(w.bed.map.serial);
        }
        let inv0 = w.inventory();
        let packed = w.bed.map.patches[t].data[i].layer.depth();
        let susp_before: f64 = w.bed.map.patches[t].data[i].env.water.cargo[7..10]
            .iter()
            .sum();

        // Pave over the cell: soil, pore_water and snow are sealed/removed;
        // surface water, its momentum and suspended sediment remain on top.
        w.bed.release(at, 0.05, 0.25, Material::Asphalt);
        let s = w.bed.map.patches[t].data[i];
        let lift = PI * 0.05 * 0.05 / area * 0.25;
        assert_eq!(s.asphalt, 1.);
        assert_eq!(s.substrate, [1., 0.]);
        assert_eq!(s.layer.soil, [0.; 4]);
        assert_eq!(s.env.pore_water, 0.);
        assert_eq!(s.env.snow_depth, 0.);
        assert_eq!(s.env.snow_swe, 0.);
        assert_eq!(s.env.snow_liquid, 0.);
        assert_eq!(s.env.snow_velocity, [0.; 2]);
        assert_eq!(s.env.water.depth, 0.18);
        assert_eq!(s.env.water.vx, 1.25);
        assert_eq!(s.env.water.vz, -0.75);
        let susp_after: f64 = s.env.water.cargo[7..10].iter().sum();
        assert_eq!(susp_after, susp_before);
        assert!((s.layer.bed - (1.2 + packed + lift)).abs() < 1e-14);
        assert!((w.bed.trace.edit_rock_m3 - (packed + lift) * area).abs() < 1e-14);
        assert!((w.bed.trace.edit_water_m3 + (0.05 + 0.03 + 0.004) * area).abs() < 1e-14);
        let inv1 = w.inventory();
        assert!(
            ((inv1.water_equivalent_m3() - inv0.water_equivalent_m3()) - w.bed.trace.edit_water_m3)
                .abs()
                < 1e-14
        );
        for j in 0..4 {
            assert!(
                ((inv1.minerals_m3[j] - inv0.minerals_m3[j]) - w.bed.trace.edit_minerals_m3[j])
                    .abs()
                    < 1e-14
            );
        }

        // Partial snow excavation over bare asphalt must keep asphalt intact until cut reaches bed.
        w.bed.release(at, 0.05, 0.40, Material::Snow);
        let swe_a = w.bed.map.patches[t].data[i].env.snow_swe;
        w.bed.map.patches[t].data[i].env.snow_velocity = [0.5, -0.25];
        w.bed.release(at, 0.05, 0.40, Material::Snow);
        let swe_b = w.bed.map.patches[t].data[i].env.snow_swe;
        let vel_b = w.bed.map.patches[t].data[i].env.snow_velocity;
        assert!((swe_b * vel_b[0] - swe_a * 0.5).abs() < 1e-14);
        assert!((swe_b * vel_b[1] - swe_a * -0.25).abs() < 1e-14);
        let snow_before = w.bed.map.patches[t].data[i].env.snow_depth;
        assert!(snow_before > 0.05);
        w.bed.paint(
            at,
            Brush {
                tool: Tool::Excavate,
                radius: 0.05,
                strength: 0.2,
                ..Default::default()
            },
            0.05,
        );
        assert_eq!(
            w.bed.map.patches[t].data[i].asphalt, 1.,
            "partial snow cut must not strip asphalt beneath remaining snow"
        );
        // Excavating deeper than the remaining snow strips the bare asphalt flag.
        w.bed.paint(
            at,
            Brush {
                tool: Tool::Excavate,
                radius: 0.05,
                strength: 50.0,
                ..Default::default()
            },
            0.05,
        );
        assert_eq!(w.bed.map.patches[t].data[i].asphalt, 0.);
        assert_eq!(w.bed.map.patches[t].data[i].env.snow_depth, 0.);
        assert_eq!(w.bed.map.patches[t].data[i].env.water.depth, 0.18);
        let inv2 = w.inventory();
        assert!(
            ((inv2.water_equivalent_m3() - inv0.water_equivalent_m3()) - w.bed.trace.edit_water_m3)
                .abs()
                < 1e-14
        );
        for j in 0..4 {
            assert!(
                ((inv2.minerals_m3[j] - inv0.minerals_m3[j]) - w.bed.trace.edit_minerals_m3[j])
                    .abs()
                    < 1e-14
            );
        }
    }
}
