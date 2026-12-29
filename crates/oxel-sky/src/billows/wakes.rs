//! What moves with the air on a scale finer than the cells of
//! [`Billows`](super::Billows): rows of puffs. A puff keeps its push, its heat and its
//! vapour while air of the sky mixes into it, so it gets wide, slow and cool. In a cloud
//! its warmth dries up drops. Where the air is cold its vapour turns to drops itself.
use super::{Blow, CP, GAS, Gust, VAPORISE};
use std::f64::consts::PI;

/// Air mixes in at so much of the speed along a row, as into a round jet (Fischer and
/// others 1979), and across it, as into a plume in the wind (Hoult and Weil 1972).
const ALONG: f64 = 0.076;
const ACROSS: f64 = 0.6;
/// A row gets a new puff after so many metres or seconds.
const EACH: f64 = 40.;
const OFTEN: f64 = 1.;
/// Puffs of a row that are closer than this share of their radius are one.
const NEAR: f64 = 0.75;
/// Engines so close to each other blow as one, m.
const ONE: f64 = 60.;
/// A puff as wide as a cell is one of its own, m, and so is an old one, s.
const WIDE: f64 = 130.;
const OLD: f64 = 900.;
/// So long a puff still shows after the cells have got it, until they show it, s.
const HANDS: f64 = 4.;
/// Longest step, s, and the longest time that is lived through at once.
const STEP: f64 = 0.25;
const ONCE: f64 = 20.;
/// As many as a picture has room for.
const MOST: usize = 128;

/// The air of the sky at some height.
#[derive(Clone, Copy, Debug)]
pub struct Around {
    /// K and Pa.
    pub t: f64,
    pub pressure: f64,
    /// Share of the vapour that it can hold.
    pub humid: f64,
    /// K that it gets warmer with each metre up, when it is brought to one pressure.
    pub firm: f64,
    /// How much its own turning mixes, m2/s3: 1e-4 in calm air and 1e-2 in a tall cloud.
    pub stirs: f64,
    /// Gravity of the planet, m/s2.
    pub gravity: f64,
}
impl Around {
    fn density(&self) -> f64 {
        self.pressure / (GAS * self.t)
    }
}

/// What rides with a plume. Smoke and mineral dust are dry mass, in
/// kg/s at the source and kg in a puff. Neither is condensed water.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub enum Cargo {
    #[default]
    Exhaust,
    Passage,
    Smoke(f64),
    Dust(f64),
}
impl Cargo {
    fn mass(self) -> f64 {
        match self {
            Self::Smoke(kg) | Self::Dust(kg) => kg,
            _ => 0.,
        }
    }
    fn with_mass(self, kg: f64) -> Self {
        match self {
            Self::Smoke(_) => Self::Smoke(kg),
            Self::Dust(_) => Self::Dust(kg),
            other => other,
        }
    }
    fn same(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }
}

/// A part of a row.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Puff {
    /// Metres to the east, to the north and up, as [`Blow::at`].
    pub at: [f64; 3],
    /// Radius, m.
    pub wide: f64,
    /// Water that it can still dry up in a cloud, kg/m3, and the same in the air around the
    /// cloud. Less than nothing is drops of its own.
    pub dries: [f64; 2],
    /// Whether the row goes on to the next puff.
    pub linked: bool,
    /// kg with all of the air that got into it.
    mass: f64,
    /// N s, J and kg.
    push: [f64; 3],
    heat: f64,
    vapour: f64,
    age: f64,
    /// How much of it still shows, once the cells have its heat, vapour and push.
    fades: Option<f64>,
    pub cargo: Cargo,
}
impl Puff {
    fn new(at: [f64; 3], wide: f64) -> Self {
        Self {
            at,
            wide,
            dries: [0.; 2],
            linked: false,
            mass: 0.,
            push: [0.; 3],
            heat: 0.,
            vapour: 0.,
            age: 0.,
            fades: None,
            cargo: Cargo::Exhaust,
        }
    }
    /// Extinction at the centre of a Gaussian puff, per metre. Positive
    /// for smoke, negative for dust. Integrate the profile over its volume.
    pub fn haze(&self) -> f64 {
        // Fine smoke scatters much more per kg than coarse mineral grains.
        // For dust take Q=2, 40 µm diameter and 2650 kg/m³ as in drift.
        let area = match self.cargo {
            Cargo::Smoke(kg) => 4000. * kg,
            Cargo::Dust(kg) => -3. * kg / (40e-6 * 2650.),
            _ => return 0.,
        };
        area / (PI.sqrt() * self.wide.max(0.01)).powi(3)
    }
    /// Both as one.
    fn joined(&self, other: &Self) -> Self {
        let all = self.mass + other.mass;
        let mean = |a: f64, b: f64| (a * self.mass + b * other.mass) / all;
        let both = |a: [f64; 3], b: [f64; 3], f: &dyn Fn(f64, f64) -> f64| {
            [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])]
        };
        Self {
            at: both(self.at, other.at, &mean),
            wide: self.wide.max(other.wide),
            dries: [0, 1].map(|k| mean(self.dries[k], other.dries[k])),
            linked: other.linked,
            mass: all,
            push: both(self.push, other.push, &|a, b| a + b),
            heat: self.heat + other.heat,
            vapour: self.vapour + other.vapour,
            age: mean(self.age, other.age),
            cargo: self.cargo.with_mass(self.cargo.mass() + other.cargo.mass()),
            fades: None,
        }
    }
    /// Leaves all that it has to the cells, and fades.
    fn leaves(&mut self) -> Self {
        let all = *self;
        (self.push, self.heat, self.vapour) = ([0.; 3], 0., 0.);
        self.fades = Some(1.);
        all
    }
    /// One second of wind for the cells.
    fn gust(&self, after: f64) -> Gust {
        Gust {
            after,
            lasts: 1.,
            blow: Blow {
                at: self.at,
                wide: self.wide,
                force: self.push,
                heat: self.heat,
                vapour: self.vapour,
            },
        }
    }
}

