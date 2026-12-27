//! Stones as a glacier left them.
use super::{Kind, Thing};
use std::{
    array::from_fn,
    collections::BTreeMap,
    f64::consts::{PI, TAU},
    thread,
};

fn bumps([x, z]: [f64; 2], size: f64, salt: u64) -> f64 {
    let post = |x: i64, z: i64| {
        let mut h = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ (z as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
            ^ salt;
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (h ^ (h >> 31)) as f64 / u64::MAX as f64 * 2. - 1.
    };
    let smooth = |t: f64| t * t * (f64::from(3) - 2. * t);
    let [(i, u), (j, v)] = [x, z].map(|p| {
        let (p, whole) = (p / size, (p / size).floor());
        (whole as i64, smooth((p - whole).clamp(0., 1.)))
    });
    let row = |j| {
        let [a, b] = from_fn(|k| post(i + k as i64, j));
        a + (b - a) * u
    };
    let (a, b) = (row(j), row(j + 1));
    a + (b - a) * v
}

/// How many stones lie around a place, and how big they get.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strewn {
    /// On 100 m², from [`LEAST`] on. Boreal woods have 1 to 5.
    pub stones: f64,
    /// Across the longest side of the largest, m.
    pub largest: f64,
}
/// The longest side of the smallest stone, m. Smaller ones belong to the floor of a wood
/// and are no bodies.
pub const LEAST: f64 = 0.3;
/// So many times as many are larger than half of a size as are larger than it, as a power
/// of two. Broken rock has 2.58 in a volume (Turcotte 1986, J. Geophys. Res. 91) and till
/// about 2.9 (Hooke and Iverson 1995, Geology 23). A stone shows at the surface with a
/// chance that grows with its size, which takes 1 away.
const FRACTAL: f64 = 1.9;
/// Side of a field that draws its stones by itself, m.
const FIELD: f64 = 10.;
/// Around a stone larger than this lie pieces of it, m.
const PARENT: f64 = 0.9;
/// So many of them on average.
const PIECES: f64 = 2.5;
/// Share of its height that is below the ground.
const SUNK: [f64; 2] = [0.15, 0.6];

