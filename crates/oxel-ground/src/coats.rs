//! The ground, its snow and its water as something that coated things dip into.
use crate::{Domain, Location, atlas::Key, contact::Coupling, ground::GroundCell, skin::BANK};
use oxel_coat::{
    Air, Bed, Cloud, Coat, Lump, Motion, Piece, Puff, STUFFS, Stock, Stuff, Under, dip, pass,
    settle, splash,
};
use oxel_hydro::{GRAIN_KG_M3, Spray};
use oxel_sky::ground::saturated;
use oxel_soil::{BULK_DENSITY, Grain, pores::WATER_DENSITY};
use oxel_systems::STANDARD_GRAVITY;
use oxel_systems::math::{Quat, add, compose, dot, norm, scale, sub};
use oxel_vehicle::Cargo;
use std::cell::Cell;

type Vec3 = [f64; 3];
const SNOW: usize = Stuff::Snow as usize;
const ICE: usize = Stuff::Ice as usize;
const WATER: usize = Stuff::Water as usize;
const SOOT: usize = Stuff::Soot as usize;
/// Water shallower than this is only wet ground, m.
const FILM: f64 = 1e-3;
/// Fines that have been wetter than this hang together, as a share of their pores.
const JOINS: f64 = 0.25;
/// Crumbs lighter than this fly together, kg.
const CRUMB: f64 = 1e-4;
/// So do all that leave from a box with these sides, m.
const CROWD: f64 = 0.25;
/// Deviation of places that lie all over a side, as a share of it: nearly the root of 1/12.
const EVEN: f64 = 0.25;
/// Friction speed of the air along a body, as a share of its speed: the root of half the
/// usual skin friction.
const FRICTION: f64 = 0.5 * 0.1;
/// The recirculating wake behind a bluff body drives reverse flow straight onto its back,
/// much harder than the grazing boundary layer along its sides (Gaylard and Duncan 2011).
const STIRS: u8 = 12;
/// Kinematic viscosity of air, m²/s.
const VISCOUS: f64 = 1.5e-5;
/// The solid shape of a body lies within so many m of what one sees of it.
const PANELS: f64 = 0.25;
/// Ground down to here takes in the water that wet things leave on it, m.
const SOAKS: f64 = 0.01;
/// A knock is felt over this long, s. A step can be shorter than two bodies take to part.
const KNOCK: f64 = 0.01;

/// How fast eddies bring grains to a wall, m/s, by the friction speed of the air and how
/// fast it takes a grain along, 1/s. Heavy ones shoot through the calm air at the wall and
/// all arrive, fine ones turn back with the eddy (Liu and Agarwal 1974).
fn eddies(friction: f64, drag: f64) -> f64 {
    let lags = friction * friction / (drag * VISCOUS);
    friction * (6e-4 * lags * lags).min(0.14)
}

/// A coat on something of which one knows no more than where it is, step by step.
#[derive(Clone, Debug)]
pub struct Worn {
    pub coat: Coat,
    last: Option<Last>,
}
#[derive(Clone, Copy, Debug)]
struct Last {
    at: Location,
    turn: Quat,
    /// Velocity and spin, once it is known how it moves, and how both change.
    moves: Option<[Vec3; 2]>,
    changes: [Vec3; 2],
}
impl Worn {
    pub fn new(coat: Coat) -> Self {
        Self { coat, last: None }
    }
    /// It comes to another place without a way between the two.
    pub fn moved(&mut self) {
        self.last = None;
        self.coat.moved();
    }
    /// How it came here from where it was `dt` seconds ago, and from where places count.
    fn came(&mut self, at: Location, turn: Quat, gravity: Vec3, dt: f64) -> (Motion, Location) {
        let old = self.last.unwrap_or(Last {
            at,
            turn,
            moves: None,
            changes: [[0.; 3]; 2],
        });
        let [x, y, z, w] = old.turn;
        let moves = [
            scale(at.relative_to(old.at), 1. / dt),
            scale(way(compose(turn, [-x, -y, -z, w])), 1. / dt),
        ];
        let part = 1. - (-dt / KNOCK).exp();
        let changes = std::array::from_fn(|k| {
            let was = old.moves.map_or(moves[k], |m| m[k]);
            let new = scale(sub(moves[k], was), 1. / dt);
            add(old.changes[k], scale(sub(new, old.changes[k]), part))
        });
        self.last = Some(Last {
            at,
            turn,
            moves: self.last.map(|_| moves),
            changes,
        });
        // Elevations count from zero.
        let mut origin = old.at;
        let height = std::mem::take(&mut origin.local[1]);
        let motion = Motion {
            at: [0., height, 0.],
            turn: old.turn,
            velocity: moves[0],
            spin: moves[1],
            pull: sub(gravity, changes[0]),
            twist: changes[1],
        };
        (motion, origin)
    }
}
/// The shorter way around that a turn goes, in radians.
fn way([x, y, z, w]: Quat) -> Vec3 {
    let sine = (x * x + y * y + z * z).sqrt();
    let sign = if w < 0. { -1. } else { 1. };
    let angle = 2. * sine.atan2(w.abs());
    scale(
        [x, y, z],
        sign * if sine > 1e-12 { angle / sine } else { 2. },
    )
}

