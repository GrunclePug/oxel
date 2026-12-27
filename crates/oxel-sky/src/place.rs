//! The sky over one place: sun and night, wind, warmth, clouds, rain and snow.
//! It is worked out a few seconds ahead, and whoever asks for a moment gets it
//! from between two of these. The weather at large comes in as a [`Spell`],
//! from a hand, a climate or the weather of a whole planet.
use crate::air::{Air, Profile, SIGMA};
use crate::ground::{Down, FUSION, Ground, Lowest, Matter, SUBLIME, Slab, Soil, ZERO, saturated};
use crate::light::{COLOURS, Light, clean_air, clear, clouded, dusk, dusty, straight, vapour_glow};
use crate::look::{Layer, Veil};
use crate::near::{LEVELS, Near, Rough};
use crate::past::{Page, Past};
use crate::pattern::{OCTAVES, Pattern};
use crate::planet::Planet;
use crate::plot::Gas;
use crate::wind::Wind;
use std::f64::consts::PI;
use std::sync::Arc;

const N: usize = LEVELS.len();
/// Longest step of the air, s of the sky, see `near.rs`.
const STEP: f64 = 120.;
/// Time in which the air over a place becomes that of the weather at large, s.
/// The land upwind has the same day and night, so wind does not shorten it.
const RENEWS: f64 = 86_400.;
const WIND_RENEWS: f64 = 6. * 3600.;
/// Someone sees the clouds of some 10 km around, so waves shorter than 16 km
/// even out: this many are left.
const SEEN: usize = 3;
/// Cold air under a shower is so deep, m (Wakimoto 1982, 20 fronts of Illinois),
/// and runs out this much of the speed of its fall (Benjamin 1968, measured at
/// 0.7 to 0.8 by the same radar).
const POOL: f64 = 1300.;
const RUNS: f64 = 0.75;
/// Rain that cools such a pool half way to a wet thermometer, kg/(m2 s), and how
/// far its front runs, m. Set by hand, so that a shower of 20 mm/h out of air at
/// 25 degrees C and half full of vapour makes it 5 K colder, and its wind comes
/// some minutes before its rain.
const HEAVY: f64 = 7. / 3600.;
const FRONT: [f64; 2] = [3000., 7000.];

/// Height in which vapour thins out by a factor e, m.
pub(crate) const MOIST: f64 = 2500.;
/// Share of the rain that dries up on its way through dry air. No measurement
/// was found that fits all rain, so it is set so that a shower at a humidity of
/// a half loses a quarter.
const DRIES: f64 = 0.5;
/// Optical depth of the haze for each cm of water above. Deep, moist air is
/// also dusty air. Fitted to a desert, a coast and a prairie (rigs `sky/`).
const HAZE: f64 = 0.10;
/// Heights in which haze and dust thin out by a factor e, m.
const HAZY: f64 = 1500.;
/// The levels of the near air, from 130 to 800 m, whose humidity swells it.
const HAZE_FEELS: std::ops::Range<usize> = 5..9;
const DUSTY: f64 = 10e3;
/// Fog is no higher than this, m. Above it are clouds, which the weather counts.
const FOGGY: f64 = 300.;
/// What a kg/m3 of fog takes out of light on each metre, in drops of 8 um.
const FOG: f64 = 187.5;
/// Fog falls out within this time, s: drops of 20 um from 100 m.
const FOG_FALLS: f64 = 7200.;

/// Where a map lies on its planet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    /// Degrees, north and east positive.
    pub latitude: f64,
    pub longitude: f64,
    /// Height of its plane `y = 0` over the mean radius of the planet, m.
    pub height: f64,
    /// Where north is, in radians from +Z towards +X, like the wind.
    pub north: f64,
}
impl Default for Site {
    /// North is where maps have it, along -Z, and the sun rises over +X.
    fn default() -> Self {
        Self {
            latitude: 45.,
            longitude: 0.,
            height: 0.,
            north: PI,
        }
    }
}
impl Site {
    /// East, up and north as X, Y and Z of the map.
    pub fn axes(&self, [east, up, north]: [f64; 3]) -> [f64; 3] {
        let (x, z) = self.north.sin_cos();
        [north * x - east * z, up, north * z + east * x]
    }
    /// And back.
    pub fn compass(&self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let (a, b) = self.north.sin_cos();
        [z * a - x * b, y, x * a + z * b]
    }
}

