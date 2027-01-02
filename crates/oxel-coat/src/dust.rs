//! What settles on a thing out of the air around it, little by little and on all of it.
//!
//! A cloud touches thousands of tiles and leaves less than a step of weight on each. So
//! groups of tiles save up what comes to them. It counts as part of the coat from then on,
//! and lies on the surface as soon as one could see it.
use crate::{
    coat::{Coat, Motion},
    surface::{GROUP, STEP, Surface, TEXELS, chance, chances},
};
use oxel_soil::matter::coating::{ALL, STUFFS, Stuff};
use oxel_systems::math::{Vec3, add, dot, inverse, norm, scale, sub};

/// A group looks this often whether it has saved up enough, s.
const LAYS: f64 = 0.25;
/// That is one part in so many of the dust that clings to a clean surface, and of what lies
/// there already.
const ENOUGH: [u8; 2] = [200, 10];
/// One that is full of dust looks so many times less often.
const RARELY: u8 = 16;
/// The air behind a body goes round and round with it, as far as so many of its widths
/// (Grandemange, Gohlke and Cadot 2013, behind a box like a car). What gets in there comes
/// to all of its back.
const LEE: f64 = 1.4;
/// Variance of places all over a length, as a share of its square.
const EVEN: u8 = 12;
/// Slower air than this has no back side, m/s.
const CALM: f64 = 0.5;
/// Beyond so many deviations nothing is left of a cloud to speak of.
const ENDS: u8 = 3;

/// A round cloud of matter as fine as dust, denser in the middle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Puff {
    /// Its middle in the axes of the place, m.
    pub at: Vec3,
    /// How far from there it has thinned to 0.61 of that, m.
    pub sigma: f64,
    /// Of the air around the thing, m/s.
    pub wind: Vec3,
    /// All that is in it, by [`Stuff`].
    pub kg: [f64; STUFFS],
}

/// What a group of tiles has saved up.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Dose {
    /// By [`Stuff`], in steps of weight.
    pub steps: [u32; STUFFS],
    /// How much came from all sides and how much from above, against each other, and how
    /// that changes along the thing, 1/m.
    sides: f64,
    above: f64,
    leans: Vec3,
    /// The same for what the air behind the thing brought, to the sides that look that way.
    lee: Vec3,
    /// How many steps of dust the group could still hold when it last looked, and which
    /// share of it no more dust clings to.
    room: Option<f64>,
    full: f64,
    /// How often it does not look any more.
    skips: u8,
}

/// For each axis the side in the lee, as [`crate::Group::looks`] counts them, and which share
/// of a cloud a m³ of the air there holds. A thing that goes askew has more than one.
fn lees(surface: &Surface, own: Vec3, sigma: f64, flow: Vec3) -> [(usize, f64); 3] {
    let speed = norm(flow);
    let wide: Vec3 = std::array::from_fn(|k| f64::from(surface.high[k] - surface.low[k]));
    let middle: Vec3 = std::array::from_fn(|k| 0.5 * f64::from(surface.high[k] + surface.low[k]));
    std::array::from_fn(|k| {
        let side = 2 * k + usize::from(flow[k] < 0.);
        if speed < CALM {
            return (side, 0.);
        }
        // Mirrors and racks do not make it wider.
        let box_area = wide[(k + 1) % 3] * wide[(k + 2) % 3];
        let slim = (f64::from(surface.looks[side]) / box_area.max(1e-9))
            .min(1.)
            .sqrt();
        let long = LEE * slim * wide[(k + 1) % 3].min(wide[(k + 2) % 3]);
        let mut dense = (flow[k] / speed).powi(2);
        for n in 0..3 {
            let (length, shift) = if n == k {
                (long, 0.5 * (wide[k] + long) * flow[k].signum())
            } else {
                (slim * wide[n], 0.)
            };
            let spread = sigma * sigma + length * length / f64::from(EVEN);
            let off = own[n] - middle[n] - shift;
            dense *= (-0.5 * off * off / spread).exp() / (std::f64::consts::TAU * spread).sqrt();
        }
        (side, dense)
    })
}

