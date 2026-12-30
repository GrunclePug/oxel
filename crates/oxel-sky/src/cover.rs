//! What the weather does to a column of ground between two looks at it. The
//! stations (`stations.rs`) count what fell, melted and dried up on ground of
//! every slope. A column takes the difference between two readings in one go,
//! so it may rest for days and costs nothing meanwhile.
use crate::ground::{HOLDS, ICE, WATER, ZERO};
use crate::stations::{LAID, LASTS, Reading};
use oxel_soil::pores;
use oxel_soil::snow::{GRAIN_M, STIFFENS, Snow, grown};

/// Top of the soil that the air can dry, m. FAO paper 56 has 0.10 to 0.15.
const SKIN: f64 = 0.1;
/// Less snow than this is no cover: the ground below it breathes, kg/m2.
const SHOWS: f64 = 0.5;

/// Snow that lets no sun through, kg/m2: 10 cm of old snow.
const SHUTS: f64 = 25.;
/// The loosest snow, kg/m3 (Pahaut 1976).
const LOOSE: f64 = 50.;
/// Untouched, up to rounding: kg/m2, or as a share.
const SAME: f64 = 1e-5;
/// What rounding leaves over, kg/m2.
const ROUNDS: f64 = 1e-9;

/// Kinds of soil, as shares that add up to 1: gravel, sand, loam, silty clay.
pub type Mix = [f64; 4];

/// How the top of a soil holds water. FAO paper 56, table 19: the middle of the
/// range of each class, gravel below the driest sand. Shares are of its volume.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Soil {
    /// Pores.
    full: f64,
    /// Water that stays after two days of draining (field capacity), and that no sun gets out.
    field: f64,
    least: f64,
    /// Water that dries up as fast as a puddle, kg/m2.
    quick: f64,
    /// How fast water goes through it when it is full, kg/(m2 s), to which power of the
    /// filled share that goes, and how hard dry soil below draws at it, kg/m2 of water.
    takes: f64,
    power: f64,
    draws: f64,
}
const SOILS: [Soil; 4] = [
    Soil::new([0.35, 0.06, 0.01], 2.),
    Soil::new([0.43, 0.12, 0.022], 4.5),
    Soil::new([0.45, 0.25, 0.06], 9.),
    Soil::new([0.48, 0.36, 0.11], 10.),
];
impl Soil {
    const fn new(shares: [f64; 3], quick: f64) -> Self {
        let [full, field, least] = shares;
        Self {
            full,
            field,
            least,
            quick,
            takes: 0.,
            power: 0.,
            draws: 0.,
        }
    }
    #[cfg(test)]
    fn of(mix: &Mix) -> Self {
        Self::of_with(mix, &pores::PoreParams::default())
    }
    fn of_with(mix: &Mix, pore_params: &pores::PoreParams) -> Self {
        let sum: f64 = mix.iter().sum::<f64>().max(1e-12);
        let of = |lane: fn(&Self) -> f64| {
            let all = SOILS.iter().zip(mix).map(|(s, m)| m * lane(s));
            all.sum::<f64>() / sum
        };
        let mix = mix.map(|m| m / sum);
        Self {
            full: of(|s| s.full),
            field: of(|s| s.field),
            least: of(|s| s.least),
            quick: of(|s| s.quick),
            takes: pores::WATER_DENSITY * pores::conductivity(mix),
            power: pores::power(mix),
            draws: pores::WATER_DENSITY * pores::front_suction_with(mix, pore_params),
        }
    }
    /// Water of the top when all its pores are full, kg/m2.
    fn holds(&self) -> f64 {
        1000. * SKIN * self.full
    }
    /// The air would take `thirst` kg/m2 out of a puddle. FAO paper 56, eq. 71
    /// to 74, solved for any length of time.
    pub(crate) fn dries(&self, moisture: f64, thirst: f64) -> f64 {
        let (holds, least) = (self.holds(), self.least / self.full);
        let has = (moisture - least) * holds;
        if has <= 0. {
            return moisture;
        }
        let slow = 1000. * SKIN * (self.field - self.least) - self.quick;
        let easy = (has - slow).clamp(0., thirst);
        let left = (has - easy) * (-(thirst - easy) / slow).exp();
        least + left / holds
    }
    /// Water sinks out of the top by its weight, for any length of time. Pores that are
    /// not full let much less through (Brooks and Corey), so under steady rain a soil
    /// stays as wet as it takes to let that rain through.
    pub(crate) fn sinks(&self, moisture: f64, dt: f64) -> f64 {
        let least = self.least / self.full;
        let filled = (moisture - least) / (1. - least);
        if filled <= 0. {
            return moisture;
        }
        let slows = self.power - 1.;
        let gone = slows * self.takes * dt / (self.holds() * (1. - least));
        least + (1. - least) * (filled.powf(-slows) + gone).powf(-1. / slows)
    }
    /// How much of `water` goes in within `dt`, kg/m2: Green and Ampt 1911, with
    /// the pull of the mean of the step. What stands above `field` went in lately.
    pub(crate) fn takes(&self, moisture: f64, water: f64, dt: f64) -> f64 {
        let went = 1000. * SKIN * (moisture * self.full - self.field).max(0.);
        let sinks = 0.5 * self.takes * dt;
        let pull = self.draws * (self.full * (1. - moisture)).max(0.);
        let first = went - sinks;
        water.min((first * first + 4. * sinks * (went + pull)).sqrt() - first)
    }
    pub(crate) fn wets(&self, moisture: f64, water: f64) -> f64 {
        (moisture + water / self.holds()).min(1.)
    }
}

