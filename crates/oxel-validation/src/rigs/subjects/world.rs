//! Generated planets against the real one: heights of the whole globe, three
//! windows that are measured as real ones were, and the promises that a place
//! is the same whoever asks and that its rivers arrive. The targets live in
//! `crates/oxel-space/data/terrain/expected.json`.
//!
//! The first run on a machine makes the globe, which takes some seconds.
use crate::{Bench, Rig, Targets};
use oxel_space::terrain::{
    check,
    globe::index,
    land::GLOBE,
    places::{PLACES, planet},
    sites,
    sphere::*,
    stats, store,
    tile::World,
};
use std::sync::{Arc, LazyLock};

const ETOPO: &str = "NOAA NCEI, ETOPO 2022, 60 arc-seconds, https://www.ngdc.noaa.gov/thredds/fileServer/global/ETOPO2022/60s/";
const SURVEYS: &str =
    "USGS 3DEP, 1 m and 1/3 arc-second, https://prd-tnm.s3.amazonaws.com/, and Copernicus GLO-30";
const STUDY: &str = "Bookkeeping";

pub const RIGS: &[Rig] = &[
    Rig::new("world/globe", ETOPO, globe).slow(),
    Rig::new("world/mountain", SURVEYS, |b| site(b, "mountain")).slow(),
    Rig::new("world/desert", SURVEYS, |b| site(b, "desert")).slow(),
    Rig::new("world/mouth", SURVEYS, |b| site(b, "mouth")).slow(),
    Rig::new("world/same-order", STUDY, same_order).slow(),
    Rig::new("world/same-window", STUDY, same_window).slow(),
    Rig::new("world/same-seam", STUDY, same_seam).slow(),
    Rig::new("world/same-zoom", STUDY, same_zoom).slow(),
    Rig::new("world/rivers-no-uphill", STUDY, rivers_uphill).slow(),
    Rig::new("world/rivers-arrive-12", STUDY, |b| rivers_level(b, 12, 40)).slow(),
    Rig::new("world/rivers-arrive-14", STUDY, |b| rivers_level(b, 14, 40)).slow(),
    Rig::new("world/rivers-arrive-16", STUDY, |b| rivers_level(b, 16, 12)).slow(),
    Rig::new("world/places", STUDY, starts).slow(),
];

static TARGETS: LazyLock<Targets> = LazyLock::new(|| {
    Targets::read(include_str!(
        "../../../../oxel-space/data/terrain/expected.json"
    ))
});
static WORLD: LazyLock<World> = LazyLock::new(|| {
    World::new(Arc::new(
        store::Globe::open(7, GLOBE, &store::folder()).expect("a globe"),
    ))
});

/// What the model misses today, by the reason. A window counts against two real ones, the
/// second with a dash, so one of the two is out where they differ a lot.
const GAPS: &[(&str, &[&str])] = &[
    (
        "seafloor age clamp at 170 Myr and sediment cap at 500 m pile old floor into one band",
        &["globe/ocean_peak_share"],
    ),
    (
        "mid-ocean ridge crests drop below 2500 m by 0.7 Myr",
        &["globe/share_-200_to_-2500m"],
    ),
    (
        "a basin stays closed only in dry country, and that gives too few",
        &["globe/closed_basin_share"],
    ),
    (
        "causes are averaged twice over 20 km, which widens narrow shelves",
        &["globe/shelf_width_p25", "globe/shelf_width_p50"],
    ),
    (
        "stacked positive continental height offsets in oxel-space/globe.rs raise inland plains",
        &["globe/coast_400_800km"],
    ),
    (
        "bedrock stream-power slope law in oxel-space/law.rs is applied to plains",
        &["globe/slope_10km_p50"],
    ),
    (
        "rivers and heights fitted before mountain belts became rows of tilted blocks",
        &[
            "mountain/drainage_density_0.1km2'",
            "mountain/theta_slope_area",
            "mountain/theta_slope_area'",
            "mountain/hack_exponent",
            "mountain/hack_exponent'",
            "mountain/hack_coefficient",
            "mountain/hypsometric_integral'",
            "mountain/hurst_1_4km",
            "mountain/hurst_1_4km'",
        ],
    ),
    (
        "site uplift floor of 2 mm/yr with block-front boost doubles river steepness",
        &["mountain/ksn_045_basin", "mountain/ksn_045_basin'"],
    ),
    (
        "calm.sqrt() in oxel-space/law.rs shrinks valley half-widths below a 38.2 m cell",
        &["mountain/flat_share_2deg_90m'"],
    ),
    (
        "ground between 1 and 64 m is shaped by eye and too smooth",
        &[
            "mountain/hurst_1_8m",
            "mountain/hurst_1_8m'",
            "mountain/hurst_8_64m",
        ],
    ),
    (
        "the generated window is a steeper kind of land than the real one",
        &[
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
        ],
    ),
    (
        "each level solves the hills again, which shifts steep cells",
        &["proof/zoom"],
    ),
];