/// Let a cloud leave some of itself on all of a thing that it touches: what floats in the
/// nearest `beside` m of its air on every side, since grains so fine follow the air around,
/// and in the nearest `above` m over it. Behind the thing the air mixes it, and what is in
/// the nearest `behind` m there comes to its back. Dry dust adds up until no more clings. Returns the
/// kg that stay, by [`Stuff`]. They show after the next steps of the coat.
pub fn settle(
    coat: &mut Coat,
    motion: &Motion,
    puff: &Puff,
    [beside, above, behind]: [f64; 3],
) -> [f64; STUFFS] {
    let mut grains = *puff;
    let water = std::mem::take(&mut grains.kg[Stuff::Water as usize]);
    let mut kept = if grains.kg == [0.; STUFFS] {
        [0.; STUFFS]
    } else {
        dust(coat, motion, &grains, [beside, above, behind])
    };
    if water > 0. && puff.sigma > 0. && beside + above > 0. {
        kept[Stuff::Water as usize] = mist(coat, motion, puff, beside, above);
    }
    kept
}

/// Only droplets in the cloud can wet the part of the surface facing
/// them. A recirculating wake transports fine dry dust much farther.
fn mist(coat: &mut Coat, motion: &Motion, puff: &Puff, beside: f64, above: f64) -> f64 {
    let surface = coat.surface().clone();
    let at = inverse(motion.turn, sub(puff.at, motion.at));
    let radius = f64::from(ENDS) * puff.sigma;
    if dot(at, at) > (surface.reach + radius).powi(2) {
        return 0.;
    }
    let water = puff.kg[Stuff::Water as usize];
    let unit = surface.unit();
    let all = (water / unit) as u64;
    if all == 0 {
        return 0.;
    }
    let up = inverse(motion.turn, [0., 1., 0.]);
    let density = water / (std::f64::consts::TAU.sqrt() * puff.sigma).powi(3);
    let tick = coat.count();
    let mut left = all;
    let mut hit = |spot: u32, scale: f64| -> bool {
        let p = surface.spots[spot as usize];
        let toward = sub(at, p.at.map(f64::from));
        let range = dot(toward, toward);
        let out = p.out.map(f64::from);
        if range > radius * radius
            || dot(out, toward) <= 0.
            || surface.open[spot as usize] & crate::way(toward.map(|v| v as f32)) == 0
        {
            return false;
        }
        let deep = beside + above * dot(up, out).max(0.);
        let near = density * (-0.5 * range / puff.sigma.powi(2)).exp();
        let kg = near * deep * f64::from(p.area) * scale;
        let steps = (kg / unit + f64::from(chance([tick, spot, 28, 0]))) as u32;
        let due = u64::from(steps).min(left) as u32;
        if due > 0 {
            left -= u64::from(due - coat.put(spot, Stuff::Water, due, 1.));
        }
        left == 0
    };
    if radius < 8. * surface.pitch {
        for spot in surface.within(at, radius) {
            if hit(spot, 1.) {
                break;
            }
        }
    } else {
        // The density varies slowly across a tile of a wide cloud.
        // Stratify across tiles, rotating samples so every texel keeps
        // the same unbiased expected deposition and exact conservation.
        let tile_stride: usize = if radius >= 16. * surface.pitch { 4 } else { 2 };
        let scale = (TEXELS * tile_stride) as f64;
        'groups: for group in &surface.groups {
            let (mid, reach) = group.ball;
            let off = sub(at, mid.map(f64::from));
            if dot(off, off) > (radius + f64::from(reach)).powi(2) {
                continue;
            }
            let tiles = &surface.order[group.tiles.clone()];
            if tiles.is_empty() {
                continue;
            }
            let start = if tile_stride > 1 {
                (chance([tick, tiles[0], 26, 0]) * tile_stride as f32) as usize
            } else {
                0
            };
            for &tile in tiles.iter().skip(start).step_by(tile_stride) {
                let front = &surface.fronts[tile as usize];
                if front.area <= 0. {
                    continue;
                }
                let (t_mid, t_reach) = surface.balls[tile as usize];
                let t_off = sub(at, t_mid.map(f64::from));
                let t_lim = radius + f64::from(t_reach);
                if dot(t_off, t_off) > t_lim * t_lim {
                    continue;
                }
                let first = tile * TEXELS as u32;
                let offset = (chance([tick, tile, 27, 0]) * TEXELS as f32) as u32;
                if hit(first + offset, scale) {
                    break 'groups;
                }
            }
        }
    }
    (all - left) as f64 * unit
}

