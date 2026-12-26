use crate::{
    Bench, Rig,
    plate::{self, MUD},
    tick, ticks,
};
use oxel_ground::{Column, Domain, Location};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "mud/shear-of-paddy-mud",
        "Xue and others 2022, Sustainability 14, 11960, table 3, https://www.mdpi.com/2071-1050/14/19/11960",
        shear_of_paddy_mud,
    ),
    Rig::new(
        "mud/clay-that-dries",
        "Clay mixtures 2022, Appl. Sci. 12, 8616, table 1 and section 3.3, https://www.mdpi.com/2076-3417/12/17/8616",
        clay_that_dries,
    ),
    Rig::new(
        "mud/debris-flow-down-a-flume",
        "Reid, Iverson, Logan, LaHusen, Godt and Griswold 2011, Ital. J. Eng. Geol. Environ., p. 367, figure 6, https://doi.org/10.4408/IJEGE.2011-03.B-042",
        debris_flow,
    ),
];

/// Silty paddy soil with 37 % of water by weight, more than its liquid limit of
/// 34 %. A ring of 250 mm outside and 150 inside with grousers of 30 mm turned
/// at half a degree per second. Other speeds, rings and grousers moved the
/// cohesion by 11 % to either side.
fn shear_of_paddy_mud(bench: &mut Bench) {
    let bed = plate::bed(MUD, 0., 1.);
    for (normal, peak) in [(2803., 2753.), (4051., 3019.), (5299., 3217.)] {
        bench.near(
            &format!("greatest shear stress under {:.1} kPa", normal / 1000.),
            "kPa",
            plate::shear(&bed, normal, 0.05) / 1000.,
            peak / 1000.,
            0.11 * peak / 1000.,
        );
    }
    // 7.3 to 7.9 degrees at the middle of the ring, 0.1 m from the axis.
    bench
        .within(
            "displacement to 63 % of the shear stress",
            "mm",
            1000. * plate::strength(&bed, 4000., 0.05).shear_length,
            12.7..=13.9,
        )
        .fitted();
}

/// Kaolin at its plastic limit, 38.7 % of water with its pores still full, has an
/// undrained strength of 30 kPa in the fall cone test. At the liquid limit,
/// 56 to 62 %, clays have 1.7 kPa (Wroth and Wood, as quoted there). The engine's
/// mud holds 38.7 % of water in full pores at 1309 kg/m³ dry and 58 % at 1030,
/// which is looser than it can be.
fn clay_that_dries(bench: &mut Bench) {
    let undrained = |density: f64| {
        let bed = plate::bed(MUD, plate::compaction(MUD, density), 1.);
        plate::shear(&bed, 0., 0.05) / 1000.
    };
    bench
        .near(
            "strength at the plastic limit",
            "kPa",
            undrained(1309.),
            30.3,
            9.,
        )
        .gap("clay with full pores keeps one strength, however dense it is");
    bench.within(
        "strength at the liquid limit",
        "kPa",
        undrained(1030.),
        1. ..=2.5,
    );
}

/// Six cubic metres of gravel, sand and 7 % mud, full of water, let go by a gate on
/// a concrete flume 2 m wide and 31° steep, which ends after 82.5 m on a floor of
/// 2.4°. The times of the front are read off a figure within half a second and
/// 3 m, for the runs without a bed of loose sediment.
fn debris_flow(bench: &mut Bench) {
    let steep = 31_f64.to_radians();
    let toe = 82.5 * steep.cos();
    let floor =
        move |x: f64| -x.min(toe) * steep.tan() - (x - toe).max(0.) * 2.4_f64.to_radians().tan();
    // A level top behind a gate 1.9 m high holds 6 m³.
    const GATE: f64 = 1.9;
    let flume = move |[x, _]: [f64; 2]| {
        let depth = if x < 0. {
            (GATE - floor(x)).max(0.)
        } else {
            0.
        };
        Column {
            height: floor(x) + depth,
            soil: [0.56, 0.37, 0., 0.07].map(|s| s * depth),
            moisture: 1.,
            ..Column::default()
        }
    };
    // The walls are smooth, so a strip of the flume does.
    let mut world = Domain::new_box(flume, [[-4., -0.14], [toe + 16., 0.14]]);
    let mut front = vec![];
    let mut x = 0.;
    for i in 1..=ticks(16.) {
        world.step_empty(tick(), Location::ZERO);
        while x < toe + 15.5
            && world
                .sample(Location::new(x + 0.2, 0., 0.))
                .soil
                .iter()
                .sum::<f64>()
                > 0.01
        {
            x += 0.2;
        }
        front.push([f64::from(i) * tick(), x / steep.cos()]);
    }
    for (metres, seconds) in [(20., 3.3), (40., 5.2), (60., 7.), (80., 10.)] {
        let got = front
            .iter()
            .find(|p| p[1] >= metres)
            .map_or(f64::INFINITY, |p| p[0]);
        bench
            .near(&format!("front reaches {metres} m"), "s", got, seconds, 0.8)
            .gap =
            (metres > 60.).then_some("the flow has no dry front that slows it before the end");
    }
    bench.curve("front", ["time s", "way m"], front);
}