/// Water actually released to the air. Counting the drops represented by
/// each parcel preserves both the total volume and the rate of arrivals.
#[derive(Clone, Copy, Debug, Default)]
pub struct Discharge {
    /// Mass centre in the world.
    pub at: Location,
    pub kg: f64,
    drops: f64,
}

impl Discharge {
    pub fn join(&mut self, other: Self) {
        if other.kg <= 0. {
            return;
        }
        if self.kg == 0. {
            *self = other;
            return;
        }
        self.kg += other.kg;
        self.drops += other.drops;
        let step = scale(other.at.relative_to(self.at), other.kg / self.kg);
        self.at = self.at.translated(step);
    }
    pub(crate) fn add_spray(&mut self, origin: Location, spray: &Spray) {
        if spray.volume > 0. {
            self.join(Self {
                at: origin.translated(spray.position),
                kg: spray.volume * WATER_DENSITY,
                drops: spray.volume / (std::f64::consts::FRAC_PI_6 * spray.drop_diameter().powi(3)),
            });
        }
    }
    /// Diameter of a drop with the mean volume, m.
    pub fn diameter(&self) -> f64 {
        if self.drops > 0. {
            (self.kg / (WATER_DENSITY * std::f64::consts::FRAC_PI_6 * self.drops)).cbrt()
        } else {
            0.
        }
    }
}

impl Domain {
    /// Give the pickup's body coat its share of this step's spray hits.
    /// Its surface and the collision hull share the pickup's body axes.
    pub fn wet_pickup(&mut self, coat: &mut Coat) {
        self.bed.debris.coat_pickup(coat);
    }

    /// Take this step's discharge from splash impacts on the pickup panels.
    pub fn take_pickup_runoff(&mut self) -> Discharge {
        std::mem::take(&mut self.bed.debris.runoff)
    }

