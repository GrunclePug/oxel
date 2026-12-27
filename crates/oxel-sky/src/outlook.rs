//! The sky over a map from one moment to the next. It is worked out ahead, so
//! that wheels, dust, rotors, plants and the picture all ask the same thing for
//! any place, height and time in between, and none of them waits.
use crate::air::{Air, Profile};
use crate::billows::{Blow, Order};
use crate::light::Light;
use crate::near::LEVELS;
use crate::pattern::{OCTAVES, Pattern};
use crate::place::{Moment, Site, Sky, Spell};
use crate::planet::Orbit;
use crate::wind::Flow;
use oxel_systems::{Field, Location, Time};
use std::sync::Arc;

const N: usize = LEVELS.len();
/// Heights above the ground between which the gusts of the open land give way to
/// the smoother wind aloft, m.
const ALOFT: [f64; 2] = [40., 130.];
/// Above the column of near air, its warmth fades into that of a usual day, m.
const FADES: f64 = 3000.;
/// Clouds drift so many times faster than the wind blows 10 m above open land. The
/// ground slows a wind that is free of it to some 0.6, over roughness of 5 mm
/// (drag law of Rossby, Garratt 1992, with 0.03 for its friction speed).
const FREE: f64 = 1.6;

/// How much the wide waves of the weather count in [`Clouds::at_large`]. All of it would make
/// one closed field here and an empty land there of any cover.
const SWING: f64 = 0.75;
/// Around somebody who set the clouds by hand they begin to count, and do, m.
const HAND: [f64; 2] = [10e3, 45e3];

/// Between so far away the clouds of the map become those of its planet, m.
const PLANET: [f64; 2] = [80e3, 250e3];

/// Cheap to clone and to hand to other threads.
#[derive(Clone)]
pub struct Outlook(Arc<Ahead>);
#[derive(Clone)]
struct Ahead {
    site: Site,
    orbit: Orbit,
    /// m/s2 at `y = 0`.
    gravity: f64,
    profile: Option<Arc<Profile>>,
    from: Time,
    to: Time,
    ends: [Moment; 2],
    /// Logarithm of the pressure at the heights of `LEVELS`.
    folds: [[f64; N]; 2],
    /// Colder by so much for each metre that the ground is higher, K/m.
    lapse: f64,
    /// As of this moment. It turns towards the wind of `to`.
    flow: (Flow, Time),
    spells: [Spell; 2],
    patterns: [Pattern; 2],
}