/// What the weather at large does over a place, the same for 100 km around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spell {
    /// At the height of the place, Pa.
    pub pressure: f64,
    /// Mean of day and night 1.5 m above the ground, K.
    pub t: f64,
    /// Relative humidity with that, 0 to 1.
    pub humidity: f64,
    /// Wind that pressure drives above the drag of the ground, m/s to the east
    /// and to the north.
    pub wind: [f64; 2],
    /// How much warmer air is for each metre up when it is brought down again,
    /// K/m. 0.0035 is the mean of Earth, less makes tall clouds.
    pub firm: f64,
    /// Share of the sky under clouds.
    pub cloud: f64,
    /// Rain, or the water of snow, as a mean over the land, kg/(m2 s). 1/3600
    /// is a millimetre an hour.
    pub rain: f64,
    /// How much of it falls in showers, 0 to 1. The rest falls evenly out of all clouds.
    pub showers: f64,
    /// Optical depth of dust.
    pub dust: f64,
}
impl Spell {
    /// Usual air of a planet at a height, and no weather.
    pub fn usual(planet: &Planet, height: f64) -> Self {
        let air = Profile::of(planet).map(|p| p.at(height));
        Self {
            pressure: air.map_or(0., |a| a.pressure),
            t: air.map_or(200., |a| a.temperature),
            humidity: 0.,
            wind: [0.; 2],
            firm: 0.0035,
            cloud: 0.,
            rain: 0.,
            showers: 0.5,
            dust: 0.,
        }
    }
    /// A fair day of Earth at a height, with a daily mean in degrees C.
    pub fn fair(height: f64, celsius: f64) -> Self {
        Self {
            t: ZERO + celsius,
            humidity: 0.6,
            wind: [6., 0.],
            cloud: 0.2,
            ..Self::usual(&Planet::earth(), height)
        }
    }
}

/// The sky over a place at one moment, as others see it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// Time of the planet, s. 0 is midnight at longitude 0, on 1 January for Earth.
    pub clock: f64,
    /// Air at the heights of [`LEVELS`] above the ground: K, kg/kg, and m/s to
    /// the east and the north.
    pub t: [f64; N],
    pub q: [f64; N],
    pub u: [[f64; 2]; N],
    /// Pa at `y = 0`.
    pub pressure: f64,
    /// Temperature of open level ground, K.
    pub surface: f64,
    pub light: Light,
    /// The light where the sun finds a gap in the clouds, and in the shade of one.
    pub spots: [Light; 2],
    /// Share of the sky under clouds, and how high their base is, m above the ground.
    pub cloud: f64,
    pub base: f64,
    /// kg/(m2 s), and the temperature of what falls, K.
    pub rain: f64,
    pub snow: f64,
    pub t_fall: f64,
    /// Scattering and catching by haze and fog near the ground, 1/m. One sees
    /// 3.9 over this far.
    pub haze: f64,
    /// The same in colours and with its height, for whoever paints the sky.
    pub veil: Veil,
    /// 10 m above open ground, in the axes of the map.
    pub wind: Wind,
}

impl Moment {
    /// What lies between two moments. The wind turns by itself.
    pub(crate) fn part(&self, to: &Self, s: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * s;
        Self {
            clock: mix(self.clock, to.clock),
            t: std::array::from_fn(|i| mix(self.t[i], to.t[i])),
            q: std::array::from_fn(|i| mix(self.q[i], to.q[i])),
            u: std::array::from_fn(|i| [0, 1].map(|k| mix(self.u[i][k], to.u[i][k]))),
            pressure: mix(self.pressure, to.pressure),
            surface: mix(self.surface, to.surface),
            light: self.light.mix(&to.light, s),
            spots: [0, 1].map(|i| self.spots[i].mix(&to.spots[i], s)),
            cloud: mix(self.cloud, to.cloud),
            base: mix(self.base, to.base),
            rain: mix(self.rain, to.rain),
            snow: mix(self.snow, to.snow),
            t_fall: mix(self.t_fall, to.t_fall),
            haze: mix(self.haze, to.haze),
            veil: self.veil.mix(&to.veil, s),
            wind: self.wind,
        }
    }
}

