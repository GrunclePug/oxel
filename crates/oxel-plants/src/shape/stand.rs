//! The stem of one tree: where its middle is, how thick it is and how its foot
//! spreads. Whoever fells a tree reads the same as whoever draws it.
use super::array::*;
use crate::{
    forest::PLAIN,
    math::{Draw, PI},
    species::Tree,
};

/// Bits that depend on nothing but the arguments.
pub fn hash(seed: u32, index: u32) -> u64 {
    let mut x = ((seed as u64) << 32 | index as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}
/// An even number from 0 to 1.
pub fn dice(seed: u32, index: u32) -> f64 {
    (hash(seed, index) >> 11) as f64 / (1u64 << 53) as f64
}
/// Up if there is no direction.
pub fn unit(a: V3) -> V3 {
    let long = norm(a);
    if long < 1e-9 {
        return [0., 1., 0.];
    }
    scale(a, 1. / long)
}
/// 0 below `from` and 1 above `to`, without a kink.
pub fn smooth(from: f64, to: f64, x: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// How far a stem strays from a straight line, in shares of its height.
struct Line {
    /// Its lean as a slope, how far it bends one way and how far it winds.
    lean: f64,
    bends: f64,
    winds: f64,
    /// So many times on its way up.
    turns: f64,
    /// How far its foot is set back, where a seedling was laid over and rose again.
    foot: f64,
}
/// Of eye and hand, after photographs of stands.
fn line(shape: &str) -> Line {
    let l = |lean, bends, winds, turns, foot| Line {
        lean,
        bends,
        winds,
        turns,
        foot,
    };
    match shape {
        "spruce" => l(0.010, 0.006, 0.002, 1.5, 0.002),
        "pine" => l(0.022, 0.022, 0.009, 1.8, 0.010),
        "birch" => l(0.035, 0.035, 0.008, 1.7, 0.014),
        "oak" => l(0.030, 0.026, 0.011, 2.0, 0.012),
        "palm" => l(0.030, 0.090, 0., 1., 0.),
        _ => l(0.080, 0.090, 0.010, 1.5, 0.),
    }
}
/// What befell a tree that grew unlike most. Two of the [`looks`](crate::forest::looks) have it,
/// so few shapes show it and many trees do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fate {
    /// It lost its leader once, and a side shoot took over. It has a kink there, and its foot
    /// is swept.
    Crooked,
    /// Two leaders went on from there.
    Forked,
}
impl Fate {
    fn of(tree: &Tree, looks: u32) -> Option<Self> {
        let may = tree.dead == 0. && tree.may_be_odd();
        match looks.checked_sub(PLAIN).filter(|_| may)? {
            0 => Some(Self::Forked),
            1 => Some(Self::Crooked),
            _ => None,
        }
    }
}
/// Two stems from one foot.
#[derive(Clone, Copy, Debug)]
struct Fork {
    /// Height of the crotch, m, the way from the first to the second, and how far apart their
    /// tops are, m.
    from: f64,
    way: [f64; 2],
    apart: f64,
}
/// How high the second one is over the first.
const SECOND: f64 = 0.94;
/// A root that runs out from the foot.
#[derive(Clone, Copy, Debug)]
pub struct Root {
    pub way: f64,
    /// How much it widens the foot, in radii of the stem.
    pub swells: f64,
    /// How far it runs, m, and the share of that after which its back is in the ground.
    pub long: f64,
    pub dives: f64,
    /// Whether it comes up once more.
    pub again: bool,
}

/// One tree in metres, with the foot of the stem at the origin.
pub struct Stand {
    pub tree: Tree,
    pub seed: u32,
    /// Foot of the crown and its radius, m.
    pub base: f64,
    pub radius: f64,
    /// The ways, X and Z, in which the stem leans, bends and winds, in shares of its height.
    lean: [f64; 2],
    bends: [f64; 2],
    winds: [f64; 2],
    foot: [f64; 2],
    /// The height of its kink as a share, and how far it goes aside there.
    kink: (f64, [f64; 2]),
    fork: Option<Fork>,
    turns: f64,
    phase: f64,
    /// So many stems of one size share the wood of a shrub.
    pub canes: usize,
    pub roots: Vec<Root>,
}
impl Stand {
    pub fn new(tree: &Tree, seed: u32) -> Self {
        let shape = tree.kind.shape;
        let mut draw = Draw(hash(seed, 1));
        let mut line = line(shape);
        let fate = Fate::of(tree, seed);
        let crooked = fate == Some(Fate::Crooked);
        if crooked {
            let more = if shape == "spruce" { 5. } else { 2.4 };
            line.lean *= 1.5;
            line.bends *= more;
            line.winds *= more;
            line.foot *= 3.;
        }
        let mut way = |much: f64| {
            let (s, c) = (2. * PI * draw.next()).sin_cos();
            // Nobody would see it on one that is crooked only by a little.
            let least = if crooked { 0.9 } else { 0.35 };
            let much = much * (least + (1.3 - least) * draw.next());
            [much * c, much * s]
        };
        let (mut lean, bends, winds) = (way(line.lean), way(line.bends), way(line.winds));
        if tree.rests() {
            // On a neighbour that stands in the direction of X, see `grove`.
            lean = [Tree::RESTS, 0.];
        }
        let mut apart = Draw(hash(seed, 2));
        let mut aside = |much: f64| {
            let (s, c) = (2. * PI * apart.next()).sin_cos();
            [much * c, much * s]
        };
        let foot = aside(line.foot);
        let kink = aside(if crooked { 0.032 } else { 0. });
        let across = aside(1.);
        let kink = (0.2 + 0.25 * apart.next(), kink);
        let h = tree.grew();
        // Where a leader dies: a birch of many stems at its stool, a pine that moths ate at half
        // its height, a spruce near its top.
        let fork = (fate == Some(Fate::Forked)).then(|| {
            let [from, wide] = match shape {
                "spruce" => [0.60, 0.05],
                "birch" => [0.05, 0.13],
                "oak" => [0.18, 0.17],
                _ => [0.30, 0.08],
            };
            Fork {
                from: (from + 0.1 * apart.next()) * h,
                way: across,
                apart: wide * h,
            }
        });
        let shrub = shape == "hazel";
        // Four to seven, the farther out the older the tree is.
        let old = smooth(0.05, 0.6, tree.dbh);
        let spreads = match shape {
            "palm" => 0.,
            "spruce" | "oak" => 1.,
            _ => 0.75,
        };
        // Thin ones just stand in the ground.
        let count = if shrub || spreads == 0. || tree.dbh < 0.12 {
            0
        } else {
            4 + (3.99 * draw.next()) as usize
        };
        let first = 2. * PI * draw.next();
        let roots = (0..count)
            .map(|i| {
                let way = first + 2. * PI * (i as f64 + 0.85 * (draw.next() - 0.5)) / count as f64;
                let swells = spreads * (0.40 + 0.50 * old) * (0.40 + 0.90 * draw.next());
                let long = tree.dbh * (1.1 + 1.1 * draw.next());
                let dives = 0.45 + 0.25 * draw.next();
                // Spruce has all of its roots near the surface, and some of them on it.
                let again = shape == "spruce" && draw.next() < 0.4;
                let long = long * if again { 1.9 + draw.next() } else { 1. };
                Root {
                    way,
                    swells,
                    long,
                    dives,
                    again,
                }
            })
            .collect();
        Self {
            tree: *tree,
            seed,
            base: if shrub { 0. } else { tree.crown_base() },
            radius: 0.5 * tree.crown_width(),
            lean,
            bends,
            winds,
            foot,
            kink,
            fork,
            turns: line.turns * (0.8 + 0.4 * draw.next()),
            phase: 2. * PI * draw.next(),
            canes: if shrub {
                (7. + 75. * tree.dbh).clamp(8., 25.) as usize
            } else {
                1
            },
            roots,
        }
    }
    /// Several canes from the ground instead of one stem.
    pub fn shrub(&self) -> bool {
        self.canes > 1
    }
    /// The middle of the stem at a height.
    pub fn stem(&self, y: f64) -> V3 {
        self.leader(y, -0.42)
    }
    /// The same of its second leader, if it forks, and the heights at which that begins and ends.
    pub fn second(&self, y: f64) -> V3 {
        self.leader(y, 0.58)
    }
    pub fn forks(&self) -> Option<[f64; 2]> {
        let (from, to) = (self.fork?.from, SECOND * self.top());
        // One that broke off below has none.
        (to > from + 0.1).then_some([from, to])
    }
    pub fn has_kink(&self) -> bool {
        self.kink.1 != [0.; 2]
    }
    /// So thick is the second one where the first has a radius.
    pub fn second_radius(&self, y: f64) -> f64 {
        0.85 * stem_radius(self, y / SECOND)
    }
    /// The middle and the radius of its stem or of its second leader at a height.
    pub fn leader_at(&self, second: bool, y: f64) -> (V3, f64) {
        match second {
            true => (self.second(y), self.second_radius(y)),
            false => (self.stem(y), stem_radius(self, y)),
        }
    }
    pub fn is_forked_at(&self, y: f64) -> bool {
        self.forks()
            .is_some_and(|[from, to]| (from..to).contains(&y))
    }
    /// How far a place is from the nearer of its stems at that height, along X and Z.
    pub fn aside(&self, [x, y, z]: V3) -> [f64; 2] {
        let [one, other] = [self.stem(y), self.second(y)].map(|[a, _, b]| [x - a, z - b]);
        let far = |[a, b]: [f64; 2]| a.hypot(b);
        if far(other) < far(one) { other } else { one }
    }
    /// `side` is a share of how far the leaders are apart.
    fn leader(&self, y: f64, side: f64) -> V3 {
        // A top that broke off leaves the rest where it was.
        let h = self.tree.grew();
        let t = y.max(0.) / h;
        let wind = (2. * PI * self.turns * t + self.phase).sin() - self.phase.sin();
        let wind = wind * smooth(0., 0.35, t);
        let bend = if self.tree.kind.palm > 0. {
            // A palm bends near its foot and looks up again.
            smooth(-0.6, 1., t) - smooth(-0.6, 1., 0.)
        } else {
            t * t
        };
        // It rises from a foot that lies aside, goes over the kink and comes half of the way
        // back.
        let rose = 1. - (-t / 0.09).exp();
        let over = smooth(self.kink.0 - 0.05, self.kink.0 + 0.07, t)
            - 0.5 * smooth(self.kink.0 + 0.07, 1., t);
        let parted = self.fork.map_or(0., |f| {
            let up = ((y - f.from) / (h - f.from)).max(0.);
            // They turn up soon and part a little more all the way.
            side * f.apart / h * (0.7 * (1. - (-9. * up).exp()) + 0.3 * up)
        });
        let at = |k: usize| {
            h * (self.lean[k] * t
                + self.bends[k] * bend
                + self.winds[k] * wind
                + self.foot[k] * rose
                + self.kink.1[k] * over
                + parted * self.fork.map_or(0., |f| f.way[k]))
        };
        [at(0), y, at(1)]
    }
    /// Where the stem ends.
    pub fn top(&self) -> f64 {
        if self.tree.kind.palm > 0. {
            // The youngest fronds stand upright on its end.
            return self.tree.height - (0.12 * self.tree.height).min(1.);
        }
        self.tree.height
    }
    /// How round the foot still is: 1 at the ground, 0 above the roots.
    pub fn foot(&self, y: f64) -> f64 {
        (-y.max(0.) / (0.95 * self.tree.dbh).max(0.03)).exp()
    }
    /// Radius of the stem over its mean one in a direction, with roots that swell its foot
    /// and the unevenness that every stem has.
    pub fn outline(&self, y: f64, way: f64) -> f64 {
        let foot = self.foot(y);
        let swells: f64 = self
            .roots
            .iter()
            .map(|r| {
                let off = (way - r.way + PI).rem_euclid(2. * PI) - PI;
                // Narrower ridges at the ground than higher up, where they fade.
                let wide = 0.40 + 0.35 * (1. - foot);
                r.swells * (-(off / wide).powi(2)).exp()
            })
            .sum();
        let ridge = 1. + swells * foot.powf(1.3);
        // Three waves around that turn with the height.
        let y = y / self.tree.dbh.max(0.05);
        let waves = 0.018 * (2. * way + 0.21 * y + self.phase).sin()
            + 0.012 * (3. * way - 0.33 * y + 2. * self.phase).sin()
            + 0.008 * (5. * way + 0.47 * y + 3. * self.phase).sin();
        ridge * (1. + waves)
    }
}

/// Mean radius of the drawn stem, m: as the tree says at every height, wider at the foot.
pub(crate) fn stem_radius(stand: &Stand, y: f64) -> f64 {
    let tree = &stand.tree;
    let share = 1. / (stand.canes as f64).sqrt();
    let foot = 1.
        + match tree.kind.shape {
            // The bole of a coconut stands on a cone of roots.
            "palm" => 0.55 * (-y.max(0.) / 0.35).exp(),
            _ => 0.22 * stand.foot(y),
        };
    0.5 * (share * foot * tree.diameter(y)).max(0.006)
}
