//! What stands and lies around the lake: the walls of its harbour, the car park and its
//! signs, a jetty, a trailer, and the rocks that the ice has left.
use super::{
    lake::{
        Bay, END, HALF, ISLAND, LANDING, MEADOW, PAD, QUAY, ROAD, TURN, YARD, bays, beside, column,
        from, landing, path, river, shore, way,
    },
    noise::{hills, smooth},
    road::Spot,
    shore::plotted,
    things::{Kind, Strewn, Thing, kinds, strewn},
};
use std::f64::consts::{FRAC_PI_2, PI};

/// Level of the lake.
const LAKE: f64 = 0.;
/// The jetty on the beach: where it begins, and how many pieces of 6 m it has.
const JETTY: [f64; 2] = [31., 1.];
const PIECES: usize = 3;

pub fn things() -> Vec<Thing> {
    let mut all = harbour();
    all.extend(car_park());
    all.extend(beach());
    all.extend(erratics());
    let rocks = strewn(kinds::ROCKS, 7, [[-230., -240.], [240., 420.]], |at| {
        // Nobody left a rock where something was built.
        let free = all.iter().all(|t| from(at, t.at) > wide(t) + 0.8);
        if free { rocky(at) } else { None }
    });
    // A large one takes room beyond its middle. None reaches into the road, or lies where
    // somebody starts.
    let starts: Vec<_> = super::LAKE.iter().flat_map(|s| s.berths).collect();
    let rocks = rocks.into_iter().filter(|rock| {
        let room = 0.4 + wide(rock);
        let clear = rock.at[1] > 0. || beside(rock.at) > ROAD + room;
        clear
            && from([way(END), END], rock.at) > TURN + room
            && starts.iter().all(|b| from(b.at, rock.at) > 3. + wide(rock))
    });
    all.extend(rocks.map(|rock| if armour(rock.at) { rock.locked() } else { rock }));
    all
}

