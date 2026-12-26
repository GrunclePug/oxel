//! Lumps and splashes that hit a thing in one place.
use crate::{
    coat::{Coat, Motion},
    surface::{Surface, TEXELS, chances, way},
    touch::velocity,
};
use oxel_matter::coating::{ALL, STUFFS, Stock, Stuff};
use oxel_systems::GRAVITY as G;
use oxel_systems::math::{Vec3, add, cross, dot, inverse, norm, scale, sub};

/// A splat has to hold on this many times its weight to stay where it hits, or the blow
/// shakes it off again.
const HOLDS: f32 = 2.;
/// What is slower than this against the thing has already met it, m/s.
const LIES: f64 = 0.5;
/// A wet clod flattens to so many times its width where it hits. Nobody has measured that
/// for mud, only for smoother pastes, which spread to two to five times (Luu and Forterre
/// 2009).
const FLATTENS: i32 = 3;
/// More pieces than this come down as larger ones.
const SPLATS: usize = 32;

/// Something that comes flying and meets a thing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lump {
    /// Where and how fast, in the axes of the place, m and m/s.
    pub at: Vec3,
    pub velocity: Vec3,
    /// Width of the crowd that its pieces are in, and of one piece, m.
    pub wide: f64,
    pub piece: f64,
    /// By [`Stuff`].
    pub kg: [f64; STUFFS],
}

/// Let a lump hit a thing. Its pieces come down as splats around the place that it hits, on
/// the sides that look towards where it came from, and what holds on stays. Returns the kg
/// that did not stay, by [`Stuff`]. `within` is how far in m from the surface it may be, for
/// things whose solid shape is coarser than what one sees.
pub fn splash(coat: &mut Coat, motion: &Motion, lump: &Lump, within: f64) -> [f64; STUFFS] {
    let surface = coat.surface().clone();
    let own = inverse(motion.turn, sub(lump.at, motion.at));
    let comes = sub(velocity(motion, lump.at), lump.velocity);
    let speed = norm(comes);
    let loose: [f64; STUFFS] = std::array::from_fn(|k| {
        lump.kg[k] / (f64::from(ALL[k].density()) * f64::from(ALL[k].loose()))
    });
    let room: f64 = loose[..Stuff::Ice as usize].iter().sum::<f64>();
    let room = room.max(loose[Stuff::Water as usize]);
    if room <= 0. {
        return lump.kg;
    }
    let pitch = surface.pitch;
    let all = u32::MAX;
    let (from, bit, hit) = if speed > LIES {
        let from = scale(inverse(motion.turn, comes), 1. / speed);
        let bit = way(from.map(|v| v as f32));
        // It goes on from where it is until it meets the surface.
        let steps = (2. * within / pitch).ceil().max(1.) as usize;
        let hit = (0..=steps).find_map(|k| {
            let at = add(own, scale(from, within - k as f64 * pitch));
            let near = surface.near(at, pitch)?;
            looks(&surface, near, from, bit).then_some(near)
        });
        (from, bit, hit)
    } else {
        let hit = surface.near(own, within);
        let out = hit.map_or([0.; 3], |i| surface.spots[i as usize].out.map(f64::from));
        (out, all, hit)
    };
    let Some(hit) = hit else { return lump.kg };
    let middle = surface.spots[hit as usize];
    let (tick, salt) = (coat.count(), lump.at[0].to_bits() as u32);
    let ball = std::f64::consts::PI / 6. * lump.piece.max(1e-3).powi(3);
    let count = ((room / ball).ceil() as usize).clamp(1, SPLATS);
    let dice: [[f32; 4]; SPLATS] = std::array::from_fn(|i| chances([tick, i as u32, salt, 61]));
    // Many are small and a few are large.
    let weigh = |i: usize| 0.1 + f64::from(dice[i][0]).powi(4);
    let sum: f64 = (0..count).map(weigh).sum();
    let unit = surface.unit();
    let mut left = lump.kg.map(|kg| (kg / unit + 1e-6) as u64);
    let given = left;
    let mut due = [0.; STUFFS];
    let mut stays = [0u64; STUFFS];
    let across = across(middle.out.map(f64::from));
    for (i, dice) in dice.iter().enumerate().take(count) {
        let share = weigh(i) / sum;
        let off = |k: usize| f64::from(dice[1 + k] - 0.5) * lump.wide;
        let at = if count == 1 {
            middle.at.map(f64::from)
        } else {
            let along = add(scale(across[0], off(0)), scale(across[1], off(1)));
            add(middle.at.map(f64::from), along)
        };
        let part: [u64; STUFFS] = std::array::from_fn(|k| {
            due[k] += share * given[k] as f64;
            let last = i + 1 == count;
            let steps = if last {
                left[k]
            } else {
                (due[k] as u64).min(left[k])
            };
            due[k] -= steps as f64;
            left[k] -= steps;
            steps
        });
        let reach = 0.5 * f64::from(FLATTENS) * (share * room / ball).cbrt() * lump.piece;
        // The surface curves away from the plane that it is thrown on.
        let near = surface.near(
            at,
            2. * pitch + 0.25 * norm(sub(at, middle.at.map(f64::from))),
        );
        let Some(near) = near.filter(|i| looks(&surface, *i, from, bit)) else {
            continue;
        };
        let volume = share * room;
        let done = splat(coat, &surface, near, (from, bit), reach, volume, part);
        for (sum, steps) in stays.iter_mut().zip(done) {
            *sum += steps;
        }
    }
    std::array::from_fn(|k| {
        let rest = lump.kg[k] - stays[k] as f64 * unit;
        if rest.abs() < 1e-9 * unit { 0. } else { rest }
    })
}
/// Whether a texel looks to where something comes from and nothing is in the way.
fn looks(surface: &Surface, spot: u32, from: Vec3, bit: u32) -> bool {
    let i = spot as usize;
    surface.open[i] & bit != 0 && dot(surface.spots[i].out.map(f64::from), from) > 0.
}
/// Two unit vectors at right angles to a third and to each other.
fn across(out: Vec3) -> [Vec3; 2] {
    let least = (0..3).fold(0, |a, b| if out[b].abs() < out[a].abs() { b } else { a });
    let mut axis = [0.; 3];
    axis[least] = 1.;
    let first = cross(out, axis);
    let first = scale(first, 1. / norm(first).max(1e-12));
    [first, cross(out, first)]
}

