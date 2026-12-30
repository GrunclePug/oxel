//! Whatever holds items: a player's pack, a chest, a machine or a tank.
//!
//! A game lists its items in a [`Catalog`], and everything here goes by that.
//! None of it draws anything or knows where it is in the world.
//!
//! * [`container`]: slots with rules and limits, or loose goods by weight.
//! * [`filter`]: what a player picks, by item and by tag.
//! * [`equipment`]: a container whose slots have names.
//! * [`tank`]: fluids by the amount.
//! * [`changes`]: a log of what was gained and lost.
//! * [`drops`]: tables of random loot, with the `drops` feature.
//! * [`visuals`]: what equipment looks like on a body, with the `visuals`
//!   feature.
//!
//! Without its features the crate needs no other of Oxel's.

use serde::{Deserialize, Serialize};

pub mod changes;
pub mod container;
#[cfg(feature = "drops")]
pub mod drops;
pub mod equipment;
pub mod filter;
pub mod tank;
#[cfg(feature = "visuals")]
pub mod visuals;

pub use changes::{Change, ChangeLog, Goods};
pub use container::{
    Catalog, CatalogError, Container, Item, NoRoom, Rule, Slot, Stack, SwapError, TradeError,
};
#[cfg(feature = "drops")]
pub use drops::{Drops, Tables};
pub use equipment::Equipment;
pub use filter::Filter;
pub use tank::Tank;
#[cfg(feature = "visuals")]
pub use visuals::{Held, Look};

/// An item, by its index in the game's [`Catalog`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ItemId(pub u32);
