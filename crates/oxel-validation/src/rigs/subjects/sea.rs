//! Waves from the horizon to the wet sand, against tanks and theory. Numbers and
//! sources are in `crates/oxel-hydro/data/sea/expected.json`, tables in `crates/oxel-hydro/data/sea`.
use crate::{Bench, Rig, Targets};
use std::sync::LazyLock;

mod basin;
mod beach;
mod books;
mod far;
mod foam;
mod join;
mod lips;
mod tank;
mod wind;

static TARGETS: LazyLock<Targets> = LazyLock::new(|| {
    Targets::read(include_str!(
        "../../../../oxel-hydro/data/sea/expected.json"
    ))
});

/// Readings by the id of their target.
type Rows = Vec<(String, f64)>;

const CELLS: &str = "probably the cells, in each the bed rises as much as this wave";
const CRESTS: &str = "high crests break in the cells and run ahead of a sum of waves";
const BREEZE: &str = "two numbers of the wind law are fitted at 10 m/s only";

/// What is known to miss, and why. "Probably" marks a reason that nobody tested.
const MISSES: &[(&str, &str)] = &[
    // The plunging wave of Ting and Kirby has its greatest height, 0.19 m, 1.5 m too
    // early. A front that has to rise faster before it breaks moves that by 0.3 m.
    // Without any breaking it goes on to 0.24 m, so what comes early is the growth.
    ("plunge.place", "waves grow too fast just before they break"),
    (
        "spill.place",
        "one cell short, on a top that is flat over half a metre",
    ),
    (
        "solitary.place.20",
        "the bore is flat on top, so its highest point says little",
    ),
    (
        "plunge.11",
        "probably air and splash, which take energy after a plunge and are missing",
    ),
    ("random.10", "probably the highest waves break too early"),
    (
        "shoal.peak",
        "still grows with finer cells: 1.64 at 6 cm, 1.93 at 4 cm",
    ),
    ("island.a.lee", CELLS),
    ("island.b.side", CELLS),
    ("island.b.lee", CELLS),
    (
        "along.smooth.place",
        "the current winds and sheds eddies, probably for want of mixing by breakers",
    ),
    ("join.back.45", "the band is short for waves of 15 and 20 s"),
    (
        "join.through",
        "the highest crests break more in the cells than in the far sea",
    ),
    ("join.dip", CRESTS),
    ("join.phase", CRESTS),
    (
        "beach.back",
        "wet/dry slope zeroing and upwinding above H/h = 0.15 skew 1:10 reflection (digitised 0.09 vs Battjes 0.20)",
    ),
    (
        "bar.37.04",
        "third harmonics, 0.95 s in 0.8 m of water, have only fourteen cells",
    ),
    (
        "far.surf.1B.27.75",
        "the far sea law fails in 0.1 m of water, where cells belong",
    ),
    ("wind.20.20.height", BREEZE),
    ("wind.20.20.period", BREEZE),
    ("wind.time", BREEZE),
    (
        "book.wake.energy",
        "probably the cells, 0.5 m wide in 5 m of water",
    ),
];

fn read(bench: &mut Bench, rows: Rows) {
    for (id, got) in rows {
        let reading = bench.target(&TARGETS, &id, got);
        if let Some((_, why)) = MISSES.iter().find(|(miss, _)| id == *miss) {
            reading.gap(why);
        }
    }
}

fn read_plain(bench: &mut Bench, rows: Rows) {
    for (id, got) in rows {
        bench.target(&TARGETS, &id, got);
    }
}

const FOAM: Rig = Rig::new(
    "sea/foam-lifetime",
    "Monahan and Zietlow 1969, J. Geophys. Res. 74, 6961; Callaghan et al. 2013, J. Phys. Oceanogr. 43, 1114",
    foam::lifetime,
);

const OBLIQUE_SHORT: Rig = Rig::new("sea/what-the-rim-sends-back-at-45-short", "ours", |bench| {
    read_plain(bench, join::back_45_periods(&[5., 7., 9.]))
})
.slow();

