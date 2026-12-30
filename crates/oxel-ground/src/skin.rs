//! The ground as a [`Medium`]: anything with a skin digs, ploughs, sinks and gets
//! stuck in it, whatever it is.
//!
//! How hard the soil holds is [`plough`](oxel_soil::plough). Here is
//! what that needs from the columns, and what the shape does to them:
//!
//! - **Surface.** The columns under a body end at its underside, so they do not
//!   say how deep it is. [`Bed::level`] works that out from the columns beside it,
//!   for each face from the side that it looks to. So a heap in front of a blade
//!   counts, and the trench behind it does not.
//! - **What moves.** A face that goes ahead sweeps up a volume. That much leaves
//!   its column and comes up ahead of it, as far as the wedge reaches that breaks
//!   out of the ground there. The slides do the rest. A fast one throws it.
//! - **What stands.** Soil does not flow in where a body is. Each column knows how
//!   much of it a body takes up, see [`Patch::stands`](crate::atlas::Patch).
use crate::{
    CELL, Location,
    atlas::{Atlas, add, tile},
    contact::Coupling,
    edit::Taken,
};
use oxel_soil::{
    G, Grain, Strata, TreadRelease,
    plough::{Bearing, Grip, Hold, Reach, Touch},
    snow::Snow,
    throw_of_dice,
};
use oxel_systems::{
    Body, Push, Six, Slot,
    ground::Sliding,
    skin::{Answer, Face, Medium, Skin, meet},
};
use oxel_vehicle::Cargo;
use std::{collections::BTreeMap, ops::Range};

type Vec3 = [f64; 3];

/// A body rests on a column whose mean height is this close to its underside, m.
const NEAR: f64 = 0.004;
/// Least height a solid occupies in a soil column, m.
pub(crate) const STAND: f64 = 1e-6;
/// Snow this thin does not count, m, as everywhere here.
const DUSTING: f64 = 0.004;
/// Friction of snow on what slides through it. Skis and sledges have 0.05 to 0.1,
/// a plough blade 0.1 (Colbeck 1992, CRREL Monograph 92-2).
const SNOW_RUBS: f64 = 0.1;
/// Density to which a blade packs the snow that it pushes along, kg/m³. Ploughed
/// banks have 400 to 500 (Abele 1990, CRREL Monograph 90-3).
pub(crate) const BANK: f64 = 400.;
oxel_systems::params! {
    /// Thresholds that separate soil pushed aside as a bank from soil thrown into
    /// the air or stirred into water by a moving skin.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct SkinThrow {
        /// Froude number squared at which soil starts to clear the bank.
        pub froude_start: f64 = 1., "skin throw froude start" [0.1..=10.0, "", 0.1];
        /// Froude number squared at which all swept soil clears the bank.
        pub froude_full: f64 = 4., "skin throw froude full" [0.5..=20.0, "", 0.1];
        /// Ballistic lift height at which swept soil starts to fly, m.
        pub lift_start_m: f64 = 0.05, "skin throw lift start" [0.0..=1.0, "m", 0.01];
        /// Ballistic lift height at which all swept soil flies, m.
        pub lift_full_m: f64 = 0.45, "skin throw lift full" [0.05..=2.0, "m", 0.05];
        /// Water depth above which swept soil suspends as silt instead of flying, m.
        pub water_cover_m: f64 = 0.004, "skin water cover depth" [0.001..=0.1, "m", 0.001];
        /// Smallest lump worth throwing into the air, m³.
        pub lump_m3: f64 = 2e-6, "skin minimum throw lump" [1e-7..=1e-4, "m³", 1e-6];
    }
}

/// A column as the bodies around see it.
#[derive(Clone, Copy, Default)]
struct Spot {
    /// Tile and cell, and whether there is one.
    at: Option<(u32, u32)>,
    /// Elevation of the surface, m.
    height: f64,
    /// The same with the body in it, as it would be without a body.
    level: f64,
    /// Share of the column that lies under a body, and its underside, m.
    cover: f64,
    low: f64,
    /// The same of what looks up.
    roof: f64,
    high: f64,
    /// Area of the upright faces in it, m², and how high they reach, m.
    wall: f64,
    foot: f64,
    top: f64,
    /// Sums over the open columns around, by their nearness.
    near: [f64; 2],
    /// One more than its place in [`Work::grounds`], and than those of what is pushed
    /// out of its soil and its snow in [`Work::sweeps`].
    ground: u32,
    sweeps: [u32; 2],
}

/// Strength of a column.
struct Ground {
    strata: Strata,
    /// Elevation of the snow and of the soil, m.
    height: f64,
    soil: f64,
    snow: Snow,
    /// Mud, and the depth from which on its pores are full.
    mud: f64,
    sand: f64,
    water: f64,
    table: f64,
}

/// A face in the ground.
#[derive(Clone, Copy, Default)]
struct Held {
    hold: Hold,
    /// m² that touch.
    area: f64,
    /// Below the surface, m.
    depth: f64,
    /// Elevation of its lowest point, m.
    low: f64,
    in_snow: bool,
}

/// What a face pushes out of a column.
#[derive(Clone, Copy, Default)]
struct Sweep {
    column: [i64; 2],
    snow: bool,
    /// m³.
    volume: f64,
    /// Where to, level, times the volume, m³. Shorter where the faces disagree.
    way: [f64; 2],
    /// Down to this elevation, m.
    low: f64,
    /// Depth and speed, times the volume.
    depth: f64,
    speed: f64,
    /// Part of the volume that goes down.
    down: f64,
}

/// Room to work in, kept from one body to the next.
#[derive(Default)]
pub(crate) struct Work {
    low: [i64; 2],
    size: [usize; 2],
    spots: Vec<Spot>,
    /// Which spots hold for now.
    fresh: Vec<u32>,
    epoch: u32,
    /// Columns that a body stands in.
    covered: Vec<[i64; 2]>,
    grounds: Vec<Ground>,
    held: Vec<Held>,
    seen: Vec<(usize, f64)>,
    sweeps: Vec<Sweep>,
    /// Middle of each part, level, and the parts of the faces.
    middles: Vec<[f64; 2]>,
    parts: Vec<Range<usize>>,
}

/// What a body takes up of the columns that it stands in, by the cell.
pub(crate) type Stand = Vec<([i128; 2], f32)>;

struct Bed<'a> {
    land: &'a mut Coupling,
    work: &'a mut Work,
    from: Location,
    grips: Vec<Grip>,
    sliding: Option<Sliding>,
    throw: SkinThrow,
}

fn cell(x: f64) -> i64 {
    (x / CELL).floor() as i64
}
fn level(v: Vec3) -> f64 {
    v[0].hypot(v[2])
}

