//! A scripted run of item operations dumps the same text every time (SPEC 5.18).

use oxel_core::{Dump, Equipment, Inventory, ItemDef, ItemId, ItemLog, ItemTable, Sim, Stack};

const COIN: ItemId = ItemId(1);
const HOOD: ItemId = ItemId(2);
const KNIFE: ItemId = ItemId(3);

fn table() -> ItemTable<u8> {
    let def = |max_stack, weight, slots: &[&str]| ItemDef {
        max_stack,
        weight,
        slots: slots.iter().map(|s| (*s).to_string()).collect(),
        kind: 0,
        garments: Vec::new(),
        held: None,
    };
    ItemTable::new([
        (COIN, def(50, 1, &[])),
        (HOOD, def(1, 100, &["head"])),
        (KNIFE, def(1, 150, &["main hand"])),
    ])
    .expect("valid table")
}

/// Runs the script for `ticks` ticks and returns the dump after each.
fn run(ticks: u64) -> Vec<String> {
    let t = table();
    let mut sim = Sim::new(5);
    let (_, hero) = sim.spawn((
        Inventory::<u16>::fixed(3, Some(400)),
        Equipment::<u16>::new(&["head", "main hand"]),
    ));
    let (_, chest) = sim.spawn((Inventory::<u16>::unbounded(None),));
    let mut log = ItemLog::new();
    let mut dumps = Vec::new();
    for tick in 0..ticks {
        log.clear();
        let he = sim.entity(hero).expect("hero lives");
        let ce = sim.entity(chest).expect("chest lives");
        let get =
            |e| Inventory::clone(&sim.world.get::<&Inventory<u16>>(e).expect("has inventory"));
        let (mut inv, mut box_) = (get(he), get(ce));
        let mut eq =
            Equipment::clone(&sim.world.get::<&Equipment<u16>>(he).expect("has equipment"));
        let (inv, box_) = (&mut inv, &mut box_);
        match tick % 4 {
            0 => {
                let knife = Stack {
                    item: KNIFE,
                    count: 1,
                    data: Some(u16::try_from(tick).expect("short run")),
                };
                let coins = log.pick_up(&t, hero, inv, Stack::new(COIN, 20));
                assert_eq!(coins, Ok(None), "tick {tick}: coins fit");
                let knife = log.pick_up(&t, hero, inv, knife);
                assert_eq!(knife, Ok(None), "tick {tick}: knife fits");
            }
            1 => {
                let moved = inv.move_to(&t, 0, Some(10), box_);
                assert_eq!(moved, Ok(10), "tick {tick}");
            }
            2 => {
                // The newest knife; from the second round on the hand is occupied.
                let at = inv
                    .slots()
                    .iter()
                    .rposition(|s| s.as_ref().is_some_and(|s| s.item == KNIFE))
                    .expect("a knife was picked up");
                assert_eq!(eq.get("main hand").is_some(), tick > 2, "tick {tick}");
                eq.equip(&t, "main hand", inv, at)
                    .expect("knife fits the hand");
            }
            _ => {
                let dropped = log.drop_from(hero, box_, 0, 5);
                assert_eq!(dropped, Ok(Stack::new(COIN, 5)), "tick {tick}");
                inv.sort(&t, |s, _| s.item);
            }
        }
        let (inv, box_) = (inv.clone(), box_.clone());
        *sim.world
            .get::<&mut Inventory<u16>>(he)
            .expect("has inventory") = inv;
        *sim.world
            .get::<&mut Inventory<u16>>(ce)
            .expect("has inventory") = box_;
        *sim.world
            .get::<&mut Equipment<u16>>(he)
            .expect("has equipment") = eq;
        sim.tick.0 += 1;
        let mut dump = Dump::new(&sim);
        log.dump::<u16>(&sim, &mut dump).expect("dumps");
        dumps.push(dump.finish());
    }
    dumps
}

#[test]
fn scripted_items_replay_identically() {
    let a = run(12);
    assert_eq!(a, run(12));
    let last = a.last().expect("ran");
    for want in [
        "\"Inventory\":",
        "\"Equipment\":",
        "\"items\":",
        "main hand",
    ] {
        assert!(last.contains(want), "{want} in\n{last}");
    }
    // Pinned so a behaviour change shows up as a diff.
    let third = &a[2];
    assert!(
        third.contains("(name: \"main hand\", item: Some((item: (3), count: 1, data: Some(0))))"),
        "{third}"
    );
    // Tick 10 swapped knife 8 into the hand; knives 0 and 4 went back to the pack.
    assert!(
        last.contains("(name: \"main hand\", item: Some((item: (3), count: 1, data: Some(8))))"),
        "{last}"
    );
    for knife in [0, 4] {
        let want = format!("Some((item: (3), count: 1, data: Some({knife})))");
        assert!(last.contains(&want), "{want} in\n{last}");
    }
}
