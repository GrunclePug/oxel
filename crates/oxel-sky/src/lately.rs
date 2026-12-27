//! What the weather did to land until a few moments ago. Land takes its weather
//! in turns, so a picture finds each piece of it at another moment. These numbers
//! bring all of it to the same one, and nobody sees a turn.
use crate::cover::Mix;
use crate::ground::ICE;
use crate::stations::{Reading, Readings};
use std::sync::Arc;

/// Old snow that is no more than this over what fell since does not count, kg/m2.
const LEAST: f64 = 0.01;

/// What became of a few kinds of land that nobody touched, by some moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Tracks {
    /// Snow that fell on soil and on rock: its ice, kg/m2, and how deep it lies, m.
    pub fresh: [[f32; 2]; 2],
    /// Snow that lay there at the start, thinnest first: how much more ice than on
    /// soil, see [`Reading::leads`], and how deep it lies with what fell on it.
    pub packs: [[f32; 2]; 7],
    /// See [`Reading::damp`].
    pub damp: f32,
    /// Wetness of gravel, sand, loam and clay that began dry, half wet and wet.
    pub moist: [[f32; 4]; 3],
}
impl Tracks {
    pub const LANES: usize = 32;

    pub(crate) fn of(r: &Reading) -> Self {
        Self {
            fresh: r
                .fresh
                .map(|k| [(k.pack * (1. - k.soaked)) as f32, k.depth as f32]),
            packs: std::array::from_fn(|k| {
                let [ice, water, depth, ..] = r.packs.0[k];
                let dry = if ice > 0. { ice / (ice + water) } else { 1. };
                [(r.leads[k] * dry) as f32, depth as f32]
            }),
            damp: r.damp as f32,
            moist: std::array::from_fn(|began| r.moist.map(|kind| kind[began] as f32)),
        }
    }
    /// All of its numbers in the order of its fields, the damp and nothing after
    /// the packs.
    pub fn lanes(&self) -> [f32; Self::LANES] {
        let snow = self.fresh.iter().chain(&self.packs).flatten().copied();
        let all = snow
            .chain([self.damp, 0.])
            .chain(self.moist.into_iter().flatten());
        let mut lanes = [0.; Self::LANES];
        lanes.iter_mut().zip(all).for_each(|(lane, v)| *lane = v);
        lanes
    }
    pub(crate) fn blend(of: [&Reading; 8], by: [f64; 8]) -> Self {
        let mut sum = Self::default();
        for (r, share) in of.into_iter().zip(by).filter(|(_, share)| *share > 0.) {
            sum.add(&Self::of(r), share as f32);
        }
        sum
    }
    fn add(&mut self, own: &Self, share: f32) {
        let add = |sum: &mut [f32], own: &[f32]| {
            sum.iter_mut().zip(own).for_each(|(s, v)| *s += share * v)
        };
        add(self.fresh.as_flattened_mut(), own.fresh.as_flattened());
        add(self.packs.as_flattened_mut(), own.packs.as_flattened());
        add(self.moist.as_flattened_mut(), own.moist.as_flattened());
        self.damp += share * own.damp;
    }
    /// The ice of what fell on a place since the start, and how deep it lies.
    fn fell(&self, place: &Seen) -> [f64; 2] {
        [0, 1].map(|i| {
            let [soil, rock] = self.fresh.map(|kind| f64::from(kind[i]));
            (soil + (rock - soil) * place.firm) * (1. - place.sheds)
        })
    }
    /// Brings a place from the moment of these numbers to a later one, the way that
    /// land like it went. `weathered.wgsl` does the same for a picture.
    pub fn bring(&self, now: &Self, place: Seen) -> Seen {
        let [was, is] = [self, now].map(|t| t.fell(&place));
        // Where old snow lies on top of that, it lies on what fell on soil.
        let [under, over] = [self, now].map(|t| t.fresh[0].map(f64::from));
        let lead = place.snow - under[0];
        let (snow, depth) = if lead > LEAST && place.snow > was[0] + LEAST {
            let packs = [self, now].map(|t| t.packs.map(|p| p.map(f64::from)));
            // Between which two of them it lies. Beyond the last and the first it
            // changes as much as those.
            let k = (1..6)
                .take_while(|&k| lead > packs[0][k][0])
                .last()
                .unwrap_or(0);
            let s = part(lead, packs[0][k][0], packs[0][k + 1][0]);
            let on = |of: &dyn Fn([f64; 2]) -> f64| {
                [0, 1].map(|t: usize| {
                    let [a, b] = [k, k + 1].map(|k| of(packs[t][k]));
                    a + (b - a) * s
                })
            };
            let [a, b] = on(&|p| p[0]);
            let snow = over[0] + (lead + b - a).max(0.);
            // Its density goes the way of theirs while it melts.
            let [stood, stands] = on(&|p| p[1]);
            let [had, has] = on(&|p| p[0].max(0.));
            let depth = if stands >= stood {
                place.depth + stands - stood
            } else {
                let dense = stood * (over[0] + has);
                let looser = if dense > 1e-9 {
                    stands * (under[0] + had) / dense
                } else {
                    1.
                };
                place.depth * snow / place.snow * looser
            };
            (snow, depth)
        } else {
            let depth = if is[1] >= was[1] {
                place.depth + is[1] - was[1]
            } else {
                place.depth * is[1] / was[1]
            };
            ((place.snow + is[0] - was[0]).max(0.), depth)
        };

        let wet = |t: &Self, j: usize| -> f64 {
            t.moist[j]
                .iter()
                .zip(place.mix)
                .map(|(m, x)| f64::from(*m) * x)
                .sum()
        };
        let j = usize::from(place.moisture > wet(self, 1));
        let s = part(place.moisture, wet(self, j), wet(self, j + 1));
        let on = |t: &Self| wet(t, j) + (wet(t, j + 1) - wet(t, j)) * s;
        Seen {
            snow,
            depth: if snow > 0. { depth.max(snow / ICE) } else { 0. },
            moisture: (place.moisture + on(now) - on(self)).clamp(0., 1.),
            ..place
        }
    }
}
/// How far `x` lies from `a` to `b`, from 0 to 1.
fn part(x: f64, a: f64, b: f64) -> f64 {
    if b - a > 1e-6 {
        ((x - a) / (b - a)).clamp(0., 1.)
    } else {
        0.
    }
}