/// The clouds over the land at one moment. They drift with the wind aloft, and
/// rain falls out of the thickest of them. By default there are none.
#[derive(Clone, Debug, Default)]
pub struct Clouds {
    site: Site,
    /// Read it on a graphics card from [`Pattern`] and `cover`.
    pub pattern: Pattern,
    /// Share of the land that they cover.
    pub cover: f64,
    /// Height of their base, m above the map's `y = 0`.
    pub base: f64,
    /// As a mean over the land, kg/(m2 s), and how much of it falls in showers.
    rain: f64,
    pub showers: f64,
    spots: [Light; 2],
    /// m/s to the east and north.
    drifts: [f64; 2],
    /// For those who let them grow.
    order: Order,
}
impl Clouds {
    /// Clouds of weather that somebody set by hand: heaps of fair weather that cover a
    /// share of the sky, or one closed layer out of which `rain` falls everywhere.
    /// `flow` is the wind as it blows `age` seconds after the beginning, and they
    /// drift with it. No sun belongs to them, see [`Self::hides`]. It is `t` K warm.
    pub fn by_hand(flow: &Flow, age: f64, cover: f64, base: f64, rain: f64, t: f64) -> Self {
        let site = Site::default();
        let aloft = |[x, z]: [f64; 2]| {
            let [east, _, north] = site.compass([FREE * x, 0., FREE * z]);
            [east, north]
        };
        let [x, _, z] = flow.wind().mean(10.);
        let [east, _, north] = site.compass([x, 0., z]);
        let drifts = aloft([x, z]);
        Self {
            site,
            order: Order {
                t,
                base,
                cover,
                rain,
                drift: drifts,
                ground: [east, north],
                ..Order::default()
            },
            pattern: Pattern::fair(aloft(flow.way()), age),
            cover,
            base,
            rain,
            showers: 0.,
            spots: Default::default(),
            drifts,
        }
    }
    /// Those of another part of the Earth, so that not every land has the same ones
    /// over it.
    pub fn over_land_at(mut self, site: &Site) -> Self {
        const DEGREE: f64 = 111e3;
        let far = [site.longitude, site.latitude].map(|d| DEGREE * d);
        self.pattern.shift(far);
        self
    }
    /// The same clouds for somebody on another map of the same planet, where a way along +Z is
    /// one that is `turned` on theirs, from +Z towards +X, and whose origin lies there at
    /// `middle`, m along x and z.
    pub fn carried(mut self, turned: f64, [x, z]: [f64; 2]) -> Self {
        let [east, _, north] = self.site.compass([x, 0., z]);
        self.pattern.shift([-east, -north]);
        self.site.north -= turned;
        self
    }
    /// The weather in which they grow, for [`Flock`](crate::billows::Flock).
    pub fn order(&self) -> Order {
        Order {
            cover: self.cover,
            base: self.base,
            showers: self.showers,
            ..self.order
        }
    }
    /// Whether the land around a place of [`Self::within`] has more moisture for them, 1,
    /// or less, -1.
    pub fn moist(&self, within: [f64; 2]) -> f64 {
        let local = self.pattern.favours(within, self.cover, self.showers);
        if self.pattern.largest() == 0 {
            return local.tanh();
        }
        // Rolls in a mixed layer line up with the wind. Feed neighbouring
        // thermals along a roll from the same strip, with smaller wet pockets
        // between them. Sample along the flow so turning it never rotates
        // the whole field around the origin.
        let [u, v] = self.drifts;
        let span = 800. / u.hypot(v).max(4.);
        let strip = |s: f64| {
            let at = [within[0] + s * span * u, within[1] + s * span * v];
            self.pattern.favours(at, self.cover, self.showers)
        };
        let along = if u == 0. && v == 0. {
            local
        } else {
            0.5 * (strip(-1.) + strip(1.))
        };
        let pockets = self.pattern.favours(
            [2. * within[0] + 13700., 2. * within[1] - 29300.],
            self.cover,
            self.showers,
        );
        // Each sample includes the condensation threshold. Count it once.
        (0.37 * local + 0.37 * along + 0.26 * pockets).tanh()
    }
    /// Moisture for the one box shared between wet and dry regions.
    /// The long waves already determine where the regions are. When a
    /// wave would dry the entire box, keep its wettest tenth available
    /// for showers elsewhere. Likewise keep downdrafts in a wet region.
    pub fn thermals(&self, centre: [f64; 2], width: f64) -> impl Fn([f64; 2]) -> f64 + '_ {
        let raw = move |at| self.pattern.favours(at, self.cover, self.showers);
        let mut shift = 0.;
        if self.pattern.largest() == 0 {
            let mut sample: [f64; 64] = std::array::from_fn(|i| {
                let at = [i % 8, i / 8];
                raw([0, 1].map(|k| centre[k] + (at[k] as f64 - 3.5) * width / 8.))
            });
            sample.sort_unstable_by(f64::total_cmp);
            shift = sample[6].max(0.) + sample[57].min(0.);
        }
        move |at: [f64; 2]| {
            if self.pattern.largest() > 0 {
                self.moist(at)
            } else {
                (raw(at) - shift).tanh()
            }
        }
    }
    /// How much of the clouds in a box of them the land around such a place has, 0 to 1. Where
    /// it has more than in the mean, this goes on to 2 for as many others between them.
    ///
    /// Clouds that somebody set by hand have fields and gaps only `far` away, m. Nobody who
    /// asks for some wants a clear sky. Farther away the clouds of the `planet` begin, if they
    /// are known: the share of the sky that those cover there.
    pub fn at_large(&self, within: [f64; 2], far: f64, planet: Option<f64>) -> f64 {
        let mean = self.cover.clamp(1e-3, 1.);
        let ease = |[from, to]: [f64; 2]| {
            let s = ((far - from) / (to - from)).clamp(0., 1.);
            s * s * (3. - 2. * s)
        };
        let near = if self.pattern.largest() > 0 {
            ease(HAND)
        } else {
            1.
        };
        let there = planet.map_or(mean, |cover| mix(mean, cover, ease(PLANET)));
        let here = self.pattern.fields(within, there, SWING * near);
        if here <= mean {
            here / mean
        } else {
            1. + ((here - mean) / (mean * (1. - mean))).min(1.)
        }
    }
    /// Something that blows at a place of the map with a force in its axes, N, and brings
    /// heat, W, and vapour, kg/s. `wide` is how far around it works, m.
    pub fn blow(&self, at: Location, force: [f64; 3], wide: f64, brings: [f64; 2]) -> Blow {
        let [east, north] = self.within(at);
        Blow {
            at: [east, north, at.local[1]],
            wide,
            force: self.towards(force),
            heat: brings[0],
            vapour: brings[1],
        }
    }
    /// The way to a light in the axes of the map as metres to the east, north and up.
    pub fn towards(&self, way: [f64; 3]) -> [f64; 3] {
        let [east, up, north] = self.site.compass(way);
        [east, north, up]
    }
    /// As they were some seconds before, for a frame between two ticks.
    pub fn ago(mut self, seconds: f64) -> Self {
        self.pattern.drift(self.drifts, -seconds);
        self
    }
    /// Metres to the east and north of the origin of the map.
    fn place(&self, at: Location) -> [f64; 2] {
        let [east, _, north] = self.site.compass(at.relative_to(Location::default()));
        [east, north]
    }
    /// Share of the sky straight above a place that they cover, as somebody sees
    /// it who tells no waves apart that are shorter than 128 km over 2^octaves.
    /// With all [`OCTAVES`] it is 0 or 1.
    pub fn over(&self, at: Location, octaves: usize) -> f64 {
        self.pattern.cloud(self.place(at), octaves, self.cover)
    }
    /// Metres to the east and north of a place in the pattern, which the wind takes
    /// along. So a map of the clouds stays true for a while.
    pub fn within(&self, at: Location) -> [f64; 2] {
        self.pattern.within(self.place(at))
    }
    /// Share of the sky that they cover at such a place, and how thick they are there,
    /// each 0 to 1. See [`Self::over`] for the octaves.
    pub fn read(&self, within: [f64; 2], octaves: usize) -> [f64; 2] {
        self.pattern.thick(within, octaves, self.cover)
    }
    /// Sine and cosine of the way north, from +Z towards +X.
    pub fn north(&self) -> [f64; 2] {
        self.site.north.sin_cos().into()
    }
    /// What falls on a place, rain and snow, kg/(m2 s).
    pub fn falls(&self, at: Location) -> f64 {
        if self.rain <= 0. {
            return 0.;
        }
        self.rain
            * self
                .pattern
                .falls(self.place(at), OCTAVES, self.cover, self.showers)
    }
    /// Sunlight at a place, in the shade of the cloud that stands before the sun
    /// or in the gap between two.
    pub fn light(&self, at: Location) -> Light {
        let [gap, shade] = &self.spots;
        // Edges are soft: haze and the width of the sun blur what is smaller.
        gap.mix(shade, self.shades(at, OCTAVES - 1))
    }
    /// Share of the sunlight on its way to a place that clouds hold back, for
    /// somebody who sees waves as [`Self::over`] says.
    pub fn shades(&self, at: Location, octaves: usize) -> f64 {
        self.before(at, self.spots[0].sun, octaves)
    }
    /// The same for any light, that comes from `towards` in the axes of the map, of
    /// length one.
    pub fn hides(&self, at: Location, towards: [f64; 3], octaves: usize) -> f64 {
        self.before(at, self.site.compass(towards), octaves)
    }
    fn before(&self, at: Location, [x, up, z]: [f64; 3], octaves: usize) -> f64 {
        let [east, north] = self.place(at);
        let high = (self.base - at.local[1]).max(0.);
        // A low sun shines in below their edge from far away.
        let far = high / up.max(0.1);
        self.pattern
            .cloud([east + x * far, north + z * far], octaves, self.cover)
    }
}

