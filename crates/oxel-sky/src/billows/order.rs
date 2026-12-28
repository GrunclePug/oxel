//! From the weather over a place to the air in which its clouds grow: warm and
//! stirred below their base, less firm than a cloud that rises in it, and under a
//! lid of warm dry air (as sounded in Siebesma and others 2003 for heaps, and in
//! Stevens and others 2005 for a closed layer).
use super::{Around, CP, Drive, GAS, SEA_LEVEL, Shape, VAPORISE, saturated};
use crate::planet::STANDARD_GRAVITY;
use oxel_systems::{
    params,
    params::{Unit, unit},
};

/// What the weather says of the clouds over a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    /// At the ground, Pa, and K near it.
    pub pressure: f64,
    pub t: f64,
    /// Height of their base, m.
    pub base: f64,
    /// Share of the land that they cover.
    pub cover: f64,
    /// kg/(m2 s) over all of the land, and how much of it in showers.
    pub rain: f64,
    pub showers: f64,
    /// How much warmer the free air is with each metre up when it is brought down
    /// again, K/m.
    pub firm: f64,
    /// Wind that takes the clouds along and wind 10 m above the ground, m/s to the
    /// east and north. The box goes with the first one.
    pub drift: [f64; 2],
    pub ground: [f64; 2],
    /// Sunlight on level ground, W/m2.
    pub sunlight: f64,
    /// That of the planet, m/s2.
    pub gravity: f64,
}
impl Default for Order {
    /// Noon of a fair day.
    fn default() -> Self {
        Self {
            pressure: 101_325.,
            t: 293.,
            base: 1000.,
            cover: 0.25,
            rain: 0.,
            showers: 0.,
            firm: 0.0035,
            drift: [8., 0.],
            ground: [5., 0.],
            sunlight: 700.,
            gravity: STANDARD_GRAVITY,
        }
    }
}

/// How much of something falls in an hour, on the screen, for kg/(m2 s).
const AN_HOUR: Unit = Unit {
    sign: "mm/h",
    one: 1. / 3600.,
};
const GRAMS: Unit = Unit {
    sign: "g/kg",
    one: 1e-3,
};
const MINUTES: Unit = Unit {
    sign: "min",
    one: 60.,
};
params! {
    /// How clouds differ with the weather, and how they follow it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Habit {
        /// From base to top, where heaps cover little of the sky.
        pub small: f64 = 400., "small heaps" [100.0..=4e3, "m", 50.];
        /// From base to top, where heaps cover half of the sky.
        pub large: f64 = 1400., "large heaps" [100.0..=7e3, "m", 50.];
        /// From base to top of a grey layer out of which nothing falls.
        pub dry: f64 = 450., "dry layer" [100.0..=4e3, "m", 50.];
        /// The same with heavy rain.
        pub wet: f64 = 2600., "rainy layer" [300.0..=7e3, "m", 50.];
        /// From base to top of showers with little rain.
        pub light: f64 = 2500., "light showers" [500.0..=7e3, "m", 50.];
        /// The same with heavy rain.
        pub strong: f64 = 6500., "heavy showers" [500.0..=8e3, "m", 50.];
        /// So much rain is heavy.
        pub heavy: f64 = 8. / 3600., "heavy rain" [1. / 3600.0..=50. / 3600., AN_HOUR];
        /// How warm the air is among heaps, between stirred air, 0, in which they shoot
        /// up, and a cloud that rises in it, 1, which holds them down.
        pub holds: f64 = 0.7, "firm air among heaps" [0.1..=1.2, unit::PERCENT, 0.01];
        /// The same in a grey layer.
        pub calms: f64 = 0.92, "firm air in a layer" [0.1..=1.2, unit::PERCENT, 0.01];
        /// How much less firm a layer is out of which heavy rain falls.
        pub stirs: f64 = 0.2, "unrest of heavy rain" [0.0..=0.6, unit::PERCENT, 0.01];
        /// How much of the moist and dry land shows in a layer.
        pub uneven: f64 = 0.3, "uneven layer" [0.0..=1., unit::PERCENT, 0.05];
        /// Humidity of the air among heaps, at their base.
        pub moist: f64 = 0.95, "humidity at the base" [0.2..=1., unit::PERCENT, 0.01];
        /// Humidity of the air among heaps, at their tops.
        pub drier: f64 = 0.55, "humidity at the tops" [0.1..=1., unit::PERCENT, 0.01];
        /// Drops in the air of a grey layer.
        pub closed: f64 = 4e-4, "water of a layer" [0.0..=2e-3, GRAMS, 5e-5];
        /// How much warmer the air is that ends the clouds above.
        pub lid: f64 = 4.5, "lid" [0.0..=15., "K", 0.1];
        /// How thick that air is.
        pub deep: f64 = 350., "depth of the lid" [50.0..=1500., "m", 10.];
        /// How much more water there is over moist land, and less over dry land, below
        /// the base.
        pub near: f64 = 0.03, "moist land below" [0.0..=0.3, unit::PERCENT, 0.005];
        /// The same among the clouds.
        pub aloft: f64 = 0.1, "moist land aloft" [0.0..=0.5, unit::PERCENT, 0.005];
        /// Wind changes by this share of itself with each km up.
        pub shear: f64 = 0.12, "wind shear" [0.0..=1., unit::PERCENT, 0.01];
        /// Share of the sunlight that the land gives to the air as heat and as vapour.
        pub gives: f64 = 0.44, "sunlight to the air" [0.0..=0.8, unit::PERCENT, 0.01];
        /// How much of that is vapour, over the share that wet land of this warmth has.
        pub evaporates: f64 = 1., "evaporation" [0.0..=1.2, unit::PERCENT, 0.05];
        /// In this time the air at large becomes that of the weather.
        pub renews: f64 = 1200., "air renews in" [120.0..=4. * 3600., MINUTES, 60.];
        /// In this time the air gets wetter or drier until the clouds cover as much of
        /// the sky as the weather says.
        pub learns: f64 = 1500., "cover follows in" [120.0..=4. * 3600., MINUTES, 60.];
        /// How much drier it gets for that, at most.
        pub dries: f64 = 0.3, "driest" [0.0..=0.5, unit::PERCENT, 0.01];
        /// How much wetter it gets for that, at most.
        pub soaks: f64 = 0.12, "wettest" [0.0..=0.5, unit::PERCENT, 0.01];
    }
}

