//! What a player sees of it. Snakes of snow or sand stream over the ground, and
//! in a strong wind a veil hangs above the snow. It is a picture of the load that
//! the wind carries anyway, so no grain leaves the ground for it.
use crate::law::{Grain, Snow, Surface, haze_of_snow};
use crate::sweep::SAND;
use crate::{CELL, Drifts, Lies, SIDE};
use oxel_ground::{Covering, Domain, Location, Material, Particle};
use oxel_systems::Time;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

/// Snakes live in squares of so many cells, and show up to so many metres away.
///
/// Those of sand are 0.2 m wide and a metre apart in any wind (Baas and Sherman
/// 2005, https://doi.org/10.1029/2004JF000270), and those of snow 0.1 to 0.2 m
/// wide. Here one is 6 m long, and so there is one to 6 m². Real ones reach further
/// than 50 m, but here they overlap.
const SQUARE: i128 = 24;
const NEAR: f64 = 26.;
/// Seconds from the birth to the end of one.
const LASTS: f64 = 4.;
/// Balls of haze in a snake, their deviation and the way between two, m.
const BEADS: usize = 22;
const BEAD: f64 = 0.1;
const APART: f64 = 0.27;
/// Way in m to both sides and length in m of its bends. A guess by eye.
const BENDS: [f64; 2] = [0.2, 4.5];
/// Grains hop on over ground that gives none, and show there when loose ground lies
/// so many metres upwind.
const UPWIND: [f64; 5] = [0., 4., 10., 20., 40.];
/// The same for the veil. Its balls overlap, and it is densest at the ground.
const FIELD: i128 = 40;
const FAR: f64 = 50.;
const BALL: f64 = 1.7;
const DRIFTS: f64 = 15.;
/// Height of a driver's eye, m.
const EYE: f64 = 1.5;
/// A veil that takes less than this from a ray does not show, 1/m. One sees for
/// more than a kilometre through it.
const THIN: f64 = 3e-3;
/// Colder than this in °C snow sticks no less.
const COLDEST: f64 = -27.;
/// Patterns of a renderer repeat after so many metres, see [`Particle::drift`].
const LAP: f64 = 2304.;

/// What gives grains is known for one cell in each square of so many, for this many
/// seconds and up to twice as long.
const PATCH: i128 = 16;
const KNOWN: f64 = 1.;

/// How far the air has come since the world began to show it, m: right over the
/// ground, and at the height of the eye.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Come {
    at: Option<Time>,
    low: [f64; 2],
    high: [f64; 2],
}
/// What lay on the patches of ground around the eye when they were looked at last, and
/// until when that counts. So land that gives nothing costs next to nothing.
#[derive(Default)]
pub(crate) struct Known(HashMap<[i128; 2], (Time, Lies)>);
impl Known {
    /// What lies about there.
    fn lies(&mut self, at: Location, now: Time, look: impl FnOnce([i128; 2]) -> Lies) -> Lies {
        let patch = at.cell.map(|c| c.div_euclid(PATCH));
        let fresh = self.0.get(&patch).filter(|(until, _)| *until > now);
        if let Some((_, lies)) = fresh {
            return *lies;
        }
        let lies = look(patch.map(|k| k * PATCH + PATCH / 2));
        // Not all of them come up again in the same tick.
        let until = now.after(KNOWN * (1. + dice(patch, 0, 6)));
        self.0.insert(patch, (until, lies));
        lies
    }
}

/// Numbers from 0 to 1 that look random, and are the same whenever asked.
fn dice(square: [i128; 2], life: i64, which: u64) -> f64 {
    let mut h = which.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for k in [square[0] as u64, square[1] as u64, life as u64] {
        h = (h ^ k).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 29;
    }
    (h.wrapping_mul(0x94D0_49BB_1331_11EB) >> 11) as f64 / (1_u64 << 53) as f64
}

/// One square of a pattern that travels with the air.
struct Square {
    key: [i128; 2],
    /// Which of its lives it is in, its age in s, and how much of it shows. The
    /// mean of that over a life is one.
    life: i64,
    age: f64,
    shows: f64,
    middle: Location,
}
/// Those around the eye.
fn squares(
    eye: Location,
    wide: i128,
    far: f64,
    come: [f64; 2],
    now: f64,
    lasts: f64,
) -> Vec<Square> {
    let whole = come.map(|m| (m / CELL).floor());
    let part = [0, 1].map(|k| come[k] - whole[k] * CELL);
    let middle = [0, 1].map(|k| (eye.cell[k] - whole[k] as i128).div_euclid(wide));
    let reach = (far / (wide as f64 * CELL)).ceil() as i128;
    let keys = (-reach..=reach).flat_map(|z| (-reach..=reach).map(move |x| [x, z]));
    let one = |[x, z]: [i128; 2]| {
        let key = [middle[0] + x, middle[1] + z];
        let clock = now / lasts + dice(key, 0, 1);
        let (life, age) = (clock.floor() as i64, clock.fract());
        let place = |k: usize| dice(key, life, 2 + k as u64) * wide as f64 * CELL + part[k];
        let corner = Location {
            chart: 0,
            cell: [0, 1].map(|k| key[k] * wide + whole[k] as i128),
            local: [0.; 3],
        };
        let middle = corner.translated([place(0), 0., place(1)]);
        let [x, _, z] = middle.relative_to(eye);
        let edge = 1. - (x * x + z * z) / (far * far);
        let shows = 2. * (PI * age).sin().powi(2) * (2. * edge).clamp(0., 1.);
        Square {
            key,
            life,
            age: age * lasts,
            shows,
            middle,
        }
    };
    keys.map(one).filter(|s| s.shows > 0.).collect()
}

