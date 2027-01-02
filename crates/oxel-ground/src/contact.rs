//! Rigid-body exchange with the same mineral and liquid columns used by
//! the finite-volume solver. Positions presented to the rig are frame-local.
mod coarse;
mod dry;
pub(crate) mod wave;

use crate::{
    CELL, Diagnostics, Location, Material, TerrainSample,
    atlas::{
        Atlas, CellMask, Key, add,
        leaf::{Split, Spot},
    },
    debris::Debris,
    ground::GroundCell,
    murk::Murk,
    pressure::{self, owner},
};
use oxel_hydro::{self as water, Column, Sheet, SplashDomain, Spray, WaterDomain, WheelMemory};
use oxel_soil::{
    Layer, Load, Strength,
    snow::{Press, Snow},
};
use oxel_systems::{
    Body, Field, Froth, GRAVITY, Push, Time,
    ground::{self, Contact, Ground, Immersion, Reaction},
    params::unit,
    skin::Skin,
};
use oxel_vehicle::{self as rig, Road, Rolling, Tread};
use std::collections::BTreeMap;

/// Remoulded saturated-mud depth after shearing by `ds` (m) over shear
/// deformation modulus `scale` (m), approaching `target` (m) from `was` (m).
/// Zero shearing returns `was` unchanged; splitting `ds` across substeps yields
/// the same depth analytically.
#[inline]
fn remould_depth(was: f64, target: f64, ds: f64, scale: f64) -> f64 {
    if target > was && ds > 0. && scale > 0. {
        was + (target - was) * -(-ds / scale).exp_m1()
    } else {
        was
    }
}

/// Slipping lugs lift loose snow. Empty grooves can also tear packed snow.
/// The cut is in metres and pressure in Pa. Melt water stays in the cell.
fn take_snow(
    cell: &mut crate::ground::GroundCell,
    depth: f64,
    [pressure, covered, before, empty]: [f64; 4],
    area: f64,
    now: f64,
    soil: &oxel_soil::SoilParams,
) -> rig::Cargo {
    let density = cell.density();
    let snow = cell.env.snow_with(now, &soil.snow_age, &soil.snow_bonds);
    // The lugs shear while the tyre packs the snow. Using only its final
    // strength misses more of the loose snow the longer the step lasts.
    let loose_at = |strength: f64| (1. - strength / pressure).max(0.);
    let loose = 0.5
        * (loose_at(before)
            + loose_at(snow.carries_with(covered, &soil.snow_press, &soil.snow_bonds)));
    // An empty groove tears snow out by its bonds even when it bears the load.
    let pores = 1. - snow.density() / oxel_soil::snow::ICE;
    let torn = empty * pores * loose_at(snow.tensile_pa_with(&soil.snow_bonds));
    let ice = cell.lift_snow(depth * loose.max(torn) / cell.env.snow_depth);
    if ice <= 0. {
        return Default::default();
    }
    rig::Cargo {
        snow_kg: ice * 1000. * area,
        snow_density: density,
        snow_temperature: snow.temperature,
        snow_bond: snow.bond,
        snow_grain: snow.grain,
        ..Default::default()
    }
}

/// Integrate force and area separately so normalizing to local pressure
/// retains real differences in stress between tread blocks and grooves.
/// The key counts cells of the pitch that the footprint has.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Bearing {
    key: Key,
    share: f64,
    area: f64,
    /// Pressure the snow could carry before the wheel pressed, Pa.
    carried: f64,
}

oxel_systems::params! {
    /// How wheels, boots and hulls shape the ground that they press on.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct Marks {
        /// How far out the soil beside a rut swells, in half widths of the tyre or boot.
        /// Small makes steep walls, large a low and broad swell.
        // The ridges beside a tyre in loose sand stand 0.3 times as high as the rut is deep,
        // with as much sand in them as the rut has lost (Ravichandran 2024).
        pub spread: f64 = 5., "width of the sides" [0.5..=12., "×", 0.5];
        /// Farthest that soil gets from the edge of a tyre, boot or hull. What has found no
        /// room by then stays there.
        pub shoulder: f64 = 1., "reach of the sides" [0.2..=3., "m", 0.1];
        /// How deep spinning wheels dig: the height of the lugs that they strip off with each
        /// turn on clean dry sand.
        // It puts a stalled truck on its sills in about ten seconds of full wheelspin, as
        // drivers on dunes find.
        pub lug_bite: f64 = 0.35, "digging of spinning wheels" [0.0..=1., unit::PERCENT, 0.05];
        /// Thickness of the soil that slips along under a tread. More digs faster.
        // 0.11 of the radius, from the depth of a wheel of 13 cm in sand after each part of
        // half a turn on the spot (Sullivan and others 2011).
        pub sheet: f64 = 0.05, "soil dragged along" [0.0..=0.2, "m", 0.01];
        /// Share of the soil under a braked wheel that gets out to its sides. The rest piles up
        /// ahead of it.
        // Fitted to how deep a tyre lies in dry sand at 71 and at 94 % of skid (Smith and
        // Turnage 1975).
        pub plough: f64 = 0.5, "soil beside braked wheels" [0.0..=1., unit::PERCENT, 0.05];
        /// Soil over rock or a road that is thinner than this hardly gives way, in widths of
        /// the tyre or boot.
        // It is held between the two and hardly gets out. The tilled loam of a soil bin, 0.56
        // widths deep, still gives way as if it had no floor (Naranjo 2013).
        pub thin: f64 = 0.5, "firm above rock" [0.05..=2., "×", 0.05];
        /// Speed of tread and hub in m/s below which a wheel is at rest and digs no more. What
        /// it still creeps is the noise of the solver, as in the laws of the wheel itself.
        pub rests: f64 = 0.01;
    }
}
impl Marks {
    /// How much of a pressure is left to press a layer of soil on rock out from under a
    /// load of this width in m. Rubbing on both faces holds it back, and the pressure that
    /// it takes grows from the edge to the middle as exp(2 mu x / h). That is the friction
    /// hill of a flat piece of metal under a press (Siebel 1925), averaged over the width and
    /// counted from the thickness at which it begins.
    fn squeezes(&self, layer: &Layer, width: f64) -> f64 {
        // As thick as it was before the load came. Pressed thinner it would hold the load
        // sooner, and short ticks would see more of that than long ones.
        let h = layer.depth() + layer.rut;
        if h <= 0. || h >= self.thin * width {
            return 1.;
        }
        let hill = layer.rest_slope() * (width / h - 1. / self.thin);
        if hill < 1e-6 {
            1.
        } else {
            hill / hill.min(500.).exp_m1()
        }
    }
    /// How deep on fresh ground. The rut counts the wheels by itself.
    fn target_sinkage(
        &self,
        layer: &Layer,
        target: Option<f64>,
        width: f64,
        pressure: f64,
        soil: &oxel_soil::SoilParams,
    ) -> Option<f64> {
        target.or_else(|| {
            let share = self.squeezes(layer, width);
            (share < 1.).then(|| {
                let fresh = Layer {
                    passes: 0.,
                    ..*layer
                };
                fresh.strength_with(share * pressure, width, soil).sinkage
            })
        })
    }
    /// What a load meets, on a layer that may be too thin to give way as deep soil does.
    fn strength(
        &self,
        layer: &Layer,
        pressure: f64,
        width: f64,
        substrate: [f64; 2],
        soil: &oxel_soil::SoilParams,
    ) -> Strength {
        let whole = layer.strength_with_bed_params(pressure, width, substrate, soil);
        let share = self.squeezes(layer, width);
        if share == 1. {
            return whole;
        }
        let held = layer.strength_with(share * pressure, width, soil);
        let less = held.sinkage / whole.sinkage.max(f64::MIN_POSITIVE);
        Strength {
            sinkage: held.sinkage,
            rolling: whole.rolling * less,
            ..whole
        }
    }
}

/// Share of its voids that a tread has thrown empty. It has `void` m of them per m of its
/// way, and they fill again with the snow that the wheel comes over, `packed` m high under
/// the tyre. A wheel that moves off keeps its tread full, and one on the spot throws itself
/// clean.
fn thrown_empty(c: &Contact, tread_speed: f64, void: f64, packed: f64) -> f64 {
    let spun = (tread_speed - c.hub_speed).abs() * void;
    (1. - c.hub_speed.abs() * packed / spun.max(1e-6)).max(0.)
}

/// How far a contact lies from the middle of what bears on it, and half the width of that,
/// m. Whichever part of a tyre bears, what it presses out goes past the edge of the tyre.
/// Everybody else says how wide they are.
fn sides(c: &Contact, wheel: &Rolling) -> [f64; 2] {
    if c.wheel.is_some() && wheel.axle != [0.; 3] {
        [wheel.across, 0.5 * wheel.size.width]
    } else {
        [0., 0.5 * c.width]
    }
}

/// Loose m³ that a load presses out to one side, from the cells that lie in a row across
/// it. Its labels count from `point`.
struct Shove {
    soil: [f64; 4],
    moisture: f64,
    from: [f64; 3],
    point: Location,
    /// The place in the middle of the load and as low as it, half the width of the load in
    /// m, the way out from its middle and the slope at which the soil lies.
    middle: Location,
    half: f64,
    away: [f64; 2],
    slope: f64,
    /// Whether the load is a part of something larger.
    part: bool,
    /// The outermost cell that gave some, and how far out that lies, m.
    home: Spot,
    out: f64,
    /// The row and the side.
    row: (i32, bool),
}
impl Shove {
    fn volume(&self) -> f64 {
        self.soil.iter().sum()
    }
    /// Take along what another cell of the row gives to the same side.
    fn join(&mut self, other: &Self) {
        let share = other.volume() / (self.volume() + other.volume());
        let mix = |a: f64, b: f64| a + (b - a) * share;
        let apart = self.point.relative_to(other.point);
        for (k, v) in self.from.iter_mut().enumerate() {
            let apart = if k == 1 { 0. } else { apart[k] };
            *v = mix(*v, other.from[k] + apart);
        }
        self.moisture = mix(self.moisture, other.moisture);
        self.slope = mix(self.slope, other.slope);
        for (v, more) in self.soil.iter_mut().zip(other.soil) {
            *v += more;
        }
        if other.out > self.out {
            (self.home, self.out) = (other.home, other.out);
        }
    }
}

/// Ground that slipping lugs have dragged out from under one strip of a tyre,
/// loose m³ and kg. The labels say where it came from, against the middle of
/// the patch and weighted by the volume and the mass.
#[derive(Clone, Copy, Default)]
struct Spoil {
    soil: [f64; 4],
    wet: f64,
    from: [f64; 3],
    snow: rig::Cargo,
    drift: [f64; 2],
}
impl Spoil {
    fn volume(&self) -> f64 {
        self.soil.iter().sum::<f64>() + self.snow_volume()
    }
    fn snow_volume(&self) -> f64 {
        if self.snow.snow_kg > 0. {
            self.snow.snow_kg / self.snow.snow_density
        } else {
            0.
        }
    }
    /// What was cut out of the snow lies as crumbs without bonds between them.
    fn crumbs(&self) -> Snow {
        let s = &self.snow;
        Snow {
            swe: 1e-3 * s.snow_kg,
            depth: self.snow_volume(),
            temperature: s.snow_temperature,
            grain: s.snow_grain,
            ..Default::default()
        }
    }
    /// Split this share of it off.
    fn part(&mut self, share: f64) -> Self {
        let cut = |s: &mut Self, f: f64| {
            for v in s.soil.iter_mut().chain(&mut s.from).chain(&mut s.drift) {
                *v *= f;
            }
            s.wet *= f;
            s.snow.snow_kg *= f;
        };
        let mut part = *self;
        cut(&mut part, share);
        cut(self, 1. - share);
        part
    }
    fn add_snow(&mut self, more: &rig::Cargo) {
        let (a, b) = (self.snow.snow_kg, more.snow_kg);
        if b <= 0. {
            return;
        }
        let volume = self.snow_volume() + b / more.snow_density;
        let mean = |old: f64, new: f64| (a * old + b * new) / (a + b);
        self.snow.snow_temperature = mean(self.snow.snow_temperature, more.snow_temperature);
        self.snow.snow_bond = mean(self.snow.snow_bond, more.snow_bond);
        self.snow.snow_grain = mean(self.snow.snow_grain, more.snow_grain);
        self.snow.snow_kg = a + b;
        self.snow.snow_density = (a + b) / volume;
    }
}

