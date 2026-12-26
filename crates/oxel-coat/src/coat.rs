//! The texture of one object and what acts on it.
use crate::surface::{Surface, TEXELS, chance};
use oxel_matter::coating::{
    ALL, Base, EVAPORATES, STUFFS, State, Stock, Stuff, beads, dries, drips, runs, warms,
};
use oxel_systems::math::{
    IDENTITY, Quat, Vec3, add, compose, cross, dot, increment, inverse, norm, rotate, scale,
};
use std::sync::Arc;

type V3 = [f32; 3];

/// Most of one material on a texel, in steps of weight.
const FULL: u32 = (1 << 24) - 1;
/// Rounds in one step for what runs fast. Beyond that it runs a little slow.
const ROUNDS: u32 = 8;
/// Drying, frost and warmth look at a tile this often, s.
const SLOW: f32 = 0.25;
/// Share of a texel that has to move before it is worth a look, for what creeps.
const WORTH: f32 = 0.1;
/// Fines that running water takes along, kg for each kg of it, once it rubs hard enough.
const MURKY: f32 = 0.25;
/// Skin friction of a surface in the air.
const DRAG: f32 = 0.004;
/// A texel has to sink by this much in m before those beside it look again.
const LEVEL: f32 = 2e-6;
/// Matter leaves a surface that pulls at it at least this much outwards, as a share of
/// the whole pull.
const ALONG: f32 = 0.05;
/// Largest share of a texel that goes on to others in one round. A thick film carries
/// its own waves on three times as fast as it runs, so half is much.
const MOST: f32 = 0.5;
/// Share that stays of what a surface could just hold after something tore off.
const DEEPER: f32 = 0.8;
const AIR: f32 = 1.2;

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
impl Default for Motion {
    fn default() -> Self {
        Self {
            at: [0.; 3],
            turn: IDENTITY,
            velocity: [0.; 3],
            spin: [0.; 3],
            pull: [0., -9.80665, 0.],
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
    /// Rain of so many mm an hour that falls straight down. The drops that bring
    /// most of it are wider in heavy rain (Marshall and Palmer 1948) and falls faster (Atlas and others 1973).
    pub fn rain(mm_per_hour: f64, wind: Vec3) -> Self {
        let wide = 1.14 * mm_per_hour.max(0.01).powf(0.21) * 1e-3;
        let falls = (9.65 - 10.3 * (-600. * wide).exp()).max(0.5);
        Self {
            stuff: Stuff::Water,
            density: mm_per_hour / 3600. / falls,
            velocity: add(wind, [0., -falls, 0.]),
            piece: 1000. * std::f64::consts::FRAC_PI_6 * wide.powi(3),
        }
    }
}

/// What the air around an object is like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Air<'a> {
    pub wind: Vec3,
    pub celsius: f32,
    /// 0 to 1.
    pub humidity: f32,
    /// Sunshine that the object takes up, W/m².
    pub sun: f32,
    pub clouds: &'a [Cloud],
}
impl Default for Air<'_> {
    fn default() -> Self {
        Self {
            wind: [0.; 3],
            celsius: 15.,
            humidity: 0.7,
            sun: 0.,
            clouds: &[],
        }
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
    /// Moments of inertia about the three axes, kg m².
    pub fn inertia(&self) -> Vec3 {
        let [x, y, z, ..] = self.second;
        [y + z, z + x, x + y]
    }
}

/// What the latest step had to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Tiles with something on them, and those of them that moved.
    pub coated: usize,
    pub awake: usize,
}

