//! What happens inside one column of air and at the surface below it: sun and
//! heat radiation, rising air, cloud, rain, mixing, ice, snow and soil water.
//! Every flux is taken from one side and given to the other.
use super::climate::{BAR, Facts, SEA_FREEZE, Site};
use super::flow::{Air, Levels, P0};
use super::lanes::lanes;
use crate::air::SIGMA;
use crate::ground::{FUSION, SUBLIME, ZERO};
use crate::near::stirs;
use std::array::from_fn;
use std::f64::consts::TAU;

/// Heat of evaporation, J/kg, and the gas constant of vapour.
pub const VAPORISE: f64 = SUBLIME - FUSION;
const VAPOUR_GAS: f64 = 461.5;
const KARMAN: f64 = 0.4;
/// Soil water that a column holds, and above which evaporation is not held
/// back, kg/m2 (Manabe 1969).
const SOIL: f64 = 150.;
const SOIL_MOIST: f64 = 0.75 * SOIL;
/// Roughness for wind and for heat, m, of sea and of land.
const ROUGH_SEA: [f64; 2] = [1e-4, 1e-4];
const ROUGH_LAND: [f64; 2] = [0.1, 0.01];
/// Air below this height is stirred and has one potential temperature, m.
const STIRRED: f64 = 500.;
/// Heat capacity of the skin that answers to the day on ice, J/(m2 K), and
/// heat conduction of ice, W/(m K).
const ICE_SKIN: f64 = 2e5;
const ICE_CONDUCTS: f64 = 2.2;
/// Ice below this mass floats loose and lets the sea breathe, kg/m2.
pub const ICE_CLOSED: f64 = 50.;

lanes! {
    /// What the surface of a column stores.
    Ground, Grounds {
        /// Temperature of the surface, and of the soil or sea below, K.
        skin: f64,
        deep: f64,
        /// Water in the soil, snow and sea ice, kg/m2.
        soil: f64,
        snow: f64,
        ice: f64,
    }
}

lanes! {
    /// What a column shows to someone who looks, to the ground and to the books.
    Sky, Skies<L> {
        /// Rain and snow together, and snow, kg/(m2 s).
        falls: f64,
        snow: f64,
        /// Share of each layer that clouds cover, and their water, kg/m2 of cloud.
        cover: [f64; L],
        water: [f64; L],
        /// Sunlight and heat radiation on the ground, and what the planet keeps
        /// and sends out, W/m2.
        sunlight: f64,
        glow: f64,
        kept: f64,
        sent: f64,
        /// Air at 2 m: K, and vapour in kg/kg.
        near: f64,
        humid: f64,
        /// Wind at 10 m as a share of the wind in the lowest layer.
        share: f64,
        /// Water that flowed to the sea, kg/m2.
        to_sea: f64,
    }
}

impl<const L: usize> Sky<L> {
    /// Makes what flows the mean of this round and of the `rounds` in `before`.
    pub fn follow(&mut self, before: &Self, rounds: f64) {
        for (now, before) in [
            (&mut self.falls, before.falls),
            (&mut self.snow, before.snow),
            (&mut self.sunlight, before.sunlight),
            (&mut self.glow, before.glow),
            (&mut self.kept, before.kept),
            (&mut self.sent, before.sent),
        ] {
            *now = (*now + rounds * before) / (rounds + 1.);
        }
    }
}

impl<const L: usize> Default for Sky<L> {
    fn default() -> Self {
        Self {
            falls: 0.,
            snow: 0.,
            cover: [0.; L],
            water: [0.; L],
            sunlight: 0.,
            glow: 0.,
            kept: 0.,
            sent: 0.,
            near: 0.,
            humid: 0.,
            share: 1.,
            to_sea: 0.,
        }
    }
}

impl Ground {
    /// Heat capacities of the skin and of what lies below, J/(m2 K).
    pub fn capacity(facts: &Facts, site: &Site) -> [f64; 2] {
        if site.sea {
            [ICE_SKIN, 4.1e6 * facts.climate.sea_depth - ICE_SKIN]
        } else {
            // Depth that a wave of one day or one year reaches.
            [facts.orbit.day.abs(), facts.orbit.year]
                .map(|t| facts.climate.inertia * (t / std::f64::consts::PI).sqrt())
        }
    }