/// One piece that comes down around a texel, thickest in its middle. Returns the steps that
/// stay.
fn splat(
    coat: &mut Coat,
    surface: &Surface,
    near: u32,
    (from, bit): (Vec3, u32),
    reach: f64,
    room: f64,
    steps: [u64; STUFFS],
) -> [u64; STUFFS] {
    let middle = surface.spots[near as usize].at.map(f64::from);
    let reach = reach.max(0.5 * surface.pitch);
    let mut patch: Vec<(u32, f64)> = surface
        .within(middle, reach)
        .filter(|spot| looks(surface, *spot, from, bit))
        .map(|spot| {
            let here = surface.spots[spot as usize];
            let off = norm(sub(here.at.map(f64::from), middle)) / reach;
            (spot, f64::from(here.area) * (1.1 - off * off))
        })
        .collect();
    if patch.is_empty() {
        patch.push((near, 1.));
    }
    patch.sort_unstable_by_key(|(spot, _)| *spot);
    let own = |spot: &u32| f64::from(surface.spots[*spot as usize].area);
    let area: f64 = patch.iter().map(|(spot, _)| own(spot)).sum();

    // What it is like once it lies there says how much of it stays.
    let unit = surface.unit();
    let kg = steps.map(|s| s as f64 * unit);
    let soil: f64 = kg[..4].iter().sum();
    let snow = kg[Stuff::Snow as usize];
    let snow = snow / f64::from(Stuff::Snow.density() * Stuff::Snow.loose());
    let soil_room = if soil > 0. { room - snow } else { 0. };
    let pores = (soil_room - soil / f64::from(Stuff::Mud.density())).max(0.);
    let water = kg[Stuff::Water as usize];
    let paste = water > 0.25 * pores * f64::from(Stuff::Water.density());
    let layer = Stock {
        kg: kg.map(|kg| (kg / area) as f32),
        soil: (soil_room / area) as f32,
        snow: (snow / area) as f32,
        set: f32::from(paste),
    };
    let state = layer.state(coat.base(), coat.habits(), coat.celsius(near));
    let holds = state.sticks > HOLDS * state.mass * G as f32;
    let dust = (state.clings(G as f32) / state.mass.max(1e-9)).min(1.);
    if !holds {
        // What clings by itself lies evenly.
        patch
            .iter_mut()
            .for_each(|(spot, weight)| *weight = own(spot));
    }
    let sum: f64 = patch.iter().map(|(_, weight)| weight).sum();
    let mut stays = [0; STUFFS];
    for (k, stuff) in ALL.into_iter().enumerate() {
        let share = match stuff {
            _ if holds || stuff == Stuff::Water => 1.,
            Stuff::Dirt | Stuff::Mud => f64::from(dust),
            _ => 0.,
        };
        let steps = (steps[k] as f64 * share + 1e-6).floor();
        if steps < 1. {
            continue;
        }
        // Whole steps that add up, however many texels share them.
        let (mut done, mut weight) = (0., 0.);
        for (spot, part) in &patch {
            weight += part;
            let until = (steps * weight / sum + 1e-9).floor().min(steps);
            let mut due = (until - done) as u32;
            done = until;
            if !holds && stuff.is_soil() {
                // No more clings than that, however many pieces come.
                let has: f32 = coat.stock(*spot).kg[..4].iter().sum();
                let more = f64::from(coat.habits().dusty() - has).max(0.) * own(spot);
                due = due.min((more / unit) as u32);
            }
            if due > 0 {
                let over = coat.put(*spot, stuff, due, stuff.loose());
                stays[k] += u64::from(due - over);
            }
        }
    }
    if paste {
        for (spot, _) in &patch {
            coat.set(*spot, 1.);
        }
    }
    stays
}