/// A column of ground. Everything per m2 of the map: kg, m and K.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cover {
    pub ice: f64,
    /// Water in the snow.
    pub liquid: f64,
    pub snow_depth: f64,
    pub snow_t: f64,
    /// Bonds between its grains, and how wide those are, m, as `oxel-soil`
    /// has them.
    pub bond: f64,
    pub grain: f64,
    /// Open water.
    pub water: f64,
    /// Water in the pores of the soil, and how much would fit.
    pub pores: f64,
    pub room: f64,
    /// Of the top of the soil: 1 where all of its pores are full.
    pub moisture: f64,
    pub mix: Mix,
    /// Share of rock and road, which take no water and get hot.
    pub firm: f64,
    /// Share of falling snow that slides on, because the ground is too steep.
    pub sheds: f64,
    /// How it was when the stations began.
    pub began: Began,
}
/// Ground that nobody touched since the start goes the way of the tracks of the
/// stations, so that everyone who asks about it gets the same, whether it was
/// looked at in the meantime or not.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Began {
    /// Snow, kg/m2 and m.
    pub snow: f32,
    pub depth: f32,
    pub moisture: f32,
    pub bond: f32,
    pub grain: f32,
}

/// What time does to a pack: seconds in the cold and in a thaw, water that froze
/// in it, and the share of it that is new.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rest {
    pub dt: f64,
    pub wet: f64,
    pub froze: f64,
    pub fresh: f64,
    /// While it was cold, K.
    pub t: f64,
}
impl Rest {
    /// So much ice, kg/m2 and m, after a share of that time.
    fn settles(&self, bond: f64, grain: f64, ice: f64, depth: f64, share: f64) -> Snow {
        let mut snow = Snow {
            depth: depth.max(1e-6),
            swe: ice.max(1e-6) / WATER,
            temperature: self.t - ZERO,
            bond,
            grain: grain.max(GRAIN_M),
            ..Snow::default()
        };
        let wet = self.wet.min(self.dt);
        snow.rest(share * (self.dt - wet));
        if wet > 0. {
            let pores = (snow.depth - ice / ICE).max(0.);
            (snow.liquid, snow.temperature) = (pores.min(HOLDS * snow.depth), 0.);
            snow.rest(share * wet);
        }
        snow
    }
    /// Bonds and grains after it.
    pub fn ages(&self, [bond, grain]: [f64; 2], ice: f64, depth: f64) -> [f64; 2] {
        let cold = self.t - ZERO;
        let snow = self.settles(bond, grain, ice, depth, 1.);
        // Water sits and freezes where grains touch, as in `oxel-hydro`.
        let full = HOLDS * WATER * snow.depth;
        let loose = (1. - snow.bond) * (-self.froze.max(0.) / full).exp();
        let mix = |old: f64, new: f64| old + (new - old) * self.fresh;
        [
            mix(1. - loose, grown(0., 0.5 * self.dt, cold)),
            mix(snow.grain, GRAIN_M),
        ]
    }
}

