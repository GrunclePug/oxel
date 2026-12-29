//! Items, inventories and equipment.
//!
//! The game defines its items in an [`ItemTable`]; the engine never names one.
//! An [`Inventory`] holds ordered slots of [`Stack`]s, an [`Equipment`] holds
//! named slots with accept rules from the table. Disable default features for
//! a standalone inventory. `events` adds pick-up and drop logs for simulation
//! dumps. `visuals` adds garments and models attached to bones.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub mod container;
#[cfg(feature = "drops")]
pub mod drops;
#[cfg(feature = "events")]
mod events;
#[cfg(feature = "events")]
pub use events::{ItemEvent, ItemLog};
pub mod tank;
#[cfg(feature = "visuals")]
use oxel_core::glam;

/// A game-defined item identifier.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ItemId(pub u32);

/// One item's rules, from the game's data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ItemDef<K> {
    /// The most items one stack holds, at least 1.
    pub max_stack: u32,
    /// Weight of one item, in the game's unit (grams, say). 0 is weightless.
    pub weight: u32,
    /// Names of the equipment slots that accept this item.
    pub slots: Vec<String>,
    /// A game-defined kind the game can match or sort on.
    pub kind: K,
    #[cfg(feature = "visuals")]
    /// The body garments it puts on while equipped, by name:
    /// see [`Equipment::garments`].
    #[serde(default)]
    pub garments: Vec<String>,
    #[cfg(feature = "visuals")]
    /// The model drawn at a bone while it is equipped (a weapon, tool or
    /// torch in a hand): see [`Equipment::held`].
    #[serde(default)]
    pub held: Option<Held>,
}

impl<K> ItemDef<K> {
    /// An item with no equipment slots or visuals. The table checks its stack limit.
    pub fn new(max_stack: u32, weight: u32, kind: K) -> Self {
        Self {
            max_stack,
            weight,
            kind,
            slots: Vec::new(),
            #[cfg(feature = "visuals")]
            garments: Vec::new(),
            #[cfg(feature = "visuals")]
            held: None,
        }
    }
}

#[cfg(feature = "visuals")]
/// A model an equipped item hangs on its wearer's body, at one of the body's
/// bones: the game draws it as an [`oxel_core::Attached`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Held {
    /// The model.
    pub model: oxel_asset::ModelId,
    /// The bone it hangs from, such as `hand_r`.
    pub bone: String,
    /// Its position in the bone's frame, in metres.
    pub pos: glam::DVec3,
    /// Its orientation in the bone's frame.
    pub rot: glam::DQuat,
}

/// Errors from item operations. A failed operation changes nothing.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ItemError {
    /// The table has no item with this ID.
    #[error("unknown item {0:?}")]
    UnknownItem(ItemId),
    /// The table already has an item with this ID.
    #[error("item {0:?} defined twice")]
    DuplicateItem(ItemId),
    /// An item's `max_stack` is 0.
    #[error("item {0:?} has a max stack of 0")]
    ZeroStack(ItemId),
    /// An operation was asked to handle no items.
    #[error("count is 0")]
    ZeroCount,
    /// Fewer items are present than asked for.
    #[error("{item:?}: have {have}, want {want}")]
    NotEnough {
        /// The item.
        item: ItemId,
        /// How many there are.
        have: u32,
        /// How many were asked for.
        want: u32,
    },
    /// The inventory has no slot with this index.
    #[error("no slot {0}")]
    BadSlot(usize),
    /// The inventory slot is empty.
    #[error("slot {0} is empty")]
    EmptySlot(usize),
    /// The equipment has no slot with this name.
    #[error("no equipment slot {0:?}")]
    UnknownSlot(String),
    /// The equipment slot is empty.
    #[error("equipment slot {0:?} is empty")]
    NothingEquipped(String),
    /// The item doesn't fit the equipment slot.
    #[error("{item:?} doesn't fit {slot:?}")]
    NotAccepted {
        /// The item.
        item: ItemId,
        /// The slot's name.
        slot: String,
    },
    /// The items don't all fit in the inventory (slots or weight).
    #[error("no room")]
    NoRoom,
}

/// The game's item definitions, keyed by ID.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemTable<K> {
    defs: BTreeMap<ItemId, ItemDef<K>>,
}

impl<K> ItemTable<K> {
    /// Builds a table from `(id, def)` pairs.
    ///
    /// # Errors
    ///
    /// [`ItemError::DuplicateItem`] for an ID given twice, [`ItemError::ZeroStack`]
    /// for a `max_stack` of 0.
    pub fn new(defs: impl IntoIterator<Item = (ItemId, ItemDef<K>)>) -> Result<Self, ItemError> {
        let mut out = BTreeMap::new();
        for (id, def) in defs {
            if def.max_stack == 0 {
                return Err(ItemError::ZeroStack(id));
            }
            if out.insert(id, def).is_some() {
                return Err(ItemError::DuplicateItem(id));
            }
        }
        Ok(Self { defs: out })
    }

    /// The definition of `id`.
    ///
    /// # Errors
    ///
    /// [`ItemError::UnknownItem`] if the table doesn't have it.
    pub fn get(&self, id: ItemId) -> Result<&ItemDef<K>, ItemError> {
        self.defs.get(&id).ok_or(ItemError::UnknownItem(id))
    }
}

/// A stack of one item, with optional per-stack data the game defines
/// (durability, a unique ID). Stacks merge only when their data are equal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stack<D> {
    /// The item.
    pub item: ItemId,
    /// How many, at least 1 in a slot.
    pub count: u32,
    /// Per-stack state, if the item needs any.
    pub data: Option<D>,
}

impl<D> Stack<D> {
    /// A stack of `count` items with no data.
    pub fn new(item: ItemId, count: u32) -> Self {
        Self {
            item,
            count,
            data: None,
        }
    }
}

impl<D: PartialEq> Stack<D> {
    fn matches(&self, other: &Stack<D>) -> bool {
        self.item == other.item && self.data == other.data
    }
}

/// Ordered slots of stacks, a fixed number or unbounded, with an optional weight limit.
///
/// A fixed inventory keeps empty slots in place; an unbounded one has no empty slots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inventory<D> {
    slots: Vec<Option<Stack<D>>>,
    fixed: bool,
    max_weight: Option<u64>,
}

