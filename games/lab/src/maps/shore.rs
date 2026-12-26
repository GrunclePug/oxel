//! What grows around the lake: birch and hazel along the water, oak and pine
//! behind them, spruce on the hills, palms on the beach. Three plots beside the
//! road have the same trees on dry sand, on wet clay and on thin soil over
//! rock, to try what holds them, and behind them stand three pines to run into.
use super::{
    lake::{MEADOW, PAD, column, river, shore},
    noise::{bumps, hills, smooth},
};
use crate::woods::{Plan, between_cells};
use oxel_ground::{Column, Location};
use oxel_plants::{
    Species, Tree,
    floor::{Crowns, Season, Site, turf},
    grove::Cover,
    species::*,
};

pub const PLAN: Plan = Plan {
    cover,
    single,
    ground,
    site,
};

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
    land
}
fn on(at: [f64; 2], land: &Column) -> Site {
    // The yard and the plots are kept clear by whoever works there.
    let [x, z] = at;
    let kept = smooth(26., 18., x.abs()) * smooth(-30., -22., z) * smooth(16., 6., z);
    Site {
        trodden: kept,
        ..Site::of(land)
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
    // Clear of the road, the yard and the way to the plots.
    let bend = 26. * ((z + 20.).min(0.) / 74.).sin();
    let beside = (x - bend).abs();
    if z < 16.
        && (beside < 10.
            || (x.abs() < 24. && z > -31.)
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
    let mix: [(&'static Species, f64); 5] = [
        (&BIRCH, 0.2 + 0.8 * wet),
        (&HAZEL, 0.1 + 0.35 * wet),
        (&OAK, 0.5 * (1. - wet) * (1. - high) * (1. - 0.7 * sandy)),
        (&PINE, 0.7 * (1. - wet) * (0.25 + sandy)),
        (&SPRUCE, 0.1 + 1.3 * high),
    ];
    Some(Cover {
        mix: mix.to_vec(),
        stems: 40. + 560. * dense,
        years: 34. + 22. * hills(at, 120., 63) + 12. * high,
        dead: 0.03,
    })
}

fn single() -> Vec<(Tree, Location, f64)> {
    let mut all = vec![];
    let mut put = |tree, x, z| all.push((tree, Location::new(x, 0., z), 0.7 * x + z));
    for i in 0..3 {
        let z = PLOTS[1] + APART * f64::from(i);
        for (k, kind) in [&SPRUCE, &PINE, &BIRCH, &OAK].into_iter().enumerate() {
            put(
                Tree::thick(kind, 0.14).in_the_open(),
                PLOTS[0] - 12. + 8. * k as f64,
                z,
            );
        }
    }
    // Three to run into, behind the plots.
    for (k, thick) in [0.12, 0.3, 0.5].into_iter().enumerate() {
        put(
            Tree::thick(&PINE, thick).in_the_open(),
            9. + 9. * k as f64,
            -97.,
        );
    }
    // Thin ones a few metres from the water, for the boat to pull out.
    for (x, thick) in [(20., 0.08), (25., 0.1), (31., 0.12)] {
        let edge = (0..400)
            .map(|i| 0.1 * f64::from(i))
            .find(|z| shore([x, *z]) > -5.);
        put(
            Tree::thick(&BIRCH, thick),
            x,
            edge.expect("the lake lies ahead"),
        );
    }
    // Along the beach, a little up from the water.
    for (x, z, years) in [
        (52., -6., 14.),
        (57., -9., 22.),
        (71., -5., 9.),
        (78., -10., 26.),
        (91., -4., 17.),
    ] {
        put(Tree::aged(&PALM, years), x, z);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
