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

/// What the model misses, by the reason.
const GAPS: &[(&str, &[&str])] = &[
    (
        "the stall is fitted to flatter blades, so a steep one stalls too early",
        &["prop.pptc.kt0"],
    ),
    (
        "cavitation starts from the mean pressure on the back, not from the lowest",
        &["prop.cav.3"],
    ),
    (
        "a cavitating back should pull down to vapour pressure, ours pulls less",
        &["prop.cav.kca2", "prop.cav.kca1"],
    ),
    (
        "one curve says how air reaches the blades at every headway",
        &["prop.depth.j0.4h1.0", "prop.depth.j0.2h1.0"],
    ),
    (
        "how air reaches the blades is fitted to one propeller alone",
        &["prop.depth.other0"],
    ),
    (
        "once drawn in, air leaves the blades only below 1.5 radii",
        &["prop.depth.hyst"],
    ),
    (
        "each ring of water has one speed all the way round, also when askew",
        &["prop.oblique.kt"],
    ),
    (
        "one threshold speed for the bed does not fit slow jets",
        &["jet.scour"],
    ),
    (
        "one stall law serves rudders of every shape",
        &["rudder.max.2", "rudder.astern.1", "rudder.astern.2"],
    ),
    (
        "the water that rolls along is that of flat facets, too much",
        &["roll.inertia"],
    ),
    (
        "sits on the planing hump with an instant rpm step that ventilates the prop",
        &["boat.rpm.3000"],
    ),
    (
        "just too slow since hulls have the friction of paint",
        &["boat.rpm.5900"],
    ),
    (
        "just too slow since hulls have the friction of paint, its propeller is unpublished",
        &["boat.power.35.1438"],
    ),
    (
        "the gear waits for the shaft to slow down before it goes astern",
        &["first.stop"],
    ),
    (
        "oxel-boat/hull.rs puts Clarke sway damping into sway added mass (1.76x too high)",
        &["turn.advance", "turn.tactical"],
    ),
    (
        "predator beam is 1.83 m instead of 2.13 m and planing waves apply volumetric draft decay",
        &["wake.near", "wake.far"],
    ),
];

fn judge(bench: &mut Bench, rows: Rows) {
    for (id, got) in rows {
        let reading = bench.target(&TARGETS, &id, got);
        if let Some((why, _)) = GAPS.iter().find(|(_, ids)| ids.contains(&id.as_str())) {
            reading.gap(why);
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

#[cfg(test)]
mod tests {
    use super::*;

    const GENERATED: [&str; 7] = [
        "prop.depth.",
        "wide.r.",
        "wave.wigley.",
        "slam.",
        "boat.rpm.",
        "boat.power.",
        "still.",
    ];

    #[test]
    fn every_target_is_read() {
        let rigs = [
            include_str!("boat.rs"),
            include_str!("boat/boats.rs"),
            include_str!("boat/hulls.rs"),
            include_str!("boat/props.rs"),
            include_str!("boat/steer.rs"),
            include_str!("boat/still.rs"),
            include_str!("boat/water.rs"),
        ]
        .concat();
        let missing: Vec<_> = TARGETS
            .ids()
            .filter(|id| {
                !rigs.contains(&format!("\"{id}\"")) && !GENERATED.iter().any(|p| id.starts_with(p))
            })
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        for &(_, ids) in GAPS {
            for &id in ids {
                assert!(TARGETS.ids().any(|t| t == id), "unknown gap target {id}");
            }
        }
    }
}
