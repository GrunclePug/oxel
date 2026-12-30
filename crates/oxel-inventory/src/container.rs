//! Containers: whatever holds items, from a backpack to a furnace.
//!
//! A game lists its items in a [`Catalog`]. A [`Container`] is a row of
//! [`Slot`]s, each with a [`Rule`] for what goes in and a limit of its own.
//! A filter on top of the rule keeps a slot for less than it could take, as
//! when a player locks it to one item. All of them may share a limit on weight.
//! A bag of loose goods is one that grows a slot for every kind of item, and a
//! machine is one with a slot for each thing it takes and makes.
//!
//! Whatever can fail changes nothing when it does.

use std::iter;

use serde::{Deserialize, Serialize};

use crate::ItemId;
use crate::filter::Filter;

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
            Rule::Filter(filter) => filter.takes(self, id),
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
    /// What a player picked, by item and by tag.
    Filter(Filter),
}

impl Rule {
    /// Whether an item goes in from outside. Only a catalog knows who has a
    /// tag, so this is `false` for [`Rule::Tag`] and [`Rule::Filter`]: ask
    /// [`Catalog::takes`].
    pub fn takes(&self, item: ItemId) -> bool {
        match self {
            Self::Any => true,
            Self::Only(items) => items.contains(&item),
            Self::Output | Self::Tag(_) | Self::Filter(_) => false,
        }
    }
}

/// A place for one stack.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot<D = ()> {
    /// What goes in.
    #[serde(default)]
    pub rule: Rule,
    /// What it is kept for, if that is less than the rule lets in: see
    /// [`Container::set_filter`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Rule>,
    /// The most it holds, on top of the item's own limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most: Option<u64>,
    /// What is in it.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub stack: Option<Stack<D>>,
}

impl<D> Slot<D> {
    /// An empty slot without a filter.
    pub fn new(rule: Rule, most: Option<u64>) -> Self {
        Self {
            rule,
            filter: None,
            most,
            stack: None,
        }
    }

    /// Whether an item goes in from outside: the rule and the filter both take
    /// it. It says nothing of room: see [`Container::room`].
    pub fn takes<K>(&self, catalog: &Catalog<K>, item: ItemId) -> bool {
        self.lets(catalog, item, false)
    }

    /// The one item that goes in, if there is exactly one, whether or not
    /// something is in the slot. For a [`Rule::Output`] that is the one a
    /// machine can put there. An interface can show a faint picture of it
    /// while the slot is empty.
    pub fn only<K>(&self, catalog: &Catalog<K>) -> Option<ItemId> {
        let items = catalog.iter().map(|(id, _)| id);
        let mut items = items.filter(|&id| self.lets(catalog, id, true));
        items.next().filter(|_| items.next().is_none())
    }