    pub fn open_sea(&self, site: &Site) -> bool {
        site.sea && self.ice < ICE_CLOSED
    }

    /// Heat above 0 K less what melting would take, J/m2.
    pub fn energy(&self, facts: &Facts, site: &Site) -> f64 {
        let [skin, deep] = Self::capacity(facts, site);
        skin * self.skin + deep * self.deep - FUSION * (self.snow + self.ice)
    }

    /// Balances the skin between `light`, W/m2, the air and what lies below.
    /// Implicit, because the skin is thin.
    #[expect(
        clippy::too_many_arguments,
        reason = "what the skin gets from above and below"
    )]
    fn exchange(
        &mut self,
        facts: &Facts,
        site: &Site,
        low: &Low,
        ps: f64,
        light: f64,
        stir: f64,
        dt: f64,
    ) -> Given {
        let [skin_heat, deep_heat] = Self::capacity(facts, site);
        let open = self.open_sea(site);
        let frozen = !open && self.snow + self.ice > 0.;
        let latent = if frozen { VAPORISE + FUSION } else { VAPORISE };
        let [most, more] = saturation(facts, self.skin, ps);
        // The store that evaporation takes from, and how freely.
        let (store, free) = match (open, frozen) {
            (true, _) => (f64::INFINITY, 1.),
            (_, true) => (self.snow + self.ice, 1.),
            _ => (
                self.soil,
                if low.q > most {
                    1.
                } else {
                    (self.soil / SOIL_MOIST).min(1.)
                },
            ),
        };
        // Heat to what lies below, W/(m2 K). On land the skin follows the day
        // around the soil (force-restore, Deardorff 1978).
        let (conduct, capacity) = match (open, site.sea) {
            (true, _) => (0., skin_heat + deep_heat),
            (_, true) => (
                ICE_CONDUCTS / ((self.ice + 3. * self.snow) / 917.).max(0.05),
                skin_heat,
            ),
            _ => (skin_heat * TAU / facts.orbit.day.abs(), skin_heat),
        };
        let gain = light
            - facts.heat * stir * (self.skin - low.t)
            - latent * free * stir * (most - low.q)
            - conduct * (self.skin - self.deep);
        let stiff = facts.heat * stir + latent * free * stir * more + conduct;
        let change = gain / (capacity / dt + stiff);
        let sensible = facts.heat * stir * (self.skin + change - low.t);
        let wish = free * stir * (most + more * change - low.q);
        let evaporation = wish.min(store / dt);
        let conducted = conduct * (self.skin + change - self.deep);
        self.skin += change + latent * (wish - evaporation) * dt / capacity;
        self.deep += conducted * dt / deep_heat;
        if open {
            self.deep = self.skin;
        }
        Given {
            sensible,
            evaporation,
            frozen,
        }
    }

    /// Puts rain, snow and evaporation into the stores of the surface, melts
    /// and freezes. Returns what flows to the sea, kg/m2.
    fn settle(
        &mut self,
        facts: &Facts,
        site: &Site,
        given: &Given,
        [rain, snow]: [f64; 2],
        dt: f64,
    ) -> f64 {
        let [skin_heat, deep_heat] = Self::capacity(facts, site);
        let evaporated = given.evaporation * dt;
        let mut to_sea = 0.;
        if self.open_sea(site) {
            // Snow melts in the open sea.
            to_sea += rain + snow - evaporated;
            self.skin -= FUSION * snow / (skin_heat + deep_heat);
            self.deep = self.skin;
        } else {
            self.snow += snow;
            let from_ice = if given.frozen {
                (evaporated - self.snow).clamp(0., self.ice)
            } else {
                0.
            };
            self.ice -= from_ice;
            *(if given.frozen {
                &mut self.snow
            } else {
                &mut self.soil
            }) -= evaporated - from_ice;
            // Snow melts first, then the ice under it.
            let melted =
                ((self.skin - ZERO).max(0.) * skin_heat / FUSION).min(self.snow + self.ice);
            let of_snow = melted.min(self.snow);
            self.snow -= of_snow;
            self.ice -= melted - of_snow;
            self.skin -= melted * FUSION / skin_heat;
            *(if site.sea {
                &mut to_sea
            } else {
                &mut self.soil
            }) += rain + melted;
        }
        if !site.sea {
            let over = (self.soil - SOIL).max(0.);
            self.soil -= over;
            return to_sea + over;
        }
        // The sea freezes from its mixed layer, and melts ice from below.
        let frozen = ((SEA_FREEZE - self.deep) * deep_heat / FUSION).max(-self.ice);
        self.ice += frozen;
        self.deep += frozen * FUSION / deep_heat;
        to_sea -= frozen;
        if self.open_sea(site) {
            // Too little ice to carry snow or to keep the skin apart.
            to_sea += self.snow;
            self.deep = (skin_heat * self.skin + deep_heat * self.deep - FUSION * self.snow)
                / (skin_heat + deep_heat);
            self.skin = self.deep;
            self.snow = 0.;
        }
        to_sea
    }
}

