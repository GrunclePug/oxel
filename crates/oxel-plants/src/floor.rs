//! What covers the ground between trees: one rule for any place and any detail, from a
//! footprint to a square kilometre. Near by [`lay`] puts single plants, leaves and stones where
//! the rule says so, and far away its mean colour is all that is left of them.
//!
//! The numbers are those of boreonemoral woods: mosses hide 40 to 85 % of the ground, dwarf
//! shrubs and herbs 15 to 45 %, litter most of the rest, and bare soil less than 5 % (Kuusipalo
//! 1985, Esseen et al. 1997, Hedwall et al. 2013, Tonteri et al. 2016). Below dense spruce there
//! are hardly any but needles, grass wants light, ferns and moss want water.
pub mod bracken;
mod lay;
mod meadow;
mod model;
mod noise;
#[cfg(test)]
mod tests;

pub use lay::{Lay, Plant, SIDE, Tile, lay, tile_corner, tile_of};
pub use model::{Cut, Kind, Look, Models, Stands, VERTEX};

use crate::{grove::Cover, math::*, species::Tree};
use noise::Field;
use oxel_ground::{Column, Location};

/// What the ground is like at a place, without what grows on it.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    /// Elevation of the soil, m.
    pub height: f64,
    /// Depth of gravel, sand, dirt and mud, m.
    pub soil: [f64; 4],
    pub moisture: f64,
    /// How far it lies above the water near by, m. Infinite where there is none.
    pub above: f64,
    /// Rise over run. [`lay`] finds it by itself.
    pub slope: f64,
    /// Share under asphalt.
    pub paved: f64,
    /// How much of it feet and wheels wore down long ago, 0 to 1.
    pub trodden: f64,
    /// Shares under green grass, dry grass, moss and litter, where the land knows them by its
    /// climate. Without them they follow from the rest.
    pub grown: Option<[f64; 4]>,
    /// Mean temperature of the year, °C.
    pub warm: f64,
    /// 1 where the last high water of a sea left its line, and 0 on dry land.
    pub strand: f64,
    /// How high it lies over the line of the last storm, near a sea, m.
    pub storm: Option<f64>,
}
impl Site {
    pub fn of(land: &Column, warm: f64) -> Self {
        Self {
            height: land.height,
            soil: land.soil,
            moisture: land.moisture,
            above: land
                .water_level
                .map_or(f64::INFINITY, |level| land.height - level),
            slope: 0.,
            paved: land.asphalt,
            trodden: 0.,
            grown: None,
            warm,
            strand: high_water(land.strand),
            storm: None,
        }
    }
}
/// How near the line of the last high water is, from how far waves come up, as
/// [`Column::strand`] has it. That falls off within a metre above the line, but takes 20 m of
/// flat sand to the next wave below it, where the ebb leaves little.
fn high_water(waves: f64) -> f64 {
    if waves <= 1. {
        waves.max(0.)
    } else {
        (2. - waves).max(0.).powi(12)
    }
}

