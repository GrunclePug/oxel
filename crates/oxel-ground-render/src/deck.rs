//! Clouds over the land as volumes, as [`oxel_ground::sky::billows`] lets them live. A
//! thread moves their air on, a little ahead of the picture, and works out how much of
//! the light of sun and sky gets to each cell. The picture lies between two such states.
//! `billows.wgsl` follows the light through them to the eye, and `deck.wgsl` tells all
//! that stands in the sun how much of it they hold back.
use crate::{
    frame::Frame,
    gpu::{Gpu, compute, shader},
    meter::Meter,
    skylight::{Skylight, ease},
};
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3, Vec4};
use half::f16;
use oxel_ground::{
    Location,
    sky::{
        billows::{Billows, Flock, Gust, Habit, Kind, Shape, Wakes},
        outlook::Clouds,
    },
    systems::{params, params::unit},
};
use quilt::{Nearby, Patches, Quilt};
use std::{
    f64::consts::TAU,
    sync::mpsc::{Receiver, Sender, channel},
};
use turns::{Moment, Studio, Turns};
use wgpu::*;

pub(super) mod cells;
pub(super) mod mirror;
mod quilt;
pub(crate) mod reproject;
mod store;
mod turns;
use store::Store;

/// Threads for the air of the clouds.
const THREADS: usize = 3;
/// From one state of the clouds to the next, s of the sky and s in front of the screen,
/// whichever is longer.
const STRETCH: [f64; 2] = [8., 1.];
/// The same while something blows at them, so that they soon give way, s of the sky.
const BLOWN: f64 = 2.;
/// A sun so far from where it should be by now stands elsewhere, degrees. As long as it
/// goes on as ever it is never faster than twice the turn of the Earth, rad/s.
const ELSEWHERE: f64 = 3.;
const TURNS: f64 = 1.5e-4;
/// Pushes that wait for the next state at most.
const WAITING: usize = 1000;
/// Puffs in a ball around them, for rays that pass by all of them.
const GROUP: usize = 8;
/// Water that shows as a trail, kg/m3.
const TRAIL: f64 = 1e-6;
/// Cells on each side of a cell of the map that tells how much of the sky is covered,
/// and how far around somebody sees that, m.
const COARSE: usize = 4;
/// Air that takes more out of a ray looks no fuller, 1/m.
const FULLEST: f32 = 0.0675;
/// Air that rises or sinks faster than this makes no other shapes, m/s.
const FASTEST: f32 = 3.;
const AROUND: f64 = 2500.;
/// They are drawn farther away from high up, by so much for each metre, but never beyond
/// this, m.
const ALOFT: f64 = 4.;
const FARTHEST: f64 = 2e5;
/// A sky of which so much is covered is a closed one.
const CLOSED: f64 = 0.95;
/// Rain that takes this much out of a ray is as bright as its texture gets, 1/m. The
/// texture has the root of it.
const POURS: f32 = 6e-3;
/// Share of the light over a high layer of clouds that gets through it, from all sides.
const VEILED: f32 = 0.5;

/// Share of the daylight that land sends back up, by channel, as `ground_flux` has it.
const LAND: Vec3 = Vec3::new(0.183, 0.166, 0.144);
/// And land under snow that has lain for some days (Warren 1982).
const SNOWY: Vec3 = Vec3::new(0.83, 0.85, 0.87);
/// The same for land of which snow covers a share.
pub(crate) fn land(snow: f64) -> Vec3 {
    LAND.lerp(SNOWY, snow as f32)
}
/// From so far below the lowest cloud on they may stand before land, m.
pub(crate) const NEAR: f64 = 400.;

/// A lens lifted clear of a ridge may no longer share the ground's sky,
/// even though the weather request still uses the original orbit height.
pub(crate) fn shared_sky(layer: Option<[f32; 2]>, eye: f64, ice: bool, globe: Vec4) -> f32 {
    let under = if let Some([low, top]) = layer {
        1. - ease(
            eye,
            [f64::from(low), f64::from(top).max(f64::from(low) + 1.)],
        ) as f32
    } else if ice {
        ((crate::shroud::ICE_BASE - globe.y) / NEAR as f32).clamp(0., 1.)
    } else {
        0.
    };
    under * (1. - globe.w)
}
/// Copies of the clouds, each with cells twice as wide as the one before, for mirrors that
/// smear them.
const COPIES: u32 = 5;

params! {
    /// Which air to keep for this world.
    #[derive(Debug)]
    pub enum CloudMode { Box = "box", Store = "store" }
}

params! {
    /// How clouds are drawn. None of this changes how they grow.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct CloudLook {
        /// Share the full map of cloud cover between cores at a jump or in a replay.
        pub parallel: bool = true, "parallel cloud map";
        /// Keep local disturbances or repeat one box.
        pub mode: CloudMode = CloudMode::Store, "storage";
        /// Identity and seed of the world supplied by the game.
        pub world: u32 = 0;
        /// What a cloud takes out of a ray of light where drops fill it.
        pub dense: f32 = 0.075, "density" [0.005..=0.4, "1/m", 0.005];
        /// Air with drops for this much is full of them, and less is torn into shreds.
        pub full: f32 = 0.045, "full from" [0.005..=0.2, "1/m", 0.005];
        /// How deep dry air eats into their edges.
        pub ragged: f32 = 1.4, "ragged" [0.0..=4., "", 0.05];
        /// How much small bulges stand out over ones twice as wide.
        pub finer: f32 = 0.72, "small bulges" [0.0..=1., "", 0.05];
        /// Air that sinks draws the edges out to wisps instead of bulges.
        pub wisps: f32 = 1., "wisps" [0.0..=1., unit::PERCENT, 0.05];
        /// How much ice clouds take from light in the weather of a whole planet.
        pub cirrus: f32 = 0.7, "cirrus" [0.0..=2., "", 0.05];
        /// How fast they get dense from the edge inwards.
        pub crisp: f32 = 3., "crisp" [0.5..=8., "", 0.1];
        /// How much of their thin edges is not shown.
        pub trims: f32 = 1.35, "thin edges off" [0.0..=3., "", 0.05];
        /// None are drawn farther away.
        pub far: f32 = 8e4, "distance" [1e4..=2e5, unit::KILOMETRE, 5e3];
        /// Steps of a ray in a cloud next to the eye. Finer ones cost more.
        pub near_step: f32 = 8., "step nearby" [2.0..=100., "m", 1.];
        /// The same as a share of the distance.
        pub step: f32 = 0.0055, "step" [1e-3..=0.03, unit::PERCENT, 5e-4];
        /// How much of the light goes on forwards, which lights up edges before the sun.
        pub forward: f32 = 0.86, "silver lining" [0.0..=0.97, "", 0.01];
        /// How much of the light turns back to the side of the sun.
        pub back: f32 = 0.12, "light turned back" [0.0..=0.5, unit::PERCENT, 0.01];
        /// How much sunlight leaks through thick ones.
        pub leaks: f32 = 0.22, "light that leaks through" [0.0..=0.4, "", 0.01];
        /// How fast that light gets less with depth.
        pub deepens: f32 = 0.55, "shade within" [0.02..=1., "", 0.01];
        /// How much darker the creases between their bulges are.
        pub creases: f32 = 2.4, "dark creases" [0.0..=6., "", 0.1];
        /// How much the light of the sky counts in them.
        pub sky: f32 = 1., "light of the sky" [0.0..=3., "", 0.05];
        /// Share of the light they stop that is missing on the land. The rest goes on
        /// nearly straight.
        pub shade: f32 = 0.5, "shade" [0.05..=1., unit::PERCENT, 0.05];
    }
}

