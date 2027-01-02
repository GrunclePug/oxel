//! What a player sees of it. Snakes of snow or sand stream over the ground, and
//! in a strong wind a veil of snow or dust hangs above it. It is a picture of the
//! load that the wind carries anyway, so no grain leaves the ground for it.
//!
//! Nothing here changes at once. The wind that it goes by follows the real one
//! within a second or so, and what the ground gives runs smoothly from place to
//! place and from one look at it to the next.
use crate::drift::law::{Grain, Lifts, Snow, Surface, aloft_with, haze_of_sand_with, haze_of_snow};
use crate::drift::sweep::SAND;
use crate::drift::system::{State, lies};
use crate::drift::things::Obstacle;
use crate::drift::{CELL, Drifts, Lies, SIDE, Weather};
use crate::{Covering, Domain, Location, Material, Medium, Particle};
use oxel_systems::{Air, Field, Time, params};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::hash::{BuildHasherDefault, Hasher};

params! {
    /// Blowing snow and sand streamers and storm haze around the camera.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Picture {
        /// How long each ground streamer lasts.
        pub lasts: f64 = 4., "snakes last" [0.5..=20., "s", 0.5];
        /// Distance out to which ground streamers are shown.
        pub far: f64 = 23., "snakes seen up to" [5.0..=60., "m", 1.];
        /// How fast the bends travel along each streamer.
        pub sways: f64 = 0.7, "bends sway" [0.0..=3., "rad/s", 0.1];
        /// Strongest wind gusts over the mean wind.
        pub gusts: f64 = 1.2, "gusts" [1.0..=3., "", 0.05];
        /// Time over which the visible wind catches up with the air.
        pub follows: f64 = 1.2, "wind follows in" [0.1..=10., "s", 0.1];
        /// Limit on storm haze thickness so nearby craft stay readable in a blizzard.
        pub veil_cap: f64 = 0.17, "thickest haze" [0.02..=0.6, "1/m", 0.005];
    }
}

/// A pattern of balls that travels with the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerParams {
    /// There is one in each square of so many cells.
    pub square: i128,
    /// They show up to so many metres away.
    pub far: f64,
    /// Seconds from the birth to the end of one.
    pub lasts: f64,
}

/// The numbers behind the picture of the drift. Lengths are in m, times in s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeenParams {
    /// Snakes of sand are 0.2 m wide and a metre apart in any wind (Baas and Sherman
    /// 2005, https://doi.org/10.1029/2004JF000270), and those of snow 0.1 to 0.2 m
    /// wide. Here one is 4 to 8 m long, and so there is one to 16 m². Real ones
    /// reach further, but here they overlap.
    pub snakes: LayerParams,
    /// Least and greatest deviation of a ball in a snake. In between it goes with the
    /// height that grains hop to.
    pub beads: [f64; 2],
    /// Way from one ball to the next in deviations. At 2 their sum swings by 1.4 %,
    /// at 2.7 by 13 %.
    pub apart: f64,
    /// Deviation at both ends of a snake over that in its middle.
    pub tapers: f64,
    /// Power of the way along a snake that makes its tail longer than its head.
    pub trails: f64,
    /// Way to both sides and length of its bends, and by how many radians they run
    /// along it in a second at most. A guess by eye.
    pub bends: [f64; 2],
    pub sways: f64,
    /// Snakes are faster or slower than the mean by up to this share.
    pub paces: f64,
    /// Speed of snakes over that of the wind 10 m up, some centimetres over a ground
    /// of a millimetre.
    pub low: f64,
    /// The veil at the ground, where it is densest, and its softer upper part. Its
    /// balls overlap.
    pub veils: [LayerParams; 2],
    /// Heights of their middles over the ground, and their deviations.
    pub heights: [f64; 2],
    pub balls: [f64; 2],
    /// Height of a driver's eye.
    pub eye: f64,
    /// Power of height that the wind grows with (Tabler 2003, eq. 3.3).
    pub shear: f64,
    /// A veil that takes less than this from a ray does not show, 1/m. One sees for
    /// more than a kilometre through it. It comes in from half of that on.
    pub thin: f64,
    /// Soft ceiling on veil extinction, 1/m, so extreme winds stay readable in gust
    /// bands rather than turning into a flat opaque wall.
    pub veil_cap: f64,
    /// Width of the dust in the veil over sand.
    pub dust: f64,
    /// Time in which the wind of the picture follows that at the eye.
    pub follows: f64,
    /// Strongest gusts over the mean wind. Loose ground gives grains when these can
    /// lift them, and does so little by little within such a share of that wind.
    pub gusts: f64,
    pub ramp: f64,
    /// Ways over which snakes and the veil thin out by a factor of e over ground
    /// that gives nothing. A guess: what hops goes on for some tens of metres over
    /// ice, and what hangs in the air for longer.
    pub fetches: [f64; 2],
    /// Ways over which loose ground fills them up again and water swallows them.
    pub fills: f64,
    pub drowns: f64,
    /// It looks at the ground anew after so long, and up to twice as long.
    pub known: f64,
    /// Times in which it follows what it has found, in supply and in height.
    pub eases: [f64; 2],
    /// It forgets what nobody asked for in so long.
    pub forgets: f64,
    /// Share of a whole snake or ball below which it is not worth drawing.
    pub faint: f64,
}
impl SeenParams {
    pub const CALIBRATED: Self = Self {
        snakes: LayerParams {
            square: 36,
            far: 23.,
            lasts: 4.,
        },
        beads: [0.13, 0.16],
        apart: 2.,
        tapers: 0.35,
        trails: 1.4,
        bends: [0.24, 7.5],
        sways: 0.7,
        paces: 0.15,
        low: 0.4,
        veils: [
            LayerParams {
                square: 23,
                far: 50.,
                lasts: 15.,
            },
            LayerParams {
                square: 72,
                far: 60.,
                lasts: 15.,
            },
        ],
        heights: [0.4, 6.],
        balls: [1.1, 4.5],
        eye: 1.5,
        shear: 1. / 7.,
        thin: 3e-3,
        veil_cap: 0.17,
        dust: 4e-5,
        follows: 1.2,
        gusts: 1.2,
        ramp: 0.05,
        fetches: [70., 140.],
        fills: 8.,
        drowns: 3.,
        known: 1.,
        eases: [0.5, 0.3],
        forgets: 8.,
        faint: 3e-3,
    };
}
impl Default for SeenParams {
    fn default() -> Self {
        Self::CALIBRATED
    }
}
const P: SeenParams = SeenParams::CALIBRATED;

