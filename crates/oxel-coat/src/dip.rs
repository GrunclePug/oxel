//! What a thing takes along from where it dips in, and what it leaves there.
use crate::{
    coat::{Coat, DEEPER, DRAG, Motion},
    surface::{Surface, TEXELS, chance},
    touch::{joined, keeps, later, velocity},
};
use oxel_matter::coating::{ALL, Base, POWDER, STUFFS, Stock, Stuff, film};
use oxel_systems::math::{Vec3, add, cross, dot, norm, rotate, scale, sub};

/// A thing turns by no more than this between two looks, so that no part of it gets
/// through the ground unseen, rad.
const ARC: f64 = 0.25;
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
/// Water that soaks into what lies under water, kg/m²s.
const SOAKS: f32 = 0.5;
/// Side of the squares in which a thing first looks for the ground below, m, and how many of
/// them lie along its longest side at most.
const SQUARE: f64 = 0.5;
const SQUARES: u8 = 16;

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
            let washes = coat
                .dips
                .iter()
                .enumerate()
                .any(|(p, d)| d.water != 0 && coat.has_washable(p));
            if same && !washes {
                return books;
            }
        }
    }
    coat.dips.resize(surface.tiles(), Dip::default());
    let mut floor = std::mem::take(&mut coat.floor);
    let mut dipped = std::mem::take(&mut coat.dipped);
    dipped.resize(surface.groups.len(), false);
    let looks = (norm(motion.spin) * dt / ARC).ceil().clamp(1., LOOKS);
    let span = dt / looks;
    for look in 0..looks as usize {
        let now = later(motion, span * (look as f64 + 0.5));
        let mut hand = Hand {
            tick: coat.count(),
            coat: &mut *coat,
            surface: &surface,
            motion: now,
            span,
            books: &mut books,
        };
        floor.look(&surface, &now, bed);
        for (group, dips) in surface.groups.iter().zip(&mut dipped) {
            let (middle, reach) = group.ball;
            if !*dips && !floor.near(hand.place(middle), f64::from(reach)) {
                continue;
            }
            *dips = false;
            for &place in &surface.order[group.tiles.clone()] {
                *dips |= hand.tile(place as usize, &floor, bed);
            }
        }
    }
    let end = later(motion, dt);
    let levels = bed.under(end.at).map_or([f64::NEG_INFINITY; 2], |u| {
        [end.at[1] + u.ground, end.at[1] + u.water]
    });
    coat.dipped_at = Some((end.at, end.turn, levels));
    coat.dipped_drift = 0.;
    coat.dipped_age = 0.;
    coat.any_ground = coat.dips.iter().any(|d| d.ground != 0);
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
}
impl Floor {
    fn look(&mut self, surface: &Surface, motion: &Motion, bed: &impl Bed) {
        let half: Vec3 = std::array::from_fn(|k| 0.5 * f64::from(surface.high[k] - surface.low[k]));
        let middle: Vec3 =
            std::array::from_fn(|k| 0.5 * f64::from(surface.high[k] + surface.low[k]));
        let middle = add(motion.at, rotate(motion.turn, middle));
        // The box around the box as it stands now.
        let mut wide = [0.; 3];
        for k in 0..3 {
            let mut side = [0.; 3];
            side[k] = half[k];
            let side = rotate(motion.turn, side);
            wide = std::array::from_fn(|n| wide[n] + side[n].abs());
        }
        self.side = SQUARE.max(2. * wide[0].max(wide[2]) / f64::from(SQUARES));
        self.low = [0, 2].map(|k| middle[k] - wide[k]);
        self.count = [0, 2].map(|k| (2. * wide[k] / self.side) as usize + 1);
        self.tops.clear();
        for z in 0..self.count[1] {
            for x in 0..self.count[0] {
                let [x, z] =
                    [(x, 0), (z, 1)].map(|(n, k)| self.low[k] + (n as f64 + 0.5) * self.side);
                let under = bed.under([x, middle[1], z]);
                let top = under.map_or(f64::NEG_INFINITY, |u| u.ground.max(u.water));
                self.tops.push(middle[1] + top);
            }
        }
    }
    /// Whether what lies within `reach` of a place may be in the ground or the water, if no
    /// slope is steeper than 45 degrees.
    fn near(&self, at: Vec3, reach: f64) -> bool {
        let [x, z] = [(0, 0), (2, 1)].map(|(k, n)| {
            (((at[k] - self.low[n]) / self.side).max(0.) as usize).min(self.count[n] - 1)
        });
        let top = self.tops[z * self.count[0] + x];
        at[1] - 2. * reach < top + std::f64::consts::FRAC_1_SQRT_2 * self.side
    }
}