/// A round cloud of matter as fine as dust, denser in the middle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Puff {
    /// Its middle in the axes of the place, m.
    pub at: Vec3,
    /// How far from there it has thinned to 0.61 of that, m.
    pub sigma: f64,
    /// All that is in it, by [`Stuff`].
    pub kg: [f64; STUFFS],
}

/// Let a cloud leave some of itself on all of a thing that it touches: what floats in the
/// nearest `beside` m of its air on every side, since grains so fine follow the air around,
/// and in the nearest `above` m over it. Dry dust adds up until no more clings. Returns the
/// kg that stay, by [`Stuff`].
pub fn settle(
    coat: &mut Coat,
    motion: &Motion,
    puff: &Puff,
    [beside, above]: [f64; 2],
) -> [f64; STUFFS] {
    /// Beyond so many deviations nothing is left to speak of.
    const ENDS: u8 = 3;
    let mut stays = [0.; STUFFS];
    let surface = coat.surface().clone();
    let own = inverse(motion.turn, sub(puff.at, motion.at));
    let far = f64::from(ENDS) * puff.sigma;
    if puff.sigma <= 0. || beside + above <= 0. || norm(own) > far + surface.reach() {
        return stays;
    }
    let unit = surface.unit();
    let middle = 1. / (std::f64::consts::TAU.sqrt() * puff.sigma).powi(3);
    let up = inverse(motion.turn, [0., 1., 0.]);
    let mut left = puff.kg.map(|kg| (kg / unit) as u32);
    let tick = coat.count();
    let salt = (puff.at[0].to_bits() ^ puff.at[2].to_bits()) as u32;
    let most = coat.habits().dusty();
    for (place, (at, reach)) in surface.balls.iter().enumerate() {
        let off = norm(sub(at.map(f64::from), own));
        if surface.fronts[place].area <= 0. || off > far + f64::from(*reach) {
            continue;
        }
        let share = middle * (-0.5 * (off / puff.sigma).powi(2)).exp() / unit;
        let first = place * TEXELS;
        for (i, here) in surface.spots[first..first + TEXELS].iter().enumerate() {
            let (spot, area) = (first + i, f64::from(here.area));
            if area <= 0. {
                continue;
            }
            let high = dot(here.out.map(f64::from), up).max(0.);
            let share = share * area * (beside + above * high);
            let has = coat.stock(spot as u32);
            let dry = has.kg[Stuff::Water as usize] <= 0. && has.kg[Stuff::Snow as usize] <= 0.;
            if dry && has.kg[..4].iter().sum::<f32>() >= most {
                continue;
            }
            let dice = chances([tick, spot as u32, salt, 60]);
            for (k, stuff) in ALL
                .into_iter()
                .enumerate()
                .filter(|(k, _)| puff.kg[*k] > 0.)
            {
                let steps = (puff.kg[k] * share + f64::from(dice[k % 4])) as u32;
                let steps = steps.min(left[k]);
                if steps > 0 {
                    left[k] -= steps;
                    let over = coat.put(spot as u32, stuff, steps, stuff.loose());
                    stays[k] += f64::from(steps - over) * unit;
                }
            }
        }
    }
    stays
}
