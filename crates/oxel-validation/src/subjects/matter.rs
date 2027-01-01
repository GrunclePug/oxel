//! Rubber, cork and wood that are pressed, pulled, held and pushed aside, each
//! on its own. `together/bolted-joint` puts them between two plates.
use crate::{Bench, Rig};
use oxel_soil::matter::{Curve, Memory, Room, Soft};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "matter/rubber-pulled-and-pressed",
        "Treloar 1944, Trans. Faraday Soc. 40, 59, doi:10.1039/tf9444000059, as tabled in the Abaqus benchmarks, 3.1.4",
        rubber_pulled_and_pressed,
    ),
    Rig::new(
        "matter/rubber-blocks",
        "Fan and others 1992 in Orfeo and others 2023, Int. J. Solids Struct. 271, 112259, tables 1 and 2",
        rubber_blocks,
    ),
    Rig::new(
        "matter/rubber-on-metal",
        "Fukuda and Yamaguchi 1974, Bull. JSME 17 (103), 157, figure 6, doi:10.1299/jsme1958.17.157",
        rubber_on_metal,
    ),
    Rig::new(
        "matter/cork-pressed",
        "Anjos, Pereira and Rosa, IUFRO La Serena, table 1; Rodrigues and others, both repositorio.ipcb.pt",
        cork_pressed,
    ),
    Rig::new(
        "matter/spruce-across-the-grain",
        "Binder and others 2026, Constr. Build. Mater. 538, 147142, table 11",
        spruce_across_the_grain,
    ),
    Rig::new(
        "matter/pressed-for-weeks",
        "Straight over log time: Rosa and Fortes 1988, J. Mater. Sci. 23, 35, doi:10.1007/BF01174031",
        pressed_for_weeks,
    ),
];

/// Pa in a kg/cm².
pub(super) const KGF: f64 = 98_066.5;
/// Pressure in kg/cm² and friction of rubber on a steel bar, read off to 0.01.
pub(super) const ON_STEEL: [[f64; 2]; 8] = [
    [51., 0.255],
    [81., 0.181],
    [109., 0.137],
    [155., 0.107],
    [225., 0.089],
    [310., 0.077],
    [456., 0.058],
    [766., 0.05],
];

/// One kind of natural rubber, pulled along one way and along two at once. A
/// piece that keeps its volume is pressed along the third way by that, so the
/// second row is rubber under a press without any friction at its faces.
fn rubber_pulled_and_pressed(bench: &mut Bench) {
    // kg/cm² of the first section, and strain.
    let one = [
        [1.5506, 0.1338],
        [2.4367, 0.2675],
        [3.1013, 0.3567],
        [4.2089, 0.6242],
        [5.3165, 0.8917],
        [5.9810, 1.1592],
        [6.8671, 1.4268],
        [8.8608, 2.0510],
        [10.6329, 2.5860],
    ];
    let two = [
        [1.5900, 0.0600],
        [2.4087, 0.1100],
        [2.6220, 0.1400],
        [3.3240, 0.2000],
        [4.4278, 0.3100],
        [5.1830, 0.4200],
        [6.6024, 0.6800],
        [7.7794, 0.9400],
    ];
    let Curve::Rubber { bulges, .. } = Soft::RUBBER.curve else {
        unreachable!("it is rubber")
    };
    let gum = Soft {
        curve: Curve::Rubber {
            young: 1.26e6,
            softens: 0.48,
            bulges,
            bulk: 1e9,
        },
        ..Soft::RUBBER
    };
    let pulled = one.map(|[f, e]| [e, gum.pull(1. + e) / (f * KGF)]);
    let pressed = two.map(|[f, e]| {
        // Pushed by `f` times the stretch cubed over its first section.
        let left = (1f64 + e).powi(-2);
        [
            1. - left,
            gum.press(1. - left, 0., Room(0.))[0] / (f * KGF * (1. + e).powi(3)),
        ]
    });
    let worst = |rows: &[[f64; 2]]| rows.iter().map(|r| (r[1] - 1.).abs()).fold(0., f64::max);
    let mean = |rows: &[[f64; 2]]| rows.iter().map(|r| r[1]).sum::<f64>() / rows.len() as f64;
    bench
        .within(
            "pulled to 3.6 times its length, worst of 9 points",
            "1",
            worst(&pulled),
            0. ..=0.1,
        )
        .fitted();
    // Two rows of the same rubber differ by about a tenth where both are small.
    bench.near(
        "pressed to a quarter of its height, ours over theirs",
        "1",
        mean(&pressed),
        1.,
        0.1,
    );
    bench.within(
        "pressed to a quarter, worst of 8 points",
        "1",
        worst(&pressed),
        0. ..=0.2,
    );
    bench.curve("pulled", ["strain", "ours over theirs"], pulled);
    bench.curve("pressed", ["share", "ours over theirs"], pressed);
}