    /// Whether the rule and the filter let an item in, from outside or `made`
    /// by a machine.
    fn lets<K>(&self, catalog: &Catalog<K>, item: ItemId, made: bool) -> bool {
        let goes = |rule: &Rule| catalog.takes(rule, item) || made && *rule == Rule::Output;
        goes(&self.rule) && self.filter.as_ref().is_none_or(goes)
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

    /// Keeps a slot for what `filter` takes, on top of its own rule, or for
    /// nothing in particular with `None`. What is in the slot stays and can be
    /// taken out. Returns `false` if there is no such slot. Loose goods have no
    /// places of their own, so there it always does.
    pub fn set_filter(&mut self, slot: usize, filter: Option<Rule>) -> bool {
        let place = self.slots.get_mut(slot).filter(|_| !self.loose);
        let Some(place) = place else {
            return false;
        };
        place.filter = filter;
        true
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

    /// Puts in what a machine made, which may go to its [`Rule::Output`]. A
    /// filter there still counts.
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
        // Stacks that have begun come first, then empty slots that are kept for
        // the item, then the other empty ones.
        let turn = |slot: &Slot<D>| match (&slot.stack, &slot.filter) {
            (Some(_), _) => 0,
            (None, Some(_)) => 1,
            (None, None) => 2,
        };
        for now in 0..3 {
            for slot in &mut self.slots {
                if turn(slot) != now {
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
        if !place.takes(catalog, new.item) {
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
    /// some items, by their rule or a filter, keep theirs, and loose goods are
    /// always in order.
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
        let any = |slot: &Slot<D>| slot.rule == Rule::Any && slot.filter.is_none();
        let mut after = self.clone();
        let mut stacks: Vec<Stack<D>> = (after.slots.iter_mut().filter(|slot| any(slot)))
            .filter_map(|slot| slot.stack.take())
            .collect();
        stacks.sort_by_key(key);
        let open = after.slots.iter().filter(|slot| any(slot));
        let mut open = Self::fixed(open.cloned().collect());
        for stack in stacks {
            open.put(catalog, stack)?;
        }
        let places = after.slots.iter_mut().filter(|slot| any(slot));
        for (slot, tidy) in places.zip(open.slots) {
            *slot = tidy;
        }
        *self = after;
        Ok(())
    }

    /// Gives every item a new ID, for a save from before the catalog changed.
    /// Items that `id` knows nothing of are lost, and so is a filter that has
    /// none left.
    pub fn renumber(&mut self, id: impl Fn(ItemId) -> Option<ItemId>) {
        for slot in &mut self.slots {
            for rule in iter::once(&mut slot.rule).chain(&mut slot.filter) {
                match rule {
                    Rule::Only(items) => {
                        *items = items.iter().filter_map(|&item| id(item)).collect();
                    }
                    Rule::Filter(filter) => filter.renumber(&id),
                    Rule::Any | Rule::Output | Rule::Tag(_) => {}
                }
            }
            // A slot that takes nothing would be of no use.
            let empty = |filter: &mut Rule| match filter {
                Rule::Only(items) => items.is_empty(),
                Rule::Filter(filter) => filter.is_empty(),
                _ => false,
            };
            slot.filter.take_if(empty);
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
        if !self.lets(catalog, item, made) {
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

    const COPPER: ItemId = ItemId(0);
    const IRON: ItemId = ItemId(1);
    const SLAB: ItemId = ItemId(2);
    const PLATE: ItemId = ItemId(3);

    /// Two ores, and what a smelter makes of them.
    fn metals() -> Catalog<&'static str> {
        let item = |name: &str, kind| Item {
            name: name.to_owned(),
            weight: 1,
            stack: Some(10),
            kind,
        };
        let all = Catalog::new(vec![
            item("copper ore", "ore"),
            item("iron ore", "ore"),
            item("copper slab", "slab"),
            item("iron plate", "plate"),
        ]);
        all.unwrap().tagged(|item| vec![item.kind.to_owned()])
    }

    fn tag(tag: &str) -> Rule {
        Rule::Tag(tag.to_owned())
    }

    fn only(item: ItemId) -> Option<Rule> {
        Some(Rule::Only(vec![item]))
    }

    /// An ore slot locked to copper and an output locked to slabs.
    fn smelter() -> Container<u8> {
        let mut smelter = Container::fixed(vec![
            Slot::new(tag("ore"), None),
            Slot::new(Rule::Output, None),
        ]);
        assert!(smelter.set_filter(0, only(COPPER)));
        assert!(smelter.set_filter(1, only(SLAB)));
        smelter
    }

    #[test]
    fn a_slot_takes_what_its_rule_and_filter_both_take() {
        let all = metals();
        let both = Rule::Only(vec![COPPER, IRON]);
        for (rule, filter, takes, one) in [
            (Rule::Any, None, vec![COPPER, IRON, SLAB, PLATE], None),
            (Rule::Any, only(IRON), vec![IRON], Some(IRON)),
            (Rule::Any, Some(tag("slab")), vec![SLAB], Some(SLAB)),
            (Rule::Any, Some(Rule::Output), vec![], None),
            (tag("ore"), None, vec![COPPER, IRON], None),
            (tag("ore"), only(COPPER), vec![COPPER], Some(COPPER)),
            (tag("ore"), only(SLAB), vec![], None),
            (tag("ore"), Some(tag("ore")), vec![COPPER, IRON], None),
            (both, Some(tag("ore")), vec![COPPER, IRON], None),
            (Rule::Only(vec![SLAB]), None, vec![SLAB], Some(SLAB)),
            // Nothing goes in from outside, but only slabs are made there.
            (Rule::Output, None, vec![], None),
            (Rule::Output, only(SLAB), vec![], Some(SLAB)),
        ] {
            let case = format!("{rule:?} with {filter:?}");
            let mut slot: Slot = Slot::new(rule, None);
            assert_eq!(slot.filter, None);
            slot.filter = filter;
            let items = all.iter().map(|(id, _)| id);
            let taken: Vec<_> = items.filter(|&id| slot.takes(&all, id)).collect();
            assert_eq!((taken, slot.only(&all)), (takes, one), "{case}");
            // What is in it makes no difference.
            slot.stack = Some(Stack::new(PLATE, 10));
            assert_eq!(slot.only(&all), one, "{case}");
        }
    }

    #[test]
    fn whatever_puts_items_in_goes_by_the_filter() {
        let all = metals();
        // How many of 4 go into the smelter each way.
        type Put = fn(&Catalog<&'static str>, &mut Container<u8>, Stack<u8>) -> u64;
        let ways: [(&str, Put); 7] = [
            ("room", |all, to, stack| to.room(all, &stack).min(4)),
            ("put", |all, to, stack| {
                to.put(all, stack).map_or(0, |()| to.count(stack.item))
            }),
            ("put_some", |all, to, stack| to.put_some(all, stack)),
            ("put_in", |all, to, stack| to.put_in(all, 0, stack)),
            ("move_to", |all, to, stack| {
                let mut from = Container::open(1);
                from.put(all, stack).unwrap();
                from.move_to(all, to, stack.item, 4)
            }),
            ("move_all", |all, to, stack| {
                let mut from = Container::open(1);
                from.put(all, stack).unwrap();
                from.move_all(all, to)
            }),
            ("trade", |all, to, stack| {
                let traded = to.trade(all, &[], &[stack]);
                traded.map_or(0, |()| to.count(stack.item))
            }),
        ];
        for (way, put) in ways {
            for (item, count) in [(COPPER, 4), (IRON, 0), (SLAB, 0), (PLATE, 0)] {
                let mut smelter = smelter();
                let went = put(&all, &mut smelter, Stack::new(item, 4));
                assert_eq!(went, count, "{way} {item:?}");
                assert!(count > 0 || smelter.is_empty(), "{way} {item:?}");
            }
        }
        // Without the filter, iron goes in as well.
        let mut open = smelter();
        assert!(open.set_filter(0, None));
        assert_eq!(open.put_some(&all, Stack::new(IRON, 4)), 4);
    }

    #[test]
    fn a_machine_makes_what_the_filter_of_its_output_takes() {
        let all = metals();
        for (item, fits) in [(COPPER, true), (IRON, false), (SLAB, true), (PLATE, false)] {
            let mut smelter = smelter();
            let made = Stack::new(item, 2);
            assert_eq!(smelter.can_make(&all, &[made]), fits, "{item:?}");
            assert_eq!(smelter.make(&all, made).is_ok(), fits, "{item:?}");
            assert_eq!(smelter.count(item), if fits { 2 } else { 0 }, "{item:?}");
        }
    }

    #[test]
    fn a_shift_or_a_swap_keeps_to_the_filters_of_both_slots() {
        let all = metals();
        let mut chest: Container<u8> = Container::open(3);
        for (slot, item) in [(0, COPPER), (1, IRON)] {
            chest.put_in(&all, slot, Stack::new(item, 3));
        }
        // Each case has filters for the three slots, a move and what it moves.
        for (filters, from, to, moved) in [
            ([None, None, only(COPPER)], 0, 2, 3),
            ([None, None, only(COPPER)], 1, 2, 0),
            ([None, only(COPPER), None], 0, 1, 3),
            ([None, only(IRON), None], 0, 1, 0),
            ([only(COPPER), None, None], 0, 1, 0),
            ([only(COPPER), None, None], 0, 2, 3),
        ] {
            let mut chest = chest.clone();
            for (slot, filter) in filters.iter().enumerate() {
                assert!(chest.set_filter(slot, filter.clone()));
            }
            let went = chest.shift(&all, from, to, u64::MAX);
            assert_eq!(went, moved, "{from} to {to} with {filters:?}");
        }

        let mut smelter = smelter();
        let before = (smelter.clone(), chest.clone());
        let refused = Err(SwapError::Refused(IRON));
        assert_eq!(smelter.swap(&all, 0, &mut chest, 1), refused);
        assert_eq!((&smelter, &chest), (&before.0, &before.1));
        smelter.swap(&all, 0, &mut chest, 0).unwrap();
        assert_eq!(held(&smelter), [Some((0, 3)), None]);
        // What comes back goes where it may.
        assert!(smelter.set_filter(0, None));
        assert!(chest.set_filter(1, only(IRON)));
        smelter.swap(&all, 0, &mut chest, 1).unwrap();
        assert_eq!(held(&smelter), [Some((1, 3)), None]);
        assert_eq!(held(&chest), [Some((0, 3)), None, None]);
    }

    #[test]
    fn a_new_filter_leaves_what_is_there() {
        let all = metals();
        let mut chest: Container<u8> = Container::open(2);
        chest.put_in(&all, 0, Stack::new(IRON, 4));
        assert!(chest.set_filter(0, only(COPPER)));
        assert_eq!(chest.slots()[0].filter, only(COPPER));
        assert_eq!(held(&chest), [Some((1, 4)), None]);
        // No more of it goes in there, and it can still come out.
        assert_eq!(chest.put_in(&all, 0, Stack::new(IRON, 1)), 0);
        assert_eq!(chest.take_from(0, 4), Some(Stack::new(IRON, 4)));
        assert_eq!(chest.put_in(&all, 0, Stack::new(IRON, 1)), 0);
        assert_eq!(chest.put_in(&all, 0, Stack::new(COPPER, 1)), 1);

        assert!(!chest.set_filter(2, only(COPPER)));
        let mut hold: Container<u8> = Container::loose(None);
        hold.put(&all, Stack::new(IRON, 1)).unwrap();
        let before = hold.clone();
        assert!(!hold.set_filter(0, only(COPPER)));
        assert_eq!(hold, before);
    }

    #[test]
    fn items_go_where_a_place_is_kept_for_them() {
        let all = metals();
        // Each case has filters for the four slots, what is in them before, how
        // much copper goes in and what is there after.
        for (filters, before, count, after) in [
            // The kept place comes before the empty slots ahead of it.
            (
                [None, None, only(COPPER), None],
                [0, 0, 0, 0],
                4,
                [0, 0, 4, 0],
            ),
            // Stacks that have begun come first, filter or not, in order.
            (
                [None, only(COPPER), None, None],
                [0, 0, 0, 7],
                5,
                [0, 2, 0, 10],
            ),
            (
                [only(COPPER), None, None, None],
                [0, 9, 0, 0],
                1,
                [0, 10, 0, 0],
            ),
            (
                [None, None, only(COPPER), None],
                [0, 8, 8, 0],
                3,
                [0, 10, 9, 0],
            ),
            // What is left goes in the others, but not where iron belongs.
            (
                [only(IRON), None, Some(tag("ore")), None],
                [0, 0, 0, 0],
                25,
                [0, 10, 10, 5],
            ),
        ] {
            let mut chest: Container<u8> = Container::open(4);
            for (slot, &count) in before.iter().enumerate() {
                chest.put_in(&all, slot, Stack::new(COPPER, count));
            }
            for (slot, filter) in filters.iter().enumerate() {
                assert!(chest.set_filter(slot, filter.clone()));
            }
            chest.put(&all, Stack::new(COPPER, count)).unwrap();
            let slots = chest.slots().iter();
            let counts: Vec<_> = slots.map(|s| s.stack.map_or(0, |s| s.count)).collect();
            assert_eq!(counts, after, "{count} on {before:?} with {filters:?}");
        }
    }

    #[test]
    fn arranging_leaves_slots_with_a_filter_alone() {
        let all = metals();
        let mut chest: Container<u8> = Container::open(5);
        for (slot, item) in [(0, PLATE), (1, IRON), (3, COPPER), (4, IRON)] {
            chest.put_in(&all, slot, Stack::new(item, 2));
        }
        // One holds what its filter takes, one something else and one nothing.
        for (slot, filter) in [(1, only(IRON)), (2, only(COPPER)), (3, only(SLAB))] {
            assert!(chest.set_filter(slot, filter));
        }
        chest.arrange(&all, |stack| stack.item).unwrap();
        let after = [Some((1, 2)), Some((1, 2)), None, Some((0, 2)), Some((3, 2))];
        assert_eq!(held(&chest), after);
        let filters: Vec<_> = chest.slots().iter().map(|s| s.filter.clone()).collect();
        let kept = [None, only(IRON), only(COPPER), only(SLAB), None];
        assert_eq!(filters, kept);
    }

    #[test]
    fn a_filter_follows_a_new_catalog() {
        // Iron ore is gone and the others moved.
        let new = |id| match id {
            COPPER => Some(ItemId(5)),
            SLAB => Some(ItemId(0)),
            _ => None,
        };
        let these = |items: &[u32]| Some(Rule::Only(items.iter().copied().map(ItemId).collect()));
        for (before, after) in [
            (None, None),
            (these(&[0]), these(&[5])),
            (these(&[2, 1, 0]), these(&[0, 5])),
            (these(&[1]), None),
            (Some(tag("ore")), Some(tag("ore"))),
            (Some(Rule::Output), Some(Rule::Output)),
        ] {
            let mut chest: Container<u8> = Container::open(1);
            assert!(chest.set_filter(0, before.clone()));
            chest.renumber(new);
            assert_eq!(chest.slots()[0].filter, after, "{before:?}");
            assert_eq!(chest.slots()[0].rule, Rule::Any);
        }
    }

    #[test]
    fn a_filter_is_saved_and_slots_without_one_read_as_before() {
        let all = metals();
        let mut smelter = smelter();
        smelter.put(&all, Stack::new(COPPER, 3)).unwrap();
        let text = ron::to_string(&smelter).unwrap();
        assert_eq!(ron::from_str::<Container<u8>>(&text).unwrap(), smelter);
        for (text, filter) in [
            ("(rule:Tag(\"ore\"),most:Some(5))", None),
            ("(rule:Tag(\"ore\"),filter:Some(Only([(0)])))", only(COPPER)),
        ] {
            let slot: Slot = ron::from_str(text).unwrap();
            assert_eq!(slot.filter, filter);
            assert_eq!(ron::to_string(&slot).unwrap(), text);
        }
    }
}