pub struct Coupling {
    pub(crate) obstacles: crate::solids::Solids,
    pub map: Atlas,
    pub origin: Location,
    /// The law at the start of this tick, sampled anew wherever a guest meets it.
    pub(crate) gravity_field: Option<(Field<[f64; 3]>, Time)>,
    pub(crate) gravity: f64,
    pub marks: Marks,
    pub soil: oxel_soil::SoilParams,
    pub trace: Diagnostics,
    pub debris: Debris,
    /// Share of the time to the next shot of a tool that blasts.
    pub(crate) shots: f64,
    /// Air and silt under water.
    pub murk: Murk,
    /// Foam on the water, and the fine air below that feeds it.
    pub foam: oxel_hydro::sea::foam::Foam,
    /// Waves on their way over open water. The cells of `map` do not know of them.
    pub swell: oxel_hydro::sea::swell::Swell,
    /// Fetch-limited wind waves shared between floating bodies and the renderer.
    pub wind_sea: oxel_hydro::sea::wind_sea::WindSea,
    /// Monotonic counter bumped whenever the lee-shelter grid is rebuilt.
    lee_stamp: u64,
    pub pressure: crate::pressure::Prediction,
    /// Of each wheel by its number, and of each part of a hull by the number of the
    /// first wheel of its vehicle and its own.
    pub(crate) memory: Vec<WheelMemory>,
    pub(crate) hulls: BTreeMap<[usize; 2], WheelMemory>,
    /// Whose parts meet the water now, by its first wheel, and how many have.
    pub(crate) party: usize,
    /// During consecutive borrowed vehicles, index their holders once and
    /// remember whether any column can still have water to give back.
    pub(crate) fleet: pressure::Fleet,
    pub(crate) unheld: Option<bool>,
    slots: std::collections::HashMap<usize, usize>,
    #[cfg(test)]
    pub(crate) searched: usize,
    pub(crate) hull: usize,
    /// The tile where a guest is while it moves.
    pub(crate) guest: Option<Key>,
    /// Mechanical time elapsed within one finite-volume tick, in seconds.
    pub elapsed: f64,
    batch: coarse::Batch,
    dry: dry::Batch,
    footprint: Vec<Bearing>,
    /// How finely the ground under the latest footprint is split.
    grid: Split,
    /// The squares of cells that a footprint reaches, row by row.
    reached: Vec<Bearing>,
    /// Leaves that the latest contact changed, by sheet.
    worked: Vec<usize>,
    spoils: Vec<Spoil>,
    shoves: Vec<Shove>,
    /// Reusable column-chunk buffers for parallel wheel wading.
    pub(crate) wade_rooms: Vec<Vec<Vec<crate::wade::Cell>>>,
    #[cfg(test)]
    pub(crate) wade_allocs: usize,
    /// Whether whoever meets the ground now has water around.
    pub(crate) wet_near: bool,
    pub(crate) skins: crate::skin::Skins,
    /// Room for what leaves a coated thing, see [`crate::Domain::act_on`].
    pub(crate) shed: Vec<oxel_coat::Piece>,
    /// Deferred side-effect log active while stepping one vehicle on a wave worker.
    pub(crate) wave_log: Option<wave::WaveLog>,
}

impl Coupling {
    pub fn new(map: Atlas, origin: Location) -> Self {
        Self {
            map,
            origin,
            obstacles: Default::default(),
            gravity_field: None,
            gravity: GRAVITY,
            marks: Marks::default(),
            soil: oxel_soil::SoilParams::default(),
            trace: Diagnostics::default(),
            memory: Vec::new(),
            hulls: BTreeMap::new(),
            party: 0,
            fleet: Default::default(),
            unheld: None,
            slots: Default::default(),
            #[cfg(test)]
            searched: 0,
            guest: None,
            pressure: Default::default(),
            hull: 0,
            elapsed: 0.,
            batch: Default::default(),
            dry: Default::default(),
            footprint: Vec::with_capacity(32),
            grid: Split(0),
            reached: Vec::new(),
            worked: Vec::new(),
            spoils: Vec::new(),
            shoves: Vec::new(),
            wade_rooms: Vec::new(),
            #[cfg(test)]
            wade_allocs: 0,
            debris: Default::default(),
            shots: 0.,
            murk: Default::default(),
            foam: Default::default(),
            swell: Default::default(),
            wind_sea: Default::default(),
            lee_stamp: 0,
            wet_near: false,
            skins: Default::default(),
            shed: Vec::new(),
            wave_log: None,
        }
    }
    #[inline]
    pub(crate) fn allow_nested_workers(&self) -> bool {
        self.wave_log.as_ref().is_none_or(|log| log.allow_nested)
    }
    /// Keep the fetch-limited wind wave state and its upwind lee map in sync with the
    /// active wind, gravity, and visible water. Does zero work on dry maps or in calm air.
    pub(crate) fn sync_wind_sea(&mut self, focus: Location, gravity: f64) {
        let wind = self.debris.flow.wind();
        if wind.speed <= 1e-4 {
            if !self.wind_sea.is_calm() || self.wind_sea.lee.is_some() {
                self.wind_sea = oxel_hydro::sea::wind_sea::WindSea::default();
            }
            return;
        }
        // Check all wet tiles for a qualifying water depth before building any wave spectrum or
        // lee grid; dry maps keep an empty calm state with zero ongoing cost.
        let water_level = self.map.patches.iter().filter(|t| t.wet).find_map(|t| {
            t.data
                .iter()
                .find(|c| c.env.water.depth > 0.05)
                .map(|c| c.env.water.bed + c.env.water.depth)
        });
        let Some(ref_level) = water_level else {
            if !self.wind_sea.is_calm() || self.wind_sea.lee.is_some() {
                self.wind_sea = oxel_hydro::sea::wind_sea::WindSea::default();
            }
            return;
        };
        let fetch = self.map.site.fetch();
        let g = gravity.max(1e-3);
        let changed = (self.wind_sea.wind_mps - wind.speed).abs() > 1e-4
            || (self.wind_sea.towards - wind.towards).abs() > 1e-4
            || (self.wind_sea.fetch_m - fetch).abs() > 1e-3
            || (self.wind_sea.gravity - g).abs() > 1e-4;
        if changed {
            let old_lee = self.wind_sea.lee.take();
            self.wind_sea = self.wind_sea.rebuild_preserving_phase(
                wind.speed,
                wind.towards,
                fetch,
                g,
                focus,
                self.trace.time,
            );
            if wind.speed > 0.1 {
                self.wind_sea.lee = old_lee;
            }
        }
        if wind.speed <= 0.1 {
            self.wind_sea.lee = None;
            return;
        }
        let dir = self.wind_sea.wind_dir;
        let needs_lee = match &self.wind_sea.lee {
            None => true,
            Some(lee) => {
                let half = 0.5 * lee.side as f64 * lee.spacing_m;
                let centre = lee.origin.translated([half, 0., half]);
                let [dx, _, dz] = focus.relative_to(centre);
                let turned = lee.wind_dir[0] * dir[0] + lee.wind_dir[1] * dir[1] < 0.9986;
                dx.hypot(dz) > 48. || turned
            }
        };
        if needs_lee {
            self.lee_stamp = self.lee_stamp.wrapping_add(1);
            let site = &self.map.site;
            let lee = oxel_hydro::sea::wind_sea::LeeMap::build(focus, dir, self.lee_stamp, |p| {
                let col = site.column(p.cell);
                if col.water_level.is_some_and(|wl| col.height < wl) {
                    0.
                } else {
                    (col.height - ref_level).max(0.) + 18. * col.crowns
                }
            });
            self.wind_sea.lee = Some(std::sync::Arc::new(lee));
        }
    }
    /// Background fetch-limited wind wave at world `at`. Zero cost when calm or dry.
    pub(crate) fn wind_wave_at(&self, at: Location) -> ground::Wave {
        if self.wind_sea.active == 0 {
            return ground::Wave::default();
        }
        let depth = self.map.sample(at).water;
        if depth <= 1e-4 {
            return ground::Wave::default();
        }
        let gust = (1. + 0.35 * self.debris.flow.gust_along(at)).clamp(0.35, 1.75);
        self.wind_sea.eval(at, self.trace.time, depth, gust)
    }
    /// The pickup has gone somewhere else.
    pub fn leave_water(&mut self) {
        self.let_go(0);
        self.pressure = Default::default();
        self.trace.displaced_m3 = 0.;
        self.hull = 0;
    }
    /// Clear the water held back by last tick's bodies before a project's
    /// own vehicles report their contacts.
    pub fn begin_guests(&mut self) {
        self.debris.emission_offset = 0.;
        self.begin_pass();
    }
    /// Whether there is water near a tile.
    pub(crate) fn wet_around(&self, key: Key) -> bool {
        if let Some(log) = &self.wave_log {
            if let Some(wet) = log.wet_near(key, &self.map.patches) {
                return wet;
            }
            self.map.note_outside();
            return true;
        }
        self.map.wet_around(key)
    }
    /// The order of holders still breaks ties. The index only finds a
    /// vehicle's own entry. No outside guest can change it during the batch.
    pub(crate) fn start_vehicles(&mut self) {
        if self.unheld.is_none() {
            self.slots.clear();
            self.slots.extend(
                self.map
                    .holders
                    .iter()
                    .enumerate()
                    .map(|(i, h)| (h.first, i)),
            );
            self.unheld = Some(self.fleet.start(&self.map));
            #[cfg(test)]
            {
                self.searched += self.map.patches.len();
            }
        }
    }
    pub(crate) fn water_contact(&mut self, tile: usize) {
        let t = &mut self.map.patches[tile];
        if !std::mem::replace(&mut t.contacted, true)
            && let Some(unheld) = &mut self.unheld
        {
            *unheld = false;
            self.fleet.contact(t.key, tile);
        }
    }
    pub(crate) fn end_vehicles(&mut self) {
        self.unheld = None;
    }
    fn contact_tiles(&mut self, first: usize) {
        let slot = self.unheld.and_then(|_| self.slots.get(&first).copied());
        self.fleet.select(&self.map, slot);
        #[cfg(test)]
        {
            self.searched += if slot.is_some() {
                self.fleet.tiles.len()
            } else {
                self.map.patches.len()
            };
        }
    }
    /// Lets go of the water that the vehicle whose turn it is held back in its last step.
    fn begin_pass(&mut self) {
        self.hull = 0;
        self.trace.displaced_m3 = 0.;
        if let Some(log) = &mut self.wave_log {
            log.record_reset_displaced();
        }
        self.wet_near = self.wet_around(self.guest.unwrap_or(self.map.driver));
        if self.unheld == Some(true) {
            return;
        }
        let party = self.party;
        if self.unheld.is_some() {
            self.fleet.release(&mut self.map);
        }
        self.contact_tiles(party);
        let Atlas {
            patches,
            floats,
            kept,
            holders,
            serial,
            ..
        } = &mut self.map;
        // In a world without a pickup the initial pass has no holder.
        // Only empty contact flags can change, regardless of who is nearest.
        let missing = if self.unheld.is_some() {
            !self.slots.contains_key(&party)
        } else {
            !holders.iter().any(|h| h.first == party)
        };
        if !holders.is_empty() && missing {
            for &k in &self.fleet.tiles {
                pressure::check_contact(&mut patches[k]);
            }
            return;
        }
        for j in 0..self.fleet.tiles.len() {
            let t = &mut patches[self.fleet.tiles[j]];
            let holders = self.fleet.holders(t.key, holders);
            let shared = holders.iter().any(|h| h.first != party);
            let mut changed = CellMask::default();
            for i in 0..t.data.len() {
                let c = &t.data[i].env;
                let held = [c.displacement, c.previous_displacement];
                if held == [0.; 2] {
                    continue;
                }
                // What floats stays where its own turn has put it.
                let float = if t.level == 0 {
                    kept.with(
                        floats,
                        [
                            t.key[0] * 16 + (i as i128 & 15),
                            t.key[1] * 16 + (i as i128 >> 4),
                        ],
                    )
                } else {
                    None
                };
                let depth = float.map_or(0., |f| f.depth);
                if held == [depth; 2] || shared && !self.fleet.owns(holders, t.point(i), party) {
                    continue;
                }
                changed.mark_block(i, t.level);
                let c = &mut t.data[i].env;
                c.begin_contact();
                c.displacement = depth;
                c.displacement_level_m = float.map(|f| f.level);
            }
            pressure::check_contact(t);
            if !t.contacted {
                self.fleet.forget(t.key);
            }
            if changed.any() {
                t.touch_water(*serial, changed);
            }
        }
    }
    /// The vehicle with this first wheel has gone somewhere else, or away. The water
    /// closes behind it, and what its parts did there last does not count any more.
    pub(crate) fn let_go(&mut self, first: usize) {
        self.hulls.retain(|[party, _], _| *party != first);
        let next = |h: &pressure::Holder| (h.first > first).then_some(h.first);
        let last = self.map.holders.iter().filter_map(next).min();
        let last = last.unwrap_or(first + rig::build::MOST_WHEELS);
        for wheel in self.memory.iter_mut().take(last).skip(first) {
            *wheel = WheelMemory::default();
        }
        let Atlas {
            patches,
            floats,
            kept,
            holders,
            serial,
            ..
        } = &mut self.map;
        for t in patches.iter_mut().filter(|t| t.active && t.contacted) {
            let mut changed = CellMask::default();
            for i in 0..t.data.len() {
                let c = &t.data[i].env;
                if c.displacement == 0. && c.previous_displacement == 0.
                    || owner(holders, t.point(i)) != first
                {
                    continue;
                }
                let float = if t.level == 0 {
                    kept.with(floats, t.point(i).cell)
                } else {
                    None
                };
                changed.mark_block(i, t.level);
                let c = &mut t.data[i].env;
                c.displacement = float.map_or(0., |f| f.depth);
                c.displacement_level_m = float.map(|f| f.level);
                c.previous_displacement = 0.;
            }
            if changed.any() {
                t.touch_cells(*serial, changed);
            }
        }
        holders.retain(|h| h.first != first);
    }
    /// At the end of a tick, for vehicles that did not move in it. The pickup stays.
    pub(crate) fn let_go_of_the_absent(&mut self) {
        let now = self.trace.tick;
        let gone = |h: &&pressure::Holder| h.first != 0 && h.tick != now;
        while let Some(h) = self.map.holders.iter().find(gone).copied() {
            self.let_go(h.first);
        }
    }
    /// A contact on firm or kneaded ground uses the whole solver cell.
    fn pitch_for(&self, c: &Contact, centre: Location, [fx, fz]: [f64; 2]) -> Split {
        let half = [0.5 * c.width, 0.5 * c.length];
        let (mut loose, mut kneaded) = (false, false);
        for [u, v] in [[0., 0.], [1., 1.], [1., -1.], [-1., 1.], [-1., -1.]] {
            let (a, b) = (u * half[0], v * half[1]);
            let ground = self.map.full(
                centre
                    .translated([a * fz + b * fx, 0., b * fz - a * fx])
                    .cell,
            );
            loose |= ground.layer.loose_depth() > 0. || ground.env.snow_depth > 0.;
            // Mud with full pores runs back under a wheel. How fast it does still
            // depends on the width of the cells, and in finer ones a truck bogs down
            // where it should get through.
            kneaded |= c.wheel.is_some() && ground.env.snow_depth <= 0. && ground.is_soaked();
        }
        if loose && !kneaded {
            self.map.split
        } else {
            Split(0)
        }
    }
    /// Refine the footprint and its shoulders only when it takes its turn.
    fn split_ground(&mut self, c: &Contact, centre: Location, [fx, fz]: [f64; 2]) {
        let half = [0.5 * c.width, 0.5 * c.length];
        if self.grid.0 == 0 {
            return;
        }
        // The berm is as wide as half the contact and needs room to slide.
        let around = [2. * half[0] + 0.1, half[1] + 0.1];
        let split = self.map.split;
        self.map.refine(split.under(centre, around, [fx, fz]));
    }
    fn spot(&self, key: Key) -> Option<Spot> {
        self.map.spot_in(self.grid, key)
    }
    /// The cell at a place, as fine as the footprint.
    fn spot_at(&self, p: Location) -> Option<Spot> {
        self.spot(self.grid.at(p))
    }
    fn direction(c: &Contact) -> [f64; 2] {
        let d = c.forward[0].hypot(c.forward[2]);
        let (fx, fz) = if d > 1e-12 {
            (c.forward[0] / d, c.forward[2] / d)
        } else {
            (0., 1.)
        };
        [fx, fz]
    }