fn dust(
    coat: &mut Coat,
    motion: &Motion,
    puff: &Puff,
    [beside, above, behind]: [f64; 3],
) -> [f64; STUFFS] {
    let mut stays = [0.; STUFFS];
    let surface = coat.surface().clone();
    let own = inverse(motion.turn, sub(puff.at, motion.at));
    let far = f64::from(ENDS) * puff.sigma;
    let own_d2 = dot(own, own);
    let max_reach = far + (1. + 2. * LEE) * surface.reach;
    if puff.sigma <= 0. || beside + above <= 0. || own_d2 > max_reach * max_reach {
        return stays;
    }
    let flow = inverse(motion.turn, sub(puff.wind, motion.velocity));
    let lees = lees(&surface, own, puff.sigma, flow);
    let around_r = far + surface.reach;
    let around = own_d2 <= around_r * around_r;
    // Less than a share in a million settles, all in all.
    if !around && lees.iter().all(|(_, dense)| dense * behind < 1e-6) {
        return stays;
    }
    let unit = surface.unit();
    let middle = 1. / (std::f64::consts::TAU.sqrt() * puff.sigma).powi(3);
    let up = inverse(motion.turn, [0., 1., 0.]);
    let mut left = puff.kg.map(|kg| (kg / unit) as u32);
    if left == [0; STUFFS] {
        return stays;
    }
    let all: f64 = puff.kg.iter().sum();
    let tick = coat.count();
    let salt = (puff.at[0].to_bits() ^ puff.at[2].to_bits()) as u32;
    let most = clean(coat, motion);
    let inv_two_sigma2 = -0.5 / (puff.sigma * puff.sigma);
    for (g, group) in surface.groups.iter().enumerate() {
        let (at, reach) = group.ball;
        let away = sub(own, at.map(f64::from));
        let off2 = dot(away, away);
        let reach_f = f64::from(reach);
        let close_r = far + reach_f;
        let close = around && off2 <= close_r * close_r;
        // What comes from there and not from the cloud itself.
        let lee = |dense: f64| -> f64 {
            let each = lees.iter();
            each.map(|(side, there)| {
                f64::from(group.looks[*side]) * (there * behind - dense * beside).max(0.)
            })
            .sum()
        };
        if !close && lee(0.) <= 0. {
            continue;
        }
        // A wide cloud is about as dense all over the group. A small one is not.
        let thins2 = |d2: f64| middle * (d2 * inv_two_sigma2).exp();
        let wide = (puff.sigma > reach_f).then(|| thins2(off2));
        // Air that touches it, m³, and what of the cloud is in there.
        let (air, mut room) = if let Some(dense) = wide {
            if close {
                let tops: f64 = if above > 0. {
                    (0..3)
                        .map(|k| {
                            f64::from(group.faces[2 * k]) * up[k].max(0.)
                                + f64::from(group.faces[2 * k + 1]) * (-up[k]).max(0.)
                        })
                        .sum()
                } else {
                    0.
                };
                let air = beside * f64::from(group.area) + above * tops;
                (air, air * dense)
            } else {
                (0., 0.)
            }
        } else if close {
            let (mut air, mut room) = (0., 0.);
            for tile in &surface.order[group.tiles.clone()] {
                let front = &surface.fronts[*tile as usize];
                let tops = dot(front.sum.map(f64::from), up).max(0.);
                let own_air = beside * f64::from(front.area) + above * tops;
                let at = surface.balls[*tile as usize].0.map(f64::from);
                let d = sub(own, at);
                let dense = thins2(dot(d, d));
                air += own_air;
                room += own_air * dense;
            }
            (air, room)
        } else {
            (0., 0.)
        };
        let dense = room / air.max(1e-300);
        room += lee(dense);
        if room <= 0. {
            continue;
        }
        if coat.doses.is_empty() {
            coat.doses.resize(surface.groups.len(), Dose::default());
        }
        let dose = &mut coat.doses[g];
        let clings = dose.room.unwrap_or(most * f64::from(group.area));
        let soil = |dose: &Dose| dose.steps[..4].iter().map(|s| f64::from(*s)).sum::<f64>();
        let dice = chances([tick, g as u32, salt, 60]);
        for (k, stuff) in ALL.into_iter().enumerate() {
            if left[k] == 0 {
                continue;
            }
            let mut due = puff.kg[k] * room / unit;
            if stuff.is_soil() {
                due = (due * (1. - dose.full)).min((clings - soil(dose)).max(0.));
            }
            let due = due + f64::from(dice[k % 4]);
            let steps = (due as u32).min(left[k]).min(u32::MAX - dose.steps[k]);
            left[k] -= steps;
            dose.steps[k] += steps;
            stays[k] += f64::from(steps) * unit;
        }
        dose.sides += all * dense * beside;
        for (side, there) in lees {
            let sign = [1., -1.][side % 2];
            dose.lee[side / 2] += sign * all * (there * behind - dense * beside).max(0.);
        }
        dose.above += all * dense * above;
        let leans = all * dense * (beside + above) / puff.sigma.powi(2);
        dose.leans = add(dose.leans, scale(away, leans));
        if left == [0; STUFFS] {
            break;
        }
    }
    if stays != [0.; STUFFS] {
        coat.wake_calm();
    }
    stays
}