/// When a tile that holds still has to look again.
#[derive(Clone, Copy, Debug, Default)]
struct Still {
    /// Pull at its middle and the square of the spin then, and by how much the pull
    /// may change before anything moves, m/s².
    pull: V3,
    swirl: f32,
    slack: f32,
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
    /// Thickness with all that lies there, m.
    deep: [f32; TEXELS],
    /// How firmly each texel holds, from what lies there and its warmth.
    states: [State; TEXELS],
    /// The texels that water has wetted, one bit each.
    wet: u64,
    celsius: f32,
    /// Seconds since drying and frost were last looked at, and since anything moved.
    since: f32,
    idle: f32,
    /// Largest share of a texel that wanted to move on, 1/s. Below zero before the first
    /// look.
    pace: f32,
    still: Option<Still>,
    load: Load,
    /// Whether all that follows from the weights is out of date, or only from the warmth.
    stale: bool,
    warmer: bool,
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
            deep: [0.; TEXELS],
            states: [State::default(); TEXELS],
            wet: 0,
            celsius,
            since: 0.,
            idle: 0.,
            pace: -1.,
            still: None,
            load: Load::default(),
            stale: true,
            warmer: false,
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
    fn is_bare(&self) -> bool {
        self.heaps.iter().flatten().all(|h| weight(*h) == 0)
    }
    /// Put so many steps on a texel. Returns those that found no room.
    fn put(&mut self, i: usize, k: usize, steps: u32, pack: u32) -> u32 {
        let heap = self.heaps[k][i];
        let old = weight(heap);
        let new = steps.min(FULL - old);
        if new == 0 {
            return steps;
        }
        // Volumes add up.
        let room = old as f32 / packs(heap) + new as f32 / packs(pack << 24);
        let share = (old + new) as f32 / room;
        let pack = if old == 0 { pack } else { code(share) };
        self.heaps[k][i] = (old + new) | pack << 24;
        self.stale = true;
        self.still = None;
        steps - new
    }
    fn take(&mut self, i: usize, k: usize, steps: u32) -> u32 {
        let heap = self.heaps[k][i];
        let gone = steps.min(weight(heap));
        if gone > 0 {
            let left = weight(heap) - gone;
            self.heaps[k][i] = if left == 0 { 0 } else { heap - gone };
            self.stale = true;
        }
        gone
    }
}

