//! Mild air and some sun take the snow off a field, the water goes into the soil,
//! and a wheel that had rolled over the snow gets stuck in the mud. Heat, water
//! and strength each have to arrive in the next part.
use crate::{Bench, scaled};
use oxel_ground::Column;
use oxel_validation_scenes::thaw::*;
use rayon::prelude::*;

/// Melting ice, J/kg, and warming it, J/kg K.
const MELTS: f64 = 3.34e5;
const WARMS: f64 = 2090.;
pub fn days_of_thaw(bench: &mut Bench) {
    let hour = scaled(HOUR);
    let start = Field::new();
    // Half of a day to warm it up, and then a day in which it only melts.
    let warm = start.wait(12., hour);
    let day = warm.wait(24., hour);
    let gone = day.wait(96., hour);
    let rate = 1e3 * (day.melt - warm.melt) / AIR.air_temp_c;
    bench.within(
        "snow: melt for each °C above zero and day",
        "mm",
        rate,
        3.04..=9.,
    );
    // What it took to warm it up, and to melt what is gone.
    let took = 1e3 * day.melt * MELTS - 1e3 * start.column.snow_swe * WARMS * COLD;
    bench
        .near(
            "snow: heat of melting and warming over what came",
            "1",
            took / day.heat,
            1.,
            0.01,
        )
        .must();
    let fine = start.wait(36., hour / 12.);
    bench
        .near(
            "snow: melt in steps of an hour over that of 5 minutes",
            "1",
            day.melt / fine.melt,
            1.,
            0.02,
        )
        .must();
    bench
        .near(
            "snow left after 5.5 days",
            "mm",
            1e3 * gone.column.snow_swe,
            0.,
            0.1,
        )
        .must();
    bench
        .near(
            "water in snow, soil and puddles at the end over the start",
            "1",
            gone.water() / start.water(),
            1.,
            1e-9,
        )
        .must();
    let wet = gone.ground();
    bench
        .within(
            "soil: share of its pores that is full",
            "1",
            wet.moisture,
            0.5..=1.,
        )
        .must();

    let dry = Column {
        soil: LOAM,
        moisture: MOIST,
        ..Column::default()
    };
    let runs = [
        (start.ground(), COLD),
        (day.ground(), 0.5),
        (wet, 5.),
        (dry, 5.),
    ];
    let runs: Vec<_> = runs
        .into_par_iter()
        .map(|(ground, air)| rolls(ground, air))
        .collect();
    let [[snow, _], [_, slush], [mud, deep], [firm, shallow]] = runs[..] else {
        unreachable!()
    };
    // Tyres on packed snow: 0.20 to 0.30 by skiddometer (VTI meddelande 911A), up to
    // 0.33 from stopping distances (WSDOT 551.1). This one has lugs to dig with, so the
    // range is ours and wider.
    bench.within(
        "wheel on the snow: pull over its load",
        "1",
        snow,
        0.15..=0.4,
    );
    bench
        .within(
            "wheel in the slush: depth of its rut",
            "m",
            slush,
            0.02..=0.2,
        )
        .must();
    const CLAY: &str = "soaked loam takes the plate values of a clay that carries far more";
    // A plate goes 1 cm into sandy loam with 15 % of water under 60 kPa and falls
    // through it at 22 %, which fills about seven tenths of its pores.
    bench
        .within(
            "wheel on the loam: rut after the thaw over that before the snow",
            "1",
            deep / shallow,
            3. ..=f64::INFINITY,
        )
        .gap(CLAY);
    bench
        .within(
            "wheel on the loam: pull after the thaw over that before the snow",
            "1",
            mud / firm,
            -1. ..=0.5,
        )
        .gap(CLAY);
}