/// Blocks of soft rubber that are glued to plates and pressed to half of their
/// height. A flat one is many times stiffer than a tall one, since its middle
/// has nowhere to go.
fn rubber_blocks(bench: &mut Bench) {
    // Their shear modulus of 0.5 MPa lies between hardness 40 and 45 of Lindley's
    // table, and these are its other numbers there.
    let curve = Curve::Rubber {
        young: 1.67e6,
        softens: 0.48,
        bulges: 0.82,
        bulk: 1e9,
    };
    let soft = Soft {
        curve,
        ..Soft::RUBBER
    };
    // Height and sides in mm, share, N. One point of one block each.
    for (high, sides, share, force) in [
        (77.5, [34., 64.], 0.19, 944.),
        (30., [53.5, 66.], 0.50, 8852.),
        (20., [53.5, 66.5], 0.47, 13191.),
        (10., [54., 66.5], 0.40, 30130.),
    ] {
        let [a, b] = sides;
        let room = Room(a * b / (2. * (a + b) * high));
        let measured: f64 = force / (a * b);
        let got = 1e-6 * soft.press(share, 0., room)[0];
        let what = format!("pressed by {share}, {:.2} of loaded over free area", room.0);
        // The modulus that the authors fit is 0.50 or 0.55 MPa with two laws.
        let reading = bench.near(&what, "MPa", got, measured, 0.2 * measured);
        if room.0 > 1. {
            // They say that the plates of this one gave way too. That would make
            // the block stiffer still.
            reading.gap("oxel-matter/soft.rs omits finite-strain shape-factor growth and chain-locking hardening");
        }
    }
}

/// A rubber ring round a metal bar under all pressures up to 80 MPa. The bar is
/// pulled out of it.
fn rubber_on_metal(bench: &mut Bench) {
    let aluminium = [
        [50., 0.265],
        [80., 0.213],
        [112., 0.150],
        [154., 0.118],
        [241., 0.085],
        [579., 0.055],
    ];
    let off = |rows: &[[f64; 2]]| {
        let off = rows
            .iter()
            .map(|[p, rub]| (Soft::RUBBER.grip.under(p * KGF) - rub).abs());
        off.fold(0., f64::max)
    };
    bench
        .within(
            "friction on steel, worst of 8 pressures",
            "1",
            off(&ON_STEEL),
            0. ..=0.02,
        )
        .fitted();
    bench.within(
        "friction on aluminium, worst of 6",
        "1",
        off(&aluminium),
        0. ..=0.04,
    );
    let line = (1..40)
        .map(|i| 0.5e6 * f64::from(i))
        .map(|p| [1e-6 * p, Soft::RUBBER.grip.under(p)]);
    bench.curve("on steel", ["MPa", "friction"], line);
}

