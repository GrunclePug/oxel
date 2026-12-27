//! Heat in one column of ground, snow, ice and water, and what passes between
//! it, the sky and the lowest air. Everything is a stack of slabs, top first,
//! and one rule serves them all: wet soil, a pack of snow, a frozen puddle.
//!
//! A step is one backward Euler step of heat with melting inside it, so it
//! holds at any length: a second in front of the player, hours for ground that
//! is caught up later. Measured: 1 against 300 s (`sky/snow-in-spring-near-and-far`)
//! and 16 s against steps that grow to 3 hours with their age (`plot.rs`).
use crate::{air::SIGMA, planet::STANDARD_GRAVITY};
use oxel_soil::snow::{self, Snow};

/// J/kg from ice to water.
pub const FUSION: f64 = 334e3;
/// From ice to vapour. Vapour carries this much heat over ice at 0 degrees C.
pub const SUBLIME: f64 = 2.834e6;
/// 0 degrees C in K.
pub const ZERO: f64 = 273.15;
pub const C_WATER: f64 = 4186.;
pub const C_ICE: f64 = 2100.;
/// Densities, kg/m3.
pub const ICE: f64 = 917.;
pub const WATER: f64 = 1000.;
/// W/(m K)
const ICE_CONDUCTS: f64 = 2.22;
/// Heat between stirred water and what it touches, W/(m2 K), from a plate that
/// is cooled from above by a few kelvin (Churchill and Chu 1975).
const STIRRED: f64 = 400.;
/// Frost, kg/m3. It lies as loose as new snow without any wind.
const HOAR: f64 = 100.;
/// Of FSM2 (Essery 2015, MIT licence): times in which snow darkens. How it
/// settles is a law of `oxel-soil`.
const DARKEN_COLD: f64 = 1000. * 3600.;
const DARKEN_WET: f64 = 100. * 3600.;
pub const WHITE: f64 = 0.85;
const OLD: f64 = 0.5;
/// Water that soaked snow holds for its volume (Coleou and Lesaffre 1998), as in
/// `oxel-hydro`.
pub const HOLDS: f64 = 0.03;
/// Water that a pack keeps for its ice while it melts from above. Water finds its
/// way down in fingers, so most of the pack never gets soaked. Under the measured
/// winter of `sky/winter-in-the-alps` this gives 449 kg/m2 at the most and `HOLDS`
/// of the volume 488, where 434 were measured.
const KEEPS: f64 = 0.03;
/// Snow that hides half of the ground, kg/m2.
const HIDES: f64 = 5.;
/// Snow or frost below this has no warmth of its own: it lies on the next slab
/// and is as warm as that, kg/m2. A slab as light as a film would swing by
/// thousands of kelvin in a step.
const THIN: f64 = 0.3;
/// Most slabs of one column.
pub const MOST: usize = 20;
/// Deepest top slab of snow, m, and deepest second one.
const SKIN: [f64; 2] = [0.04, 0.2];

