//! The texture of one object and what acts on it.
#[path = "state.rs"]
pub mod state;

use crate::{
    dip::{Dip, Floor},
    dust::Dose,
    surface::{Front, Stream, Surface, TEXELS, chance, chances, way},
};
use oxel_matter::coating::{
    ALL, Base, EVAPORATES, Habits, STUFFS, State, Stock, Stuff, dries, drips, runs, warms,
};
use oxel_systems::STANDARD_GRAVITY;
use oxel_systems::math::{
    IDENTITY, Quat, Vec3, add, compose, cross, dot, increment, inverse, norm, rotate, scale,
};
use rayon::prelude::*;
use std::sync::Arc;

type V3 = [f32; 3];

/// Most of one material on a texel, in steps of weight.
const FULL: u32 = (1 << 24) - 1;
/// Rounds in one step for what runs fast. Beyond that it runs a little slow.
const ROUNDS: u32 = 3;
/// Drying, frost and warmth look at a tile after so many seconds, the first number where
/// something changes and the second where nothing does.
const SLOW: [f32; 2] = [0.25, 2.];
/// What falls comes to each tile this often, s, all of it since the last time at once.
/// Things that turn look more often: before they are this much further, rad.
const FALLS: f64 = 0.1;
const ARC: f64 = 0.25;
/// Share of a texel that has to move before it is worth a look, for what creeps.
const WORTH: f32 = 0.25;
/// Fines that running water takes along, kg for each kg of it, once it rubs hard enough.
const MURKY: f32 = 0.25;
/// Skin friction of a surface in air and in water.
pub(crate) const DRAG: f32 = 0.004;
/// A tile has to sink by this much in m before those beside it look again.
const LEVEL: f32 = 2e-5;
/// Matter leaves a surface that pulls at it at least this much outwards, as a share of
/// the whole pull.
const ALONG: f32 = 0.05;
/// Estimate for repeated knocks on a moving, mud-covered surface.
/// The thin smear next to the skin stays bonded. Loose clods have a
/// characteristic travel distance in metres (see the field trial in README).
const SMEAR: f32 = 0.0002;
const TRAVEL: f64 = 55.;
/// Largest share of a texel that goes on to others in one round. A thick film carries
/// its own waves on three times as fast as it runs, so half is much.
const MOST: f32 = 0.5;
/// Share that stays of what a surface could just hold after something tore off.
pub(crate) const DEEPER: f32 = 0.8;
const AIR: f32 = 1.2;
/// Upper bounds for the cached checks on a gently driven body, m/s² and m/s.
/// Spinning wheels and sharp acceleration always get the full calculation.
const GENTLE: f32 = 12.;
const BREEZE: f32 = 5.;
/// Upper bound on the pull for the second shedding mask, m/s². Wind
/// drives a film along a panel but does not pull a drop off it.
const LIFT: f32 = 2. * GENTLE;
/// Upper airspeed bound for the cruising flow mask, m/s.
const CRUISE: f32 = 22.;
/// Upper bounds for the spinning-wheel mask, m/s² and m/s.
const SPIN: f32 = 2000.;
const GALE: f32 = 45.;

fn dot3(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn along(a: V3, b: V3, s: f32) -> V3 {
    [a[0] + s * b[0], a[1] + s * b[1], a[2] + s * b[2]]
}
fn size(a: V3) -> f32 {
    dot3(a, a).sqrt()
}

/// How an object moves over one step, in the axes of the place where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// Its origin in m and its attitude at the start of the step.
    pub at: Vec3,
    pub turn: Quat,
    /// m/s and rad/s.
    pub velocity: Vec3,
    pub spin: Vec3,
    /// Gravity less the acceleration of the origin, m/s².
    pub pull: Vec3,
    /// How the spin changes, rad/s².
    pub twist: Vec3,
}
impl Motion {
    /// Where it is so many seconds later.
    pub fn after(&self, seconds: f64) -> Self {
        crate::touch::later(self, seconds)
    }
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            at: [0.; 3],
            turn: IDENTITY,
            velocity: [0.; 3],
            spin: [0.; 3],
            pull: [0., -STANDARD_GRAVITY, 0.],
            twist: [0.; 3],
        }
    }
}

/// Something that flies through the air in many small pieces and stays on what it
/// meets: rain, snow, spray, dust.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cloud {
    pub stuff: Stuff,
    /// kg in a m³ of air.
    pub density: f64,
    pub velocity: Vec3,
    /// Weight of one piece in kg, zero for what comes evenly.
    pub piece: f64,
}
impl Cloud {
    /// Rain of so many mm an hour that falls straight down in this gravity, m/s². The drops
    /// that bring most of it are wider in heavy rain (Marshall and Palmer 1948) and fall
    /// faster (Atlas and others 1973), and all of them with the root of gravity.
    pub fn rain(mm_per_hour: f64, wind: Vec3, gravity: f64) -> Self {
        Self::shower(mm_per_hour / HOUR, wind, gravity)
    }
    /// The same for so many kg on a m² in a second.
    pub fn shower(rate: f64, wind: Vec3, gravity: f64) -> Self {
        let mm_per_hour = rate * HOUR;
        let wide = 1.14 * mm_per_hour.max(0.01).powf(0.21) * 1e-3;
        let falls = (9.65 - 10.3 * (-600. * wide).exp()).max(0.5);
        let falls = falls * (gravity / STANDARD_GRAVITY).max(1e-6).sqrt();
        Self {
            stuff: Stuff::Water,
            density: rate / falls,
            velocity: add(wind, [0., -falls, 0.]),
            piece: 1000. * std::f64::consts::FRAC_PI_6 * wide.powi(3),
        }
    }
}

const HOUR: f64 = 3600.;

/// What the air around an object is like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air<'a> {
    pub wind: Vec3,
    pub celsius: f32,
    /// 0 to 1.
    pub humidity: f32,
    pub sun: Sunshine,
    pub clouds: &'a [Cloud],
}
/// The light of the sun. The rest of a clear sky takes about as much heat again as it sends
/// light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sunshine {
    /// The way to the sun, of length one.
    pub toward: Vec3,
    /// On a face that looks at it, W/m².
    pub beam: f32,
}
impl Sunshine {
    pub const NONE: Self = Self {
        toward: [0., 1., 0.],
        beam: 0.,
    };
    fn close(self, other: Self) -> bool {
        let turned = 1.
            - (0..3)
                .map(|k| self.toward[k] * other.toward[k])
                .sum::<f64>();
        // Three degrees change what a side gets by a twentieth at most.
        (self.beam - other.beam).abs() <= 1. && (turned < 1.4e-3 || self.beam <= 1.)
    }
    /// The same in the axes of an object with this turn.
    fn seen(self, turn: Quat) -> Self {
        Self {
            toward: inverse(turn, self.toward),
            ..self
        }
    }
    /// Whether some of a tile may lie in it, both in the axes of the object.
    fn reaches(&self, front: &Front) -> bool {
        let toward = self.toward.map(|v| v as f32);
        self.beam > 0.
            && dot3(front.out, toward) + front.spread > 0.
            && front.open & way(toward) != 0
    }
}
/// Air that comes to a place behind the object or inside of it, as a share of the speed
/// around it. The air that turns round in the wake of a blunt body is still a fifth to two
/// fifths as fast. An estimate, for nobody has measured it over the sides of these vehicles.
const LEE: f32 = 0.3;
impl Default for Air<'_> {
    fn default() -> Self {
        Self {
            wind: [0.; 3],
            celsius: 15.,
            humidity: 0.7,
            sun: Sunshine::NONE,
            clouds: &[],
        }
    }
}

/// Solid parts over a moving component, for instance an arch above a tyre.
/// The boxes are in the carrier's frame. The offset from the carrier to the
/// component and the carrier's rotation are in world axes.
#[derive(Clone, Copy, Debug)]
pub struct Shelter {
    pub boxes: &'static [[Vec3; 2]],
    pub offset: Vec3,
    pub turn: Quat,
}
impl Shelter {
    fn blocks(&self, turn: Quat, at: V3, from: V3) -> bool {
        let world = |v: V3| rotate(turn, v.map(f64::from));
        let p = inverse(self.turn, add(self.offset, world(at)));
        let along = inverse(self.turn, world(from));
        self.boxes.iter().any(|[lo, hi]| {
            let (mut enter, mut leave) = (0_f64, f64::INFINITY);
            for k in 0..3 {
                if along[k].abs() < 1e-9 {
                    if p[k] < lo[k] || p[k] > hi[k] {
                        return false;
                    }
                    continue;
                }
                let a = (lo[k] - p[k]) / along[k];
                let b = (hi[k] - p[k]) / along[k];
                enter = enter.max(a.min(b));
                leave = leave.min(a.max(b));
                if enter > leave {
                    return false;
                }
            }
            true
        })
    }
}

/// Heat reaching the skin from inside the object. The flux in W/m²
/// falls to zero at the radius, in the same local metres as the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heater {
    pub at: [f32; 3],
    pub radius: f32,
    pub flux: f32,
}

impl Heater {
    fn received(self, at: V3) -> f32 {
        let off = along(at, self.at, -1.);
        self.flux * (1. - dot3(off, off) / self.radius.powi(2).max(1e-8)).max(0.)
    }
}

/// What has left an object in one lump, or as drops of one kind.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Piece {
    /// Where it left and how fast it went, in the axes of the place.
    pub at: Vec3,
    pub velocity: Vec3,
    /// Seconds after the start of the step.
    pub when: f64,
    /// By [`Stuff`], in steps of `unit` kg.
    pub steps: [u32; STUFFS],
    pub unit: f64,
    /// Width of the lumps or drops in it, m.
    pub wide: f32,
    /// The part of the surface that it left, m².
    pub area: f32,
}
impl Piece {
    pub fn kg(&self) -> f64 {
        self.steps.iter().map(|s| f64::from(*s)).sum::<f64>() * self.unit
    }
    pub fn of(&self, stuff: Stuff) -> f64 {
        f64::from(self.steps[stuff as usize]) * self.unit
    }
}

/// What a coat adds to its object, about the origin and in the axes of that.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub kg: f64,
    /// kg m
    pub first: Vec3,
    /// Sums of `kg x x, y y, z z, x y, y z, z x`, kg m².
    pub second: [f64; 6],
}
impl Load {
    fn put(&mut self, kg: f64, [x, y, z]: Vec3) {
        self.kg += kg;
        for (sum, v) in self.first.iter_mut().zip([x, y, z]) {
            *sum += kg * v;
        }
        for (sum, v) in self
            .second
            .iter_mut()
            .zip([x * x, y * y, z * z, x * y, y * z, z * x])
        {
            *sum += kg * v;
        }
    }
    fn plus(&mut self, other: &Self) {
        self.kg += other.kg;
        for (a, b) in self.first.iter_mut().zip(other.first) {
            *a += b;
        }
        for (a, b) in self.second.iter_mut().zip(other.second) {
            *a += b;
        }
    }
    /// Add another load in the same axes.
    pub fn add(&mut self, other: &Self) {
        self.plus(other);
    }
    /// Express this load in a parent frame where its origin lies at `at` and its axes are
    /// turned by `turn`.
    pub fn in_frame(&self, at: Vec3, turn: Quat) -> Self {
        if self.kg <= 0. {
            return Self::default();
        }
        let rh = rotate(turn, self.first);
        let first = add(scale(at, self.kg), rh);
        let [xx, yy, zz, xy, yz, zx] = self.second;
        let s = [[xx, xy, zx], [xy, yy, yz], [zx, yz, zz]];
        let cols = [
            rotate(turn, [1., 0., 0.]),
            rotate(turn, [0., 1., 0.]),
            rotate(turn, [0., 0., 1.]),
        ];
        let mut out = [[0.; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                let mut rot = 0.;
                for a in 0..3 {
                    for b in 0..3 {
                        rot += cols[a][i] * s[a][b] * cols[b][j];
                    }
                }
                out[i][j] = rot + self.kg * at[i] * at[j] + at[i] * rh[j] + rh[i] * at[j];
            }
        }
        Self {
            kg: self.kg,
            first,
            second: [
                out[0][0], out[1][1], out[2][2], out[0][1], out[1][2], out[2][0],
            ],
        }
    }
    /// Moments of inertia about the three axes, kg m².
    pub fn inertia(&self) -> Vec3 {
        let [x, y, z, ..] = self.second;
        [y + z, z + x, x + y]
    }
}

/// Settings for coats. [`Settings::OFF`] keeps no memory, runs no tick and draws no pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub habits: Habits,
}
impl Settings {
    pub const OFF: Self = Self {
        on: false,
        habits: Habits {
            on: false,
            sticks: 1.,
            firm: 1.,
            thick: 1.,
            slips: 1.,
            dust: 1.,
            soot: 1.,
            settles: 1.,
            snow: 1.,
            ice: 1.,
            beads: 1.,
            washes: 1.,
            dries: 1.,
            looks: 10.,
        },
    };
    pub fn from_habits(habits: Habits) -> Self {
        Self {
            on: habits.on,
            habits,
        }
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self::from_habits(Habits::default())
    }
}

/// What the latest step had to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Tiles with something on them, and those of them that moved.
    pub coated: usize,
    pub awake: usize,
    /// How often a tile was gone through, which is what a step costs.
    pub rounds: usize,
    /// Tiles scanned for contact, including those rejected as a whole.
    pub dipped_tiles: usize,
    /// Texels inspected in the latest ground/water `dip` call.
    pub dipped_texels: usize,
}

/// When a tile that holds still has to look again.
#[derive(Clone, Copy, Debug, Default)]
struct Still {
    /// Pull at its middle and the square of the spin then, and by how much the pull
    /// may change before anything moves, m/s².
    pull: V3,
    swirl: f32,
    breeze: V3,
    slack: f32,
    /// The same for a pull away from the surface alone.
    lifts: f32,
    /// Seconds until what creeps has come far enough to count.
    rests: f32,
}

#[derive(Clone, Debug)]
struct Tile {
    /// Its place in the picture.
    place: u32,
    /// Weight in the lower 24 bits and the root of the share of its room that a
    /// material fills in the upper 8, by material and texel.
    heaps: [[u32; TEXELS]; STUFFS],
    /// Share of the fines that were wet together, 0 to 255.
    set: [u8; TEXELS],
    /// Permanent thermal heat discoloration, 0 (pristine) to 1 (charred). Not matter.
    sear: [f32; TEXELS],
    /// How firmly each texel holds, from what lies there and its warmth.
    states: [State; TEXELS],
    celsius: f32,
    /// Seconds since drying and frost were last looked at, until they are again, and
    /// since anything moved.
    since: f32,
    waits: f32,
    idle: f32,
    /// Largest share of a texel that wanted to move on, 1/s. Below zero before the first
    /// look.
    pace: f32,
    /// How far it has sunk since those beside it last heard of that, m.
    sunk: f32,
    still: Option<Still>,
    /// The texels that got something since it fell asleep, one bit each.
    doubts: u64,
    /// The texels whose layer has hardly any hold on them, one bit each.
    loose: u64,
    load: Load,
    /// The texels where what follows from the weights is out of date, one bit each, and
    /// whether what follows from the warmth is.
    stale: u64,
    warmer: bool,
    /// Texels that can move under gentle forcing, and those carrying
    /// grains a stream can wash away.
    mobile: u64,
    /// May flow under pulls up to `LIFT` and airspeeds up to `CRUISE`.
    running: u64,
    drops: u64,
    /// What can detach under LIFT, even on a fast drive.
    detachable: u64,
    /// What can flow or detach under pulls up to `SPIN` and airspeeds up to `GALE`.
    spun: u64,
    /// Spots already holding at least their pinned water film.
    beaded: u64,
    occupied: u64,
    deepest: f32,
    washable: u64,
    /// Spots holding ice, and spots holding permanent thermal sear.
    ice: u64,
    seared: u64,
    /// Wet mineral clods thick enough to fracture on the way.
    clods: u64,
    /// Texels with an outstanding mass change, and the previous sums.
    weighed: [u32; TEXELS],
    lighter: u64,
    /// Spots that changed during the latest two steps. Older pictures rebuild the whole tile.
    since_revision: u64,
    changed: u64,
    prev_since_revision: u64,
    prev_changed: u64,
    emptier: bool,
    revision: u64,
}