/// What the clouds do to the light.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Over {
    /// Share of the sky that they cover, and of the land around that is in their shade.
    pub cover: f64,
    /// Share of the sunlight that gets past them to the eye.
    pub lit: f64,
    /// Share of the sunlight that is missing on the land around the eye.
    pub shade: f64,
    /// Share of the land around that is white.
    pub snow: f64,
}
impl Over {
    /// No clouds.
    pub fn none(snow: f64) -> Self {
        Self {
            cover: 0.,
            lit: 1.,
            shade: 0.,
            snow,
        }
    }
}
impl Default for Over {
    fn default() -> Self {
        Self::none(0.)
    }
}

/// Share of the sunlight that somebody gets who is so much `under` the clouds, where these
/// let `lit` of it through and `higher` ones hide the rest.
fn opens(lit: f64, under: f64, higher: f64) -> f64 {
    1. - under * (1. - lit * (1. - higher))
}

struct Wish {
    clouds: Clouds,
    habit: Habit,
    /// So long after the last state, s.
    seconds: f64,
    /// Reference in the moving weather, metres east and north.
    eye: [f64; 2],
    shared: bool,
    /// Towards the sun: east, north and up.
    sun: [f64; 3],
    gusts: Vec<Gust>,
    /// Room of an earlier state.
    spare: Option<Made>,
}
/// The clouds at one time.
#[derive(Default)]
struct Made {
    /// They have nothing to do with the ones before.
    new: bool,
    /// What takes light out of a ray around a cell, 1/m, optical depth towards the sun and
    /// up, and 0 without a cloud nearby, else from 0.1 to 1 how fast the air sinks or rises.
    texels: Vec<[f16; 4]>,
    /// The root of what rain takes out of a ray, over [`POURS`], and whether there is any.
    rains: Vec<u8>,
    rainy: bool,
    /// Optical depth towards the sun, once more.
    shade: Vec<f32>,
    /// Share of the sky that is covered.
    cover: Vec<f32>,
    /// Heights over the land between which they are, m.
    heights: [f64; 2],
    /// How much of the sky is behind clouds that are higher than the box.
    higher: f64,
}

/// What a maker needs again each time.
struct Maker {
    flock: Flock,
    thick: Vec<f32>,
    up: Vec<f32>,
    near: Vec<f32>,
    soft: Vec<f32>,
    rise: Vec<f32>,
    rain: Vec<f32>,
}
impl Maker {
    fn new(shape: Shape) -> Self {
        Self {
            flock: Flock::new(shape, THREADS),
            thick: Vec::new(),
            up: Vec::new(),
            near: Vec::new(),
            soft: Vec::new(),
            rise: Vec::new(),
            rain: Vec::new(),
        }
    }
    fn make(&mut self, wish: Wish) -> Made {
        let mut made = wish.spare.unwrap_or_default();
        let (shape, wide) = (*self.flock.shape(), self.flock.shape().width());
        let nearby = Nearby::new(wish.eye);
        let shared = wish.shared.then(|| wish.clouds.thermals(wish.eye, wide));
        let moist = |at: [f64; 2]| {
            let place = nearby.place(at, wide);
            shared
                .as_ref()
                .map_or_else(|| wish.clouds.moist(place), |read| read(place))
        };
        let Self {
            flock,
            thick,
            up,
            near,
            soft,
            rise,
            rain,
        } = self;
        let order = wish.clouds.order();
        let shade = &mut made.shade;
        let look = |air: &Billows| {
            air.thick(thick);
            air.rises(rise);
            air.rains(rain);
            air.shade(thick, wish.sun, false, shade);
            air.shade(thick, [0., 0., 1.], true, up);
        };
        ((), made.new) = flock.live(wish.seconds, &order, &wish.habit, moist, &wish.gusts, look);
        close(&shape, thick, near);
        soften(&shape, thick, soft);
        made.heights = heights(&shape, thick);
        made.higher = order.higher();
        made.cover.clear();
        made.cover.extend(covers(&shape, thick));
        let Made { texels, shade, .. } = &mut made;
        let texel = |i: usize| {
            let how = if near[i] > 0. {
                0.55 + 0.45 * (rise[i] / FASTEST).clamp(-1., 1.)
            } else {
                0.
            };
            [soft[i], shade[i].min(6e4), up[i].min(6e4), how].map(f16::from_f32)
        };
        texels.clear();
        texels.extend((0..shape.cells()).map(texel));
        made.rains.clear();
        let root = |r: &f32| (255. * (r / POURS).min(1.).sqrt()).round() as u8;
        made.rains.extend(rain.iter().map(root));
        made.rainy = made.rains.iter().any(|r| *r > 0);
        made
    }
}

