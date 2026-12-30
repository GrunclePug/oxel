//! Project physical occupancy before any spatial interpolation. A patch
//! with a bare half and an opaque half is half covered however deep the
//! second half is. Neither a coverage sample nor a morph moves material.
use crate::{
    Location,
    archive::Archive,
    atlas::{Key, Lying, Patch, local, tile},
    ground::GroundCell,
    view::Look,
};
use oxel_soil::{
    BULK_DENSITY,
    measured::{DIAMETER_M, QUARTZ_DENSITY},
};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Optics {
    pub snow: [f32; 2],
    pub material: [f32; 4],
    pub rock: [f32; 2],
    /// Share of the pores that water fills.
    pub wet: f32,
    /// How high water has to stand over the vertex of a wide square to cover a quarter
    /// of it, and to cover half of it [m], see [`Self::seen`]. Zeros where all water
    /// shows. It is the shape of the ground alone, so a picture that has not looked at
    /// the square again since the water moved shows what a new one does.
    pub banks: [f32; 2],
}

impl Optics {
    /// How much of `depth` metres of free water shows. One vertex hits a brook that is
    /// too narrow for a level and the next one does not, so it would show as puddles in
    /// steps that come and go with the distance. Its wet banks show instead, and so
    /// does wet ground for a film of rain, until the water covers the square.
    #[inline]
    pub fn seen(&self, depth: f64) -> f64 {
        /// m
        const FILM: f64 = 0.002;
        let [low, high] = self.banks.map(f64::from);
        if high == 0. || depth <= 0. {
            return depth;
        }
        depth.min(2. * (depth - FILM).max(0.)) * ((depth - low) / (high - low)).clamp(0., 1.)
    }
}

/// Horizontal optical area by loose volume share. The optical thickness
/// uses projected section per kg of the same sphere as the mineral solver.
/// exp_m1 retains the relative accuracy of optically thin films.
#[inline]
pub(crate) fn mineral(stock: [f64; 4]) -> [f64; 4] {
    const SIGMA: f64 = 1.5 / (QUARTZ_DENSITY * DIAMETER_M);
    let h = stock.map(|q| q.max(0.));
    let sum = h.iter().sum::<f64>();
    if sum <= 0. {
        return [0.; 4];
    }
    let mass = h.iter().zip(BULK_DENSITY).map(|(q, r)| q * r).sum::<f64>();
    let cover = -(-mass * SIGMA).exp_m1();
    h.map(|q| q / sum * cover)
}

/// Which cells around its own [`Look::project`] reads at a level, along each axis.
pub(crate) fn reads(l: usize) -> impl Iterator<Item = i128> + Clone {
    let half = if l == 0 { 0 } else { 1_i128 << (l - 1) };
    let (far, step) = match l {
        0 => (0, 1),
        1 | 2 => (half, 1),
        // Four in the middles of as many strips, and two far away.
        3 | 4 => (3 * (half / 4), half / 2),
        _ => (half / 2, half),
    };
    (-far..=far).step_by(step as usize)
}

/// What the ground of one fine cell adds to the look of a wider square.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Cover {
    /// Soil by kind [m].
    pub soil: [f64; 4],
    /// Rock and joints.
    pub rock: [f64; 2],
    /// Water in the snow [m].
    pub ice: f64,
    /// Share of the pores that water fills.
    pub wet: f64,
    /// Height of the ground with its snow [m].
    pub bed: f64,
}
impl Cover {
    #[inline]
    fn of(c: &GroundCell) -> Self {
        Self {
            soil: c.layer.soil,
            rock: c.substrate,
            ice: c.env.snow_swe,
            wet: c.layer.moisture,
            bed: c.env.water.bed,
        }
    }
}

