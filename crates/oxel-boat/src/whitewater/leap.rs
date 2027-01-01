//! Water that leaves the surface: where a race comes up steeply or boils, the cells can
//! only heap it up. Some of it flies off instead, gathered into throws that the world
//! takes over as spray.
use crate::whitewater::{
    block::{Block, G},
    cells::*,
};

/// How water leaves. All by eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leaping {
    /// Water flies off that would rise higher than this, m, as much as comes up faster
    /// than it takes for that. Slower water only heaves.
    pub rise: f64,
    /// Volume of a throw, m³, and how many leave in a second at most. What finds no
    /// place waits and leaves in larger throws.
    pub least: f64,
    pub most: f64,
}
pub const LEAPING: Leaping = Leaping {
    rise: 0.15,
    least: 4e-4,
    most: 480.,
};

/// Squares along the side of a tile over which water gathers for a throw, and columns
/// along the side of one.
const SQUARES: usize = 2;
const COLUMNS: usize = SIDE / SQUARES;

/// Water of one square that waits to be thrown: its volume in m³, and that times its
/// velocity, its place from the corner of the tile, and its height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Gathered {
    volume: f64,
    moves: [f64; 3],
    at: [f64; 2],
    high: f64,
}
pub(crate) type Waiting = [Gathered; SQUARES * SQUARES];

/// Water that has left the race.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Thrown {
    /// Place along x and z, and its height over the water around, m.
    pub at: [f64; 2],
    pub high: f64,
    pub volume: f64,
    pub velocity: [f64; 3],
    /// Width of the square that it comes from, m.
    pub wide: f64,
}

impl Block {
    /// Takes off what leaves in `dt` seconds. It changes speeds, so the pressure has to
    /// follow.
    pub(crate) fn leap(&mut self, dt: f64) {
        let slowest = (2. * G * LEAPING.rise).sqrt() as f32;
        let (cell, top) = (self.cell as f32, TALL - 1);
        let (area, volume) = (self.cell.powi(2), self.cell.powi(3));
        for &place in &self.map.live {
            for i in 0..AREA {
                let own = first(place) + i;
                // Eddies at the surface throw it up as fast as they turn.
                let up = self.lid[own] + (self.rough[own] * cell).cbrt();
                // Out of a hole it has to climb first. What only fills one ends at rest at
                // the level around, and if it flew off it would dig the hole that drives it.
                let climbs = 2. * G as f32 * self.height[own].min(0.);
                let up = (up.max(0.) * up + climbs).max(0.).sqrt();
                if up <= slowest || usize::from(self.roof[own]) < TALL {
                    continue;
                }
                // Out of a cell that empties, so never more than it holds.
                let gone = cell * (1. - (-(up - slowest) * dt as f32 / cell).exp());
                let high = f64::from(self.height[own]);
                self.height[own] -= gone;
                // It takes its motion along, upward too. Otherwise the water below would
                // have the same energy once more for what leaves next.
                self.lid[own] -= self.lid[own] * gone / cell;
                let mut moves = [0., f64::from(up), 0.];
                for k in [0, 2] {
                    let speed = &mut self.q[k][own][top];
                    moves[k] = f64::from(*speed);
                    *speed -= *speed * gone / cell;
                    self.books.thrown[k] += moves[k] * f64::from(gone / cell) * volume;
                }
                let (x, z) = (i % SIDE, i / SIDE);
                let to = &mut self.leaps[place as usize][z / COLUMNS * SQUARES + x / COLUMNS];
                let gone = f64::from(gone) * area;
                to.volume += gone;
                to.high += gone * high;
                for k in 0..3 {
                    to.moves[k] += gone * moves[k];
                }
                for (at, i) in to.at.iter_mut().zip([x, z]) {
                    *at += gone * (i as f64 + 0.5) * self.cell;
                }
            }
        }
    }
    /// The largest throws of `dt` seconds. The rest waits.
    pub(crate) fn throw(&mut self, dt: f64) -> Vec<Thrown> {
        let Leaping { least, most, .. } = LEAPING;
        let mut ready: Vec<(f64, u32, usize)> = vec![];
        for &place in &self.map.live {
            for (n, square) in self.leaps[place as usize].iter().enumerate() {
                if square.volume >= least {
                    ready.push((square.volume, place, n));
                }
            }
        }
        // Equal ones go in the order of their tiles.
        ready.sort_by(|a, b| b.0.total_cmp(&a.0));
        // Nothing is saved up beyond one throw.
        self.allowed = self.allowed.fract() + most * dt;
        ready.truncate(self.allowed as usize);
        let wide = COLUMNS as f64 * self.cell;
        let thrown = ready.into_iter().map(|(volume, place, n)| {
            let from = std::mem::take(&mut self.leaps[place as usize][n]);
            let corner = self.map.at[place as usize].map(|v| f64::from(v) * SIDE as f64);
            Thrown {
                at: [0, 1].map(|k| corner[k] * self.cell + from.at[k] / volume),
                high: from.high / volume,
                volume,
                velocity: from.moves.map(|m| m / volume),
                wide,
            }
        });
        thrown.collect()
    }
    /// What still waits in a tile that ends falls back: its impulse over density.
    pub(crate) fn fall_back(&mut self, place: u32) -> [f64; 3] {
        let waiting = std::mem::take(&mut self.leaps[place as usize]);
        let back = [0, 2].map(|k| waiting.iter().map(|w| w.moves[k]).sum::<f64>());
        self.books.thrown[0] -= back[0];
        self.books.thrown[2] -= back[1];
        [back[0], 0., back[1]]
    }
}

