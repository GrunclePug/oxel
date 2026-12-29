//! A log of what containers gained and lost, for whatever follows it: an
//! interface, sounds or quests.
//!
//! Containers know nothing of it. A game that wants to hear of a change makes
//! it through [`ChangeLog::watch`], which counts the items before and after.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ItemId;
use crate::container::Container;
use crate::equipment::Equipment;
use crate::tank::Tank;

/// Whatever holds a number of items.
pub trait Goods {
    /// How many there are of each item, without those there are none of.
    fn counts(&self) -> BTreeMap<ItemId, u64>;
}

impl<D: Clone + PartialEq> Goods for Container<D> {
    fn counts(&self) -> BTreeMap<ItemId, u64> {
        let mut counts = BTreeMap::new();
        for stack in self.stacks() {
            let count: &mut u64 = counts.entry(stack.item).or_default();
            *count = count.saturating_add(stack.count);
        }
        counts
    }
}

impl<D: Clone + PartialEq> Goods for Equipment<D> {
    fn counts(&self) -> BTreeMap<ItemId, u64> {
        self.container().counts()
    }
}

impl Goods for Tank {
    fn counts(&self) -> BTreeMap<ItemId, u64> {
        let held = self.get().map(|held| (held.item, held.count));
        held.into_iter().collect()
    }
}

/// More or fewer of an item than before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change<W> {
    /// Whose it is, as the game told [`ChangeLog::watch`].
    pub who: W,
    /// The item.
    pub item: ItemId,
    /// How many there were.
    pub before: u64,
    /// How many there are.
    pub after: u64,
}

impl<W> Change<W> {
    /// How many more there are, or 0.
    pub fn gained(&self) -> u64 {
        self.after.saturating_sub(self.before)
    }

    /// How many fewer there are, or 0.
    pub fn lost(&self) -> u64 {
        self.before.saturating_sub(self.after)
    }
}

/// Changes in the order they happened, until the game clears them. `W` tells
/// whose they are: an entity's key, say, or that and why it happened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeLog<W> {
    changes: Vec<Change<W>>,
}

impl<W> Default for ChangeLog<W> {
    fn default() -> Self {
        Self {
            changes: Vec::new(),
        }
    }
}

impl<W: Clone> ChangeLog<W> {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// The changes since the last [`Self::clear`].
    pub fn changes(&self) -> &[Change<W>] {
        &self.changes
    }

    /// Forgets the changes. A game does this once a tick, after everything
    /// that follows them has.
    pub fn clear(&mut self) {
        self.changes.clear();
    }

    /// Does `act` with `goods`, notes what that changed for `who` and returns
    /// what `act` did.
    pub fn watch<G: Goods, R>(
        &mut self,
        who: W,
        goods: &mut G,
        act: impl FnOnce(&mut G) -> R,
    ) -> R {
        let before = goods.counts();
        let done = act(goods);
        self.note(who, &before, &goods.counts());
        done
    }

    /// Notes what changed for `who` between two [`Goods::counts`], where one
    /// act changes more than [`Self::watch`] can see.
    pub fn note(&mut self, who: W, before: &BTreeMap<ItemId, u64>, after: &BTreeMap<ItemId, u64>) {
        let new = after.keys().filter(|item| !before.contains_key(item));
        let mut items: Vec<ItemId> = before.keys().chain(new).copied().collect();
        items.sort_unstable();
        for item in items {
            let count = |counts: &BTreeMap<_, _>| counts.get(&item).copied().unwrap_or(0);
            let (before, after) = (count(before), count(after));
            if before != after {
                self.changes.push(Change {
                    who: who.clone(),
                    item,
                    before,
                    after,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::{Catalog, Item, Rule, Slot, Stack};

    const ORE: ItemId = ItemId(0);
    const BAR: ItemId = ItemId(1);

    fn catalog() -> Catalog<()> {
        let item = |name: &str| Item {
            name: name.to_owned(),
            weight: 1,
            stack: Some(10),
            kind: (),
        };
        Catalog::new(vec![item("ore"), item("bar")]).unwrap()
    }

    #[test]
    fn a_log_tells_what_each_act_changed() {
        let all = catalog();
        let mut log = ChangeLog::new();
        let mut chest: Container = Container::open(3);
        let put = log.watch("chest", &mut chest, |chest| {
            chest.put_some(&all, Stack::new(ORE, 40))
        });
        assert_eq!(put, 30);
        let trade = [Stack::new(BAR, 2)];
        let traded = log.watch("chest", &mut chest, |chest| {
            chest.trade(&all, &[(ORE, 12)], &trade)
        });
        traded.unwrap();
        // Neither a failure nor a move inside it is a change.
        let failed = log.watch("chest", &mut chest, |chest| chest.take(BAR, 3));
        failed.unwrap_err();
        log.watch("chest", &mut chest, |chest| chest.shift(&all, 0, 1, 1));
        let told: Vec<_> = (log.changes().iter())
            .map(|change| (change.item, change.gained(), change.lost()))
            .collect();
        assert_eq!(told, [(ORE, 30, 0), (ORE, 0, 12), (BAR, 2, 0)]);
        assert_eq!((log.changes()[1].before, log.changes()[1].after), (30, 18));
        log.clear();
        assert!(log.changes().is_empty());
    }

    #[test]
    fn tanks_and_equipment_have_changes_too() {
        let all = catalog();
        let mut log = ChangeLog::new();
        let mut tank = Tank::new(Rule::Any, 100);
        let water = Stack::new(ORE, 60);
        log.watch(1, &mut tank, |tank| tank.put(&all, water))
            .unwrap();
        let mut worn: Equipment = Equipment::new([("hand", Slot::new(Rule::Any, Some(1)))]);
        let mut pack = Container::open(1);
        pack.put(&all, Stack::new(BAR, 1)).unwrap();
        // One act changes both, so one of them is counted by hand.
        let before = pack.counts();
        let equip = |worn: &mut Equipment| worn.equip(&all, "hand", &mut pack, 0);
        log.watch(2, &mut worn, equip).unwrap();
        log.note(3, &before, &pack.counts());
        let change = |who, item, before, after| Change {
            who,
            item,
            before,
            after,
        };
        let want = [
            change(1, ORE, 0, 60),
            change(2, BAR, 0, 1),
            change(3, BAR, 1, 0),
        ];
        assert_eq!(log.changes(), want);
    }
}
