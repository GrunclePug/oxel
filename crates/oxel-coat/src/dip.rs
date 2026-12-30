//! What a thing takes along from where it dips in, and what it leaves there.
use crate::{
    coat::{Coat, DEEPER, DRAG, Motion},
    surface::{GROUP, Surface, TEXELS, chance},
    touch::{joined, keeps, later, velocity},
};
use oxel_matter::coating::{ALL, Base, POWDER, STUFFS, Stock, Stuff, film};
use oxel_systems::math::{Vec3, add, cross, dot, norm, rotate, scale, sub};
use rayon::prelude::*;

/// A thing turns by no more than this between two looks, so that no part of it gets
/// through the ground unseen, rad.
const ARC: f64 = 0.5;
/// Looks in one step at most.
const LOOKS: f64 = 10.;
/// What rests looks this often, s.
const RESTS: f64 = 0.25;
/// Ground that comes along is at most this thick, m, and at least that.
const BITES: [f32; 2] = [0.01, 0.001];
/// Share of the thickest layer that a plate drawn out of a paste could carry, of what it
/// does carry. Measured layers are much thinner than what would hold (Maillard, Boujlel and
/// Coussot 2016). A tenth is an estimate. Moderately soiled vehicles bring 23 to 45 kg of
/// dry soil along (ERDC-CERL TN-08-1, 2008).
const CARRIES: f32 = 0.1;
/// A texel that slides over the ground meets as much new ground as its own on this way, m.
const SLIDES: f64 = 0.1;
/// Shear stress in Pa beyond which water wears fines off, and what it takes in kg/m²s for
/// each time that it is exceeded (Partheniades 1965, whose muds have 0.1 to 5 and around
/// a thousandth).
const WEARS: [f32; 2] = [1., 1e-3];
/// Rate in kg/m²/s over an exposed layer of a single mineral.
/// For loose grains use the pick-up law in J. Hydraul. Eng. 145 (2019),
/// eq. 1, and the same high-stress reduction as the stream bed. The
/// grain diameters here are those on the coat. Gravel is an extrapolation.
/// Dirt and clay have cohesive thresholds, as in the stream model.
#[inline]
fn erosion(stress: f32, kind: Stuff) -> f32 {
    let [clay, takes] = WEARS;
    match kind {
        Stuff::Gravel | Stuff::Sand => {
            let d = kind.grain();
            let submerged = (kind.density() / Stuff::Water.density() - 1.)
                * oxel_systems::STANDARD_GRAVITY as f32;
            let size = d * (submerged / 1e-12).cbrt();
            let shields = stress / (Stuff::Water.density() * submerged * d);
            let over = (shields / 0.05 - 1.).max(0.);
            let rate = 0.00033 * kind.density() * (submerged * d).sqrt() * size.powf(0.3);
            rate * over * over.sqrt() / shields.max(1.)
        }
        Stuff::Ice => 0.,
        Stuff::Dirt => takes * (stress / 0.25 - 1.).max(0.),
        Stuff::Soot => 0.25 * takes * (stress / clay - 1.).max(0.),
        _ => takes * (stress / clay - 1.).max(0.),
    }
}

/// Water that soaks into what lies under water, kg/m²s.
const SOAKS: f32 = 0.5;
/// Side of the squares in which a thing first looks for the ground below, m, and how many of
/// them lie along its longest side at most.
const SQUARE: f64 = 0.5;
const SQUARES: u8 = 10;

/// Where a place is: how far the surface of the ground with its snow, and that of the
/// water, lie above it, m. In the air both are below zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Under {
    pub ground: f64,
    pub water: f64,
    /// How the water flows, m/s, and the gravel, sand, dirt and mud in each kg of it, kg.
    pub flow: Vec3,
    pub murk: [f64; 4],
}
/// Whatever a thing can dip into. Places are in the axes that the thing moves in.
pub trait Bed {
    /// Nothing where nobody knows the ground.
    fn under(&self, at: Vec3) -> Option<Under>;
    /// For piecewise constant beds, horizontal cell size and the position
    /// of the origin within its cell. A dip may sample a whole cell once.
    fn grid(&self) -> Option<(f64, [f64; 2])> {
        None
    }
    /// Same as [`Self::under`], plus whether the surface holds neither loose soil, snow nor water.
    fn bare_under(&self, at: Vec3) -> Option<(Under, bool)> {
        self.under(at).map(|u| (u, false))
    }
    /// What lies on a m² there down to so many m below the surface, and its warmth in °C.
    /// Thinner than asked for where something firm lies under it.
    fn top(&self, at: Vec3, deep: f32) -> (Stock, f32);
    /// Take kg by [`Stuff`] out of the ground there, or water with its fines where the place
    /// is not in the ground. Returns what came.
    fn take(&mut self, at: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS];
    /// Lay kg down there that come with this velocity.
    fn give(&mut self, at: Vec3, velocity: Vec3, kg: [f64; STUFFS]);
}

/// What changed sides, kg by [`Stuff`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dipped {
    pub took: [f64; STUFFS],
    pub gave: [f64; STUFFS],
}

