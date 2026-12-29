//! Containers: whatever holds items, from a backpack to a furnace.
//!
//! A game lists its items in a [`Catalog`]. A [`Container`] is a row of
//! [`Slot`]s, each with a [`Rule`] for what goes in and a limit of its own.
//! All of them may share a limit on weight. A bag of loose goods is one that
//! grows a slot for every kind of item, and a machine is one with a slot for
//! each thing it takes and makes.
//!
//! Whatever can fail changes nothing when it does.

use serde::{Deserialize, Serialize};

use crate::ItemId;

/// What an item is to the containers that hold it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item<K> {
    /// Its name in data and saves, unique in its catalog.
    pub name: String,
    /// What one weighs, in the game's unit.
    pub weight: u64,
    /// How many go in one slot, or `None` for any number.
    pub stack: Option<u64>,
    /// Whatever else the game knows about it.
    pub kind: K,
}

/// Every item there is. An [`ItemId`] is an index into it.
#[derive(Clone, Debug, PartialEq)]
pub struct Catalog<K> {
    items: Vec<Item<K>>,
    /// The tags of each item, or nothing if no item has any.
    tags: Vec<Vec<String>>,
}

/// Why a catalog can't be made.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CatalogError {
    /// Two items share a name.
    #[error("item {0:?} is listed twice")]
    Twice(String),
    /// A slot could never hold the item.
    #[error("item {0:?} has stacks of 0")]
    NoStack(String),
    /// There are more items than IDs.
    #[error("{0} items are too many")]
    TooMany(usize),
}

impl<K> Catalog<K> {
    /// A catalog of `items`, in the order that containers sort them.
    ///
    /// # Errors
    ///
    /// Returns an error if a name appears twice or a stack holds nothing.
    pub fn new(items: Vec<Item<K>>) -> Result<Self, CatalogError> {
        if u32::try_from(items.len()).is_err() {
            return Err(CatalogError::TooMany(items.len()));
        }
        for (i, item) in items.iter().enumerate() {
            if items[..i].iter().any(|before| before.name == item.name) {
                return Err(CatalogError::Twice(item.name.clone()));
            }
            if item.stack == Some(0) {
                return Err(CatalogError::NoStack(item.name.clone()));
            }
        }
        Ok(Self {
            items,
            tags: Vec::new(),
        })
    }

    /// Gives every item the tags that `tags` finds for it, for slots with a
    /// [`Rule::Tag`]. They usually come from [`Item::kind`].
    #[must_use]
    pub fn tagged(mut self, tags: impl Fn(&Item<K>) -> Vec<String>) -> Self {
        self.tags = self.items.iter().map(tags).collect();
        self
    }

    /// The tags of an item.
    pub fn tags(&self, id: ItemId) -> &[String] {
        self.tags.get(id.0 as usize).map_or(&[], Vec::as_slice)
    }

    /// Whether `rule` lets an item in from outside.
    pub fn takes(&self, rule: &Rule, id: ItemId) -> bool {
        match rule {
            Rule::Tag(tag) => self.tags(id).contains(tag),
            _ => rule.takes(id),
        }
    }

    /// The item with this ID.
    pub fn get(&self, id: ItemId) -> Option<&Item<K>> {
        self.items.get(id.0 as usize)
    }

    /// The ID of the item called `name`.
    pub fn find(&self, name: &str) -> Option<ItemId> {
        let index = self.items.iter().position(|item| item.name == name)?;
        u32::try_from(index).ok().map(ItemId)
    }

    /// Every item with its ID, in order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (ItemId, &Item<K>)> {
        // `new` checked that every index fits.
        (self.items.iter().enumerate()).map(|(i, item)| (ItemId(i as u32), item))
    }

    /// How many items there are.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn weight(&self, id: ItemId) -> u64 {
        self.get(id).map_or(0, |item| item.weight)
    }
}

/// A number of the same item. `data` tells apart what is not quite the same,
/// such as worn tools, and stacks merge only when it is equal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stack<D = ()> {
    /// The item.
    pub item: ItemId,
    /// How many, never 0 in a container.
    pub count: u64,
    /// What sets it apart, if anything.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub data: Option<D>,
}

