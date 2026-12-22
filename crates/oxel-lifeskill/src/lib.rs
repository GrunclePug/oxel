//! Fixed-tick crafting, gathering and fishing with game-defined items.

pub mod build;
pub mod crafting;
#[cfg(feature = "fishing")]
pub mod fishing;
pub mod gather;
pub mod recipe;

/// A failed life skill action or its underlying inventory operation.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SkillError {
    /// The inventory transaction failed.
    #[error(transparent)]
    Inventory(#[from] oxel_inventory::ItemError),
    /// The recipe requires a different station.
    #[error("wrong crafting station")]
    WrongStation,
    /// Crafting is already active or has a pending refund.
    #[error("crafting is busy")]
    CraftBusy,
    /// A recipe is empty, repeats inputs, or produces exactly its inputs.
    #[error("invalid crafting recipe")]
    InvalidRecipe,
    /// Resource yield tuning or its resolved item is invalid.
    #[error("invalid gathering yield")]
    InvalidGather,
    /// The catch table has zero or overflowing total weight.
    #[error("invalid catch weights")]
    InvalidCatchTable,
}
