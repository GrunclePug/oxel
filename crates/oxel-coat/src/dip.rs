//! What a thing takes along from where it dips in, and what it leaves there.
use crate::{
    coat::{Coat, DEEPER, DRAG, Motion},
    surface::{GROUP, Surface, TEXELS, chance},
    touch::{joined, keeps, later, velocity},
};
use oxel_soil::matter::coating::{ALL, Base, POWDER, STUFFS, Stock, Stuff, film};
use oxel_systems::math::{Vec3, add, cross, dot, norm, rotate, scale, sub};
use rayon::prelude::*;

/// A thing turns by no more than this between two looks, so that no part of it gets
/// through the ground unseen, rad.
const ARC: f64 = 0.65;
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
    /// Fill successive grid cells along x. The first sample is half
    /// a cell to the right of `left`. Return whether they are all bare
    /// and dry. A bed with a regular grid can look up a whole row at once.
    fn row(&self, left: Vec3, side: f64, row: &mut [Option<Under>]) -> bool {
        let mut dry = true;
        for (x, slot) in row.iter_mut().enumerate() {
            let at = [left[0] + (x as f64 + 0.5) * side, left[1], left[2]];
            *slot = self.bare_under(at).map(|(u, bare)| {
                dry &= bare && u.water.is_infinite();
                u
            });
        }
        dry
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

/// Read-only bed scan prepared ahead of mutable material exchange.
pub struct PreparedDip {
    skip: bool,
    looks: usize,
    end: Motion,
    pre_scanned: bool,
    rescan: bool,
}

impl PreparedDip {
    /// Discard pre-scanned crossings and bed grid when an earlier part mutated
    /// overlapping columns, so [`finish_dip`] re-samples the live bed instead.
    pub fn rescan(&mut self) {
        self.pre_scanned = false;
        self.rescan = true;
    }
}

/// Let a thing trade matter with what it dips into over `dt` seconds.
///
/// Whatever the thing is, all of it that reaches below the surface is in contact. Where a
/// texel comes out of the ground or slides over it, what lies between the two parts at its
/// weakest place. Where one comes out of water a film stays on it, and what is under water
/// soaks and wears off.
pub fn dip(coat: &mut Coat, motion: &Motion, bed: &mut impl Bed, dt: f64) -> Dipped {
    let prep = prepare_dip(coat, motion, bed, dt);
    finish_dip(coat, motion, bed, dt, prep)
}

/// Read-only phase of [`dip`]: sweep the bed grid, check stationary/submerged early outs,
/// and pre-scan the first substep crossings so multiple parts can prepare in parallel.
pub fn prepare_dip(coat: &mut Coat, motion: &Motion, bed: &impl Bed, dt: f64) -> PreparedDip {
    coat.dip_stats(0, 0);
    let surface = coat.surface().clone();
    let end = later(motion, dt);
    let skip = PreparedDip {
        skip: true,
        looks: 0,
        end,
        pre_scanned: false,
        rescan: false,
    };
    if dt <= 0. {
        return skip;
    }
    let speed = norm(motion.velocity) + norm(motion.spin) * surface.reach;
    let shifted = coat
        .dipped_at
        .map_or(0., |(was_at, _, _)| norm(sub(motion.at, was_at)));
    if coat.dipped_at.is_some() {
        coat.dipped_drift += speed * dt;
        coat.dipped_age += dt;
    }
    let looks = (norm(motion.spin) * dt / ARC).ceil().clamp(1., LOOKS) as usize;
    if let Some(depth) = coat.submerged.take() {
        if surrounded(bed, motion.at, end.at, surface.reach, depth) {
            // The masks are identical on every substep, including in a
            // fast turn. Keep the same dice for the next splash.
            for _ in 0..looks {
                coat.count();
            }
            coat.submerged = Some(depth);
            remember(coat, &end, bed);
            return skip;
        }
    } else {
        if shifted < 0.25 * surface.pitch && !coat.wakes(motion, dt, RESTS) {
            return skip;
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
                    && (coat.has_doses()
                        || coat
                            .dips
                            .iter()
                            .enumerate()
                            .any(|(p, d)| d.water != 0 && coat.washable(p) & d.water != 0));
                if same && !washes {
                    return skip;
                }
            }
        }
    }
    let mut floor = std::mem::take(&mut coat.floor);
    let lowest = floor.look_swept(&surface, motion, &end, bed);
    let clear = lowest - f64::from(BITES[0]) > floor.max_ceiling;
    if (clear || (floor.all_bare && coat.is_empty())) && !coat.any_ground && !coat.any_water {
        remember(coat, &end, bed);
        coat.floor = floor;
        return skip;
    }
    coat.dips.resize(surface.tiles(), Dip::default());
    coat.dipped.resize(surface.groups.len(), false);
    let pre_scanned = if floor.grid.is_some() {
        let span = dt / looks as f64;
        let base_tick = coat.next_count();
        let mut nearby = std::mem::take(&mut floor.nearby);
        let mut crossings = std::mem::take(&mut floor.crossings);
        let mut extra_nearby = std::mem::take(&mut floor.extra_nearby);
        let mut extra_crossings = std::mem::take(&mut floor.extra_crossings);
        let extra = looks.saturating_sub(1);
        extra_nearby.resize_with(extra, Vec::new);
        extra_crossings.resize_with(extra, Vec::new);
        extra_nearby.truncate(extra);
        extra_crossings.truncate(extra);
        let mut prev_nearby: Vec<bool> = coat.dipped.clone();
        let mut next_nearby: Vec<bool> = vec![false; surface.groups.len()];
        let mut look_poses: Vec<(Motion, [Vec3; 3], u32)> = Vec::with_capacity(looks);
        for look in 0..looks {
            let now = later(motion, span * (look as f64 + 0.5));
            let rot = basis(now.turn);
            let tick = base_tick.wrapping_add(look as u32);
            let (cur_nearby, cur_crossings) = if look == 0 {
                (&mut nearby, &mut crossings)
            } else {
                (&mut extra_nearby[look - 1], &mut extra_crossings[look - 1])
            };
            cur_nearby.clear();
            next_nearby.fill(false);
            for (g, group) in surface.groups.iter().enumerate() {
                let (middle, reach) = group.ball;
                let near = floor.near_box(
                    place_point(&now, &rot, middle),
                    [f64::from(reach); 3],
                    f64::from(BITES[0]),
                );
                if near || prev_nearby[g] {
                    cur_nearby.push(g);
                    next_nearby[g] = near;
                }
            }
            cur_crossings.resize(cur_nearby.len() * GROUP, None);
            look_poses.push((now, rot, tick));
            std::mem::swap(&mut prev_nearby, &mut next_nearby);
        }
        let scan_look =
            |look: usize, cur_nearby: &[usize], cur_crossings: &mut [Option<Crossing>]| {
                let (now, rot, tick) = &look_poses[look];
                let scanner = Scanner {
                    coat,
                    surface: &surface,
                    motion: now,
                    rot,
                    tick: *tick,
                    span,
                    floor: &floor,
                };
                let scan_group = |(slots, &g): (&mut [Option<Crossing>], &usize)| {
                    let tiles = &surface.order[surface.groups[g].tiles.clone()];
                    for (slot, &place) in slots.iter_mut().zip(tiles) {
                        let mut missing = false;
                        let hit = scanner.scan_geometry(place as usize, |at| {
                            let Some(column) = floor.column(at) else {
                                missing = true;
                                return None;
                            };
                            column.as_ref().map(|u| [u.ground - at[1], u.water - at[1]])
                        });
                        *slot = (!missing).then_some(hit);
                    }
                };
                if cur_nearby.len() * GROUP >= 64 {
                    cur_crossings
                        .par_chunks_mut(GROUP)
                        .with_min_len(32 / GROUP)
                        .zip(cur_nearby)
                        .for_each(scan_group);
                } else {
                    cur_crossings
                        .chunks_mut(GROUP)
                        .zip(cur_nearby)
                        .for_each(scan_group);
                }
            };
        if looks == 1 {
            scan_look(0, &nearby, &mut crossings);
        } else {
            rayon::join(
                || scan_look(0, &nearby, &mut crossings),
                || {
                    extra_crossings
                        .par_iter_mut()
                        .zip(&extra_nearby)
                        .enumerate()
                        .for_each(|(idx, (slots, near))| scan_look(idx + 1, near, slots));
                },
            );
        }
        floor.nearby = nearby;
        floor.crossings = crossings;
        floor.extra_nearby = extra_nearby;
        floor.extra_crossings = extra_crossings;
        true
    } else {
        false
    };
    coat.floor = floor;
    PreparedDip {
        skip: false,
        looks,
        end,
        pre_scanned,
        rescan: false,
    }
}