    /// Give back the space kept for what leaves coats when nobody wears one any more.
    pub fn release_coat_scratch(&mut self) {
        self.bed.shed = Vec::new();
    }
    /// Run work with many parallel parts on the threads that step the worlds.
    pub fn share<R: Send>(body: impl FnOnce() -> R + Send) -> R {
        crate::workers::inside(body)
    }
    /// Exchange with the bed in part order. Once a part has its share, its
    /// film can run while the following parts meet the ground. Nothing shed
    /// returns to the bed until all the parts have taken their share.
    pub fn wear_many(&mut self, items: &mut [(&mut Worn, Location, Quat)], dt: f64) -> Discharge {
        let mut runoff = Discharge::default();
        if let [(worn, at, turn)] = items {
            return self.wear(worn, *at, *turn, dt);
        }
        let has_thrown = self.bed.debris.has_thrown();
        let has_floating = self.bed.debris.has_floating();
        let falls = self.falling();
        let has_clouds = falls.rain > 0. || falls.snow > 0.;
        let usual = Air::default();
        let needs_humidity = has_clouds || items.iter().any(|(w, _, _)| !w.coat.is_empty());
        let humidity = if needs_humidity {
            self.outlook().map_or(usual.humidity, |sky| {
                let now = sky.at(self.graph().now());
                (now.q[0] / saturated(now.t[0], now.pressure)) as f32
            })
        } else {
            usual.humidity
        };
        let air_humidity = if falls.rain > 0. { 1. } else { humidity };
        let air_celsius = self.forcing.air_temp_c as f32;
        let air_sun = self.forcing.solar_wm2 as f32;

        let mut shed = vec![(Location::ZERO, Vec::new()); items.len()];
        crate::workers::inside(|| {
            rayon::scope(|scope| {
                for ((worn, at, turn), (from, gone)) in items.iter_mut().zip(&mut shed) {
                    let (at, turn) = (*at, *turn);
                    if let Some(old) = worn.last
                        && worn.coat.is_idle_clean(dt)
                        && !has_thrown
                        && !has_floating
                        && !has_clouds
                    {
                        let shift = norm(at.relative_to(old.at));
                        let dot_q = (0..4).map(|k| turn[k] * old.turn[k]).sum::<f64>().abs();
                        let turned =
                            2. * (1. - dot_q * dot_q).max(0.).sqrt() * worn.coat.surface().reach;
                        if shift + turned < 1e-4 {
                            worn.coat.rest_step(dt);
                            continue;
                        }
                    }
                    let gravity = {
                        let law = self.graph().look(&self.tick.ports.gravity);
                        law.at(at, 0., self.graph().now())
                    };
                    let (motion, origin) = worn.came(at, turn, gravity, dt);
                    let mut bed = self.reach(origin);
                    bed.batch = true;
                    dip(&mut worn.coat, &motion, &mut bed, dt);
                    bed.finish();
                    let now = motion.after(dt);
                    if self.bed.debris.has_thrown() {
                        self.bed.stick(&mut worn.coat, &now, origin, dt);
                    }
                    let body_at = origin.translated(motion.at);
                    let (g_down, wind) = if has_floating || has_clouds || !worn.coat.is_empty() {
                        let g_down = {
                            let law = self.graph().look(&self.tick.ports.gravity);
                            law.down(body_at, self.graph().now())
                        };
                        (g_down, self.wind_at(body_at, 1.))
                    } else {
                        (STANDARD_GRAVITY, [0.; 3])
                    };
                    if has_floating {
                        self.bed
                            .dust(&mut worn.coat, &now, origin, (g_down, wind), dt);
                    }
                    let floats = (g_down / STANDARD_GRAVITY).sqrt();
                    let clouds = [
                        Cloud::shower(falls.rain, wind, g_down),
                        Cloud {
                            stuff: Stuff::Snow,
                            density: falls.snow / floats,
                            velocity: [wind[0], -floats, wind[2]],
                            piece: 0.,
                        },
                    ];
                    let (cloud_start, cloud_end) = match [falls.rain > 0., falls.snow > 0.] {
                        [true, true] => (0, 2),
                        [true, false] => (0, 1),
                        [false, true] => (1, 2),
                        [false, false] => (0, 0),
                    };
                    *from = origin;
                    let coat = &mut worn.coat;
                    scope.spawn(move |_| {
                        let air = Air {
                            wind,
                            celsius: air_celsius,
                            humidity: air_humidity,
                            sun: air_sun,
                            clouds: &clouds[cloud_start..cloud_end],
                        };
                        coat.step(&motion, &air, dt, gone);
                    });
                }
            });
        });
        for (origin, mut gone) in shed {
            if !gone.is_empty() {
                runoff.join(self.bed.scatter(origin, &mut gone));
            }
        }
        runoff
    }
    /// The same as [`Self::act_on`] for something that is here now, whoever moved it. Call
    /// it after each step. What turns by more than half a turn in one needs `act_on`.
    pub fn wear(&mut self, worn: &mut Worn, at: Location, turn: Quat, dt: f64) -> Discharge {
        if let Some(old) = worn.last
            && worn.coat.is_idle_clean(dt)
            && !self.bed.debris.has_thrown()
            && !self.bed.debris.has_floating()
        {
            let shift = norm(at.relative_to(old.at));
            let dot_q = (0..4).map(|k| turn[k] * old.turn[k]).sum::<f64>().abs();
            let turned = 2. * (1. - dot_q * dot_q).max(0.).sqrt() * worn.coat.surface().reach;
            if shift + turned < 1e-4 {
                let falls = self.falling();
                if falls.rain <= 0. && falls.snow <= 0. {
                    worn.coat.rest_step(dt);
                    return Discharge::default();
                }
            }
        }
        let gravity = {
            let law = self.graph().look(&self.tick.ports.gravity);
            law.at(at, 0., self.graph().now())
        };
        let (motion, origin) = worn.came(at, turn, gravity, dt);
        self.act_on(&mut worn.coat, &motion, origin, dt)
    }
    /// Let this world act on a coated thing for `dt` seconds: what it dips into, rain, snow,
    /// wind, frost and sun, with the pull of its own motion. What leaves it flies and lands
    /// like all else here. Places of the motion count in m from `origin`, elevations from
    /// zero. Call it once a step for each thing, whatever it is.
    pub fn act_on(
        &mut self,
        coat: &mut Coat,
        motion: &Motion,
        origin: Location,
        dt: f64,
    ) -> Discharge {
        // All exchanges read and write the finest available cells in order.
        // No solver reads their parents until this dip is over.
        let mut bed = self.reach(origin);
        bed.batch = true;
        crate::workers::inside(|| dip(coat, motion, &mut bed, dt));
        bed.finish();
        // The world has moved already.
        let now = motion.after(dt);
        if self.bed.debris.has_thrown() {
            self.bed.stick(coat, &now, origin, dt);
        }
        let at = origin.translated(motion.at);
        let has_floating = self.bed.debris.has_floating();
        let falls = self.falling();
        let has_clouds = falls.rain > 0. || falls.snow > 0.;
        let (gravity, wind) = if has_floating || has_clouds || !coat.is_empty() {
            let gravity = {
                let law = self.graph().look(&self.tick.ports.gravity);
                law.down(at, self.graph().now())
            };
            (gravity, self.wind_at(at, 1.))
        } else {
            (STANDARD_GRAVITY, [0.; 3])
        };
        if has_floating {
            self.bed.dust(coat, &now, origin, (gravity, wind), dt);
        }
        // Flakes fall with a metre in a second on Earth.
        let floats = (gravity / STANDARD_GRAVITY).sqrt();
        let clouds = [
            Cloud::shower(falls.rain, wind, gravity),
            Cloud {
                stuff: Stuff::Snow,
                density: falls.snow / floats,
                velocity: [wind[0], -floats, wind[2]],
                piece: 0.,
            },
        ];
        let clouds = match [falls.rain > 0., falls.snow > 0.] {
            [true, true] => &clouds[..],
            [true, false] => &clouds[..1],
            [false, true] => &clouds[1..],
            [false, false] => &[],
        };
        let usual = Air::default();
        let humidity = if !coat.is_empty() || has_clouds {
            self.outlook().map_or(usual.humidity, |sky| {
                let now = sky.at(self.graph().now());
                (now.q[0] / saturated(now.t[0], now.pressure)) as f32
            })
        } else {
            usual.humidity
        };
        let air = Air {
            wind,
            celsius: self.forcing.air_temp_c as f32,
            // Nothing dries in the rain.
            humidity: if falls.rain > 0. { 1. } else { humidity },
            sun: self.forcing.solar_wm2 as f32,
            clouds,
        };
        let mut gone = std::mem::take(&mut self.bed.shed);
        if coat.may_parallel(motion, &air, dt) {
            crate::workers::inside(|| coat.step(motion, &air, dt, &mut gone));
        } else {
            coat.step(motion, &air, dt, &mut gone);
        }
        let runoff = self.bed.scatter(origin, &mut gone);
        gone.clear();
        self.bed.shed = gone;
        runoff
    }
    /// Let things trade soil, snow and water with this world through [`oxel_coat::dip`].
    /// Places count in m from `origin`, and elevations from zero.
    ///
    /// ```
    /// use oxel_coat::{*, shapes::Mesh};
    /// use oxel_ground::{Column, Domain, Location};
    /// use std::sync::Arc;
    ///
    /// let mud = |_: [f64; 2]| Column { soil: [0., 0., 0., 0.5], moisture: 0.9, ..Column::default() };
    /// let mut world = Domain::new_empty(mud);
    /// world.step_empty(1. / 60., Location::ZERO);
    /// let top = world.sample(Location::ZERO).height;
    /// let block = Mesh::block([0.3; 3], 0.1);
    /// let surface = Arc::new(Surface::new(&block.corners, &block.triangles, 0.02));
    /// let mut coat = Coat::new(surface, Base::STEEL);
    /// // 5 cm deep, and out again.
    /// for (height, speed) in [(top + 0.1, 0.), (top + 0.2, 1.)] {
    ///     let motion = Motion { at: [0., height, 0.], velocity: [0., speed, 0.], ..Motion::default() };
    ///     dip(&mut coat, &motion, &mut world.bed(Location::ZERO), 1. / 60.);
    /// }
    /// assert!(coat.kg() > 0.1);
    /// ```
    pub fn bed(&mut self, origin: Location) -> impl Bed + '_ {
        self.reach(origin)
    }
    fn reach(&mut self, origin: Location) -> Reach<'_> {
        Reach {
            batch: false,
            opened: Vec::new(),
            celsius: self.forcing.air_temp_c as f32,
            land: &mut self.bed,
            origin,
            leaf_cache: Cell::new(None),
            coarse_cache: Cell::new(None),
        }
    }
}