/// Temperature of a wet thermometer, K: of a drop, a cloth or a puddle that
/// dries into this air.
pub fn wet_bulb(t: f64, q: f64, p: f64, cp: f64) -> f64 {
    let heat = (SUBLIME - FUSION) / cp;
    let mut wet = t;
    for _ in 0..6 {
        let s = saturated(wet, p);
        let steep = (saturated(wet + 0.1, p) - s) / 0.1;
        wet -= (wet - t + heat * (s - q)) / (1. + heat * steep);
    }
    wet
}

/// Share of what falls that falls as snow, by the temperature of a wet
/// thermometer near the ground. Wang and others 2019, half at 0.8 degrees C.
pub(crate) fn flakes(wet: f64) -> f64 {
    let share = 1. / (1. + 6.99e-5 * (2. * (wet - ZERO + 3.97)).exp());
    // Nobody counts one flake in a hundred drops, or the other way round.
    ((share - 0.01) / 0.98).clamp(0., 1.)
}

/// The air over a place and the open ground below it, moved on step by step.
#[derive(Clone, Debug)]
pub struct Sky {
    planet: Planet,
    profile: Option<Arc<Profile>>,
    site: Site,
    clock: f64,
    spell: Spell,
    near: Near,
    ground: Ground,
    surface: f64,
    /// Water that floats in the air as fog, kg/kg.
    mist: [f64; N],
    /// Clouds and showers, moved by the wind 2 km up.
    pattern: Pattern,
    /// Wind out of the showers around, m/s east and north, and how much colder
    /// it is, K.
    gust: ([f64; 2], f64),
    /// K that the weather at large has to be warmer or colder than it says, so
    /// that the mean of a day comes out right.
    lean: f64,
    past: Past,
}

impl Sky {
    /// A sky whose days have settled. `clock` is the time of the planet in
    /// seconds. The land around is short grass on loam until [`Self::over`]
    /// says otherwise.
    pub fn new(planet: Planet, site: Site, clock: f64, spell: Spell) -> Self {
        let mut ground = Ground::soil(8, 0.02, 1.6, Soil::new(1.3e6, 0.9), 100., spell.t);
        ground.albedo = 0.2;
        let rough = Rough {
            wind: 0.03,
            heat_share: Some(0.1),
        };
        let profile = Profile::of(&planet).map(Arc::new);
        let near = Self::air(&planet, profile.as_deref(), &site, &spell);
        let mut sky = Self {
            planet,
            profile,
            site,
            clock,
            spell,
            near,
            ground,
            surface: spell.t,
            mist: [0.; N],
            pattern: Pattern::default(),
            gust: Default::default(),
            lean: 0.,
            past: Past::default(),
        };
        sky.near.rough = rough;
        sky.settle();
        sky
    }
    /// Other land around: what it is made of and how rough it is.
    pub fn over(mut self, ground: Ground, rough: Rough) -> Self {
        (self.ground, self.near.rough) = (ground, rough);
        self.settle();
        self
    }
    fn air(planet: &Planet, profile: Option<&Profile>, site: &Site, spell: &Spell) -> Near {
        let still = profile.map_or_else(Air::default, |p| p.warmed(site.height, spell.t, 0.));
        let still = Air {
            pressure: spell.pressure.max(1e-9),
            ..still
        };
        let mut near = Near::new(&LEVELS, &still, planet.pull(site.height), spell.firm);
        near.coriolis = planet.orbit.coriolis(site.latitude);
        near.free = spell.wind;
        near.u.fill(spell.wind);
        for i in 0..N {
            near.q[i] = Self::moist(spell, LEVELS[i]);
        }
        near
    }
    /// Vapour that the weather at large has at a height.
    fn moist(spell: &Spell, z: f64) -> f64 {
        if spell.pressure <= 0. {
            return 0.;
        }
        spell.humidity * saturated(spell.t, spell.pressure) * (-z / MOIST).exp()
    }
    /// The days before, all with the weather of now and without rain, so that
    /// air and ground know what time it is.
    fn settle(&mut self) {
        let (now, ground) = (self.clock, self.ground.clone());
        let spell = std::mem::replace(&mut self.spell.rain, 0.);
        let dry = self.spell;
        let step = (self.planet.orbit.day.abs() / 720.).max(STEP);
        let steps = (10. * self.planet.orbit.day.abs() / step) as usize;
        self.clock -= steps as f64 * step;
        for _ in 0..steps {
            self.one(&dry, step);
        }
        // What dried up or froze meanwhile did not happen. Only heat did.
        let settled = std::mem::replace(&mut self.ground, ground);
        let mut from_below = 0.;
        for slab in self.ground.slabs.iter_mut().rev() {
            let t = settled.above_floor(from_below + 0.5 * slab.depth);
            from_below += slab.depth;
            let t = if matches!(slab.matter, Matter::Snow | Matter::Ice) {
                t.min(ZERO - 1e-6)
            } else {
                t
            };
            *slab = Slab::at(slab.matter, slab.depth, slab.mass(), t);
        }
        (self.clock, self.spell.rain) = (now, spell);
    }