impl Bed<'_> {
    fn key(&self, [x, z]: [i64; 2]) -> [i128; 2] {
        add(self.from.cell, x.into(), z.into())
    }
    /// Start over around these faces.
    fn clear(&mut self, faces: &[Face]) {
        let work = &mut *self.work;
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for face in faces {
            let half = 0.5 * face.area.sqrt();
            for (k, x) in [face.at[0], face.at[2]].into_iter().enumerate() {
                low[k] = low[k].min(x - half);
                high[k] = high[k].max(x + half);
            }
        }
        work.low = low.map(|x| cell(x) - 4);
        work.size =
            std::array::from_fn(|k| (cell(high[k]) - work.low[k] + 5).clamp(0, 2000) as usize);
        let n = work.size[0] * work.size[1];
        if work.spots.len() < n {
            work.spots.resize(n, Spot::default());
            work.fresh.resize(n, 0);
        }
        work.epoch = work.epoch.wrapping_add(1);
        if work.epoch == 0 {
            work.fresh.fill(0);
            work.epoch = 1;
        }
        work.covered.clear();
        work.grounds.clear();
    }
    fn index(&self, [x, z]: [i64; 2]) -> Option<usize> {
        let ([a, b], [n, m]) = (self.work.low, self.work.size);
        let (x, z) = (usize::try_from(x - a).ok()?, usize::try_from(z - b).ok()?);
        (x < n && z < m).then_some(z * n + x)
    }
    /// The column there. Outside of what was asked for there is none.
    fn spot(&mut self, at: [i64; 2]) -> Option<usize> {
        let i = self.index(at)?;
        if self.work.fresh[i] != self.work.epoch {
            self.work.fresh[i] = self.work.epoch;
            let place = self.land.map.index(self.key(at));
            let height = place.map_or(f64::NEG_INFINITY, |(t, i)| {
                let tile = &self.land.map.patches[t];
                tile.data[i].env.water.bed + tile.stands.get(i).map_or(0., |v| f64::from(*v))
            });
            self.work.spots[i] = Spot {
                at: place.map(|(t, i)| (t as u32, i as u32)),
                height,
                level: height,
                foot: f64::INFINITY,
                top: f64::NEG_INFINITY,
                ..Spot::default()
            };
        }
        Some(i)
    }
    fn height(&mut self, at: [i64; 2]) -> f64 {
        self.spot(at)
            .map_or(f64::NEG_INFINITY, |i| self.work.spots[i].height)
    }
    /// The surface at a place, between the middles of the columns.
    fn level(&mut self, x: f64, z: f64) -> f64 {
        let (u, v) = (x / CELL - 0.5, z / CELL - 0.5);
        let (a, b) = (u.floor(), v.floor());
        let (s, t) = (u - a, v - b);
        let (a, b) = (a as i64, b as i64);
        let (mut sum, mut share) = (0., 0.);
        for (i, j, w) in [
            (0, 0, (1. - s) * (1. - t)),
            (1, 0, s * (1. - t)),
            (0, 1, (1. - s) * t),
            (1, 1, s * t),
        ] {
            let h = self
                .spot([a + i, b + j])
                .map_or(f64::NEG_INFINITY, |i| self.work.spots[i].level);
            if h.is_finite() {
                sum += w * h;
                share += w;
            }
        }
        if share > 0. {
            sum / share
        } else {
            f64::NEG_INFINITY
        }
    }
    /// Which columns the parts that touch the ground stand in.
    fn cover(&mut self, faces: &[Face]) {
        for face in faces {
            let half = 0.5 * face.area.sqrt();
            let [x, y, z] = face.at;
            let flat = face.out[1].abs();
            let steep = level(face.out);
            if steep > 0.3 {
                // Along the face, as many points as it crosses columns.
                let along = [-face.out[2] / steep, face.out[0] / steep];
                let n = (2. * half / CELL).ceil().max(1.) as usize;
                for k in 0..n {
                    let s = half * ((2 * k + 1) as f64 / n as f64 - 1.);
                    let at = [cell(x + s * along[0]), cell(z + s * along[1])];
                    let Some(i) = self.spot(at) else { continue };
                    let spot = &mut self.work.spots[i];
                    if spot.cover == 0. && spot.roof == 0. && spot.wall == 0. {
                        self.work.covered.push(at);
                    }
                    spot.wall += face.area * steep / n as f64;
                    spot.foot = spot.foot.min(y - half * steep);
                    spot.top = spot.top.max(y + half * steep);
                }
            }
            if flat < 0.05 {
                continue;
            }
            let half = half * flat.sqrt();
            let (a, b) = (
                [cell(x - half), cell(z - half)],
                [cell(x + half), cell(z + half)],
            );
            let over = |c: i64, x: f64| {
                ((c + 1) as f64 * CELL).min(x + half) - (c as f64 * CELL).max(x - half)
            };
            for j in a[1]..=b[1] {
                for i in a[0]..=b[0] {
                    let share = over(i, x).max(0.) * over(j, z).max(0.) / (CELL * CELL);
                    if share <= 0. {
                        continue;
                    }
                    let Some(k) = self.spot([i, j]) else { continue };
                    let spot = &mut self.work.spots[k];
                    if spot.cover == 0. && spot.roof == 0. && spot.wall == 0. {
                        self.work.covered.push([i, j]);
                    }
                    if face.out[1] < 0. {
                        spot.cover += share;
                        spot.low += share * y;
                    } else {
                        spot.roof += share;
                        spot.high += share * y;
                    }
                }
            }
        }
        for k in 0..self.work.covered.len() {
            let i = self
                .index(self.work.covered[k])
                .expect("covered columns lie in the window");
            let spot = &mut self.work.spots[i];
            spot.low = if spot.cover > 0. {
                spot.low / spot.cover
            } else {
                f64::INFINITY
            };
            spot.high = if spot.roof > 0. {
                spot.high / spot.roof
            } else {
                f64::INFINITY
            };
            spot.cover = spot.cover.min(1.);
            // Out of the hole that it left, or not down yet.
            if spot.height < spot.low - NEAR {
                (spot.cover, spot.low) = (0., f64::INFINITY);
            }
        }
    }
    /// How high the ground stands where a body is in it.
    fn fill(&mut self) {
        let Some(&first) = self.work.covered.first() else {
            return;
        };
        let (mut low, mut high) = (first, first);
        for at in &self.work.covered {
            for k in 0..2 {
                low[k] = low[k].min(at[k]);
                high[k] = high[k].max(at[k]);
            }
        }
        let most = 0.5;
        // Columns that lie open tell their own level.
        for k in 0..self.work.covered.len() {
            let i = self
                .index(self.work.covered[k])
                .expect("covered columns lie in the window");
            let spot = &mut self.work.spots[i];
            if spot.cover > 0. && spot.cover < most {
                spot.level = spot.alone();
            }
        }
        // From there to the others, along each axis both ways.
        for axis in 0..2 {
            let other = 1 - axis;
            for line in low[other]..=high[other] {
                for back in [false, true] {
                    let mut open: Option<(f64, i64)> = None;
                    for step in 0..high[axis] - low[axis] + 3 {
                        let mut at = [line; 2];
                        at[axis] = if back {
                            high[axis] + 1 - step
                        } else {
                            low[axis] - 1 + step
                        };
                        let Some(i) = self.spot(at) else { continue };
                        let spot = &mut self.work.spots[i];
                        if spot.cover < most {
                            open = spot.level.is_finite().then_some((spot.level, step));
                        } else if let Some((height, since)) = open {
                            let w = 1. / (step - since) as f64;
                            spot.near[0] += w * height;
                            spot.near[1] += w;
                        }
                    }
                }
            }
        }
        for k in 0..self.work.covered.len() {
            let i = self
                .index(self.work.covered[k])
                .expect("covered columns lie in the window");
            let spot = &mut self.work.spots[i];
            if spot.cover < most {
                continue;
            }
            let around = if spot.near[1] > 0. {
                spot.near[0] / spot.near[1]
            } else {
                spot.height
            };
            let thick = spot.cover * (spot.high - spot.low);
            spot.level = if spot.high < around && spot.height + thick >= spot.high - NEAR {
                // Deep in the ground, with soil on top.
                spot.height + thick
            } else {
                let own = 2. * (1. - spot.cover);
                2. * (spot.height - spot.cover * spot.low) + (1. - own) * around
            }
            .max(spot.height);
        }
    }
    fn ground(&mut self, i: usize) -> Option<usize> {
        let spot = self.work.spots[i];
        if spot.ground > 0 {
            return Some(spot.ground as usize - 1);
        }
        let (t, c) = spot.at?;
        let cell = &self.land.map.patches[t as usize].data[c as usize];
        let profile = cell.profile();
        self.work.grounds.push(Ground {
            strata: profile.strata_with(&self.land.soil),
            height: cell.env.water.bed,
            soil: cell.layer.height(),
            snow: cell.env.snow_with(
                self.land.map.now,
                &self.land.soil.snow_age,
                &self.land.soil.snow_bonds,
            ),
            mud: cell.layer.fractions()[3],
            sand: cell.layer.fractions()[1],
            water: cell.env.water.depth,
            table: profile.table,
        });
        self.work.spots[i].ground = self.work.grounds.len() as u32;
        Some(self.work.grounds.len() - 1)
    }
    /// How a face is held whose middle is `depth` below the surface.
    fn hold(&mut self, face: &Face, depth: f64, reach: Reach, grip: Grip) -> Option<(Hold, bool)> {
        let [x, y, z] = face.at;
        let ahead = [cell(x + face.out[0] * CELL), cell(z + face.out[2] * CELL)];
        let own = self.spot([cell(x), cell(z)]);
        let i = self
            .spot(ahead)
            .filter(|i| self.work.spots[*i].at.is_some())
            .or(own)?;
        let cover = self.work.spots[i].cover;
        let g = self.ground(i)?;
        let ground = &self.work.grounds[g];
        // The same soil may lie under more than its own column has now.
        let own = (ground.height - (y.max(ground.height - depth))).max(0.);
        let surcharge = (depth - own).max(0.);
        let below = ground.soil - (ground.height - own);
        let strong = |z: f64| {
            let mut soil = ground.strata.at(z.max(1e-6));
            let floats = if z >= ground.table { 1000. } else { 0. };
            soil.stress += surcharge * (soil.density - floats).max(0.) * G;
            soil
        };
        let soaked = |z: f64| if z >= ground.table { ground.mud } else { 0. };
        if below < 0. && ground.snow.depth > DUSTING {
            let down = (-face.out[1]).clamp(0., 1.);
            let under = ground.snow.carries_under_with(
                cover.max(0.05),
                &self.land.soil.snow_press,
                &self.land.soil.snow_bonds,
            );
            let crush = under
                + (ground.snow.hardness_with(&self.land.soil.snow_bonds) - under)
                    * (1. - down * down);
            let snow = Hold::snow(crush, ground.snow.density(), grip.rubs * 2. * SNOW_RUBS);
            // Packed hard enough it hands the load on to the soil.
            let bearing = Bearing::new(strong(0.), reach).hold_with(
                face.out,
                grip,
                soaked(0.),
                &self.land.soil.plough,
            );
            return Some(if down > 0.5 && bearing.head() < snow.head() {
                (bearing, false)
            } else {
                (snow, true)
            });
        }
        let below = below.max(0.);
        let soil = strong(below);
        let grip = self.sliding.map_or(grip, |slide| {
            let hard = below.max(1e-6) > ground.strata.depth();
            let share = if hard { 1. } else { ground.sand };
            let [dry, wet] = if hard { slide.hard } else { slide.sand };
            let film = (ground.water / slide.film.max(f64::EPSILON)).clamp(0., 1.);
            let rub = dry + (wet - dry) * film;
            // The strength of rock and capillary bonds between sand grains still
            // carry the load. They do not bond a smooth plate to the bed.
            Grip {
                rubs: (1. - share) * grip.rubs + share * rub / soil.friction.max(0.02),
                sticks: (1. - share) * grip.sticks,
            }
        });
        Some((
            Bearing::new(soil, reach).hold_with(
                face.out,
                grip,
                soaked(below),
                &self.land.soil.plough,
            ),
            false,
        ))
    }
    /// Add a share of what a face sweeps up to what leaves a column.
    fn sweep(&mut self, column: [i64; 2], snow: bool, part: &Sweep, share: f64) {
        let Some(i) = self.spot(column) else { return };
        let (spot, sweeps) = (&mut self.work.spots[i], &mut self.work.sweeps);
        let place = &mut spot.sweeps[usize::from(snow)];
        if *place == 0 {
            sweeps.push(Sweep {
                column,
                snow,
                low: f64::INFINITY,
                ..Sweep::default()
            });
            *place = sweeps.len() as u32;
        }
        let s = &mut sweeps[*place as usize - 1];
        s.volume += share * part.volume;
        s.way = [
            s.way[0] + share * part.way[0],
            s.way[1] + share * part.way[1],
        ];
        s.low = s.low.min(part.low);
        s.depth += share * part.depth;
        s.speed += share * part.speed;
        s.down += share * part.down;
    }
    /// Move what the faces have swept up since the last look.
    fn shove(&mut self) {
        let sweeps = std::mem::take(&mut self.work.sweeps);
        for sweep in &sweeps {
            self.push_out(sweep);
        }
        self.work.sweeps = sweeps;
        self.work.sweeps.clear();
    }
    fn push_out(&mut self, sweep: &Sweep) {
        let size = sweep.way[0].hypot(sweep.way[1]);
        let way = if size > 1e-3 * sweep.volume {
            sweep.way.map(|v| v / size)
        } else {
            [0.; 2]
        };
        let ahead = [
            sweep.column[0] + (way[0] * std::f64::consts::SQRT_2).round() as i64,
            sweep.column[1] + (way[1] * std::f64::consts::SQRT_2).round() as i64,
        ];
        let depth = (sweep.depth / sweep.volume).max(0.);
        let speed = sweep.speed / sweep.volume;
        // A blade that has crossed half of its column finds the rest in the next.
        let mut left = sweep.volume;
        for column in [sweep.column, ahead] {
            if left <= 1e-12 {
                break;
            }
            let Some((t, i)) = self.land.map.index(self.key(column)) else {
                continue;
            };
            let cover = self.index(column).map_or(1., |i| self.work.spots[i].cover);
            let now = self.land.map.now;
            let tile = &mut self.land.map.patches[t];
            let area = tile.area();
            let cell = &mut tile.data[i];
            let top = if sweep.snow {
                cell.env.water.bed
            } else {
                cell.layer.height()
            };
            let deep = (left / area).min(top - sweep.low);
            if deep <= 0. {
                continue;
            }
            let (taken, friction) = if sweep.snow {
                // What lies below gets denser where it is.
                let down = (sweep.down / sweep.volume).clamp(0., 1.);
                cell.env.sink_in_snow_with(
                    deep * down,
                    cover,
                    now,
                    &self.land.soil.snow_bonds,
                    &self.land.soil.snow_age,
                );
                let aside = (deep * (1. - down)).min(cell.env.snow_depth);
                left = 0.;
                (
                    if aside > 0. {
                        cell.cut(aside)
                    } else {
                        Taken::default()
                    },
                    0.5,
                )
            } else {
                let friction = cell.layer.rest_slope();
                let taken = cell.cut_soil(deep, Taken::default());
                left -= taken.depth * area;
                (taken, friction)
            };
            self.wake(t, i, sweep.snow);
            if taken.soil != [0.; 4] || taken.snow_swe > 0. {
                self.put_down(&taken, column, area, way, depth, speed, friction);
            }
        }
    }
    fn wake(&mut self, t: usize, i: usize, snow: bool) {
        let map = &mut self.land.map;
        let tile = &mut map.patches[t];
        tile.data[i].sync();
        tile.touch_cell(map.serial, i);
        if snow {
            map.replan |= !tile.snow_active;
            tile.disturb_snow(i);
        } else {
            map.replan |= !tile.soil_active;
            tile.disturb(i);
        }
        map.replan |= tile.awake <= 0.;
        tile.awake = 1.;
    }
    /// What left a column comes up ahead of the body or flies off.
    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    fn put_down(
        &mut self,
        taken: &Taken,
        from: [i64; 2],
        area: f64,
        way: [f64; 2],
        depth: f64,
        speed: f64,
        friction: f64,
    ) {
        let middle = |c: i64| (c as f64 + 0.5) * CELL;
        let steep = std::f64::consts::FRAC_PI_4 - 0.5 * friction.atan();
        let cfg = self.throw;
        let deep = depth.max(0.01);
        let froude = speed * speed / (G * deep);
        let f_hi = cfg.froude_full.max(cfg.froude_start + 1e-6);
        let by_depth = ((froude - cfg.froude_start) / (f_hi - cfg.froude_start)).clamp(0., 1.);
        // Ballistic lift height (v sin(steep))² / (2 g), reusing `froude`.
        let lift = 0.5 * froude * deep * steep.sin().powi(2);
        let l_hi = cfg.lift_full_m.max(cfg.lift_start_m + 1e-6);
        let by_speed = ((lift - cfg.lift_start_m) / (l_hi - cfg.lift_start_m)).clamp(0., 1.);
        let flies = by_depth.min(by_speed);
        let from_place = self.land.map.index(self.key(from));
        let from_wet = from_place
            .filter(|&(t, i)| self.land.map.patches[t].data[i].env.water.depth > cfg.water_cover_m);
        // Without a side to go to it goes to all four.
        let ways: &[[f64; 2]] = if way == [0.; 2] {
            &[[1., 0.], [-1., 0.], [0., 1.], [0., -1.]]
        } else {
            &[way]
        };
        // The wedge that breaks out reaches this far.
        let far = (depth / steep.tan()).max(CELL);
        for way in ways {
            let share = 1. / ways.len() as f64;
            let at = |k: f64| {
                [
                    cell(middle(from[0]) + way[0] * k * CELL),
                    cell(middle(from[1]) + way[1] * k * CELL),
                ]
            };
            // First past the body itself.
            let most = self.work.size[0].max(self.work.size[1]) + 2;
            let open = (1..most).find(|k| {
                let at = at(*k as f64);
                at != from
                    && self.index(at).is_none_or(|i| {
                        self.work.fresh[i] != self.work.epoch || self.work.spots[i].cover < 0.5
                    })
            });
            let open = open.unwrap_or(1) as f64;
            let n = (far / CELL).ceil().clamp(1., 24.) as usize;
            let weight =
                |k: usize| (1. - (k as f64 + 0.5) * CELL / far).max(if k == 0 { 0.05 } else { 0. });
            let sum: f64 = (0..n).map(weight).sum();
            let mut left = Taken {
                soil: taken.soil.map(|v| v * share),
                pore_water: taken.pore_water * share,
                snow_swe: taken.snow_swe * share,
                snow_liquid: taken.snow_liquid * share,
                ..*taken
            };
            if flies > 0. {
                let edge = at(open);
                let edge_wet = self.land.map.index(self.key(edge)).filter(|&(t, i)| {
                    self.land.map.patches[t].data[i].env.water.depth > cfg.water_cover_m
                });
                if let Some(wet_place) = edge_wet.or(from_wet) {
                    // Under water, swept sand, silt and clay suspend into the water column
                    // instead of flying into the air; gravel and snow stay in the bed heap.
                    self.suspend_silt(&mut left, flies, area, wet_place, *way, speed);
                } else if self.throw(taken, share * flies, edge, area, *way, speed, steep) {
                    let keep = 1. - flies;
                    left.soil = left.soil.map(|v| v * keep);
                    left.pore_water *= keep;
                    left.snow_swe *= keep;
                    left.snow_liquid *= keep;
                }
            }
            let has_heap = left.soil != [0.; 4] || left.snow_swe > 0. || left.pore_water > 0.;
            for k in (0..n).filter(|_| has_heap) {
                let part = weight(k) / sum;
                if part <= 0. {
                    continue;
                }
                let to = at(open + k as f64);
                let (to, place) = match self.land.map.index(self.key(to)) {
                    Some(place) => (to, place),
                    None => (from, from_place.expect("it was cut out of this column")),
                };
                let moved = [0, 1].map(|k| (to[k] - from[k]) as f64 * CELL);
                self.heap(&left, part * area, place, moved);
            }
        }
    }
    /// Suspend swept sand, silt and clay into covering water instead of throwing
    /// them into the air. Gravel and snow remain in `left` to heap on the bed.
    fn suspend_silt(
        &mut self,
        left: &mut Taken,
        share: f64,
        area: f64,
        (t, i): (usize, usize),
        way: [f64; 2],
        speed: f64,
    ) {
        let fine_before: f64 = left.soil[1..].iter().sum();
        if fine_before <= 0. {
            return;
        }
        let tile = &mut self.land.map.patches[t];
        let whole = tile.area();
        let scale = share * area / whole;
        let soil_before: f64 = left.soil.iter().sum();
        let pore_share = if soil_before > 0. {
            fine_before / soil_before
        } else {
            0.
        };
        let cell = &mut tile.data[i];
        let mut suspended = 0.;
        let mut silt = [0.; 4];
        for k in 1..4 {
            let depth = left.soil[k] * scale;
            if depth <= 0. {
                continue;
            }
            cell.env.suspend(k, depth);
            silt[k] = depth;
            suspended += depth;
            left.soil[k] *= 1. - share;
        }
        let pore_moved = left.pore_water * share * pore_share;
        if pore_moved > 0. {
            cell.env.pore_water += pore_moved * area / whole;
            crate::edit::expel_excess_pores(cell, &mut tile.wet);
            left.pore_water -= pore_moved;
        }
        if suspended > 0. {
            let solid_mass = (1..4)
                .map(|k| silt[k] * whole * oxel_soil::BULK_DENSITY[k])
                .sum::<f64>();
            let given = cell
                .env
                .add_impulse(whole, way.map(|w| w * speed * solid_mass));
            cell.sync();
            self.land.map.replan |= tile.take_in(
                self.land.map.serial,
                i,
                0.,
                suspended * whole,
                given[0].hypot(given[1]) / 1000.,
            );
            self.wake(t, i, false);
        }
    }
    /// Put down what `area` m² of a cut hold.
    fn heap(&mut self, taken: &Taken, area: f64, (t, i): (usize, usize), moved: [f64; 2]) {
        let now = self.land.map.now;
        let tile = &mut self.land.map.patches[t];
        let whole = tile.area();
        let share = area / whole;
        let cell = &mut tile.data[i];
        if taken.soil != [0.; 4] {
            let was = cell.layer.depth();
            cell.heap(taken, share, moved, &mut tile.wet);
            let rose = cell.layer.depth() - was;
            tile.rubble.breaks(i, cell.layer.height(), rose);
        }
        if taken.snow_swe > 0. {
            let cargo = snow_of(taken, area, [0.; 3], [0.; 3]);
            crate::cargo::deposit_snow(cell, &cargo, whole, moved, now, &self.land.soil);
            cell.env.snow_liquid += taken.snow_liquid * share;
        }
        self.wake(t, i, taken.snow_swe > 0.);
    }
    /// Let it fly. Says whether it does.
    #[expect(
        clippy::too_many_arguments,
        reason = "each one is a different part of the world, and they are lent apart"
    )]
    fn throw(
        &mut self,
        taken: &Taken,
        share: f64,
        to: [i64; 2],
        area: f64,
        way: [f64; 2],
        speed: f64,
        steep: f64,
    ) -> bool {
        let volume = taken.soil.iter().sum::<f64>() * share * area;
        if volume < self.throw.lump_m3 && taken.snow_swe * share * area < self.throw.lump_m3 {
            return false;
        }
        let Some((t, i)) = self.land.map.index(self.key(to)) else {
            return false;
        };
        let tile = &mut self.land.map.patches[t];
        let seed = self.land.debris.number();
        let [turn, lift, pace] = [0, 1, 2].map(|k| throw_of_dice(seed, k));
        let (sin, cos) = (steep * (1. + 0.3 * lift)).sin_cos();
        let u = speed * (1. + 0.15 * pace);
        let velocity = [
            u * cos * (way[0] - 0.25 * turn * way[1]),
            u * sin,
            u * cos * (way[1] + 0.25 * turn * way[0]),
        ];
        let position = [(to[0] as f64 + 0.5) * CELL, 0., (to[1] as f64 + 0.5) * CELL];
        let position = [position[0], tile.data[i].env.water.bed + 0.02, position[2]];
        // The water in its pores cannot fly along. It stays where the soil was.
        tile.data[i].env.pore_water += taken.pore_water * share * area / tile.area();
        crate::edit::expel_excess_pores(&mut tile.data[i], &mut tile.wet);
        if volume > 0. {
            let mut lump = Grain::new(position, velocity, taken.soil.map(|v| v * share * area));
            lump.moisture = taken.moisture;
            let radius = volume.cbrt();
            let release = TreadRelease {
                omega: speed / radius.max(CELL),
                radius: radius.max(CELL),
                extent: [CELL; 2],
                axle: [way[1], 0., -way[0]],
                tangent: [0., 1., 0.],
                stress_pa: 0.,
            };
            self.land
                .debris
                .blast(self.from, lump, release, CELL * CELL, 0.25);
        }
        if taken.snow_swe > 0. {
            let tile = &mut self.land.map.patches[t];
            tile.data[i].env.snow_liquid += taken.snow_liquid * share * area / tile.area();
            self.land
                .debris
                .shed_snow(self.from, snow_of(taken, share * area, position, velocity));
        }
        self.wake(t, i, taken.snow_swe > 0.);
        true
    }
}