/// Balls in a snake, and places along it where it looks at the ground.
const BEADS: usize = 28;
const NODES: usize = 5;
/// Colder than this in °C snow sticks no less.
const COLDEST: f64 = -27.;
/// Patterns of a renderer repeat after so many metres, see [`Particle::drift`].
const LAP: f64 = 2304.;
/// Ways up the wind at which it looks for ground that gives grains, m. From the
/// fourth on it looks at a coarser grid.
const UPWIND: [f64; 7] = [0., 4.5, 10., 20., 40., 80., 160.];
const COARSE: usize = 3;

/// How a snake lies in the wind of one tick.
#[derive(Clone, Copy, Debug)]
struct Stream {
    /// Where the wind blows to, of length one.
    way: [f64; 2],
    /// Speed of the snakes, m/s, and the way between two balls, m.
    low: f64,
    apart: f64,
}
/// The wind that the picture goes by, and how far the air has come since the world
/// began to show it, m: right over the ground, and in both parts of the veil.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Come {
    at: Option<Time>,
    /// 10 m up, m/s.
    wind: Option<[f64; 2]>,
    /// Along and across the wind at the last eye, relative to the fronts.
    front: [f64; 2],
    low: [f64; 2],
    veils: [[f64; 2]; 2],
}

/// Places on a grid are asked for thousands of times in a tick.
#[derive(Default)]
struct Mix(u64);
impl Hasher for Mix {
    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            self.0 = (self.0 ^ u64::from_le_bytes(word)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            self.0 ^= self.0 >> 29;
        }
    }
    fn finish(&self) -> u64 {
        self.0
    }
}
/// What was found at a place of a grid, and how much of it shows by now.
#[derive(Clone, Copy)]
struct Node<const N: usize> {
    /// When it has to look again, and when somebody asked last.
    until: Time,
    asked: Time,
    found: [f64; N],
    shows: [f64; N],
}
/// Numbers that are known at one cell in each square of so many. Between these they
/// run evenly, and in time they follow what is found.
struct Grid<const N: usize> {
    wide: i128,
    eases: f64,
    nodes: HashMap<[i64; 2], Node<N>, BuildHasherDefault<Mix>>,
}
impl<const N: usize> Grid<N> {
    fn new(wide: usize, eases: f64) -> Self {
        Self {
            wide: wide as i128,
            eases,
            nodes: HashMap::default(),
        }
    }
    fn at(
        &mut self,
        at: Location,
        now: Time,
        look: &mut impl FnMut([i128; 2]) -> [f64; N],
    ) -> [f64; N] {
        let wide = self.wide;
        let from = at.cell.map(|c| c - wide / 2);
        let first = from.map(|c| c.div_euclid(wide));
        let part = [0, 1]
            .map(|k| (from[k].rem_euclid(wide) as f64 + at.local[2 * k] / CELL) / wide as f64);
        let mut sum = [0.; N];
        for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let share = [i, j].map(|end| end as f64);
            let share = [0, 1].map(|k| 1. - (share[k] - part[k]).abs());
            let shows = self.node([first[0] + i, first[1] + j], now, look);
            (0..N).for_each(|n| sum[n] += share[0] * share[1] * shows[n]);
        }
        sum
    }
    fn node(
        &mut self,
        key: [i128; 2],
        now: Time,
        look: &mut impl FnMut([i128; 2]) -> [f64; N],
    ) -> [f64; N] {
        let cell = key.map(|k| k * self.wide + self.wide / 2);
        // Not all of them come up again in the same tick.
        let until = || now.after(P.known * (1. + dice(key, 0, 6)));
        let node = self.nodes.entry(key.map(|k| k as i64)).or_insert_with(|| {
            let found = look(cell);
            Node {
                until: until(),
                asked: now,
                found,
                shows: found,
            }
        });
        if node.asked == now {
            return node.shows;
        }
        if node.until <= now {
            (node.found, node.until) = (look(cell), until());
        }
        let share = nearer(Time(now.0 - node.asked.0).seconds(), self.eases);
        for (shows, found) in node.shows.iter_mut().zip(node.found) {
            *shows += share * (found - *shows);
        }
        node.asked = now;
        node.shows
    }
    fn forget(&mut self, before: Time) {
        self.nodes.retain(|_, node| node.asked >= before);
    }
}