/// One look of one thing.
struct Hand<'a> {
    tick: u32,
    coat: &'a mut Coat,
    surface: &'a Surface,
    motion: Motion,
    span: f64,
    books: &'a mut Dipped,
}
impl Hand<'_> {
    fn place(&self, at: [f32; 3]) -> Vec3 {
        let arm = rotate(self.motion.turn, at.map(f64::from));
        add(self.motion.at, arm)
    }
    /// Returns whether any of it is in the ground or in water.
    fn tile(&mut self, place: usize, floor: &Floor, bed: &mut impl Bed) -> bool {
        let (middle, reach) = self.surface.balls[place];
        let was = self.coat.dips[place];
        let middle = self.place(middle);
        if (was.ground | was.water) == 0 {
            // What lies flat reaches down less far than what stands. The ground may slope by
            // 45 degrees, and what sticks to the thing gets there first.
            let front = &self.surface.fronts[place];
            let faces = rotate(self.motion.turn, front.out.map(f64::from))[1];
            let stands = (1. - faces * faces).max(0.).sqrt() + f64::from(front.spread);
            let reach = f64::from(reach);
            let deep = reach * (1. + stands.min(1.)) + f64::from(BITES[0]);
            let near = |u: Under| u.ground.max(u.water) > -deep;
            if !floor.near(middle, 0.5 * deep) || !bed.under(middle).is_some_and(near) {
                return false;
            }
        }
        let first = place * TEXELS;
        let mut new = Dip {
            deep: was.deep,
            ..Dip::default()
        };
        for quarter in 0..4 {
            self.quarter(first, quarter, was, &mut new, bed);
        }
        if new.ground == 0 {
            new.deep = 0.;
        }
        self.coat.dips[place] = new;
        if new.water != 0 {
            self.drown(place, new.water, middle, bed);
        }
        new.ground | new.water != 0
    }
    /// Four by four texels, which ask the ground together.
    fn quarter(&mut self, first: usize, n: usize, was: Dip, new: &mut Dip, bed: &mut impl Bed) {
        let texels: [usize; 16] =
            std::array::from_fn(|k| n / 2 * 32 + n % 2 * 4 + k / 4 * 8 + k % 4);
        let there = |i: &&usize| self.surface.spots[first + **i].area > 0.;
        let Some(start) = texels.iter().find(there) else {
            return;
        };
        let start = self.surface.spots[first + start].at;
        let middle = self.place(start);
        let Some(under) = bed.under(middle) else {
            return;
        };
        let (mut parts, mut comes_out) = (0u64, 0u64);
        for i in texels.iter().filter(there) {
            let spot = first + i;
            let here = self.surface.spots[spot];
            let at = self.place(here.at);
            // Parts of the surface that lie far apart may share a tile.
            let apart = sub(at, middle);
            let far = norm(apart) > 10. * self.surface.pitch;
            let (under, down) = if far {
                (bed.under(at).unwrap_or(under), 0.)
            } else {
                (under, apart[1])
            };
            let faces = -rotate(self.motion.turn, here.out.map(f64::from))[1];
            let thick = f64::from(self.coat.deep(spot as u32)) * faces.max(0.);
            let [ground, water] = [under.ground - down + thick, under.water - down];
            let bit = 1u64 << i;
            if ground > 0. {
                new.ground |= bit;
                new.deep = new.deep.max(ground as f32);
                if was.ground & bit != 0 {
                    let slides = norm(velocity(&self.motion, at)) * self.span / SLIDES;
                    let dice = chance([self.tick, spot as u32, 50, 0]);
                    if f64::from(dice) < 1. - (-slides).exp() {
                        parts |= bit;
                    }
                }
            } else {
                if was.ground & bit != 0 {
                    parts |= bit;
                }
                if water > 0. {
                    new.water |= bit;
                } else if was.water & bit != 0 {
                    comes_out |= bit;
                }
            }
        }
        if parts != 0 {
            let deep = was.deep.max(new.deep);
            // What has left the ground by now leaves some there, and not where it is.
            let into = under.ground.min(0.) - f64::from(BITES[1]);
            let ground = [middle[0], middle[1] + into, middle[2]];
            self.part(first, &texels, parts, ground, deep, bed);
        }
        if comes_out != 0 {
            self.wet(first, &texels, comes_out, middle, under, bed);
        }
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
        // Under a thin layer lies something firm, and it holds on to it as rubber does.
        let firm = ground.soil + ground.snow < 0.5 * bites;
        let packs = packing(&ground);
        let alone = ground.state(self.coat.base(), self.coat.habits(), celsius);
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
            let here = state(self.coat.base());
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

    /// A film of water stays on what comes out of it.
    fn wet(
        &mut self,
        first: usize,
        texels: &[usize; 16],
        which: u64,
        at: Vec3,
        under: Under,
        bed: &mut impl Bed,
    ) {
        let speed = norm(sub(velocity(&self.motion, at), under.flow));
        let layer = film(speed as f32, norm(self.motion.pull) as f32);
        let unit = self.surface.unit();
        // Water, and the soil in it.
        let share: [f64; STUFFS] = std::array::from_fn(|k| match k {
            0..4 => under.murk[k],
            _ => f64::from(u8::from(k == Stuff::Water as usize)),
        });
        let mut wants = [[0u64; STUFFS]; 16];
        let mut due = [0u64; STUFFS];
        for (want, i) in wants.iter_mut().zip(texels) {
            if which >> i & 1 == 0 {
                continue;
            }
            let spot = first + i;
            let kg = f64::from(layer * self.surface.uneven[spot] * self.surface.spots[spot].area);
            for (k, want) in want.iter_mut().enumerate().filter(|(k, _)| share[*k] > 0.) {
                let dice = f64::from(chance([self.tick, spot as u32, 52, k as u32]));
                *want = (kg * share[k] / unit + dice) as u64;
                due[k] += *want;
            }
        }
        let came = self.ask(bed, at, due);
        let mut left = came;
        for (want, i) in wants.iter().zip(texels) {
            for (k, stuff) in ALL.into_iter().enumerate().filter(|(k, _)| want[*k] > 0) {
                let get = (want[k] * came[k]).div_ceil(due[k].max(1)).min(left[k]) as u32;
                let over = self.coat.put((first + i) as u32, stuff, get, stuff.loose());
                left[k] -= u64::from(get - over);
            }
        }
        self.hand_back(bed, at, left);
    }

    /// Water soaks into what it covers, and wears it off where it streams past.
    fn drown(&mut self, place: usize, which: u64, at: Vec3, bed: &mut impl Bed) {
        if !self.coat.has_washable(place) {
            return;
        }
        let Some(under) = bed.under(at) else { return };
        let speed = norm(sub(velocity(&self.motion, at), under.flow)) as f32;
        // Skin friction plus bluff-body wake/impingement agitation when moving through water
        // (e.g. boots stepping through a puddle). Still water (speed == 0) produces zero shear.
        let rubs = 0.5 * Stuff::Water.density() * (DRAG + 0.25) * speed * speed;
        let [bears, takes] = WEARS;
        let span = self.span as f32;
        let wears = self.coat.habits().washes * takes * (rubs / bears - 1.).max(0.) * span;
        let unit = self.surface.unit();
        let (mut soaks, mut gone) = ([0u64; STUFFS], [0u64; STUFFS]);
        let mut wants = [0u32; TEXELS];
        for (i, want) in wants.iter_mut().enumerate() {
            let spot = (place * TEXELS + i) as u32;
            let stock = self.coat.stock(spot);
            let dry: f32 = stock.kg[..Stuff::Ice as usize].iter().sum::<f32>()
                + stock.kg[Stuff::Soot as usize];
            if which >> i & 1 == 0 || dry <= 0. {
                continue;
            }
            let area = self.surface.spots[spot as usize].area;
            let steps = |kg: f32, salt: u32| {
                let dice = f64::from(chance([self.tick, spot, 53, salt]));
                (f64::from(kg * area) / unit + dice) as u32
            };
            let mut full = stock;
            full.kg[Stuff::Water as usize] += dry;
            let state = full.state(self.coat.base(), self.coat.habits(), 0.);
            let room = (dry - state.free).max(0.);
            *want = steps(room.min(SOAKS * span), 9);
            soaks[Stuff::Water as usize] += u64::from(*want);
            let share = wears / dry;
            for (k, stuff) in ALL.into_iter().enumerate().take(Stuff::Ice as usize) {
                let off = steps((share * stock.kg[k]).min(stock.kg[k]), k as u32);
                if off > 0 && share > 0. {
                    gone[k] += u64::from(self.coat.take(spot, stuff, off));
                }
            }
            let soot = Stuff::Soot as usize;
            if stock.kg[soot] > 0. && share > 0. {
                let off = steps(
                    (0.25 * share * stock.kg[soot]).min(stock.kg[soot]),
                    soot as u32,
                );
                if off > 0 {
                    gone[soot] += u64::from(self.coat.take(spot, Stuff::Soot, off));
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