fn snow_of(taken: &Taken, area: f64, point: Vec3, velocity: Vec3) -> Cargo {
    let density = 1000. * taken.snow_swe / taken.depth.max(1e-9);
    Cargo {
        point,
        velocity,
        snow_kg: 1000. * taken.snow_swe * area,
        snow_density: density.max(BANK),
        snow_temperature: taken.snow_temperature,
        snow_grain: taken.snow_grain,
        ..Cargo::default()
    }
}

impl Spot {
    /// Level of the open part of a column that a body covers in part.
    fn alone(&self) -> f64 {
        let buried = self.height + self.cover * (self.high - self.low);
        if buried >= self.high {
            return buried;
        }
        (self.height - self.cover * self.low) / (1. - self.cover)
    }
}

impl Medium for Bed<'_> {
    const STRIDE: f64 = 0.02;
    fn look(&mut self, faces: &[Face], parts: &[Range<usize>], inside: &mut Vec<usize>) {
        self.shove();
        self.clear(faces);
        self.work.held.clear();
        self.work.held.resize(faces.len(), Held::default());
        self.work.parts = parts.to_vec();
        // Parts that may touch the ground.
        let mut touches = Vec::with_capacity(parts.len());
        for part in parts {
            touches.push(part.clone().any(|i| {
                let f = &faces[i];
                let low = f.at[1] - 0.5 * f.area.sqrt() * level(f.out) - NEAR;
                low < self.height([cell(f.at[0]), cell(f.at[2])])
                    || low
                        < self.height([
                            cell(f.at[0] + f.out[0] * CELL),
                            cell(f.at[2] + f.out[2] * CELL),
                        ])
            }));
        }
        for (part, _) in parts.iter().zip(&touches).filter(|p| *p.1) {
            self.cover(&faces[part.clone()]);
        }
        self.fill();
        self.work.middles.clear();
        for (k, part) in parts.iter().enumerate() {
            self.work.seen.clear();
            let (mut middle, mut weight) = ([0.; 2], 0.);
            for i in part.clone().filter(|_| touches[k]) {
                let f = &faces[i];
                let half = 0.5 * f.area.sqrt() * level(f.out);
                let surface = self.level(f.at[0] + f.out[0] * CELL, f.at[2] + f.out[2] * CELL);
                let low = f.at[1] - half;
                let mut share = if half > 1e-9 {
                    ((surface - low) / (2. * half)).clamp(0., 1.)
                } else {
                    f64::from(surface > low)
                };
                if f.out[1] < -0.3 {
                    // Something has to lie under it.
                    let own = self
                        .spot([cell(f.at[0]), cell(f.at[2])])
                        .map(|i| self.work.spots[i]);
                    share *= own.map_or(0., |s| {
                        if s.cover > 0. {
                            (1. + (s.height - s.low) / NEAR).clamp(0., 1.)
                        } else {
                            f64::from(s.height > low)
                        }
                    });
                }
                if share <= 0. {
                    continue;
                }
                let depth = if share < 1. && half > 1e-9 {
                    0.5 * (surface - low).min(2. * half)
                } else {
                    surface - f.at[1]
                };
                self.work.held[i] = Held {
                    area: share * f.area,
                    depth: depth.max(0.),
                    low,
                    ..Held::default()
                };
                self.work.seen.push((i, depth.max(0.)));
                middle = [middle[0] + f.area * f.at[0], middle[1] + f.area * f.at[2]];
                weight += f.area;
            }
            self.work
                .middles
                .push(middle.map(|v| v / weight.max(1e-12)));
            if self.work.seen.is_empty() {
                continue;
            }
            let touch = |&(i, depth): &(usize, f64)| {
                let Face { at, out, area, .. } = faces[i];
                Touch {
                    at,
                    out,
                    area,
                    depth,
                }
            };
            let reach = Reach::of(self.work.seen.iter().map(touch));
            for s in 0..self.work.seen.len() {
                let (i, depth) = self.work.seen[s];
                if let Some((hold, in_snow)) = self.hold(&faces[i], depth, reach, self.grips[k]) {
                    let held = &mut self.work.held[i];
                    (held.hold, held.in_snow) = (hold, in_snow);
                    inside.push(i);
                }
            }
        }
    }
    fn answer(&self, index: usize, face: &Face) -> Answer {
        let held = &self.work.held[index];
        Answer {
            still: [0.; 3],
            drag: held
                .hold
                .push_with(face.out, face.velocity, &self.land.soil.plough)
                .map(|p| p * held.area),
        }
    }
    fn book(&mut self, index: usize, face: &Face, impulse: Vec3, dt: f64) {
        for k in 0..3 {
            self.land.trace.ground_impulse_ns[k] -= impulse[k];
        }
        for j in 0..2 {
            self.land.trace.substrate_ns[j] -= impulse[2 * j];
        }
        let held = self.work.held[index];
        let ahead = (0..3).map(|k| face.velocity[k] * face.out[k]).sum::<f64>();
        let volume = held.area * ahead * dt;
        if volume <= 0. {
            return;
        }
        let part = self.work.parts.partition_point(|p| p.end <= index);
        let [x, _, z] = face.at;
        let steep = level(face.out);
        let half = 0.5 * face.area.sqrt();
        // A face that goes down pushes the soil away from the middle of the body.
        let away = {
            let d = [
                x - self.work.middles[part][0],
                z - self.work.middles[part][1],
            ];
            let size = d[0].hypot(d[1]);
            if size > 1e-6 {
                d.map(|v| v / size)
            } else {
                [0.; 2]
            }
        };
        let down = (-face.out[1]).max(0.);
        let way = [face.out[0] + down * away[0], face.out[2] + down * away[1]];
        let low = held.low;
        let part = Sweep {
            volume,
            way: way.map(|w| volume * w),
            low,
            depth: volume * held.depth,
            speed: volume * ahead,
            down: volume * down * down,
            ..Sweep::default()
        };
        let mut add = |column: [i64; 2], share: f64| self.sweep(column, held.in_snow, &part, share);
        if steep > 0.7 {
            let along = [-face.out[2] / steep, face.out[0] / steep];
            let n = (2. * half / CELL).ceil().max(1.) as usize;
            for k in 0..n {
                let s = half * ((2 * k + 1) as f64 / n as f64 - 1.);
                add(
                    [cell(x + s * along[0]), cell(z + s * along[1])],
                    1. / n as f64,
                );
            }
        } else {
            let half = half * face.out[1].abs().sqrt();
            let over = |c: i64, x: f64| {
                (((c + 1) as f64 * CELL).min(x + half) - (c as f64 * CELL).max(x - half)).max(0.)
                    / (2. * half)
            };
            for j in cell(z - half)..=cell(z + half) {
                for i in cell(x - half)..=cell(x + half) {
                    let share = over(i, x) * over(j, z);
                    if share > 0. {
                        add([i, j], share);
                    }
                }
            }
        }
    }
}