fn packs(heap: u32) -> f32 {
    let root = (heap >> 24) as f32 * (1. / 255.);
    (root * root).max(1e-4)
}
fn code(share: f32) -> u32 {
    (share.clamp(0., 1.).sqrt() * 255.).round().max(1.) as u32
}
fn weight(heap: u32) -> u32 {
    heap & FULL
}

impl Tile {
    fn new(place: u32, celsius: f32) -> Self {
        Self {
            place,
            heaps: [[0; TEXELS]; STUFFS],
            set: [0; TEXELS],
            sear: [0.; TEXELS],
            states: [State::default(); TEXELS],
            celsius,
            since: 0.,
            waits: SLOW[0] * chance([place, 1, 2, 3]),
            idle: 0.,
            pace: -1.,
            sunk: 0.,
            still: None,
            doubts: 0,
            loose: 0,
            load: Load::default(),
            stale: 0,
            warmer: false,
            mobile: 0,
            running: 0,
            drops: 0,
            detachable: 0,
            spun: 0,
            beaded: 0,
            occupied: 0,
            deepest: 0.,
            washable: 0,
            ice: 0,
            seared: 0,
            clods: 0,
            weighed: [0; TEXELS],
            lighter: 0,
            since_revision: u64::MAX,
            changed: 0,
            prev_since_revision: u64::MAX,
            prev_changed: 0,
            emptier: true,
            revision: 0,
        }
    }
    /// `per` is the weight of a step in kg/m² on this texel.
    fn stock(&self, i: usize, per: f32) -> Stock {
        let mut stock = Stock {
            set: f32::from(self.set[i]) * (1. / 255.),
            ..Stock::default()
        };
        for (k, stuff) in ALL.into_iter().enumerate() {
            let heap = self.heaps[k][i];
            if weight(heap) == 0 {
                continue;
            }
            let kg = weight(heap) as f32 * per;
            stock.kg[k] = kg;
            let deep = kg / (stuff.density() * packs(heap));
            if stuff.is_soil() {
                stock.soil += deep;
            } else if stuff == Stuff::Snow {
                stock.snow = deep;
            }
        }
        stock
    }
    #[inline]
    fn has_solids(&self, i: usize) -> bool {
        (self.washable | self.ice) >> i & 1 != 0
    }
    #[inline]
    fn is_clear_water_only(&self) -> bool {
        (self.washable | self.ice | self.seared) == 0
    }
    fn is_bare(&self) -> bool {
        self.heaps.iter().flatten().all(|h| weight(*h) == 0) && self.sear.iter().all(|s| *s <= 0.)
    }
    /// Put so many steps on a texel. Returns those that found no room.
    fn put(&mut self, i: usize, k: usize, steps: u32, pack: u32) -> u32 {
        let heap = self.heaps[k][i];
        let old = weight(heap);
        let new = steps.min(FULL - old);
        if new == 0 {
            return steps;
        }
        let pack = if old == 0 || pack == heap >> 24 {
            pack
        } else {
            // Volumes add up.
            let [a, b] = [(heap >> 24) as f32, pack as f32];
            let part = old as f32 / (old + new) as f32;
            let share = if (a - b).abs() < 10. {
                b + part * (a - b)
            } else {
                a * b / (part * b * b + (1. - part) * a * a).sqrt()
            };
            (share.round() as u32).max(1)
        };
        self.heaps[k][i] = (old + new) | pack << 24;
        if k == Stuff::Ice as usize {
            self.ice |= 1 << i;
        } else if k != Stuff::Water as usize {
            self.washable |= 1 << i;
        }
        self.lighter |= 1 << i;
        self.stale |= 1 << i;
        self.still = None;
        if self.waits.is_infinite() {
            self.waits = 0.;
        }
        steps - new
    }
    fn take(&mut self, i: usize, k: usize, steps: u32) -> u32 {
        let heap = self.heaps[k][i];
        let gone = steps.min(weight(heap));
        if gone > 0 {
            let left = weight(heap) - gone;
            self.emptier |= left == 0;
            self.lighter |= 1 << i;
            self.heaps[k][i] = if left == 0 { 0 } else { heap - gone };
            if k == Stuff::Water as usize {
                self.beaded &= !(1 << i);
            } else if left == 0 && k == Stuff::Ice as usize {
                self.ice &= !(1 << i);
            } else if left == 0
                && [0, 1, 2, 3, 4, 7]
                    .into_iter()
                    .all(|j| weight(self.heaps[j][i]) == 0)
            {
                self.washable &= !(1 << i);
            }
            self.stale |= 1 << i;
        }
        gone
    }
}

/// A tile that moves in this step, in how many rounds, the seconds in each, and those in
/// all of them.
#[derive(Clone, Copy, Debug)]
struct Going {
    broken: u64,
    tile: u32,
    rounds: u32,
    part: f32,
    span: f32,
    /// What the latest look found: the largest share of a texel that wants to go in a
    /// second, and how the tile may sleep.
    pace: f32,
    still: Option<Still>,
}
/// So many tiles go to one worker at once, always the same ones, so that nothing depends on
/// how many workers there are.
const BATCH: usize = 32;

/// Matter on its way from one texel to another.
#[derive(Clone, Copy, Debug)]
struct Move {
    from: u32,
    to: u32,
    steps: u32,
    kind: u8,
    pack: u8,
    set: u8,
}

/// The motion of an object as its texels feel it, in its own axes.
struct Felt {
    /// Attitude in the middle of the step.
    turn: Quat,
    /// The mean over the `span` that a tile makes up for.
    pull: V3,
    spin: V3,
    swirl: f32,
    twist: V3,
    velocity: V3,
    wind: V3,
    gentle: f32,
    cruising: f32,
    spun: f32,
    knocks: f32,
}
/// Upper bound on the change in tangential drag per kg. The solver
/// limits the drag on a patchy film to that on 20 g/m² of water.
fn shear(delta: f32, speed: f32) -> f32 {
    AIR * DRAG / 0.02 * delta * speed
}

impl Felt {
    fn strongest(&self, reach: f32) -> f32 {
        size(self.pull) + (self.swirl + size(self.twist)) * reach
    }
    fn breeze(&self, at: V3) -> V3 {
        along(self.wind, self.velocity(at), -1.)
    }
    fn change(&self, still: Still, middle: V3, reach: f32) -> f32 {
        let air = self.breeze(middle);
        let change = size(along(air, still.breeze, -1.));
        let top = size(air).max(size(still.breeze)) + self.swirl.sqrt() * reach;
        shear(change, top)
    }
    fn new(motion: &Motion, wind: Vec3, dt: f64, span: f64) -> Self {
        let half = compose(increment(motion.spin, 0.5 * dt), motion.turn);
        let own = |v: Vec3| inverse(half, v);
        let spin = own(motion.spin);
        let speed = norm(spin);
        // What stands still outside turns around the object. This is its mean over
        // that time, which ends with the step.
        let middle = compose(increment(motion.spin, dt - 0.5 * span), motion.turn);
        let around = 0.5 * speed * span;
        let part = if around > 1e-3 {
            around.sin() / around
        } else {
            1.
        };
        let axis = scale(spin, 1. / speed.max(1e-12));
        let mean = |v: Vec3| {
            let v = inverse(middle, v);
            let axial = scale(axis, dot(axis, v));
            add(axial, scale(add(v, scale(axial, -1.)), part))
        };
        let narrow = |v: Vec3| v.map(|x| x as f32);
        Self {
            turn: half,
            pull: narrow(mean(motion.pull)),
            spin: narrow(spin),
            swirl: (speed * speed) as f32,
            twist: narrow(own(motion.twist)),
            velocity: narrow(own(motion.velocity)),
            wind: narrow(own(wind)),
            gentle: 0.,
            cruising: 0.,
            spun: 0.,
            knocks: 0.,
        }
    }
    /// Gravity and all that comes from the motion, at a place on the object.
    #[inline]
    fn at(&self, r: V3) -> V3 {
        let axial = dot3(self.spin, r);
        let [a, b, c] = self.twist;
        let [x, y, z] = r;
        let turns = [b * z - c * y, c * x - a * z, a * y - b * x];
        std::array::from_fn(|k| self.pull[k] + self.swirl * r[k] - self.spin[k] * axial - turns[k])
    }
    fn velocity(&self, r: V3) -> V3 {
        let [a, b, c] = self.spin;
        let [x, y, z] = r;
        let turns = [b * z - c * y, c * x - a * z, a * y - b * x];
        std::array::from_fn(|k| self.velocity[k] + turns[k])
    }
}

/// Whole-coat sleep state when every tile rests, no dose waits and the air is steady.
#[derive(Clone, Copy, Debug)]
struct Calm {
    pull: Vec3,
    turn: Quat,
    spin: V3,
    swirl: f32,
    breeze: V3,
    slack: f32,
    waits: f32,
    celsius: f32,
    humidity: f32,
    sun: Sunshine,
}

impl Calm {
    fn weather_shift(self, motion: &Motion, air: &Air) -> Option<(V3, f32)> {
        let wind =
            inverse(motion.turn, add(air.wind, scale(motion.velocity, -1.))).map(|x| x as f32);
        let changed = size(along(wind, self.breeze, -1.));
        ((air.celsius - self.celsius).abs() <= 0.1
            && (air.humidity - self.humidity).abs() <= 0.01
            // As the object has it, which may have turned.
            && air.sun.seen(motion.turn).close(self.sun.seen(self.turn))
            && changed <= 1.)
            .then_some((wind, changed))
    }
}

/// What neighbours need to know about a tile. Keep these together
/// instead of reading across all the grain and temperature data.
#[derive(Clone, Debug)]
struct Relief {
    deep: [f32; TEXELS],
    wet: u64,
}
impl Default for Relief {
    fn default() -> Self {
        Self {
            deep: [0.; TEXELS],
            wet: 0,
        }
    }
}

/// Visual inputs for one texel, looked up once from the live tile.
#[derive(Clone, Copy, Debug)]
pub enum SpotVisual {
    Empty,
    ClearWater(f32),
    Coated {
        stock: Stock,
        sear: f32,
        deep: f32,
        free: f32,
    },
}

/// The texture of one object: what sticks to it, and where.
#[derive(Clone, Debug)]
pub struct Coat {
    surface: Arc<Surface>,
    base: Base,
    habits: Habits,
    /// Where the tile of each place in the picture is, or [`NONE`].
    of: Vec<u32>,
    tiles: Vec<Tile>,
    /// In the same order as tiles, so each can update its own relief.
    relief: Vec<Relief>,
    /// What of each tile is in the ground or in water. Empty before it first was.
    pub(crate) dips: Vec<Dip>,
    pub(crate) floor: Floor,
    /// Groups of tiles of which any is there.
    pub(crate) dipped: Vec<bool>,
    /// Last pose where `dip` scanned the ground, and ground/water heights then.
    pub(crate) dipped_at: Option<(Vec3, Quat, [f64; 2])>,
    /// Cumulative linear + rotational surface drift since the last full `dip` scan, m.
    pub(crate) dipped_drift: f64,
    /// Seconds elapsed since the last full `dip` scan (forces periodic checks for flooding).
    pub(crate) dipped_age: f64,
    /// Whether any tile was in ground contact at the last `dip` scan.
    pub(crate) any_ground: bool,
    /// Whether any tile was in water contact at the last `dip` scan.
    pub(crate) any_water: bool,
    /// Largest relief on a fully immersed coat with nothing left to wash.
    /// Contact or a new deposit invalidates it before the next step.
    pub(crate) submerged: Option<f64>,
    /// Reusable scratch buffer for `splash::splat` so splats do not heap-allocate.
    pub(crate) splat_buf: Vec<(u32, f64, f64)>,
    /// Cached aggregate mass/moments for `revision`.
    cached_load: Option<(u64, Load)>,
    /// What groups of tiles have saved up from the air. Empty before anything came.
    pub(crate) doses: Vec<Dose>,
    /// Which of them look next.
    pub(crate) lays: usize,
    /// Seconds that it has rested since it last looked where it lies.
    rests: f64,
    /// Counts steps, for the dice.
    tick: u32,
    /// A forcing supplied by the owner. Tile temperatures carry its history.
    heater: Option<Heater>,
    shelter: Option<Shelter>,
    rolling: bool,
    /// Warmth of the air at last, which is that of what is new, °C.
    celsius: f32,
    /// The sun as its sides had it when they last had to look, in its own axes.
    lit: Sunshine,
    /// Water that the air took, in steps.
    dried: u64,
    revision: u64,
    /// Latest revision at which a tile was swept away.
    swept_revision: u64,
    /// By batch of tiles.
    moves: Vec<Vec<Move>>,
    departures: Vec<Vec<Piece>>,
    /// Steps so far, by which the tiles take turns.
    turns: u32,
    last_motion: Option<(Vec3, f32)>,
    calm: Option<Calm>,
    /// Seconds skipped while calm, added to tiles on wakeup.
    slept: f32,
    going: Vec<Going>,
    stats: Stats,
}
const NONE: u32 = u32::MAX;

