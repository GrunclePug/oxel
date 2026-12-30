//! What grows around the snowfield: spruce, and pine where it is open.
use super::{
    noise::{bumps, hills, smooth},
    snow::{beyond, column},
    strips::strip,
};
use oxel_ground::{Column, GroundKind, Location};
use oxel_plants::woods::{Plan, between_cells};
use oxel_plants::{
    Species,
    floor::{Crowns, Season, Site, turf},
    grove::{Cover, Layer, light},
    species::*,
};

pub const PLAN: Plan = Plan {
    cover: Some(cover),
    holds: None,
    single: None,
    ground,
    far: None,
    site,
};
/// Mean temperature of the year, °C.
const WARM: f64 = 0.;

fn ground(at: Location) -> f64 {
    between_cells(at, |at| column(at).height)
}
/// The ground with what covers it, where snow leaves it bare.
pub fn grown(at: [f64; 2]) -> Column {
    let mut land = column(at);
    let place = Location::new(at[0], 0., at[1]);
    let crowns = cover(place).map_or(Crowns::default(), |stand| Crowns::of(&stand));
    land.turf = turf(place, &on(at, &land), &crowns, Season::Winter, 0.);
    land.blend_ground(GroundKind::ForestFloor, crowns.shade);
    land
}
fn site(place: Location) -> Site {
    let [x, _, z] = place.relative_to(Location::ZERO);
    on([x, z], &column([x, z]))
}
/// Whoever rolls the snow between the strips rolls what grows there too.
fn on(at: [f64; 2], land: &Column) -> Site {
    let rolled = beyond(at) <= 0. && strip(at).is_none();
    Site {
        trodden: f64::from(u8::from(rolled)),
        ..Site::of(land, WARM)
    }
}
fn cover(place: Location) -> Option<Cover> {
    let [x, _, z] = place.relative_to(Location::ZERO);
    let at = [x, z];
    let out = beyond(at);
    // Clear of the slope and of what runs out below it.
    let slope = x < -40. && (-50. ..225.).contains(&z) && x > -260.;
    if !(9. ..330.).contains(&out) || slope {
        return None;
    }
    let dense = smooth(-0.15, 0.4, hills(at, 70., 71))
        * smooth(9., 24., out)
        * (1. - smooth(260., 330., out));
    if dense < 0.06 {
        return None;
    }
    let open = 1. - smooth(0.2, 0.7, dense);
    let mix: [(&'static Species, f64); 2] = [(&SPRUCE, 1.), (&PINE, 0.15 + 0.5 * open)];
    let gap = smooth(0.1, 0.6, bumps(at, 17., 73));
    let clump = smooth(0., 0.5, bumps(at, 6., 74));
    let main = (45. + 380. * dense) * (1. - 0.7 * gap);
    let layer = |stems, years, open| Layer {
        open,
        ..Layer::new(mix.to_vec(), stems, years)
    };
    Some(Cover::of([
        Layer {
            spread: 0.18,
            even: 0.7,
            dead: 0.1,
            ..layer(10. * dense, 150., 0.5)
        },
        Layer {
            spread: 0.25,
            even: 0.4,
            dead: 0.05,
            ..layer(
                main,
                55. + 14. * hills(at, 90., 72),
                light(main).max(0.7 * open),
            )
        },
        Layer {
            spread: 0.18,
            even: 0.1,
            dead: 0.12,
            ..layer(120. * dense * (1. - gap), 28., 0.)
        },
        Layer {
            spread: 0.35,
            even: 0.,
            ..layer(700. * clump * (0.15 + 0.85 * gap.max(open)), 9., 1.)
        },
    ]))
}
