//! Lumps and splashes that hit a thing in one place.
use crate::{
    coat::{Coat, Motion},
    surface::{Surface, chance, chances, way},
    touch::velocity,
};
use oxel_matter::coating::{ALL, STUFFS, Stock, Stuff};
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
/// Only what is as fine as silt clings by itself, a quarter of a dry soil: 18 to 29 % of
/// graded dirt roads (AP-42, table 13.2.2-1). Its crumbs jump off.
const SILT: f32 = 0.25;
/// Places all over a square have a variance of its side squared over this.
const EVEN: u8 = 12;
/// One piece of so many flies the farthest from the middle, 2.8 deviations.
const LAST: u8 = 50;
/// What comes in lower than this (sine) skids no further.
const LOW: f64 = 0.25;
/// One looks for a surface along a way in strides of so many texels, for texels as near as so
/// many. Where the way goes through, the next stop is half a stride away at most and the next
/// texel half a diagonal, which makes 1.03.
const STRIDE: f64 = 1. + 0.5;
const SEES: f64 = 1. + 0.25;
/// A crowd that flies past is followed on so many ways.
const WAYS: u32 = 2;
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
        let steps = (2. * within / (STRIDE * pitch)).ceil().max(1.) as usize;
        let hit = (0..=steps).find_map(|k| {
            let at = add(own, scale(from, within - k as f64 * STRIDE * pitch));
            let near = surface
                .crowds(at)
                .then(|| surface.near(at, SEES * pitch))??;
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
    let ball = std::f64::consts::FRAC_PI_6 * lump.piece.max(1e-3).powi(3);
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
    // The crowd is round around its way, so it lies in a long patch where it comes in low.
    let out = middle.out.map(f64::from);
    let across = across(if speed > LIES { from } else { out });
    let slants = dot(from, out).max(LOW);
    for (i, dice) in dice.iter().enumerate().take(count) {
        let share = weigh(i) / sum;
        let at = if count == 1 {
            middle.at.map(f64::from)
        } else {
            // As wide as an even crowd, but without an edge (Box and Muller 1958).
            let [far, turn] = [1, 2].map(|k| f64::from(dice[k]));
            let far = far.max(1. / f64::from(LAST));
            let far = lump.wide * (-2. * far.ln() / f64::from(EVEN)).sqrt();
            let (sin, cos) = (std::f64::consts::TAU * turn).sin_cos();
            let off = add(scale(across[0], far * cos), scale(across[1], far * sin));
            let off = sub(off, scale(from, dot(off, out) / slants));
            add(middle.at.map(f64::from), off)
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
        // As many small ones cover more than one large one of their weight, side by side as
        // far as their crowd reaches.
        let many = (share * room / ball).max(1e-9);
        let one = 0.5 * f64::from(FLATTENS) * lump.piece;
        let heap = one * many.cbrt();
        let reach = (one * many.sqrt()).min(0.5 * lump.wide).max(heap);
        // The surface curves away from the plane that it is thrown on.
        let near = surface.near(
            at,
            2. * pitch + 0.25 * norm(sub(at, middle.at.map(f64::from))),
        );
        let Some(near) = near.filter(|i| looks(&surface, *i, from, bit)) else {
            continue;
        };
        let volume = share * room;
        let hits = (from, bit, norm(motion.pull) as f32);
        let salt = [tick, salt.wrapping_add(i as u32)];
        let done = splat(
            coat,
            &surface,
            near,
            hits,
            (reach, many, salt),
            volume,
            part,
        );
        for (sum, steps) in stays.iter_mut().zip(done) {
            *sum += steps;
        }
    }
    std::array::from_fn(|k| {
        let rest = lump.kg[k] - stays[k] as f64 * unit;
        if rest.abs() < 1e-9 * unit { 0. } else { rest }
    })
}
/// Let a crowd of pieces fly past a thing. `motion` and the places are those of now, and the
/// pieces have been on their way for `dt` seconds. Those that meet its surface on that hit it
/// there, whatever they come from. Returns the kg that fly on, by [`Stuff`].
pub fn pass(coat: &mut Coat, motion: &Motion, lump: &Lump, dt: f64) -> [f64; STUFFS] {
    let surface = coat.surface().clone();
    let own = inverse(motion.turn, sub(lump.at, motion.at));
    let comes = sub(velocity(motion, lump.at), lump.velocity);
    let way = norm(comes) * dt;
    // Whether a place is no farther than that from the box around it.
    let near = |own: Vec3, far: f64| {
        (0..3).all(|k| {
            let [low, high] = [surface.low[k], surface.high[k]].map(f64::from);
            (low - far..high + far).contains(&own[k])
        })
    };
    if way <= 0. || !near(own, lump.wide + way) {
        return lump.kg;
    }
    let (tick, salt) = (coat.count(), lump.at[0].to_bits() as u32);
    let count = if lump.wide > surface.pitch { WAYS } else { 1 };
    let part = 1. / f64::from(count);
    let mut rest = [0.; STUFFS];
    for i in 0..count {
        let dice = chances([tick, i, salt, 63]);
        let off = [0, 1, 2].map(|k| lump.wide * (f64::from(dice[k]) - 0.5));
        if !near(add(own, inverse(motion.turn, off)), way) {
            rest = std::array::from_fn(|k| rest[k] + part * lump.kg[k]);
            continue;
        }
        let one = Lump {
            // Halfway, so that the way reaches as far to both sides.
            at: add(add(lump.at, off), scale(comes, 0.5 * dt)),
            wide: 0.5 * lump.wide,
            kg: lump.kg.map(|kg| part * kg),
            ..*lump
        };
        let left = splash(coat, motion, &one, 0.5 * way);
        rest = std::array::from_fn(|k| rest[k] + left[k]);
    }
    rest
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

/// One piece that comes down around a texel, or as many as lie side by side there, thickest
/// in the middle: from where, and under which gravity. Returns the steps that stay.
fn splat(
    coat: &mut Coat,
    surface: &Surface,
    near: u32,
    (from, bit, gravity): (Vec3, u32, f32),
    (reach, many, [tick, salt]): (f64, f64, [u32; 2]),
    room: f64,
    steps: [u64; STUFFS],
) -> [u64; STUFFS] {
    let middle = surface.spots[near as usize].at.map(f64::from);
    // A drop leaves a mark as long, against its width, as one over the sine of the angle at
    // which it comes in (Balthazard and others 1939), and of the same area.
    let out = surface.spots[near as usize].out.map(f64::from);
    let sine = dot(from, out).clamp(LOW, 1.);
    let slides = sub(from, scale(out, dot(from, out)));
    let slides = scale(slides, 1. / norm(slides).max(1e-9));
    let round = |off: Vec3| {
        let along = dot(off, slides);
        let across = (dot(off, off) - along * along).max(0.).sqrt();
        (across / sine.sqrt()).hypot(along * sine.sqrt())
    };
    let reach = reach.max(0.5 * surface.pitch);
    // Some texels get more of many pieces than others.
    let spreads = |spot: u32| {
        let dice = f64::from(chance([tick, spot, salt, 62])).max(1e-3);
        if many > 1. { 0.5 - 0.5 * dice.ln() } else { 1. }
    };
    let mut patch: Vec<(u32, f64)> = surface
        .within(middle, reach / sine.sqrt())
        .filter(|spot| looks(surface, *spot, from, bit))
        .filter_map(|spot| {
            let here = surface.spots[spot as usize];
            let off = round(sub(here.at.map(f64::from), middle)) / reach;
            let area = f64::from(here.area);
            (off <= 1.).then(|| (spot, area * (1. - off * off + 0.1) * spreads(spot)))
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
    let holds = state.sticks > HOLDS * state.mass * gravity;
    let dust = SILT * (state.clings(gravity) / state.mass.max(1e-9)).min(1.);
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
            _ if holds || stuff == Stuff::Water || stuff == Stuff::Soot => 1.,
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
                let more = f64::from(coat.habits().dusty(gravity) - has).max(0.) * own(spot);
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
