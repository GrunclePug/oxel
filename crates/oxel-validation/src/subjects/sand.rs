use crate::{
    Bench, Rig,
    plate::{self, SAND},
    tick, ticks,
};
use oxel_ground::{Column, Domain, Location};

mod blown;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "sand/column-collapse",
        "Lube, Huppert, Sparks and Hallworth 2004, J. Fluid Mech. 508, eq. 4 and 5",
        column_collapse,
    ),
    Rig::new(
        "sand/wall-collapse",
        "Lube, Huppert, Sparks and Freundt 2005, Phys. Rev. E 72, 041301, as given by Staron and Hinch 2005, section III, https://arxiv.org/abs/physics/0501022",
        wall_collapse,
    ),
    Rig::new(
        "sand/cone-and-density",
        "Turnage and Green 1966, WES TR 3-666 report 4, plate 37, https://archive.org/details/DTIC_AD0632245",
        cone_and_density,
    ),
    Rig::new(
        "sand/plate-loose-to-dense",
        "Kruger 2022, thesis, University of Pretoria, tables 13 and 15, figure 35, https://repository.up.ac.za/bitstreams/d0d755e0-8835-4f1e-a070-0d7fc164094c/download",
        plate_loose_to_dense,
    ),
    Rig::new(
        "sand/plate-and-ring-on-loose-dry-sand",
        "Bevameter of Seoul National University 2021, Sensors 21, 1541, tables 3 and 6, https://www.mdpi.com/1424-8220/21/4/1541",
        plate_and_ring,
    ),
    Rig::new(
        "sand/footing-wet-to-dry",
        "Model footings of the University of Ottawa 2010, thesis, figure 5.9b, https://ruor.uottawa.ca/bitstreams/7e2d142d-b1cd-4712-b48b-a5f15d35e2b3/download",
        footing_wet_to_dry,
    ),
    Rig::new(
        "sand/castle",
        "Pakpour, Habibi, Møller and Bonn 2012, Sci. Rep. 2, 549, figure 2, https://www.nature.com/articles/srep00549",
        castle,
    ),
    Rig::new(
        "sand/wind-over-a-dome",
        "Claudin, Wiggs and Andreotti 2013, fig. 4 and eq. 5 and 6, https://arxiv.org/abs/1205.4411",
        blown::wind_over_a_dome,
    ),
    Rig::new(
        "sand/wind-over-a-hill",
        "Britter, Hunt and Richards 1981, Q. J. R. Meteorol. Soc. 107, 91-110, table 1, https://ftp.soest.hawaii.edu/kelvin/OCN665/papers/Britter_et_al-1981-Quarterly_Journal_of_the_Royal_Meteorological_Society.pdf",
        blown::wind_over_a_hill,
    ),
    Rig::new(
        "sand/flux-comes-up",
        "Andreotti, Claudin and Pouliquen 2010, Geomorphology 123, 343-348, fig. 1 and 4, https://arxiv.org/abs/0806.3931, and Lü and others 2021, PNAS 118, e2024105118, fig. 3, https://arxiv.org/abs/2106.13117",
        blown::flux_comes_up,
    ),
    Rig::new(
        "sand/dunes-grow",
        "Lü and others 2021, PNAS 118, e2024105118, fig. 5 and 6, https://arxiv.org/abs/2106.13117",
        blown::dunes_grow,
    ),
    Rig::new(
        "sand/dune-creeps",
        "Elbelrhiti, Andreotti and Claudin 2008, J. Geophys. Res. 113, F02S15, eq. 6, https://arxiv.org/abs/cond-mat/0609120",
        blown::dune_creeps,
    )
    .slow(),
];

/// A second of ground that nothing presses on.
fn wait(world: &mut Domain, seconds: f64) {
    for _ in 0..ticks(seconds) {
        world.step_empty(tick(), Location::ZERO);
    }
}

/// Height of the ground every 2 cm from the middle outwards, in m.
fn profile(world: &Domain, reach: f64) -> Vec<[f64; 2]> {
    (0..(reach / 0.02) as i32)
        .map(|i| 0.02 * f64::from(i))
        .map(|r| [r, world.sample(Location::new(r, 0., 0.)).height])
        .collect()
}

/// The farthest place of a connected layer at least 5 mm thick.
fn edge(profile: &[[f64; 2]]) -> f64 {
    profile
        .iter()
        .take_while(|p| p[1] > 5e-3)
        .last()
        .map_or(0., |p| p[0])
}

