//! Lumps and splashes that hit a thing in one place.
use crate::{
    coat::{Coat, Motion},
    surface::{Surface, chances, way},
    touch::velocity,
};
use oxel_soil::matter::coating::{ALL, STUFFS, Stock, Stuff};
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
/// Little more than a flattened clod stays on an already wet patch.
/// Estimate in metres from the pickup loads in the field trial (README).
const CAKE: f64 = 0.0092;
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
const WAYS: u32 = 1;
/// More pieces than this come down as larger ones.
const SPLATS: usize = 10;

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
    splash_hit(coat, motion, lump, within).0
}
/// Like [`splash`], also reporting whether wet paste hit a caked patch and had excess turned away.
pub fn splash_hit(
    coat: &mut Coat,
    motion: &Motion,
    lump: &Lump,
    within: f64,
) -> ([f64; STUFFS], bool) {
    let surface = coat.surface().clone();
    splash_with(coat, &surface, motion, lump, within, SPLATS)
}
fn splash_with(
    coat: &mut Coat,
    surface: &Surface,
    motion: &Motion,
    lump: &Lump,
    within: f64,
    max_splats: usize,
) -> ([f64; STUFFS], bool) {
    let own = inverse(motion.turn, sub(lump.at, motion.at));
    let comes = sub(velocity(motion, lump.at), lump.velocity);
    let speed = norm(comes);
    let from = if speed > LIES {
        scale(inverse(motion.turn, comes), 1. / speed)
    } else {
        [0.; 3]
    };
    splash_local(
        coat,
        surface,
        motion,
        lump,
        (own, from, speed),
        within,
        max_splats,
    )
}
fn splash_local(
    coat: &mut Coat,
    surface: &Surface,
    motion: &Motion,
    lump: &Lump,
    (own, from, speed): (Vec3, Vec3, f64),
    within: f64,
    max_splats: usize,
) -> ([f64; STUFFS], bool) {
    // Pure dry coarse sand/gravel without water, fines, snow, or soot cannot stick.
    if lump.kg[Stuff::Water as usize] <= 0.
        && lump.kg[Stuff::Dirt as usize] <= 0.
        && lump.kg[Stuff::Mud as usize] <= 0.
        && lump.kg[Stuff::Snow as usize] <= 0.
        && lump.kg[Stuff::Ice as usize] <= 0.
        && lump.kg[Stuff::Soot as usize] <= 0.
    {
        return (lump.kg, false);
    }
    let pitch = surface.pitch;
    let all = u32::MAX;
    let (from, bit, hit) = if speed > LIES {
        let Some([t_lo, t_hi]) = surface.hits_box(own, from, -within, within, SEES * pitch) else {
            return (lump.kg, false);
        };
        let bit = way(from.map(|v| v as f32));
        // It goes on from where it enters the box until it meets the surface.
        let stride = STRIDE * pitch;
        let span = (t_hi - t_lo).max(0.);
        let steps = (span / stride).ceil() as usize;
        let mut hit = None;
        let mut k = 0;
        while k <= steps {
            let t = (t_hi - k as f64 * stride).max(t_lo);
            let at = add(own, scale(from, t));
            if !surface.crowds(at) {
                // An empty cell's 3x3x3 neighbourhood is at least 4 pitches from any texel,
                // and SEES is 1.25 pitches, so advancing two strides (3 pitches) cannot skip a hit.
                k += 2;
                continue;
            }
            if let Some(near) = surface.near_crowded(at, SEES * pitch)
                && looks(surface, near, from, bit)
            {
                hit = Some(near);
                break;
            }
            k += 1;
        }
        (from, bit, hit)
    } else {
        let hit = surface.near(own, within);
        let out = hit.map_or([0.; 3], |i| surface.spots[i as usize].out.map(f64::from));
        (out, all, hit)
    };
    let Some(hit) = hit else {
        return (lump.kg, false);
    };
    let loose: [f64; STUFFS] = std::array::from_fn(|k| {
        lump.kg[k] / (f64::from(ALL[k].density()) * f64::from(ALL[k].loose()))
    });
    let room: f64 = loose[..Stuff::Ice as usize].iter().sum::<f64>();
    let room = room.max(loose[Stuff::Water as usize]);
    if room <= 0. {
        return (lump.kg, false);
    }
    let middle = surface.spots[hit as usize];
    let (tick, salt) = (coat.count(), lump.at[0].to_bits() as u32);
    let ball = std::f64::consts::FRAC_PI_6 * lump.piece.max(1e-3).powi(3);
    // Tiny road crumbs (< ~2 g) need at most 2 splats; mud clods keep all SPLATS.
    let cap = max_splats.min(SPLATS);
    let size_cap = if room < 1.5e-6 { cap.min(2) } else { cap };
    let count = ((room / ball).ceil() as usize).clamp(1, size_cap);
    let mut dice = [[0f32; 4]; SPLATS];
    for (i, slot) in dice.iter_mut().enumerate().take(count) {
        *slot = chances([tick, i as u32, salt, 61]);
    }
    // Many are small and a few are large.
    let weigh = |i: usize| 0.1 + f64::from(dice[i][0]).powi(4);
    let sum: f64 = (0..count).map(weigh).sum();
    let unit = surface.unit();
    let mut left = lump.kg.map(|kg| (kg / unit + 1e-6) as u64);
    let given = left;
    let mut due = [0.; STUFFS];
    let mut stays = [0u64; STUFFS];
    let mut caked = false;
    // The crowd is round around its way, so it lies in a long patch where it comes in low.
    let mid = middle.at.map(f64::from);
    let out = middle.out.map(f64::from);
    let across = across(if speed > LIES { from } else { out });
    let slants = dot(from, out).max(LOW);
    // Keep the continuous sub-texel impact point on the local tangent plane instead of snapping
    // to the nearest texel centre.
    let hit_at = {
        let off = sub(own, mid);
        let proj = if speed > LIES {
            sub(off, scale(from, dot(off, out) / slants))
        } else {
            sub(off, scale(out, dot(off, out)))
        };
        let dist = norm(proj);
        let cap = 0.5 * pitch;
        if dist > cap {
            add(mid, scale(proj, cap / dist))
        } else {
            add(mid, proj)
        }
    };
    for (i, dice) in dice.iter().enumerate().take(count) {
        let share = weigh(i) / sum;
        let at = if count == 1 {
            hit_at
        } else {
            // As wide as an even crowd, but without an edge (Box and Muller 1958).
            let [far, turn] = [1, 2].map(|k| f64::from(dice[k]));
            let far = far.max(1. / f64::from(LAST));
            let far = lump.wide * (-2. * far.ln() / f64::from(EVEN)).sqrt();
            let (sin, cos) = (std::f64::consts::TAU * turn).sin_cos();
            let off = add(scale(across[0], far * cos), scale(across[1], far * sin));
            let off = sub(off, scale(from, dot(off, out) / slants));
            add(hit_at, off)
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
        let near = if count == 1 {
            Some(hit)
        } else {
            surface
                .near(at, 2. * pitch + 0.25 * norm(sub(at, hit_at)))
                .filter(|i| looks(surface, *i, from, bit))
        };
        let Some(near) = near else {
            continue;
        };
        let volume = share * room;
        let hits = (from, bit, norm(motion.pull) as f32);
        let (done, turned_away) = splat(coat, surface, (near, at), hits, reach, volume, part);
        caked |= turned_away;
        for (sum, steps) in stays.iter_mut().zip(done) {
            *sum += steps;
        }
    }
    (
        std::array::from_fn(|k| {
            let rest = lump.kg[k] - stays[k] as f64 * unit;
            if rest.abs() < 1e-9 * unit { 0. } else { rest }
        }),
        caked,
    )
}
/// Let a crowd of pieces fly past a thing. `motion` and the places are those of now, and the
/// pieces have been on their way for `dt` seconds. Those that meet its surface on that hit it
/// there, whatever they come from. Returns the kg that fly on, by [`Stuff`].
pub fn pass(coat: &mut Coat, motion: &Motion, lump: &Lump, dt: f64) -> [f64; STUFFS] {
    pass_hit(coat, motion, lump, dt).0
}
/// Like [`pass`], also reporting whether wet paste hit a caked patch and had excess turned away.
pub fn pass_hit(coat: &mut Coat, motion: &Motion, lump: &Lump, dt: f64) -> ([f64; STUFFS], bool) {
    if lump.kg[Stuff::Water as usize] <= 0.
        && lump.kg[Stuff::Dirt as usize] <= 0.
        && lump.kg[Stuff::Mud as usize] <= 0.
        && lump.kg[Stuff::Snow as usize] <= 0.
        && lump.kg[Stuff::Ice as usize] <= 0.
        && lump.kg[Stuff::Soot as usize] <= 0.
    {
        return (lump.kg, false);
    }
    let surface = coat.surface().clone();
    let own = inverse(motion.turn, sub(lump.at, motion.at));
    let comes = sub(velocity(motion, lump.at), lump.velocity);
    let speed = norm(comes);
    let way = speed * dt;
    // Whether a place is no farther than that from the box around it.
    let near = |own: Vec3, far: f64| {
        (0..3).all(|k| {
            let [low, high] = [surface.low[k], surface.high[k]].map(f64::from);
            (low - far..high + far).contains(&own[k])
        })
    };
    if way <= 0. || !near(own, lump.wide + way) {
        return (lump.kg, false);
    }
    let from = scale(inverse(motion.turn, comes), 1. / speed);
    if surface
        .hits_box(own, from, 0., way, lump.wide + SEES * surface.pitch)
        .is_none()
    {
        return (lump.kg, false);
    }
    let (tick, salt) = (coat.count(), lump.at[0].to_bits() as u32);
    let count = if lump.wide > 2. * surface.pitch {
        WAYS
    } else {
        1
    };
    let max_splats = (SPLATS / count as usize).max(1);
    let part = 1. / f64::from(count);
    let mut rest = [0.; STUFFS];
    let mut caked = false;
    let has_spin = dot(motion.spin, motion.spin) > 1e-12;
    for i in 0..count {
        let (off, one_own_start) = if count == 1 && lump.wide <= 0. {
            ([0.; 3], own)
        } else {
            let dice = chances([tick, i, salt, 63]);
            let off = [0, 1, 2].map(|k| lump.wide * (f64::from(dice[k]) - 0.5));
            let off_local = inverse(motion.turn, off);
            (off, add(own, off_local))
        };
        if !near(one_own_start, way) {
            rest = std::array::from_fn(|k| rest[k] + part * lump.kg[k]);
            continue;
        }
        let one = Lump {
            // Halfway, so that the way reaches as far to both sides.
            at: add(add(lump.at, off), scale(comes, 0.5 * dt)),
            wide: lump.wide / f64::from(count).sqrt(),
            kg: lump.kg.map(|kg| part * kg),
            ..*lump
        };
        let (left, turned_away) = if has_spin {
            splash_with(coat, &surface, motion, &one, 0.5 * way, max_splats)
        } else {
            // With negligible spin, `comes` and `from` are identical across the offset.
            let one_own = add(one_own_start, scale(from, 0.5 * way));
            splash_local(
                coat,
                &surface,
                motion,
                &one,
                (one_own, from, speed),
                0.5 * way,
                max_splats,
            )
        };
        caked |= turned_away;
        rest = std::array::from_fn(|k| rest[k] + left[k]);
    }
    (rest, caked)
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

/// One piece that comes down at continuous place `at` around `near`, spreading its mass over
/// overlapping cells by the real area of its disc or elliptical streak along flight direction.
/// Returns the exact steps that stay and whether the wet cake limit turned excess away.
fn splat(
    coat: &mut Coat,
    surface: &Surface,
    (near, at): (u32, Vec3),
    (from, bit, gravity): (Vec3, u32, f32),
    reach: f64,
    room: f64,
    steps: [u64; STUFFS],
) -> ([u64; STUFFS], bool) {
    let anchor = surface.spots[near as usize].at.map(f64::from);
    // A drop leaves a mark as long, against its width, as one over the sine of the angle at
    // which it comes in (Balthazard and others 1939), and of the same area.
    let out = surface.spots[near as usize].out.map(f64::from);
    let middle = sub(at, scale(out, dot(sub(at, anchor), out)));
    let sine = dot(from, out).clamp(LOW, 1.);
    let root = sine.sqrt();
    let tang = sub(from, scale(out, dot(from, out)));
    let tlen = norm(tang);
    let (slides, side) = if tlen > 1e-9 {
        let s = scale(tang, 1. / tlen);
        (s, cross(out, s))
    } else {
        let [a, b] = across(out);
        (a, b)
    };
    let reach = reach.max(1e-4);
    let r_along = reach / root;
    let r_across = reach * root;
    let inv_along = 1. / r_along;
    let inv_across = 1. / r_across;
    let search = r_along + surface.pitch;
    let mut patch = std::mem::take(&mut coat.splat_buf);
    patch.clear();
    for spot in surface.within(middle, search) {
        if !looks(surface, spot, from, bit) {
            continue;
        }
        let here = surface.spots[spot as usize];
        let spot_area = f64::from(here.area);
        if spot_area <= 0. {
            continue;
        }
        let spot_out = here.out.map(f64::from);
        if dot(spot_out, out) < 0.25 {
            continue;
        }
        let spot_at = here.at.map(f64::from);
        let h = spot_area.sqrt();
        let d0 = sub(spot_at, middle);
        let d_along = dot(d0, slides);
        let d_side = dot(d0, side);
        if d_along.abs() > r_along + h || d_side.abs() > r_across + h {
            continue;
        }
        let u = d_along * inv_along;
        let v = d_side * inv_across;
        let r2 = u * u + v * v;
        let r = r2.sqrt();
        let margin = std::f64::consts::FRAC_1_SQRT_2 * h * inv_across;
        if r > 1. + margin {
            continue;
        }
        if r + margin <= 1. {
            let dome = (1. - r2).max(0.);
            if dome > 0. {
                patch.push((spot, spot_area, spot_area * dome));
            }
            continue;
        }
        let gx = u * inv_along;
        let gy = v * inv_across;
        let grad = (gx * gx + gy * gy).sqrt();
        let inside = if grad > 1e-12 {
            (1. - r) / grad
        } else {
            r_across
        };
        let frac = (0.5 + inside / h).clamp(0., 1.);
        if frac > 0. {
            let r_in = (r - 0.5 * h * grad).max(0.);
            let dome = 1. - (r_in * r_in).min(1.);
            if dome > 0. {
                patch.push((spot, spot_area * frac, spot_area * frac * dome));
            }
        }
    }
    if patch.is_empty() {
        let own_area = f64::from(surface.spots[near as usize].area).max(1e-9);
        patch.push((near, own_area, own_area));
    }
    patch.sort_unstable_by_key(|&(spot, _, _)| spot);
    let own = |spot: u32| f64::from(surface.spots[spot as usize].area);
    let covered: f64 = patch.iter().map(|&(_, overlap, _)| overlap).sum();
    let ellipse_area = std::f64::consts::PI * r_across * r_along;
    let area = covered.min(ellipse_area).max(1e-9);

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
        // What clings by itself lies evenly over its covered footprint.
        patch
            .iter_mut()
            .for_each(|(_, overlap, weight)| *weight = *overlap);
    }
    let sum: f64 = patch.iter().map(|&(_, _, weight)| weight).sum();
    // The adhesion test above concerns the incoming layer. Hitting that
    // same spot over and over cannot stack an unlimited depth of paste.
    // Compute the room left before any constituent lands, keeping the
    // same share of soil and water. The rest flies on with the parcel.
    let cakes = holds
        && paste
        && soil_room > 0.
        && kg[Stuff::Dirt as usize] + kg[Stuff::Mud as usize] > 0.5 * soil;
    if cakes {
        for &mut (spot, ref mut fraction, weight) in &mut patch {
            let room = (CAKE - f64::from(coat.soil_depth(spot))).max(0.) * own(spot);
            *fraction = (room * sum / (soil_room * weight).max(1e-30)).min(1.);
        }
    }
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
        for &(spot, fraction, part) in &patch {
            weight += part;
            let until = (steps * weight / sum + 1e-9).floor().min(steps);
            let mut due = (until - done) as u32;
            done = until;
            if cakes {
                due = (f64::from(due) * fraction) as u32;
            } else if !holds && stuff.is_soil() {
                // No more clings than that, however many pieces come.
                let has = coat.soil_kg(spot);
                let more = f64::from(coat.habits().dusty(gravity) - has).max(0.) * own(spot);
                due = due.min((more / unit) as u32);
            }
            if due > 0 {
                let over = coat.put(spot, stuff, due, stuff.loose());
                let put = due - over;
                stays[k] += u64::from(put);
                if paste && put > 0 {
                    coat.set(spot, 1.);
                }
            }
        }
    }
    coat.splat_buf = patch;
    let turned_away = cakes && stays.iter().zip(steps).any(|(&kept, had)| kept < had);
    (stays, turned_away)
}