/// Which texels of a tile are in the ground and in water, one bit each, and how deep in the
/// ground it has been, m.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Dip {
    pub(crate) ground: u64,
    pub(crate) water: u64,
    deep: f32,
}

/// Let a thing trade matter with what it dips into over `dt` seconds.
///
/// Whatever the thing is, all of it that reaches below the surface is in contact. Where a
/// texel comes out of the ground or slides over it, what lies between the two parts at its
/// weakest place. Where one comes out of water a film stays on it, and what is under water
/// soaks and wears off.
pub fn dip(coat: &mut Coat, motion: &Motion, bed: &mut impl Bed, dt: f64) -> Dipped {
    let mut books = Dipped::default();
    coat.clear_dip_stats();
    let surface = coat.surface().clone();
    if dt <= 0. {
        return books;
    }
    let speed = norm(motion.velocity) + norm(motion.spin) * surface.reach;
    let shifted = coat
        .dipped_at
        .map_or(0., |(was_at, _, _)| norm(sub(motion.at, was_at)));
    if coat.dipped_at.is_some() {
        coat.dipped_drift += speed * dt;
        coat.dipped_age += dt;
    }
    if shifted < 0.25 * surface.pitch && !coat.wakes(motion, dt, RESTS) {
        return books;
    }
    // If the body barely moved since the last full scan, has not aged past the periodic full
    // check (catching flooding at one end of a long stationary hull), and the ground/water
    // surface under its middle did not move either, skip rescanning all tiles.
    if let Some((_, was_turn, was_under)) = coat.dipped_at {
        let dot_q = (0..4)
            .map(|k| motion.turn[k] * was_turn[k])
            .sum::<f64>()
            .abs()
            .min(1.);
        let turned = 2. * (1. - dot_q * dot_q).max(0.).sqrt() * surface.reach;
        let sliding = coat.any_ground && speed >= 0.01;
        if !sliding
            && coat.dipped_age < 2.
            && shifted.max(coat.dipped_drift) + turned < 0.25 * surface.pitch
        {
            let now = bed.under(motion.at);
            let levels = now.map_or([f64::NEG_INFINITY; 2], |u| {
                [motion.at[1] + u.ground, motion.at[1] + u.water]
            });
            let same = (0..2).all(|k| {
                (levels[k] == was_under[k])
                    || (levels[k] - was_under[k]).abs() < 0.25 * surface.pitch
            });
            let washes = coat.any_water
                && coat
                    .dips
                    .iter()
                    .enumerate()
                    .any(|(p, d)| d.water != 0 && coat.washable(p) & d.water != 0);
            if same && !washes {
                return books;
            }
        }
    }
    let mut floor = std::mem::take(&mut coat.floor);
    let end = later(motion, dt);
    let lowest = floor.look_swept(&surface, motion, &end, bed);
    let clear = lowest - f64::from(BITES[0]) > floor.max_ceiling;
    if (clear || (floor.all_bare && coat.is_empty())) && !coat.any_ground && !coat.any_water {
        let levels = bed.under(end.at).map_or([f64::NEG_INFINITY; 2], |u| {
            [end.at[1] + u.ground, end.at[1] + u.water]
        });
        coat.dipped_at = Some((end.at, end.turn, levels));
        coat.dipped_drift = 0.;
        coat.dipped_age = 0.;
        coat.floor = floor;
        return books;
    }
    coat.dips.resize(surface.tiles(), Dip::default());
    let mut dipped = std::mem::take(&mut coat.dipped);
    dipped.resize(surface.groups.len(), false);
    let looks = (norm(motion.spin) * dt / ARC).ceil().clamp(1., LOOKS);
    let span = dt / looks;
    let mut touched = 0usize;
    let mut nearby = std::mem::take(&mut floor.nearby);
    let mut crossings = std::mem::take(&mut floor.crossings);
    let mut state_cache: Option<(Stock, f32, oxel_matter::coating::State)> = None;
    for look in 0..looks as usize {
        let now = later(motion, span * (look as f64 + 0.5));
        let rot = basis(now.turn);
        let soaked = if look == 0 {
            (coat.dipped_age - dt).max(0.) as f32
        } else {
            0.
        };
        let mut hand = Hand {
            tick: coat.count(),
            coat: &mut *coat,
            surface: &surface,
            motion: now,
            // A stationary object samples the water less often. Count the
            // whole exposure on spots still immersed at the next look.
            soaked,
            rot,
            span,
            books: &mut books,
            touched: &mut touched,
            state_cache: &mut state_cache,
        };
        // Cull whole groups before scanning individual tiles. Keep the previous
        // contacts even when they are clear now, so they can leave the bed.
        nearby.clear();
        for (g, group) in surface.groups.iter().enumerate() {
            let (middle, reach) = group.ball;
            if dipped[g] || floor.near(hand.place(middle), f64::from(reach)) {
                nearby.push(g);
            }
        }
        // Only the masks are independent. Exchange matter with the finite
        // bed in the same order, including on a shore.
        let parallel = floor.grid.is_some() && nearby.len() * GROUP >= 384;
        if parallel {
            crossings.resize(nearby.len() * GROUP, None);
            crossings
                .par_chunks_mut(GROUP)
                .with_min_len(64 / GROUP)
                .zip(&nearby)
                .for_each(|(slots, &g)| {
                    let tiles = &surface.order[surface.groups[g].tiles.clone()];
                    for (slot, &place) in slots.iter_mut().zip(tiles) {
                        let mut missing = false;
                        let hit = hand.scan(place as usize, &floor, |at| {
                            let Some(column) = floor.column(at) else {
                                missing = true;
                                return None;
                            };
                            column.as_ref().map(|u| [u.ground - at[1], u.water - at[1]])
                        });
                        *slot = (!missing).then_some(hit);
                    }
                });
        }
        for (n, &g) in nearby.iter().enumerate() {
            let group = &surface.groups[g];
            let dips = &mut dipped[g];
            *dips = false;
            for (i, &place) in surface.order[group.tiles.clone()].iter().enumerate() {
                let place = place as usize;
                let hit = if parallel {
                    crossings[n * GROUP + i]
                } else {
                    None
                };
                let hit = hit.unwrap_or_else(|| {
                    hand.scan(place, &floor, |at| {
                        floor.under(at, bed).map(|u| [u.ground, u.water])
                    })
                });
                *dips |= hand.exchange(place, hit, &floor, bed);
            }
        }
    }
    let levels = bed.under(end.at).map_or([f64::NEG_INFINITY; 2], |u| {
        [end.at[1] + u.ground, end.at[1] + u.water]
    });
    let (mut any_ground, mut any_water) = (false, false);
    for (group, &dips) in surface.groups.iter().zip(&dipped) {
        if !dips {
            continue;
        }
        for &place in &surface.order[group.tiles.clone()] {
            let d = coat.dips[place as usize];
            any_ground |= d.ground != 0;
            any_water |= d.water != 0;
        }
    }
    coat.dipped_at = Some((end.at, end.turn, levels));
    coat.dipped_drift = 0.;
    coat.dipped_age = 0.;
    coat.any_ground = any_ground;
    coat.any_water = any_water;
    coat.add_dipped_texels(touched);
    floor.nearby = nearby;
    floor.crossings = crossings;
    (coat.floor, coat.dipped) = (floor, dipped);
    books
}