    #[cfg(test)]
    fn stencil(&mut self, c: &Contact, wheel: &Rolling, tread: Option<&Tread>) -> [f64; 2] {
        self.set_print(c, wheel, tread, None)
    }

    fn set_print(
        &mut self,
        c: &Contact,
        wheel: &Rolling,
        tread: Option<&Tread>,
        prepared: Option<&mut dry::Print>,
    ) -> [f64; 2] {
        let centre = self.origin.translated(c.point);
        let [fx, fz] = Self::direction(c);
        self.grid = self.pitch_for(c, centre, [fx, fz]);
        self.split_ground(c, centre, [fx, fz]);
        // The pitch is the only input read from the ground. If another
        // wheel changed it, rasterize again on the live grid.
        if let Some(print) = prepared.filter(|p| p.grid == self.grid) {
            std::mem::swap(&mut self.footprint, &mut print.cells);
        } else {
            dry::draw(
                c,
                wheel,
                tread,
                centre,
                self.grid,
                &mut self.reached,
                &mut self.footprint,
            );
        }
        [fz, -fx]
    }
    /// Bring the leaves under the footprint up to date before they change.
    fn open_ground(&mut self) {
        self.worked.clear();
        if self.grid.0 == 0 {
            return;
        }
        for n in 0..self.footprint.len() {
            let Some(spot) = self.map.spot(self.footprint[n].key) else {
                continue;
            };
            self.use_sheet(spot.sheet);
        }
    }
    fn use_sheet(&mut self, sheet: usize) {
        let first = self.map.patches.len();
        if sheet < first || self.worked.contains(&sheet) {
            return;
        }
        self.map.hand_down(sheet - first);
        self.worked.push(sheet);
    }
    fn close_ground(&mut self) {
        for n in 0..self.worked.len() {
            self.map.close(self.worked[n]);
        }
        self.worked.clear();
    }
}

impl Coupling {
    /// How far to the right in m a cell sends what it lets go past the edge of a tyre on
    /// the side `to`, 1 or -1. The cell lies `side` m from the middle of a tyre `half` as
    /// wide. From the edge it lands beside it, and from the middle farther out, which
    /// cells as wide as a third of the tyre cannot show.
    fn past(&self, to: f64, [side, half]: [f64; 2]) -> f64 {
        let out = if self.grid.0 == 0 {
            CELL
        } else {
            0.5 * CELL + (half - to * side).max(0.5 * self.grid.pitch())
        };
        to * (half + out) - side
    }
    /// Push snow from a cell into the snow past both edges of the tyre, each part to the
    /// nearer one. The cell lies `side` m from the middle of a tyre `half` as wide.
    fn squeeze_aside(
        &mut self,
        point: Location,
        axle: [f64; 2],
        [side, half]: [f64; 2],
        snow: rig::Cargo,
    ) {
        let now = self.map.now + self.elapsed;
        let serial = self.map.serial;
        let right = (0.5 + side / self.grid.pitch()).clamp(0., 1.);
        for (part, to) in [(right, 1.), (1. - right, -1.)] {
            if part <= 0. {
                continue;
            }
            let offset = self.past(to, [side, half]);
            let dest = point.translated([offset * axle[0], 0., offset * axle[1]]);
            let Some(Spot { sheet: t, cell: i }) =
                self.spot_at(dest).or_else(|| self.spot_at(point))
            else {
                continue;
            };
            self.use_sheet(t);
            let tile = self.map.sheet_mut(t);
            let area = tile.area();
            let travel = tile.point(i).relative_to(point);
            let cell = &mut tile.data[i];
            let depth = cell.env.snow_depth;
            crate::cargo::deposit_snow(
                cell,
                &rig::Cargo {
                    snow_kg: part * snow.snow_kg,
                    ..snow
                },
                area,
                [travel[0], travel[2]],
                now,
                &self.soil,
            );
            cell.env.squeeze_into(depth, snow.snow_density);
            cell.sync();
            let asleep = tile.awake <= 0. || !tile.snow_active;
            tile.disturb_snow(i);
            tile.touch_cell(serial, i);
            tile.awake = 1.;
            self.map.replan |= asleep;
        }
    }
}

fn plate(s: Strength) -> ground::Strength {
    ground::Strength {
        shear_pa: s.shear_pa,
        shear_length: s.shear_length,
        sinkage: s.sinkage,
        rolling: s.rolling,
    }
}