macro_rules! rigs {
    ($($name:ident $slow:ident $rig:literal $source:literal $rows:expr;)*) => {
        $(const $name: Rig = rigs!($slow Rig::new($rig, $source, |bench| read(bench, $rows)));)*
        const BEACH: Rig = Rig::new("sea/waves-on-a-beach", "Ting and Kirby 1994", beach::waves)
            .slow();
        pub const RIGS: &[Rig] = &[BEACH, FOAM, OBLIQUE_SHORT, $($name),*];
    };
    (quick $rig:expr) => { $rig };
    (slow $rig:expr) => { $rig.slow() };
}
rigs! {
    PLAIN quick "sea/low-waves-over-a-flat-bed" "Airy 1845" tank::plain();
    SOLITARY quick "sea/lone-wave-on-a-beach" "Synolakis 1987, NTHMP benchmark 4" tank::solitary(0.1);
    BREAKERS slow "sea/spilling-and-plunging" "Ting and Kirby 1994" tank::ting_kirby(0.05);
    HANSEN slow "sea/shoaling-to-the-break" "Hansen and Svendsen 1979" tank::hansen_svendsen(0.05);
    BAR slow "sea/over-a-bar" "Dingemans 1994, case A" tank::bar(0.1);
    INDEX_STEEP slow "sea/how-high-waves-break-steep" "Goda 2010" tank::index_cases(&[(0.05, 0.01), (0.05, 0.04)]);
    INDEX_MILD slow "sea/how-high-waves-break-mild" "Goda 2010" tank::index_cases(&[(0.02, 0.01), (0.02, 0.04)]);
    INDEX_FLAT_SHORT slow "sea/how-high-waves-break-flat-short" "Goda 2010" tank::index_cases(&[(0.01, 0.04)]);
    INDEX_FLAT_LONG slow "sea/how-high-waves-break-flat-long" "Goda 2010" tank::index_cases(&[(0.01, 0.01)]);
    RANDOM slow "sea/random-waves-on-a-beach" "Mase and Kirby 1992" tank::random(0.025);
    SHOAL slow "sea/round-a-shoal" "Berkhoff, Booij and Radder 1982" basin::shoal(0.04);
    ISLAND_A slow "sea/lone-wave-round-an-island-a" "Briggs et al. 1995, NTHMP benchmark 6" basin::island_case(0.05, "a", 0.045);
    ISLAND_B slow "sea/lone-wave-round-an-island-b" "Briggs et al. 1995, NTHMP benchmark 6" basin::island_case(0.05, "b", 0.096);
    ISLAND_C slow "sea/lone-wave-round-an-island-c" "Briggs et al. 1995, NTHMP benchmark 6" basin::island_case(0.05, "c", 0.181);
    ALONG_SMOOTH slow "sea/current-along-a-beach-smooth" "Visser 1991" basin::along_case(0.05, "smooth", 0.01);
    ALONG_ROUGH slow "sea/current-along-a-beach-rough" "Visser 1991" basin::along_case(0.05, "rough", 0.007f64.powf(1. / 6.) / 21.);
    BACK_CLIFF slow "sea/what-a-cliff-sends-back" "Battjes 1974" basin::sent_back_cliff();
    BACK_BEACH slow "sea/what-a-beach-sends-back" "Battjes 1974" basin::sent_back_beach();
    LIPS slow "sea/which-crests-throw-a-lip" "Ting and Kirby 1994, Feddersen 2023" lips::lips();
    BEND quick "sea/far-waves-turn-to-the-shore" "Snell's law, and Berkhoff 1972" far::bend();
    LEE quick "sea/far-waves-behind-a-wall" "Penney and Price 1952, Silvester and Lim 1968" far::lee();
    SURF quick "sea/far-waves-over-two-bars" "Boers 1996" far::surf();
    REPEAT quick "sea/far-waves-never-repeat" "ours" far::repeat();
    JOIN_SHORT slow "sea/what-the-rim-sends-back-short" "ours" join::back_periods(&[5., 7., 9.]);
    JOIN_LONG slow "sea/what-the-rim-sends-back-long" "ours" join::back_periods(&[12., 15., 20.]);
    OBLIQUE_LONG slow "sea/what-the-rim-sends-back-at-45-long" "ours" join::back_45_periods(&[12., 15., 20.]);
    THROUGH slow "sea/a-storm-goes-through-the-rim" "ours" join::through();
    NEAR slow "sea/a-storm-on-a-beach" "ours" join::near_depth();
    SURF_CELLS slow "sea/surf-cell-convergence" "ours" join::near_cells();
    MOVES slow "sea/a-window-that-moves-along" "ours" join::moves();
    WIND slow "sea/wind-makes-waves" "Kahma and Calkoen 1992, Young and Verhagen 1996" wind::wind();
    WAKE quick "sea/a-wake-enters-the-window" "ours" books::wake();
    FEEL slow "sea/what-a-swimmer-feels" "Airy 1845, Stokes 1847" books::feel();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Targets in `crates/oxel-hydro/data/sea/expected.json` that no rig reads, by the start of their id.
    const LATER: [(&str, &str); 2] = [
        (
            "cost.",
            "times are for `cargo run --release --example sea_cost -p oxel-hydro`",
        ),
        (
            "book.push",
            "`oxel-hydro` tests that water in cells keeps its momentum",
        ),
    ];

    #[test]
    fn whatever_misses_is_a_target() {
        for (id, _) in MISSES.iter().chain(&LATER) {
            assert!(TARGETS.ids().any(|t| t.starts_with(id)), "{id}");
        }
    }
}