    /// Another pattern of clouds and showers, by number.
    pub fn shuffle(&mut self, number: u32) {
        self.pattern = Pattern::default();
        // The largest wave repeats nowhere near this far.
        self.pattern
            .drift([977. * f64::from(number % 100_000), 311.], 1e4);
    }

    /// Moves on by `dt` seconds, in which the weather at large becomes `to`.
    pub fn step(&mut self, to: &Spell, dt: f64) {
        let (from, n) = (self.spell, (dt / STEP).ceil().max(1.));
        for k in 1..=n as usize {
            self.one(&from.part(to, k as f64 / n), dt / n);
        }
    }
    fn one(&mut self, spell: &Spell, dt: f64) {
        let before = std::mem::replace(&mut self.spell, *spell);
        let light = self.light(0.5 * dt);
        let begins = (self.clock, self.lowest());
        self.clock += dt;
        let airless = self.airless();
        let low = if airless {
            Lowest::NONE
        } else {
            self.near.lowest(self.surface, dt)
        };
        let aloft = [0, 1].map(|k| 0.5 * (self.near.u[9][k] + self.near.u[10][k]));
        self.pattern.drift(aloft, dt);
        self.fronts();
        let [rain, snow, t_fall] = self.falls();
        let down = Down {
            sun: light.level(),
            glow: light.glow,
            rain,
            snow,
            t_fall,
            breeze: self.near.rough.breeze(self.near.speed(0)),
        };
        self.ground.gravity = self.near.gravity;
        let crossed = self.ground.step(&down, &low, dt);
        self.surface = crossed.surface;
        if !airless {
            self.near.finish(&crossed, dt);
            self.renew(&before, dt);
            self.wets(rain + snow, dt);
            self.clouds(dt);
        }
        let ((from, a), b) = (begins, self.lowest());
        let [t, q, speed] = std::array::from_fn(|i| 0.5 * (a[i] + b[i]));
        let page = Page {
            from,
            to: self.clock,
            t,
            q,
            speed,
            pressure: if airless { 0. } else { self.near.p },
            rain,
            snow,
            t_fall,
            ..Page::default()
        };
        self.past.write(page.light(&self.site, &light));
    }
    /// Air at the lowest level: K, kg/kg and m/s.
    fn lowest(&self) -> [f64; 3] {
        let near = &self.near;
        [near.t(0) - self.gust.1, near.q[0], near.speed(0)]
    }
    fn airless(&self) -> bool {
        self.profile.is_none() || self.spell.pressure < 1.
    }
    /// The weather at large changes the whole column at once, and holds the
    /// mean of its days.
    fn renew(&mut self, before: &Spell, dt: f64) {
        let (spell, near) = (&self.spell, &mut self.near);
        let day = self.planet.orbit.day.abs();
        self.lean += (spell.t - near.t(0)) * (dt / (2. * day)).min(0.2);
        let share = 1. - (-dt / RENEWS).exp();
        let cools = near.gravity / near.cp;
        for (i, z) in LEVELS.iter().enumerate() {
            let want = spell.t + cools * LEVELS[0] + spell.firm * z + self.lean;
            near.theta[i] += spell.t - before.t;
            near.theta[i] += (want - near.theta[i]) * share;
            let (was, moist) = (Self::moist(before, *z), Self::moist(spell, *z));
            near.q[i] = (near.q[i] + moist - was).max(0.);
            near.q[i] += (moist - near.q[i]) * share;
            // Aloft it blows as the pressure says within hours. Near the ground
            // friction and night have their say (`near.rs`).
            let share = 1. - (-dt / WIND_RENEWS * z / (z + 1000.)).exp();
            // A front brings its wind along, down to where the ground holds it.
            let held = z / (z + 30.);
            for k in 0..2 {
                near.u[i][k] += (spell.wind[k] - before.wind[k]) * held;
                near.u[i][k] += (spell.wind[k] - near.u[i][k]) * share;
            }
        }
        near.free = spell.wind;
        near.rho *= spell.pressure / near.p;
        near.p = spell.pressure;
    }
    /// Rain dries up on its way and cools the air below the clouds.
    fn wets(&mut self, falls: f64, dt: f64) {
        if falls <= 0. {
            return;
        }
        let near = &mut self.near;
        // The lowest kilometre.
        let below = LEVELS.iter().take_while(|&&z| z < 1000.).count();
        let mass = |near: &Near, i: usize| near.rho * near.thick[i];
        let lacks = |near: &Near, i: usize| {
            (saturated(near.t(i), near.p) - near.q[i]).max(0.) * mass(near, i)
        };
        let all: f64 = (0..below).map(|i| lacks(near, i)).sum();
        let room: f64 = (0..below)
            .map(|i| saturated(near.t(i), near.p) * mass(near, i))
            .sum();
        let share = DRIES * all / room;
        // A share of what left the cloud. The ground gets the rest.
        let dried = (falls * dt * share / (1. - share)).min(0.3 * all);
        for i in 0..below {
            let q = dried * lacks(near, i) / all.max(1e-9) / mass(near, i);
            near.q[i] += q;
            near.theta[i] -= (SUBLIME - FUSION) / near.cp * q;
        }
    }
    /// Air that is too moist makes fog, and dry air takes it up again. Higher up
    /// that makes the clouds of a fair day. The weather at large counts those.
    fn clouds(&mut self, dt: f64) {
        let near = &mut self.near;
        let heat = (SUBLIME - FUSION) / near.cp;
        for i in 0..N {
            let (t, all) = (near.t(i), near.q[i] + self.mist[i]);
            let full = saturated(t, near.p);
            if self.mist[i] == 0. && near.q[i] <= full {
                continue;
            }
            // Warmed by what turns to water, it holds a little more.
            let steep = (saturated(t + 0.1, near.p) - full) / 0.1;
            let turns = ((near.q[i] - full) / (1. + heat * steep)).clamp(-self.mist[i], near.q[i]);
            near.q[i] -= turns;
            near.theta[i] += heat * turns;
            let floats = (all - near.q[i]).max(0.) * (-dt / FOG_FALLS).exp();
            let is_fog = LEVELS[i] < FOGGY && floats > 1e-7;
            self.mist[i] = if is_fog { floats } else { 0. };
        }
    }
    /// What falls some metres to the east and north of here, kg/(m2 s).
    fn falls_at(&self, place: [f64; 2]) -> f64 {
        let s = &self.spell;
        if s.rain <= 0. {
            return 0.;
        }
        s.rain * self.pattern.falls(place, OCTAVES, s.cloud, s.showers)
    }
    /// Cold air runs out from under the showers around, ahead of their rain.
    fn fronts(&mut self) {
        self.gust = Default::default();
        if self.spell.rain * self.spell.showers <= 0. {
            return;
        }
        let near = &self.near;
        let wet = wet_bulb(near.t(0), near.q[0], near.p, near.cp);
        let mut out = [0.; 2];
        for far in FRONT {
            for k in 0..8 {
                let (n, e) = (f64::from(k) * PI / 4.).sin_cos();
                let rain = self.falls_at([e * far, n * far]);
                let cold = rain / (rain + HEAVY);
                (out[0], out[1]) = (out[0] - e * cold, out[1] - n * cold);
            }
        }
        // Rain on one whole side makes 1. Rain all around leaves no way out.
        let out = out.map(|k| k / (2. * (1. + 2f64.sqrt())));
        let force = out[0].hypot(out[1]);
        let colder = (near.t(0) - wet).max(0.) * force;
        let speed = RUNS * (near.gravity * POOL * colder / near.t(0)).sqrt();
        self.gust = (out.map(|k| k / force.max(1e-9) * speed), colder);
    }
    /// Rain and snow at the ground, kg/(m2 s), and their temperature.
    fn falls(&self) -> [f64; 3] {
        let (near, falls) = (&self.near, self.falls_at([0.; 2]));
        let wet = wet_bulb(near.t(0), near.q[0], near.p, near.cp);
        let snow = falls * flakes(wet);
        [falls - snow, snow, wet]
    }