/// Most vapour that air holds, kg/kg, and how much more per kelvin.
fn saturation(facts: &Facts, t: f64, p: f64) -> [f64; 2] {
    let rate = VAPORISE / VAPOUR_GAS;
    let q = facts.gas / VAPOUR_GAS * 610.78 * (rate * (1. / ZERO - 1. / t)).exp() / p;
    [q, q * rate / (t * t)]
}

/// Heat and vapour of a column while its processes act on it.
struct Column<const L: usize> {
    t: [f64; L],
    q: [f64; L],
    p: [f64; L],
    /// Mass of each layer, kg/m2, and its height above the ground times gravity.
    mass: [f64; L],
    phi: [f64; L],
}

impl<const L: usize> Column<L> {
    /// Rising moist air, the simplified Betts-Miller scheme of Frierson 2007.
    /// Returns the rain, kg/m2.
    fn rise(&mut self, facts: &Facts, dt: f64) -> f64 {
        let b = L - 1;
        let energy = facts.heat * self.t[b] + VAPORISE * self.q[b] + self.phi[b];
        let mut aim = self.t;
        let mut top = b;
        for k in (0..b).rev() {
            let dry = (energy - VAPORISE * self.q[b] - self.phi[k]) / facts.heat;
            aim[k] = dry;
            if saturation(facts, dry, self.p[k])[0] < self.q[b] {
                // Air that condenses keeps its moist energy. Start from the
                // layer itself, which is close.
                aim[k] = self.t[k];
                for _ in 0..4 {
                    let [q, dq] = saturation(facts, aim[k], self.p[k]);
                    let miss = energy - facts.heat * aim[k] - VAPORISE * q - self.phi[k];
                    aim[k] += miss / (facts.heat + VAPORISE * dq);
                }
            }
            if aim[k] <= self.t[k] {
                break;
            }
            top = k;
        }
        if top == b {
            return 0.;
        }
        let part = -(-dt / facts.climate.rise_time).exp_m1();
        let layers = top..L;
        let want: [f64; L] =
            from_fn(|k| facts.climate.rise_humidity * saturation(facts, aim[k], self.p[k])[0]);
        let sum =
            |f: &dyn Fn(usize) -> f64| layers.clone().map(|k| f(k) * self.mass[k]).sum::<f64>();
        let mass = sum(&|_| 1.);
        let warming = part * sum(&|k| aim[k] - self.t[k]);
        let rain = part * sum(&|k| self.q[k] - want[k]);
        if warming <= 0. {
            return 0.;
        }
        // Too dry to rain: clouds stay shallow and only stir the vapour.
        let wet = if rain > 0. {
            1.
        } else {
            sum(&|k| self.q[k]) / sum(&|k| want[k])
        };
        let rain = rain.max(0.);
        // Shift the aim so that the heat gained is the heat of the rain.
        let shift = (VAPORISE / facts.heat * rain - warming) / mass;
        for k in layers {
            self.t[k] += part * (aim[k] - self.t[k]) + shift;
            self.q[k] += part * (wet * want[k] - self.q[k]);
        }
        rain
    }

    /// Vapour beyond saturation falls out at once. Returns the rain, kg/m2.
    fn condense(&mut self, facts: &Facts) -> f64 {
        let mut fall = 0.;
        for k in 0..L {
            for _ in 0..2 {
                let [most, more] = saturation(facts, self.t[k], self.p[k]);
                let drop = ((self.q[k] - most) / (1. + VAPORISE / facts.heat * more)).max(0.);
                self.q[k] -= drop;
                self.t[k] += VAPORISE / facts.heat * drop;
                fall += drop * self.mass[k];
            }
        }
        fall
    }