/// What soil is like where it holds no water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Soil {
    /// Heat capacity, J/(m3 K).
    pub dry: f64,
    /// Heat conduction, W/(m K).
    pub conducts: f64,
    /// Water that its pores can hold, kg/m3.
    pub pores: f64,
}
impl Soil {
    pub const fn new(dry: f64, conducts: f64) -> Self {
        Self {
            dry,
            conducts,
            pores: 400.,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Matter {
    /// Settles, darkens and holds little water.
    #[default]
    Snow,
    Soil(Soil),
    /// Ice that is no lid on water: a glacier. What melts runs off.
    Ice,
    /// Open water. Its ice floats on top, and the water below is stirred.
    Pool,
}

/// Per square metre. The heat counts from ice at 0 degrees C, so ice at that
/// temperature has none and water has [`FUSION`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slab {
    pub matter: Matter,
    /// m
    pub depth: f64,
    /// kg
    pub water: f64,
    /// kg
    pub ice: f64,
    /// J
    pub heat: f64,
}

/// Which way heat and temperature hang together.
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Frozen,
    /// Ice and water side by side, at 0 degrees C whatever happens.
    Mixed,
    Thawed,
}

impl Slab {
    /// A slab at a temperature. `wet` is its water or ice, kg.
    pub fn at(matter: Matter, depth: f64, wet: f64, t: f64) -> Self {
        let mut s = Self {
            matter,
            depth,
            water: if t < ZERO { 0. } else { wet },
            ice: if t < ZERO { wet } else { 0. },
            heat: 0.,
        };
        s.heat = s.capacity() * (t - ZERO) + FUSION * s.water;
        s
    }
    pub fn mass(&self) -> f64 {
        self.water + self.ice
    }
    /// J/(m2 K)
    pub fn capacity(&self) -> f64 {
        self.dry() + C_WATER * self.water + C_ICE * self.ice
    }
    pub fn t(&self) -> f64 {
        ZERO + (self.heat - FUSION * self.water) / self.capacity()
    }
    fn dry(&self) -> f64 {
        match self.matter {
            Matter::Soil(s) => s.dry * self.depth,
            _ => 0.,
        }
    }
    fn phase(&self, heat: f64) -> Phase {
        if heat <= 0. {
            Phase::Frozen
        } else if heat >= FUSION * self.mass() {
            Phase::Thawed
        } else {
            Phase::Mixed
        }
    }
    /// Freezes or melts until heat and temperature agree.
    pub fn agree(&mut self) {
        let mass = self.mass();
        // Heat of all-ice and all-water at 0 degrees C are 0 and FUSION * mass.
        self.water = (self.heat / FUSION).clamp(0., mass);
        self.ice = mass - self.water;
    }
    /// Resistance to heat from its middle to its top and to its bottom, m2 K/W.
    fn resists(&self) -> [f64; 2] {
        let k = match self.matter {
            Matter::Soil(s) => s.conducts,
            // Yen 1981, as in FSM2.
            Matter::Snow => ICE_CONDUCTS * (self.mass() / self.depth / WATER).min(1.).powf(1.885),
            Matter::Ice => ICE_CONDUCTS,
            Matter::Pool if self.water <= 0. => ICE_CONDUCTS,
            // The front between ice and water is at 0 degrees C, like the slab.
            Matter::Pool => {
                let lid = self.ice / ICE / ICE_CONDUCTS;
                return [lid + 1. / STIRRED, 1. / STIRRED];
            }
        };
        [0.5 * self.depth / k; 2]
    }
    /// Water that stays when the rest may leave, kg.
    fn room(&self) -> f64 {
        match self.matter {
            Matter::Snow => KEEPS * self.ice,
            Matter::Soil(s) => (s.pores * self.depth - self.ice).max(0.),
            Matter::Ice => 0.,
            Matter::Pool => f64::INFINITY,
        }
    }
    /// How much more water makes it deeper, m.
    fn swells(&self, water: f64) -> f64 {
        match self.matter {
            Matter::Pool => water / WATER,
            _ => 0.,
        }
    }
    /// Takes a share of everything out.
    fn part(&mut self, share: f64) -> Slab {
        let s = Slab {
            matter: self.matter,
            depth: self.depth * share,
            water: self.water * share,
            ice: self.ice * share,
            heat: self.heat * share,
        };
        self.depth -= s.depth;
        self.water -= s.water;
        self.ice -= s.ice;
        self.heat -= s.heat;
        s
    }
    fn join(&mut self, s: Slab) {
        self.depth += s.depth;
        self.water += s.water;
        self.ice += s.ice;
        self.heat += s.heat;
        self.agree();
    }
}

/// What comes down: light, W/m2, and water, kg/(m2 s) and K.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Down {
    pub sun: f64,
    /// Infrared.
    pub glow: f64,
    pub rain: f64,
    pub snow: f64,
    pub t_fall: f64,
    /// Wind 10 m up, m/s. It packs the snow that falls.
    pub breeze: f64,
}