/// A round ball of haze whose grains cover so many m² altogether.
struct Ball {
    at: Location,
    speed: [f64; 2],
    come: [f64; 2],
    wide: f64,
    area: f64,
    grain: Grain,
    id: u32,
    age: f64,
}
impl Ball {
    fn picture(&self) -> Particle {
        let size = match self.grain {
            // Any size gives the same picture. What flies high has about this one.
            Grain::Snow => 1e-4,
            Grain::Sand(diameter) => diameter,
        };
        let pace = [self.speed[0] as f32, 0., self.speed[1] as f32];
        let snow = matches!(self.grain, Grain::Snow);
        Particle {
            position: self.at,
            velocity: [self.speed[0], 0., self.speed[1]],
            pace,
            breeze: pace,
            drift: [
                self.come[0].rem_euclid(LAP) as f32,
                0.,
                self.come[1].rem_euclid(LAP) as f32,
            ],
            radius: (0.75 / PI * self.area * size / 1.5).cbrt() as f32,
            drop_diameter: size as f32,
            scatter: self.wide as f32,
            haze: true,
            material: if snow { Material::Snow } else { Material::Sand },
            mineral_area: if snow { [0.; 4] } else { [0., 1., 0., 0.] },
            orientation: [0., 0., 0., 1.],
            id: self.id,
            age_s: self.age as f32,
            ..Particle::default()
        }
    }
}

