//! The ground, its snow and its water as something that coated things dip into.
use crate::{
    Diagnostics, Domain, Location,
    atlas::{Atlas, Key},
    cargo::cargo_contact,
    contact::Coupling,
    debris::Debris,
    ground::GroundCell,
    skin::BANK,
};
use oxel_coat::{
    Air, Bed, Cloud, Coat, Lump, Motion, Piece, PreparedDip, Puff, STUFFS, Stock, Stuff, Sunshine,
    Under, dip, finish_dip, pass_hit, prepare_dip, settle, splash_hit,
};
use oxel_hydro::{GRAIN_KG_M3, Spray};
use oxel_sky::ground::saturated;
use oxel_soil::{BULK_DENSITY, Grain, pores::WATER_DENSITY};
use oxel_systems::STANDARD_GRAVITY;
use oxel_systems::math::{Quat, add, compose, dot, norm, scale, sub};
use oxel_vehicle::Cargo;
use rayon::prelude::*;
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
    /// Relative turn about a wheel's local X axle, in unwrapped radians.
    /// Leave at zero for parts which turn by less than half a turn per update.
    pub spin: f64,
    last: Option<Last>,
}
#[derive(Clone, Copy, Debug)]
struct Last {
    spin: f64,
    at: Location,
    turn: Quat,
    /// Velocity and spin, once it is known how it moves, and how both change.
    moves: Option<[Vec3; 2]>,
    changes: [Vec3; 2],
}
impl Worn {
    pub fn new(coat: Coat) -> Self {
        Self {
            coat,
            spin: 0.,
            last: None,
        }
    }
    /// It comes to another place without a way between the two.
    pub fn moved(&mut self) {
        self.last = None;
        self.coat.moved();
    }
    /// How it came here from where it was `dt` seconds ago, and from where places count.
    fn came(&mut self, at: Location, turn: Quat, gravity: Vec3, dt: f64) -> (Motion, Location) {
        let old = self.last.unwrap_or(Last {
            spin: self.spin,
            at,
            turn,
            moves: None,
            changes: [[0.; 3]; 2],
        });
        let [x, y, z, w] = old.turn;
        let back = [-x, -y, -z, w];
        let sweep = self.spin - old.spin;
        let angular = if sweep == 0. {
            way(compose(turn, back))
        } else {
            // Take the roll out before finding the shorter turn of the
            // fork. Add it back along the axle halfway through that turn.
            use oxel_systems::math::{X, increment, rotate};
            let fork = compose(turn, oxel_systems::math::turn(X, -sweep));
            let yaw = way(compose(fork, back));
            let axle = rotate(increment(yaw, 0.5), rotate(old.turn, X));
            add(yaw, scale(axle, sweep))
        };
        let moves = [
            scale(at.relative_to(old.at), 1. / dt),
            scale(angular, 1. / dt),
        ];
        let part = 1. - (-dt / KNOCK).exp();
        let changes = std::array::from_fn(|k| {
            let was = old.moves.map_or(moves[k], |m| m[k]);
            let new = scale(sub(moves[k], was), 1. / dt);
            add(old.changes[k], scale(sub(new, old.changes[k]), part))
        });
        self.last = Some(Last {
            spin: self.spin,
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

#[cfg(test)]
std::thread_local! {
    static WEAR_MANY_RESCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn sunshine(toward: [f64; 3], beam: f64) -> Sunshine {
    let long = toward.iter().map(|v| v * v).sum::<f64>().sqrt();
    if beam <= 0. || toward[1] <= 0. || long <= 0. {
        return Sunshine::NONE;
    }
    Sunshine {
        toward: toward.map(|v| v / long),
        beam: beam as f32,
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
    /// Moisture of the air, 0 to 1, and the sun. Nobody asks where nothing can dry.
    fn air_around(&self, needed: bool) -> (f32, Sunshine) {
        let usual = Air::default().humidity;
        if !needed {
            return (usual, Sunshine::NONE);
        }
        self.outlook().map_or((usual, self.sun), |sky| {
            let now = sky.at(self.graph().now());
            let toward = sky.site().axes(now.light.sun);
            (
                (now.q[0] / saturated(now.t[0], now.pressure)) as f32,
                sunshine(toward, now.light.beam),
            )
        })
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
        let falls = self.falling_on([None; 2]);
        let has_clouds = falls.rain > 0. || falls.snow > 0.;
        let needs_air = has_clouds || items.iter().any(|(w, _, _)| !w.coat.is_empty());
        let (humidity, air_sun) = self.air_around(needs_air);
        let air_humidity = if falls.rain > 0. { 1. } else { humidity };
        let air_celsius = self.forcing.air_temp_c as f32;

        let mut shed = vec![(Location::ZERO, Vec::new()); items.len()];
        let celsius = self.forcing.air_temp_c as f32;
        // Precompute kinematics and atmospheric inputs per part so map (`dip`)
        // and airborne debris (`stick` + `dust`) can overlap without reordering.
        struct Prepared {
            motion: Motion,
            origin: Location,
            g_down: f64,
            wind: Vec3,
            clouds: [Cloud; 2],
            cloud_range: (usize, usize),
        }
        let mut prepared: Vec<Option<Prepared>> = Vec::with_capacity(items.len());
        for (worn, at, turn) in items.iter_mut() {
            let (at, turn) = (*at, *turn);
            if let Some(old) = worn.last
                && old.spin == worn.spin
                && worn.coat.is_idle_clean(dt)
                && !has_thrown
                && !has_floating
                && !has_clouds
            {
                let shift = norm(at.relative_to(old.at));
                let dot_q = (0..4).map(|k| turn[k] * old.turn[k]).sum::<f64>().abs();
                let turned = 2. * (1. - dot_q * dot_q).max(0.).sqrt() * worn.coat.surface().reach;
                if shift + turned < 1e-4 {
                    worn.coat.rest_step(dt);
                    prepared.push(None);
                    continue;
                }
            }
            let gravity = {
                let law = self.graph().look(&self.tick.ports.gravity);
                law.at(at, 0., self.graph().now())
            };
            let (motion, origin) = worn.came(at, turn, gravity, dt);
            let body_at = origin.translated(motion.at);
            let g_down = {
                let law = self.graph().look(&self.tick.ports.gravity);
                law.down(body_at, self.graph().now())
            };
            let wind = self.wind_at(body_at, 1.);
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
            let cloud_range = match [falls.rain > 0., falls.snow > 0.] {
                [true, true] => (0, 2),
                [true, false] => (0, 1),
                [false, true] => (1, 2),
                [false, false] => (0, 0),
            };
            prepared.push(Some(Prepared {
                motion,
                origin,
                g_down,
                wind,
                clouds,
                cloud_range,
            }));
        }
        #[cfg(test)]
        WEAR_MANY_RESCANS.with(|c| c.set(0));
        let bed_origin = self.bed.origin;
        let map = &mut self.bed.map;
        let trace = &mut self.bed.trace;
        let soil = &self.bed.soil;
        let debris = &mut self.bed.debris;
        let part_col_box = |map: &Atlas, p: &Prepared, reach: f64| {
            let start = p.origin.translated(p.motion.at).relative_to(bed_origin);
            let end = p
                .origin
                .translated(p.motion.after(dt).at)
                .relative_to(bed_origin);
            let lo = map.split.at(bed_origin.translated([
                start[0].min(end[0]) - reach,
                0.,
                start[2].min(end[2]) - reach,
            ]));
            let hi = map.split.at(bed_origin.translated([
                start[0].max(end[0]) + reach,
                0.,
                start[2].max(end[2]) + reach,
            ]));
            (lo, hi)
        };
        let cols_overlap = |a: Columns, b: Columns| {
            a.0[0] <= b.1[0] && b.0[0] <= a.1[0] && a.0[1] <= b.1[1] && b.0[1] <= a.1[1]
        };
        crate::workers::inside(|| {
            // Prepare every part's read-only floor grid and look scans in parallel
            // before any mutable bed exchange.
            let mut dips: Vec<Option<PreparedDip>> = {
                let map_ro = &*map;
                items
                    .par_iter_mut()
                    .zip(&prepared)
                    .map(|((worn, _, _), prep)| {
                        prep.as_ref().map(|p| {
                            let bed = ReadReach {
                                map: map_ro,
                                origin: p.origin,
                                celsius,
                            };
                            prepare_dip(&mut worn.coat, &p.motion, &bed, dt)
                        })
                    })
                    .collect()
            };
            rayon::scope(|scope| {
                let Some((first_item, rest_items)) = items.split_first_mut() else {
                    return;
                };
                let (first_shed, rest_shed) = shed.split_first_mut().expect("nonempty items");
                let (first_prep, rest_prep) = prepared.split_first().expect("nonempty items");
                let (first_dip, rest_dips) = dips.split_first_mut().expect("nonempty items");
                let mut opened = Vec::new();
                let mut changed_cols: Vec<Columns> = Vec::new();
                if let (Some(p), Some(d)) = (first_prep, first_dip.take()) {
                    let mut bed = Reach::with_opened(
                        map,
                        trace,
                        soil,
                        bed_origin,
                        p.origin,
                        celsius,
                        true,
                        (
                            std::mem::take(&mut opened),
                            std::mem::take(&mut changed_cols),
                        ),
                    );
                    finish_dip(&mut first_item.0.coat, &p.motion, &mut bed, dt, d);
                    (opened, changed_cols) = bed.into_opened();
                }
                // Part 0's airborne hits & dust only touch `debris`, while parts 1..N's
                // ground/water dips only touch `map`/`trace`/`soil`. Keep exact part order
                // on both streams while running them in parallel.
                rayon::join(
                    {
                        let debris: &mut Debris = &mut *debris;
                        move || {
                            if let Some(p) = first_prep {
                                let now = p.motion.after(dt);
                                if debris.has_thrown() {
                                    stick_debris(
                                        debris,
                                        &mut first_item.0.coat,
                                        &now,
                                        p.origin,
                                        dt,
                                    );
                                }
                                if has_floating {
                                    dust_debris(
                                        debris,
                                        &mut first_item.0.coat,
                                        &now,
                                        p.origin,
                                        (p.g_down, p.wind),
                                        dt,
                                    );
                                }
                                first_shed.0 = p.origin;
                                let coat = &mut first_item.0.coat;
                                let gone = &mut first_shed.1;
                                let motion = p.motion;
                                let wind = p.wind;
                                let clouds = p.clouds;
                                let (cs, ce) = p.cloud_range;
                                scope.spawn(move |_| {
                                    let air = Air {
                                        wind,
                                        celsius: air_celsius,
                                        humidity: air_humidity,
                                        sun: air_sun,
                                        clouds: &clouds[cs..ce],
                                    };
                                    coat.step(&motion, &air, dt, gone);
                                });
                            }
                        }
                    },
                    || {
                        for (((worn, _, _), prep), dip_prep) in rest_items
                            .iter_mut()
                            .zip(rest_prep)
                            .zip(rest_dips.iter_mut())
                        {
                            if let (Some(p), Some(mut d)) = (prep, dip_prep.take()) {
                                if !changed_cols.is_empty() {
                                    let this_cols = part_col_box(map, p, worn.coat.surface().reach);
                                    if changed_cols.iter().any(|&c| cols_overlap(this_cols, c)) {
                                        #[cfg(test)]
                                        WEAR_MANY_RESCANS.with(|c| c.set(c.get() + 1));
                                        d.rescan();
                                    }
                                }
                                let mut bed = Reach::with_opened(
                                    map,
                                    trace,
                                    soil,
                                    bed_origin,
                                    p.origin,
                                    celsius,
                                    true,
                                    (
                                        std::mem::take(&mut opened),
                                        std::mem::take(&mut changed_cols),
                                    ),
                                );
                                finish_dip(&mut worn.coat, &p.motion, &mut bed, dt, d);
                                (opened, changed_cols) = bed.into_opened();
                            }
                        }
                        for i in opened {
                            map.hand_up(i);
                        }
                    },
                );
                for (((worn, _, _), (from, gone)), prep) in
                    rest_items.iter_mut().zip(rest_shed).zip(rest_prep)
                {
                    let Some(p) = prep else { continue };
                    let now = p.motion.after(dt);
                    if debris.has_thrown() {
                        stick_debris(debris, &mut worn.coat, &now, p.origin, dt);
                    }
                    if has_floating {
                        dust_debris(
                            debris,
                            &mut worn.coat,
                            &now,
                            p.origin,
                            (p.g_down, p.wind),
                            dt,
                        );
                    }
                    *from = p.origin;
                    let coat = &mut worn.coat;
                    let motion = p.motion;
                    let wind = p.wind;
                    let clouds = p.clouds;
                    let (cs, ce) = p.cloud_range;
                    scope.spawn(move |_| {
                        let air = Air {
                            wind,
                            celsius: air_celsius,
                            humidity: air_humidity,
                            sun: air_sun,
                            clouds: &clouds[cs..ce],
                        };
                        coat.step(&motion, &air, dt, gone);
                    });
                }
            });
        });
        for ((worn, _, _), (origin, mut gone)) in items.iter().zip(shed) {
            if !gone.is_empty() {
                runoff.join(self.bed.scatter(origin, &mut gone, worn.coat.is_rolling()));
            }
        }
        runoff
    }
    /// The same as [`Self::act_on`] for something that is here now, whoever moved it. Call
    /// it after each step. Use [`Worn::spin`] for a wheel, [`Self::act_on`] for any other
    /// part that turns by more than half a turn in a step.
    pub fn wear(&mut self, worn: &mut Worn, at: Location, turn: Quat, dt: f64) -> Discharge {
        if let Some(old) = worn.last
            && old.spin == worn.spin
            && worn.coat.is_idle_clean(dt)
            && !self.bed.debris.has_thrown()
            && !self.bed.debris.has_floating()
        {
            let shift = norm(at.relative_to(old.at));
            let dot_q = (0..4).map(|k| turn[k] * old.turn[k]).sum::<f64>().abs();
            let turned = 2. * (1. - dot_q * dot_q).max(0.).sqrt() * worn.coat.surface().reach;
            if shift + turned < 1e-4 {
                let falls = self.falling_on([None; 2]);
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
        let falls = self.falling_on([None; 2]);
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
        let (humidity, sun) = self.air_around(!coat.is_empty() || has_clouds);
        let air = Air {
            wind,
            celsius: self.forcing.air_temp_c as f32,
            // Nothing dries in the rain.
            humidity: if falls.rain > 0. { 1. } else { humidity },
            sun,
            clouds,
        };
        let mut gone = std::mem::take(&mut self.bed.shed);
        if coat.may_parallel(motion, &air, dt) {
            crate::workers::inside(|| coat.step(motion, &air, dt, &mut gone));
        } else {
            coat.step(motion, &air, dt, &mut gone);
        }
        let runoff = self.bed.scatter(origin, &mut gone, coat.is_rolling());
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
        Reach::new(
            &mut self.bed.map,
            &mut self.bed.trace,
            &self.bed.soil,
            self.bed.origin,
            origin,
            self.forcing.air_temp_c as f32,
            false,
        )
    }
}

fn stick_debris(debris: &mut Debris, coat: &mut Coat, motion: &Motion, origin: Location, dt: f64) {
    let surface_reach = coat.surface().reach;
    let reach = surface_reach + PANELS;
    let spin_speed = norm(motion.spin) * surface_reach;
    debris.thrown(
        (origin.translated(motion.at), reach),
        (motion.velocity, spin_speed, dt),
        |piece| {
            if piece.moisture <= 0.
                && piece.mineral_kg[2] <= 0.
                && piece.mineral_kg[3] <= 0.
                && piece.snow_kg <= 0.
            {
                return ([1.; 4], 1., None, false);
            }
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
            let (rest, spent) = if piece.flies {
                pass_hit(coat, motion, &lump, piece.dt)
            } else {
                splash_hit(coat, motion, &lump, PANELS)
            };
            if rest == kg {
                return ([1.; 4], 1., None, spent);
            }
            // A deposit is rounded to whole coating steps. A last step
            // rounded up must not send negative cargo back into flight.
            let share = |k: usize| {
                if kg[k] > 0. {
                    (rest[k] / kg[k]).clamp(0., 1.)
                } else {
                    0.
                }
            };
            (
                std::array::from_fn(share),
                share(SNOW),
                Some(rest[WATER].max(0.)),
                spent,
            )
        },
    );
}

fn dust_debris(
    debris: &mut Debris,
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
    debris.floating((place, reach), dt, |cloud| {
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

impl Coupling {
    /// Keep of the soil and snow that has flown against a thing in the last `dt` seconds what
    /// holds on to it. Places are those of now.
    fn stick(&mut self, coat: &mut Coat, motion: &Motion, origin: Location, dt: f64) {
        stick_debris(&mut self.debris, coat, motion, origin, dt);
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
        dust_debris(&mut self.debris, coat, motion, origin, (gravity, wind), dt);
    }
    /// Send on its way what has left a thing. Pieces that leave from one place fly together: a
    /// wheel lets go of hundreds in a step.
    fn scatter(&mut self, origin: Location, pieces: &mut [Piece], spent: bool) -> Discharge {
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
                    self.loose(origin, &std::mem::take(&mut crowd), &mut runoff, spent);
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
            self.loose(origin, &crowd, &mut runoff, spent);
        }
        self.debris.emission_offset = 0.;
        runoff
    }
    fn loose(&mut self, origin: Location, crowd: &Crowd, runoff: &mut Discharge, spent: bool) {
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
            self.debris.throw_spent(origin, grain, spent);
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

/// Columns from the first corner to the second, both among them.
type Columns = ([i128; 2], [i128; 2]);

struct Reach<'a> {
    map: &'a mut Atlas,
    trace: &'a mut Diagnostics,
    soil: &'a oxel_soil::SoilParams,
    bed_origin: Location,
    origin: Location,
    celsius: f32,
    batch: bool,
    opened: Vec<usize>,
    changed_cols: Vec<Columns>,
    leaf_cache: Cell<Option<(Key, Option<usize>)>>,
    coarse_cache: Cell<Option<(Key, Option<usize>)>>,
}
impl<'a> Reach<'a> {
    fn new(
        map: &'a mut Atlas,
        trace: &'a mut Diagnostics,
        soil: &'a oxel_soil::SoilParams,
        bed_origin: Location,
        origin: Location,
        celsius: f32,
        batch: bool,
    ) -> Self {
        Self::with_opened(
            map,
            trace,
            soil,
            bed_origin,
            origin,
            celsius,
            batch,
            (Vec::new(), Vec::new()),
        )
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "internal helper borrowing atlas, diagnostics, soil, origins and shared batch state"
    )]
    fn with_opened(
        map: &'a mut Atlas,
        trace: &'a mut Diagnostics,
        soil: &'a oxel_soil::SoilParams,
        bed_origin: Location,
        origin: Location,
        celsius: f32,
        batch: bool,
        (opened, changed_cols): (Vec<usize>, Vec<Columns>),
    ) -> Self {
        Self {
            map,
            trace,
            soil,
            bed_origin,
            origin,
            celsius,
            batch,
            opened,
            changed_cols,
            leaf_cache: Cell::new(None),
            coarse_cache: Cell::new(None),
        }
    }
    fn into_opened(self) -> (Vec<usize>, Vec<Columns>) {
        (self.opened, self.changed_cols)
    }
    fn record_changed(&mut self, place: Location, spot: crate::atlas::leaf::Spot) {
        if !self.batch {
            return;
        }
        let key = self.map.split.at(place);
        let span = if spot.sheet < self.map.patches.len() {
            1i128 << (self.map.split.0 as usize + self.map.sheet(spot.sheet).level)
        } else {
            1i128
        };
        let mask = !(span - 1);
        let lo = [key[0] & mask, key[1] & mask];
        let hi = [lo[0] + span - 1, lo[1] + span - 1];
        let range = (lo, hi);
        if !self.changed_cols.contains(&range) {
            self.changed_cols.push(range);
        }
    }
    #[inline]
    fn spot_cached(&self, place: Location) -> Option<crate::atlas::leaf::Spot> {
        let map = &*self.map;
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
            cell: map.patches[sheet].index(ck_cell),
        })
    }
    fn open(&mut self, place: Location) -> Option<crate::atlas::leaf::Spot> {
        let spot = if !self.batch {
            return self.map.open(place);
        } else {
            self.spot_cached(place)?
        };
        let map = &mut *self.map;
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
            self.map.hand_up(i);
        }
    }
    fn exchange(&mut self, cargo: Cargo) -> Cargo {
        let place = self.bed_origin.translated(cargo.point);
        let Some(spot) = self.open(place) else {
            return Cargo::default();
        };
        let out = cargo_contact(self.map, self.trace, self.soil, cargo, place, spot);
        self.record_changed(place, spot);
        if !self.batch {
            self.map.close(spot.sheet);
        }
        out
    }
    #[inline]
    fn cell(&self, at: Vec3) -> Option<(&GroundCell, f64)> {
        let place = self.origin.translated(at);
        let spot = self.spot_cached(place)?;
        Some((
            self.map.sheet(spot.sheet).data.get(spot.cell)?,
            place.local[1],
        ))
    }
    /// Change a cell and what depends on it.
    fn change(&mut self, at: Vec3, work: impl FnOnce(&mut GroundCell, f64)) {
        let place = self.origin.translated(at);
        let Some(spot) = self.open(place) else { return };
        let map = &mut *self.map;
        let serial = map.serial;
        let tile = map.sheet_mut(spot.sheet);
        let area = tile.area();
        work(&mut tile.data[spot.cell], area);
        tile.touch_cell(serial, spot.cell);
        self.record_changed(place, spot);
        if !self.batch {
            self.map.close(spot.sheet);
        }
    }
    fn cargo(&self, at: Vec3, velocity: Vec3, kg: [f64; STUFFS]) -> Cargo {
        let [gravel, sand, dirt, mud, ..] = kg;
        Cargo {
            point: self.origin.translated(at).relative_to(self.bed_origin),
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

fn column_below(cell: &GroundCell, height: f64) -> (Under, bool) {
    let water = &cell.env.water;
    let deep = water.depth > FILM;
    let bare = !deep && cell.env.snow_depth <= 0. && cell.layer.depth() <= 0.;
    (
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
    )
}
fn row_on(
    map: &Atlas,
    origin: Location,
    left: Vec3,
    side: f64,
    mut row: &mut [Option<Under>],
) -> bool {
    debug_assert_eq!(side, map.split.pitch());
    let first = origin.translated([left[0] + 0.5 * side, left[1], left[2]]);
    let mut key = map.split.at(first);
    let mut dry = true;
    // A finer sheet, present or absent, cannot change until the next
    // leaf boundary. A coarse cell then spans several sample points.
    while !row.is_empty() {
        let n = row.len().min(16 - (key[0] & 15) as usize);
        let (run, rest) = row.split_at_mut(n);
        if let Some(spot) = map.spot(key) {
            let sheet = map.sheet(spot.sheet);
            let shift = if spot.sheet < map.patches.len() {
                map.split.0 as usize + sheet.level
            } else {
                0
            };
            let offset = key[0] as usize & ((1usize << shift) - 1);
            for (i, slot) in run.iter_mut().enumerate() {
                let cell = &sheet.data[spot.cell + ((offset + i) >> shift)];
                let (u, bare) = column_below(cell, first.local[1]);
                dry &= bare;
                *slot = Some(u);
            }
        } else {
            run.fill(None);
        }
        key[0] += n as i128;
        row = rest;
    }
    dry
}

/// Read-only bed handle for parallel `prepare_dip` across multiple parts.
struct ReadReach<'a> {
    map: &'a Atlas,
    origin: Location,
    celsius: f32,
}

impl Bed for ReadReach<'_> {
    fn grid(&self) -> Option<(f64, [f64; 2])> {
        Some((
            self.map.split.pitch(),
            [self.origin.local[0], self.origin.local[2]],
        ))
    }
    fn under(&self, at: Vec3) -> Option<Under> {
        self.bare_under(at).map(|(u, _)| u)
    }
    fn bare_under(&self, at: Vec3) -> Option<(Under, bool)> {
        let place = self.origin.translated(at);
        let spot = self.map.spot(self.map.split.at(place))?;
        let cell = self.map.sheet(spot.sheet).data.get(spot.cell)?;
        Some(column_below(cell, place.local[1]))
    }
    fn row(&self, left: Vec3, side: f64, row: &mut [Option<Under>]) -> bool {
        row_on(self.map, self.origin, left, side, row)
    }
    fn top(&self, _: Vec3, _: f32) -> (Stock, f32) {
        (Stock::default(), self.celsius)
    }
    fn take(&mut self, _: Vec3, _: [f64; STUFFS]) -> [f64; STUFFS] {
        [0.; STUFFS]
    }
    fn give(&mut self, _: Vec3, _: Vec3, _: [f64; STUFFS]) {}
}

impl Bed for Reach<'_> {
    fn grid(&self) -> Option<(f64, [f64; 2])> {
        Some((
            self.map.split.pitch(),
            [self.origin.local[0], self.origin.local[2]],
        ))
    }
    fn under(&self, at: Vec3) -> Option<Under> {
        self.bare_under(at).map(|(u, _)| u)
    }
    fn bare_under(&self, at: Vec3) -> Option<(Under, bool)> {
        let (cell, height) = self.cell(at)?;
        Some(column_below(cell, height))
    }
    fn row(&self, left: Vec3, side: f64, row: &mut [Option<Under>]) -> bool {
        row_on(self.map, self.origin, left, side, row)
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
            if under.water <= 0. {
                return came;
            }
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
    fn a_fast_tread_keeps_the_direction_of_the_thrown_mud() {
        use oxel_systems::math::{X, Y, rotate, turn};
        let mesh = oxel_coat::shapes::Mesh::block([0.04, 0.32, 0.32], 0.04);
        let surface = std::sync::Arc::new(oxel_coat::Surface::new(
            &mesh.corners,
            &mesh.triangles,
            0.04,
        ));
        for hz in [30, 60, 144] {
            for omega in [-120., 120.] {
                let mut wheel = Worn::new(Coat::new(surface.clone(), oxel_coat::Base::RUBBER));
                let dt = 1. / f64::from(hz);
                let fork = turn(Y, 0.35);
                let axle = rotate(fork, X);
                let spun = |phase| compose(fork, turn(X, phase));
                wheel.came(Location::ZERO, fork, [0.; 3], dt);
                for n in 1..=hz {
                    let angle = f64::from(n) * dt * omega;
                    wheel.spin = angle;
                    let (motion, _) = wheel.came(Location::ZERO, spun(angle), [0.; 3], dt);
                    let forward = dot(motion.spin, axle);
                    assert!(
                        (forward - omega).abs() < 1e-8,
                        "{hz} Hz, expected {omega} rad/s, got {forward}"
                    );
                    assert!(norm(motion.twist) < 1e-7);
                }
                wheel.moved();
                let (parked, _) = wheel.came(Location::ZERO, fork, [0.; 3], dt);
                assert!(norm(parked.spin) < 1e-9);
            }
        }
    }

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
                .scatter(Location::ZERO, std::slice::from_mut(&mut piece), false);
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

    #[test]
    fn a_coat_reads_the_same_waterline_across_leaf_boundaries() {
        let mut world = Domain::new_empty(|[x, z]: [f64; 2]| crate::Column {
            height: 0.04 * x.sin() + 0.02 * z.cos(),
            water_level: (x < 1.1).then_some(0.12),
            ..Default::default()
        });
        let map = &mut world.bed.map;
        let leaves = [[-1, -1], [0, 0], [9, 0]].map(|c| map.split.leaf(c));
        map.refine(leaves);
        // Coarse tiles (level 1 = 8x8, level 2 = 4x4) beside the fine area.
        map.ensure([1, 0], 1);
        map.ensure([2, 0], 2);
        let tile_fine = 16i32 << map.split.0;
        let origin = Location::new(-0.193, 0.12, 0.255);
        let bed = world.reach(origin);
        let (pitch, offset) = bed.grid().unwrap();
        for x in [-600, -18, -1, 12, 19, tile_fine - 8, 2 * tile_fine - 8] {
            for z in [-6, -1, 0, 1, 7, tile_fine - 1] {
                let left = [
                    f64::from(x) * pitch - offset[0],
                    0.44,
                    (f64::from(z) + 0.5) * pitch - offset[1],
                ];
                let mut row = [None; 63];
                let dry = bed.row(left, pitch, &mut row);
                let mut all_dry = true;
                for (i, found) in row.into_iter().enumerate() {
                    let at = [left[0] + (i as f64 + 0.5) * pitch, left[1], left[2]];
                    let exact = bed.bare_under(at);
                    assert_eq!(found, exact.map(|(u, _)| u), "{at:?}");
                    all_dry &= exact.is_none_or(|(u, b)| b && u.water.is_infinite());
                }
                assert_eq!(dry, all_dry);
            }
        }
    }

    #[test]
    fn cake_rejection_preserves_upward_momentum_and_stays_spent() {
        let mut world = Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        let mesh = oxel_coat::shapes::Mesh::block([0.04, 0.4, 0.4], 0.04);
        let surface = std::sync::Arc::new(oxel_coat::Surface::new(
            &mesh.corners,
            &mesh.triangles,
            0.02,
        ));
        let mut coat = Coat::new(surface, oxel_coat::Base::PAINT);
        // Pre-coat the vertical panel past CAKE (9.2 mm) so incoming paste is rejected.
        coat.spread(Stuff::Mud, 15., 0.5, |_| true);
        coat.spread(Stuff::Water, 5., 1., |_| true);
        let mut g = Grain::new([0.025, 0.0, 0.0], [-1.0, 5.0, 0.0], [0., 0., 0., 1.6e-5]);
        g.moisture = 0.6;
        world.bed.debris.throw(Location::ZERO, g);
        let motion = Motion::default();
        stick_debris(
            &mut world.bed.debris,
            &mut coat,
            &motion,
            Location::ZERO,
            1. / 60.,
        );
        world
            .bed
            .debris
            .thrown((Location::ZERO, 10.), ([0.; 3], 0., 1. / 60.), |_| {
                panic!("spent grain must not be offered again")
            });
        let grains = world.bed.debris.cloud_grains();
        assert_eq!(grains.len(), 1, "rejected grain must survive in flight");
        let (grain, spent) = grains[0];
        assert!(spent, "cake rejection must mark the grain spent");
        assert!(
            (grain.velocity[1] - 5.0).abs() < 1e-12,
            "upward velocity was clamped from 5.0 to {} ({:?})",
            grain.velocity[1],
            grain.velocity
        );
    }

    #[test]
    fn cake_capped_splash_conserves_water_through_ground() {
        let grain_water = |g: &Grain| {
            let s: f64 = (0..4).map(|n| g.volumes[n] * BULK_DENSITY[n]).sum();
            let p = (g.volumes.iter().sum::<f64>() - s / GRAIN_KG_M3).max(0.);
            g.moisture * p * WATER_DENSITY
        };
        let mesh = oxel_coat::shapes::Mesh::block([0.2, 0.04, 0.2], 0.04);
        let surface = std::sync::Arc::new(oxel_coat::Surface::new(
            &mesh.corners,
            &mesh.triangles,
            0.02,
        ));
        let unit = surface.unit();
        let target = surface
            .spots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.area > 0. && s.out[1] > 0.99)
            .min_by(|(_, a), (_, b)| {
                (a.at[0] * a.at[0] + a.at[2] * a.at[2])
                    .total_cmp(&(b.at[0] * b.at[0] + b.at[2] * b.at[2]))
            })
            .expect("centred top spot")
            .0 as u32;
        let spot_at = surface.spots[target as usize].at;

        // Case 1: unsaturated paste (100 mud + 20 water steps) partially accepted by CAKE cap.
        // Case 2: fully saturated paste (moisture = 1.0) where returned water overflows surviving pores into spray.
        for (saturated, water_kg) in [(false, 20. * unit), (true, 0.)] {
            let mut world = Domain::new_empty(|_: [f64; 2]| crate::Column::default());
            let mut coat = Coat::new(surface.clone(), oxel_coat::Base::PAINT);
            let fill_steps = 1_174_557_u32;
            let share = (177.0_f32 / 255.0).powi(2);
            assert_eq!(coat.put(target, Stuff::Mud, fill_steps, share), 0);
            let mud_kg = 100. * unit;
            let mud_vol = mud_kg / BULK_DENSITY[3];
            let pores = (mud_vol - mud_kg / GRAIN_KG_M3).max(0.);
            let mut g = Grain::new(
                [
                    f64::from(spot_at[0]),
                    f64::from(spot_at[1]) + 0.005,
                    f64::from(spot_at[2]),
                ],
                [0., -2., 0.],
                [0., 0., 0., mud_vol],
            );
            g.moisture = if saturated {
                1.
            } else {
                (water_kg / WATER_DENSITY / pores).clamp(0., 1.)
            };
            let coat_water_before = coat.by_stuff()[WATER];
            let total_water_before =
                coat_water_before + grain_water(&g) + world.bed.debris.water() * WATER_DENSITY;
            world.bed.debris.throw(Location::ZERO, g);
            let motion = Motion::default();
            stick_debris(
                &mut world.bed.debris,
                &mut coat,
                &motion,
                Location::ZERO,
                1. / 60.,
            );
            let surviving_water: f64 = world
                .bed
                .debris
                .cloud_grains()
                .iter()
                .map(|(g, _)| grain_water(g))
                .sum();
            let coat_water_after = coat.by_stuff()[WATER];
            let spray_water_after = world.bed.debris.water() * WATER_DENSITY;
            let total_water_after = coat_water_after + surviving_water + spray_water_after;
            assert!(
                coat_water_after > coat_water_before && surviving_water > 0.,
                "expected partial cake acceptance (saturated={saturated}, coat_delta={}, surviving={surviving_water})",
                coat_water_after - coat_water_before
            );
            if saturated {
                assert!(
                    spray_water_after > 0.,
                    "excess returned water above surviving pores must become airborne spray"
                );
            }
            assert!(
                (total_water_after - total_water_before).abs() < 1e-12,
                "water not conserved across cake cap (saturated={saturated}): lost {:.3} steps ({:.3e} kg)",
                (total_water_before - total_water_after) / unit,
                total_water_before - total_water_after,
            );
        }
    }

    #[test]
    fn stick_debris_checks_every_step_across_rates_and_cloud_shrink() {
        let mesh = oxel_coat::shapes::Mesh::block([0.04, 0.4, 0.4], 0.04);
        let surface = std::sync::Arc::new(oxel_coat::Surface::new(
            &mesh.corners,
            &mesh.triangles,
            0.02,
        ));
        let motion = Motion::default();
        let make_grain = |x: f64, y: f64| {
            let mut g = Grain::new([x, y, 0.], [-10., 0., 0.], [0., 0., 0., 1e-6]);
            g.moisture = 0.6;
            g
        };

        // 1. Fixed rates 30, 60, 144 Hz must catch all 18 aged crossing grains identically.
        for hz in [30usize, 60, 144] {
            let dt = 1. / hz as f64;
            let mut coat = Coat::new(surface.clone(), oxel_coat::Base::PAINT);
            let mut world = Domain::new_empty(|_: [f64; 2]| crate::Column::default());
            for i in 0..18 {
                let y = -0.14 + (i as f64) * 0.016;
                let x = 0.58 + (i as f64) * 0.03;
                world.bed.debris.throw(Location::ZERO, make_grain(x, y));
            }
            // Age grains past dt without crossing x = 0.02 yet (now at x = 0.08 + i*0.03).
            world.bed.debris.advance_clouds_ballistic(0.05);
            let steps = (0.12 / dt).ceil() as usize;
            for _ in 0..steps {
                world.bed.debris.advance_clouds_ballistic(dt);
                stick_debris(
                    &mut world.bed.debris,
                    &mut coat,
                    &motion,
                    Location::ZERO,
                    dt,
                );
            }
            assert_eq!(
                world.bed.debris.soil_in_flight(),
                0,
                "at {hz} Hz, {} of 18 grains passed through the panel unchecked",
                world.bed.debris.soil_in_flight(),
            );
        }

        // 2. Cloud shrinking 17 -> 16 across a 30 Hz -> 144 Hz rate change must not drop grain 2.
        let mut world = Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        let mut coat = Coat::new(surface, oxel_coat::Base::PAINT);
        for i in 0..17 {
            let x = if i < 2 { 0.65 } else { 5.0 };
            let y = if i == 0 {
                -0.05
            } else if i == 1 {
                0.05
            } else {
                0.0
            };
            world.bed.debris.throw(Location::ZERO, make_grain(x, y));
        }
        world.bed.debris.advance_clouds_ballistic(0.05);
        world.bed.debris.advance_clouds_ballistic(1. / 30.);
        stick_debris(
            &mut world.bed.debris,
            &mut coat,
            &motion,
            Location::ZERO,
            1. / 30.,
        );
        world.bed.debris.advance_clouds_ballistic(1. / 144.);
        stick_debris(
            &mut world.bed.debris,
            &mut coat,
            &motion,
            Location::ZERO,
            1. / 144.,
        );
        assert_eq!(
            world.bed.debris.soil_in_flight(),
            15,
            "both crossing grains must stick across 17->16 shrink and 30->144 Hz change (left={})",
            world.bed.debris.soil_in_flight(),
        );
    }

    #[test]
    fn overlapping_parts_in_wear_many_see_waterline_drop_from_earlier_part() {
        let mut world = Domain::new_box(
            |_: [f64; 2]| crate::Column {
                water_level: Some(0.10),
                ..Default::default()
            },
            [[-1., -1.], [1., 1.]],
        );
        let mesh = oxel_coat::shapes::Mesh::block([0.04, 0.02, 0.04], 0.04);
        let surface = std::sync::Arc::new(oxel_coat::Surface::new(
            &mesh.corners,
            &mesh.triangles,
            0.02,
        ));
        let mut part0 = crate::Worn::new(Coat::new(surface.clone(), oxel_coat::Base::PAINT));
        let mut part1 = crate::Worn::new(Coat::new(surface, oxel_coat::Base::PAINT));
        let loc0 = Location::new(0.07, 0.10 + 0.01 - 0.005, 0.07);
        let loc1 = Location::new(0.07, 0.10 + 0.01 - 2e-6, 0.07);
        let q = [0., 0., 0., 1.];
        world.wear_many(
            &mut [(&mut part0, loc0, q), (&mut part1, loc1, q)],
            1. / 60.,
        );
        assert!(
            part0.coat.by_stuff()[WATER] > 0.,
            "first part immersed 5 mm must draw water"
        );
        assert_eq!(
            part1.coat.by_stuff()[WATER],
            0.,
            "second part now above the lowered waterline must not draw a film (got {:.3e} kg)",
            part1.coat.by_stuff()[WATER],
        );
    }

    /// A hundred trunks lie along a road, and mud flies at one end of it. Those at the other
    /// end look at none of it, and the one that it hits still catches it.
    #[test]
    fn a_coat_out_of_reach_looks_at_no_thrown_mud() {
        let looked = || crate::debris::stuck::LOOKED.with(|n| n.get());
        let mesh = oxel_coat::shapes::Mesh::block([0.04, 0.4, 0.4], 0.04);
        let surface = std::sync::Arc::new(oxel_coat::Surface::new(
            &mesh.corners,
            &mesh.triangles,
            0.02,
        ));
        for hz in [30., 60., 144.] {
            let dt = 1. / hz;
            let mut world = Domain::new_empty(|_: [f64; 2]| crate::Column::default());
            for i in 0..18 {
                let y = -0.14 + 0.016 * f64::from(i);
                let mut g = Grain::new([0.5, y, 0.], [-10., 0., 0.], [0., 0., 0., 1e-6]);
                g.moisture = 0.6;
                world.bed.debris.throw(Location::ZERO, g);
            }
            let mut near = Coat::new(surface.clone(), oxel_coat::Base::PAINT);
            let mut far = Coat::new(surface.clone(), oxel_coat::Base::PAINT);
            for _ in 0..(0.1 * hz) as usize {
                world.bed.debris.advance_clouds_ballistic(dt);
                let before = looked();
                for i in 1..100 {
                    let at = Location::new(8. * f64::from(i), 0., 0.);
                    stick_debris(&mut world.bed.debris, &mut far, &Motion::default(), at, dt);
                }
                assert_eq!(looked(), before, "{hz} Hz");
                let here = Location::ZERO;
                stick_debris(
                    &mut world.bed.debris,
                    &mut near,
                    &Motion::default(),
                    here,
                    dt,
                );
            }
            assert!(far.is_empty() && !near.is_empty(), "{hz} Hz");
            assert_eq!(world.bed.debris.soil_in_flight(), 0, "{hz} Hz");
        }
    }

    #[test]
    fn missed_saturated_grain_emits_no_mist_and_burns_no_serial() {
        let mut world = Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        let mesh = oxel_coat::shapes::Mesh::block([0.04, 0.4, 0.4], 0.04);
        let surface = std::sync::Arc::new(oxel_coat::Surface::new(
            &mesh.corners,
            &mesh.triangles,
            0.02,
        ));
        let mut coat = Coat::new(surface, oxel_coat::Base::PAINT);
        let mut g = Grain::new([0.05, 0., 0.], [1., 0., 0.], [0., 0., 0., 5.7e-8]);
        g.moisture = 1.;
        world.bed.debris.throw(Location::ZERO, g);
        let serial_before = world.bed.debris.serial_count();
        let motion = Motion::default();
        stick_debris(
            &mut world.bed.debris,
            &mut coat,
            &motion,
            Location::ZERO,
            1. / 60.,
        );
        assert_eq!(
            world.bed.debris.water(),
            0.,
            "missed saturated grain must not emit spurious mist ({:.3e} m³)",
            world.bed.debris.water(),
        );
        assert_eq!(
            world.bed.debris.serial_count(),
            serial_before,
            "missed saturated grain must not advance debris serial IDs"
        );
    }

    #[test]
    fn wear_many_skips_rescan_when_changed_column_misses_later_part() {
        let mut world = Domain::new_box(
            |p: [f64; 2]| crate::Column {
                water_level: (p[1] > 1.4 || p[1] < -1.0).then_some(0.10),
                ..Default::default()
            },
            [[-3., -3.], [3., 3.]],
        );
        let body_mesh = oxel_coat::shapes::Mesh::block([1.2, 0.04, 4.0], 0.2);
        let body_surf = std::sync::Arc::new(oxel_coat::Surface::new(
            &body_mesh.corners,
            &body_mesh.triangles,
            0.04,
        ));
        let wheel_mesh = oxel_coat::shapes::Mesh::block([0.2, 0.04, 0.2], 0.04);
        let wheel_surf = std::sync::Arc::new(oxel_coat::Surface::new(
            &wheel_mesh.corners,
            &wheel_mesh.triangles,
            0.04,
        ));
        let mut body = crate::Worn::new(Coat::new(body_surf, oxel_coat::Base::PAINT));
        let mut wheel = crate::Worn::new(Coat::new(wheel_surf, oxel_coat::Base::RUBBER));
        let half = 0.025f64;
        let q_tilt = [half.sin(), 0., 0., half.cos()];
        let body_loc = Location::new(0., 0.16, 0.);
        let wheel_loc = Location::new(0., 0.08, -1.5);
        world.wear_many(
            &mut [
                (&mut body, body_loc, q_tilt),
                (&mut wheel, wheel_loc, [0., 0., 0., 1.]),
            ],
            1. / 60.,
        );
        assert!(
            body.coat.by_stuff()[WATER] > 0.,
            "front bumper must dip into water"
        );
        assert!(
            wheel.coat.by_stuff()[WATER] > 0.,
            "rear wheel must dip into rear pool"
        );
        let rescans = WEAR_MANY_RESCANS.with(std::cell::Cell::get);
        assert_eq!(
            rescans, 0,
            "rear wheel clear of changed front bumper column must not discard its pre-scan (rescans={rescans})"
        );
    }
}
