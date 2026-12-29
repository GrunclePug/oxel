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
        Ok(Self { items })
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
}

impl Rule {
    /// Whether an item goes in from outside.
    pub fn takes(&self, item: ItemId) -> bool {
        match self {
            Self::Any => true,
            Self::Only(items) => items.contains(&item),
            Self::Output => false,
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
        let Some(item) = catalog.get(stack.item) else {
            return 0;
        };
        let light = match self.limit {
            Some(limit) if item.weight > 0 => {
                limit.saturating_sub(self.weight(catalog)) / item.weight
            }
            _ => u64::MAX,
        };
        if self.loose {
            return light;
        }
        let free = |slot: &Slot<D>| slot.free(stack, item.stack, made);
        light.min(self.slots.iter().map(free).fold(0, u64::saturating_add))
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
        let most = catalog.get(stack.item).and_then(|item| item.stack);
        // Stacks that have begun come before empty slots.
        for begun in [true, false] {
            for slot in &mut self.slots {
                if slot.stack.is_some() != begun {
                    continue;
                }
                let part = slot.free(&stack, most, made).min(stack.count);
                if part == 0 {
                    continue;
                }
                stack.count -= part;
                match &mut slot.stack {
                    Some(held) => held.count += part,
                    empty => {
                        *empty = Some(Stack {
                            count: part,
                            ..stack.clone()
                        });
                    }
                }
            }
        }
    }

    /// Takes `count` of `item` out, plain ones and others alike.
    ///
    /// # Errors
    ///
    /// Returns an error if there are fewer.
    pub fn take(&mut self, item: ItemId, count: u64) -> Result<(), TradeError> {
        if self.count(item) < count {
            return Err(TradeError::Lacks(item));
        }
        let mut left = count;
        for slot in &mut self.slots {
            if let Some(stack) = &mut slot.stack
                && stack.item == item
            {
                let part = stack.count.min(left);
                stack.count -= part;
                left -= part;
            }
        }
        self.tidy();
        Ok(())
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
            let put = after.put(catalog, stack.clone());
            put.map_err(|NoRoom| TradeError::NoRoom)?;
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
    /// How many like `stack` still fit, given the item's own limit.
    fn free(&self, stack: &Stack<D>, limit: Option<u64>, made: bool) -> u64 {
        if !(self.rule.takes(stack.item) || made && self.rule == Rule::Output) {
            return 0;
        }
        let most = self.most.unwrap_or(u64::MAX).min(limit.unwrap_or(u64::MAX));
        match &self.stack {
            None => most,
            Some(held) if held.item == stack.item && held.data == stack.data => {
                most.saturating_sub(held.count)
            }
            Some(_) => 0,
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
}
