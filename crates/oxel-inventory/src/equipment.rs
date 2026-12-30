//! Equipment: a container whose slots have names.
//!
//! It suits whatever someone wears and holds, and as well the fixed places of
//! a machine or a vehicle. What goes in each slot is up to its [`Rule`], often
//! a [`Rule::Tag`] so that new items only need the tag.
//!
//! [`Rule`]: crate::container::Rule
//! [`Rule::Tag`]: crate::container::Rule::Tag

use serde::{Deserialize, Serialize};

use crate::ItemId;
use crate::container::{Catalog, Container, Slot, Stack, SwapError};

/// Slots with names, in the order the game gave them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Equipment<D = ()> {
    /// The name of each slot.
    names: Vec<String>,
    container: Container<D>,
}

impl<D: Clone + PartialEq> Equipment<D> {
    /// Slots by name.
    pub fn new<N: Into<String>>(slots: impl IntoIterator<Item = (N, Slot<D>)>) -> Self {
        let named = slots.into_iter().map(|(name, slot)| (name.into(), slot));
        let (names, slots) = named.unzip();
        Self {
            names,
            container: Container::fixed(slots),
        }
    }

    /// The index of a slot in [`Self::container`].
    pub fn find(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|other| other == name)
    }

    /// What is in a slot.
    pub fn get(&self, name: &str) -> Option<&Stack<D>> {
        self.container.get(self.find(name)?)
    }

    /// Every slot with its name, in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Slot<D>)> {
        let names = self.names.iter().map(String::as_str);
        names.zip(self.container.slots())
    }

    /// The slots as a container, to count and weigh what is in them.
    pub fn container(&self) -> &Container<D> {
        &self.container
    }

    /// Puts in as many as fit in a slot and returns how many that is, 0 if
    /// there is no such slot.
    pub fn put<K>(&mut self, catalog: &Catalog<K>, name: &str, stack: Stack<D>) -> u64 {
        let slot = self.find(name);
        slot.map_or(0, |slot| self.container.put_in(catalog, slot, stack))
    }

    /// Takes everything out of a slot.
    pub fn take(&mut self, name: &str) -> Option<Stack<D>> {
        self.container.take_from(self.find(name)?, u64::MAX)
    }

    /// Puts what is in slot `from` of `pack` in the slot called `name`, as many
    /// as it holds, and what was there back in `pack`.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such slot, it doesn't take the item or
    /// what was there has no room in `pack`. Nothing changes then.
    pub fn equip<K>(
        &mut self,
        catalog: &Catalog<K>,
        name: &str,
        pack: &mut Container<D>,
        from: usize,
    ) -> Result<(), SwapError> {
        let slot = self.find(name).ok_or(SwapError::NoSlot)?;
        self.container.swap(catalog, slot, pack, from)
    }

    /// Moves what is in the slot called `name` to `pack`.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such slot, it is empty or not all of it
    /// fits in `pack`. Nothing changes then.
    pub fn unequip<K>(
        &mut self,
        catalog: &Catalog<K>,
        name: &str,
        pack: &mut Container<D>,
    ) -> Result<(), SwapError> {
        let slot = self.find(name).ok_or(SwapError::NoSlot)?;
        let stack = self.container.get(slot).ok_or(SwapError::Empty)?;
        pack.put(catalog, stack.clone())?;
        self.container.take_from(slot, u64::MAX);
        Ok(())
    }

    /// Gives every item a new ID: see [`Container::renumber`].
    pub fn renumber(&mut self, id: impl Fn(ItemId) -> Option<ItemId>) {
        self.container.renumber(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::{Item, Rule};

    const HELM: ItemId = ItemId(0);
    const SWORD: ItemId = ItemId(1);
    const ARROW: ItemId = ItemId(2);

    fn catalog() -> Catalog<&'static str> {
        let item = |name: &str, stack, kind| Item {
            name: name.to_owned(),
            weight: 1,
            stack: Some(stack),
            kind,
        };
        let all = Catalog::new(vec![
            item("helm", 1, "head"),
            item("sword", 1, "hand"),
            item("arrow", 20, "quiver"),
        ]);
        all.unwrap().tagged(|item| vec![item.kind.to_owned()])
    }

    fn worn() -> Equipment<u8> {
        let slot = |name: &str, most| (name.to_owned(), Slot::new(Rule::Tag(name.into()), most));
        Equipment::new([
            slot("head", Some(1)),
            slot("hand", Some(1)),
            slot("quiver", None),
        ])
    }

    #[test]
    fn each_slot_takes_what_has_its_tag() {
        let all = catalog();
        let mut worn = worn();
        let mut pack: Container<u8> = Container::open(3);
        for item in [HELM, SWORD, ARROW] {
            pack.put(&all, Stack::new(item, 1)).unwrap();
        }
        for (name, from, error) in [
            ("tail", 0, SwapError::NoSlot),
            ("hand", 0, SwapError::Refused(HELM)),
            ("hand", 9, SwapError::Empty),
        ] {
            let before = (worn.clone(), pack.clone());
            assert_eq!(worn.equip(&all, name, &mut pack, from), Err(error));
            assert_eq!((worn.clone(), pack.clone()), before);
        }
        for (name, from) in [("head", 0), ("hand", 1), ("quiver", 2)] {
            worn.equip(&all, name, &mut pack, from).unwrap();
        }
        assert!(pack.is_empty());
        assert_eq!(worn.container().weight(&all), 3);
        let names: Vec<_> = worn.iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["head", "hand", "quiver"]);
        // More arrows go on top of those in the quiver.
        pack.put(&all, Stack::new(ARROW, 20)).unwrap();
        worn.equip(&all, "quiver", &mut pack, 0).unwrap();
        assert_eq!(worn.get("quiver"), Some(&Stack::new(ARROW, 20)));
        assert_eq!(pack.count(ARROW), 1);
        let text = ron::to_string(&worn).unwrap();
        assert_eq!(ron::from_str::<Equipment<u8>>(&text).unwrap(), worn);
    }

    #[test]
    fn a_filter_counts_there_too() {
        let all = catalog();
        let belt = Slot {
            filter: Some(Rule::Only(vec![SWORD])),
            ..Slot::new(Rule::Any, None)
        };
        let mut worn: Equipment<u8> = Equipment::new([("belt", belt)]);
        let mut pack: Container<u8> = Container::open(2);
        for (from, item, equips) in [(0, HELM, Err(SwapError::Refused(HELM))), (1, SWORD, Ok(()))] {
            pack.put_in(&all, from, Stack::new(item, 1));
            assert_eq!(worn.equip(&all, "belt", &mut pack, from), equips);
        }
        worn.unequip(&all, "belt", &mut pack).unwrap();
        for (item, count) in [(ARROW, 0), (SWORD, 1)] {
            assert_eq!(worn.put(&all, "belt", Stack::new(item, 1)), count);
        }
    }

    #[test]
    fn another_sword_changes_places_with_the_first() {
        let all = catalog();
        let mut worn = worn();
        let mut pack: Container<u8> = Container::open(1);
        let old = Stack {
            data: Some(9),
            ..Stack::new(SWORD, 1)
        };
        assert_eq!(worn.put(&all, "hand", old), 1);
        assert_eq!(worn.put(&all, "hand", old), 0);
        pack.put(&all, Stack::new(SWORD, 1)).unwrap();
        worn.equip(&all, "hand", &mut pack, 0).unwrap();
        assert_eq!(worn.get("hand"), Some(&Stack::new(SWORD, 1)));
        assert_eq!(pack.get(0), Some(&old));
        // The pack is full, so the sword stays in hand.
        let before = (worn.clone(), pack.clone());
        for (name, error) in [
            ("hand", SwapError::NoRoom),
            ("head", SwapError::Empty),
            ("tail", SwapError::NoSlot),
        ] {
            assert_eq!(worn.unequip(&all, name, &mut pack), Err(error));
            assert_eq!((worn.clone(), pack.clone()), before);
        }
        pack.take(SWORD, 1).unwrap();
        worn.unequip(&all, "hand", &mut pack).unwrap();
        assert_eq!((worn.take("hand"), pack.count(SWORD)), (None, 1));
    }
}
