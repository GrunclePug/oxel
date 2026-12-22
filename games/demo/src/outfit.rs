//! What the player wears and holds: her travel clothes as items
//! in equipment slots, each putting on one of her body's garments, and a
//! staff that hangs from her left hand. Taking an item off puts it in her
//! pack and draws her without it.

use std::sync::LazyLock;

use oxel_core::Garments;
use oxel_inventory::{Equipment, Inventory, ItemError, ItemId, ItemTable, Stack};
use serde::{Deserialize, Serialize};

use crate::assets;

/// The kinds of the demo's items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// Worn on the body.
    Clothing,
    /// Held in a hand.
    Tool,
    /// Kept in the pack.
    Keepsake,
}

/// Her dress: the chest slot, with sleeves.
pub const DRESS: ItemId = ItemId(1);
/// Her leggings.
pub const LEGGINGS: ItemId = ItemId(2);
/// Her boots.
pub const BOOTS: ItemId = ItemId(3);
/// A walking staff, held in her left hand.
pub const STAFF: ItemId = ItemId(4);
/// The welcome token the guide gives (`token` in the story).
pub const TOKEN: ItemId = ItemId(5);

/// The table ID of a story item name, from the game's item declarations.
pub fn story_item(name: &str) -> Option<ItemId> {
    crate::item_names::ITEM_NAMES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, id)| ItemId(*id))
}

/// The equipment slots, in order.
pub const SLOTS: [&str; 4] = ["chest", "legs", "feet", "hand_l"];

/// The bone the staff hangs from.
pub const STAFF_BONE: &str = "hand_l";

/// The demo's item table, built from the same declarations used by asset validation.
pub static ITEMS: LazyLock<ItemTable<Kind>> = LazyLock::new(|| {
    ItemTable::new(
        crate::item_names::definitions(
            Kind::Clothing,
            Kind::Tool,
            Kind::Keepsake,
            assets::model::STAFF,
        )
        .into_iter()
        .map(|(_, id, def)| (id, def)),
    )
    .expect("the demo items are valid")
});

/// What she wears and carries: equipment slots, and a pack for what she
/// takes off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outfit {
    /// The slots.
    pub equipment: Equipment<()>,
    /// Her pack.
    pub pack: Inventory<()>,
}

impl Default for Outfit {
    /// Her travel clothes on, the staff in her pack.
    fn default() -> Self {
        let mut pack = Inventory::fixed(8, None);
        let mut equipment = Equipment::new(&SLOTS);
        for (item, slot) in [(DRESS, "chest"), (LEGGINGS, "legs"), (BOOTS, "feet")] {
            pack.add(&ITEMS, Stack::new(item, 1))
                .expect("an empty pack holds it");
            equipment
                .equip(&ITEMS, slot, &mut pack, 0)
                .expect("the item fits its slot");
        }
        pack.add(&ITEMS, Stack::new(STAFF, 1))
            .expect("an empty pack holds it");
        Self { equipment, pack }
    }
}

impl Outfit {
    /// Takes off what is in `slot`, or puts on the first item in the pack
    /// that fits it.
    ///
    /// # Errors
    ///
    /// Why neither can happen (the slot is empty and nothing in the pack
    /// fits it, or the pack is full); nothing changes then.
    pub fn toggle(&mut self, slot: &str) -> Result<(), ItemError> {
        if self.equipment.get(slot).is_some() {
            self.equipment.unequip(&ITEMS, slot, &mut self.pack)
        } else {
            let fits = |item: ItemId| {
                ITEMS
                    .get(item)
                    .is_ok_and(|d| d.slots.iter().any(|s| s == slot))
            };
            match self
                .pack
                .slots()
                .iter()
                .position(|s| s.as_ref().is_some_and(|s| fits(s.item)))
            {
                Some(from) => self.equipment.equip(&ITEMS, slot, &mut self.pack, from),
                None => Err(ItemError::NothingEquipped(slot.to_string())),
            }
        }
    }

    /// The garments she wears, over her body's garment list.
    pub fn garments(&self) -> Garments {
        let body = usize::try_from(assets::body::WOMAN.0)
            .ok()
            .and_then(|i| crate::ASSETS.bodies.get(i));
        body.map_or(Garments::NONE, |b| {
            self.equipment.garments(&ITEMS, &b.garments)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn story_validation_uses_the_item_declarations() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut catalog = oxel_quests::story::Catalog {
            items: crate::item_names::ITEM_NAMES
                .iter()
                .map(|(name, _)| (*name).into())
                .collect(),
            npcs: [1].into(),
        };
        assert!(oxel_quests::story::Story::load(&root, &catalog).is_ok());
        // Removing the declaration removes its build catalog entry too.
        catalog.items.remove("token");
        let error = oxel_quests::story::Story::load(&root, &catalog).unwrap_err();
        assert!(error.contains("unknown item token"), "{error}");
    }

    /// Every story item name maps to the item with that ID in the table, and
    /// the named constants agree with the names.
    #[test]
    fn story_item_names_match_the_table() {
        let ids: Vec<u32> = crate::item_names::ITEM_NAMES
            .iter()
            .map(|(_, id)| *id)
            .collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len());
        for id in &ids {
            assert!(ITEMS.get(ItemId(*id)).is_ok(), "{id}");
        }
        assert!(ITEMS.get(ItemId(ids.iter().max().unwrap() + 1)).is_err());
        for (name, id) in [
            ("dress", DRESS),
            ("leggings", LEGGINGS),
            ("boots", BOOTS),
            ("staff", STAFF),
            ("token", TOKEN),
        ] {
            assert_eq!(story_item(name), Some(id));
        }
        assert_eq!(story_item("gift"), None);
    }

    /// She starts in her body's own outfit, and each slot takes its item
    /// off and puts it back.
    #[test]
    fn toggling_takes_off_and_puts_back() {
        let woman = &crate::ASSETS.bodies[0];
        let travel = woman
            .outfit_garments(woman.outfit.as_deref())
            .expect("her outfit exists");
        let mut outfit = Outfit::default();
        assert_eq!(outfit.garments(), Garments(travel));
        assert!(outfit.equipment.held(&ITEMS).is_empty());
        outfit.toggle("chest").expect("the dress comes off");
        let dress = woman
            .garments
            .iter()
            .position(|g| g == "dress")
            .expect("she has a dress");
        assert!(!outfit.garments().contains(dress));
        assert_eq!(outfit.garments().0.count_ones(), 2);
        outfit.toggle("hand_l").expect("the staff goes in her hand");
        assert_eq!(outfit.equipment.held(&ITEMS).len(), 1);
        outfit.toggle("chest").expect("the dress goes back on");
        outfit.toggle("hand_l").expect("the staff goes back");
        assert_eq!(outfit, Outfit::default());
    }
}