fn mix(a: f64, b: f64, s: f64) -> f64 {
    a + (b - a) * s
}
fn ease(x: f64, low: f64, high: f64) -> f64 {
    let t = ((x - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Order {
    /// How much of all this is one closed layer, 0 to 1.
    fn closed(&self) -> f64 {
        ease(self.cover, 0.5, 0.95) * (1. - self.showers)
    }
    /// How much of the sky over the box is behind clouds that are higher than it. Rain that
    /// falls everywhere comes out of layers of many km.
    pub fn higher(&self) -> f64 {
        self.closed() * ease(self.rain * 3600., 0., 1.)
    }
    /// Up to where the clouds grow, m.
    pub fn reach(&self, habit: &Habit) -> f64 {
        let rain = (self.rain / habit.heavy).clamp(0., 1.).sqrt();
        let half = (self.cover / 0.5).clamp(0., 1.);
        let heaps = mix(habit.small, habit.large, half);
        let layer = mix(habit.dry, habit.wet, rain);
        let dry = mix(heaps, layer, self.closed());
        let wet = mix(layer, mix(habit.light, habit.strong, rain), self.showers);
        self.base + mix(dry, wet.max(dry), ease(rain, 0., 0.1))
    }
    /// The air between the clouds at a height, m, up to where planes fly.
    pub fn around(&self, habit: &Habit, z: f64) -> Around {
        // Cooler with each m by so much, and no colder than this (ISO 2533, 1975).
        const COOLER: f64 = 0.0065 / STANDARD_GRAVITY;
        const COLDEST: f64 = 216.65;
        let dry = self.gravity / CP;
        let cooler = COOLER * self.gravity;
        let over = (z - self.base).max(0.) / (self.reach(habit) - self.base);
        let free = self.t - dry * z.min(self.base) - cooler * (z - self.base).max(0.);
        let t = free.max(COLDEST);
        // The same water in all of the stirred air.
        let below = habit.moist * (0.5 + 0.5 * (z / self.base).min(1.));
        Around {
            t,
            pressure: self.pressure * (-self.gravity * z / (GAS * 0.5 * (self.t + t))).exp(),
            humid: mix(below, habit.drier, over.min(1.)),
            firm: if over <= 0. {
                0.
            } else if free > COLDEST {
                dry - cooler
            } else {
                dry
            },
            stirs: if over < 1. { 1e-3 } else { 1e-4 },
            gravity: self.gravity,
        }
    }
    /// The air in which such clouds grow. `wetter` is how much more water it gets
    /// than it says, as a share, so that as much of the sky is covered as the weather
    /// has it.
    pub fn drive(&self, shape: &Shape, habit: &Habit, wetter: f64) -> Drive {
        let base = self.base.clamp(shape.first, 0.5 * shape.top());
        let reach = self.reach(habit).min(0.8 * shape.top());
        let closed = self.closed();
        let rain = (self.rain / habit.heavy).clamp(0., 1.).sqrt();
        let stirred = self.t / (self.pressure / SEA_LEVEL).powf(GAS / CP);
        let (middles, levels) = (shape.middles(), shape.levels);
        let pressed = |exner: f64| SEA_LEVEL * exner.powf(CP / GAS);
        // Air that rises from the ground is just full of vapour at the base.
        let ground = (self.pressure / SEA_LEVEL).powf(GAS / CP);
        let at_base = ground - self.gravity * base / (CP * stirred);
        let water = saturated(stirred * at_base, pressed(at_base));
        let holds = mix(
            habit.holds,
            (habit.calms - habit.stirs * rain).max(0.),
            closed,
        );
        let deep = habit.deep;
        let warmer = habit.lid * mix(1., 0.4, self.showers);
        // Land that is wet through gives this share as vapour (Priestley and Taylor 1972),
        // little when it is cold and most of it when it is hot.
        let [colder, warmer_land] = [-0.5, 0.5].map(|d| saturated(self.t + d, self.pressure));
        let steep = VAPORISE / CP * (warmer_land - colder);
        let vapour = (habit.evaporates * steep / (steep + 1.)).min(1.);
        let gives = habit.gives * self.sunlight;
        let mut drive = Drive {
            pressure: self.pressure,
            gravity: self.gravity,
            showers: self.showers,
            renews: habit.renews,
            ground: [0, 1].map(|k| -self.drift[k]),
            drag: 4e-3,
            warms: gives * (1. - vapour) / (1.2 * CP),
            wets: gives * vapour / (1.2 * VAPORISE),
            shines: true,
            ..Drive::default()
        };
        // Warmth of the lid up to some height over the clouds, as a share of all of it.
        let lid = |over: f64| {
            let t = (over / (2. * deep)).clamp(0., 1.);
            2. * t - 2. * t.powi(3) + t.powi(4)
        };
        let (mut exner, mut below, mut heat) = (ground, 0., stirred);
        // The last level of the clouds, and its potential temperature.
        let mut top = (base, stirred);
        for z in middles {
            exner -= self.gravity * (z - below) / (CP * heat);
            let pressure = pressed(exner);
            let over = ((z - base) / (reach - base)).max(0.);
            if z > base && z < reach {
                heat = stirred + holds * (risen(stirred, water, exner, pressure) - stirred);
                top = (z, heat);
            } else if z > base {
                // The lid, and the free air over it.
                let (from, firm) = (top.0, self.firm.max(1e-3));
                heat = top.1 + warmer * lid(z - from) + firm * (z - from);
            }
            below = z;
            let full = saturated(heat * exner, pressure);
            let some = if z <= base {
                water * (1. - 0.02 * z / base)
            } else {
                let heaps = full * mix(habit.moist, habit.drier, over.min(1.));
                let layer = full + habit.closed * (1. + 2. * rain);
                let free = mix(habit.drier, 0.3, ease(over, 1., 1.5)) * full;
                let clouds = mix(heaps, layer, closed);
                mix(
                    clouds,
                    free,
                    ease(z, reach - 0.3 * deep, reach + 0.7 * deep),
                )
            };
            let within = 1. - ease(over, 0.8, 1.2);
            drive.heat.push(heat);
            drive.water.push(some.max(1e-6) * (1. + wetter * within));
            // Showers stay where the weather has them, or it would rain out of a blue sky.
            let swing = if z <= base {
                habit.near
            } else {
                habit.aloft * (1. + 1.5 * self.showers)
            };
            drive
                .swing
                .push(swing * within * (1. - closed * (1. - habit.uneven)));
            // Slow near the ground, and faster than the clouds go high above them.
            let slow = 1. - ease(z, 0., 0.7 * base);
            let middle = 0.5 * (base + reach);
            let fast = habit.shear * ((z - middle) / 1000.).clamp(-3., 3.);
            drive.wind.push([0, 1].map(|k| {
                let past = self.ground[k] - self.drift[k];
                past * slow + self.drift[k] * fast * (1. - slow)
            }));
        }
        debug_assert_eq!(drive.heat.len(), levels);
        drive
    }
}

/// Potential temperature of a cloud that rose from the ground without mixing, K.
fn risen(heat: f64, water: f64, exner: f64, pressure: f64) -> f64 {
    let cold = heat * exner;
    let mut t = cold;
    for _ in 0..8 {
        let full = saturated(t, pressure);
        let steep = (saturated(t + 0.1, pressure) - full) / 0.1;
        let gives = VAPORISE / CP;
        let off = t - cold - gives * (water - full).max(0.);
        t -= off / (1. + gives * steep);
    }
    t.max(cold) / exner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Billows;
    use oxel_systems::params::{Board, Order as Turn, Tuned, Value};

    /// The air has no upside down in it, and is full where the clouds should be.
    fn holds(habit: &Habit) {
        let shape = Shape::default();
        for cover in [0., 0.25, 0.6, 1.] {
            for (rain, showers) in [(0., 0.), (5. / 3600., 0.), (12. / 3600., 1.)] {
                for (t, base) in [(268., 400.), (293., 1000.), (308., 3000.)] {
                    let order = Order {
                        cover,
                        rain,
                        showers,
                        t,
                        base,
                        ..Order::default()
                    };
                    let drive = order.drive(&shape, habit, 0.);
                    let steps = drive.heat.windows(2);
                    let up = steps.into_iter().all(|h| h[1] >= h[0] - 1e-9);
                    assert!(up, "{order:?} {habit:?}");
                    let some = drive.water.iter().all(|w| (0. ..0.1).contains(w));
                    assert!(some, "{order:?} {habit:?}");
                    assert!(order.reach(habit) >= base + 100.);
                }
            }
        }
    }
    #[test]
    fn any_weather_makes_air_that_holds() {
        holds(&Habit::default());
    }

    /// Whatever a player turns, alone or many at once.
    #[test]
    fn any_habit_makes_air_that_holds() {
        let mut habit = Tuned::new(Habit::default());
        let mut board = Board::default();
        board.read(&mut habit);
        let mut turn = |ends: &dyn Fn(usize) -> Option<usize>| {
            for (i, row) in board.rows.iter().enumerate() {
                let Some(end) = ends(i) else { continue };
                let to = Turn::Set(row.path.clone(), Value::Number(row.spec.range[end]));
                assert!(to.obey(&mut habit).is_empty(), "{}", row.path);
            }
            holds(&habit);
            assert!(Turn::Reset(String::new()).obey(&mut habit).is_empty());
        };
        for i in 0..board.rows.len() {
            for end in [0, 1] {
                turn(&|k| (k == i).then_some(end));
            }
        }
        let dice = |a: usize, b: usize| (a * 7919 + b * 104_729).wrapping_mul(2_654_435_761) >> 13;
        for many in 1..200 {
            turn(&|k| [None, Some(0), Some(1)][dice(many, k) % 3]);
        }
    }

    /// Rain that falls everywhere comes out of high layers, a shower does not.
    #[test]
    fn only_a_rainy_day_has_higher_clouds() {
        let higher = |cover: f64, rain: f64, showers: f64| {
            let order = Order {
                cover,
                rain: rain / 3600.,
                showers,
                ..Order::default()
            };
            order.higher()
        };
        assert_eq!([higher(1., 8., 0.), higher(1., 0., 0.)], [1., 0.]);
        assert_eq!([higher(0.3, 8., 0.), higher(1., 8., 1.)], [0., 0.]);
    }

    /// Fair weather has a few heaps, a grey day has none of the blue left.
    #[test]
    fn clouds_fit_the_weather() {
        let shape = Shape {
            side: 32,
            levels: 40,
            cell: 200.,
            first: 60.,
            grows: 1.05,
        };
        let made = |order: Order| {
            let mut air = Billows::new(shape, order.drive(&shape, &Habit::default(), 0.));
            // Warm air takes half an hour from the ground to the first clouds.
            (0..150).for_each(|_| air.step(20., &[]));
            air.whole()
        };
        let fair = made(Order::default());
        let grey = made(Order {
            cover: 1.,
            sunlight: 100.,
            ..Order::default()
        });
        assert!((0.02..0.6).contains(&fair.cover), "{fair:?}");
        assert!(grey.cover > 0.95 && grey.water > 0.02, "{grey:?}");
        assert!(fair.base > 700. && grey.base > 700., "{fair:?} {grey:?}");
    }
}
