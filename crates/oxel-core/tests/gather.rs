use oxel_core::gather::*;
use oxel_core::{Inventory, ItemDef, ItemId, ItemLog, ItemTable, Sim, glam::DVec3};

fn fixture() -> (ResourceNode, oxel_core::EntityKey, ItemTable<()>) {
    let mut sim = Sim::new(1);
    let (_, who) = sim.spawn(());
    let kind = oxel_asset::gather::parse("node.ron", "(yields:[(item:\"berry\",weight:1,min:2,max:4)],range:2.0,duration:3,harvests:1,respawn_hours:2.0)", &["berry"]).unwrap();
    let node = ResourceNode::new(
        NodeKey {
            kind: KindId(0),
            x: -1,
            z: 0,
        },
        DVec3::ZERO,
        kind,
        42,
    );
    let table = ItemTable::new([(
        ItemId(0),
        ItemDef {
            max_stack: 3,
            weight: 1,
            slots: vec![],
            kind: (),
            garments: vec![],
            held: None,
        },
    )])
    .unwrap();
    (node, who, table)
}

#[test]
fn unresolved_yield_reports_gathering_error() {
    let (mut node, who, table) = fixture();
    let mut inv = Inventory::<()>::unbounded(None);
    let mut log = ItemLog::default();
    assert!(node.start(who, DVec3::ZERO, 0.0));
    for _ in 0..2 {
        node.tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| None)
            .unwrap();
    }
    let error = node
        .tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| None)
        .unwrap_err();
    assert_eq!(error, oxel_core::ItemError::InvalidGather);
    assert_eq!(error.to_string(), "invalid gathering yield");
}

#[test]
fn duration_seed_save_depletion_and_streaming() {
    let (mut node, who, table) = fixture();
    let mut inv = Inventory::<()>::unbounded(None);
    let mut log = ItemLog::default();
    assert!(node.start(who, DVec3::ZERO, 10.0));
    node.tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| {
        Some(ItemId(0))
    })
    .unwrap();
    assert_eq!(inv.count(ItemId(0)), 0);
    let mut restored: ResourceNode = ron::from_str(&ron::to_string(&node).unwrap()).unwrap();
    let mut inv2 = inv.clone();
    let mut log2 = log.clone();
    for _ in 0..2 {
        node.tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| {
            Some(ItemId(0))
        })
        .unwrap();
        restored
            .tick(who, DVec3::ZERO, &mut inv2, &table, &mut log2, |_| {
                Some(ItemId(0))
            })
            .unwrap();
    }
    assert_eq!(
        (node.clone(), inv.clone(), log.clone()),
        (restored, inv2, log2)
    );
    assert!((2..=4).contains(&inv.count(ItemId(0))));
    assert_eq!(node.remaining, 0);
    assert_eq!(node.depleted_at, Some(10.0));
    assert!(!node.start(who, DVec3::ZERO, 11.9));
    node.refresh(1.0);
    assert_eq!(node.remaining, 0);
    let mut store = NodeStore::default();
    store.load(node.clone(), 10.0);
    let mut store: NodeStore = ron::from_str(&ron::to_string(&store).unwrap()).unwrap();
    let (fresh, _, _) = fixture();
    assert_eq!(store.load(fresh.clone(), 11.0).remaining, 0);
    assert_eq!(store.load(fresh, 12.0).remaining, 1);
    assert_eq!(store.0[&node.key].counter, 1);
}

#[test]
fn range_cancel_partial_delivery_and_atomic_failure() {
    let (mut node, who, table) = fixture();
    let mut inv = Inventory::<()>::fixed(1, Some(1));
    let mut log = ItemLog::default();
    assert!(!node.start(who, DVec3::X * 3.0, 0.0));
    assert!(node.start(who, DVec3::ZERO, 0.0));
    node.cancel(who);
    node.tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| {
        Some(ItemId(0))
    })
    .unwrap();
    assert!(log.events().is_empty());
    node.start(who, DVec3::ZERO, 0.0);
    node.tick(who, DVec3::X * 3.0, &mut inv, &table, &mut log, |_| {
        Some(ItemId(0))
    })
    .unwrap();
    assert!(node.active.is_none());
    node.start(who, DVec3::ZERO, 0.0);
    for _ in 0..2 {
        node.tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| {
            Some(ItemId(0))
        })
        .unwrap();
    }
    let before = (node.clone(), inv.clone(), log.clone());
    assert!(
        node.tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| Some(
            ItemId(99)
        ))
        .is_err()
    );
    assert_eq!((node.clone(), inv.clone(), log.clone()), before);
    let left = node
        .tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| {
            Some(ItemId(0))
        })
        .unwrap()
        .unwrap();
    assert_eq!(inv.count(ItemId(0)), 1);
    assert!((1..=3).contains(&left.count));
    assert_eq!(log.events().len(), 1);
    assert_eq!(node.remaining, 0);
    node.refresh(2.0);
    node.start(who, DVec3::ZERO, 2.0);
    for _ in 0..2 {
        node.tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| {
            Some(ItemId(0))
        })
        .unwrap();
    }
    let left = node
        .tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| {
            Some(ItemId(0))
        })
        .unwrap()
        .unwrap();
    assert!((2..=4).contains(&left.count));
    assert_eq!(log.events().len(), 1);
}

#[test]
fn registered_component_and_store_save_with_exact_dump() {
    let (mut node, who, table) = fixture();
    let mut inv = Inventory::<()>::unbounded(None);
    let mut log = ItemLog::default();
    node.start(who, DVec3::ZERO, 5.0);
    node.tick(who, DVec3::ZERO, &mut inv, &table, &mut log, |_| {
        Some(ItemId(0))
    })
    .unwrap();
    let mut sim = Sim::new(1);
    sim.spawn((node.clone(),));
    let mut registry = oxel_core::Registry::engine();
    register(&mut registry);
    let mut store = NodeStore::default();
    store.load(node, 5.0);
    let mut state = oxel_core::save::GameState::default();
    state.put("nodes", &store).unwrap();
    let kind = oxel_core::save::SaveKind {
        game: "gather-test",
        version: 1,
    };
    let saved = oxel_core::save::write(kind, &registry, &sim, &[], state).unwrap();
    let restored =
        oxel_core::save::restore(oxel_core::save::read(&saved, kind).unwrap(), &registry).unwrap();
    let mut before = oxel_core::Dump::new(&sim);
    dump(&sim, &mut before).unwrap();
    store.dump(&mut before).unwrap();
    let restored_store: NodeStore = restored.state.get("nodes").unwrap();
    let mut after = oxel_core::Dump::new(&restored.sim);
    dump(&restored.sim, &mut after).unwrap();
    restored_store.dump(&mut after).unwrap();
    assert_eq!(before.finish(), after.finish());
}