/// What passed between a column and the air, kg/m2, and what it could not hold.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Took {
    pub fell: f64,
    /// Upwards. Water that the soil binds is in no stock, so it is not in here.
    pub vapour: f64,
    /// Belongs on top of the ground.
    pub ran: f64,
}

impl Cover {
    /// All water that it counts, kg/m2.
    pub fn stock(&self) -> f64 {
        self.ice + self.liquid + self.water + self.pores
    }
    /// How it was when the stations began, if this is that moment.
    pub fn begins(mut self) -> Self {
        self.began = Began {
            snow: (self.ice + self.liquid) as f32,
            depth: self.snow_depth as f32,
            moisture: self.moisture as f32,
            bond: self.bond as f32,
            grain: self.grain as f32,
        };
        self
    }
    /// Lives through the weather between two readings of the stations.
    pub fn weather(&mut self, a: &Reading, b: &Reading) -> Took {
        self.weather_with(a, b, &pores::PoreParams::default())
    }
    /// Lives through the weather between two readings using caller-supplied pore parameters.
    pub fn weather_with(
        &mut self,
        a: &Reading,
        b: &Reading,
        pore_params: &pores::PoreParams,
    ) -> Took {
        let dt = b.clock - a.clock;
        if dt <= 0. {
            return Took::default();
        }
        let soil = Soil::of_with(&self.mix, pore_params);
        let began = self.began;
        let of = |r: &Reading| r.moisture(f64::from(began.moisture), &self.mix);
        let calm = began.snow == 0. && (self.moisture - of(a)).abs() < SAME;
        let then = of(b);
        let (rain, fell) = (b.rain - a.rain, (b.snow - a.snow) * (1. - self.sheds));
        let wet = self.snow(a, b, dt);
        let rained = b.rained_at.clamp(a.clock, b.clock);
        // Until it last rained, and since. Snow that lies keeps the air away.
        let bare = self.ice + self.liquid < SHOWS;
        let thirst = if bare { b.thirst - a.thirst } else { 0. };
        let after = if bare && rained > a.clock {
            (b.thirst - b.thirst_at_rain).clamp(thirst.min(0.), thirst.max(0.))
        } else if rained > a.clock {
            0.
        } else {
            thirst
        };
        let melts = wet.out > rain;
        let pours = if melts { dt } else { b.rains - a.rains };
        let mut vapour = wet.vapour + self.dries(&soil, thirst - after);
        // Water sinks before, during and after it goes in.
        let ran = if wet.out > 0. {
            self.moisture = soil.sinks(self.moisture, 0.5 * dt);
            let ran = self.soaks(&soil, wet.out, pours);
            self.moisture = soil.sinks(self.moisture, 0.5 * dt);
            ran
        } else {
            self.moisture = soil.sinks(self.moisture, dt);
            0.
        };
        vapour += self.dries(&soil, after);
        if calm {
            self.moisture = then;
        }
        Took {
            fell: rain + fell,
            vapour,
            ran,
        }
    }

