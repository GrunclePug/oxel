//! Water in three dimensions behind what stirs it, for as long as it is lively. A
//! tile that is calm, old or left behind ends. It hands its foam and its bubbles,
//! little by little as it nears its end, to whoever keeps the water around, and its
//! momentum at the end.
use crate::{
    block::{Block, CALM},
    carry::*,
    cells::*,
    foam::{FINER, WIDE},
    shares::{SQUARES, Shares, between, ease},
};
use std::time::Instant;

/// Tiles that stay from one step to the next, 1024 cells each. Those furthest from
/// what stirs the water end first.
pub const MOST: usize = 64;
/// Metres from what stirs the water at which a tile ends at the latest, and
/// seconds after it was stirred last. The small eddies have turned over by then,
/// and what is left moves flat and slowly.
pub const REACH: f32 = 7.;
const LASTS: f32 = 3.;
/// Share of its way to the end after which a tile begins to hand on its foam.
const HANDS: f32 = 0.6;

/// What [`Race::spent`] counts apart, beside the parts of its water: ending tiles
/// and the picture.
pub const AROUND: [&str; 2] = ["end", "picture"];

pub struct Race {
    pub water: Block,
    /// How far on its way the first tile was that had to go for want of room.
    edge: f32,
    /// Seconds spent on each of [`AROUND`].
    pub spent: [f64; AROUND.len()],
}

/// Something of the water that no tile keeps any more, for whoever keeps the
/// water around.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Over {
    /// Place along x and z, m.
    pub at: [f64; 2],
    /// Over density, m⁴/s.
    pub impulse: [f64; 3],
    /// Layers of bubbles times their area, m², and that times the way along x
    /// and z that they have come since they were born, m³.
    pub foam: f64,
    pub came: [f64; 2],
    /// Air under water in coarse and in fine bubbles, m³, see [`crate::air::SIZE`],
    /// and that times its depth, m⁴.
    pub air: [f64; 2],
    pub depth: f64,
    /// Speed of the surface along x and z times its area, m³/s.
    pub swirl: [f64; 2],
}

/// How far water has come on its way to the end, which is at 1: by its distance
/// from the nearest of `around`, and by the time since it was stirred.
fn way([x, z]: [f64; 2], since: f32, around: &[[f64; 2]]) -> f32 {
    let far = around
        .iter()
        .map(|a| (a[0] - x).hypot(a[1] - z))
        .fold(f64::INFINITY, f64::min);
    let far = if far.is_finite() { far as f32 } else { 0. };
    (far / REACH).max(since / LASTS)
}
/// What a tile keeps on its way to the end, from 1 down to 0.
fn keeps(way: f32) -> f32 {
    1. - ease((way - HANDS) / (1. - HANDS))
}

impl Race {
    /// Of cells this wide, 16 to a column.
    pub fn new(cell: f64) -> Self {
        Self {
            water: Block::new(cell, 16),
            edge: f32::INFINITY,
            spent: Default::default(),
        }
    }
    /// Takes what the tiles had to give up since the last time.
    pub fn take_over(&mut self) -> Vec<Over> {
        std::mem::take(&mut self.water.over)
    }
    pub fn rests(&self) -> bool {
        self.water.map.is_empty()
    }
    /// Moves all on by `dt` seconds. `around` are the places that stir the water.
    /// Its bed is what [`Block::dig`] has read before.
    pub fn advance(
        &mut self,
        dt: f64,
        around: &[[f64; 2]],
        stir: impl FnMut(&mut Block, f64, f64),
    ) {
        let water = &mut self.water;
        water.advance(dt, stir);
        let begin = Instant::now();
        water.lose_spill();
        let (width, edge) = (water.width(), self.edge.min(1.));
        water.tend(dt, &|tile, since| {
            way(tile.map(|v| (f64::from(v) + 0.5) * width), since, around) < edge
        });
        let (ways, edge) = water.ways(around);
        self.edge = edge;
        water.end(&water.gone(&ways));
        // Every tile finds out what it keeps now, and hands on the rest.
        let mut now = vec![[0.; 2]; water.map.len()];
        for &place in &water.map.live {
            let place = place as usize;
            now[place] = [1. - ease(water.calm[place] / CALM), keeps(ways[place])];
        }
        for n in 0..water.map.live.len() {
            let place = water.map.live[n];
            let now = Shares::new(&water.map.near[place as usize], &now);
            if now != water.shares[place as usize]
                || water.handed[place as usize]
                    .iter()
                    .flatten()
                    .any(|v| *v != 0.)
            {
                water.hand(place, now);
            }
        }
        self.spent[0] += begin.elapsed().as_secs_f64();
    }
}