impl Coupling {
    /// The loose soil at a place and the rock under it. None on a road or snow.
    fn soil(s: TerrainSample) -> Option<(Layer, [f64; 2])> {
        if matches!(s.dominant(), Material::Asphalt | Material::Snow) {
            return None;
        }
        Some((
            Layer {
                bed: s.bedrock,
                soil: s.soil,
                moisture: s.moisture,
                compaction: s.compaction,
                firmness: s.firmness,
                rut: s.rut,
                passes: s.passes,
                ..Default::default()
            },
            s.substrate,
        ))
    }
    fn loaded_cell(&self, c: &GroundCell, pressure: f64, width: f64) -> f64 {
        #[cfg(feature = "work")]
        oxel_vehicle::work::CELLS.add(1);
        c.env.water.bed
            - if c.env.snow_depth > 0.004 {
                c.env
                    .snow_with(self.map.now, &self.soil.snow_age, &self.soil.snow_bonds)
                    .sinks_with(
                        pressure,
                        width,
                        &self.soil.snow_press,
                        &self.soil.snow_bonds,
                    )
            } else {
                c.layer
                    .slurry_yield_with(pressure, width, &self.soil.bearing)
            }
    }
    fn wheel_sample(&self, x: f64, z: f64) -> TerrainSample {
        #[cfg(feature = "work")]
        oxel_vehicle::work::SAMPLES.add(1);
        self.map.sample(self.origin.translated([x, 0., z]))
    }
    fn wheel_soil(&self, x: f64, z: f64) -> Option<(Layer, [f64; 2])> {
        #[cfg(feature = "work")]
        oxel_vehicle::work::SAMPLES.add(1);
        self.map.soil_sample(self.origin.translated([x, 0., z]))
    }
    fn surface(s: TerrainSample) -> ground::Surface {
        ground::Surface {
            height: s.height,
            normal: s.normal,
            material: s.dominant() as u32,
            moisture: s.moisture,
            compaction: s.compaction,
            soil_depth: s.overburden,
            snow_depth: s.snow,
            snow_density: s.snow_density,
            water_depth: s.water,
            water_velocity: s.flow,
        }
    }
    fn wheel_bed(&self, s: TerrainSample, width: f64) -> Option<rig::rigid::bed::Bed> {
        let (soil, substrate) = Self::soil(s)?;
        self.wheel_bed_soil(soil, substrate, width)
    }
    fn wheel_bed_soil(
        &self,
        soil: Layer,
        substrate: [f64; 2],
        width: f64,
    ) -> Option<rig::rigid::bed::Bed> {
        // The absolute elevation of this column plays no part in bearing.
        let stamp = crate::sunk::Plate {
            layer: Layer { bed: 0., ..soil },
            substrate,
            width,
            thin: self.marks.thin,
        };
        crate::sunk::fit(stamp, &self.soil, || self.fit_bed(soil, substrate, width))
    }
    fn fit_bed(
        &self,
        soil: Layer,
        substrate: [f64; 2],
        width: f64,
    ) -> Option<rig::rigid::bed::Bed> {
        use rig::rigid::{PLATE_PRESSURES, bed::Bed};
        // Mud with its pores full runs back behind the wheel. No wheel has been
        // measured in it here, and the law for solid ground stops a pickup dead.
        if soil.slurry() > 0.5 {
            return None;
        }
        // Strength is evaluated at the patch centre, half a patch of travel
        // after this incoming sample. Only the exposure already in the bed
        // belongs to previous wheels. Cap at one for the plate fit because
        // the wheel accounts for multi-pass sinkage through rut depth.
        let first = Layer {
            passes: (soil.passes + 0.5).min(1.),
            ..soil
        };
        let plates = PLATE_PRESSURES
            .map(|p| plate(self.marks.strength(&first, p, width, substrate, &self.soil)));
        #[cfg(feature = "work")]
        oxel_vehicle::work::PLATES.add(PLATE_PRESSURES.len());
        // The cone test precedes the pass. Packing in the rut itself
        // already enters through the depth left by earlier wheels.
        let sand = soil.dry_sand();
        let loose = soil.loose_depth();
        let packed = (loose - soil.depth() - soil.rut).max(0.);
        Some(Bed {
            rut: soil.rut,
            sand,
            // Yuma sand at 1590 and 1610 kg/m³, about 8 and 12.6 psi/in
            // (Turnage 1972, plate 6 and Smith and Turnage 1975, table II).
            // Full packing removes 1/16 of the loose volume.
            packing: if loose > 0. {
                // Use the sand law only where sand forms the majority of the bed.
                ((sand - 0.5) / 0.4).clamp(0., 1.) * (packed / (0.0125 * loose)).min(1.)
            } else {
                0.
            },
            ..Bed::from_plates(PLATE_PRESSURES, plates)?
        })
    }
    /// How far down in m the rubber can still push a cell, since it pushes the ground
    /// no lower than it is itself. The tyre stands on the ground as `height` has it,
    /// so finer cells are measured from there too and not from their own relief.
    fn reach(&self, wheel: &Rolling, spot: Spot) -> Option<f64> {
        let tile = self.map.sheet(spot.sheet);
        let point = tile.point(spot.cell);
        let [x, _, z] = point.relative_to(self.origin);
        let y = wheel.rubber(x, z)?;
        let bed = if spot.sheet < self.map.patches.len() {
            tile.data[spot.cell].env.water.bed
        } else {
            self.map.height(point)
        };
        Some(bed - self.origin.local[1] - y)
    }
    /// Lugs that slip over the bed drag it along and out from under the tyre.
    /// Fast ones fling part of it through the air. The rest slides off them
    /// where the tyre lifts off the ground, and the wheel sinks into the hole.
    fn dig(&mut self, c: Contact, wheel: Rolling, axle: [f64; 2]) {
        // How fast it goes over the ground, whether it turns or slides.
        let pace = wheel.tread_speed.abs().max(c.hub_speed.abs());
        let idle = c.slip_speed == 0. && wheel.dragged == 0.;
        // A boot has a contact number too. It scrapes with its own
        // edge in sweep_shape, never with the lugs of a default tyre.
        if c.wheel.is_none() || idle || wheel.axle == [0.; 3] || pace < self.marks.rests {
            return;
        }
        let (lug, open) = wheel.size.tread(wheel.tyre);
        // A nearly unloaded tyre skims over the surface.
        let load = (c.normal_load / 1000.).min(1.);
        // Between a shoulder that bears and the middle of the tread the lugs
        // reach into the ground as well. The other shoulder has its own patch.
        let half = 0.5 * c.width;
        let across = (wheel.across + half).max(0.) - (wheel.across - half).min(0.);
        // The soil between them comes along once it has given way, after the same
        // displacement that gives the grip. A rolling tyre leaves most of it.
        let loose = self
            .strength(c.point[0], c.point[2], c.pressure, c.width)
            .map_or(1., |s| {
                -(-wheel.slip.abs() * c.length / s.shear_length.max(1e-4)).exp_m1()
            });
        let swept = self.marks.lug_bite * lug * c.slip_speed.abs() * across * c.dt * load * loose;
        let centre = self.origin.translated(c.point);
        let mut home = None;
        // The tread drags soil along that the load has pressed down, until the wheel
        // sits as deep as it does at this slip. A quarter of the patch is enough, so
        // it gets there under the front half while it rolls. A locked wheel ploughs as fast
        // as it slides.
        let pressed = wheel.rut + c.sinkage - wheel.dragged;
        let near = -(-4. * pace * c.dt / c.length.max(CELL)).exp_m1();
        // It takes a sheet of it along and no faster than that falls out of the way
        // behind the wheel.
        let sheet =
            self.marks.sheet * c.slip_speed.abs().min((GRAVITY * wheel.size.radius).sqrt()) * c.dt
                / c.length.max(CELL);
        let footprint = std::mem::take(&mut self.footprint);
        let mut spoils = std::mem::take(&mut self.spoils);
        spoils.clear();
        let now = self.map.now + self.elapsed;
        for &Bearing {
            key,
            share,
            area: patch,
            carried,
        } in &footprint
        {
            let Some(Spot { sheet: t, cell: i }) = self.spot(key) else {
                continue;
            };
            let serial = self.map.serial;
            // What the rubber does not touch stays where it is.
            let reach = self
                .reach(&wheel, Spot { sheet: t, cell: i })
                .map_or(0., |v| v.max(0.));
            let tile = self.map.sheet_mut(t);
            let area = tile.area();
            if home.is_none() {
                home = Some((t, i));
                spoils.resize(
                    (c.width / tile.spacing()).round().max(1.) as usize,
                    Spoil::default(),
                );
            }
            let from = tile.point(i).relative_to(centre);
            let cell = &mut tile.data[i];
            let depth = swept * share.max(0.) / area;
            let covered = (patch / area).min(1.);
            let along = if cell.layer.rut >= 0.9 * covered * pressed {
                near * (covered * (wheel.rut + c.sinkage) - cell.layer.rut.max(covered * pressed))
                    .max(0.)
            } else {
                0.
            }
            .min(covered * sheet)
            .min(covered * reach);
            // A patch still riding on snow cannot scrape out the dirt between
            // the remaining ridges. Wait until the tyre itself bears on soil.
            if wheel.on_snow && cell.env.snow_depth == 0. {
                continue;
            }
            let on_snow = wheel.on_snow || cell.env.snow_depth > 0.004;
            let (soil, dragged, snow) = if on_snow {
                let covered = patch.min(area);
                // Snow that has been packed carries the tyre as a whole, or its lugs alone
                // once the voids between them are empty.
                let bare = 1.
                    - open * thrown_empty(&c, wheel.tread_speed, open * lug, cell.env.snow_depth);
                let lugs = c.normal_load * share / covered / bare;
                (
                    [0.; 4],
                    [0.; 4],
                    take_snow(
                        cell,
                        depth,
                        [lugs, covered / area, carried, 1. - bare],
                        area,
                        now,
                        &self.soil,
                    ),
                )
            } else {
                (
                    cell.layer.excavate(depth).map(|v| v * area),
                    cell.layer.drag(along).map(|v| v * area),
                    rig::Cargo::default(),
                )
            };
            if soil == [0.; 4] && dragged == [0.; 4] && snow.snow_kg == 0. {
                continue;
            }
            let dug = soil.iter().chain(&dragged).sum::<f64>();
            if let Some(log) = &mut self.wave_log {
                log.record_dug(dug);
            } else {
                self.trace.dug_m3 += dug;
            }
            let (travel, moisture, drift) =
                (cell.layer.travel, cell.layer.moisture, cell.snow_drift);
            cell.sync();
            tile.touch_cell(serial, i);
            let wet_share = if on_snow {
                0.
            } else {
                crate::murk::submerged(tile.data[i].env.water.depth)
            };
            if on_snow {
                tile.disturb_snow(i);
            } else {
                tile.disturb(i);
            }
            self.map.replan |= std::mem::replace(&mut tile.awake, 1.) <= 0.;
            // Partition cut soil continuously between underwater murk and airborne roost
            // across shallow water so puddles darken smoothly with depth without a step.
            let (mut soil, snow) = if let Some(w) = c.wheel.filter(|_| wet_share > 0.) {
                let under = soil.map(|v| v * wet_share);
                let over = soil.map(|v| v * (1. - wet_share));
                let stayed_under = if let Some(log) = &mut self.wave_log {
                    let (stayed, floats) = self.murk.cut_floats(under);
                    log.record_murk_cut(w, floats);
                    stayed
                } else {
                    self.murk.cut(w, under)
                };
                let (stayed_over, snow) = if wet_share < 1. {
                    self.debris.scoop(c.wheel, over, moisture, snow)
                } else {
                    (over, snow)
                };
                (
                    std::array::from_fn(|k| stayed_under[k] + stayed_over[k]),
                    snow,
                )
            } else {
                self.debris.scoop(c.wheel, soil, moisture, snow)
            };
            // Only what is between the lugs flies or floats. The rest goes along.
            for (v, along) in soil.iter_mut().zip(dragged) {
                *v += along;
            }
            let across = (from[0] * axle[0] + from[2] * axle[1]) / c.width + 0.5;
            let strips = spoils.len();
            let spoil = &mut spoils[((across * strips as f64).max(0.) as usize).min(strips - 1)];
            let volume = soil.iter().sum::<f64>();
            for (sum, v) in spoil.soil.iter_mut().zip(soil) {
                *sum += v;
            }
            spoil.wet += volume * moisture;
            for (k, sum) in spoil.from.iter_mut().enumerate() {
                *sum += volume * (travel[k] - if k == 1 { 0. } else { from[k] });
            }
            for (k, sum) in spoil.drift.iter_mut().enumerate() {
                *sum += snow.snow_kg * (drift[k] - from[2 * k]);
            }
            spoil.add_snow(&snow);
        }
        self.footprint = footprint;
        let Some(home) = home else {
            self.spoils = spoils;
            return;
        };
        let strips = spoils.len() as f64;
        for (k, spoil) in spoils.iter_mut().enumerate() {
            let across = c.width * ((k as f64 + 0.5) / strips - 0.5);
            // A braked tread, which is slower than its hub whichever way it rolls, shoves the
            // soil ahead of itself, into its own way. Of the snow all goes there.
            if wheel.tread_speed.abs() < c.hub_speed.abs() {
                let (snow, drift) = (std::mem::take(&mut spoil.snow), spoil.drift);
                let aside = spoil.part(self.marks.plough);
                (spoil.snow, spoil.drift) = (snow, drift);
                let [off, half] = sides(&c, &wheel);
                let right = (0.5 + (off + across) * strips / c.width).clamp(0., 1.);
                self.spill([off, half], centre, axle, [1. - right, right], aside, home);
            }
            let radius = wheel.size.radius;
            self.heap(&c, centre, axle.map(|v| across * v), *spoil, home, radius);
        }
        self.spoils = spoils;
    }
    /// Lay down beside the tyre the soil that escapes to its left and right, in these
    /// `shares`.
    fn spill(
        &mut self,
        [off, half]: [f64; 2],
        centre: Location,
        axle: [f64; 2],
        shares: [f64; 2],
        spoil: Spoil,
        home: (usize, usize),
    ) {
        let volume = spoil.soil.iter().sum::<f64>();
        if volume <= 0. {
            return;
        }
        let moisture = spoil.wet / volume;
        let loose = Layer {
            soil: spoil.soil,
            moisture,
            ..Default::default()
        };
        for (share, side) in shares.into_iter().zip([-1., 1.]) {
            self.shoulder(Shove {
                soil: spoil.soil.map(|v| v * share),
                moisture,
                from: spoil.from.map(|v| v / volume),
                point: centre,
                middle: centre.translated([-off * axle[0], 0., -off * axle[1]]),
                half,
                away: axle.map(|v| v * side),
                slope: loose.rest_slope(),
                part: false,
                home: Spot {
                    sheet: home.0,
                    cell: home.1,
                },
                out: 0.,
                row: (0, side > 0.),
            });
        }
    }
    /// Lay down what came out from under a strip of the tyre. From the patch
    /// outwards it fills the wedge between the ground and the rubber that turns
    /// away from it, no steeper than it can lie. What finds no room there is
    /// pushed over the top and falls off where the tyre is as wide as its hub.
    /// `home` is a cell under the tyre, for a wheel at the end of the ground.
    fn heap(
        &mut self,
        c: &Contact,
        centre: Location,
        across: [f64; 2],
        mut left: Spoil,
        home: (usize, usize),
        radius: f64,
    ) {
        let way = -c.slip_speed.signum();
        let half = (0.5 * c.length).min(0.95 * radius);
        let hub = (radius * radius - half * half).sqrt();
        let step = self.map.sheet(home.0).spacing();
        let slope = if left.snow.snow_kg > 0. {
            left.crumbs().rest_slope()
        } else {
            self.map.sheet(home.0).data[home.1].layer.rest_slope()
        };
        // The rubber is as steep as that here.
        let steep = radius * slope / (1. + slope * slope).sqrt();
        // How far behind the hub a place lies, on the level.
        let level = c.forward[0].hypot(c.forward[2]).max(1e-9);
        let behind = |at: [f64; 3]| {
            way * (0..3)
                .step_by(2)
                .map(|k| (at[k] - hub * c.normal[k]) * c.forward[k] / level)
                .sum::<f64>()
        };
        let mut out = half + step;
        while left.volume() > 0. {
            let near = out.min(steep.max(half));
            let rises = hub - (radius * radius - near * near).sqrt() + slope * (out - near);
            let mut offset: [f64; 3] =
                std::array::from_fn(|k| way * out * c.forward[k] + rises * c.normal[k]);
            let last = behind(offset) >= radius || out >= 2. * radius;
            offset[0] += across[0];
            offset[2] += across[1];
            let place = centre.translated(offset);
            out += 0.5 * step;
            let (t, i) = self.spot_at(place).map_or(home, |s| (s.sheet, s.cell));
            self.use_sheet(t);
            let tile = self.map.sheet(t);
            let room = (place.local[1] - tile.data[i].env.water.bed) * tile.area();
            let part = if last || room >= left.volume() {
                std::mem::take(&mut left)
            } else if room > 0. {
                left.part(room / left.volume())
            } else {
                continue;
            };
            self.lay(t, i, centre, part);
        }
    }
    /// Lay down what a load presses out to its side. It lifts the ground there as a broad
    /// swell, highest at the edge of the load. It lies no steeper than it can from that edge
    /// on, or it would run back under the load, so past a deep rut it goes further out.
    ///
    /// A body that digs itself in reports the cells under it one by one. What such a part
    /// gives goes to the next cells and not past the body, whose edge nobody knows here.
    fn shoulder(&mut self, mut left: Shove) {
        let step = self.grid.pitch();
        let Marks {
            spread, shoulder, ..
        } = self.marks;
        let steps = |far: f64| {
            (1..)
                .map(move |n| f64::from(n) * step)
                .take_while(move |&o| o <= far)
        };
        let reach = if left.part {
            0.
        } else {
            (spread * left.half).min(shoulder).max(step)
        };
        // The first cell off the edge begins half a step from it.
        let swell = |out: f64| 1. - ((out - 0.5 * step) / reach).powi(2);
        let mut rest: f64 = steps(reach).map(swell).sum();
        for out in steps(reach) {
            let here = swell(out);
            // The last one gets all that is left, to the last bit.
            let share = if rest - here < 1e-9 { 1. } else { here / rest };
            rest -= here;
            let part = share * left.volume();
            self.settle(&mut left, [out, part], false);
        }
        // What had no room there goes wherever there is some.
        for out in steps(shoulder) {
            self.settle(&mut left, [out, f64::INFINITY], false);
        }
        self.settle(&mut left, [shoulder + step, f64::INFINITY], true);
    }
    /// Lay down at most `part` m³ of it `out` m from the edge of the load, as much as has
    /// room there, or all of it in the `last` place.
    fn settle(&mut self, left: &mut Shove, [out, part]: [f64; 2], last: bool) {
        let volume = left.volume();
        if volume <= 0. {
            return;
        }
        let serial = self.map.serial;
        let place = left.middle.translated([
            (left.half + out) * left.away[0],
            left.slope * out,
            (left.half + out) * left.away[1],
        ]);
        let found = self.spot_at(place);
        let to = found.unwrap_or(left.home);
        // Back in the cell that gave it, it would be pressed out again for ever.
        if to == left.home && !last {
            return;
        }
        self.use_sheet(to.sheet);
        let tile = self.map.sheet_mut(to.sheet);
        let (area, i) = (tile.area(), to.cell);
        let room = (place.local[1] - tile.data[i].env.water.bed) * area;
        let share = if last {
            1.
        } else {
            (part.min(room) / volume).clamp(0., 1.)
        };
        if share == 0. {
            return;
        }
        let delta = tile.point(i).relative_to(left.point);
        let s = &mut tile.data[i];
        let from = [
            left.from[0] + delta[0],
            left.from[1],
            left.from[2] + delta[2],
        ];
        let thick = s.layer.depth();
        s.layer.deposit_moist(
            left.soil.map(|v| v * share),
            area,
            [0.; 2],
            from,
            left.moisture,
        );
        s.sync();
        let added = s.layer.depth() - thick;
        let asleep = tile.awake <= 0. || !tile.soil_active;
        tile.touch_cell(serial, i);
        tile.disturb(i);
        tile.heap(i, added);
        tile.awake = 1.;
        self.map.replan |= asleep;
        left.soil = left.soil.map(|v| v * (1. - share));
    }
    /// Put spoil from around `centre` on a cell.
    fn lay(&mut self, t: usize, i: usize, centre: Location, spoil: Spoil) {
        let now = self.map.now + self.elapsed;
        let serial = self.map.serial;
        let tile = self.map.sheet_mut(t);
        let area = tile.area();
        let at = tile.point(i).relative_to(centre);
        let mut asleep = std::mem::replace(&mut tile.awake, 1.) <= 0.;
        let cell = &mut tile.data[i];
        let volume = spoil.soil.iter().sum::<f64>();
        if volume > 0. {
            let travel =
                std::array::from_fn(|k| spoil.from[k] / volume + if k == 1 { 0. } else { at[k] });
            let was = cell.layer.depth();
            cell.layer
                .deposit_moist(spoil.soil, area, [0.; 2], travel, spoil.wet / volume);
            cell.sync();
            tile.rubble
                .breaks(i, cell.layer.height(), cell.layer.depth() - was);
            asleep |= !tile.soil_active;
            tile.disturb(i);
        }
        if spoil.snow.snow_kg > 0. {
            let drift = std::array::from_fn(|k| spoil.drift[k] / spoil.snow.snow_kg + at[2 * k]);
            crate::cargo::deposit_snow(
                &mut tile.data[i],
                &spoil.snow,
                area,
                drift,
                now,
                &self.soil,
            );
            asleep |= !tile.snow_active;
            tile.disturb_snow(i);
        }
        tile.touch_cell(serial, i);
        self.map.replan |= asleep;
    }
    /// Before the first wheel meets the water in a step.
    fn begin_wheels(&mut self, first: usize, dt: f64) {
        self.party = first;
        self.debris.emission_offset = self.elapsed + 0.5 * dt;
        self.elapsed += dt;
        self.begin_pass();
    }
    /// What a wheel, or else the part of a hull whose turn it is, did in the water last.
    pub(crate) fn remembers(&mut self, wheel: Option<usize>) -> &mut WheelMemory {
        let Some(i) = wheel else {
            return self.hulls.entry([self.party, self.hull]).or_default();
        };
        if self.memory.len() <= i {
            self.memory.resize_with(i + 1, Default::default);
        }
        &mut self.memory[i]
    }
    fn immersion_pass(&mut self, r: Immersion, tread: Option<(&Tread, f64)>) -> Reaction {
        if r.wheel == Some(0) {
            self.begin_wheels(0, r.dt);
        }
        self.hull += usize::from(r.wheel.is_none());
        let mut memory = std::mem::take(self.remembers(r.wheel));
        if !self.wet_near {
            return Default::default();
        }
        let done = plunge(&r, tread, &mut memory, self);
        *self.remembers(r.wheel) = memory;
        self.book(&r, &done);
        Reaction {
            impulse: done.0.impulse,
            moment: done.0.moment,
        }
    }
    /// Write down what a body did in the water, for all but the water itself.
    pub(crate) fn book(&mut self, r: &Immersion, (f, air): &Plunge) {
        if self.wave_log.is_none()
            && let Some(i) = r.wheel
        {
            if let Some(air) = *air {
                self.murk.turned(i, self.origin, r, air);
            }
            if f.rolled_m3 > 0. {
                self.murk.rolled(i, f.rolled_m3);
            }
        }
        if self.map.water.detail != crate::WaterDetail::Off
            && (f.drag_ns > 0. || f.entry_ns > 0. || f.tread_ns > 0.)
        {
            // A tyre can leave an active wake when the player departs.
            let p = self.origin.translated(r.position);
            if let Some((k, i)) = self.map.index(p.cell) {
                let t = &mut self.map.patches[k];
                let e = &t.data[i].env;
                // A stationary tyre resisting a current adds no new wave.
                // The body's rotation and the extra spin about the axle
                // together give the rotation of the tread.
                let norm = |v: [f64; 3]| v.into_iter().map(|u| u * u).sum::<f64>().sqrt();
                let spin = std::array::from_fn(|k| r.angular_velocity[k] + r.omega * r.axle[k]);
                let speed = norm(r.velocity) + norm(spin) * r.radius;
                let depth = e.water.depth + e.displacement;
                // The rim can strike water while its centre is over dry
                // land. The actual impulse above establishes wet contact.
                if speed > 0.
                    && (depth == 0. || crate::dynamics::carries_wave(depth, speed, t.far, || 0.))
                {
                    self.map.replan |= t.wake_water();
                }
            }
        }
        if let Some(log) = &mut self.wave_log {
            log.record_book(self.origin, r, f, *air);
            // Keep `displaced_m3` live on the worker because `finish_immersion` checks it.
            self.trace.displaced_m3 += f.displaced_m3;
            return;
        }
        let d = &mut self.trace;
        for (j, v) in d.immersion_impulse_ns.iter_mut().zip(f.impulse) {
            *j += v;
        }
        if f.displaced_m3 > 0. {
            d.immersed_contacts += 1;
        }
        d.displaced_m3 += f.displaced_m3;
        d.drag_ns += f.drag_ns;
        d.entry_ns += f.entry_ns;
        d.water_drag_ns += f.drag_ns + f.tread_ns;
        d.wet_ns += f.drag_ns + f.entry_ns;
    }
}