    /// Snow falls, melts, settles and goes. What comes out below is water.
    fn snow(&mut self, a: &Reading, b: &Reading, dt: f64) -> Seeps {
        let [was, is] = [a, b].map(|r| {
            let mut fresh = r.fresh[0].mix(&r.fresh[1], self.firm);
            fresh.pack *= 1. - self.sheds;
            fresh.air *= 1. - self.sheds;
            fresh
        });
        let (rain, fell) = (b.rain - a.rain, (b.snow - a.snow) * (1. - self.sheds));
        let had = self.ice + self.liquid;
        // Snow that fell on bare ground, as at the station. Where the ground
        // was swept since, only what fell later, or came as frost. A slope between two
        // stations is not bare because one of them is.
        let bare = ((is.bare - was.bare) / 16.).clamp(0., 1.);
        let new = is.pack - (1. - bare) * was.pack.min(is.pack);
        let new = new.min(fell + (was.air - is.air).max(0.));
        // A pack that lasts melts sooner where the sun warms the ground below.
        let s = (had / LASTS[0]).max(1.).ln() / (SHUTS / LASTS[0]).ln();
        let [begun, now] = [a, b].map(|r| r.lasting[0].mix(&r.lasting[1], s.min(1.)));
        let lasting = now.pack - begun.pack;
        // Snow goes the way of what fell here, or where it is deeper, of that.
        let deep = if was.pack > 0. {
            ((had - was.pack) / (was.pack + 0.1)).clamp(0., 1.)
        } else {
            1.
        };
        // Where nobody touched it, the stations know better.
        let [track, tracked] = [a, b].map(|r| self.track(r));
        let calm =
            (had - track[0] - track[1]).abs() < SAME && (self.snow_depth - track[2]).abs() < SAME;
        let has = if calm {
            tracked[0] + tracked[1]
        } else if had <= 0. {
            new
        } else {
            let fresh = is.pack - was.pack;
            let on = if is.pack > 0. {
                fresh + (lasting - fresh) * deep
            } else {
                fresh.min(lasting)
            };
            (had + on).max(new)
        };
        // A gram melts at once.
        let has = if has < 1e-3 { 0. } else { has };
        let all = had + fell + rain;
        let snowy = had > SHOWS || has > SHOWS;
        let air = if snowy {
            let fresh = is.air - was.air;
            fresh + (now.air - begun.air - fresh) * deep
        } else {
            0.
        };
        let out = all - air - has;
        let out = if out > ROUNDS { out } else { 0. };
        let lost = Seeps {
            out,
            vapour: all - out - has,
        };
        if has <= 0. {
            (self.ice, self.liquid, self.snow_depth) = (0., 0., 0.);
            (self.snow_t, self.bond, self.grain) = (ZERO, 0., 0.);
            return lost;
        }
        let state = is.mix(&now, if had > 0. { deep } else { 0. });
        // What fell of it lies loose, the rest has settled since.
        let fresh = fell.min(has) / has;
        if calm {
            self.lies(tracked);
            return lost;
        }
        let wet = (now.wet - begun.wet).clamp(0., dt);
        let froze = {
            let fresh = (is.froze - was.froze).max(0.);
            fresh + (now.froze - begun.froze - fresh) * deep
        };
        let rest = Rest {
            dt,
            wet,
            froze,
            fresh,
            t: 0.5 * (self.snow_t + state.t),
        };
        let loose = (b.loose - a.loose) / (b.snow - a.snow).max(1e-9);
        let old = if self.ice > 0. {
            self.snow_depth / self.ice
        } else {
            loose
        };
        [self.bond, self.grain] = rest.ages([self.bond, self.grain], self.ice, self.snow_depth);
        self.liquid = has * state.soaked.clamp(0., 0.9);
        self.ice = has - self.liquid;
        let deep = |high: f64, share: f64| {
            let snow = rest.settles(self.bond, self.grain, self.ice, self.ice * high, share);
            snow.depth
        };
        let depth = (1. - fresh) * deep(old, 1.)
            + if fresh > 0. {
                fresh * deep(loose, 0.5)
            } else {
                0.
            };
        self.snow_depth = depth.max(self.ice / ICE);
        self.snow_t = if self.liquid > 0. {
            ZERO
        } else {
            state.t.min(ZERO)
        };
        lost
    }