/// How high the ground and the water reach below a thing, square by square, so that most of
/// it need not ask.
#[derive(Clone, Debug, Default)]
pub(crate) struct Floor {
    low: [f64; 2],
    side: f64,
    count: [usize; 2],
    tops: Vec<f64>,
    ceilings: Vec<f64>,
    max_ceiling: f64,
    all_bare: bool,
    grid: Option<Grid>,
    columns: Vec<Option<Under>>,
    nearby: Vec<usize>,
    crossings: Vec<Option<Crossing>>,
}

/// Exact water and ground elevations on the finest horizontal grid under
/// the body. Coordinates stay local even at distant world addresses.
#[derive(Clone, Copy, Debug)]
struct Grid {
    side: f64,
    low: [f64; 2],
    count: [usize; 2],
}
impl Floor {
    /// Sample ground and water ceilings once over the full swept footprint of the step.
    /// Returns the lowest world Y reached by the object's bounding box during the step.
    fn look_swept(
        &mut self,
        surface: &Surface,
        start: &Motion,
        end: &Motion,
        bed: &impl Bed,
    ) -> f64 {
        let half: Vec3 = std::array::from_fn(|k| 0.5 * f64::from(surface.high[k] - surface.low[k]));
        let center: Vec3 =
            std::array::from_fn(|k| 0.5 * f64::from(surface.high[k] + surface.low[k]));
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let mut mid_y = 0.;
        let mut lowest = f64::INFINITY;
        for m in [start, end] {
            let middle = add(m.at, rotate(m.turn, center));
            mid_y += 0.5 * middle[1];
            let mut wide = [0.; 3];
            for k in 0..3 {
                let mut side = [0.; 3];
                side[k] = half[k];
                let side = rotate(m.turn, side);
                wide = std::array::from_fn(|n| wide[n] + side[n].abs());
            }
            lowest = lowest.min(middle[1] - wide[1]);
            for (n, k) in [(0, 0), (1, 2)] {
                lo[n] = lo[n].min(middle[k] - wide[k]);
                hi[n] = hi[n].max(middle[k] + wide[k]);
            }
        }
        let span = (hi[0] - lo[0]).max(hi[1] - lo[1]);
        self.side = SQUARE.max(span / f64::from(SQUARES));
        self.low = lo;
        self.count = [0, 1].map(|n| ((hi[n] - lo[n]) / self.side) as usize + 1);
        self.tops.clear();
        let mut all_bare = true;
        self.columns.clear();
        self.grid = bed.grid().and_then(|(side, offset)| {
            let start = [0, 1].map(|k| ((lo[k] + offset[k]) / side).floor() * side - offset[k]);
            let count = [0, 1].map(|k| ((hi[k] - start[k]) / side).floor() as usize + 1);
            // Keep the scratch bounded on very large objects.
            (count[0].saturating_mul(count[1]) <= 8192).then_some(Grid {
                side,
                low: start,
                count,
            })
        });
        // Coarse samples can miss a narrow stream, including when a
        // very fine grid will not fit. Fall back to exact spot queries.
        let Some(grid) = self.grid else {
            self.max_ceiling = f64::INFINITY;
            self.all_bare = false;
            self.ceilings.clear();
            self.ceilings
                .resize(self.count[0] * self.count[1], f64::INFINITY);
            return lowest;
        };
        self.tops
            .resize(self.count[0] * self.count[1], f64::NEG_INFINITY);
        for z in 0..grid.count[1] {
            for x in 0..grid.count[0] {
                let [x, z] =
                    [(x, 0), (z, 1)].map(|(n, k)| grid.low[k] + (n as f64 + 0.5) * grid.side);
                let sample = bed.bare_under([x, mid_y, z]);
                self.columns.push(sample.map(|(mut u, _)| {
                    u.ground += mid_y;
                    u.water += mid_y;
                    u
                }));
                if let Some((u, bare)) = sample {
                    all_bare &= bare && u.water.is_infinite();
                    let cell = self.index([x, mid_y, z]);
                    self.tops[cell] = self.tops[cell].max(mid_y + u.ground.max(u.water));
                }
            }
        }
        self.all_bare = all_bare;
        // Local ceiling over each 3x3 cell neighborhood plus sub-cell bump allowance.
        let [nx, nz] = self.count;
        self.ceilings.clear();
        self.ceilings.reserve(self.tops.len());
        let bump = 0.5 * f64::from(BITES[0]);
        let mut max_ceiling = f64::NEG_INFINITY;
        for z in 0..nz {
            for x in 0..nx {
                let mut max_top = f64::NEG_INFINITY;
                for dz in -1isize..=1 {
                    let zz = (z as isize + dz).clamp(0, nz as isize - 1) as usize;
                    for dx in -1isize..=1 {
                        let xx = (x as isize + dx).clamp(0, nx as isize - 1) as usize;
                        let v = self.tops[zz * nx + xx];
                        if v.is_finite() {
                            max_top = max_top.max(v);
                        }
                    }
                }
                let c = max_top + bump;
                max_ceiling = max_ceiling.max(c);
                self.ceilings.push(c);
            }
        }
        self.max_ceiling = max_ceiling;
        lowest
    }
    #[inline]
    fn index(&self, at: Vec3) -> usize {
        let [x, z] = [0, 1]
            .map(|n| (((at[2 * n] - self.low[n]) / self.side) as usize).min(self.count[n] - 1));
        z * self.count[0] + x
    }
    #[inline]
    fn under(&self, at: Vec3, bed: &impl Bed) -> Option<Under> {
        if let Some(column) = self.column(at) {
            column.map(|mut u| {
                u.ground -= at[1];
                u.water -= at[1];
                u
            })
        } else {
            bed.under(at)
        }
    }
    /// An empty column inside the grid still counts as a cache hit.
    #[inline]
    fn column(&self, at: Vec3) -> Option<&Option<Under>> {
        let g = self.grid?;
        let [x, z] = [0, 1].map(|n| (at[2 * n] - g.low[n]) / g.side);
        if x < 0. || z < 0. || x >= g.count[0] as f64 || z >= g.count[1] as f64 {
            return None;
        }
        Some(&self.columns[z as usize * g.count[0] + x as usize])
    }
    /// Every cached column touched by this piece must contain its entire
    /// height between the bed and the free surface. A bank or missing cell
    /// forces exact tests, including the mud that can reach the bed first.
    fn surrounds(&self, at: Vec3, reach: Vec3, relief: f64) -> bool {
        let Some(g) = self.grid else { return false };
        let [x, z] = [0, 1].map(|n| {
            let middle = at[2 * n] - g.low[n];
            [
                (middle - reach[2 * n]) / g.side,
                (middle + reach[2 * n]) / g.side,
            ]
        });
        if x[0] < 0. || z[0] < 0. || x[1] >= g.count[0] as f64 || z[1] >= g.count[1] as f64 {
            return false;
        }
        let (low, high) = (at[1] - reach[1] - relief, at[1] + reach[1]);
        for j in z[0] as usize..=z[1] as usize {
            let start = j * g.count[0];
            for u in &self.columns[start + x[0] as usize..=start + x[1] as usize] {
                if !u.is_some_and(|u| u.ground < low && high < u.water) {
                    return false;
                }
            }
        }
        true
    }
    /// Whether a sphere at `at` with radius `reach` may reach the ground or water.
    #[inline]
    fn near(&self, at: Vec3, reach: f64) -> bool {
        let ceiling = self.ceilings[self.index(at)];
        at[1] - reach - f64::from(BITES[0]) < ceiling
    }
}