#[derive(Clone, Copy)]
enum Source<'a> {
    Patch(&'a Patch),
    Dormant(&'a Archive),
    Stored,
    Terrain,
}

impl Source<'_> {
    #[inline]
    fn read(self, a: Look, c: Key) -> Cover {
        if let Self::Patch(t) = self
            && (t.active || a.weather.is_none())
        {
            return t.cover(local(c));
        }
        self.generated(a, c)
    }
    #[inline(never)]
    fn generated(self, a: Look, c: Key) -> Cover {
        if a.weather.is_some() || matches!(self, Self::Stored) {
            return Cover::of(&a.full(c));
        }
        let initial = || a.map.site.initial_with(c, a.originals);
        let raw = match self {
            Self::Dormant(r) => r
                .exact_point(local(c))
                .unwrap_or_else(|| r.point(initial(), local(c))),
            _ => initial(),
        };
        Cover::of(&raw)
    }
}
impl<'a> Look<'a> {
    #[inline]
    fn source(self, k: Key) -> Source<'a> {
        let map = self.map;
        if let Some(&i) = map.ids.get(&k) {
            Source::Patch(&map.patches[i])
        } else if map.stored(k) {
            Source::Stored
        } else if map.dormant.is_empty() {
            Source::Terrain
        } else {
            map.dormant
                .get(&k)
                .map_or(Source::Terrain, |a| Source::Dormant(a))
        }
    }
    /// What one cell adds.
    #[inline]
    pub(crate) fn cover(self, c: Key) -> Cover {
        self.source(tile(c)).read(self, c)
    }

    /// Identical horizontal footprint and registration to the snow lanes.
    /// Only the displayed mineral lanes carry optical weights. Soil stocks
    /// and every contact sample retain their physical units and phase.
    /// The vertex itself has `swe` metres of water in its snow and lies `height`
    /// metres high.
    #[cfg(test)]
    pub(crate) fn project(self, p: Location, l: usize, own: [f64; 2], center: Optics) -> Optics {
        self.project_by(p, l, own, center, |c| self.cover(c))
    }
    /// The same for someone who has a quicker way to the [`Self::cover`] of a cell.
    pub(crate) fn project_by(
        self,
        p: Location,
        l: usize,
        [swe, height]: [f64; 2],
        center: Optics,
        mut cover: impl FnMut(Key) -> Cover,
    ) -> Optics {
        // The uncovered mineral area depends on the coexistence of
        // snow and minerals at the same column. Keep the product inside
        // both the horizontal integral and the subsequent geomorph.
        let opacity = oxel_soil::snow::opacity;
        let mut snow_area = 0.;
        let mut reflected = 0.;
        if l == 0 {
            let snow = crate::coverage::point(swe);
            let material = if swe > 0. {
                let exposed = 1. - opacity(swe);
                center.material.map(|a| (a as f64 * exposed) as f32)
            } else {
                center.material
            };
            return Optics {
                snow,
                material,
                ..center
            };
        }
        let half = 1_i128 << (l - 1);
        let span = if l <= 2 { half } else { 3 * (half / 4) };
        // Up to there it touches two tiles along each axis at most.
        let first = (l <= 4).then(|| tile(p.cell.map(|x| x - span)));
        // All of the snow as of the moment until which the middle knows the
        // weather. The tiles take theirs in turns.
        let middle = self.known(tile(p.cell), None);
        let goes = |k: Key| {
            middle
                .filter(|_| k != tile(p.cell))
                .and_then(|m| self.known(k, None)?.to(&m))
        };
        let last = tile(p.cell.map(|x| x + span));
        let ways: [_; 4] = std::array::from_fn(|i| {
            let k = [first?[0] + (i % 2) as i128, first?[1] + (i / 2) as i128];
            if k[0] <= last[0] && k[1] <= last[1] {
                goes(k)
            } else {
                None
            }
        });
        let mut total = [0.; 4];
        let mut resistance = [0.; 2];
        let mut damp = 0.;
        let (mut beds, mut read) = ([0.; 16], 0);
        let mut collect = |x: i128, z: i128, weight: f64| {
            let (grade, rock, ice, wet) = if x == 0 && z == 0 {
                (
                    center.material.map(f64::from),
                    center.rock.map(f64::from),
                    swe,
                    f64::from(center.wet),
                )
            } else {
                let c = [p.cell[0] + x, p.cell[1] + z];
                let k = tile(c);
                let own;
                let way = if let Some(lo) = first {
                    &ways[((k[0] - lo[0]) + 2 * (k[1] - lo[1])) as usize]
                } else {
                    own = goes(k);
                    &own
                };
                let c = cover(c);
                let mut lies = Lying {
                    ice: c.ice,
                    wet: c.wet,
                    soil: c.soil,
                    ..Lying::default()
                };
                if let Some(goes) = way {
                    lies = goes(lies);
                }
                if l > 2 {
                    beds[read] = c.bed;
                    read += 1;
                }
                (mineral(c.soil), c.rock, lies.ice, lies.wet)
            };
            damp += weight * wet;
            let visible = if ice > 0. {
                let fraction = opacity(ice);
                snow_area += weight;
                reflected += weight * fraction;
                weight * (1. - fraction)
            } else {
                weight
            };
            for (a, g) in total.iter_mut().zip(grade) {
                *a += visible * g
            }
            for (a, r) in resistance.iter_mut().zip(rock) {
                *a += weight * r
            }
        };
        if l <= 2 {
            let wt = |k: i128| {
                if k.abs() == half {
                    0.25 / half as f64
                } else {
                    0.5 / half as f64
                }
            };
            for z in reads(l) {
                for x in reads(l) {
                    collect(x, z, wt(x) * wt(z));
                }
            }
        } else {
            let weight = if l <= 4 { 1. / 16. } else { 0.25 };
            for z in reads(l) {
                for x in reads(l) {
                    collect(x, z, weight);
                }
            }
        }
        Optics {
            snow: [snow_area as f32, reflected as f32],
            material: total.map(|q| q as f32),
            rock: resistance.map(|q| q as f32),
            wet: damp as f32,
            // The levels below have a vertex in every metre.
            banks: if l > 2 {
                banks(&beds[..read], height)
            } else {
                [0.; 2]
            },
        }
    }
}
/// See [`Optics::banks`]. The places lie in rows around the vertex, so the first and the
/// last lie across from each other. The mean of two such has no slope in it: a brook that
/// runs down a hill has banks on both sides, and the shore of a lake has none.
fn banks(beds: &[f64], height: f64) -> [f32; 2] {
    let mut pairs = [0.; 8];
    let pairs = &mut pairs[..beds.len() / 2];
    for (k, over) in pairs.iter_mut().enumerate() {
        *over = 0.5 * (beds[k] + beds[beds.len() - 1 - k]) - height;
    }
    pairs.sort_unstable_by(f64::total_cmp);
    let (quarter, half) = if pairs.len() > 2 {
        (pairs[1], pairs[3])
    } else {
        (pairs[0], pairs[1])
    };
    let half = half.max(1e-6);
    [quarter.min(half - 0.02) as f32, half as f32]
}
#[cfg(test)]
mod tests {
    use super::Cover;
    use crate::divide::Scenario;
    use crate::{
        archive::Archive,
        atlas::{Patch, SIDE, tile},
        view::Look,
    };
    #[test]
    fn mineral_columns_match_fine_expansion_and_archived_support() {
        let w = crate::divide::open(Scenario::ProvingGround, 42);
        let site = w.bed.map.site.clone();
        let k = [16, 3];
        let mut a = crate::atlas::Atlas::new(site.clone());
        let mut t = Patch::new(k, &site, 0);
        for (j, c) in t.data.iter_mut().enumerate() {
            c.layer.soil = std::array::from_fn(|i| 0.007 * ((j * 13 + i * 17) % 23) as f64);
            c.sync();
        }
        // A look keeps how the soil was packed before the kinds of it moved, a solver
        // packs it anew. A bank hides water over two centimetres.
        const NEAR: f64 = 1e-3;
        for (rev, l) in [0, 1, 2, 3, 1, 2, 0, 3].into_iter().enumerate() {
            t.adapt(l);
            for (j, c) in t.data.iter_mut().enumerate() {
                c.layer.soil[j % 4] *= 0.2;
                c.layer.soil[(j + 1) % 4] += 0.013;
                c.layer.soil[(j + 2) % 4] = 0.;
                c.layer.moisture = 0.9 * c.layer.moisture + 0.01 * (j % 9) as f64;
                c.sync();
            }
            t.touch(rev as u64 + 1);
            for i in 0..256 {
                let c = t.fine(i);
                let got = t.cover(i);
                let is = Cover::of(&c);
                assert_eq!(got, Cover { bed: got.bed, ..is }, "l={l} i={i}");
                assert!(
                    (got.bed - is.bed).abs() < if l == 0 { 1e-12 } else { NEAR },
                    "l={l} i={i}: {} and {}",
                    got.bed,
                    is.bed
                );
            }
        }
        let saved = Archive::encode(&mut t, &site, 100, 0.).unwrap();
        a.dormant.insert(k, saved);
        let look = Look {
            originals: None,
            map: &a,
            weather: None,
        };
        for i in 0..256 {
            let c = t.fine(i);
            let got = look.source(k).read(look, t.point(i).cell);
            assert_eq!(
                got,
                Cover {
                    bed: got.bed,
                    ..Cover::of(&c)
                }
            );
            assert!((got.bed - c.env.water.bed).abs() < NEAR);
        }
    }