    /// Cover, water and optical depth of each layer's cloud. Cover grows with
    /// humidity (Sundqvist 1989). Water inside follows what rising air gives
    /// off per metre, which changes far less with temperature than what the air
    /// can hold (Betts and Harshvardhan 1987). So clouds near the poles are
    /// nearly as white as those of the tropics.
    fn clouds(&self, facts: &Facts) -> [[f64; L]; 3] {
        let climate = &facts.climate;
        let most: [f64; L] = from_fn(|k| saturation(facts, self.t[k], self.p[k])[0]);
        let cover = from_fn(|k| {
            let short = (1. - self.q[k] / most[k]) / (1. - climate.cloud_from);
            1. - short.clamp(0., 1.).sqrt()
        });
        let water: [f64; L] = from_fn(|k| {
            let [q, more] = saturation(facts, self.t[k], self.p[k]);
            let kept = VAPORISE / facts.heat * more;
            let given = (kept - VAPORISE * q / (facts.gas * self.t[k])) / (1. + kept);
            climate.cloud_water * given.max(0.) * self.mass[k]
        });
        // Drops of 10 micrometres, crystals of 30 below -30 degrees C.
        let size = |t: f64| 1e-5 * (1. + 2. * ((ZERO - 10. - t) / 20.).clamp(0., 1.));
        [
            cover,
            water,
            from_fn(|k| 1.5 * water[k] / (1e3 * size(self.t[k]))),
        ]
    }

    /// How strongly neighbouring layers mix, kg/(m2 s): more with shear and with
    /// warm air below cold, over eddies that grow with height up to 150 m
    /// (Blackadar 1962). The value at `k` is for the base of layer `k`.
    fn ties(&self, facts: &Facts, levels: &Levels<L>, ps: f64, air: &Air<L>) -> [f64; L] {
        from_fn(|k| {
            if k == L - 1 {
                return 0.;
            }
            let g = facts.gravity;
            let (rise, z) = (
                (self.phi[k] - self.phi[k + 1]) / g,
                (self.phi[k] + self.phi[k + 1]) / (2. * g),
            );
            let shear = air
                .wind
                .iter()
                .map(|w| (w[k] - w[k + 1]).powi(2))
                .sum::<f64>()
                / (rise * rise)
                + 1e-10;
            let [above, below] = [k, k + 1].map(|k| self.t[k] / levels.exner[k]);
            let lift = g * (above - below) / (rise * (above + below) / 2.);
            let length = KARMAN * z / (1. + KARMAN * z / 150.);
            let density = levels.base[k] * ps / (facts.gas * (self.t[k] + self.t[k + 1]) / 2.);
            density * length * length * shear.sqrt() * stirs(lift / shear) / rise
        })
    }
}

/// Air at the ground: temperature, vapour, and how high one potential
/// temperature reaches. Few layers are thicker than that, so the slope between
/// the two lowest ones leads down to it.
struct Low {
    t: f64,
    q: f64,
    stirred: f64,
}

impl Low {
    fn new<const L: usize>(facts: &Facts, c: &Column<L>, ps: f64) -> Self {
        let b = L - 1;
        let kappa = facts.kappa();
        let slope = ((c.t[b] / c.t[b - 1]).ln() / (c.p[b] / c.p[b - 1]).ln()).clamp(-kappa, kappa);
        let stirred = (c.phi[b] / facts.gravity).min(STIRRED);
        let p = ps * (-facts.gravity * stirred / (facts.gas * c.t[b])).exp();
        let t = c.t[b] * (p / c.p[b]).powf(slope);
        let humid = c.q[b] / saturation(facts, c.t[b], c.p[b])[0];
        Self {
            t: t * (ps / p).powf(kappa),
            q: humid * saturation(facts, t, p)[0],
            stirred,
        }
    }
}

/// Share of light that a surface sends back.
fn albedo(facts: &Facts, site: &Site, ground: &Ground) -> f64 {
    let (bare, white) = if site.sea {
        (0.07 + 0.5 * (ground.ice / 300.).min(1.), 0.75)
    } else {
        let [dry, wet] = facts.climate.ground_albedo;
        (dry + (ground.soil / SOIL_MOIST).min(1.) * (wet - dry), 0.6)
    };
    bare + ground.snow / (ground.snow + 10.) * (white - bare)
}

