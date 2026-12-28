#[test]
fn typed_terrain_placements_keep_their_identity_in_the_node_store() {
    use oxel_demo::assets;
    use oxel_landscape::{
        Biome, Recipe, World,
        scatter::{Rule, scatter},
    };
    use oxel_lifeskill::gather::{NodeStore, ResourceNode};

    let world = World::generate(
        &Recipe::parse(include_str!(
            "../../../../crates/oxel-landscape/recipes/small.ron"
        ))
        .unwrap(),
        1,
    );
    let kind = assets::gather::HERB;
    let rule = Rule {
        kind,
        density: vec![
            (Biome::Grassland, 1.0),
            (Biome::Forest, 1.0),
            (Biome::Steppe, 1.0),
            (Biome::Beach, 1.0),
        ],
        min_up: 0.8,
    };
    let place = || {
        let p = scatter(&world, 0, 0, std::slice::from_ref(&rule))
            .into_iter()
            .next()
            .unwrap();
        let tuning = &assets::gather_kinds()[usize::try_from(p.key.kind.0).unwrap()].1;
        ResourceNode::new(p.key, p.pos, tuning.clone(), p.seed)
    };
    let mut nodes = NodeStore::default();
    nodes.load(place(), 0.0).counter = 1;
    let mut restored: NodeStore = ron::from_str(&ron::to_string(&nodes).unwrap()).unwrap();
    let node = restored.load(place(), 1.0);
    assert_eq!(node.key.kind, kind);
    assert_eq!(node.counter, 1);
    assert_eq!(restored.0.len(), 1);
}
