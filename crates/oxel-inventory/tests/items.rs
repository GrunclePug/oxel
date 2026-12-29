//! A scripted run of item operations gives the same text every time.

use std::collections::BTreeMap;

use oxel_inventory::drops::Rng;
use oxel_inventory::{
    Catalog, ChangeLog, Container, Drops, Equipment, Item, ItemId, Rule, Slot, Stack, Tables,
};

const COIN: ItemId = ItemId(0);
const KNIFE: ItemId = ItemId(1);

fn catalog() -> Catalog<&'static str> {
    let item = |name: &str, weight, stack, kind| Item {
        name: name.to_owned(),
        weight,
        stack: Some(stack),
        kind,
    };
    let items = vec![
        item("coin", 1, 50, "money"),
        item("knife", 150, 1, "blade"),
        item("gem", 5, 10, "money"),
    ];
    let all = Catalog::new(items).expect("valid items");
    all.tagged(|item| vec![item.kind.to_owned()])
}

/// Runs the script for `ticks` ticks and returns the state after each.
fn run(ticks: u8) -> Vec<String> {
    let all = catalog();
    let drops = r#"{"chest": All([
        Items("coin", 10, 20),
        Chance(0.5, Item("gem")),
    ])}"#;
    let drops: BTreeMap<String, Drops> = ron::from_str(drops).expect("valid drops");
    let tables = Tables::new(&drops, &all).expect("the items exist");
    let mut rng = Rng::new(5);
    let mut chest: Container<u8> = Container::loose(None);
    let mut pack: Container<u8> = Container::open(3);
    pack.set_limit(Some(400));
    let blade = Slot::new(Rule::Tag("blade".to_owned()), Some(1));
    let mut worn: Equipment<u8> = Equipment::new([("hand", blade)]);
    let mut log = ChangeLog::new();
    let mut states = Vec::new();
    for tick in 0..ticks {
        log.clear();
        match tick % 4 {
            0 => {
                let loot = tables.roll("chest", &mut rng).expect("there is a table");
                for stack in loot {
                    log.watch("chest", &mut chest, |chest| chest.put(&all, stack))
                        .expect("loose goods have no limit");
                }
            }
            1 => {
                let knife = Stack {
                    data: Some(tick),
                    ..Stack::new(KNIFE, 1)
                };
                log.watch("pack", &mut pack, |pack| pack.put(&all, knife))
                    .expect("the knife fits");
                log.watch("pack", &mut pack, |pack| {
                    chest.move_to(&all, pack, COIN, 10)
                });
            }
            2 => {
                let knife = |slot: &Slot<u8>| slot.stack.is_some_and(|held| held.item == KNIFE);
                let at = pack.slots().iter().position(knife);
                let at = at.expect("a knife was picked up");
                log.watch("hand", &mut worn, |worn| {
                    worn.equip(&all, "hand", &mut pack, at)
                })
                .expect("a knife goes in the hand");
            }
            _ => {
                // The last knife is of no more use.
                let old = pack.count(KNIFE);
                pack.take(KNIFE, old).expect("it was counted");
                pack.arrange(&all, |stack| stack.item)
                    .expect("it all fitted before");
            }
        }
        let state = (&chest, &pack, &worn, &log);
        states.push(ron::to_string(&state).expect("it is plain data"));
    }
    states
}

#[test]
fn scripted_items_replay_identically() {
    let first = run(12);
    assert_eq!(first, run(12));
    // Pinned so a change in what happens or how it is saved shows up here.
    let want = [
        r#"(slots:[(rule:Any,stack:Some((item:(0),count:13)))],loose:true,limit:None)"#,
        r#"(slots:[(rule:Any,stack:Some((item:(0),count:20))),(rule:Any,stack:Some((item:(1),count:1,data:Some(5)))),(rule:Any)],loose:false,limit:Some(400))"#,
        r#"(names:["hand"],container:(slots:[(rule:Tag("blade"),most:Some(1),stack:Some((item:(1),count:1,data:Some(1))))],loose:false,limit:None))"#,
        r#"(changes:[(who:"pack",item:(1),before:0,after:1),(who:"pack",item:(0),before:10,after:20)])"#,
    ];
    assert_eq!(first[5], format!("({})", want.join(",")));
}
