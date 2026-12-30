//! Puts single plants, leaves and stones where the rule has them.
use super::{Crowns, Floor, Kind, Models, Season, Site, cover, meadow, noise::Field, smooth};
use crate::{grove::Stem, math::*};
use oxel_ground::{CELL, Location};

/// Cells along a tile, 9 m.
pub const SIDE: i128 = 64;
pub type Tile = [i128; 2];
const WIDE: f64 = SIDE as f64 * CELL;

pub fn tile_of(at: Location) -> Tile {
    at.cell.map(|c| c.div_euclid(SIDE))
}
/// The corner of a tile where both numbers are smallest.
pub fn tile_corner(tile: Tile) -> Location {
    Location::at_cell(tile[0] * SIDE, tile[1] * SIDE)
}

/// One of them, as the graphics card takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plant {
    /// Along X and Z over the tile, 65536 for all of it.
    pub at: [u16; 2],
    /// Kind, turn about its foot, size in 1/100, and dice for its colour.
    pub looks: [u8; 4],
    /// From 0 to 65535. The highest go first as the eye moves away.
    pub rank: u16,
    /// Share of the sky that the crowns above leave open.
    pub sky: u8,
    /// Strength of the site colour, from 0 to 255. Straw for the
    /// meadow grasses, moisture on stones, lush growth elsewhere.
    pub lush: u8,
}

impl Plant {
    /// As the graphics card reads it.
    pub fn packed(&self) -> [u32; 3] {
        let [x, z] = self.at.map(u32::from);
        [
            x | z << 16,
            u32::from_le_bytes(self.looks),
            u32::from(self.rank) | u32::from(self.sky) << 16 | u32::from(self.lush) << 24,
        ]
    }
}

/// What [`lay`] asks for a tile.
pub struct Lay<'a> {
    pub seed: u64,
    /// The ground at a place.
    pub site: &'a dyn Fn(Location) -> Site,
    /// All trees that stand on the tile or near it.
    pub stems: &'a [Stem],
    pub season: Season,
    /// The share of each kind that is wanted, 0 to 1. Whoever asks for less gets a part of
    /// what comes for more.
    pub keep: &'a dyn Fn(Kind) -> f64,
}

/// Along the sides of a tile the rule is asked every 0.56 m.
const POSTS: usize = 17;
const EVERY: f64 = WIDE / (POSTS - 1) as f64;

/// A kind that is spread by itself: which it is, how many there are on a square metre, how
/// large they are and by how much that differs.
struct Spread {
    kinds: &'static [Kind],
    size: [f64; 2],
    count: fn(&Floor, &Hides) -> f64,
}
/// How many of a kind hide a share of the ground, by chance and over each other.
struct Hides([f64; Kind::ALL.len()]);
impl Hides {
    fn new() -> Self {
        let models = Models::get();
        Self(std::array::from_fn(|k| f64::from(models.looks()[k].hides)))
    }
    fn count(&self, share: f64, kind: Kind, size: [f64; 2]) -> f64 {
        let mean = (size[0] * size[0] + size[0] * size[1] + size[1] * size[1]) / 3.;
        -(1. - share.min(0.97)).ln() / (self.0[kind as usize] * mean)
    }
}

