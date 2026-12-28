//! Who lives here. Keep the choice of homes separate from the behaviour
//! of the occupants so a moving animal can carry the same voice.
use super::{Caller, Kind, Location, draw};
use crate::sound::banks::Banks;
use glam::DVec3;
use oxel_plants::{
    grove::{Lush, SIDE, Stem, Tile, tile_of},
    woods::Seen,
};

#[derive(PartialEq, Eq, Clone, Copy)]
enum Region {
    Lake,
    Divide,
    Both,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum Home {
    Thicket,
    Canopy,
    High,
    Bank,
    Grass,
}

#[derive(Clone, Copy)]
pub(super) enum Hours {
    Early,
    Day,
    Occasional,
    Night,
    Pool,
    Meadow,
    Evening,
}

pub(super) struct Rule {
    region: Region,
    pub kind: Kind,
    pub home: Home,
    pub hours: Hours,
    chance: f64,
    pub period: f64,
    pub level: f32,
}

const fn rule(
    region: Region,
    kind: Kind,
    home: Home,
    hours: Hours,
    chance: f64,
    period: f64,
    level: f32,
) -> Rule {
    Rule {
        region,
        kind,
        home,
        hours,
        chance,
        period,
        level,
    }
}

use Home::*;
use Hours::*;
use Kind::*;
use Region::*;

// Chance per suitable 36 m stand or 4.5 m ground patch, seconds
// between phrases during a bout, and pressure at the source.
// Densities and levels are mix choices. For phrase spacing see the
// start times in recordings/calls/pack.py, including the quacks,
// cricket chirps and the two parts of the tawny owl's hoot.
#[rustfmt::skip]
pub(super) static RULES: &[Rule] = &[
    // Thrushes and robins start in twilight. Tits join as the light rises.
    // https://members.rspb.org.uk/the-secrets-of-the-dawn-chorus/
    // https://www.allaboutbirds.org/guide/European_Robin/sounds
    rule(Lake,   Blackbird,     Canopy,  Early,      0.64,  8.4, 0.53),
    rule(Lake,   Robin,         Thicket, Early,      0.63,  7.5, 0.40),
    rule(Lake,   GreatTit,      Canopy,  Day,        0.68,  4.2, 0.34),
    // https://www.allaboutbirds.org/guide/American_Robin/sounds
    // https://www.allaboutbirds.org/guide/White-crowned_Sparrow
    // https://www.allaboutbirds.org/guide/Black-capped_Chickadee/lifehistory
    // Grava, Effect of habitat quality on communication and signaling
    // in the black-capped chickadee, p. 60, 12–15 songs/min at dawn.
    rule(Divide, AmericanRobin, Canopy,  Early,      0.64,  5.2, 0.47),
    rule(Divide, WhiteCrown,    Thicket, Day,        0.68,  6.4, 0.42),
    rule(Divide, Chickadee,     Canopy,  Day,        0.60,  4.2, 0.33),
    // https://www.allaboutbirds.org/guide/Common_Raven/overview
    // https://www.allaboutbirds.org/guide/Mallard/sounds
    rule(Both,   Raven,         High,    Occasional, 0.24, 35.0, 0.90),
    rule(Both,   Mallard,       Bank,    Occasional, 0.26, 12.0, 0.52),
    // https://group.rspb.org.uk/newcastle/news-blogs/blog/the-tawny-owl/
    // https://cpw.state.co.us/species/great-horned-owl
    rule(Lake,   Tawny,         High,    Night,      0.20, 16.0, 0.93),
    rule(Divide, Horned,        High,    Night,      0.20, 18.0, 0.92),
    // Use a warm pool as a model for the unidentified European frog.
    // https://en.nordensark.se/animals/amphibians/pool-frog/
    // https://cpw.state.co.us/species/boreal-chorus-frog
    rule(Lake,   Frog,          Bank,    Pool,       0.56,  2.5, 0.19),
    rule(Divide, ChorusFrog,    Bank,    Pool,       0.56,  1.8, 0.16),
    // https://www.si.edu/stories/why-dont-female-crickets-chirp
    // https://www.uwyo.edu/entomology/grasshoppers/field-guide/
    rule(Both,   Cricket,       Grass,   Evening,    0.18,  3.6, 0.085),
    rule(Both,   Grasshopper,   Grass,   Meadow,     0.12,  6.8, 0.067),
];

fn seed([x, z]: [i128; 2], kind: Kind) -> u64 {
    let x = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let z = (z as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    draw(x.rotate_left(31) ^ z ^ kind as u64).to_bits()
}

impl Rule {
    pub fn bird(&self) -> bool {
        !matches!(self.hours, Pool | Evening | Meadow)
    }

    fn perch(&self, woods: &Seen, stems: &[Stem], key: u64) -> Option<(Location, f64, u64)> {
        let stem = stems
            .iter()
            .filter(|s| {
                let h = s.tree.height;
                s.tree.dead == 0.
                    && match self.home {
                        Thicket => (1.2..10.).contains(&h),
                        Canopy => h >= 3.,
                        High => h >= 9.,
                        _ => false,
                    }
            })
            .min_by_key(|s| (draw(key ^ s.seed).to_bits(), s.name))?;
        let tree = &stem.tree;
        let fraction = match self.home {
            Thicket => 0.38,
            High => 0.83,
            _ => 0.64,
        };
        let height = tree.crown_base() + fraction * tree.crown_length();
        let mut base = stem.at;
        base.local[1] = (woods.plan.ground)(base);
        let at = base.translated((stem.turn() * DVec3::Y * height).to_array());
        Some((at, height, key ^ stem.seed))
    }
}

struct Stand {
    tile: Tile,
    revision: Option<u64>,
    search: Option<f64>,
}

#[derive(Default)]
pub(super) struct Habitat {
    stands: Vec<Stand>,
    lush: Option<Lush>,
    ground: Option<(f64, [i128; 2])>,
}

impl Habitat {
    pub fn settle(
        &mut self,
        woods: &Seen,
        banks: &Banks,
        lake: bool,
        eye: Location,
        now: f64,
        callers: &mut Vec<Caller>,
    ) {
        let region = if lake { Lake } else { Divide };
        let rules = || {
            RULES
                .iter()
                .filter(|r| r.region == Both || r.region == region)
        };
        let [x, z] = tile_of(eye);
        let near = |[a, b]: Tile| a.abs_diff(x) <= 1 && b.abs_diff(z) <= 1;
        if self.lush != Some(woods.lush) {
            self.stands.clear();
            self.lush = Some(woods.lush);
        }
        self.stands
            .retain(|s| near(s.tile) && s.revision == woods.known.get(&s.tile).map(|v| v.0));
        if self.stands.len() != 9 {
            callers.retain(|c| {
                c.tile
                    .is_none_or(|tile| self.stands.iter().any(|s| s.tile == tile))
            });
            let first = self.stands.len();
            for tile in (x - 1..=x + 1).flat_map(|a| (z - 1..=z + 1).map(move |b| [a, b])) {
                if !self.stands.iter().any(|s| s.tile == tile) {
                    let revision = woods.known.get(&tile).map(|v| v.0);
                    self.stands.push(Stand {
                        tile,
                        revision,
                        search: Some(now),
                    });
                }
            }
            // Growing nine stands at once can take a whole frame. Start
            // with the nearest, spreading the rest over a third of a second.
            let new = &mut self.stands[first..];
            new.sort_unstable_by_key(|s| {
                let [dx, dz] = [0, 1].map(|i| s.tile[i] * SIDE + SIDE / 2 - eye.cell[i]);
                (dx * dx + dz * dz, s.tile)
            });
            let mut next = now;
            for stand in new.iter_mut().filter(|s| s.revision.is_none()) {
                stand.search = Some(next);
                next += 0.040;
            }
        }
        for stand in &mut self.stands {
            let Some(start) = stand.search.filter(|&t| now >= t) else {
                continue;
            };
            stand.search = None;
            let tile = stand.tile;
            // A known empty tile really is empty, even if trees grew there once.
            let grown;
            let stems = match woods.known.get(&tile) {
                Some((_, stems)) => stems.as_ref(),
                None => {
                    grown = woods.plan.grove(woods.lush).stand(tile);
                    grown.as_slice()
                }
            };
            for rule in rules().filter(|r| !matches!(r.home, Grass | Bank)) {
                let key = seed(tile, rule.kind);
                if draw(key) < rule.chance
                    && let Some((at, height, id)) = rule.perch(woods, stems, key)
                {
                    let mut caller = Caller::new(rule, at, height, id, start);
                    caller.tile = Some(tile);
                    callers.push(caller);
                }
            }
        }
        // Reuse the water and grass survey, including its neighbour checks.
        // Keep each voice and its history when the sampled water level moves.
        if self.ground != banks.surveyed {
            self.ground = banks.surveyed;
            callers.retain(|c| {
                c.tile.is_some()
                    || match c.rule.home {
                        Grass => banks.grass.iter().any(|p| p.cell == c.at.cell),
                        Bank => banks.shore.iter().any(|p| p.cell == c.at.cell),
                        _ => false,
                    }
            });
            for rule in rules() {
                let sites = match rule.home {
                    Grass => &banks.grass,
                    Bank => &banks.shore,
                    _ => continue,
                };
                for &site in sites {
                    let id = seed(site.cell, rule.kind);
                    if draw(id) >= rule.chance {
                        continue;
                    }
                    let height = if rule.kind == Mallard { 0.35 } else { 0.08 };
                    let at = site.translated([0., height, 0.]);
                    if let Some(c) = callers.iter_mut().find(|c| c.id == id) {
                        c.at = at;
                    } else {
                        callers.push(Caller::new(rule, at, height, id, now));
                    }
                }
            }
        }
    }
}
