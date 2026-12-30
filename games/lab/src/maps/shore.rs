//! What grows around the lake: birch and hazel along the water, oak and pine
//! behind them, spruce on the hills. Three plots beside the road have the same
//! trees on dry sand, on wet clay and on thin soil over rock, to try what holds
//! them, and behind them stand three pines to run into.
use super::{
    LAKE,
    lake::{LANDING, MEADOW, PAD, beside, column, landing, river, shore},
    noise::{bumps, hills, smooth},
};
use oxel_ground::{Column, GroundKind, Location};
use oxel_plants::woods::{Plan, between_cells, feeds};
use oxel_plants::{
    Species, Tree,
    floor::{Crowns, Season, Site, turf},
    grove::{Cover, Layer, light},
    species::*,
};

pub const PLAN: Plan = Plan {
    cover: Some(cover),
    holds: Some(holds),
    single: Some(single),
    ground,
    far: None,
    site,
};

/// Mean temperature of the year, °C, as around the lakes of southern Finland and Sweden.
const WARM: f64 = 7.;
/// Middle of the first plot, metres from one to the next along the road, and
/// half its size.
const PLOTS: [f64; 2] = [19., -46.];
const APART: f64 = -17.;
const HALF: [f64; 2] = [17., 7.];
/// Which plot a place is on, and how far inside, from 0 at its edge to 1.
fn plot([x, z]: [f64; 2]) -> Option<(usize, f64)> {
    (0..3).find_map(|i| {
        let [dx, dz] = [x - PLOTS[0], z - PLOTS[1] - APART * i as f64];
        let inside = (HALF[0] - dx.abs()).min(HALF[1] - dz.abs());
        (inside > 0.).then(|| (i, smooth(0., 1.5, inside)))
    })
}
pub fn plotted(at: [f64; 2]) -> bool {
    plot(at).is_some()
}
/// The soil of the plots, the same level as the land around them.
pub fn turn_over(at: [f64; 2], land: &mut Column) {
    let Some((kind, inside)) = plot(at) else {
        return;
    };
    let (soil, moisture, table) = match kind {
        0 => ([0., 1.6, 0., 0.], 0.04, None),
        1 => ([0., 0.1, 0.45, 1.05], 0.6, Some(land.height - 0.4)),
        _ => ([0.06, 0., 0.2, 0.], 0.2, None),
    };
    for (own, new) in land.soil.iter_mut().zip(soil) {
        *own += (new - *own) * inside;
    }
    land.moisture += (moisture - land.moisture) * inside;
    land.compaction = 0.35;
    land.blend_ground(GroundKind::Remoulded, inside);
    if inside > 0.5 {
        land.water_level = table;
    }
}
fn metres(at: Location) -> [f64; 2] {
    let [x, _, z] = at.relative_to(Location::ZERO);
    [x, z]
}
fn ground(at: Location) -> f64 {
    between_cells(at, |at| column(at).height)
}
fn holds(place: Location) -> bool {
    let at = metres(place);
    feeds(&column(at)) && !in_the_way(at)
}
/// Whether a tree there would stand before the eyes of whoever starts: beside the pickup, or
/// between it and the camera behind it, see `Orbit::chase`.
fn in_the_way([x, z]: [f64; 2]) -> bool {
    const BEHIND: f64 = 9.;
    const ASIDE: f64 = 0.62;
    const KEPT: f64 = 6.;
    let starts = LAKE.iter().flat_map(|site| site.berths);
    starts.filter(|berth| berth.craft == "pickup").any(|berth| {
        let (s, c) = (berth.heading - ASIDE).sin_cos();
        let [dx, dz] = [x - berth.at[0], z - berth.at[1]];
        let back = (-dx * s - dz * c).clamp(0., BEHIND);
        (dx + back * s).hypot(dz + back * c) < KEPT
    })
}
fn site(place: Location) -> Site {
    let at = metres(place);
    on(at, &column(at))
}
/// The ground with what covers it, for eyes that see no single plants.
pub fn grown(at: [f64; 2]) -> Column {
    let mut land = column(at);
    let place = Location::new(at[0], 0., at[1]);
    let crowns = cover(place).map_or(Crowns::default(), |stand| Crowns::of(&stand));
    land.turf = turf(place, &on(at, &land), &crowns, Season::Summer, 0.);
    if land.asphalt == 0. {
        let forest =
            crowns.shade * (1. - super::lake::trodden(at)) * (1. - super::lake::wet_hollow(at));
        land.blend_ground(GroundKind::ForestFloor, forest);
    }
    land
}
fn on(at: [f64; 2], land: &Column) -> Site {
    // The yard, the plots and the sandy landing beach stay clear of turf.
    let [x, z] = at;
    let kept = smooth(26., 18., x.abs()) * smooth(-30., -22., z) * smooth(16., 6., z);
    let shoulder = if z < 0. {
        1. - smooth(super::lake::ROAD, super::lake::ROAD + 2.2, beside(at))
    } else {
        0.
    };
    Site {
        trodden: kept.max(landing(at)).max(0.55 * shoulder),
        ..Site::of(land, WARM)
    }
}

