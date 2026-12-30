//! A field with one strip for each kind of ground, side by side: what a wheel does on
//! one and on the next, within a minute. Each strip fills a trough in smooth rock, so
//! the water of the wet ones stays in them. All but the flooded one lie flush.
use super::{
    Pole,
    noise::{hills, smooth},
    strips::{self, beyond, crags},
    things::{Strewn, Thing, kinds, strewn},
};
use oxel_ground::{Domain, Location};
use oxel_plants::{
    floor::Site as FloorSite,
    woods::{Plan, between_cells},
};
use std::f64::consts::FRAC_PI_2;

#[cfg(test)]
use oxel_server::grounds::STRIPS;
use oxel_server::grounds::strips::{middle, strip};
pub use oxel_server::grounds::{AIR, name};

/// Loose surface stones on the gravel lane, dry dirt, shoulders and stony hills;
/// no trees or grass grow on the proving strips (`grown = Some([0.; 4])`).
pub static PLAN: Plan = Plan {
    cover: None,
    holds: None,
    single: None,
    ground: |at| between_cells(at, |p| oxel_server::grounds::column(p).height),
    far: None,
    site: floor_site,
};

fn floor_site(place: Location) -> FloorSite {
    let [x, _, z] = place.relative_to(Location::ZERO);
    let at = [x, z];
    let col = oxel_server::grounds::column(at);
    // Twin wheel tracks run along the middle of each 12 m strip, leaving a lightly
    // windrowed centre crown and dense strewn stone shoulders; the apron stays lightly worn.
    const TRACK_OFFSET: f64 = 0.95;
    let trodden = if let Some((i, _)) = strip(at) {
        let mid = (x - middle(i)).abs();
        let tracks = 1. - smooth(0.35, 0.95, (mid - TRACK_OFFSET).abs());
        let crown = 0.45 * (1. - smooth(0.6, 1.3, mid));
        tracks.max(crown)
    } else if beyond(at) <= 0. {
        0.72
    } else {
        0.
    };
    FloorSite {
        grown: Some([0.; 4]),
        trodden,
        ..FloorSite::of(&col, AIR)
    }
}