fn none<D>() -> Option<D> {
    None
}

impl<D> Stack<D> {
    /// `count` plain ones of `item`.
    pub fn new(item: ItemId, count: u64) -> Self {
        Self {
            item,
            count,
            data: None,
        }
    }
}

/// What a slot takes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rule {
    /// Any item.
    #[default]
    Any,
    /// Only these.
    Only(Vec<ItemId>),
    /// Nothing from outside. It is what a machine makes: see [`Container::make`].
    Output,
    /// Whatever has this tag: see [`Catalog::tagged`]. A save keeps the tag, so
    /// items that get it later go in as well.
    Tag(String),
}

impl Rule {
    /// Whether an item goes in from outside. Only a catalog knows who has a
    /// tag, so this is `false` for [`Rule::Tag`]: ask [`Catalog::takes`].
    pub fn takes(&self, item: ItemId) -> bool {
        match self {
            Self::Any => true,
            Self::Only(items) => items.contains(&item),
            Self::Output | Self::Tag(_) => false,
        }
    }
}

/// A place for one stack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot<D = ()> {
    /// What goes in.
    #[serde(default)]
    pub rule: Rule,
    /// The most it holds, on top of the item's own limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most: Option<u64>,
    /// What is in it.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub stack: Option<Stack<D>>,
}

impl<D> Slot<D> {
    /// An empty slot.
    pub fn new(rule: Rule, most: Option<u64>) -> Self {
        Self {
            rule,
            most,
            stack: None,
        }
    }
}

/// The items don't all fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("no room")]
pub struct NoRoom;

/// Why a trade didn't happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TradeError {
    /// There isn't enough of an item.
    #[error("not enough of {0:?}")]
    Lacks(ItemId),
    /// What it gives doesn't fit.
    #[error("no room")]
    NoRoom,
}

impl From<NoRoom> for TradeError {
    fn from(NoRoom: NoRoom) -> Self {
        Self::NoRoom
    }
}

/// Why two slots didn't swap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SwapError {
    /// There is no such slot.
    #[error("no such slot")]
    NoSlot,
    /// There is nothing to put in it.
    #[error("nothing there")]
    Empty,
    /// The slot doesn't take the item.
    #[error("{0:?} doesn't go there")]
    Refused(ItemId),
    /// Something doesn't fit, be it the item or what it replaces.
    #[error("no room")]
    NoRoom,
}

impl From<NoRoom> for SwapError {
    fn from(NoRoom: NoRoom) -> Self {
        Self::NoRoom
    }
}

/// Slots of items, with an optional limit on their weight.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Container<D = ()> {
    slots: Vec<Slot<D>>,
    /// Whether it has a slot for every kind of item it holds and no others.
    loose: bool,
    /// The most weight it holds.
    limit: Option<u64>,
}

impl<D: Clone + PartialEq> Container<D> {
    /// Loose goods: any number of any item up to `limit` in weight, in the
    /// catalog's order.
    pub fn loose(limit: Option<u64>) -> Self {
        Self {
            slots: Vec::new(),
            loose: true,
            limit,
        }
    }

    /// Fixed slots, such as a chest's or a machine's.
    pub fn fixed(slots: Vec<Slot<D>>) -> Self {
        Self {
            slots,
            loose: false,
            limit: None,
        }
    }

    /// `count` slots for anything, such as a chest's.
    pub fn open(count: usize) -> Self {
        Self::fixed((0..count).map(|_| Slot::new(Rule::Any, None)).collect())
    }

    /// Changes the most weight it holds. What is in it stays.
    pub fn set_limit(&mut self, limit: Option<u64>) {
        self.limit = limit;
    }

    /// The most weight it holds, if there is a limit.
    pub fn limit(&self) -> Option<u64> {
        self.limit
    }

    /// Its slots. Those of loose goods are never empty.
    pub fn slots(&self) -> &[Slot<D>] {
        &self.slots
    }