fn cover(place: Location) -> Option<Cover> {
    let at = metres(place);
    let [x, z] = at;
    if x.hypot(z - 150.) > 620. {
        return None;
    }
    let inland = -shore(at);
    if !(13. ..380.).contains(&inland) || plot(at).is_some() {
        return None;
    }
    // Keep the boat landing beach and its approach open.
    if landing(at) > 0. || ((x - LANDING[0]).abs() < 16. && (-4. ..40.).contains(&z)) {
        return None;
    }
    // Clear of the road, the yard and the way to the plots.
    let beside = beside(at);
    if z < 16.
        && (beside < 10.
            || (x.abs() < 24. && z > -31.)
            || z < -640. && x.abs() < 40.
            || ((-4. ..40.).contains(&x) && (-116. ..-36.).contains(&z)))
    {
        return None;
    }
    // Nothing stands under the jets of a ship.
    if [MEADOW, PAD]
        .iter()
        .any(|[a, b]| (x - a).hypot(z - b) < 34.)
    {
        return None;
    }
    let stream = river(at).map_or(f64::INFINITY, |r| r.side.abs());
    if stream < 11. {
        return None;
    }
    // A wood on both sides of the yard, and elsewhere where chance has it.
    let near = [[-52., -14.], [52., -26.]]
        .map(|[a, b]: [f64; 2]| (-((x - a) / 34.).powi(2) - ((z - b) / 30.).powi(2)).exp());
    let chance = hills(at, 85., 61) + 0.9 * near[0].max(near[1]) + 0.12;
    let dense =
        smooth(0., 0.45, chance) * (1. - smooth(300., 380., inland)) * smooth(13., 30., inland);
    if dense < 0.06 {
        return None;
    }
    let wet = (1. - smooth(24., 60., inland)).max(1. - smooth(14., 45., stream));
    let high = smooth(90., 220., inland);
    let sandy = smooth(0., 0.5, bumps(at, 47., 62));
    let birch = 0.2 + 0.8 * wet;
    let oak = 0.5 * (1. - wet) * (1. - high) * (1. - 0.7 * sandy);
    let pine = 0.7 * (1. - wet) * (0.25 + sandy);
    let spruce = 0.15 + 1.3 * high;
    // Light falls in where a tree is missing and from the side at the edge, and there the
    // young ones come up, in clumps, with hazel around them.
    let gap = smooth(0.1, 0.6, bumps(at, 19., 64));
    let edge = 1. - smooth(0.15, 0.7, dense);
    let clump = smooth(0.05, 0.55, bumps(at, 6., 65));
    let lit = edge.max(0.8 * gap);
    let main = (40. + 290. * dense) * (1. - 0.75 * gap);
    let layer = |mix: &[(&'static Species, f64)], stems, years, open| Layer {
        open,
        ..Layer::new(mix.to_vec(), stems, years)
    };
    Some(Cover::of([
        // Old ones that were there before the others.
        Layer {
            spread: 0.18,
            even: 0.7,
            dead: 0.08,
            ..layer(
                &[(&OAK, 1.6 * oak), (&PINE, pine), (&SPRUCE, 0.4 * spruce)],
                13. * smooth(0.1, 0.5, dense),
                165.,
                0.5,
            )
        },
        Layer {
            spread: 0.22,
            even: 0.45,
            dead: 0.05,
            ..layer(
                &[
                    (&BIRCH, birch),
                    (&OAK, oak),
                    (&PINE, pine),
                    (&SPRUCE, spruce),
                ],
                main,
                64. + 12. * hills(at, 120., 63),
                light(main).max(0.7 * edge),
            )
        },
        // Those that were left behind and thin out.
        Layer {
            spread: 0.15,
            even: 0.2,
            dead: 0.16,
            ..layer(
                &[(&BIRCH, 0.7 * birch), (&SPRUCE, 0.2 + spruce)],
                95. * dense * (1. - gap),
                29.,
                0.,
            )
        },
        Layer {
            spread: 0.2,
            even: 0.1,
            ..layer(
                &[(&HAZEL, 1.)],
                (15. + 110. * lit) * (0.4 + 0.6 * wet),
                14.,
                0.,
            )
        },
        Layer {
            spread: 0.3,
            even: 0.,
            ..layer(
                &[(&SPRUCE, 0.5 + spruce), (&BIRCH, 0.6 * birch * lit)],
                900. * clump * (0.12 + 0.88 * lit),
                8.,
                1.,
            )
        },
    ]))
}

fn single() -> Vec<(Tree, Location, f64)> {
    let mut all = vec![];
    let mut put = |tree, x, z| all.push((tree, Location::new(x, 0., z), 0.7 * x + z));
    for i in 0..3 {
        let z = PLOTS[1] + APART * f64::from(i);
        for (k, kind) in [&SPRUCE, &PINE, &BIRCH, &OAK].into_iter().enumerate() {
            put(Tree::alone(kind, 0.14), PLOTS[0] - 12. + 8. * k as f64, z);
        }
    }
    // Three to run into, behind the plots; the smallest stands close enough for the middle one's trunk to knock it down.
    for (x, thick) in [(13., 0.10), (18., 0.3), (27., 0.5)] {
        put(Tree::alone(&PINE, thick), x, -97.);
    }
    // The first place on the way to the lake that is so near to it, m.
    let beach = |x: f64, far: f64| {
        (0..1200)
            .map(|i| 0.1 * f64::from(i) - 20.)
            .find(|z| shore([x, *z]) > -far)
            .expect("the lake lies ahead")
    };
    // Thin ones a few metres from the water, for the boat to pull out.
    for (x, thick) in [(20., 0.08), (25., 0.1), (31., 0.12)] {
        put(Tree::thick(&BIRCH, thick), x, beach(x, 5.));
    }
    // Along the beach, flanking the open landing bay where no other tree grows.
    for (kind, x, far, years) in [
        (&BIRCH, 42., 7., 30.),
        (&PINE, 47., 9., 45.),
        (&BIRCH, 81., 8., 13.),
        (&BIRCH, 86., 9., 42.),
        (&PINE, 91., 7., 24.),
    ] {
        put(Tree::aged(kind, years), x, beach(x, far));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::TruckPose;
    use oxel_ground_render::camera::Orbit;
    use oxel_plants::{
        grove::{Grove, tile_of},
        math::DQuat,
    };

    #[test]
    fn a_plot_differs_from_the_land_in_nothing_but_its_soil() {
        for i in 0..3 {
            let at = [PLOTS[0], PLOTS[1] + APART * f64::from(i)];
            let depth: f64 = column(at).soil.iter().sum();
            assert!(
                (depth - [1.6, 1.6, 0.26][i as usize]).abs() < 1e-6,
                "{depth}"
            );
            assert!((column(at).height - column([at[0], at[1] + 9.]).height).abs() < 1.5);
        }
    }
    /// Palms stood there once, between birch and spruce.
    #[test]
    fn some_stand_at_the_water_and_all_belong_there() {
        let all = single();
        assert!(all.iter().all(|(t, ..)| t.kind.palm == 0.));
        let inland = all.iter().map(|(_, at, _)| -shore(metres(*at)));
        let near = inland.filter(|d| (3. ..13.).contains(d)).count();
        assert!(near >= 8, "{near}");
        // The boat landing beach itself stays free of single trees and tree cover.
        for (_, at, _) in &all {
            let [x, z] = metres(*at);
            assert!(
                !((50. ..78.).contains(&x) && (0. ..50.).contains(&z)),
                "tree on the landing beach at ({x:.1}, {z:.1})"
            );
        }
        for x in (52..=76).step_by(4) {
            for z in (0..=48).step_by(4) {
                let here = Location::new(f64::from(x), 0., f64::from(z));
                assert!(cover(here).is_none(), "tree cover at ({x}, {z})");
            }
        }
    }
    /// A wood that one wants to walk through has trees of all sizes.
    #[test]
    fn the_wood_has_giants_and_saplings() {
        let grove = oxel_plants::grove::Grove::new(11, cover);
        let tiles = (-10..10).flat_map(|x| (-14..12).map(move |z| [x, z]));
        let all: Vec<Tree> = tiles.flat_map(|t| grove.stand(t)).map(|s| s.tree).collect();
        let share = |of: &dyn Fn(&Tree) -> bool| {
            all.iter().filter(|t| of(t)).count() as f64 / all.len() as f64
        };
        let old_oaks = all
            .iter()
            .filter(|t| t.kind.name == OAK.name && t.dbh > 0.55)
            .count();
        println!("{} trees, {old_oaks} old oaks", all.len());
        assert!(old_oaks > 10, "{old_oaks}");
        assert!(share(&|t| t.dbh > 0.25) > 0.25);
        assert!(share(&|t| t.height < 3.) > 0.1);
        assert!((0.02..0.15).contains(&share(&|t| t.dead > 0.)));
    }
    /// At the pad a trunk filled a third of the first picture.
    #[test]
    fn nobody_starts_behind_a_trunk() {
        let grove = Grove::new(11, cover).where_it_holds(holds);
        for site in &LAKE {
            for berth in site.berths.iter().filter(|b| b.craft == "pickup") {
                let eye = Orbit::chase(TruckPose {
                    position: Location::new(berth.at[0], 0., berth.at[1]),
                    orientation: DQuat::from_rotation_y(berth.heading).to_array(),
                    ..TruckPose::default()
                })
                .eye();
                let [a, b] = [Location::new(berth.at[0], 0., berth.at[1]), eye].map(metres);
                let tile = tile_of(eye);
                let around = (-1..=1).flat_map(|x| (-1..=1).map(move |z| [x, z]));
                let near = around.flat_map(|[x, z]| grove.stand([tile[0] + x, tile[1] + z]));
                for stem in near {
                    let at = metres(stem.at);
                    let far = |to: [f64; 2]| (at[0] - to[0]).hypot(at[1] - to[1]);
                    let least = far(a).min(far(b));
                    assert!(least > 5.5, "{} m from the start at {}", least, site.key);
                }
            }
        }
    }
    #[test]
    fn nothing_grows_in_the_water_or_on_the_road() {
        let grove = oxel_plants::grove::Grove::new(11, cover);
        let mut count = 0;
        for tile in (-10..10).flat_map(|x| (-6..12).map(move |z| [x, z])) {
            for stem in grove.stand(tile) {
                let land = column(metres(stem.at));
                assert!(
                    land.asphalt == 0. && land.water_level.is_none_or(|l| l < land.height + 0.1),
                    "{:?}",
                    metres(stem.at)
                );
                count += 1;
            }
        }
        assert!(count > 2000, "{count} trees");
    }
    #[test]
    fn lake_has_wild_bracken_at_woodland_edge() {
        use oxel_ground::CELL;
        use oxel_plants::{
            floor::{Kind, Lay, SIDE, lay, tile_corner as floor_corner, tile_of as floor_tile},
            grove::{Grove, Name, Stem, tile_of},
        };
        let singles = single();
        let grove = Grove::new(11, cover).where_it_holds(holds);
        let center = Location::new(MEADOW[0], 0., MEADOW[1]);
        let ctile = floor_tile(center);
        let wide = SIDE as f64 * CELL;
        let mut stems: Vec<Stem> = singles
            .into_iter()
            .map(|(tree, at, yaw)| Stem {
                name: Name {
                    tile: tile_of(at),
                    place: u32::MAX,
                },
                tree,
                at,
                yaw,
                leans: [0.; 2],
                seed: 0,
            })
            .collect();
        let t0 = tile_of(center);
        for dx in -2..=2 {
            for dz in -2..=2 {
                stems.extend(grove.stand([t0[0] + dx, t0[1] + dz]));
            }
        }
        let mut brackens = Vec::new();
        // The whole ring has to be searched, and the wood only begins 34 m out.
        let far = (46. / wide).ceil() as i128;
        for dx in -far..=far {
            for dz in -far..=far {
                let tile = [ctile[0] + dx, ctile[1] + dz];
                let corner = floor_corner(tile);
                let plants = lay(
                    tile,
                    &Lay {
                        site: &|at| site(at),
                        keep: &|_| 1.,
                        stems: &stems,
                        seed: 11,
                        season: Season::Summer,
                    },
                );
                for p in plants {
                    if Kind::ALL[usize::from(p.looks[0])] == Kind::Bracken {
                        let px = f64::from(p.at[0]) / 65536. * wide;
                        let pz = f64::from(p.at[1]) / 65536. * wide;
                        let loc = corner.translated([px, 0., pz]);
                        let [wx, wz] = metres(loc);
                        let dist = (wx - MEADOW[0]).hypot(wz - MEADOW[1]);
                        if (30. ..46.).contains(&dist) {
                            brackens.push((wx, ground(loc), wz, dist));
                        }
                    }
                }
            }
        }
        assert!(
            brackens.len() >= 10,
            "expected wild bracken on lake meadow woodland rim, got {}",
            brackens.len()
        );
    }
}