    fn lies(&mut self, snow: [f64; 6]) {
        [self.ice, self.liquid, self.snow_depth, self.snow_t] = [0, 1, 2, 3].map(|i| snow[i]);
        [self.bond, self.grain] = [snow[4], snow[5]];
    }
    /// Its snow as the stations have it, see [`Reading::snow`].
    fn track(&self, r: &Reading) -> [f64; 6] {
        let began = f64::from(self.began.snow);
        let mut snow = r.snow(began, self.firm);
        if began <= 0. {
            for lane in &mut snow[..3] {
                *lane *= 1. - self.sheds;
            }
        } else if snow[2] > 0. {
            // By the law of settling, `exp(STIFFENS density)` grows alike in snow
            // of every density under the same load. So what lay there denser or
            // looser than on the tracks keeps its lead, for its share of the pack.
            let was = (began / f64::from(self.began.depth).max(1e-6)).clamp(1., ICE);
            let stiff = |rho: f64| (STIFFENS * rho).exp();
            let old = (began / (snow[0] + snow[1])).min(1.);
            let now = stiff(snow[0] / snow[2]) + old * (stiff(was) - stiff(LAID));
            let least = was.min(LOOSE);
            snow[2] = snow[0] / (now.max(stiff(least)).ln() / STIFFENS).min(ICE);
            snow[4] = 1. - (1. - snow[4]) * (1. - f64::from(self.began.bond));
            snow[5] = snow[5].max(self.began.grain.into());
        }
        snow
    }
    /// Whether nobody touched its snow until a reading, and its wetness no more
    /// than by a share.
    pub fn untouched(&self, r: &Reading, share: f64) -> bool {
        let (snow, soil) = (self.track(r), f64::from(self.began.moisture));
        let wet = r.moisture(soil, &self.mix);
        (self.ice + self.liquid - snow[0] - snow[1]).abs() < SAME
            && (self.snow_depth - snow[2]).abs() < SAME
            && (self.began.snow > 0. || (self.moisture - wet).abs() <= share + SAME)
    }

    /// Water goes into the soil. The rest is returned.
    fn soaks(&mut self, soil: &Soil, water: f64, dt: f64) -> f64 {
        let sinks = soil
            .takes(self.moisture, water, dt)
            .min((self.room - self.pores).max(0.))
            .max(0.);
        self.pores += sinks;
        self.moisture = soil.wets(self.moisture, sinks);
        water - sinks
    }
    /// Gives water to the air, or gets dew. Returns what left its stocks.
    fn dries(&mut self, soil: &Soil, thirst: f64) -> f64 {
        if thirst <= 0. {
            // Dew. On rock it is too little to count.
            return thirst + self.soaks(soil, -thirst, 1e9);
        }
        let open = thirst.min(self.water);
        self.water -= open;
        let next = soil.dries(self.moisture, (1. - self.firm) * (thirst - open));
        let gone = ((self.moisture - next) * soil.holds()).min(self.pores);
        self.moisture = next;
        self.pores -= gone;
        open + gone
    }
}
struct Seeps {
    out: f64,
    vapour: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::{Ground, Matter, Slab, Soil as Heat};
    use crate::plot::{Lie, Plot};
    use crate::stations::{ROUGH, Stations};
    use crate::{Planet, Site, Sky, Spell};

