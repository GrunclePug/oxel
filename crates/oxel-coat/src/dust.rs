//! What settles on a thing out of the air around it, little by little and on all of it.
//!
//! A cloud touches thousands of tiles and leaves less than a step of weight on each. So
//! groups of tiles save up what comes to them. It counts as part of the coat from then on,
//! and lies on the surface as soon as one could see it.
use crate::{
    coat::{Coat, Motion},
    surface::{GROUP, STEP, Surface, TEXELS, chance, chances},
};
use oxel_matter::coating::{ALL, STUFFS};
use oxel_systems::math::{Vec3, add, dot, inverse, norm, scale, sub};

/// A group looks this often whether it has saved up enough, s.
const LAYS: f64 = 0.25;
/// That is one part in so many of the dust that clings to a clean surface, and of what lies
/// there already.
const ENOUGH: [u8; 2] = [200, 10];
/// One that is full of dust looks so many times less often.
const RARELY: u8 = 16;
/// Beyond so many deviations nothing is left of a cloud to speak of.
const ENDS: u8 = 3;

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

/// What a group of tiles has saved up.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Dose {
    /// By [`Stuff`], in steps of weight.
    pub steps: [u32; STUFFS],
    /// How much came from all sides and how much from above, against each other, and how
    /// that changes along the thing, 1/m.
    sides: f64,
    above: f64,
    leans: Vec3,
    /// How many steps of dust the group could still hold when it last looked, and which
    /// share of it no more dust clings to.
    room: Option<f64>,
    full: f64,
    /// How often it does not look any more.
    skips: u8,
}

/// Let a cloud leave some of itself on all of a thing that it touches: what floats in the
/// nearest `beside` m of its air on every side, since grains so fine follow the air around,
/// and in the nearest `above` m over it. Dry dust adds up until no more clings. Returns the
/// kg that stay, by [`Stuff`]. They show after the next steps of the coat.
pub fn settle(
    coat: &mut Coat,
    motion: &Motion,
    puff: &Puff,
    [beside, above]: [f64; 2],
) -> [f64; STUFFS] {
    let mut stays = [0.; STUFFS];
    let surface = coat.surface().clone();
    let own = inverse(motion.turn, sub(puff.at, motion.at));
    let far = f64::from(ENDS) * puff.sigma;
    if puff.sigma <= 0. || beside + above <= 0. || norm(own) > far + surface.reach {
        return stays;
    }
    let unit = surface.unit();
    let middle = 1. / (std::f64::consts::TAU.sqrt() * puff.sigma).powi(3);
    let up = inverse(motion.turn, [0., 1., 0.]);
    let mut left = puff.kg.map(|kg| (kg / unit) as u32);
    let all: f64 = puff.kg.iter().sum();
    let tick = coat.count();
    let salt = (puff.at[0].to_bits() ^ puff.at[2].to_bits()) as u32;
    let most = clean(coat, motion);
    coat.doses.resize(surface.groups.len(), Dose::default());
    for (g, group) in surface.groups.iter().enumerate() {
        let (at, reach) = group.ball;
        let away = sub(own, at.map(f64::from));
        let off = norm(away);
        if off > far + f64::from(reach) {
            continue;
        }
        // A wide cloud is about as dense all over the group. A small one is not.
        let thins = |off: f64| middle * (-0.5 * (off / puff.sigma).powi(2)).exp();
        let wide = (puff.sigma > 2. * f64::from(reach)).then(|| thins(off));
        // Air that touches it, m³, and what of the cloud is in there.
        let (mut air, mut room) = (0., 0.);
        for tile in &surface.order[group.tiles.clone()] {
            let front = &surface.fronts[*tile as usize];
            let tops = dot(front.sum.map(f64::from), up).max(0.);
            let own_air = beside * f64::from(front.area) + above * tops;
            let at = surface.balls[*tile as usize].0.map(f64::from);
            let dense = wide.unwrap_or_else(|| thins(norm(sub(own, at))));
            air += own_air;
            room += own_air * dense;
        }
        let dense = room / air.max(1e-300);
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
        dose.above += all * dense * above;
        let leans = all * dense * (beside + above) / puff.sigma.powi(2);
        dose.leans = add(dose.leans, scale(away, leans));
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
        for g in (tick as usize % every..self.doses.len()).step_by(every) {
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
        let whole = dose.sides + dose.above;
        let (up, leans) = (
            narrow(up),
            narrow(scale(dose.leans, 1. / whole.max(1e-300))),
        );
        let above = (dose.above / whole.max(1e-300)) as f32;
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
                shares[i] = here.area * comes * (1. + dot(leans, off)).max(0.);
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
            room: Some(room),
            full: 1. - holds / sums[0].max(1e-300),
            skips: if rest > 0.5 { RARELY } else { 0 },
        }
    }
}
