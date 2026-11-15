use oxel_core::gather::KindId;
use oxel_terrain::{
    Biome, Recipe, WaterKind, World,
    scatter::{Rule, scatter},
};

#[test]
fn stable_dry_slope_limited_and_unique_across_boundaries() {
    let world = World::generate(
        &Recipe::parse(include_str!("../recipes/small.ron")).unwrap(),
        1,
    );
    let rules = [Rule {
        kind: KindId(7),
        min_up: 0.8,
        density: vec![
            (Biome::Grassland, 1.0),
            (Biome::Forest, 1.0),
            (Biome::Steppe, 1.0),
            (Biome::Beach, 1.0),
        ],
    }];
    let coords = [(-3, -3), (-2, -3), (-1, -3), (0, 0), (1, 0), (2, 0), (3, 0)];
    let expected: Vec<_> = coords
        .iter()
        .map(|&(x, z)| scatter(&world, x, z, &rules))
        .collect();
    for ((&(x, z), nodes), again) in coords.iter().zip(&expected).rev().zip(
        coords
            .iter()
            .rev()
            .map(|&(x, z)| scatter(&world, x, z, &rules)),
    ) {
        assert_eq!(*nodes, again);
        for node in nodes {
            assert_eq!(node.key.x.div_euclid(8), i64::from(x));
            assert_eq!(node.key.z.div_euclid(8), i64::from(z));
            assert!(node.pos.x >= f64::from(x) * 64.0 && node.pos.x < (f64::from(x) + 1.0) * 64.0);
            assert!(node.pos.z >= f64::from(z) * 64.0 && node.pos.z < (f64::from(z) + 1.0) * 64.0);
            let p = world.patch(node.pos.x, node.pos.z, 1.0, 2);
            assert_eq!(p.water[0], WaterKind::None);
            assert!(p.normals[0][1] >= 0.8);
        }
    }
    let keys: Vec<_> = expected.iter().flatten().map(|p| p.key).collect();
    assert!(!keys.is_empty());
    assert_eq!(
        keys.len(),
        keys.iter().collect::<std::collections::BTreeSet<_>>().len()
    );
    assert!(
        scatter(
            &world,
            0,
            0,
            &[Rule {
                kind: KindId(0),
                density: vec![],
                min_up: 0.8
            }]
        )
        .is_empty()
    );
}