/// The lowest air as the ground meets it. After the step its temperature is
/// `t + dt_per_heat * H` and its humidity `q + dq_per_vapour * E`, so that a
/// stiff pair is solved at once. Zero for air that nothing can change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lowest {
    pub t: f64,
    pub q: f64,
    pub dt_per_heat: f64,
    pub dq_per_vapour: f64,
    /// Density times exchange speed, kg/(m2 s).
    pub exchange: f64,
    /// J/(kg K)
    pub cp: f64,
    pub p: f64,
}
impl Lowest {
    /// No air at all.
    pub const NONE: Self = Self {
        t: 200.,
        q: 0.,
        dt_per_heat: 0.,
        dq_per_vapour: 0.,
        exchange: 0.,
        cp: 1000.,
        p: 1e5,
    };
}

/// What crossed the surface in one step, per m2: J and kg, upwards positive
/// for `heat` and `vapour`. Both sides book these numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crossed {
    pub sun: f64,
    /// Infrared, down minus up.
    pub glow: f64,
    pub heat: f64,
    pub vapour: f64,
    pub fell: f64,
    /// Heat of what fell and of what ran off.
    pub fell_heat: f64,
    pub ran: f64,
    pub ran_heat: f64,
    /// Snow that turned to water.
    pub melt: f64,
    /// Water that froze again in the slabs of snow, from the top. In the first
    /// one it is the crust of a sunny day.
    pub froze: [f64; 3],
    /// Temperature of the surface at the end, K.
    pub surface: f64,
}