/// Rotation matrix rows for fast point and normal transforms during a sub-look.
fn basis(turn: [f64; 4]) -> [Vec3; 3] {
    let x = rotate(turn, [1., 0., 0.]);
    let y = rotate(turn, [0., 1., 0.]);
    let z = rotate(turn, [0., 0., 1.]);
    [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]]
}

const QUARTERS: [u64; 4] = [
    0x0000_0000_0F0F_0F0F,
    0x0000_0000_F0F0_F0F0,
    0x0F0F_0F0F_0000_0000,
    0xF0F0_F0F0_0000_0000,
];

#[derive(Clone, Copy, Debug, Default)]
struct Crossing {
    new: Dip,
    parts: u64,
    depth: [f32; 4],
    touched: u8,
}

/// One look of one thing.
struct Hand<'a> {
    tick: u32,
    coat: &'a mut Coat,
    surface: &'a Surface,
    motion: Motion,
    soaked: f32,
    rot: [Vec3; 3],
    span: f64,
    books: &'a mut Dipped,
    touched: &'a mut usize,
    state_cache: &'a mut Option<(Stock, f32, oxel_matter::coating::State)>,
}
impl Hand<'_> {
    #[inline]
    fn place(&self, at: [f32; 3]) -> Vec3 {
        let p = at.map(f64::from);
        [
            self.motion.at[0] + dot(self.rot[0], p),
            self.motion.at[1] + dot(self.rot[1], p),
            self.motion.at[2] + dot(self.rot[2], p),
        ]
    }
    #[inline]
    fn up_component(&self, v: [f32; 3]) -> f64 {
        dot(self.rot[1], v.map(f64::from))
    }
    /// The intersection of the bounding sphere and the rotated box
    /// gives a tighter range of elevations for a horizontal panel.
    #[inline]
    fn extent(&self, half: [f32; 3], radius: f32) -> Vec3 {
        let half = half.map(f64::from);
        self.rot
            .map(|row| dot(row.map(f64::abs), half).min(f64::from(radius)) + 1e-6)
    }
    /// Identify the wet spots and those leaving the ground without
    /// drawing any stock. In particular, a fully immersed tile does
    /// not repeatedly ask each of its spots for the water level.
    fn scan(
        &self,
        place: usize,
        floor: &Floor,
        mut under: impl FnMut(Vec3) -> Option<[f64; 2]>,
    ) -> Crossing {
        let mut hit = Crossing::default();
        let (middle, reach) = self.surface.balls[place];
        let was = self.coat.dips[place];
        let middle = self.place(middle);
        if (was.ground | was.water) == 0 && !floor.near(middle, f64::from(reach)) {
            return hit;
        }
        let exposed = self.surface.fronts[place].exposed;
        if exposed == 0 {
            return hit;
        }
        let film = self.coat.relief(place);
        let bounds = &self.surface.extents[place];
        let wide = self.extent(bounds[0], reach);
        if was.ground == 0 && !floor.near(middle, wide[1] + film) {
            return hit;
        }
        if was.water == exposed && floor.surrounds(middle, wide, film) {
            hit.new.water = exposed;
            return hit;
        }
        for (quarter, &mask) in QUARTERS.iter().enumerate() {
            let (q_mid, q_reach) = self.surface.quarter_balls[place * 4 + quarter];
            let mut cells = exposed & mask;
            if q_reach < 0. || cells == 0 {
                continue;
            }
            let at = self.place(q_mid);
            let wide = self.extent(bounds[quarter + 1], q_reach);
            if was.ground & cells == 0 && !floor.near(at, wide[1] + film) {
                continue;
            }
            if was.water & cells == cells && floor.surrounds(at, wide, film) {
                hit.new.water |= cells;
                continue;
            }
            hit.touched += cells.count_ones() as u8;
            while cells != 0 {
                let i = cells.trailing_zeros() as usize;
                cells &= cells - 1;
                let spot = place * TEXELS + i;
                let here = self.surface.spots[spot];
                let at = self.place(here.at);
                let Some([height, water]) = under(at) else {
                    continue;
                };
                let bit = 1u64 << i;
                let ground = if height + film > 0. {
                    let faces = -self.up_component(here.out);
                    height + f64::from(self.coat.deep(spot as u32)) * faces.max(0.)
                } else {
                    height
                };
                if ground > 0. {
                    hit.new.ground |= bit;
                    hit.new.deep = hit.new.deep.max(ground as f32);
                    if was.ground & bit != 0 {
                        let slides = norm(velocity(&self.motion, at)) * self.span / SLIDES;
                        let dice = chance([self.tick, spot as u32, 50, 0]);
                        if f64::from(dice) < 1. - (-slides).exp() {
                            hit.parts |= bit;
                        }
                    }
                } else {
                    hit.parts |= was.ground & bit;
                    if water > 0. {
                        hit.new.water |= bit;
                    }
                }
            }
            hit.depth[quarter] = hit.new.deep.max(was.deep);
        }
        if hit.new.ground != 0 {
            hit.new.deep = hit.new.deep.max(was.deep);
        }
        hit
    }

    fn exchange(&mut self, place: usize, hit: Crossing, floor: &Floor, bed: &mut impl Bed) -> bool {
        *self.touched += usize::from(hit.touched);
        let was = self.coat.dips[place];
        let first = place * TEXELS;
        let new = hit.new;
        let enters = new.water & !was.water;
        if enters | hit.parts != 0 {
            for (q, &mask) in QUARTERS.iter().enumerate() {
                // Debit the water here while it can still supply the film.
                // On a lateral exit the next sample may be on dry land.
                let mut cells = enters & mask;
                while cells != 0 {
                    let spot = first + cells.trailing_zeros() as usize;
                    cells &= cells - 1;
                    let at = self.place(self.surface.spots[spot].at);
                    if let Some(under) = floor.under(at, bed) {
                        self.wet(spot, at, under, bed);
                    }
                }
                let parts = hit.parts & mask;
                if parts == 0 {
                    continue;
                }
                // Four by four texels ask the ground together.
                let end = first + (TEXELS - 1) - parts.leading_zeros() as usize;
                let mut at = self.place(self.surface.spots[end].at);
                if let Some(under) = floor.under(at, bed) {
                    at[1] = at[1] + under.ground.min(0.) - f64::from(BITES[1]);
                    let texels =
                        std::array::from_fn(|k| q / 2 * 32 + q % 2 * 4 + k / 4 * 8 + k % 4);
                    self.part(first, &texels, parts, at, hit.depth[q], bed);
                }
            }
        }
        let wash = new.water & self.coat.washable(place);
        if wash != 0 {
            let wet = first + wash.trailing_zeros() as usize;
            let at = self.place(self.surface.spots[wet].at);
            self.drown(place, wash, at, floor, bed);
        }
        self.coat.dips[place] = new;
        new.ground | new.water != 0
    }

    /// Share out what lies between texels and the ground that they leave.
    fn part(
        &mut self,
        first: usize,
        texels: &[usize; 16],
        which: u64,
        at: Vec3,
        deep: f32,
        bed: &mut impl Bed,
    ) {
        let unit = self.surface.unit();
        let bites = deep.clamp(BITES[1], BITES[0]);
        let (ground, celsius) = bed.top(at, bites);
        if ground.mass() <= 0. && self.coat.is_tile_bare(first / TEXELS) {
            return;
        }
        // Under a thin layer lies something firm, and it holds on to it as rubber does.
        let firm = ground.soil + ground.snow < 0.5 * bites;
        let packs = packing(&ground);
        let alone = if let Some((prev_g, prev_c, prev_s)) = *self.state_cache
            && prev_g == ground
            && prev_c == celsius
        {
            prev_s
        } else {
            let s = ground.state(self.coat.base(), self.coat.habits(), celsius);
            *self.state_cache = Some((ground, celsius, s));
            s
        };
        let gravity = norm(self.motion.pull) as f32;
        // Once it is off the ground, what turns pulls at all that it took.
        let (spin, arm) = (self.motion.spin, sub(at, self.motion.at));
        let swirl = cross(cross(spin, arm), spin);
        let pulls = add(self.motion.pull, swirl);
        let pull = norm(pulls) as f32;
        let holds = alone.stays / (alone.mass / alone.deep.max(1e-6) * pull).max(1.);
        let layer = (CARRIES * holds).clamp(BITES[1], bites);
        // Steps that each texel wants, and gives where it is below zero.
        let mut wants = [[0i64; STUFFS]; 16];
        let mut due = [[0u64; STUFFS]; 2];
        for (want, i) in wants.iter_mut().zip(texels) {
            if which >> i & 1 == 0 {
                continue;
            }
            let spot = first + i;
            let area = self.surface.spots[spot].area;
            let uneven = self.surface.uneven[spot];
            let own = self.coat.stock(spot as u32);
            // Firm ground gives all that lies loose on it. Out of soft ground comes a layer
            // that is no thicker for what the thing brought along.
            let layer = layer * uneven * uneven;
            let thick = self.coat.deep(spot as u32);
            let part = if firm {
                1.
            } else {
                (layer - thick).max(0.) / bites
            };
            let part = ground.scaled(part);
            let both = joined(&own, &part);
            if both.mass() <= 0. {
                continue;
            }
            let state = |base| both.state(base, self.coat.habits(), celsius);
            let base = self.surface.base_at(spot, *self.coat.base());
            let here = state(&base);
            // Weight holds on to what lies on the ground.
            let weighs = here.mass * gravity;
            let other = weighs
                + if firm {
                    state(&Base::RUBBER).sticks
                } else {
                    here.tears
                };
            let share = keeps(here.sticks * uneven, other, here.tears, uneven);
            let share = if firm {
                share
            } else {
                share * (layer / thick.max(1e-9)).min(1.)
            };
            // Nor does more come along than holds once it hangs there.
            let out = rotate(
                self.motion.turn,
                self.surface.spots[spot].out.map(f64::from),
            );
            let away = dot(pulls, out);
            let along = norm(sub(pulls, scale(out, away)));
            let rubs = f64::from(here.rubs) * (-away).max(0.);
            let hangs = away.max(0.).hypot((along - rubs).max(0.)) as f32;
            let bears = here.sticks.min(here.stays) * uneven / (hangs * here.mass).max(1e-9);
            let share = share.min(bears);
            // The two touch in some spots only, more of them or fewer each time, so what bears
            // on the mean fails here and there. It goes off in lumps of two by two.
            let block = spot as u32 & !0b1001;
            let touches = chance([self.tick, block, 53, 0]);
            self.coat.hold(spot as u32, touches * bears >= share);
            // Dust and powder hold on by themselves where nothing else does.
            let fines = both.kg[Stuff::Dirt as usize] + both.kg[Stuff::Mud as usize];
            let dust = DEEPER * here.clings(pull / uneven.max(0.1));
            let dust = (dust / fines.max(1e-9)).min(1.);
            let powder = self.coat.habits().snow * POWDER / both.kg[Stuff::Snow as usize].max(1e-9);
            for (k, want) in want.iter_mut().enumerate() {
                let share = match ALL[k] {
                    Stuff::Dirt | Stuff::Mud => share.max(dust),
                    Stuff::Snow => share.max(powder.min(1.)),
                    _ => share,
                };
                let more = f64::from((share * both.kg[k] - own.kg[k]) * area) / unit;
                let dice = f64::from(chance([self.tick, spot as u32, 51, k as u32]));
                *want = (more + dice).floor() as i64;
                due[usize::from(*want < 0)][k] += want.unsigned_abs();
            }
            self.coat.set(spot as u32, both.set);
        }
        let came = self.ask(bed, at, due[0]);
        let mut left = came;
        for (want, i) in wants.iter().zip(texels) {
            for (k, stuff) in ALL.into_iter().enumerate() {
                let spot = (first + i) as u32;
                if want[k] < 0 {
                    let gave = self.coat.take(spot, stuff, want[k].unsigned_abs() as u32);
                    due[1][k] -= want[k].unsigned_abs() - u64::from(gave);
                } else if want[k] > 0 {
                    // Fair shares if less came than was asked for.
                    let get = (want[k] as u64 * came[k]).div_ceil(due[0][k].max(1));
                    let get = get.min(left[k]) as u32;
                    let over = self.coat.put(spot, stuff, get, packs[k]);
                    left[k] -= u64::from(get);
                    due[1][k] += u64::from(over);
                }
            }
        }
        for (back, left) in due[1].iter_mut().zip(left) {
            *back += left;
        }
        self.hand_back(bed, at, due[1]);
    }

    /// Withdrawal entrains a film. Horizontal motion through a ford
    /// shears the film but is not the withdrawal speed. Only the shortfall
    /// over what was already there can be drawn out of the same cell.
    fn wet(&mut self, spot: usize, at: Vec3, under: Under, bed: &mut impl Bed) {
        let speed = sub(velocity(&self.motion, at), under.flow)[1].abs() as f32;
        let base = self.surface.base_at(spot, *self.coat.base());
        let retains = base.beads * self.coat.habits().beads;
        let film = film(speed, norm(self.motion.pull) as f32);
        let layer = film.max(retains).min(0.2) * self.surface.uneven[spot];
        let here = self.coat.stock(spot as u32).kg[Stuff::Water as usize];
        let kg = f64::from((layer - here).max(0.) * self.surface.spots[spot].area);
        let units = (kg / self.surface.unit()).round() as u64;
        if units == 0 {
            return;
        }
        let mut due = [0; STUFFS];
        due[Stuff::Water as usize] = units;
        for (k, share) in under.murk.into_iter().enumerate() {
            due[k] = (share * units as f64).round() as u64;
        }
        let mut back = self.ask(bed, at, due);
        for (k, stuff) in ALL.into_iter().enumerate() {
            if back[k] > 0 {
                let get = back[k].min(u64::from(u32::MAX)) as u32;
                let excess = self.coat.put(spot as u32, stuff, get, stuff.loose());
                back[k] -= u64::from(get - excess);
            }
        }
        self.hand_back(bed, at, back);
    }

    /// Water soaks into what it covers, and wears it off where it streams past.
    fn drown(&mut self, place: usize, which: u64, at: Vec3, floor: &Floor, bed: &mut impl Bed) {
        let was = self.coat.dips[place].water;
        let unit = self.surface.unit();
        let (mut soaks, mut gone) = ([0u64; STUFFS], [0u64; STUFFS]);
        let mut wants = [0u32; TEXELS];
        let mut wet = which;
        while wet != 0 {
            let i = wet.trailing_zeros() as usize;
            wet &= wet - 1;
            let want = &mut wants[i];
            let spot = (place * TEXELS + i) as u32;
            let stock = self.coat.stock(spot);
            let dry: f32 = stock.kg[..Stuff::Ice as usize].iter().sum::<f32>()
                + stock.kg[Stuff::Soot as usize];
            if dry <= 0. {
                continue;
            }
            // A tyre can stand against the ground at one edge of the
            // tile and lift out of the current at the other.
            let here = self.place(self.surface.spots[spot as usize].at);
            let Some(under) = floor.under(here, bed) else {
                continue;
            };
            let relative = sub(velocity(&self.motion, here), under.flow);
            let rubs =
                0.5 * Stuff::Water.density() * (DRAG + 0.25) * dot(relative, relative) as f32;
            let span = self.span as f32 + if was >> i & 1 != 0 { self.soaked } else { 0. };
            let area = self.surface.spots[spot as usize].area;
            let steps = |kg: f32, salt: u32| {
                let dice = f64::from(chance([self.tick, spot, 53, salt]));
                (f64::from(kg * area) / unit + dice) as u32
            };
            let room = stock.soaks().min(dry);
            if room > 0. {
                *want = steps(room.min(SOAKS * span), 9);
                soaks[Stuff::Water as usize] += u64::from(*want);
            }
            // A fraction of the exposed area for each constituent.
            // The current sorts a mixture as it washes the tyre.
            let exposure = self.coat.habits().washes * span / dry;
            for stuff in [
                Stuff::Gravel,
                Stuff::Sand,
                Stuff::Dirt,
                Stuff::Mud,
                Stuff::Snow,
                Stuff::Soot,
            ] {
                let k = stuff as usize;
                if stock.kg[k] <= 0. {
                    continue;
                }
                let fraction = (exposure * erosion(rubs, stuff)).min(1.);
                if fraction > 0. {
                    let off = steps(fraction * stock.kg[k], k as u32);
                    gone[k] += u64::from(self.coat.take(spot, stuff, off));
                }
            }
        }
        let water = Stuff::Water as usize;
        let mut came = self.ask(bed, at, soaks)[water];
        for (i, want) in wants.into_iter().enumerate().filter(|(_, w)| *w > 0) {
            let get = u64::from(want).min(came) as u32;
            let spot = (place * TEXELS + i) as u32;
            came -= u64::from(get - self.coat.put(spot, Stuff::Water, get, 1.));
        }
        gone[water] += came;
        self.hand_back(bed, at, gone);
    }

    /// Whole steps that the ground has of what is asked for.
    fn ask(&mut self, bed: &mut impl Bed, at: Vec3, steps: [u64; STUFFS]) -> [u64; STUFFS] {
        let unit = self.surface.unit();
        if steps == [0; STUFFS] {
            return steps;
        }
        let kg = bed.take(at, steps.map(|s| s as f64 * unit));
        let came = std::array::from_fn(|k| ((kg[k] / unit + 1e-6) as u64).min(steps[k]));
        let rest: [f64; STUFFS] = std::array::from_fn(|k| (kg[k] - came[k] as f64 * unit).max(0.));
        if rest.iter().any(|kg| *kg > 1e-6 * unit) {
            bed.give(at, velocity(&self.motion, at), rest);
        }
        for (sum, s) in self.books.took.iter_mut().zip(came) {
            *sum += s as f64 * unit;
        }
        came
    }
    fn hand_back(&mut self, bed: &mut impl Bed, at: Vec3, steps: [u64; STUFFS]) {
        if steps == [0; STUFFS] {
            return;
        }
        let kg = steps.map(|s| s as f64 * self.surface.unit());
        for (sum, kg) in self.books.gave.iter_mut().zip(kg) {
            *sum += kg;
        }
        bed.give(at, velocity(&self.motion, at), kg);
    }
}