pub fn poles() -> Vec<Pole> {
    strips::poles(|_| 0.)
}
/// Kerbs on the apron for wheel-climb tests, a rock patch beside the strips, and natural
/// rocks on the surrounding stony hills. All six strips, lanes, poles and berths stay clear.
pub fn things() -> Vec<Thing> {
    let mut all = Vec::new();
    // Cast-concrete proving-ground kerbs along the open west apron: full-width double bars
    // sunk past their vertical toe so the chamfered face starts at gravel level (~10 cm proud,
    // climbable cleanly at 20 km/h), staggered articulation kerbs, angled crossings, and a
    // taller step kerb before the rock-crawl garden.
    for z in [18., 25., 32., 39.] {
        for x in [-53.45, -50.95] {
            all.push(
                Thing::new(&kinds::WHEEL_STOP, [x, z], 0.)
                    .scaled(1.35)
                    .sunk(0.04),
            );
        }
    }
    for (x, z) in [(-53.4, 44.5), (-51.0, 47.5), (-53.4, 50.5), (-51.0, 53.5)] {
        all.push(
            Thing::new(&kinds::WHEEL_STOP, [x, z], 0.)
                .scaled(1.3)
                .sunk(0.038),
        );
    }
    for (z, yaw) in [(58.5, 0.35), (64.5, -0.35)] {
        all.push(
            Thing::new(&kinds::WHEEL_STOP, [-52.2, z], yaw)
                .scaled(1.35)
                .sunk(0.04),
        );
    }
    all.push(
        Thing::new(&kinds::WHEEL_STOP, [-52.2, 69.5], 0.)
            .scaled(1.5)
            .sunk(0.04),
    );
    // Kerbs edging the near apron behind the starting line and along the east border.
    for i in 0..6 {
        let mid = strips::middle(i);
        for side in [-1.3, 1.3] {
            all.push(Thing::new(&kinds::WHEEL_STOP, [mid + side, -2.5], 0.).scaled(1.3));
        }
    }
    for z in [30., 36., 42., 48., 54.] {
        all.push(Thing::new(&kinds::WHEEL_STOP, [46.8, z], FRAC_PI_2).scaled(1.4));
    }
    // Accent boulders at the stony foot of the hills beyond the field.
    let boulders = [&kinds::BOULDER_A, &kinds::BOULDER_B, &kinds::BOULDER_C];
    for (k, (at, across)) in [
        ([-68., 28.], 2.1),
        ([-69., 95.], 2.6),
        ([53., 48.], 2.5),
        ([54., 135.], 3.1),
        ([-12., 212.], 2.9),
        ([24., 214.], 2.4),
    ]
    .into_iter()
    .enumerate()
    {
        let kind = boulders[k % boulders.len()];
        let scale = across / (2. * kind.body().wide);
        all.push(
            Thing::new(kind, at, 1.3 * k as f64)
                .scaled(scale)
                .sunk(0.28 * kind.body().high * scale),
        );
    }
    // Interlocking rock-crawl garden on the west apron past the kerbs: wheel-height boulder
    // clusters staggered across the track with medium approach rocks wedged around them.
    for (k, (at, across)) in [
        ([-53.8, 75.5], 1.45),
        ([-52.1, 76.4], 1.30),
        ([-50.4, 77.2], 1.65),
        ([-54.8, 78.2], 1.25),
        ([-51.3, 81.5], 1.75),
        ([-49.6, 82.6], 1.40),
        ([-53.2, 83.4], 1.55),
        ([-55.0, 84.8], 1.35),
        ([-52.4, 87.8], 1.85),
        ([-50.5, 88.9], 1.50),
        ([-54.3, 89.6], 1.60),
        ([-51.8, 91.2], 1.30),
        ([-49.8, 94.5], 1.90),
        ([-51.9, 95.6], 1.55),
        ([-53.9, 96.4], 1.70),
        ([-55.4, 97.5], 1.40),
        ([-52.6, 100.8], 2.00),
        ([-50.3, 102.0], 1.60),
        ([-54.5, 102.8], 1.50),
        ([-51.6, 106.5], 1.80),
        ([-53.7, 108.0], 1.65),
        ([-49.9, 109.2], 1.45),
    ]
    .into_iter()
    .enumerate()
    {
        let kind = boulders[k % boulders.len()];
        let scale = across / (2. * kind.body().wide);
        all.push(
            Thing::new(kind, at, 1.7 * k as f64)
                .scaled(scale)
                .sunk(0.38 * kind.body().high * scale),
        );
    }
    let crawlers = [&kinds::ROCK_A, &kinds::ROCK_B, &kinds::ROCK_C];
    for (k, (at, across)) in [
        ([-52.7, 74.3], 0.90),
        ([-50.9, 75.6], 0.85),
        ([-53.4, 77.4], 1.00),
        ([-51.6, 79.6], 0.95),
        ([-54.1, 81.2], 0.88),
        ([-50.3, 84.3], 1.05),
        ([-52.6, 85.8], 0.92),
        ([-55.2, 87.3], 0.86),
        ([-50.1, 90.8], 1.00),
        ([-53.3, 92.6], 0.95),
        ([-51.1, 93.8], 0.85),
        ([-54.8, 94.9], 1.05),
        ([-50.7, 98.4], 0.95),
        ([-53.5, 99.3], 1.00),
        ([-51.3, 103.8], 0.92),
        ([-54.9, 105.2], 1.05),
        ([-52.8, 109.8], 0.95),
        ([-50.6, 111.4], 1.00),
    ]
    .into_iter()
    .enumerate()
    {
        let kind = crawlers[k % crawlers.len()];
        let scale = across / (2. * kind.body().wide);
        all.push(
            Thing::new(kind, at, 1.9 * k as f64)
                .scaled(scale)
                .sunk(0.24 * kind.body().high * scale),
        );
    }
    let rocks = strewn(kinds::ROCKS, 11, [[-170., -110.], [160., 290.]], |at| {
        let [x, z] = at;
        // A rock-crawl patch on the west apron past the kerbs.
        if (-57.5..-48.).contains(&x) && (73. ..126.).contains(&z) {
            return Some(Strewn {
                stones: 36.,
                largest: 1.1,
            });
        }
        let out = beyond(at);
        if out < 3.5 {
            return None;
        }
        let stony = smooth(0.05, 0.5, hills(at, 31., 45)).max(crags(at));
        let stones = (0.6 + 4. * stony) * smooth(3.5, 16., out);
        (stones > 0.1).then_some(Strewn {
            stones,
            largest: 1.0 + 1.8 * stony,
        })
    });
    let all_poles = poles();
    let starts: Vec<_> = super::GROUNDS.iter().flat_map(|s| s.berths).collect();
    let dist = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let wide = |t: &Thing| t.kind.body().wide * t.scale;
    let rocks: Vec<_> = rocks
        .into_iter()
        .filter(|rock| {
            let r = wide(rock);
            let [x, z] = rock.at;
            let gap = if (-58. ..-47.5).contains(&x) && (72. ..128.).contains(&z) {
                0.15
            } else {
                0.6
            };
            let clear_built = all.iter().all(|t| dist(t.at, rock.at) > wide(t) + r + gap);
            let clear_berths = starts.iter().all(|b| dist(b.at, rock.at) > 4. + r);
            let clear_poles = all_poles.iter().all(|p| {
                let [px, _, pz] = p.at.relative_to(Location::ZERO);
                dist([px, pz], rock.at) > 1.5 + r
            });
            let in_lanes = (-45. - r..45. + r).contains(&x) && (-1. - r..185. + r).contains(&z);
            clear_built && clear_berths && clear_poles && !in_lanes
        })
        .collect();
    all.extend(rocks);
    all
}
pub fn world(_: &super::Site, _: u32) -> Domain {
    Domain::new_with_pickup(oxel_server::grounds::Grounds)
}
#[cfg(test)]
mod contact;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::Field;

    /// Each strip is what its place in the panel says, and a field on which nobody
    /// moved stays as it was laid, water too.
    #[test]
    fn strips_are_where_their_places_say_and_rest() {
        let map = crate::maps::find("grounds").unwrap();
        for (i, kind) in STRIPS.iter().enumerate() {
            let site = map
                .sites
                .iter()
                .find(|s| s.label == kind.label)
                .expect(kind.label);
            let at = site.berths[0].at;
            assert_eq!(name(Location::new(at[0], 0., at[1] + 10.)), kind.label);
            let mut field = Field::new(map, site, 42, None);
            let world = &mut field.world;
            let places = (0..40).map(|k| {
                Location::new(
                    strips::middle(i) + f64::from(k % 5) * 1.4 - 2.8,
                    0.,
                    18. + f64::from(k),
                )
            });
            let look = |w: &Domain| {
                places
                    .clone()
                    .map(|at| {
                        let s = w.sample(at);
                        [s.height, s.water]
                    })
                    .collect::<Vec<_>>()
            };
            let before = look(world);
            for _ in 0..240 {
                world.step(
                    1. / 60.,
                    oxel_ground::Controls {
                        brake: true,
                        ..Default::default()
                    },
                );
            }
            for (k, (was, now)) in before.iter().zip(look(world)).enumerate() {
                let moved = (now[0] - was[0]).abs().max((now[1] - was[1]).abs());
                assert!(moved < 2e-3, "{} moved by {moved} m at {k}", kind.label);
            }
            assert_eq!(
                before[20][1] > 0.1,
                kind.label == "Flooded mud",
                "{}: {:?}",
                kind.label,
                before[20]
            );
        }
    }

    #[test]
    fn kerbs_and_rocks_leave_strips_lanes_and_berths_clear() {
        let all = things();
        let kerbs = all.iter().filter(|t| t.kind == &kinds::WHEEL_STOP).count();
        let rocks = all
            .iter()
            .filter(|t| kinds::ROCKS.contains(&t.kind))
            .count();
        assert!(kerbs >= 20, "only {kerbs} kerbs");
        assert!(rocks >= 100, "only {rocks} rocks");
        let all_poles = poles();
        let starts: Vec<_> = super::super::GROUNDS
            .iter()
            .flat_map(|s| s.berths)
            .collect();
        for thing in &all {
            let r = thing.kind.body().wide * thing.scale;
            let [x, z] = thing.at;
            assert!(
                strip(thing.at).is_none(),
                "{} on a strip at {:?}",
                thing.kind.name,
                thing.at
            );
            assert!(
                !((-44.5..44.5).contains(&x) && (0. ..185.).contains(&z)),
                "{} in a driving lane at {:?}",
                thing.kind.name,
                thing.at
            );
            for berth in &starts {
                let d = (berth.at[0] - x).hypot(berth.at[1] - z);
                assert!(
                    d > 3.5 + r,
                    "{} too close to {} berth ({d:.2} m)",
                    thing.kind.name,
                    berth.craft
                );
            }
            for pole in &all_poles {
                let [px, _, pz] = pole.at.relative_to(Location::ZERO);
                let d = (px - x).hypot(pz - z);
                assert!(
                    d > 1.2 + r,
                    "{} too close to pole ({d:.2} m)",
                    thing.kind.name
                );
            }
        }
    }

    #[test]
    fn gravel_spills_raggedly_onto_dry_strip_edges_without_touching_cores_or_trees() {
        assert!(!PLAN.grows_trees(), "grounds plan must report no trees");
        assert!(super::super::valley::PLAN.grows_trees());
        assert!(super::super::shore::PLAN.grows_trees());
        // Dry dirt (0) and Dry sand (2): edge at 1.0 m inside varies irregularly along Z
        // between gravel spill and clean strip soil, while the ±2.8 m core stays pure.
        for strip_idx in [0, 2] {
            let mid = strips::middle(strip_idx);
            let center = oxel_server::grounds::column([mid, 80.]);
            let base = center.soil[0] / center.soil.iter().sum::<f64>();
            let (mut lo, mut hi) = (1.0_f64, 0.0_f64);
            for k in 0..80 {
                let z = 25. + 1.5 * f64::from(k);
                let edge = oxel_server::grounds::column([mid - 5.0, z]);
                let frac = edge.soil[0] / edge.soil.iter().sum::<f64>();
                lo = lo.min(frac);
                hi = hi.max(frac);
                let core = oxel_server::grounds::column([mid + 2.8, z]);
                let core_frac = core.soil[0] / core.soil.iter().sum::<f64>();
                assert!(
                    (core_frac - base).abs() < 1e-9,
                    "strip {strip_idx} core changed at z={z}: {core_frac} vs {base}"
                );
            }
            assert!(
                hi > base + 0.15 && hi - lo > 0.15,
                "strip {strip_idx} border is not ragged (lo={lo:.3}, hi={hi:.3}, base={base:.3})"
            );
        }
        // Wet troughs (Wet sand 3, Mud 4, Flooded mud 5) stay untouched along their edges.
        for strip_idx in [3, 4, 5] {
            let mid = strips::middle(strip_idx);
            let center = oxel_server::grounds::column([mid, 80.]);
            let base = center.soil[0] / center.soil.iter().sum::<f64>();
            for k in 0..20 {
                let z = 30. + 5. * f64::from(k);
                let edge = oxel_server::grounds::column([mid - 5.0, z]);
                let frac = edge.soil[0] / edge.soil.iter().sum::<f64>();
                assert!(
                    (frac - base).abs() < 1e-9,
                    "wet strip {strip_idx} edge changed at z={z}: {frac} vs {base}"
                );
            }
        }
    }
}