/// Who has a skin in the ground: a guest or a body by its slot.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub(crate) enum Who {
    Guest(u64),
    Slot(u64),
}

/// What is known about a body from the last time.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Record {
    /// Tick in which it was here last.
    seen: u64,
    stand: Stand,
    /// Tiles around it as long as it is near the ground.
    tiles: Vec<[i128; 2]>,
    /// The last question and its answer, and the last change of the ground there.
    bodies: Vec<Body>,
    due: Vec<Push>,
    pushes: Vec<Push>,
    stamp: u64,
    sliding: Option<Sliding>,
    /// Its twist in the next tick if nothing but what is known pushes it, and the
    /// length of this one.
    expects: Option<(Six, f64)>,
}
impl Record {
    /// Whether nothing has changed since the last answer, down to what nobody feels.
    fn holds(&self, bodies: &[Body], due: &[Push], stamp: u64) -> bool {
        const FELT: f64 = 1e-6;
        let near =
            |a: &[f64], b: &[f64], by: f64| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by);
        let same = |(a, b): (&Body, &Body)| {
            near(&a.at.relative_to(b.at), &[0.; 3], FELT)
                && near(&a.turn, &b.turn, FELT)
                && near(&b.twist, &[0.; 6], FELT)
                && near(&a.free, &b.free, FELT)
                && a.mobility == b.mobility
        };
        let pushed = |(a, b): (&Push, &Push)| {
            near(
                &a.six,
                &b.six,
                FELT * a.six.iter().fold(1., |m: f64, v| m.max(v.abs())),
            )
        };
        self.stamp == stamp
            && self.bodies.len() == bodies.len()
            && self.due.len() == due.len()
            && self.bodies.iter().zip(bodies).all(same)
            && self.due.iter().zip(due).all(pushed)
    }
}

