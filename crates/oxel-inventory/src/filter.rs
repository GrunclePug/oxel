//! Filters: what a player picks for a slot, a conveyor or a machine.

use serde::{Deserialize, Serialize};

use crate::ItemId;
use crate::container::Catalog;

/// Items picked one by one, and whole groups of them by their
/// [tags](Catalog::tagged). While nothing is picked, everything goes through.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// In order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    items: Vec<ItemId>,
    /// In order. A save keeps them, so an item that gets such a tag later counts
    /// as picked too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
}

impl Filter {
    /// Only these items.
    pub fn items(items: impl IntoIterator<Item = ItemId>) -> Self {
        let mut items: Vec<ItemId> = items.into_iter().collect();
        items.sort_unstable();
        items.dedup();
        Self {
            items,
            tags: Vec::new(),
        }
    }

    /// Only items with this tag.
    pub fn tag(tag: &str) -> Self {
        Self {
            items: Vec::new(),
            tags: vec![tag.to_owned()],
        }
    }

    /// Whether nothing is picked.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.tags.is_empty()
    }

    /// Picks an item, or no longer. Returns whether it is picked now.
    pub fn toggle(&mut self, item: ItemId) -> bool {
        toggle(&mut self.items, item)
    }

    /// The same for everything with a tag.
    pub fn toggle_tag(&mut self, tag: &str) -> bool {
        toggle(&mut self.tags, tag.to_owned())
    }

    /// Whether this very item is picked, and not only a tag of it.
    pub fn has(&self, item: ItemId) -> bool {
        self.items.contains(&item)
    }

    /// Whether this tag is picked.
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|picked| picked == tag)
    }

    /// Whether an item is picked, itself or by a tag.
    pub fn names<K>(&self, catalog: &Catalog<K>, item: ItemId) -> bool {
        self.has(item) || catalog.tags(item).iter().any(|tag| self.has_tag(tag))
    }

    /// Whether an item goes through.
    pub fn takes<K>(&self, catalog: &Catalog<K>, item: ItemId) -> bool {
        self.is_empty() || self.names(catalog, item)
    }

    /// Every item that is picked, itself or by a tag, in order.
    pub fn picked<K>(&self, catalog: &Catalog<K>) -> impl Iterator<Item = ItemId> {
        let items = catalog.iter().map(|(id, _)| id);
        items.filter(|&id| self.names(catalog, id))
    }

    /// Gives every item a new ID, for a save from before the catalog changed.
    /// Items that `id` knows nothing of are no longer picked.
    pub fn renumber(&mut self, id: impl Fn(ItemId) -> Option<ItemId>) {
        let items = self.items.iter().filter_map(|&item| id(item));
        let tags = std::mem::take(&mut self.tags);
        *self = Self {
            tags,
            ..Self::items(items)
        };
    }
}

/// Puts something in a sorted list, or takes it out. Returns whether it is in now.
fn toggle<T: Ord>(list: &mut Vec<T>, one: T) -> bool {
    match list.binary_search(&one) {
        Ok(at) => {
            list.remove(at);
            false
        }
        Err(at) => {
            list.insert(at, one);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::{Container, Item, Rule, Slot, Stack};

    const COAL: ItemId = ItemId(0);
    const COPPER: ItemId = ItemId(1);
    const IRON: ItemId = ItemId(2);
    const BAR: ItemId = ItemId(3);

    fn catalog() -> Catalog<&'static str> {
        let item = |(name, kind): (&str, _)| Item {
            name: name.to_owned(),
            weight: 1,
            stack: None,
            kind,
        };
        let all = [
            ("coal", "fuel"),
            ("copper", "ore"),
            ("iron", "ore"),
            ("bar", ""),
        ];
        let all = Catalog::new(all.map(item).into()).unwrap();
        all.tagged(|item| vec![item.kind.to_owned()])
    }

    #[test]
    fn items_and_tags_are_picked_together() {
        let all = catalog();
        let mut filter = Filter::default();
        let takes = |filter: &Filter| {
            let ids = [COAL, COPPER, IRON, BAR];
            ids.map(|id| filter.takes(&all, id))
        };
        assert_eq!(takes(&filter), [true; 4], "nothing is picked yet");
        assert_eq!(filter.picked(&all).count(), 0);
        assert!(filter.toggle_tag("ore"));
        assert_eq!(takes(&filter), [false, true, true, false]);
        assert!(filter.toggle(COAL) && filter.toggle(COPPER));
        assert_eq!(takes(&filter), [true, true, true, false]);
        assert_eq!(
            filter.picked(&all).collect::<Vec<_>>(),
            [COAL, COPPER, IRON]
        );
        assert!(filter.has(COPPER) && !filter.has(IRON) && filter.names(&all, IRON));
        // Without its group an item that was picked by itself stays.
        assert!(!filter.toggle_tag("ore"));
        assert_eq!(takes(&filter), [true, true, false, false]);
        assert!(!filter.toggle(COAL) && !filter.toggle(COPPER));
        assert!(filter.is_empty());
        assert_eq!(filter, Filter::default());
    }

    #[test]
    fn a_slot_can_be_kept_for_a_filter() {
        let all = catalog();
        let mut chest: Container = Container::fixed(vec![Slot::new(Rule::Any, None)]);
        let mut filter = Filter::tag("ore");
        filter.toggle(COAL);
        assert!(chest.set_filter(0, Some(Rule::Filter(filter))));
        assert!(chest.put(&all, Stack::new(BAR, 1)).is_err());
        assert!(chest.put(&all, Stack::new(IRON, 1)).is_ok());
        assert_eq!(chest.slots()[0].only(&all), None, "there are several");
        chest.set_filter(0, Some(Rule::Filter(Filter::tag("fuel"))));
        assert_eq!(chest.slots()[0].only(&all), Some(COAL));
        chest.set_filter(0, Some(Rule::Filter(Filter::default())));
        assert!(chest.slots()[0].takes(&all, BAR), "nothing is picked");
    }

    #[test]
    fn a_save_with_other_numbers_keeps_what_was_picked() {
        let mut filter = Filter::items([IRON, COAL, IRON]);
        filter.toggle_tag("ore");
        // Coal and iron changed places, and copper is gone.
        let now = |item| match item {
            COAL => Some(IRON),
            IRON => Some(COAL),
            _ => None,
        };
        filter.renumber(now);
        assert_eq!(filter, {
            let mut same = Filter::items([COAL, IRON]);
            same.toggle_tag("ore");
            same
        });
        let ron = "(rule:Any,filter:Some(Filter((items:[(1)]))))";
        let slot: Slot = ron::from_str(ron).unwrap();
        assert_eq!(slot.filter, Some(Rule::Filter(Filter::items([COPPER]))));
        let mut chest: Container = Container::fixed(vec![slot]);
        chest.renumber(now);
        assert_eq!(chest.slots()[0].filter, None, "nothing of it is left");
        chest.set_filter(0, Some(Rule::Filter(Filter::tag("ore"))));
        chest.renumber(now);
        assert!(chest.slots()[0].filter.is_some(), "a tag stays");
    }
}
