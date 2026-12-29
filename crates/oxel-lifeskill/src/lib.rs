//! Fixed-tick crafting, gathering and fishing with game-defined items.

pub mod build;
pub mod crafting;
#[cfg(feature = "fishing")]
pub mod fishing;
pub mod gather;
pub mod recipe;

use oxel_core::EntityKey;
use oxel_inventory::{Catalog, ChangeLog, Container, ItemId, Stack, TradeError};

/// A failed life skill action or its underlying inventory operation.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SkillError {
    /// The inventory transaction failed.
    #[error(transparent)]
    Inventory(#[from] TradeError),
    /// The game's catalog has no such item.
    #[error("unknown item {0:?}")]
    UnknownItem(ItemId),
    /// The recipe requires a different station.
    #[error("wrong crafting station")]
    WrongStation,
    /// Crafting is already active or has a pending refund.
    #[error("crafting is busy")]
    CraftBusy,
    /// A recipe is empty, has a count of 0, repeats inputs, or produces exactly
    /// its inputs.
    #[error("invalid crafting recipe")]
    InvalidRecipe,
    /// Resource yield tuning or its resolved item is invalid.
    #[error("invalid gathering yield")]
    InvalidGather,
    /// The catch table has zero or overflowing total weight.
    #[error("invalid catch weights")]
    InvalidCatchTable,
}

/// Puts `count` of `item` in `who`'s inventory, notes what went in and returns
/// the rest, if any.
fn deliver<K, D: Clone + PartialEq>(
    who: EntityKey,
    inventory: &mut Container<D>,
    items: &Catalog<K>,
    log: &mut ChangeLog<EntityKey>,
    item: ItemId,
    count: u64,
) -> Result<Option<Stack<D>>, SkillError> {
    if items.get(item).is_none() {
        return Err(SkillError::UnknownItem(item));
    }
    let put = log.watch(who, inventory, |inventory| {
        inventory.put_some(items, Stack::new(item, count))
    });
    Ok((put < count).then(|| Stack::new(item, count - put)))
}