/// The bank of the harbour is laid with blocks that lock into each other, so that no wave
/// takes it.
fn armour([x, z]: [f64; 2]) -> bool {
    (9.6..19.).contains(&x) && (0. ..24.).contains(&z)
}
/// How far it reaches to the side, m.
fn wide(thing: &Thing) -> f64 {
    thing.kind.body().wide * thing.scale
}
/// Cast sections side by side, a ladder in the middle, and what a boat is tied to.
fn harbour() -> Vec<Thing> {
    const LONG: f64 = 3.5;
    let mut all = vec![];
    let mut wall = |kind: &'static Kind, at: [f64; 2], yaw: f64| {
        all.push(Thing::new(kind, at, yaw).at_level(QUAY + 0.02));
    };
    for k in 0..5 {
        let kind = if k == 2 {
            &kinds::QUAY_LADDER
        } else {
            &kinds::QUAY_BLOCK
        };
        wall(kind, [0.35, (f64::from(k) + 0.5) * LONG], 0.);
    }
    // Along the yard, with its face to the water, until the bank is as high.
    for k in 0..4 {
        wall(
            &kinds::QUAY_BLOCK,
            [1.35 + (f64::from(k) + 0.5) * LONG, -0.95],
            -FRAC_PI_2,
        );
    }
    for z in [2.6, 9., 15.6] {
        all.push(Thing::new(&kinds::CLEAT, [1.05, z], 0.).at_level(QUAY + 0.02));
    }
    for x in [2.2, 5.7, 9.2, 12.7] {
        all.push(Thing::new(&kinds::BOLLARD, [x, -0.45], 0.).at_level(QUAY + 0.02));
    }
    // Beside the slip, to see where it goes under.
    for z in [6., 14., 22.] {
        all.push(Thing::new(&kinds::MOORING_POST, [-7.3, z], 0.));
    }
    all
}
fn car_park() -> Vec<Thing> {
    let mut all = vec![];
    for bay in bays() {
        if bay.kind == Bay::Aisle {
            continue;
        }
        let stop = bay.spot.on([0., -0.55]);
        all.push(Thing::new(&kinds::WHEEL_STOP, stop, bay.spot.ahead));
        if bay.kind == Bay::Permit {
            // It faces who drives in.
            let sign = bay.spot.on([0., 0.75]);
            all.push(Thing::new(
                &kinds::ACCESSIBLE_SIGN,
                sign,
                bay.spot.ahead + PI,
            ));
        }
    }
    let gate = YARD[1] - 3.;
    let beside = |side: f64, z: f64| [way(z) + side * (ROAD + 0.9), z];
    all.push(Thing::new(&kinds::PARKING_SIGN, beside(-1., gate), PI));
    all.push(Thing::new(&kinds::SLIP_SIGN, [-7.4, -0.9], PI));
    // For who waits, with the lake before them.
    all.push(Thing::new(&kinds::BENCH, [-9.6, 1.3], 0.));
    all.push(Thing::new(&kinds::BENCH, [-12.4, 1.5], 0.08));
    all.push(Thing::new(&kinds::LITTER_BIN, [-11., 1.1], 0.4));
    all.push(Thing::new(&kinds::PICNIC_TABLE, [-19.5, -6.], 0.5));
    all.push(Thing::new(&kinds::PICNIC_TABLE, [-20.6, -11.], -0.25));
    // Someone's trailer stands in the last space of the row.
    if let Some(bay) = bays().last() {
        let at = bay.spot.on([0.1, -4.4]);
        all.push(Thing::new(&kinds::BOAT_TRAILER, at, bay.spot.ahead + 0.05));
    }
    // A fence between the yard and the wood, and boulders that keep cars off the grass.
    for k in 0..6 {
        let z = -18.4 + 2.4 * f64::from(k);
        all.push(Thing::new(&kinds::FENCE, [YARD[0] + 1.6, z], FRAC_PI_2));
    }
    // A cobble does not look like a boulder, however large.
    let large = |kind: &&&Kind| kind.body().wide > 0.4;
    let rocks: Vec<_> = kinds::ROCKS.iter().filter(large).collect();
    for (k, z) in [-3.4, -6.1, -8.6, -11.4, -14.3, -17.1]
        .into_iter()
        .enumerate()
    {
        let kind = rocks[k % rocks.len()];
        let across = 0.8 + 0.12 * (k % 3) as f64;
        let scale = across / (2. * kind.body().wide);
        let at = [-YARD[0] - 1.1 - 0.15 * (k % 2) as f64, z];
        all.push(
            Thing::new(kind, at, 1.7 * k as f64)
                .scaled(scale)
                .sunk(0.25 * kind.body().high * scale),
        );
    }
    all
}
/// A shared Lake has the same embedded collision hulls as the local beach.
/// Keep the flat top for feet. The solver takes care of posts and sides.
pub(crate) fn jetty() -> Vec<(oxel_walker::Deck, oxel_ground::systems::pieces::Pieces)> {
    use oxel_ground::{
        Location,
        systems::pieces::{Piece, Pieces, Shape},
    };
    use oxel_walker::Deck;
    beach()
        .into_iter()
        .map(|thing| {
            let at = Location::new(thing.at[0], LAKE, thing.at[1]);
            let turn = glam::DQuat::from_rotation_y(thing.yaw).to_array();
            let pieces = Pieces::new(thing.kind.body().hulls.iter().map(|hull| {
                Piece::new(Shape::Hull {
                    points: hull.iter().map(|p| p.to_array()).collect(),
                })
            }));
            let top = pieces
                .iter()
                .map(|p| p.shape.bounds())
                .max_by(|a, b| a[1][1].total_cmp(&b[1][1]))
                .expect("jetty planks");
            let deck = Deck {
                at,
                turn,
                boxes: vec![top],
                sides: false,
                ..Deck::default()
            };
            (deck, pieces)
        })
        .collect()
}

pub(crate) fn beach() -> Vec<Thing> {
    // Out from the line of the water, in the way that the shore looks there.
    let [x, start] = JETTY;
    let edge = (0..400)
        .map(|i| start + 0.1 * f64::from(i))
        .find(|z| shore([x, *z]) > -1.5)
        .expect("the lake lies ahead");
    let out = Spot::new([x, edge], 0.);
    (0..PIECES)
        .map(|k| {
            Thing::new(&kinds::JETTY, out.on([0., 6. * k as f64 + 3.]), out.ahead).at_level(LAKE)
        })
        .collect()
}

/// Large boulders that the ice carried here and dropped, each with pieces that frost has
/// split off. Till holds so few of them that chance would put them where nobody comes by.
fn erratics() -> Vec<Thing> {
    // Beside the road: where along it, on which side, and how far across, m.
    let road = [(-31., 1., 3.2), (-66., -1., 2.7), (-104., 1., 3.8)].map(|(z, side, across)| {
        let x = way(z) + side * (ROAD + 3.6 + 0.5 * across);
        ([x, z], side, across)
    });
    // At the line of the water, left of the jetty and right of the slip.
    let water = [(39., 1., 2.6), (-31., -1., 3.)].map(|(x, side, across)| {
        let z = (-100..500)
            .map(|i| 0.1 * f64::from(i))
            .find(|z| shore([x, *z]) > 0.5)
            .expect("the lake lies ahead");
        ([x, z], side, across)
    });
    let kinds = [&kinds::BOULDER_A, &kinds::BOULDER_B, &kinds::BOULDER_C];
    let mut all = vec![];
    for (k, (at, side, across)) in road.into_iter().chain(water).enumerate() {
        // The boulder, and its pieces on the side away from the road.
        for (n, (share, off)) in [(1., [0., 0.]), (0.36, [0.8, 0.5]), (0.22, [0.6, -0.6])]
            .into_iter()
            .enumerate()
        {
            let kind = kinds[(k + n) % kinds.len()];
            let scale = share * across / (2. * kind.body().wide);
            let at = [at[0] + side * off[0] * across, at[1] + off[1] * across];
            all.push(
                Thing::new(kind, at, 2.4 * k as f64 + 1.9 * n as f64)
                    .scaled(scale)
                    .sunk(0.3 * kind.body().high * scale),
            );
        }
    }
    all
}

