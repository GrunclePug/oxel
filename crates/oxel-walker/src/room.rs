//! Where somebody has room to stand who gets off something.
use glam::{DQuat, DVec3};
use oxel_ground::{Domain, Location};

/// How far from its middle line somebody stands who gets off a motorcycle, m. Within reach of the
/// bar first, and further out where something is in the way.
const STEPS: [f64; 4] = [0.75, 0.94, 1.17, 1.42];

/// Half the breadth of somebody who stands, m.
pub const WIDE: f64 = 0.35;

/// Whether somebody who needs `wide` m to each side can stand at a place without touching
/// anything solid.
pub fn is_free(world: &Domain, at: Location, wide: f64) -> bool {
    let ports = world.ports();
    let (bodies, solids) = (
        world.graph().look(&ports.bodies),
        world.graph().look(&ports.pieces),
    );
    let mut foot = at;
    foot.local[1] = world.sample(at).height;
    let spots = [0.3, 0.8, 1.3, 1.7].map(|up| foot.translated([0., up, 0.]));
    solids.iter().all(|(slot, pieces)| {
        let Some(body) = bodies.last(slot).map(|b| b[0]) else {
            return true;
        };
        let turn = DQuat::from_array(body.turn).inverse();
        let own = spots.map(|p| turn * DVec3::from_array(p.relative_to(body.at)));
        pieces.iter().filter(|p| p.meets.bodies).all(|piece| {
            let [low, high] = piece.shape.bounds().map(DVec3::from_array);
            let turn = DQuat::from_array(piece.turn).inverse();
            own.iter().all(|p| {
                let p = turn * (*p - DVec3::from_array(piece.at));
                p.distance(p.clamp(low, high)) > wide
            })
        })
    })
}

/// The side on which somebody gets off a motorcycle, 1 for its left, and where they stand then:
/// on the side they want, or on the other one where there is no room or the water is deeper than
/// they wade. `good` is what else the place has to be.
pub fn beside(
    world: &Domain,
    bike: Location,
    heading: f64,
    side: f64,
    wades: f64,
    good: impl Fn(&Location) -> bool,
) -> Option<(f64, Location)> {
    let (s, c) = heading.sin_cos();
    [side, -side]
        .into_iter()
        .flat_map(|side| STEPS.map(|by| (side, by * side)))
        .map(|(side, by)| (side, bike.translated([by * c, 0., -by * s])))
        .find(|(_, at)| world.sample(*at).water < wades && is_free(world, *at, WIDE) && good(at))
}
