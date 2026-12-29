//! Tanks: fluids by the amount, one at a time.
//!
//! A fluid is an item of a [`Catalog`] and its amount is in whatever unit the
//! game counts, such as millilitres. Its weight and stacks don't matter here.
//! As with a container, whatever can fail changes nothing when it does.

use serde::{Deserialize, Serialize};

use crate::ItemId;
use crate::container::{Catalog, NoRoom, Rule, Stack, TradeError};

/// A place for one fluid at a time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tank {
    /// What goes in.
    #[serde(default)]
    rule: Rule,
    /// The most it holds.
    capacity: u64,
    /// What is in it, never an amount of 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    held: Option<Stack>,
}

impl Tank {
    /// An empty tank.
    pub fn new(rule: Rule, capacity: u64) -> Self {
        Self {
            rule,
            capacity,
            held: None,
        }
    }

    /// What goes in.
    pub fn rule(&self) -> &Rule {
        &self.rule
    }

    /// The most it holds.
    pub fn capacity(&self) -> u64 {
        self.capacity
    }

    /// Changes the most it holds. What is in it stays.
    pub fn set_capacity(&mut self, capacity: u64) {
        self.capacity = capacity;
    }

    /// The fluid in it and how much there is.
    pub fn get(&self) -> Option<Stack> {
        self.held
    }

    /// How much is in it.
    pub fn amount(&self) -> u64 {
        self.held.map_or(0, |held| held.count)
    }

    /// How much of `fluid` is in it.
    pub fn count(&self, fluid: ItemId) -> u64 {
        let held = self.held.filter(|held| held.item == fluid);
        held.map_or(0, |held| held.count)
    }

    /// Whether there is nothing in it.
    pub fn is_empty(&self) -> bool {
        self.held.is_none()
    }

    /// How much more of `fluid` fits.
    pub fn room<K>(&self, catalog: &Catalog<K>, fluid: ItemId) -> u64 {
        self.space(catalog, fluid, false)
    }

    fn space<K>(&self, catalog: &Catalog<K>, fluid: ItemId, made: bool) -> u64 {
        let known = catalog.get(fluid).is_some();
        let goes = catalog.takes(&self.rule, fluid) || made && self.rule == Rule::Output;
        let same = self.held.is_none_or(|held| held.item == fluid);
        if known && goes && same {
            self.capacity.saturating_sub(self.amount())
        } else {
            0
        }
    }

    /// Adds a fluid that is known to fit.
    fn fill(&mut self, fluid: Stack) {
        if fluid.count == 0 {
            return;
        }
        let count = self.amount() + fluid.count;
        self.held = Some(Stack { count, ..fluid });
    }

    /// Puts all of `fluid` in.
    ///
    /// # Errors
    ///
    /// Returns an error if it doesn't all fit.
    pub fn put<K>(&mut self, catalog: &Catalog<K>, fluid: Stack) -> Result<(), NoRoom> {
        if self.space(catalog, fluid.item, false) < fluid.count {
            return Err(NoRoom);
        }
        self.fill(fluid);
        Ok(())
    }

    /// Puts in what a machine made, which may go to a tank with
    /// [`Rule::Output`].
    ///
    /// # Errors
    ///
    /// Returns an error if it doesn't all fit.
    pub fn make<K>(&mut self, catalog: &Catalog<K>, fluid: Stack) -> Result<(), NoRoom> {
        if self.space(catalog, fluid.item, true) < fluid.count {
            return Err(NoRoom);
        }
        self.fill(fluid);
        Ok(())
    }

    /// Puts in as much as fits and returns how much that is.
    pub fn put_some<K>(&mut self, catalog: &Catalog<K>, fluid: Stack) -> u64 {
        let count = fluid.count.min(self.room(catalog, fluid.item));
        self.fill(Stack { count, ..fluid });
        count
    }

    /// Takes `amount` of `fluid` out.
    ///
    /// # Errors
    ///
    /// Returns an error if there is less.
    pub fn take(&mut self, fluid: ItemId, amount: u64) -> Result<(), TradeError> {
        if self.count(fluid) < amount {
            return Err(TradeError::Lacks(fluid));
        }
        self.take_some(amount);
        Ok(())
    }

    /// Takes up to `amount` of whatever is in it.
    pub fn take_some(&mut self, amount: u64) -> Option<Stack> {
        let held = self.held.as_mut()?;
        let count = held.count.min(amount);
        let out = Stack { count, ..*held };
        held.count -= count;
        self.held.take_if(|held| held.count == 0);
        (count > 0).then_some(out)
    }

    /// Moves `amount` of `fluid` to `other`, or none.
    ///
    /// # Errors
    ///
    /// Returns an error if there is less or it doesn't all fit.
    pub fn pour<K>(
        &mut self,
        catalog: &Catalog<K>,
        other: &mut Self,
        fluid: ItemId,
        amount: u64,
    ) -> Result<(), TradeError> {
        if self.count(fluid) < amount {
            return Err(TradeError::Lacks(fluid));
        }
        other.put(catalog, Stack::new(fluid, amount))?;
        self.take_some(amount);
        Ok(())
    }