/// Steps of dust that cling to a clean m².
fn clean(coat: &Coat, motion: &Motion) -> f64 {
    f64::from(coat.habits().dusty(norm(motion.pull) as f32)) / coat.surface().unit()
}

impl Coat {
    /// Lay down what some of the groups have saved up. They take turns.
    pub(crate) fn lay(&mut self, surface: &Surface, motion: &Motion, dt: f64) {
        if self.doses.is_empty() {
            return;
        }
        let up = inverse(motion.turn, [0., 1., 0.]);
        let every = (LAYS / dt).round().max(1.) as usize;
        let most = clean(self, motion).max(STEP / surface.unit());
        let tick = self.count();
        // The other one also counts all that comes, and would pass over some of them forever.
        self.lays = (self.lays + 1) % every;
        for g in (self.lays..self.doses.len()).step_by(every) {
            let dose = &mut self.doses[g];
            let steps: f64 = dose.steps.iter().map(|s| f64::from(*s)).sum();
            let clean = most * f64::from(surface.groups[g].area);
            let lies = dose.room.map_or(0., |room| clean - room);
            let [first, more] = ENOUGH.map(f64::from);
            if steps < (clean / first).max(lies / more) {
                continue;
            }
            if dose.skips > 0 {
                dose.skips -= 1;
                continue;
            }
            let dose = *dose;
            self.doses[g] = self.lay_group(surface, (up, most), g, dose, tick);
        }
        if !self.has_doses() {
            self.doses.clear();
        }
    }
    /// Returns what found no hold.
    fn lay_group(
        &mut self,
        surface: &Surface,
        (up, most): (Vec3, f64),
        g: usize,
        dose: Dose,
        tick: u32,
    ) -> Dose {
        let group = &surface.groups[g];
        let tiles = &surface.order[group.tiles.clone()];
        let narrow = |v: Vec3| v.map(|x| x as f32);
        let near = dose.sides + dose.above;
        // Only what they are against each other counts.
        let whole = (near + norm(dose.lee)).max(1e-300);
        let lee = narrow(scale(dose.lee, 1. / whole));
        let (up, leans) = (narrow(up), narrow(scale(dose.leans, 1. / near.max(1e-300))));
        let above = (dose.above / near.max(1e-300)) as f32;
        let near = (near / whole) as f32;
        // What comes to each texel, and how many steps of dust it can still hold.
        let mut shares = [[0f32; TEXELS]; GROUP];
        let mut rooms = [[0u32; TEXELS]; GROUP];
        let mut sums = [0f64; 2];
        for ((tile, shares), rooms) in tiles.iter().zip(&mut shares).zip(&mut rooms) {
            let first = *tile as usize * TEXELS;
            for (i, here) in surface.spots[first..first + TEXELS].iter().enumerate() {
                if here.area <= 0. {
                    continue;
                }
                let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
                let off = std::array::from_fn(|k| here.at[k] - group.ball.0[k]);
                let comes = 1. - above + above * dot(here.out, up).max(0.);
                let comes = comes * (1. + dot(leans, off)).max(0.);
                let lee: f32 = (0..3).map(|k| (here.out[k] * lee[k]).max(0.)).sum();
                shares[i] = here.area * (near * comes + lee);
                sums[0] += f64::from(shares[i]);
                let (soil, wet) = self.grime((first + i) as u32);
                rooms[i] = if wet {
                    u32::MAX
                } else {
                    ((most * f64::from(here.area)) as u32).saturating_sub(soil)
                };
                if rooms[i] > 0 {
                    sums[1] += f64::from(shares[i]);
                }
            }
        }
        let mut left = dose.steps;
        for (k, stuff) in ALL
            .into_iter()
            .enumerate()
            .filter(|(k, _)| dose.steps[*k] > 0)
        {
            let sum = sums[usize::from(stuff.is_soil())];
            if sum <= 0. {
                continue;
            }
            // Whole steps that add up, however many texels share them.
            let each = f64::from(dose.steps[k]) / sum;
            let mut due = f64::from(chance([tick, g as u32, k as u32, 62]));
            for ((tile, shares), rooms) in tiles.iter().zip(&shares).zip(&mut rooms) {
                for i in 0..TEXELS {
                    if shares[i] <= 0. || (stuff.is_soil() && rooms[i] == 0) {
                        continue;
                    }
                    due += each * f64::from(shares[i]);
                    let mut steps = (due as u32).min(left[k]);
                    due -= f64::from(due as u32);
                    if stuff.is_soil() {
                        steps = steps.min(rooms[i]);
                        rooms[i] -= steps;
                    }
                    if steps > 0 {
                        let spot = tile * TEXELS as u32 + i as u32;
                        left[k] -= steps - self.put(spot, stuff, steps, stuff.loose());
                    }
                }
            }
        }
        // Water takes in any amount, but no more counts than would fit once it is dry.
        let limit =
            |i: usize, tile: u32| most * f64::from(surface.spots[tile as usize * TEXELS + i].area);
        let (mut room, mut holds) = (0., 0.);
        for ((tile, shares), rooms) in tiles.iter().zip(&shares).zip(&rooms) {
            for i in (0..TEXELS).filter(|i| rooms[*i] > 0) {
                room += f64::from(rooms[i]).min(limit(i, *tile));
                holds += f64::from(shares[i]);
            }
        }
        let steps = |all: [u32; STUFFS]| all.iter().map(|s| f64::from(*s)).sum::<f64>();
        let rest = steps(left) / steps(dose.steps).max(1.);
        Dose {
            steps: left,
            sides: rest * dose.sides,
            above: rest * dose.above,
            leans: scale(dose.leans, rest),
            lee: scale(dose.lee, rest),
            room: Some(room),
            full: 1. - holds / sums[0].max(1e-300),
            skips: if rest > 0.5 { RARELY } else { 0 },
        }
    }
}