/// Version one of the world store, before puffs carried dry material.
/// Postcard stores struct fields in order, with no names or padding.
#[derive(serde::Deserialize)]
pub struct Engines {
    rows: Vec<EngineRow>,
    spent: Vec<Exhaust>,
}
#[derive(serde::Deserialize)]
struct EngineRow {
    puffs: Vec<Exhaust>,
    from: [f64; 3],
    filled: f64,
    blows: bool,
}
#[derive(serde::Deserialize)]
struct Exhaust {
    at: [f64; 3],
    wide: f64,
    dries: [f64; 2],
    linked: bool,
    mass: f64,
    push: [f64; 3],
    heat: f64,
    vapour: f64,
    age: f64,
    fades: Option<f64>,
}
impl From<Exhaust> for Puff {
    fn from(old: Exhaust) -> Self {
        let Exhaust {
            at,
            wide,
            dries,
            linked,
            mass,
            push,
            heat,
            vapour,
            age,
            fades,
        } = old;
        Self {
            at,
            wide,
            dries,
            linked,
            mass,
            push,
            heat,
            vapour,
            age,
            fades,
            cargo: Cargo::Exhaust,
        }
    }
}
impl From<Engines> for Wakes {
    fn from(old: Engines) -> Self {
        Self {
            rows: old
                .rows
                .into_iter()
                .map(|row| Row {
                    puffs: row.puffs.into_iter().map(Puff::from).collect(),
                    from: row.from,
                    filled: row.filled,
                    blows: row.blows,
                })
                .collect(),
            spent: old.spent.into_iter().map(Puff::from).collect(),
        }
    }
}

/// Live plumes and the impulses waiting to enter the cells.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct Wakes {
    /// From the oldest on, row after row.
    rows: Vec<Row>,
    /// What has got as wide as a cell, or was too much.
    spent: Vec<Puff>,
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct Row {
    puffs: Vec<Puff>,
    /// Where the source is, and for how long it fed the last puff.
    from: [f64; 3],
    filled: f64,
    blows: bool,
}