    /// Far away one vertex hits a brook of three cells and the next one does not. So
    /// it shows wet ground there and no puddles. A lake stays what it is.
    #[test]
    fn a_brook_far_away_is_no_row_of_puddles() {
        let site = crate::site::Site::new(std::sync::Arc::new(|_: [f64; 2]| crate::Column {
            soil: [0.1, 0.2, 0.2, 0.],
            ..Default::default()
        }));
        let mut a = crate::atlas::Atlas::new(site.clone());
        for k in (0..49).map(|k| [10 + k % 7, 10 + k / 7]) {
            let mut t = Patch::new(k, &site, 0);
            for (i, c) in t.data.iter_mut().enumerate() {
                let x = k[0] * SIDE as i128 + (i % SIDE) as i128;
                let wet = (206..=208).contains(&x) || x >= 230;
                c.layer.moisture = if wet { 1. } else { 0.1 };
                c.layer.bed -= if wet { 0.4 } else { 0. };
                c.sync();
            }
            a.ids.insert(k, a.patches.len());
            a.patches.push(t);
        }
        let look = Look {
            originals: None,
            map: &a,
            weather: None,
        };
        let of = |x: i128, level: usize| {
            let own = look.source(tile([x, 200])).read(look, [x, 200]);
            let centre = super::Optics {
                wet: own.wet as f32,
                ..Default::default()
            };
            look.project(
                crate::Location::at_cell(x, 200),
                level,
                [0., own.bed],
                centre,
            )
        };
        for level in 0..=5 {
            let [brook, lake, shore, dry] = [207, 246, 230, 190].map(|x| of(x, level));
            assert_eq!(
                brook.seen(0.3),
                if level > 3 { 0. } else { 0.3 },
                "a brook at level {level}: {brook:?}"
            );
            assert_eq!(
                [lake, shore].map(|o| o.seen(0.3)),
                [0.3; 2],
                "water at level {level}: {lake:?} {shore:?}"
            );
            // A film of rain is wet ground there, and nowhere a puddle.
            assert_eq!(
                [brook, lake, shore, dry].map(|o| o.seen(0.001)),
                [if level > 2 { 0. } else { 0.001 }; 4],
                "a film at level {level}"
            );
            assert!(
                (lake.wet - 1.).abs() < 1e-6
                    && (dry.wet - 0.1).abs() < 1e-6
                    && (0.1..=1.).contains(&brook.wet)
            );
        }
        // It wets a vertex that misses it, too.
        assert!(of(202, 4).wet > 0.2);
        // Nobody looks again while only water moves, and a flood must show.
        let brook = of(207, 4);
        assert_eq!(
            [0.1, 0.25, 0.6].map(|depth| brook.seen(depth)),
            [0., 0., 0.6]
        );
    }

    /// A brook that runs down a hill has lower ground in front of it, which is dry.
    #[test]
    fn only_banks_beside_the_water_hide_it() {
        let places = [-3., -1., 1., 3.];
        let around = |bed: &dyn Fn(f64, f64) -> f64| {
            let beds: Vec<_> = places
                .iter()
                .flat_map(|&z| places.map(|x| bed(x, z)))
                .collect();
            super::Optics {
                banks: super::banks(&beds, bed(0., 0.)),
                ..Default::default()
            }
        };
        let hill = around(&|x, z| 0.3 * x + if z == 0. { 0. } else { 0.4 });
        let beach = around(&|x, _| 0.3 * x);
        assert_eq!(
            [hill.seen(0.3), hill.seen(0.5), beach.seen(0.05)],
            [0., 0.5, 0.05],
            "{hill:?} {beach:?}"
        );
    }
}