    /// Days with sun, a shower and a night of snow, seen every minute.
    fn days(t: f64, n: u32, mut each: impl FnMut(&Sky, &Stations)) {
        let fair = Spell {
            cloud: 0.1,
            ..Spell::fair(0., t)
        };
        let mut sky = Sky::new(Planet::earth(), Site::default(), 80. * 86_400., fair);
        let mut stations = Stations::new(&sky, [0., 0.]);
        for step in 0..n * 24 * 56 {
            let hour = f64::from(step) / 56.25;
            let falls = (14.0..15.).contains(&hour) || (32.0..36.).contains(&hour);
            let spell = Spell {
                rain: if falls { 3. / 3600. } else { 0. },
                cloud: if falls { 1. } else { fair.cloud },
                ..fair
            };
            sky.step(&spell, 64.);
            stations.catch_up(sky.past());
            each(&sky, &stations);
        }
    }
    /// New snow with water in it lay on old snow, and froze there. A thicker old snow
    /// than that of the stations then had less water than none by a last bit, and the
    /// finer cells below it got a share of that which was no number.
    #[test]
    fn no_snow_holds_less_than_nothing() {
        let mut lay = 0;
        for t in [-1., 1.] {
            days(t, 2, |_, stations| {
                let readings = stations.read();
                for rise in [[0., 0.], [0.3, -0.2], [-0.1, 0.6]] {
                    let reading = readings.at(rise, 0.);
                    for k in 0..60 {
                        let snow = reading.snow(0.37 * f64::from(k * k), 0.);
                        assert!(snow[..3].iter().all(|v| *v >= 0.), "{snow:?}");
                        lay += usize::from(snow[0] > 0. && snow[1] > 0.);
                    }
                }
            });
        }
        assert!(lay > 1000, "wet snow lay {lay} times");
    }
    fn soil(moisture: f64, kind: usize) -> Cover {
        Cover {
            moisture,
            pores: 30.,
            room: 80.,
            mix: std::array::from_fn(|i| f64::from(u8::from(i == kind))),
            ..Cover::default()
        }
    }
    fn snow(kg: f64) -> Cover {
        Cover {
            ice: kg,
            snow_depth: kg / 150.,
            snow_t: ZERO - 2.,
            ..soil(0.4, 2)
        }
    }

    #[test]
    fn rain_goes_into_soil_as_by_green_and_ampt() {
        // Chow, Maidment and Mays 1988, example 4.3.1: water stands for an hour
        // on a silt loam that is 30 % full.
        let loam = Soil {
            full: 0.486,
            field: 0.3 * 0.486,
            takes: 6.5 / 3600.,
            draws: 167.,
            ..SOILS[2]
        };
        let went = loam.takes(0.3, 1e3, 3600.);
        assert!((went / 31.7 - 1.).abs() < 0.05, "{went} mm");
    }
    #[test]
    fn no_drop_is_lost() {
        for t in [-6., 0.5, 12.] {
            let mut covers = [soil(0.1, 1), soil(1., 3), snow(2.), snow(15.), snow(90.)];
            covers[4] = covers[4].begins();
            covers[1].water = 0.3;
            covers[3].firm = 1.;
            covers[3].room = 0.;
            covers[3].pores = 0.;
            let mut last = None;
            days(t, 2, |_, stations| {
                let b = stations.read().at([0.2, -0.3], 120.);
                let a = last.replace(b).unwrap_or(b);
                for c in &mut covers {
                    let was = c.stock();
                    let took = c.weather(&a, &b);
                    let change = took.fell - took.vapour - took.ran;
                    assert!((c.stock() - was - change).abs() < 1e-9, "{c:?} {took:?}");
                    assert!(took.ran >= 0. && c.stock() >= 0. && c.snow_depth >= 0.);
                }
            });
        }
    }

