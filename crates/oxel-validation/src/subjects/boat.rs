//! Blades, rudders, hulls and wakes against tanks, sea trials and gauges. The
//! targets live in `crates/oxel-boat/data/expected.json`, and `crates/oxel-boat/data/SOURCES.md`
//! says what was read of each source.
use crate::{Bench, Rig, Targets};
use std::sync::LazyLock;

mod boats;
mod hulls;
mod props;
mod steer;
mod still;
mod water;
pub(super) use props::vp1304;

type Rows = Vec<(String, f64)>;

static TARGETS: LazyLock<Targets> =
    LazyLock::new(|| Targets::read(include_str!("../../../oxel-boat/data/expected.json")));

/// Numbers that the model misses.
const GAPS: &[&str] = &[
    "prop.pptc.kt0",
    "prop.cav.3",
    "prop.cav.kca2",
    "prop.cav.kca1",
    "prop.depth.j0.4h1.0",
    "prop.depth.j0.2h1.0",
    "prop.depth.other0",
    "prop.depth.hyst",
    "prop.oblique.kt",
    "jet.scour",
    "rudder.max.2",
    "rudder.astern.1",
    "rudder.astern.2",
    "roll.inertia",
    "boat.rpm.3000",
    "boat.rpm.5900",
    "boat.power.35.1438",
    "first.stop",
    "turn.advance",
    "turn.tactical",
    "wake.near",
    "wake.far",
];

fn judge(bench: &mut Bench, rows: Rows) {
    for (id, got) in rows {
        let reading = bench.target(&TARGETS, &id, got);
        if GAPS.contains(&id.as_str()) {
            reading.gap("known gap");
        }
    }
}

fn rms(errors: impl IntoIterator<Item = f64>) -> f64 {
    let (n, sum) = errors
        .into_iter()
        .fold((0., 0.), |(n, s), e| (n + 1., s + e * e));
    (sum / f64::max(n, 1.)).sqrt()
}
/// Runs jobs next to each other and keeps their order.
fn all<T: Send>(jobs: Vec<Box<dyn FnOnce() -> T + Send + '_>>) -> Vec<T> {
    use rayon::prelude::*;
    jobs.into_par_iter().map(|j| j()).collect()
}

macro_rules! rigs {
    ($($name:literal $source:literal $run:path $(, $slow:ident)?;)+) => {
        pub const RIGS: &[Rig] = &[$({
            fn run(bench: &mut Bench) {
                judge(bench, $run());
            }
            Rig::new(concat!("boat/", $name), $source, run)$(.$slow())?
        }),+];
    };
}
rigs! {
    "blades-in-open-water" "Oosterveld and van Oossanen 1975; Roddy, Hess and Faller 2006; SVA Potsdam 3752 (2011)" props::open_water;
    "blades-that-cavitate" "SVA Potsdam 3753 (2011); Mitchell, Sampson and Atlar 2013" props::cavitation;
    "blades-near-the-surface" "Kozlowska 2019; Koushan, Spence and Savio 2011" props::depth;
    "shaft-askew-and-jet" "van Broekhoven 2025; Hamill and Kee 2016; Penna et al. 2019" props::side_and_jet;
    "rudders" "Whicker and Fehlner 1958; Kinnaman 1968" steer::fins;
    "prisms-that-plane" "Fridsma 1969, figures 6 to 16" hulls::planing, slow;
    "prism-that-planes" "Fridsma 1969, figure 11" hulls::planing_fit;
    "lifeboat-hull" "Metcalf et al. 2005, model 5628" hulls::wide;
    "prism-in-head-waves" "Fridsma 1969, table 2" hulls::waves;
    "hull-that-drops" "CSS/TR-97/25 (1997), ADA351983" hulls::slam;
    "hull-that-rolls" "Brown and Klosinski 1994, R-2632" hulls::roll;
    "hull-that-drifts" "Brown and Klosinski 1994, R-2614; IIHR; MARIN 2011" hulls::drift;
    "waves-of-a-thin-hull" "Kajitani et al. 1983; Michell 1898" water::wigley, slow;
    "angle-of-a-wake" "Kelvin 1887" water::angle, slow;
    "wake-on-a-river" "Maynord 2001, ADA398623, tables 3 and 4" water::wake, slow;
    "tanker-that-turns" "Quadvlieg and Brouwer 2011, in Lotovskyi et al. 2025" boats::ship, slow;
    "outboard-at-sea" "Yamaha 2019, Warrior V198 with F225; Maynord 2001" boats::outboard, slow;
    "first-boat" "design targets of the first boat" boats::first_boat, slow;
    "left-alone" "nothing moves without a cause" still::still, slow;
    "steps-and-rest" "the step may not change the boat, and nothing gives energy" boats::sim, slow;
}
