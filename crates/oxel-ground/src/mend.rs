//! A number that is none does not end the game.
//!
//! One division of nothing by nothing in one cell is in the cells around it a tick
//! later, and then in the pickup. Where that happens is a mistake to repair, so the
//! ground stops there with all it knows. Somebody who plays wants to drive on: after
//! [`forgive`] the cell becomes like the one beside it, and the mistake is written to
//! the log. Nothing is copied for that as long as nothing is wrong.
use crate::{
    atlas::{Atlas, CellMask, Patch},
    ground::GroundCell,
    workers,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Ticks from one look at a tile to the next.
const EVERY: u64 = 8;
/// How many of these looks pass by a tile in which nobody has changed anything since the
/// last one. Some laws change a cell and need not say so.
const SELDOM: usize = 8;
/// Tiles that one thread takes at a time. It looks at one of each [`EVERY`].
const BATCH: usize = 8 * EVERY as usize;
/// Mistakes that are written out. Whatever makes one makes it again in every tick.
const TOLD: u64 = 50;

static FORGIVES: AtomicBool = AtomicBool::new(false);
static SEEN: AtomicU64 = AtomicU64::new(0);

/// From now on a number that is none is mended and logged, and stops nothing, in all
/// worlds of this program. For a game, not for tests.
pub fn forgive() {
    FORGIVES.store(true, Relaxed);
}
/// How often something had to be mended.
pub fn mended() -> u64 {
    SEEN.load(Relaxed)
}

/// Something is no number.
///
/// # Panics
/// Unless somebody asked to [`forgive`] that.
pub(crate) fn wrong(what: std::fmt::Arguments) {
    assert!(FORGIVES.load(Relaxed), "{what}");
    match SEEN.fetch_add(1, Relaxed) + 1 {
        n if n < TOLD => eprintln!("MENDED: {what}"),
        TOLD => eprintln!("MENDED: {what}\nMENDED: and more like that, no longer written out"),
        _ => {}
    }
}

impl Atlas {
    /// Put right what holds something that is no number.
    pub(crate) fn mend(&mut self) {
        for what in self.heal() {
            wrong(format_args!("{what} by tick {}", self.serial));
        }
    }
    /// The same, and what was wrong. It looks at every tile once in some ticks.
    fn heal(&mut self) -> Vec<String> {
        let mut said = Vec::new();
        let turn = (self.serial % EVERY) as usize;
        let late = (self.serial / EVERY) as usize % SELDOM;
        if all_sound(&mut self.patches, turn, late, |t| t.active)
            && all_sound(&mut self.leaves, turn, late, |_| true)
        {
            return said;
        }
        for i in (turn..self.patches.len()).step_by(EVERY as usize) {
            let t = &mut self.patches[i];
            if !t.active || t.data.iter().all(GroundCell::is_sound) {
                continue;
            }
            said.push(told("tile", t));
            let authored = Patch::new(t.key, &self.site, t.level);
            t.cure_finer(&authored);
            t.cure(self.serial, |k| authored.data[k]);
        }
        for i in (turn..self.leaves.len()).step_by(EVERY as usize) {
            let (split, l) = (self.split, &mut self.leaves[i]);
            if l.data.iter().all(GroundCell::is_sound) {
                continue;
            }
            said.push(told("leaf", l));
            let (key, tile) = (l.key, &mut self.patches[self.ids[&split.host(l.key)]]);
            tile.cure(self.serial, |_| GroundCell::default());
            l.cure(self.serial, |k| tile.data[split.above(key, split.over(k))]);
            self.hand_up(i);
        }
        said
    }
}

/// Whether all that this turn looks at is sound. Millions of numbers are read for a
/// mistake that nobody expects, so all threads share it.
fn all_sound(
    tiles: &mut [Patch],
    turn: usize,
    late: usize,
    counts: impl Fn(&Patch) -> bool + Sync,
) -> bool {
    let mut sound = vec![true; tiles.len().div_ceil(BATCH)];
    workers::ranges(tiles, BATCH, &mut sound, |some| {
        let mut turns = some
            .iter_mut()
            .skip(turn)
            .step_by(EVERY as usize)
            .enumerate();
        turns.all(|(n, t)| {
            if !counts(t) || t.sound == Some(t.edits) && n % SELDOM != late {
                return true;
            }
            let sound = t.data.iter().all(GroundCell::is_sound);
            t.sound = sound.then_some(t.edits);
            sound
        })
    });
    sound.into_iter().all(|s| s)
}

fn told(kind: &str, t: &Patch) -> String {
    let first = t.data.iter().enumerate().find(|c| !c.1.is_sound());
    format!("{kind} {:?} at level {}, first {first:?}", t.key, t.level)
}

impl Patch {
    /// Make each cell that is wrong like the nearest one in here that is right, but
    /// at rest and on its own rock. If there is none, it gets the `other` one.
    fn cure(&mut self, serial: u64, other: impl Fn(usize) -> GroundCell) {
        let n = self.data.len().isqrt();
        let (right, bad): (Vec<_>, Vec<_>) = (0..n * n).partition(|&k| self.data[k].is_sound());
        let mut cells = CellMask::default();
        for &k in &bad {
            let far = |i: &usize| (i % n).abs_diff(k % n).pow(2) + (i / n).abs_diff(k / n).pow(2);
            let mut c = right
                .iter()
                .min_by_key(|i| far(i))
                .map_or_else(|| other(k), |&i| self.data[i]);
            let rock = self.data[k].layer.bed;
            if rock.is_finite() {
                c.layer.bed = rock;
            }
            (c.layer.velocity, c.env.snow_velocity) = ([0.; 2], [0.; 2]);
            (c.env.water.vx, c.env.water.vz) = (0., 0.);
            c.sync();
            self.data[k] = c;
            cells.mark_block(k, self.level);
        }
        self.wet = self.data.iter().any(|c| c.env.water.depth > 0.);
        self.touch_cells(serial, cells);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::Scenario;
    use crate::{Controls, Domain};

    fn driven(ticks: usize) -> Domain {
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        for _ in 0..ticks {
            w.step(
                1. / 60.,
                Controls {
                    throttle: 0.8,
                    ..Default::default()
                },
            );
        }
        w
    }

    /// Look at everything, as the next ticks would.
    fn heal(map: &mut Atlas) -> usize {
        (0..EVERY * SELDOM as u64)
            .map(|_| {
                map.serial += 1;
                map.heal().len()
            })
            .sum()
    }

    #[test]
    fn a_cell_without_numbers_becomes_like_the_one_beside_it() {
        let mut w = driven(100);
        let map = &mut w.bed.map;
        for level in 0..3 {
            let t = map
                .patches
                .iter()
                .position(|t| t.active && t.level == level && !t.covered.any())
                .unwrap();
            let was = map.patches[t].data.to_vec();
            for bad in [f64::NAN, f64::INFINITY] {
                map.patches[t].data[7].env.snow_swe = bad;
                map.patches[t].data[7].layer.travel[1] = bad;
                assert_eq!(heal(map), 1);
                let now = &map.patches[t].data;
                assert!(
                    (0..was.len()).all(|k| k == 7 || now[k] == was[k]),
                    "level {level}"
                );
                let n = was.len().isqrt();
                let beside = [Some(6), 7_usize.checked_sub(n), Some(7 + n)];
                assert_eq!(now[7].layer.bed, was[7].layer.bed);
                assert!(
                    beside
                        .into_iter()
                        .flatten()
                        .any(|k| now[7].env.snow_swe == was[k].env.snow_swe)
                );
                assert_eq!(heal(map), 0);
            }
        }
        // Where nothing is right any more, the ground lies as it was made.
        let t = map
            .patches
            .iter()
            .position(|t| t.active && t.level == 1)
            .unwrap();
        for c in (&mut map.patches[t].data).into_iter() {
            c.layer.bed = f64::NAN;
        }
        assert_eq!(heal(map), 1);
        let made = Patch::new(map.patches[t].key, &map.site, 1);
        assert!(
            map.patches[t]
                .data
                .iter()
                .zip(&made.data)
                .all(|(a, b)| a.layer.bed == b.layer.bed && a.is_sound())
        );
    }

    #[test]
    fn a_finer_cell_and_the_one_above_it_come_back_together() {
        let mut w = driven(100);
        let map = &mut w.bed.map;
        assert!(!map.leaves.is_empty());
        let leaf = map.leaves[0].key;
        map.leaves[0].data[0].layer.soil[1] = f64::NAN;
        let (host, j) = (map.split.host(leaf), map.split.above(leaf, 0));
        let t = map.ids[&host];
        map.patches[t].data[j].env.water.depth = f64::NAN;
        assert!(heal(map) >= 1);
        assert!(map.leaves[0].data[0].is_sound() && map.leaves[0].above[0].is_sound());
        assert_eq!(map.patches[t].data[j], map.leaves[0].above[0]);
        assert_eq!(heal(map), 0);
        for _ in 0..30 {
            w.step(1. / 60., Controls::default());
        }
    }

    #[test]
    fn a_pickup_that_is_nowhere_stands_where_it_was() {
        let mut w = driven(100);
        let before = w.pose().position;
        w.truck.angular_velocity[1] = f64::NAN;
        w.truck.position = [f64::NAN; 3];
        assert!(w.keep_pickup().is_some());
        let [x, _, z] = w.pose().position.relative_to(before);
        assert!(x.hypot(z) < 10., "{x} {z} m away");
        for _ in 0..60 {
            w.step(
                1. / 60.,
                Controls {
                    throttle: 0.5,
                    ..Default::default()
                },
            );
        }
        assert!(w.diagnostics().is_finite() && w.keep_pickup().is_none());
    }

    #[test]
    #[should_panic(expected = "by tick")]
    fn a_test_stops_where_a_number_is_none() {
        let mut w = driven(5);
        let t = w.bed.map.patches.iter().position(|t| t.active).unwrap();
        w.bed.map.patches[t].data[0].env.water.depth = f64::NAN;
        for _ in 0..EVERY * SELDOM as u64 {
            w.step(1. / 60., Controls::default());
        }
    }
}