    #[test]
    fn a_rest_of_days_ends_as_if_someone_had_looked_on() {
        for t in [-6., 0.5, 12.] {
            let kinds = [
                soil(0.1, 0),
                soil(0.3, 1),
                soil(1., 2),
                soil(0.6, 3),
                snow(3.),
                snow(15.),
                snow(90.),
            ]
            .map(Cover::begins);
            let (mut live, mut last, mut first) = (kinds, None, None);
            days(t, 3, |_, stations| {
                let b = stations.read().at([0.2, -0.3], 120.);
                let a = last
                    .replace(b)
                    .unwrap_or_else(|| stations.first().at([0.2, -0.3], 120.));
                first.get_or_insert(a);
                live.iter_mut().for_each(|c| {
                    c.weather(&a, &b);
                });
            });
            for (kind, live) in kinds.into_iter().zip(live) {
                let (mut once, end) = (kind, last.unwrap());
                once.weather(&first.unwrap(), &end);
                let said = format!("{t} degrees, {kind:?}: {live:?} {once:?}");
                let same = |a: f64, b: f64, by: f64| assert!((a - b).abs() < by, "{said}");
                same(live.ice, once.ice, 1e-6);
                same(live.liquid, once.liquid, 1e-6);
                same(live.snow_depth, once.snow_depth, 1e-6);
                if kind.ice == 0. {
                    same(live.moisture, once.moisture, 1e-6);
                }
                // Nobody sees how the water below is spread.
                same(live.pores, once.pores, 25.);
            }
        }
    }

    /// The driest soil of the stations never got wet, and all that began drier than half
    /// follows it in part.
    #[test]
    fn dry_soil_gets_wet_whether_somebody_was_there_or_not() {
        let calm = soil(0.1, 2).begins();
        // Nobody who looked at it would know how it began.
        let alone = Cover {
            began: Began {
                snow: -1.,
                ..Began::default()
            },
            ..calm
        };
        let (mut both, mut last, mut most) = ([calm, alone], None, 0f64);
        days(12., 2, |_, stations| {
            let b = stations.read().at([0.; 2], 0.);
            let a = last
                .replace(b)
                .unwrap_or_else(|| stations.first().at([0.; 2], 0.));
            for c in &mut both {
                c.weather(&a, &b);
            }
            let [calm, alone] = both.map(|c| c.moisture);
            assert!((calm - alone).abs() < 0.08, "{calm} and {alone}");
            most = most.max(alone);
        });
        assert!(most > 0.2, "{most}");
    }

    /// Weeks of drizzle filled every soil, sand too, because nothing drained while a
    /// drop fell. Under steady rain it settles where as much sinks as falls.
    #[test]
    fn drizzle_leaves_sand_damp_and_clay_full() {
        let hour = 3600.;
        // Each soil alone in the dark, `rain` in mm/h.
        let after = |kind: usize, began: f64, rain: f64, step: f64, hours: f64| {
            let soil = Soil::of(&std::array::from_fn(|i| f64::from(u8::from(i == kind))));
            let mut wet = began;
            for _ in 0..(hours * hour / step) as usize {
                wet = soil.sinks(wet, 0.5 * step);
                wet = soil.wets(wet, soil.takes(wet, rain * step / hour, step));
                wet = soil.sinks(wet, 0.5 * step);
            }
            wet
        };
        println!("soil | began at | 0.3 mm/h for two weeks | one day later | three days later");
        for (kind, name, settles) in [(1, "sand", 0.28), (2, "loam", 0.73), (3, "clay", 1.)] {
            for began in [0.05, 1.] {
                let rained = after(kind, began, 0.3, 60., 336.);
                let [day, three] = [24., 72.].map(|h| after(kind, rained, 0., 60., h));
                println!("{name} | {began} | {rained:.3} | {day:.3} | {three:.3}");
                assert!((rained - settles).abs() < 0.02, "{name} at {rained}");
                assert!(
                    three < day && day < rained,
                    "{name}: {rained}, {day}, {three}"
                );
            }
            // The land takes its turn every few minutes or after hours.
            for step in [500., 3600.] {
                let [coarse, fine] = [step, 60.].map(|s| after(kind, 0.3, 2., s, 48.));
                assert!(
                    (coarse - fine).abs() < 0.04,
                    "{name}: {coarse} in steps of {step} s, {fine} in minutes"
                );
            }
        }
        // FAO paper 56 gives what a soil holds after two days.
        for kind in [2, 3] {
            let holds = after(kind, 1., 0., 60., 48.) * SOILS[kind].full;
            let table = SOILS[kind].field;
            assert!((holds - table).abs() < 0.08, "{holds}, table {table}");
        }
    }