fn mix(a: f64, b: f64, s: f64) -> f64 {
    a + (b - a) * s
}

impl Outlook {
    /// Moves a sky on by `seconds` of its planet, in which the weather at large
    /// becomes `goal`, and shows that between two times of the world. `flow` is
    /// the wind as it blows at `from`.
    pub fn ahead(
        sky: &mut Sky,
        goal: &Spell,
        seconds: f64,
        [from, to]: [Time; 2],
        mut flow: Flow,
    ) -> Self {
        let first = sky.moment();
        let (spell, pattern) = (*sky.spell(), sky.pattern().clone());
        if seconds > 0. {
            sky.step(goal, seconds);
        }
        let ends = [first, sky.moment()];
        flow.turn(ends[1].wind, Time(to.0 - from.0).seconds());
        let gravity = sky.planet().pull(sky.site().height);
        let profile = sky.profile().filter(|_| ends[0].pressure > 0.).cloned();
        let gas = profile.as_ref().map_or(287., |p| p.at(0.).gas);
        let folds = ends.map(|m| {
            let (mut ln, mut below) = (m.pressure.max(1e-300).ln(), (0., m.t[0]));
            std::array::from_fn(|i| {
                let here = (LEVELS[i], m.t[i]);
                ln -= gravity * (here.0 - below.0) / (gas * 0.5 * (here.1 + below.1));
                below = here;
                ln
            })
        });
        Self(Arc::new(Ahead {
            site: *sky.site(),
            orbit: sky.planet().orbit,
            gravity,
            profile,
            from,
            to,
            ends,
            folds,
            lapse: sky.lapse(),
            flow: (flow, from),
            spells: [spell, *sky.spell()],
            patterns: [pattern, sky.pattern().clone()],
        }))
    }
    /// A sky that stands still: the weather that somebody set, for good.
    pub fn still(sky: &Sky, from: Time, flow: Flow) -> Self {
        Self::ahead(&mut sky.clone(), sky.spell(), 0., [from, from], flow)
    }
    /// What is left of the way to `until` at another pace of the planet, in seconds
    /// of it for each of the world. It ends on a multiple of `grid`.
    pub(crate) fn hurried(&self, now: Time, pace: f64, grid: f64) -> Self {
        let (mut ahead, done) = ((*self.0).clone(), self.share(now));
        let seconds = (ahead.ends[1].clock - ahead.ends[0].clock) * (1. - done);
        if seconds <= 0. || pace <= 0. {
            return self.clone();
        }
        let grid = Time(0).after(grid).0;
        let to = (now.after(seconds / pace).0 + grid - 1).div_euclid(grid) * grid;
        let to = to.max(now.0 + 1);
        ahead.from = Time(now.0 - ((to - now.0) as f64 * done / (1. - done)) as i64);
        ahead.to = Time(to);
        let mut flow = self.flow(now);
        flow.turn(ahead.ends[1].wind, Time(to - now.0).seconds());
        ahead.flow = (flow, now);
        Self(Arc::new(ahead))
    }
    /// Until when it holds. Later it stays as it is then, and only the gusts go on.
    pub fn until(&self) -> Time {
        self.0.to
    }
    pub fn site(&self) -> &Site {
        &self.0.site
    }
    fn share(&self, t: Time) -> f64 {
        let (from, to) = (self.0.from.0, self.0.to.0);
        ((t.0 - from) as f64 / (to - from).max(1) as f64).clamp(0., 1.)
    }
    /// The whole sky at a time.
    pub fn at(&self, t: Time) -> Moment {
        let (a, s) = (&*self.0, self.share(t));
        let mut m = a.ends[0].part(&a.ends[1], s);
        m.wind = self.flow(t).wind();
        let site = &a.site;
        let sun = a.orbit.sun(site.latitude, site.longitude, m.clock).at;
        for light in [&mut m.light].into_iter().chain(&mut m.spots) {
            light.sun = sun;
        }
        m
    }
    /// The clouds with their gaps and showers, for whoever asks about many places
    /// at one time.
    pub fn clouds(&self, t: Time) -> Clouds {
        let (a, s) = (&*self.0, self.share(t));
        let ([from, to], [now, then]) = (&a.patterns, &a.ends);
        let spell = a.spells[0].part(&a.spells[1], s);
        // Later than `to` they stand still.
        let lasts = if s < 1. {
            Time(a.to.0 - a.from.0).seconds().max(1e-9)
        } else {
            f64::INFINITY
        };
        let ([x, z], [then_x, then_z]) = (from.moved(), to.moved());
        let (base, moment) = (mix(now.base, then.base, s), self.at(t));
        let drifts = [(then_x - x) / lasts, (then_z - z) / lasts];
        Clouds {
            site: a.site,
            order: Order {
                pressure: moment.pressure,
                t: moment.t[0],
                base,
                cover: spell.cloud,
                rain: spell.rain,
                showers: spell.showers,
                firm: spell.firm,
                drift: spell.wind,
                ground: moment.u[1],
                sunlight: moment.light.level(),
                gravity: a.gravity,
            },
            pattern: from.part(to, s),
            cover: spell.cloud,
            base,
            rain: spell.rain,
            showers: spell.showers,
            spots: moment.spots,
            drifts,
        }
    }
    /// The wind with its gusts, for whoever asks about many places at one time.
    pub fn flow(&self, t: Time) -> Flow {
        let (mut flow, since) = self.0.flow;
        flow.pass(Time(t.0 - since.0).seconds());
        flow
    }
    /// The air at a place, `above` metres over the ground or the water there.
    /// Without anything below, that is `f64::INFINITY`.
    pub fn air(&self, at: Location, above: f64, t: Time) -> Air {
        let a = &*self.0;
        let Some(profile) = &a.profile else {
            return Air {
                pressure: 0.,
                ..Air::default()
            };
        };
        let (s, y) = (self.share(t), at.local[1]);
        let above = if above.is_finite() { above } else { y }.max(0.);
        // Near the ground everything bends with the logarithm of height.
        let h = above.clamp(LEVELS[0], LEVELS[N - 1]);
        let i = LEVELS.partition_point(|&z| z <= h).clamp(1, N - 1) - 1;
        let w = (h / LEVELS[i]).ln() / (LEVELS[i + 1] / LEVELS[i]).ln();
        let read = |f: &dyn Fn(&Moment, usize) -> f64| {
            let one = |m: &Moment| mix(f(m, i), f(m, i + 1), w);
            mix(one(&a.ends[0]), one(&a.ends[1]), s)
        };
        let ground = y - above;
        let top = LEVELS[N - 1];
        let height = a.site.height + y;
        let mut kelvin = read(&|m, i| m.t[i]) - a.lapse * ground;
        let mut fold = {
            let below = y.min(top);
            let j = LEVELS.partition_point(|&z| z <= below).clamp(1, N - 1) - 1;
            let w = (below - LEVELS[j]) / (LEVELS[j + 1] - LEVELS[j]);
            mix(
                mix(a.folds[0][j], a.folds[0][j + 1], w),
                mix(a.folds[1][j], a.folds[1][j + 1], w),
                s,
            )
        };
        if y > top {
            // Up there it is a usual day of the planet, a little warmer or
            // colder at first, and the pressure is the weight of what is above.
            let (usual, here) = (profile.at(a.site.height + top), profile.at(height));
            let warmer = mix(a.ends[0].t[N - 1], a.ends[1].t[N - 1], s) - usual.temperature;
            let fades = (-(y - top) / FADES).exp();
            let lifted = a.gravity * warmer * FADES * (1. - fades)
                / (here.gas * usual.temperature * usual.temperature);
            fold += (here.pressure / usual.pressure).ln() + lifted;
            if above > top {
                kelvin = here.temperature + warmer * (-(above - top) / FADES).exp();
            }
        }
        let humidity = read(&|m, i| m.q[i]);
        let mut air = profile.warmed(height, kelvin, humidity);
        air.pressure = fold.exp();
        air.axes = at.chart;
        air.wind = self.flow(t).at(at, above.min(ALOFT[1]));
        if above > ALOFT[0] {
            let share = ((above / ALOFT[0]).ln() / (ALOFT[1] / ALOFT[0]).ln()).min(1.);
            let [east, north] = [0, 1].map(|k| read(&|m, i| m.u[i][k]));
            let aloft = a.site.axes([east, 0., north]);
            air.wind = [0, 1, 2].map(|k| mix(air.wind[k], aloft[k], share));
        }
        air
    }
    /// The law for the port that all others read.
    pub fn field(&self) -> Field<Air> {
        let sky = self.clone();
        Field::new(move |at, above, t| sky.air(at, above, t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dry_home_chart_does_not_stop_showers_in_every_region() {
        let sky = Clouds {
            cover: 0.23,
            showers: 1.,
            ..Clouds::default()
        };
        let mut dry = 0;
        for x in -16..16 {
            let centre = [x as f64 * 32e3, 0.];
            let moisture = sky.thermals(centre, 12800.);
            let mut wet = 0;
            let mut raw = 0;
            for j in -4..4 {
                for i in -4..4 {
                    let at = [
                        centre[0] + (i as f64 + 0.5) * 1600.,
                        (j as f64 + 0.5) * 1600.,
                    ];
                    wet += usize::from(moisture(at) >= 0.);
                    raw += usize::from(sky.moist(at) >= 0.);
                }
            }
            dry += usize::from(raw == 0);
            assert!(wet >= 7);
        }
        assert!(dry > 0);
    }

    #[test]
    fn fair_weather_feeds_thermals_along_the_wind() {
        let mut clouds = Clouds {
            pattern: Pattern::fair([0.; 2], 200.),
            cover: 0.4,
            ..Clouds::default()
        };
        for axis in 0..2 {
            clouds.drifts = [[9., 0.], [0., 9.]][axis];
            let mut difference = [0.; 2];
            for j in -50..50 {
                for i in -50..50 {
                    let here = [f64::from(i * 410), f64::from(j * 410)];
                    let centre = clouds.moist(here);
                    for (k, sum) in difference.iter_mut().enumerate() {
                        let mut there = here;
                        there[k] += 800.;
                        *sum += (clouds.moist(there) - centre).powi(2);
                    }
                }
            }
            assert!(
                difference[axis] < 0.8 * difference[1 - axis],
                "{difference:?}"
            );
        }
    }

    /// A pilot leaves the map for the next one, and the clouds do not jump.
    #[test]
    fn clouds_are_the_same_from_two_maps() {
        let clouds = Clouds {
            site: Site {
                north: 0.7,
                ..Site::default()
            },
            ..Clouds::default()
        };
        let (turned, middle) = (0.4f64, [3000., -500.]);
        let there = clouds.clone().carried(turned, middle);
        for at in [[0., 0.], [120., 40.], [-3e3, 7e3]] {
            let (s, c) = turned.sin_cos();
            let here = [
                middle[0] + at[0] * c + at[1] * s,
                middle[1] - at[0] * s + at[1] * c,
            ];
            let on = |[x, z]: [f64; 2]| Location::default().translated([x, 0., z]);
            let [a, b] = [clouds.within(on(here)), there.within(on(at))];
            assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6, "{a:?} {b:?}");
        }
    }
}
