//! The clouds over a map from one moment to the next: how they first come to be, and
//! how they follow the weather.
use super::{Billows, Blow, Habit, Order, Shape};
use rayon::{ThreadPool, ThreadPoolBuilder, prelude::*};

/// The first clouds grow in cells twice as wide for this long, s, and then in those
/// that show.
const GROWS: [f64; 2] = [2700., 240.];
/// Warm air needs about this long to climb to where clouds begin, s. Before that nobody
/// can say whether there will be enough of them.
const CLIMBS: f64 = 1500.;
/// Weather that differs by so much has other clouds, not later ones: share of the sky,
/// m of their base and of their tops, and K at the ground. Air that is half cold and half
/// warm would be full of drops.
const OTHER: [f64; 5] = [0.2, 350., 1500., 5., 0.5];
/// Of the time that has passed at most so much is lived through at once, s. A sky in a
/// hurry skips the rest, and its clouds are only as old as they need to be. The air at
/// large does not skip it, or it would stay behind the weather, but it never becomes that
/// of the weather in less time than the other one, s.
const MOST: f64 = 160.;
const SOONEST: f64 = 100.;
/// The share of the sky that is covered counts as a mean over about so long, s, or it
/// would be driven by single clouds that come and go.
const LASTS: f64 = 600.;
/// Steps while something blows, s. In longer ones its gusts would miss each other.
const GUSTS: f64 = 4.;

/// What tells one sky from another.
#[derive(Clone, Copy, Debug)]
pub struct Kind([f64; 5]);
impl Kind {
    pub fn of(order: &Order, habit: &Habit) -> Self {
        let Order {
            cover,
            base,
            t,
            gravity,
            ..
        } = *order;
        Self([cover, base, order.reach(habit), t, gravity])
    }
    /// Whether these have other clouds, and not only later ones.
    pub fn differs(&self, from: &Self) -> bool {
        let both = self.0.iter().zip(from.0);
        both.zip(OTHER).any(|((a, b), most)| (a - b).abs() >= most)
    }
    /// They become these by some share.
    fn follow(&mut self, to: &Self, share: f64) {
        let both = self.0.iter_mut().zip(to.0);
        both.for_each(|(a, b)| *a += (b - *a) * share);
    }
}

/// Something that blew for a moment.
#[derive(Clone, Copy, Debug)]
pub struct Gust {
    /// When, in seconds from the last state of the air, and for how long. What came before
    /// that state still counts, only late.
    pub after: f64,
    pub lasts: f64,
    pub blow: Blow,
}

/// The clouds over a map. All its work happens on a few threads of its own, so that
/// nobody who has less time waits behind it.
pub struct Flock {
    pool: ThreadPool,
    shape: Shape,
    lives: Option<Lives>,
}
struct Lives {
    air: Billows,
    order: Order,
    kind: Kind,
    /// How old they are, s.
    age: f64,
    /// Share of the sky that they covered lately.
    cover: f64,
    /// See [`Order::drive`]: what it takes for as much cover as there should be.
    wetter: f64,
}

impl Flock {
    pub fn new(shape: Shape, threads: usize) -> Self {
        let pool = ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("clouds {i}"));
        Self {
            pool: pool.build().expect("threads for the clouds"),
            shape,
            lives: None,
        }
    }
    pub fn shape(&self) -> &Shape {
        &self.shape
    }
    /// Lets them live on for some seconds in such weather, and looks at them with `then`.
    /// The first time, and when the weather becomes another one, new ones grow instead,
    /// which comes back with it. `moist` says for a place in the box, m to the east and
    /// north of its corner, how moist the land there is, -1 to 1.
    pub fn live<T: Send>(
        &mut self,
        seconds: f64,
        order: &Order,
        habit: &Habit,
        moist: impl Fn([f64; 2]) -> f64 + Sync,
        gusts: &[Gust],
        then: impl FnOnce(&Billows) -> T + Send,
    ) -> (T, bool) {
        let Self { pool, shape, lives } = self;
        let seen_as = Kind::of(order, habit);
        let kept = lives.take().filter(|l| !l.kind.differs(&seen_as));
        let new = kept.is_none();
        let (grown, seen) = pool.install(|| {
            let grown = match kept {
                Some(mut lives) => {
                    lives.order = *order;
                    // As far as the air follows the weather.
                    let share = 1. - (-seconds / habit.renews).exp();
                    lives.kind.follow(&seen_as, share);
                    lives.air.moist(land(shape, &moist));
                    let lived = seconds.min(MOST);
                    let renews = (habit.renews * lived / seconds.max(1e-3)).max(SOONEST);
                    let hurried = Habit { renews, ..*habit };
                    lives.go_on(lived, &hurried, gusts);
                    lives
                }
                None => Lives::new(shape, order, &moist, habit),
            };
            let seen = then(&grown.air);
            (grown, seen)
        });
        *lives = Some(grown);
        (seen, new)
    }
}