/// The share of its room that each material fills in a stock.
fn packing(stock: &Stock) -> [f32; STUFFS] {
    let soil: f32 = stock.kg[..4].iter().sum();
    ALL.map(|stuff| match stuff {
        Stuff::Snow if stock.snow > 0. => {
            stock.kg[Stuff::Snow as usize] / (stuff.density() * stock.snow)
        }
        _ if stuff.is_soil() && stock.soil > 0. => soil / (stuff.density() * stock.soil),
        _ => stuff.loose(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::Mesh;
    use std::sync::Arc;

    struct Pond {
        grid: bool,
    }
    impl Bed for Pond {
        fn grid(&self) -> Option<(f64, [f64; 2])> {
            self.grid.then_some((0.125, [0.; 2]))
        }
        fn under(&self, at: Vec3) -> Option<Under> {
            Some(Under {
                ground: -1. - at[1],
                water: -at[1],
                flow: [0.; 3],
                murk: [0.; 4],
            })
        }
        fn top(&self, _: Vec3, _: f32) -> (Stock, f32) {
            unreachable!("the bottom stays out of reach")
        }
        fn take(&mut self, _: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
            kg
        }
        fn give(&mut self, _: Vec3, _: Vec3, _: [f64; STUFFS]) {}
    }

    #[test]
    fn skimming_water_leaves_the_roof_out_of_the_scan() {
        let mesh = Mesh::block([0.75, 2., 0.75], 0.25);
        let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.012));
        assert!(surface.order.len() >= 384);
        let mut fast = Coat::new(surface.clone(), Base::PAINT);
        let mut direct = fast.clone();
        let mut pond = Pond { grid: true };
        let mut plain = Pond { grid: false };
        for y in [0.97, 0.91, 1.25] {
            let motion = Motion {
                at: [0., y, 0.],
                velocity: [1., 0., 0.],
                ..Motion::default()
            };
            let actual = dip(&mut fast, &motion, &mut pond, 1. / 30.);
            let expected = dip(&mut direct, &motion, &mut plain, 1. / 30.);
            assert_eq!(actual, expected);
            assert_eq!(fast.steps(), direct.steps());
            assert_eq!(fast.any_water, y < 1.);
            let scanned = fast.floor.nearby.len() * GROUP;
            assert!(
                scanned < surface.order.len() / 2,
                "tested {scanned} of {} tiles with only the bottom in water",
                surface.order.len(),
            );
            assert!(fast.floor.crossings.len() < surface.order.len() / 2);
        }
        assert!(fast.steps()[Stuff::Water as usize] > 0);
    }
}
