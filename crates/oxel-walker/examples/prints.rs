//! `prints`: how deep somebody of 80 kg goes into each kind of ground who stands, walks
//! and runs, and how high the ground beside the prints is pushed up. Centimetres.
use oxel_ground::{Column, Domain, Location};
use oxel_walker::{Intent, Person};

const DT: f64 = 1. / 60.;

fn main() {
    let soil = |gravel: f64, sand: f64, dirt: f64, clay: f64, moisture, compaction| Column {
        soil: [gravel, sand, dirt, clay],
        moisture,
        compaction,
        ..Column::default()
    };
    let snow = |depth, density, bond| Column {
        snow_depth: depth,
        snow_density: density,
        snow_bond: bond,
        snow_grain_mm: 0.3,
        ..Column::default()
    };
    let grounds = [
        ("dirt, dry", soil(0.02, 0.04, 0.42, 0.02, 0.12, 0.)),
        (
            "dirt, dry, trodden",
            soil(0.02, 0.04, 0.42, 0.02, 0.12, 0.7),
        ),
        ("dirt, moist", soil(0.02, 0.04, 0.42, 0.02, 0.4, 0.)),
        (
            "dirt, moist, trodden",
            soil(0.02, 0.04, 0.42, 0.02, 0.4, 0.7),
        ),
        ("gravel", soil(0.44, 0.04, 0.02, 0., 0.05, 0.)),
        ("gravel, trodden", soil(0.44, 0.04, 0.02, 0., 0.05, 0.7)),
        ("sand, dry", soil(0., 0.48, 0.02, 0., 0.02, 0.)),
        ("sand, damp", soil(0., 0.48, 0.02, 0., 0.3, 0.)),
        ("mud", soil(0., 0.05, 0.125, 0.325, 0.85, 0.)),
        ("powder", snow(0.3, 100., 0.)),
        ("settled snow", snow(0.3, 250., 0.6)),
        ("wind slab", snow(0.3, 350., 0.5)),
        ("old snow", snow(0.3, 450., 1.)),
    ];
    println!(
        "{:22}{:>9}{:>9}{:>9}{:>11}{:>9}{:>9}",
        "", "stands", "walks", "runs", "low, walk", "low, run", "rim, run"
    );
    for (name, column) in grounds {
        let mut row = format!("{name:22}");
        let mut lows = String::new();
        for (go, run) in [(0., false), (1., false), (1., true)] {
            let mut world = Domain::new_box(move |_| column, [[-0.8, -1.], [0.8, 14.]]);
            let across: Vec<_> = (0..64).map(|i| 0.025 * f64::from(i) - 0.7875).collect();
            let before = world.sample(Location::ZERO).height;
            let mut who = Person::new(Location::ZERO, 0.);
            who.intent = Intent {
                go: [0., go],
                run,
                ..Intent::default()
            };
            let mut sunk = 0_f64;
            for tick in 0..180 {
                let at = who.at();
                world.step_among(DT, Default::default(), Some(at), &mut [&mut who]);
                if tick > 60 {
                    let [a, b] = who.soles().map(|s| s.sunk);
                    sunk = sunk.max(a).max(b);
                }
            }
            row += &format!("{:9.1}", 100. * sunk);
            if go > 0. {
                let (mut low, mut high) = (0_f64, 0_f64);
                for k in 0..160 {
                    for x in &across {
                        let h = world.sample(Location::new(*x, 0., 0.5 + 0.025 * f64::from(k)));
                        low = low.min(h.height - before);
                        high = high.max(h.height - before);
                    }
                }
                lows += &format!("{:10.1}", -100. * low);
                if run {
                    lows += &format!("{:9.1}", 100. * high);
                }
            }
        }
        println!("{row}{lows}");
    }
}