fn all(bench: &mut Bench, rows: impl IntoIterator<Item = (String, f64)>) {
    for (id, got) in rows {
        for id in [id.clone(), id + "'"] {
            if TARGETS.ids().any(|t| t == id) {
                let r = bench.target(&TARGETS, &id, got);
                if let Some((why, _)) = GAPS.iter().find(|(_, ids)| ids.contains(&&*id)) {
                    r.gap(why);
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
fn same_order(bench: &mut Bench) {
    let places = places();
    all(
        bench,
        [(
            "proof/order".into(),
            check::order(&WORLD.globe, &places[..2]) as f64,
        )],
    );
}
fn same_window(bench: &mut Bench) {
    let places = places();
    all(
        bench,
        [(
            "proof/window".into(),
            check::windows(&WORLD, &places[..2]) as f64,
        )],
    );
}
fn same_seam(bench: &mut Bench) {
    let places = places();
    all(
        bench,
        [("proof/seam".into(), check::seams(&WORLD, &places))],
    );
}
fn same_zoom(bench: &mut Bench) {
    let places = places();
    all(
        bench,
        [("proof/zoom".into(), check::zoom(&WORLD, places[0], 18)[0])],
    );
}
fn rivers_uphill(bench: &mut Bench) {
    all(
        bench,
        [(
            "proof/uphill".into(),
            check::uphill(&WORLD, &places()).0 as f64,
        )],
    );
}
fn rivers_level(bench: &mut Bench, level: u8, many: u64) {
    let lost = check::ends(&WORLD, level, many).0;
    all(bench, [("proof/ends".into(), lost as f64)]);
}
fn starts(bench: &mut Bench) {
    let land = planet().expect("a planet");
    let bad = PLACES.iter().filter(|p| !p.is_dry_and_level(&land)).count();
    all(bench, [("proof/places".into(), bad as f64)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Targets in `crates/oxel-space/data/terrain/expected.json` that no rig reads, and why.
    const LEFT_OUT: [&str; 2] = [
        // Times on a clock differ between machines and belong in a benchmark of their own.
        "cost/tile",
        "cost/column",
    ];

    #[test]
    fn every_target_is_read() {
        let here = include_str!("world.rs");
        let generated = ["globe/", "mountain/", "desert/", "mouth/"];
        let missing: Vec<_> = TARGETS
            .ids()
            .filter(|id| {
                !LEFT_OUT.contains(id)
                    && !here.contains(&format!("\"{id}\""))
                    && !generated.iter().any(|p| id.starts_with(p))
            })
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        assert!(LEFT_OUT.iter().all(|id| TARGETS.ids().any(|t| t == *id)));
        for &(_, ids) in GAPS {
            for &id in ids {
                assert!(TARGETS.ids().any(|t| t == id), "unknown gap target {id}");
            }
        }
    }
}
