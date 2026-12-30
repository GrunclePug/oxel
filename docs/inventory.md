# Inventory

`oxel-inventory` holds items for anything that needs room for them: a player's pack, a chest, a machine, a shop or a tank. It draws nothing and knows nothing of the world around it, so 2D and 3D games use it the same way. Whatever can fail changes nothing when it does.

The default features are `drops` for drop tables and `visuals` for garments and held models. Without them the crate needs no other Oxel crate. `make example-inventory` runs the [smallest example](../examples/inventory.rs).

## Items

List every item in a `Catalog`. An `ItemId` is an index into it, and `kind` is whatever else the game knows about an item.

```rust
let items = Catalog::new(vec![
    Item { name: "coal".into(), weight: 1, stack: Some(50), kind: Kind::Fuel },
    Item { name: "ore".into(), weight: 3, stack: Some(20), kind: Kind::Raw },
])?
.tagged(|item| item.kind.tags());
```

`Item` reads from RON, so the list can be a data file. Tags are optional. They let a slot take a group of items without naming each of them.

## Containers

`Container::open(n)` has `n` slots for anything. `Container::loose(limit)` holds any number of any item up to a weight. `Container::fixed(slots)` gives each slot its own `Rule` and limit:

| Rule | What goes in |
| --- | --- |
| `Any` | Anything |
| `Only(ids)` | These items |
| `Tag(tag)` | Items with this tag, including those that get it after the save |
| `Output` | Nothing from outside, only what the machine makes with `make` |

Any container can have a weight limit through `set_limit`.

| To | Call |
| --- | --- |
| Put in all or nothing, or as many as fit | `put`, `put_some`, `put_in` for one slot |
| Take out | `take`, `take_out` to get the stacks, `take_from` for one slot |
| Craft or sell in one step | `trade`, or `can_make` and `make` in a machine |
| Move to another container | `move_to`, `move_all`, `swap` for one slot |
| Move within one | `shift`, `arrange` to merge and sort |

A `Stack` may carry `data`, such as wear. Only stacks with equal data merge.

An interface needs `slots` to draw, and `shift` and `swap` for dragging. What it holds at the pointer can be a container of one slot.

### Filters

A slot's rule is what it can take. A filter is another `Rule` on top of it that keeps the slot for less, and the game or its player can change it at any time. A furnace's ore slot takes any ore until the player locks it to copper:

```rust
furnace.set_filter(ORE_SLOT, Some(Rule::Only(vec![copper_ore])));
```

Whatever puts items in goes by the rule and the filter, `make` included. `put` and the like fill stacks that have begun, then empty slots with a filter for the item, then the other empty slots. What was in the slot before stays until something takes it out, and `arrange` leaves slots with a filter alone. `None` removes the filter.

A player who can pick more than one thing needs a `Filter`: items one by one, and whole groups by their tags. `Rule::Filter` keeps a slot for it, and conveyors and machines of your own can ask it directly. While nothing is picked, it lets everything through.

```rust
let mut filter = Filter::tag("ore");
filter.toggle(coal);
assert!(filter.takes(&items, iron_ore) && !filter.takes(&items, iron_bar));
```

`Slot::takes` tells whether an item goes in from outside. `Slot::only` gives the one item a slot is for, if there is just one, so an interface can show a faint picture of it while the slot is empty. Loose goods have no fixed slots, so they have no filters.

## Equipment

`Equipment` is a container whose slots have names. `equip` puts an item from a pack in a slot and returns what was there, and `unequip` takes it off. With `visuals`, an item's `Look` names the garments it puts on and the model it hangs from a bone. `Equipment::garments` and `Equipment::held` collect them for the renderer. See the [demo's outfit](../games/demo/src/outfit.rs).

## Tanks

A `Tank` holds one fluid at a time up to its capacity, with the same rules as a slot. Fluids are items too, counted in a unit of the game's choice. `pour` moves an exact amount to another tank or none, and `pour_some` as much as fits.

## Drop tables

Write tables by item name. This is the whole format:

```ron
{
    "goblin": All([
        Items("coin", 2, 10),           // from 2 to 10 of them
        Chance(0.25, Item("dagger")),   // a quarter of the time
        Times(1, 3, Pick([              // one to three picks by weight
            (5, Nothing),
            (3, Items("arrow", 5, 10)),
            (1, Table("gems")),         // another table
        ])),
    ]),
    "gems": Pick([(9, Item("ruby")), (1, Item("diamond"))]),
}
```

`Tables::new` checks them against the catalog. It reports unknown items and tables, tables that lead back to themselves, empty picks, and bad ranges and chances. `roll` takes a table's name and Oxel's seeded `Rng`, so the same seed gives the same loot. Put the stacks it returns in a chest or drop them on the ground.

## Changes

`ChangeLog::watch` runs an operation on a container, equipment or a tank and notes how many of each item it gained or lost. Follow the log to play sounds, update an interface or count items for a quest, then clear it once a tick. It counts items, so moving them around within a container is no change. Neither is swapping one for another that differs only in its data.

```rust
let picked = log.watch(player, &mut pack, |pack| pack.put_some(&items, found));
```

## Saves

Containers, equipment and tanks serialize with their rules, and slots with their filters. When a game reorders or removes items, call `renumber` on each of them while migrating older saves, with a function from old IDs to new ones. A filter whose items are all gone is dropped.