impl Crossed {
    /// This and what crossed later.
    pub fn then(self, next: &Self) -> Self {
        Self {
            sun: self.sun + next.sun,
            glow: self.glow + next.glow,
            heat: self.heat + next.heat,
            vapour: self.vapour + next.vapour,
            fell: self.fell + next.fell,
            fell_heat: self.fell_heat + next.fell_heat,
            ran: self.ran + next.ran,
            ran_heat: self.ran_heat + next.ran_heat,
            melt: self.melt + next.melt,
            froze: std::array::from_fn(|i| self.froze[i] + next.froze[i]),
            surface: next.surface,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ground {
    pub slabs: Vec<Slab>,
    /// Most slabs of snow.
    pub snow_slabs: usize,
    /// Of the ground without snow.
    pub albedo: f64,
    pub snow_albedo: f64,
    pub emits: f64,
    /// Share of free evaporation that bare soil allows, 0 to 1. By itself it
    /// follows from the water in the top slab.
    pub wet: Option<f64>,
    /// Snow weighs on the snow below it, m/s2.
    pub gravity: f64,
}

/// Humidity of saturated air, kg/kg, over ice below 0 degrees C (Murray 1967).
pub fn saturated(t: f64, p: f64) -> f64 {
    let (a, b) = if t < ZERO {
        (21.875, 7.66)
    } else {
        (17.269, 35.86)
    };
    let e = 610.78 * (a * (t - ZERO) / (t - b)).exp();
    0.622 * e / (p - 0.378 * e).max(e)
}

/// Share of free evaporation that soil with `water` kg/m3 allows. Lee and
/// Pielke 1992, with the soil's hold after a day of draining as 0.6 of its pores.
fn allows(soil: &Soil, water: f64) -> f64 {
    let share = (water / (0.6 * soil.pores)).clamp(0., 1.);
    (0.5 * (1. - (std::f64::consts::PI * share).cos())).powi(2)
}

impl Ground {
    pub fn new(slabs: Vec<Slab>) -> Self {
        assert!(!slabs.is_empty() && slabs.len() + 3 <= MOST);
        Self {
            slabs,
            snow_slabs: 3,
            albedo: 0.25,
            snow_albedo: WHITE,
            gravity: STANDARD_GRAVITY,
            emits: 0.95,
            wet: None,
        }
    }
    /// Slabs that grow with depth, each `growth` times the one above it.
    /// `water` is what its pores hold, kg/m3.
    pub fn soil(count: usize, first: f64, growth: f64, soil: Soil, water: f64, t: f64) -> Self {
        let slab = |i| {
            let depth = first * growth.powi(i as i32);
            Slab::at(Matter::Soil(soil), depth, water * depth, t)
        };
        Self::new((0..count).map(slab).collect())
    }
    /// The slabs of snow, from the top.
    pub fn snow(&self) -> &[Slab] {
        let n = self.slabs.iter().take_while(|s| s.matter == Matter::Snow);
        &self.slabs[..n.count()]
    }
    /// J/m2
    pub fn heat(&self) -> f64 {
        self.slabs.iter().map(|s| s.heat).sum()
    }
    /// Water and ice, kg/m2.
    pub fn water(&self) -> f64 {
        self.slabs.iter().map(Slab::mass).sum()
    }
    /// Snow on the ground, kg/m2 and m.
    pub fn pack(&self) -> (f64, f64) {
        let add = |(m, d), s: &Slab| (m + s.mass(), d + s.depth);
        self.snow().iter().fold((0., 0.), add)
    }
    /// Share of the ground that snow hides. Thin snow lets it through.
    pub fn covered(&self) -> f64 {
        let (pack, _) = self.pack();
        pack / (pack + HIDES)
    }
    /// Share of the sunlight that it sends back.
    pub fn bright(&self) -> f64 {
        self.albedo + (self.snow_albedo - self.albedo) * self.covered()
    }
    /// Temperature `depth` metres below the bare ground.
    pub fn at_depth(&self, depth: f64) -> f64 {
        let bare = &self.slabs[self.snow().len()..];
        let mut z = 0.;
        let mut last = (0., bare[0].t());
        for s in bare {
            let middle = (z + 0.5 * s.depth, s.t());
            if middle.0 >= depth {
                let w = (depth - last.0) / (middle.0 - last.0);
                return last.1 + (middle.1 - last.1) * w;
            }
            last = middle;
            z += s.depth;
        }
        last.1
    }

    /// Temperature so many metres above the bottom of the lowest slab.
    pub(crate) fn above_floor(&self, height: f64) -> f64 {
        let mut top = 0.;
        let inside = |s: &&Slab| {
            top += s.depth;
            top > height
        };
        let found = self.slabs.iter().rev().find(inside);
        found.unwrap_or(&self.slabs[0]).t()
    }

    /// One step of any length. What crossed the surface is for the air to book.
    pub fn step(&mut self, sky: &Down, air: &Lowest, dt: f64) -> Crossed {
        let mut out = self.falls(sky, dt);
        out.sun = dt * sky.sun * (1. - self.bright());
        let ice = |g: &Self| {
            let snow = g.snow();
            let from = |i: usize| snow.iter().skip(i).map(|s| s.ice);
            [
                from(0).take(1).sum(),
                from(1).take(1).sum(),
                from(2).sum::<f64>(),
            ]
        };
        let before = ice(self);
        self.conducts(sky.glow, air, dt, &mut out);
        let snowy = before[0] > 0. || !self.snow().is_empty();
        for (i, (before, after)) in before.into_iter().zip(ice(self)).enumerate() {
            let gone = if i == 0 && snowy { out.vapour } else { 0. };
            let melt = before - after - gone;
            out.melt += melt.max(0.);
            out.froze[i] += (-melt).max(0.);
        }
        self.drains(&mut out);
        self.ages(sky.snow, dt);
        self.arrange();
        out
    }

    /// Lays thin snow into the slab below it. What stays ice there comes back,
    /// as a slab that `returns` puts on top again.
    fn lays(&mut self) -> Option<Slab> {
        let [thin, below, ..] = self.slabs[..] else {
            return None;
        };
        if thin.matter != Matter::Snow || below.matter == Matter::Snow || thin.mass() > THIN {
            return None;
        }
        self.slabs.remove(0);
        let below = &mut self.slabs[0];
        let depth = below.depth;
        below.join(thin);
        let ice = thin.mass().min(below.ice);
        below.depth = depth + below.swells(thin.mass() - ice);
        (ice > 0.).then_some(Slab { ice, ..thin })
    }
    /// Melting takes it before it takes the ice in the ground.
    fn returns(&mut self, thin: Slab) {
        let below = &mut self.slabs[0];
        let ice = thin.ice.min(below.ice);
        below.depth += below.swells(thin.ice - ice);
        if ice <= 0. {
            return;
        }
        let heat = ice * C_ICE * (below.t() - ZERO).min(0.);
        below.ice -= ice;
        below.heat -= heat;
        below.agree();
        let snow = Slab {
            matter: Matter::Snow,
            depth: ice / (thin.mass() / thin.depth).max(1.),
            water: 0.,
            ice,
            heat,
        };
        self.slabs.insert(0, snow);
    }

    /// Heat through the surface and from slab to slab.
    fn conducts(&mut self, glow: f64, air: &Lowest, dt: f64, out: &mut Crossed) {
        let mut thin = self.lays();
        let n = self.slabs.len();
        let (mut link, mut phase) = ([0.; MOST], [Phase::Mixed; MOST]);
        let mut below = 0.;
        for (i, s) in self.slabs.iter().enumerate() {
            let [up, down] = s.resists();
            // `link[i]` joins a slab with what lies above it.
            link[i] = dt / (below + up);
            below = down;
            phase[i] = s.phase(s.heat);
        }
        let top = self.slabs[0];
        let soil = matches!(top.matter, Matter::Soil(_));
        let old = top.t();
        let held = !soil && top.ice > 0.;
        // Vapour takes SUBLIME with it. The slab gives what its water held.
        let frozen = thin.is_some() || held || soil && top.water <= 0. && old < ZERO;
        let allowed = match top.matter {
            Matter::Soil(s) if thin.is_none() => self
                .wet
                .unwrap_or_else(|| allows(&s, top.water / top.depth)),
            _ => 1.,
        };
        let own = if frozen {
            C_ICE * (old - ZERO).min(0.)
        } else {
            FUSION + C_WATER * (old - ZERO)
        };
        let has = match &thin {
            Some(snow) => snow.ice,
            None if frozen => top.ice,
            None => top.water,
        };
        let (mut heat, mut t) = ([0.; MOST], [0.; MOST]);
        let (mut ts, mut vapour) = (old, 0.);
        for _ in 0..6 {
            // From the bottom up: T[i] = a[i] + b[i] T[i-1]. The top slab then
            // answers the surface alone: T[0] = a[0] + b[0] Ts.
            let (mut a, mut b) = ([0.; MOST], [0.; MOST]);
            for i in (0..n).rev() {
                if phase[i] == Phase::Mixed {
                    (a[i], b[i]) = (ZERO, 0.);
                    continue;
                }
                let s = &self.slabs[i];
                let (hold, base) = match phase[i] {
                    Phase::Thawed => (s.dry() + C_WATER * s.mass(), FUSION * s.mass()),
                    _ => (s.dry() + C_ICE * s.mass(), 0.),
                };
                let (mut d, mut r) = (hold + link[i], hold * ZERO + s.heat - base);
                if i + 1 < n {
                    d += link[i + 1] * (1. - b[i + 1]);
                    r += link[i + 1] * a[i + 1];
                }
                (a[i], b[i]) = (r / d, link[i] / d);
            }
            // The surface has no mass: sun + sky - its own glow - air - vapour
            // = ground. Glow and vapour bend with temperature. Three rounds
            // bring them within 0.01 K.
            let ground = |ts: f64| link[0] * (ts - a[0] - b[0] * ts);
            let k = dt * air.exchange * air.cp;
            let k = k / (1. + k * air.dt_per_heat);
            for _ in 0..3 {
                let t4 = SIGMA * self.emits * ts.powi(4);
                let steep = 4. * t4 / ts;
                let q = saturated(ts, air.p);
                let dq = (saturated(ts + 0.1, air.p) - q) / 0.1;
                // Dew and frost need no wet ground.
                let wet = if q < air.q { 1. } else { allowed };
                let e = dt * wet * air.exchange;
                let e = e / (1. + e * air.dq_per_vapour);
                let base = out.sun + dt * (self.emits * glow - t4 + steep * ts) + k * air.t
                    - e * (SUBLIME - own) * (q - dq * ts - air.q)
                    + link[0] * a[0];
                let slope = dt * steep + k + e * (SUBLIME - own) * dq + link[0] * (1. - b[0]);
                let mut next = base / slope;
                // Melting snow or bare ice cannot get warmer. What is left over
                // melts it.
                if held {
                    next = next.min(ZERO);
                }
                out.glow = dt * (self.emits * glow - t4 - steep * (next - ts));
                out.heat = k * (next - air.t);
                // No more can leave than the slab has.
                vapour = (e * (q + dq * (next - ts) - air.q)).min(0.9 * has);
                ts = next;
            }
            // `into` equals what is conducted unless the surface was held at 0
            // degrees C or vapour ran short. The rest stays in the top slab.
            let into = out.sun + out.glow - out.heat - vapour * (SUBLIME - own);
            let rest = into - ground(ts);
            // Book the flows, not the temperatures, so that rounding cancels.
            let mut from_above = ground(ts) + rest;
            for i in 0..n {
                t[i] = a[i] + b[i] * if i == 0 { ts } else { t[i - 1] };
            }
            let mut settled = true;
            for i in 0..n {
                let on = if i + 1 < n {
                    link[i + 1] * (t[i] - t[i + 1])
                } else {
                    0.
                };
                heat[i] = self.slabs[i].heat + from_above - on;
                from_above = on;
                let ends = self.slabs[i].phase(heat[i]);
                settled &= ends == phase[i];
                phase[i] = ends;
            }
            if settled {
                break;
            }
        }
        for (s, h) in self.slabs.iter_mut().zip(heat) {
            s.heat = h;
        }
        out.surface = ts;
        out.vapour = vapour;
        if let Some(snow) = &mut thin {
            // What leaves or settles is this snow.
            snow.depth *= (1. - vapour / snow.ice).max(0.);
            snow.ice -= vapour;
            self.slabs[0].ice -= vapour;
            self.slabs[0].heat -= vapour * own;
        } else {
            self.breathes(vapour, own, frozen);
        }
        for s in &mut self.slabs {
            let before = s.ice;
            s.agree();
            if s.matter == Matter::Snow && before > 0. && s.ice < before {
                s.depth *= (s.ice / before).max(1e-9);
            }
        }
        if let Some(snow) = thin {
            self.returns(snow);
        }
    }

    /// Vapour leaves the top slab with the heat `own` that it had there, or
    /// comes in as dew or frost.
    fn breathes(&mut self, vapour: f64, own: f64, frozen: bool) {
        let bare = matches!(self.slabs[0].matter, Matter::Soil(_));
        if vapour < 0. && frozen && bare {
            // Frost stands on the ground, white and loose.
            let frost = Slab {
                matter: Matter::Snow,
                depth: -vapour / HOAR,
                water: 0.,
                ice: -vapour,
                heat: -vapour * own,
            };
            self.slabs.insert(0, frost);
            return;
        }
        let s = &mut self.slabs[0];
        if frozen {
            s.ice -= vapour
        } else {
            s.water -= vapour
        }
        s.heat -= vapour * own;
        match s.matter {
            Matter::Soil(_) => (),
            Matter::Snow => s.depth *= s.mass() / (s.mass() + vapour),
            _ => s.depth -= vapour / if frozen { ICE } else { WATER },
        }
    }

    fn falls(&mut self, sky: &Down, dt: f64) -> Crossed {
        let (snow, rain) = (sky.snow * dt, sky.rain * dt);
        let cold = C_ICE * (sky.t_fall.min(ZERO) - ZERO);
        let warm = FUSION + C_WATER * (sky.t_fall.max(ZERO) - ZERO);
        if snow > 0. {
            let fresh = Slab {
                matter: Matter::Snow,
                depth: snow / snow::new_density(sky.t_fall - ZERO, sky.breeze),
                water: 0.,
                ice: snow,
                heat: snow * cold,
            };
            let top = &mut self.slabs[0];
            // Warm soil melts the first flakes and stays warm.
            let spare = top.heat - FUSION * top.water;
            let melts = top.ice <= 0. && spare > snow * (FUSION - cold);
            match top.matter {
                Matter::Soil(_) if melts => top.join(Slab { depth: 0., ..fresh }),
                Matter::Snow => top.join(fresh),
                // Open water swallows it.
                Matter::Pool if top.ice <= 0. => {
                    top.join(Slab {
                        depth: snow / WATER,
                        ..fresh
                    });
                }
                _ => self.slabs.insert(0, fresh),
            }
        }
        if rain > 0. {
            let s = &mut self.slabs[0];
            s.water += rain;
            s.heat += rain * warm;
            if s.matter == Matter::Pool {
                s.depth += rain / WATER;
            }
            s.agree();
        }
        Crossed {
            fell: snow + rain,
            fell_heat: snow * cold + rain * warm,
            ..Crossed::default()
        }
    }

    /// Water sinks from slab to slab. What the last one cannot hold runs off,
    /// and so does what meets tight ice.
    fn drains(&mut self, out: &mut Crossed) {
        let n = self.slabs.len();
        for i in 0..n {
            let s = &mut self.slabs[i];
            let extra = s.water - s.room();
            if extra <= 0. {
                continue;
            }
            let heat = extra * (FUSION + C_WATER * (s.t() - ZERO).max(0.));
            s.water -= extra;
            s.heat -= heat;
            let tight = s.matter == Matter::Ice;
            if tight {
                s.depth = s.mass() / ICE;
            }
            if i + 1 < n && !tight {
                let next = &mut self.slabs[i + 1];
                next.water += extra;
                next.heat += heat;
                if next.matter == Matter::Pool {
                    next.depth += extra / WATER;
                }
                next.agree();
            } else {
                out.ran += extra;
                out.ran_heat += heat;
            }
        }
    }

    /// Snow settles under what lies on it and darkens, faster when wet.
    fn ages(&mut self, fell: f64, dt: f64) {
        let (mut wet, mut load) = (None, 0.);
        for s in &mut self.slabs {
            if s.matter != Matter::Snow {
                break;
            }
            wet.get_or_insert(s.water > 0.);
            let mut snow = Snow {
                depth: s.depth,
                swe: s.ice / WATER,
                liquid: s.water / WATER,
                temperature: s.t() - ZERO,
                ..Snow::default()
            };
            snow.rest_under(load, dt);
            s.depth = snow.depth;
            load += self.gravity * s.mass();
        }
        let Some(wet) = wet else {
            // The next snow is new.
            self.snow_albedo = WHITE;
            return;
        };
        let a = &mut self.snow_albedo;
        let darkens = if wet { DARKEN_WET } else { DARKEN_COLD };
        *a = OLD + (*a - OLD) * (-dt / darkens).exp();
        // 10 kg/m2 of new snow make the pack white again.
        *a += (WHITE - *a) * (1. - (-fell * dt / 10.).exp());
    }

    /// Keeps the top slab of snow thin, so that it follows the hours and not
    /// the days.
    fn arrange(&mut self) {
        while self.slabs[0].matter == Matter::Snow && self.slabs[0].ice < 1e-6 {
            let gone = self.slabs.remove(0);
            let s = &mut self.slabs[0];
            s.water += gone.mass();
            s.heat += gone.heat;
            s.agree();
        }
        let mut snow = self.snow().len();
        let mut i = 0;
        while i < snow && i + 1 < self.snow_slabs {
            let Some(&most) = SKIN.get(i) else { break };
            let (depth, last) = (self.slabs[i].depth, i + 1 == snow);
            if depth > 1.5 * most || (!last && depth > most) {
                let extra = self.slabs[i].part(1. - most / depth);
                if last {
                    self.slabs.insert(i + 1, extra);
                    snow += 1;
                } else {
                    self.slabs[i + 1].join(extra);
                }
            } else if !last && depth < 0.7 * most {
                let below = self.slabs[i + 1].depth;
                if below < 1.2 * most {
                    let all = self.slabs.remove(i + 1);
                    self.slabs[i].join(all);
                    snow -= 1;
                } else {
                    let up = self.slabs[i + 1].part((most - depth) / below);
                    self.slabs[i].join(up);
                }
            }
            i += 1;
        }
    }
}
