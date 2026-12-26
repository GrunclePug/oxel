//! Trees that something moved, frame by frame, in the ground of a world.
use super::*;
use oxel_ground::{Column, Domain, Location};
use oxel_plants::forest::*;

const TICK: f64 = 1. / 60.;
/// Metres to be seen: how wide, how high, and how deep towards the viewer.
const SIDES: [f64; 3] = [24., 16., 7.];

/// The soil around the middle, dark where it was dug or thrown.
fn ground(world: &Domain) -> Thing {
    const STEP: f64 = 0.125;
    let [nx, nz] = [SIDES[0], 2. * SIDES[2]].map(|s| (s / STEP) as usize);
    let mut part = plate(0.3, 0.3, 1, Detail::Far).swap_remove(0);
    part.vertices.clear();
    part.indices.clear();
    let mut turf = part.clone();
    turf.material.low = GRASS;
    turf.material.high = GRASS;
    part.material.low = [0.12, 0.075, 0.045];
    part.material.high = part.material.low;
    for iz in 0..=nz {
        for ix in 0..=nx {
            let [x, z] = [ix as f64 * STEP, iz as f64 * STEP - SIDES[2]];
            let s = world.sample(Location::new(x, 0., z));
            let v = Vertex {
                position: [x, s.height, z].map(|v| v as f32),
                normal: s.normal.map(|v| v as f32),
                ..Vertex::default()
            };
            part.vertices.push(v);
            if ix < nx && iz < nz {
                let a = (iz * (nx + 1) + ix) as u32;
                let below = a + nx as u32 + 1;
                let to = if s.height.abs() > 0.02 {
                    &mut part
                } else {
                    &mut turf
                };
                to.indices
                    .extend([a, below, a + 1, a + 1, below, below + 1]);
            }
        }
    }
    turf.vertices = part.vertices.clone();
    Thing {
        parts: vec![turf, part],
        at: [0.; 3],
        tilt: 0.,
        turn: 0.,
        moves: None,
    }
}

fn frame(world: &Domain, forest: &Forest) -> RgbImage {
    let mut things = vec![ground(world), person(1.)];
    for tree in forest.moved(world) {
        things.push(Thing {
            parts: tree.mesh(Detail::Near, SUMMER),
            at: tree.origin.relative_to(Location::ZERO).map(|v| v as f32),
            tilt: 0.,
            turn: 0.,
            moves: Some(tree),
        });
    }
    let sides = [SIDES[0], SIDES[1], 0.3 * SIDES[2]].map(|v| v as f32);
    look(&things, &Eye::afar(sides, 16., 0.3, false), GRASS)
}

/// A tree in a meadow of loam, what is done to it, and when it is looked at, s.
fn strip(
    tree: Tree,
    act: impl Fn(&mut Domain, &Forest, oxel_plants::grove::Name),
    times: &[f64],
) -> RgbImage {
    let loam = |_: [f64; 2]| Column {
        soil: [0.1, 0.4, 0.9, 0.],
        moisture: 0.3,
        ..Column::default()
    };
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let here = Location::new(5., 0., 0.);
    let name = forest.plant(&mut world, tree, here, 0.4);
    act(&mut world, &forest, name);
    let mut now = 0.;
    let frames: Vec<_> = times
        .iter()
        .map(|&until| {
            while now < until {
                world.step_empty(TICK, here);
                now += TICK;
            }
            frame(&world, &forest)
        })
        .collect();
    beside(&frames)
}

pub fn strips() -> RgbImage {
    let falls = [1., 0., 0.];
    let saw = |w: &mut Domain, f: &Forest, name| f.saw(w, name, 0.5, falls);
    // A winch on the right pulls at 3 m until the plate comes out.
    let pull = |w: &mut Domain, f: &Forest, name| {
        let cable = f.tie(w, name, 3., End::Place(Location::new(40., 1., 0.)));
        f.wind(w, cable, 0.6, 2e5);
    };
    // Tied high up in a slender tree, the stem gives way first.
    let snap = |w: &mut Domain, f: &Forest, name| {
        let cable = f.tie(w, name, 9., End::Place(Location::new(40., 1., 0.)));
        f.wind(w, cable, 3., 2e5);
    };
    above(&[
        strip(
            Tree::new(&SPRUCE, 0.2, 14.),
            saw,
            &[0.5, 2.5, 3.5, 4.5, 12.],
        ),
        strip(Tree::new(&BIRCH, 0.18, 13.), pull, &[1., 4., 7., 10., 20.]),
        strip(Tree::new(&PINE, 0.14, 14.), snap, &[0.5, 1.5, 2.5, 4., 10.]),
        strip(Tree::new(&PALM, 0.25, 9.), saw, &[0.5, 2., 3., 4., 10.]),
    ])
}