/// Plates and cubes of boiled cork, pressed along the radius of the tree. The
/// cells fold from 4 % on, and only when all have folded does it get hard.
fn cork_pressed(bench: &mut Bench) {
    let at = |e: f64| 1e-6 * Soft::CORK.press(e, 0., Room(1.))[0];
    // Mean of twelve plates and their deviation.
    for (e, measured, spread) in [
        (0.05, 0.61, 0.057),
        (0.25, 0.91, 0.12),
        (0.5, 1.28, 0.25),
        (0.75, 5.34, 0.4),
    ] {
        bench
            .near(
                &format!("plates pressed by {e}"),
                "MPa",
                at(e),
                measured,
                spread,
            )
            .fitted();
    }
    // Mean of twelve cubes of 150 to 190 kg/m³ from another stock. The two
    // stocks differ by a sixth where both were measured.
    for (e, measured, spread) in [(0.05, 0.74, 0.146), (0.3, 1.29, 0.175), (0.6, 2.34, 0.241)] {
        bench.near(
            &format!("cubes pressed by {e}"),
            "MPa",
            at(e),
            measured,
            2. * spread,
        );
    }
    let line = (0..80).map(|i| 0.01 * f64::from(i)).map(|e| [e, at(e)]);
    bench.curve("cork", ["share", "MPa"], line);
    // Its height over the first right after 15 MPa, mean of three cubes.
    let most = (0..95)
        .map(|i| 0.01 * f64::from(i))
        .find(|e| at(*e) >= 15.)
        .expect("it gets hard");
    let left = (0..950)
        .map(|i| 1e-3 * f64::from(i))
        .find(|e| Soft::CORK.press(*e, most, Room(1.))[0] > 0.);
    bench
        .near(
            "height right after 15 MPa",
            "1",
            1. - left.expect("it comes back"),
            0.689,
            0.04,
        )
        .fitted();
}

/// Boards and small cubes of spruce pressed flat, at 65 % of humidity. Strength
/// is where the curve has left its first line by 1 %.
fn spruce_across_the_grain(bench: &mut Bench) {
    let at = |e: f64| 1e-6 * Soft::SPRUCE.press(e, 0., Room(1.))[0];
    let stiff = at(0.004) / 0.004;
    let strength = (0..1000)
        .map(|i| 1e-4 * f64::from(i))
        .find(|e| at(*e) < stiff * (e - 0.01));
    let strength = at(strength.expect("it leaves its line"));
    bench
        .near("modulus, twelve boards", "MPa", stiff, 350., 0.645 * 350.)
        .fitted();
    bench
        .near("strength, twelve boards", "MPa", strength, 3.0, 0.188 * 3.)
        .fitted();
    bench.near("modulus, small pieces", "MPa", stiff, 297., 0.434 * 297.);
    bench.near(
        "strength, small pieces",
        "MPa",
        strength,
        4.0,
        2. * 0.168 * 4.,
    );
}

/// Pressed once and held. Every tenfold of time takes the same share of the
/// stress, however the time was cut into steps.
fn pressed_for_weeks(bench: &mut Bench) {
    // Seen only in a handbook that gives no test: 1.5 % for pure rubber, more
    // than 5 % for filled.
    let held = |soft: &Soft, steps: &[f64]| {
        let fresh = soft.press(0.1, 0., Room(2.));
        let mut memory = Memory::default();
        steps
            .iter()
            .for_each(|dt| memory.pass(fresh[0], soft.eases, *dt));
        memory.ahead(soft.eases, 0.).of(fresh)[0] / fresh[0]
    };
    for (name, soft, low, high) in [
        ("rubber", Soft::RUBBER, 0.015, 0.07),
        ("cork", Soft::CORK, 0., 0.1),
        ("spruce", Soft::SPRUCE, 0., 0.03),
    ] {
        let lost = [100., 1e3, 1e4, 1e5].map(|t| held(&soft, &[t]) - held(&soft, &[10. * t]));
        let mean = lost.iter().sum::<f64>() / 4.;
        bench
            .within(
                &format!("{name} loses in a tenfold of time"),
                "1",
                mean,
                low..=high,
            )
            .fitted();
        let bent = lost
            .iter()
            .map(|l| (l / mean - 1.).abs())
            .fold(0., f64::max);
        bench
            .near(
                &format!("{name}, straight over log time"),
                "1",
                bent,
                0.,
                0.05,
            )
            .must();
    }
    // An hour at 1/480 s, at 1/60 s and in one step.
    let one = held(&Soft::RUBBER, &[3600.]);
    for rate in [480, 60] {
        let many = held(
            &Soft::RUBBER,
            &vec![1. / f64::from(rate); 3600 * rate as usize],
        );
        bench
            .near(
                &format!("an hour at 1/{rate} s over one step"),
                "1",
                many / one,
                1.,
                1e-9,
            )
            .must();
    }
}