    /// What is in it, in order.
    pub fn stacks(&self) -> impl Iterator<Item = &Stack<D>> {
        self.slots.iter().filter_map(|slot| slot.stack.as_ref())
    }

    /// What is in a slot.
    pub fn get(&self, slot: usize) -> Option<&Stack<D>> {
        self.slots.get(slot)?.stack.as_ref()
    }

    /// How many of `item` there are in all slots.
    pub fn count(&self, item: ItemId) -> u64 {
        let of = self.stacks().filter(|stack| stack.item == item);
        of.map(|stack| stack.count).sum()
    }

    /// Whether there is nothing in it.
    pub fn is_empty(&self) -> bool {
        self.stacks().next().is_none()
    }

    /// What it all weighs.
    pub fn weight<K>(&self, catalog: &Catalog<K>) -> u64 {
        let weigh = |stack: &Stack<D>| stack.count.saturating_mul(catalog.weight(stack.item));
        self.stacks().map(weigh).fold(0, u64::saturating_add)
    }

    /// How many more like `stack` fit, whatever its count.
    pub fn room<K>(&self, catalog: &Catalog<K>, stack: &Stack<D>) -> u64 {
        self.space(catalog, stack, false)
    }

    fn space<K>(&self, catalog: &Catalog<K>, stack: &Stack<D>, made: bool) -> u64 {
        let light = self.light(catalog, stack.item);
        if self.loose {
            return light;
        }
        let free = |slot: &Slot<D>| slot.free(catalog, stack, made);
        light.min(self.slots.iter().map(free).fold(0, u64::saturating_add))
    }

    /// How many more of `item` its weight allows, 0 if the catalog lacks it.
    fn light<K>(&self, catalog: &Catalog<K>, item: ItemId) -> u64 {
        match (catalog.get(item), self.limit) {
            (None, _) => 0,
            (Some(item), Some(limit)) if item.weight > 0 => {
                limit.saturating_sub(self.weight(catalog)) / item.weight
            }
            _ => u64::MAX,
        }
    }

    /// Puts all of `stack` in.
    ///
    /// # Errors
    ///
    /// Returns an error if it doesn't all fit.
    pub fn put<K>(&mut self, catalog: &Catalog<K>, stack: Stack<D>) -> Result<(), NoRoom> {
        if self.space(catalog, &stack, false) < stack.count {
            return Err(NoRoom);
        }
        self.fill(catalog, stack, false);
        Ok(())
    }

    /// Puts in what a machine made, which may go to its [`Rule::Output`].
    ///
    /// # Errors
    ///
    /// Returns an error if it doesn't all fit.
    pub fn make<K>(&mut self, catalog: &Catalog<K>, stack: Stack<D>) -> Result<(), NoRoom> {
        if self.space(catalog, &stack, true) < stack.count {
            return Err(NoRoom);
        }
        self.fill(catalog, stack, true);
        Ok(())
    }

    /// Whether everything a machine makes would fit.
    pub fn can_make<K>(&self, catalog: &Catalog<K>, stacks: &[Stack<D>]) -> bool {
        let mut trial = self.clone();
        let mut made = stacks.iter().cloned();
        made.all(|stack| trial.make(catalog, stack).is_ok())
    }

    /// Puts in as many as fit and returns how many that is.
    pub fn put_some<K>(&mut self, catalog: &Catalog<K>, mut stack: Stack<D>) -> u64 {
        stack.count = stack.count.min(self.space(catalog, &stack, false));
        let count = stack.count;
        self.fill(catalog, stack, false);
        count
    }

    /// Puts in as many as fit in one slot and returns how many that is. Loose
    /// goods have no places of their own, so there it is [`Self::put_some`].
    pub fn put_in<K>(&mut self, catalog: &Catalog<K>, slot: usize, mut stack: Stack<D>) -> u64 {
        if self.loose {
            return self.put_some(catalog, stack);
        }
        let light = self.light(catalog, stack.item);
        let Some(place) = self.slots.get_mut(slot) else {
            return 0;
        };
        let free = place.free(catalog, &stack, false);
        stack.count = stack.count.min(free).min(light);
        let count = stack.count;
        place.add(stack);
        count
    }

