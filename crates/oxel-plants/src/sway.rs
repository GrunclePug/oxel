//! A standing tree in the wind, for whoever draws it. Its top is a mass on a
//! spring that the wind pushes, so no change of the wind moves it at once. A tree
//! that something shook or that a gust may throw is a [`Moving`](crate::Moving)
//! body instead.
use crate::{beam::Chain, math::*, moving::DAMPING, species::Tree};

/// Wind for which the way is worked out, m/s.
const WIND: f64 = 10.;
/// Stiffness of roots in loam over DBH to the power 2.5. The pull of `strength`
/// finds 0.4 to 1.5 of it for stems of 0.1 to 0.7 m.
const ROOTS: f64 = 6.5e7;

/// In a wind stronger than its wood bears a crown gives way: twigs stream, fold up and
/// lose leaves. After such a gust it opens again little by little, in about so many
/// seconds. A guess, as no measurement was found. It has to be longer than any tree
/// sways, or the push would change with each swing.
const FOLDS: f64 = 20.;
/// No tree is drawn with its top farther aside than this share of its height. A
/// stem that bears more slips out of the wind.
const LOW: f64 = 0.5;

/// Five numbers for each tree and one for its species.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sway {
    /// Time of its slowest sway, s.
    pub period: f64,
    /// How far a steady wind of 10 m/s bends its top, m.
    pub top: f64,
    /// A place on the stem goes with the top by its share of the height to this
    /// power.
    pub power: f64,
    /// Its way grows with the speed of the wind to this power above 10 m/s, where
    /// crowns fold up, and with the square below.
    pub grows: f64,
    /// Share of the way of the top that the middle of the push goes.
    pub middle: f64,
    /// Way of the top at which its wood breaks, m.
    pub most: f64,
}
impl Sway {
    /// Under a gravity, m/s².
    pub fn of(tree: &Tree, gravity: f64) -> Self {
        let chain = Chain::few(tree, ROOTS * tree.dbh.powf(2.5));
        let period = chain.period(gravity).min(10.);
        // The weight of a bent tree bends it further.
        let more = (period / chain.period(0.)).powi(2);
        let (high, long) = (tree.height, tree.crown_length());
        let [force, arm] = tree.wind(WIND, AIR);
        // The crown is a cone, so most of the push is low in it.
        let moment = |z: f64| {
            if high - z < long {
                force * (high - z).powi(3) / (3. * long * long)
            } else {
                force * (arm - z)
            }
        };
        let joints = chain.joints.iter().zip(&chain.spring);
        let turns: Vec<_> = joints.map(|(&z, k)| (z, more * moment(z) / k)).collect();
        let way = |y: f64| -> f64 { turns.iter().map(|(z, turn)| turn * (y - z).max(0.)).sum() };
        let top = way(high);
        // Its way goes with the push, and so does the load of its wood.
        let low = 0.3f64.min(0.1 * high);
        let loads = (0..40).map(|i| low + (0.97 * high - low) * f64::from(i) / 39.);
        let load = loads
            .map(|z| more * moment(z) / tree.breaks_at(z))
            .fold(0., f64::max);
        Self {
            period,
            top,
            power: (way(0.5 * high) / top).max(1e-3).log(0.5).clamp(1., 5.),
            grows: 2. - tree.kind.drag[1],
            middle: way(arm) / top,
            most: (top / load).min(LOW * high),
        }
    }
    fn power_at(&self, speed: f64) -> f64 {
        if speed > WIND { self.grows } else { 2. }
    }
    fn way(&self, speed: f64) -> f64 {
        self.top * (speed / WIND).powf(self.power_at(speed))
    }
    /// What is left of a way that its wood does not bear. In a stronger wind a tree
    /// breaks or uproots, and that is up to a body. Until then gusts bend it as far as
    /// it bears.
    fn bears(&self, way: f64) -> f64 {
        self.within(way, 4)
    }
    /// A way that stays below the largest, and is itself until close to it if `sharp` is high.
    fn within(&self, way: f64, sharp: i32) -> f64 {
        way / (1. + (way / self.most).powi(sharp)).powf(1. / f64::from(sharp))
    }
    /// Where a steady wind at its crown holds the top, from where it stands in
    /// still air, m.
    pub fn rests(&self, wind: DVec3) -> DVec3 {
        let way = self.way(wind.with_y(0.).length());
        self.holds(wind, self.takes(way))
    }
    /// The same if its crown takes only a share of that wind's push.
    fn holds(&self, wind: DVec3, takes: f64) -> DVec3 {
        let speed = wind.with_y(0.).length();
        if speed < 1e-3 {
            return DVec3::ZERO;
        }
        takes * self.way(speed) / speed * wind.with_y(0.)
    }
    /// Share of the push that is left on a crown once a gust has bent it by such a way.
    fn takes(&self, most: f64) -> f64 {
        if most > 0. {
            self.bears(most) / most
        } else {
            1.
        }
    }
    /// Share of the critical damping in such a wind. A crown that swings feels
    /// more wind on its way against it and less with it: the push falls by
    /// `power F / v` for each m/s of the middle of the crown. Over the mass that
    /// goes along, which follows from the period and the way, the push itself
    /// cancels. The wood adds its own.
    pub fn damping(&self, speed: f64) -> f64 {
        self.damps(speed, self.takes(self.way(speed)))
    }
    /// The same if its crown takes only a share of the push.
    fn damps(&self, speed: f64, takes: f64) -> f64 {
        let turns = 2. * PI / self.period;
        let way = takes * self.way(speed);
        let air = self.power_at(speed) * self.middle * turns * way / (2. * speed.max(1e-3));
        (DAMPING + air).min(0.9)
    }
    /// Share of the way of the top at a share of the height.
    pub fn at(&self, share: f64) -> f64 {
        share.clamp(0., 1.).powf(self.power)
    }
}

