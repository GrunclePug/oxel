//! Generated planets against the real one: heights of the whole globe, three
//! windows that are measured as real ones were, and the promises that a place
//! is the same whoever asks and that its rivers arrive. The targets live in
//! `crates/terrain-world/data/expected.json`.
//!
//! The first run on a machine makes the globe, which takes some minutes.
use crate::{Bench, Rig, Targets};
use std::sync::{Arc, LazyLock};
use terrain_world::{
    check,
    globe::index,
    land::GLOBE,
    places::{PLACES, planet},
    sites,
    sphere::*,
    stats, store,
    tile::World,
};

const ETOPO: &str = "NOAA NCEI, ETOPO 2022, 60 arc-seconds, https://www.ngdc.noaa.gov/thredds/fileServer/global/ETOPO2022/60s/";
const SURVEYS: &str =
    "USGS 3DEP, 1 m and 1/3 arc-second, https://prd-tnm.s3.amazonaws.com/, and Copernicus GLO-30";
const STUDY: &str = "Bookkeeping";

pub const RIGS: &[Rig] = &[
    Rig::new("world/globe", ETOPO, globe).slow(),
    Rig::new("world/mountain", SURVEYS, |b| site(b, "mountain")).slow(),
    Rig::new("world/desert", SURVEYS, |b| site(b, "desert")).slow(),
    Rig::new("world/mouth", SURVEYS, |b| site(b, "mouth")).slow(),
    Rig::new("world/same-from-everywhere", STUDY, same).slow(),
    Rig::new("world/rivers-arrive", STUDY, rivers).slow(),
    Rig::new("world/places", STUDY, starts).slow(),
    Rig::new("world/cost", STUDY, cost).slow(),
];

static TARGETS: LazyLock<Targets> =
    LazyLock::new(|| Targets::read(include_str!("../../../terrain-world/data/expected.json")));
static WORLD: LazyLock<World> = LazyLock::new(|| {
    World::new(Arc::new(
        store::Globe::open(7, GLOBE, &store::folder()).expect("a globe"),
    ))
});

/// What the model misses today. A window counts against two real ones, the
/// second with a dash, so one of the two is out where they differ a lot.
const GAPS: &[&str] = &[
    "globe/ocean_peak_share",
    "globe/share_-200_to_-2500m",
    "globe/closed_basin_share",
    "globe/shelf_width_p25",
    "globe/shelf_width_p50",
    "globe/coast_400_800km",
    "globe/slope_10km_p50",
    "mountain/drainage_density_0.1km2'",
    "mountain/theta_slope_area",
    "mountain/theta_slope_area'",
    "mountain/hack_exponent",
    "mountain/hack_exponent'",
    "mountain/hack_coefficient",
    "mountain/ksn_045_basin",
    "mountain/ksn_045_basin'",
    "mountain/hypsometric_integral'",
    "mountain/flat_share_2deg_90m'",
    "mountain/hurst_1_4km",
    "mountain/hurst_1_4km'",
    "mountain/hurst_1_8m",
    "mountain/hurst_1_8m'",
    "mountain/hurst_8_64m",
    "desert/ksn_045_basin'",
    "desert/slope_median_30m",
    "desert/slope_median_30m'",
    "desert/flat_share_2deg_90m",
    "desert/flat_share_2deg_90m'",
    "desert/relief_5km_median",
    "desert/relief_5km_median'",
    "desert/rms_dz_L480m",
    "desert/rms_dz_L480m'",
    "desert/rms_dz_L1920m'",
    "desert/slope_median_L1m",
    "desert/slope_median_L1m'",
    "desert/slope_median_L128m",
    "desert/slope_median_L128m'",
    "desert/rms_dz_L16m",
    "desert/rms_dz_L128m",
    "desert/curvature_spread_L16m",
    "mouth/ksn_045_basin",
    "mouth/relief_5km_median",
    "mouth/rms_dz_L1920m",
    "mouth/rms_dz_L1920m'",
    "mouth/slope_median_L1m",
    "mouth/slope_median_L1m'",
    "mouth/slope_median_L128m",
    "mouth/slope_median_L128m'",
    "mouth/rms_dz_L1m",
    "mouth/rms_dz_L1m'",
    "mouth/rms_dz_L16m",
    "mouth/rms_dz_L16m'",
    "mouth/rms_dz_L128m",
    "mouth/rms_dz_L128m'",
    "mouth/curvature_spread_L16m",
    "mouth/curvature_spread_L16m'",
    "proof/zoom",
    "cost/tile",
    "cost/column",
];

fn all(bench: &mut Bench, rows: impl IntoIterator<Item = (String, f64)>) {
    for (id, got) in rows {
        for id in [id.clone(), id + "'"] {
            if TARGETS.ids().any(|t| t == id) {
                let r = bench.target(&TARGETS, &id, got);
                if GAPS.contains(&&*id) {
                    r.gap("known gap");
                }
            }
        }
    }
}
fn globe(bench: &mut Bench) {
    all(
        bench,
        stats::globe(&WORLD.globe)
            .into_iter()
            .map(|(n, v)| (format!("globe/{n}"), v)),
    );
}
fn site(bench: &mut Bench, name: &str) {
    let at = sites::sites(&WORLD, &[name]).next().expect("a site");
    all(bench, sites::rows(&WORLD, &at));
}
/// Valleys half way up the mountains of planet 7, the mouth of a large river,
/// and dry land on an edge of the cube, where two grids meet.
fn places() -> [V3; 3] {
    let g = &WORLD.globe;
    let n = 1 << g.level;
    let edge = (0..n)
        .map(|j| Id {
            level: g.level,
            face: 0,
            i: n - 1,
            j,
        })
        .filter(|&c| g.mean(index(c)) > 100.)
        .nth(3)
        .expect("land on an edge");
    [
        unit([0.18958, -0.88377, 0.42779]),
        unit([-0.71082, 0.62948, 0.31384]),
        g.sphere
            .at(g.level, 0, f64::from(n) - 1e-4, f64::from(edge.j) + 0.5),
    ]
}
fn same(bench: &mut Bench) {
    let places = places();
    all(
        bench,
        [
            (
                "proof/order".into(),
                check::order(&WORLD.globe, &places[..2]) as f64,
            ),
            (
                "proof/window".into(),
                check::windows(&WORLD, &places[..2]) as f64,
            ),
            ("proof/seam".into(), check::seams(&WORLD, &places)),
            ("proof/zoom".into(), check::zoom(&WORLD, places[0], 18)[0]),
        ],
    );
}
fn rivers(bench: &mut Bench) {
    let lost: usize = [(12, 40), (14, 40), (16, 12)]
        .iter()
        .map(|&(level, many)| check::ends(&WORLD, level, many).0)
        .sum();
    all(
        bench,
        [
            (
                "proof/uphill".into(),
                check::uphill(&WORLD, &places()).0 as f64,
            ),
            ("proof/ends".into(), lost as f64),
        ],
    );
}
fn starts(bench: &mut Bench) {
    let land = planet().expect("a planet");
    let bad = PLACES.iter().filter(|p| !p.is_dry_and_level(&land)).count();
    all(bench, [("proof/places".into(), bad as f64)]);
}
fn cost(bench: &mut Bench) {
    let c = check::cost(&WORLD, places()[0]);
    all(
        bench,
        [
            ("cost/tile".into(), c.tile * 1e3),
            ("cost/column".into(), c.column * 1e6),
        ],
    );
}
