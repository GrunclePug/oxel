//! Random service without replacement, paid for in elapsed time.
//!
//! The prefix of `order` has had its turn. A new member enters that prefix
//! so even a continuous stream of arrivals can't postpone an old member.
//! Two draws from the suffix favour an urgent tile without ever starving
//! another. At capacity each round costs at most two seconds, so even
//! first in one round then last in the next costs at most four seconds.
use super::super::{Key, KeyMap, distance};
use crate::checkpoint::invalid;
use std::io;

pub(super) const CAPACITY: usize = 2048;
const RATE: u64 = 1024;

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Draws {
    pub seed: u64,
    keys: Vec<Key>,
    last: Vec<f64>,
    urgency: Vec<f64>,
    order: Vec<usize>,
    visited: usize,
    #[serde(skip)]
    positions: Vec<usize>,
    #[serde(skip)]
    ids: KeyMap<usize>,
}

// SplitMix64's output permutation. A draw is a pure function of the world,
// its index in simulation time and the candidate addresses.
fn mix(mut word: u64) -> u64 {
    word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    word ^ (word >> 31)
}

impl Draws {
    pub fn reindex(&mut self, now: f64) -> io::Result<()> {
        let n = self.keys.len();
        if n > CAPACITY
            || self.order.len() != n
            || self.last.len() != n
            || self.urgency.len() != n
            || self.visited > n
        {
            return Err(invalid("quiet tile counts"));
        }
        self.positions.resize(n, 0);
        self.ids.clear();
        for (pos, &i) in self.order.iter().enumerate() {
            if i >= n
                || !(0.0..=now).contains(&self.last[i])
                || !(1.0..=4.0).contains(&self.urgency[i])
                || self.ids.insert(self.keys[i], i).is_some()
            {
                return Err(invalid("quiet tile order"));
            }
            self.positions[i] = pos;
        }
        Ok(())
    }

    pub fn keys(&self) -> &[Key] {
        &self.keys
    }
    pub fn find(&self, key: Key) -> Option<usize> {
        self.ids.get(&key).copied()
    }
    pub fn last(&self, i: usize) -> f64 {
        self.last[i]
    }
    fn swap(&mut self, a: usize, b: usize) {
        self.order.swap(a, b);
        self.positions[self.order[a]] = a;
        self.positions[self.order[b]] = b;
    }
    pub fn add(&mut self, key: Key, now: f64, urgency: f64) {
        let i = self.keys.len();
        debug_assert!(i < CAPACITY && !self.ids.contains_key(&key));
        self.ids.insert(key, i);
        self.keys.push(key);
        self.last.push(now);
        self.urgency.push(urgency);
        self.positions.push(i);
        self.order.push(i);
        self.swap(i, self.visited);
        self.visited += 1;
    }

    pub fn remove(&mut self, key: Key) -> Option<usize> {
        let i = self.ids.remove(&key)?;
        if self.positions[i] < self.visited {
            self.visited -= 1;
            self.swap(self.positions[i], self.visited);
        }
        self.swap(self.positions[i], self.order.len() - 1);
        self.order.pop();
        self.keys.swap_remove(i);
        self.last.swap_remove(i);
        self.urgency.swap_remove(i);
        self.positions.swap_remove(i);
        if i < self.keys.len() {
            self.order[self.positions[i]] = i;
            self.ids.insert(self.keys[i], i);
        }
        Some(i)
    }

    pub fn run(&mut self, from: f64, to: f64, centre: Key, mut draw: impl FnMut(usize, f64, f64)) {
        let n = self.keys.len();
        if n == 0 {
            return;
        }
        // Use the same absolute tickets even while members enter and leave.
        let rate = RATE as f64;
        let slot = |t: f64| (t * rate + 1e-9).floor() as u64;
        let end = slot(to);
        // A time jump can end the whole interval. One catch-up suffices.
        if end.saturating_sub(slot(from)) > 2 * CAPACITY as u64 {
            for (i, last) in self.last.iter_mut().enumerate() {
                draw(i, *last, to);
                *last = to;
            }
            self.visited = n;
            return;
        }
        for ticket in slot(from)..end {
            if self.visited == n {
                self.visited = 0;
            }
            let now = (((ticket + 1) as f64) / rate).min(to);
            let start = self.visited;
            let choose = |word: u64| start + (word % (n - start) as u64) as usize;
            let a = choose(mix(ticket ^ self.seed));
            let [x, z] = self.keys[self.order[a]];
            let salt = x as u64
                ^ (z as u64).rotate_left(29)
                ^ ((x >> 64) as u64).rotate_left(17)
                ^ ((z >> 64) as u64).rotate_left(43);
            let b = choose(mix(ticket ^ self.seed ^ salt ^ 0x9e37_79b9_7f4a_7c15));
            let score = |pos: usize| {
                let i = self.order[pos];
                let near = 1. + 8. / (8. + distance(centre, self.keys[i]) as f64);
                (now - self.last[i]) * self.urgency[i] * near
            };
            self.swap(start, if score(a) >= score(b) { a } else { b });
            self.visited += 1;
            let i = self.order[start];
            draw(i, self.last[i], now);
            self.last[i] = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck(n: usize, seed: u64) -> Draws {
        let mut draws = Draws {
            seed,
            ..Default::default()
        };
        for i in 0..n {
            draws.add([1 << 89, i as i128 - 1_000], 0., 1. + (i % 4) as f64);
        }
        draws
    }

    fn visits(n: usize, hz: usize, seed: u64) -> Vec<usize> {
        let mut draws = deck(n, seed);
        let mut visits = Vec::new();
        for k in 0..(8 * hz) {
            let time = |i: usize| i as f64 / hz as f64;
            draws.run(time(k), time(k + 1), [1 << 89, 0], |i, from, to| {
                assert!((0.0..=4.).contains(&(to - from)));
                visits.push(i);
            });
        }
        assert!(draws.last.iter().all(|&last| last >= 4.));
        assert_eq!(visits.len(), 8 * RATE as usize);
        for round in visits.chunks_exact(n) {
            let mut ids = round.to_vec();
            ids.sort_unstable();
            assert!(ids.into_iter().eq(0..n));
        }
        visits
    }

    #[test]
    fn the_budget_is_flat_and_every_tile_gets_a_turn_at_every_tick_rate() {
        for n in [200, 2_000, CAPACITY] {
            let sequence = visits(n, 30, 42);
            for hz in [60, 144] {
                assert_eq!(sequence, visits(n, hz, 42));
            }
            assert_ne!(sequence, visits(n, 30, 43));
        }
    }

    #[test]
    fn service_resumes_in_order_after_removals_and_reload() -> io::Result<()> {
        let mut a = deck(2000, 7);
        a.run(0., 0.75, [0; 2], |_, _, _| {});
        for i in (0..600).step_by(3) {
            let key = [1 << 89, i - 1_000];
            assert!(a.remove(key).is_some());
            assert_eq!(a.remove(key), None);
            a.add([i, 2], 0.75, 2.);
        }
        let encoded = postcard::to_allocvec(&a).map_err(invalid)?;
        let mut b: Draws = postcard::from_bytes(&encoded).map_err(invalid)?;
        b.reindex(0.75)?;
        let next = |deck: &mut Draws| {
            let mut visits = Vec::new();
            deck.run(0.75, 4., [1 << 89, 0], |i, then, now| {
                visits.push((i, then, now));
            });
            visits
        };
        assert_eq!(next(&mut a), next(&mut b));
        for (i, &key) in b.keys().iter().enumerate() {
            assert_eq!(b.find(key), Some(i));
        }
        Ok(())
    }
}