impl Coupling {
    /// Keep of the soil and snow that has flown against a thing in the last `dt` seconds what
    /// holds on to it. Places are those of now.
    fn stick(&mut self, coat: &mut Coat, motion: &Motion, origin: Location, dt: f64) {
        let reach = coat.surface().reach + PANELS;
        self.debris
            .thrown((origin.translated(motion.at), reach), |piece| {
                let mut at = piece.at.relative_to(origin);
                at[1] = piece.at.local[1];
                let soil: f64 = piece.mineral_kg.iter().sum();
                let room: f64 = (0..4).map(|n| piece.mineral_kg[n] / BULK_DENSITY[n]).sum();
                let mut kg = [0.; STUFFS];
                kg[..4].copy_from_slice(&piece.mineral_kg);
                kg[SNOW] = piece.snow_kg;
                kg[WATER] = piece.moisture * (room - soil / GRAIN_KG_M3).max(0.) * WATER_DENSITY;
                let lump = Lump {
                    at,
                    velocity: piece.velocity,
                    wide: piece.wide,
                    piece: piece.piece,
                    kg,
                };
                let rest = if piece.flies {
                    pass(coat, motion, &lump, dt)
                } else {
                    splash(coat, motion, &lump, PANELS)
                };
                // A deposit is rounded to whole coating steps. A last step
                // rounded up must not send negative cargo back into flight.
                let share = |k: usize| {
                    if kg[k] > 0. {
                        (rest[k] / kg[k]).clamp(0., 1.)
                    } else {
                        0.
                    }
                };
                (std::array::from_fn(share), share(SNOW))
            });
    }
    /// Dust, mist and powder in the air around a thing settle on it.
    fn dust(
        &mut self,
        coat: &mut Coat,
        motion: &Motion,
        origin: Location,
        (gravity, wind): (f64, Vec3),
        dt: f64,
    ) {
        let settles = f64::from(coat.habits().settles);
        let friction = FRICTION * norm(sub(wind, motion.velocity));
        let place = origin.translated(motion.at);
        let reach = coat.surface().reach;
        self.debris.floating((place, reach), dt, |cloud| {
            let mut at = cloud.at.relative_to(origin);
            at[1] = cloud.at.local[1];
            let time = settles * cloud.seconds;
            let [gravel, sand, dirt, mud, water, snow] = cloud.kg;
            let puff = Puff {
                at,
                sigma: cloud.sigma,
                wind,
                kg: [gravel, sand, dirt, mud, snow, 0., water, 0.],
            };
            let speeds = [
                eddies(friction, cloud.drag),
                gravity / cloud.drag,
                eddies(f64::from(STIRS) * friction, cloud.drag),
            ];
            let deep = speeds.map(|v| v * time);
            let [gravel, sand, dirt, mud, snow, _, water, _] = settle(coat, motion, &puff, deep);
            [gravel, sand, dirt, mud, water, snow]
        });
    }
    /// Send on its way what has left a thing. Pieces that leave from one place fly together: a
    /// wheel lets go of hundreds in a step.
    fn scatter(&mut self, origin: Location, pieces: &mut [Piece]) -> Discharge {
        let mut runoff = Discharge::default();
        if pieces.is_empty() {
            return runoff;
        }
        let solid = |p: &Piece| p.steps[..=ICE].iter().any(|s| *s > 0) || p.steps[SOOT] > 0;
        let cell = |p: &Piece| p.at.map(|v| (v / CROWD).floor() as i64);
        let whole = |p: &Piece| p.at.map(f64::to_bits);
        pieces.sort_unstable_by_key(|p| (solid(p), cell(p), whole(p)));
        let mut crowd = Crowd::default();
        for run in pieces.chunk_by(|a, b| solid(a) == solid(b) && cell(a) == cell(b)) {
            if solid(&run[0]) {
                // Dust would be a thousand things in the air, so it goes along with the next
                // crumbs that leave.
                run.iter().for_each(|piece| crowd.join(piece));
                if crowd.kg >= CRUMB {
                    self.loose(origin, &std::mem::take(&mut crowd), &mut runoff);
                }
                continue;
            }
            let mut drops = Crowd::default();
            run.iter().for_each(|piece| drops.join(piece));
            self.debris.emission_offset = drops.when;
            let spray = Spray {
                position: drops.at(),
                velocity: drops.velocity(),
                volume: drops.kg / WATER_DENSITY,
                diameter: drops.wide(),
                spray_spread: drops.sides().map(|side| EVEN * side),
                scatter_mps: drops.scatter(),
                ..Spray::default()
            };
            runoff.add_spray(origin, &spray);
            self.debris.splash(origin, spray);
        }
        if crowd.kg > 0. {
            self.loose(origin, &crowd, &mut runoff);
        }
        self.debris.emission_offset = 0.;
        runoff
    }
    fn loose(&mut self, origin: Location, crowd: &Crowd, runoff: &mut Discharge) {
        self.debris.emission_offset = crowd.when;
        let mut kg = crowd.by_stuff;
        // Account for shed carbon soot with fine clay/mud grains so it never vanishes or turns to water.
        kg[3] += kg[SOOT];
        kg[SOOT] = 0.;
        let volumes: [f64; 4] = std::array::from_fn(|n| kg[n] / BULK_DENSITY[n]);
        let soil: f64 = kg[..4].iter().sum();
        let pores = (volumes.iter().sum::<f64>() - soil / GRAIN_KG_M3).max(0.);
        // Only pore water goes into a grain. A slurry or a melting clump
        // may also carry free water, which must arrive in its own right.
        let extra = kg[WATER] / WATER_DENSITY - pores;
        if extra > 0. {
            let spray = Spray {
                position: crowd.at(),
                velocity: crowd.velocity(),
                volume: extra,
                diameter: crowd.wide().clamp(0.0005, 0.0045),
                spray_spread: crowd.sides().map(|side| EVEN * side),
                scatter_mps: crowd.scatter(),
                ..Spray::default()
            };
            runoff.add_spray(origin, &spray);
            self.debris.splash(origin, spray);
        }
        if soil > 0. {
            let mut grain = Grain::new(crowd.at(), crowd.velocity(), volumes);
            grain.moisture = (kg[WATER] / WATER_DENSITY / pores.max(1e-12)).min(1.);
            let bulk = grain.mass() / grain.volume();
            let one = bulk * std::f64::consts::FRAC_PI_6 * crowd.wide().powi(3);
            if soil > 2. * one {
                grain.crumble(crowd.wide(), bulk);
                let [x, y, z] = crowd.sides();
                // The patch that it comes from has two sides.
                let (strip, arc) = if y > x.min(z) {
                    (if x > z { [x, 0., 0.] } else { [0., 0., z] }, [0., y, 0.])
                } else {
                    ([x, 0., 0.], [0., 0., z])
                };
                grain = grain.over(strip, arc, crowd.scatter());
            }
            self.debris.throw(origin, grain);
        }
        if kg[SNOW] + kg[ICE] > 0. {
            let snow = Cargo {
                point: crowd.at(),
                velocity: crowd.velocity(),
                snow_kg: kg[SNOW] + kg[ICE],
                snow_density: BANK,
                ..Cargo::default()
            };
            self.debris.shed_snow(origin, snow);
        }
    }
}

