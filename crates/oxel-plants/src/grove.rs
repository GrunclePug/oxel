//! Where trees stand. A forest without end is a rule and a seed: ask it for a
//! tile and it always gives the same stems, whatever was asked before.
use crate::{
    math::*,
    species::{Species, Tree},
};
use oxel_ground::{CELL, Location};

/// Trees go by tiles of this many ground cells, 36 m.
pub const SIDE: i128 = 256;
/// Every place where a tree could begin, so many to a tile. 1.125 m apart.
const PLACES: i128 = 32;

pub type Tile = [i128; 2];
/// Which tree it is: its tile, and its place in that.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name {
    pub tile: Tile,
    pub place: u32,
}

/// One tree that stands as it grew.
#[derive(Clone, Copy, Debug)]
pub struct Stem {
    pub name: Name,
    pub tree: Tree,
    /// Where it stands. The height is that of the ground.
    pub at: Location,
    /// How it is turned about its stem, rad.
    pub yaw: f64,
    /// Makes this one look and break unlike its neighbours.
    pub seed: u64,
}

/// What grows at a place.
#[derive(Clone, Debug, Default)]
pub struct Cover {
    /// Species, each with its share.
    pub mix: Vec<(&'static Species, f64)>,
    /// Stems on a hectare, once those that lost to their neighbours are gone. More than
    /// [`DENSEST`] count as that.
    pub stems: f64,
    /// Age of most trees.
    pub years: f64,
    /// Share of trees that died and still stand.
    pub dead: f64,
}
/// Says what grows at a place. None is a meadow, a road or a lake.
pub type Rule = dyn Fn(Location) -> Option<Cover> + Send + Sync;

/// No wood has more stems on a hectare.
pub const DENSEST: f64 = 1500.;

pub struct Grove {
    seed: u64,
    rule: Box<Rule>,
}
/// Spread of ages: most trees are between two thirds and one and a half times
/// as old as the stand.
const AGES: f64 = 0.4;

pub fn tile_of(at: Location) -> Tile {
    at.cell.map(|c| c.div_euclid(SIDE))
}
/// The corner of a tile where both numbers are smallest.
pub fn corner(tile: Tile) -> Location {
    Location::at_cell(tile[0] * SIDE, tile[1] * SIDE)
}

/// What a place draws before anybody asks what grows there.
#[derive(Clone, Copy)]
struct Seed {
    seed: u64,
    at: Location,
    /// Rank among neighbours: the highest keeps its place.
    rank: f64,
}
/// The distance that the highest rank keeps free around it so that this many
/// are left on a hectare (Matérn 1960), and the share of those that stay where
/// even the farthest reach leaves too many.
fn distance(stems: f64) -> (f64, f64) {
    const MOST: f64 = 8.5;
    let step = SIDE as f64 * CELL / PLACES as f64;
    let left = |apart: f64| {
        let round = PI * apart * apart;
        1e4 * (1. - (-round / (step * step)).exp()) / round
    };
    let (mut low, mut high) = (0.01, MOST);
    for _ in 0..40 {
        let mid = 0.5 * (low + high);
        if left(mid) > stems {
            low = mid
        } else {
            high = mid
        }
    }
    (high, (stems / left(high)).min(1.))
}
impl Grove {
    pub fn new(
        seed: u64,
        rule: impl Fn(Location) -> Option<Cover> + Send + Sync + 'static,
    ) -> Self {
        Self {
            seed,
            rule: Box::new(rule),
        }
    }
    /// All trees of a tile.
    pub fn stand(&self, tile: Tile) -> Vec<Stem> {
        let first = tile.map(|t| t * PLACES);
        // A tree gives way to stronger ones as far away as half their distance
        // in a full stand, so the places around the tile count too.
        const AROUND: i128 = 8;
        let wide = (PLACES + 2 * AROUND) as usize;
        let all: Vec<Seed> = (0..wide * wide)
            .map(|i| [(i % wide) as i128, (i / wide) as i128])
            .map(|p| self.seed([0, 1].map(|k| first[k] - AROUND + p[k])))
            .collect();
        let step = SIDE as f64 * CELL / PLACES as f64;
        // Whether a stronger one stands so near.
        let beaten = |[x, z]: [usize; 2], apart: f64| {
            let own = all[z * wide + x];
            let reach = ((apart / step).ceil() as usize).min(AROUND as usize);
            (z - reach..=z + reach).any(|b| {
                (x - reach..=x + reach).any(|a| {
                    let other = &all[b * wide + a];
                    let [dx, _, dz] = other.at.relative_to(own.at);
                    other.rank > own.rank && dx.hypot(dz) < apart
                })
            })
        };
        let least = distance(DENSEST).0;
        let mut stems = vec![];
        for place in 0..(PLACES * PLACES) as usize {
            let (x, z) = (
                place % PLACES as usize + AROUND as usize,
                place / PLACES as usize + AROUND as usize,
            );
            let own = all[z * wide + x];
            // Most lose in any wood, and the rule may be slow.
            if beaten([x, z], least) {
                continue;
            }
            let Some(cover) = (self.rule)(own.at).filter(|c| c.stems > 0. && !c.mix.is_empty())
            else {
                continue;
            };
            let (apart, share) = distance(cover.stems.min(DENSEST));
            if beaten([x, z], apart) || Draw(!own.seed).next() > share {
                continue;
            }
            stems.push(self.grown(
                Name {
                    tile,
                    place: place as u32,
                },
                own,
                &cover,
            ));
        }
        stems
    }
    fn seed(&self, place: [i128; 2]) -> Seed {
        let mut mix = Draw(self.seed);
        for k in place {
            mix.next();
            mix.0 ^= (k as u64).wrapping_mul(0xD6E8FEB86659FD93);
        }
        mix.next();
        let seed = mix.0;
        let mut draw = Draw(seed);
        let step = SIDE as f64 * CELL / PLACES as f64;
        let at = Location::at_cell(place[0] * (SIDE / PLACES), place[1] * (SIDE / PLACES))
            .translated([draw.next() * step, 0., draw.next() * step]);
        Seed {
            seed,
            at,
            rank: draw.next(),
        }
    }
    fn grown(&self, name: Name, own: Seed, cover: &Cover) -> Stem {
        let mut draw = Draw(own.seed ^ 0x5851F42D4C957F2D);
        let all: f64 = cover.mix.iter().map(|m| m.1).sum();
        let mut pick = draw.next() * all;
        let kind = cover
            .mix
            .iter()
            .find(|m| {
                pick -= m.1;
                pick <= 0.
            })
            .unwrap_or(&cover.mix[cover.mix.len() - 1])
            .0;
        let mut tree = Tree::aged(kind, cover.years * draw.factor(AGES));
        // Less than a third of a full stand grows in the open.
        tree.open = cover.stems < 100.;
        if draw.next() < cover.dead {
            tree = tree.died(15. * draw.next());
        }
        Stem {
            name,
            tree,
            at: own.at,
            yaw: 2. * PI * draw.next(),
            seed: own.seed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::species::*;
    fn wood(stems: f64) -> Grove {
        Grove::new(7, move |at| {
            (at.cell[0] > -400).then(|| Cover {
                mix: vec![(&SPRUCE, 0.7), (&BIRCH, 0.3)],
                stems,
                years: 50.,
                dead: 0.05,
            })
        })
    }
    /// A rule can be slow, and a hundred thousand places wait for one view.
    #[test]
    fn only_places_that_can_win_are_asked() {
        use std::sync::{Arc, atomic::*};
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let wood = Grove::new(7, move |_| {
            count.fetch_add(1, Ordering::Relaxed);
            Some(Cover {
                mix: vec![(&SPRUCE, 1.)],
                stems: 500.,
                ..Cover::default()
            })
        });
        let stems = wood.stand([3, 5]).len();
        let asked = asked.load(Ordering::Relaxed);
        assert!(
            stems > 40 && asked < 260,
            "{asked} places for {stems} trees"
        );
    }

    #[test]
    fn as_many_as_asked_and_never_too_close() {
        for stems in [20., 80., 400., 1200.] {
            let wood = wood(stems);
            let all: Vec<Stem> = (0..36).flat_map(|i| wood.stand([i % 6, i / 6])).collect();
            let hectares = 36. * (SIDE as f64 * CELL).powi(2) / 1e4;
            let got = all.len() as f64 / hectares;
            assert!((got / stems - 1.).abs() < 0.2, "{got} for {stems}");
            let near = all.iter().enumerate().flat_map(|(i, a)| {
                all[..i].iter().map(|b| {
                    let [x, _, z] = a.at.relative_to(b.at);
                    x.hypot(z)
                })
            });
            // Across the borders of tiles too.
            assert!(near.fold(f64::INFINITY, f64::min) >= distance(stems).0);
        }
    }
    #[test]
    fn a_rule_draws_the_edge() {
        let wood = wood(400.);
        assert!(wood.stand([-3, 0]).is_empty());
        assert!(!wood.stand([5, -9]).is_empty());
        let shares = (0..40).flat_map(|i| wood.stand([i, 3])).collect::<Vec<_>>();
        let birch = shares
            .iter()
            .filter(|s| s.tree.kind.name == "birch")
            .count();
        let share = birch as f64 / shares.len() as f64;
        assert!((share - 0.3).abs() < 0.05, "{share}");
    }
}