/// The lowest and the highest cloud, m, with a cell more on each side.
fn heights(shape: &Shape, thick: &[f32]) -> [f64; 2] {
    let area = shape.side * shape.side;
    let some = |level: &[f32]| level.iter().any(|t| *t > 0.);
    let levels = || thick.chunks(area).map(some);
    let Some(low) = levels().position(|some| some) else {
        return [0.; 2];
    };
    let high = levels().rposition(|some| some).unwrap_or(low);
    [low.saturating_sub(1), high + 2].map(|k| shape.height(k as f64))
}
/// One where a cloud is within two cells, or a ray would have to look for it.
fn close(shape: &Shape, thick: &[f32], into: &mut Vec<f32>) {
    let (n, wrap) = (shape.side, shape.side - 1);
    let area = n * n;
    into.clear();
    into.extend(thick.iter().map(|t| f32::from(u8::from(*t > 0.))));
    let mut row = vec![0f32; shape.levels.max(n)];
    for level in into.chunks_mut(area) {
        for (step, next) in [(1, n), (n, 1)] {
            for line in 0..n {
                let at = |i: usize| line * next + i * step;
                (0..n).for_each(|i| row[i] = level[at(i)]);
                for i in 0..n {
                    let around = [n - 2, n - 1, 0, 1, 2].map(|d| row[(i + d) & wrap]);
                    level[at(i)] = around.into_iter().fold(0., f32::max);
                }
            }
        }
    }
    for column in 0..area {
        (0..shape.levels).for_each(|k| row[k] = into[k * area + column]);
        for k in 0..shape.levels {
            let around = &row[k.saturating_sub(2)..(k + 3).min(shape.levels)];
            into[k * area + column] = around.iter().fold(0., |a, b| a.max(*b));
        }
    }
}
/// How much cloud there is around each cell, two cells far. Clouds begin and end between
/// one cell and the next, so their steps would show without this.
fn soften(shape: &Shape, thick: &[f32], into: &mut Vec<f32>) {
    let (n, area) = (shape.side, shape.side * shape.side);
    into.clear();
    into.extend(thick.iter().map(|t| t.min(FULLEST)));
    let mut row = vec![0f32; n];
    let mut below = vec![0f32; area];
    for _ in 0..2 {
        for level in into.chunks_mut(area) {
            for line in level.chunks_mut(n) {
                row.copy_from_slice(line);
                for i in 0..n {
                    let sides = row[(i + n - 1) % n] + row[(i + 1) % n];
                    line[i] = 0.5 * row[i] + 0.25 * sides;
                }
            }
            for i in 0..n {
                (0..n).for_each(|j| row[j] = level[j * n + i]);
                for j in 0..n {
                    let sides = row[(j + n - 1) % n] + row[(j + 1) % n];
                    level[j * n + i] = 0.5 * row[j] + 0.25 * sides;
                }
            }
        }
        // The lowest and the highest level have nothing beyond them.
        below.copy_from_slice(&into[..area]);
        for k in 0..shape.levels {
            let above = (k + 1).min(shape.levels - 1) * area;
            for i in 0..area {
                let here = into[k * area + i];
                let after = into[above + i];
                into[k * area + i] = 0.5 * here + 0.25 * (below[i] + after);
                below[i] = here;
            }
        }
    }
}
/// How much of the sky is covered for somebody below, in a coarser map.
fn covers(shape: &Shape, thick: &[f32]) -> Vec<f32> {
    let (n, m) = (shape.side, shape.side / COARSE);
    let area = n * n;
    // Straight up, whatever the way of the sun is.
    let mut depth = vec![0f32; area];
    for (k, level) in thick.chunks(area).enumerate() {
        let high = (shape.height(k as f64 + 1.) - shape.height(k as f64)) as f32;
        depth
            .iter_mut()
            .zip(level)
            .for_each(|(sum, t)| *sum += t * high);
    }
    let mut mean = vec![0f32; m * m];
    for (i, depth) in depth.iter().enumerate() {
        mean[i / n / COARSE * m + i % n / COARSE] +=
            f32::from(u8::from(*depth > 1.)) / (COARSE * COARSE) as f32;
    }
    let reach = (AROUND / (shape.cell * COARSE as f64)).ceil() as i64;
    let mut row = vec![0f32; m];
    for (step, next) in [(1, m), (m, 1)] {
        for line in 0..m {
            let at = |i: usize| line * next + i * step;
            (0..m).for_each(|i| row[i] = mean[at(i)]);
            for i in 0..m {
                let (mut sum, mut all) = (0., 0.);
                for d in -reach..=reach {
                    let share = (reach + 1 - d.abs()) as f32;
                    sum += share * row[(i as i64 + d).rem_euclid(m as i64) as usize];
                    all += share;
                }
                mean[at(i)] = sum / all;
            }
        }
    }
    mean
}

/// As many as `Frame::deck` has.
pub(crate) const WORDS: usize = 16;

/// What engines left in the air, as `Frame` has it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Trails {
    groups: [Vec4; Wakes::MOST / GROUP],
    puffs: [[Vec4; 2]; Wakes::MOST],
}

pub(crate) struct Deck {
    shape: Shape,
    quilt: Quilt,
    store: Option<Store>,
    maker: Sender<Wish>,
    made: Receiver<Made>,
    /// Both ends of the way that the picture is on lie on the card.
    turns: Turns<Made>,
    states: [State; 2],
    /// The weather and the sun when somebody last asked for a state, and the time of the
    /// sky for which that sun was meant.
    kind: Option<Kind>,
    lit: ([f64; 3], f64),
    /// The sun of the last picture, and how fast it went by the clock of the sky.
    sun: ([f64; 3], f64),
    course: [f64; 3],
    /// What engines left behind them lately, and what of it has got as wide as a cell and
    /// waits for the next state, from the beginning of the sky.
    wakes: Wakes,
    gusts: Vec<Gust>,
    /// Time of the last picture, and that of the sky.
    seen: f64,
    clocked: f64,
    /// How the texture was mixed.
    mixed: Option<[f32; 4]>,
    mixes: Mixes,
    /// For the shaders, and for which eye.
    now: Option<([Vec4; WORDS], Location)>,
    trails: Trails,
    /// Share of the light they stop that is missing below them.
    holds: f64,
    /// Dynamic motion and reset state for temporal cloud reprojection.
    motion: reproject::CloudMotion,
    pub over: Over,
}
/// The light in the air of the box, and its rain.
struct State {
    air: Texture,
    rain: Texture,
}
/// Pre-compiled compute pipelines for blending two cloud states and their mip chain.
#[derive(Clone)]
pub(crate) struct MixPipelines {
    pipelines: [ComputePipeline; 3],
    layout: BindGroupLayout,
}