/// What the weather changes of a place that anybody can see.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Seen {
    /// Ice in the snow, kg/m2, and how deep it lies, m.
    pub snow: f64,
    pub depth: f64,
    /// Of the top of the soil, 0 to 1.
    pub moisture: f64,
    /// As in [`Cover`](crate::Cover): kinds of soil, share of rock, and share of
    /// falling snow that slides on.
    pub mix: Mix,
    pub firm: f64,
    pub sheds: f64,
}

/// What the stations said at the moments that land may have come to, and the
/// moment that a picture shows.
#[derive(Clone, Debug, Default)]
pub struct Lately {
    /// Oldest first, each at another moment. Without a sky there are none.
    pub said: Arc<[Readings]>,
    /// Between the oldest and the newest of these, by [`Readings::clock`].
    pub clock: f64,
    /// Water in the top centimetre of all land where somebody makes the weather by
    /// hand, as in [`Reading::damp`].
    pub damp: f64,
    /// Share of the open land and of all things that drops have hit and that is not dry
    /// again. It fills within a minute, long before the top centimetre does.
    pub spots: f64,
}
impl Lately {
    /// What became of untouched land that rises so many metres for each metre
    /// towards +X and +Z, at a height, by the moment that shows.
    pub fn tracks_at(&self, rise: [f64; 2], height: f64) -> Tracks {
        let mut now = Tracks::default();
        for (i, share) in self.between() {
            now.add(&self.said[i].tracks_at(rise, height), share as f32);
        }
        now
    }
    /// Which two of them the picture lies between, and how far from the first to
    /// the second.
    pub fn between(&self) -> [(usize, f64); 2] {
        let last = self.said.len().saturating_sub(1);
        let i = self
            .said
            .partition_point(|r| r.clock() <= self.clock)
            .clamp(1, last.max(1))
            - 1;
        if last == 0 {
            return [(0, 1.), (0, 0.)];
        }
        let s = part(self.clock, self.said[i].clock(), self.said[i + 1].clock());
        [(i, 1. - s), (i + 1, s)]
    }
    /// Whether land that came to one of them looks different from land that came to
    /// another. If not, a picture needs none of this.
    pub fn matters(&self) -> bool {
        let Some((last, first)) = self.said.split_last() else {
            return false;
        };
        // Snow hides the ground by a third of a kilogram, see `opacity`.
        const SHOWS: [f32; 3] = [2e-3, 2e-4, 2e-3];
        first.iter().any(|then| {
            then.tracks().zip(last.tracks()).any(|(a, b)| {
                let gap = |a: &[f32; 2], b: &[f32; 2]| {
                    (a[0] - b[0]).abs() > SHOWS[0] || (a[1] - b[1]).abs() > SHOWS[1]
                };
                let lies = |pack: &[f32; 2]| [pack[0].max(0.), pack[1]];
                a.fresh.iter().zip(&b.fresh).any(|(a, b)| gap(a, b))
                    || a.packs
                        .iter()
                        .zip(&b.packs)
                        .any(|(a, b)| gap(&lies(a), &lies(b)))
                    || (a.moist.as_flattened().iter().zip(b.moist.as_flattened()))
                        .any(|(a, b)| (a - b).abs() > SHOWS[2])
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cover, Planet, Site, Sky, Spell, Stations};

    const DAY: f64 = 86_400.;

    fn seen(c: &Cover) -> Seen {
        Seen {
            snow: c.ice,
            depth: c.snow_depth,
            moisture: c.moisture,
            mix: c.mix,
            firm: c.firm,
            sheds: c.sheds,
        }
    }

    /// A picture that brings land to a moment shows what the land will be when it
    /// takes the weather until then, through snowfall, a thaw that melts the last of
    /// it, and rain. So nobody sees when it does. Nobody sees either how wet the soil
    /// is under snow. That counts by the share of the ground that shows. And no snow
    /// comes back that did not fall.
    #[test]
    fn a_picture_runs_ahead_of_land_as_land_follows() {
        let cold = Spell {
            cloud: 1.,
            rain: 1. / 3600.,
            showers: 0.,
            ..Spell::fair(0., -4.)
        };
        let thaw = Spell {
            rain: 0.,
            cloud: 0.2,
            ..Spell::fair(0., 6.)
        };
        let wet = Spell {
            rain: 6. / 3600.,
            ..Spell::fair(0., 9.)
        };
        // Eight minutes pass between two turns of land, as with a minute of the sky in
        // a second. Half a day, six days and one more.
        let turns = [(cold, 90), (thaw, 1080), (wet, 180)];
        let mut sky = Sky::new(Planet::earth(), Site::default(), 60. * DAY, cold);
        let mut stations = Stations::new(&sky, [0., 0.]);
        let soil = Cover {
            moisture: 0.3,
            pores: 30.,
            room: 200.,
            mix: [0., 0.2, 0.7, 0.1],
            ..Cover::default()
        };
        let pack = |kg: f64| Cover {
            ice: kg,
            snow_depth: kg / 150.,
            snow_t: 270.,
            ..soil
        };
        let land = [
            soil,
            Cover {
                firm: 1.,
                room: 0.,
                mix: [1., 0., 0., 0.],
                ..soil
            },
            pack(2.),
            pack(6.),
            pack(12.),
            pack(35.),
        ]
        .map(Cover::begins);
        let (rise, height) = ([0.3, -0.1], 0.);
        let start = Reading::start();
        let mut now = land;
        now.iter_mut().for_each(|c| {
            c.weather(&start, &stations.read().at(rise, height));
        });
        let mut worst = [0f64; 3];
        let mut bare = 0;
        for spell in turns
            .iter()
            .flat_map(|(spell, n)| std::iter::repeat_n(spell, *n))
        {
            let before = stations.read();
            for _ in 0..8 {
                sky.step(spell, 60.);
            }
            stations.catch_up(sky.past());
            let after = stations.read();
            let [a, b] = [&before, &after].map(|r| r.tracks_at(rise, height));
            let [then, today] = [&before, &after].map(|r| r.at(rise, height));
            let fell = today.rain + today.snow - then.rain - then.snow;
            for c in &mut now {
                let had = c.ice + c.liquid;
                let ahead = a.bring(&b, seen(c));
                c.weather(&then, &today);
                let more = c.ice + c.liquid - had - fell;
                assert!(more < 0.05, "{more} kg of snow from nowhere: {c:?}");
                let is = seen(c);
                let hides = |kg: f64| oxel_soil::snow::opacity(0.001 * kg);
                // Rain has darkened the very top before the soil below is wet, as in
                // `weathered.wgsl`.
                let top = 1. - (-8. * today.damp).exp();
                let shows = 1. - hides(ahead.snow.min(is.snow));
                bare += usize::from(had > 0. && c.ice + c.liquid == 0.);
                for (worst, gap) in worst.iter_mut().zip([
                    hides(ahead.snow) - hides(is.snow),
                    ahead.depth - is.depth,
                    (ahead.moisture.max(top) - is.moisture.max(top)) * shows,
                ]) {
                    *worst = worst.max(gap.abs());
                }
            }
        }
        println!("{worst:?}: cover, m of snow, wetness");
        assert!(bare >= now.len(), "the snow went {bare} times");
        assert!(
            worst[0] < 0.03 && worst[1] < 0.003 && worst[2] < 0.01,
            "{worst:?}"
        );
    }

    #[test]
    fn a_picture_lies_between_two_readings() {
        let mut sky = Sky::new(
            Planet::earth(),
            Site::default(),
            60. * DAY,
            Spell::fair(0., 5.),
        );
        let mut stations = Stations::new(&sky, [0., 400.]);
        let mut said = vec![stations.read()];
        assert!(
            !Lately {
                said: said.clone().into(),
                ..Lately::default()
            }
            .matters()
        );
        for _ in 0..3 {
            sky.step(
                &Spell {
                    cloud: 1.,
                    rain: 20. / 3600.,
                    ..Spell::fair(0., 5.)
                },
                600.,
            );
            stations.catch_up(sky.past());
            said.push(stations.read());
        }
        let clocks: Vec<_> = said.iter().map(Readings::clock).collect();
        let mut lately = Lately {
            said: said.into(),
            ..Lately::default()
        };
        assert!(lately.matters());
        for (clock, want) in [
            (clocks[0], 0.),
            (clocks[1], 1.),
            (0.5 * (clocks[1] + clocks[2]), 1.5),
            (clocks[3], 3.),
            (1e9, 3.),
        ] {
            lately.clock = clock;
            let at: f64 = lately.between().iter().map(|(i, s)| *i as f64 * s).sum();
            assert!((at - want).abs() < 1e-9, "{clock}: {at} for {want}");
        }
    }
}