#[cfg(test)]
mod tests {
    use crate::whitewater::Race;

    /// Pushes water aft and up for a second, with so many kN over density along each
    /// axis. Gives the litres that flew off, how fast they went up at most, and the
    /// impulse that nobody has.
    fn run(push: [f64; 3], rate: usize) -> (f64, f64, f64) {
        let dt = 1. / rate as f64;
        let mut race = Race::new(0.07);
        let (mut litres, mut fast) = (0., 0f64);
        let (mut pushed, mut left) = (0., 0.);
        for _ in 0..rate {
            race.water.wake(0., 0., 0.5);
            race.water.dig(&|_, _| 4.);
            race.advance(dt, &[[0., 0.]], |b, from, to| {
                let all: Vec<_> = (0..40)
                    .map(|i| {
                        let i = f64::from(i);
                        let at = [0.15 * i.sin(), -0.3 + 0.1 * i.cos(), 0.1 * (2.3 * i).sin()];
                        (at, push.map(|p| p / 40. * (to - from) * dt))
                    })
                    .collect();
                pushed += b.push(&all)[2];
            });
            left += race.take_over().iter().map(|o| o.impulse[2]).sum::<f64>();
            for t in race.take_thrown() {
                litres += t.volume * 1e3;
                fast = fast.max(t.velocity[1]);
            }
        }
        let water = &race.water;
        assert_eq!(water.books.faults, 0);
        let gone = left + water.books.bed[1] + water.books.thrown[2];
        let lost = (pushed - water.impulse()[2] - gone) / pushed;
        (litres, fast, lost)
    }

    #[test]
    fn a_race_that_shoots_up_throws_water_and_a_gentle_one_does_not() {
        let (calm, ..) = run([0., 0.05, -0.2], 60);
        assert_eq!(calm, 0.);
        let (some, fast, lost) = run([0., 3., -3.], 60);
        assert!(some > 3. && fast > 1.7, "{some:.1} l, {fast:.1} m/s up");
        assert!(lost.abs() < 0.005, "{lost:.4} of the push is lost");
        let (more, faster, _) = run([0., 9., -9.], 60);
        assert!(
            more > 2. * some && faster > fast,
            "{more:.1} l at {faster:.1} m/s, before {some:.1} l at {fast:.1} m/s"
        );
    }
    #[test]
    fn as_much_leaves_at_every_rate() {
        let all = [30, 60, 240].map(|rate| run([0., 9., -9.], rate).0);
        for litres in all {
            assert!((litres / all[1] - 1.).abs() < 0.25, "{all:.0?} l");
        }
    }
    /// Something pushes water aft and up for a second and a half, as a screw does that has dug
    /// itself in half a metre deep.
    #[test]
    fn what_flies_off_has_less_energy_than_what_was_put_in() {
        for (cell, rate) in [(0.07, 30), (0.07, 120), (0.1, 30), (0.1, 120)] {
            let mut race = Race::new(cell);
            let (dt, mut work, mut flies) = (1. / f64::from(rate), 0., 0.);
            for _ in 0..3 * rate / 2 {
                race.water.wake(0., 0., 0.5);
                race.water.dig(&|_, _| 0.5);
                race.advance(dt, &[[0., 0.]], |b, from, to| {
                    for i in 0..10 {
                        let i = f64::from(i);
                        let deep = -0.25 + 0.1 * i.cos();
                        let at = [0.15 * i.sin(), deep, 0.1 * (2.3 * i).sin()];
                        let push = [0., 6., -6.].map(|p| p / 10. * (to - from) * dt);
                        let before = b.velocity(at);
                        b.push(&[(at, push)]);
                        let after = b.velocity(at);
                        work += (0..3)
                            .map(|k| 0.5 * push[k] * (before[k] + after[k]))
                            .sum::<f64>();
                    }
                });
                for t in race.take_thrown() {
                    flies += 0.5 * t.volume * t.velocity.iter().map(|v| v * v).sum::<f64>();
                }
            }
            assert!(
                flies > 0. && flies < work,
                "{flies:.0} of {work:.0} kJ at {rate} steps a second and cells of {cell} m"
            );
        }
    }
}