impl MixPipelines {
    pub fn new(device: &Device) -> Self {
        let module = shader(
            device,
            "Clouds of the moment",
            &[include_str!("../shaders/mix.wgsl")],
        );
        let layout = Mixes::layout(device);
        let pipelines = ["mix_cs", "soften_cs", "halve_cs"]
            .map(|entry| compute(device, &module, entry, entry, &[Some(&layout)]));
        Self { pipelines, layout }
    }
}

struct Mixes {
    /// For all cells, for the first copy with fewer of them, and for the others.
    pipelines: [ComputePipeline; 3],
    layout: BindGroupLayout,
    /// Between two states, and each copy from the one before.
    groups: Vec<BindGroup>,
    share: Buffer,
    /// To write each copy.
    copies: Vec<TextureView>,
    /// To read the clouds with all copies, and the rain.
    views: [TextureView; 2],
}

impl Deck {
    pub(crate) fn new(gpu: &Gpu, pipelines: MixPipelines) -> Self {
        Self::cut_with(gpu, Shape::default(), pipelines)
    }
    fn cut_with(gpu: &Gpu, shape: Shape, pipelines: MixPipelines) -> Self {
        let (maker, wishes) = channel::<Wish>();
        let (out, made) = channel();
        std::thread::spawn(move || {
            let mut maker = Maker::new(shape);
            for wish in wishes {
                if out.send(maker.make(wish)).is_err() {
                    return;
                }
            }
        });
        let size = [shape.side, shape.side, shape.levels].map(|n| n as u32);
        let states = ["Clouds before", "Clouds after"].map(|label| {
            let one = |format| volume(&gpu.device, label, size, format, TextureUsages::COPY_DST, 1);
            State {
                air: one(TextureFormat::Rgba16Float),
                rain: one(TextureFormat::R8Unorm),
            }
        });
        let mixes = Mixes::new(gpu, &states, size, pipelines);
        Self {
            quilt: Quilt::new(&gpu.device),
            store: None,
            shape,
            maker,
            made,
            turns: Turns::default(),
            states,
            kind: None,
            lit: ([0., 0., 1.], 0.),
            sun: ([0., 0., 1.], 0.),
            course: [0.; 3],
            wakes: Wakes::default(),
            gusts: Vec::new(),
            seen: 0.,
            clocked: 0.,
            mixed: None,
            mixes,
            now: None,
            trails: Zeroable::zeroed(),
            holds: 0.,
            motion: reproject::CloudMotion::default(),
            over: Over::default(),
        }
    }
    /// Only the atlas belongs to the eye. All local air comes with the world.
    pub fn select(&mut self, gpu: &Gpu, look: &CloudLook) -> bool {
        let seed = (look.mode == CloudMode::Store).then_some(look.world);
        if self.store.as_ref().map(|s| s.seed) == seed {
            return false;
        }
        self.wakes = Wakes::default();
        self.gusts.clear();
        self.clocked = 0.;
        self.seen = 0.;
        self.store = seed.map(|world| Store::new(&gpu.device, world));
        self.motion.reset_gen = self.motion.reset_gen.wrapping_add(1);
        true
    }

    /// Of the air with its light, and of its rain.
    pub fn views(&self) -> [TextureView; 3] {
        let [air, rain] = self.mixes.views.clone();
        [
            air,
            rain,
            self.store
                .as_ref()
                .map_or(&self.quilt.view, |s| &s.view)
                .clone(),
        ]
    }