/// Runs all of it for `dt` seconds under sunlight of `sun` W/m2, with `high`
/// the sine of its height. `warmed` is heat that the movement of the air has
/// to give back, K.
pub fn act<const L: usize>(
    facts: &Facts,
    levels: &Levels<L>,
    site: &Site,
    [sun, high]: [f64; 2],
    [dt, warmed]: [f64; 2],
    air: &mut Air<L>,
    ground: &mut Ground,
) -> Sky<L> {
    let (cp, ps) = (facts.heat, air.ps);
    let exner = (ps / P0).powf(facts.kappa());
    let mut c = Column {
        t: from_fn(|k| air.theta[k] * exner * levels.exner[k] + warmed),
        q: air.vapour,
        p: levels.mid.map(|s| s * ps),
        mass: levels.thick.map(|s| s * ps / facts.gravity),
        phi: levels.heights(cp, exner, &air.theta),
    };
    let rain = if facts.climate.water {
        c.rise(facts, dt) + c.condense(facts)
    } else {
        0.
    };
    let low = Low::new(facts, &c, ps);

    // Sunlight: clear air and clouds send some back (Lacis and Hansen 1974),
    // air absorbs some, and light goes back and forth above bright ground.
    let [cover, water, depth] = if facts.climate.water {
        c.clouds(facts)
    } else {
        [[0.; L]; 3]
    };
    let mirror = |k: usize| cover[k] * 0.13 * depth[k] / (1. + 0.13 * depth[k]);
    let through =
        (1. - facts.climate.sun_scattered) * (0..L).map(|k| 1. - mirror(k)).product::<f64>();
    let mut beam = sun * high.max(0.) * through;
    let mut heat = [0.; L];
    heat[0] = beam * facts.climate.ozone;
    beam -= heat[0];
    for k in 0..L {
        let above = |share: f64| (share * ps / facts.pressure).powi(2);
        let passed = above(levels.base[k]) - above(levels.base[k] - levels.thick[k]);
        let taken = beam * (1. - (-facts.climate.sun_absorbed * passed).exp());
        heat[k] += taken;
        beam -= taken;
    }
    let albedo = albedo(facts, site, ground);
    let sunlight = beam / (1. - albedo * (1. - through));
    let absorbed = sunlight * (1. - albedo);
    let kept = absorbed + heat.iter().sum::<f64>();

    // Heat radiation in three grey bands, each layer at one temperature. A
    // cloud has half the depth for it that it has for light: a large drop takes
    // out what hits it, and bends as much light again.
    let emitted = SIGMA * ground.skin.powi(4);
    let [mut glow, mut sent] = [0.; 2];
    let climate = &facts.climate;
    let [dry, a, b] = climate.vapour;
    let vapour = c.q.map(|q| dry + a * (b * q).ln_1p());
    let [window, dry, a, b] = climate.window;
    let thin = c.q.map(|q| dry + q * (a + q * b));
    let [carbon, more] = climate.carbon;
    let bands = [
        (1. - window - carbon, vapour),
        (window, thin),
        (carbon, vapour.map(|v| v + more)),
    ];
    let cloud: [f64; L] = from_fn(|k| 1. - cover[k] * (1. - (-depth[k] / 2.).exp()));
    for (share, thick) in bands {
        let clear: [f64; L] = from_fn(|k| cloud[k] * (-thick[k] * BAR * c.mass[k]).exp());
        let mut pass = |ray: f64, k: usize| {
            let out = ray * clear[k] + share * SIGMA * c.t[k].powi(4) * (1. - clear[k]);
            heat[k] += ray - out;
            out
        };
        glow += (0..L).fold(0., &mut pass);
        sent += (0..L).rev().fold(share * emitted, &mut pass);
    }
    for k in 0..L {
        c.t[k] += heat[k] * dt / (cp * c.mass[k]);
    }

    let rough = if site.sea { ROUGH_SEA } else { ROUGH_LAND };
    let speed2 = air.wind.iter().map(|w| w[L - 1].powi(2)).sum::<f64>();
    let [drag, stir] = exchange(facts, ps, &low, ground.skin, speed2, rough);
    let given = ground.exchange(facts, site, &low, ps, absorbed + glow - emitted, stir, dt);

    // Mixing between layers. What friction stops becomes heat.
    let tie = c.ties(facts, levels, ps, air);
    let mix = |x: &[f64; L], source: f64, drag: f64| mixed(x, &c.mass, &tie, source, drag, dt);
    let still: [f64; L] = from_fn(|k| cp * c.t[k] + c.phi[k]);
    let warm = mix(&still, given.sensible, 0.);
    let calm: [f64; L] = from_fn(|k| {
        let high = (1. - levels.mid[k] / climate.waves[1]).max(0.);
        1. / (1. + dt * climate.waves[0] * high)
    });
    let wind: [[f64; L]; 3] = [0, 1, 2].map(|x| {
        let w = mix(&air.wind[x], 0., drag);
        from_fn(|k| w[k] * calm[k])
    });
    let stopped = |k: usize| {
        (0..3)
            .map(|x| air.wind[x][k].powi(2) - wind[x][k].powi(2))
            .sum::<f64>()
            / 2.
    };
    // Snow where the air near the ground freezes. Freezing warms the air.
    let snow = if low.t < ZERO { rain } else { 0. };
    let melt = FUSION * snow * facts.gravity / (cp * ps);
    air.theta = from_fn(|k| {
        (c.t[k] + (warm[k] - still[k] + stopped(k)) / cp + melt) / (exner * levels.exner[k])
    });
    air.vapour = mix(&c.q, given.evaporation, 0.);
    air.wind = wind;
    let to_sea = ground.settle(facts, site, &given, [rain - snow, snow], dt);

    let share = |z: f64, rough: f64| (z / rough).ln() / (low.stirred / rough).ln();
    let still = share(2., rough[1]);
    Sky {
        falls: rain / dt,
        snow: snow / dt,
        cover,
        water,
        sunlight,
        glow,
        kept,
        sent,
        near: ground.skin + (low.t - ground.skin) * still,
        humid: low.q + given.evaporation / stir * (1. - still),
        share: share(10., rough[0]),
        to_sea,
    }
}