impl<D: Clone + PartialEq> Inventory<D> {
    /// An inventory of `slots` empty slots.
    pub fn fixed(slots: usize, max_weight: Option<u64>) -> Self {
        Self {
            slots: vec![None; slots],
            fixed: true,
            max_weight,
        }
    }

    /// An inventory with as many slots as it needs.
    pub fn unbounded(max_weight: Option<u64>) -> Self {
        Self {
            slots: Vec::new(),
            fixed: false,
            max_weight,
        }
    }

    /// The slots in order.
    pub fn slots(&self) -> &[Option<Stack<D>>] {
        &self.slots
    }

    /// The stack in slot `slot`, if any.
    pub fn get(&self, slot: usize) -> Option<&Stack<D>> {
        self.slots.get(slot).and_then(Option::as_ref)
    }

    /// The weight limit, if any.
    pub fn max_weight(&self) -> Option<u64> {
        self.max_weight
    }

    /// How many of `item` the inventory holds, over all stacks. An unbounded
    /// inventory can hold more than `u32::MAX`; the count then saturates at
    /// `u32::MAX`, meaning "at least that many".
    pub fn count(&self, item: ItemId) -> u32 {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.item == item)
            .fold(0u32, |n, s| n.saturating_add(s.count))
    }

    /// Total weight of the items held. Items the table lacks weigh nothing.
    pub fn weight<K>(&self, table: &ItemTable<K>) -> u64 {
        self.slots
            .iter()
            .flatten()
            .map(|s| u64::from(s.count) * table.get(s.item).map_or(0, |d| u64::from(d.weight)))
            .sum()
    }

    /// Adds a stack: it merges into matching stacks in slot order, then fills
    /// empty slots in order (and new ones, if unbounded), within the weight limit.
    /// Returns what didn't fit, if anything.
    ///
    /// # Errors
    ///
    /// [`ItemError::UnknownItem`] or [`ItemError::ZeroCount`]; nothing changes.
    pub fn add<K>(
        &mut self,
        table: &ItemTable<K>,
        stack: Stack<D>,
    ) -> Result<Option<Stack<D>>, ItemError> {
        let def = table.get(stack.item)?;
        if stack.count == 0 {
            return Err(ItemError::ZeroCount);
        }
        let allowed = match self.max_weight {
            Some(max) if def.weight > 0 => {
                let free = max.saturating_sub(self.weight(table));
                let fits = free / u64::from(def.weight);
                u32::try_from(fits).map_or(stack.count, |f| f.min(stack.count))
            }
            _ => stack.count,
        };
        let mut room = allowed;
        for s in self.slots.iter_mut().flatten() {
            if room == 0 {
                break;
            }
            if s.matches(&stack) {
                let put = (def.max_stack.saturating_sub(s.count)).min(room);
                s.count += put;
                room -= put;
            }
        }
        for slot in self.slots.iter_mut() {
            if room == 0 {
                break;
            }
            if slot.is_none() {
                let put = def.max_stack.min(room);
                *slot = Some(Stack {
                    item: stack.item,
                    count: put,
                    data: stack.data.clone(),
                });
                room -= put;
            }
        }
        while !self.fixed && room > 0 {
            let put = def.max_stack.min(room);
            self.slots.push(Some(Stack {
                item: stack.item,
                count: put,
                data: stack.data.clone(),
            }));
            room -= put;
        }
        let left = stack.count - (allowed - room);
        Ok((left > 0).then_some(Stack {
            count: left,
            ..stack
        }))
    }

    /// Removes `count` of `item`, from the first stacks onward, and returns the
    /// removed pieces in slot order.
    ///
    /// # Errors
    ///
    /// [`ItemError::ZeroCount`], or [`ItemError::NotEnough`] if fewer are held; nothing changes.
    pub fn remove(&mut self, item: ItemId, count: u32) -> Result<Vec<Stack<D>>, ItemError> {
        if count == 0 {
            return Err(ItemError::ZeroCount);
        }
        let have = self.count(item);
        if have < count {
            return Err(ItemError::NotEnough {
                item,
                have,
                want: count,
            });
        }
        let mut left = count;
        let mut out = Vec::new();
        for slot in self.slots.iter_mut() {
            if left == 0 {
                break;
            }
            if let Some(s) = slot
                && s.item == item
            {
                let take = s.count.min(left);
                s.count -= take;
                left -= take;
                out.push(Stack {
                    item,
                    count: take,
                    data: s.data.clone(),
                });
                if s.count == 0 {
                    *slot = None;
                }
            }
        }
        self.compact();
        Ok(out)
    }

    /// Takes `count` items out of slot `slot`.
    ///
    /// # Errors
    ///
    /// [`ItemError::BadSlot`], [`ItemError::EmptySlot`], [`ItemError::ZeroCount`]
    /// or [`ItemError::NotEnough`]; nothing changes.
    pub fn take(&mut self, slot: usize, count: u32) -> Result<Stack<D>, ItemError> {
        let out = self.take_raw(slot, count)?;
        self.compact();
        Ok(out)
    }

    /// Moves `count` items (all, if `None`) from slot `slot` to `to`. What
    /// doesn't fit stays in the slot. Returns how many moved.
    ///
    /// # Errors
    ///
    /// As [`Inventory::take`]; nothing changes.
    pub fn move_to<K>(
        &mut self,
        table: &ItemTable<K>,
        slot: usize,
        count: Option<u32>,
        to: &mut Inventory<D>,
    ) -> Result<u32, ItemError> {
        let count = match count {
            Some(c) => c,
            None => self.get(slot).map_or(0, |s| s.count),
        };
        if let Some(s) = self.get(slot) {
            table.get(s.item)?;
        }
        let taken = self.take_raw(slot, count)?;
        let left = to.add(table, taken)?;
        let back = left.as_ref().map_or(0, |s| s.count);
        if let Some(left) = left {
            match &mut self.slots[slot] {
                Some(s) => s.count += left.count,
                empty => *empty = Some(left),
            }
        }
        self.compact();
        Ok(count - back)
    }

    /// Moves slot `from` onto slot `to` in this inventory: into an empty slot,
    /// merging into a matching stack with room (the rest stays in `from`), or
    /// swapping the two stacks (a different item, or a matching stack that is full).
    ///
    /// # Errors
    ///
    /// [`ItemError::BadSlot`], [`ItemError::EmptySlot`] or [`ItemError::UnknownItem`].
    pub fn move_within<K>(
        &mut self,
        table: &ItemTable<K>,
        from: usize,
        to: usize,
    ) -> Result<(), ItemError> {
        if to >= self.slots.len() {
            return Err(ItemError::BadSlot(to));
        }
        let src = self.slot(from)?.clone();
        let def = table.get(src.item)?;
        if from == to {
            return Ok(());
        }
        match &self.slots[to] {
            Some(dst) if dst.matches(&src) && dst.count < def.max_stack => {
                let put = def.max_stack.saturating_sub(dst.count).min(src.count);
                if let Some(d) = &mut self.slots[to] {
                    d.count += put;
                }
                self.take_raw(from, put)?;
            }
            _ => self.slots.swap(from, to),
        }
        self.compact();
        Ok(())
    }

    /// Splits `count` items off slot `slot` into the first empty slot (a new
    /// one, if unbounded) and returns that slot's index.
    ///
    /// # Errors
    ///
    /// [`ItemError::ZeroCount`], [`ItemError::NotEnough`] unless `count` is
    /// less than the stack, [`ItemError::NoRoom`] with no empty slot.
    pub fn split(&mut self, slot: usize, count: u32) -> Result<usize, ItemError> {
        let s = self.slot(slot)?;
        if count == 0 {
            return Err(ItemError::ZeroCount);
        }
        if count >= s.count {
            return Err(ItemError::NotEnough {
                item: s.item,
                have: s.count.saturating_sub(1),
                want: count,
            });
        }
        let to = match self.slots.iter().position(Option::is_none) {
            Some(i) => i,
            None if !self.fixed => {
                self.slots.push(None);
                self.slots.len() - 1
            }
            None => return Err(ItemError::NoRoom),
        };
        let piece = self.take_raw(slot, count)?;
        self.slots[to] = Some(piece);
        Ok(to)
    }

    /// Sorts the stacks by `key`, stably: equal keys keep their order. A fixed
    /// inventory's empty slots go last. Stacks don't merge.
    pub fn sort<K, T: Ord>(
        &mut self,
        table: &ItemTable<K>,
        mut key: impl FnMut(&Stack<D>, Option<&ItemDef<K>>) -> T,
    ) {
        let len = self.slots.len();
        let mut stacks: Vec<Stack<D>> = self.slots.drain(..).flatten().collect();
        stacks.sort_by_cached_key(|s| key(s, table.get(s.item).ok()));
        self.slots = stacks.into_iter().map(Some).collect();
        if self.fixed {
            self.slots.resize(len, None);
        }
    }

    /// Compacts matching stacks up to each item's `max_stack`, removes empty
    /// gaps, and sorts stably by `key` (putting fuller stacks of identical items
    /// before partial remainders). A fixed inventory preserves its slot count and
    /// returns any overflow stacks instead of silently dropping them.
    pub fn arrange<K, T: Ord>(
        &mut self,
        table: &ItemTable<K>,
        mut key: impl FnMut(&Stack<D>, Option<&ItemDef<K>>) -> T,
    ) -> Vec<Stack<D>> {
        let len = self.slots.len();
        let mut merged: Vec<Stack<D>> = Vec::new();
        for mut incoming in self.slots.drain(..).flatten() {
            let max_stack = table
                .get(incoming.item)
                .map_or(u32::MAX, |d| d.max_stack)
                .max(1);
            for dst in &mut merged {
                if incoming.count == 0 {
                    break;
                }
                if dst.matches(&incoming) && dst.count < max_stack {
                    let put = (max_stack - dst.count).min(incoming.count);
                    dst.count += put;
                    incoming.count -= put;
                }
            }
            while incoming.count > 0 {
                let put = incoming.count.min(max_stack);
                merged.push(Stack {
                    item: incoming.item,
                    count: put,
                    data: incoming.data.clone(),
                });
                incoming.count -= put;
            }
        }
        merged.sort_by_cached_key(|s| (key(s, table.get(s.item).ok()), std::cmp::Reverse(s.count)));
        let overflow = if self.fixed && merged.len() > len {
            merged.split_off(len)
        } else {
            Vec::new()
        };
        self.slots = merged.into_iter().map(Some).collect();
        if self.fixed {
            self.slots.resize(len, None);
        }
        overflow
    }

    fn slot(&self, slot: usize) -> Result<&Stack<D>, ItemError> {
        match self.slots.get(slot) {
            None => Err(ItemError::BadSlot(slot)),
            Some(None) => Err(ItemError::EmptySlot(slot)),
            Some(Some(s)) => Ok(s),
        }
    }

    /// Takes from a slot, leaving `None` behind when it empties (no compaction).
    fn take_raw(&mut self, slot: usize, count: u32) -> Result<Stack<D>, ItemError> {
        let s = self.slot(slot)?;
        if count == 0 {
            return Err(ItemError::ZeroCount);
        }
        if count > s.count {
            return Err(ItemError::NotEnough {
                item: s.item,
                have: s.count,
                want: count,
            });
        }
        let cell = &mut self.slots[slot];
        let s = cell.as_mut().expect("slot checked non-empty above");
        s.count -= count;
        let out = Stack {
            item: s.item,
            count,
            data: s.data.clone(),
        };
        if s.count == 0 {
            *cell = None;
        }
        Ok(out)
    }

    fn compact(&mut self) {
        if !self.fixed {
            self.slots.retain(Option::is_some);
        }
    }
}