    /// Puts in a stack that is known to fit.
    fn fill<K>(&mut self, catalog: &Catalog<K>, mut stack: Stack<D>, made: bool) {
        if stack.count == 0 {
            return;
        }
        if self.loose {
            let same = |slot: &&mut Slot<D>| {
                let held = slot.stack.as_ref();
                held.is_some_and(|held| held.item == stack.item && held.data == stack.data)
            };
            if let Some(held) = self.slots.iter_mut().find(same)
                && let Some(held) = &mut held.stack
            {
                held.count = held.count.saturating_add(stack.count);
                return;
            }
            let before = |slot: &Slot<D>| {
                let held = slot.stack.as_ref();
                held.is_some_and(|held| held.item <= stack.item)
            };
            let at = self.slots.partition_point(before);
            let mut slot = Slot::new(Rule::Any, None);
            slot.stack = Some(stack);
            self.slots.insert(at, slot);
            return;
        }
        // Stacks that have begun come before empty slots.
        for begun in [true, false] {
            for slot in &mut self.slots {
                if slot.stack.is_some() != begun {
                    continue;
                }
                let part = slot.free(catalog, &stack, made).min(stack.count);
                stack.count -= part;
                slot.add(Stack {
                    count: part,
                    ..stack.clone()
                });
            }
        }
    }

    /// Takes `count` of `item` out, plain ones and others alike.
    ///
    /// # Errors
    ///
    /// Returns an error if there are fewer.
    pub fn take(&mut self, item: ItemId, count: u64) -> Result<(), TradeError> {
        self.take_out(item, count).map(drop)
    }

    /// Takes `count` of `item` out like [`Self::take`] and returns the stacks
    /// they were in, with their data.
    ///
    /// # Errors
    ///
    /// Returns an error if there are fewer.
    pub fn take_out(&mut self, item: ItemId, count: u64) -> Result<Vec<Stack<D>>, TradeError> {
        if self.count(item) < count {
            return Err(TradeError::Lacks(item));
        }
        let mut left = count;
        let mut out = Vec::new();
        for slot in &mut self.slots {
            if left == 0 {
                break;
            }
            if let Some(stack) = &mut slot.stack
                && stack.item == item
            {
                let part = stack.count.min(left);
                stack.count -= part;
                left -= part;
                out.push(Stack {
                    count: part,
                    ..stack.clone()
                });
            }
        }
        self.tidy();
        Ok(out)
    }

    /// Takes up to `count` out of a slot.
    pub fn take_from(&mut self, slot: usize, count: u64) -> Option<Stack<D>> {
        let stack = self.slots.get_mut(slot)?.stack.as_mut()?;
        let part = Stack {
            count: stack.count.min(count),
            ..stack.clone()
        };
        stack.count -= part.count;
        self.tidy();
        (part.count > 0).then_some(part)
    }

    /// Clears slots with nothing left in them.
    fn tidy(&mut self) {
        for slot in &mut self.slots {
            slot.stack.take_if(|stack| stack.count == 0);
        }
        if self.loose {
            self.slots.retain(|slot| slot.stack.is_some());
        }
    }

    /// Takes everything in `takes` out and puts everything in `gives` in, as
    /// crafting and shops do, or neither.
    ///
    /// # Errors
    ///
    /// Returns an error if something is missing or doesn't fit.
    pub fn trade<K>(
        &mut self,
        catalog: &Catalog<K>,
        takes: &[(ItemId, u64)],
        gives: &[Stack<D>],
    ) -> Result<(), TradeError> {
        let mut after = self.clone();
        for &(item, count) in takes {
            after.take(item, count)?;
        }
        for stack in gives {
            after.put(catalog, stack.clone())?;
        }
        *self = after;
        Ok(())
    }