const TALL: [f64; 2] = [0.55, 1.15];
const SHORT: [f64; 2] = [0.7, 1.4];
const WHOLE: [f64; 2] = [0.75, 1.2];
/// Oversize gravel road / river-bar stone scales on the 0.30 m rock models:
/// 33 mm to 135 mm (8–12 cm visible cobbles on untrodden shoulders after burial;
/// smaller pebbles only in wheel tracks).
const GRAVEL_STONE_MIN: f64 = 0.11;
const GRAVEL_STONE_MAX: f64 = 0.45;
const WHEEL_STONE_MAX: f64 = 0.25;
/// Whether grass is high: it is where water and light are.
fn high(f: &Floor) -> f64 {
    smooth(0.25, 0.75, f.green + f.dry)
}
static SPREADS: &[Spread] = &[
    // What lies comes first, and what stands on it later. Twigs of bilberry stand upright and
    // hide more from whoever looks at them from the side.
    Spread {
        kinds: &[Kind::Needles],
        size: WHOLE,
        count: |f, h| h.count(f.needles, Kind::Needles, WHOLE),
    },
    Spread {
        kinds: &[Kind::LitterBirch],
        size: WHOLE,
        count: |f, h| h.count(f.leaves * (1. - f.oak), Kind::LitterBirch, WHOLE),
    },
    Spread {
        kinds: &[Kind::LitterOak],
        size: WHOLE,
        count: |f, h| h.count(f.leaves * f.oak, Kind::LitterOak, WHOLE),
    },
    Spread {
        kinds: &[Kind::MossA, Kind::MossB, Kind::MossA],
        size: WHOLE,
        count: |f, h| h.count(f.moss, Kind::MossA, WHOLE),
    },
    // A few leaves on whatever lies there.
    Spread {
        kinds: &[Kind::LeavesBirch],
        size: WHOLE,
        count: |f, _| 0.35 * (f.leaves * (1. - f.oak)) + 0.15 * f.moss * (1. - f.needles),
    },
    Spread {
        kinds: &[Kind::LeavesOak],
        size: WHOLE,
        count: |f, _| (0.6 * f.leaves + 0.12 * f.moss) * f.oak,
    },
    Spread {
        kinds: meadow::HIGH,
        size: TALL,
        count: |f, h| h.count(0.75 * high(f) * f.green, Kind::GrassTall, TALL),
    },
    Spread {
        kinds: meadow::LOW,
        size: SHORT,
        count: |f, h| h.count((1. - 0.6 * high(f)) * f.green, Kind::GrassShort, SHORT),
    },
    Spread {
        kinds: meadow::DRY,
        size: TALL,
        count: |f, h| h.count(f.dry, Kind::GrassDry, TALL),
    },
    Spread {
        kinds: meadow::FERNS,
        size: WHOLE,
        count: |f, h| h.count(f.fern, Kind::Fern, WHOLE),
    },
    Spread {
        kinds: &[Kind::Bilberry],
        size: WHOLE,
        count: |f, h| 0.6 * h.count(f.bilberry, Kind::Bilberry, WHOLE),
    },
    Spread {
        kinds: &[Kind::Heather],
        size: WHOLE,
        count: |f, h| h.count(f.heather, Kind::Heather, WHOLE),
    },
    Spread {
        kinds: &[Kind::Sorrel],
        size: WHOLE,
        count: |f, h| h.count(f.sorrel, Kind::Sorrel, WHOLE),
    },
    Spread {
        kinds: &[Kind::Celandine],
        size: WHOLE,
        count: |f, h| h.count(f.celandine, Kind::Celandine, WHOLE),
    },
    Spread {
        kinds: &[Kind::Dandelion],
        size: WHOLE,
        count: |f, h| h.count(f.dandelion, Kind::Dandelion, WHOLE),
    },
    Spread {
        kinds: &[Kind::Nettle],
        size: TALL,
        // Summer stands reach 270 shoots/m² (data/MEADOW.md). Each clump
        // has four shoots. Thin them gradually along the edge of the bank.
        count: |f, _| (270. / 4.) * f.nettle.powf(0.70),
    },
    Spread {
        kinds: &[Kind::Fir],
        size: [0.4, 1.8],
        count: |f, _| f.seedlings[0],
    },
    Spread {
        kinds: &[Kind::Birchling],
        size: [0.5, 1.8],
        count: |f, _| f.seedlings[1],
    },
    Spread {
        kinds: &[Kind::Oakling],
        size: [0.4, 1.2],
        count: |f, _| f.seedlings[2],
    },
    Spread {
        kinds: &[Kind::Cone],
        size: WHOLE,
        count: |f, _| f.cones,
    },
    Spread {
        kinds: &[Kind::BarkA, Kind::BarkB],
        size: WHOLE,
        count: |f, _| f.bark,
    },
    Spread {
        kinds: &[Kind::BranchA, Kind::BranchB, Kind::BranchC],
        size: [0.35, 1.2],
        count: |f, _| f.branches,
    },
    Spread {
        kinds: &[Kind::Wrack],
        size: [0.45, 1.1],
        count: |f, h| h.count(f.wrack, Kind::Wrack, [0.45, 1.1]),
    },
    Spread {
        kinds: &[Kind::DriftA, Kind::DriftB, Kind::DriftB],
        size: [0.3, 1.1],
        count: |f, _| f.drift,
    },
    Spread {
        kinds: &[Kind::Marram],
        size: TALL,
        count: |f, h| h.count(f.marram, Kind::Marram, TALL),
    },
    // As sieves find them: many small ones and few large.
    Spread {
        kinds: &[Kind::StoneA, Kind::StoneB, Kind::StoneC],
        size: [0.12, 1.],
        count: |f, _| f.stones,
    },
    Spread {
        kinds: &[Kind::Stump],
        size: [0.7, 1.15],
        count: |f, _| f.stumps,
    },
    Spread {
        kinds: &[Kind::Log],
        size: [0.6, 1.2],
        count: |f, _| f.logs,
    },
];