    /// Share of the sky that clouds cover for someone here.
    fn cloud(&self) -> f64 {
        self.pattern.cloud([0.; 2], SEEN, self.spell.cloud)
    }

    /// The light so many seconds from now.
    pub fn light(&self, ahead: f64) -> Light {
        self.light_under(self.cloud(), ahead)
    }
    /// Under a sky of which clouds cover this much.
    fn light_under(&self, cloud: f64, ahead: f64) -> Light {
        let Self {
            planet,
            site,
            spell,
            near,
            ..
        } = self;
        let sun = planet
            .orbit
            .sun(site.latitude, site.longitude, self.clock + ahead);
        let up = sun.at[1].max(0.);
        if self.airless() {
            return Light {
                sun: sun.at,
                beam: if up > 0. { sun.beam } else { 0. },
                ..Light::default()
            };
        }
        let q = near.q[0];
        let floats: f64 = (0..N)
            .map(|i| near.rho * near.thick[i] * self.mist[i])
            .sum();
        // Fog of 10 g/m2 already glows like a cloud (Stephens 1978), and lets
        // sunlight through as thin cloud does: what goes on forwards is not lost.
        let hides = 1. - (-130. * floats).exp();
        let cover = 1. - (1. - cloud) * (1. - hides);
        let through = clouded(cloud) / (1. + 0.11 * FOG * floats) * dusty(up, spell.dust);
        let moist = planet.air.as_ref().is_some_and(|a| a.mix.breathes());
        let (level, beam, shines, from) = if moist {
            let e = q * near.p / (0.622 + 0.378 * q) / 100.;
            let (water, shines) = vapour_glow(e, near.t(0));
            let thin = near.p / 101_325.;
            let (haze, bright) = (HAZE * water, self.ground.bright());
            let clear = clear(sun.beam, up, water, haze, bright, thin);
            let beam = straight(sun.beam, up, water, haze, thin, clear);
            (clear, beam, shines, 2)
        } else {
            // Of a thin air of carbon dioxide one band glows, fitted to Mars.
            // What lies deep below air glows like a wall.
            let clear = 0.87 * (-(near.p / 2e4)).exp();
            let shines = 1. - clear * (-0.35 * spell.dust).exp();
            (sun.beam * up, sun.beam, shines, 6)
        };
        let level = level * through;
        // Clouds let next to none of it through, and fog and dust what they miss.
        let low = up.max(0.02);
        let misses = (-(FOG * floats + spell.dust) / low).exp();
        let beam = (beam * (1. - cloud) * misses).min(level / low);
        // The air glows on after sunset, and thin air less.
        let after = sun.beam * dusk(sun.at[1]) * through * (near.p / 101_325.).min(1.);
        Light {
            sun: sun.at,
            beam,
            sky: (level - beam * up).max(after),
            glow: (shines + (1. - shines) * cover) * SIGMA * near.t(from).powi(4),
        }
    }

