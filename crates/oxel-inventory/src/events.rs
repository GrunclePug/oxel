//! Pick-up and drop events for Oxel simulations.

use oxel_core::{Dump, DumpError, EntityKey, Sim};
use serde::{Deserialize, Serialize};

use crate::{Equipment, Inventory, ItemError, ItemId, ItemTable, Stack};

/// A pick-up or drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemEvent {
    /// `who` picked up `count` of `item`.
    PickedUp {
        /// The entity whose inventory took them.
        who: EntityKey,
        /// The item.
        item: ItemId,
        /// How many went in.
        count: u32,
    },
    /// `who` dropped `count` of `item`.
    Dropped {
        /// The entity whose inventory gave them.
        who: EntityKey,
        /// The item.
        item: ItemId,
        /// How many came out.
        count: u32,
    },
}

/// Pick-up and drop events, in the order they happened, until the game clears them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemLog {
    events: Vec<ItemEvent>,
}

impl ItemLog {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// The events since the last clear.
    pub fn events(&self) -> &[ItemEvent] {
        &self.events
    }

    /// Forgets the events; games call it once a tick, after dumping.
    pub fn clear(&mut self) {
        self.events.clear();
    }

    /// Adds `stack` to `who`'s inventory and records a pick-up of what went in
    /// (none if nothing fit). Returns what didn't fit.
    ///
    /// # Errors
    ///
    /// As [`Inventory::add`].
    pub fn pick_up<K, D: Clone + PartialEq>(
        &mut self,
        table: &ItemTable<K>,
        who: EntityKey,
        inventory: &mut Inventory<D>,
        stack: Stack<D>,
    ) -> Result<Option<Stack<D>>, ItemError> {
        let (item, count) = (stack.item, stack.count);
        let left = inventory.add(table, stack)?;
        let taken = count - left.as_ref().map_or(0, |s| s.count);
        if taken > 0 {
            self.events.push(ItemEvent::PickedUp {
                who,
                item,
                count: taken,
            });
        }
        Ok(left)
    }

    /// Takes `count` items from slot `slot` of `who`'s inventory, records the
    /// drop, and returns the stack for the game to place in the world.
    ///
    /// # Errors
    ///
    /// As [`Inventory::take`].
    pub fn drop_from<D: Clone + PartialEq>(
        &mut self,
        who: EntityKey,
        inventory: &mut Inventory<D>,
        slot: usize,
        count: u32,
    ) -> Result<Stack<D>, ItemError> {
        let stack = inventory.take(slot, count)?;
        self.events.push(ItemEvent::Dropped {
            who,
            item: stack.item,
            count,
        });
        Ok(stack)
    }

    /// Adds every entity's `Inventory<D>` (as "Inventory") and `Equipment<D>`
    /// (as "Equipment"), and this log (as the resource "items"), to a dump.
    ///
    /// # Errors
    ///
    /// Returns [`DumpError::Serialize`] if a value can't be written as RON.
    pub fn dump<D>(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError>
    where
        D: Serialize + Send + Sync + 'static,
    {
        out.resource("items", self)?;
        out.component::<Inventory<D>>(sim, "Inventory")?;
        out.component::<Equipment<D>>(sim, "Equipment")
    }
}