/// What a body in the water did, and the air that it dragged under if it was in there.
pub(crate) type Plunge = (water::Reaction, Option<f64>);
/// Let a wheel or a part of a hull push and throw the water.
pub(crate) fn plunge(
    r: &Immersion,
    tread: Option<(&Tread, f64)>,
    memory: &mut WheelMemory,
    pool: &mut impl SplashDomain,
) -> Plunge {
    let mut f = if let Some((t, spin)) = tread {
        let open = 1. - r.coverage.clamp(0., 1.);
        let opening = |j: usize, i: usize| {
            let c = &t.cells[j * t.across + i];
            f64::from(c.recess_m.max(0.)) * open
        };
        water::immerse_tread(
            *r,
            memory,
            pool,
            water::TreadSurface {
                spin,
                around: t.around,
                across: t.across,
                opening: &opening,
            },
        )
    } else {
        water::immerse(*r, memory, pool)
    };
    let air = (f.displaced_m3 > 0.).then_some(f.air_m3);
    water::part_water(r, memory, pool, &mut f);
    (f, air)
}

fn sound(c: &Contact) -> bool {
    // A load that is not a number would spread through the whole bed.
    let sound = [c.dt, c.normal_load, c.pressure, c.length, c.width]
        .iter()
        .chain(&c.point)
        .chain(&c.impulse)
        .chain(&c.normal)
        .chain(&c.forward)
        .all(|v| v.is_finite());
    sound && c.dt > 0. && c.normal_load > 0.
}

impl Coupling {
    fn count_contact(&mut self, c: &Contact, wet: Option<bool>) -> [f64; 2] {
        let normal = c
            .impulse
            .iter()
            .zip(c.normal)
            .map(|(j, n)| j * n)
            .sum::<f64>();
        let tangent = [
            c.impulse[0] - normal * c.normal[0],
            c.impulse[2] - normal * c.normal[2],
        ];
        if self.wave_log.is_some() {
            let is_wheel = c.wheel.is_some();
            let has_target = is_wheel && c.target_sinkage.is_some();
            let tangent_mag = if has_target {
                tangent[0].hypot(tangent[1])
            } else {
                0.
            };
            let is_wet = has_target
                && wet.unwrap_or_else(|| {
                    self.map
                        .full(self.origin.translated(c.point).cell)
                        .env
                        .water
                        .depth
                        > 0.
                });
            if let Some(log) = &mut self.wave_log {
                log.record_contact(c, normal, tangent_mag, is_wet);
            }
            return tangent;
        }
        // Include support from intact rock, pavement, snow and unyielded
        // soil. Transfer only the resolved moving fraction out of the bed.
        for k in 0..3 {
            self.trace.ground_impulse_ns[k] += c.impulse[k];
            self.trace.ground_normal_ns[k] += normal * c.normal[k];
        }
        for j in 0..2 {
            self.trace.substrate_ns[j] += c.impulse[2 * j];
        }
        if c.wheel.is_some() {
            self.trace.tyre_work_j += c.work;
            self.trace.dry_contacts += 1;
            if c.target_sinkage.is_some() {
                self.trace.dry_ns += tangent[0].hypot(tangent[1]);
                if wet.unwrap_or_else(|| {
                    self.map
                        .full(self.origin.translated(c.point).cell)
                        .env
                        .water
                        .depth
                        > 0.
                }) {
                    self.trace.wet_contacts += 1;
                }
            }
        }
        tangent
    }
}