    /// Moves up to `count` of `item` to `other`, as many as fit there, and
    /// returns how many that is.
    pub fn move_to<K>(
        &mut self,
        catalog: &Catalog<K>,
        other: &mut Self,
        item: ItemId,
        count: u64,
    ) -> u64 {
        let mut left = count;
        for slot in &mut self.slots {
            if let Some(stack) = &mut slot.stack
                && stack.item == item
            {
                let part = Stack {
                    count: stack.count.min(left),
                    ..stack.clone()
                };
                let moved = other.put_some(catalog, part);
                stack.count -= moved;
                left -= moved;
            }
        }
        self.tidy();
        count - left
    }

    /// Moves everything that fits to `other` and returns how many items that is.
    pub fn move_all<K>(&mut self, catalog: &Catalog<K>, other: &mut Self) -> u64 {
        let mut items: Vec<ItemId> = self.stacks().map(|stack| stack.item).collect();
        items.sort_unstable();
        items.dedup();
        let mut moved = 0;
        for item in items {
            moved += self.move_to(catalog, other, item, u64::MAX);
        }
        moved
    }

    /// Moves up to `count` from one slot onto another of the same container and
    /// returns how many that is. Different items change places if all of the
    /// first one moves and both slots take what they get.
    pub fn shift<K>(&mut self, catalog: &Catalog<K>, from: usize, to: usize, count: u64) -> u64 {
        let (Some(held), Some(place)) = (self.get(from), self.slots.get(to)) else {
            return 0;
        };
        if self.loose || from == to {
            return 0;
        }
        let mut part = held.clone();
        part.count = part.count.min(count);
        let free = place.free(catalog, &part, false);
        if free > 0 {
            part.count = part.count.min(free);
            let count = part.count;
            self.slots[to].add(part);
            self.take_from(from, count);
            return count;
        }
        let Some(there) = &place.stack else {
            return 0;
        };
        let swaps = part.count == held.count
            && place.holds(catalog, part.item, false) >= part.count
            && self.slots[from].holds(catalog, there.item, false) >= there.count;
        if !swaps {
            return 0;
        }
        let there = self.slots[to].stack.take();
        self.slots[to].stack = self.slots[from].stack.take();
        self.slots[from].stack = there;
        part.count
    }

    /// Puts what is in slot `from` of `other` in `slot`, as many as it holds,
    /// and what was there back in `other`. More of the same item only tops it
    /// up. This is how a player drags one thing onto another.
    ///
    /// # Errors
    ///
    /// Returns an error if the slot doesn't take the item or something has no
    /// room.
    pub fn swap<K>(
        &mut self,
        catalog: &Catalog<K>,
        slot: usize,
        other: &mut Self,
        from: usize,
    ) -> Result<(), SwapError> {
        let place = self.slots.get(slot).filter(|_| !self.loose);
        let place = place.ok_or(SwapError::NoSlot)?;
        let new = other.get(from).ok_or(SwapError::Empty)?.clone();
        if !catalog.takes(&place.rule, new.item) {
            return Err(SwapError::Refused(new.item));
        }
        let tops_up = place.free(catalog, &new, false) > 0;
        let (mut mine, mut theirs) = (self.clone(), other.clone());
        let old = if tops_up {
            None
        } else {
            mine.slots[slot].stack.take()
        };
        let count = mine.put_in(catalog, slot, new);
        if count == 0 {
            return Err(SwapError::NoRoom);
        }
        theirs.take_from(from, count);
        if let Some(mut old) = old {
            // Where the other came from first, if that is empty now.
            old.count -= theirs.put_in(catalog, from, old.clone());
            theirs.put(catalog, old)?;
        }
        (*self, *other) = (mine, theirs);
        Ok(())
    }