    /// The clouds of a moment, and the sun towards `sun` in the axes of the picture.
    pub fn update(&mut self, gpu: &Gpu, s: &Skylight, sun: [f64; 3], wait: bool) {
        let clouds = &s.clouds;
        (self.now, self.over) = (None, Over::none(s.snow));
        self.holds = f64::from(s.look.shade);
        let (clock, eye) = (clouds.pattern.age(), clouds.within(s.eye));
        let sun = clouds.towards(sun);
        let from = (eye, s.eye.local[1]);
        if self.store.is_none() {
            self.quilt.follow(gpu, s, from, sun, wait);
        } else {
            self.quilt.light(clouds, sun);
        }
        self.follow(sun, clock);
        if let Some(store) = &mut self.store {
            if store.follow(gpu, s, eye) {
                self.motion.reset_gen = self.motion.reset_gen.wrapping_add(1);
            }
        } else {
            self.feel(s, clock);
        }
        let blown = !self.gusts.is_empty();
        let short = if blown { BLOWN } else { STRETCH[0] };
        let stretch = short.max(STRETCH[1] * s.pace);
        let kind = Kind::of(&clouds.order(), &s.habit);
        let now = Moment {
            clock,
            time: s.time,
            stretch,
            cloudy: clouds.cover > 0.,
            blown,
            other: self.kind.is_some_and(|asked| asked.differs(&kind)),
            relit: self.elsewhere(sun, clock),
        };
        let mut turns = std::mem::take(&mut self.turns);
        let mut studio = Sky {
            deck: self,
            gpu,
            s,
            eye,
            clock,
            kind,
        };
        turns.go(now, wait, &mut studio);
        self.turns = turns;
        self.motion.origin = clouds.within(Location::default());
        self.motion.north = clouds.north();
        self.motion.blend = [self.turns.share as f32, self.turns.left as f32];
        self.look(s, eye, clouds);
    }
    /// How fast the sun goes, as long as it does so steadily.
    fn follow(&mut self, sun: [f64; 3], clock: f64) {
        let (was, then) = std::mem::replace(&mut self.sun, (sun, clock));
        let passed = clock - then;
        if passed <= 0. {
            return;
        }
        let rate = [0, 1, 2].map(|k| (sun[k] - was[k]) / passed);
        let fast = rate.iter().map(|r| r * r).sum::<f64>().sqrt();
        self.course = if fast < TURNS { rate } else { [0.; 3] };
    }
    /// Whether the sun is not where the last state has it.
    fn elsewhere(&self, sun: [f64; 3], clock: f64) -> bool {
        let (lit, when) = self.lit;
        let near = (0..3).map(|k| lit[k] * sun[k]).sum::<f64>();
        let may = ELSEWHERE.to_radians() + TURNS * (clock - when).abs();
        self.kind.is_some() && near < may.min(3.).cos()
    }
    /// Engines blow during this picture, and what they left lives on.
    fn feel(&mut self, s: &Skylight, clock: f64) {
        // All of the time between two pictures, also when one of them came late.
        let lasts = (s.time - self.seen).clamp(0., 1.);
        let passed = clock - self.clocked;
        (self.seen, self.clocked) = (s.time, clock);
        let order = s.clouds.order();
        let around = |z: f64| order.around(&s.habit, z);
        // Nothing happens while the sky stands still.
        if passed > 0. {
            self.wakes.feel(lasts, &s.blows, around);
        }
        self.wakes.live(passed, around);
        let quilt = &self.quilt;
        self.gusts.extend(self.wakes.spent(clock).map(|mut gust| {
            let [east, north, high] = gust.blow.at;
            let [x, y] = quilt.shift([east, north], high);
            gust.blow.at = [east + x, north + y, high];
            gust
        }));
        let many = self.gusts.len().saturating_sub(WAITING);
        self.gusts.drain(..many);
    }
    /// The puffs around an eye, and the heights between which they are drops themselves.
    fn trail(
        &mut self,
        eye: [f64; 2],
        [sine, cosine]: [f64; 2],
        local: Option<&Wakes>,
    ) -> (usize, [f64; 2]) {
        let mut heights = [f64::INFINITY, 0f64];
        let mut count = 0;
        for (into, puff) in self
            .trails
            .puffs
            .iter_mut()
            .zip(local.unwrap_or(&self.wakes).puffs())
        {
            let [east, north] = [0, 1].map(|k| puff.at[k] - eye[k]);
            // Back from where `Self::describe` goes.
            let at = [
                north * sine - east * cosine,
                puff.at[2],
                east * sine + north * cosine,
            ];
            let [x, high, z] = at.map(|v| v as f32);
            let [cloud, clear] = puff.dries.map(|d| d as f32);
            let linked = f32::from(u8::from(puff.linked));
            let haze = puff.haze() as f32;
            *into = [
                Vec4::new(x, high, z, puff.wide as f32),
                Vec4::new(cloud, clear, linked, haze),
            ];
            if puff.dries[1] < -TRAIL {
                let wide = 2. * puff.wide;
                heights = [
                    heights[0].min((puff.at[2] - wide).max(0.)),
                    heights[1].max(puff.at[2] + wide),
                ];
            }
            count += 1;
        }
        let puffs = &self.trails.puffs[..count];
        for (k, group) in puffs.chunks(GROUP).enumerate() {
            // The first one of the next group is an end of the last one of this.
            let all = &puffs[k * GROUP..(k * GROUP + group.len() + 1).min(count)];
            let ends = all
                .iter()
                .fold([Vec3::INFINITY, Vec3::NEG_INFINITY], |ends, p| {
                    [ends[0].min(p[0].truncate()), ends[1].max(p[0].truncate())]
                });
            let middle = 0.5 * (ends[0] + ends[1]);
            let far = |p: &[Vec4; 2]| p[0].truncate().distance(middle) + 2.5 * p[0].w;
            self.trails.groups[k] = middle.extend(all.iter().map(far).fold(0., f32::max));
        }
        (count, heights)
    }
    fn upload(&mut self, gpu: &Gpu, made: &Made) {
        let [n, levels] = [self.shape.side, self.shape.levels].map(|n| n as u32);
        let write = |to: &Texture, what: &[u8], each: u32| {
            gpu.queue.write_texture(
                to.as_image_copy(),
                what,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(each * n),
                    rows_per_image: Some(n),
                },
                Extent3d {
                    width: n,
                    height: n,
                    depth_or_array_layers: levels,
                },
            );
        };
        let state = &self.states[1];
        write(&state.air, bytemuck::cast_slice(&made.texels), 8);
        write(&state.rain, &made.rains, 1);
        self.mixes.bind(gpu, &self.states);
        self.mixed = None;
        if made.new {
            self.motion.reset_gen = self.motion.reset_gen.wrapping_add(1);
        }
    }
    /// From where they stand to what the shaders and the light have to know.
    fn look(&mut self, s: &Skylight, eye: [f64; 2], clouds: &Clouds) {
        let shape = &{ self.shape };
        let high = s.eye.local[1];
        let [mut cover, mut depth, mut higher] = [0.; 3];
        let mut heights = [f64::INFINITY, 0f64];
        let mut rainy = false;
        let patches = self.quilt.at(eye, high, self.store.as_ref());
        for (made, share) in self.shown() {
            rainy |= made.rainy;
            cover += share * made.covers(shape, eye, &patches);
            depth += share * made.depth(shape, eye, high, &patches);
            higher += share * made.higher;
            if made.heights[1] > 0. {
                heights = [
                    heights[0].min(made.heights[0]),
                    heights[1].max(made.heights[1]),
                ];
            }
        }
        let (puffs, trail) = self.trail(
            eye,
            clouds.north(),
            s.changes
                .as_ref()
                .filter(|_| self.store.is_some())
                .map(|c| &c.wakes),
        );
        self.motion.puffs = puffs;
        self.motion.rainy = rainy;
        // Keep the actual cloud base for illumination and projection.
        // Dry plumes extend individual rays through their bounding balls.
        let mut all = [heights[0].min(trail[0]), heights[1].max(trail[1])];
        if all[1] <= 0. {
            if !self.trails.puffs[..puffs].iter().any(|p| p[1].w != 0.) {
                return;
            }
            all = [clouds.base; 2];
        }
        let [cover, depth, higher] = [cover, depth, higher].map(|all| all * self.turns.left);
        // A closed layer has single gaps, and none when higher clouds are over it.
        let cover = (cover / CLOSED).min(1.);
        let cover = cover + (1. - cover) * higher;
        // Whoever is above them has the whole sky.
        let under = if heights[1] > 0. {
            1. - ease(high, heights)
        } else {
            0.
        };
        self.over = Over {
            cover: under * cover.clamp(0., 1.),
            lit: (-self.holds * depth).exp() * (1. - higher),
            shade: 0.,
            snow: s.snow,
        };
        let [sine, cosine] = clouds.north();
        let place = eye.map(|e| (e / shape.width()).rem_euclid(1.) as f32);
        let wide = (1. / shape.width()) as f32;
        let grows = shape.grows - 1.;
        // Clouds turn over slowly while they drift. Their small shapes do, too.
        let boils = (clouds.pattern.age() / 3600.).rem_euclid(1.) as f32;
        let [low, top] = all;
        let mut all = [Vec4::ZERO; WORDS];
        all[0] = Vec4::new(place[0], place[1], wide, high as f32);
        all[1] = Vec4::new(
            clouds.cover as f32,
            sine as f32,
            cosine as f32,
            clouds.base as f32,
        );
        all[2] = Vec4::new(
            (shape.first / grows) as f32,
            (1. / shape.grows.ln()) as f32,
            shape.levels as f32,
            1.,
        );
        all[3] = Vec4::new(low as f32, top as f32, boils, s.look.shade);
        let look = &s.look;
        all[4].w = f32::from(u8::from(rainy));
        all[7] = Vec4::new(under as f32, self.over.lit as f32, s.snow as f32, 0.);
        all[8] = Vec4::new(look.dense, 1. / look.full, look.ragged, look.crisp);
        // From high up the land goes on far beyond the haze of the ground.
        let far = (f64::from(look.far) + ALOFT * high.max(0.)).min(FARTHEST);
        all[9] = Vec4::new(look.trims, far as f32, look.near_step, look.step);
        all[10] = Vec4::new(look.forward, look.back, look.leaks, look.sky);
        all[11] = Vec4::new(look.deepens, look.creases, higher as f32, look.finer);
        all[12] = Vec4::new(look.wisps, puffs as f32, 0., 0.);
        all[13..].copy_from_slice(&self.quilt.block(eye));
        if let Some(store) = self.store.as_ref() {
            // Negative scale selects the sparse map. The magnitude of the
            // seam width is unchanged while its sign flags local jets.
            let [x, y] = eye.map(|v| (v / 800.).rem_euclid(512.) as f32);
            let [i, j] = quilt::salt(store.phase);
            all[13].z += i as f32;
            all[13].w += j as f32;
            let seam = all[15].w;
            all[15] = Vec4::new(x, y, -1. / 800., if store.active() { -seam } else { seam });
        }
        self.now = Some((all, s.eye));
    }
    /// Share of the sunlight that gets past them to a place: the same as in the picture.
    pub fn lit(&self, clouds: &Clouds, at: Location) -> f64 {
        let (at, high) = (clouds.within(at), at.local[1]);
        let patches = self.quilt.at(at, high, self.store.as_ref());
        let depths = self
            .shown()
            .map(|(made, share)| share * made.depth(&self.shape, at, high, &patches));
        let depth = self.turns.left * depths.sum::<f64>();
        (-self.holds * depth).exp()
    }
    /// The same for the land around a place, as a mean. It changes slowly where the edge of
    /// a shadow goes over it, so nobody sees an exposure jump that follows it.
    pub fn lit_around(&self, clouds: &Clouds, at: Location) -> f64 {
        const WIDE: f64 = 80.;
        const RING: usize = 8;
        let ring = (0..RING).map(|k| {
            let (s, c) = (TAU * k as f64 / RING as f64).sin_cos();
            self.lit(clouds, at.translated([WIDE * s, 0., WIDE * c]))
        });
        let mean = (2. * self.lit(clouds, at) + ring.sum::<f64>()) / (RING + 2) as f64;
        // Without a state there are no clouds in the picture yet.
        self.now.map_or(1., |(all, _)| {
            opens(mean, all[7].x.into(), all[11].z.into())
        })
    }
    /// The states that are in the picture, and how much of it each is.
    fn shown(&self) -> impl Iterator<Item = (&Made, f64)> {
        let share = self.turns.share;
        let both = self.turns.ends.iter().zip([1. - share, share]);
        both.filter_map(|(end, share)| Some((&end.as_ref().filter(|_| share > 0.)?.what, share)))
    }
    /// Brings the volume to the moment that the next frame shows.
    pub fn mix(&mut self, gpu: &Gpu, cmd: &mut CommandEncoder, meter: &mut Meter) {
        // What was there before the first clouds is on the card, but not in the picture.
        let [before, after] = [0, 1].map(|end| {
            let share = [1. - self.turns.share, self.turns.share][end];
            f64::from(u8::from(self.turns.ends[end].is_some())) * share * self.turns.left
        });
        let Some((look, _)) = self.now else {
            return;
        };
        // The last two make cloud out of drops, as `deck_soft` in `deck.wgsl` does.
        let [before, after] = [before, after].map(|v| v as f32);
        let share = [before, after, look[8].w * look[8].y, 0.5 * look[9].x];
        let same = |was: [f32; 4]| was.iter().zip(share).all(|(a, b)| (a - b).abs() < 1e-3);
        if self.mixed.is_some_and(same) {
            return;
        }
        self.mixed = Some(share);
        gpu.queue
            .write_buffer(&self.mixes.share, 0, bytemuck::bytes_of(&share));
        let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Clouds of the moment"),
            timestamp_writes: meter.compute("Clouds of the moment"),
        });
        for (copy, group) in self.mixes.groups.iter().enumerate() {
            pass.set_pipeline(&self.mixes.pipelines[copy.min(2)]);
            pass.set_bind_group(0, group, &[]);
            let cells = [self.shape.side, self.shape.levels].map(|n| n >> copy);
            let [n, levels] = cells.map(|n| n.div_ceil(4) as u32);
            pass.dispatch_workgroups(n, n, levels);
        }
    }
    /// For a picture from `eye`, which a lens may have lifted out of the ground. The
    /// clouds stand in the light of `aloft`, `above` them is a clear sky and `below` the
    /// land. `all` is what comes down on level ground so high up. Rain where the eye is
    /// `dims` everything alike, 1/m, so its shafts are what is more than that.
    pub fn describe(
        &self,
        frame: &mut Frame,
        eye: Location,
        [aloft, above, all, below]: [Vec3; 4],
        dims: f64,
    ) {
        let Some((mut now, asked)) = self.now else {
            return;
        };
        let [x, y, z] = eye.relative_to(asked).map(|v| v as f32);
        let [_, sine, cosine, _] = now[1].to_array();
        // East and north, see `Site::compass`.
        let way = Vec2::new(z * sine - x * cosine, x * sine + z * cosine);
        now[0] += (way * now[0].z).extend(0.).extend(y);
        quilt::moved(&mut now[13..], way);
        // The higher clouds of a rainy day make one grey light of sun and sky.
        let higher = now[11].z;
        now[4] = (aloft * (1. - higher)).extend(now[4].w);
        now[5] = above.lerp(all * VEILED, higher).extend(dims as f32);
        now[6] = below.extend(0.);
        now[7].w = frame.deck[7].w;
        frame.deck = now;
        frame.trails = self.trails;
        let moved = Vec4::new(x, 0., z, 0.);
        let puffs = now[12].y as usize;
        let groups = frame.trails.groups.iter_mut();
        groups.for_each(|group| *group -= moved);
        let puffs = frame.trails.puffs[..puffs].iter_mut();
        puffs.for_each(|puff| puff[0] -= moved);
    }
    /// Whether there are any in the picture.
    pub fn shows(&self) -> bool {
        self.now.is_some()
    }
    /// The height of the lowest one over the land, m. That of rain is 0.
    pub fn lowest(&self) -> f64 {
        self.now.map_or(f64::INFINITY, |(all, _)| {
            let low = if all[4].w > 0. { 0. } else { all[3].x };
            let puffs = &self.trails.puffs[..all[12].y as usize];
            f64::from(
                puffs
                    .iter()
                    .filter(|p| p[1].w != 0.)
                    .fold(low, |y, p| y.min(p[0].y - 2.5 * p[0].w)),
            )
        })
    }
    /// Drift, blend, and reset signals for temporal cloud reprojection.
    pub fn motion(&self) -> reproject::CloudMotion {
        self.motion
    }
}
/// The thread and the card, for the states of a picture.
struct Sky<'a> {
    deck: &'a mut Deck,
    gpu: &'a Gpu,
    s: &'a Skylight,
    eye: [f64; 2],
    clock: f64,
    kind: Kind,
}
impl Studio<Made> for Sky<'_> {
    fn ask(&mut self, then: f64, lives: f64, spare: Option<Made>) {
        let deck = &mut *self.deck;
        // What blows while they do not live on waits for the next time.
        let some = if lives > 0. { deck.gusts.len() } else { 0 };
        let gusts = deck.gusts.drain(..some).map(|mut gust| {
            gust.after -= then - lives;
            gust
        });
        // Where it will be by then.
        let ahead = (then - self.clock).max(0.);
        let sun = [0, 1, 2].map(|k| deck.sun.0[k] + deck.course[k] * ahead);
        let long = sun.iter().map(|v| v * v).sum::<f64>().sqrt();
        let sun = sun.map(|v| v / long);
        // Sample the moisture of the home chart even after the eye
        // has left it. Moving the camera must not reseed convection.
        let clouds = self.s.clouds.clone();
        let eye = if deck.store.is_some() {
            clouds.within(Default::default())
        } else {
            self.eye
        };
        // The thread only ends with the deck.
        let _ = deck.maker.send(Wish {
            clouds,
            habit: self.s.habit,
            seconds: lives,
            eye,
            shared: deck.store.is_some(),
            sun,
            gusts: gusts.collect(),
            spare,
        });
        (deck.lit, deck.kind) = ((sun, then), Some(self.kind));
    }
    fn take(&mut self, wait: bool) -> Option<(Made, bool)> {
        let made = if wait {
            self.deck.made.recv().ok()
        } else {
            self.deck.made.try_recv().ok()
        }?;
        let new = made.new;
        Some((made, new))
    }
    fn show(&mut self, state: &Made) {
        self.deck.states.swap(0, 1);
        self.deck.upload(self.gpu, state);
    }
}
impl Made {
    /// Optical depth on the way to the sun, at a place in the pattern that shows `patches`.
    fn depth(&self, shape: &Shape, at: [f64; 2], high: f64, patches: &Patches) -> f64 {
        let area = shape.side * shape.side;
        let k = (shape.level(high) - 0.5).clamp(0., (shape.levels - 1) as f64);
        let low = (k as usize).min(shape.levels - 2);
        let some = patches.iter().filter(|(_, share)| *share > 0.);
        some.map(|(shift, share)| {
            let place = [0, 1].map(|k| (at[k] + shift[k]) / shape.cell - 0.5);
            let read = |k: usize| flat(&self.shade[k * area..][..area], shape.side, place);
            share * (read(low) + (read(low + 1) - read(low)) * (k - low as f64))
        })
        .sum()
    }
    /// Share of the sky that they cover there.
    fn covers(&self, shape: &Shape, at: [f64; 2], patches: &Patches) -> f64 {
        let coarse = shape.cell * COARSE as f64;
        let clear = patches.iter().filter(|(_, share)| *share > 0.);
        let clear = clear.map(|(shift, share)| {
            let place = [0, 1].map(|k| (at[k] + shift[k]) / coarse - 0.5);
            1. - share * flat(&self.cover, shape.side / COARSE, place)
        });
        1. - clear.product::<f64>()
    }
}
/// Between four numbers of a map that repeats itself.
fn flat(map: &[f32], n: usize, [x, y]: [f64; 2]) -> f64 {
    let at = |i: f64, j: f64| {
        let [i, j] = [i, j].map(|v| (v as i64).rem_euclid(n as i64) as usize);
        f64::from(map[j * n + i])
    };
    let (i, j) = (x.floor(), y.floor());
    let row = |j: f64| at(i, j) + (at(i + 1., j) - at(i, j)) * (x - i);
    row(j) + (row(j + 1.) - row(j)) * (y - j)
}