impl Block {
    pub(crate) fn middle(&self, place: u32) -> [f64; 2] {
        self.map.at[place as usize].map(|v| (f64::from(v) + 0.5) * self.width())
    }
    /// How far each tile has come on its way, by its place. Whoever is at 1 ends. Then
    /// how far the first one is that finds no room.
    fn ways(&self, around: &[[f64; 2]]) -> (Vec<f32>, f32) {
        let mut order: Vec<(f32, u32)> = self
            .map
            .live
            .iter()
            .map(|&p| (way(self.middle(p), self.since[p as usize], around), p))
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut ways = vec![0f32; self.map.len()];
        for (n, &(way, place)) in order.iter().enumerate() {
            ways[place as usize] = way.max(n as f32 / MOST as f32);
        }
        (ways, order.get(MOST).map_or(f32::INFINITY, |o| o.0))
    }
    /// Tiles that are there, or have been calm for long.
    fn gone(&self, ways: &[f32]) -> Vec<u32> {
        self.map
            .live
            .iter()
            .copied()
            .filter(|&p| ways[p as usize] >= 1. || self.calm[p as usize] >= CALM)
            .collect()
    }
    /// Lets go of tiles and hands on all that they still hold.
    fn end(&mut self, gone: &[u32]) {
        let volume = self.cell.powi(3);
        for &place in gone {
            self.hand(place, Shares::NONE);
            let columns = first(place)..first(place) + AREA;
            let sum = |q: &Vec<Col>| {
                q[columns.clone()]
                    .iter()
                    .flat_map(|c| c.0)
                    .map(f64::from)
                    .sum::<f64>()
                    * volume
            };
            let impulse = std::array::from_fn(|k| sum(&self.q[k]));
            self.over.push(Over {
                at: self.middle(place),
                impulse,
                ..Over::default()
            });
        }
        self.drop_tiles(gone);
    }
    /// Hands on foam and air as a tile keeps less of them, and the foam that has come
    /// to where it keeps less. When its shares rise again nothing comes back.
    fn hand(&mut self, place: u32, now: Shares) {
        /// Cells of the foam and of the water along one square.
        const SPOTS: usize = WIDE / SQUARES;
        const COLUMNS: usize = SIDE / SQUARES;
        let tile = place as usize;
        let was = std::mem::replace(&mut self.shares[tile], now);
        let least = std::array::from_fn(|n| now.stays[n].min(self.least[tile][n]));
        let before = std::mem::replace(&mut self.least[tile], least);
        let handed = std::mem::replace(&mut self.handed[tile], [[0.; 3]; SQUARES * SQUARES]);
        // Share of what is there that goes at a place in the tile.
        let goes = |[x, z]: [f32; 2]| (1. - now.matter(x, z) / was.matter(x, z).max(1e-6)).max(0.);
        let middle = |i: usize, of: usize| (i as f32 + 0.5) / of as f32;
        let (low, cell) = (self.low, self.cell);
        let (spot, column, volume) = ((cell / FINER as f64).powi(2), cell.powi(2), cell.powi(3));
        let corner = self.map.at[tile].map(|v| f64::from(v) * self.width());
        let wide = self.width() / SQUARES as f64;
        let height = &mut self.height[first(place)..][..AREA];
        for (square, handed) in handed.into_iter().enumerate() {
            let from = [square % SQUARES, square / SQUARES];
            let [foam, x, z] = handed.map(|v| f64::from(v) * spot);
            let at = std::array::from_fn(|k| corner[k] + (from[k] as f64 + 0.5) * wide);
            let mut over = Over {
                at,
                foam,
                came: [x, z],
                ..Over::default()
            };
            for i in 0..SPOTS * SPOTS {
                let (x, z) = (from[0] * SPOTS + i % SPOTS, from[1] * SPOTS + i / SPOTS);
                let goes = goes([middle(x, WIDE), middle(z, WIDE)]);
                let foam = &mut self.foam[tile][z * WIDE + x];
                let gone = foam.map(|f| f64::from(f * goes) * spot);
                over.foam += gone[0];
                over.came = [over.came[0] + gone[1], over.came[1] + gone[2]];
                foam.iter_mut().for_each(|f| *f *= 1. - goes);
            }
            for i in 0..COLUMNS * COLUMNS {
                let (x, z) = (
                    from[0] * COLUMNS + i % COLUMNS,
                    from[1] * COLUMNS + i / COLUMNS,
                );
                let at = [middle(x, SIDE), middle(z, SIDE)];
                let goes = goes(at);
                let own = first(place) + z * SIDE + x;
                for (air, q) in over.air.iter_mut().zip(&mut self.q[AIR..]) {
                    for y in low..TALL {
                        let gone = q[own][y] * goes;
                        q[own][y] -= gone;
                        *air += f64::from(gone) * volume;
                        over.depth += f64::from(gone) * volume * ((TALL - y) as f64 - 0.5) * cell;
                        // It no longer lifts the water over it.
                        height[z * SIDE + x] -= gone * cell as f32;
                    }
                }
                // All shares of its speed add up to 1 by its end.
                let share =
                    f64::from(between(&before, at[0], at[1]) - between(&least, at[0], at[1]));
                for (swirl, k) in over.swirl.iter_mut().zip([0, 2]) {
                    *swirl += f64::from(self.q[k][own][TALL - 1]) * column * share;
                }
            }
            if over
                != (Over {
                    at,
                    ..Over::default()
                })
            {
                self.over.push(over);
            }
        }
    }
    /// What left through the rims and the surface, and what the pressure gave to the
    /// water behind the rims, goes to whoever keeps the water outside.
    fn lose_spill(&mut self) {
        let volume = self.cell.powi(3);
        for n in 0..self.map.live.len() {
            let place = self.map.live[n];
            let (mut sum, mut depth) = ([0.; FIELDS], 0.);
            for (i, q) in self.spill[place as usize * SPILL..][..SPILL]
                .iter_mut()
                .enumerate()
            {
                // Nearly all are empty, and bits are quickly compared.
                if q.iter().fold(0, |a, v| a | v.to_bits()) != 0 {
                    let field = i % FIELDS;
                    sum[field] += q.iter().map(|v| f64::from(*v)).sum::<f64>() * volume;
                    if field >= AIR {
                        depth += q
                            .iter()
                            .enumerate()
                            .map(|(y, v)| f64::from(*v) * ((TALL - y) as f64 - 0.5))
                            .sum::<f64>()
                            * volume
                            * self.cell;
                    }
                    *q = Col::ZERO;
                }
            }
            for (i, q) in self.leans[place as usize * RIMS..][..RIMS]
                .iter_mut()
                .enumerate()
            {
                sum[i / SIDE * 2] += q.iter().map(|v| f64::from(*v)).sum::<f64>() * volume;
                *q = Col::ZERO;
            }
            let [x, z] =
                std::mem::take(&mut self.above[place as usize]).map(|v| f64::from(v) * volume);
            sum = [sum[0] + x, sum[1], sum[2] + z, sum[3], sum[4]];
            let bed = std::mem::take(&mut self.bed[place as usize]);
            self.books.bed =
                std::array::from_fn(|k| self.books.bed[k] + f64::from(bed[k]) * volume);
            if sum == [0.; FIELDS] {
                continue;
            }
            let [x, y, z, coarse, fine] = sum;
            self.over.push(Over {
                at: self.middle(place),
                impulse: [x, y, z],
                air: [coarse, fine],
                depth,
                ..Over::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: f64 = 1. / 60.;

    /// Ticks of something that pushes water aft with 6 kN and lets 0.12 m³ of air a
    /// second into it, on its way along z at `speed`.
    fn run(
        race: &mut Race,
        speed: f64,
        ticks: std::ops::Range<usize>,
        mut seen: impl FnMut(&mut Race),
    ) {
        for n in ticks {
            let z = speed * TICK * n as f64;
            race.water.wake(0., z, 0.6);
            race.advance(TICK, &[[0., z]], |b, from, to| {
                for i in 0..20 {
                    let a = i as f64;
                    b.push(&[(
                        [
                            0.5 * a.sin(),
                            -0.3 + 0.1 * a.cos(),
                            z + 0.3 * (1.7 * a).sin(),
                        ],
                        [2e-3 * a.cos(), 0., -5e-3].map(|j| j * (to - from)),
                    )]);
                    b.blow([0.5 * a.sin(), -0.3, z], i % 2, 1e-4 * (to - from));
                }
            });
            seen(race);
        }
    }
    /// Until nothing is left of it.
    fn rest(race: &mut Race, mut seen: impl FnMut(&mut Race)) {
        while !race.rests() {
            race.advance(TICK, &[], |_, _, _| ());
            seen(race);
        }
    }

    #[test]
    fn a_race_never_has_more_tiles_than_it_may() {
        for speed in [0., 3., 17.] {
            run(&mut Race::new(0.07), speed, 0..240, |race| {
                let b = &race.water;
                let ends = b
                    .map
                    .live
                    .iter()
                    .map(|&p| b.middle(p)[1])
                    .fold([f64::MAX, f64::MIN], |a, z| [a[0].min(z), a[1].max(z)]);
                assert!(
                    b.map.live.len() <= MOST,
                    "{} tiles at {speed} m/s",
                    b.map.live.len()
                );
                assert!(
                    ends[1] - ends[0] <= 2. * f64::from(REACH) + 1.,
                    "{ends:.1?} m at {speed} m/s"
                );
            });
        }
    }

    #[test]
    fn all_air_is_in_the_water_or_risen_or_handed_on() {
        let mut race = Race::new(0.07);
        let (mut air, mut foam) = (0., 0.);
        let mut take = |race: &mut Race| {
            for o in race.take_over() {
                air += o.air[0] + o.air[1];
                foam += o.foam;
            }
        };
        run(&mut race, 12., 0..120, &mut take);
        rest(&mut race, &mut take);
        let books = race.water.books;
        assert_eq!(books.faults, 0);
        let [came, went] = [books.blown + books.torn, books.surfaced + air];
        assert!(
            (went / came - 1.).abs() < 0.01,
            "{came} m³ came, {went} went"
        );
        assert!(foam > 1., "{foam} m² of foam");
    }

    /// Deep down, where the surface heaves, and on a beach that takes its share.
    #[test]
    fn every_push_is_in_the_water_or_handed_on() {
        for (high, much, slope) in [(-0.6, 1., 0.), (-0.25, 5., 0.), (-0.25, 5., 0.25)] {
            let mut race = Race::new(0.07);
            let (mut pushed, mut left) = ([0.; 3], [0.; 3]);
            for n in 0..90 {
                let z = 6. * TICK * n as f64;
                race.water.wake(0., z, 0.4);
                race.water
                    .dig(&|x, _| if slope > 0. { 0.7 - slope * x } else { 4. });
                race.advance(TICK, &[[0., z]], |b, from, to| {
                    let j = [2e-4, 1e-4, -1e-3].map(|j| j * much * (to - from));
                    let all: Vec<_> = (0..20)
                        .map(|i| {
                            (
                                [0.2 * f64::from(i).sin(), high, z + 0.2 * f64::from(i).cos()],
                                j,
                            )
                        })
                        .collect();
                    let taken = b.push(&all);
                    pushed = std::array::from_fn(|k| pushed[k] + taken[k]);
                });
                for o in race.take_over() {
                    left = std::array::from_fn(|k| left[k] + o.impulse[k]);
                }
            }
            let (held, bed) = (race.water.impulse(), race.water.books.bed);
            for k in [0, 2] {
                let lost = (pushed[k] - held[k] - left[k] - bed[k / 2]) / pushed[2];
                assert!(
                    lost.abs() < 0.005,
                    "axis {k}, {high} m, slope {slope}: {lost:.4} lost of {pushed:?}, {held:?} in the water, {left:?} handed on, {bed:?} to the bed"
                );
            }
        }
    }

    /// What leaves at once would jump from one picture to the next, while the blades
    /// turn and after they have stopped.
    #[test]
    fn foam_goes_on_little_by_little() {
        let mut race = Race::new(0.07);
        let (mut most, mut all) = (0f64, 0.);
        let mut take = |race: &mut Race| {
            let now = race.take_over().iter().map(|o| o.foam).sum::<f64>();
            (most, all) = (most.max(now), all + now);
        };
        run(&mut race, 12., 0..120, &mut take);
        rest(&mut race, &mut take);
        assert!(
            all > 1. && most < 0.05 * all,
            "{most:.3} of {all:.3} m² in one tick"
        );
    }

    /// One that came for a neighbour and ends in the same tick would come again
    /// in the next.
    #[test]
    fn tiles_that_ended_stay_away() {
        let mut came = std::collections::BTreeMap::<[i32; 2], usize>::new();
        let mut before: Vec<[i32; 2]> = vec![];
        run(&mut Race::new(0.07), 0., 0..360, |race| {
            let map = &race.water.map;
            let now: Vec<[i32; 2]> = map.live.iter().map(|&p| map.at[p as usize]).collect();
            for tile in now.iter().filter(|t| !before.contains(t)) {
                *came.entry(*tile).or_default() += 1;
            }
            before = now;
        });
        let most = came.values().max().copied().unwrap_or(0);
        assert!(most < 20, "a tile came {most} times in 360 ticks");
    }
}