/// Air that the ground stirs, kg/(m2 s), for wind and for heat and vapour: the
/// law of the wall, weaker below warm air (Frierson and others 2006).
fn exchange(
    facts: &Facts,
    ps: f64,
    low: &Low,
    skin: f64,
    speed2: f64,
    rough: [f64; 2],
) -> [f64; 2] {
    // At least 1 m/s of gusts.
    let gusty2 = speed2 + 1.;
    let richardson = facts.gravity * low.stirred * (low.t - skin) / (low.t * gusty2);
    let [wind, heat] = rough.map(|z| (low.stirred / z).ln());
    let flow =
        ps / (facts.gas * low.t) * gusty2.sqrt() * stirs(richardson.max(0.)) * KARMAN * KARMAN
            / wind;
    [flow / wind, flow / heat]
}

/// What the ground gave to the air: heat, W/m2, and vapour, kg/(m2 s), and
/// whether that came from ice or snow.
struct Given {
    sensible: f64,
    evaporation: f64,
    frozen: bool,
}

/// Implicit mixing of `x` between layers tied by `tie`, kg/(m2 s), with a
/// source at the ground and a drag towards zero there. Thomas algorithm.
fn mixed<const L: usize>(
    x: &[f64; L],
    mass: &[f64; L],
    tie: &[f64; L],
    source: f64,
    drag: f64,
    dt: f64,
) -> [f64; L] {
    let mut out = [0.; L];
    let mut ahead = [0.; L];
    for k in 0..L {
        let above = if k > 0 { tie[k - 1] } else { 0. };
        let ground = k == L - 1;
        let own = mass[k] / dt + above + tie[k] + if ground { drag } else { 0. };
        let (before, share) = if k > 0 {
            (out[k - 1], ahead[k - 1])
        } else {
            (0., 0.)
        };
        let pivot = own - above * share;
        ahead[k] = tie[k] / pivot;
        out[k] = (mass[k] / dt * x[k] + if ground { source } else { 0. } + above * before) / pivot;
    }
    for k in (0..L - 1).rev() {
        out[k] += ahead[k] * out[k + 1];
    }
    out
}