impl Coat {
    /// A clean one.
    pub fn new(surface: Arc<Surface>, base: Base) -> Self {
        Self {
            of: vec![NONE; surface.tiles()],
            relief: vec![],
            surface,
            base,
            heater: None,
            shelter: None,
            rolling: false,
            habits: Habits::default(),
            tiles: vec![],
            dips: vec![],
            floor: Floor::default(),
            dipped: vec![],
            dipped_at: None,
            dipped_drift: 0.,
            dipped_age: 0.,
            any_ground: false,
            any_water: false,
            submerged: None,
            splat_buf: Vec::new(),
            cached_load: None,
            lays: 0,
            doses: vec![],
            rests: 0.,
            tick: 0,
            celsius: 15.,
            lit: Sunshine::NONE,
            dried: 0,
            revision: 0,
            swept_revision: 0,
            moves: vec![],
            departures: vec![],
            turns: 0,
            last_motion: None,
            calm: None,
            slept: 0.,
            going: vec![],
            stats: Stats::default(),
        }
    }
    pub fn surface(&self) -> &Arc<Surface> {
        &self.surface
    }
    pub fn base(&self) -> &Base {
        &self.base
    }
    pub fn habits(&self) -> &Habits {
        &self.habits
    }
    /// Set what intercepts falling drops and sunlight before they
    /// reach this part. The part already shadows itself.
    pub fn shelter(&mut self, shelter: Option<Shelter>) {
        self.shelter = shelter;
    }
    /// Whether the supports of this surface transmit road vibration.
    /// A moving surface in free flight receives no such knocks.
    pub fn rolling(&mut self, rolling: bool) {
        self.rolling = rolling;
    }
    /// Whether this coat is currently rolling on a surface.
    pub fn is_rolling(&self) -> bool {
        self.rolling
    }
    /// Set the current internal heat source. Its warmth survives shutdown
    /// in the thermal mass of the skin.
    pub fn heat(&mut self, heater: Option<Heater>) {
        if self.heater != heater {
            self.wake_calm();
            self.heater = heater;
        }
    }
    /// Change what the surface is like and how what lies on it behaves. That costs
    /// nothing while both stay as they are, so ask for it before every step.
    pub fn tune(&mut self, base: &Base, habits: &Habits) {
        if (&self.base, &self.habits) == (base, habits) {
            return;
        }
        self.wake_calm();
        (self.base, self.habits) = (*base, *habits);
        for tile in &mut self.tiles {
            tile.warmer = true;
            tile.still = None;
            tile.beaded = 0;
        }
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    /// Whether any group still holds pending dust doses waiting to be laid down.
    pub(crate) fn has_doses(&self) -> bool {
        self.doses.iter().any(|d| d.steps.iter().any(|&s| s > 0))
    }
    /// Whether nothing lies on it and nothing from the air waits to land.
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty() && !self.has_doses()
    }
    /// Forget where it last dipped, after an instantaneous move.
    pub fn moved(&mut self) {
        self.dipped_at = None;
        self.rolling = false;
        self.dips.clear();
        self.shelter = None;
        self.dipped.clear();
        self.dipped_drift = 0.;
        self.dipped_age = 0.;
        self.any_ground = false;
        self.any_water = false;
        self.wake_calm();
    }
    pub(crate) fn dip_stats(&mut self, tiles: usize, texels: usize) {
        self.stats.dipped_tiles = tiles;
        self.stats.dipped_texels = texels;
    }
    pub(crate) fn is_tile_bare(&self, place: usize) -> bool {
        self.of[place] == NONE
    }
    /// Whether this coat is clean, already scanned, and still inside its rest window between
    /// periodic ground-level checks.
    pub fn is_idle_clean(&self, dt: f64) -> bool {
        self.is_empty() && self.dipped_at.is_some() && self.rests + dt < 0.25
    }
    /// Advance the rest timer of a clean stationary coat without scanning or stepping.
    pub fn rest_step(&mut self, dt: f64) {
        self.rests += dt;
        self.dipped_age += dt;
        self.stats = Stats::default();
    }
    /// Whether `step` has enough coated tiles to benefit from parallel workers.
    pub fn may_parallel(&self, motion: &Motion, air: &Air, dt: f64) -> bool {
        self.tiles.len() > 2 * BATCH && !self.is_calm(motion, air, dt)
    }
    /// Whether nothing can happen on this step.
    pub fn is_calm(&self, motion: &Motion, air: &Air, dt: f64) -> bool {
        if !air.clouds.is_empty() || self.has_doses() {
            return false;
        }
        if self.tiles.is_empty() || self.submerged.is_some() {
            return true;
        }
        let Some(calm) = self.calm else {
            return false;
        };
        if self.rolling && motion.velocity != [0.; 3] && self.tiles.iter().any(|t| t.clods != 0) {
            return false;
        }
        if dt as f32 >= calm.waits {
            return false;
        }
        let Some((wind, changed)) = calm.weather_shift(motion, air) else {
            return false;
        };
        let speed = norm(motion.spin);
        let swirl = (speed * speed) as f32;
        // Change in gravity direction from rotation plus change in pull and centrifugal acceleration.
        let dot_q = (0..4)
            .map(|k| motion.turn[k] * calm.turn[k])
            .sum::<f64>()
            .abs()
            .min(1.);
        let angle = 2. * (1. - dot_q * dot_q).max(0.).sqrt();
        let shift = norm(add(motion.pull, scale(calm.pull, -1.)))
            + norm(motion.pull) * angle
            + f64::from((swirl - calm.swirl).abs()) * self.surface.reach
            + norm(motion.twist) * self.surface.reach;
        (shift as f32) + shear(changed, size(wind).max(size(calm.breeze))) < calm.slack
    }
    /// Settle accumulated calm sleep onto the existing stock under the weather that held while
    /// sleeping, before fresh material lands or new weather takes over.
    fn settle_sleep(&mut self, force_weather: bool, fallback: Option<(&Felt, &Air)>) {
        let slept = std::mem::take(&mut self.slept);
        let calm = self.calm.take();
        if slept <= 0. {
            return;
        }
        let mut any_due = false;
        for tile in &mut self.tiles {
            if tile.still.is_some_and(|s| s.rests.is_finite()) {
                tile.idle += slept;
            }
            if tile.waits.is_finite() {
                tile.since += slept;
                any_due |= force_weather || tile.since >= tile.waits;
            } else {
                tile.since = 0.;
            }
        }
        if !any_due {
            return;
        }
        let calm_state = calm.map(|c| {
            (
                Felt {
                    turn: c.turn,
                    pull: [0.; 3],
                    spin: c.spin,
                    swirl: c.swirl,
                    twist: [0.; 3],
                    velocity: [0.; 3],
                    wind: c.breeze,
                    gentle: 0.,
                    cruising: 0.,
                    spun: 0.,
                    knocks: 0.,
                },
                Air {
                    celsius: c.celsius,
                    humidity: c.humidity,
                    sun: c.sun,
                    ..Air::default()
                },
            )
        });
        let Some((felt, air)) = calm_state.as_ref().map(|(f, a)| (f, a)).or(fallback) else {
            return;
        };
        let surface = self.surface.clone();
        let mut tiles = std::mem::take(&mut self.tiles);
        let work = |tile: &mut Tile| {
            if tile.waits.is_finite() && (force_weather || tile.since >= tile.waits) {
                self.weather(&surface, felt, air, tile)
            } else {
                0
            }
        };
        let dried: u64 = if tiles.len() >= BATCH {
            tiles.par_iter_mut().with_min_len(BATCH).map(work).sum()
        } else {
            tiles.iter_mut().map(work).sum()
        };
        self.tiles = tiles;
        self.dried += dried;
        self.refresh();
    }
    pub(crate) fn wake_calm(&mut self) {
        self.settle_sleep(true, None);
        self.submerged = None;
    }
    /// All that lies on it, kg.
    pub fn kg(&self) -> f64 {
        self.by_stuff().iter().sum()
    }
    /// kg by [`Stuff`].
    pub fn by_stuff(&self) -> [f64; STUFFS] {
        self.steps().map(|s| s as f64 * self.surface.unit())
    }
    /// The same in whole steps of [`Surface::unit`].
    pub fn steps(&self) -> [u64; STUFFS] {
        std::array::from_fn(|k| {
            let all = self.tiles.iter().flat_map(|t| &t.heaps[k]);
            let saved = self.doses.iter().map(|d| u64::from(d.steps[k]));
            all.map(|h| u64::from(weight(*h))).sum::<u64>() + saved.sum::<u64>()
        })
    }
    /// Water that has dried off it since it was made, in steps of [`Surface::unit`].
    pub fn dried(&self) -> u64 {
        self.dried
    }
    /// What it adds to the mass and the inertia of its object.
    pub fn load(&mut self) -> Load {
        if let Some((rev, load)) = self.cached_load
            && rev == self.revision
        {
            return load;
        }
        let unit = self.surface.unit();
        let mut all = Load::default();
        for tile in &mut self.tiles {
            let mut due = std::mem::take(&mut tile.lighter);
            while due != 0 {
                let i = due.trailing_zeros() as usize;
                due &= due - 1;
                let steps: u32 = tile.heaps.iter().map(|h| weight(h[i])).sum();
                let before = std::mem::replace(&mut tile.weighed[i], steps);
                let kg = (f64::from(steps) - f64::from(before)) * unit;
                let spot = &self.surface.spots[tile.place as usize * TEXELS + i];
                tile.load.put(kg, spot.at.map(f64::from));
            }
            all.plus(&tile.load);
        }
        self.cached_load = Some((self.revision, all));
        all
    }
    /// What lies on a texel.
    pub fn stock(&self, spot: u32) -> Stock {
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        match self.of[place] {
            NONE => Stock::default(),
            t => self.tiles[t as usize].stock(i, self.per(spot as usize)),
        }
    }
    /// Permanent heat discoloration on a texel, 0 to 1.
    pub fn sear_at(&self, spot: u32) -> f32 {
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        match self.of[place] {
            NONE => 0.,
            t => self.tiles[t as usize].sear[i],
        }
    }
    /// All water on a texel in kg/m² including water bound in soil.
    /// A film only needs this column, even if other matter lies under it.
    #[inline]
    pub fn water(&self, spot: u32) -> f32 {
        let k = spot as usize;
        self.tiles
            .get(self.of[k / TEXELS] as usize)
            .map_or(0., |tile| {
                weight(tile.heaps[Stuff::Water as usize][k % TEXELS]) as f32 * self.per(k)
            })
    }
    /// Amount of clear water, kg/m², if no solids or heat marks
    /// underneath it need shading. Empty spots have zero water.
    #[inline]
    pub fn clear_water(&self, spot: u32) -> Option<f32> {
        let k = spot as usize;
        let Some(tile) = self.tiles.get(self.of[k / TEXELS] as usize) else {
            return Some(0.);
        };
        let i = k % TEXELS;
        if tile.has_solids(i) || tile.sear[i] > 0. {
            return None;
        }
        Some(weight(tile.heaps[Stuff::Water as usize][i]) as f32 * self.per(k))
    }
    /// Whether a texel already carries at least its pinned water film.
    #[inline]
    pub fn is_spot_beaded(&self, spot: u32) -> bool {
        let k = spot as usize;
        self.tiles
            .get(self.of[k / TEXELS] as usize)
            .is_some_and(|tile| tile.beaded >> (k % TEXELS) & 1 != 0)
    }
    /// Add up to `max_units` of water to bring a spot up to its pinned film `holds`
    /// in a single tile lookup, immediately marking `beaded` once satisfied.
    #[inline]
    pub fn wet_pinned(&mut self, spot: u32, max_units: u64) -> u32 {
        let k = spot as usize;
        let place = k / TEXELS;
        let i = k % TEXELS;
        let area = self.surface.spots[k].area;
        if area <= 0. || max_units == 0 {
            return 0;
        }
        if self.slept > 0. {
            self.wake_calm();
        }
        if let Some(tile) = self.tiles.get(self.of[place] as usize)
            && tile.beaded >> i & 1 != 0
        {
            return 0;
        }
        let base = self.surface.base_at(k, self.base);
        let holds = base.beads * self.habits.beads * self.surface.uneven[k];
        let per = (self.surface.unit() / f64::from(area)) as f32;
        let water = self.tiles.get(self.of[place] as usize).map_or(0., |t| {
            weight(t.heaps[Stuff::Water as usize][i]) as f32 * per
        });
        let due = f64::from((holds - water).max(0.) * area) / self.surface.unit();
        let want = due.round() as u64;
        if want == 0 {
            if let Some(tile) = self.tiles.get_mut(self.of[place] as usize) {
                tile.beaded |= 1 << i;
            }
            return 0;
        }
        let get = max_units.min(want).min(u64::from(u32::MAX)) as u32;
        if get == 0 {
            return 0;
        }
        self.wake_calm();
        self.cached_load = None;
        let tile = self.tile(place, self.celsius);
        let over = tile.put(i, Stuff::Water as usize, get, code(1.));
        let taken = get - over;
        if u64::from(taken) >= want {
            tile.beaded |= 1 << i;
        }
        taken
    }
    /// Soil thickness on a single texel in metres, without building a full `Stock`.
    #[inline]
    pub fn soil_depth(&self, spot: u32) -> f32 {
        let k = spot as usize;
        let Some(tile) = self.tiles.get(self.of[k / TEXELS] as usize) else {
            return 0.;
        };
        let i = k % TEXELS;
        if tile.washable >> i & 1 == 0 {
            return 0.;
        }
        let per = self.per(k);
        let mut soil = 0f32;
        for (idx, stuff) in ALL[..4].iter().enumerate() {
            let h = tile.heaps[idx][i];
            let w = weight(h);
            if w > 0 {
                soil += (w as f32 * per) / (stuff.density() * packs(h));
            }
        }
        soil
    }
    /// Soil mass per m² on a single texel, without building a full `Stock`.
    #[inline]
    pub fn soil_kg(&self, spot: u32) -> f32 {
        let k = spot as usize;
        let Some(tile) = self.tiles.get(self.of[k / TEXELS] as usize) else {
            return 0.;
        };
        let i = k % TEXELS;
        if tile.washable >> i & 1 == 0 {
            return 0.;
        }
        let sum: u32 = (0..4).map(|idx| weight(tile.heaps[idx][i])).sum();
        sum as f32 * self.per(k)
    }
    /// Fast path for tiles holding only clear water (no solids and no thermal sear).
    /// Returns the packed water heap array and the occupied spot mask.
    #[inline]
    pub fn tile_clear_water(&self, place: u32) -> Option<(&[u32; TEXELS], u64)> {
        let tile = self.tiles.get(*self.of.get(place as usize)? as usize)?;
        tile.is_clear_water_only()
            .then_some((&tile.heaps[Stuff::Water as usize], tile.occupied))
    }
    /// Decode one water heap entry in kg/m² for a spot.
    #[inline]
    pub fn water_from_heap(&self, spot: usize, heap: u32) -> f32 {
        weight(heap) as f32 * self.per(spot)
    }
    /// Visit visual channels for the requested spots of one tile with a single tile lookup.
    pub fn visit_tile_visuals(
        &self,
        place: u32,
        mut spots: u64,
        mut visit: impl FnMut(usize, SpotVisual),
    ) {
        let Some(tile) = self.tiles.get(self.of[place as usize] as usize) else {
            while spots != 0 {
                let i = spots.trailing_zeros() as usize;
                spots &= spots - 1;
                visit(i, SpotVisual::Empty);
            }
            return;
        };
        let first = place as usize * TEXELS;
        let unit = self.surface.unit();
        let solids_or_sear = tile.washable | tile.ice | tile.seared;
        while spots != 0 {
            let i = spots.trailing_zeros() as usize;
            spots &= spots - 1;
            let k = first + i;
            let per = (unit / f64::from(self.surface.spots[k].area.max(1e-12))) as f32;
            if solids_or_sear >> i & 1 == 0 {
                let w = weight(tile.heaps[Stuff::Water as usize][i]);
                let vis = if w == 0 {
                    SpotVisual::Empty
                } else {
                    SpotVisual::ClearWater(w as f32 * per)
                };
                visit(i, vis);
                continue;
            }
            let sear = tile.sear[i];
            let stock = tile.stock(i, per);
            if stock.mass() <= 0. && sear <= 0. {
                visit(i, SpotVisual::Empty);
                continue;
            }
            let (deep, free) = if tile.stale >> i & 1 == 0 && !tile.warmer {
                let s = tile.states[i];
                (s.deep, s.free)
            } else {
                let s = stock.state(&self.base, &self.habits, 0.);
                (s.deep, s.free)
            };
            visit(
                i,
                SpotVisual::Coated {
                    stock,
                    sear,
                    deep,
                    free,
                },
            );
        }
    }
    /// Read all visual channels for a texel with a single tile lookup.
    #[inline]
    pub fn spot_visual(&self, spot: u32) -> SpotVisual {
        let k = spot as usize;
        let Some(tile) = self.tiles.get(self.of[k / TEXELS] as usize) else {
            return SpotVisual::Empty;
        };
        let i = k % TEXELS;
        let sear = tile.sear[i];
        if !tile.has_solids(i) && sear <= 0. {
            let w = weight(tile.heaps[Stuff::Water as usize][i]);
            return if w == 0 {
                SpotVisual::Empty
            } else {
                SpotVisual::ClearWater(w as f32 * self.per(k))
            };
        }
        let stock = tile.stock(i, self.per(k));
        if stock.mass() <= 0. && sear <= 0. {
            return SpotVisual::Empty;
        }
        let (deep, free) = if tile.stale >> i & 1 == 0 && !tile.warmer {
            let s = tile.states[i];
            (s.deep, s.free)
        } else {
            let s = stock.state(&self.base, &self.habits, 0.);
            (s.deep, s.free)
        };
        SpotVisual::Coated {
            stock,
            sear,
            deep,
            free,
        }
    }
    /// Whether a texel holds neither matter nor thermal sear.
    #[inline]
    pub fn is_spot_empty(&self, spot: u32) -> bool {
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        match self.of[place] {
            NONE => true,
            t => {
                let tile = &self.tiles[t as usize];
                let any = tile.heaps.iter().fold(0u32, |acc, h| acc | h[i]);
                any == 0 && tile.sear[i] <= 0.
            }
        }
    }
    /// Let skin heat in K leave permanent thermal marks over `dt` seconds. Above 700 K
    /// paint and TPS oxidize and char; marks never wash off until repaired.
    pub fn sear(&mut self, kelvin: impl Fn([f32; 3], [f32; 3]) -> f32, dt: f64) {
        if dt <= 0. {
            return;
        }
        let onset = f32::from(700u16);
        let rate = (1. - (-dt / 10.).exp()) as f32;
        let next_rev = self.revision + 1;
        let surface = self.surface.clone();
        let mut changed = false;
        for (spot_i, spot) in surface.spots.iter().enumerate() {
            if spot.area <= 0. {
                continue;
            }
            let temp = kelvin(spot.at, spot.out);
            if temp <= onset {
                continue;
            }
            let goal = ((temp - onset) / 1000.).clamp(0., 1.);
            let (place, i) = (spot_i / TEXELS, spot_i % TEXELS);
            let tile = self.tile(place, self.celsius);
            let old = tile.sear[i];
            if goal <= old {
                continue;
            }
            let next = (old + (goal - old) * rate).clamp(0., 1.);
            if next > old {
                tile.sear[i] = next;
                tile.seared |= 1 << i;
                tile.changed |= 1 << i;
                tile.revision = next_rev;
                changed = true;
            }
        }
        if changed {
            self.revision = next_rev;
        }
    }
    /// Clear all thermal heat marks, as after a hull repair.
    pub fn clean_sear(&mut self) {
        let mut changed = false;
        for tile in &mut self.tiles {
            if tile.seared != 0 {
                tile.sear = [0.; TEXELS];
                tile.seared = 0;
                tile.changed = u64::MAX;
                tile.emptier = true;
                tile.revision = self.revision + 1;
                changed = true;
            }
        }
        if changed {
            self.revision += 1;
            self.sweep();
        }
    }
    /// The tiles that changed after some revision: their place in the picture and the
    /// revision of each. A tile that is gone is not among them, see [`Self::places`].
    pub fn changed(&self, since: u64) -> impl Iterator<Item = (u32, u64)> + '_ {
        let new = self.tiles.iter().filter(move |t| t.revision > since);
        new.map(|t| (t.place, t.revision))
    }
    /// Changes to the visible coat as tile and spot mask. If a caller
    /// missed more than one step, rebuild its tile from scratch.
    pub fn changed_spots(&self, since: u64) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.tiles
            .iter()
            .filter(move |t| t.revision > since)
            .map(move |t| {
                let mask = if since != 0 && since >= t.since_revision {
                    t.changed
                } else if since != 0 && since >= t.prev_since_revision {
                    t.prev_changed | t.changed
                } else {
                    u64::MAX
                };
                (t.place, mask)
            })
    }
    /// Places of all tiles with something on them.
    pub fn places(&self) -> impl Iterator<Item = u32> + '_ {
        self.tiles.iter().map(|t| t.place)
    }
    /// Whether this tile currently holds any coat state.
    #[inline]
    pub fn has_tile(&self, place: u32) -> bool {
        self.of.get(place as usize).is_some_and(|&i| i != NONE)
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Latest revision at which any tile was removed by [`Self::sweep`].
    #[inline]
    pub fn swept_revision(&self) -> u64 {
        self.swept_revision
    }

    /// kg/m² of a step of weight on a texel.
    fn per(&self, spot: usize) -> f32 {
        (self.surface.unit() / f64::from(self.surface.spots[spot].area.max(1e-12))) as f32
    }
    fn tile(&mut self, place: usize, celsius: f32) -> &mut Tile {
        if self.of[place] == NONE {
            self.of[place] = self.tiles.len() as u32;
            self.tiles.push(Tile::new(place as u32, celsius));
            self.relief.push(Relief::default());
        }
        &mut self.tiles[self.of[place] as usize]
    }
    /// Put so many steps of a material on a texel, packed so that it fills `share` of
    /// its room. Returns what found no room.
    pub fn put(&mut self, spot: u32, stuff: Stuff, steps: u32, share: f32) -> u32 {
        if steps == 0 || self.surface.spots[spot as usize].area <= 0. {
            return steps;
        }
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        self.wake_calm();
        self.cached_load = None;
        self.tile(place, self.celsius)
            .put(i, stuff as usize, steps, code(share))
    }
    /// Take up to so many steps of a material off a texel. Returns what came.
    pub fn take(&mut self, spot: u32, stuff: Stuff, steps: u32) -> u32 {
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        match self.of[place] {
            NONE => 0,
            t => {
                self.wake_calm();
                self.cached_load = None;
                let tile = &mut self.tiles[t as usize];
                tile.still = None;
                tile.take(i, stuff as usize, steps)
            }
        }
    }
    /// Say whether the layer on a texel has got a new hold on it, or hardly any. Then it
    /// leaves as soon as something pulls it off.
    pub(crate) fn hold(&mut self, spot: u32, firm: bool) {
        let (place, bit) = (spot as usize / TEXELS, 1 << (spot as usize % TEXELS));
        if self.of[place] == NONE {
            return;
        }
        if !firm {
            self.wake_calm();
        }
        let tile = &mut self.tiles[self.of[place] as usize];
        if firm {
            tile.loose &= !bit;
        } else {
            tile.loose |= bit;
            tile.still = None;
        }
    }
    /// The same, with the share of its room that it filled.
    pub(crate) fn take_with(&mut self, spot: u32, stuff: Stuff, steps: u32) -> (u32, f32) {
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        let share = match self.of[place] {
            NONE => return (0, 1.),
            t => packs(self.tiles[t as usize].heaps[stuff as usize][i]),
        };
        (self.take(spot, stuff, steps), share)
    }
    /// Steps of soil on a texel, and whether water or snow lies there too.
    pub(crate) fn grime(&self, spot: u32) -> (u32, bool) {
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        let Some(tile) = self.tiles.get(self.of[place] as usize) else {
            return (0, false);
        };
        let has = |stuff: Stuff| weight(tile.heaps[stuff as usize][i]) > 0;
        let soil = tile.heaps[..4].iter().map(|h| weight(h[i])).sum();
        (soil, has(Stuff::Water) || has(Stuff::Snow))
    }
    /// Say which share of the fines on a texel is one paste.
    pub(crate) fn set(&mut self, spot: u32, share: f32) {
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        if let Some(tile) = self.tiles.get_mut(self.of[place] as usize) {
            tile.set[i] = (share * 255.).round() as u8;
            tile.stale |= 1 << i;
        }
    }
    /// Temperature of what lies there, °C.
    pub(crate) fn celsius(&self, spot: u32) -> f32 {
        let t = self.of[spot as usize / TEXELS] as usize;
        self.tiles.get(t).map_or(self.celsius, |t| t.celsius)
    }
    /// Thickness of what lies on a texel, m.
    pub fn deep(&self, spot: u32) -> f32 {
        let k = spot as usize;
        self.relief
            .get(self.of[k / TEXELS] as usize)
            .map_or(0., |r| r.deep[k % TEXELS])
    }
    /// Cached `(deep, free)` from the latest `refresh`, or `None` if this texel is stale.
    #[inline]
    pub fn state_surface(&self, spot: u32) -> Option<(f32, f32)> {
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        match self.of[place] {
            NONE => Some((0., 0.)),
            t => {
                let tile = &self.tiles[t as usize];
                (tile.stale >> i & 1 == 0).then(|| {
                    let s = tile.states[i];
                    (s.deep, s.free)
                })
            }
        }
    }
    /// Conservative upper bound on the relief above this tile, m.
    pub(crate) fn relief(&self, place: usize) -> f64 {
        self.tiles
            .get(self.of[place] as usize)
            .map_or(0., |tile| f64::from(tile.deepest))
    }
    /// Soil, snow or soot that water can soak into or wash off.
    pub(crate) fn washable(&self, place: usize) -> u64 {
        self.tiles
            .get(self.of[place] as usize)
            .map_or(0, |tile| tile.washable)
    }
    /// Whether it has to look where it lies: always if it moves, and now and then at rest.
    pub(crate) fn wakes(&mut self, motion: &Motion, dt: f64, often: f64) -> bool {
        self.rests += dt;
        let moves = norm(motion.velocity) + norm(motion.spin) * self.surface.reach > 0.01;
        if !moves && self.rests < often && !self.dips.is_empty() {
            return false;
        }
        self.rests = 0.;
        true
    }
    /// Counts steps, for the dice.
    pub(crate) fn count(&mut self) -> u32 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }
    pub(crate) fn next_count(&self) -> u32 {
        self.tick.wrapping_add(1)
    }

    /// Lay so many kg/m² of a material on every texel that is `there`.
    pub fn spread(&mut self, stuff: Stuff, kg: f32, share: f32, there: impl Fn(V3) -> bool) {
        let surface = self.surface.clone();
        for (i, spot) in surface.spots.iter().enumerate() {
            if spot.area > 0. && there(spot.at) {
                let steps = (kg / self.per(i)).round() as u32;
                self.put(i as u32, stuff, steps, share);
            }
        }
        self.refresh();
        self.sweep();
    }

    /// Let the motion of `dt` seconds and the air act on it. What leaves comes into
    /// `gone`, in the axes of the place.
    pub fn step(&mut self, motion: &Motion, air: &Air, dt: f64, gone: &mut Vec<Piece>) {
        if dt <= 0. {
            return;
        }
        // Entrain the film once. While the water still surrounds it there
        // is no contact line, air drag, heating, dripping or evaporation.
        // Keep the random sequence and tile turns, but do not bank time for
        // a burst of drying or runoff when it surfaces.
        if self.submerged.is_some() && air.clouds.is_empty() && !self.has_doses() {
            self.celsius = air.celsius;
            self.count();
            self.turns = self.turns.wrapping_add(1);
            self.last_motion = Some((motion.pull, dot(motion.spin, motion.spin) as f32));
            self.stats.awake = 0;
            self.stats.rounds = 0;
            return;
        }
        self.submerged = None;
        if self.is_calm(motion, air, dt) {
            self.celsius = air.celsius;
            if let Some(calm) = &mut self.calm {
                if calm.waits.is_finite() {
                    calm.waits -= dt as f32;
                }
                self.slept += dt as f32;
            }
            self.stats = Stats {
                coated: self.tiles.len(),
                awake: 0,
                rounds: 0,
                dipped_tiles: self.stats.dipped_tiles,
                dipped_texels: self.stats.dipped_texels,
            };
            return;
        }
        let surface = self.surface.clone();
        // A tile is looked at so often at most while something moves on it. The tiles of
        // an object take turns, so that no step has more to do than the next.
        let every = (1. / (f64::from(self.habits.looks) * dt)).round().max(1.);
        let span = every * dt;
        let mut felt = Felt::new(motion, air.wind, dt, span);
        if self.rolling {
            felt.knocks = -(-norm(motion.velocity) * dt / TRAVEL).exp_m1() as f32;
        }
        let reach = surface.reach as f32;
        let force = felt.strongest(reach);
        let airspeed = size(along(felt.wind, felt.velocity, -1.)) + size(felt.spin) * reach;
        // How much the load can still change within the cached bounds.
        felt.gentle = (GENTLE - force).min(shear(BREEZE - airspeed, 0.5 * (BREEZE + airspeed)));
        felt.cruising =
            (0.999 * LIFT - force).min(shear(0.999 * CRUISE - airspeed, 0.5 * (CRUISE + airspeed)));
        felt.spun =
            (0.999 * SPIN - force).min(shear(0.999 * GALE - airspeed, 0.5 * (GALE + airspeed)));
        let weather_changed = self
            .calm
            .is_some_and(|calm| calm.weather_shift(motion, air).is_none());
        self.settle_sleep(
            !air.clouds.is_empty() || self.has_doses() || weather_changed,
            Some((&felt, air)),
        );
        let temp_changed = (air.celsius - self.celsius).abs() > 0.1;
        // The sun goes on, or the object turns under it.
        let sun = air.sun.seen(motion.turn);
        let suns = (!sun.close(self.lit)).then(|| [std::mem::replace(&mut self.lit, sun), sun]);
        let lit = |place: u32| {
            let front = &surface.fronts[place as usize];
            suns.is_some_and(|suns| suns.iter().any(|sun| sun.reaches(front)))
        };
        self.celsius = air.celsius;
        self.tick = self.tick.wrapping_add(1);
        let elapsed = dt as f32;
        for tile in &mut self.tiles {
            tile.prev_since_revision = tile.since_revision;
            tile.prev_changed = tile.changed;
            tile.since_revision = self.revision;
            tile.changed = 0;
            tile.idle += elapsed;
            tile.since += elapsed;
            if temp_changed && tile.waits.is_infinite() {
                tile.waits = 0.;
            }
            if tile.waits.is_infinite() && lit(tile.place) {
                // It was dry and as warm as it gets, so nothing happened to it until now.
                (tile.waits, tile.since) = (0., elapsed);
            }
            if tile.still.is_some_and(|s| s.rests == f32::INFINITY) {
                // What holds still does not save up time.
                tile.idle = tile.idle.min(span as f32);
            }
        }
        self.lay(&surface, motion, dt);
        for (n, cloud) in air.clouds.iter().enumerate() {
            self.catch(&surface, &felt, cloud, n as u32, dt);
        }
        self.stats = Stats {
            coated: self.tiles.len(),
            dipped_tiles: self.stats.dipped_tiles,
            dipped_texels: self.stats.dipped_texels,
            ..Stats::default()
        };
        // Heat, frost and evaporation read neighbours only through the
        // previous relief. Refresh that shared film after the last batch.
        let mut tiles = std::mem::take(&mut self.tiles);
        let work = |tile: &mut Tile| {
            if tile.since >= tile.waits {
                self.weather(&surface, &felt, air, tile)
            } else {
                0
            }
        };
        let dried: u64 = if tiles.len() >= BATCH {
            tiles.par_iter_mut().with_min_len(BATCH).map(work).sum()
        } else {
            tiles.iter_mut().map(work).sum()
        };
        self.tiles = tiles;
        self.dried += dried;
        self.refresh();
        let mut going = std::mem::take(&mut self.going);
        self.awake(&surface, &felt, motion.pull, every as u32, &mut going);
        // First what hangs there falls. Around an edge that hangs, tiles pass water to
        // each other in turns, and none would have any left to drop after it ran.
        let gone_before = gone.len();
        self.shed(&surface, &felt, motion, dt, &going, gone);
        if gone.len() > gone_before {
            self.refresh();
        }
        self.flow(&surface, &felt, &mut going);
        self.settle(&surface, &felt, span as f32, &mut going);
        self.sweep();
        self.going = going;
        self.calm = self.rests_whole(motion, &felt, air);
        if self.any_water
            && !self.any_ground
            && !self.has_doses()
            && self.going.is_empty()
            && self
                .dips
                .iter()
                .zip(&surface.fronts)
                .all(|(d, front)| d.water == front.exposed)
            && self.tiles.iter().all(|tile| {
                let wet = self.dips[tile.place as usize].water;
                tile.washable == 0 && tile.occupied & !wet == 0
            })
        {
            // All exposed faces are wet. Even a fold with a hidden,
            // still drying patch must stay on the ordinary path.
            let mut relief = 0_f32;
            for tile in &mut self.tiles {
                relief = relief.max(tile.deepest);
                tile.idle = 0.;
                tile.since = 0.;
            }
            self.calm = None;
            self.submerged = Some(f64::from(relief));
        }
    }
    /// If every coated tile sleeps and no dose waits, remember how long the whole coat can rest.
    fn rests_whole(&self, motion: &Motion, felt: &Felt, air: &Air) -> Option<Calm> {
        if !self.going.is_empty()
            || self.has_doses()
            || !air.clouds.is_empty()
            || self.tiles.is_empty()
        {
            return None;
        }
        let (mut slack, mut waits) = (f32::INFINITY, f32::INFINITY);
        for tile in &self.tiles {
            let still = tile.still?;
            if tile.doubts != 0
                || tile.loose != 0
                || tile.stale != 0
                || tile.warmer
                || (tile.clods != 0 && felt.knocks > 0.)
            {
                return None;
            }
            let (middle, reach) = self.surface.balls[tile.place as usize];
            let shift = size(along(felt.at(middle), still.pull, -1.))
                + (felt.swirl - still.swirl).abs() * reach
                + felt.change(still, middle, reach);
            slack = slack.min((still.slack - shift).min(still.lifts - shift));
            if still.rests.is_finite() {
                waits = waits.min((still.rests - tile.idle).max(0.));
            }
            if tile.waits.is_finite() {
                waits = waits.min((tile.waits - tile.since).max(0.));
            }
        }
        (slack > 0. && waits > 0.).then_some(Calm {
            pull: motion.pull,
            turn: motion.turn,
            spin: felt.spin,
            swirl: felt.swirl,
            slack,
            waits,
            celsius: air.celsius,
            humidity: air.humidity,
            sun: air.sun,
            breeze: along(felt.wind, felt.velocity, -1.),
        })
    }

    /// Dice that nobody else throws in this step.
    fn dice(&self, a: u32, b: u32, c: u32) -> f32 {
        chance([self.tick, a, b, c])
    }

    /// What flies through the air stays on the faces that come towards it.
    fn catch(&mut self, surface: &Surface, felt: &Felt, cloud: &Cloud, n: u32, dt: f64) {
        let come = inverse(felt.turn, cloud.velocity).map(|x| x as f32);
        // The component can spin inside the carrier. Its rotation
        // changes what the rain hits but not the direction to the arch.
        let from = along(felt.velocity, come, -1.);
        let sheltered =
            |cover: Option<Shelter>, spot| cover.is_some_and(|c| c.blocks(felt.turn, spot, from));
        let unit = surface.unit();
        let spin = f64::from(felt.swirl).sqrt();
        let every = (FALLS.min(ARC / spin.max(1e-9)) / dt).floor().max(1.);
        let steps = cloud.density * every * dt / unit;
        let share = code(cloud.stuff.loose());
        let every = every as usize;
        // A small thing has fewer tiles than there are turns.
        let mine = surface.order.iter().skip(self.turns as usize % every);
        for place in mine.step_by(every) {
            let place = *place as usize;
            // Most tiles look away from it, or no drop comes to them in this step.
            let front = &surface.fronts[place];
            let (middle, reach) = surface.balls[place];
            let comes = along(felt.velocity(middle), come, -1.);
            let turns = felt.swirl.sqrt() * reach;
            let slants = size(comes) * front.spread + turns;
            let into = dot3(comes, front.out);
            let bit = way(comes);
            if front.open & bit == 0 || into < -slants {
                continue;
            }
            let salt = 1000 + 100 * n;
            let whole = into > slants && turns < 0.1 * size(comes);
            let number = |sum: f32| {
                let each = (cloud.piece / unit).round().max(1.);
                let [a, b] = [0, 1].map(|k| self.dice(place as u32, salt, k));
                many(f64::from(sum) * steps / each, a, b)
            };
            if whole && cloud.piece > 0. && number(dot3(comes, front.sum)) == 0 {
                continue;
            }
            let first = place * TEXELS;
            let spots = &surface.spots[first..first + TEXELS];
            let mut takes = [0f32; TEXELS];
            let mut sum = 0.;
            for (i, spot) in spots.iter().enumerate().filter(|(_, s)| s.area > 0.) {
                let own = felt.velocity(spot.at);
                let into = dot3(own, spot.out) - dot3(come, spot.out);
                let take = into.max(0.) * spot.area;
                // What comes to a place in the shelter of another has hit that.
                sum += take;
                if surface.open[first + i] & bit != 0 {
                    takes[i] = take;
                }
            }
            if sum <= 0. {
                continue;
            }
            if cloud.piece > 0. {
                // Single drops, on average as many as come.
                let each = (cloud.piece / unit).round().max(1.);
                let count = number(if whole { dot3(comes, front.sum) } else { sum });
                for drop in 0..count {
                    let mut left = self.dice(place as u32, salt + 1, drop) * sum;
                    let hit = takes.iter().position(|t| {
                        left -= t;
                        *t > 0. && left <= 0.
                    });
                    if let Some(i) = hit
                        && !sheltered(self.shelter, spots[i].at)
                    {
                        self.land(place, i, cloud.stuff, each as u32, share);
                    }
                }
            } else {
                for (i, take) in takes.iter().enumerate().filter(|(_, t)| **t > 0.) {
                    let due = f64::from(*take) * steps
                        + f64::from(self.dice((first + i) as u32, salt, 2));
                    if due >= 1. && !sheltered(self.shelter, spots[i].at) {
                        self.land(place, i, cloud.stuff, due as u32, share);
                    }
                }
            }
        }
    }

    /// Put something on a tile that sleeps on if all still holds there.
    fn land(&mut self, place: usize, i: usize, stuff: Stuff, steps: u32, pack: u32) {
        let tile = self.tile(place, self.celsius);
        let still = tile.still;
        tile.put(i, stuff as usize, steps, pack);
        tile.still = still;
        tile.doubts |= 1 << i;
    }

    /// Warmth, drying, frost and thaw of a tile since it was last looked at.
    fn weather(&self, surface: &Surface, felt: &Felt, air: &Air, tile: &mut Tile) -> u64 {
        let tick = self.tick;
        let span = std::mem::take(&mut tile.since);
        if span <= 0. {
            return 0;
        }
        let immersed = self.dips.get(tile.place as usize).map_or(0, |d| d.water);
        let before = tile.celsius;
        let first = tile.place as usize * TEXELS;
        let (middle, reach) = surface.balls[tile.place as usize];
        let tile_heater = self
            .heater
            .filter(|h| size(along(middle, h.at, -1.)) <= h.radius + reach);
        // Only what the air gets to dries with its speed. A tile has one temperature, for its
        // skin conducts, and the place with most air sets that. Each texel dries by its own.
        let front = &surface.fronts[tile.place as usize];
        let flow = felt.breeze(middle);
        let (fast, stream) = (size(flow), Stream::new(flow));
        let lee = fast > 0.1
            && self
                .shelter
                .is_some_and(|c| c.blocks(felt.turn, middle, flow.map(|v| -v / fast)));
        let wind_at = |open: u32| {
            let gets = if lee { 0. } else { stream.reaches(open) };
            fast * (LEE + (1. - LEE) * gets)
        };
        // Two texels that each get a part of it from other sides do not make one that gets all.
        let wind = if immersed == 0 {
            surface
                .ways(tile.place as usize)
                .iter()
                .copied()
                .map(wind_at)
                .fold(wind_at(0), f32::max)
        } else {
            let dry = (0..TEXELS).filter(|i| immersed >> i & 1 == 0);
            dry.map(|i| wind_at(surface.open[first + i]))
                .fold(wind_at(0), f32::max)
        };
        let loss_at = |open: u32| {
            let wind = wind_at(open);
            self.habits.dries * dries(before, air.celsius, air.humidity, wind)
        };
        let loss = self.habits.dries * dries(before, air.celsius, air.humidity, wind);
        let mut here = (front.open, loss_at(front.open));
        let seen = air.sun.seen(felt.turn);
        let sun = seen.toward.map(|v| v as f32);
        let light = way(sun);
        let sun_hits = seen.reaches(front)
            && !self
                .shelter
                .is_some_and(|c| c.blocks(felt.turn, middle, sun));
        let mut received = 0.;
        let mut phase = false;
        let mut has_water = false;
        let mut frozen = false;
        let mut dried = (0f32, 0u64);
        let (mut heat, mut skin, mut changed) = (0f32, 0f32, false);
        let occupied = tile.occupied | tile.stale;
        let fast_empty = !sun_hits && tile_heater.is_none() && immersed == 0;
        let mut iter_mask = if fast_empty {
            heat = front.area;
            skin = if surface.has_finishes() {
                front.skin_warms
            } else {
                front.area * self.base.warms
            };
            occupied
        } else {
            u64::MAX
        };
        while iter_mask != 0 {
            let i = iter_mask.trailing_zeros() as usize;
            iter_mask &= iter_mask - 1;
            let area = surface.spots[first + i].area;
            if area <= 0. || immersed >> i & 1 != 0 {
                continue;
            }
            let spot = surface.spots[first + i];
            if sun_hits && surface.open[first + i] & light != 0 {
                // Snow throws most of it back.
                let takes = if weight(tile.heaps[Stuff::Snow as usize][i]) > 0 {
                    0.2
                } else {
                    surface.base_at(first + i, self.base).takes
                };
                received += takes * air.sun.beam * area * dot3(spot.out, sun).max(0.);
            }
            if let Some(heater) = tile_heater {
                received += area * heater.received(spot.at);
            }
            if occupied >> i & 1 == 0 {
                let warms_skin = surface.base_at(first + i, self.base).warms;
                skin += area * warms_skin;
                heat += area;
                continue;
            }
            let per = (surface.unit() / f64::from(area)) as f32;
            let water = weight(tile.heaps[Stuff::Water as usize][i]) as f32 * per;
            let (ice, snow, soil) = if tile.has_solids(i) {
                let ice = weight(tile.heaps[Stuff::Ice as usize][i]) as f32 * per;
                let snow = weight(tile.heaps[Stuff::Snow as usize][i]) as f32 * per;
                let soil: f32 = (0..4).map(|k| weight(tile.heaps[k][i]) as f32 * per).sum();
                (ice, snow, soil)
            } else {
                (0., 0., 0.)
            };
            frozen |= ice > 0. || snow > 0.;
            phase |= water > 0. || frozen;
            let extra_skin = area * (4200. * water + 2100. * (ice + snow) + 800. * soil);
            if fast_empty {
                skin += extra_skin;
            } else {
                let warms_skin = surface.base_at(first + i, self.base).warms;
                skin += area * warms_skin + extra_skin;
                heat += area;
            }
            if water > 0. {
                // Soil gives its last water away slowly.
                let eager = if soil > 0. {
                    (water / (0.12 * soil)).min(1.)
                } else {
                    1.
                };
                // Air can reach a retreating contact line from both sides.
                // Count only links on the same physical surface.
                let rim = if water < 0.15
                    && surface.links(first + i).iter().any(|link| {
                        let k = link.to as usize;
                        self.relief
                            .get(self.of[k / TEXELS] as usize)
                            .is_none_or(|r| r.wet >> (k % TEXELS) & 1 == 0)
                    }) {
                    // A shallow cap has a stronger edge flux than a hemisphere.
                    // Use the finish where the shape supplies it.
                    let angle = surface.finish_at(first + i).map_or(70., |f| f.angle());
                    1. + 0.65 * ((100. - angle) / 30.).clamp(0.2, 1.)
                } else {
                    1.
                };
                // Neighbours mostly have the same ways open.
                let open = surface.open[first + i];
                if open != here.0 {
                    here = (open, loss_at(open));
                }
                let due =
                    here.1 * eager * rim * span / per + chance([tick, (first + i) as u32, 7, 0]);
                let gone = tile.take(i, Stuff::Water as usize, due as u32);
                changed |= gone > 0;
                has_water |= weight(tile.heaps[Stuff::Water as usize][i]) > 0;
                dried.0 += gone as f32 * per * area;
                dried.1 += u64::from(gone);
                if soil > 0. {
                    let fines =
                        soil * f32::from(weight(tile.heaps[2][i]) + weight(tile.heaps[3][i]) > 0);
                    // What was wet together stays joined when it dries.
                    if fines > 0. && water > 0.25 * fines && tile.set[i] < 255 {
                        tile.set[i] = 255;
                        tile.stale |= 1 << i;
                        changed = true;
                    }
                }
            }
        }
        if heat <= 0. {
            return 0;
        }
        // The air and the sun warm it, and drying cools it.
        let air_warms = warms(wind) * heat;
        let rate = (air_warms / skin.max(1.) * span).min(50.);
        let goal = air.celsius + (received - dried.0 * EVAPORATES / span) / air_warms;
        tile.celsius = goal + (tile.celsius - goal) * (-rate).exp();
        // Frost takes the cold of the skin with it, and thaw its warmth.
        const MELT: f32 = 3.34e5;
        let budget = tile.celsius * skin / MELT;
        if budget != 0. && if budget < 0. { has_water } else { frozen } {
            let freezes = budget < 0.;
            let from: &[Stuff] = if freezes {
                &[Stuff::Water]
            } else {
                &[Stuff::Ice, Stuff::Snow]
            };
            let to = if freezes { Stuff::Ice } else { Stuff::Water };
            let there: f64 = from
                .iter()
                .flat_map(|s| tile.heaps[*s as usize].iter().enumerate())
                .filter(|(i, _)| immersed >> i & 1 == 0)
                .map(|(_, h)| f64::from(weight(*h)))
                .sum::<f64>()
                * surface.unit();
            if there > 0. {
                let share = (f64::from(budget.abs()) / there).min(1.);
                for s in from {
                    for i in 0..TEXELS {
                        let all = weight(tile.heaps[*s as usize][i]);
                        if all == 0 || immersed >> i & 1 != 0 {
                            continue;
                        }
                        let due = f64::from(all) * share
                            + f64::from(chance([tick, (first + i) as u32, 8, *s as u32]));
                        let steps = tile.take(i, *s as usize, due as u32);
                        tile.put(i, to as usize, steps, 255);
                        changed |= steps > 0;
                    }
                }
                let used = (there * share) as f32 * MELT / skin;
                tile.celsius += if freezes { used } else { -used };
            }
        }
        // Soon again if it warms by half a degree or loses 10 g/m² until then, or freezes.
        // A dry tile already at air temperature sleeps until air or coat changes.
        if !phase && (goal - tile.celsius).abs() < 0.1 {
            tile.waits = f32::INFINITY;
        } else {
            let warming = (goal - tile.celsius).abs() * air_warms / skin.max(1.);
            let soon = (0.5 / warming.max(1e-6)).min(0.01 / loss.max(1e-9));
            let turns = tile.celsius.abs() < 0.5 && before != tile.celsius;
            let soon = if turns { 0. } else { soon };
            let spread = 1. + 0.5 * (chance([tick, tile.place, 9, 0]) - 0.5);
            tile.waits = soon.clamp(SLOW[0], SLOW[1]) * spread;
        }
        // Only snow and ice change their hold with temperature. A
        // freeze or a thaw has already marked the affected spots stale.
        tile.warmer |= frozen && (tile.celsius - before).abs() > 0.05;
        if changed || tile.warmer {
            tile.still = None;
        }
        dried.1
    }

    /// Whether a tile that held still last time does so under this motion too.
    fn sleeps(&self, surface: &Surface, felt: &Felt, tile: &Tile) -> bool {
        let Some(still) = tile.still else {
            return false;
        };
        let (middle, reach) = surface.balls[tile.place as usize];
        let front = &surface.fronts[tile.place as usize];
        let new = along(felt.at(middle), still.pull, -1.);
        let turns = (felt.swirl - still.swirl).abs() * reach;
        let much = size(new);
        tile.idle < still.rests
            && much + turns + felt.change(still, middle, reach) < still.slack
            && dot3(new, front.out) + much * front.spread + turns < still.lifts
    }

    /// How a tile sleeps on after something came to a few of its texels, if it does.
    fn bears(&self, surface: &Surface, felt: &Felt, tile: &Tile) -> Option<Still> {
        let still = tile.still?;
        let (middle, reach) = surface.balls[tile.place as usize];
        let pull = felt.at(middle);
        // What the others have left, seen from the pull of now.
        let far = size(along(pull, still.pull, -1.));
        let spent =
            far + (felt.swirl - still.swirl).abs() * reach + felt.change(still, middle, reach);
        let [holds, tears, lifts] = self.slack(surface, felt, tile, tile.doubts);
        let holds = if still.rests < f32::INFINITY {
            tears
        } else {
            holds.min(tears)
        };
        let new = Still {
            pull,
            swirl: felt.swirl,
            breeze: felt.breeze(middle),
            slack: holds.min(still.slack - spent),
            lifts: lifts.min(still.lifts - spent),
            rests: still.rests,
        };
        (new.slack > 0. && new.lifts > 0.).then_some(new)
    }

    /// The tiles that have their turn and do not sleep. Each goes at its own pace: fast
    /// ones take several rounds, and slow ones wait until enough has come together.
    fn awake(
        &mut self,
        surface: &Surface,
        felt: &Felt,
        pull: Vec3,
        every: u32,
        going: &mut Vec<Going>,
    ) {
        going.clear();
        self.turns = self.turns.wrapping_add(1);
        // A sudden shock must reach every tile on the same step, or tiles that wait for their
        // turn keep what their neighbours shed. Scale with steady load so normal driving ripples
        // and smooth wheel spin still take turns instead of waking every tile every step.
        let shock = 40. + 0.35 * (norm(pull) + f64::from(felt.swirl) * surface.reach);
        let strong = self.last_motion.is_some_and(|(was, swirl)| {
            norm(add(pull, scale(was, -1.))) + f64::from((felt.swirl - swirl).abs()) * surface.reach
                > shock
        });
        self.last_motion = Some((pull, felt.swirl));
        for t in 0..self.tiles.len() {
            let tile = &self.tiles[t];
            // One draw per quarter in the time that actually elapsed.
            // Even a patch stationary relative to its neighbours can break.
            let mut broken = 0;
            if tile.clods != 0 && felt.knocks > 0. {
                for (q, draw) in chances([self.tick, tile.place, 42, 0])
                    .into_iter()
                    .enumerate()
                {
                    if draw < felt.knocks {
                        broken |= tile.clods & (0x0f0f_0f0f << (q / 2 * 32 + q % 2 * 4));
                    }
                }
            }
            let turn = strong
                || broken != 0
                || (self.turns.wrapping_add(tile.place)).is_multiple_of(every);
            if !turn || tile.idle <= 0. {
                continue;
            }
            let submerged = self.dips.get(tile.place as usize).map_or(0, |d| d.water);
            let (bound, active) = if felt.gentle > 0. {
                (felt.gentle, tile.mobile | tile.drops | tile.loose | broken)
            } else if felt.cruising > 0. {
                (
                    felt.cruising,
                    tile.running | tile.detachable | tile.loose | broken,
                )
            } else if felt.spun > 0. {
                (felt.spun, tile.spun | tile.loose | broken)
            } else {
                (0., tile.occupied)
            };
            if active & !submerged == 0 {
                // No sloping neighbour or heading can free this mass. Avoid
                // accumulating motion while it is pinned. Recheck at a jolt.
                let tile = &mut self.tiles[t];
                tile.idle = 0.;
                tile.pace = 0.;
                tile.doubts = 0;
                // Full immersion alone is temporary. Only a pinned tile
                // may keep sleeping when it comes out of the water.
                let middle = surface.balls[tile.place as usize].0;
                tile.still = (bound > 0. && active == 0).then(|| Still {
                    pull: felt.at(middle),
                    swirl: felt.swirl,
                    breeze: felt.breeze(middle),
                    slack: bound,
                    lifts: bound,
                    rests: f32::INFINITY,
                });
                continue;
            }
            if broken == 0 && self.sleeps(surface, felt, tile) {
                if tile.doubts == 0 {
                    continue;
                }
                let still = self.bears(surface, felt, tile);
                let tile = &mut self.tiles[t];
                (tile.still, tile.doubts) = (still, 0);
                if still.is_some() {
                    continue;
                }
            }
            let tile = &mut self.tiles[t];
            tile.doubts = 0;
            let span = tile.idle;
            let rounds = ((2. * tile.pace.max(0.) * span).ceil() as u32).clamp(1, ROUNDS);
            going.push(Going {
                broken,
                tile: t as u32,
                rounds,
                part: span / rounds as f32,
                span,
                pace: 0.,
                still: None,
            });
        }
        self.stats.awake = going.len();
    }

    /// Everything that creeps and runs along the surface.
    fn flow(&mut self, surface: &Surface, felt: &Felt, going: &mut [Going]) {
        let mut scratch = std::mem::take(&mut self.moves);
        let batches = going.len().div_ceil(BATCH);
        scratch.resize_with(scratch.len().max(batches), Vec::new);
        let moves = &mut scratch[..batches];
        let mut changed = Vec::new();
        let mut round = 0;
        let mut active = going.len();
        while active != 0 {
            let coat = &*self;
            let work = |(batch, moves): (&mut [Going], &mut Vec<Move>)| {
                for go in batch.iter_mut().filter(|g| g.rounds > round) {
                    let before = moves.len();
                    let t = go.tile as usize;
                    go.pace = coat.flow_tile(surface, felt, t, go.part, moves);
                    if round == 0 && go.pace * go.part > 2. * MOST && go.rounds < ROUNDS {
                        // Faster than last time, so once more with shorter rounds.
                        moves.truncate(before);
                        go.rounds = ((2. * go.pace * go.span).ceil() as u32).min(ROUNDS);
                        go.part = go.span / go.rounds as f32;
                        go.pace = coat.flow_tile(surface, felt, t, go.part, moves);
                    }
                }
            };
            // A handful of fast tiles can take several more turns after
            // the rest have stopped. Keep the same batches and move order.
            if active >= BATCH {
                let batches = going.par_chunks_mut(BATCH).zip(&mut *moves);
                batches.for_each(work);
            } else {
                going.chunks_mut(BATCH).zip(&mut *moves).for_each(work);
            }
            active = 0;
            for go in going.iter().filter(|g| g.rounds > round) {
                let tile = &mut self.tiles[go.tile as usize];
                (tile.pace, tile.idle) = (go.pace, 0.);
                self.stats.rounds += 1;
                active += usize::from(go.rounds > round + 1);
            }
            self.apply(moves, &mut changed);
            round += 1;
            self.tick = self.tick.wrapping_add(1);
        }
        self.moves = scratch;
    }

    fn holds(&self, surface: &Surface, spot: usize, state: State) -> f32 {
        pinned(
            surface.base_at(spot, self.base),
            self.habits.beads,
            surface.uneven[spot],
            state,
        )
    }

    /// Finds what leaves each texel of a tile for its neighbours. Returns the largest
    /// share of a texel that wants to go in a second.
    fn flow_tile(
        &self,
        surface: &Surface,
        felt: &Felt,
        t: usize,
        dt: f32,
        moves: &mut Vec<Move>,
    ) -> f32 {
        let tile = &self.tiles[t];
        let first = tile.place as usize * TEXELS;
        let mut fastest = 0f32;
        let immersed = self.dips.get(tile.place as usize).map_or(0, |d| d.water);
        let mut active = if felt.gentle > 0. {
            tile.mobile
        } else if felt.cruising > 0. {
            tile.running
        } else if felt.spun > 0. {
            tile.spun
        } else {
            tile.occupied
        } & !immersed;
        while active != 0 {
            let i = active.trailing_zeros() as usize;
            active &= active - 1;
            let deep = self.relief[t].deep[i];
            if deep <= 0. {
                continue;
            }
            let spot = first + i;
            let here = surface.spots[spot];
            let links = surface.links(spot);
            let per = self.per(spot);
            let state = tile.states[i];
            let pull = felt.at(here.at);
            let out = dot3(pull, here.out);
            let press = (-out).max(0.);
            let slope = along(pull, here.out, -out);
            let firm = surface.uneven[spot];
            // The air drags water along.
            let mut drag = [0.; 3];
            if state.free > 0. {
                let blows = felt.breeze(here.at);
                let skims = along(blows, here.out, -dot3(blows, here.out));
                let rubs = 0.5 * AIR * DRAG * size(skims) / state.free.max(0.02);
                drag = skims.map(|v| v * rubs);
            }
            // Most water only stands there. No slope of its own surface pulls at it with
            // more than this.
            let level = press * deep / surface.pitch as f32;
            let pins = self.holds(surface, spot, state);
            let pull_along = size(along(slope, drag, 1.));
            let drive = (pull_along + level).max(0.01);
            let slope_bound = size(slope) + 10. * level;
            if state.free * state.free * drive <= pins * pins * STANDARD_GRAVITY as f32
                && (state.mass <= 0.
                    || state.stays.min(state.sticks) * firm > 4. * state.mass * slope_bound
                    || state.dust_bears() > 4. * slope_bound / firm + press)
            {
                continue;
            }
            if state.mass <= 0. {
                // Clear-water fast path: skip solid creep, fines suspension, and non-water heaps.
                let water = state.free;
                let holds = pins * (STANDARD_GRAVITY as f32 / drive).sqrt();
                if water <= holds {
                    continue;
                }
                let mut fdrives = [0f32; 12];
                let mut fsum = 0f32;
                let push = along(slope, drag, 1.);
                if press > 0. {
                    for (d, link) in fdrives.iter_mut().zip(links) {
                        let level = press * (deep - self.deep(link.to)) / link.apart;
                        let f = (dot3(push, link.way) + level).max(0.);
                        *d = f;
                        fsum += f * f;
                    }
                } else {
                    for (d, link) in fdrives.iter_mut().zip(links) {
                        let f = dot3(push, link.way).max(0.);
                        *d = f;
                        fsum += f * f;
                    }
                }
                let floats = fsum.sqrt();
                if floats <= 0. {
                    continue;
                }
                let speed = if pins > 0. {
                    runs(water.max(0.48), floats)
                } else {
                    runs(water, floats)
                };
                if speed <= 0. {
                    continue;
                }
                let way = dt / here.area;
                let level_cap = if press > 0.01 {
                    0.25 / (press * deep)
                } else {
                    f32::INFINITY
                };
                let moving = (1. - holds / water.max(1e-10)).max(0.);
                let scale_run = speed * moving / floats * way;
                let mut ways = [(0u32, 0f32); 12];
                let mut count = 0;
                let mut total = 0f32;
                for (&f, link) in fdrives.iter().zip(links) {
                    if f <= 0. {
                        continue;
                    }
                    let share =
                        (scale_run * f * link.wide).min((level_cap * f * link.apart).min(1.));
                    if share > 0. {
                        ways[count] = (link.to, share);
                        count += 1;
                        total += share;
                    }
                }
                if count == 0 {
                    continue;
                }
                fastest = fastest.max(total);
                let lim = moving.min(MOST);
                let most = if total > lim { lim / total } else { 1. };
                let k = Stuff::Water as usize;
                let heap = tile.heaps[k][i];
                let all = weight(heap);
                if all == 0 {
                    continue;
                }
                let running = all as f32 * most;
                let mut due = chances([self.tick, spot as u32, (k / 4) as u32, 0])[k % 4];
                let mut left = all;
                let pack = (heap >> 24) as u8;
                let set = tile.set[i];
                for &(to, wet) in &ways[..count] {
                    due += running * wet;
                    let steps = (due as u32).min(left);
                    if steps == 0 {
                        continue;
                    }
                    due -= steps as f32;
                    left -= steps;
                    moves.push(Move {
                        from: spot as u32,
                        to,
                        steps,
                        kind: k as u8,
                        pack,
                        set,
                    });
                }
                continue;
            }
            let mut drives = [[0f32; 2]; 12];
            let mut sums = [0f32; 2];
            if press > 0. {
                for (drive, link) in drives.iter_mut().zip(links) {
                    let level = press * (deep - self.deep(link.to)) / link.apart;
                    let slides = dot3(slope, link.way) + level;
                    let floats = slides + dot3(drag, link.way);
                    *drive = [slides.max(0.), floats.max(0.)];
                    sums[0] += drive[0] * drive[0];
                    sums[1] += drive[1] * drive[1];
                }
            } else {
                for (drive, link) in drives.iter_mut().zip(links) {
                    let slides = dot3(slope, link.way);
                    let floats = slides + dot3(drag, link.way);
                    *drive = [slides.max(0.), floats.max(0.)];
                    sums[0] += drive[0] * drive[0];
                    sums[1] += drive[1] * drive[1];
                }
            }
            let [slides, floats] = sums.map(f32::sqrt);
            let creeps = if state.mass > 0. {
                state.creeps(slides / firm, press)
            } else {
                0.
            };
            // The number of neighbours must not change the threshold.
            // A partly wetting sheet contracts into faster, narrower tracks.
            // The volume in motion is limited to that above the pinned layer.
            let water = state.free;
            let holds = pins * (STANDARD_GRAVITY as f32 / drive).sqrt();
            let speed = if water <= holds {
                0.
            } else if pins > 0. {
                runs(water.max(0.48), floats)
            } else {
                runs(water, floats)
            };
            if creeps <= 0. && speed <= 0. {
                continue;
            }
            let lies = |k: usize| weight(tile.heaps[k][i]) as f32 * per;
            let fines = lies(2) + lies(3);
            let rubs = water * floats;
            let carries = if fines > 0. {
                (self.habits.washes * MURKY * (rubs / (rubs + 1.)) * water / fines).min(1.)
            } else {
                0.
            };
            // Where it goes, and which share of what creeps and of the loose water.
            let mut ways = [(0u32, 0f32, 0f32); 12];
            let mut count = 0;
            let mut total = [0f32; 2];
            let way = dt / here.area;
            let level = if press > 0.01 {
                0.25 / (press * deep)
            } else {
                f32::INFINITY
            };
            let moving = (1. - holds / water.max(1e-10)).max(0.);
            for (drive, link) in drives.iter().zip(links) {
                if drive[0].max(drive[1]) <= 0. {
                    continue;
                }
                // No more than what makes both sides level.
                let even = |d: f32| (level * d * link.apart).min(1.);
                let mut share = [0f32; 2];
                if creeps > 0. && slides > 0. {
                    share[0] = (creeps * drive[0] / slides * way * link.wide).min(even(drive[0]));
                }
                if speed > 0. && floats > 0. {
                    let runs = speed * moving * drive[1] / floats;
                    share[1] = (runs * way * link.wide).min(even(drive[1]));
                }
                if share[0] + share[1] > 0. {
                    ways[count] = (link.to, share[0], share[1]);
                    count += 1;
                    total[0] += share[0];
                    total[1] += share[1];
                }
            }
            if count == 0 {
                continue;
            }
            fastest = fastest.max(total[0]).max(total[1]);
            // No round takes more than what lies there beyond the thickness that holds.
            let goes = if creeps > 0. {
                state.moves(slides / firm, press)
            } else {
                0.
            };
            let most = [(total[0], goes.min(MOST)), (total[1], moving.min(MOST))];
            let most = most.map(|(t, most)| if t > most { most / t } else { 1. });
            let loose = water / lies(Stuff::Water as usize).max(water).max(1e-12);
            let mut dice = [[0f32; 4]; 2];
            for (n, dice) in dice.iter_mut().enumerate() {
                if (4 * n..STUFFS.min(4 * n + 4)).any(|k| tile.heaps[k][i] != 0) {
                    *dice = chances([self.tick, spot as u32, n as u32, 0]);
                }
            }
            for k in 0..STUFFS {
                let heap = tile.heaps[k][i];
                if weight(heap) == 0 {
                    continue;
                }
                // Of what creeps with the layer and of what the water takes along.
                let [creeping, running] = match ALL[k] {
                    Stuff::Dirt | Stuff::Mud => [1., carries],
                    Stuff::Soot => [1., 0.25 * carries],
                    Stuff::Water => [1. - loose, loose],
                    _ => [1., 0.],
                };
                let all = weight(heap) as f32;
                let (creeping, running) = (all * creeping * most[0], all * running * most[1]);
                // One throw for all ways: what makes no whole step in one adds to the next.
                let mut due = dice[k / 4][k % 4];
                let mut left = weight(heap);
                for (to, solid, wet) in &ways[..count] {
                    due += creeping * solid + running * wet;
                    let steps = (due as u32).min(left);
                    if steps == 0 {
                        continue;
                    }
                    due -= steps as f32;
                    left -= steps;
                    moves.push(Move {
                        from: spot as u32,
                        to: *to,
                        steps,
                        kind: k as u8,
                        pack: (heap >> 24) as u8,
                        set: tile.set[i],
                    });
                }
            }
        }
        fastest / dt
    }
    fn apply(&mut self, moves: &mut [Vec<Move>], changed: &mut Vec<usize>) {
        let count: usize = moves.iter().map(Vec::len).sum();
        if count == 0 {
            return;
        }
        // Each round starts with up-to-date tiles. For sparse transfers
        // only the two ends of each move can have changed.
        let sparse = count * 2 < self.tiles.len();
        changed.clear();
        for m in moves.iter().flatten() {
            let t = self.of[m.from as usize / TEXELS] as usize;
            if sparse {
                changed.push(t);
            }
            self.tiles[t].take(m.from as usize % TEXELS, m.kind as usize, m.steps);
        }
        for m in moves.iter_mut().flat_map(|m| m.drain(..)) {
            let (place, i, k) = (
                m.to as usize / TEXELS,
                m.to as usize % TEXELS,
                m.kind as usize,
            );
            let tile = self.tile(place, self.celsius);
            if (2..4).contains(&k) {
                let old = weight(tile.heaps[2][i]) + weight(tile.heaps[3][i]);
                let both = f32::from(tile.set[i]) * old as f32 + f32::from(m.set) * m.steps as f32;
                tile.set[i] = (both / (old + m.steps).max(1) as f32).round() as u8;
            }
            let over = tile.put(i, k, m.steps, u32::from(m.pack));
            if over > 0 {
                // No room, so it stays where it was.
                self.put(m.from, ALL[k], over, packs(u32::from(m.pack) << 24));
            }
            if sparse {
                changed.push(self.of[place] as usize);
            }
        }
        if sparse {
            changed.sort_unstable();
            changed.dedup();
            self.refresh_tiles(changed.iter().copied());
        } else {
            self.refresh();
        }
    }

    /// What the pull tears off.
    fn shed(
        &mut self,
        surface: &Surface,
        felt: &Felt,
        motion: &Motion,
        dt: f64,
        going: &[Going],
        gone: &mut Vec<Piece>,
    ) {
        // A tile can only release its own material. Keep the relief and
        // contact masks fixed until every departure has been collected.
        let mut tiles = std::mem::take(&mut self.tiles);
        let mut departures = std::mem::take(&mut self.departures);
        // Leave room for rounding of the surface normals and the bound.
        let strongest = felt.strongest(surface.reach as f32);
        let bounded = strongest < 0.999 * LIFT;
        let spun_bounded = strongest < 0.999 * SPIN;
        let shed_tile = |tile: &mut Tile, go: &Going, gone: &mut Vec<Piece>| {
            let place = tile.place as usize;
            let first = place * TEXELS;
            // Lumps of up to four by four texels, and the water from each. A tile may have
            // parts of the surface that lie far from each other.
            let eligible = if felt.gentle > 0. {
                tile.drops | tile.loose | go.broken
            } else {
                tile.occupied
            };
            let pressed = self.dips.get(place).map_or(0, |d| d.ground | d.water);
            let mut possible = eligible & !pressed;
            if bounded {
                possible &= tile.detachable | tile.loose | go.broken;
            } else if spun_bounded {
                possible &= tile.spun | tile.loose | go.broken;
            }
            if possible == 0 || (go.broken == 0 && !self.lets_go(surface, felt, place)) {
                return;
            }
            for quarter in 0..4 {
                let mut active = eligible & (0x0f0f_0f0f << (quarter / 2 * 32 + quarter % 2 * 4));
                if active & possible == 0 {
                    continue;
                }
                // A quarter less than six pitches across can never split.
                // Otherwise keep the old boundaries even where the first
                // spot in a group is itself pinned.
                let compact =
                    surface.quarter_balls[place * 4 + quarter].1 < 2.99 * surface.pitch as f32;
                if compact {
                    active &= possible;
                }
                let mut lumps = [Lump::default(); 2];
                let mut from = None;
                while active != 0 {
                    let i = active.trailing_zeros() as usize;
                    active &= active - 1;
                    let spot = surface.spots[first + i];
                    if spot.area <= 0. {
                        continue;
                    }
                    if !compact {
                        let start = *from.get_or_insert(spot.at);
                        if size(along(spot.at, start, -1.)) > 6. * surface.pitch as f32 {
                            self.let_go(motion, dt, first + i, &mut lumps, gone);
                            from = Some(spot.at);
                        }
                    }
                    if possible >> i & 1 != 0 {
                        self.shed_spot(surface, felt, tile, first + i, go, &mut lumps);
                    }
                }
                self.let_go(motion, dt, first + quarter, &mut lumps, gone);
            }
        };
        if going.len() > 2 * BATCH {
            let count = tiles.len().div_ceil(BATCH);
            departures.resize_with(departures.len().max(count), Vec::new);
            // Awake tiles are in ascending order. A worker borrows just
            // its range, then the batches leave in that same order.
            tiles
                .par_chunks_mut(BATCH)
                .zip(&mut departures)
                .enumerate()
                .for_each(|(n, (tiles, pieces))| {
                    let start = n * BATCH;
                    let first = going.partition_point(|go| (go.tile as usize) < start);
                    for go in &going[first..] {
                        let Some(tile) = tiles.get_mut(go.tile as usize - start) else {
                            break;
                        };
                        shed_tile(tile, go, pieces);
                    }
                });
            for pieces in &mut departures[..count] {
                gone.append(pieces);
            }
        } else {
            for go in going {
                shed_tile(&mut tiles[go.tile as usize], go, gone);
            }
        }
        self.departures = departures;
        self.tiles = tiles;
    }
    /// Whether the pull goes away from any part of a tile, or hardly towards it.
    fn lets_go(&self, surface: &Surface, felt: &Felt, place: usize) -> bool {
        let (middle, reach) = surface.balls[place];
        let front = &surface.fronts[place];
        let pull = felt.at(middle);
        let differs = 2. * (felt.swirl + size(felt.twist)) * reach;
        let much = size(pull) + differs;
        let (sine, out) = (front.spread.min(1.), dot3(pull, front.out));
        let straight = (1. - sine * sine).sqrt();
        out.max(out * straight) + much * sine + differs >= -ALONG * much
    }
    /// Send lumps on their way with the velocity of the place where they were.
    fn let_go(
        &self,
        motion: &Motion,
        dt: f64,
        salt: usize,
        lumps: &mut [Lump; 2],
        gone: &mut Vec<Piece>,
    ) {
        for (kind, lump) in lumps.iter_mut().enumerate() {
            let lump = std::mem::take(lump);
            if lump.kg <= 0. {
                continue;
            }
            let when = dt * f64::from(self.dice(salt as u32, 21, kind as u32));
            let turn = compose(increment(motion.spin, when), motion.turn);
            let arm = rotate(turn, scale(lump.at, 1. / lump.kg));
            gone.push(Piece {
                at: add(add(motion.at, scale(motion.velocity, when)), arm),
                velocity: add(motion.velocity, cross(motion.spin, arm)),
                when,
                steps: lump.steps,
                unit: self.surface.unit(),
                wide: (lump.wide / lump.kg) as f32,
                area: lump.area,
            });
        }
    }
    fn shed_spot(
        &self,
        surface: &Surface,
        felt: &Felt,
        tile: &mut Tile,
        spot: usize,
        go: &Going,
        lumps: &mut [Lump; 2],
    ) {
        let i = spot % TEXELS;
        let dt = go.span;
        let broken = go.broken >> i & 1 != 0;
        if self.deep(spot as u32) <= 0. {
            return;
        }
        let here = surface.spots[spot];
        let pull = felt.at(here.at);
        let out = dot3(pull, here.out);
        let most = ALONG * size(pull);
        if !broken && out < -most {
            return;
        }
        let per = self.per(spot);
        let state = tile.states[i];
        let firm = surface.uneven[spot];
        let slope = size(along(pull, here.out, -out));
        // What is pulled along the surface creeps there and leaves at its end, or where it
        // gets too fast.
        let press = (-out).max(0.);
        let slips = out <= most;
        let speed = size(pull);
        let pins = self.holds(surface, spot, state);
        let holds = pins * (STANDARD_GRAVITY as f32 / speed.max(0.01)).sqrt();
        let hanging = out > 0.5 * speed;
        let at_edge = pins > 0.
            && state.free > holds
            && slope > 0.1 * speed
            && !hanging
            && !surface
                .links(spot)
                .iter()
                .any(|l| dot3(pull, l.way) > 0.15 * speed);
        let creeps = slips && state.creeps(slope / firm, press) >= self.habits.slips;
        if slips && !creeps && !at_edge && !broken {
            return;
        }
        let leave = |tile: &mut Tile, lump: &mut Lump, k: usize, kg: f32, wide: f32, salt: u32| {
            let due = kg / per + chance([self.tick, spot as u32, 30 + salt, k as u32]);
            let steps = tile.take(i, k, due as u32);
            let kg = f64::from(steps) * surface.unit();
            lump.steps[k] += steps;
            lump.kg += kg;
            lump.wide += kg * f64::from(wide);
            lump.at = add(lump.at, scale(here.at.map(f64::from), kg));
            if steps > 0 {
                lump.area += here.area;
            }
        };
        let bound_water =
            (weight(tile.heaps[Stuff::Water as usize][i]) as f32 * per - state.free).max(0.);
        if state.free > 0. && (hanging || at_edge || (pins == 0. && !slips)) {
            let pull = if at_edge { speed } else { out };
            let [drop, hangs] = drips(pull);
            let drop = drop * firm.clamp(0.6, 1.4);
            let (keeps, threshold) = if pins > 0. {
                (holds, holds + drop / here.area)
            } else {
                (0.3 * firm * hangs, firm * hangs)
            };
            if state.free > threshold {
                let wide = 2. * (drop / 4190.).cbrt();
                let takes = (2. * wide / pull).sqrt();
                let part = 1. - (-dt / takes).exp();
                leave(
                    tile,
                    &mut lumps[1],
                    Stuff::Water as usize,
                    (state.free - keeps) * part,
                    wide,
                    0,
                );
            }
        }
        if state.mass <= 0. || (slips && !creeps && !broken) {
            return;
        }
        let loose = !slips && tile.loose >> i & 1 == 1;
        let (keeps, takes) = if loose {
            (0., (2. * state.deep / out).sqrt())
        } else if broken {
            (state.mass * SMEAR / state.deep, 0.)
        } else if slips {
            ((1. - state.moves(slope / firm, press)) * state.mass, 0.)
        } else {
            let keeps = state.keeps(out / firm, slope / firm);
            // It tears a little deeper than it has to, or it would do so again at once.
            let tears = state.mass - keeps > 1e-4 * state.mass.max(1e-3);
            let keeps = if tears { DEEPER * keeps } else { state.mass };
            (keeps, (2. * state.deep / out).sqrt())
        };
        if state.mass > keeps {
            let off = state.mass - keeps;
            let takes = takes.max(1e-3);
            if broken || self.dice(spot as u32, 22, 0) < 1. - (-dt / takes).exp() {
                let share = off / state.mass;
                tile.loose &= !(1 << i);
                let stock = tile.stock(i, per);
                for (k, &kg) in stock.kg.iter().enumerate() {
                    let all = if k == Stuff::Water as usize {
                        bound_water.min(kg)
                    } else {
                        kg
                    };
                    if all > 0. {
                        leave(
                            tile,
                            &mut lumps[0],
                            k,
                            share * all,
                            (share * state.deep).max(1e-4),
                            1,
                        );
                    }
                }
            }
        }
    }

    /// Find how much more each awake tile can bear, and let it sleep if it can.
    fn settle(&mut self, surface: &Surface, felt: &Felt, span: f32, going: &mut [Going]) {
        let coat = &*self;
        let work = |go: &mut Going| go.still = coat.rests(surface, felt, span, go);
        if going.len() > 2 * BATCH {
            going.par_iter_mut().with_min_len(BATCH).for_each(work);
        } else {
            going.iter_mut().for_each(work);
        }
        for go in going {
            self.tiles[go.tile as usize].still = go.still;
        }
    }
    fn rests(&self, surface: &Surface, felt: &Felt, span: f32, go: &Going) -> Option<Still> {
        let tile = &self.tiles[go.tile as usize];
        if tile.loose != 0 {
            return None;
        }
        // What creeps slowly does so for a while in the same way, unless the pull changes by
        // more than a little.
        let floor = 1.5 * span;
        let creep = (WORTH / go.pace.max(1e-9)).min(SLOW[0]);
        if go.pace > 0. && creep <= floor {
            return None;
        }
        let middle = surface.balls[tile.place as usize].0;
        let pull = felt.at(middle);
        let [holds, tears, lifts] = self.slack(surface, felt, tile, u64::MAX);
        let (slack, rests) = if holds > 0. {
            (holds.min(tears), f32::INFINITY)
        } else if creep > floor {
            (tears.min(0.05 * size(pull) + 0.5), creep)
        } else {
            return None;
        };
        (slack > 0.).then_some(Still {
            pull,
            swirl: felt.swirl,
            breeze: felt.breeze(middle),
            slack,
            lifts,
            rests,
        })
    }
    /// By how much the pull on a tile may change before anything creeps or runs there,
    /// before anything tears off it, and the same for a pull away from the surface, m/s².
    /// Looks only at `which` texels, one bit each.
    fn slack(&self, surface: &Surface, felt: &Felt, tile: &Tile, which: u64) -> [f32; 3] {
        let first = tile.place as usize * TEXELS;
        // The same bound that skips wholly immobile tiles also
        // certifies the fixed part of a partly moving tile.
        let (bound, mut active) = if felt.gentle > 0. {
            (felt.gentle, (tile.mobile | tile.drops | tile.loose) & which)
        } else if felt.cruising > 0. {
            (
                felt.cruising,
                (tile.running | tile.detachable | tile.loose) & which,
            )
        } else if felt.spun > 0. {
            (felt.spun, (tile.spun | tile.loose) & which)
        } else {
            (f32::INFINITY, tile.occupied & which)
        };
        let [mut holds, mut tears, mut lifts] = [bound; 3];
        while active != 0 {
            let i = active.trailing_zeros() as usize;
            active &= active - 1;
            let state = &tile.states[i];
            let spot = first + i;
            let deep = self.deep(spot as u32);
            let here = surface.spots[spot];
            let firm = surface.uneven[spot];
            let pull = felt.at(here.at);
            let out = dot3(pull, here.out);
            let press = (-out).max(0.);
            let slope = along(pull, here.out, -out);
            if state.mass > 0. {
                let mut sum = 0.;
                if press > 0. {
                    for link in surface.links(spot) {
                        let level = press * (deep - self.deep(link.to)) / link.apart;
                        let drive = dot3(slope, link.way) + level;
                        sum += drive.max(0.).powi(2);
                    }
                } else {
                    for link in surface.links(spot) {
                        let drive = dot3(slope, link.way);
                        sum += drive.max(0.).powi(2);
                    }
                }
                let slides = sum.sqrt();
                let more = -state.excess(slides / firm, press) * firm;
                holds = holds.min(more / (1. + state.rubs * state.rubs).sqrt());
                // Dust that holds by itself is thinner under more pull.
                if state.mass > state.clings(size(pull) + 1.) {
                    let bears = firm * state.sticks.min(state.tears) / state.mass;
                    if out > ALONG * size(pull) {
                        tears = tears.min(bears - size(pull));
                    } else {
                        lifts = lifts.min(press + bears.min(1.));
                    }
                }
            }
            if state.free > 0. {
                let drops = self.holds(surface, spot, *state);
                let bears = STANDARD_GRAVITY as f32 * (drops / state.free).powi(2);
                let wind = felt.breeze(here.at);
                let drag = 0.5 * AIR * DRAG * dot3(wind, wind) / state.free.max(0.02);
                let force = size(slope) + drag + press * deep / surface.pitch as f32;
                holds = holds.min(bears - force);
                let hangs = (firm * drips(1.)[1] / state.free).powi(2).min(bears);
                lifts = lifts.min(hangs - out.max(0.));
            }
            if tears.min(lifts) <= 0. {
                return [0.; 3];
            }
        }
        [holds, tears, lifts]
    }

    /// Bring what follows from the weights up to date.
    pub(crate) fn refresh(&mut self) {
        self.refresh_tiles(0..self.tiles.len());
    }
    fn refresh_tiles(&mut self, indices: impl Iterator<Item = usize> + Clone) {
        // Keep the revision order stable even when tiles update in parallel.
        // The inputs are per tile. Neighbours only read the finished relief.
        let mut spots = 0;
        for index in indices.clone() {
            let tile = &mut self.tiles[index];
            if tile.stale != 0 {
                self.revision += 1;
                tile.revision = self.revision;
                tile.changed |= tile.stale;
            }
            spots += if tile.warmer {
                TEXELS
            } else {
                tile.stale.count_ones() as usize
            };
        }
        if spots == 0 {
            return;
        }
        let surface = &self.surface;
        let unit = surface.unit();
        let update = |(tile, relief): (&mut Tile, &mut Relief)| {
            if tile.stale == 0 && !tile.warmer {
                return;
            }
            let stale = std::mem::take(&mut tile.stale);
            let mut looks = if std::mem::take(&mut tile.warmer) {
                u64::MAX
            } else {
                stale
            };
            let place = tile.place as usize;
            let first = place * TEXELS;
            let mut sinks = 0f32;
            relief.wet &= !looks;
            tile.mobile &= !looks;
            tile.running &= !looks;
            tile.occupied &= !looks;
            tile.drops &= !looks;
            tile.detachable &= !looks;
            tile.spun &= !looks;
            tile.beaded &= !looks;
            tile.clods &= !looks;
            while looks != 0 {
                let i = looks.trailing_zeros() as usize;
                looks &= looks - 1;
                let spot = &surface.spots[first + i];
                let before = std::mem::take(&mut relief.deep[i]);
                let per = (unit / f64::from(spot.area.max(1e-12))) as f32;
                let base = surface.base_at(first + i, self.base);
                let (state, deep, water) = if tile.has_solids(i) {
                    let stock = tile.stock(i, per);
                    if stock.soil > SMEAR && stock.kg[Stuff::Ice as usize] == 0. && stock.snow == 0.
                    {
                        let soil: f32 = stock.kg[..4].iter().sum();
                        if stock.kg[Stuff::Water as usize] > 0.1 * soil
                            && stock.kg[Stuff::Mud as usize] + stock.kg[Stuff::Dirt as usize]
                                > 0.5 * soil
                        {
                            tile.clods |= 1 << i;
                        }
                    }
                    (
                        stock.state(&base, &self.habits, tile.celsius),
                        thick(&stock),
                        stock.kg[Stuff::Water as usize],
                    )
                } else {
                    let amount = weight(tile.heaps[Stuff::Water as usize][i]);
                    if amount == 0 {
                        tile.states[i] = State::default();
                        sinks = sinks.max(before);
                        tile.set[i] = 0;
                        continue;
                    }
                    let free = amount as f32 * per;
                    (
                        State {
                            free,
                            ..State::default()
                        },
                        free / Stuff::Water.density(),
                        free,
                    )
                };
                tile.deepest = tile.deepest.max(deep);
                tile.occupied |= 1 << i;
                relief.deep[i] = deep;
                tile.states[i] = state;
                // At most twelve outgoing links, none shorter than 0.1 pitch.
                // The norm of their drives cannot exceed four times the largest.
                let limit = GENTLE * (1. + 10. * deep / surface.pitch as f32);
                let firm = surface.uneven[first + i];
                let dust_bears = if state.mass > 0. {
                    state.dust_bears()
                } else {
                    0.
                };
                let inv_firm = 1. / firm.max(1e-6);
                let flow_scale = 4. * inv_firm + 1.;
                let shed_scale = inv_firm + 1.;
                let paste_flow = state.mass > 0.
                    && state.stays.min(state.sticks) * firm <= 4. * state.mass * limit
                    && dust_bears <= limit * flow_scale;
                let paste_tear = state.mass > 0.
                    && state.tears * firm <= state.mass * GENTLE
                    && dust_bears <= GENTLE * shed_scale;
                let paste = paste_flow || paste_tear;
                let drag = 0.5 * AIR * DRAG * BREEZE * BREEZE / state.free.max(0.02);
                let pins = pinned(base, self.habits.beads, firm, state);
                let runs = state.free > 0.
                    && state.free * state.free * (limit + drag)
                        >= pins * pins * STANDARD_GRAVITY as f32;
                // Even the smallest neck holding a pendant drop has a
                // finite volume. Water below it can run but cannot detach.
                let falls = runs
                    && (pins == 0.
                        || (state.free - pins * (STANDARD_GRAVITY as f32 / GENTLE).sqrt())
                            * spot.area
                            > 0.6 * drips(GENTLE)[0]);
                tile.drops |= u64::from(paste || falls) << i;
                tile.mobile |= u64::from(paste || runs) << i;
                // Same conservative flow bound up to cruising pull and airspeed.
                let cruise_limit = LIFT * (1. + 10. * deep / surface.pitch as f32);
                let cruise_moves = state.mass > 0.
                    && state.stays.min(state.sticks) * firm <= 4. * state.mass * cruise_limit
                    && dust_bears <= cruise_limit * flow_scale;
                let cruise_drag = 0.5 * AIR * DRAG * CRUISE * CRUISE / state.free.max(0.02);
                let cruise_runs = state.free > 0.
                    && state.free * state.free * (cruise_limit + cruise_drag)
                        >= pins * pins * STANDARD_GRAVITY as f32;
                tile.running |= u64::from(cruise_moves || cruise_runs) << i;
                // Against any heading the whole pull bounds both creep and
                // tearing. A pendant drop needs the pinned film plus at least
                // the smallest neck allowed by shed_spot.
                let tears = state.mass > 0.
                    && state.stays.min(state.sticks).min(state.tears) * firm <= state.mass * LIFT
                    && dust_bears <= LIFT * shed_scale;
                let drips_off = state.free > 0.
                    && (pins == 0.
                        || (state.free - pins * (STANDARD_GRAVITY as f32 / LIFT).sqrt())
                            * spot.area
                            >= 0.6 * drips(LIFT)[0]);
                tile.detachable |= u64::from(tears || drips_off) << i;
                let spin_limit = SPIN * (1. + 10. * deep / surface.pitch as f32);
                let spin_paste = state.mass > 0.
                    && ((state.stays.min(state.sticks) * firm <= 4. * state.mass * spin_limit
                        && dust_bears <= spin_limit * flow_scale)
                        || (state.tears * firm <= state.mass * SPIN
                            && dust_bears <= SPIN * shed_scale));
                let spin_drag = 0.5 * AIR * DRAG * GALE * GALE / state.free.max(0.02);
                let spin_water = state.free > 0.
                    && state.free * state.free * (spin_limit + spin_drag)
                        >= pins * pins * STANDARD_GRAVITY as f32;
                tile.spun |= u64::from(spin_paste || spin_water) << i;
                let holds_film = base.beads * self.habits.beads * firm;
                tile.beaded |= u64::from(water >= holds_film) << i;
                relief.wet |= u64::from(water > 5e-3) << i;
                sinks = sinks.max(before - deep);
            }
            tile.sunk += sinks;
        };
        if spots >= 1024 && self.tiles.len() >= 2 * BATCH {
            self.tiles
                .par_iter_mut()
                .with_min_len(BATCH)
                .zip(&mut self.relief)
                .for_each(update);
        } else {
            for index in indices.clone() {
                update((&mut self.tiles[index], &mut self.relief[index]));
            }
        }
        // What lies beside may have lost its hold.
        for index in indices {
            let tile = &mut self.tiles[index];
            if tile.sunk <= LEVEL {
                continue;
            }
            tile.sunk = 0.;
            let place = tile.place as usize;
            for other in &surface.beside[place] {
                if let Some(t) = self.tiles.get_mut(self.of[*other as usize] as usize) {
                    t.still = None;
                }
            }
        }
    }
    /// Forget tiles that have nothing on them any more.
    pub(crate) fn sweep(&mut self) {
        let mut t = 0;
        while let Some(tile) = self.tiles.get_mut(t) {
            if !std::mem::take(&mut tile.emptier) || !tile.is_bare() {
                t += 1;
                continue;
            }
            self.of[self.tiles[t].place as usize] = NONE;
            self.tiles.swap_remove(t);
            self.relief.swap_remove(t);
            self.revision += 1;
            self.swept_revision = self.revision;
            if let Some(moved) = self.tiles.get(t) {
                self.of[moved.place as usize] = t as u32;
            }
        }
    }
}