    /// Merges stacks and puts them in order of `key`. Slots that only take
    /// some items keep theirs, and loose goods are always in order.
    ///
    /// # Errors
    ///
    /// Returns an error if they no longer all fit, as when a new catalog has
    /// smaller stacks.
    pub fn arrange<K, T: Ord>(
        &mut self,
        catalog: &Catalog<K>,
        key: impl Fn(&Stack<D>) -> T,
    ) -> Result<(), NoRoom> {
        if self.loose {
            return Ok(());
        }
        let any = |slot: &&mut Slot<D>| slot.rule == Rule::Any;
        let mut after = self.clone();
        let mut stacks: Vec<Stack<D>> = (after.slots.iter_mut().filter(any))
            .filter_map(|slot| slot.stack.take())
            .collect();
        stacks.sort_by_key(key);
        let open = after.slots.iter().filter(|slot| slot.rule == Rule::Any);
        let mut open = Self::fixed(open.cloned().collect());
        for stack in stacks {
            open.put(catalog, stack)?;
        }
        for (slot, tidy) in after.slots.iter_mut().filter(any).zip(open.slots) {
            *slot = tidy;
        }
        *self = after;
        Ok(())
    }

    /// Gives every item a new ID, for a save from before the catalog changed.
    /// Items that `id` knows nothing of are lost.
    pub fn renumber(&mut self, id: impl Fn(ItemId) -> Option<ItemId>) {
        for slot in &mut self.slots {
            if let Rule::Only(items) = &mut slot.rule {
                *items = items.iter().filter_map(|&item| id(item)).collect();
            }
            slot.stack = slot.stack.take().and_then(|stack| {
                let item = id(stack.item)?;
                Some(Stack { item, ..stack })
            });
        }
        self.tidy();
        if self.loose {
            let item = |slot: &Slot<D>| slot.stack.as_ref().map(|stack| stack.item);
            self.slots.sort_by_key(item);
        }
    }
}

impl<D: PartialEq> Slot<D> {
    /// How many of `item` it holds when nothing is in it.
    fn holds<K>(&self, catalog: &Catalog<K>, item: ItemId, made: bool) -> u64 {
        let Some(limit) = catalog.get(item).map(|item| item.stack) else {
            return 0;
        };
        if !(catalog.takes(&self.rule, item) || made && self.rule == Rule::Output) {
            return 0;
        }
        self.most.unwrap_or(u64::MAX).min(limit.unwrap_or(u64::MAX))
    }

    /// How many like `stack` still fit.
    fn free<K>(&self, catalog: &Catalog<K>, stack: &Stack<D>, made: bool) -> u64 {
        let most = self.holds(catalog, stack.item, made);
        match &self.stack {
            None => most,
            Some(held) if held.item == stack.item && held.data == stack.data => {
                most.saturating_sub(held.count)
            }
            Some(_) => 0,
        }
    }