/// Everything on a tile, the same whenever and in whatever order somebody asks.
pub fn lay(tile: Tile, ask: &Lay<'_>) -> Vec<Plant> {
    let corner = tile_corner(tile);
    let near: Vec<([f64; 2], &Stem, f64)> = ask
        .stems
        .iter()
        .map(|s| {
            let [x, _, z] = s.at.relative_to(corner);
            ([x, z], s, 0.75 * s.tree.crown_width())
        })
        .filter(|(p, _, reach)| p.iter().all(|v| (-reach..WIDE + reach).contains(v)))
        .collect();
    let apart = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    // The rule on posts around and inside the tile. How steep it is there follows from them.
    let place = |i: usize| [i % POSTS, i / POSTS].map(|k| k as f64 * EVERY);
    let sites: Vec<Site> = (0..POSTS * POSTS)
        .map(|i| {
            let [x, z] = place(i);
            (ask.site)(corner.translated([x, 0., z]))
        })
        .collect();
    let rise = |i: usize, along: usize, at: usize| {
        let (low, high) = (at.saturating_sub(1), (at + 1).min(POSTS - 1));
        let to = |k: usize| sites[i + k * along - at * along].height;
        (to(high) - to(low)) / ((high - low) as f64 * EVERY)
    };
    let stones_only = Kind::ALL.iter().all(|&kind| {
        matches!(kind, Kind::StoneA | Kind::StoneB | Kind::StoneC) || (ask.keep)(kind) <= 0.
    });
    let posts: Vec<(Floor, f64, f64)> = (0..POSTS * POSTS)
        .map(|i| {
            let p = place(i);
            let crowns = Crowns::over(near.iter().map(|(q, s, _)| (&s.tree, apart(p, *q))));
            let site = Site {
                slope: rise(i, 1, i % POSTS).hypot(rise(i, POSTS, i / POSTS)),
                ..sites[i]
            };
            let at = corner.translated([p[0], 0., p[1]]);
            let floor = if stones_only {
                Floor {
                    stones: super::stones(at, &site, &crowns, ask.season, 0.),
                    ..Floor::default()
                }
            } else {
                cover(at, &site, &crowns, ask.season, 0.)
            };
            let patch = if stones_only {
                0.
            } else {
                Field::new(at, 7.7, 41, 0.).value()
            };
            (floor, crowns.shade, patch)
        })
        .collect();
    let hides = Hides::new();
    let mut all = Vec::new();
    let mut counts = [0.; POSTS * POSTS];
    for (number, spread) in SPREADS.iter().enumerate() {
        let most_wanted = spread
            .kinds
            .iter()
            .copied()
            .map(ask.keep)
            .fold(0., f64::max);
        if most_wanted <= 0. {
            continue;
        }
        for (count, (floor, ..)) in counts.iter_mut().zip(&posts) {
            *count = (spread.count)(floor, &hides);
        }
        let most = counts.iter().copied().fold(0., f64::max);
        if most <= 0. {
            continue;
        }
        let mut dice = Draw(ask.seed ^ (number as u64 + 1).wrapping_mul(0xA24B_AED4_963E_E407));
        for k in tile {
            dice.next();
            dice.0 ^= (k as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        }
        // One of them for each square of a grid leaves no large holes and no heaps.
        let across = (WIDE * most.sqrt()).ceil().max(1.);
        let chance = most * (WIDE / across).powi(2);
        for square in 0..(across * across) as usize {
            let [a, b, takes, turn, size, tint, rank, which] = std::array::from_fn(|_| dice.next());

            // Of most tiles far away only few are wanted, and nothing more is asked about the rest.
            if rank > most_wanted {
                continue;
            }
            let row = across as usize;
            // They come from anywhere on their own square and half of the next.
            let p = [(square % row, a), (square / row, b)]
                .map(|(k, r)| ((k as f64 - 0.25 + 1.5 * r) / across * WIDE).rem_euclid(WIDE));
            let [(i, u), (j, v)] = p.map(|x| {
                let x = x / EVERY;
                let whole = (x as usize).min(POSTS - 2);
                (whole, x - whole as f64)
            });
            let mean = |of: &dyn Fn(usize) -> f64| {
                let row = |j: usize| of(j * POSTS + i) * (1. - u) + of(j * POSTS + i + 1) * u;
                row(j) * (1. - v) + row(j + 1) * v
            };
            if takes * most > mean(&|k| counts[k]) * chance {
                continue;
            }
            let post = (j + v.round() as usize) * POSTS + i + u.round() as usize;
            let shade = mean(&|k| posts[k].1);
            let kind = meadow::choose(
                spread.kinds,
                &sites[post],
                ask.season,
                shade,
                mean(&|k| posts[k].2),
                which,
            );
            if rank > (ask.keep)(kind) {
                continue;
            }
            let packed_at = p.map(|v| (v / WIDE * 65536.).min(65535.) as u16);
            let stone = matches!(kind, Kind::StoneA | Kind::StoneB | Kind::StoneC);
            let local_stone_site = if stone
                && [
                    counts[j * POSTS + i],
                    counts[j * POSTS + i + 1],
                    counts[(j + 1) * POSTS + i],
                    counts[(j + 1) * POSTS + i + 1],
                ]
                .into_iter()
                .any(|c| c <= 0.)
            {
                let packed_p = packed_at.map(|v| f64::from(v) / f64::from(1u32 << 16) * WIDE);
                let at = corner.translated([packed_p[0], 0., packed_p[1]]);
                let site = Site {
                    slope: rise(post, 1, post % POSTS).hypot(rise(post, POSTS, post / POSTS)),
                    ..(ask.site)(at)
                };
                let open = Crowns {
                    shade: 0.,
                    kinds: [0.; 4],
                };
                let local_count = super::stones(at, &site, &open, ask.season, 0.);
                if local_count <= 0. || takes * most > local_count * chance {
                    continue;
                }
                Some(site)
            } else {
                None
            };
            let [low, top] = spread.size;
            let size = match kind {
                Kind::StoneA | Kind::StoneB | Kind::StoneC => {
                    let site = local_stone_site.as_ref().unwrap_or(&sites[post]);
                    let depth: f64 = site.soil.iter().sum();
                    let gravel = site.soil[0] / depth.max(1e-6);
                    let bare = site
                        .grown
                        .map_or(0., |g| 1. - smooth(0.05, 0.6, g.iter().sum()));
                    let road_bed = smooth(super::STONE_GRAVEL_MIN, 0.20, gravel).max(bare);
                    let lo = low + (GRAVEL_STONE_MIN - low) * road_bed;
                    let mut hi = top + (GRAVEL_STONE_MAX - top) * road_bed;
                    hi += (WHEEL_STONE_MAX.min(hi) - hi) * (0.65 * site.trodden * road_bed);
                    let exp = 1.55 + 0.65 * smooth(0.25, 0.85, site.trodden);
                    lo * (hi / lo).powf(size.powf(exp))
                }
                _ => low + (top - low) * size,
            };
            let look = Models::get().look(kind);
            // Nothing grows through a trunk, and cloths of moss lie around it.
            let own = match look.stands {
                super::Stands::Cloth => -0.1,
                super::Stands::Plant => 0.05,
                super::Stands::Solid => 0.7 * f64::from(look.radius) * size,
            };
            if near
                .iter()
                .any(|(q, s, _)| apart(p, *q) < 0.6 * s.tree.dbh + own)
            {
                continue;
            }
            // Water lays weed and wood along its edge, which is as high everywhere.
            let turn = match kind {
                Kind::Wrack | Kind::DriftA | Kind::DriftB => {
                    let [x, z] = [rise(post, 1, post % POSTS), rise(post, POSTS, post / POSTS)];
                    let loose = if kind == Kind::Wrack { 0.1 } else { 0.25 };
                    let side = 0.5 * f64::from(turn > 0.5);
                    let along = x.atan2(-z) / (2. * PI);
                    (along + side + loose * ((2. * turn).fract() - 0.5)).rem_euclid(1.)
                }
                _ => turn,
            };
            let part = |v: f64| (v.clamp(0., 1.) * 255.).round() as u8;
            all.push(Plant {
                at: packed_at,
                looks: [
                    kind as u8,
                    (turn * 256.) as u8,
                    (size * 100.).round().min(255.) as u8,
                    part(tint),
                ],
                rank: (rank * 65535.) as u16,
                sky: part(1. - 0.75 * shade),
                lush: part(if stone {
                    local_stone_site
                        .as_ref()
                        .map_or_else(|| mean(&|k| sites[k].moisture), |s| s.moisture)
                } else if kind.blades() {
                    // Some species occur in both the green and the
                    // standing dead layer. Preserve which one grew it.
                    if spread.kinds[0] == Kind::GrassDry {
                        0.8 + 0.2 * tint
                    } else {
                        0.
                    }
                } else {
                    mean(&|k| posts[k].0.moss + posts[k].0.fern)
                }),
            });
        }
    }
    all
}

#[test]
fn a_nettle_bank_has_a_summer_stand_of_shoots() {
    use super::VERTEX;
    use std::collections::BTreeSet;

    let spread = SPREADS
        .iter()
        .find(|s| s.kinds == [Kind::Nettle])
        .expect("nettle spread");
    let hides = Hides::new();
    let clumps = |nettle| {
        (spread.count)(
            &Floor {
                nettle,
                ..Floor::default()
            },
            &hides,
        )
    };
    assert_eq!(clumps(0.), 0.);
    let models = Models::get();
    let look = models.look(Kind::Nettle);
    let shoots: Vec<_> = look
        .cuts
        .iter()
        .map(|cut| {
            let first = cut.first as usize;
            let mut feet = BTreeSet::new();
            for &index in &models.indices[first..first + cut.count as usize] {
                let start = (cut.base as usize + usize::from(index)) * VERTEX;
                feet.insert(&models.corners[start + 8..start + 12]);
            }
            feet.len()
        })
        .collect();
    let dense = clumps(1.) * shoots[0] as f64;
    assert!(
        (260. ..=280.).contains(&dense),
        "{dense} shoots per square metre"
    );
    // The bank still has individual shoots between the bare soil and
    // the continuous stand. Check the thin edge independently of its peak.
    let fringe = clumps(0.1) * shoots[0] as f64;
    assert!(
        (45. ..=60.).contains(&fringe),
        "{fringe} shoots on the fringe"
    );
    assert_eq!(shoots, [4, 3, 2, 1]);
    assert!((0.05..=0.08).contains(&look.hides));
}
