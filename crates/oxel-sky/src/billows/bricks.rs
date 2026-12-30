//! What a jet leaves in wind-relative air. Only recently stirred cubes have
//! individual cells. Each cube keeps its totals even while its cells are in use.
mod payload;
use super::{Blow, Cargo, Gust, Habit, VAPORISE, Wakes};
use crate::outlook::Clouds;
pub use payload::Amounts;
use std::sync::Arc;

/// A world owns the changes. A frame may keep the previous version while
/// the next tick touches other cubes. Only changed leaves are copied.
#[derive(Clone, Debug)]
pub struct Changes {
    pub wakes: Wakes,
    /// Distinct even for two worlds restored with the same seed and revision.
    pub source: Arc<()>,
    pub bricks: Arc<Bricks>,
    // East and north travelled (m), followed by the sky clock (s).
    stamp: [f64; 3],
    offset: [f64; 3],
}

impl Changes {
    pub fn new(clock: f64) -> Self {
        Self {
            wakes: Wakes::default(),
            source: Arc::new(()),
            bricks: Arc::new(Bricks::new(RAM)),
            stamp: [0., 0., clock],
            offset: [0.; 3],
        }
    }

    /// Wind chart at the last simulation tick, including the map origin.
    pub fn stamp(&self) -> [f64; 3] {
        self.stamp
    }

    /// Reopen in a world whose weather clock may have started over.
    pub fn resume(stamp: [f64; 3], wakes: Wakes, sky: &Clouds) -> Option<Self> {
        if !stamp.into_iter().all(f64::is_finite) || !wakes.valid() {
            return None;
        }
        let mut air = Self::new(stamp[2]);
        air.wakes = wakes;
        air.stamp = stamp;
        air.anchor(sky);
        air.offset.into_iter().all(f64::is_finite).then_some(air)
    }

    /// A forecast can arrive after the world has opened under temporary weather.
    pub fn anchor(&mut self, sky: &Clouds) {
        let [east, north] = sky.pattern.moved();
        self.offset = [
            self.stamp[0] - east,
            self.stamp[1] - north,
            self.stamp[2] - sky.pattern.age(),
        ];
    }

    /// Apply once to a fresh weather sample, before locating jets or the view.
    pub fn align(&self, sky: &mut Clouds) {
        let [east, north, seconds] = self.offset;
        sky.pattern.shift([east, north]);
        sky.pattern.drift([0.; 2], seconds);
    }

    /// All engines of one tick. Neither seeing a cube nor loading a finer
    /// picture of it can stir it, age it or change what another player sees.
    pub fn step(&mut self, clouds: &Clouds, habit: &Habit, seconds: f64, blows: &[Blow]) {
        self.stir(
            clouds,
            habit,
            seconds,
            blows.iter().map(|&b| (b, Cargo::Exhaust)),
        );
    }

    /// Feed a ground blast's rolling dust skirt and central plume before
    /// [`Self::stir`] advances the wind chart clock.
    pub fn blast_dust(
        &mut self,
        clouds: &Clouds,
        habit: &Habit,
        seconds: f64,
        blow: Blow,
        kg_per_s: f64,
    ) {
        let clock = clouds.pattern.age();
        let passed = clock - self.stamp[2];
        if passed > 0. {
            let order = clouds.order();
            self.wakes
                .blast_skirt(seconds, blow, kg_per_s, |z| order.around(habit, z));
        }
    }