/// All bodies that the ground meets by their skin.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Skins {
    #[serde(skip)]
    work: Work,
    records: BTreeMap<Who, Record>,
}

impl Coupling {
    /// Let the ground push a body with a skin for `dt` seconds, and give way to it.
    pub(crate) fn press_skin(
        &mut self,
        who: Who,
        (skin, sliding): (&Skin, Option<Sliding>),
        bodies: &[Body],
        due: &[Push],
        dt: f64,
    ) -> Vec<Push> {
        let mut skins = std::mem::take(&mut self.skins);
        let record = skins.records.entry(who).or_default();
        record.seen = self.map.serial;
        let still = |six: &Six| *six == [0.; 6];
        if bodies.iter().all(|b| still(&b.twist) && still(&b.free))
            && due.iter().all(|p| still(&p.six))
        {
            // The ground only holds against what moves or is about to.
            self.skins = skins;
            return bodies
                .iter()
                .map(|b| Push {
                    axes: b.at.chart,
                    six: [0.; 6],
                })
                .collect();
        }
        let mut near = Vec::new();
        for (part, body) in skin.parts.iter().zip(bodies) {
            let (at, reach) = (body.at, part.form.reach());
            let far = [
                [0., 0.],
                [reach, reach],
                [reach, -reach],
                [-reach, reach],
                [-reach, -reach],
            ];
            let ground =
                far.map(|[x, z]| self.map.full(at.translated([x, 0., z]).cell).env.water.bed);
            if at.local[1] - reach < ground.into_iter().fold(f64::NEG_INFINITY, f64::max) + 0.5 {
                let more: Vec<_> = Atlas::around(at, reach + 0.5)
                    .filter(|t| !near.contains(t))
                    .collect();
                near.extend(more);
            }
        }
        near.sort_unstable();
        if record.tiles != near {
            for key in &near {
                if self
                    .map
                    .ids
                    .get(key)
                    .is_none_or(|&i| self.map.patches[i].level > 0 || !self.map.patches[i].active)
                {
                    self.map.ensure(*key, 0);
                }
            }
            record.tiles = near;
        }
        if record.tiles.is_empty() {
            self.map.unstand(&mut record.stand);
            record.pushes = bodies
                .iter()
                .map(|b| Push {
                    axes: b.at.chart,
                    six: [0.; 6],
                })
                .collect();
        } else if record.sliding != sliding
            || !record.holds(bodies, due, self.map.changed(&record.tiles))
        {
            record.sliding = sliding;
            record.pushes = self.meet_skin(
                &mut skins.work,
                &mut record.stand,
                (skin, sliding),
                bodies,
                due,
                dt,
            );
            record.bodies = bodies.to_vec();
            record.due = due.to_vec();
            record.stamp = self.map.changed(&record.tiles);
        }
        let pushes = record.pushes.clone();
        self.skins = skins;
        pushes
    }
    /// The same for a body in the graph. Joints and other bodies push it too, and the
    /// ground hears of that only from how it moved, a tick late. What pulls it then
    /// goes on, as a rope does, so that counts for the next tick as well. Otherwise it
    /// would get away a little in every tick, whatever holds it.
    pub(crate) fn press_slot(
        &mut self,
        slot: Slot,
        skin: &Skin,
        bodies: &[Body],
        due: &[Push],
        dt: f64,
    ) -> Vec<Push> {
        let who = Who::Slot(slot.index().into());
        // What a propeller hands on to its body is up to its owner.
        let [one] = *bodies else {
            return self.press_skin(who, (skin, None), bodies, due, dt);
        };
        let more = self.skins.records.get(&who).and_then(|r| r.expects).map_or(
            [0.; 6],
            |(twist, last)| {
                let more: Six = std::array::from_fn(|k| (one.twist[k] - twist[k]) * dt / last);
                if more.iter().any(|v| v.abs() > 1e-9) {
                    more
                } else {
                    [0.; 6]
                }
            },
        );
        let told = Body {
            free: std::array::from_fn(|k| one.free[k] + more[k]),
            ..one
        };
        let pushes = self.press_skin(who, (skin, None), &[told], due, dt);
        let six: Six =
            std::array::from_fn(|k| pushes[0].six[k] + due.first().map_or(0., |p| p.six[k]));
        let gain =
            |k: usize| one.free[k] + (0..6).map(|j| one.mobility[k][j] * six[j]).sum::<f64>();
        let record = self
            .skins
            .records
            .get_mut(&who)
            .expect("it was here just now");
        record.expects = Some((std::array::from_fn(|k| one.twist[k] + gain(k)), dt));
        pushes
    }
    /// Forget those that were not here in the last tick, and keep the ground
    /// around the others at full detail.
    pub(crate) fn leave_skins(&mut self) {
        if self.skins.records.is_empty() && self.map.dug.is_empty() {
            return;
        }
        let mut skins = std::mem::take(&mut self.skins);
        let last = self.map.serial.saturating_sub(1);
        skins.records.retain(|_, r| {
            if r.seen < last {
                self.map.unstand(&mut r.stand);
            }
            r.seen >= last
        });
        let mut dug: Vec<_> = skins
            .records
            .values()
            .flat_map(|r| r.tiles.iter().copied())
            .collect();
        dug.sort_unstable();
        dug.dedup();
        if self.map.dug != dug {
            self.map.dug = dug;
            self.map.replan = true;
        }
        self.skins = skins;
    }
    /// The leading edge of a sliding shape cuts the same wedge as the
    /// face of a hull. It can only move the volume its friction work pays
    /// for at the contact pressure. A stationary load only compacts.
    pub(super) fn sweep_shape(&mut self, c: &oxel_systems::ground::Contact) {
        use oxel_systems::math::{self, cross, scale};

        let [along, across] = [c.slip_speed, c.lateral_speed];
        let slip = math::add(
            scale(c.forward, along),
            scale(cross(c.normal, c.forward), across),
        );
        let speed = level(slip);
        if speed <= 0. || !speed.is_finite() || c.pressure <= 0. {
            return;
        }
        let way = [slip[0] / speed, slip[2] / speed];
        let [f, s] = [along, across].map(|v| v.abs() / along.hypot(across));
        let front = 0.5 * (f * c.length + s * c.width);
        let width = f * c.width + s * c.length;
        let volume = (speed * c.dt * width * c.sinkage).min(c.work / c.pressure);
        if volume <= 0. || !volume.is_finite() {
            return;
        }
        let [x, y, z] = c.point;
        let edge = self
            .origin
            .translated([x + front * way[0], y, z + front * way[1]]);
        let Some((tile, cell)) = self.map.index(edge.cell) else {
            return;
        };
        let bed = &self.map.patches[tile].data[cell];
        let snow = bed.env.snow_depth > DUSTING;
        if !snow && bed.layer.loose_depth() == 0. {
            return;
        }
        // There is no covered interior ahead of this edge.
        let mut bed = Bed {
            land: self,
            work: &mut Work::default(),
            from: Location::at_cell(edge.cell[0], edge.cell[1]),
            grips: Vec::new(),
            sliding: None,
            throw: SkinThrow::default(),
        };
        bed.push_out(&Sweep {
            column: [0; 2],
            snow,
            volume,
            way: way.map(|d| d * volume),
            low: edge.local[1],
            depth: c.sinkage * volume,
            speed: speed * volume,
            down: 0.,
        });
    }
    fn meet_skin(
        &mut self,
        work: &mut Work,
        stand: &mut Stand,
        (skin, sliding): (&Skin, Option<Sliding>),
        bodies: &[Body],
        due: &[Push],
        dt: f64,
    ) -> Vec<Push> {
        self.map.unstand(stand);
        let at = bodies[0].at;
        let from = Location::at_cell(at.cell[0] & !15, at.cell[1] & !15);
        let grips = skin
            .parts
            .iter()
            .map(|p| Grip::rough(p.form.rough))
            .collect();
        let mut bed = Bed {
            land: self,
            work,
            from,
            grips,
            sliding,
            throw: SkinThrow::default(),
        };
        bed.work.sweeps.clear();
        let pushes = meet(&mut bed, skin, bodies, due, from, dt);
        bed.shove();
        bed.stand(stand);
        self.map.stand(stand);
        pushes
    }
}