impl Drifts {
    /// Show what flies around the eye, until the next tick begins. Call it after
    /// each step of the world. It changes nothing on the ground.
    ///
    /// ```
    /// # use oxel_ground::{Column, Domain, Location, Wind};
    /// # let mut world = Domain::new_empty(|_: [f64; 2]| Column { snow_depth: 0.3, ..Column::default() });
    /// world.set_weather(0., -8., false);
    /// world.set_wind(Wind { speed: 14., ..Wind::default() });
    /// let drifts = oxel_drift::Drifts::join(&mut world);
    /// // In every tick from then on:
    /// world.step_empty(1. / 60., Location::ZERO);
    /// drifts.show(&mut world, Location::ZERO);
    /// assert!(world.particles().len() > 100);
    /// ```
    pub fn show(&self, world: &mut Domain, eye: Location) {
        let now = world.graph().now();
        let mut known = std::mem::take(&mut world.graph_mut().edit(&self.state).known);
        let (seen, come) = self.picture(world, eye, now, &mut known);
        // Nobody asks again for what lies behind.
        if known.0.len() > 20_000 || seen.is_empty() && come.at.is_none() {
            known.0.clear();
        }
        {
            let mut state = world.graph_mut().edit(&self.state);
            (state.come, state.known) = (come, known);
        }
        world.show(seen);
    }
    fn picture(
        &self,
        world: &Domain,
        eye: Location,
        now: Time,
        known: &mut Known,
    ) -> (Vec<Particle>, Come) {
        let state = world.graph().look(&self.state);
        let mut come = state.come;
        let last = come.at.replace(now).unwrap_or(now);
        let mut seen = vec![];
        let Some(weather) = state.weather.as_ref().filter(|w| super::system::windy(w)) else {
            return (seen, come);
        };
        // Most of the time the wind is too weak for the loosest ground there is, and
        // then nobody has to look at what lies around.
        let top = weather.speeds.iter().fold(0_f64, |a, &b| a.max(b));
        let loosest = [
            Snow::of(0., COLDEST, false).surface(weather.air),
            Surface::sand(SAND, 0., weather.air),
        ];
        if loosest.iter().all(|s| s.friction(top, 10.) < s.start) {
            return (seen, come);
        }
        let air = world.ports().air;
        let air = world.graph().look(&air);
        let dt = Time(now.0 - last.0).seconds();
        let mean = weather.speeds.iter().sum::<f64>() / weather.speeds.len() as f64;
        // Some centimetres up over a ground of a millimetre, and at the eye (Tabler
        // 2003, eq. 3.3).
        let [low, high] = [0.4, (EYE / 10_f64).powf(1. / 7.)].map(|share| share * mean);
        for k in 0..2 {
            come.low[k] += low * dt * weather.way[k];
            come.high[k] += high * dt * weather.way[k];
        }
        let gust = |at: Location| {
            let air = air.at(at, 10., now);
            air.wind[0].hypot(air.wind[2])
        };
        let [x, z] = weather.way;
        // The ground that gives what flies there, if this wind takes some of it.
        // Whatever lands in water stays.
        let mut gives = |at: Location| -> Option<Surface> {
            let mut lies = |m: f64| {
                let there = at.translated([-m * x, 0., -m * z]);
                known.lies(there, now, |cell| {
                    super::system::lies(&world.cover(cell), weather.air)
                })
            };
            UPWIND
                .iter()
                .map(|&m| lies(m))
                .take_while(|l| !matches!(l, Lies::Water))
                .find_map(|l| match l {
                    Lies::Loose { surface, .. } => {
                        Some(surface).filter(|s| s.friction(top, 10.) >= s.start)
                    }
                    _ => None,
                })
        };
        let up = |at: Location, height: f64| {
            let [x, _, z] = at.local;
            Location {
                local: [x, height, z],
                ..at
            }
        };
        let clock = now.seconds();
        for square in squares(eye, SQUARE, NEAR, come.low, clock, LASTS) {
            let at = square.middle;
            let Some(surface) = gives(at) else { continue };
            let here = world.cover(at.cell);
            if matches!(here.what, Covering::Water) {
                continue;
            }
            let on = Surface {
                start: surface.keep,
                ..surface
            };
            let carried = |speed: f64| on.load(on.friction(speed, 10.), weather.air);
            // Behind a wall there is less than on open ground.
            let kind = usize::from(!matches!(surface.grain, Grain::Snow));
            let tile = at.cell.map(|c| c.div_euclid(SIDE as i128));
            let shelter = state.drift.holds(tile).then(|| {
                let open = weather.speeds.iter().map(|&v| carried(v)).sum::<f64>();
                state.drift.load(tile)[kind] * weather.speeds.len() as f64 / open
            });
            let load = carried(gust(at)) * shelter.unwrap_or(1.).min(2.);
            if load.is_nan() || load <= 0. {
                continue;
            }
            let wide = SQUARE as f64 * CELL;
            let kg = load / low * wide * wide * square.shows;
            // m² of grains, which is what stops light.
            let area = 1.5 * kg / (surface.grain.density() * surface.grain.diameter());
            let along = |k: usize| (k as f64 - 0.5 * (BEADS - 1) as f64) * APART;
            // The ground at both ends, so that it follows a slope.
            let place =
                |way: f64, off: f64| at.translated([way * x - off * z, 0., way * z + off * x]);
            let [back, front] =
                [along(0), along(BEADS - 1)].map(|s| world.cover(place(s, 0.).cell).top);
            let turn = TAU * dice(square.key, square.life, 4);
            for k in 0..BEADS {
                let way = along(k);
                let off = BENDS[0] * (TAU * way / BENDS[1] + turn).sin();
                let part = (k as f64 + 0.5) / BEADS as f64;
                let top = if part < 0.5 {
                    back + 2. * part * (here.top - back)
                } else {
                    here.top + (2. * part - 1.) * (front - here.top)
                };
                // Half of the ball lies below the ground.
                let ball = Ball {
                    at: up(place(way, off), top),
                    speed: [low * x, low * z],
                    come: come.low,
                    wide: BEAD,
                    area: 2. * area * 2. * (PI * part).sin().powi(2) / BEADS as f64,
                    grain: surface.grain,
                    id: name(&square, k),
                    age: square.age,
                };
                seen.push(ball.picture());
            }
        }
        // What hangs in the air does not follow each gust, and how far one sees was
        // measured in mean winds.
        let haze = haze_of_snow(mean);
        if haze < THIN {
            return (seen, come);
        }
        for square in squares(eye, FIELD, FAR, come.high, clock, DRIFTS) {
            let at = square.middle;
            if !gives(at).is_some_and(|s| matches!(s.grain, Grain::Snow)) {
                continue;
            }
            let here = world.cover(at.cell);
            let wide = FIELD as f64 * CELL;
            let ball = Ball {
                at: up(at, here.top),
                speed: [high * x, high * z],
                come: come.high,
                wide: BALL,
                // The mean over the square at the height of the eye is `haze`.
                area: haze
                    * wide
                    * wide
                    * TAU.sqrt()
                    * BALL
                    * (0.5 * (EYE / BALL).powi(2)).exp()
                    * square.shows,
                grain: Grain::Snow,
                id: name(&square, BEADS),
                age: square.age,
            };
            seen.push(ball.picture());
        }
        (seen, come)
    }
}
fn name(square: &Square, k: usize) -> u32 {
    (dice(square.key, square.life, 10 + k as u64) * f64::from(u32::MAX)) as u32
}