/// What is known of the ground around the eye. So land that gives nothing costs next
/// to nothing.
pub(crate) struct Known {
    chart: u32,
    /// Actual paths, including bends around moving bodies, for interpolation.
    previous: HashMap<u32, Location, BuildHasherDefault<Mix>>,
    /// Shares of the ground that give snow and sand in this wind, and of water. The
    /// second one is coarser.
    gives: [Grid<3>; 2],
    /// Snow and sand that fly there, over as much as the wind can carry: right over
    /// the ground, then in the veil.
    flies: Grid<4>,
    /// Elevation, m.
    tops: Grid<1>,
    /// When it last forgot something.
    tidied: Time,
}
impl Default for Known {
    fn default() -> Self {
        Self {
            chart: 0,
            previous: HashMap::default(),
            gives: [Grid::new(SIDE, 0.), Grid::new(4 * SIDE, 0.)],
            // The same squares as the tiles of the drift.
            flies: Grid::new(SIDE, P.eases[0]),
            tops: Grid::new(SIDE / 2, P.eases[1]),
            tidied: Time(0),
        }
    }
}
impl Known {
    /// Drop what lies behind, some of it at a time.
    fn tidy(&mut self, now: Time) {
        if now >= self.tidied && now < self.tidied.after(0.5 * P.forgets) {
            return;
        }
        self.tidied = now;
        let before = now.after(-P.forgets);
        self.gives.iter_mut().for_each(|grid| grid.forget(before));
        self.flies.forget(before);
        self.tops.forget(before);
    }
}

