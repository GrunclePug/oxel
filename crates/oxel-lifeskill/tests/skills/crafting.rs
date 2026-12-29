use oxel_core::{EntityKey, Registry};
use oxel_inventory::{Catalog, Container, Item, ItemId, Rule, Slot, Stack, TradeError};
use oxel_lifeskill::SkillError;
use oxel_lifeskill::crafting::{self, CraftLog, Crafting, Recipe, craft};
use oxel_lifeskill::recipe::RecipeId;

fn table() -> Catalog<()> {
    let item = |(name, stack, weight): (&str, u64, u64)| Item {
        name: name.to_owned(),
        weight,
        stack: Some(stack),
        kind: (),
    };
    Catalog::new(
        [("ore", 10, 1), ("ingot", 1, 5), ("slag", 10, 0)]
            .map(item)
            .into(),
    )
    .expect("valid crafting items")
}
fn recipe(duration: u64) -> Recipe {
    Recipe {
        id: RecipeId(0),
        inputs: vec![(ItemId(0), 2)],
        outputs: vec![(ItemId(1), 1)],
        station: Some("hearth".into()),
        duration,
    }
}
fn inventory(slots: usize, weight: Option<u64>, count: u64) -> Container<u32> {
    let mut inv = Container::open(slots);
    inv.set_limit(weight);
    inv.put(
        &table(),
        Stack {
            item: ItemId(0),
            count,
            data: Some(42),
        },
    )
    .expect("ingredients fit in the test inventory");
    inv
}
#[test]
fn failures_are_byte_identical_and_events_commit_only_on_success() {
    let mut log = CraftLog::default();
    for (mut inv, station, error) in [
        (
            inventory(1, None, 1),
            Some("hearth"),
            TradeError::Lacks(ItemId(0)).into(),
        ),
        (
            inventory(1, None, 3),
            Some("hearth"),
            TradeError::NoRoom.into(),
        ),
        (
            inventory(2, Some(4), 2),
            Some("hearth"),
            TradeError::NoRoom.into(),
        ),
        (
            inventory(2, None, 2),
            Some("forge"),
            SkillError::WrongStation,
        ),
    ] {
        let before = ron::to_string(&inv).unwrap();
        assert_eq!(
            log.craft(EntityKey(1), &mut inv, &table(), &recipe(0), station),
            Err(error)
        );
        assert_eq!(before, ron::to_string(&inv).unwrap());
        assert!(log.events().is_empty());
    }
    let mut inv = inventory(1, None, 2);
    log.craft(EntityKey(1), &mut inv, &table(), &recipe(0), Some("hearth"))
        .unwrap();
    assert_eq!(inv.count(ItemId(0)), 0);
    assert_eq!(inv.count(ItemId(1)), 1);
    assert_eq!(log.events().len(), 1);
    // A later output failing must roll back an earlier output as well.
    let mut inv = inventory(1, None, 2);
    let before = inv.clone();
    let mut r = recipe(0);
    r.outputs.push((ItemId(2), 1));
    assert_eq!(
        craft(&mut inv, &table(), &r, Some("hearth")),
        Err(TradeError::NoRoom.into())
    );
    assert_eq!(inv, before);
}
#[test]
fn halfway_save_and_load_continue_exactly() {
    let mut registry = Registry::engine();
    crafting::register::<u32>(&mut registry);
    let mut inv = inventory(2, None, 2);
    let mut progress = Crafting::default();
    let mut log = CraftLog::default();
    progress
        .start(&mut inv, &table(), &recipe(4), Some("hearth"))
        .unwrap();
    for _ in 0..2 {
        progress
            .tick(EntityKey(1), &mut inv, &table(), &mut log)
            .unwrap();
    }
    registry.component::<Container<u32>>("Inventory");
    let mut sim = oxel_core::Sim::new(7);
    let (_, key) = sim.spawn((inv.clone(), progress.clone()));
    let kind = oxel_core::SaveKind {
        game: "crafting-test",
        version: 1,
    };
    let mut state = oxel_core::GameState::default();
    state.put("log", &log).unwrap();
    let saved = oxel_core::save::write(kind, &registry, &sim, &[], state).unwrap();
    let restored =
        oxel_core::save::restore(oxel_core::save::read(&saved, kind).unwrap(), &registry).unwrap();
    let entity = restored.sim.entity(key).unwrap();
    let mut loaded_inv =
        Container::clone(&restored.sim.world.get::<&Container<u32>>(entity).unwrap());
    let mut loaded = Crafting::clone(&restored.sim.world.get::<&Crafting<u32>>(entity).unwrap());
    let mut loaded_log: CraftLog = restored.state.get("log").unwrap();
    for _ in 0..2 {
        progress
            .tick(EntityKey(1), &mut inv, &table(), &mut log)
            .unwrap();
        loaded
            .tick(EntityKey(1), &mut loaded_inv, &table(), &mut loaded_log)
            .unwrap();
    }
    assert_eq!(inv.count(ItemId(1)), 1);
    assert_eq!(progress, Crafting::Idle);
    assert_eq!(log.events().len(), 1);
    assert_eq!((inv, progress, log), (loaded_inv, loaded, loaded_log));
}
#[test]
fn cancellation_and_failed_completion_retain_exact_inputs_until_room() {
    for cancel in [false, true] {
        let mut inv = inventory(1, None, 2);
        let original = inv.clone();
        let mut progress = Crafting::default();
        let mut log = CraftLog::default();
        progress
            .start(&mut inv, &table(), &recipe(1), Some("hearth"))
            .unwrap();
        inv.put(&table(), Stack::new(ItemId(2), 10)).unwrap();
        if cancel {
            progress.cancel();
        } else {
            assert_eq!(
                progress.tick(EntityKey(1), &mut inv, &table(), &mut log),
                Err(TradeError::NoRoom.into())
            );
        }
        for _ in 0..3 {
            progress.refund(&mut inv, &table());
            assert_eq!(inv.count(ItemId(0)), 0);
            assert!(
                matches!(&progress, Crafting::Refund(v) if v == &vec![Stack { item: ItemId(0), count: 2, data: Some(42) }])
            );
        }
        // Pending refund also survives serialization.
        progress = ron::from_str(&ron::to_string(&progress).unwrap()).unwrap();
        inv.take(ItemId(2), 10).unwrap();
        progress.refund(&mut inv, &table());
        progress.refund(&mut inv, &table());
        assert_eq!(inv, original);
        assert_eq!(progress, Crafting::Idle);
        assert!(log.events().is_empty());
    }
}
#[test]
fn partial_refund_keeps_metadata_and_only_the_remainder() {
    let mut inv = inventory(1, None, 9);
    let mut state = Crafting::Refund(vec![Stack {
        item: ItemId(0),
        count: 3,
        data: Some(42),
    }]);
    state.refund(&mut inv, &table());
    assert_eq!(inv.count(ItemId(0)), 10);
    assert_eq!(
        state,
        Crafting::Refund(vec![Stack {
            item: ItemId(0),
            count: 2,
            data: Some(42)
        }])
    );
    inv.take(ItemId(0), 2).unwrap();
    state.refund(&mut inv, &table());
    assert_eq!(inv.count(ItemId(0)), 10);
    assert_eq!(state, Crafting::Idle);
}
#[test]
fn a_machine_crafts_into_its_output() {
    let mut machine: Container<u32> = Container::fixed(vec![
        Slot::new(Rule::Only(vec![ItemId(0)]), None),
        Slot::new(Rule::Output, None),
    ]);
    machine.put(&table(), Stack::new(ItemId(0), 5)).unwrap();
    craft(&mut machine, &table(), &recipe(0), Some("hearth")).unwrap();
    assert_eq!(machine.get(1), Some(&Stack::new(ItemId(1), 1)));
    let before = machine.clone();
    assert_eq!(
        craft(&mut machine, &table(), &recipe(0), Some("hearth")),
        Err(TradeError::NoRoom.into())
    );
    assert_eq!(machine, before);
}