/// How many stones lie around a place, and how large they get. The ice left till on the
/// hills. Waves washed the sand out of it at the points of the shore, and the river did
/// so along its bed.
fn rocky(at: [f64; 2]) -> Option<Strewn> {
    let [x, z] = at;
    let water = shore(at);
    let inland = -water;
    let built = (z < 1. && z > -700. && beside(at) < ROAD + 1.2)
        || (x.abs() < YARD[0] + 2.5 && (YARD[1] - 2. ..1.).contains(&z))
        || ((-9. ..9.6).contains(&x) && (0. ..40.).contains(&z))
        || landing(at) > 0.
        || ((x - LANDING[0]).abs() < 20. && (-4. ..56.).contains(&z))
        || plotted(at)
        || path(at) < 1.1
        || [MEADOW, PAD]
            .iter()
            .any(|[a, b]| (x - a).hypot(z - b) < 30.);
    if built || column(at).asphalt > 0. {
        return None;
    }
    if armour(at) {
        return Some(Strewn {
            stones: 45.,
            largest: 0.9,
        });
    }
    if let Some(river) = river(at) {
        let side = river.side.abs();
        if river.along > 0. && side < HALF + 5. {
            // Free where the ford is.
            let ford = smooth(5., 12., (river.along - 60.).abs());
            let stones = 9. * ford * (1. - smooth(HALF, HALF + 5., side));
            return (stones > 0.05).then_some(Strewn {
                stones,
                largest: 1.5,
            });
        }
    }
    let knoll = (x - ISLAND[0]).hypot((z - ISLAND[1]) * 1.25);
    if knoll < 26. {
        let stones = 7. * (1. - smooth(8., 26., knoll));
        return (stones > 0.05).then_some(Strewn {
            stones,
            largest: 2.4,
        });
    }
    // Points of the shore where the till comes to the water. The beach stays sand.
    let point = smooth(0.12, 0.5, hills(at, 55., 81)) * smooth(26., 60., (x - 60.).abs());
    let wash = smooth(-9., -1., water) * (1. - smooth(2., 9., water));
    let wood = smooth(14., 45., inland) * (0.25 + smooth(-0.1, 0.5, hills(at, 70., 82)));
    let stones = 9. * point * wash + 2.8 * wood;
    (stones > 0.02).then_some(Strewn {
        stones,
        largest: 1.2 + 2.6 * point.max(0.8 * wood).min(1.),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parked_vehicles_stand_within_one_space_each() {
        let slip = &super::super::LAKE[0];
        let parked = slip.berths.iter().filter(|b| b.at[1] < -4.);
        let mut taken = vec![];
        for berth in parked {
            let own = bays().iter().position(|bay| {
                let [x, z] = [berth.at[0] - bay.spot.at[0], berth.at[1] - bay.spot.at[1]];
                let (sin, cos) = bay.spot.ahead.sin_cos();
                let [aside, back] = [x * cos - z * sin, -(x * sin + z * cos)];
                aside.abs() < 0.2 * bay.size[0] && (0. ..bay.size[1]).contains(&back)
            });
            let own = own.unwrap_or_else(|| panic!("{} stands in no space", berth.craft));
            assert!(bays()[own].kind != Bay::Aisle && !taken.contains(&own));
            taken.push(own);
        }
        assert_eq!(taken.len(), 5);
    }

    #[test]
    fn nothing_stands_on_the_road_or_in_the_way_to_the_water() {
        let all = things();
        assert!(all.len() > 400, "{} things", all.len());
        for thing in &all {
            let [x, z] = thing.at;
            let wide = wide(thing);
            if thing.level.is_none() {
                assert!(
                    (z > 0. || beside(thing.at) > ROAD + wide)
                        && from([way(END), END], thing.at) > TURN + wide,
                    "{} at {:?}",
                    thing.kind.name,
                    thing.at
                );
            }
            assert!(
                !((-6.4 + wide..-0.8 - wide).contains(&x) && (-8. ..27.).contains(&z)),
                "{} on the slip at {:?}",
                thing.kind.name,
                thing.at
            );
            assert!(
                !((52. - wide..76. + wide).contains(&x) && (8. - wide..52. + wide).contains(&z)),
                "{} on the landing beach at {:?}",
                thing.kind.name,
                thing.at
            );
        }
    }
}