/// Gusts at one place come as so many tones, from the slowest to the fastest, Hz.
const TONES: usize = 10;
const TONE: [f64; 2] = [0.15, 1.5];
/// Shortest gust that the wind of a world has itself, m, see `oxel_sky::wind`.
const CARRIED: f64 = 58.;
/// Swing of the wind over its mean above open land at 20 m.
const TURBULENCE: f64 = 0.2;
/// Speed at which the pattern of the tones passes, m/s, and the narrowest gust, m.
/// Gusts over a spruce stand are about as wide as its trees are high (Gardiner
/// 1995, Wind and Trees), so what one tree does its neighbours do as well.
const PASSES: f64 = 15.;
const NARROW: f64 = 40.;

fn tone(k: usize) -> f64 {
    TONE[0] * (TONE[1] / TONE[0]).powf(k as f64 / (TONES - 1) as f64)
}

/// The gusts of a moment that are too short for the wind of a world, but not for a
/// tree. The same for all trees around that feel about the same wind.
#[derive(Clone, Copy, Debug)]
pub struct Gusts([[f64; 2]; TONES]);
impl Gusts {
    /// A wind without any.
    pub const NONE: Self = Self([[0.; 2]; TONES]);
    /// At a time in s, in a mean wind over the crowns of so many m/s. Energy by
    /// frequency as in Eurocode 1-4, annex B, at 15 m.
    pub fn new(time: f64, speed: f64) -> Self {
        let speed = speed.max(0.1);
        let long = 300. * (15f64 / 200.).powf(0.67);
        let step = (TONE[1] / TONE[0]).ln() / (TONES - 1) as f64;
        Self(std::array::from_fn(|k| {
            let hertz = tone(k);
            let f = hertz * long / speed;
            let energy = 6.8 * f / (1. + 10.2 * f).powf(5. / 3.);
            // A fast wind carries longer ones by itself.
            let own = ((hertz * CARRIED / speed).ln() / step + 0.5).clamp(0., 1.);
            let swing = TURBULENCE * (2. * energy * step * own).sqrt();
            let (sin, cos) = (2. * PI * (hertz * time).fract()).sin_cos();
            [swing * sin, swing * cos]
        }))
    }
}