    /// Slopes to one side are bare first, and land between those stations and others
    /// got their snow back in a single turn.
    #[test]
    fn swept_ground_stays_bare_while_the_snow_around_melts() {
        let snows = Spell {
            rain: 1. / 3600.,
            cloud: 1.,
            showers: 0.,
            ..Spell::fair(0., -4.)
        };
        let thaw = Spell::fair(0., 6.);
        let mut sky = Sky::new(Planet::earth(), Site::default(), 60. * 86_400., snows);
        let mut stations = Stations::new(&sky, [0., 0.]);
        let rise = [0.3, -0.1];
        let [mut swept, mut calm] = [soil(0.3, 2).begins(); 2];
        let mut last = stations.first().at(rise, 0.);
        for turn in 0..360 {
            sky.step(if turn < 90 { &snows } else { &thaw }, 480.);
            stations.catch_up(sky.past());
            let now = stations.read().at(rise, 0.);
            for c in [&mut swept, &mut calm] {
                c.weather(&last, &now);
            }
            last = now;
            if turn == 89 {
                assert!(swept.ice > 8., "{swept:?}");
                (swept.ice, swept.liquid, swept.snow_depth) = (0., 0., 0.);
            }
            let has = swept.ice + swept.liquid;
            assert!(turn < 89 || has < 0.3, "{has} kg came back in turn {turn}");
        }
        assert!(
            calm.ice + calm.liquid == 0.,
            "the thaw was too short: {calm:?}"
        );
    }

    /// Against a plot that follows the same weather with its own snow.
    #[test]
    fn a_pack_of_any_depth_follows_the_stations() {
        for t in [-6., 0.5, 4.] {
            let rise = [0.2, -0.3];
            let kinds = [0., 3., 15., 40., 90.];
            let mut own = Vec::new();
            let mut covers = kinds.map(|kg| if kg > 0. { snow(kg) } else { soil(0.4, 2) });
            let mut last = None;
            let mut hours = 0;
            days(t, 3, |sky, stations| {
                let b = stations.read().at(rise, 120.);
                let a = last
                    .replace(b)
                    .unwrap_or_else(|| stations.first().at(rise, 120.));
                for c in &mut covers {
                    c.weather(&a, &b);
                }
                if own.is_empty() {
                    let from = sky.clock() - 2. * 86_400.;
                    let lie = Lie {
                        height: 120.,
                        rough: ROUGH,
                        ..Lie::slope(rise)
                    };
                    let bare = Ground::soil(8, 0.02, 1.6, Heat::new(1.3e6, 0.9), 100., ZERO + t);
                    let mut plot = Plot::new(bare, lie, from);
                    plot.catch_up(sky.past(), &sky.gas(), sky.clock());
                    let slabs = plot.ground.snow().len();
                    plot.ground.slabs.drain(..slabs);
                    own.extend(kinds.map(|kg| {
                        let mut plot = plot.clone();
                        if kg > 0. {
                            let snow = Slab::at(Matter::Snow, kg / 150., kg, ZERO - 2.);
                            plot.ground.slabs.insert(0, snow);
                        }
                        plot
                    }));
                }
                for p in &mut own {
                    p.catch_up(sky.past(), &sky.gas(), sky.clock());
                }
                hours += 1;
                if hours % (56 * 6) == 0 {
                    for ((c, p), kg) in covers.iter().zip(&own).zip(kinds) {
                        let ((mass, depth), has) = (p.ground.pack(), c.ice + c.liquid);
                        let said = format!("{t} degrees, {kg} kg: {mass} {depth} {c:?}");
                        // Between a melting slope and a frozen one lies half of
                        // the snow, where the real slope has all or none.
                        assert!((has - mass).abs() < 3. + 0.15 * (kg + 12.), "{said}");
                        assert!((c.snow_depth - depth).abs() < 0.05, "{said}");
                    }
                }
            });
        }
    }
}
