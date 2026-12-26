//! What grows around the snowfield: spruce, and pine where it is open.
use super::{
    noise::{hills, smooth},
    snow::{beyond, column},
};
use crate::woods::{Plan, between_cells};
use oxel_ground::{Column, Location};
use oxel_plants::{
    Species,
    floor::{Crowns, Season, Site, turf},
    grove::Cover,
    species::*,
};

pub const PLAN: Plan = Plan {
    cover,
    single: Vec::new,
    ground,
    site,
};

fn ground(at: Location) -> f64 {
    between_cells(at, |at| column(at).height)
}
/// The ground with what covers it, where snow leaves it bare.
pub fn grown(at: [f64; 2]) -> Column {
    let mut land = column(at);
    let place = Location::new(at[0], 0., at[1]);
    let crowns = cover(place).map_or(Crowns::default(), |stand| Crowns::of(&stand));
    land.turf = turf(place, &Site::of(&land), &crowns, Season::Winter, 0.);
    land
}
fn site(place: Location) -> Site {
    let [x, _, z] = place.relative_to(Location::ZERO);
    Site::of(&column([x, z]))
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
    Some(Cover {
        mix: mix.to_vec(),
        stems: 40. + 500. * dense,
        years: 32. + 20. * hills(at, 90., 72),
        dead: 0.03,
    })
}
