//! Whatever happens to a column, it stays one: every number in it is one, and no stock
//! is less than nothing. See the test of the same name in `terrain-soil`.
use terrain_hydro::{advance_column, exchange_column, Column, Forcing, Spray};
use terrain_soil::native::snow::{Press, Snow};

/// Amounts as they come out of differences and shares, not as anybody would choose them.
const SHARES: [f64; 10] = [
    0.,
    5e-324,
    1e-318,
    1e-300,
    1e-160,
    1e-17,
    1e-9,
    0.3,
    1. - f64::EPSILON / 2.,
    1.,
];
const AREA: f64 = 0.07 * 0.07;

/// Whole numbers without a pattern, the same in every run.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % sides
    }
    fn share(&mut self) -> f64 {
        SHARES[self.roll(SHARES.len())]
    }
    fn speed(&mut self) -> f64 {
        [0., 1e-9, -0.3, 4.][self.roll(4)] * self.share()
    }
    fn column(&mut self) -> Column {
        let mut c = Column {
            soil: std::array::from_fn(|_| {
                if self.roll(2) == 0 {
                    0.
                } else {
                    0.4 * self.share()
                }
            }),
            compaction: self.share(),
            damp: self.share(),
            stress_pa: 5. * self.share(),
            bare_rough: 2e-3,
            ..Column::default()
        };
        c.water.bed = [0., 611.37, -3.1][self.roll(3)];
        c.water.depth = 0.3 * self.share();
        if c.water.depth > 0. {
            (c.water.vx, c.water.vz) = (self.speed(), self.speed());
            for k in 0..3 {
                let mud = 0.05 * c.water.depth * self.share();
                (c.water.cargo[k + 1], c.water.cargo[13 + k]) = (0.7 * mud, mud);
            }
            c.water.cargo[0] = 0.1 * c.water.depth * self.share();
        }
        c.pore_water = c.pore_capacity() * self.share();
        c.soak = c.pore_water * self.share();
        c.front = if c.soak > 0. { 0.2 * self.share() } else { 0. };
        c.snow_swe = 0.1 * self.share();
        if c.snow_swe > 0. {
            c.snow_depth = c.snow_swe * [1.1, 3., 9.][self.roll(3)];
            c.snow_liquid = 0.05 * c.snow_depth * self.share();
            c.snow_temp_c = if c.snow_liquid > 0. {
                0.
            } else {
                -8. * self.share()
            };
            c.snow_pressed_m = 0.1 * self.share();
            c.snow_bond = self.share();
            c.snow_grain_m = 3e-4;
            c.snow_velocity = [self.speed(), self.speed()];
        }
        c
    }
}
/// What of it is no number, or less than nothing.
fn unsound(c: &Column) -> Vec<&'static str> {
    let stocks = [
        ("soil", c.soil.into_iter().fold(f64::INFINITY, f64::min)),
        ("water", c.water.depth),
        (
            "cargo",
            c.water.cargo.iter().copied().fold(f64::INFINITY, f64::min),
        ),
        ("pores", c.pore_water),
        ("soak", c.soak),
        ("ice", c.snow_swe),
        ("snow", c.snow_depth),
        ("wet snow", c.snow_liquid),
    ];
    let labels = [
        ("all soil", c.soil.iter().sum()),
        ("all cargo", c.water.cargo.iter().sum()),
        ("bed", c.water.bed),
        ("flow", c.water.vx + c.water.vz),
        ("front", c.front),
        ("damp", c.damp),
        ("compaction", c.compaction),
        ("warmth", c.snow_temp_c),
        ("slide", c.snow_velocity[0] + c.snow_velocity[1]),
        ("pressed", c.snow_pressed_m),
        ("bond", c.snow_bond),
        ("grain", c.snow_grain_m),
        ("stress", c.stress_pa),
        ("ground water", c.ground_water()),
        ("wetted", c.wetted()[0] + c.wetted()[1]),
    ];
    let less = stocks
        .into_iter()
        .filter(|(_, v)| !v.is_finite() || *v < 0.);
    let none = labels
        .into_iter()
        .filter(|(_, v): &(_, f64)| !v.is_finite());
    let weightless = (c.snow_depth > 0. && c.snow_swe <= 0.).then_some("snow without ice");
    less.chain(none)
        .map(|(name, _)| name)
        .chain(weightless)
        .collect()
}

#[test]
fn nothing_makes_a_column_that_is_none() {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let mut wrong = std::collections::BTreeMap::<(&str, Vec<&str>), (usize, String)>::new();
    let mut did = std::collections::BTreeMap::<&str, usize>::new();
    for _ in 0..300_000 {
        let mut c = dice.column();
        let mut now = 0.;
        // Some of what happens to a cell in a few ticks, in any order.
        for _ in 0..4 {
            let before = c;
            let dt = [1. / 240., 1. / 60., 1.][dice.roll(3)];
            now += dt;
            let what = match dice.roll(10) {
                0 | 1 => {
                    let f = Forcing {
                        air_temp_c: [-8., 0., 12.][dice.roll(3)],
                        rain_mps: 1e-5 * dice.share(),
                        snowfall_mps: 1e-6 * dice.share(),
                        solar_wm2: 500. * dice.share(),
                        heat_transfer_wm2k: 20. * dice.share(),
                        wind_mps: 5. * dice.share(),
                        time_s: now,
                    };
                    if dice.roll(2) == 0 {
                        advance_column(&mut c, f, dt)
                    } else {
                        exchange_column(&mut c, f, dt)
                    };
                    "weather"
                }
                2 => {
                    c.lift(AREA, c.water.depth * AREA * dice.share());
                    "lift"
                }
                3 => {
                    let volume = 1e-3 * dice.share();
                    c.land(
                        AREA,
                        Spray {
                            volume,
                            velocity: [dice.speed(), dice.speed(), dice.speed()],
                            ..Spray::default()
                        },
                    );
                    "land"
                }
                4 => {
                    c.moisten(0.1 * dice.share() * [1., -1.][dice.roll(2)]);
                    "moisten"
                }
                5 => {
                    c.percolate(dt);
                    "percolate"
                }
                6 => {
                    c.add_impulse(AREA, [30. * dice.speed(), 30. * dice.speed()]);
                    "push"
                }
                7 => {
                    let load = Press {
                        pascals: 2e5 * dice.share(),
                        covered: dice.share(),
                        width: 0.3,
                        passes: dice.share(),
                        dt,
                    };
                    c.press_snow(load, now);
                    c.squeeze_snow(load, now);
                    "press snow"
                }
                8 => {
                    let swe = 0.02 * dice.share();
                    c.cover_with(
                        &Snow {
                            swe,
                            depth: 5. * swe,
                            ..Snow::default()
                        },
                        now,
                    );
                    "cover"
                }
                _ => {
                    c.warm_snow([-20., 0., 300.][dice.roll(3)], 1e4 * dice.share(), now, dt);
                    "warm"
                }
            };
            *did.entry(what).or_default() += usize::from(c != before);
            let bad = unsound(&c);
            if !bad.is_empty() {
                let found = wrong
                    .entry((what, bad))
                    .or_insert((0, format!("{before:?}\n     -> {c:?}")));
                found.0 += 1;
                break;
            }
        }
    }
    assert!(
        did.len() == 9 && did.values().all(|n| *n > 5000),
        "too little happened: {did:?}"
    );
    let told: Vec<_> = wrong
        .iter()
        .map(|(what, (n, first))| format!("{what:?}, {n} times, first: {first}"))
        .collect();
    assert!(told.is_empty(), "{}", told.join("\n"));
}