/// Pieces that leave from one place at once.
#[derive(Clone, Copy, Default)]
struct Crowd {
    kg: f64,
    by_stuff: [f64; STUFFS],
    /// Sums by kg: of places, velocities, their squares and widths.
    places: Vec3,
    moves: Vec3,
    squares: f64,
    widths: f64,
    /// The box around the places, none before the first.
    ends: Option<[Vec3; 2]>,
    /// When the first one left, s.
    when: f64,
}
impl Crowd {
    fn join(&mut self, piece: &Piece) {
        let kg = piece.kg();
        for (sum, steps) in self.by_stuff.iter_mut().zip(piece.steps) {
            *sum += f64::from(steps) * piece.unit;
        }
        if self.ends.is_none() {
            self.when = piece.when;
        }
        let [low, high] = self.ends.unwrap_or([piece.at; 2]);
        self.ends = Some([
            std::array::from_fn(|k| low[k].min(piece.at[k])),
            std::array::from_fn(|k| high[k].max(piece.at[k])),
        ]);
        self.kg += kg;
        self.places = add(self.places, scale(piece.at, kg));
        self.moves = add(self.moves, scale(piece.velocity, kg));
        self.squares += kg * dot(piece.velocity, piece.velocity);
        self.widths += kg * f64::from(piece.wide);
    }
    fn mean(&self, sum: Vec3) -> Vec3 {
        scale(sum, 1. / self.kg.max(1e-300))
    }
    fn at(&self) -> Vec3 {
        self.mean(self.places)
    }
    fn velocity(&self) -> Vec3 {
        self.mean(self.moves)
    }
    fn wide(&self) -> f64 {
        self.widths / self.kg.max(1e-300)
    }
    fn sides(&self) -> Vec3 {
        self.ends.map_or([0.; 3], |[low, high]| sub(high, low))
    }
    /// Deviation of the velocities in each direction, m/s.
    fn scatter(&self) -> f64 {
        let mean = self.velocity();
        let all = self.squares / self.kg.max(1e-300) - dot(mean, mean);
        (all.max(0.) / f64::from(3u8)).sqrt()
    }
}