/// The top of a standing tree on its way.
#[derive(Clone, Copy, Debug)]
pub struct Swing {
    /// From where it stands in still air, m, and its speed, m/s.
    at: DVec3,
    speed: DVec3,
    /// Where the wind would hold it.
    rests: DVec3,
    /// How far the strongest gust lately would have bent a crown that never folds, m.
    most: f64,
    /// Cosine and sine of the phase in which each tone meets this place.
    meets: [[f32; 2]; TONES],
}
impl Swing {
    /// Held by a wind that has blown for long. The place is in metres from any
    /// origin that its neighbours share.
    pub fn new(sway: &Sway, wind: DVec3, place: [f64; 2]) -> Self {
        let meets = std::array::from_fn(|k| {
            // The tones come from all around, by the golden angle, so that they meet
            // in the same way nowhere else.
            let (z, x) = (k as f64 * 2.399_963).sin_cos();
            let per_m = (tone(k) / PASSES).min(1. / NARROW);
            let phase = 1.7 * k as f64 - 2. * PI * (per_m * (x * place[0] + z * place[1])).fract();
            [phase.cos() as f32, phase.sin() as f32]
        });
        let rests = sway.rests(wind);
        Self {
            at: rests,
            speed: DVec3::ZERO,
            rests,
            most: sway.way(wind.with_y(0.).length()),
            meets,
        }
    }
    /// Where a picture has the top, from where it stands in still air, m. One that
    /// swings on past where the wind holds it still bends no farther than it bears. All
    /// below is as it swings, or a storm would hold it still there.
    pub fn top(&self, sway: &Sway) -> DVec3 {
        let way = self.at.length();
        if way < 1e-6 {
            return self.at;
        }
        sway.within(way, 12) / way * self.at
    }
    /// The wind at its crown with the gusts of this moment.
    pub fn feels(&self, wind: DVec3, gusts: &Gusts) -> DVec3 {
        let (mut along, mut across) = (0., 0.);
        for ([sin, cos], [a, b]) in gusts.0.iter().zip(self.meets) {
            let (a, b) = (f64::from(a), f64::from(b));
            along += sin * a + cos * b;
            // The same a quarter turn later, weaker as measured across a wind.
            across += cos * a - sin * b;
        }
        (1. + along) * wind + 0.75 * across * dvec3(-wind.z, 0., wind.x)
    }
    /// Go on for so many seconds in which the wind became what it is now. One long
    /// step ends where many short ones do, as far as the wind changed evenly.
    pub fn go_on(&mut self, sway: &Sway, wind: DVec3, gusts: &Gusts, dt: f64) {
        if dt <= 0. {
            return;
        }
        let felt = self.feels(wind, gusts);
        let speed = felt.with_y(0.).length();
        self.most = sway.way(speed).max(self.most * (-dt / FOLDS).exp());
        // So the strongest gusts bend it as far as it bears, and it swings below that.
        let takes = sway.takes(self.most);
        let calm = sway.damps(speed, takes);
        let own = 2. * PI / sway.period;
        let next = sway.holds(felt, takes);
        // `x'' + 2 calm own x' + own² (x - rests) = 0`, where `rests` goes evenly from
        // the last place to the next. The top follows it with a lag and swings about
        // that.
        let slides = (next - self.rests) / dt;
        let lag = 2. * calm / own * slides;
        let (y, v) = (self.at - self.rests + lag, self.speed - slides);
        let turns = own * (1. - calm * calm).sqrt();
        let (sin, cos) = (turns * dt).sin_cos();
        let left = (-calm * own * dt).exp();
        self.at = next - lag + left * (cos * y + sin / turns * (v + calm * own * y));
        self.speed = slides + left * (cos * v - sin / turns * (calm * own * v + own * own * y));
        self.rests = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::species::*;

    fn trees() -> [Tree; 5] {
        [
            (&BIRCH, 34.),
            (&SPRUCE, 45.),
            (&PINE, 45.),
            (&OAK, 45.),
            (&HAZEL, 34.),
        ]
        .map(|(kind, years)| Tree::aged(kind, years))
    }
    /// Way of the top along the wind at each frame.
    fn film(
        sway: &Sway,
        place: [f64; 2],
        rate: f64,
        seconds: f64,
        wind: impl Fn(f64) -> f64,
    ) -> Vec<f64> {
        let mut swing = Swing::new(sway, wind(0.) * DVec3::X, place);
        let frame = |i: usize| {
            let (time, speed) = (i as f64 / rate, wind(i as f64 / rate));
            swing.go_on(
                sway,
                speed * DVec3::X,
                &Gusts::new(time, speed),
                if i > 0 { 1. / rate } else { 0. },
            );
            swing.top(sway).x
        };
        (0..(seconds * rate) as usize).map(frame).collect()
    }
    /// How far the third of three frames is from where the first two led, at most.
    fn kink(film: &[f64]) -> f64 {
        film.windows(3)
            .map(|w| (w[2] - 2. * w[1] + w[0]).abs())
            .fold(0., f64::max)
    }

    /// When a storm steps wind speed up six times a second, drawing tops at the
    /// instantaneous equilibrium makes them jump by up to 0.7 m each step. With
    /// damped sway, a stepped wind is indistinguishable from one that grows evenly.
    #[test]
    fn no_step_of_the_wind_moves_a_top_at_once() {
        let grows = |t: f64| 4. + (6. * t).min(45.) * 30. / 45.;
        let steps = |t: f64| grows((6. * t + 1e-9).floor() / 6.);
        for tree in trees() {
            let sway = Sway::of(&tree, STANDARD_GRAVITY);
            let [even, is] = [
                kink(&film(&sway, [0.; 2], 30., 8., grows)),
                kink(&film(&sway, [0.; 2], 30., 8., steps)),
            ];
            assert!(
                is < 1.2 * even && is < 0.02,
                "{}: {is} m, {even} m in an even wind",
                tree.kind.name
            );
        }
    }
    #[test]
    fn it_swings_the_same_at_any_rate() {
        for tree in trees() {
            let sway = Sway::of(&tree, STANDARD_GRAVITY);
            let [slow, fast] = [15usize, 240].map(|rate| {
                let film = film(&sway, [3., 8.], rate as f64, 20., |t| {
                    14. + 4. * (0.7 * t).sin()
                });
                film.into_iter().step_by(rate / 15).collect::<Vec<_>>()
            });
            let far = slow
                .iter()
                .zip(&fast)
                .map(|(a, b)| (a - b).abs())
                .fold(0., f64::max);
            assert!(far < 0.03 * sway.way(18.), "{}: {far} m", tree.kind.name);
        }
    }
    /// Trees lean and swing as those beside them do, and calm down in still air.
    #[test]
    fn neighbours_go_together_and_come_to_rest() {
        for tree in trees() {
            let sway = Sway::of(&tree, STANDARD_GRAVITY);
            let films = [[0., 0.], [3., 3.]].map(|place| film(&sway, place, 30., 300., |_| 12.));
            let mean = films
                .each_ref()
                .map(|f| f.iter().sum::<f64>() / f.len() as f64);
            let with = |a: usize, b: usize| {
                films[a]
                    .iter()
                    .zip(&films[b])
                    .map(|(x, y)| (x - mean[a]) * (y - mean[b]))
                    .sum::<f64>()
            };
            let alike = with(0, 1) / (with(0, 0) * with(1, 1)).sqrt();
            assert!(alike > 0.5, "{}: {alike}", tree.kind.name);
            let still = film(
                &sway,
                [0.; 2],
                30.,
                400.,
                |t| if t < 20. { 12. } else { 0. },
            );
            assert!(
                still[still.len() - 1].abs() < 1e-3 && still.iter().any(|x| *x < -0.05 * mean[0])
            );
        }
    }
    /// In a hurricane tops went farther than their trees are high and came back,
    /// beside others that stood straight. Now they bend no farther than wood bears,
    /// never stand up while the wind blows, and lean as their neighbours do.
    #[test]
    fn a_hurricane_bends_no_stem_to_the_ground() {
        for tree in trees() {
            let sway = Sway::of(&tree, STANDARD_GRAVITY);
            let films = [[0., 0.], [4., 0.]].map(|place| film(&sway, place, 30., 60., |_| 45.));
            let name = tree.kind.name;
            assert!(
                sway.most <= 0.5 * tree.height && sway.top < sway.most,
                "{name}: {sway:?}"
            );
            for (a, b) in films[0].iter().zip(&films[1]) {
                assert!(a.max(*b) <= sway.most && a.min(*b) > 0., "{name}: {a} m");
                assert!(
                    (a - b).abs() < 0.3 * sway.most,
                    "{name}: {a} m beside {b} m"
                );
            }
        }
    }
    /// The tops of a birch and an oak stood within a hand's breadth at their largest lean
    /// for as long as a storm blew. In its gusts they go to and fro by metres.
    #[test]
    fn a_storm_does_not_hold_it_still() {
        for tree in [Tree::aged(&BIRCH, 15.), Tree::aged(&OAK, 45.)] {
            let sway = Sway::of(&tree, STANDARD_GRAVITY);
            // Its own wind swings by a sixth at this speed.
            let gusts = |t: f64| 32. + 7.5 * (2. * PI * t / 7.).sin();
            let film = film(&sway, [0.; 2], 60., 60., gusts);
            let moves = film[600..].as_chunks::<180>().0.iter().map(|c| {
                let [low, high] = [f64::min, f64::max]
                    .map(|f| c.iter().copied().reduce(f).expect("three seconds"));
                high - low
            });
            let least = moves.fold(f64::INFINITY, f64::min);
            assert!(
                least > 0.11 * sway.most,
                "{}: {least} m of {} m in 3 s",
                tree.kind.name,
                sway.most
            );
            assert!(film.iter().all(|x| *x < sway.most));
        }
    }
    /// A gust folds a crown up, and later it stands as if there had been none.
    #[test]
    fn a_crown_opens_again_after_a_gust() {
        let sway = Sway::of(&Tree::aged(&OAK, 45.), STANDARD_GRAVITY);
        let [gust, none] = [40., 20.].map(|most| {
            film(
                &sway,
                [0.; 2],
                30.,
                120.,
                |t| if t < 5. { most } else { 20. },
            )
        });
        let mean = |film: &[f64], [from, to]: [usize; 2]| {
            film[30 * from..30 * to].iter().sum::<f64>() / (30 * (to - from)) as f64
        };
        let [soon, late] = [[10, 20], [100, 120]].map(|at| mean(&gust, at) / mean(&none, at));
        assert!(soon < 0.9, "it took no less of the wind: {soon}");
        assert!((late - 1.).abs() < 0.01, "it stays folded: {late}");
    }
    /// It swings about as far as the gust factor of Davenport 1967 says. Its slow
    /// part is in the wind of a world and not here.
    #[test]
    fn gusts_swing_it_as_far_as_measured() {
        let sway = Sway::of(&Tree::aged(&BIRCH, 34.), STANDARD_GRAVITY);
        let film = film(&sway, [0.; 2], 30., 600., |_| WIND);
        let mean = film.iter().sum::<f64>() / film.len() as f64;
        let swings = (film.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / film.len() as f64)
            .sqrt()
            / mean;
        let f = 300. * (15f64 / 200.).powf(0.67) / (sway.period * WIND);
        let energy = 6.8 * f / (1. + 10.2 * f).powf(5. / 3.);
        let want = 2. * TURBULENCE * (PI / (4. * sway.damping(WIND)) * energy).sqrt();
        assert!(
            (0.5..1.5).contains(&(swings / want)),
            "{swings} of the way, {want} expected"
        );
    }
}