/// Mutable exchange phase of [`dip`], consuming a [`PreparedDip`].
pub fn finish_dip(
    coat: &mut Coat,
    motion: &Motion,
    bed: &mut impl Bed,
    dt: f64,
    prep: PreparedDip,
) -> Dipped {
    if prep.skip {
        return Dipped::default();
    }
    let mut took = [0u64; STUFFS];
    let mut gave = [0u64; STUFFS];
    let surface = coat.surface().clone();
    let mut floor = std::mem::take(&mut coat.floor);
    if prep.rescan {
        floor.look_swept(&surface, motion, &prep.end, bed);
    }
    let mut dipped = std::mem::take(&mut coat.dipped);
    let span = dt / prep.looks as f64;
    let (mut scanned, mut touched) = (0, 0);
    let mut nearby = std::mem::take(&mut floor.nearby);
    let mut crossings = std::mem::take(&mut floor.crossings);
    let mut extra_nearby = std::mem::take(&mut floor.extra_nearby);
    let mut extra_crossings = std::mem::take(&mut floor.extra_crossings);
    let mut state_cache: Option<(Stock, f32, oxel_soil::matter::coating::State, f32)> = None;
    for look in 0..prep.looks {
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
            took: &mut took,
            gave: &mut gave,
            touched: &mut touched,
            state_cache: &mut state_cache,
        };
        let (cur_nearby, cur_crossings, pre_scanned_this) = if prep.pre_scanned {
            if look == 0 {
                (&mut nearby, &mut crossings, true)
            } else {
                (
                    &mut extra_nearby[look - 1],
                    &mut extra_crossings[look - 1],
                    true,
                )
            }
        } else {
            // Cull whole groups before scanning individual tiles. Keep the previous
            // contacts even when they are clear now, so they can leave the bed.
            nearby.clear();
            for (g, group) in surface.groups.iter().enumerate() {
                let (middle, reach) = group.ball;
                if dipped[g]
                    || floor.near_box(
                        hand.place(middle),
                        [f64::from(reach); 3],
                        f64::from(BITES[0]),
                    )
                {
                    nearby.push(g);
                }
            }
            (&mut nearby, &mut crossings, false)
        };
        for (n, &g) in cur_nearby.iter().enumerate() {
            let group = &surface.groups[g];
            scanned += group.tiles.len();
            let dips = &mut dipped[g];
            *dips = false;
            for (i, &place) in surface.order[group.tiles.clone()].iter().enumerate() {
                let place = place as usize;
                let hit = if pre_scanned_this {
                    cur_crossings[n * GROUP + i].map(|mut hit| {
                        let was = hand.coat.dips[place];
                        if was.ground != 0 {
                            hit.parts = was.ground & !hit.new.ground;
                            let mut stay = was.ground & hit.new.ground;
                            if stay != 0 {
                                if hand.motion.spin == [0.; 3] {
                                    let tile_at = hand.place(surface.balls[place].0);
                                    let slides =
                                        norm(velocity(&hand.motion, tile_at)) * span / SLIDES;
                                    let slide_p = 1. - (-slides).exp();
                                    if slide_p >= 1. {
                                        hit.parts |= stay;
                                    } else if slide_p > 0. {
                                        while stay != 0 {
                                            let bit_i = stay.trailing_zeros() as usize;
                                            stay &= stay - 1;
                                            let spot = place * TEXELS + bit_i;
                                            let dice = chance([hand.tick, spot as u32, 50, 0]);
                                            if f64::from(dice) < slide_p {
                                                hit.parts |= 1u64 << bit_i;
                                            }
                                        }
                                    }
                                } else {
                                    while stay != 0 {
                                        let bit_i = stay.trailing_zeros() as usize;
                                        stay &= stay - 1;
                                        let spot = place * TEXELS + bit_i;
                                        let spot_at = hand.place(surface.spots[spot].at);
                                        let slides =
                                            norm(velocity(&hand.motion, spot_at)) * span / SLIDES;
                                        let dice = chance([hand.tick, spot as u32, 50, 0]);
                                        if f64::from(dice) < 1. - (-slides).exp() {
                                            hit.parts |= 1u64 << bit_i;
                                        }
                                    }
                                }
                            }
                            if hit.new.ground != 0 {
                                hit.new.deep = hit.new.deep.max(was.deep);
                            }
                            for d in &mut hit.depth {
                                *d = (*d).max(was.deep);
                            }
                        }
                        hit
                    })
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
            if *dips && !hand.coat.doses.is_empty() {
                hand.rinse_dose(g, bed);
            }
        }
    }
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
    remember(coat, &prep.end, bed);
    coat.any_ground = any_ground;
    coat.any_water = any_water;
    coat.dip_stats(scanned, touched);
    floor.nearby = nearby;
    floor.crossings = crossings;
    floor.extra_nearby = extra_nearby;
    floor.extra_crossings = extra_crossings;
    (coat.floor, coat.dipped) = (floor, dipped);
    let unit = surface.unit();
    Dipped {
        took: took.map(|s| s as f64 * unit),
        gave: gave.map(|s| s as f64 * unit),
    }
}

fn remember(coat: &mut Coat, end: &Motion, bed: &impl Bed) {
    let levels = bed.under(end.at).map_or([f64::NEG_INFINITY; 2], |u| {
        [end.at[1] + u.ground, end.at[1] + u.water]
    });
    coat.dipped_at = Some((end.at, end.turn, levels));
    coat.dipped_drift = 0.;
    coat.dipped_age = 0.;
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
    extra_nearby: Vec<Vec<usize>>,
    extra_crossings: Vec<Vec<Option<Crossing>>>,
}

/// Exact water and ground elevations on the finest horizontal grid under
/// the body. Coordinates stay local even at distant world addresses.
#[derive(Clone, Copy, Debug)]
struct Grid {
    side: f64,
    inv_side: f64,
    low: [f64; 2],
    count: [usize; 2],
}
impl Grid {
    fn over(bed: &impl Bed, lo: [f64; 2], hi: [f64; 2]) -> Option<Self> {
        let (side, offset) = bed.grid()?;
        let inv_side = 1. / side;
        let start = [0, 1].map(|k| ((lo[k] + offset[k]) * inv_side).floor() * side - offset[k]);
        let count = [0, 1].map(|k| ((hi[k] - start[k]) * inv_side).floor() as usize + 1);
        // Keep the scratch bounded on very large objects.
        (count[0].saturating_mul(count[1]) <= 8192).then_some(Grid {
            side,
            inv_side,
            low: start,
            count,
        })
    }
}

/// Can the clean film remain pinned throughout the sweep? The enclosing
/// sphere covers intermediate wheel rotations too. Never extrapolate from
/// the centre across a shore, missing column or a shoal under the tread.
fn surrounded(bed: &impl Bed, start: Vec3, end: Vec3, radius: f64, depth: f64) -> bool {
    let radius = radius + 1e-6;
    let lo = [0, 2].map(|k| start[k].min(end[k]) - radius);
    let hi = [0, 2].map(|k| start[k].max(end[k]) + radius);
    let Some(grid) = Grid::over(bed, lo, hi) else {
        return false;
    };
    let bottom = start[1].min(end[1]) - radius - depth;
    let height = start[1].max(end[1]) + radius - bottom;
    for z in 0..grid.count[1] {
        for x in 0..grid.count[0] {
            let [x, z] = [(x, 0), (z, 1)].map(|(n, k)| grid.low[k] + (n as f64 + 0.5) * grid.side);
            if !bed
                .under([x, bottom, z])
                .is_some_and(|u| u.ground < 0. && u.water > height)
            {
                return false;
            }
        }
    }
    true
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
        self.grid = Grid::over(bed, lo, hi);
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
        let [width, height] = grid.count;
        self.columns.resize(width * height, None);
        for z in 0..height {
            let offset = z * width;
            let z = grid.low[1] + (z as f64 + 0.5) * grid.side;
            let row = &mut self.columns[offset..offset + width];
            all_bare &= bed.row([grid.low[0], mid_y, z], grid.side, row);
            for x in 0..width {
                let Some(u) = &mut self.columns[offset + x] else {
                    continue;
                };
                u.ground += mid_y;
                u.water += mid_y;
                let top = u.ground.max(u.water);
                let x = grid.low[0] + (x as f64 + 0.5) * grid.side;
                let cell = self.index([x, mid_y, z]);
                self.tops[cell] = self.tops[cell].max(top);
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
    /// Grid column index for `at`, if a regular grid covers it.
    #[inline]
    fn cell_key(&self, at: Vec3) -> Option<usize> {
        let g = self.grid?;
        let [x, z] = [0, 1].map(|n| (at[2 * n] - g.low[n]) * g.inv_side);
        if x < 0. || z < 0. || x >= g.count[0] as f64 || z >= g.count[1] as f64 {
            return None;
        }
        Some(z as usize * g.count[0] + x as usize)
    }
    /// An empty column inside the grid still counts as a cache hit.
    #[inline]
    fn column(&self, at: Vec3) -> Option<&Option<Under>> {
        self.cell_key(at).map(|k| &self.columns[k])
    }
    /// Every cached column touched by this piece must contain its entire
    /// height between the bed and the free surface. A bank or missing cell
    /// forces exact tests, including the mud that can reach the bed first.
    fn surrounds(&self, at: Vec3, reach: Vec3, relief: f64) -> bool {
        let Some(g) = self.grid else { return false };
        let [x, z] = [0, 1].map(|n| {
            let middle = at[2 * n] - g.low[n];
            [
                (middle - reach[2 * n]) * g.inv_side,
                (middle + reach[2 * n]) * g.inv_side,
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
    /// Exact fine-grid ceiling test over the box `[at - wide, at + wide]`, avoiding
    /// hill false positives from the coarse 3x3 neighborhood ceiling.
    #[inline]
    fn near_box(&self, at: Vec3, wide: Vec3, film: f64) -> bool {
        let Some(g) = self.grid else {
            return self.near(at, wide[1] + film);
        };
        let x0 = (at[0] - wide[0] - g.low[0]) * g.inv_side;
        let x1 = (at[0] + wide[0] - g.low[0]) * g.inv_side;
        let z0 = (at[2] - wide[2] - g.low[1]) * g.inv_side;
        let z1 = (at[2] + wide[2] - g.low[1]) * g.inv_side;
        if x0 < 0. || z0 < 0. || x1 >= g.count[0] as f64 || z1 >= g.count[1] as f64 {
            return self.near(at, wide[1] + film);
        }
        let low = at[1] - wide[1] - film - 1e-6;
        let (ix0, ix1) = (x0 as usize, x1 as usize);
        let (iz0, iz1) = (z0 as usize, z1 as usize);
        for j in iz0..=iz1 {
            let row = j * g.count[0];
            for u in &self.columns[row + ix0..=row + ix1] {
                if let Some(u) = u
                    && u.ground.max(u.water) > low
                {
                    return true;
                }
            }
        }
        false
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

#[inline]
fn place_point(motion: &Motion, rot: &[Vec3; 3], at: [f32; 3]) -> Vec3 {
    let p = at.map(f64::from);
    [
        motion.at[0] + dot(rot[0], p),
        motion.at[1] + dot(rot[1], p),
        motion.at[2] + dot(rot[2], p),
    ]
}

#[inline]
fn rot_vec(rot: &[Vec3; 3], v: [f32; 3]) -> Vec3 {
    let p = v.map(f64::from);
    [dot(rot[0], p), dot(rot[1], p), dot(rot[2], p)]
}

#[inline]
fn extent_of(rot: &[Vec3; 3], half: [f32; 3], radius: f32) -> Vec3 {
    let half = half.map(f64::from);
    rot.map(|row| dot(row.map(f64::abs), half).min(f64::from(radius)) + 1e-6)
}

struct Scanner<'a> {
    coat: &'a Coat,
    surface: &'a Surface,
    motion: &'a Motion,
    rot: &'a [Vec3; 3],
    tick: u32,
    span: f64,
    floor: &'a Floor,
}

impl Scanner<'_> {
    /// Read-only contact geometry for one tile across any substep look.
    /// Does not depend on mutable `coat.dips`; `finish_dip` derives `hit.parts`
    /// from the live `was.ground` mask in order.
    fn scan_geometry(
        &self,
        place: usize,
        mut under: impl FnMut(Vec3) -> Option<[f64; 2]>,
    ) -> Crossing {
        let mut hit = Crossing::default();
        let (middle, reach) = self.surface.balls[place];
        let exposed = self.surface.fronts[place].exposed;
        if exposed == 0 {
            return hit;
        }
        let middle = place_point(self.motion, self.rot, middle);
        let film = self.coat.relief(place);
        let bounds = &self.surface.extents[place];
        let wide = extent_of(self.rot, bounds[0], reach);
        if !self.floor.near_box(middle, wide, film) {
            return hit;
        }
        if self.floor.surrounds(middle, wide, film) {
            hit.new.water = exposed;
            return hit;
        }
        for (quarter, &mask) in QUARTERS.iter().enumerate() {
            let (q_mid, q_reach) = self.surface.quarter_balls[place * 4 + quarter];
            let mut cells = exposed & mask;
            if q_reach < 0. || cells == 0 {
                continue;
            }
            let at = place_point(self.motion, self.rot, q_mid);
            let wide = extent_of(self.rot, bounds[quarter + 1], q_reach);
            if !self.floor.near_box(at, wide, film) {
                continue;
            }
            if self.floor.surrounds(at, wide, film) {
                hit.new.water |= cells;
                continue;
            }
            hit.touched += cells.count_ones() as u8;
            while cells != 0 {
                let i = cells.trailing_zeros() as usize;
                cells &= cells - 1;
                let spot = place * TEXELS + i;
                let here = self.surface.spots[spot];
                let at = place_point(self.motion, self.rot, here.at);
                let Some([height, water]) = under(at) else {
                    continue;
                };
                let bit = 1u64 << i;
                let ground = if height + film > 0. {
                    let faces = -dot(self.rot[1], here.out.map(f64::from));
                    height + f64::from(self.coat.deep(spot as u32)) * faces.max(0.)
                } else {
                    height
                };
                if ground > 0. {
                    hit.new.ground |= bit;
                    hit.new.deep = hit.new.deep.max(ground as f32);
                } else if water > 0. {
                    hit.new.water |= bit;
                }
            }
            hit.depth[quarter] = hit.new.deep;
        }
        hit
    }

    fn scan(&self, place: usize, mut under: impl FnMut(Vec3) -> Option<[f64; 2]>) -> Crossing {
        let mut hit = Crossing::default();
        let (middle, reach) = self.surface.balls[place];
        let was = self.coat.dips[place];
        let middle = place_point(self.motion, self.rot, middle);
        if (was.ground | was.water) == 0 && !self.floor.near(middle, f64::from(reach)) {
            return hit;
        }
        let exposed = self.surface.fronts[place].exposed;
        if exposed == 0 {
            return hit;
        }
        let film = self.coat.relief(place);
        let bounds = &self.surface.extents[place];
        let wide = extent_of(self.rot, bounds[0], reach);
        if was.ground == 0 && !self.floor.near_box(middle, wide, film) {
            return hit;
        }
        if was.ground == 0 && self.floor.surrounds(middle, wide, film) {
            hit.new.water = exposed;
            return hit;
        }
        for (quarter, &mask) in QUARTERS.iter().enumerate() {
            let (q_mid, q_reach) = self.surface.quarter_balls[place * 4 + quarter];
            let mut cells = exposed & mask;
            if q_reach < 0. || cells == 0 {
                continue;
            }
            let at = place_point(self.motion, self.rot, q_mid);
            let wide = extent_of(self.rot, bounds[quarter + 1], q_reach);
            if was.ground & cells == 0 && !self.floor.near_box(at, wide, film) {
                continue;
            }
            if was.ground & cells == 0 && self.floor.surrounds(at, wide, film) {
                hit.new.water |= cells;
                continue;
            }
            hit.touched += cells.count_ones() as u8;
            while cells != 0 {
                let i = cells.trailing_zeros() as usize;
                cells &= cells - 1;
                let spot = place * TEXELS + i;
                let here = self.surface.spots[spot];
                let at = place_point(self.motion, self.rot, here.at);
                let Some([height, water]) = under(at) else {
                    continue;
                };
                let bit = 1u64 << i;
                let ground = if height + film > 0. {
                    let faces = -dot(self.rot[1], here.out.map(f64::from));
                    height + f64::from(self.coat.deep(spot as u32)) * faces.max(0.)
                } else {
                    height
                };
                if ground > 0. {
                    hit.new.ground |= bit;
                    hit.new.deep = hit.new.deep.max(ground as f32);
                    if was.ground & bit != 0 {
                        let slides = norm(velocity(self.motion, at)) * self.span / SLIDES;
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
    took: &'a mut [u64; STUFFS],
    gave: &'a mut [u64; STUFFS],
    touched: &'a mut usize,
    state_cache: &'a mut Option<(Stock, f32, oxel_soil::matter::coating::State, f32)>,
}
impl Hand<'_> {
    /// A group can be carrying less dust than would show on one texel.
    /// Once the entire group is in water, return this loose dust too.
    fn rinse_dose(&mut self, g: usize, bed: &mut impl Bed) {
        if self.coat.doses[g].steps == [0; STUFFS] {
            return;
        }
        let mut first = None;
        for &tile in &self.surface.order[self.surface.groups[g].tiles.clone()] {
            let tile = tile as usize;
            let wet = self.coat.dips[tile].water;
            if wet != self.surface.fronts[tile].exposed {
                return;
            }
            if wet != 0 && first.is_none() {
                first = Some(tile * TEXELS + wet.trailing_zeros() as usize);
            }
        }
        if let Some(spot) = first {
            let at = self.place(self.surface.spots[spot].at);
            let dose = std::mem::take(&mut self.coat.doses[g]);
            self.hand_back(bed, at, dose.steps.map(u64::from));
        }
    }
    #[inline]
    fn place(&self, at: [f32; 3]) -> Vec3 {
        place_point(&self.motion, &self.rot, at)
    }
    /// Identify the wet spots and those leaving the ground without
    /// drawing any stock. In particular, a fully immersed tile does
    /// not repeatedly ask each of its spots for the water level.
    fn scan(
        &self,
        place: usize,
        floor: &Floor,
        under: impl FnMut(Vec3) -> Option<[f64; 2]>,
    ) -> Crossing {
        Scanner {
            coat: self.coat,
            surface: self.surface,
            motion: &self.motion,
            rot: &self.rot,
            tick: self.tick,
            span: self.span,
            floor,
        }
        .scan(place, under)
    }

    fn exchange(&mut self, place: usize, hit: Crossing, floor: &Floor, bed: &mut impl Bed) -> bool {
        *self.touched += usize::from(hit.touched);
        let was = self.coat.dips[place];
        let first = place * TEXELS;
        let mut new = hit.new;
        let enters = new.water & !was.water;
        if enters | hit.parts != 0 {
            for (q, &mask) in QUARTERS.iter().enumerate() {
                // Debit the water here while it can still supply the film.
                // On a lateral exit the next sample may be on dry land.
                // Batch all newly submerged spots in the quarter by bed column.
                let enters_q = enters & mask;
                if enters_q != 0 {
                    let kept = self.wet_quarter(first, enters_q, floor, bed);
                    new.water &= !(enters_q & !kept);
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
            self.drown(place, wash, floor, bed);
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
        let (alone, alone_rubber_sticks) = if let Some((prev_g, prev_c, prev_s, prev_r)) =
            *self.state_cache
            && prev_g == ground
            && prev_c == celsius
        {
            (prev_s, prev_r)
        } else {
            let s = ground.state(self.coat.base(), self.coat.habits(), celsius);
            let r = ground
                .state(&Base::RUBBER, self.coat.habits(), celsius)
                .sticks;
            *self.state_cache = Some((ground, celsius, s, r));
            (s, r)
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
        let mut spot_cache: Option<(Stock, Base, oxel_soil::matter::coating::State)> = None;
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
            let own_empty = own.mass() <= 0.;
            let here = if firm && own_empty && base == *self.coat.base() {
                alone
            } else if let Some((prev_both, prev_base, prev_state)) = spot_cache
                && prev_both == both
                && prev_base == base
            {
                prev_state
            } else {
                let s = state(&base);
                spot_cache = Some((both, base, s));
                s
            };
            // Weight holds on to what lies on the ground.
            let weighs = here.mass * gravity;
            let other = weighs
                + if firm {
                    if base == Base::RUBBER {
                        here.sticks
                    } else if own_empty {
                        alone_rubber_sticks
                    } else {
                        state(&Base::RUBBER).sticks
                    }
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
            let out = rot_vec(&self.rot, self.surface.spots[spot].out);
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
                if both.kg[k] == 0. {
                    continue;
                }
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
            if which >> i & 1 == 0 {
                continue;
            }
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

    /// Split off the spots in `remaining` sharing the first spot's bed column
    /// (or a single spot when no regular grid column covers it).
    fn take_column_batch(&self, first: usize, remaining: &mut u64, floor: &Floor) -> (u64, Vec3) {
        let i0 = remaining.trailing_zeros() as usize;
        let bit0 = 1u64 << i0;
        *remaining &= !bit0;
        let at0 = self.place(self.surface.spots[first + i0].at);
        let Some(key0) = floor.cell_key(at0) else {
            return (bit0, at0);
        };
        let mut batch = bit0;
        let mut scan = *remaining;
        while scan != 0 {
            let i = scan.trailing_zeros() as usize;
            scan &= scan - 1;
            let at = self.place(self.surface.spots[first + i].at);
            if floor.cell_key(at) == Some(key0) {
                let bit = 1u64 << i;
                batch |= bit;
                *remaining &= !bit;
            }
        }
        (batch, at0)
    }

    /// Withdrawal entrains a film. Horizontal motion through a ford
    /// shears the film but is not the withdrawal speed. Only the shortfall
    /// over what was already there can be drawn out of the same cell.
    /// Batch newly submerged spots by actual bed column (or per spot without a grid).
    fn wet_quarter(
        &mut self,
        first: usize,
        mut cells: u64,
        floor: &Floor,
        bed: &mut impl Bed,
    ) -> u64 {
        let mut kept = 0u64;
        while cells != 0 {
            let (batch, at0) = self.take_column_batch(first, &mut cells, floor);
            kept |= self.wet_column(first, batch, at0, bed);
        }
        kept
    }

    fn wet_column(&mut self, first: usize, mut cells: u64, at0: Vec3, bed: &mut impl Bed) -> u64 {
        let Some(under) = bed.under(at0) else {
            return 0;
        };
        let live_surface = at0[1] + under.water;
        let gravity = norm(self.motion.pull) as f32;
        let beads = self.coat.habits().beads;
        let default_base = *self.coat.base();
        let unit = self.surface.unit();
        let mut wants = [(0u32, 0u64); 16];
        let mut count = 0usize;
        let mut total_water = 0u64;
        let mut kept = 0u64;
        let mut ask_at: Option<Vec3> = None;
        while cells != 0 {
            let i = cells.trailing_zeros() as usize;
            cells &= cells - 1;
            let spot = first + i;
            let at = self.place(self.surface.spots[spot].at);
            if at[1] >= live_surface {
                continue;
            }
            kept |= 1u64 << i;
            let uneven = self.surface.uneven[spot];
            let here = self.coat.water(spot as u32);
            if here >= 0.2 * uneven {
                continue;
            }
            let speed = sub(velocity(&self.motion, at), under.flow)[1].abs() as f32;
            let base = self.surface.base_at(spot, default_base);
            let retains = base.beads * beads;
            let layer = film(speed, gravity).max(retains).min(0.2) * uneven;
            let kg = f64::from((layer - here).max(0.) * self.surface.spots[spot].area);
            let units = (kg / unit).round() as u64;
            if units > 0 {
                wants[count] = (spot as u32, units);
                count += 1;
                total_water += units;
                if ask_at.is_none_or(|lowest| at[1] < lowest[1]) {
                    ask_at = Some(at);
                }
            }
        }
        if total_water == 0 {
            return kept;
        }
        let ask_at = ask_at.expect("non-zero water request has an immersed spot");
        let mut due = [0u64; STUFFS];
        due[Stuff::Water as usize] = total_water;
        for (k, share) in under.murk.into_iter().enumerate() {
            due[k] = (share * total_water as f64).round() as u64;
        }
        let mut back = self.ask(bed, ask_at, due);
        let got = back;
        let mut cum = 0u64;
        let mut given = [0u64; STUFFS];
        for &(spot, units) in &wants[..count] {
            cum += units;
            for (k, stuff) in ALL.into_iter().enumerate() {
                if got[k] == 0 {
                    continue;
                }
                let until = if cum == total_water {
                    got[k]
                } else {
                    (u128::from(got[k]) * u128::from(cum) / u128::from(total_water)) as u64
                };
                let want = until.saturating_sub(given[k]).min(back[k]);
                given[k] = until;
                if want > 0 {
                    let get = want.min(u64::from(u32::MAX)) as u32;
                    let excess = self.coat.put(spot, stuff, get, stuff.loose());
                    back[k] -= u64::from(get - excess);
                }
            }
        }
        self.hand_back(bed, ask_at, back);
        kept
    }

    /// Water soaks into what it covers, and wears it off where it streams past.
    /// Batch by actual bed column (or sample per spot when no regular grid is present).
    fn drown(&mut self, place: usize, mut which: u64, floor: &Floor, bed: &mut impl Bed) {
        let first = place * TEXELS;
        while which != 0 {
            let (batch, at) = self.take_column_batch(first, &mut which, floor);
            self.drown_column(place, batch, at, floor, bed);
        }
    }

    fn drown_column(
        &mut self,
        place: usize,
        which: u64,
        at: Vec3,
        floor: &Floor,
        bed: &mut impl Bed,
    ) {
        let was = self.coat.dips[place].water;
        let Some(tile_under) = floor.under(at, bed) else {
            return;
        };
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
            let here = self.place(self.surface.spots[spot as usize].at);
            let relative = sub(velocity(&self.motion, here), tile_under.flow);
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
        for (sum, s) in self.took.iter_mut().zip(came) {
            *sum += s;
        }
        came
    }
    fn hand_back(&mut self, bed: &mut impl Bed, at: Vec3, steps: [u64; STUFFS]) {
        if steps == [0; STUFFS] {
            return;
        }
        for (sum, s) in self.gave.iter_mut().zip(steps) {
            *sum += s;
        }
        let kg = steps.map(|s| s as f64 * self.surface.unit());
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

    #[test]
    fn mixed_height_water_batch_bills_lowest_spot_and_clears_exposed_mask() {
        struct DropPool {
            level: f64,
            drop_by: f64,
            dropped: bool,
        }
        impl Bed for DropPool {
            fn grid(&self) -> Option<(f64, [f64; 2])> {
                Some((0.25, [0.125; 2]))
            }
            fn under(&self, at: Vec3) -> Option<Under> {
                Some(Under {
                    ground: -1. - at[1],
                    water: self.level - at[1],
                    flow: [0.; 3],
                    murk: [0.; 4],
                })
            }
            fn top(&self, _: Vec3, _: f32) -> (Stock, f32) {
                (Stock::default(), 15.)
            }
            fn take(&mut self, at: Vec3, kg: [f64; STUFFS]) -> [f64; STUFFS] {
                if self.level - at[1] <= 0. {
                    return [0.; STUFFS];
                }
                if !self.dropped {
                    self.level -= self.drop_by;
                    self.dropped = true;
                }
                kg
            }
            fn give(&mut self, _: Vec3, _: Vec3, _: [f64; STUFFS]) {}
        }

        let mesh = Mesh::block([0.04, 0.16, 0.08], 0.04);
        let surf = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.02));
        let find_pair = |flip: bool| {
            let y_of = |i: usize| {
                let y = f64::from(surf.spots[i].at[1]);
                if flip { -y } else { y }
            };
            // The quarter before it has to draw first, so it needs a spot further down.
            let mut lowest = f64::INFINITY;
            for &place in &surf.order {
                let place = place as usize;
                let first = place * TEXELS;
                for &qmask in &QUARTERS {
                    let mut m = qmask;
                    let mut first_spot = None;
                    let mut low_spot = None;
                    let mut here = f64::INFINITY;
                    while m != 0 {
                        let i = m.trailing_zeros() as usize;
                        m &= m - 1;
                        let k = first + i;
                        if surf.spots[k].area <= 0. {
                            continue;
                        }
                        here = here.min(y_of(k));
                        if let Some((_, fy)) = first_spot {
                            if fy - y_of(k) >= 0.015 {
                                low_spot = Some((i, y_of(k)));
                                break;
                            }
                        } else {
                            first_spot = Some((i, y_of(k)));
                        }
                    }
                    if let (Some((hi_i, hi_y)), Some((lo_i, _))) = (first_spot, low_spot)
                        && lowest < hi_y - 1e-3
                    {
                        return Some((place, hi_i, lo_i, hi_y));
                    }
                    lowest = lowest.min(here);
                }
            }
            None
        };
        let (flip, (place, hi_i, lo_i, hi_y)) = find_pair(false)
            .map(|p| (false, p))
            .or_else(|| find_pair(true).map(|p| (true, p)))
            .expect("quarter with high lead spot and lower sibling spot");
        let motion = Motion {
            turn: if flip {
                [1., 0., 0., 0.]
            } else {
                [0., 0., 0., 1.]
            },
            ..Motion::default()
        };
        let mut coat = Coat::new(surf.clone(), Base::PAINT);
        let mut bed = DropPool {
            level: hi_y + 2e-6,
            drop_by: 4.45e-6,
            dropped: false,
        };
        dip(&mut coat, &motion, &mut bed, 1. / 60.);
        assert!(
            bed.dropped,
            "an earlier quarter must have lowered the column level"
        );
        let lo_spot = (place * TEXELS + lo_i) as u32;
        assert!(
            coat.water(lo_spot) > 0.,
            "lower immersed spot (20 mm under live level) must receive water even when lead spot was exposed"
        );
        assert_eq!(
            coat.dips[place].water >> hi_i & 1,
            0,
            "lead spot exposed above live waterline must not stay marked wet in dips"
        );
    }
}