/// Share of the way to a goal that one comes in a while.
fn nearer(dt: f64, eases: f64) -> f64 {
    if eases > 0. {
        1. - (-dt / eases).exp()
    } else {
        1.
    }
}
/// From 0 to 1 without a kink.
fn smooth(x: f64) -> f64 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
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
    layer: LayerParams,
    come: [f64; 2],
    now: f64,
) -> impl Iterator<Item = Square> {
    let LayerParams {
        square: wide,
        far,
        lasts,
    } = layer;
    let whole = come.map(|m| (m / CELL).floor());
    let part = [0, 1].map(|k| come[k] - whole[k] * CELL);
    let middle = [0, 1].map(|k| (eye.cell[k] - whole[k] as i128).div_euclid(wide));
    let reach = (far / (wide as f64 * CELL)).ceil() as i128;
    let keys = (-reach..=reach).flat_map(move |z| (-reach..=reach).map(move |x| [x, z]));
    let one = move |[x, z]: [i128; 2]| {
        let key = [middle[0] + x, middle[1] + z];
        let clock = now / lasts + dice(key, 0, 1);
        let (life, age) = (clock.floor() as i64, clock.fract());
        let place = |k: usize| dice(key, life, 2 + k as u64) * wide as f64 * CELL + part[k];
        let corner = Location {
            chart: eye.chart,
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
    keys.map(one).filter(|s| s.shows > P.faint)
}
impl Square {
    fn name(&self, k: usize) -> u32 {
        (self.dice(10 + k as u64) * f64::from(u32::MAX)) as u32
    }
    fn dice(&self, which: u64) -> f64 {
        dice(self.key, self.life, which)
    }
    /// How much of snow and of sand it shows, when so much of each flies there. Most
    /// have only one of them, and the more of a kind there is the more squares have
    /// that.
    fn kinds(&self, [snow, sand]: [f64; 2]) -> [f64; 2] {
        let all = snow + sand;
        if all <= P.faint {
            return [0.; 2];
        }
        let snowy = smooth((snow / all - 0.9 * self.dice(5)) / 0.1);
        [all * snowy, all * (1. - snowy)]
    }
    /// Where a ball of a snake lies seen from its middle, `along` balls to the front.
    fn bead(&self, stream: &Stream, along: f64, age: f64, picture: &Picture) -> [f64; 2] {
        let [x, z] = stream.way;
        let faster = P.paces * (2. * self.dice(7) - 1.) * stream.low;
        let turn = TAU * self.dice(4) + picture.sways * (2. * self.dice(8) - 1.) * age;
        let on = along * stream.apart;
        let off = P.bends[0] * (TAU * on / P.bends[1] + turn).sin();
        let on = on + faster * (age - 0.5 * picture.lasts);
        [on * x - off * z, on * z + off * x]
    }
}

/// A round ball of haze whose grains cover so many m² altogether.
struct Ball {
    at: Location,
    pace: [f64; 2],
    /// Speed of the air that it rides on, and how far that has come.
    breeze: [f64; 2],
    come: [f64; 2],
    wide: f64,
    area: f64,
    grain: Grain,
    /// Width in m of the grains or of what hangs with them.
    size: f64,
    id: u32,
    age: f64,
}
impl Ball {
    fn picture(&self) -> Particle {
        let snow = matches!(self.grain, Grain::Snow);
        let flat = |[x, z]: [f64; 2]| [x as f32, 0., z as f32];
        Particle {
            position: self.at,
            velocity: [self.pace[0], 0., self.pace[1]],
            pace: flat(self.pace),
            breeze: flat(self.breeze),
            drift: flat(self.come.map(|m| m.rem_euclid(LAP))),
            radius: (0.75 / PI * self.area * self.size / 1.5).cbrt() as f32,
            drop_diameter: self.size as f32,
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
/// Any size gives the same picture of snow. What flies high has about this one.
const FLAKE: f64 = 1e-4;

/// One kind of grain in the wind of this tick.
struct Kind {
    /// Loose ground under grains that fly already.
    on: Surface,
    /// Friction speed of the strongest gusts over ground at rest.
    still: f64,
    /// Mean load of the wind that the drift goes by, kg/m/s.
    open: f64,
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
    /// let drifts = oxel_ground::drift::Drifts::join(&mut world);
    /// // In every tick from then on:
    /// world.step_empty(1. / 60., Location::ZERO);
    /// drifts.show(&mut world, Location::ZERO);
    /// assert!(world.particles().len() > 100);
    /// ```
    pub fn show(&self, world: &mut Domain, eye: Location) {
        let now = world.graph().now();
        let (mut come, mut known, mut seen) = {
            let mut state = world.graph_mut().edit(&self.state);
            let state = &mut *state;
            (
                state.come,
                std::mem::take(&mut state.known),
                std::mem::take(&mut state.picture_buf),
            )
        };
        if known.chart != eye.chart {
            known = Known {
                chart: eye.chart,
                ..Known::default()
            };
        }
        self.picture(world, eye, now, &mut come, &mut known, &mut seen);
        known.tidy(now);
        world.show(seen.drain(..));
        let mut state = world.graph_mut().edit(&self.state);
        state.eye = Some(eye);
        (state.come, state.known, state.picture_buf) = (come, known, seen);
    }
    fn picture(
        &self,
        world: &Domain,
        eye: Location,
        now: Time,
        come: &mut Come,
        known: &mut Known,
        seen: &mut Vec<Particle>,
    ) {
        let state = world.graph().look(&self.state);
        let lifts = *state.lifts;
        let picture = *state.picture;
        let air = world.ports().air;
        let air = world.graph().look(&air);
        let g = world.graph().look(&world.ports().gravity).down(eye, now);
        let last = come.at.replace(now).unwrap_or(now);
        let dt = Time(now.0 - last.0).seconds().max(0.);
        let here = air.at(eye, 10., now);
        let blows = [here.wind[0], here.wind[2]];
        let old = come.wind.unwrap_or(blows);
        let share = nearer(dt, picture.follows);
        let wind = [0, 1].map(|k| old[k] + share * (blows[k] - old[k]));
        come.wind = Some(wind);

        // Most of the time the wind is too weak for the loosest ground there is, and
        // then nobody has to look at what lies around.
        let speed = wind[0].hypot(wind[1]);
        let thick = here.density();
        let sand = Surface::sand(SAND, 0., thick, g);
        let snow = |celsius: f64| Snow::of(0., celsius, false).surface_with(thick, g, &lifts);
        let keeps = |s: Surface| s.friction(speed * picture.gusts, 10., g) >= s.keep;
        if speed <= 0. || !keeps(snow(COLDEST)) && !keeps(sand) {
            known.previous.clear();
            return;
        }
        let celsius = here.temperature - 273.15;
        let way = wind.map(|k| k / speed);
        // Keep phase local even on distant charts, and turn about the eye when
        // the wind veers. A stationary camera sees a crest every 68 m of travel.
        let [x, _, z] = state
            .eye
            .filter(|old| old.chart == eye.chart)
            .map_or([0.; 3], |old| eye.relative_to(old));
        come.front[0] += way[0] * x + way[1] * z - FRONT_SPEED * speed * dt;
        come.front[1] += way[0] * z - way[1] * x;
        let obstacles = state.things.nearby(
            &world.graph().look(&world.ports().bodies),
            eye,
            picture.far + 15.,
            way,
        );
        let scene = Scene {
            world,
            state: &state,
            lifts,
            picture,
            air: &air,
            eye,
            now,
            dt,
            speed,
            way,
            front: come.front,
            obstacles,
            snowfall: smooth(world.falling().snow / (0.5 / 3600.)),
            fresh: speed - blows[0].hypot(blows[1]),
            thick,
            g,
            warm: smooth(celsius + 0.5),
            kinds: [snow(celsius), sand].map(|loose| {
                Kind::new(
                    loose,
                    speed,
                    state.weather.as_ref(),
                    g,
                    &lifts,
                    picture.gusts,
                )
            }),
        };
        scene.snakes(come, known, seen);
        scene.veils(come, known, seen);
        // Mixed ground can supply both kinds to one square. In that rare
        // overflow, leave room for spray from the tyres by dropping the
        // faintest puffs first (projected grain area per puff area).
        const PUFFS: usize = 3400;
        if seen.len() > PUFFS {
            let opacity = |p: &Particle| p.radius.powi(3) / (p.drop_diameter * p.scatter.powi(2));
            seen.select_nth_unstable_by(PUFFS, |a, b| opacity(b).total_cmp(&opacity(a)));
            seen.truncate(PUFFS);
        }
        scene.grains(come, known, seen);
        if dt > 0. {
            for p in seen.iter_mut().filter(|p| p.scatter < 1.) {
                if let Some(&last) = known.previous.get(&p.id) {
                    p.velocity = p.position.relative_to(last).map(|m| m / dt);
                    p.pace = p.velocity.map(|v| v as f32);
                }
            }
        }
        known.previous.clear();
        known.previous.extend(
            seen.iter()
                .filter(|p| p.scatter < 1.)
                .map(|p| (p.id, p.position)),
        );
    }
}

/// Speed of a front over wind speed at 10 m.
const FRONT_SPEED: f64 = 0.75;

/// What the picture of one tick goes by.
struct Scene<'a> {
    world: &'a Domain,
    state: &'a State,
    lifts: Lifts,
    picture: Picture,
    air: &'a Field<Air>,
    eye: Location,
    now: Time,
    /// Seconds since the last picture.
    dt: f64,
    /// The wind 10 m up that the picture goes by: speed in m/s and where it blows to.
    speed: f64,
    way: [f64; 2],
    front: [f64; 2],
    obstacles: Vec<Obstacle>,
    /// Full upper snow veil from 0.5 mm of water per hour on.
    snowfall: f64,
    /// How much that wind is ahead of the one that blows at the eye, m/s.
    fresh: f64,
    /// Density of the air, kg/m³.
    thick: f64,
    /// Downward gravitational acceleration at the eye, m/s².
    g: f64,
    /// 1 from half a degree above the melting point on, and 0 from half a degree
    /// below it down.
    warm: f64,
    /// Snow and sand.
    kinds: [Kind; 2],
}
/// Which of the kinds a grain is.
fn kind(grain: Grain) -> usize {
    usize::from(!matches!(grain, Grain::Snow))
}
impl Kind {
    fn new(
        loose: Surface,
        speed: f64,
        held: Option<&Weather>,
        g: f64,
        lifts: &Lifts,
        gusts: f64,
    ) -> Self {
        let rest = Surface {
            start: f64::INFINITY,
            ..loose
        };
        let on = Surface {
            start: loose.keep,
            ..loose
        };
        let open = held.map_or(0., |w| {
            let loads = w
                .speeds
                .iter()
                .map(|&v| on.load_with(on.friction(v, 10., g), w.air, g, lifts));
            loads.sum::<f64>() / w.speeds.len() as f64
        });
        Self {
            on,
            still: rest.friction(speed * gusts, 10., g),
            open,
        }
    }
}
impl Scene<'_> {
    /// Shares of the ground at a cell that give snow and sand, and of water.
    fn gives(&self, cell: [i128; 2]) -> [f64; 3] {
        let cover = self.world.cover(cell);
        let Lies::Loose { surface, .. } = lies(&cover, self.thick, self.g, &self.lifts) else {
            let water = matches!(cover.what, Covering::Water);
            return [0., 0., f64::from(u8::from(water))];
        };
        let which = kind(surface.grain);
        let mut gives = [0.; 3];
        gives[which] = smooth(0.5 + 0.5 * (self.kinds[which].still / surface.start - 1.) / P.ramp);
        if let Covering::Snow { wet, .. } = cover.what {
            // Snow sticks together in the rain and when it thaws, whatever the wind. As
            // with sand, none of it flies any more once drops have hit half of the land.
            let wet = if wet { 1. } else { smooth(2. * self.state.wet) };
            gives[which] *= 1. - self.warm * wet;
        }
        gives
    }
    /// Snow and sand that fly at a place over as much as this wind can carry: right
    /// over the ground, and in the veil.
    fn flies(&self, known: &mut Known, at: Location) -> [[f64; 2]; 2] {
        let Known { gives, flies, .. } = known;
        let mut look = |cell: [i128; 2]| {
            let middle = Location {
                cell,
                local: [0.; 3],
                ..self.eye
            };
            let found = std::array::from_fn(|i| {
                let [x, z] = self.way.map(|k| -k * UPWIND[i]);
                let grid = &mut gives[usize::from(i >= COARSE)];
                let there = middle.translated([x, 0., z]);
                grid.at(there, self.now, &mut |cell| self.gives(cell))
            });
            let [low, veil] = P.fetches.map(|fetch| arrives(&found, fetch));
            // Behind a wall there is less than on open ground. A tile that the wind
            // has not worked on yet says nothing.
            let tile = cell.map(|c| c.div_euclid(SIDE as i128));
            let shelter = |which: usize| {
                let open = self.kinds[which].open;
                if open > 0. && self.state.drift.stepped(tile) {
                    (self.state.drift.load(tile)[which] / open).min(2.)
                } else {
                    1.
                }
            };
            [low[0] * shelter(0), low[1] * shelter(1), veil[0], veil[1]]
        };
        let [a, b, c, d] = flies.at(at, self.now, &mut look);
        [[a, b], [c, d]]
    }
    fn top(&self, known: &mut Known, at: Location) -> f64 {
        let mut look = |cell| [self.world.cover(cell).top];
        known.tops.at(at, self.now, &mut look)[0]
    }
    /// Wind 10 m over a place, m/s.
    fn gust(&self, at: Location) -> f64 {
        let there = self.air.at(at, 10., self.now).wind;
        (there[0].hypot(there[2]) + self.fresh).max(0.)
    }

    /// A crest about 18 m deep, torn into lobes that move with it. The
    /// velocity field varies gently on top of the travelling pattern.
    fn front(&self, at: Location) -> f64 {
        let [x, _, z] = at.relative_to(self.eye);
        let [u, v] = self.way;
        let across = self.front[1] + u * z - v * x;
        let lobe = TAU * across / 26.;
        let along = self.front[0] + u * x + v * z + 4. * lobe.sin() + 1.4 * (2.3 * lobe).sin();
        let wave = -(TAU * along / 68.).cos();
        let crest = smooth((wave - 0.36) / 0.62);
        let air = (self.gust(at) / self.speed).clamp(0.8, 1.2);
        let torn = (0.84 + 0.34 * (2.2 * lobe + 0.6).cos() + 0.18 * (5.3 * lobe - 1.1).sin())
            .clamp(0.32, 1.24);
        0.04 + 0.96 * crest * (torn * air).min(1.24)
    }

    /// Bend one streamline around the projected hull. Pick its side from the
    /// undulating stream's centre line so adjacent beads take the same flank.
    /// Compress the flow along the sides and leave a quiet patch in the lee.
    fn bend(&self, mut at: Location, lane: Location) -> (Location, f64) {
        let [u, v] = self.way;
        let mut light = 1.;
        for obstacle in &self.obstacles {
            let [x, y, z] = at.relative_to(obstacle.at);
            let along = u * x + v * z;
            let across = u * z - v * x;
            let width = obstacle.across + 0.25;
            let reach = 1. + 2. * width;
            let past = along.abs() - obstacle.along;
            if past > 2. * reach || across.abs() > 3. * width + 1. {
                continue;
            }
            let closed = obstacle.closed * smooth((obstacle.half_height + 0.5 - y.abs()) / 0.5);
            let [lx, _, lz] = lane.relative_to(obstacle.at);
            let side = u * lz - v * lx;
            let near = 1. - smooth((across.abs() - width) / (2. * width + 1.));
            let turn = closed * near * (1. - smooth(past / reach));
            let shift = turn * (across.hypot(width).copysign(side) - across);
            let flank = turn * (1. - smooth((across.abs() - width) / width));
            let ahead = 0.35 * flank * along / (1. + (along / width).powi(2));
            at = at.translated([u * ahead - v * shift, 0., v * ahead + u * shift]);
            let wake = smooth((along - obstacle.along) / reach)
                * (1. - smooth(past / (2. * reach)))
                * (1. - smooth(across.abs() / width));
            // At the stagnation line a streamline fades as a moving
            // obstacle carries it from one side to the other.
            let part = 1. - smooth(8. * turn) * (1. - smooth(side.abs() / 0.35));
            light *= part * (1. + 0.65 * flank) * (1. - 0.85 * closed * wake);
        }
        (at, light.min(2.))
    }

    fn snakes(&self, come: &mut Come, known: &mut Known, seen: &mut Vec<Particle>) {
        let low = P.low * self.speed;
        let breeze = self.way.map(|k| k * low);
        (0..2).for_each(|k| come.low[k] += breeze[k] * self.dt);
        // Half of a ball lies below the ground, and the mean height of the other half
        // is 0.8 deviations.
        let wides = self.kinds.each_ref().map(|kind| {
            let hop = kind
                .on
                .grain
                .hop(kind.on.friction(self.speed, 10., self.g), self.g);
            (hop / 0.8).clamp(P.beads[0], P.beads[1])
        });
        let streams = wides.map(|wide| Stream {
            way: self.way,
            low,
            apart: P.apart * wide,
        });

        // Along a snake from its tail, 0 to 1.
        let part = |k: usize| (k as f64 + 0.5) / BEADS as f64;
        let along = |part: f64| (part - 0.5) * BEADS as f64;
        let bulge: [f64; BEADS] =
            std::array::from_fn(|k| (PI * part(k).powf(P.trails)).sin().powf(1.3));
        let whole: f64 = bulge.iter().sum();
        let layer = LayerParams {
            // Keep roughly the same number of snakes at greater draw distances.
            square: (P.snakes.square as f64 * (self.picture.far / P.snakes.far).max(1.)).ceil()
                as i128,
            far: self.picture.far,
            lasts: self.picture.lasts,
        };
        let field = (layer.square as f64 * CELL).powi(2);
        for square in squares(self.eye, layer, come.low, self.now.seconds()) {
            let gust = self.gust(square.middle);
            for (which, stream) in streams.iter().enumerate() {
                let on = &self.kinds[which].on;
                let load = on.load_with(
                    on.friction(gust, 10., self.g),
                    self.thick,
                    self.g,
                    &self.lifts,
                );
                if load <= 0. {
                    continue;
                }
                let place = |along: f64| {
                    let [x, z] = square.bead(stream, along, square.age, &self.picture);
                    square.middle.translated([x, 0., z])
                };
                let nodes: [Location; NODES] =
                    std::array::from_fn(|n| place(along(n as f64 / (NODES - 1) as f64)));
                let flies = nodes.map(|at| square.kinds(self.flies(known, at)[0])[which]);
                if flies.iter().all(|&share| share <= 0.) {
                    continue;
                }
                // Follow the contour of a bank instead of crossing it head
                // on. Sample the smoothed terrain only at the five nodes.
                let [u, v] = self.way;
                let banks = nodes.map(|at| {
                    let left = self.top(known, at.translated([v, 0., -u]));
                    let right = self.top(known, at.translated([-v, 0., u]));
                    (0.5 * (left - right)).clamp(-0.55, 0.55)
                });
                let over = |at: Location, bank: f64| at.translated([-v * bank, 0., u * bank]);
                let tops = std::array::from_fn(|n| {
                    let at = over(nodes[n], banks[n]);
                    let (at, _) = self.bend(raised(at, self.top(known, at) + 0.15), square.middle);
                    self.top(known, at)
                });
                // m² of grains, which is what stops light.
                let kg = load / low * field * square.shows;
                let area = 1.5 * kg / (on.grain.density() * on.grain.diameter());
                for (k, bulge) in bulge.into_iter().enumerate() {
                    let fly = between(&flies, part(k));
                    if fly * square.shows * bulge < P.faint {
                        continue;
                    }
                    let at = over(place(along(part(k))), between(&banks, part(k)));
                    let top = between(&tops, part(k));
                    let (at, light) = self.bend(raised(at, top + 0.15), square.middle);
                    if light * fly * square.shows * bulge < P.faint {
                        continue;
                    }
                    let ball = Ball {
                        at: raised(at, top),
                        pace: breeze,
                        breeze,
                        come: come.low,
                        wide: wides[which] * (P.tapers + (1. - P.tapers) * bulge),
                        area: 2. * area * fly * bulge * light / whole,
                        grain: on.grain,
                        size: if which == 0 { FLAKE } else { SAND },
                        id: square.name(which * BEADS + k),
                        age: square.age,
                    };
                    seen.push(ball.picture());
                }
            }
        }
    }

    /// Haze that hangs in the air, thinner and slower to change the higher it is.
    fn veils(&self, come: &mut Come, known: &mut Known, seen: &mut Vec<Particle>) {
        // Concentrate the wind's load in short fronts. Limit only the peak
        // over open ground, before tapering to a small fraction in the gaps.
        let hazes = [
            haze_of_snow(self.speed),
            haze_of_sand_with(self.speed, &self.lifts),
        ]
        .map(|haze| {
            let shown = haze * smooth(2. * haze / P.thin - 1.);
            let cap = self.picture.veil_cap;
            cap * (5. * shown / cap).tanh()
        });
        let heights = [P.heights, [0.4, 3.6]];
        let widths = [P.balls, [1.1, 2.0]];
        // What the balls of each part take in their middles, so that both
        // together take the prescribed amount at the eye.
        let middles: [[f64; 2]; 2] = std::array::from_fn(|which| {
            let bell = |part: usize| {
                let off = (P.eye - heights[which][part]) / widths[which][part];
                (-0.5 * off * off).exp()
            };
            let on = &self.kinds[which].on;
            let friction = on.friction(self.speed, 10., self.g);
            let high = aloft_with(on.grain, friction, [P.eye, heights[which][1]], &self.lifts)
                * if which == 0 { self.snowfall } else { 1. };
            // Upper sand balls stay past the foreground so no single near-camera
            // ball rises as a vertical column over sunny clouds; keep low sand
            // scaled for full eye-height extinction where the upper layer clears.
            let near_high = if which == 1 { 0. } else { high };
            [(1. - near_high * bell(1)) / bell(0), high].map(|share| share * hazes[which])
        });
        for (part, layer) in P.veils.into_iter().enumerate() {
            let speed = if part == 0 {
                self.speed * FRONT_SPEED
            } else {
                self.speed * (P.heights[part] / 10.).powf(P.shear)
            };
            let breeze = self.way.map(|k| k * speed);
            (0..2).for_each(|k| come.veils[part][k] += breeze[k] * self.dt);
            if middles.iter().all(|m| m[part] <= 0.) {
                continue;
            }
            let come = come.veils[part];
            let field = (layer.square as f64 * CELL).powi(2);
            for square in squares(self.eye, layer, come, self.now.seconds()) {
                let flies = square.kinds(self.flies(known, square.middle)[1]);
                if flies.iter().all(|&share| share * square.shows < P.faint) {
                    continue;
                }
                let [rx, _, rz] = square.middle.relative_to(self.eye);
                let dist = rx.hypot(rz);
                let top = self.top(known, square.middle);
                let band = self.front(square.middle);
                for (which, fly) in flies.into_iter().enumerate() {
                    // Keep the upper sand veil past the foreground so no single
                    // near-camera ball rises as a brown pillar over sunny clouds.
                    let clear = if which == 1 && part == 1 {
                        smooth((dist - 16.) / 12.)
                    } else {
                        1.
                    };
                    let area = middles[which][part] * band * fly * square.shows * field * clear;
                    if area <= 0. || fly * square.shows < P.faint {
                        continue;
                    }
                    let wide = widths[which][part];
                    let ball = Ball {
                        at: raised(square.middle, top + heights[which][part]),
                        pace: breeze,
                        breeze,
                        come,
                        wide,
                        area: area * TAU.sqrt() * wide,
                        grain: self.kinds[which].on.grain,
                        size: if which == 0 { FLAKE } else { P.dust },
                        id: square.name(2 * (BEADS + part) + which),
                        age: square.age,
                    };
                    seen.push(ball.picture());
                }
            }
        }
    }

    /// Solid bodies only close enough to resolve. Ride the lower veil's wind
    /// on a separate lattice so the GPU never spends haze slots on grains.
    fn grains(&self, come: &Come, known: &mut Known, seen: &mut Vec<Particle>) {
        let strength = smooth((self.speed - 9.) / 12.);
        if strength <= 0. {
            return;
        }
        let layer = LayerParams {
            square: 29,
            far: 14.,
            lasts: 5.,
        };
        let [u, v] = self.way;
        let speed = FRONT_SPEED * self.speed;
        for square in squares(self.eye, layer, come.veils[0], self.now.seconds()) {
            let supply = square.kinds(self.flies(known, square.middle)[0]);
            let top = self.top(known, square.middle);
            let band = self.front(square.middle);
            for (which, fly) in supply.into_iter().enumerate() {
                let snow = which == 0;
                let lift = if snow { 1.3 + self.snowfall } else { 1.7 };
                let height = 0.45 + lift * square.dice(6);
                let (position, light) =
                    self.bend(raised(square.middle, top + height), square.middle);
                let [x, y, z] = position.relative_to(self.eye);
                let distance = x.hypot(z).hypot(y);
                let edge = smooth((distance - 1.5) / 1.5) * smooth((layer.far - distance) / 2.);
                let count = strength * fly * light * edge * square.shows * (24. + 260. * band);
                if count < 1. {
                    continue;
                }
                let velocity = [u * speed, 0., v * speed];
                let solid_radius = if snow { 0.0022 } else { 0.0007 };
                seen.push(Particle {
                    position,
                    velocity,
                    pace: velocity.map(|v| v as f32),
                    within: Medium::Air,
                    water: false,
                    haze: false,
                    solid_count: count as f32,
                    solid_radius,
                    radius: solid_radius * count.cbrt() as f32,
                    strip: [-v as f32 * 2., 0., u as f32 * 2.],
                    arc: [u as f32 * 4.5, 0., v as f32 * 4.5],
                    fan: [0., 0.8, 0.],
                    material: if snow { Material::Snow } else { Material::Sand },
                    mineral_area: if snow { [0.; 4] } else { [0., 1., 0., 0.] },
                    orientation: [0., 0., 0., 1.],
                    id: square.name(2 * (BEADS + 2) + which),
                    age_s: square.age as f32,
                    ..Particle::default()
                });
            }
        }
    }
}
/// The same place at this elevation.
fn raised(at: Location, top: f64) -> Location {
    let [x, _, z] = at.local;
    Location {
        local: [x, top, z],
        ..at
    }
}
/// A value between those at places evenly apart, from 0 at the first to 1 at the last.
fn between(nodes: &[f64; NODES], part: f64) -> f64 {
    let place = part * (NODES - 1) as f64;
    let first = (place as usize).min(NODES - 2);
    nodes[first] + (place - first as f64) * (nodes[first + 1] - nodes[first])
}
/// Snow and sand that come with the wind over grounds like these at [`UPWIND`], over
/// as much as it can carry. They thin out over ground that gives none, and water
/// swallows them.
fn arrives(found: &[[f64; 3]; UPWIND.len()], fetch: f64) -> [f64; 2] {
    let last = found[found.len() - 1];
    let mut flies = [last[0], last[1]];
    for i in (1..found.len()).rev() {
        let way = UPWIND[i] - UPWIND[i - 1];
        let [snow, sand, water] = std::array::from_fn(|k| 0.5 * (found[i][k] + found[i - 1][k]));
        let left = |over: f64| (-way / over).exp();
        let dry = (-water * way / P.drowns).exp();
        for (flies, gives) in flies.iter_mut().zip([snow, sand]) {
            *flies *= dry * (gives + (1. - gives) * left(fetch));
        }
        let room = (1. - flies[0] - flies[1]).max(0.);
        for (flies, gives) in flies.iter_mut().zip([snow, sand]) {
            *flies += room * gives * (1. - left(P.fills));
        }
    }
    // Over water itself nothing hops on.
    flies.map(|share| share * (1. - found[0][2]))
}
