//! Whatever happens to a layer, it stays a layer: every number in it is one, and no
//! soil is less than nothing. What is left of a column that was taken away but for a
//! last bit is as thin as a number can be, and a share of that is nothing divided by
//! nothing.
use oxel_soil::*;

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
    /// Loose metres of the four minerals.
    fn soil(&mut self) -> [f64; 4] {
        std::array::from_fn(|_| {
            if self.roll(2) == 0 {
                0.
            } else {
                0.4 * self.share()
            }
        })
    }
    fn speed(&mut self) -> f64 {
        [0., 1e-9, -0.3, 4.][self.roll(4)] * self.share()
    }
    fn layer(&mut self) -> Layer {
        Layer {
            bed: [0., 611.37, -3.1][self.roll(3)],
            soil: self.soil(),
            velocity: [self.speed(), self.speed()],
            travel: [self.speed(), self.speed(), self.speed()],
            moisture: self.share(),
            compaction: self.share(),
            passes: 3. * self.share(),
            rut: 0.1 * self.share(),
            confinement: 1e5 * self.share(),
            firmness: 1e6 * self.share(),
        }
    }
}
/// What of it is no number.
fn unsound(l: &Layer) -> Vec<&'static str> {
    let Layer {
        bed,
        soil,
        velocity: [u, w],
        travel: [x, y, z],
        moisture,
        compaction,
        passes,
        rut,
        confinement,
        firmness,
    } = *l;
    let least = soil.into_iter().fold(0., f64::min);
    let all = [
        ("bed", bed),
        ("soil", soil.iter().sum()),
        ("less than nothing", if least < 0. { f64::NAN } else { 0. }),
        ("velocity", u + w),
        ("travel", x + y + z),
        ("moisture", moisture),
        ("compaction", compaction),
        ("passes", passes),
        ("rut", rut),
        ("confinement", confinement),
        ("firmness", firmness),
        ("depth", l.depth()),
        ("density", l.density()),
    ];
    all.into_iter()
        .filter(|(_, v)| !v.is_finite())
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn nothing_makes_a_layer_that_is_none() {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let mut wrong = std::collections::BTreeMap::<(&str, Vec<&str>), (usize, String)>::new();
    for _ in 0..400_000 {
        let mut l = dice.layer();
        // Some of what happens to a cell in a few ticks, in any order.
        for _ in 0..4 {
            let before = l;
            let what = match dice.roll(7) {
                0 => {
                    l.drag(l.depth() * dice.share());
                    "drag"
                }
                1 => {
                    l.excavate(0.1 * dice.share());
                    "excavate"
                }
                2 => {
                    let volume = dice.soil().map(|h| h * AREA);
                    l.deposit_moist(
                        volume,
                        AREA,
                        [dice.speed(), dice.speed()],
                        [dice.speed(); 3],
                        dice.share(),
                    );
                    "deposit"
                }
                3 => {
                    let load = Load {
                        pressure: 2e5 * dice.share(),
                        width: 0.3,
                        length: 0.3,
                        exposure: dice.share(),
                        target_sinkage: (dice.roll(2) == 0).then(|| 0.2 * dice.share()),
                        impulse: [30. * dice.speed(), 30. * dice.speed()],
                        reach: (dice.roll(2) == 0).then(|| 0.2 * dice.share()),
                        dt: 1. / 240.,
                    };
                    l.press_covered(load, AREA, dice.share(), dice.share());
                    "press"
                }
                4 => {
                    // As stones leave under a tyre: a volume, at most all there is.
                    let volume = l.soil.map(|h| (dice.share() * 0.4 * AREA).min(h * AREA));
                    l.lose(volume.map(|v| v / AREA));
                    "lose"
                }
                5 => {
                    // The top runs away over the rest, all of it or a part. One thinner than
                    // what lodges in the bed never runs.
                    let was = l.top((l.depth() * dice.share()).max(LODGED_M));
                    let mut now = was;
                    now.drag(was.depth() * dice.share());
                    if dice.roll(3) == 0 {
                        now = Layer {
                            bed: was.bed,
                            ..Layer::default()
                        };
                    }
                    l.retop(&was, &now);
                    "retop"
                }
                _ => {
                    let other = dice.layer();
                    let face = Face {
                        normal: [1., 0.],
                        length: 0.07,
                        distance: 0.07,
                    };
                    let dt = 1. / 60.;
                    let f = flux(&l, &other, face, dt);
                    if !f.volume.is_finite() {
                        "flux"
                    } else {
                        let (mut mine, mut theirs) = (Change::default(), Change::default());
                        mine.outgoing = f.volume.max(0.);
                        theirs.outgoing = (-f.volume).max(0.);
                        let share = if f.volume > 0. {
                            mine.factor(&l, AREA)
                        } else {
                            theirs.factor(&other, AREA)
                        };
                        exchange(&l, &other, f, share, &mut mine, &mut theirs);
                        advance(&mut l, AREA, dt, mine);
                        "slide"
                    }
                }
            };
            let bad = unsound(&l);
            if !bad.is_empty() || what == "flux" {
                let found = wrong
                    .entry((what, bad))
                    .or_insert((0, format!("{before:?}\n     -> {l:?}")));
                found.0 += 1;
                break;
            }
        }
    }
    let told: Vec<_> = wrong
        .iter()
        .map(|(what, (n, first))| format!("{what:?}, {n} times, first: {first}"))
        .collect();
    assert!(told.is_empty(), "{}", told.join("\n"));
}