impl Ground for Coupling {
    fn gravity(&self) -> f64 {
        self.gravity
    }
    fn rut(&self, x: f64, z: f64) -> f64 {
        self.map.rut(self.origin.translated([x, 0., z]))
    }
    fn height(&self, x: f64, z: f64) -> f64 {
        self.map.height(self.origin.translated([x, 0., z]))
    }
    fn loaded(&self, x: f64, z: f64, pressure: f64, width: f64) -> f64 {
        #[cfg(feature = "work")]
        oxel_vehicle::work::HEIGHTS.add(1);
        let height = |c: &GroundCell| self.loaded_cell(c, pressure, width);
        self.map.mix(
            self.map.weather.as_ref(),
            self.origin.translated([x, 0., z]),
            Some([pressure, width]),
            |c, lies| {
                if lies {
                    crate::sunk::answer(c, [pressure, width], height)
                } else {
                    height(c)
                }
            },
        )
    }
    fn sample(&self, x: f64, z: f64) -> ground::Surface {
        #[cfg(feature = "work")]
        oxel_vehicle::work::SAMPLES.add(1);
        self.map.surface_sample(self.origin.translated([x, 0., z]))
    }
    fn strength(&self, x: f64, z: f64, pressure: f64, width: f64) -> Option<ground::Strength> {
        let (l, substrate) = self.wheel_soil(x, z)?;
        Some(plate(
            self.marks
                .strength(&l, pressure, width, substrate, &self.soil),
        ))
    }
    fn apply(&mut self, c: Contact) {
        // What a guest rolls is smooth, unless it says more.
        let smooth = Rolling {
            coverage: 1.,
            tread_speed: c.hub_speed + c.slip_speed,
            ..Default::default()
        };
        self.roll(c, smooth, None);
    }
    fn apply_shape(&mut self, c: Contact, shape: &ground::Underside) {
        if self.wave_log.is_some() {
            self.map.note_outside();
            return;
        }
        let prints =
            crate::Imprints::note_shape(&mut self.map, c, self.origin.translated(c.point), shape);
        self.map.imprints.pause(prints);
        self.apply(c);
        self.map.imprints.pause(false);
        if c.work > 0. && c.sinkage > 0. && sound(&c) {
            self.sweep_shape(&c);
        }
    }
    fn stir(&mut self, point: [f64; 3], impulse: [f64; 3]) -> [f64; 3] {
        if self.map.water.detail == crate::WaterDetail::Off {
            return [0.; 3];
        }
        let at = self.origin.translated(point);
        let Some((t, i)) = self
            .map
            .index(at.cell)
            .filter(|_| impulse[0] != 0. || impulse[2] != 0.)
        else {
            return [0.; 3];
        };
        let tile = &mut self.map.patches[t];
        let area = tile.area();
        let old = tile.data[i].env.water;
        let [x, z] = tile.data[i].env.add_impulse(area, [impulse[0], impulse[2]]);
        if x != 0. || z != 0. {
            tile.stir_cell(self.map.serial, i);
            tile.wet = true;
            // What runs off from here goes on when whoever made it has left, in
            // cells as wide as other waves get. Too little for a wave wakes nobody.
            let w = &tile.data[i].env.water;
            // A stationary tyre can take momentum from a quiet current.
            // Judge the disturbance by the change it made, not the
            // whole current. A moving tread also wakes its footprint in book.
            let speed = if tile.pace.trail.free {
                (w.vx - old.vx).hypot(w.vz - old.vz)
            } else {
                w.vx.hypot(w.vz)
            };
            if crate::dynamics::carries_wave(w.depth, speed, tile.far, || {
                crate::dynamics::falls(tile, i, |_, _| true)
            }) {
                self.map.replan |= tile.rouse();
            }
        }
        [x, 0., z]
    }
    fn press(
        &mut self,
        who: u64,
        skin: &Skin,
        bodies: &[Body],
        due: &[Push],
        dt: f64,
    ) -> Vec<Push> {
        if self.wave_log.is_some() {
            self.map.note_outside();
            return Vec::new();
        }
        self.press_skin(crate::skin::Who::Guest(who), (skin, None), bodies, due, dt)
    }
    fn slide(
        &mut self,
        who: u64,
        skin: &Skin,
        bodies: &[Body],
        due: &[Push],
        dt: f64,
        sliding: ground::Sliding,
    ) -> Vec<Push> {
        if self.wave_log.is_some() {
            self.map.note_outside();
            return Vec::new();
        }
        self.press_skin(
            crate::skin::Who::Guest(who),
            (skin, Some(sliding)),
            bodies,
            due,
            dt,
        )
    }
    fn breathe(&mut self, at: [f64; 3], velocity: [f64; 3], air_m3: f64, largest_m: f64) {
        if let Some(log) = &mut self.wave_log {
            log.record_breathe(self.origin, at, velocity, air_m3, largest_m);
            return;
        }
        self.murk
            .breathe(self.origin, at, velocity, air_m3, largest_m);
    }
    fn froth(&mut self, from: [f64; 3], to: [f64; 3], radius: f64, froth: Froth) {
        if self.map.water.detail == crate::WaterDetail::Off {
            return;
        }
        let (from, to) = (self.origin.translated(from), self.origin.translated(to));
        if let Some(log) = &mut self.wave_log {
            log.record_froth(from, to, radius, froth);
            return;
        }
        self.foam.add(from, to, radius, froth);
    }
    fn waves(&mut self) -> Option<&mut dyn ground::Waves> {
        if self.wave_log.is_some() {
            self.map.note_outside();
            return None;
        }
        if self.map.water.detail == crate::WaterDetail::Off {
            return None;
        }
        Some(&mut self.swell)
    }
    fn wave(&self, x: f64, z: f64) -> ground::Wave {
        let at = self.origin.translated([x, 0., z]);
        let mut w = if self.swell.is_empty() {
            ground::Wave::default()
        } else {
            self.swell.at(at)
        };
        if self.wind_sea.active > 0 {
            let ww = self.wind_wave_at(at);
            w.height += ww.height;
            w.slope[0] += ww.slope[0];
            w.slope[1] += ww.slope[1];
            w.velocity[0] += ww.velocity[0];
            w.velocity[1] += ww.velocity[1];
            w.velocity[2] += ww.velocity[2];
        }
        w
    }
    fn wind_wave(&self, x: f64, z: f64) -> ground::Wave {
        self.wind_wave_at(self.origin.translated([x, 0., z]))
    }
    fn peel(&mut self, jet: &ground::Jet) -> [f64; 3] {
        if self.wave_log.is_some() {
            self.map.note_outside();
            return [0.; 3];
        }
        crate::jet::peel(self, jet)
    }
    fn immerse(&mut self, r: Immersion) -> Reaction {
        self.immersion_pass(r, None)
    }
}
impl Road for Coupling {
    fn obstacles(&self) -> Option<(Location, &dyn rig::rigid::Obstacles)> {
        (!self.obstacles.0.is_empty()).then_some((self.origin, &self.obstacles))
    }
    fn chassis(&self, x: f64, z: f64) -> ground::Surface {
        let (height, normal, snow_depth) = self.map.chassis(self.origin.translated([x, 0., z]));
        ground::Surface {
            height,
            normal,
            snow_depth,
            ..Default::default()
        }
    }
    fn in_air(&self, hub: [f64; 3], reach: f64) -> bool {
        self.map.in_air(self.origin.translated(hub), reach)
    }
    fn support(&mut self, v: &rig::Vehicle) {
        if self.guest.is_some() {
            self.support_on_return(v);
        }
    }
    fn revision(&self) -> u64 {
        // A later guest can still disturb a tile during this tick.
        self.map.serial.saturating_sub(1)
    }
    fn unchanged(&self, v: &rig::Vehicle, reach: f64, since: u64) -> bool {
        crate::parked::untouched(self, v, reach, since)
    }
    fn turns(&mut self, vehicle: &rig::Vehicle, dt: f64) {
        let holder = pressure::Holder {
            first: vehicle.first,
            at: self.origin.translated(vehicle.position),
            tick: self.trace.tick,
        };
        let holders = &self.map.holders;
        let slot = if self.unheld.is_some() {
            let slot = *self.slots.entry(vehicle.first).or_insert(holders.len());
            self.fleet
                .moved(&self.map, slot, crate::atlas::tile(holder.at.cell));
            slot
        } else {
            holders
                .iter()
                .position(|h| h.first == vehicle.first)
                .unwrap_or(holders.len())
        };
        let holders = &mut self.map.holders;
        if let Some(known) = holders.get_mut(slot) {
            *known = holder;
        } else {
            holders.push(holder);
        }
        self.debris.raise(
            &mut self.map,
            vehicle,
            self.origin,
            [self.elapsed + 0.5 * dt, dt],
            &mut self.trace,
        );
    }
    fn traffic<T: Send>(&self, entries: &mut [T], run: impl Fn(&Self, &mut T) + Sync) {
        crate::workers::each(entries, 1, |_, e| run(self, e));
    }
    fn wheels<T: Send, const N: usize>(&self, find: impl Fn(&Self, usize) -> T + Sync) -> [T; N] {
        if self.allow_nested_workers() {
            crate::workers::few(|i| crate::sunk::look(|| find(self, i)))
        } else {
            std::array::from_fn(|i| crate::sunk::look(|| find(self, i)))
        }
    }
    fn wades(&mut self, first: usize, dt: f64) {
        self.begin_wheels(first, dt)
    }
    fn wade<T: Send, const N: usize>(
        &mut self,
        first: usize,
        dt: f64,
        meet: impl Fn(&mut dyn Road, usize) -> T + Sync,
    ) -> [T; N] {
        self.begin_wheels(first, dt);
        // Independent wheels can sample together. The wake is committed
        // in wheel order, including a guest's probes of an earlier wake.
        // Stage wet reads even on one core so the saved edit counts agree.
        if self.guest.is_some() && !self.wet_near {
            return std::array::from_fn(|i| meet(self, i));
        }
        crate::wade::all(self, first, meet)
    }
    fn gravel_d50(&self, x: f64, z: f64) -> f64 {
        let s = self.wheel_sample(x, z);
        s.gravel_d50()
    }
    fn mineral_density(&self) -> [f64; 4] {
        oxel_soil::BULK_DENSITY
    }
    fn loading(&self, x: f64, z: f64, pressure: f64, width: f64) -> f64 {
        let soil = self.soil;
        self.map.bilinear(self.origin.translated([x, 0., z]), |c| {
            if c.env.snow_depth > 0.004 {
                c.env
                    .snow_with(self.map.now, &soil.snow_age, &soil.snow_bonds)
                    .gives_with(pressure, width, &soil.snow_press, &soil.snow_bonds)[1]
            } else {
                0.
            }
        })
    }
    fn mineral_fractions(&self, x: f64, z: f64) -> Option<[f64; 4]> {
        let s = self.wheel_sample(x, z);
        Some(if s.snow > 0.004 || s.overburden <= 0. || s.asphalt > 0.5 {
            [0.; 4]
        } else {
            s.material
        })
    }
    fn exchange(&mut self, r: rig::Cargo) -> rig::Cargo {
        self.cargo(r)
    }
    fn bed(&self, x: f64, z: f64, width: f64) -> Option<rig::rigid::bed::Bed> {
        #[cfg(feature = "work")]
        oxel_vehicle::work::BEDS.add(1);
        let (soil, substrate) = self.wheel_soil(x, z)?;
        self.wheel_bed_soil(soil, substrate, width)
    }
    fn coarse(
        &self,
        x: f64,
        z: f64,
        pressure: f64,
        width: f64,
    ) -> (ground::Surface, Option<rig::rigid::bed::Bed>, f64, f64) {
        let point = self.origin.translated([x, 0., z]);
        let soil = &self.soil;
        // Adjacent columns under the same snowpack have the same
        // pressure integral. Reuse it only within this axle reading.
        let mut previous = None;
        let (s, height, work) = self.map.coarse(point, |c| {
            if c.env.snow_depth > 0.004 {
                let snow = c
                    .env
                    .snow_with(self.map.now, &soil.snow_age, &soil.snow_bonds);
                let [sink, work] = match previous {
                    Some((pack, result)) if pack == snow => result,
                    _ => {
                        let result =
                            snow.gives_with(pressure, width, &soil.snow_press, &soil.snow_bonds);
                        previous = Some((snow, result));
                        result
                    }
                };
                [c.env.water.bed - sink, work]
            } else {
                [self.loaded_cell(c, pressure, width), 0.]
            }
        });
        (Self::surface(s), self.wheel_bed(s, width), height, work)
    }
    fn pavement(&mut self, c: Contact) {
        self.count_contact(&c, Some(false));
    }
    fn track(&mut self, c: Contact) {
        if self.wave_log.is_some() {
            self.map.note_outside();
            return;
        }
        self.leave_track(c);
    }
    fn tracks(&mut self, prints: &mut dyn Iterator<Item = (Contact, bool)>) {
        if self.wave_log.is_some() {
            self.map.note_outside();
            return;
        }
        self.leave_tracks(prints);
    }
    fn contacts(
        &mut self,
        vehicle: &mut rig::Vehicle,
        send: impl FnOnce(&mut rig::Vehicle, &mut Self),
    ) {
        self.collect_contacts(vehicle, send);
    }
    fn roll(&mut self, c: Contact, wheel: Rolling, tread: Option<&Tread>) {
        if !sound(&c) {
            return;
        }
        if self.dry.collect {
            self.dry.add(c, wheel, tread.is_some());
            return;
        }
        self.press_print(c, wheel, tread, None);
    }
    fn immerse_tread(&mut self, r: Immersion, tread: &Tread, spin: f64) -> Reaction {
        self.immersion_pass(r, Some((tread, spin)))
    }
    fn oncoming_water(&mut self, r: Immersion) -> [f64; 2] {
        if self.wet_near {
            water::oncoming(&r, self)
        } else {
            [0.; 2]
        }
    }
    fn finish_immersion(&mut self, vehicle: &rig::Vehicle, dt: f64) -> Reaction {
        if self.map.water.detail == crate::WaterDetail::Off || self.trace.displaced_m3 == 0. {
            return Reaction::default();
        }
        let (at, first) = (vehicle.position, vehicle.first);
        self.contact_tiles(first);
        self.pressure
            .predict(&self.map, &mut self.fleet, self.origin, at, first, dt)
    }
}
impl Coupling {
    fn press_print(
        &mut self,
        c: Contact,
        wheel: Rolling,
        tread: Option<&Tread>,
        prepared: Option<&mut dry::Print>,
    ) {
        let centre = self.origin.translated(c.point);
        if let Some(log) = &mut self.wave_log {
            log.record_imprint(c, wheel, centre, self.elapsed, tread.is_some());
        } else {
            self.map
                .imprints
                .note(c, wheel, centre, self.elapsed, tread);
        }
        let tangent = self.count_contact(&c, None);
        let axle = self.set_print(&c, &wheel, tread, prepared);
        // A hull has no lugs and scrapes as deep as the best of them.
        let lug = if c.wheel.is_some() {
            wheel.size.tread(wheel.tyre).0
        } else {
            0.028
        };
        let centre = self.origin.translated(c.point);
        self.open_ground();
        let (serial, now) = (self.map.serial, self.map.now + self.elapsed);
        let (marks, soil_params) = (self.marks, self.soil);
        let mut shoves = std::mem::take(&mut self.shoves);
        let mut footprint = std::mem::take(&mut self.footprint);
        for bearing in &mut footprint {
            #[cfg(feature = "work")]
            oxel_vehicle::work::PRESS.add(1);
            let Bearing {
                key,
                share: w,
                area: patch,
                ..
            } = *bearing;
            if patch <= 0. {
                continue;
            }
            let Some(Spot { sheet: t, cell: i }) = self.spot(key) else {
                continue;
            };
            let s = &self.map.sheet(t).data[i];
            if s.layer.loose_depth() == 0. && s.env.snow_depth == 0. {
                continue;
            }
            let on_snow = wheel.on_snow || s.env.snow_depth > 0.004;
            let reach = if on_snow {
                None
            } else if c.wheel.is_none() && c.sinkage > 0. && c.target_sinkage.is_none() {
                // A chassis impact reports how far the body swept inward.
                // A boot only supplies pressure. Other bodies can prescribe
                // a target depth of their own.
                Some(c.sinkage)
            } else {
                self.reach(&wheel, Spot { sheet: t, cell: i })
            };
            let tile = self.map.sheet_mut(t);
            let area = tile.area();
            let s = &mut tile.data[i];
            let covered = patch.min(area);
            let fraction = covered / area;
            let pressure = c.normal_load * w / covered;
            let exposure = if c.length > 0. {
                c.hub_speed.abs() * c.dt / c.length * fraction
            } else {
                0.
            };
            // A groove sweeps area too, but exerts no pressure or impulse.
            if w <= 0. {
                if !on_snow && exposure > 0. && c.normal_load > 0. {
                    s.layer.passes += exposure;
                    tile.touch_cell(serial, i);
                }
                continue;
            }
            let mut berm = [0.; 4];
            let mut aside = rig::Cargo::default();
            if on_snow {
                let passes = if c.length > 0. {
                    c.hub_speed.abs() * c.dt / c.length
                } else {
                    0.
                };
                let load = Press {
                    pascals: pressure,
                    covered: fraction,
                    width: c.width,
                    passes,
                    dt: c.dt,
                };
                bearing.carried = s
                    .env
                    .snow_with(now, &soil_params.snow_age, &soil_params.snow_bonds)
                    .carries_with(fraction, &soil_params.snow_press, &soil_params.snow_bonds);
                s.env.press_snow_with(
                    load,
                    now,
                    &soil_params.snow_press,
                    &soil_params.snow_bonds,
                    &soil_params.snow_age,
                );
                // What is left lies under all of the tyre, whose mean pressure squeezes it
                // out. A single lug only presses its own shape into it.
                let whole = Press {
                    pascals: pressure.min(c.pressure),
                    ..load
                };
                let [ice, density] = s.env.squeeze_snow_with(
                    whole,
                    now,
                    &soil_params.snow_press,
                    &soil_params.snow_bonds,
                    &soil_params.snow_age,
                );
                if ice > 0. {
                    aside = rig::Cargo {
                        snow_kg: ice * 1000. * area,
                        snow_density: density,
                        snow_temperature: s.env.snow_temp_c,
                        snow_bond: s.env.snow_bond,
                        snow_grain: s.env.snow_grain_m,
                        ..Default::default()
                    };
                }
            } else {
                // Rubber drags a thin cover along. Of a deeper one it takes what
                // its lugs dig, and the column below stays where it is.
                let thin = (2. - s.layer.loose_depth() / lug).clamp(0., 1.);
                let load = Load {
                    reach,
                    pressure,
                    width: c.width,
                    length: c.length,
                    exposure,
                    dt: c.dt,
                    impulse: tangent.map(|v| v * w * thin),
                    target_sinkage: marks.target_sinkage(
                        &s.layer,
                        c.target_sinkage,
                        c.width,
                        pressure,
                        &soil_params,
                    ),
                };
                let rut = s.layer.press_covered_with(
                    load,
                    area,
                    thin * c.slip_speed.hypot(c.lateral_speed),
                    fraction,
                    &soil_params,
                );
                // Whatever rubble lay there is pressed onto the ground, unless its
                // pores are full. Rapidly loaded saturated mud is undrained
                // (phi_u = 0), whose Prandtl / Terzaghi slip-line failure zone
                // extends to depth B / sqrt(2) beneath a strip of width B
                // (Prandtl 1920; Terzaghi 1943, section 46). Shearing from tread
                // slip, lateral scrub and sinkage remoulds the cell-averaged
                // failure zone exponentially over the soil's shear deformation
                // modulus K (`shear_length`, Xue et al. 2022 for paddy mud).
                // Zero shearing leaves intact mud undisturbed.
                let kneads = c.wheel.is_some() && s.is_soaked();
                if kneads {
                    let high = s.layer.height();
                    let depth = s.layer.depth();
                    let was = tile.rubble.broken(i, high).max(tile.rubble.runs(i));
                    let zone = std::f64::consts::FRAC_1_SQRT_2 * c.width;
                    let target = (fraction * zone * (1. - thin) + depth * thin).min(depth);
                    let ds = c.slip_speed.hypot(c.lateral_speed) * c.dt * fraction + rut.depth;
                    let scale = s
                        .layer
                        .strength_with(pressure, c.width, &soil_params)
                        .shear_length
                        .max(1e-4);
                    let next = remould_depth(was, target, ds, scale);
                    if next > was {
                        tile.rubble.breaks(i, high, next);
                    }
                    // Ramp mobilisation smoothly over shear speed (independent of
                    // step length `c.dt`) so solver jitter on a standing wheel
                    // cannot wake resting mud while every tick rate agrees.
                    let rate = if c.dt > 0. { ds / c.dt } else { 0. };
                    let t = (rate / marks.rests.max(1e-4)).clamp(0., 1.);
                    let wakes = t * t * (1. + 2. * (1. - t));
                    let prior = tile.rubble.runs(i);
                    let active = prior.max(wakes * next.min(target)).min(depth);
                    let active = if active <= oxel_soil::LODGED_M {
                        0.
                    } else if thin > 0. {
                        // A thin cover moves as a whole with its column momentum.
                        depth
                    } else {
                        if prior == 0. && active < depth && s.layer.velocity != [0., 0.] {
                            // Keep the top slice's physical speed when splitting a
                            // creeping deep column (`Layer::top` divides velocity by
                            // `active / depth`), and book the lower part's momentum to
                            // the bed.
                            let share = active / depth;
                            let mass = s.layer.mass_per_area() * area;
                            let mut lost = [0.; 2];
                            for j in 0..2 {
                                lost[j] = mass * s.layer.velocity[j] * (1. - share);
                                s.layer.velocity[j] *= share;
                            }
                            if let Some(log) = &mut self.wave_log {
                                log.record_mobile([-lost[0], -lost[1]]);
                            } else {
                                for j in 0..2 {
                                    self.trace.mobile_ns[j] -= lost[j];
                                    self.trace.substrate_ns[j] += lost[j];
                                }
                            }
                        }
                        active
                    };
                    tile.rubble.set(i, active);
                } else {
                    tile.rubble.set(i, 0.);
                }
                if let Some(log) = &mut self.wave_log {
                    log.record_mobile(rut.mobile_impulse);
                } else {
                    for j in 0..2 {
                        self.trace.substrate_ns[j] -= rut.mobile_impulse[j];
                        self.trace.mobile_ns[j] += rut.mobile_impulse[j];
                    }
                }
                berm = rut.displaced;
            }
            let before = s.layer.travel;
            let moisture = s.layer.moisture;
            s.sync();
            tile.touch_cell(serial, i);
            if on_snow {
                tile.disturb_snow(i);
            } else {
                tile.disturb(i);
            }
            let asleep = std::mem::replace(&mut tile.awake, 1.) <= 0.;

            let changed = berm != [0.; 4] || aside.snow_kg > 0.;
            let displaced = changed.then(|| (tile.point(i), tile.data[i].layer.rest_slope()));
            self.map.replan |= asleep;
            let Some((point, slope)) = displaced else {
                continue;
            };
            let arm = point.relative_to(centre);
            let [middle, half] = sides(&c, &wheel);
            let side = arm[0] * axle[0] + arm[2] * axle[1] + middle;
            if aside.snow_kg > 0. {
                self.squeeze_aside(point, axle, [side, half], aside);
                continue;
            }
            let edge = point.translated([-side * axle[0], -arm[1], -side * axle[1]]);
            let along = arm[2] * axle[0] - arm[0] * axle[1];
            let shove = Shove {
                soil: berm,
                moisture,
                from: before,
                point,
                middle: edge,
                half,
                away: axle.map(|v| if side > 0. { v } else { -v }),
                slope,
                part: c.wheel.is_none() && c.width <= CELL,
                home: Spot { sheet: t, cell: i },
                out: side.abs(),
                row: ((along / self.grid.pitch()).round() as i32, side > 0.),
            };
            match shoves.iter_mut().find(|s| s.row == shove.row) {
                Some(row) => row.join(&shove),
                None => shoves.push(shove),
            }
        }
        for shove in shoves.drain(..) {
            self.shoulder(shove);
        }
        self.shoves = shoves;
        self.footprint = footprint;
        self.dig(c, wheel, axle);
        self.close_ground();
    }
}