/// One named equipment slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EquipSlot<D> {
    /// The slot's name, as the game declared it.
    pub name: String,
    /// The item equipped there, one at a time.
    pub item: Option<Stack<D>>,
}

/// Named equipment slots in the order the game declared them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Equipment<D> {
    slots: Vec<EquipSlot<D>>,
}

impl<D: Clone + PartialEq> Equipment<D> {
    /// Empty slots with these names, in this order.
    pub fn new(names: &[&str]) -> Self {
        Self {
            slots: names
                .iter()
                .map(|n| EquipSlot {
                    name: (*n).to_string(),
                    item: None,
                })
                .collect(),
        }
    }

    /// The slots in declared order.
    pub fn slots(&self) -> &[EquipSlot<D>] {
        &self.slots
    }

    /// What is equipped in `slot`.
    pub fn get(&self, slot: &str) -> Option<&Stack<D>> {
        self.slots
            .iter()
            .find(|s| s.name == slot)
            .and_then(|s| s.item.as_ref())
    }

    /// Equips one item from inventory slot `from` into `slot`. An item already
    /// there goes back to the inventory: into the slot it came from when that
    /// emptied, otherwise added as usual. Atomic: on error nothing changes.
    ///
    /// # Errors
    ///
    /// [`ItemError::UnknownSlot`], [`ItemError::BadSlot`], [`ItemError::EmptySlot`],
    /// [`ItemError::UnknownItem`], [`ItemError::NotAccepted`] if the item's
    /// definition doesn't list `slot`, [`ItemError::NoRoom`] if the swapped-out
    /// item doesn't fit back.
    pub fn equip<K>(
        &mut self,
        table: &ItemTable<K>,
        slot: &str,
        inventory: &mut Inventory<D>,
        from: usize,
    ) -> Result<(), ItemError> {
        let index = self.index(slot)?;
        let item = inventory.slot(from)?.item;
        if !table.get(item)?.slots.iter().any(|s| s == slot) {
            return Err(ItemError::NotAccepted {
                item,
                slot: slot.to_string(),
            });
        }
        let mut next = inventory.clone();
        let one = next.take_raw(from, 1)?;
        if let Some(old) = self.slots[index].item.clone() {
            let def = table.get(old.item)?;
            let weight = next.weight(table) + u64::from(old.count) * u64::from(def.weight);
            let light = next.max_weight.is_none_or(|max| weight <= max);
            if next.slots[from].is_none() && light && old.count <= def.max_stack {
                next.slots[from] = Some(old);
            } else if next.add(table, old)?.is_some() {
                return Err(ItemError::NoRoom);
            }
        }
        next.compact();
        *inventory = next;
        self.slots[index].item = Some(one);
        Ok(())
    }

