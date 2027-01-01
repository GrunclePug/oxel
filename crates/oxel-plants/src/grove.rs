//! Where trees stand. A forest without end is a rule and a seed: ask it for a
//! tile and it always gives the same stems, whatever was asked before.
use crate::{
    forest::alike,
    math::*,
    shape::smooth,
    species::{HAZEL, Species, Tree},
};
use oxel_ground::{CELL, Location};
use oxel_systems::params;

/// Trees go by tiles of this many ground cells, 36 m.
pub const SIDE: i128 = 256;
/// Every place where a tree could begin, so many to a tile. 1.125 m apart.
const PLACES: i128 = 32;

pub type Tile = [i128; 2];
/// Which tree it is: its tile, and its place in that.
#[derive(
    serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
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
    /// Metres along X and Z that it leans aside with each metre of its height.
    pub leans: [f64; 2],
    /// Makes this one look and break unlike its neighbours.
    pub seed: u64,
}

impl Stem {
    /// How its mesh is turned as it stands.
    pub fn turn(&self) -> DQuat {
        leaning(self.leans) * DQuat::from_rotation_y(self.yaw)
    }
}
/// Upright to leaning.
pub(crate) fn leaning([x, z]: [f64; 2]) -> DQuat {
    DQuat::from_rotation_arc(DVec3::Y, dvec3(x, 1., z).normalize())
}