/// SplitMix64.
struct Dice(u64);
impl Dice {
    fn new(parts: [i64; 3]) -> Self {
        let mut dice = Self(0x0057_09e5);
        for part in parts {
            dice.0 ^= part as u64;
            dice.0 = dice.next();
        }
        dice
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut h = self.0;
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        h ^ (h >> 31)
    }
    /// From 0 up to 1.
    fn roll(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
    fn between(&mut self, [low, high]: [f64; 2]) -> f64 {
        low + (high - low) * self.roll()
    }
    fn size(&mut self, largest: f64) -> f64 {
        let [most, least] = [LEAST, largest.max(LEAST)].map(|d| d.powf(-FRACTAL));
        (most - self.roll() * (most - least)).powf(-1. / FRACTAL)
    }
}

/// The share of the stones that are larger than a size, where none is larger than another.
fn over(size: f64, largest: f64) -> f64 {
    let [least, size, largest] = [LEAST, size, largest].map(|d| d.powf(-FRACTAL));
    ((size - largest) / (least - largest).max(1e-9)).clamp(0., 1.)
}

/// Spread stones over a rectangle, from its lowest corner to its highest. `lies` says what
/// is around a place, or nothing where none may lie: on a road, below a ship, where another
/// thing stands. The same seed gives the same stones, and a larger rectangle changes only
/// those near the old edge.
pub fn strewn(
    kinds: &[&'static Kind],
    seed: u64,
    [low, high]: [[f64; 2]; 2],
    lies: impl Fn([f64; 2]) -> Option<Strewn> + Sync,
) -> Vec<Thing> {
    let field = |v: f64| (v / FIELD).floor() as i64;
    // A map may ask much for each place, and it has thousands of fields.
    const HANDS: usize = 4;
    let rows: Vec<i64> = (field(low[0])..=field(high[0])).collect();
    let part = |rows: &[i64]| {
        let mut wanted = vec![];
        for i in rows {
            for k in field(low[1])..=field(high[1]) {
                draw(kinds, [*i, k], seed, &lies, &mut wanted);
            }
        }
        wanted
    };
    let mut wanted: Vec<Thing> = thread::scope(|all| {
        let parts: Vec<_> = rows
            .chunks(rows.len().div_ceil(HANDS).max(1))
            .map(|rows| all.spawn(|| part(rows)))
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().expect("the rule for stones panicked"))
            .collect()
    });
    wanted.retain(|t| (0..2).all(|k| (low[k]..high[k]).contains(&t.at[k])));
    // The larger ones lay there first. Two of one size do not depend on who came first.
    let size = |t: &Thing| t.kind.body().wide * t.scale;
    wanted.sort_by(|a, b| {
        (size(b).total_cmp(&size(a)))
            .then(a.at[0].total_cmp(&b.at[0]))
            .then(a.at[1].total_cmp(&b.at[1]))
    });
    let mut laid: Vec<Thing> = vec![];
    let mut near: BTreeMap<[i64; 2], Vec<usize>> = BTreeMap::new();
    let most = wanted.first().map_or(1., &size);
    let square = |at: [f64; 2]| at.map(|v| (v / (2. * most)).floor() as i64);
    for thing in wanted {
        let [i, k] = square(thing.at);
        let around = (i - 1..=i + 1).flat_map(|i| (k - 1..=k + 1).map(move |k| [i, k]));
        let free = around
            .filter_map(|s| near.get(&s))
            .flatten()
            .map(|&o| &laid[o])
            .all(|o| {
                let far = (o.at[0] - thing.at[0]).hypot(o.at[1] - thing.at[1]);
                far > size(o) + size(&thing)
            });
        if free {
            near.entry([i, k]).or_default().push(laid.len());
            laid.push(thing);
        }
    }
    laid
}
/// The stones that want to lie in one field.
fn draw(
    kinds: &[&'static Kind],
    [i, k]: [i64; 2],
    seed: u64,
    lies: &(impl Fn([f64; 2]) -> Option<Strewn> + Sync),
    wanted: &mut Vec<Thing>,
) {
    let mut dice = Dice::new([seed as i64, i, k]);
    // Till comes in heaps with bare ground between them. The mean of the power is 1.41.
    let heaps = |at: [f64; 2]| {
        (1.6 * bumps(at, 13., seed ^ 71) + 1.1 * bumps(at, 5., seed ^ 72)).exp() / 1.41
    };
    const HEAP: f64 = 4.5;
    let corner = [i, k].map(|v| v as f64 * FIELD);
    let posts = [[0.5, 0.5], [0.1, 0.1], [0.1, 0.9], [0.9, 0.1], [0.9, 0.9]];
    let most = posts
        .iter()
        .filter_map(|p| lies([corner[0] + p[0] * FIELD, corner[1] + p[1] * FIELD]))
        .map(|s| s.stones)
        .fold(0., f64::max);
    // The rule may have a little more in between.
    let most = 1.5 * most;
    // Each of these stays with the chance that its own place gives it.
    let tries = (most * HEAP / 1.5).ceil();
    for _ in 0..tries as usize {
        let at = corner.map(|c| c + FIELD * dice.roll());
        let (stays, turns) = (dice.roll(), dice.next());
        let heap = heaps(at);
        // Most are out already, without a question to the map.
        if stays * tries > most * heap {
            continue;
        }
        let Some(here) = lies(at) else { continue };
        // The pieces around the larger ones count, too.
        let own = here.stones.min(most) / (1. + PIECES * over(PARENT, here.largest));
        if stays * tries > own * heap {
            continue;
        }
        let mut own = Dice(turns);
        let size = own.size(here.largest);
        wanted.push(stone(kinds, at, size, &mut own));
        if size < PARENT {
            continue;
        }
        for _ in 0..own.between([1., 2. * PIECES]) as usize {
            let (way, piece) = (TAU * own.roll(), own.size(0.4 * size));
            let far = size * own.between([0.55, 1.6]);
            let at = [at[0] + far * way.sin(), at[1] + far * way.cos()];
            if lies(at).is_some() {
                wanted.push(stone(kinds, at, piece, &mut own));
            }
        }
    }
}
/// One of about this size, on its long side as the file has it.
fn stone(kinds: &[&'static Kind], at: [f64; 2], size: f64, dice: &mut Dice) -> Thing {
    let across = |k: &Kind| 2. * k.body().wide;
    // Of those that need the least change of size, or a boulder would show the grain of a
    // cobble.
    let off = |k: &Kind| (size / across(k)).ln().abs();
    let best = kinds.iter().map(|k| off(k)).fold(f64::INFINITY, f64::min);
    let fits: Vec<_> = kinds.iter().filter(|k| off(k) < best + 0.45).collect();
    let kind = fits[(dice.roll() * fits.len() as f64) as usize];
    let scale = size / across(kind);
    let lean = [0; 2].map(|_| dice.between([-0.1, 0.1]));
    Thing::new(kind, at, dice.between([-PI, PI]))
        .scaled(scale)
        .leaning(lean)
        .sunk(dice.between(SUNK) * kind.body().high * scale)
}
