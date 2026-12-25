//! Wood in deep water.
use glam::{DQuat, DVec3, dvec3};
use terrain_plants::{
    around::{Around, Bed, Flow},
    moving::Moving,
    species::*,
};

/// Branches that broke hang on by their bark: the stem still carries their weight,
/// so the water has to carry it too.
#[test]
fn a_crown_with_broken_branches_floats_as_before() {
    const LEVEL: f64 = 3.;
    let rests = |left: f64| {
        let tree = Tree::thick(&BIRCH, 0.08);
        let lies = DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2);
        let mut stem = Moving::trunk(&tree, dvec3(0., LEVEL, 0.), lies);
        let mut crown = stem.part(0.6 * tree.height).expect("two pieces");
        for link in &mut crown.links {
            link.limbs.reach.iter_mut().for_each(|r| *r *= left);
        }
        let water = Some(Flow {
            level: LEVEL,
            speed: DVec3::ZERO,
        });
        for _ in 0..60 * 30 {
            let around = Around::of(&crown, |_| Bed::flat(0.), |_| water, |_| DVec3::ZERO);
            crown.step(1. / 60., &around, &mut [], &mut []);
        }
        let [low, high] = crown.span();
        [0.1, 0.5, 0.9].map(|s| crown.point(low + (high - low) * s)[0].y - LEVEL)
    };
    let (whole, broken) = (rests(1.), rests(0.1));
    for (whole, broken) in whole.into_iter().zip(broken) {
        // The branches lie in the water as well, so the stem hangs below its surface.
        assert!(
            (-1. ..0.1).contains(&whole) && (whole - broken).abs() < 0.1,
            "{whole} and {broken} m above the water"
        );
    }
}