struct Reach<'a> {
    land: &'a mut Coupling,
    origin: Location,
    celsius: f32,
    batch: bool,
    opened: Vec<usize>,
    leaf_cache: Cell<Option<(Key, Option<usize>)>>,
    coarse_cache: Cell<Option<(Key, Option<usize>)>>,
}
impl Reach<'_> {
    #[inline]
    fn spot_cached(&self, place: Location) -> Option<crate::atlas::leaf::Spot> {
        let map = &self.land.map;
        let k = map.split.at(place);
        let leaf_key = k.map(|v| v >> 4);
        let cached = self.leaf_cache.get();
        let leaf_sheet = if let Some((ck, cs)) = cached
            && ck == leaf_key
        {
            cs
        } else {
            let found = map
                .spot(k)
                .and_then(|s| (s.sheet >= map.patches.len()).then_some(s.sheet));
            self.leaf_cache.set(Some((leaf_key, found)));
            found
        };
        if let Some(sheet) = leaf_sheet {
            return Some(crate::atlas::leaf::Spot {
                sheet,
                cell: (k[0] & 15) as usize + 16 * (k[1] & 15) as usize,
            });
        }
        let ck_cell = map.split.cell(k);
        let coarse_key = ck_cell.map(|v| v >> 4);
        let coarse_sheet = if let Some((ck, cs)) = self.coarse_cache.get()
            && ck == coarse_key
        {
            cs
        } else {
            let found = map.index(ck_cell).map(|(sheet, _)| sheet);
            self.coarse_cache.set(Some((coarse_key, found)));
            found
        };
        coarse_sheet.map(|sheet| crate::atlas::leaf::Spot {
            sheet,
            cell: (ck_cell[0] & 15) as usize + 16 * (ck_cell[1] & 15) as usize,
        })
    }
    fn open(&mut self, place: Location) -> Option<crate::atlas::leaf::Spot> {
        let spot = if !self.batch {
            return self.land.map.open(place);
        } else {
            self.spot_cached(place)?
        };
        let map = &mut self.land.map;
        if let Some(i) = spot.sheet.checked_sub(map.patches.len())
            && !self.opened.contains(&i)
        {
            map.hand_down(i);
            self.opened.push(i);
        }
        Some(spot)
    }
    fn finish(self) {
        for i in self.opened {
            self.land.map.hand_up(i);
        }
    }
    fn exchange(&mut self, cargo: Cargo) -> Cargo {
        if !self.batch {
            return self.land.cargo(cargo);
        }
        let place = self.land.origin.translated(cargo.point);
        let Some(spot) = self.open(place) else {
            return Cargo::default();
        };
        self.land.cargo_at(cargo, place, spot)
    }
    #[inline]
    fn cell(&self, at: Vec3) -> Option<(&GroundCell, f64)> {
        let place = self.origin.translated(at);
        let spot = self.spot_cached(place)?;
        Some((
            self.land.map.sheet(spot.sheet).data.get(spot.cell)?,
            place.local[1],
        ))
    }
    /// Change a cell and what depends on it.
    fn change(&mut self, at: Vec3, work: impl FnOnce(&mut GroundCell, f64)) {
        let place = self.origin.translated(at);
        let Some(spot) = self.open(place) else { return };
        let map = &mut self.land.map;
        let serial = map.serial;
        let tile = map.sheet_mut(spot.sheet);
        let area = tile.area();
        work(&mut tile.data[spot.cell], area);
        tile.touch_cell(serial, spot.cell);
        if !self.batch {
            map.close(spot.sheet);
        }
    }
    fn cargo(&self, at: Vec3, velocity: Vec3, kg: [f64; STUFFS]) -> Cargo {
        let [gravel, sand, dirt, mud, ..] = kg;
        Cargo {
            point: self.origin.translated(at).relative_to(self.land.origin),
            velocity,
            mineral_kg: [gravel, sand, dirt, mud],
            snow_kg: kg[SNOW] + kg[ICE],
            contact: true,
            ..Cargo::default()
        }
    }
}
/// Fines in each kg of the water, by mineral.
fn murk(cell: &GroundCell) -> [f64; 4] {
    let water = &cell.env.water;
    let kg = water.depth * WATER_DENSITY;
    let (lanes, _) = water.cargo[4..].as_chunks::<3>();
    std::array::from_fn(|n| lanes[n].iter().sum::<f64>() * BULK_DENSITY[n] / kg.max(1e-9))
}