/// What trees keep from the ground below them, and drop on it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crowns {
    /// Share of the sky behind them, 0 to 1.
    pub shade: f64,
    /// How much of that is spruce, pine, birch with hazel, and oak.
    pub kinds: [f64; 4],
}
/// Which of the four a species counts as, and how much of the light its crown stops.
fn kind_of(tree: &Tree) -> Option<(usize, f64)> {
    if tree.dead > 0. {
        return None;
    }
    match tree.kind.shape {
        "spruce" => Some((0, 0.85)),
        "pine" => Some((1, 0.50)),
        "birch" => Some((2, 0.55)),
        "hazel" => Some((2, 0.75)),
        "oak" => Some((3, 0.75)),
        _ => None,
    }
}
/// Accumulates mean stand crown shade across layers without heap allocation.
#[derive(Clone, Copy, Debug, Default)]
pub struct CanopySum {
    kinds: [f64; 4],
}
impl CanopySum {
    pub fn add_layer(
        &mut self,
        mix: &[(&'static crate::species::Species, f64)],
        stems: f64,
        years: f64,
        open: f64,
        dead: f64,
    ) {
        let all: f64 = mix.iter().map(|(_, share)| *share).sum();
        for &(species, share) in mix {
            let tree = Tree::lit(species, years, open);
            if let Some((kind, stops)) = kind_of(&tree) {
                // As far as the shade of one reaches.
                let reach = 0.5 * tree.crown_width();
                let on_a_square_metre = stems * 1e-4 * (1. - dead) * share / all;
                self.kinds[kind] += stops * PI * reach * reach * 1.1 * on_a_square_metre;
            }
        }
    }
    pub fn finish(self) -> Crowns {
        Crowns::shared(1. - (-self.kinds.iter().sum::<f64>()).exp(), self.kinds)
    }
}
impl Crowns {
    /// Of trees that stand so many metres away.
    pub fn over<'a>(trees: impl Iterator<Item = (&'a Tree, f64)>) -> Self {
        let mut open = 1.;
        let mut kinds = [0.; 4];
        for (tree, far) in trees {
            let Some((kind, stops)) = kind_of(tree) else {
                continue;
            };
            let reach = 0.5 * tree.crown_width();
            // The sun stands low, so their shade reaches past them, and so do their leaves.
            let here = 1. - smooth(0.55 * reach, 1.5 * reach, far);
            open *= 1. - stops * here;
            kinds[kind] += stops * here;
        }
        Self::shared(1. - open, kinds)
    }
    /// The mean of a stand, for a place that no single tree is asked about.
    pub fn of(stand: &Cover) -> Self {
        let mut sum = CanopySum::default();
        for layer in &stand.layers {
            sum.add_layer(&layer.mix, layer.stems, layer.years, layer.open, layer.dead);
        }
        sum.finish()
    }
    fn shared(shade: f64, kinds: [f64; 4]) -> Self {
        let all: f64 = kinds.iter().sum();
        Self {
            shade,
            kinds: kinds.map(|k| if all > 0. { k / all } else { 0. }),
        }
    }
}

/// What covers a place. Shares of its area, each from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Floor {
    /// The layer on the soil. What they leave is bare.
    pub green: f64,
    pub dry: f64,
    pub moss: f64,
    pub needles: f64,
    pub leaves: f64,
    /// Share of oak among those leaves.
    pub oak: f64,
    /// Above that, and over each other.
    pub fern: f64,
    pub bilberry: f64,
    pub heather: f64,
    pub sorrel: f64,
    pub celandine: f64,
    pub dandelion: f64,
    pub nettle: f64,
    /// So many on a square metre: young spruce, birch and oak.
    pub seedlings: [f64; 3],
    pub stones: f64,
    pub branches: f64,
    pub logs: f64,
    pub stumps: f64,
    pub cones: f64,
    pub bark: f64,
    /// Weed that the sea left, and stems of wood on a square metre.
    pub wrack: f64,
    pub drift: f64,
    /// Marram, the first grass above a beach.
    pub marram: f64,
}

/// Seconds of the year do not count yet. Green trees mean summer, and bare ones winter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Season {
    Summer,
    Winter,
}