impl WaterDomain for Coupling {
    fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut Column, f64)> {
        let at = self.origin.translated([x, 0., z]);
        let (t, i) = self.map.index(at.cell)?;
        self.water_contact(t);
        let tile = &mut self.map.patches[t];
        let area = tile.area();
        if tile.data[i].env.water.depth > 0. {
            // Reading a wet column is not a wave. Patch::moor compares
            // the final displacement once all wheels have passed.
            tile.stir_cell(self.map.serial, i);
            tile.wet = true;
        }
        Some((&mut tile.data[i].env, area))
    }
    fn water_lattice(&self) -> Option<[f64; 3]> {
        Some([CELL * 0.5, CELL * 0.5, CELL])
    }
    fn eject(&mut self, drop: Spray) -> bool {
        self.debris.splash(self.origin, drop)
    }
}
impl SplashDomain for Coupling {
    fn launch(&mut self, water: Spray, sheet: Sheet) {
        self.debris.launch(self.origin, water, sheet);
    }
}

#[cfg(test)]
mod rut_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Domain;
    use crate::divide::Scenario;

    #[test]
    fn a_high_corner_at_the_edge_of_an_airborne_wheel_keeps_the_search() {
        let mut world = Domain::on_test_bed(crate::TestBed::default());
        let bed = &mut world.bed;
        let hub = [0., 2., 0.];
        assert!(bed.in_air(hub, 0.5));
        let corner = bed.origin.translated([0.5, 0., 0.5]);
        let (t, i) = bed.map.index(corner.cell).expect("active corner");
        bed.map.patches[t].data[i].env.water.bed = 2.;
        assert!(!bed.in_air(hub, 0.5));
    }

    #[test]
    fn a_turning_rim_wakes_water_even_if_the_hub_is_over_land() {
        let mut world = crate::divide::open(Scenario::Rollover, 42);
        let b = &mut world.bed;
        let (k, i) = b.map.index(b.origin.cell).unwrap();
        b.map.patches[k].data[i].env = Column::default();
        b.map.patches[k].wake = None;
        let mut hit = Immersion {
            radius: 0.4,
            axle: [1., 0., 0.],
            ..Default::default()
        };
        let mut done = Plunge::default();
        done.0.drag_ns = 1.;
        b.book(&hit, &done);
        assert_eq!(b.map.patches[k].wake, None);
        hit.angular_velocity[0] = 4.;
        b.book(&hit, &done);
        assert_eq!(b.map.patches[k].wake, Some(0.));
    }

    #[test]
    fn water_uses_loaded_recess_at_the_exit_angle() {
        let lifted = |blocked: bool, phase: f64| {
            let mut w = crate::divide::open(Scenario::Rollover, 42);
            let mut tread = w.tread(0).clone();
            let b = &mut w.bed;
            for t in &mut b.map.patches {
                t.wet = true;
                for c in &mut t.data {
                    *c = Default::default();
                    c.env.water.depth = 0.52;
                }
            }
            for (i, c) in tread.cells.iter_mut().enumerate() {
                c.recess_m = if blocked || i / tread.across >= 12 {
                    0.
                } else {
                    0.018
                };
            }
            let q = Immersion {
                wheel: Some(0),
                position: [0., 0.52, 0.],
                axle: [1., 0., 0.],
                up: [0., 1., 0.],
                forward: [0., 0., 1.],
                dt: 1. / 240.,
                omega: 12.,
                radius: 0.44,
                width: 0.34,
                lug_height: 0.025,
                void_fraction: 0.6,
                ..Default::default()
            };
            b.immerse_tread(q, &tread, phase);
            b.debris.water()
        };
        let exit = std::f64::consts::FRAC_PI_2 - 0.08;
        assert!(lifted(false, exit) > 0.);
        assert_eq!(lifted(true, exit), 0.);
        assert_eq!(lifted(false, exit + 1.), 0.);
    }
    #[test]
    fn substep_sees_excluded_water_before_constraints_across_a_patch_edge() {
        let mut world = crate::divide::open(Scenario::Rollover, 42);
        let b = &mut world.bed;
        let dt = 1. / 240.;
        for (dx, h, d) in [(-1, 0.30, 0.), (0, 0., 0.35)] {
            let (k, i) = b.map.index(add(b.origin.cell, dx, 0)).unwrap();
            let t = &mut b.map.patches[k];
            t.wet = h > 0.;
            t.contacted = d > 0.;
            let c = &mut t.data[i];
            *c = Default::default();
            c.layer.bed = 1.;
            c.sync();
            c.env.water.depth = h;
            c.env.displacement = d;
        }
        b.trace.displaced_m3 = 0.35 * CELL * CELL;
        let expected = 0.5 * 1000. * 9.81 * 0.30 * 0.30 * CELL * dt;
        let r = b.finish_immersion(&world.truck, dt);
        assert!(
            (r.impulse[0] - expected).abs() < 1e-12,
            "expected {expected}, got {r:?}"
        );
        let arm_z = CELL * 0.5 - world.truck.position[2];
        let arm_y = 1.10 - world.truck.position[1];
        assert!((r.moment[1] - arm_z * expected).abs() < 1e-12);
        assert!((r.moment[2] + arm_y * expected).abs() < 1e-12);
    }
    #[test]
    fn parked_fraction_bounds_both_soil_and_snow_rut_volumes() {
        let area = CELL * CELL;
        let pressure = 110000.;
        let dt = 1. / 240.;
        // A dusting below a millimetre still leaves the soil bearing the load.
        for depth in [0., 0.0005, 0.35] {
            let snow = depth > 0.004;
            let mut reference = 0.;
            for scale in [1., 0.5_f64, 0.05] {
                let mut world = crate::divide::open(Scenario::Rollover, 42);
                let b = &mut world.bed;
                for z in -3..=3 {
                    for x in -3..=3 {
                        let (t, i) = b.map.index(add(b.origin.cell, x, z)).unwrap();
                        let s = &mut b.map.patches[t].data[i];
                        *s = Default::default();
                        s.layer.soil = [0., 0.6, 0., 0.];
                        s.env.snow_depth = depth;
                        s.env.snow_swe = 0.15 * depth;
                        s.sync();
                    }
                }
                let n = pressure * area * scale;
                let c = Contact {
                    point: [CELL / 2., 0., CELL / 2.],
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    width: CELL * scale.sqrt(),
                    length: CELL * scale.sqrt(),
                    normal_load: n,
                    pressure,
                    dt,
                    impulse: [0., -n * dt, 0.],
                    target_sinkage: Some(0.025),
                    ..Default::default()
                };
                for tick in 1..=240 {
                    b.elapsed = tick as f64 * dt;
                    b.apply(c);
                }
                let mut lost = 0.;
                for z in -3..=3 {
                    for x in -3..=3 {
                        let s = b.map.full(add(b.origin.cell, x, z));
                        lost += if snow {
                            0.35 - s.env.snow_depth
                        } else {
                            s.layer.rut
                        };
                    }
                }
                if scale == 1. {
                    reference = lost;
                    assert!(reference > 0.01);
                }
                assert!(
                    (lost / scale - reference).abs() < 1e-6,
                    "snow={snow} area={scale}, lost={lost}, reference={reference}"
                );
                if !snow {
                    assert!(
                        (lost - 0.025 * scale).abs() < 1e-6,
                        "plate displaced {lost} m in total for {scale} covered"
                    );
                }
            }
        }
    }
    #[test]
    fn permanent_rut_uses_the_contact_height_lattice() {
        let mut world = crate::divide::open(Scenario::ProvingGround, 42);
        let b = &mut world.bed;
        for z in -2..=2 {
            for x in -2..=2 {
                let (t, i) = b.map.index(add(b.origin.cell, x, z)).unwrap();
                b.map.patches[t].data[i].layer.rut = (3 + x + z * z) as f64 * 0.006;
            }
        }
        for x in [-0.041, 0., CELL / 2., CELL] {
            let sampled = b.map.sample(b.origin.translated([x, 0., 0.03])).rut;
            assert!(sampled > 0.);
            assert!((b.rut(x, 0.03) - sampled).abs() < 1e-12);
        }
    }
    #[test]
    fn normal_and_tangential_impulses_include_every_support() {
        let mut world = crate::divide::open(Scenario::Rollover, 42);
        let b = &mut world.bed;
        for (i, cover) in [Material::Asphalt, Material::Sand, Material::Snow]
            .into_iter()
            .enumerate()
        {
            let p = b.origin.translated([CELL / 2., 0., CELL / 2.]);
            let (t, s) = b.map.index(p.cell).unwrap();
            let cell = &mut b.map.patches[t].data[s];
            cell.layer.soil = if cover == Material::Sand {
                [0., 0.3, 0., 0.]
            } else {
                [0.; 4]
            };
            if cover == Material::Snow {
                cell.env.snow_depth = 0.4;
                cell.env.snow_swe = 0.08;
            }
            cell.sync();
            b.apply(Contact {
                point: [CELL / 2., 0., CELL / 2.],
                normal: [0., 0.8, 0.6],
                impulse: [-5., -16., -12.],
                normal_load: 4800.,
                width: 0.05,
                length: 0.05,
                dt: 1. / 240.,
                slip_speed: 3.,
                ..Default::default()
            });
            let n = (i + 1) as f64;
            assert_eq!(
                b.trace.ground_impulse_ns,
                [-5. * n, -16. * n, -12. * n],
                "{cover:?}"
            );
            assert_eq!(b.trace.ground_normal_ns, [0., -16. * n, -12. * n]);
            for j in 0..2 {
                assert!(
                    (b.trace.substrate_ns[j] + b.trace.mobile_ns[j]
                        - b.trace.ground_impulse_ns[2 * j])
                        .abs()
                        < 1e-12
                );
            }
        }
    }
    #[test]
    fn direct_smear_lands_on_a_sloped_surface_instead_of_launching() {
        let mut world = crate::divide::open(Scenario::Rollover, 42);
        let b = &mut world.bed;
        let p = b.origin.translated([0., 0., 0.]);
        let prior = b.map.full(p.cell);
        let request = rig::Cargo {
            contact: true,
            point: [0., prior.env.water.bed + 0.025, 0.],
            velocity: [0.2, 0.35, 0.1],
            mineral_kg: [0., 0.2, 0., 0.],
            ..Default::default()
        };
        let taken = b.cargo(request);
        assert_eq!(request.mineral_kg, taken.mineral_kg);
        assert_eq!(b.trace.cargo_impulse_ns, request.velocity.map(|v| 0.2 * v));
        let deposited = b.map.full(p.cell).layer.soil[1] - prior.layer.soil[1];
        assert!((deposited * CELL * CELL * oxel_soil::BULK_DENSITY[1] - 0.2).abs() < 1e-12);
        let returned = b.cargo(rig::Cargo {
            take: true,
            mineral_kg: [1.; 4],
            ..request
        });
        assert!((returned.mineral_kg[1] - 0.2).abs() < 1e-12);
        for j in 0..3 {
            let error =
                b.trace.cargo_impulse_ns[j] - 0.2 * (request.velocity[j] - returned.velocity[j]);
            assert!(error.abs() < 1e-12, "{error}");
        }
    }
    #[test]
    fn tyre_phase_changes_the_impression_without_a_load_or_moment_jump() {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        let b = &mut w.bed;
        let c = Contact {
            wheel: Some(0),
            point: [0.07, 0., 1.26],
            normal: [0., 1., 0.],
            forward: [0.6, 0., 0.8],
            width: 0.34,
            length: 0.26,
            normal_load: 4200.,
            ..Default::default()
        };
        let mut imprint = |angle: f64, coverage: f64| {
            b.stencil(
                &c,
                &Rolling {
                    patch_angle: angle,
                    coverage,
                    ..Default::default()
                },
                None,
            );
            let mut moments = [0.; 3];
            let mut patch_area = 0.;
            for &Bearing {
                key: k,
                share: a,
                area,
                ..
            } in &b.footprint
            {
                patch_area += area;
                let q = b.grid.centre(k);
                let [x, _, z] = q.relative_to(b.origin.translated(c.point));
                moments[0] += a;
                moments[1] += a * x;
                moments[2] += a * z;
            }
            assert!(
                (moments[0] - 1.).abs() < 1e-12 && moments[1].hypot(moments[2]) < 1e-12,
                "{moments:?}"
            );
            assert!((patch_area - c.width * c.length).abs() < 1e-12);
            b.footprint.clone()
        };
        let a = imprint(0., 0.);
        let b = imprint(0.054, 0.);
        let diff = a
            .iter()
            .zip(&b)
            .map(|(i, j)| {
                assert_eq!(i.key, j.key);
                assert_eq!(i.area, j.area);
                (i.share - j.share).abs()
            })
            .sum::<f64>();
        assert!(diff > 1e-4, "measured angular relief had no effect {diff}");
        assert_eq!(imprint(0., 1.), imprint(0.054, 1.));
    }
    #[test]
    fn only_the_contacted_filled_lugs_project_onto_the_bed() {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        let tread = w.tread(0).clone();
        let c = Contact {
            wheel: Some(0),
            point: [0.07, 0., 1.26],
            normal: [0., 1., 0.],
            forward: [0., 0., 1.],
            width: 0.34,
            length: 0.26,
            normal_load: 4200.,
            ..Default::default()
        };
        let wheel = Rolling {
            // The one that the pickup has on.
            tyre: rig::TyreKind::OffRoad,
            ..Default::default()
        };
        let b = &mut w.bed;
        b.stencil(&c, &wheel, Some(&tread));
        let dry = b.footprint.clone();
        let filled = Rolling {
            coverage: 1.,
            ..wheel
        };
        b.stencil(&c, &filled, Some(&tread));
        let diff: f64 = b
            .footprint
            .iter()
            .zip(&dry)
            .map(|(a, b)| (a.share - b.share).abs())
            .sum();
        assert!(diff > 1e-4);
        let opposite = Rolling {
            patch_angle: std::f64::consts::PI,
            ..wheel
        };
        b.stencil(&c, &opposite, None);
        let unloaded = b.footprint.clone();
        b.stencil(&c, &opposite, Some(&tread));
        assert_eq!(b.footprint, unloaded);
    }

    #[test]
    fn a_grazing_tyre_drags_a_film_of_mud_no_faster_than_it_slips() {
        // A strip of a thousandth of a millimetre grazed mud that a tyre had dragged along.
        // That much of it counted as loose then and got all of its momentum, so that a tick
        // needed ever more steps.
        let mud = |_: [f64; 2]| crate::Column {
            soil: [0., 0., 0., 8e-4],
            moisture: 1.,
            ..Default::default()
        };
        for width in [1e-9, 1e-6, 1e-3, 0.3] {
            let mut world = Domain::new_box(mud, [[-0.7; 2], [0.7; 2]]);
            let (b, dt) = (&mut world.bed, 1. / 240.);
            let mut point = Location::ZERO.relative_to(b.origin);
            point[1] = b.map.height(Location::ZERO) - b.origin.local[1];
            // A film that the tyre before has set in motion.
            let whole = b.map.patches[0].data[0].layer.depth();
            for t in &mut b.map.patches {
                for i in 0..t.data.len() {
                    t.data[i].layer.velocity = [0., 17.];
                    t.rubble.set(i, whole);
                }
            }
            b.apply(Contact {
                wheel: Some(0),
                point,
                normal: [0., 1., 0.],
                forward: [0., 0., 1.],
                impulse: [0., -3000. * dt, 2000. * dt],
                normal_load: 3000.,
                pressure: 1e5,
                slip_speed: 18.,
                length: 0.2,
                width,
                sinkage: 1e-4,
                dt,
                ..Default::default()
            });
            let map = &b.map;
            let fastest = map
                .patches
                .iter()
                .chain(&map.leaves)
                .flat_map(|t| (0..t.data.len()).map(|i| t.rubble_speed(i)))
                .fold(0., f64::max);
            assert!(
                fastest > 0. && fastest < 18.1,
                "rubble runs at {fastest} m/s under a strip of {width} m"
            );
        }
    }
    #[test]
    fn an_empty_borrow_ends_when_a_distant_car_starts() {
        let mut world = Domain::new_empty(crate::TestBed::default());
        let b = &mut world.bed;
        let k = b.map.ensure([0, 0], 0);
        let mut car = rig::Vehicle {
            first: 4,
            ..Default::default()
        };
        let dt = 1. / 240.;
        b.start_vehicles();
        b.origin = Location::ZERO;
        b.turns(&car, dt);
        b.begin_wheels(car.first, dt);
        b.water_contact(k);
        car.first = 8;
        b.origin = Location::at_cell(1024, 0);
        b.turns(&car, dt);
        b.begin_wheels(car.first, dt);
        assert!(!b.map.patches[k].contacted);
    }

    #[test]
    fn disappearing_film_releases_the_last_hull_footprint() {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        let b = &mut w.bed;
        let p = b.origin.translated([CELL / 2., 0., CELL / 2.]);
        let (k, i) = b.map.index(p.cell).unwrap();
        let t = &mut b.map.patches[k];
        t.data[i].env.water.depth = 1e-6;
        t.wet = true;
        b.begin_pass();
        let (c, _) = b.water_cell(CELL / 2., CELL / 2.).unwrap();
        c.displacement = 1e-6;
        // A film can disappear in the sources pass between contacts.
        c.water.depth = 0.;
        b.map.patches[k].wet = false;
        b.begin_pass();
        assert_eq!(b.map.patches[k].data[i].env.displacement, 0.);
        b.begin_pass();
        assert_eq!(b.map.patches[k].data[i].env.previous_displacement, 0.);
    }

    #[test]
    fn a_trace_of_a_pass_does_not_remould_the_whole_bed() {
        let w = crate::divide::open(Scenario::SandcastleCoast, 42);
        let friction = |passes| {
            let layer = Layer {
                soil: [0., 0.6, 0., 0.],
                moisture: 0.01,
                rut: 0.04,
                passes,
                ..Default::default()
            };
            w.bed.fit_bed(layer, [0.; 2], 0.34).unwrap().friction
        };
        let loss = friction(0.) - friction(1.);
        assert!(loss > 0.);
        assert!((friction(0.) - friction(1e-6)).abs() < 1e-5 * loss);
        assert!(friction(0.) > friction(0.25) && friction(0.25) > friction(1.));
        assert_eq!(friction(1.), friction(2.));
    }

    #[test]
    fn strength_samples_the_same_pass_count_as_the_load_law() {
        let mut w = crate::divide::open(Scenario::SandcastleCoast, 42);
        let b = &mut w.bed;
        let fit = Layer {
            soil: [0., 0.5, 0., 0.],
            passes: 20.,
            ..Default::default()
        };
        for x in 0..2 {
            for z in 0..2 {
                let p = b.origin.translated([x as f64 * CELL, 0., z as f64 * CELL]);
                let (t, i) = b.map.index(p.cell).unwrap();
                let c = &mut b.map.patches[t].data[i];
                c.layer = fit;
                c.sync();
            }
        }
        let expected = fit.strength(100000., 0.34);
        let actual = b.strength(CELL, CELL, 100000., 0.34).unwrap();
        assert_eq!(actual.sinkage, expected.sinkage);
    }

    #[test]
    fn shear_remoulding_is_zero_at_rest_rate_invariant_and_continuous() {
        let scale = 0.0133;
        let zone = std::f64::consts::FRAC_1_SQRT_2 * 0.34;
        // Zero shearing leaves intact mud undisturbed.
        assert_eq!(remould_depth(0., zone, 0., scale), 0.);
        assert_eq!(remould_depth(0.05, zone, 0., scale), 0.05);
        // Same total sheared distance across 1, 2, 5 and 24 substeps agrees to rounding.
        let total = 0.03;
        let one = remould_depth(0., zone, total, scale);
        for steps in [2_usize, 5, 24] {
            let mut depth = 0.;
            for _ in 0..steps {
                depth = remould_depth(depth, zone, total / steps as f64, scale);
            }
            assert!(
                (depth - one).abs() < 1e-12,
                "steps={steps}: {depth} vs {one}"
            );
        }
        // Continuous in contact fraction: small overlap stays proportional and bounded.
        let a = remould_depth(0., 1e-4 * zone, 1e-4 * 0.1, scale);
        let b = remould_depth(0., 2e-4 * zone, 2e-4 * 0.1, scale);
        assert!(a > 0. && a < 1e-4 * zone && b > a && b < 2e-4 * zone);
    }
}