/// A round column of dry sand is let go on a level floor and spreads. How far
/// it runs depends on its height over its radius alone, whatever the grain.
/// Another laboratory found 1.0 and 2.0 where this one has 1.24 and 1.6
/// (Lajeunesse and others 2004, as quoted by Staron and Hinch 2005, section III,
/// <https://arxiv.org/abs/physics/0501022>), so the spread is a quarter.
///
/// The two lowest set the friction of flowing sand. Its 31° is also what Toyoura
/// sand keeps when sheared for long (Verdugo and Ishihara 1996), and one degree
/// more than the slope at which the sand of this experiment came to rest.
fn column_collapse(bench: &mut Bench) {
    for (radius, slender) in [
        (1.4_f64, 0.5_f64),
        (1.4, 1.),
        (1.4, 1.5),
        (1.4, 3.),
        (2.8, 1.5),
    ] {
        let height = slender * radius;
        let law = if slender < 1.7 {
            1.24 * slender
        } else {
            1.6 * slender.sqrt()
        };
        let column = move |[x, z]: [f64; 2]| {
            let sand = if x.hypot(z) < radius { height } else { 0. };
            Column {
                height: sand,
                soil: [0., sand, 0., 0.],
                moisture: 0.,
                ..Column::default()
            }
        };
        let reach = (1.3 * law + 1.2) * radius;
        let mut world = Domain::new_box(column, [[-reach; 2], [reach; 2]]);
        let start = edge(&profile(&world, reach));
        let fall = (height / 9.81).sqrt();
        let mut stops = 0.;
        let mut end = start;
        for i in 1..=ticks(5. * fall + 0.5) {
            wait(&mut world, tick());
            let now = edge(&profile(&world, reach));
            if now > end + 0.01 {
                (stops, end) = (f64::from(i) * tick(), now);
            }
        }
        let what = format!("height over radius {slender}, radius {radius} m");
        let run = bench.near(
            &format!("run-out over radius, {what}"),
            "1",
            (end - start) / radius,
            law,
            0.25 * law,
        );
        if slender <= 1. {
            run.fitted();
        }
        // Their t = 3 (h/g)^0.5 for the whole spreading.
        bench.near(
            &format!("time to stop, {what}"),
            "s",
            stops,
            3. * fall,
            0.9 * fall,
        );
        bench.curve(
            &format!("{slender} {radius}"),
            ["radius m", "height m"],
            profile(&world, reach),
        );
    }
}

/// A wall of dry sand between two glass plates falls to one side. Same law as for
/// the column, with 1.2 a, and 1.9 a^(2/3) above a = 2.3, where a is height over
/// length. Different sands gave Balmforth and Kerswell other factors, so the
/// spread is again a quarter.
fn wall_collapse(bench: &mut Bench) {
    const LENGTH: f64 = 1.4;
    for slender in [0.5, 1., 2., 4.] {
        let height = slender * LENGTH;
        let law: f64 = if slender < 2.3 {
            1.2 * slender
        } else {
            1.9 * slender.powf(2. / 3.)
        };
        let pile = move |[x, _]: [f64; 2]| {
            let sand = if x < LENGTH { height } else { 0. };
            Column {
                height: sand,
                soil: [0., sand, 0., 0.],
                moisture: 0.,
                ..Column::default()
            }
        };
        let reach = (1.3 * law + 1.8) * LENGTH;
        let mut world = Domain::new_box(pile, [[0., -0.3], [reach, 0.3]]);
        let start = edge(&profile(&world, reach));
        wait(&mut world, 5. * (height / 9.81).sqrt() + 0.5);
        let end = profile(&world, reach);
        let reading = bench.near(
            &format!("run-out over length, height over length {slender}"),
            "1",
            (edge(&end) - start) / LENGTH,
            law,
            0.25 * law,
        );
        if slender == 2. {
            reading.gap("slender 2.0 lies on the runout crossover with zero glass sidewall friction and hydrostatic K=1");
        }
        bench.curve(&format!("{slender}"), ["length m", "height m"], end);
    }
}

/// Why plates and cones find the sand too soft.
const ONE_SAND: &str = "one table of plates stands for sand at any density and dampness";

/// The cone of the WES, 20 mm across, pushed into air-dry dune sand at 3 cm/s.
/// The cone index is force over base area, as a mean over the upper 15 cm. Read
/// off a scanned plate, where the tests scatter by 5 psi around the curve. Four
/// densities the engine has. The engine knows a plate and no cone, and takes any
/// plate below 5 cm for one of 5 cm.
fn cone_and_density(bench: &mut Bench) {
    const PSI: f64 = 6.895;
    for (density, index) in [(1602., 40.), (1634., 58.), (1658., 75.)] {
        let bed = plate::bed(SAND, plate::compaction(SAND, density), 0.01);
        let mean = (0..15)
            .map(|i| plate::pressure(&bed, 0.02, 0.005 + 0.01 * f64::from(i)))
            .sum::<f64>()
            / 15.;
        bench
            .near(
                &format!("cone index, 0 to 15 cm, {density} kg/m³"),
                "kPa",
                mean / 1000.,
                index * PSI,
                7. * PSI,
            )
            .gap(ONE_SAND);
    }
}

