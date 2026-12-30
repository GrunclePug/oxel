//! Which grass or fern takes a place in a patch. Keep the count and
//! randomness of each layer independent of how many species it offers.
use super::{Kind, Season, Site, smooth};
use Kind::*;

pub(super) const HIGH: &[Kind] = &[
    GrassTall, HairGrass, Timothy, Cocksfoot, Sedge, Rush, Cattail, Reed, Cogon,
];
pub(super) const LOW: &[Kind] = &[
    GrassShort,
    MeadowGrass,
    Bent,
    Fescue,
    Plantain,
    Yarrow,
    Sedge,
];
pub(super) const DRY: &[Kind] = &[GrassDry, Fescue, Bent, Cocksfoot, Cogon, Yarrow];
pub(super) const FERNS: &[Kind] = &[Fern, FernSmall, Bracken, OstrichFern, SwordFern];

impl Kind {
    /// A tuft built from opaque strips, including herbs and grass stems.
    pub fn blades(self) -> bool {
        matches!(
            self,
            GrassTall
                | GrassShort
                | GrassDry
                | Marram
                | Fescue
                | Bent
                | MeadowGrass
                | HairGrass
                | Cocksfoot
                | Timothy
                | Sedge
                | Rush
                | Reed
                | Cattail
                | Cogon
                | Plantain
                | Yarrow
        )
    }

    pub fn fern(self) -> bool {
        matches!(self, Fern | FernSmall | Bracken | OstrichFern | SwordFern)
    }
}

pub(super) fn choose(
    kinds: &[Kind],
    site: &Site,
    season: Season,
    shade: f64,
    patch: f64,
    dice: f64,
) -> Kind {
    // Short-range variation softens the edge of a colony. Keep a few
    // individual neighbours of another kind among the dominant grass.
    let share = 0.5 + 0.29 * patch + 0.57 * (dice - 0.5);
    let hot = dice < smooth(15., 23., site.warm);
    let bank = site.above < 0.78 && site.storm.is_none() && site.strand < 0.05;
    let wet = site.moisture > 0.57 || bank;
    let flowers = season == Season::Summer && shade < 0.45;
    let kind = match kinds[0] {
        GrassTall => match () {
            () if bank && site.above < 0.40 && site.warm > 2. && share < 0.52 => Cattail,
            () if bank && site.warm > 2. && share < 0.85 => Reed,
            () if wet && share > 0.65 => Rush,
            () if wet && share < 0.36 => Sedge,
            () if hot && !wet => Cogon,
            () if wet || shade > 0.6 => HairGrass,
            () if share < 0.35 => Timothy,
            () if share < 0.7 => Cocksfoot,
            _ => GrassTall,
        },
        GrassShort => match () {
            () if wet && share < 0.4 => Sedge,
            () if flowers && dice > 0.95 => Plantain,
            () if flowers && !wet && dice < 0.04 => Yarrow,
            () if share > 0.75 => Bent,
            () if share < 0.20 => Fescue,
            () if share < 0.55 => MeadowGrass,
            _ => GrassShort,
        },
        GrassDry => match () {
            () if hot && !wet => Cogon,
            () if flowers && dice > 0.94 => Yarrow,
            () if season == Season::Winter || share > 0.60 => GrassDry,
            () if share < 0.24 => Fescue,
            () if share < 0.43 => Cocksfoot,
            _ => Bent,
        },
        Fern => match () {
            () if hot => SwordFern,
            () if wet && shade > 0.3 && share < 0.72 => OstrichFern,
            () if shade < 0.55 && share < 0.65 => Bracken,
            () if share > 0.7 => FernSmall,
            _ => Fern,
        },
        _ => kinds[(dice * kinds.len() as f64) as usize],
    };
    debug_assert!(kinds.contains(&kind));
    kind
}