/// Trees that share a storey of a wood: giants, what stands under them, thin ones, saplings
/// or shrubs.
#[derive(Clone, Debug)]
pub struct Layer {
    /// Species, each with its share.
    pub mix: Vec<(&'static Species, f64)>,
    /// Stems on a hectare, once those that lost to their neighbours are gone.
    pub stems: f64,
    /// Age of most trees, and the spread of it: with 0.4 most are between two thirds and
    /// one and a half times as old.
    pub years: f64,
    pub spread: f64,
    /// Share of trees that died and still stand.
    pub dead: f64,
    /// 1 where they keep as far from one another as they can, 0 where they stand as chance
    /// had it, in twos and threes and with gaps.
    pub even: f64,
    /// Light at their sides, see [`Tree::open`].
    pub open: f64,
}
impl Layer {
    /// Trees of one age that stand as evenly as so many can.
    pub fn new(mix: Vec<(&'static Species, f64)>, stems: f64, years: f64) -> Self {
        Self {
            mix,
            stems,
            years,
            spread: 0.4,
            dead: 0.,
            even: 1.,
            open: light(stems),
        }
    }
}
/// Light at the sides of trees that stand so dense. Crowns of 5 m close at 500 on a hectare,
/// and those of 50 never touch.
pub fn light(stems: f64) -> f64 {
    1. - smooth(50., 420., stems)
}

/// What grows at a place, the tallest first. Those of a later layer keep off the stems of
/// the ones before it.
#[derive(Clone, Debug, Default)]
pub struct Cover {
    pub layers: Vec<Layer>,
}
impl Cover {
    pub fn of(layers: impl Into<Vec<Layer>>) -> Self {
        Self {
            layers: layers.into(),
        }
    }
    /// What grows there when somebody wants more or older trees.
    fn turned(mut self, by: &Lush) -> Self {
        let stems = |layers: &[Layer]| layers.iter().map(|l| l.stems).sum::<f64>();
        let before = light(stems(&self.layers));
        for layer in &mut self.layers {
            layer.stems *= by.trees;
            layer.years *= by.age;
            layer.dead = (layer.dead * by.dead).min(1.);
        }
        // Where more of them stand, less light comes to their sides.
        let more = light(stems(&self.layers)) - before;
        for layer in &mut self.layers {
            layer.open = (layer.open + more).clamp(0., 1.);
        }
        self
    }
}
params! {
    /// How a forest differs from what the land lets grow. Trees that somebody cut, pushed over or
    /// planted stay as they are.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Lush {
        /// How many trees stand on a hectare: the density of a forest, over what the place has.
        pub trees: f64 = 1., "trees" [0.0..=3., "×", 0.05];
        /// How old they are, and so their height and size.
        pub age: f64 = 1., "age" [0.2..=3., "×", 0.05];
        /// Share of trees that died and still stand.
        pub dead: f64 = 1., "dead trees" [0.0..=10., "×", 0.5];
        /// How many trees are bent or forked, and how far all of them lean. 0 is a wood of poles.
        pub crooked: f64 = 1., "crooked trees" [0.0..=5., "×", 0.1];
    }
}
/// Says what grows at a place. None is a meadow, a road or a lake.
pub type Rule = dyn Fn(Location) -> Option<Cover> + Send + Sync;

pub struct Grove {
    seed: u64,
    rule: Box<Rule>,
    /// Whether a tree finds a hold right there, if the rule does not know.
    holds: Option<Box<Holds>>,
    lush: Lush,
}
/// Whether a tree can stand at a place.
pub type Holds = dyn Fn(Location) -> bool + Send + Sync;
pub fn tile_of(at: Location) -> Tile {
    at.cell.map(|c| c.div_euclid(SIDE))
}
/// The corner of a tile where both numbers are smallest.
pub fn corner(tile: Tile) -> Location {
    Location::at_cell(tile[0] * SIDE, tile[1] * SIDE)
}

/// What a place draws for one layer before anybody asks what grows there.
#[derive(Clone, Copy)]
struct Seed {
    seed: u64,
    at: Location,
    /// Rank among neighbours: the highest keeps its place.
    rank: f64,
}
/// The distance that the highest rank keeps free around it so that this many
/// are left on a hectare (Matérn 1960), and the share of those that stay where
/// even the farthest reach leaves too many. Less even stands keep a shorter distance, and
/// more of them go by chance.
fn distance(stems: f64, even: f64) -> (f64, f64) {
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
    let apart = (high * even).max(0.01);
    (apart, (stems / left(apart)).min(1.))
}
/// Metres from one place to the next.
const STEP: f64 = SIDE as f64 * CELL / PLACES as f64;
/// A tree gives way to stronger ones as far away as this many places, so those around a
/// tile count too, and the ones that they give way to.
const AROUND: i128 = 8;
/// The rule is asked once for so many places by so many.
const BLOCK: i128 = 2;
/// How far a tree keeps off the stems of an earlier layer, in places.
const OFF: i128 = 3;

/// The seeds of one layer on a tile and around it.
struct Field {
    layer: u64,
    wide: usize,
    all: Vec<Seed>,
}
impl Field {
    /// Whether the one there is left when so many stand.
    fn stays(&self, x: usize, z: usize, (apart, share): (f64, f64)) -> bool {
        let own = self.all[z * self.wide + x];
        if Draw(!own.seed).next() > share {
            return false;
        }
        let reach = ((apart / STEP).ceil() as usize).min(AROUND as usize);
        !(z - reach..=z + reach).any(|b| {
            (x - reach..=x + reach).any(|a| {
                let other = &self.all[b * self.wide + a];
                other.rank > own.rank && between(other.at, own.at) < apart
            })
        })
    }
}
fn between(a: Location, b: Location) -> f64 {
    let [x, _, z] = a.relative_to(b);
    x.hypot(z)
}
impl Grove {
    pub fn new(
        seed: u64,
        rule: impl Fn(Location) -> Option<Cover> + Send + Sync + 'static,
    ) -> Self {
        Self {
            seed,
            rule: Box::new(rule),
            holds: None,
            lush: Lush::default(),
        }
    }
    /// For a land that is slow to work out: then the rule may answer for the few metres around
    /// a place, and `holds` is asked once for each tree that could stand.
    pub fn where_it_holds(self, holds: impl Fn(Location) -> bool + Send + Sync + 'static) -> Self {
        Self {
            holds: Some(Box::new(holds)),
            ..self
        }
    }
    /// The same places with more, older or fewer trees. One keeps its name as long as it stands.
    pub fn turned(self, lush: Lush) -> Self {
        Self { lush, ..self }
    }
    /// All trees of a tile.
    pub fn stand(&self, tile: Tile) -> Vec<Stem> {
        self.taller(tile, 0.)
    }
    /// The same for eyes that are far away: without layers whose trees are lower than that, m.
    /// Some few of them may turn out to have no hold when one comes near.
    pub fn stand_far(&self, tile: Tile, least: f64) -> Vec<Stem> {
        self.taller(tile, least.max(1e-3))
    }
    fn taller(&self, tile: Tile, least: f64) -> Vec<Stem> {
        let first = tile.map(|t| t * PLACES);
        const EDGE: i128 = AROUND + OFF;
        let wide = (PLACES + 2 * EDGE) as usize;
        let mut fields: Vec<Field> = vec![];
        let mut stems = vec![];
        // A rule can be slow, so it is asked once for each block and not for each layer.
        let blocks = PLACES / BLOCK;
        let covers: Vec<_> = (0..blocks * blocks)
            .map(|i| {
                let [x, z] = [i % blocks, i / blocks].map(|v| v * BLOCK);
                let half = 0.5 * BLOCK as f64 * STEP;
                let middle = self
                    .corner([first[0] + x, first[1] + z])
                    .translated([half, 0., half]);
                let cover = (self.rule)(middle)?.turned(&self.lush);
                let gaps: Vec<_> = cover
                    .layers
                    .iter()
                    .map(|l| distance(l.stems.max(1e-3), l.even))
                    .collect();
                Some((cover, gaps))
            })
            .collect();
        for place in 0..(PLACES * PLACES) as usize {
            let [x, z] =
                [place % PLACES as usize, place / PLACES as usize].map(|v| v + EDGE as usize);
            let [a, b] = [x, z].map(|v| (v as i128 - EDGE) / BLOCK);
            let Some((cover, gaps)) = &covers[(b * blocks + a) as usize] else {
                continue;
            };
            for (k, layer) in cover.layers.iter().enumerate() {
                if fields.len() == k {
                    let of = |i: usize| [(i % wide) as i128, (i / wide) as i128];
                    let seed =
                        |p: [i128; 2]| self.seed([0, 1].map(|j| first[j] - EDGE + p[j]), k as u64);
                    fields.push(Field {
                        layer: k as u64,
                        wide,
                        all: (0..wide * wide).map(|i| seed(of(i))).collect(),
                    });
                }
                if layer.stems <= 0. || layer.mix.is_empty() || !fields[k].stays(x, z, gaps[k]) {
                    continue;
                }
                if least > 0.
                    && layer.mix.iter().all(|(kind, _)| {
                        Tree::lit(kind, layer.years, layer.open).crown_top() < least
                    })
                {
                    continue;
                }
                let own = fields[k].all[z * wide + x];
                // Stems of the layers above are as thick as those are old.
                let nearest = |j: usize| {
                    let off = OFF as usize;
                    let near = (0..(2 * off + 1).pow(2))
                        .map(|i| [x + i % (2 * off + 1) - off, z + i / (2 * off + 1) - off]);
                    let mut best: Option<(f64, Location)> = None;
                    for [a, b] in near {
                        let at = fields[j].all[b * wide + a].at;
                        let gap = between(at, own.at);
                        let less = best.is_none_or(|(least, _)| gap < least);
                        if less && gap < OFF as f64 * STEP && fields[j].stays(a, b, gaps[j]) {
                            best = Some((gap, at));
                        }
                    }
                    best
                };
                let mut lean = None;
                let mut shut = false;
                for (j, above) in cover.layers[..k].iter().enumerate() {
                    if above.stems <= 0. || above.mix.is_empty() {
                        continue;
                    }
                    // Old trees shade out what stands at their feet.
                    let clear = (0.5 + 0.012 * (above.years - layer.years)).clamp(0.5, 2.6);
                    if let Some((gap, at)) = nearest(j) {
                        shut |= gap < clear;
                        if lean.is_none_or(|(least, _)| gap < least) {
                            lean = Some((gap, at));
                        }
                    }
                }
                // None on a road that begins within the block.
                let holds = || match &self.holds {
                    Some(holds) => least > 0. || holds(own.at),
                    None => (self.rule)(own.at).is_some(),
                };
                if shut || !holds() {
                    continue;
                }
                let name = Name {
                    tile,
                    place: place as u32 + fields[k].layer as u32 * (PLACES * PLACES) as u32,
                };
                stems.push(self.grown(name, own, layer, lean.map(|l| l.1)));
            }
        }
        stems
    }
    fn corner(&self, place: [i128; 2]) -> Location {
        Location::at_cell(place[0] * (SIDE / PLACES), place[1] * (SIDE / PLACES))
    }
    fn seed(&self, place: [i128; 2], layer: u64) -> Seed {
        let mut mix = Draw(self.seed ^ layer.wrapping_mul(0xA24B_AED4_963E_E407));
        for k in place {
            mix.next();
            mix.0 ^= (k as u64).wrapping_mul(0xD6E8FEB86659FD93);
        }
        mix.next();
        let seed = mix.0;
        let mut draw = Draw(seed);
        let at = self
            .corner(place)
            .translated([draw.next() * STEP, 0., draw.next() * STEP]);
        Seed {
            seed,
            at,
            rank: draw.next(),
        }
    }
    /// `near` is the nearest tree of a taller layer.
    fn grown(&self, name: Name, own: Seed, layer: &Layer, near: Option<Location>) -> Stem {
        let mut draw = Draw(own.seed ^ 0x5851F42D4C957F2D);
        let all: f64 = layer.mix.iter().map(|m| m.1).sum();
        let mut pick = draw.next() * all;
        let kind = layer
            .mix
            .iter()
            .find(|m| {
                pick -= m.1;
                pick <= 0.
            })
            .unwrap_or(&layer.mix[layer.mix.len() - 1])
            .0;
        let mut years = layer.years * draw.factor(layer.spread);
        if kind.name == HAZEL.name {
            // Its canes die at 25 and others follow (Pajtik et al. 2025).
            years = years.min(9. + 13. * draw.next());
        }
        // Halves of it are enough to tell trees apart, and chance decides between two, so
        // that crowns get shorter little by little into a wood.
        let open = (0.5 * (2. * layer.open + draw.next()).floor()).min(1.);
        let mut tree = Tree::lit(kind, years, open);
        let mut yaw = 2. * PI * draw.next();
        if draw.next() < layer.dead && kind.palm == 0. {
            // It died in the shade, so it is as slender as any.
            tree = Tree::aged(kind, years).died(0.5 + 15. * draw.next().powf(0.8));
            // Snags break off, birch first (Storaunet and Rolstad 2004), and some hang in
            // the crown of a neighbour.
            let gone = tree.dead * if kind.name == "birch" { 1.6 } else { 1. };
            match near {
                Some(near) if tree.rests() && draw.next() < 0.5 => {
                    let [x, _, z] = near.relative_to(own.at);
                    // What leans to X in its own frame leans to the neighbour.
                    yaw = -z.atan2(x);
                }
                _ if tree.rests() || draw.next() < gone / 15. => {
                    tree = tree.snapped(0.14 + 0.32 * draw.next());
                }
                _ => {}
            }
        }
        let mut odd = Draw(own.seed ^ 0xD1B5_4A32_D192_ED03);
        let chance = ODD * self.lush.crooked;
        let is_odd = tree.dead == 0. && tree.may_be_odd() && odd.next() < chance;
        let leans = if tree.rests() {
            [0.; 2]
        } else {
            leans(&tree, own.at, &mut odd).map(|v| self.lush.crooked * v)
        };
        let long = leans[0].hypot(leans[1]);
        Stem {
            name,
            tree,
            at: own.at,
            yaw,
            leans: leans.map(|v| v * (STEEPEST / long.max(1e-9)).min(1.)),
            seed: alike(own.seed, is_odd),
        }
    }
}
/// Share of the trees that are forked or crooked.
const ODD: f64 = 0.16;
/// No tree that stands leans more, 17 degrees.
const STEEPEST: f64 = 0.3;
/// How far a tree leans, as a slope along X and Z: most by a degree or two, some by many, and
/// the trees of a place to the same side, where the soil crept or light came from.
fn leans(tree: &Tree, at: Location, draw: &mut Draw) -> [f64; 2] {
    let much = match tree.kind.shape {
        "spruce" => 0.5,
        "birch" => 1.3,
        "palm" => 1.6,
        _ => 1.,
    };
    // Rayleigh: what comes of many small pushes.
    let own = 0.022 * (-2. * (1. - draw.next()).ln()).sqrt();
    let own = own
        + if draw.next() < 0.07 {
            0.05 + 0.10 * draw.next()
        } else {
            0.
        };
    let (s, c) = (2. * PI * draw.next()).sin_cos();
    // Waves that fit into this many cells, so it is the same everywhere on a planet.
    const ROUND: i128 = 1 << 16;
    let [x, z] = at
        .cell
        .map(|v| v.rem_euclid(ROUND) as f64 / ROUND as f64 * 2. * PI);
    let group = [
        (173. * x + 61. * z).sin() + (47. * x - 211. * z).sin(),
        (83. * x - 157. * z).sin() + (229. * x + 29. * z).sin(),
    ];
    [own * c + 0.013 * group[0], own * s + 0.013 * group[1]].map(|v| much * v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        forest::{PLAIN, looks},
        species::*,
    };
    fn wood(layers: impl Fn() -> Vec<Layer> + Send + Sync + 'static) -> Grove {
        Grove::new(7, move |at| {
            (at.cell[0] > -400).then(|| Cover::of(layers()))
        })
    }
    fn even(stems: f64) -> Grove {
        wood(move || {
            vec![Layer {
                dead: 0.05,
                ..Layer::new(vec![(&SPRUCE, 0.7), (&BIRCH, 0.3)], stems, 50.)
            }]
        })
    }
    fn stands(wood: &Grove, tiles: i128) -> (Vec<Stem>, f64) {
        let all = (0..tiles * tiles).flat_map(|i| wood.stand([i % tiles, i / tiles]));
        let hectares = (tiles * tiles) as f64 * (SIDE as f64 * CELL).powi(2) / 1e4;
        (all.collect(), hectares)
    }
    /// On a planet it is slow, and a hundred thousand places wait for one view.
    #[test]
    fn a_rule_is_asked_once_for_a_block_and_once_for_a_tree() {
        use std::sync::{Arc, atomic::*};
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let grove = Grove::new(7, move |at| {
            count.fetch_add(1, Ordering::Relaxed);
            // A road without trees goes through it.
            let [x, _, _] = at.relative_to(corner([3, 5]));
            (!(10. ..14.).contains(&x)).then(|| {
                let layer = |stems, years| Layer::new(vec![(&SPRUCE, 1.)], stems, years);
                Cover::of([layer(500., 60.), layer(300., 10.)])
            })
        });
        let stems = grove.stand([3, 5]);
        let asked = asked.load(Ordering::Relaxed);
        assert!(stems.len() > 40, "{}", stems.len());
        assert!(asked < 256 + 2 * stems.len(), "{asked} for {}", stems.len());
        for stem in &stems {
            let [x, _, _] = stem.at.relative_to(corner([3, 5]));
            assert!(!(10. ..14.).contains(&x), "{x} is on the road");
        }
    }
    /// What one sees from afar is what stands there when one comes near, but for the saplings.
    #[test]
    fn a_wood_from_afar_is_the_same_wood() {
        use std::sync::{Arc, atomic::*};
        let layers = |_: Location| {
            let layer = |stems, years| Layer::new(vec![(&SPRUCE, 1.)], stems, years);
            Some(Cover::of([layer(300., 60.), layer(300., 8.)]))
        };
        let wood = Grove::new(7, layers);
        let (all, far) = (wood.stand([3, 5]), wood.stand_far([3, 5], 3.5));
        let names = |stems: &[Stem]| stems.iter().map(|s| s.name).collect::<Vec<_>>();
        let tall = names(&all[..]);
        assert!(far.len() > 20 && far.len() < all.len());
        assert!(names(&far).iter().all(|n| tall.contains(n)));
        // Exactly the layer of the low ones is missing.
        let is_low = |n: &Name| n.place >= (PLACES * PLACES) as u32;
        assert!(tall.iter().all(|n| names(&far).contains(n) != is_low(n)));
        // Where only the place itself says whether it holds one, that is asked for near trees
        // alone, and once for each.
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let wood = Grove::new(7, layers).where_it_holds(move |at| {
            count.fetch_add(1, Ordering::Relaxed);
            at.relative_to(corner([3, 5]))[0] < 18.
        });
        assert_eq!(wood.stand_far([3, 5], 3.5).len(), far.len());
        assert_eq!(asked.load(Ordering::Relaxed), 0);
        let near = wood.stand([3, 5]);
        assert_eq!(asked.load(Ordering::Relaxed), all.len());
        assert!(near.len() < all.len() && near.iter().all(|s| tall.contains(&s.name)));
    }
    #[test]
    fn a_wood_can_have_more_and_older_trees() {
        let mean = |stems: &[Stem]| {
            stems.iter().map(|s| s.tree.height).sum::<f64>() / stems.len().max(1) as f64
        };
        let turned = |trees, age, dead| {
            let lush = Lush {
                trees,
                age,
                dead,
                ..Lush::default()
            };
            stands(&even(300.).turned(lush), 4).0
        };
        let usual = stands(&even(300.), 4).0;
        // At 1 nothing changes at all.
        let same = turned(1., 1., 1.);
        assert!(same.len() == usual.len());
        assert!(same.iter().zip(&usual).all(|(a, b)| {
            (a.name, a.tree.height, a.tree.dbh, a.tree.open)
                == (b.name, b.tree.height, b.tree.dbh, b.tree.open)
        }));
        let more = turned(2., 1., 1.);
        let ratio = more.len() as f64 / usual.len() as f64;
        assert!((ratio - 2.).abs() < 0.4, "{ratio}");
        assert!(turned(0., 1., 1.).is_empty());
        let old = turned(1., 3., 1.);
        assert!(old.len() == usual.len() && mean(&old) > 1.3 * mean(&usual));
        assert!(mean(&turned(1., 0.2, 1.)) < 0.6 * mean(&usual));
        let dead = |stems: &[Stem]| stems.iter().filter(|s| s.tree.dead > 0.).count();
        assert!(dead(&turned(1., 1., 10.)) > 4 * dead(&usual));
    }
    /// All stood straight up once, like poles.
    #[test]
    fn trees_lean_and_some_are_crooked() {
        let pines = |crooked| {
            let lush = Lush {
                crooked,
                ..Lush::default()
            };
            let layer = || vec![Layer::new(vec![(&PINE, 1.)], 400., 60.)];
            stands(&wood(layer).turned(lush), 8).0
        };
        let long = |s: &Stem| s.leans[0].hypot(s.leans[1]);
        let odd = |all: &[Stem]| {
            let odd = all.iter().filter(|s| looks(s.seed) >= PLAIN).count();
            odd as f64 / all.len() as f64
        };
        let poles = pines(0.);
        assert!(poles.iter().all(|s| long(s) == 0.) && odd(&poles) == 0.);
        let usual = pines(1.);
        assert!((odd(&usual) - ODD).abs() < 0.04, "{}", odd(&usual));
        let mut leans: Vec<f64> = usual.iter().map(|s| long(s).atan().to_degrees()).collect();
        leans.sort_by(f64::total_cmp);
        let at = |share: f64| leans[(share * leans.len() as f64) as usize];
        assert!((1. ..3.).contains(&at(0.5)), "{}", at(0.5));
        assert!((4. ..12.).contains(&at(0.97)), "{}", at(0.97));
        // Neighbours lean to the same side, those far apart do not.
        let same = |near: bool| {
            let pairs = usual.iter().enumerate().flat_map(|(i, a)| {
                let with = usual[i + 1..].iter();
                with.filter(move |b| (between(a.at, b.at) < 5.) == near)
                    .map(move |b| a.leans[0] * b.leans[0] + a.leans[1] * b.leans[1])
            });
            let (sum, count) = pairs.fold((0., 0.), |(sum, n), v| (sum + v, n + 1.));
            sum / count
        };
        assert!(
            same(true) > 4. * same(false).abs(),
            "{} {}",
            same(true),
            same(false)
        );
        assert!(odd(&pines(4.)) > 0.5);
        // One that is drawn leaning has its foot where it stood.
        assert!(usual.iter().all(|s| s.turn().is_normalized()));
    }
    #[test]
    fn as_many_as_asked_and_never_too_close() {
        for stems in [20., 80., 400., 1200.] {
            let (all, hectares) = stands(&even(stems), 6);
            let got = all.len() as f64 / hectares;
            assert!((got / stems - 1.).abs() < 0.2, "{got} for {stems}");
            let near = all.iter().enumerate();
            let near = near.flat_map(|(i, a)| all[..i].iter().map(|b| between(a.at, b.at)));
            // Across the borders of tiles too.
            assert!(near.fold(f64::INFINITY, f64::min) >= distance(stems, 1.).0);
        }
    }
    #[test]
    fn a_wood_has_storeys_that_keep_off_one_another() {
        let tall = || Layer::new(vec![(&PINE, 1.)], 60., 140.);
        let low = || Layer {
            even: 0.2,
            open: 1.,
            ..Layer::new(vec![(&SPRUCE, 1.)], 900., 12.)
        };
        let (all, hectares) = stands(&wood(move || vec![tall(), low()]), 5);
        let of =
            |name: &str| -> Vec<_> { all.iter().filter(|s| s.tree.kind.name == name).collect() };
        let (pines, spruces) = (of("Scots pine"), of("Norway spruce"));
        assert!((pines.len() as f64 / hectares / 60. - 1.).abs() < 0.25);
        // A few of the small ones had no room.
        let left = spruces.len() as f64 / hectares / 900.;
        assert!((0.6..1.05).contains(&left), "{left}");
        for p in &pines {
            let least = spruces.iter().map(|s| between(p.at, s.at));
            assert!(least.fold(f64::INFINITY, f64::min) > 1.5);
        }
        // Clumps: more of them have a close neighbour than on an even plot.
        let close = |all: &[&Stem]| {
            let near = |a: &&Stem| {
                all.iter()
                    .any(|b| b.name != a.name && between(a.at, b.at) < 1.2)
            };
            all.iter().filter(|a| near(a)).count() as f64 / all.len() as f64
        };
        let (plot, _) = stands(&even(900.), 5);
        let plot = close(&plot.iter().collect::<Vec<_>>());
        assert!(close(&spruces) > plot + 0.1, "{} {plot}", close(&spruces));
        let mut names: Vec<_> = all.iter().map(|s| s.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all.len());
    }
    #[test]
    fn dead_trees_lose_their_tops_or_rest_on_others() {
        let dying = || Layer {
            dead: 1.,
            ..Layer::new(vec![(&SPRUCE, 1.), (&BIRCH, 1.)], 300., 45.)
        };
        let tall = || Layer::new(vec![(&PINE, 1.)], 200., 90.);
        let (all, _) = stands(&wood(move || vec![tall(), dying()]), 4);
        let dead: Vec<_> = all.iter().filter(|s| s.tree.dead > 0.).collect();
        let share = |of: &dyn Fn(&Tree) -> bool| {
            dead.iter().filter(|s| of(&s.tree)).count() as f64 / dead.len() as f64
        };
        let (broken, rest) = (share(&Tree::is_broken), share(&Tree::rests));
        assert!((0.3..0.8).contains(&broken), "{broken}");
        assert!((0.03..0.3).contains(&rest), "{rest}");
        // The slope of one that rests points to a stem.
        for s in dead.iter().filter(|s| s.tree.rests()) {
            let way = [s.yaw.cos(), -s.yaw.sin()];
            assert!(all.iter().filter(|p| p.tree.dead == 0.).any(|p| {
                let [x, _, z] = p.at.relative_to(s.at);
                let far = x.hypot(z);
                far < 3.4 && (x * way[0] + z * way[1]) / far > 0.999
            }));
        }
    }
    #[test]
    fn crowns_get_shorter_little_by_little_into_a_wood() {
        let mean = |stems: f64| {
            let (all, _) = stands(&even(stems), 6);
            let bare = |s: &Stem| s.tree.crown_base() / s.tree.grew();
            all.iter().map(bare).sum::<f64>() / all.len() as f64
        };
        let all = [40., 100., 160., 220., 280., 340., 450.].map(mean);
        for w in all.windows(2) {
            assert!(w[1] > w[0] - 0.04 && w[1] - w[0] < 0.2, "{all:?}");
        }
        assert!(all[0] < 0.2 && all[6] > 0.4, "{all:?}");
    }
    #[test]
    fn a_rule_draws_the_edge() {
        let wood = even(400.);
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
