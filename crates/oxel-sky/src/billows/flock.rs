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
    use crate::pattern::{OCTAVES, Pattern};

    const SMALL: Shape = Shape {
        side: 64,
        levels: 48,
        cell: 100.,
        first: 60.,
        grows: 1.03,
    };

    /// As much of the sky is covered as the weather says, and it stays so.
    #[test]
    fn the_sky_is_covered_as_the_weather_has_it() {
        for (cover, near) in [(0.15, 0.08), (0.4, 0.15), (1., 0.15)] {
            let order = Order {
                cover,
                ..Order::default()
            };
            let (mut flock, habit) = (Flock::new(SMALL, 4), Habit::default());
            let moist = |[x, y]: [f64; 2]| (x / 500.).sin() * (y / 700.).cos();
            let mut seen = Vec::new();
            for k in 0..12 {
                let see = |air: &Billows| air.whole().cover;
                let (now, new) = flock.live(150., &order, &habit, moist, &[], see);
                assert_eq!(new, k == 0);
                seen.push(now);
            }
            let mean = seen[2..].iter().sum::<f64>() / 10.;
            println!("{cover}: {seen:.2?}");
            assert!((mean - cover).abs() < near, "{cover}: {seen:?}");
            // It neither fills up nor clears.
            let late = seen[9..].iter().sum::<f64>() / 3.;
            assert!((late - cover).abs() < 2. * near, "{cover}: {seen:?}");
        }
    }

    #[test]
    fn a_change_of_the_weather_brings_other_clouds() {
        let (mut flock, habit) = (Flock::new(SMALL, 4), Habit::default());
        let mut new = |order: &Order| flock.live(10., order, &habit, |_| 0., &[], |_| ()).1;
        let (fair, grey) = (
            Order::default(),
            Order {
                cover: 1.,
                rain: 4. / 3600.,
                ..Order::default()
            },
        );
        assert!(new(&fair));
        assert!(!new(&fair));
        assert!(new(&grey));
        assert!(!new(&grey));
        // Cold air does not take the warm one's place slowly, it would be all fog.
        let cold = Order { t: 270., ..grey };
        assert!(new(&cold));
        assert!(!new(&cold));
    }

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

    /// In a sky that hurries, the clouds follow the weather that hurries, too.
    #[test]
    fn a_hurried_sky_keeps_up() {
        let (mut flock, habit) = (Flock::new(SMALL, 4), Habit::default());
        let cover = |cover: f64, flock: &mut Flock| {
            let order = Order {
                cover,
                ..Order::default()
            };
            let see = |air: &Billows| air.whole().cover;
            flock.live(1000., &order, &habit, |_| 0., &[], see).0
        };
        // From fair to grey in three hours, at 1000 s each second.
        (0..=11).for_each(|k| {
            cover(0.25 + 0.75 * f64::from(k) / 11., &mut flock);
        });
        let soon = (0..3).fold(0., |_, _| cover(1., &mut flock));
        assert!(soon > 0.8, "{soon}");
    }

    /// A push counts as much however it is cut into moments, and whenever it comes.
    #[test]
    fn gusts_keep_their_push() {
        let order = Order::default();
        let after = |gusts: &[Gust]| {
            let mut lives = Lives::new(&SMALL, &order, &|_| 0., &Habit::default());
            lives.go_on(8., &Habit::default(), gusts);
            lives
                .air
                .air()
                .iter()
                .map(|c| f64::from(c[super::super::EAST]))
                .sum::<f64>()
        };
        let gust = |after: f64, lasts: f64| Gust {
            after,
            lasts,
            blow: Blow {
                at: [3200., 3200., 1500.],
                wide: 200.,
                force: [1e8, 0., 0.],
                ..Blow::default()
            },
        };
        let calm = after(&[]);
        let once = after(&[gust(1., 2.)]) - calm;
        let often = after(&[
            gust(-3., 0.5),
            gust(3.9, 0.5),
            gust(7., 0.5),
            gust(20., 0.5),
        ]) - calm;
        assert!(
            once > 0. && (often / once - 1.).abs() < 0.05,
            "{once} {often}"
        );
    }

    /// Rain of showers comes down where the weather has it, or a player would stand in the
    /// rain under a blue sky.
    #[test]
    fn showers_fall_where_the_weather_has_them() {
        let (cover, wide) = (0.6, SMALL.width());
        let pattern = Pattern::default();
        let order = Order {
            cover,
            rain: 4. / 3600.,
            showers: 1.,
            // As the pattern stands still here. Wind at the ground is slower than aloft.
            drift: [0.; 2],
            ground: [-3., 0.],
            ..Order::default()
        };
        // As many places as there are cells in a map four times as coarse.
        let side = SMALL.side / 4;
        let falls = |begin: f64, i: usize| {
            let at = [i % side, i / side].map(|c| begin + (c as f64 + 0.5) / side as f64 * wide);
            pattern.falls(at, OCTAVES - 2, cover, 1.) > 0.5
        };
        // Where it rains on a part of the land.
        let mut begins = (0..400).map(|k| 7e3 * f64::from(k)).filter(|b| {
            let wet = (0..side * side).filter(|i| falls(*b, *i)).count() as f64;
            (0.15..0.35).contains(&(wet / (side * side) as f64))
        });
        let begin = begins.next().expect("a shower somewhere");
        let moist = |at: [f64; 2]| pattern.favours(at.map(|v| begin + v), cover, 1.).tanh();
        // 0 below a shower, 1 up to 800 m beside one, 2 far away from any.
        let wet: Vec<bool> = (0..side * side).map(|i| falls(begin, i)).collect();
        let near = |i: usize| {
            let [x, y] = [i % side, i / side];
            let reach = |c: usize| c.saturating_sub(2)..(c + 3).min(side);
            reach(y).any(|y| reach(x).any(|x| wet[y * side + x]))
        };
        let kind = |i: usize| if wet[i] { 0 } else { 2 - usize::from(near(i)) };
        let kinds: Vec<usize> = (0..side * side).map(kind).collect();
        let mut flock = Flock::new(SMALL, 4);
        let mut rain = Vec::new();
        let mut all = [0f64; 3];
        let mut count = [0f64; 3];
        for _ in 0..20 {
            flock.live(60., &order, &Habit::default(), moist, &[], |air| {
                air.rains(&mut rain);
            });
            let n = SMALL.side;
            for (i, r) in rain[3 * n * n..4 * n * n].iter().enumerate() {
                let kind = kinds[i / n / 4 * side + i % n / 4];
                all[kind] += f64::from(*r);
                count[kind] += 1.;
            }
        }
        let [below, beside, far] = [0, 1, 2].map(|k| all[k] / count[k]);
        let found = format!("{below} below showers, {beside} beside and {far} far from them");
        assert!(
            count[2] > 0. && below > 1.5 * beside && below > 6. * far,
            "{found}"
        );
    }
}