/// A round plate of 150 mm pressed 80 mm deep into moist fine sand in an outdoor
/// bin, 6.5 % of water by weight. Loose as tipped by the rake it gave 64 kPa, and
/// 445 kPa at 1390 kg/m³, 611 at 1511, 671 at 1538. No repeats. At 10 and 30 mm
/// the numbers are read off the figure, within 15 kPa. Their sand packs from
/// 1430 to 1580 kg/m³ and ours from 1590 to 1696, so it is the relative density
/// that carries over: 0 for the loose bed, 0.56 and 0.73.
fn plate_loose_to_dense(bench: &mut Bench) {
    for (packed, name, points) in [
        (0., "loose", [(0.01, 110.), (0.03, 165.), (0.08, 445.)]),
        (0.56, "medium", [(0.01, 195.), (0.03, 305.), (0.08, 611.)]),
        (0.73, "dense", [(0.01, 390.), (0.03, 520.), (0.08, 671.)]),
    ] {
        let bed = plate::bed(SAND, packed, 0.2);
        for (depth, kpa) in points {
            bench
                .near(
                    &format!("pressure at {} mm, {name}", 1000. * depth),
                    "kPa",
                    plate::pressure(&bed, 0.15, depth) / 1000.,
                    kpa,
                    // Two ways to make the same loose bed agreed within a tenth.
                    15. + 0.1 * kpa,
                )
                .gap(ONE_SAND);
        }
    }
}

/// Loose dry sand, 1400 kg/m³ and 0.2 % of water, in a box of 70 by 52 by 43 cm.
/// Round plates of 40 to 100 mm at 2 mm/s and a ring with grousers, 340 mm
/// outside and 270 inside, under three loads. No repeats. The plate constants of
/// different pairs of plates differ, and the paper does not say whether its width
/// is a radius or a diameter. The range is that of the two pairs with the
/// largest plate and both readings of the width.
fn plate_and_ring(bench: &mut Bench) {
    let bed = plate::bed(SAND, 0., 0.);
    for (depth, range) in [(0.02, 17.2..=31.3), (0.04, 36.6..=65.5)] {
        bench.within(
            &format!("pressure under a plate of 0.1 m, {} mm deep", 1000. * depth),
            "kPa",
            plate::pressure(&bed, 0.1, depth) / 1000.,
            range,
        );
    }
    for (normal, peak) in [(14.04, 7.68), (19.89, 9.86), (25.74, 12.68)] {
        // The three points lie within 2 % of a line. A new bed would differ more.
        bench
            .near(
                &format!("greatest shear stress under {normal} kPa"),
                "kPa",
                plate::shear(&bed, normal * 1000., 0.035) / 1000.,
                peak,
                0.1 * peak,
            )
            .gap("the table's sand slips at 28 degrees, this looser one at 23");
    }
    bench.within(
        "displacement to 63 % of the shear stress",
        "mm",
        1000. * plate::strength(&bed, 20e3, 0.035).shear_length,
        7. ..=15.,
    );
}

/// Square footings of 20 to 50 mm on compacted sand whose water table was
/// lowered: full pores, 36 % of them full, and 15 %. The pressure each could
/// carry is read off a figure within 15 kPa, so only ratios are used. The engine
/// is asked for the pressure that sinks a plate by a quarter of its width, where
/// their tests ended.
fn footing_wet_to_dry(bench: &mut Bench) {
    let carries = |moisture: f64| {
        let bed = plate::bed(SAND, 0.9, moisture);
        plate::pressure(&bed, 0.05, 0.0125)
    };
    let damp = carries(0.36);
    // 172/22, 203/25, 268/30 and 385/115.
    bench
        .within(
            "damp sand carries more than flooded sand, times",
            "1",
            damp / carries(1.),
            3.4..=12.,
        )
        .gap("flooded sand takes the plate values of a clay, which carry more");
    // 73/172, 92/203, 118/268 and 115/385.
    bench
        .within(
            "sand that drained to 15 % carries of damp sand",
            "1",
            carries(0.15) / damp,
            0.25..=0.55,
        )
        .gap("suction does not stiffen sand under a plate, so draining changes little");
}

/// Beach sand with about 1 % of water by volume, tamped into a pipe of 14 cm and
/// set free. The tallest that stood was 0.98 m, read off a figure within a tenth.
/// One cell of the engine is as wide.
fn castle(bench: &mut Bench) {
    let stands = |height: f64| {
        let tower = move |[x, z]: [f64; 2]| {
            let sand =
                if (0. ..oxel_ground::CELL).contains(&x) && (0. ..oxel_ground::CELL).contains(&z) {
                    height
                } else {
                    0.
                };
            Column {
                height: sand,
                soil: [0., sand, 0., 0.],
                compaction: 1.,
                moisture: 0.025,
                ..Column::default()
            }
        };
        let mut world = Domain::new_box(tower, [[-0.7; 2], [0.8; 2]]);
        let top = Location::new(0.5 * oxel_ground::CELL, 0., 0.5 * oxel_ground::CELL);
        let start = world.sample(top).height;
        wait(&mut world, 1.);
        world.sample(top).height > 0.95 * start
    };
    let (mut low, mut high) = (0.02, 3.);
    while high - low > 0.02 {
        let middle = 0.5 * (low + high);
        if stands(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    bench
        .near(
            "tallest tower of damp sand, 14 cm wide",
            "m",
            low,
            0.98,
            0.1,
        )
        .gap("damp sand has only ~14 Pa cohesion at 0.025 saturation here, and such a tower needs 3.5 kPa");
}