/// Matter on its way from one texel to another.
#[derive(Clone, Copy, Debug)]
struct Move {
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
    pull: V3,
    spin: V3,
    swirl: f32,
    twist: V3,
    velocity: V3,
    wind: V3,
}
impl Felt {
    fn new(motion: &Motion, wind: Vec3, dt: f64) -> Self {
        let half = compose(increment(motion.spin, 0.5 * dt), motion.turn);
        let own = |v: Vec3| inverse(half, v);
        let spin = own(motion.spin);
        let speed = norm(spin);
        // What stands still outside turns around the object. This is its mean over
        // the step.
        let around = 0.5 * speed * dt;
        let part = if around > 1e-3 {
            around.sin() / around
        } else {
            1.
        };
        let axis = scale(spin, 1. / speed.max(1e-12));
        let mean = |v: Vec3| {
            let v = own(v);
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

/// The texture of one object: what sticks to it, and where.
#[derive(Clone, Debug)]
pub struct Coat {
    surface: Arc<Surface>,
    base: Base,
    /// Where the tile of each place in the picture is, or [`NONE`].
    of: Vec<u32>,
    tiles: Vec<Tile>,
    /// Counts steps, for the dice.
    tick: u32,
    /// Warmth of the air at last, which is that of what is new, °C.
    celsius: f32,
    /// Water that the air took, in steps.
    dried: u64,
    revision: u64,
    moves: Vec<Move>,
    /// Tiles that move in this step, in how many rounds, and seconds in each.
    going: Vec<(u32, u32, f32)>,
    sank: Vec<u32>,
    stats: Stats,
}
const NONE: u32 = u32::MAX;

impl Coat {
    /// A clean one.
    pub fn new(surface: Arc<Surface>, base: Base) -> Self {
        Self {
            of: vec![NONE; surface.tiles()],
            surface,
            base,
            tiles: vec![],
            tick: 0,
            celsius: 15.,
            dried: 0,
            revision: 0,
            moves: vec![],
            going: vec![],
            sank: vec![],
            stats: Stats::default(),
        }
    }
    pub fn surface(&self) -> &Arc<Surface> {
        &self.surface
    }
    pub fn base(&self) -> &Base {
        &self.base
    }
    pub fn stats(&self) -> Stats {
        self.stats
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
            all.map(|h| u64::from(weight(*h))).sum()
        })
    }
    /// Water that has dried off it since it was made, in steps of [`Surface::unit`].
    pub fn dried(&self) -> u64 {
        self.dried
    }
    /// What it adds to the mass and the inertia of its object.
    pub fn load(&self) -> Load {
        let mut all = Load::default();
        self.tiles.iter().for_each(|t| all.plus(&t.load));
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
    /// The tiles that changed after some revision: their place in the picture and the
    /// revision of each. A tile that is gone is not among them, see [`Self::places`].
    pub fn changed(&self, since: u64) -> impl Iterator<Item = (u32, u64)> + '_ {
        let new = self.tiles.iter().filter(move |t| t.revision > since);
        new.map(|t| (t.place, t.revision))
    }
    /// Places of all tiles with something on them.
    pub fn places(&self) -> impl Iterator<Item = u32> + '_ {
        self.tiles.iter().map(|t| t.place)
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// kg/m² of a step of weight on a texel.
    fn per(&self, spot: usize) -> f32 {
        (self.surface.unit() / f64::from(self.surface.spots[spot].area.max(1e-12))) as f32
    }
    fn tile(&mut self, place: usize, celsius: f32) -> &mut Tile {
        if self.of[place] == NONE {
            self.of[place] = self.tiles.len() as u32;
            self.tiles.push(Tile::new(place as u32, celsius));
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
        self.tile(place, self.celsius)
            .put(i, stuff as usize, steps, code(share))
    }
    /// Take up to so many steps of a material off a texel. Returns what came.
    pub fn take(&mut self, spot: u32, stuff: Stuff, steps: u32) -> u32 {
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        match self.of[place] {
            NONE => 0,
            t => {
                let tile = &mut self.tiles[t as usize];
                tile.still = None;
                tile.take(i, stuff as usize, steps)
            }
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
    /// Say which share of the fines on a texel is one paste.
    pub(crate) fn set(&mut self, spot: u32, share: f32) {
        let (place, i) = (spot as usize / TEXELS, spot as usize % TEXELS);
        if let Some(tile) = self.tiles.get_mut(self.of[place] as usize) {
            tile.set[i] = (share * 255.).round() as u8;
            tile.stale = true;
        }
    }
    /// Temperature of what lies there, °C.
    pub(crate) fn celsius(&self, spot: u32) -> f32 {
        let t = self.of[spot as usize / TEXELS] as usize;
        self.tiles.get(t).map_or(self.celsius, |t| t.celsius)
    }
    /// Counts steps, for the dice.
    pub(crate) fn count(&mut self) -> u32 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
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
    }

    /// Let the motion of `dt` seconds and the air act on it. What leaves comes into
    /// `gone`, in the axes of the place.
    pub fn step(&mut self, motion: &Motion, air: &Air, dt: f64, gone: &mut Vec<Piece>) {
        if dt <= 0. {
            return;
        }
        let surface = self.surface.clone();
        let felt = Felt::new(motion, air.wind, dt);
        self.celsius = air.celsius;
        self.tick = self.tick.wrapping_add(1);
        for tile in &mut self.tiles {
            // What holds still does not save up time.
            let holds = tile.still.is_some_and(|s| s.rests == f32::INFINITY);
            tile.idle = if holds { 0. } else { tile.idle } + dt as f32;
        }
        for (n, cloud) in air.clouds.iter().enumerate() {
            self.catch(&surface, &felt, cloud, n as u32, air.celsius, dt);
        }
        self.stats = Stats {
            coated: self.tiles.len(),
            awake: 0,
        };
        for t in 0..self.tiles.len() {
            self.tiles[t].since += dt as f32;
            if self.tiles[t].since >= SLOW {
                self.weather(&surface, &felt, air, t);
            }
        }
        self.refresh();
        self.flow(&surface, &felt);
        self.shed(&surface, &felt, motion, dt, gone);
        self.refresh();
        self.settle(&surface, &felt, dt as f32);
        self.sweep();
    }

    /// Dice that nobody else throws in this step.
    fn dice(&self, a: u32, b: u32, c: u32) -> f32 {
        chance([self.tick, a, b, c])
    }

    /// What flies through the air stays on the faces that come towards it.
    fn catch(
        &mut self,
        surface: &Surface,
        felt: &Felt,
        cloud: &Cloud,
        n: u32,
        celsius: f32,
        dt: f64,
    ) {
        let come = inverse(felt.turn, cloud.velocity).map(|x| x as f32);
        let unit = surface.unit();
        let steps = cloud.density * dt / unit;
        let share = cloud.stuff.loose();
        for place in 0..surface.tiles() {
            let first = place * TEXELS;
            let spots = &surface.spots[first..first + TEXELS];
            let mut takes = [0f32; TEXELS];
            let mut sum = 0.;
            for (take, spot) in takes.iter_mut().zip(spots).filter(|(_, s)| s.area > 0.) {
                let own = felt.velocity(spot.at);
                let into = dot3(own, spot.out) - dot3(come, spot.out);
                *take = into.max(0.) * spot.area;
                sum += *take;
            }
            if sum <= 0. {
                continue;
            }
            let all = f64::from(sum) * steps;
            let salt = 1000 + 100 * n;
            if cloud.piece > 0. {
                // Single drops, on average as many as come.
                let each = (cloud.piece / unit).round().max(1.);
                let count = many(
                    all / each,
                    self.dice(place as u32, salt, 0),
                    self.dice(place as u32, salt, 1),
                );
                for drop in 0..count {
                    let mut left = self.dice(place as u32, salt + 1, drop) * sum;
                    let hit = takes.iter().position(|t| {
                        left -= t;
                        *t > 0. && left <= 0.
                    });
                    if let Some(i) = hit {
                        self.tile(place, celsius).put(
                            i,
                            cloud.stuff as usize,
                            each as u32,
                            code(share),
                        );
                    }
                }
            } else {
                for (i, take) in takes.iter().enumerate().filter(|(_, t)| **t > 0.) {
                    let due = f64::from(*take) * steps
                        + f64::from(self.dice((first + i) as u32, salt, 2));
                    if due >= 1. {
                        self.tile(place, celsius).put(
                            i,
                            cloud.stuff as usize,
                            due as u32,
                            code(share),
                        );
                    }
                }
            }
        }
    }

    /// Warmth, drying, frost and thaw of a tile since it was last looked at.
    fn weather(&mut self, surface: &Surface, felt: &Felt, air: &Air, t: usize) {
        let tick = self.tick;
        let warms_skin = self.base.warms;
        let tile = &mut self.tiles[t];
        let span = std::mem::take(&mut tile.since);
        let before = tile.celsius;
        let first = tile.place as usize * TEXELS;
        let (middle, _) = surface.balls[tile.place as usize];
        let wind = size(along(felt.velocity(middle), felt.wind, -1.));
        let loss = dries(tile.celsius, air.celsius, air.humidity, wind);
        let mut dried = (0f32, 0u64);
        let (mut heat, mut skin, mut changed) = (0f32, 0f32, false);
        for i in 0..TEXELS {
            let area = surface.spots[first + i].area;
            if area <= 0. {
                continue;
            }
            let per = (surface.unit() / f64::from(area)) as f32;
            let [water, ice, snow] = [Stuff::Water, Stuff::Ice, Stuff::Snow]
                .map(|s| weight(tile.heaps[s as usize][i]) as f32 * per);
            let soil: f32 = (0..4).map(|k| weight(tile.heaps[k][i]) as f32 * per).sum();
            skin += area * (warms_skin + 4200. * water + 2100. * (ice + snow) + 800. * soil);
            if water > 0. {
                // Soil gives its last water away slowly.
                let eager = if soil > 0. {
                    (water / (0.12 * soil)).min(1.)
                } else {
                    1.
                };
                let due = loss * eager * span / per + chance([tick, (first + i) as u32, 7, 0]);
                let gone = tile.take(i, Stuff::Water as usize, due as u32);
                changed |= gone > 0;
                dried.0 += gone as f32 * per * area;
                dried.1 += u64::from(gone);
                let fines =
                    soil * f32::from(weight(tile.heaps[2][i]) + weight(tile.heaps[3][i]) > 0);
                // What was wet together stays joined when it dries.
                if fines > 0. && water > 0.25 * fines && tile.set[i] < 255 {
                    tile.set[i] = 255;
                    changed = true;
                }
            }
            heat += area;
        }
        if heat <= 0. {
            return;
        }
        // The air and the sun warm it, and drying cools it.
        let air_warms = warms(wind) * heat;
        let rate = (air_warms / skin.max(1.) * span).min(50.);
        let goal = air.celsius + (air.sun * heat - dried.0 * EVAPORATES / span) / air_warms;
        tile.celsius = goal + (tile.celsius - goal) * (-rate).exp();
        // Frost takes the cold of the skin with it, and thaw its warmth.
        const MELT: f32 = 3.34e5;
        let budget = tile.celsius * skin / MELT;
        if budget != 0. {
            let freezes = budget < 0.;
            let from: &[Stuff] = if freezes {
                &[Stuff::Water]
            } else {
                &[Stuff::Ice, Stuff::Snow]
            };
            let to = if freezes { Stuff::Ice } else { Stuff::Water };
            let there: f64 = from
                .iter()
                .flat_map(|s| &tile.heaps[*s as usize])
                .map(|h| f64::from(weight(*h)))
                .sum::<f64>()
                * surface.unit();
            if there > 0. {
                let share = (f64::from(budget.abs()) / there).min(1.);
                for s in from {
                    for i in 0..TEXELS {
                        let all = weight(tile.heaps[*s as usize][i]);
                        if all == 0 {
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
        tile.warmer |= (tile.celsius - before).abs() > 0.05;
        if changed || tile.warmer {
            tile.still = None;
        }
        self.dried += dried.1;
    }

    /// Whether a tile that held still last time does so under this motion too.
    fn sleeps(&self, surface: &Surface, felt: &Felt, tile: &Tile) -> bool {
        let Some(still) = tile.still else {
            return false;
        };
        let (middle, reach) = surface.balls[tile.place as usize];
        let new = size(along(felt.at(middle), still.pull, -1.));
        tile.idle < still.rests && new + (felt.swirl - still.swirl).abs() * reach < still.slack
    }

    /// Everything that creeps and runs along the surface. Each tile goes at its own pace:
    /// fast ones take several rounds, and slow ones wait until enough has come together.
    fn flow(&mut self, surface: &Surface, felt: &Felt) {
        let mut moves = std::mem::take(&mut self.moves);
        let mut going = std::mem::take(&mut self.going);
        going.clear();
        for (t, tile) in self.tiles.iter().enumerate() {
            if tile.idle > 0. && !self.sleeps(surface, felt, tile) {
                let rounds = ((3. * tile.pace.max(0.) * tile.idle).ceil() as u32).clamp(1, ROUNDS);
                going.push((t as u32, rounds, tile.idle / rounds as f32));
            }
        }
        self.stats.awake = going.len();
        let mut round = 0;
        while going.iter().any(|g| g.1 > round) {
            moves.clear();
            for (t, rounds, part) in going.iter_mut().filter(|g| g.1 > round) {
                let before = moves.len();
                let t = *t as usize;
                let mut pace = self.flow_tile(surface, felt, t, *part, &mut moves);
                if round == 0 && pace * *part > 0.5 && *rounds < ROUNDS {
                    // Faster than last time, so once more with shorter rounds.
                    moves.truncate(before);
                    let whole = *part * *rounds as f32;
                    *rounds = ((3. * pace * whole).ceil() as u32).min(ROUNDS);
                    *part = whole / *rounds as f32;
                    pace = self.flow_tile(surface, felt, t, *part, &mut moves);
                }
                self.tiles[t].pace = pace;
                self.tiles[t].idle = 0.;
            }
            self.apply(&mut moves);
            round += 1;
            self.tick = self.tick.wrapping_add(1);
        }
        self.moves = moves;
        self.going = going;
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
        for i in 0..TEXELS {
            let deep = tile.deep[i];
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
                let blows = along(felt.wind, felt.velocity(here.at), -1.);
                let skims = along(blows, here.out, -dot3(blows, here.out));
                let rubs = 0.5 * AIR * DRAG * size(skims) / state.free.max(0.02);
                drag = skims.map(|v| v * rubs);
            }
            let mut drives = [[0f32; 2]; 12];
            let mut sums = [0f32; 2];
            for (drive, link) in drives.iter_mut().zip(links) {
                let level = press * (deep - self.deep(link.to)) / link.apart;
                let slides = dot3(slope, link.way) + level;
                let floats = slides + dot3(drag, link.way);
                *drive = [slides.max(0.), floats.max(0.)];
                sums[0] += drive[0] * drive[0];
                sums[1] += drive[1] * drive[1];
            }
            let [slides, floats] = sums.map(f32::sqrt);
            let creeps = state.creeps(slides / firm, press);
            let holds = if state.mass > 0.02 {
                0.01
            } else {
                firm * beads(&self.base, floats)
            };
            let water = state.free;
            let speed = runs(water, floats);
            if creeps <= 0. && (speed <= 0. || water < 0.2 * holds) {
                continue;
            }
            let lies = |k: usize| weight(tile.heaps[k][i]) as f32 * per;
            let fines = lies(2) + lies(3);
            let rubs = water * floats;
            let carries = if fines > 0. {
                (MURKY * (rubs / (rubs + 1.)) * water / fines).min(1.)
            } else {
                0.
            };
            let mut shares = [[0f32; 2]; 12];
            let mut total = [0f32; 2];
            for ((share, drive), link) in shares.iter_mut().zip(&drives).zip(links) {
                let way = link.wide * dt / here.area;
                // No more than what makes both sides level.
                let even = |d: f32| {
                    if press > 0.01 {
                        0.25 * d * link.apart / (press * deep)
                    } else {
                        1.
                    }
                };
                if creeps > 0. && slides > 0. {
                    share[0] = (creeps * drive[0] / slides * way).min(even(drive[0]));
                }
                if speed > 0. && floats > 0. {
                    // Water runs on easily where the surface is wet already.
                    let wet = self.wet(link.to);
                    let edge = if wet { 0.2 * holds } else { holds };
                    if water > edge {
                        let moving = 1. - 0.15 * holds / water;
                        share[1] = (speed * drive[1] / floats * way * moving).min(even(drive[1]));
                    }
                }
                total[0] += share[0];
                total[1] += share[1];
            }
            fastest = fastest.max(total[0]).max(total[1]);
            // No round takes more than what lies there beyond the thickness that holds.
            let goes = if creeps > 0. {
                state.moves(slides / firm, press)
            } else {
                0.
            };
            let most = [(total[0], goes.min(MOST)), (total[1], MOST)];
            let most = most.map(|(t, most)| if t > most { most / t } else { 1. });
            let all_water = lies(Stuff::Water as usize).max(1e-12);
            let mut left: [u32; STUFFS] = std::array::from_fn(|k| weight(tile.heaps[k][i]));
            for (l, (share, link)) in shares.iter().zip(links).enumerate() {
                let [solid, wet] = [share[0] * most[0], share[1] * most[1]];
                if solid + wet <= 0. {
                    continue;
                }
                for (k, left) in left.iter_mut().enumerate() {
                    let heap = tile.heaps[k][i];
                    if weight(heap) == 0 {
                        continue;
                    }
                    let part = match k {
                        2 | 3 => solid.max(wet * carries),
                        6 => (solid * (all_water - water) + wet * water) / all_water,
                        _ => solid,
                    };
                    if part <= 0. {
                        continue;
                    }
                    let due =
                        weight(heap) as f32 * part + self.dice(spot as u32, l as u32, k as u32);
                    let steps = (due as u32).min(*left);
                    if steps > 0 {
                        *left -= steps;
                        moves.push(Move {
                            to: link.to,
                            steps,
                            kind: k as u8,
                            pack: (heap >> 24) as u8,
                            set: tile.set[i],
                        });
                        // The other half of the move, to be taken here.
                        moves.push(Move {
                            to: spot as u32,
                            steps,
                            kind: k as u8 | 128,
                            pack: 0,
                            set: 0,
                        });
                    }
                }
            }
        }
        fastest / dt
    }
    fn deep(&self, spot: u32) -> f32 {
        match self.of[spot as usize / TEXELS] {
            NONE => 0.,
            t => self.tiles[t as usize].deep[spot as usize % TEXELS],
        }
    }
    fn wet(&self, spot: u32) -> bool {
        let tile = self.tiles.get(self.of[spot as usize / TEXELS] as usize);
        tile.is_some_and(|t| t.wet >> (spot as usize % TEXELS) & 1 == 1)
    }
    fn apply(&mut self, moves: &mut Vec<Move>) {
        for m in moves.iter().filter(|m| m.kind & 128 != 0) {
            let t = self.of[m.to as usize / TEXELS] as usize;
            self.tiles[t].take(m.to as usize % TEXELS, (m.kind & 127) as usize, m.steps);
        }
        for n in 0..moves.len() {
            let m = moves[n];
            if m.kind & 128 != 0 {
                continue;
            }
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
                let from = moves[n + 1].to;
                self.put(from, ALL[k], over, packs(u32::from(m.pack) << 24));
            }
        }
        moves.clear();
        self.refresh();
    }

    /// What the pull tears off.
    fn shed(
        &mut self,
        surface: &Surface,
        felt: &Felt,
        motion: &Motion,
        dt: f64,
        gone: &mut Vec<Piece>,
    ) {
        for t in 0..self.tiles.len() {
            if self.sleeps(surface, felt, &self.tiles[t]) {
                continue;
            }
            let first = self.tiles[t].place as usize * TEXELS;
            // Lumps of up to four by four texels, and the water from each. A tile may have
            // parts of the surface that lie far from each other.
            for quarter in 0..4 {
                let mut lumps = [Lump::default(); 2];
                let mut from = None;
                for n in 0..TEXELS / 4 {
                    let i = quarter / 2 * 32 + quarter % 2 * 4 + n / 4 * 8 + n % 4;
                    let spot = surface.spots[first + i];
                    if spot.area <= 0. {
                        continue;
                    }
                    let start = *from.get_or_insert(spot.at);
                    if size(along(spot.at, start, -1.)) > 6. * surface.pitch as f32 {
                        self.let_go(motion, dt, first + i, &mut lumps, gone);
                        from = Some(spot.at);
                    }
                    self.shed_spot(surface, felt, t, first + i, dt as f32, &mut lumps);
                }
                self.let_go(motion, dt, first + quarter, &mut lumps, gone);
            }
        }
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
        &mut self,
        surface: &Surface,
        felt: &Felt,
        t: usize,
        spot: usize,
        dt: f32,
        lumps: &mut [Lump; 2],
    ) {
        let i = spot % TEXELS;
        if self.tiles[t].deep[i] <= 0. {
            return;
        }
        let here = surface.spots[spot];
        let pull = felt.at(here.at);
        let out = dot3(pull, here.out);
        // What is pulled along the surface creeps there and leaves at its end.
        if out <= ALONG * size(pull) {
            return;
        }
        let per = self.per(spot);
        let state = self.tiles[t].states[i];
        let firm = surface.uneven[spot];
        let slope = size(along(pull, here.out, -out));
        let leave = |coat: &mut Self, lump: &mut Lump, k: usize, kg: f32, wide: f32, salt: u32| {
            let due = kg / per + chance([coat.tick, spot as u32, 30 + salt, k as u32]);
            let steps = coat.tiles[t].take(i, k, due as u32);
            let kg = f64::from(steps) * surface.unit();
            lump.steps[k] += steps;
            lump.kg += kg;
            lump.wide += kg * f64::from(wide);
            lump.at = add(lump.at, scale(here.at.map(f64::from), kg));
            if steps > 0 {
                lump.area += here.area;
            }
        };
        let [drop, hangs] = drips(out);
        if state.free > firm * hangs {
            // A drop needs some time to neck and fall.
            let takes = (4. * (drop / 4190.).cbrt() / out).sqrt();
            let part = 1. - (-dt / takes).exp();
            let wide = 2. * (drop / 4190.).cbrt();
            leave(
                self,
                &mut lumps[1],
                6,
                (state.free - 0.3 * firm * hangs) * part,
                wide,
                0,
            );
        }
        let keeps = state.keeps(out / firm, slope / firm);
        if state.mass - keeps > 1e-4 * state.mass.max(1e-3) {
            // It tears a little deeper than it has to, or it would do so again at once.
            let off = state.mass - DEEPER * keeps;
            let takes = (2. * state.deep / out).sqrt().max(1e-3);
            if self.dice(spot as u32, 22, 0) < 1. - (-dt / takes).exp() {
                let share = off / state.mass;
                let stock = self.tiles[t].stock(i, per);
                for k in 0..STUFFS {
                    let all = if k == 6 {
                        stock.kg[6] - state.free
                    } else {
                        stock.kg[k]
                    };
                    if all > 0. {
                        leave(
                            self,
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
    fn settle(&mut self, surface: &Surface, felt: &Felt, dt: f32) {
        for t in 0..self.tiles.len() {
            if self.tiles[t].still.is_some() && self.sleeps(surface, felt, &self.tiles[t]) {
                continue;
            }
            let tile = &self.tiles[t];
            // Something came to it after it moved, or before it ever did.
            if tile.idle > 0. || tile.pace < 0. {
                self.tiles[t].still = None;
                continue;
            }
            let (middle, _) = surface.balls[tile.place as usize];
            let pull = felt.at(middle);
            let [holds, tears] = self.slack(surface, felt, tile);
            // What creeps slowly does so for a while in the same way, unless the pull
            // changes by more than a little.
            let rests = (WORTH / tile.pace.max(1e-9)).min(SLOW);
            let (slack, rests) = if holds > 0. {
                (holds.min(tears), f32::INFINITY)
            } else if rests > 1.5 * dt {
                (tears.min(0.05 * size(pull) + 0.5), rests)
            } else {
                (0., 0.)
            };
            self.tiles[t].still = (slack > 0.).then_some(Still {
                pull,
                swirl: felt.swirl,
                slack,
                rests,
            });
        }
    }
    /// By how much the pull on a tile may change before anything creeps or runs there,
    /// and before anything leaves it, m/s².
    fn slack(&self, surface: &Surface, felt: &Felt, tile: &Tile) -> [f32; 2] {
        let first = tile.place as usize * TEXELS;
        let [mut holds, mut tears] = [f32::INFINITY; 2];
        for i in 0..TEXELS {
            let deep = tile.deep[i];
            if deep <= 0. {
                continue;
            }
            let spot = first + i;
            let here = surface.spots[spot];
            let state = tile.states[i];
            let firm = surface.uneven[spot];
            let pull = felt.at(here.at);
            let out = dot3(pull, here.out);
            let press = (-out).max(0.);
            let slope = along(pull, here.out, -out);
            let mut sum = 0.;
            for link in surface.links(spot) {
                let drive =
                    dot3(slope, link.way) + press * (deep - self.deep(link.to)) / link.apart;
                sum += drive.max(0.).powi(2);
            }
            let slides = sum.sqrt();
            if state.mass > 0. {
                let more = -state.excess(slides / firm, press) * firm;
                holds = holds.min(more / (1. + state.rubs * state.rubs).sqrt());
                // Dust that holds by itself is thinner under more pull.
                if state.mass > state.clings(size(pull) + 1.) {
                    let bears = firm * state.sticks.min(state.tears) / state.mass;
                    tears = tears.min(if out > ALONG * size(pull) {
                        bears - size(pull)
                    } else {
                        press + bears.min(1.)
                    });
                }
            }
            if state.free > 0. {
                let drops = if state.mass > 0.02 {
                    0.01
                } else {
                    0.2 * firm * self.base.beads
                };
                let bears = 9.8 * (drops / state.free).powi(2);
                holds = holds.min(bears - slides);
                let hangs = (firm * drips(1.)[1] / state.free).powi(2);
                tears = tears.min(hangs - out.max(0.));
            }
            if tears <= 0. {
                return [0.; 2];
            }
        }
        [holds, tears]
    }

    /// Bring what follows from the weights up to date.
    fn refresh(&mut self) {
        let surface = self.surface.clone();
        let unit = surface.unit();
        let mut sank = std::mem::take(&mut self.sank);
        for tile in self.tiles.iter_mut().filter(|t| t.stale || t.warmer) {
            tile.warmer = false;
            let mut sinks = false;
            // Warmth alone does not show.
            if std::mem::take(&mut tile.stale) {
                self.revision += 1;
                tile.revision = self.revision;
            }
            let first = tile.place as usize * TEXELS;
            let mut load = Load::default();
            let mut wet = tile.wet;
            for (i, spot) in surface.spots[first..first + TEXELS].iter().enumerate() {
                let steps: u64 = tile.heaps.iter().map(|h| u64::from(weight(h[i]))).sum();
                let before = tile.deep[i];
                if steps == 0 {
                    sinks |= before > LEVEL;
                    tile.deep[i] = 0.;
                    tile.set[i] = 0;
                    tile.states[i] = State::default();
                    wet &= !(1 << i);
                    continue;
                }
                let per = (unit / f64::from(spot.area.max(1e-12))) as f32;
                let stock = tile.stock(i, per);
                tile.deep[i] = thick(&stock);
                tile.states[i] = stock.state(&self.base, tile.celsius);
                let water = stock.kg[Stuff::Water as usize] > 5e-3;
                wet = wet & !(1 << i) | u64::from(water) << i;
                sinks |= tile.deep[i] < before - LEVEL;
                load.put(steps as f64 * unit, spot.at.map(f64::from));
            }
            tile.load = load;
            tile.wet = wet;
            if sinks {
                sank.push(tile.place);
            }
        }
        // What lies beside may have lost its hold.
        for place in sank.drain(..) {
            for other in &surface.beside[place as usize] {
                if let Some(t) = self.tiles.get_mut(self.of[*other as usize] as usize) {
                    t.still = None;
                }
            }
        }
        self.sank = sank;
    }
    /// Forget tiles that have nothing on them any more.
    fn sweep(&mut self) {
        let mut t = 0;
        while t < self.tiles.len() {
            if self.tiles[t].load.kg > 0. || !self.tiles[t].is_bare() {
                t += 1;
                continue;
            }
            self.of[self.tiles[t].place as usize] = NONE;
            self.tiles.swap_remove(t);
            self.revision += 1;
            if let Some(moved) = self.tiles.get(t) {
                self.of[moved.place as usize] = t as u32;
            }
        }
    }
}

/// Thickness of all that lies on a texel, m.
fn thick(stock: &Stock) -> f32 {
    let soil: f32 = stock.kg[..4].iter().sum::<f32>() / Stuff::Dirt.density();
    let water = stock.kg[6] / Stuff::Water.density();
    stock.soil.max(soil + water) + stock.snow + stock.kg[5] / Stuff::Ice.density()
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