    /// What others see of this moment.
    pub fn moment(&self) -> Moment {
        let near = &self.near;
        let (t, q) = (near.t(0), near.q[0]);
        // 10 m lies between two levels, on a line in the logarithm of height.
        let s = (10. / LEVELS[1]).ln() / (LEVELS[2] / LEVELS[1]).ln();
        let (gust, colder) = self.gust;
        // The pool is coldest at the ground, and blows most below its middle.
        let pool = |z: f64| (1. - z / POOL).max(0.);
        let blows = |i: usize, k: usize| {
            let z = LEVELS[i];
            let law = (z / near.rough.wind).ln_1p() / (100. / near.rough.wind).ln_1p();
            near.u[i][k] + gust[k] * law.min(1.) * pool(z)
        };
        let [east, north] = [0, 1].map(|k| blows(1, k) + (blows(2, k) - blows(1, k)) * s);
        let [x, _, z] = self.site.axes([east, 0., north]);
        let [rain, snow, t_fall] = self.falls();
        let dry = t - dew(q, near.p).min(t);
        let veil = self.veil();
        Moment {
            clock: self.clock,
            t: std::array::from_fn(|i| near.t(i) - colder * pool(LEVELS[i])),
            q: std::array::from_fn(|i| near.q[i]),
            u: std::array::from_fn(|i| [0, 1].map(|k| blows(i, k))),
            pressure: if self.airless() { 0. } else { near.p },
            surface: self.surface,
            light: self.light(0.),
            spots: [0., 1.].map(|cloud| self.light_under(cloud, 0.)),
            cloud: self.cloud(),
            // Lawrence 2005: air that rises cools to its dew point.
            base: 125. * dry,
            rain,
            snow,
            t_fall,
            haze: veil.layers[1..].iter().map(|l| l.catches[1]).sum(),
            veil,
            wind: Wind {
                speed: x.hypot(z),
                towards: x.atan2(z),
                roughness: near.rough.wind,
            },
        }
    }
    /// What the air here does to light.
    fn veil(&self) -> Veil {
        let (near, ground) = (&self.near, self.ground.bright());
        let radius = self.planet.radius + self.site.height;
        let Some(mix) = self
            .planet
            .air
            .as_ref()
            .map(|a| &a.mix)
            .filter(|_| !self.airless())
        else {
            return Veil::new(Default::default(), false, radius, ground);
        };
        let (t, q) = (near.t(0), near.q[0]);
        // The haze stands in all of the stirred air, not in the dew at the ground.
        let humid = |i: usize| {
            let lighter = (-LEVELS[i] * near.gravity * near.rho / near.p).exp();
            near.q[i] / saturated(near.t(i), near.p * lighter)
        };
        let humid = (HAZE_FEELS.map(humid).sum::<f64>() / HAZE_FEELS.len() as f64).clamp(0., 0.98);
        let (water, _) = vapour_glow(q * near.p / 62.2, t);
        // Its grains swell in moist air.
        let haze = HAZE * water / HAZY * (0.5 / (1. - humid)).max(1.).sqrt();
        let floats: f64 = (0..N).map(|i| near.thick[i] * self.mist[i]).sum();
        let thick = near.p / (near.rho * near.gravity);
        let aloft = self.profile.as_ref().map_or(0.3, |p| {
            let at = |h: f64| p.at(self.site.height + h).density();
            at(1.2 * thick) / at(0.)
        });
        let clean = COLOURS.map(|w| clean_air(mix, near.p, t, w));
        let layers = [
            Layer::clean(clean, thick, [1.2 * thick, aloft]),
            Layer::haze(haze, HAZY),
            Layer::dust(self.spell.dust / DUSTY, DUSTY),
            // Where it has left the ground, no layer that thins out upwards can show it.
            Layer::fog(
                FOG * near.rho * self.mist[0],
                (floats / self.mist[0].max(1e-12)).min(FOGGY),
            ),
        ];
        Veil::new(layers, mix.breathes(), radius, ground)
    }
    pub fn site(&self) -> &Site {
        &self.site
    }
    pub fn planet(&self) -> &Planet {
        &self.planet
    }
    pub fn spell(&self) -> &Spell {
        &self.spell
    }
    pub(crate) fn profile(&self) -> Option<&Arc<Profile>> {
        self.profile.as_ref()
    }
    /// How much colder it is for each metre that the land is higher, K/m.
    pub fn lapse(&self) -> f64 {
        self.near.gravity / self.near.cp - self.spell.firm
    }
    /// What happened up to now, for ground that was not looked at.
    pub fn past(&self) -> &Past {
        &self.past
    }
    /// The clouds and showers that drift over the land.
    pub(crate) fn pattern(&self) -> &Pattern {
        &self.pattern
    }
    /// What this air is made of, for [`crate::plot::Plot::catch_up`].
    pub fn gas(&self) -> Gas {
        let still = self.profile.as_ref().map(|p| p.at(self.site.height));
        let still = still.unwrap_or_default();
        Gas {
            gravity: self.near.gravity,
            cp: self.near.cp,
            gas: still.gas,
            viscosity: still.viscosity,
            lapse: self.lapse(),
        }
    }
    /// The open ground that this air lies on.
    pub fn ground(&self) -> &Ground {
        &self.ground
    }
    pub fn clock(&self) -> f64 {
        self.clock
    }
}