impl Mixes {
    fn new(gpu: &Gpu, states: &[State; 2], size: [u32; 3], compiled: MixPipelines) -> Self {
        let device = &gpu.device;
        let mixed = |label, format, copies| {
            let usage = TextureUsages::STORAGE_BINDING;
            volume(device, label, size, format, usage, copies)
        };
        let air = mixed("Clouds", TextureFormat::Rgba16Float, COPIES);
        let rain = mixed("Rain", TextureFormat::Rgba8Unorm, 1);
        let share = device.create_buffer(&BufferDescriptor {
            label: Some("Way between two states of the clouds"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let copy = |k| {
            air.create_view(&TextureViewDescriptor {
                base_mip_level: k,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let mut mixes = Self {
            pipelines: compiled.pipelines,
            layout: compiled.layout,
            groups: Vec::new(),
            share,
            copies: (0..COPIES).map(copy).collect(),
            views: [air, rain].map(|t| t.create_view(&Default::default())),
        };
        mixes.bind(gpu, states);
        mixes
    }
    fn layout(device: &Device) -> BindGroupLayout {
        let entry = |binding, ty| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let state = BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: false },
            view_dimension: TextureViewDimension::D3,
            multisampled: false,
        };
        let mixed = |format| BindingType::StorageTexture {
            access: StorageTextureAccess::WriteOnly,
            format,
            view_dimension: TextureViewDimension::D3,
        };
        device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Clouds of the moment"),
            entries: &[
                entry(
                    0,
                    BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(1, state),
                entry(2, state),
                entry(3, mixed(TextureFormat::Rgba16Float)),
                entry(4, state),
                entry(5, state),
                entry(6, mixed(TextureFormat::Rgba8Unorm)),
            ],
        })
    }
    fn bind(&mut self, gpu: &Gpu, states: &[State; 2]) {
        let layout = &self.layout;
        let view = |t: &Texture| t.create_view(&Default::default());
        let states = states.each_ref().map(|s| [view(&s.air), view(&s.rain)]);
        let rains = states.each_ref().map(|s| &s[1]);
        // The rain has no copies, and only the first of these reads and writes it.
        let group = |[before, after]: [&TextureView; 2], to: &TextureView| {
            crate::gpu::group(
                &gpu.device,
                layout,
                &[
                    self.share.as_entire_binding(),
                    BindingResource::TextureView(before),
                    BindingResource::TextureView(after),
                    BindingResource::TextureView(to),
                    BindingResource::TextureView(rains[0]),
                    BindingResource::TextureView(rains[1]),
                    BindingResource::TextureView(&self.views[1]),
                ],
            )
        };
        let all = group(states.each_ref().map(|s| &s[0]), &self.copies[0]);
        let halves = self.copies.windows(2).map(|w| group([&w[0]; 2], &w[1]));
        self.groups = std::iter::once(all).chain(halves).collect();
    }
}

fn volume(
    device: &Device,
    label: &str,
    size: [u32; 3],
    format: TextureFormat,
    usage: TextureUsages,
    copies: u32,
) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: size[2],
        },
        mip_level_count: copies,
        sample_count: 1,
        dimension: TextureDimension::D3,
        format,
        usage: usage | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}
/// The picture of the clouds, half as fine as the others. They are soft.
pub(crate) fn picture(device: &Device, size: [u32; 2]) -> (Texture, TextureView) {
    let tex = crate::gpu::texture(
        device,
        "Clouds in the picture",
        size.map(|s| s.div_ceil(2)),
        crate::gpu::HDR,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC,
    );
    let view = tex.create_view(&Default::default());
    (tex, view)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_lens_below_the_layer_shares_the_ground_sky() {
        let layer = Some([1000., 1400.]);
        let land = glam::Vec4::ZERO;
        assert_eq!(super::shared_sky(layer, 30., false, land), 1.);
        assert_eq!(super::shared_sky(layer, 1200., false, land), 0.5);
        assert_eq!(super::shared_sky(layer, 1600., false, land), 0.);
        assert_eq!(super::shared_sky(None, 0., false, land), 0.);
        assert_eq!(super::shared_sky(None, 0., true, land), 1.);
        assert_eq!(super::shared_sky(None, 0., true, 9000. * glam::Vec4::Y), 0.);
    }
    use super::*;

    const SHAPE: Shape = Shape {
        side: 32,
        levels: 16,
        cell: 100.,
        first: 100.,
        grows: 1.02,
    };

    /// Above rain clouds the sun shines, though they let nothing through to the land.
    #[test]
    fn whoever_is_above_the_rain_has_the_whole_sun() {
        assert!(opens(1., 1., 1.) == 0. && opens(1., 0., 1.) == 1. && opens(0., 0., 0.) == 1.);
        assert!((opens(0.5, 1., 0.) - 0.5).abs() < 1e-12);
    }
    #[test]
    fn a_ray_hears_of_a_cloud_before_it_is_there() {
        let mut thick = vec![0f32; SHAPE.cells()];
        thick[SHAPE.index([0, 31, 8])] = 0.05;
        let mut near = Vec::new();
        close(&SHAPE, &thick, &mut near);
        for (at, there) in [
            ([0, 31, 8], true),
            ([30, 1, 10], true),
            ([2, 29, 6], true),
            ([3, 31, 8], false),
            ([0, 31, 11], false),
        ] {
            assert_eq!(near[SHAPE.index(at)] > 0., there, "{at:?}");
        }
        let [low, high] = heights(&SHAPE, &thick);
        assert!(low < SHAPE.height(8.) && high > SHAPE.height(9.));
        assert_eq!(heights(&SHAPE, &vec![0.; SHAPE.cells()]), [0.; 2]);
    }

    /// A cloud that begins between two cells does so over some of them in the picture, and
    /// also where the box ends and begins again.
    #[test]
    fn the_steps_of_cells_do_not_show() {
        let inside = |[i, j, k]: [usize; 3]| !(6..28).contains(&i) && j < 9 && (5..11).contains(&k);
        let all = || {
            let levels = (0..SHAPE.levels).flat_map(|k| (0..32).map(move |j| (j, k)));
            levels.flat_map(|(j, k)| (0..32).map(move |i| [i, j, k]))
        };
        let mut thick = vec![0f32; SHAPE.cells()];
        for at in all().filter(|at| inside(*at)) {
            thick[SHAPE.index(at)] = 2. * FULLEST;
        }
        let mut soft = Vec::new();
        soften(&SHAPE, &thick, &mut soft);
        let read = |[i, j, k]: [usize; 3]| soft[SHAPE.index([i % 32, j % 32, k])] / FULLEST;
        for [i, j, k] in all().filter(|at| at[2] + 1 < SHAPE.levels) {
            for next in [[i + 1, j, k], [i, j + 1, k], [i, j, k + 1]] {
                let step = (read([i, j, k]) - read(next)).abs();
                assert!(step < 0.4, "{step} from {i} {j} {k}");
            }
        }
        assert!(read([1, 4, 8]) > 0.99 && read([16, 20, 8]) == 0.);
        let count = all().filter(|at| inside(*at)).count() as f32;
        let sum = soft.iter().sum::<f32>() / FULLEST;
        assert!((sum / count - 1.).abs() < 1e-3, "{sum} of {count}");
    }

    #[test]
    fn half_a_sky_is_half_covered_far_from_the_edge() {
        let wide = Shape { side: 128, ..SHAPE };
        let thick: Vec<f32> = (0..wide.cells())
            .map(|i| if i % 128 < 64 { 0.01 } else { 0. })
            .collect();
        let cover = covers(&wide, &thick);
        let read = |x: f64| flat(&cover, 32, [x, 7.3]);
        assert!(read(7.5) > 0.95 && read(23.5) < 0.05);
        assert!((read(15.5) - 0.5).abs() < 0.05);
        let mean = cover.iter().sum::<f32>() / 1024.;
        assert!((mean - 0.5).abs() < 1e-3);
    }
}
