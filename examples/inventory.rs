//! Pick up more apples than two slots can hold. The remainder stays on the ground.
use oxel_inventory::{Inventory, ItemDef, ItemError, ItemId, ItemTable, Stack};

fn main() -> Result<(), ItemError> {
    let apple = ItemId(1);
    let items = ItemTable::new([(apple, ItemDef::new(5, 150, "fruit"))])?;

    let mut bag = Inventory::<()>::fixed(2, None);
    let remainder = bag.add(&items, Stack::new(apple, 12))?;
    println!("In the bag: {} apples", bag.count(apple));
    println!("On the ground: {} apples", remainder.map_or(0, |s| s.count));
    Ok(())
}