    /// All sources for this tick, in one wind chart. Only engine exhaust
    /// can be combined before mixing, since the others carry different loads.
    pub fn stir(
        &mut self,
        clouds: &Clouds,
        habit: &Habit,
        seconds: f64,
        sources: impl Iterator<Item = (Blow, Cargo)>,
    ) {
        let clock = clouds.pattern.age();
        let mut passed = clock - self.stamp[2];
        // Subtracting the new origin and adding it back can round down.
        // A paused forecast must not hand every live puff to the cubes.
        let error = 2. * f64::EPSILON * self.offset[2].abs().max(clock.abs());
        if passed < 0. && passed >= -error {
            passed = 0.;
        }
        let [east, north] = clouds.pattern.moved();
        self.stamp = [east, north, clock];
        let order = clouds.order();
        let around = |z| order.around(habit, z);
        if passed > 0. {
            self.wakes.gather(seconds, sources, around);
        }
        self.wakes.live(passed, around);
        for jet in self.wakes.spent(clock) {
            if (0. ..LEVELS as f64 * WIDTH).contains(&jet.blow.at[2]) {
                Arc::make_mut(&mut self.bricks).deposit(jet, clock);
            }
        }
        if self
            .bricks
            .cubes
            .iter()
            .any(|c| c.leaf.is_some() && clock - c.touched >= MIXED)
        {
            Arc::make_mut(&mut self.bricks).settle(clock);
        }
    }
}

/// Live cube pool per world, including the index and spare records.
const RAM: usize = 24 << 20;
pub const SIDE: usize = 16;
pub const WIDTH: f64 = 800.;
/// The local cloud layer. Exhaust above it belongs to the upper atmosphere.
pub const LEVELS: i64 = 16;
/// Leave room on the card for the neighbours of a disturbed cube.
pub const MAX_KEYS: usize = 240;
pub type Key = [i64; 3];

const STEP: f64 = WIDTH / SIDE as f64;
const CELLS: usize = SIDE * SIDE * SIDE;
const MIXED: f64 = 300.; // seconds without a fresh gust
const NONE: u8 = u8::MAX;
/// Heat (J), added vapour (kg), drops pushed out (kg).
// The totals and the cells need the same precision. A small engine may
// blow for many ticks into the same cell after a much larger one.
type Cell = [f64; 3];
type Leaf = [Cell; CELLS];

#[derive(Clone, Debug)]
struct Cube {
    key: Key,
    next: u8,
    touched: f64,
    revision: u64,
    total: [f64; 3],
    remainder: Cell,
    leaf: Option<usize>,
}

#[derive(Clone)]
pub struct Bricks {
    limit: usize,
    cubes: Vec<Cube>,
    heads: [u8; 256],
    leaves: Vec<Arc<Leaf>>,
    free: Vec<usize>,
    revision: u64,
}

// A short chain per bucket. The full signed coordinates identify a cube.
fn bucket([x, y, z]: Key) -> usize {
    (x as u8 ^ (y as u8).wrapping_mul(83) ^ (z as u8).wrapping_mul(149)) as usize
}

impl std::fmt::Debug for Bricks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bricks")
            .field("cubes", &self.cubes.len())
            .field("revision", &self.revision)
            .finish()
    }
}

impl Bricks {
    /// Pay for the index, spare records and free list as well as the dense cells.
    /// A small pool can still hold the coarse sums of a whole trail.
    pub fn new(budget_bytes: usize) -> Self {
        let room = budget_bytes.saturating_sub(size_of::<Self>());
        let leaf = size_of::<Leaf>() + 4 * size_of::<usize>();
        // The jet and the drops it pushes can each reach eight cubes at once.
        let spare = 15 * size_of::<Cube>();
        let fine = MAX_KEYS.min(room.saturating_sub(spare) / (leaf + size_of::<Cube>()));
        let count = MAX_KEYS.min((room - fine * leaf) / size_of::<Cube>());
        // Empty slots share one blank leaf until their first write.
        let blank = Arc::new([[0.; 3]; CELLS]);
        Self {
            limit: count,
            cubes: Vec::with_capacity(count),
            heads: [NONE; 256],
            leaves: vec![blank; fine],
            free: (0..fine).rev().collect(),
            revision: 0,
        }
    }

    /// Change counter for consumers that already have the whole map.
    pub fn generation(&self) -> u64 {
        self.revision
    }

