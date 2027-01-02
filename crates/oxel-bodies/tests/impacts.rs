//! The short hit inside a long tick, and the support that comes after it.
use oxel_bodies::{Bodies, ImpactMaterial, Pose, Shape, Solid};
use oxel_ground::{Column, Domain, Location};

fn rock(_: [f64; 2]) -> Column {
    Column {
        hardness: 1.,
        joints: 0.,
        ..Column::default()
    }
}

#[test]
fn impacts_on_rock_report_momentum_and_then_stop() {
    for rate in [15., 60., 240.] {
        let mut world = Domain::new_box(rock, [[-2.; 2], [2.; 2]]);
        let bodies = Bodies::join(&mut world);
        bodies.report_impacts(&mut world, Some(0.25));
        let size = 0.1;
        let stone = Solid::new(Shape::ball(size), 2600.).bouncing(0.);
        let mass = stone.mass();
        let at = Location::new(0.71, 0., -0.66);
        let one = bodies.throw(
            &mut world,
            stone,
            Pose::at(at.translated([0., size, 0.])),
            [0., -4., 0.],
            [0.; 3],
        );
        world.step_empty(1. / rate, at);
        {
            let hits = bodies.impacts(&world);
            assert_eq!(hits.len(), 1, "{rate} Hz: {:?}", &*hits);
            let hit = hits[0];
            assert_eq!(hit.slots, [Some(one), None]);
            assert_eq!(
                hit.material,
                [
                    ImpactMaterial::Solid { density: 2600. },
                    ImpactMaterial::Ground
                ]
            );
            assert_eq!(hit.size, [size, 0.]);
            assert_eq!(hit.radius, [Some(size), None]);
            assert_eq!(hit.mass[1], None);
            assert!((hit.mass[0].unwrap() - mass).abs() < 1e-8);
            assert!((hit.speed - 4.).abs() < 0.1, "{hit:?}");
            assert!((hit.impulse / mass - 4.).abs() < 0.3, "{hit:?}");
            assert!(
                hit.at.relative_to(at).iter().all(|x| x.abs() < 0.01),
                "{hit:?}"
            );
        }
        for _ in 0..rate as usize {
            world.step_empty(1. / rate, at);
            assert!(
                bodies.impacts(&world).is_empty(),
                "{rate} Hz: {:?}",
                &*bodies.impacts(&world)
            );
        }
    }
}