    /// Moves what is in `slot` into the inventory. Atomic: on error nothing changes.
    ///
    /// # Errors
    ///
    /// [`ItemError::UnknownSlot`], [`ItemError::NothingEquipped`], or
    /// [`ItemError::NoRoom`] if it doesn't fit.
    pub fn unequip<K>(
        &mut self,
        table: &ItemTable<K>,
        slot: &str,
        inventory: &mut Inventory<D>,
    ) -> Result<(), ItemError> {
        let index = self.index(slot)?;
        let Some(old) = self.slots[index].item.clone() else {
            return Err(ItemError::NothingEquipped(slot.to_string()));
        };
        let mut next = inventory.clone();
        if next.add(table, old)?.is_some() {
            return Err(ItemError::NoRoom);
        }
        *inventory = next;
        self.slots[index].item = None;
        Ok(())
    }

    #[cfg(feature = "visuals")]
    /// The garments the equipped items put on, as a set over `body_garments`
    /// (a body's garment list, [`oxel_core::Garments`]' bit order), slots in
    /// declared order. A garment the body doesn't have is skipped: it can't
    /// be drawn. Items the table doesn't know put nothing on.
    pub fn garments<K>(
        &self,
        table: &ItemTable<K>,
        body_garments: &[String],
    ) -> oxel_core::Garments {
        let mut out = oxel_core::Garments::NONE;
        for stack in self.slots.iter().filter_map(|s| s.item.as_ref()) {
            let Ok(def) = table.get(stack.item) else {
                continue;
            };
            for name in &def.garments {
                if let Some(g) = body_garments.iter().position(|b| b == name) {
                    out = out.with(g);
                }
            }
        }
        out
    }