    /// Adds a stack that is known to fit.
    fn add(&mut self, stack: Stack<D>) {
        match &mut self.stack {
            Some(held) => held.count += stack.count,
            empty if stack.count > 0 => *empty = Some(stack),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORE: ItemId = ItemId(0);
    const COAL: ItemId = ItemId(1);
    const BAR: ItemId = ItemId(2);

    fn catalog() -> Catalog<()> {
        let item = |name: &str, weight, stack| Item {
            name: name.to_owned(),
            weight,
            stack,
            kind: (),
        };
        Catalog::new(vec![
            item("ore", 3, Some(100)),
            item("coal", 1, None),
            item("bar", 5, Some(10)),
        ])
        .unwrap()
    }

    fn furnace() -> Container {
        Container::fixed(vec![
            Slot::new(Rule::Only(vec![ORE]), Some(20)),
            Slot::new(Rule::Only(vec![COAL]), Some(50)),
            Slot::new(Rule::Output, None),
        ])
    }

    #[test]
    fn loose_goods_stop_at_their_weight_and_stay_in_order() {
        let all = catalog();
        let mut hold: Container = Container::loose(Some(20));
        assert_eq!(hold.put_some(&all, Stack::new(COAL, 4)), 4);
        assert_eq!(hold.put_some(&all, Stack::new(ORE, 9)), 5);
        assert_eq!(hold.weight(&all), 19);
        let items: Vec<ItemId> = hold.stacks().map(|stack| stack.item).collect();
        assert_eq!(items, [ORE, COAL]);
        assert_eq!(hold.put(&all, Stack::new(COAL, 2)), Err(NoRoom));
        hold.take(ORE, 5).unwrap();
        assert_eq!(hold.slots().len(), 1);
        assert_eq!(hold.take(COAL, 5), Err(TradeError::Lacks(COAL)));
    }

    #[test]
    fn a_machine_takes_its_inputs_and_only_makes_its_output() {
        let all = catalog();
        let mut hold: Container = Container::loose(None);
        for (item, count) in [(ORE, 30), (COAL, 8), (BAR, 1)] {
            hold.put(&all, Stack::new(item, count)).unwrap();
        }
        let mut furnace = furnace();
        assert_eq!(hold.move_all(&all, &mut furnace), 28);
        assert_eq!((hold.count(ORE), hold.count(BAR)), (10, 1));
        assert!(furnace.put(&all, Stack::new(BAR, 1)).is_err());
        furnace.make(&all, Stack::new(BAR, 10)).unwrap();
        assert!(!furnace.can_make(&all, &[Stack::new(BAR, 1)]));
        assert_eq!(furnace.take_from(2, 4), Some(Stack::new(BAR, 4)));
        assert_eq!(furnace.move_to(&all, &mut hold, BAR, u64::MAX), 6);
    }

    #[test]
    fn a_trade_happens_whole_or_not_at_all() {
        let all = catalog();
        let mut hold: Container = Container::loose(Some(20));
        hold.put(&all, Stack::new(ORE, 6)).unwrap();
        let before = hold.clone();
        let two = [Stack::new(BAR, 3)];
        assert_eq!(hold.trade(&all, &[(ORE, 1)], &two), Err(TradeError::NoRoom));
        assert_eq!(
            hold.trade(&all, &[(ORE, 4), (COAL, 1)], &two),
            Err(TradeError::Lacks(COAL))
        );
        assert_eq!(hold, before);
        hold.trade(&all, &[(ORE, 5)], &two).unwrap();
        assert_eq!((hold.count(ORE), hold.count(BAR)), (1, 3));
    }

    #[test]
    fn a_save_reads_back_and_follows_a_new_catalog() {
        let all = catalog();
        let mut hold: Container = Container::loose(Some(50));
        for item in [ORE, COAL, BAR] {
            hold.put(&all, Stack::new(item, 2)).unwrap();
        }
        let text = ron::to_string(&hold).unwrap();
        assert_eq!(ron::from_str::<Container>(&text).unwrap(), hold);
        // Coal is gone and the others swapped places.
        let new = |id| match id {
            ORE => Some(ItemId(1)),
            BAR => Some(ItemId(0)),
            _ => None,
        };
        hold.renumber(new);
        let now: Vec<_> = hold.stacks().map(|s| (s.item.0, s.count)).collect();
        assert_eq!(now, [(0, 2), (1, 2)]);
    }

    #[test]
    fn a_tag_says_what_goes_in_even_after_a_save() {
        let all = catalog().tagged(|item| match item.name.as_str() {
            "coal" => vec!["fuel".to_owned()],
            _ => Vec::new(),
        });
        let fuel = Rule::Tag("fuel".to_owned());
        assert!(all.takes(&fuel, COAL) && !all.takes(&fuel, ORE));
        let mut stove: Container = Container::fixed(vec![Slot::new(fuel, Some(5))]);
        assert_eq!(stove.put_some(&all, Stack::new(COAL, 9)), 5);
        assert_eq!(stove.put(&all, Stack::new(ORE, 1)), Err(NoRoom));
        let text = ron::to_string(&stove).unwrap();
        assert_eq!(ron::from_str::<Container>(&text).unwrap(), stove);
    }

    #[test]
    fn saves_from_before_still_read() {
        let old = "(slots:[(rule:Only([(0)]),most:Some(20),stack:Some((item:(0),count:3))),(rule:Output),(rule:Any)],loose:false,limit:Some(9))";
        let read: Container = ron::from_str(old).unwrap();
        assert_eq!(read.count(ORE), 3);
        assert_eq!(ron::to_string(&read).unwrap(), old);
    }

    /// What is in each slot, as item and count.
    fn held(container: &Container<u8>) -> Vec<Option<(u32, u64)>> {
        let held = |slot: &Slot<u8>| slot.stack.map(|stack| (stack.item.0, stack.count));
        container.slots().iter().map(held).collect()
    }

    #[test]
    fn stacks_move_between_slots() {
        let all = catalog();
        let mut chest: Container<u8> = Container::open(3);
        assert_eq!(chest.put_in(&all, 2, Stack::new(BAR, 12)), 10);
        assert_eq!(chest.put_in(&all, 0, Stack::new(ORE, 60)), 60);
        assert_eq!(chest.put_in(&all, 7, Stack::new(ORE, 1)), 0);
        // Part of a stack goes to an empty slot, or onto more of the same.
        assert_eq!(chest.shift(&all, 0, 1, 20), 20);
        assert_eq!(held(&chest), [Some((0, 40)), Some((0, 20)), Some((2, 10))]);
        assert_eq!(chest.shift(&all, 1, 0, 5), 5);
        // Onto something else, all of it changes places and a part stays.
        assert_eq!(chest.shift(&all, 1, 2, 5), 0);
        assert_eq!(chest.shift(&all, 1, 2, u64::MAX), 15);
        assert_eq!(held(&chest), [Some((0, 45)), Some((2, 10)), Some((0, 15))]);
        chest.arrange(&all, |stack| stack.item).unwrap();
        assert_eq!(held(&chest), [Some((0, 60)), Some((2, 10)), None]);
        let small = Catalog::new(vec![Item {
            stack: Some(10),
            ..all.get(ORE).unwrap().clone()
        }]);
        let before = chest.clone();
        assert_eq!(
            chest.arrange(&small.unwrap(), |stack| stack.item),
            Err(NoRoom)
        );
        assert_eq!(chest, before);
    }

    #[test]
    fn a_shift_keeps_to_the_rules_of_both_slots() {
        let all = catalog();
        let mut furnace = furnace();
        furnace.put(&all, Stack::new(ORE, 4)).unwrap();
        furnace.make(&all, Stack::new(BAR, 2)).unwrap();
        let before = furnace.clone();
        for (from, to) in [(0, 1), (0, 2), (2, 0), (1, 0), (0, 0), (0, 9), (9, 0)] {
            assert_eq!(furnace.shift(&all, from, to, u64::MAX), 0, "{from} to {to}");
        }
        assert_eq!(furnace, before);
    }

    #[test]
    fn a_swap_puts_back_what_was_there_or_does_nothing() {
        let all = catalog();
        let mut hand: Container<u8> =
            Container::fixed(vec![Slot::new(Rule::Only(vec![BAR, COAL]), Some(1))]);
        let mut pack: Container<u8> = Container::open(2);
        let worn = Stack {
            data: Some(7),
            ..Stack::new(BAR, 1)
        };
        pack.put_in(&all, 0, Stack::new(BAR, 1));
        pack.put_in(&all, 1, worn);
        hand.swap(&all, 0, &mut pack, 0).unwrap();
        assert_eq!(held(&pack), [None, Some((2, 1))]);
        hand.swap(&all, 0, &mut pack, 1).unwrap();
        assert_eq!(
            (hand.get(0), pack.get(1)),
            (Some(&worn), Some(&Stack::new(BAR, 1)))
        );
        // One of a pile leaves no slot for the worn bar.
        pack.put_in(&all, 0, Stack::new(COAL, 3));
        for (slot, from, error) in [
            (0, 0, SwapError::NoRoom),
            (0, 5, SwapError::Empty),
            (3, 0, SwapError::NoSlot),
        ] {
            let before = (hand.clone(), pack.clone());
            assert_eq!(hand.swap(&all, slot, &mut pack, from), Err(error));
            assert_eq!((hand.clone(), pack.clone()), before);
        }
        pack.take(BAR, 1).unwrap();
        pack.put_in(&all, 1, Stack::new(ORE, 1));
        assert_eq!(
            hand.swap(&all, 0, &mut pack, 1),
            Err(SwapError::Refused(ORE))
        );
        assert_eq!(pack.take_out(COAL, 2), Ok(vec![Stack::new(COAL, 2)]));
    }
}