    /// Moves up to `amount` of whatever is in it to `other`, as much as fits
    /// there, and returns how much that is.
    pub fn pour_some<K>(&mut self, catalog: &Catalog<K>, other: &mut Self, amount: u64) -> u64 {
        let Some(held) = self.held else {
            return 0;
        };
        let count = held.count.min(amount);
        let moved = other.put_some(catalog, Stack { count, ..held });
        self.take_some(moved);
        moved
    }

    /// Gives its fluid a new ID, for a save from before the catalog changed. A
    /// fluid that `id` knows nothing of is lost.
    pub fn renumber(&mut self, id: impl Fn(ItemId) -> Option<ItemId>) {
        if let Rule::Only(items) = &mut self.rule {
            *items = items.iter().filter_map(|&item| id(item)).collect();
        }
        self.held = self.held.and_then(|held| {
            let item = id(held.item)?;
            Some(Stack { item, ..held })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::Item;

    const WATER: ItemId = ItemId(0);
    const OIL: ItemId = ItemId(1);

    fn catalog() -> Catalog<()> {
        let fluid = |name: &str| Item {
            name: name.to_owned(),
            weight: 1,
            stack: Some(1),
            kind: (),
        };
        let all = Catalog::new(vec![fluid("water"), fluid("oil")]).unwrap();
        all.tagged(|item| match item.name.as_str() {
            "oil" => vec!["fuel".to_owned()],
            _ => Vec::new(),
        })
    }

    #[test]
    fn a_tank_holds_one_fluid_up_to_its_capacity() {
        let all = catalog();
        let mut tank = Tank::new(Rule::Any, 1_000);
        tank.put(&all, Stack::new(OIL, 0)).unwrap();
        assert!(tank.is_empty());
        tank.put(&all, Stack::new(WATER, 700)).unwrap();
        assert_eq!((tank.room(&all, WATER), tank.room(&all, OIL)), (300, 0));
        assert_eq!(tank.put(&all, Stack::new(WATER, 301)), Err(NoRoom));
        assert_eq!(tank.put_some(&all, Stack::new(WATER, 301)), 300);
        assert_eq!(tank.put_some(&all, Stack::new(OIL, 1)), 0);
        assert_eq!(tank.put(&all, Stack::new(ItemId(9), 1)), Err(NoRoom));
        assert_eq!(tank.take(OIL, 1), Err(TradeError::Lacks(OIL)));
        assert_eq!(tank.take(WATER, 1_001), Err(TradeError::Lacks(WATER)));
        tank.take(WATER, 400).unwrap();
        // Empty again, it takes anything.
        assert_eq!(tank.take_some(u64::MAX), Some(Stack::new(WATER, 600)));
        assert_eq!(tank.take_some(1), None);
        assert_eq!(tank.room(&all, OIL), 1_000);
        // One that shrank keeps what is in it.
        tank.put(&all, Stack::new(OIL, 900)).unwrap();
        tank.set_capacity(500);
        assert_eq!((tank.amount(), tank.room(&all, OIL)), (900, 0));
    }

    #[test]
    fn pouring_goes_by_the_rules_of_the_other_tank() {
        let all = catalog();
        let mut well = Tank::new(Rule::Output, 500);
        assert_eq!(well.put(&all, Stack::new(OIL, 1)), Err(NoRoom));
        well.make(&all, Stack::new(OIL, 500)).unwrap();
        let mut burner = Tank::new(Rule::Tag("fuel".to_owned()), 200);
        assert_eq!(burner.put(&all, Stack::new(WATER, 1)), Err(NoRoom));
        let before = (well.clone(), burner.clone());
        for (fluid, amount, error) in [
            (OIL, 201, TradeError::NoRoom),
            (OIL, 501, TradeError::Lacks(OIL)),
            (WATER, 1, TradeError::Lacks(WATER)),
        ] {
            let poured = well.pour(&all, &mut burner, fluid, amount);
            assert_eq!(poured, Err(error));
            assert_eq!((well.clone(), burner.clone()), before);
        }
        well.pour(&all, &mut burner, OIL, 150).unwrap();
        assert_eq!(well.pour_some(&all, &mut burner, u64::MAX), 50);
        assert_eq!((well.count(OIL), burner.count(OIL)), (300, 200));
        assert_eq!(burner.pour_some(&all, &mut well, 10), 0);
    }

    #[test]
    fn a_save_reads_back_and_follows_a_new_catalog() {
        let all = catalog();
        let mut tank = Tank::new(Rule::Only(vec![WATER, OIL]), 10);
        let empty = tank.clone();
        tank.put(&all, Stack::new(OIL, 4)).unwrap();
        for tank in [&empty, &tank] {
            let text = ron::to_string(tank).unwrap();
            assert_eq!(&ron::from_str::<Tank>(&text).unwrap(), tank);
        }
        tank.renumber(|id| (id == OIL).then_some(ItemId(7)));
        assert_eq!(tank.get(), Some(Stack::new(ItemId(7), 4)));
        assert_eq!(tank.rule(), &Rule::Only(vec![ItemId(7)]));
        tank.renumber(|_| None);
        assert!(tank.is_empty());
    }
}