/// Residual kg/m² on a vertical surface. Water in the pores is
/// already accounted for in State. A rough deposit also pins a free
/// meniscus of order its relief (at most a tenth of a millimetre).
fn pinned(base: Base, beads: f32, firm: f32, state: State) -> f32 {
    if base.beads <= 0. {
        return 0.;
    }
    let rough = (state.deep * 1000.).min(0.10);
    (base.beads + rough) * beads * firm
}

/// Thickness of all that lies on a texel, m.
fn thick(stock: &Stock) -> f32 {
    let soil: f32 = stock.kg[..4].iter().sum::<f32>() / Stuff::Dirt.density();
    let water = stock.kg[Stuff::Water as usize] / Stuff::Water.density();
    let soot = stock.kg[Stuff::Soot as usize] / (Stuff::Soot.density() * Stuff::Soot.loose());
    stock.soil.max(soil + water)
        + stock.snow
        + stock.kg[Stuff::Ice as usize] / Stuff::Ice.density()
        + soot
}

/// How many come if `due` do on average (Poisson, or its limit for many).
fn many(due: f64, a: f32, b: f32) -> u32 {
    if due > 30. {
        let (a, b) = (f64::from(a).max(1e-9), f64::from(b));
        let bell = (-2. * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos();
        return (due + due.sqrt() * bell).round().max(0.) as u32;
    }
    let (mut n, mut term, mut left) = (0, (-due).exp(), f64::from(a));
    while left > term && n < 200 {
        left -= term;
        n += 1;
        term *= due / f64::from(n);
    }
    n
}

/// What comes off a few texels at once, weighted by kg.
#[derive(Clone, Copy, Default)]
struct Lump {
    steps: [u32; STUFFS],
    kg: f64,
    at: Vec3,
    wide: f64,
    area: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::Mesh;

    #[test]
    fn sparse_rounds_refresh_both_ends_in_tile_order() {
        let mesh = Mesh::block([0.45, 0.13, 0.32], 0.09);
        let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.012));
        let mut coat = Coat::new(surface.clone(), Base::PAINT);
        let spots: Vec<_> = surface
            .spots
            .as_chunks::<TEXELS>()
            .0
            .iter()
            .enumerate()
            .filter_map(|(place, row)| {
                row.iter()
                    .position(|p| p.area > 0.)
                    .map(|i| (place * TEXELS + i) as u32)
            })
            .take(33)
            .collect();
        for &spot in &spots[..32] {
            coat.put(spot, Stuff::Water, 1200, 1.);
        }
        coat.refresh();
        let mut full = coat.clone();
        let mut moves = Vec::new();
        // In reverse order, twice from one source, to both a new and an old tile.
        for (a, b) in [(25, 32), (25, 2), (7, 2)] {
            let (from, to) = (spots[a], spots[b]);
            let steps = full.take(from, Stuff::Water, 100);
            full.put(to, Stuff::Water, steps, 1.);
            moves.push(Move {
                from,
                to,
                steps,
                kind: Stuff::Water as u8,
                pack: 255,
                set: 0,
            });
        }
        full.refresh();
        let mut changed = vec![];
        coat.apply(&mut [moves], &mut changed);
        assert_eq!(changed, [2, 7, 25, 32]);
        assert_eq!(state::encode(&coat).unwrap(), state::encode(&full).unwrap());
        for spot in spots {
            assert_eq!(coat.state_surface(spot), full.state_surface(spot));
        }
    }

    #[test]
    fn skipping_pinned_spots_keeps_each_departure_in_order() {
        let mesh = Mesh::block([1., 0.25, 0.7], 0.15);
        let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.012));
        let mut coat = Coat::new(surface.clone(), Base::PAINT);
        coat.spread(Stuff::Water, 0.03, 1., |_| true);
        coat.spread(Stuff::Mud, 0.05, 0.55, |p| p[0] < 0.);
        coat.spread(Stuff::Water, 2., 1., |p| p[2] < 0.);
        assert!(coat.tiles.iter().any(|t| t.occupied & !t.detachable != 0));
        // Force the serial reference to check every possible group boundary,
        // including the quarters known to fit inside one lump.
        let mut full = surface.as_ref().clone();
        for (_, radius) in &mut full.quarter_balls {
            *radius = f32::INFINITY;
        }
        let mut released = 0;
        for dt in [1. / 30., 1. / 60., 1. / 144.] {
            for pull in [
                [0., -9.81, 0.],
                [17., -12., 6.],
                [-6., 9., -20.],
                [0., 35., 0.],
            ] {
                let motion = Motion {
                    pull,
                    ..Motion::default()
                };
                let felt = Felt::new(&motion, [20., 0., 0.], dt, dt);
                let mut fast = coat.clone();
                let mut going = Vec::new();
                for tile in &mut fast.tiles {
                    tile.idle = dt as f32;
                }
                fast.awake(&surface, &felt, pull, 1, &mut going);
                let mut all = fast.clone();
                for tile in &mut all.tiles {
                    tile.detachable = u64::MAX;
                }
                let mut exact = Vec::new();
                let mut filtered = Vec::new();
                assert!(going.len() > 8 * BATCH);
                for serial in going.chunks(BATCH) {
                    all.shed(&full, &felt, &motion, dt, serial, &mut exact);
                }
                fast.shed(&surface, &felt, &motion, dt, &going, &mut filtered);
                assert_eq!(filtered, exact);
                assert!(state::encode(&fast).unwrap() == state::encode(&all).unwrap());
                released += filtered.len();
            }
        }
        assert!(released > 0);
    }
}