impl Bed<'_> {
    /// How much of each column the body takes up now.
    fn stand(&mut self, stand: &mut Stand) {
        for k in 0..self.work.covered.len() {
            let at = self.work.covered[k];
            let spot = self.work.spots[self.index(at).expect("covered columns lie in the window")];
            let Some((t, i)) = spot.at else { continue };
            let height = self.land.map.patches[t as usize].data[i as usize]
                .env
                .water
                .bed;
            // As high as the soil beside it, and no higher than the body.
            let mut beside = spot.level;
            for step in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
                let next = self
                    .spot([at[0] + step[0], at[1] + step[1]])
                    .map(|i| self.work.spots[i].level);
                beside = beside.max(next.unwrap_or(f64::NEG_INFINITY));
            }
            let tall = (spot.top - spot.foot).max(1e-3);
            let wall = if spot.foot < height {
                (0.5 * spot.wall / (CELL * tall)).min(1.)
            } else {
                0.
            };
            let up = (spot.level - height).max(wall * (beside.min(spot.top) - height));
            if up > STAND {
                stand.push((self.key(at), up as f32));
            }
        }
    }
}

impl Atlas {
    fn unstand(&mut self, stand: &mut Stand) {
        for (key, up) in stand.drain(..) {
            if let Some((t, i)) = self.index(key)
                && let Some(v) = self.patches[t].stands.get_mut(i)
            {
                *v = (*v - up).max(0.);
            }
        }
    }
    fn stand(&mut self, stand: &Stand) {
        for &(key, up) in stand {
            if let Some((t, i)) = self.index(key) {
                let tile = &mut self.patches[t];
                if tile.level == 0 {
                    tile.stands.resize(tile.data.len(), 0.);
                    tile.stands[i] += up;
                }
            }
        }
    }
    /// The last tick that changed one of these tiles.
    fn changed(&self, tiles: &[[i128; 2]]) -> u64 {
        tiles
            .iter()
            .filter_map(|k| self.ids.get(k))
            .map(|&i| self.patches[i].stamp)
            .max()
            .unwrap_or(0)
    }
    /// The tiles within `reach` m of a place.
    fn around(at: Location, reach: f64) -> impl Iterator<Item = [i128; 2]> {
        let [low, high] = [-reach, reach].map(|r| tile(at.translated([r, 0., r]).cell));
        (low[1]..=high[1]).flat_map(move |z| (low[0]..=high[0]).map(move |x| [x, z]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Domain, Medium};
    use oxel_systems::{
        Body,
        skin::{Form, Skin},
    };

    #[test]
    fn submerged_skin_suspends_silt_and_throws_nothing_into_air() {
        for water_depth in [0.25, 0.5] {
            let mut w = Domain::new_box(
                move |_: [f64; 2]| Column {
                    soil: [0., 0.8, 0.15, 0.05],
                    moisture: 1.,
                    water_level: Some(water_depth),
                    ..Default::default()
                },
                [[-3., -3.], [3., 3.]],
            );
            let start = w.inventory();
            let blade = |k: usize| {
                let half = 0.5 * std::f64::consts::FRAC_PI_2 * k as f64;
                let (sin, cos) = half.sin_cos();
                let (s, c) = (2. * sin * cos, cos * cos - sin * sin);
                Form::block([0.18, 0.01, 0.2], 0.05)
                    .moved([0., 0., sin, cos], [0.11 * c, 0.11 * s, 0.])
            };
            let fan = (1..4).map(blade).fold(blade(0), Form::plus);
            let skin =
                Skin::of(Form::round(&[[0.02, -0.12], [0.02, 0.12]], 0.05)).with(fan, [0., 0., 1.]);
            let at = Location::new(0.01, 0.05, 0.02);
            let dt = 1. / 60.;
            let mut angle = 0_f64;
            let spin = 80.;
            let mut airborne = 0;
            for _ in 0..60 {
                w.step_with(dt, Location::ZERO, |ground, _, dt| {
                    let blades = Body {
                        at,
                        turn: [0., 0., (0.5 * angle).sin(), (0.5 * angle).cos()],
                        twist: [0., 0., 0., 0., 0., spin],
                        ..Body::default()
                    };
                    let hub = Body {
                        at,
                        ..Body::default()
                    };
                    ground.press(3, &skin, &[hub, blades], &[], dt);
                    angle += spin * dt;
                });
                airborne += w
                    .particles()
                    .iter()
                    .filter(|p| p.within == Medium::Air && p.solid_radius > 0.)
                    .count();
            }
            assert_eq!(
                airborne, 0,
                "water {water_depth} m threw {airborne} soil parcels into air"
            );
            let end = w.inventory();
            assert!(
                end.sediment_m3[1] > 1e-5,
                "water {water_depth} m suspended only {} m3 of sand",
                end.sediment_m3[1]
            );
            for j in 0..4 {
                assert!(
                    (end.minerals_m3[j] - start.minerals_m3[j]).abs() < 1e-9,
                    "water {water_depth} m mineral {j} drifted by {}",
                    end.minerals_m3[j] - start.minerals_m3[j]
                );
            }
            assert!(
                (end.water_equivalent_m3() - start.water_equivalent_m3()).abs() < 1e-9,
                "water {water_depth} m drifted by {}",
                end.water_equivalent_m3() - start.water_equivalent_m3()
            );
        }
    }

    #[test]
    fn slow_hull_pushes_a_bank_and_fast_hull_throws_sand() {
        let skin = Skin::of(Form::block([0.2, 0.5, 0.6], 0.1));
        let run = |speed: f64| {
            let mut w = Domain::new_box(
                |_: [f64; 2]| Column {
                    soil: [0., 1.0, 0., 0.],
                    moisture: 0.05,
                    compaction: 0.3,
                    ..Default::default()
                },
                [[-4., -3.], [4., 3.]],
            );
            let start = w.inventory();
            let dt = 1. / 60.;
            let steps = (1.8 / speed / dt).round().max(1.) as usize;
            let mut airborne = 0;
            for k in 0..steps {
                let x = -1.2 + speed * dt * k as f64;
                let body = Body {
                    at: Location::new(x, 0.15, 0.),
                    twist: [speed, 0., 0., 0., 0., 0.],
                    ..Body::default()
                };
                w.step_with(dt, Location::ZERO, |ground, _, dt| {
                    ground.press(1, &skin, &[body], &[Push::default()], dt);
                });
                airborne += w
                    .particles()
                    .iter()
                    .filter(|p| p.within == Medium::Air && p.solid_radius > 0.)
                    .count();
            }
            let end = w.inventory();
            for j in 0..4 {
                assert!(
                    (end.minerals_m3[j] - start.minerals_m3[j]).abs() < 1e-9,
                    "speed {speed} mineral {j} drifted by {}",
                    end.minerals_m3[j] - start.minerals_m3[j]
                );
            }
            let bank = (-12..=12)
                .map(|i| {
                    w.sample(Location::new(0.8 + f64::from(i) * CELL, 0., 0.))
                        .height
                })
                .fold(0_f64, f64::max);
            (airborne, bank)
        };
        let (slow_air, slow_bank) = run(1.2);
        let (fast_air, _) = run(5.0);
        assert_eq!(slow_air, 0, "slow hull threw {slow_air} parcels");
        assert!(slow_bank > 0.02, "slow hull built no bank: {slow_bank} m");
        assert!(fast_air > 0, "fast hull threw nothing");
    }
}