/// How moist the land below each column of a box is.
fn land(shape: &Shape, moist: &(impl Fn([f64; 2]) -> f64 + Sync)) -> Vec<f32> {
    let side = shape.side;
    let at = |i: usize| [i % side, i / side].map(|c| (c as f64 + 0.5) * shape.cell);
    (0..side * side)
        .into_par_iter()
        .with_min_len(side)
        .map(|i| moist(at(i)) as f32)
        .collect()
}

impl Lives {
    fn new(
        shape: &Shape,
        order: &Order,
        moist: &(impl Fn([f64; 2]) -> f64 + Sync),
        habit: &Habit,
    ) -> Self {
        let wide = Shape {
            side: shape.side / 2,
            levels: shape.levels / 2,
            cell: 2. * shape.cell,
            // As high as the fine ones.
            first: shape.first * (1. + shape.grows),
            grows: shape.grows * shape.grows,
        };
        let mut air = Billows::new(wide, order.drive(&wide, habit, 0.));
        air.moist(land(&wide, moist));
        air.settle();
        let mut lives = Self {
            air,
            order: *order,
            kind: Kind::of(order, habit),
            age: 0.,
            cover: order.cover,
            wetter: 0.,
        };
        lives.go_on(GROWS[0], habit, &[]);
        lives.air = lives.air.recut(*shape);
        lives.air.moist(land(shape, moist));
        lives.go_on(GROWS[1], habit, &[]);
        lives
    }
    fn go_on(&mut self, seconds: f64, habit: &Habit, gusts: &[Gust]) {
        let longest = if gusts.is_empty() {
            Billows::LONGEST
        } else {
            GUSTS
        };
        let parts = (seconds / longest).ceil();
        let dt = seconds / parts.max(1.);
        for part in 0..parts as usize {
            let (from, to) = (part as f64 * dt, (part + 1) as f64 * dt);
            // Each counts once, and with all of its push, however long this part is.
            let blows: Vec<Blow> = gusts
                .iter()
                .filter(|g| {
                    let early = part == 0 || g.after >= from;
                    early && (g.after < to || part + 1 == parts as usize)
                })
                .map(|g| {
                    let share = g.lasts / dt;
                    Blow {
                        force: g.blow.force.map(|f| f * share),
                        heat: g.blow.heat * share,
                        vapour: g.blow.vapour * share,
                        ..g.blow
                    }
                })
                .collect();
            let shape = *self.air.shape();
            let short = self.order.cover - self.cover;
            // At once a little, and more the longer it lasts.
            let now = self.wetter + 0.5 * habit.soaks * short;
            self.air.drive(self.order.drive(&shape, habit, now));
            self.air.step(dt, &blows);
            self.age += dt;
            if self.age > CLIMBS {
                self.cover += (self.air.whole().cover - self.cover) * (dt / LASTS).min(1.);
                let learns = dt / habit.learns * short.clamp(-0.4, 0.4);
                self.wetter = (self.wetter + learns).clamp(-habit.dries, habit.soaks);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Shape = Shape {
        side: 64,
        levels: 48,
        cell: 100.,
        first: 60.,
        grows: 1.03,
    };

    /// Warmer air each minute stays as clear as it was, though the box was made for the
    /// cold one.
    #[test]
    fn a_warmer_season_brings_no_fog() {
        let (mut flock, habit) = (Flock::new(SMALL, 4), Habit::default());
        let water = |t: f64, flock: &mut Flock| {
            let order = Order {
                t,
                ..Order::default()
            };
            let see = |air: &Billows| air.whole().water;
            flock.live(100., &order, &habit, |_| 0., &[], see)
        };
        assert!(water(278., &mut flock).1);
        let mut last = 0.;
        for k in 1..=60 {
            let (now, new) = water(278. + 0.2 * f64::from(k), &mut flock);
            assert!(!new, "{k}");
            last = now;
        }
        let (fresh, _) = water(290., &mut Flock::new(SMALL, 4));
        assert!(last < 3. * fresh + 0.02, "{last} {fresh}");
    }
}