/// Temperature at which air with so much vapour is full, K.
fn dew(q: f64, p: f64) -> f64 {
    let e = q * p / (0.622 + 0.378 * q);
    let x = (e.max(1e-3) / 610.78).ln();
    ZERO + x * (ZERO - 35.86) / (17.269 - x)
}

impl Spell {
    /// Part of the way to another one.
    pub fn part(&self, to: &Self, s: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * s;
        Self {
            pressure: mix(self.pressure, to.pressure),
            t: mix(self.t, to.t),
            humidity: mix(self.humidity, to.humidity),
            wind: [0, 1].map(|k| mix(self.wind[k], to.wind[k])),
            firm: mix(self.firm, to.firm),
            cloud: mix(self.cloud, to.cloud),
            rain: mix(self.rain, to.rain),
            showers: mix(self.showers, to.showers),
            dust: mix(self.dust, to.dust),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that look random and are the same on every machine.
    fn dice(seed: &mut u64) -> f64 {
        *seed = seed
            .wrapping_mul(0x5851_F42D_4C95_7F2D)
            .wrapping_add(0x1405_7B7E_F767_814F);
        (*seed >> 33) as f64 / (1u64 << 31) as f64
    }

    /// Fog may hang above clear air. The horizon is bright below it, not black.
    #[test]
    fn fog_that_has_left_the_ground_leaves_the_light() {
        let mut sky = Sky::new(
            Planet::earth(),
            Site::default(),
            43_200.,
            Spell::fair(0., 8.),
        );
        let looks = |sky: &Sky| {
            crate::look::Paint::new(&sky.veil()).sky(1., [0.8, 0., 0.6], [0., 0.7, 0.51f64.sqrt()])
                [1]
        };
        let clear = looks(&sky);
        for ground in [0., 1e-9, 1e-7] {
            sky.mist = std::array::from_fn(|i| {
                [ground, 1e-4, 2e-4, 3e-4, 1e-4]
                    .get(i)
                    .copied()
                    .unwrap_or(0.)
            });
            let light = looks(&sky);
            assert!(light > 0.5 * clear, "{light} under fog and {clear} without");
        }
    }

    #[test]
    fn no_weather_drives_it_out_of_bounds() {
        let mut seed = 5;
        for run in 0..12 {
            let mut roll = |low: f64, high: f64| low + (high - low) * dice(&mut seed);
            let site = Site {
                latitude: roll(-85., 85.),
                ..Site::default()
            };
            let mean = roll(-35., 30.);
            let mut sky = Sky::new(
                Planet::earth(),
                site,
                roll(0., 365.) * 86_400.,
                Spell::fair(0., mean),
            );
            for step in 0..400 {
                let wet = roll(0., 1.) > 0.6;
                let to = Spell {
                    pressure: roll(97e3, 104e3),
                    t: ZERO + mean + roll(-6., 6.),
                    humidity: roll(0.1, 1.),
                    wind: [roll(-25., 25.), roll(-25., 25.)],
                    firm: roll(0.002, 0.006),
                    cloud: roll(0., 1.),
                    rain: if wet { roll(0., 30.) / 3600. } else { 0. },
                    showers: roll(0., 1.),
                    dust: roll(0., 0.3),
                };
                sky.step(&to, 10f64.powf(roll(1., 4.)));
                let m = sky.moment();
                assert!(
                    m.t[0].is_finite(),
                    "run {run} step {step}: {to:?} {:?}",
                    sky.ground
                );
                for (what, t) in [("air", m.t[0]), ("ground", m.surface)] {
                    let off = t - ZERO - mean;
                    let hot = if what == "air" { 25. } else { 45. };
                    assert!(
                        (-40.0..hot).contains(&off),
                        "run {run} step {step}: {what} {off} K off, {m:?}"
                    );
                }
                assert!(
                    m.wind.speed < 40. && m.q.iter().all(|q| (0.0..0.05).contains(q)),
                    "{m:?}"
                );
            }
        }
    }
}