    pub fn keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.cubes.iter().map(|cube| cube.key)
    }

    fn find(&self, key: Key) -> Option<usize> {
        let mut at = self.heads[bucket(key)];
        while at != NONE {
            let cube = &self.cubes[at as usize];
            if cube.key == key {
                return Some(at as usize);
            }
            at = cube.next;
        }
        None
    }

    pub fn revision(&self, key: Key) -> u64 {
        self.find(key).map_or(0, |i| self.cubes[i].revision)
    }

    /// Drops the heat can dry, less the water supplied, plus those blown away,
    /// kg/m³. Negative where the jet leaves drops of its own.
    #[inline]
    pub fn dry(&self, cell: Key) -> f32 {
        let Some(i) = self.find(cell.map(|c| c.div_euclid(SIDE as i64))) else {
            return 0.;
        };
        let cube = &self.cubes[i];
        let [heat, vapour, pushed] = match cube.leaf {
            Some(at) => {
                let [x, y, z] = cell.map(|c| c.rem_euclid(SIDE as i64) as usize);
                self.leaves[at][(z * SIDE + y) * SIDE + x]
            }
            None => cube.total.map(|v| v / CELLS as f64),
        };
        ((heat / VAPORISE - vapour + pushed) / (STEP * STEP * STEP)) as f32
    }

    /// The average beside the fine cells. A distant reader needs no leaf.
    pub fn coarse(&self, key: Key) -> (f32, bool) {
        let Some(i) = self.find(key) else {
            return (0., false);
        };
        let cube = &self.cubes[i];
        let [heat, vapour, pushed] = cube.total;
        (
            ((heat / VAPORISE - vapour + pushed) / (WIDTH * WIDTH * WIDTH)) as f32,
            cube.leaf.is_some(),
        )
    }

    fn mix(&mut self, i: usize) {
        let cube = &mut self.cubes[i];
        if let Some(at) = cube.leaf.take() {
            // A cloned snapshot has only the capacity of its live entries.
            if self.free.capacity() < self.leaves.len() {
                self.free.reserve_exact(self.leaves.len() - self.free.len());
            }
            self.free.push(at);
            self.revision += 1;
            cube.revision = self.revision;
        }
    }

    pub fn settle(&mut self, clock: f64) {
        for i in 0..self.cubes.len() {
            if clock - self.cubes[i].touched >= MIXED {
                self.mix(i);
            }
        }
    }

    fn oldest(&self, fine_only: bool) -> usize {
        self.cubes
            .iter()
            .enumerate()
            .filter(|(_, cube)| !fine_only || cube.leaf.is_some())
            .min_by(|(_, a), (_, b)| {
                a.leaf
                    .is_some()
                    .cmp(&b.leaf.is_some())
                    .then_with(|| a.touched.total_cmp(&b.touched))
                    .then_with(|| a.revision.cmp(&b.revision))
            })
            .expect("full pool")
            .0
    }

    fn insert(&mut self, key: Key) -> usize {
        if self.cubes.capacity() < self.limit {
            self.cubes.reserve_exact(self.limit - self.cubes.len());
        }
        let i = if self.cubes.len() == self.limit {
            let i = self.oldest(false);
            self.mix(i);
            let head = &mut self.heads[bucket(self.cubes[i].key)];
            if *head as usize == i {
                *head = self.cubes[i].next;
            } else {
                let mut before = *head as usize;
                while self.cubes[before].next as usize != i {
                    before = self.cubes[before].next as usize;
                }
                self.cubes[before].next = self.cubes[i].next;
            }
            i
        } else {
            self.cubes.len()
        };
        let cube = Cube {
            key,
            next: self.heads[bucket(key)],
            touched: 0.,
            revision: 0,
            total: [0.; 3],
            remainder: [0.; 3],
            leaf: None,
        };
        self.heads[bucket(key)] = i as u8;
        if i == self.cubes.len() {
            self.cubes.push(cube);
        } else {
            self.cubes[i] = cube;
        }
        i
    }

    fn stir(&mut self, key: Key, clock: f64) -> usize {
        let i = self.find(key).unwrap_or_else(|| self.insert(key));
        if self.cubes[i].leaf.is_none() && !self.leaves.is_empty() {
            if self.free.is_empty() {
                self.mix(self.oldest(true));
            }
            let at = self.free.pop().expect("one free leaf");
            Arc::make_mut(&mut self.leaves[at]).fill(self.cubes[i].total.map(|v| v / CELLS as f64));
            self.cubes[i].leaf = Some(at);
        }
        self.revision += 1;
        self.cubes[i].revision = self.revision;
        self.cubes[i].touched = clock;
        i
    }

    /// The gust is already at its place in the wind at this clock.
    pub fn deposit(&mut self, gust: Gust, clock: f64) {
        let Gust { blow, lasts, .. } = gust;
        if self.limit == 0
            || lasts <= 0.
            || !blow.wide.is_finite()
            || !blow
                .at
                .into_iter()
                .all(|m| (m / STEP).abs() < (1u64 << 50) as f64)
        {
            return;
        }
        let width = blow.wide.clamp(STEP, WIDTH * 0.5);
        let [x, y, z] = blow.force;
        let force = x.hypot(y).hypot(z);
        // Approximate the remaining impulse by pushing cloudy air one radius
        // in four seconds. Take 0.5 g of drops per kg of air and move exactly
        // as many drops to the far side as leave the middle.
        let moved = force * lasts * 4. / width * 5e-4;
        let amount = [blow.heat * lasts, blow.vapour * lasts, moved];
        if amount == [0.; 3] || !amount.into_iter().all(f64::is_finite) {
            return;
        }
        self.spread(blow.at, width, amount, clock);
        if force > 0. {
            let ahead = [0, 1, 2].map(|k| blow.at[k] + width * (blow.force[k] / force));
            self.spread(ahead, width, [0., 0., -moved], clock);
        }
    }

    fn spread(&mut self, at: [f64; 3], width: f64, amount: [f64; 3], clock: f64) {
        let [x, y, z] = at.map(|m| Axis::new(m, width));
        for c in z.keys() {
            for b in y.keys() {
                for a in x.keys() {
                    let index = self.stir([a, b, c], clock);
                    let cube = &mut self.cubes[index];
                    // Add once per cube. Tiny tail cells can disappear when
                    // added separately to the total of a sustained burn.
                    let fraction = x.share(a) * y.share(b) * z.share(c);
                    let mut deposited = [0.; 3];
                    for (n, more) in amount.into_iter().enumerate() {
                        // Keep the rounding error of each sum for the next
                        // tick, including when a push reverses (Knuth 1969).
                        let before = cube.total[n];
                        let add = more * fraction + cube.remainder[n];
                        let sum = before + add;
                        let part = sum - before;
                        cube.remainder[n] = (before - (sum - part)) + (add - part);
                        cube.total[n] = sum;
                        // The leaf must receive the same rounded increment,
                        // including any remainder released on this tick.
                        deposited[n] = part / fraction;
                    }
                    let Some(slot) = cube.leaf else { continue };
                    let cells = Arc::make_mut(&mut self.leaves[slot]);
                    for (k, wz) in z.cells(c) {
                        for (j, wy) in y.cells(b) {
                            for (i, wx) in x.cells(a) {
                                let share = deposited.map(|v| v * wx * wy * wz);
                                let cell = &mut cells[(k * SIDE + j) * SIDE + i];
                                for (sum, more) in cell.iter_mut().zip(share) {
                                    *sum += more;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A Gaussian jet, cut off at three deviations and normalised over its cells,
/// including those across a cube boundary. At most two cubes per axis.
struct Axis {
    first: i64,
    last: i64,
    weights: [f64; SIDE],
}

impl Axis {
    fn new(m: f64, width: f64) -> Self {
        let center = m / STEP - 0.5;
        let radius = width / STEP;
        let first = (center - radius).floor() as i64 + 1;
        let last = (center + radius).ceil() as i64 - 1;
        let mut weights = [0.; SIDE];
        for i in first..=last {
            let d = (i as f64 - center) / radius;
            weights[(i - first) as usize] = (-4.5 * d * d).exp();
        }
        let sum = weights.iter().sum::<f64>();
        Self {
            first,
            last,
            weights: weights.map(|v| v / sum),
        }
    }

    fn keys(&self) -> std::ops::RangeInclusive<i64> {
        self.first.div_euclid(SIDE as i64)..=self.last.div_euclid(SIDE as i64)
    }

    fn share(&self, key: i64) -> f64 {
        let keys = self.keys();
        if keys.start() == keys.end() {
            return 1.;
        }
        let first = *keys.start();
        let left = self.cells(first).map(|(_, weight)| weight).sum::<f64>();
        if key == first { left } else { 1. - left }
    }

    fn cells(&self, key: i64) -> impl Iterator<Item = (usize, f64)> {
        let start = key * SIDE as i64;
        (self.first.max(start)..=self.last.min(start + SIDE as i64 - 1)).map(move |i| {
            (
                (i - start) as usize,
                self.weights[(i - self.first) as usize],
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::billows::Blow;

    fn gust(at: [f64; 3]) -> Gust {
        Gust {
            after: 0.,
            lasts: 2.,
            blow: Blow {
                at,
                wide: STEP,
                heat: 200. * VAPORISE,
                vapour: 50.,
                ..Blow::default()
            },
        }
    }

    fn totals(bricks: &Bricks) -> [f64; 3] {
        let mut sum = [0.; 3];
        for cube in &bricks.cubes {
            if let Some(at) = cube.leaf {
                for cell in bricks.leaves[at].iter() {
                    for k in 0..3 {
                        sum[k] += cell[k];
                    }
                }
            } else {
                for (sum, more) in sum.iter_mut().zip(cube.total) {
                    *sum += more;
                }
            }
        }
        sum
    }

    #[test]
    fn a_paused_reload_keeps_live_puffs_across_clock_rounding() {
        let mut sky = Clouds::default();
        sky.pattern.drift([0.; 2], 0.1);
        let mut air = Changes::new(0.);
        let mut jet = gust([0., 0., 2000.]).blow;
        jet.force = [0., 0., -4e6];
        air.step(&sky, &Habit::default(), 0.1, &[jet]);
        assert!(air.wakes.puffs().next().is_some());
        sky.pattern.drift([0.; 2], 0.9);
        let mut loaded = Changes::resume(air.stamp(), air.wakes.clone(), &sky).unwrap();
        loaded.align(&mut sky);
        assert!(sky.pattern.age() < air.stamp()[2]);
        loaded.step(&sky, &Habit::default(), 0., &[]);
        assert!(air.wakes.puffs().eq(loaded.wakes.puffs()));
        sky.pattern.drift([0.; 2], -f64::MAX);
        assert!(Changes::resume([0., 0., f64::MAX], air.wakes, &sky).is_none());
    }

    #[test]
    fn high_exhaust_does_not_spend_the_cloud_budget() {
        let mut sky = Clouds::default();
        sky.base = 2000.;
        sky.pattern.drift([0.; 2], 21.);
        let mut air = Changes::new(0.);
        let jet = Blow {
            at: [0., 0., 20e3],
            wide: 240.,
            heat: 1e10,
            force: [0., 0., -1e6],
            ..Blow::default()
        };
        air.step(&sky, &Habit::default(), 1., &[jet]);
        assert_eq!(air.bricks.keys().count(), 0);
    }

    #[test]
    fn a_trail_stays_put_on_a_trip_of_forty_km() {
        let mut bricks = Bricks::new(1 << 20);
        let mark = gust([-25., 25., 825.]);
        bricks.deposit(mark, 0.);
        let home = [-1, 0, 16];
        let away = [799, 0, 16];
        let first = bricks.dry(home);
        assert!(first > 0.);
        assert_eq!(bricks.dry(away), 0.);
        let key = [-1, 0, 1];
        let then = bricks.revision(key);
        bricks.deposit(gust([39975., 25., 825.]), 10.);
        assert_eq!(bricks.dry(away), first);
        assert_eq!(bricks.dry(home), first);
        assert_eq!(bricks.revision(key), then);
        bricks.settle(MIXED);
        let mixed = bricks.revision(key);
        assert!(mixed > then);
        assert_eq!(bricks.dry(home), first / CELLS as f32);
        assert_eq!(bricks.dry(away), first);
        bricks.settle(2. * MIXED);
        assert_eq!(bricks.revision(key), mixed);
        bricks.deposit(mark, 3. * MIXED);
        assert!(bricks.dry(home) > first);
        assert!(bricks.revision(key) > mixed);
    }

    #[test]
    fn equal_shares_at_a_negative_corner() {
        let mut bricks = Bricks::new(1 << 20);
        let mut wet = gust([-WIDTH; 3]);
        wet.blow.heat = 0.;
        bricks.deposit(wet, 0.);
        assert_eq!(bricks.keys().count(), 8);
        for i in [-17, -16] {
            for j in [-17, -16] {
                for k in [-17, -16] {
                    assert_eq!(bricks.dry([i, j, k]), -12.5 / 125000.);
                }
            }
        }
        assert_eq!(bricks.dry([-18; 3]), 0.);
    }

    #[test]
    fn the_push_moves_drops_and_mixing_keeps_the_amounts() {
        let mut bricks = Bricks::new(1 << 20);
        let mut jet = gust([-25., 25., 25.]);
        jet.blow.force = [1e6, 0., 0.];
        bricks.deposit(jet, 0.);
        assert!(bricks.dry([-1, 0, 0]) > 300. / 125000.);
        assert!(bricks.dry([0, 0, 0]) < 0.);
        jet.blow.wide = 130.;
        jet.blow.at = [-801.3, 0.5, 789.5];
        bricks.deposit(jet, 1.);
        for time in [2., 2. * MIXED] {
            bricks.settle(time);
            let [heat, water, pushed] = totals(&bricks);
            assert!((heat / VAPORISE - 800.).abs() < 1e-4);
            assert!((water - 200.).abs() < 1e-4);
            assert!(pushed.abs() < 1e-4);
        }
    }

    #[test]
    fn small_jets_accumulate_after_a_large_one() {
        let mut bricks = Bricks::new(112 * 1024);
        let mut jet = gust([25.; 3]);
        jet.lasts = 1.;
        jet.blow.heat = 1e10;
        jet.blow.vapour = 1e4;
        bricks.deposit(jet, 0.);
        jet.blow.heat = 500.;
        jet.blow.vapour = 0.0004;
        for _ in 0..10000 {
            bricks.deposit(jet, 1.);
        }
        let before = totals(&bricks);
        assert_eq!(before[0], 1.0005e10);
        assert!((before[1] - 10004.).abs() < 1e-7);
        let mut copy = bricks.clone();
        copy.settle(2. * MIXED);
        assert_eq!(totals(&copy), before);
        assert_eq!(copy.free.capacity(), copy.leaves.len());
        assert!(bricks.coarse([0; 3]).1);
    }

    #[test]
    fn bounded_pool_mixes_before_evicting_and_reuses_a_bucket() {
        let mut empty = Bricks::new(0);
        empty.deposit(gust([25.; 3]), 0.);
        assert_eq!(empty.keys().count(), 0);
        let budget = 112 * 1024;
        let mut bricks = Bricks::new(budget);
        let count = bricks.cubes.capacity();
        assert_eq!(bricks.leaves.len(), 1);
        // These all share the same bucket.
        for i in 0..count {
            bricks.deposit(gust([25. + i as f64 * WIDTH * 256., 25., 25.]), i as f64);
        }
        assert!(bricks.dry([0; 3]) > 0.);
        let recent = [256 * (count as i64 - 1), 0, 0];
        let revision = bricks.revision(recent);
        let heat = totals(&bricks)[0];
        assert_eq!(heat, 400. * VAPORISE * count as f64);
        bricks.deposit(gust([25., 25., WIDTH + 25.]), count as f64);
        assert_eq!(bricks.revision([0; 3]), 0);
        assert!(bricks.revision(recent) > revision);
        assert_eq!(bricks.keys().count(), count);
        assert!(count <= MAX_KEYS);
        assert!(bricks.keys().all(|key| bricks.revision(key) > 0));
        let used = size_of::<Bricks>()
            + bricks.cubes.capacity() * size_of::<Cube>()
            + bricks.leaves.capacity() * (size_of::<Leaf>() + 3 * size_of::<usize>())
            + bricks.free.capacity() * size_of::<usize>();
        assert!(used <= budget);
    }
}