impl Bed for Reach<'_> {
    fn grid(&self) -> Option<(f64, [f64; 2])> {
        Some((
            self.land.map.split.pitch(),
            [self.origin.local[0], self.origin.local[2]],
        ))
    }
    fn under(&self, at: Vec3) -> Option<Under> {
        self.bare_under(at).map(|(u, _)| u)
    }
    fn bare_under(&self, at: Vec3) -> Option<(Under, bool)> {
        let (cell, height) = self.cell(at)?;
        let water = &cell.env.water;
        let deep = water.depth > FILM;
        let bare = !deep && cell.env.snow_depth <= 0. && cell.layer.depth() <= 0.;
        Some((
            Under {
                ground: water.bed - height,
                water: if deep {
                    water.bed + water.depth + cell.env.displacement - height
                } else {
                    f64::NEG_INFINITY
                },
                flow: [water.vx, 0., water.vz],
                murk: if deep { murk(cell) } else { [0.; 4] },
            },
            bare,
        ))
    }
    fn top(&self, at: Vec3, deep: f32) -> (Stock, f32) {
        let mut stock = Stock::default();
        let Some((cell, _)) = self.cell(at) else {
            return (stock, self.celsius);
        };
        let (env, layer) = (&cell.env, &cell.layer);
        let mut left = f64::from(deep);
        if env.snow_depth > 0. {
            let share = (left / env.snow_depth).min(1.);
            stock.kg[SNOW] = (share * env.snow_swe * WATER_DENSITY) as f32;
            stock.kg[WATER] = (share * env.snow_liquid * WATER_DENSITY) as f32;
            stock.snow = (share * env.snow_depth) as f32;
            left -= share * env.snow_depth;
        }
        let depth = layer.depth();
        if left > 0. && depth > 0. {
            let thick = left.min(depth);
            let mut solid = 0.;
            for (n, density) in BULK_DENSITY.iter().enumerate() {
                let kg = density * layer.soil[n] * thick / depth;
                stock.kg[n] = kg as f32;
                solid += kg / GRAIN_KG_M3;
            }
            let pores = (thick - solid).max(0.);
            // What clings to the grains, and what runs between them.
            let clings = layer.moisture.max(env.damp) * pores;
            let runs: f64 = cell.pores_above(thick).iter().sum();
            let water = (clings + runs).min(pores);
            stock.kg[WATER] += (water * WATER_DENSITY) as f32;
            stock.soil = thick as f32;
            stock.set = f32::from(water > JOINS * pores);
        }
        let celsius = if stock.snow > 0. {
            env.snow_temp_c as f32
        } else {
            self.celsius
        };
        (stock, celsius)
    }
    /// The ground counts only the water that can move in its pores. What clings to the
    /// grains is no stock there, so the coat gets that for nothing.
    fn take(&mut self, at: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
        let Some(under) = self.under(at) else {
            return [0.; STUFFS];
        };
        let mut came = [0.; STUFFS];
        if under.ground <= 0. {
            self.change(at, |cell, area| {
                let water = &mut cell.env.water;
                let whole = water.depth * WATER_DENSITY * area;
                came[WATER] = kg[WATER].min(0.5 * whole);
                water.depth -= came[WATER] / (WATER_DENSITY * area);
                let mut clears = [0.; 4];
                let (lanes, _) = water.cargo[4..].as_chunks_mut::<3>();
                for (n, lane) in lanes.iter_mut().enumerate() {
                    let there = lane.iter().sum::<f64>() * BULK_DENSITY[n] * area;
                    came[n] = kg[n].min(there);
                    let share = came[n] / there.max(1e-12);
                    lane.iter_mut().for_each(|v| *v *= 1. - share);
                    clears[n] = came[n] / (GRAIN_KG_M3 * area);
                }
                // The same grains also count for how murky it looks.
                let looks: f64 = water.cargo[1..4].iter().sum();
                let left = 1. - (clears.iter().sum::<f64>() / looks.max(1e-12)).min(1.);
                water.cargo[1..4].iter_mut().for_each(|v| *v *= left);
            });
            return came;
        }
        let got = self.exchange(Cargo {
            take: true,
            ..self.cargo(at, [0.; 3], kg)
        });
        came[..4].copy_from_slice(&got.mineral_kg);
        came[SNOW] = got.snow_kg;
        came[WATER] = kg[WATER];
        if kg[WATER] > 0. {
            self.change(at, |cell, area| {
                let env = &mut cell.env;
                let gone = (kg[WATER] / (WATER_DENSITY * area)).min(env.pore_water);
                env.pore_water -= gone;
                env.soak = env.soak.min(env.pore_water);
            });
        }
        came
    }
    fn give(&mut self, at: Vec3, velocity: Vec3, mut kg: [f64; STUFFS]) {
        let Some(under) = self.under(at) else { return };
        // Fold washed carbon soot into fine mineral mud so mass is conserved in ground/water.
        kg[3] += kg[SOOT];
        kg[SOOT] = 0.;
        if under.water > 0. && under.ground <= 0. {
            // It clouds the water, or sinks by itself.
            self.change(at, |cell, area| {
                for (n, density) in BULK_DENSITY.iter().enumerate() {
                    cell.env.suspend(n, kg[n] / (density * area));
                }
                cell.env.water.depth += (kg[WATER] + kg[SNOW] + kg[ICE]) / (WATER_DENSITY * area);
            });
            return;
        }
        let soil: f64 = kg[..4].iter().sum();
        let room: f64 = (0..4).map(|n| kg[n] / BULK_DENSITY[n]).sum::<f64>() - soil / GRAIN_KG_M3;
        let water = kg[WATER] / WATER_DENSITY;
        let filled = (water / room.max(1e-12)).min(1.);
        if soil + kg[SNOW] + kg[ICE] > 0. {
            let cargo = Cargo {
                moisture: filled,
                snow_density: BANK,
                snow_temperature: f64::from(self.celsius.min(0.)),
                ..self.cargo(at, velocity, kg)
            };
            self.exchange(cargo);
        }
        let rest = water - filled * room;
        if rest > 0. {
            self.change(at, |cell, area| {
                // The ground gets darker where something wet stood.
                let pores = 0.5 * SOAKS;
                let moisture = &mut cell.layer.moisture;
                *moisture = (*moisture + rest / area / pores).min(1.);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_water_outside_the_pores_goes_back_as_drops() {
        let mut w = Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        for solid in [0, 2, ICE, SNOW] {
            let mut steps = [0; STUFFS];
            steps[solid] = 20;
            steps[WATER] = 40;
            let mut piece = Piece {
                at: [0., 1., 0.],
                unit: 0.001,
                steps,
                wide: 0.003,
                ..Piece::default()
            };
            let pores = if solid < 4 {
                0.02 * (BULK_DENSITY[solid].recip() - GRAIN_KG_M3.recip())
            } else {
                0.
            };
            let before = w.bed.debris.water();
            let drops = w
                .bed
                .scatter(Location::ZERO, std::slice::from_mut(&mut piece));
            let excess = 0.04 - pores * WATER_DENSITY;
            assert!(
                (drops.kg - excess).abs() < 1e-10,
                "material {solid} {:.5} kg out, expected {excess:.5}",
                drops.kg
            );
            assert!(((w.bed.debris.water() - before) * WATER_DENSITY - excess).abs() < 1e-10);
        }
    }

    #[test]
    fn one_sync_per_leaf_preserves_each_exchange_and_both_grids() {
        let [mut single, mut batch] = [(); 2].map(|_| {
            let mut w = Domain::new_empty(|_: [f64; 2]| crate::Column {
                soil: [0., 0.7, 0.1, 0.],
                water_level: Some(0.2),
                ..Default::default()
            });
            let map = &mut w.bed.map;
            let keys = [[1, 0], [9, 0]].map(|k| map.split.leaf(k));
            assert_eq!(map.refine(keys), 2);
            w
        });
        let mut a = single.reach(Location::ZERO);
        let mut b = batch.reach(Location::ZERO);
        b.batch = true;
        let mut kg = [0.; STUFFS];
        kg[1] = 0.0001;
        kg[WATER] = 0.0002;
        for x in [0.19, 1.35, 0.19, 0.24, 1.35] {
            for y in [0.1, -0.05] {
                let at = [x, y, 0.04];
                assert_eq!(a.take(at, kg), b.take(at, kg));
                a.give(at, [0.; 3], kg);
                b.give(at, [0.; 3], kg);
            }
        }
        assert_eq!(b.opened.len(), 2);
        b.finish();
        for (a, b) in single.bed.map.leaves.iter().zip(&batch.bed.map.leaves) {
            assert_eq!(a.data, b.data);
        }
        let parent = |w: &Domain| w.bed.map.ids[&[0, 0]];
        assert_eq!(
            single.bed.map.patches[parent(&single)].data,
            batch.bed.map.patches[parent(&batch)].data
        );
    }
}