    #[cfg(feature = "visuals")]
    /// The models the equipped items hang on the body, with the slot each
    /// is in, slots in declared order.
    pub fn held<'a, K>(&'a self, table: &'a ItemTable<K>) -> Vec<(&'a str, &'a Held)> {
        self.slots
            .iter()
            .filter_map(|s| {
                let def = table.get(s.item.as_ref()?.item).ok()?;
                Some((s.name.as_str(), def.held.as_ref()?))
            })
            .collect()
    }

    fn index(&self, slot: &str) -> Result<usize, ItemError> {
        self.slots
            .iter()
            .position(|s| s.name == slot)
            .ok_or_else(|| ItemError::UnknownSlot(slot.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARROW: ItemId = ItemId(1);
    const STONE: ItemId = ItemId(2);
    const HELM: ItemId = ItemId(3);
    const SWORD: ItemId = ItemId(4);
    const FEATHER: ItemId = ItemId(5);
    const AXE: ItemId = ItemId(6);
    const JAVELIN: ItemId = ItemId(7);

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Kind {
        Ammo,
        Material,
        Armour,
        Weapon,
    }

    fn def(max_stack: u32, weight: u32, slots: &[&str], kind: Kind) -> ItemDef<Kind> {
        ItemDef {
            slots: slots.iter().map(|s| (*s).to_string()).collect(),
            ..ItemDef::new(max_stack, weight, kind)
        }
    }

    fn table() -> ItemTable<Kind> {
        ItemTable::new([
            (ARROW, def(20, 1, &[], Kind::Ammo)),
            (STONE, def(10, 50, &[], Kind::Material)),
            (HELM, def(1, 200, &["head"], Kind::Armour)),
            (SWORD, def(1, 300, &["main hand", "off hand"], Kind::Weapon)),
            (FEATHER, def(50, 0, &[], Kind::Material)),
            (AXE, def(1, 500, &["main hand"], Kind::Weapon)),
        ])
        .expect("valid table")
    }

    type Inv = Inventory<u32>;

    fn st(item: ItemId, count: u32) -> Stack<u32> {
        Stack::new(item, count)
    }

    fn counts(inv: &Inv) -> Vec<Option<(u32, u32)>> {
        inv.slots()
            .iter()
            .map(|s| s.as_ref().map(|s| (s.item.0, s.count)))
            .collect()
    }

    #[cfg(feature = "visuals")]
    #[test]
    fn equipment_names_its_garments_and_held_models() {
        let mut helm = def(1, 200, &["head"], Kind::Armour);
        helm.garments = vec!["hood".into(), "cape".into(), "missing".into()];
        let mut sword = def(1, 300, &["main hand"], Kind::Weapon);
        let grip = Held {
            model: oxel_asset::ModelId(7),
            bone: "hand_r".into(),
            pos: glam::DVec3::new(0.0, 0.1, 0.0),
            rot: glam::DQuat::IDENTITY,
        };
        sword.held = Some(grip.clone());
        let t = ItemTable::new([(HELM, helm), (SWORD, sword)]).expect("valid table");
        let body = ["boots".to_string(), "cape".into(), "hood".into()];
        let mut eq: Equipment<u32> = Equipment::new(&["head", "main hand"]);
        let mut inv = Inv::fixed(4, None);
        assert_eq!(eq.garments(&t, &body), oxel_core::Garments::NONE);
        assert!(eq.held(&t).is_empty());
        inv.add(&t, st(HELM, 1)).expect("fits");
        inv.add(&t, st(SWORD, 1)).expect("fits");
        eq.equip(&t, "head", &mut inv, 0).expect("helm fits head");
        // cape is garment 1, hood garment 2; "missing" isn't on the body.
        assert_eq!(eq.garments(&t, &body), oxel_core::Garments(0b110));
        eq.equip(&t, "main hand", &mut inv, 1)
            .expect("sword fits the hand");
        assert_eq!(eq.held(&t), vec![("main hand", &grip)]);
        eq.unequip(&t, "head", &mut inv).expect("room");
        assert_eq!(eq.garments(&t, &body), oxel_core::Garments::NONE);
        eq.unequip(&t, "main hand", &mut inv).expect("room");
        assert!(eq.held(&t).is_empty());
    }

    #[cfg(feature = "visuals")]
    #[test]
    fn garment_sets_ignore_bits_past_64() {
        let g = oxel_core::Garments::NONE.with(0).with(63).with(64);
        assert_eq!(g, oxel_core::Garments(1 | 1 << 63));
        assert!(g.contains(63) && !g.contains(1) && !g.contains(64));
    }

    #[test]
    fn table_rejects_bad_definitions() {
        let dup = ItemTable::new([
            (ARROW, def(1, 0, &[], Kind::Ammo)),
            (ARROW, def(1, 0, &[], Kind::Ammo)),
        ]);
        assert_eq!(dup, Err(ItemError::DuplicateItem(ARROW)));
        let zero = ItemTable::new([(STONE, def(0, 0, &[], Kind::Ammo))]);
        assert_eq!(zero, Err(ItemError::ZeroStack(STONE)));
        assert_eq!(
            table().get(ItemId(99)),
            Err(ItemError::UnknownItem(ItemId(99)))
        );
    }

    #[test]
    fn add_fills_what_fits_and_returns_the_rest() {
        struct Case {
            name: &'static str,
            inv: Inv,
            before: Vec<Stack<u32>>,
            add: Stack<u32>,
            slots: Vec<Option<(u32, u32)>>,
            left: Option<u32>,
        }
        let cases = [
            Case {
                name: "beyond stack size spills into the next slot",
                inv: Inv::fixed(3, None),
                before: vec![st(ARROW, 15)],
                add: st(ARROW, 12),
                slots: vec![Some((1, 20)), Some((1, 7)), None],
                left: None,
            },
            Case {
                name: "beyond the slot count returns the rest",
                inv: Inv::fixed(2, None),
                before: vec![st(STONE, 4)],
                add: st(ARROW, 30),
                slots: vec![Some((2, 4)), Some((1, 20))],
                left: Some(10),
            },
            Case {
                name: "beyond the weight limit returns the rest",
                inv: Inv::fixed(4, Some(320)),
                before: vec![st(ARROW, 20)],
                add: st(STONE, 9),
                slots: vec![Some((1, 20)), Some((2, 6)), None, None],
                left: Some(3),
            },
            Case {
                name: "weightless items ignore the weight limit",
                inv: Inv::fixed(2, Some(0)),
                before: vec![],
                add: st(FEATHER, 60),
                slots: vec![Some((5, 50)), Some((5, 10))],
                left: None,
            },
            Case {
                name: "nothing fits when full",
                inv: Inv::fixed(1, None),
                before: vec![st(HELM, 1)],
                add: st(HELM, 1),
                slots: vec![Some((3, 1))],
                left: Some(1),
            },
            Case {
                name: "unbounded grows by whole stacks",
                inv: Inv::unbounded(None),
                before: vec![st(ARROW, 5)],
                add: st(ARROW, 40),
                slots: vec![Some((1, 20)), Some((1, 20)), Some((1, 5))],
                left: None,
            },
            Case {
                name: "unbounded still obeys the weight limit",
                inv: Inv::unbounded(Some(500)),
                before: vec![],
                add: st(HELM, 4),
                slots: vec![Some((3, 1)), Some((3, 1))],
                left: Some(2),
            },
        ];
        let t = table();
        for case in cases {
            let mut inv = case.inv;
            for s in case.before {
                assert_eq!(inv.add(&t, s), Ok(None), "{}", case.name);
            }
            let left = inv.add(&t, case.add).expect(case.name);
            assert_eq!(counts(&inv), case.slots, "{}", case.name);
            assert_eq!(left.map(|s| s.count), case.left, "{}", case.name);
        }
    }

    #[test]
    fn data_keeps_stacks_apart() {
        let t = table();
        let mut inv = Inv::fixed(3, None);
        let worn = Stack {
            item: ARROW,
            count: 2,
            data: Some(7),
        };
        assert_eq!(inv.add(&t, st(ARROW, 3)), Ok(None));
        assert_eq!(inv.add(&t, worn.clone()), Ok(None));
        assert_eq!(inv.add(&t, worn), Ok(None));
        assert_eq!(counts(&inv), vec![Some((1, 3)), Some((1, 4)), None]);
        assert_eq!(inv.get(1).and_then(|s| s.data), Some(7));
    }

    #[test]
    fn add_rejects_bad_input_unchanged() {
        let t = table();
        let mut inv = Inv::fixed(2, None);
        assert_eq!(
            inv.add(&t, st(ItemId(99), 1)),
            Err(ItemError::UnknownItem(ItemId(99)))
        );
        assert_eq!(inv.add(&t, st(ARROW, 0)), Err(ItemError::ZeroCount));
        assert_eq!(counts(&inv), vec![None, None]);
    }

    #[test]
    fn remove_by_id_and_count() {
        struct Case {
            name: &'static str,
            item: ItemId,
            count: u32,
            want: Result<Vec<u32>, ItemError>,
            slots: Vec<Option<(u32, u32)>>,
        }
        let full = vec![Some((1, 20)), Some((2, 3)), Some((1, 5))];
        let cases = [
            Case {
                name: "from the first stacks onward",
                item: ARROW,
                count: 22,
                want: Ok(vec![20, 2]),
                slots: vec![None, Some((2, 3)), Some((1, 3))],
            },
            Case {
                name: "exactly all",
                item: STONE,
                count: 3,
                want: Ok(vec![3]),
                slots: vec![Some((1, 20)), None, Some((1, 5))],
            },
            Case {
                name: "more than present fails unchanged",
                item: ARROW,
                count: 26,
                want: Err(ItemError::NotEnough {
                    item: ARROW,
                    have: 25,
                    want: 26,
                }),
                slots: full.clone(),
            },
            Case {
                name: "absent item fails unchanged",
                item: HELM,
                count: 1,
                want: Err(ItemError::NotEnough {
                    item: HELM,
                    have: 0,
                    want: 1,
                }),
                slots: full.clone(),
            },
            Case {
                name: "zero fails",
                item: ARROW,
                count: 0,
                want: Err(ItemError::ZeroCount),
                slots: full.clone(),
            },
        ];
        let t = table();
        for case in cases {
            let mut inv = Inv::fixed(3, None);
            for s in [st(ARROW, 20), st(STONE, 3)] {
                assert_eq!(inv.add(&t, s), Ok(None));
            }
            inv.slots[2] = Some(st(ARROW, 5));
            let got = inv
                .remove(case.item, case.count)
                .map(|v| v.iter().map(|s| s.count).collect::<Vec<_>>());
            assert_eq!(got, case.want, "{}", case.name);
            assert_eq!(counts(&inv), case.slots, "{}", case.name);
        }
    }

    #[test]
    fn unbounded_remove_drops_empty_slots() {
        let t = table();
        let mut inv = Inv::unbounded(None);
        for s in [st(ARROW, 3), st(STONE, 2), st(HELM, 1)] {
            assert_eq!(inv.add(&t, s), Ok(None));
        }
        assert!(inv.remove(STONE, 2).is_ok());
        assert_eq!(counts(&inv), vec![Some((1, 3)), Some((3, 1))]);
    }

    #[test]
    fn moving_between_inventories() {
        struct Case {
            name: &'static str,
            count: Option<u32>,
            to: Inv,
            to_before: Vec<Stack<u32>>,
            want: Result<u32, ItemError>,
            from_slots: Vec<Option<(u32, u32)>>,
            to_slots: Vec<Option<(u32, u32)>>,
        }
        let cases = [
            Case {
                name: "whole stack",
                count: None,
                to: Inv::fixed(2, None),
                to_before: vec![],
                want: Ok(12),
                from_slots: vec![None, Some((2, 1))],
                to_slots: vec![Some((1, 12)), None],
            },
            Case {
                name: "part of a stack splits across inventories",
                count: Some(5),
                to: Inv::fixed(2, None),
                to_before: vec![],
                want: Ok(5),
                from_slots: vec![Some((1, 7)), Some((2, 1))],
                to_slots: vec![Some((1, 5)), None],
            },
            Case {
                name: "what doesn't fit stays",
                count: None,
                to: Inv::fixed(1, None),
                to_before: vec![st(ARROW, 15)],
                want: Ok(5),
                from_slots: vec![Some((1, 7)), Some((2, 1))],
                to_slots: vec![Some((1, 20))],
            },
            Case {
                name: "weight limit holds back the rest",
                count: Some(10),
                to: Inv::unbounded(Some(4)),
                to_before: vec![],
                want: Ok(4),
                from_slots: vec![Some((1, 8)), Some((2, 1))],
                to_slots: vec![Some((1, 4))],
            },
            Case {
                name: "more than the slot holds fails unchanged",
                count: Some(13),
                to: Inv::fixed(1, None),
                to_before: vec![],
                want: Err(ItemError::NotEnough {
                    item: ARROW,
                    have: 12,
                    want: 13,
                }),
                from_slots: vec![Some((1, 12)), Some((2, 1))],
                to_slots: vec![None],
            },
        ];
        let t = table();
        for case in cases {
            let mut from = Inv::fixed(2, None);
            for s in [st(ARROW, 12), st(STONE, 1)] {
                assert_eq!(from.add(&t, s), Ok(None));
            }
            let mut to = case.to;
            for s in case.to_before {
                assert_eq!(to.add(&t, s), Ok(None));
            }
            assert_eq!(
                from.move_to(&t, 0, case.count, &mut to),
                case.want,
                "{}",
                case.name
            );
            assert_eq!(counts(&from), case.from_slots, "{}", case.name);
            assert_eq!(counts(&to), case.to_slots, "{}", case.name);
        }
    }

    #[test]
    fn moving_within_and_splitting() {
        struct Case {
            name: &'static str,
            op: fn(&mut Inv, &ItemTable<Kind>) -> Result<(), ItemError>,
            slots: Vec<Option<(u32, u32)>>,
            want: Result<(), ItemError>,
        }
        let start = vec![Some((1, 15)), Some((1, 10)), Some((2, 4)), None];
        let cases = [
            Case {
                name: "merge up to max stack, rest stays",
                op: |i, t| i.move_within(t, 1, 0),
                slots: vec![Some((1, 20)), Some((1, 5)), Some((2, 4)), None],
                want: Ok(()),
            },
            Case {
                name: "onto a full matching stack swaps",
                op: |i, t| {
                    i.slots[1] = Some(st(ARROW, 20));
                    i.move_within(t, 0, 1)
                },
                slots: vec![Some((1, 20)), Some((1, 15)), Some((2, 4)), None],
                want: Ok(()),
            },
            Case {
                name: "different items swap",
                op: |i, t| i.move_within(t, 0, 2),
                slots: vec![Some((2, 4)), Some((1, 10)), Some((1, 15)), None],
                want: Ok(()),
            },
            Case {
                name: "into an empty slot",
                op: |i, t| i.move_within(t, 2, 3),
                slots: vec![Some((1, 15)), Some((1, 10)), None, Some((2, 4))],
                want: Ok(()),
            },
            Case {
                name: "from an empty slot fails",
                op: |i, t| i.move_within(t, 3, 0),
                slots: start.clone(),
                want: Err(ItemError::EmptySlot(3)),
            },
            Case {
                name: "to a missing slot fails",
                op: |i, t| i.move_within(t, 0, 9),
                slots: start.clone(),
                want: Err(ItemError::BadSlot(9)),
            },
            Case {
                name: "split into the first empty slot",
                op: |i, _| i.split(0, 6).map(|at| assert_eq!(at, 3)),
                slots: vec![Some((1, 9)), Some((1, 10)), Some((2, 4)), Some((1, 6))],
                want: Ok(()),
            },
            Case {
                name: "split of the whole stack fails",
                op: |i, _| i.split(2, 4).map(drop),
                slots: start.clone(),
                want: Err(ItemError::NotEnough {
                    item: STONE,
                    have: 3,
                    want: 4,
                }),
            },
            Case {
                name: "split with no empty slot fails",
                op: |i, _| {
                    i.slots[3] = Some(st(HELM, 1));
                    let r = i.split(0, 1).map(drop);
                    i.slots[3] = None;
                    r
                },
                slots: start.clone(),
                want: Err(ItemError::NoRoom),
            },
        ];
        let t = table();
        for case in cases {
            let mut inv = Inv::fixed(4, None);
            inv.slots = vec![
                Some(st(ARROW, 15)),
                Some(st(ARROW, 10)),
                Some(st(STONE, 4)),
                None,
            ];
            assert_eq!((case.op)(&mut inv, &t), case.want, "{}", case.name);
            assert_eq!(counts(&inv), case.slots, "{}", case.name);
        }
    }

    #[test]
    fn unbounded_split_adds_a_slot() {
        let mut inv = Inv::unbounded(None);
        inv.slots = vec![Some(st(ARROW, 8))];
        assert_eq!(inv.split(0, 3), Ok(1));
        assert_eq!(counts(&inv), vec![Some((1, 5)), Some((1, 3))]);
    }

    #[test]
    fn sorting_is_stable() {
        let t = table();
        let mut inv = Inv::fixed(6, None);
        // Data tags each stack so equal keys can be told apart.
        let tagged = |item, count, tag| Stack {
            item,
            count,
            data: Some(tag),
        };
        inv.slots = vec![
            Some(tagged(STONE, 1, 10)),
            None,
            Some(tagged(ARROW, 2, 11)),
            Some(tagged(FEATHER, 3, 12)),
            Some(tagged(ARROW, 4, 13)),
            Some(tagged(STONE, 5, 14)),
        ];
        inv.sort(&t, |_, d| d.map(|d| d.kind));
        let tags: Vec<Option<u32>> = inv
            .slots()
            .iter()
            .map(|s| s.as_ref().and_then(|s| s.data))
            .collect();
        // Ammo first, then materials in their old order; the empty slot last.
        assert_eq!(
            tags,
            vec![Some(11), Some(13), Some(10), Some(12), Some(14), None]
        );
        let again = inv.clone();
        inv.sort(&t, |_, d| d.map(|d| d.kind));
        assert_eq!(inv, again, "sorting sorted slots changes nothing");
    }

    fn gear() -> (ItemTable<Kind>, Inv, Equipment<u32>) {
        let t = table();
        let mut inv = Inv::fixed(3, None);
        inv.slots = vec![Some(st(SWORD, 1)), Some(st(HELM, 1)), Some(st(ARROW, 5))];
        (t, inv, Equipment::new(&["head", "main hand", "off hand"]))
    }

    #[test]
    fn equipping_checks_the_accept_rule() {
        struct Case {
            name: &'static str,
            slot: &'static str,
            from: usize,
            want: ItemError,
        }
        let cases = [
            Case {
                name: "sword on the head",
                slot: "head",
                from: 0,
                want: ItemError::NotAccepted {
                    item: SWORD,
                    slot: "head".to_string(),
                },
            },
            Case {
                name: "arrows in the hand",
                slot: "main hand",
                from: 2,
                want: ItemError::NotAccepted {
                    item: ARROW,
                    slot: "main hand".to_string(),
                },
            },
            Case {
                name: "no such slot",
                slot: "tail",
                from: 0,
                want: ItemError::UnknownSlot("tail".to_string()),
            },
            Case {
                name: "missing inventory slot",
                slot: "head",
                from: 7,
                want: ItemError::BadSlot(7),
            },
        ];
        for case in cases {
            let (t, mut inv, mut eq) = gear();
            assert!(eq.equip(&t, "head", &mut inv, 1).is_ok());
            let (inv0, eq0) = (inv.clone(), eq.clone());
            assert_eq!(
                eq.equip(&t, case.slot, &mut inv, case.from),
                Err(case.want),
                "{}",
                case.name
            );
            assert_eq!(inv, inv0, "{}: inventory unchanged", case.name);
            assert_eq!(eq, eq0, "{}: equipment unchanged", case.name);
        }
    }

    #[test]
    fn equipping_into_an_occupied_slot_swaps() {
        let (t, mut inv, mut eq) = gear();
        let other = Stack {
            item: SWORD,
            count: 1,
            data: Some(2),
        };
        assert_eq!(eq.equip(&t, "main hand", &mut inv, 0), Ok(()));
        assert_eq!(counts(&inv), vec![None, Some((3, 1)), Some((1, 5))]);
        inv.slots[0] = Some(other.clone());
        assert_eq!(eq.equip(&t, "main hand", &mut inv, 0), Ok(()));
        assert_eq!(eq.get("main hand"), Some(&other));
        assert_eq!(inv.get(0), Some(&st(SWORD, 1)), "old sword took its place");
        assert_eq!(
            eq.unequip(&t, "main hand", &mut inv),
            Err(ItemError::NoRoom)
        );
        assert_eq!(
            eq.get("main hand"),
            Some(&other),
            "failed unequip changes nothing"
        );
        assert_eq!(
            eq.unequip(&t, "head", &mut inv),
            Err(ItemError::NothingEquipped("head".to_string()))
        );
    }

    #[test]
    fn count_saturates_instead_of_overflowing() {
        let mut inv = Inv::unbounded(None);
        inv.slots = vec![Some(st(ARROW, u32::MAX)), Some(st(ARROW, 5))];
        assert_eq!(inv.count(ARROW), u32::MAX);
        assert_eq!(inv.remove(ARROW, u32::MAX).map(|v| v.len()), Ok(1));
        assert_eq!(counts(&inv), vec![Some((1, 5))]);
    }

    #[test]
    fn equipping_from_a_stack_adds_the_old_item_back() {
        let t = ItemTable::new([
            (SWORD, def(1, 300, &["off hand"], Kind::Weapon)),
            (JAVELIN, def(5, 10, &["off hand"], Kind::Weapon)),
            (ARROW, def(20, 1, &[], Kind::Ammo)),
        ])
        .expect("valid table");
        let mut inv = Inv::fixed(3, None);
        inv.slots = vec![Some(st(JAVELIN, 3)), None, Some(st(ARROW, 5))];
        let mut eq = Equipment::new(&["off hand"]);
        eq.slots[0].item = Some(st(SWORD, 1));
        // The javelin slot doesn't empty, so the sword goes back through `add`.
        assert_eq!(eq.equip(&t, "off hand", &mut inv, 0), Ok(()));
        assert_eq!(eq.get("off hand"), Some(&st(JAVELIN, 1)));
        assert_eq!(counts(&inv), vec![Some((7, 2)), Some((4, 1)), Some((1, 5))]);
        // Unequipping merges the javelin back into its stack.
        assert_eq!(eq.unequip(&t, "off hand", &mut inv), Ok(()));
        assert_eq!(eq.get("off hand"), None);
        assert_eq!(counts(&inv), vec![Some((7, 3)), Some((4, 1)), Some((1, 5))]);
    }

    #[test]
    fn equip_then_unequip_round_trips() {
        let (t, mut inv, mut eq) = gear();
        inv.slots[2] = None;
        let (inv0, eq0) = (inv.clone(), eq.clone());
        assert_eq!(eq.equip(&t, "head", &mut inv, 1), Ok(()));
        assert_eq!(eq.get("head"), Some(&st(HELM, 1)));
        assert_eq!(inv.get(1), None);
        assert_eq!(eq.unequip(&t, "head", &mut inv), Ok(()));
        assert_eq!((inv, eq), (inv0, eq0));
    }

    #[test]
    fn swap_that_cannot_fit_back_changes_nothing() {
        let t = table();
        // The equipped axe outweighs the sword that replaces it, past the limit.
        let mut inv = Inv::fixed(2, Some(400));
        inv.slots = vec![Some(st(SWORD, 1)), Some(st(STONE, 1))];
        let mut eq = Equipment::new(&["main hand"]);
        eq.slots[0].item = Some(st(AXE, 1));
        let (inv0, eq0) = (inv.clone(), eq.clone());
        assert_eq!(
            eq.equip(&t, "main hand", &mut inv, 0),
            Err(ItemError::NoRoom)
        );
        assert_eq!((inv, eq), (inv0, eq0));
    }

    #[cfg(feature = "events")]
    #[test]
    fn log_records_pick_ups_and_drops() {
        let t = table();
        let who = oxel_core::EntityKey(4);
        let mut log = ItemLog::new();
        let mut inv = Inv::fixed(1, None);
        let left = log.pick_up(&t, who, &mut inv, st(ARROW, 25));
        assert_eq!(left, Ok(Some(st(ARROW, 5))));
        assert_eq!(
            log.pick_up(&t, who, &mut inv, st(ARROW, 1)),
            Ok(Some(st(ARROW, 1)))
        );
        assert_eq!(log.drop_from(who, &mut inv, 0, 3), Ok(st(ARROW, 3)));
        assert_eq!(
            log.events(),
            &[
                ItemEvent::PickedUp {
                    who,
                    item: ARROW,
                    count: 20
                },
                ItemEvent::Dropped {
                    who,
                    item: ARROW,
                    count: 3
                },
            ]
        );
        log.clear();
        assert!(log.events().is_empty());
    }

    #[test]
    fn arrange_merges_compacts_and_sorts_preserving_fixed_capacity() {
        let t = table();
        let mut inv = Inv::fixed(6, None);
        inv.add(&t, st(ARROW, 12)).unwrap();
        inv.add(&t, st(SWORD, 1)).unwrap();
        let split_slot = inv.split(0, 5).unwrap();
        assert_eq!(split_slot, 2);
        // Move sword to slot 4, leaving gaps and split arrow stacks.
        inv.move_within(&t, 1, 4).unwrap();
        let overflow = inv.arrange(&t, |s, _| s.item.0);
        assert!(overflow.is_empty());
        assert_eq!(inv.slots().len(), 6);
        assert_eq!(inv.get(0), Some(&st(ARROW, 12)));
        assert_eq!(inv.get(1), Some(&st(SWORD, 1)));
        assert!(inv.slots()[2..].iter().all(Option::is_none));
    }

    #[test]
    fn arrange_returns_overflow_instead_of_dropping_on_shrunk_max_stack() {
        let t = table();
        let mut inv = Inv::fixed(1, None);
        inv.add(&t, st(ARROW, 10)).unwrap();
        // Simulate a lowered max_stack making one existing stack split into two.
        let smaller = ItemTable::new([(ARROW, def(6, 10, &[], Kind::Ammo))]).unwrap();
        let overflow = inv.arrange(&smaller, |s, _| s.item.0);
        assert_eq!(inv.slots().len(), 1);
        assert_eq!(inv.get(0), Some(&st(ARROW, 6)));
        assert_eq!(overflow, vec![st(ARROW, 4)]);
    }
}
