//! Pick up more apples than two slots can hold. The remainder stays on the ground.
use oxel_inventory::{Catalog, CatalogError, Container, Item, ItemId, Stack};

fn main() -> Result<(), CatalogError> {
    let items = Catalog::new(vec![Item {
        name: "apple".to_owned(),
        weight: 150,
        stack: Some(5),
        kind: "fruit",
    }])?;
    let apple = ItemId(0);

    let mut bag: Container = Container::open(2);
    let found = Stack::new(apple, 12);
    let picked = bag.put_some(&items, found);
    println!("In the bag: {} apples", bag.count(apple));
    println!("On the ground: {} apples", found.count - picked);
    Ok(())
}