pub(crate) fn smooth(low: f64, high: f64, v: f64) -> f64 {
    let t = ((v - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// How much of each kind a year of this mean temperature leaves, from 0 to 1.
///
/// Counted by `tools/plants/floor_warmth.py`: the share of all squares of 0.09° in Europe with
/// records of plants (of mosses for moss) that have some of the kind (GBIF 2026), by the mean
/// temperature there (WorldClim 2, Fick and Hijmans 2017), over the largest such share. Grasses
/// and ferns have kinds for any warmth.
struct Warmth {
    bilberry: f64,
    heather: f64,
    sorrel: f64,
    /// Feather mosses, *Hylocomium* and *Pleurozium*.
    moss: f64,
    celandine: f64,
    nettle: f64,
}
impl Warmth {
    fn new(warm: f64) -> Self {
        let below = |all: f64, none: f64| 1. - smooth(all, none, warm);
        Self {
            bilberry: below(5.5, 14.5),
            heather: below(6.5, 20.),
            sorrel: below(7., 15.5) * smooth(-4., 3., warm),
            moss: below(5., 16.5),
            celandine: below(9., 20.) * smooth(1., 9., warm),
            nettle: below(11., 19.) * smooth(-6., 4., warm),
        }
    }
}

/// Minimum and full gravel share (`soil[0]`) for loose surface stones. Excludes
/// sand (0.3%) and mud (4%) while picking up stony dry dirt (6%) and gravel beds.
pub(super) const STONE_GRAVEL_MIN: f64 = 0.045;
const STONE_GRAVEL_FULL: f64 = 0.09;
/// Oversize (32–125 mm) surface stones per m² on an untrodden gravel bar or shoulder
/// (Bertin et al. 2017 Table 1, DOI 10.1002/2016WR020205; Custer County Gravel Surfacing
/// Guidelines 2017 Table 23).
const GRAVEL_STONES_M2: f64 = 9.5;
/// Share of oversize stones left inside heavily trodden wheel tracks.
const WHEEL_TRACK_KEEP: f64 = 0.16;
/// Extra clustering where wheels sweep loose stones into a shoulder windrow.
const SHOULDER_WINDROW: f64 = 0.70;
/// Asphalt stays clean past this paved share; a few stray stones may sit on the lip.
const ASPHALT_LIP: f64 = 0.45;
/// Gravel-share band over which single loose stones feather along irregular border fingers.
const STONE_FRINGE_MIN: f64 = 0.042;
const STONE_FRINGE_FULL: f64 = 0.085;
const STONE_FRINGE_TAPER: f64 = 0.45;
const STONE_FRINGE_MAX: f64 = 0.55;
const STONE_FRINGE_REACH: f64 = 0.024;

/// What a place offers to plants, each from 0 to 1.
struct Chances {
    /// Whether anything stays where it lies, also on bare land.
    lies: f64,
    /// Whether anything finds a hold.
    holds: f64,
    gravel: f64,
    /// Gravel and sand.
    coarse: f64,
    wet: f64,
    rich: f64,
    glade: f64,
    /// Under spruce that closes over it.
    dark: f64,
    grows: f64,
}
impl Chances {
    fn new(at: Location, site: &Site, crowns: &Crowns, detail: f64) -> Self {
        let depth: f64 = site.soil.iter().sum();
        let part = |k: usize| site.soil[k] / depth.max(1e-6);
        // Nothing takes root on rock, on roads, under water and where the waves of a lake wash.
        let lies = smooth(0.01, 0.08, depth)
            * (1. - site.paved).clamp(0., 1.)
            * smooth(0.0, 0.25, site.above)
            * (1. - smooth(0.7, 1.1, site.slope));
        // No herb stands alone where the land has nothing at all, as on a beach.
        let holds = lies * site.grown.map_or(1., |g| smooth(0.05, 0.6, g.iter().sum()));
        let gravel = part(0);
        let coarse = gravel + part(1);
        // From a dry ridge to a wet hollow. Loam holds water that runs out of sand.
        let wet = smooth(0.12, 0.62, site.moisture - 0.10 * coarse + 0.05)
            .max(0.9 * (1. - smooth(0.25, 1.6, site.above)));
        let wet = (wet + 0.13 * Field::new(at, 11., 1, detail).value()).clamp(0., 1.);
        let rich = (1. - coarse) * smooth(0.02, 0.25, depth);
        Self {
            lies,
            holds,
            gravel,
            coarse,
            wet,
            rich,
            glade: smooth(0.35, 0.95, 1. - crowns.shade),
            dark: smooth(0.62, 0.9, crowns.shade) * crowns.kinds[0],
            grows: holds
                * (1. - 0.95 * site.trodden)
                * (1. - 0.55 * gravel)
                * mix(0.35, 1., rich.max(wet)),
        }
    }
    /// Beyond the turf only stones need to be placed. Their number does not depend on
    /// which plants would have grown beside them.
    fn stones(&self, at: Location, site: &Site, detail: f64, covered: f64) -> f64 {
        let depth: f64 = site.soil.iter().sum();
        let clear = (1. - smooth(0., ASPHALT_LIP, site.paved))
            * smooth(0., 0.15, site.above)
            * smooth(0.005, 0.02, depth);
        let mut gravel = self.gravel;
        if gravel > STONE_FRINGE_MIN && gravel < STONE_FRINGE_MAX && covered < 0.85 {
            // Feather isolated single stones out along irregular fingers at the gravel border.
            let fringe = Field::new(at, 1.9, 19, detail).value();
            let band = smooth(STONE_FRINGE_MIN, STONE_FRINGE_FULL, self.gravel)
                * (1. - smooth(STONE_FRINGE_TAPER, STONE_FRINGE_MAX, self.gravel));
            gravel += STONE_FRINGE_REACH * fringe * band;
        }
        let stony = smooth(STONE_GRAVEL_MIN, STONE_GRAVEL_FULL, gravel);
        let gravel_stones = if stony > 0. && clear > 0. {
            let patch = Field::new(at, 4.7, 14, detail).value();
            let cluster = mix(0.65, 1.45, smooth(-0.6, 0.7, patch));
            let track = mix(1., WHEEL_TRACK_KEEP, smooth(0.15, 0.9, site.trodden));
            let windrow = 1. + SHOULDER_WINDROW * (4. * site.trodden * (1. - site.trodden));
            GRAVEL_STONES_M2 * stony * gravel.max(0.).powf(0.65) * cluster * track * windrow * clear
        } else {
            0.
        };
        if self.holds <= 0. {
            return gravel_stones;
        }
        let woodland = self.holds
            * (0.05 + 0.10 * Field::new(at, 7.3, 14, detail).share(0.25))
            * (1. - 0.5 * site.trodden);
        woodland + gravel_stones * (1. - 0.85 * covered)
    }
    /// What the sea leaves on its beach, and the first grass above it.
    fn shore(
        &self,
        at: Location,
        site: &Site,
        crowns: &Crowns,
        grass: f64,
        other: f64,
        detail: f64,
    ) -> (Floor, f64) {
        let lies = self.lies * (1. - site.trodden);
        let sandy = smooth(0.5, 0.9, self.coarse * (1. - self.gravel));
        let warm = smooth(0., 7., site.warm);
        let open = 1. - crowns.shade;
        let turf = grass + other;
        let low_coast = |up| 1. - smooth(5., 10., up);
        let sparse = 0.2;
        // On coastal sand dunes from the planet (`grown` present, low coastal elevation, dry sand,
        // no strand), marram replaces ordinary grass tufts (Huiskes 1979).
        let dune = if site.grown.is_some() && site.storm.is_none() && site.strand <= 0. {
            let bare = 1. - smooth(0., sparse, other);
            lies * sandy * open * warm * low_coast(site.height) * bare
        } else {
            0.
        };
        let above = site
            .storm
            .map_or(0., |up| smooth(0.03, 0.35, up) * low_coast(up));
        // It holds the sand that the wind blows together behind the line of storms, in tufts with
        // bare sand between them, and other grass follows once that lies still (Huiskes 1979).
        let marram = lies * sparse * above * sandy * open * (1. - smooth(sparse, 0.7, turf)) * warm;
        let marram = Field::new(at, 3.3, 16, detail).share(marram) + dune * grass;
        (
            Floor {
                wrack: lies * Field::new(at, 2.9, 15, detail).share(0.8 * site.strand),
                drift: lies * 0.16 * site.strand,
                marram: marram.min(1.),
                ..Floor::default()
            },
            dune,
        )
    }
    /// Shares under green grass, dry grass, moss and litter.
    fn turf(
        &self,
        at: Location,
        site: &Site,
        crowns: &Crowns,
        season: Season,
        detail: f64,
    ) -> [f64; 4] {
        let field = |size, salt| Field::new(at, size, salt, detail);
        if let Some([green, dry, moss, litter]) = site.grown {
            // The same patches, with the means of the land. Grass takes the place of moss where it is
            // too warm for that.
            let cold = moss * mix(0.12, 1., Warmth::new(site.warm).moss);
            let (green, moss) = (green + moss - cold, cold);
            let part = |some: f64, all: f64| if all > 1e-6 { some / all } else { 0. };
            let bare = 1. - green - dry;
            let grass = field(3.1, 2).share(green + dry);
            let straw = grass * field(5.3, 3).share(part(dry, green + dry));
            let moss_here = (1. - grass) * field(1.9, 4).share(part(moss, bare));
            let left = 1. - grass - moss_here;
            let litter = left * field(1.3, 5).share(part(litter, bare - moss));
            return [grass - straw, straw, moss_here, litter];
        }
        let [_, pine, birch, oak] = crowns.kinds;
        // The first snow lays most of it flat, and what still stands does so in groups.
        let stands = match season {
            Season::Summer => 1.,
            Season::Winter => 0.4,
        };
        // Below spruce that closes over it only needles lie.
        let grass = field(3.1, 2).share(
            stands
                * self.grows
                * mix(0.10 + 0.18 * birch + 0.12 * pine, 0.86, self.glade)
                * (1. - 0.9 * self.dark)
                * (1. - 0.35 * crowns.shade * self.wet),
        );
        // Straw of last year and what the sun has dried, most of it on sand.
        let straw = match season {
            Season::Summer => mix(0.14, 0.62, self.coarse * (1. - self.wet)),
            Season::Winter => 0.85,
        };
        let dry = grass * field(5.3, 3).share(straw);
        let left = 1. - grass;
        let shade_or_wet = (0.45 + 0.55 * crowns.shade.max(self.wet)).min(1.);
        let moss = left
            * field(1.9, 4).share(
                self.grows
                    * shade_or_wet
                    * mix(0.80, 0.95, self.wet)
                    * mix(0.12, 1., Warmth::new(site.warm).moss)
                    * mix(1., 0.75, birch + oak)
                    * (1. - 0.70 * self.dark)
                    * mix(1., 0.45, self.coarse * (1. - crowns.shade)),
            );
        // What fell off the trees covers what is left below them.
        let litter = (left - moss)
            * self.holds
            * (1. - 0.6 * site.trodden)
            * smooth(0.02, 0.35, crowns.shade)
            * field(1.3, 5).share(0.93);
        [grass - dry, dry, moss, litter]
    }
}

/// Only the layer on the soil: shares under green grass, dry grass, moss and litter, as
/// [`cover`] has them. For ground that takes their colour.
pub fn turf(at: Location, site: &Site, crowns: &Crowns, season: Season, detail: f64) -> [f64; 4] {
    let chances = Chances::new(at, site, crowns, detail);
    if chances.holds <= 0. {
        return [0.; 4];
    }
    chances.turf(at, site, crowns, season, detail)
}

/// Only loose stones, matching [`cover`] on outer LOD tiles without computing other plants.
pub(super) fn stones(
    at: Location,
    site: &Site,
    crowns: &Crowns,
    season: Season,
    detail: f64,
) -> f64 {
    let chances = Chances::new(at, site, crowns, detail);
    let covered = if chances.holds <= 0. || chances.gravel <= STONE_FRINGE_MIN {
        0.
    } else {
        let [green, dry, moss, litter] = chances.turf(at, site, crowns, season, detail);
        let (_, dune) = chances.shore(at, site, crowns, green + dry, moss + litter, detail);
        ((green + dry) * (1. - dune) + moss + litter).clamp(0., 1.)
    };
    chances.stones(at, site, detail, covered)
}

/// What covers the ground at a place, or on average over `detail` metres around it.
///
/// Every share has a mean that follows from the site. Around that it comes in patches, whose
/// noise is left out as far as it is finer than `detail`, so the mean stays what it is.
pub fn cover(at: Location, site: &Site, crowns: &Crowns, season: Season, detail: f64) -> Floor {
    let chances = Chances::new(at, site, crowns, detail);
    let Chances {
        lies: _,
        holds,
        gravel,
        coarse,
        wet,
        rich,
        glade,
        dark,
        grows,
    } = chances;
    if holds <= 0. {
        return Floor {
            stones: chances.stones(at, site, detail, 0.),
            ..chances.shore(at, site, crowns, 0., 0., detail).0
        };
    }
    let field = |size, salt| Field::new(at, size, salt, detail);
    let light = 1. - crowns.shade;
    let [spruce, pine, birch, oak] = crowns.kinds;
    let conifers = spruce + pine;
    let worn = site.trodden;
    // Herbs die back to the ground in autumn, and only some leaves of ferns stay.
    let [herbs, fronds] = match season {
        Season::Summer => [1., 1.],
        Season::Winter => [0., 0.15],
    };
    let [green, dry, moss, litter] = chances.turf(at, site, crowns, season, detail);
    let (shore, dune) = chances.shore(at, site, crowns, green + dry, moss + litter, detail);
    let (green, dry) = (green * (1. - dune), dry * (1. - dune));
    let pointed = field(2.3, 6).share(conifers.clamp(0.02, 0.98));

    let field_layer = grows * (1. - 0.85 * dark);
    let warmth = Warmth::new(site.warm);
    let half_shade = smooth(0.08, 0.35, crowns.shade);
    Floor {
        green,
        dry,
        moss,
        needles: litter * pointed,
        leaves: litter * (1. - pointed),
        oak: if birch + oak > 0. {
            oak / (birch + oak)
        } else {
            0.
        },
        fern: field(4.7, 7).share(
            field_layer
                * half_shade
                * mix(0.06, 0.40, smooth(0.25, 0.8, wet))
                * mix(0.5, 1., rich)
                * fronds,
        ),
        bilberry: field(5.9, 8).share(
            field_layer
                * half_shade
                * mix(0.10, 0.34, conifers)
                * (1. - smooth(0.55, 0.95, wet))
                * warmth.bilberry,
        ),
        heather: field(4.1, 9).share(
            holds
                * (1. - worn)
                * mix(0.02, 0.34, coarse)
                * (1. - smooth(0.2, 0.55, wet))
                * smooth(0.25, 0.7, light)
                * (0.15 + 0.85 * pine)
                * (1. - 0.7 * gravel)
                * warmth.heather,
        ),
        sorrel: field(2.7, 10)
            .share(field_layer * half_shade * rich * mix(0.17, 0.08, wet) * herbs * warmth.sorrel),
        celandine: field(3.7, 11).share(
            field_layer
                * rich
                * smooth(0.35, 0.75, wet)
                * mix(0.03, 0.2, birch + oak)
                * herbs
                * warmth.celandine,
        ),
        dandelion: field(2.2, 12).share(field_layer * rich * glade * 0.045 * herbs),
        nettle: field(6.1, 13).share(
            field_layer
                * rich
                * smooth(0.3, 0.7, wet)
                * 0.05
                * (1. - 0.6 * conifers)
                * herbs
                * warmth.nettle,
        ),
        seedlings: {
            let gaps = holds * (1. - worn) * (4. * light * crowns.shade).min(1.);
            [
                0.10 * gaps * (0.2 + spruce),
                0.07 * gaps * (0.2 + birch),
                0.05 * gaps * (0.1 + oak),
            ]
        },
        stones: chances.stones(
            at,
            site,
            detail,
            (green + dry + moss + litter).clamp(0., 1.),
        ),
        branches: holds * (1. - worn) * 0.22 * smooth(0.05, 0.5, crowns.shade),
        // 40 to 90 m³ lie on a hectare of old forest and 6 m³ in a managed one (Siitonen 2001,
        // Fridman and Walheim 2000). One of these holds 0.4 m³.
        logs: holds * (1. - worn) * 0.0035 * smooth(0.2, 0.6, crowns.shade),
        stumps: holds * (1. - worn) * 0.006 * smooth(0.1, 0.5, crowns.shade),
        cones: holds * 1.3 * crowns.shade * (0.9 * spruce + 0.4 * pine),
        bark: holds * 0.10 * crowns.shade * (0.3 + pine),
        ..shore
    }
}

impl Floor {
    /// Shares of the ground under green grass, dry grass, moss and litter.
    pub fn turf(&self) -> [f64; 4] {
        [self.green, self.dry, self.moss, self.needles + self.leaves]
    }
    /// The share of the ground that something hides from above, and the mean colour of that,
    /// linear: what is left of all this for an eye far away.
    pub fn colour(&self, models: &Models) -> (f64, [f64; 3]) {
        let mut seen = 1.;
        let mut sum = [0.; 3];
        let mut lay = |share: f64, kind: Kind| {
            let hides = seen * share.clamp(0., 1.);
            seen -= hides;
            let colour = models.look(kind).colour;
            (0..3).for_each(|k| sum[k] += hides * f64::from(colour[k]));
        };
        // From the top down.
        for (share, kind) in [
            (self.fern, Kind::Fern),
            (self.marram, Kind::Marram),
            (self.wrack, Kind::Wrack),
            (self.nettle, Kind::Nettle),
            (self.bilberry, Kind::Bilberry),
            (self.heather, Kind::Heather),
            (self.celandine, Kind::Celandine),
            (self.sorrel, Kind::Sorrel),
            (self.dandelion, Kind::Dandelion),
        ] {
            lay(share, kind);
        }
        let under = seen;
        let rest = [
            (self.green, Kind::GrassTall),
            (self.dry, Kind::GrassDry),
            (self.moss, Kind::MossA),
            (self.needles, Kind::Needles),
            (self.leaves * (1. - self.oak), Kind::LitterBirch),
            (self.leaves * self.oak, Kind::LitterOak),
        ];
        // These lie beside each other.
        for (share, kind) in rest {
            let colour = models.look(kind).colour;
            (0..3).for_each(|k| sum[k] += under * share * f64::from(colour[k]));
        }
        let hides = 1. - under * (1. - rest.iter().map(|r| r.0).sum::<f64>().min(1.));
        (hides, sum.map(|v| v / hides.max(1e-9)))
    }
}