fn off(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn long(v: [f64; 3]) -> f64 {
    v.iter().map(|v| v * v).sum::<f64>().sqrt()
}
/// Vapour that air holds over drops, kg/kg, below 0 °C, too (Murray 1967).
fn holds(t: f64, pressure: f64) -> f64 {
    let e = 610.78 * (17.269 * (t - 273.15) / (t - 35.86)).exp();
    0.622 * e / (pressure - 0.378 * e).max(e)
}
/// Water, kg/kg, that such air can take up before it is full. It cools down meanwhile.
/// Less than nothing is what turned to drops, and warmed it.
fn takes_up(t: f64, vapour: f64, pressure: f64) -> f64 {
    // No air ends up colder than this, K.
    const COLDEST: f64 = 120.;
    let cools = VAPORISE / CP;
    let mut ends = [-vapour, ((t - COLDEST) / cools).max(-vapour)];
    let mut more = 0f64.clamp(ends[0], ends[1]);
    for _ in 0..24 {
        let cooled = t - cools * more;
        let full = holds(cooled, pressure);
        let over = more + vapour - full;
        ends[usize::from(over > 0.)] = more;
        let steep = (holds(cooled + 0.05, pressure) - full) / 0.05;
        // Exhaust may be hotter than boiling water, where the law of a steep curve leads
        // astray. Half of what is left does not.
        let next = more - over / (1. + cools * steep);
        let next = if next > ends[0] && next < ends[1] {
            next
        } else {
            0.5 * (ends[0] + ends[1])
        };
        if (next - more).abs() < 1e-9 {
            break;
        }
        more = next;
    }
    more
}

impl Wakes {
    /// Only snapshots taken after draining spent puffs can be resumed.
    pub(super) fn valid(&self) -> bool {
        self.spent.is_empty()
            && self.rows.len() <= MOST
            && self.puffs().count() <= MOST
            && self.rows.iter().all(|r| {
                !r.puffs.is_empty()
                    // Only the first puff can precede a row's first fill.
                    && r.puffs.iter().skip(1).all(|p| p.mass > 0.)
                    && r.puffs.iter().all(|p| p.cargo.same(r.puffs[0].cargo))
                    && r.from.into_iter().all(f64::is_finite)
                    && r.filled.is_finite()
                    && r.filled >= 0.
            })
            && self.puffs().all(|p| {
                p.at.into_iter()
                    .chain(p.dries)
                    .chain(p.push)
                    .chain([p.wide, p.mass, p.heat, p.vapour, p.age])
                    .all(f64::is_finite)
                    // Row::fill leaves an empty puff above the atmosphere.
                    && (p.mass > 0. && p.wide > 0.
                        || p.mass == 0. && p.wide >= 0. && p.push == [0.; 3]
                            && p.heat == 0. && p.vapour == 0.)
                    && p.cargo.mass().is_finite() && p.cargo.mass() >= 0.
                    && (p.mass > 0. || p.cargo.mass() == 0.)
                    && p.age >= 0.
                    && p.fades.is_none_or(|f| (0. ..=1.).contains(&f))
            })
    }

    /// There are never more puffs.
    pub const MOST: usize = MOST;

    /// Engines that blow for `lasts` seconds, wherever they are at the end of it.
    pub fn feel(&mut self, lasts: f64, blows: &[Blow], around: impl Fn(f64) -> Around) {
        self.gather(lasts, blows.iter().map(|&b| (b, Cargo::Exhaust)), around);
    }

    pub(super) fn gather(
        &mut self,
        lasts: f64,
        sources: impl Iterator<Item = (Blow, Cargo)>,
        around: impl Fn(f64) -> Around,
    ) {
        self.rows.iter_mut().for_each(|row| row.blows = false);
        if lasts <= 0. {
            return;
        }
        let jets = sources.filter_map(|(blow, cargo)| {
            if cargo == Cargo::Exhaust {
                return Some(blow);
            }
            self.feed(lasts, blow, cargo, around(blow.at[2]));
            None
        });
        for (blow, _) in together(jets) {
            self.feed(lasts, blow, Cargo::Exhaust, around(blow.at[2]));
        }
    }

    /// A ground blast throws a rolling radial skirt of dust around the crater
    /// plus a shorter central plume, conserving total dust mass across step rates.
    pub(super) fn blast_skirt(
        &mut self,
        lasts: f64,
        blow: Blow,
        kg_per_s: f64,
        around: impl Fn(f64) -> Around,
    ) {
        let kg = kg_per_s * lasts;
        if !(lasts > 0. && blow.wide > 0. && kg > 0.)
            || !blow
                .at
                .into_iter()
                .chain(blow.force)
                .chain([lasts, blow.wide, kg_per_s, kg, blow.heat, blow.vapour])
                .all(f64::is_finite)
        {
            return;
        }
        let z_center = blow.at[2] + (0.60 * blow.wide).max(0.5);
        let z_skirt = blow.at[2] + (0.35 * blow.wide).max(0.4);
        let center_air = around(z_center);
        let skirt_air = around(z_skirt);
        if center_air.density() < 1e-6 || skirt_air.density() < 1e-6 {
            return;
        }
        let imp = long(blow.force) * lasts;

        // Standalone central crater dome (25% of dust mass, rate-invariant impulse)
        // capped near the skirt's upward speed so it crowns the blast without detaching.
        let w_center = (0.55 * blow.wide).max(0.25);
        let center_mass = center_air.density() * PI * NEAR * w_center * w_center * w_center;
        let v_center = (0.12 * imp / center_mass).clamp(1.2, 4.2);
        let mut center = Puff::new([blow.at[0], blow.at[1], z_center], w_center);
        center.mass = center_mass;
        center.push = [0., 0., center_mass * v_center];
        center.heat = blow.heat * lasts;
        center.vapour = blow.vapour * lasts;
        center.cargo = Cargo::Dust(0.25 * kg);
        self.rows.push(Row {
            puffs: vec![center],
            from: center.at,
            filled: 0.,
            blows: false,
        });

        // Rolling ground-hugging base-surge ring (75% of dust mass, 8 linked segments).
        const SQRT_HALF: f64 = std::f64::consts::FRAC_1_SQRT_2;
        const RING: [[f64; 2]; 8] = [
            [1., 0.],
            [SQRT_HALF, SQRT_HALF],
            [0., 1.],
            [-SQRT_HALF, SQRT_HALF],
            [-1., 0.],
            [-SQRT_HALF, -SQRT_HALF],
            [0., -1.],
            [SQRT_HALF, -SQRT_HALF],
        ];
        let r_ring = (0.65 * blow.wide).max(0.4);
        let w_skirt = (0.40 * blow.wide).max(0.25);
        let arc = 2. * PI * r_ring / RING.len() as f64;
        let lobe_mass = skirt_air.density() * PI * w_skirt * w_skirt * arc;
        let v_rad = (imp / (RING.len() as f64 * lobe_mass)).clamp(5., 22.);
        let v_up = 0.22 * v_rad;
        let lobes = RING.len() + 1;
        let kg_lobe = 0.75 * kg / lobes as f64;
        let mut puffs = Vec::with_capacity(lobes);
        for k in 0..lobes {
            let [cx, cy] = RING[k % RING.len()];
            let mut puff = Puff::new(
                [blow.at[0] + r_ring * cx, blow.at[1] + r_ring * cy, z_skirt],
                w_skirt,
            );
            puff.linked = k + 1 < lobes;
            puff.mass = lobe_mass;
            puff.push = [
                lobe_mass * v_rad * cx,
                lobe_mass * v_rad * cy,
                lobe_mass * v_up,
            ];
            puff.cargo = Cargo::Dust(kg_lobe);
            puffs.push(puff);
        }
        self.rows.push(Row {
            puffs,
            from: [blow.at[0], blow.at[1], z_skirt],
            filled: 0.,
            blows: false,
        });
    }

    /// Keep unlike sources separate even at the same place. A ship can
    /// cross a cloud with its engines running and lift dust on landing.
    fn feed(&mut self, lasts: f64, blow: Blow, cargo: Cargo, air: Around) {
        if lasts <= 0. || blow.wide <= 0. || air.density() < 1e-6 && cargo != Cargo::Exhaust {
            return;
        }
        let near = |row: &Row| long(off(row.from, blow.at));
        let known = (0..self.rows.len())
            .filter(|&i| {
                !self.rows[i].blows
                    // Impulsive blast rows stay closed (filled == 0 with mass > 0)
                    // so later dust sources never hijack or merge into their rings.
                    && (self.rows[i].filled > 0. || self.rows[i].puffs[0].mass == 0.)
                    && self.rows[i].puffs[0].cargo.same(cargo)
                    && near(&self.rows[i]) < 100. + 3e3 * lasts
            })
            .min_by(|&a, &b| near(&self.rows[a]).total_cmp(&near(&self.rows[b])));
        let row = match known {
            Some(i) => &mut self.rows[i],
            None => {
                self.rows.push(Row {
                    puffs: vec![Puff::new(blow.at, blow.wide)],
                    from: blow.at,
                    filled: 0.,
                    blows: true,
                });
                self.rows.last_mut().expect("just added")
            }
        };
        row.fill(&blow, lasts, air, cargo);
    }
    /// They live on for some seconds, in air that is `around` them at each height. If the
    /// clock leaps or goes back, all are for the cells.
    pub fn live(&mut self, seconds: f64, around: impl Fn(f64) -> Around) {
        if !(0. ..=ONCE).contains(&seconds) {
            // Nobody sees them come and go.
            for row in self.rows.drain(..) {
                let kept = row.puffs.into_iter().filter(|puff| puff.fades.is_none());
                self.spent.extend(kept);
            }
            return;
        }
        let steps = (seconds / STEP).ceil();
        for _ in 0..steps as usize {
            for row in &mut self.rows {
                row.step(seconds / steps, &around);
            }
        }
        for row in &mut self.rows {
            row.join();
            // Who still blows keeps the last one.
            let ends = row.puffs.len().saturating_sub(usize::from(row.blows));
            // The coarse cells can carry heat and vapour. Keep visible
            // contrails and dry material in the saved puff pool as they spread.
            let over = |puff: &Puff| {
                puff.age >= OLD
                    || puff.wide >= WIDE && puff.dries[1] >= 0. && puff.cargo.mass() == 0.
            };
            for puff in &mut row.puffs[..ends] {
                if puff.fades.is_none() && over(puff) {
                    self.spent.push(puff.leaves());
                }
            }
            let gone = |puff: &Puff| puff.fades.is_some_and(|left| left <= 0.);
            while let Some(at) = row.puffs.iter().position(gone) {
                if at > 0 {
                    row.puffs[at - 1].linked = false;
                }
                row.puffs.remove(at);
            }
        }
        self.rows.retain(|row| !row.puffs.is_empty());
        while self.rows.iter().map(|row| row.puffs.len()).sum::<usize>() > MOST {
            let oldest = self.rows.iter_mut().max_by(|a, b| {
                let age = |row: &Row| row.puffs.first().map_or(-1., |puff| puff.age);
                age(a).total_cmp(&age(b))
            });
            let Some(row) = oldest.filter(|row| !row.puffs.is_empty()) else {
                break;
            };
            let puff = row.puffs.remove(0);
            self.spent.extend(puff.fades.is_none().then_some(puff));
        }
        self.rows.retain(|row| !row.puffs.is_empty());
    }
    pub fn puffs(&self) -> impl Iterator<Item = &Puff> {
        self.rows.iter().flat_map(|row| &row.puffs)
    }
    /// Those that are for the cells from now on, `after` as [`Gust`] has it.
    pub fn spent(&mut self, after: f64) -> impl Iterator<Item = Gust> {
        self.spent.drain(..).map(move |puff| puff.gust(after))
    }
}
/// Engines side by side blow as one.
fn together(blows: impl Iterator<Item = Blow>) -> Vec<(Blow, f64)> {
    let mut all: Vec<(Blow, f64)> = Vec::new();
    for blow in blows {
        let force = long(blow.force);
        if force <= 0. {
            continue;
        }
        let same = all
            .iter_mut()
            .find(|(one, _)| long(off(one.at, blow.at)) < ONE);
        let Some((one, sum)) = same else {
            all.push((blow, force));
            continue;
        };
        let share = force / (*sum + force);
        for k in 0..3 {
            one.at[k] += (blow.at[k] - one.at[k]) * share;
            one.force[k] += blow.force[k];
        }
        one.wide = one.wide.hypot(blow.wide);
        one.heat += blow.heat;
        one.vapour += blow.vapour;
        *sum += force;
    }
    all
}

impl Row {
    fn fill(&mut self, blow: &Blow, lasts: f64, air: Around, cargo: Cargo) {
        let density = air.density();
        self.blows = true;
        // In next to no air there is nothing to blow at.
        if density < 1e-6 || blow.wide <= 0. {
            self.from = blow.at;
            return;
        }
        let last = self.puffs.last().map_or(blow.at, |puff| puff.at);
        let (often, each) = if matches!(cargo, Cargo::Smoke(_)) {
            (0.6, (2.5 * blow.wide).clamp(6., EACH))
        } else {
            (OFTEN, EACH)
        };
        if self.puffs.is_empty() || self.filled >= often || long(off(blow.at, last)) >= each {
            if let Some(puff) = self.puffs.last_mut() {
                puff.linked = true;
            }
            self.puffs.push(Puff::new(blow.at, blow.wide));
            self.filled = 0.;
        }
        let area = PI * blow.wide * blow.wide;
        let force = long(blow.force);
        // A jet of such a width has this speed, and leaves the engine behind it.
        // A fire entrains air even when it supplies no thrust. Use its
        // buoyancy flux to estimate the speed through the source area.
        let speed = if force > 0. {
            (force / (density * area)).sqrt()
        } else {
            (air.gravity * blow.heat / (density * CP * air.t * blow.wide))
                .cbrt()
                .max(0.1)
        };
        let moved = off(blow.at, self.from);
        let apart = [0, 1, 2]
            .map(|k| blow.force[k] / force.max(f64::MIN_POSITIVE) * speed - moved[k] / lasts);
        let mut more = Puff::new(blow.at, blow.wide);
        // Who brakes flies after the own jet, which still brings what it has.
        let floor = if force > 0. { 0.2 * speed } else { speed };
        more.mass = density * area * long(apart).max(floor) * lasts;
        more.cargo = cargo.with_mass(cargo.mass() * lasts);
        more.push = blow.force.map(|f| f * lasts);
        if force == 0. && blow.heat > 0. && matches!(cargo, Cargo::Smoke(_)) {
            // Buoyant fire gas leaves the source moving upward at its plume speed.
            more.push[2] += more.mass * speed;
        }
        more.heat = blow.heat * lasts;
        more.vapour = blow.vapour * lasts;
        let puff = self.puffs.last_mut().expect("one was just added");
        *puff = if puff.mass > 0. {
            puff.joined(&more)
        } else {
            more
        };
        self.from = blow.at;
        self.filled += lasts;
    }
    fn step(&mut self, dt: f64, around: &impl Fn(f64) -> Around) {
        let count = self.puffs.len();
        for i in 0..count {
            // The way of the row here, and how much of it is this puff.
            let before = if i > 0 && self.puffs[i - 1].linked {
                self.puffs[i - 1].at
            } else {
                self.puffs[i].at
            };
            let after = if self.puffs[i].linked && i + 1 < count {
                self.puffs[i + 1].at
            } else {
                self.puffs[i].at
            };
            let way = off(after, before);
            let ends = [before, after].map(|at| f64::from(u8::from(at != self.puffs[i].at)));
            let mut length = long(way) / (ends[0] + ends[1]).max(1.);
            let puff = &mut self.puffs[i];
            if let Some(left) = &mut puff.fades {
                let next = (*left - dt / HANDS).max(0.);
                puff.dries = puff.dries.map(|dries| dries * next / left.max(1e-9));
                puff.cargo = puff
                    .cargo
                    .with_mass(puff.cargo.mass() * next / left.max(1e-9));
                *left = next;
                continue;
            }
            if puff.mass <= 0. {
                puff.age += dt;
                continue;
            }
            let air = around(puff.at[2]);
            let density = air.density();
            // Volume over pi.
            let full = puff.mass / (density * PI);
            let lone = (full / NEAR).cbrt();
            puff.wide = if length > NEAR * lone {
                (full / length).sqrt()
            } else {
                length = NEAR * lone;
                lone
            };
            let speeds = puff.push.map(|p| p / puff.mass);
            let speed = long(speeds);
            let along = if long(way) > 0. {
                let dot: f64 = (0..3).map(|k| speeds[k] * way[k]).sum();
                (dot / long(way)).abs().min(speed)
            } else {
                speed
            };
            let across = (speed * speed - along * along).max(0.).sqrt();
            let shear = ALONG * along + ACROSS * across;
            let turb = (air.stirs * puff.wide).cbrt();
            let area = density * 2. * PI * puff.wide * length;
            let m0 = puff.mass;
            // Integrate shear entrainment (dm/dt ~ 1/m) analytically across dt so fast
            // blast skirts stay rate-invariant across 15, 60 and 240 Hz steps.
            let m1 = (m0 * m0 + 2. * m0 * area * shear * dt).sqrt() + area * turb * dt;
            let m_eff = 0.5 * (m0 + m1);
            puff.mass = m1;
            puff.push[2] += air.gravity * (puff.heat / (CP * air.t) + 0.61 * puff.vapour) * dt;
            let rises = puff.push[2] / m_eff * dt;
            // What rises gets as cold as it would, and the air around it does not.
            puff.heat -= m_eff * CP * air.firm * rises;
            for k in 0..3 {
                puff.at[k] += puff.push[k] / m_eff * dt;
            }
            if let Cargo::Dust(_) = puff.cargo {
                // Coarse dust falls relative to the rising air and settles.
                puff.at[2] -= 0.1 * dt;
                if puff.at[2] <= 0. {
                    puff.cargo = Cargo::Dust(0.);
                }
            }
            puff.at[2] = puff.at[2].max(0.);
            puff.age += dt;
            let (warm, wet) = (puff.heat / (CP * puff.mass), puff.vapour / puff.mass);
            let full = holds(air.t, air.pressure);
            puff.dries = [1., air.humid.min(1.)]
                .map(|humid| density * takes_up(air.t + warm, humid * full + wet, air.pressure));
            if puff.cargo == Cargo::Passage {
                // As in Bricks::deposit, move drops one radius in four
                // seconds. The live wake resolves the lane before handoff.
                puff.dries[0] += 5e-4 * density * (4. * speed / puff.wide).min(1.);
            }
        }
    }
    /// Those that have come too close to each other are one from now on.
    fn join(&mut self) {
        let mut i = 0;
        while i + 1 < self.puffs.len() {
            let [a, b] = [&self.puffs[i], &self.puffs[i + 1]];
            // The last one is still being filled.
            let open = self.blows && i + 2 == self.puffs.len();
            let whole = a.fades.is_none() && b.fades.is_none();
            let near = if matches!(a.cargo, Cargo::Smoke(_)) {
                0.45
            } else {
                NEAR
            };
            if a.linked && !open && whole && long(off(a.at, b.at)) < near * a.wide.min(b.wide) {
                self.puffs[i] = a.joined(b);
                self.puffs.remove(i + 1);
            } else {
                i += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planet::STANDARD_GRAVITY;

    fn fair(z: f64) -> Around {
        Around {
            t: 288. - 0.0065 * z,
            pressure: 1e5 * (-z / 8400.).exp(),
            humid: 0.6,
            firm: 0.,
            stirs: 1e-3,
            gravity: STANDARD_GRAVITY,
        }
    }
    #[test]
    fn a_wide_smoke_column_stays_in_the_air_past_the_cell_handoff() {
        let mut wakes = Wakes::default();
        let source = Blow {
            at: [0., 0., 40.],
            wide: 350.,
            heat: 2e10,
            ..Blow::default()
        };
        wakes.gather(2., std::iter::once((source, Cargo::Smoke(1.))), fair);
        wakes.live(2., fair);
        wakes.feel(1., &[], fair);
        wakes.live(5., fair);
        let p = wakes.puffs().next().unwrap();
        assert!(p.wide > WIDE && p.haze() > 0.);
        assert_eq!(p.cargo.mass(), 2.);
    }

    #[test]
    fn a_stationary_fire_rises_and_carries_smoke_separately_from_dust() {
        for hz in [15, 60, 240] {
            let dt = 1. / f64::from(hz);
            let mut wakes = Wakes::default();
            let fire = Blow {
                at: [0., 0., 10.],
                wide: 5.,
                heat: 3e6,
                ..Blow::default()
            };
            let soil = Blow {
                force: [0., 0., 500.],
                heat: 0.,
                ..fire
            };
            for _ in 0..hz {
                let inputs = [(fire, Cargo::Smoke(0.2)), (soil, Cargo::Dust(0.3))];
                wakes.gather(dt, inputs.into_iter(), fair);
                wakes.live(dt, fair);
            }
            assert!(wakes.valid());
            let sum = |f: fn(&Puff) -> f64| wakes.puffs().map(f).sum::<f64>();
            assert!((sum(|p| p.heat) - 3e6).abs() < 1e-6);
            assert_eq!(sum(|p| p.vapour), 0.);
            assert!((sum(|p| p.cargo.mass()) - 0.5).abs() < 1e-9);
            assert!(
                wakes
                    .puffs()
                    .any(|p| p.haze() > 0. && p.at[2] > 10. && p.dries[0] > 0.)
            );
            assert!(wakes.puffs().any(|p| p.haze() < 0. && p.at[2] > 10.));
        }
    }

    #[test]
    fn a_cold_passage_clears_a_lane_without_exhaust() {
        let mut wakes = Wakes::default();
        let dt = 1. / 60.;
        // Follow the hull for four seconds, across 480 m of cloud.
        for i in 0..240 {
            let blow = Blow {
                at: [f64::from(i) * 2., 0., 1500.],
                force: [8e4, 0., 0.],
                wide: 6.,
                ..Blow::default()
            };
            wakes.gather(dt, std::iter::once((blow, Cargo::Passage)), fair);
            wakes.live(dt, fair);
        }
        assert!(wakes.valid());
        let lane = wakes.puffs().filter(|p| p.linked && p.dries[0] > 1e-4);
        let distance = lane.map(|p| p.at[0]).collect::<Vec<_>>();
        assert!(distance.len() >= 3, "{distance:?}");
        assert!(
            distance.last().unwrap() - distance[0] > 200.,
            "{distance:?}"
        );
        assert!(
            wakes
                .puffs()
                .all(|p| p.heat == 0. && p.vapour == 0. && p.haze() == 0.)
        );
        wakes.live(21., fair);
        let push = wakes.spent(23.).map(|gust| gust.blow.force[0]).sum::<f64>();
        assert!((push - 3.2e5).abs() < 1e-6);
    }

    fn engine(at: [f64; 3], force: [f64; 3]) -> Blow {
        Blow {
            at,
            wide: 10.,
            force,
            heat: 0.,
            vapour: 0.,
        }
    }
    #[test]
    fn empty_exhaust_in_thin_air_can_resume() {
        let mut wakes = Wakes::default();
        let jet = engine([0., 0., 80_000.], [0., 0., -4e6]);
        wakes.feel(0.1, &[jet], |_| Around {
            pressure: 0.,
            ..fair(0.)
        });
        wakes.live(0.1, fair);
        assert_eq!(wakes.puffs().next().unwrap().mass, 0.);
        assert!(wakes.valid());
        let empty = wakes.rows[0].puffs[0];
        wakes.rows[0].puffs.push(empty);
        assert!(!wakes.valid());
        wakes.rows[0].puffs.pop();
        wakes.rows[0].puffs[0].heat = f64::NAN;
        assert!(!wakes.valid());
    }

    /// Flies up at a speed and blows down behind it.
    fn climb(speed: f64, blow: Blow, dt: f64, until: f64) -> Wakes {
        let mut wakes = Wakes::default();
        for i in 1..=(until / dt).round() as usize {
            let mut blow = blow;
            blow.at[2] += speed * dt * i as f64;
            wakes.feel(dt, &[blow], fair);
            wakes.live(dt, fair);
        }
        wakes
    }

    /// The jet of an engine that stands still: its radius grows by some 0.15 m each metre,
    /// as jets do in the laboratory (Fischer and others 1979), at any rate of frames.
    #[test]
    fn a_jet_gets_wider_as_jets_do() {
        let blow = engine([0., 0., 2000.], [1e6, 0., 0.]);
        let calm = |z| Around {
            stirs: 0.,
            ..fair(z)
        };
        let wides = [240., 60., 15.].map(|rate| {
            let mut wakes = Wakes::default();
            // Radius at three places, as a mean over the time after the jet got there.
            let (mut sums, mut count) = ([0.; 3], 0.);
            for i in 1..=(50. * rate) as usize {
                wakes.feel(1. / rate, &[blow], calm);
                wakes.live(1. / rate, calm);
                if (i as f64) < 25. * rate {
                    continue;
                }
                let puffs: Vec<_> = wakes.puffs().collect();
                for (sum, far) in sums.iter_mut().zip([80., 160., 240.]) {
                    let pair = puffs
                        .windows(2)
                        .find(|p| p[0].at[0] >= far && p[1].at[0] < far);
                    let [a, b] = pair.expect("it gets there")[..] else {
                        unreachable!()
                    };
                    *sum += b.wide + (a.wide - b.wide) * (far - b.at[0]) / (a.at[0] - b.at[0]);
                }
                count += 1.;
            }
            let [near, middle, far] = sums.map(|sum| sum / count);
            for slope in [(middle - near) / 80., (far - middle) / 80.] {
                assert!((0.12..0.18).contains(&slope), "{slope} at {rate}/s");
            }
            middle
        });
        assert!((wides[0] / wides[2] - 1.).abs() < 0.05, "{wides:?}");
    }

    /// Push, heat and vapour stay, wherever they are.
    #[test]
    fn nothing_gets_lost() {
        let mut blow = engine([0., 0., 500.], [0., 0., -5e6]);
        (blow.heat, blow.vapour) = (1e10, 500.);
        let mut wakes = climb(200., blow, 1. / 60., 40.);
        let gone: Vec<_> = wakes.spent(0.).collect();
        assert!(!gone.is_empty());
        let sum = |inside: fn(&Puff) -> f64, outside: fn(&Blow) -> f64| {
            let inside: f64 = wakes.puffs().map(inside).sum();
            inside + gone.iter().map(|gust| outside(&gust.blow)).sum::<f64>()
        };
        let (heat, vapour) = (sum(|p| p.heat, |b| b.heat), sum(|p| p.vapour, |b| b.vapour));
        assert!((heat / 4e11 - 1.).abs() < 1e-6, "{heat}");
        assert!((vapour / 2e4 - 1.).abs() < 1e-6, "{vapour}");
        assert!(wakes.puffs().count() <= MOST);
    }

    /// A rocket of 5 MN goes through a heap with half a gram of drops in each m3: for a
    /// minute there is a hole of some 100 m.
    #[test]
    fn a_rocket_leaves_a_hole() {
        let mut blow = engine([0., 0., 300.], [0., 0., -5e6]);
        (blow.wide, blow.heat, blow.vapour) = (25., 1.2e10, 550.);
        let mut wakes = climb(150., blow, 1. / 60., 10.);
        let hole = |wakes: &Wakes| {
            let holes = wakes.puffs().filter(|p| (1000. ..1500.).contains(&p.at[2]));
            // They dry most in their middle.
            let wide = holes.map(|p| p.wide * (p.dries[0] / 5e-4).max(1.).ln().sqrt());
            wide.fold(0., f64::max)
        };
        (0..60).for_each(|_| wakes.live(0.25, fair));
        let soon = hole(&wakes);
        assert!((30. ..90.).contains(&soon), "{soon} m");
        (0..1200).for_each(|_| wakes.live(0.25, fair));
        assert!(hole(&wakes) < 10.);
    }

    /// A jet plane leaves a trail behind it where the air is colder than about -51 °C at
    /// 250 hPa in dry air and -42 °C in air that is full (Schumann 1996).
    #[test]
    fn trails_need_cold_air() {
        let trail = |celsius: f64, humid: f64| {
            let around = |_| Around {
                t: 273.15 + celsius,
                pressure: 25e3,
                humid,
                firm: 0.,
                stirs: 1e-4,
                gravity: STANDARD_GRAVITY,
            };
            // Kerosene, a kg of it each second: 30 % of its 43 MJ move the plane.
            let mut blow = engine([0., 0., 1e4], [-5e4, 0., 0.]);
            (blow.wide, blow.heat, blow.vapour) = (2., 0.7 * 43e6, 1.25);
            let mut wakes = Wakes::default();
            let mut most = f64::INFINITY;
            for i in 0..1200 {
                blow.at[0] = 230. * f64::from(i) / 60.;
                wakes.feel(1. / 60., &[blow], around);
                wakes.live(1. / 60., around);
                most = wakes.puffs().fold(most, |m, p| m.min(p.dries[1]));
            }
            most < 0.
        };
        assert_eq!([-55., -48.].map(|t| trail(t, 0.)), [true, false]);
        assert_eq!([-45., -39.].map(|t| trail(t, 1.)), [true, false]);
    }

    /// Hot exhaust takes up water until it is just full, however hot it was, and no more.
    #[test]
    fn hot_exhaust_dries_no_more_than_it_can() {
        for (t, pressure) in [
            (400., 1e5),
            (650., 1e5),
            (1500., 1e5),
            (330., 25e3),
            (280., 9e4),
        ] {
            let more = takes_up(t, 0.01, pressure);
            let cooled = t - VAPORISE / CP * more;
            let full = holds(cooled, pressure);
            assert!(
                (full / (0.01 + more) - 1.).abs() < 0.01,
                "{t} K: {more}, {full}"
            );
            // No more than its warmth pays for.
            assert!(more < CP * (t - 250.) / VAPORISE, "{t} K: {more}");
        }
    }

    /// A ship that brakes flies as fast as its own jet, and engines go out in space.
    #[test]
    fn engines_that_brake_leave_numbers() {
        let mut wakes = Wakes::default();
        let mut blow = engine([0., 0., 5000.], [0., 0., -1e6]);
        let density = fair(5000.).density();
        let speed = (1e6 / (density * PI * 100.)).sqrt();
        let space = |z| Around {
            pressure: 1e-9,
            ..fair(z)
        };
        for i in 1..=300 {
            blow.at[2] = 5000. - speed * f64::from(i) / 60.;
            let around = if i < 200 { fair } else { space };
            wakes.feel(1. / 60., &[blow], around);
            wakes.live(1. / 60., around);
            for puff in wakes.puffs() {
                let all = puff.at.iter().chain(&puff.dries).chain([&puff.wide]);
                assert!(all.into_iter().all(|v| v.is_finite()), "{puff:?}");
            }
        }
    }

    /// A hole does not close between one picture and the next when a puff is handed over.
    #[test]
    fn puffs_fade_and_do_not_vanish() {
        let mut wakes = climb(50., engine([0., 0., 500.], [0., 0., -5e6]), 1. / 60., 20.);
        let dries = |wakes: &Wakes| wakes.puffs().map(|p| p.dries[0]).sum::<f64>();
        let mut last = dries(&wakes);
        let mut handed = 0;
        for _ in 0..60 * 120 {
            wakes.feel(1. / 60., &[], fair);
            wakes.live(1. / 60., fair);
            handed += wakes.spent(0.).count();
            let now = dries(&wakes);
            let most = wakes.puffs().map(|p| p.dries[0]).fold(0., f64::max);
            assert!(
                (now - last).abs() < 0.1 * last.max(most) + 1e-6,
                "{last} to {now}"
            );
            last = now;
        }
        assert!(handed > 3, "{handed}");
    }

    /// A rising fire plume stays one linked column across frame rates instead of
    /// snowballing into a single detached top ball.
    #[test]
    fn smoke_column_rises_continuously_without_lumping_into_one_top_ball() {
        for wind in [0., 1.5] {
            let mut tops = Vec::new();
            for hz in [15, 60, 240] {
                let dt = 1. / f64::from(hz);
                let mut wakes = Wakes::default();
                for step in 0..20 * hz {
                    let fire = Blow {
                        at: [-wind * f64::from(step + 1) * dt, 0., 0.5],
                        wide: 3.,
                        heat: 2e6,
                        ..Blow::default()
                    };
                    wakes.gather(dt, std::iter::once((fire, Cargo::Smoke(0.2))), fair);
                    wakes.live(dt, fair);
                }
                assert!(wakes.valid());
                let puffs: Vec<_> = wakes.puffs().collect();
                let smoke: f64 = puffs.iter().map(|p| p.cargo.mass()).sum();
                assert!((smoke - 4.).abs() < 1e-9, "wind={wind} hz={hz}: {smoke}");
                let linked = puffs.iter().filter(|p| p.linked).count();
                let need = if wind == 0. { 10 } else { 7 };
                assert!(
                    linked >= need,
                    "wind={wind} hz={hz}: only {linked} linked puffs"
                );
                let top = puffs[0];
                assert!(top.at[2] > 15., "wind={wind} hz={hz}: top_z={}", top.at[2]);
                assert!(top.wide < 16., "wind={wind} hz={hz}: top wide={}", top.wide);
                tops.push(top.at[2]);
            }
            for &top_z in &tops[1..] {
                assert!(
                    (tops[0] / top_z - 1.).abs() < 0.05,
                    "wind={wind}: 15/60/240 Hz top_z drifted {tops:?}"
                );
            }
        }
    }

    /// A ground blast creates a closed linked rolling dust skirt around all four
    /// quadrants plus a rate-invariant central plume while conserving total dust mass.
    #[test]
    fn blast_dust_forms_a_rolling_ground_skirt_and_conserves_mass() {
        let mut radii = Vec::new();
        let mut centers = Vec::new();
        for hz in [15, 60, 240] {
            let dt = 1. / f64::from(hz);
            let mut wakes = Wakes::default();
            let blast = Blow {
                at: [0., 0., 0.],
                wide: 4.,
                force: [0., 0., 6000. / dt],
                heat: 0.,
                vapour: 0.,
            };
            wakes.blast_skirt(dt, blast, 40. / dt, fair);
            wakes.live(dt, fair);
            for _ in 1..(3 * hz / 2) {
                wakes.live(dt, fair);
            }
            assert!(wakes.valid());
            let puffs: Vec<_> = wakes.puffs().collect();
            let mass: f64 = puffs.iter().map(|p| p.cargo.mass()).sum();
            assert!((mass - 40.).abs() < 1e-9, "hz={hz}: mass={mass}");
            let skirt: Vec<_> = puffs
                .iter()
                .filter(|p| p.at[0].hypot(p.at[1]) > 4.5 && p.haze() < 0.)
                .collect();
            assert!(skirt.len() >= 8, "hz={hz}: skirt len {}", skirt.len());
            assert!(skirt.iter().any(|p| p.at[0] > 4.5));
            assert!(skirt.iter().any(|p| p.at[0] < -4.5));
            assert!(skirt.iter().any(|p| p.at[1] > 4.5));
            assert!(skirt.iter().any(|p| p.at[1] < -4.5));
            assert!(
                skirt.iter().all(|p| p.at[2] < 4.5),
                "skirt rose too high: {:?}",
                skirt.iter().map(|p| p.at[2]).collect::<Vec<_>>()
            );
            let center = puffs
                .iter()
                .find(|p| p.at[0].hypot(p.at[1]) < 0.5 && p.haze() < 0.)
                .expect("central crater plume");
            let skirt_top = skirt.iter().map(|p| p.at[2] + p.wide).fold(0., f64::max);
            assert!(
                center.at[2] - center.wide <= skirt_top,
                "hz={hz}: central dome ({:.2} ± {:.2}) detached above skirt top {skirt_top:.2}",
                center.at[2],
                center.wide
            );
            centers.push(center.at[2]);
            let mean_r =
                skirt.iter().map(|p| p.at[0].hypot(p.at[1])).sum::<f64>() / skirt.len() as f64;
            radii.push(mean_r);
        }
        for &r in &radii[1..] {
            assert!(
                (radii[0] / r - 1.).abs() < 0.05,
                "15/60/240 Hz skirt radius drifted: {radii:?}"
            );
        }
        for &z in &centers[1..] {
            assert!(
                (centers[0] / z - 1.).abs() < 0.05,
                "15/60/240 Hz central plume height drifted: {centers:?}"
            );
        }
    }

    /// Repeated blasts and concurrent nearby dust sources must never hijack or
    /// link into an existing blast skirt ring, and non-finite inputs are ignored.
    #[test]
    fn repeated_blasts_and_nearby_dust_do_not_hijack_skirt_rings() {
        let dt = 1. / 60.;
        let mut wakes = Wakes::default();
        let blast = Blow {
            at: [0., 0., 0.],
            wide: 4.,
            force: [0., 0., 600. / dt],
            heat: 0.,
            vapour: 0.,
        };
        let bad = Blow {
            force: [0., 0., f64::NAN],
            ..blast
        };
        wakes.blast_skirt(dt, bad, 40. / dt, fair);
        wakes.blast_skirt(f64::INFINITY, blast, 40. / dt, fair);
        wakes.blast_skirt(dt, blast, f64::INFINITY, fair);
        assert!(wakes.puffs().next().is_none());

        // Two blasts in the same tick plus a nearby continuous dust source.
        wakes.blast_skirt(dt, blast, 40. / dt, fair);
        wakes.blast_skirt(dt, blast, 40. / dt, fair);
        let nearby = Blow {
            at: [1., 0., 1.],
            wide: 3.,
            force: [0., 0., 400.],
            heat: 0.,
            vapour: 0.,
        };
        wakes.gather(dt, std::iter::once((nearby, Cargo::Dust(6.))), fair);
        wakes.live(dt, fair);

        // Consecutive-tick blast at the same spot alongside the continuous dust.
        wakes.blast_skirt(dt, blast, 40. / dt, fair);
        wakes.gather(dt, std::iter::once((nearby, Cargo::Dust(6.))), fair);
        wakes.live(dt, fair);

        assert!(wakes.valid());
        let expected_mass = 3. * 40. + 2. * 6. * dt;
        let total: f64 = wakes.puffs().map(|p| p.cargo.mass()).sum();
        assert!(
            (total - expected_mass).abs() < 1e-9,
            "mass mismatch: {total} vs {expected_mass}"
        );
        // Three blasts produce 3 rings (9 puffs each) + 3 standalone centers (1 puff each)
        // + 1 continuous dust row (1 puff) = 7 rows, none merged across rings.
        assert_eq!(wakes.rows.len(), 7, "rows merged or hijacked");
        let rings = wakes.rows.iter().filter(|r| r.puffs.len() == 9).count();
        assert_eq!(rings, 3, "expected 3 intact 9-puff rings, got {rings}");
    }
}
