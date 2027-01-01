//! Cloth against drape testers, wind tunnels and twisted sheets. The targets
//! live in `crates/oxel-bodies/data/cloth/expected.json`, and `crates/oxel-bodies/data/cloth/SOURCES.md` says
//! what was read of each source.
use crate::{Bench, Rig, Targets, tick};
use glam::{DVec3, Vec3A};
use oxel_bodies::cloth::{Cloth, Solid, near::crossed, place::MOST};
use std::sync::LazyLock;

mod fall;
mod hang;
mod tarp;
mod turn;
mod wind;

type Rows = Vec<(String, f64)>;

static TARGETS: LazyLock<Targets> = LazyLock::new(|| {
    Targets::read(include_str!(
        "../../../../oxel-bodies/data/cloth/expected.json"
    ))
});

/// Numbers that the model misses, by the reason.
const GAPS: &[(&str, &[&str])] = &[
    (
        "oxel-bodies/weave.rs clamps bias twist stiffness to zero on these fabrics",
        &["nodes.W2", "nodes.W4", "nodes.K1"],
    ),
    (
        "a knit is taken for a weave, and hangs too stiffly",
        &["drape.K2"],
    ),
    (
        "buckling stiffness in oxel-bodies/weave.rs scales as 1/rest^2 per unit width",
        &["drape.elastane", "drape.cotton", "drape.heavy"],
    ),
    (
        "buckling stiffness in oxel-bodies/weave.rs quadruples per unit width when halving cell size",
        &["drape.mesh"],
    ),
    (
        "a stretched sheet does not narrow here, which is the likely cause",
        &["twist.wide", "twist.touch", "twist.long"],
    ),
    (
        "added-mass scaling in oxel-bodies/air.rs lowers silicone flutter onset",
        &["wind.flutter.thin", "wind.flutter.thick"],
    ),
    (
        "added-mass scaling in oxel-bodies/air.rs lowers flutter onset and shifts pitch and drag on an 8-cell flag",
        &["flag.onset", "flag.pitch", "flag.drag"],
    ),
];

const DOWN: Vec3A = Vec3A::new(0., -9.81, 0.);

fn judge(bench: &mut Bench, rows: Rows) {
    for (id, got) in rows {
        let reading = bench.target(&TARGETS, &id, got);
        if let Some((why, _)) = GAPS.iter().find(|(_, ids)| ids.contains(&id.as_str())) {
            reading.gap(why);
        }
    }
}
/// Runs jobs next to each other and keeps their order.
fn all<T: Send, R: Send>(
    of: impl IntoIterator<Item = T>,
    job: impl Fn(T) -> R + Sync + Send,
) -> Vec<R> {
    use rayon::prelude::*;
    let of: Vec<T> = of.into_iter().collect();
    of.into_par_iter().with_max_len(1).map(job).collect()
}
/// A tick of the game.
fn step(c: &mut Cloth, solids: &mut [Solid]) {
    c.tick(tick() as f32, MOST, DOWN, solids);
}
/// The places of a cloth in the order of its sheet.
fn places(c: &Cloth) -> Vec<DVec3> {
    let [nu, nv] = c.weave.sheet.size;
    (0..nu * nv)
        .map(|k| c.x[c.weave.at(k % nu, k / nu)])
        .collect()
}
/// How often it goes through itself.
fn crossings(c: &Cloth) -> f64 {
    crossed(&c.weave.sheet, &places(c), |k| k) as f64
}
/// Lets it move as if in syrup that weighs nothing, for one tick of `dt`. What
/// moves loses its speed within `slow` seconds.
fn wade(c: &mut Cloth, dt: f64, most: f32, g: Vec3A, slow: f64, solids: &mut [Solid]) {
    c.wake();
    c.tick(dt as f32, most, g, solids);
    let keep = (-dt / slow).exp() as f32;
    let v = &mut c.weave.speed;
    for v in [&mut v.x, &mut v.y, &mut v.z] {
        v.iter_mut().for_each(|v| *v *= keep);
    }
}

macro_rules! rigs {
    ($($name:literal $source:literal $run:path $(, $more:ident($($with:expr),*))*;)+) => {
        pub const RIGS: &[Rig] = &[$({
            fn run(bench: &mut Bench) {
                judge(bench, $run());
            }
            Rig::new(concat!("cloth/", $name), $source, run)$(.$more($($with),*))*
        }),+];
    };
}
rigs! {
    "strip-that-hangs" "heavy elastica, integrated numerically" hang::strip;
    "drape-of-fabrics" "Sanad 2013, thesis, Leeds; Petrak et al. 2021, Materials 14, 6259" hang::fabrics, slow();
    "drape-and-steps" "the step and the mesh may not change the drape" hang::steps, slow();
    "slope-and-post" "Coulomb; Euler and Eytelwein; Brown 1977" fall::friction;
    "falls-and-rests" "no cloth goes through itself, and what lies still costs nothing" fall::rests, slow();
    "sheet-that-is-wrung" "no cloth goes through itself" turn::wrung, slow();
    "twist-of-a-ribbon" "Chopin and Kudrolli 2022, Phys. Rev. Lett. 128" turn::ribbon, slow();
    "lean-in-wind" "Dou, Rips, Jacob and Mittal, table A1" wind::leans, slow();
    "flutter-of-a-sheet" "Dou, Rips, Jacob and Mittal, table A1" wind::flutter, slow();
    "flag-on-a-pole" "Raynaud and Mulleners 2026, arXiv 2602.06237" wind::flag, slow();
    "tarpaulin-in-a-storm" "tarpaulin over a load in a storm" tarp::tarpaulin, slow();
}

#[cfg(test)]
mod tests {
    use super::*;

    const GENERATED: [&str; 6] = [
        "bend.chord.",
        "drape.",
        "nodes.",
        "wind.lean.",
        "cross.",
        "rest.",
    ];

    #[test]
    fn every_target_is_read() {
        let rigs = [
            include_str!("cloth.rs"),
            include_str!("cloth/fall.rs"),
            include_str!("cloth/hang.rs"),
            include_str!("cloth/tarp.rs"),
            include_str!("cloth/turn.rs"),
            include_str!("cloth/wind.rs"),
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
