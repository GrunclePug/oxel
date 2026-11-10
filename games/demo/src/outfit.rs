//! What the player wears and holds (SPEC 5.18): her travel clothes as items
//! in equipment slots, each putting on one of her body's garments, and a
//! staff that hangs from her left hand. Taking an item off puts it in her
//! pack and draws her without it.

use std::sync::LazyLock;

use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    Equipment, Garments, Held, Inventory, ItemDef, ItemError, ItemId, ItemTable, Stack,
};
use serde::{Deserialize, Serialize};

use crate::assets;

/// The kinds of the demo's items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// Worn on the body.
    Clothing,
    /// Held in a hand.
    Tool,
}

/// Her dress: the chest slot, with sleeves.
pub const DRESS: ItemId = ItemId(1);
/// Her leggings.
pub const LEGGINGS: ItemId = ItemId(2);
/// Her boots.
pub const BOOTS: ItemId = ItemId(3);
/// A walking staff, held in her left hand.
pub const STAFF: ItemId = ItemId(4);

/// The equipment slots, in order.
pub const SLOTS: [&str; 4] = ["chest", "legs", "feet", "hand_l"];

/// The bone the staff hangs from.
pub const STAFF_BONE: &str = "hand_l";

fn clothing(slot: &str, garment: &str) -> ItemDef<Kind> {
    ItemDef {
        max_stack: 1,
        weight: 500,
        slots: vec![slot.into()],
        kind: Kind::Clothing,
        garments: vec![garment.into()],
        held: None,
    }
}

/// The demo's item table.
pub static ITEMS: LazyLock<ItemTable<Kind>> = LazyLock::new(|| {
    ItemTable::new([
        (DRESS, clothing("chest", "dress")),
        (LEGGINGS, clothing("legs", "leggings")),
        (BOOTS, clothing("feet", "boots")),
        (
            STAFF,
            ItemDef {
                max_stack: 1,
                weight: 1200,
                slots: vec!["hand_l".into()],
                kind: Kind::Tool,
                garments: Vec::new(),
                held: Some(Held {
                    model: assets::model::STAFF,
                    bone: STAFF_BONE.into(),
                    // Through her fist, upright while she idles: the
                    // inverse of `hand_l`'s idle rotation in body axes,
                    // measured with `oxel_render::HeldPoser` (tests/outfit.rs).
                    pos: DVec3::new(0.0, 0.08, 0.0),
                    rot: DQuat::from_xyzw(-0.855813, 0.147251, -0.390442, -0.305706).normalize(),
                }),
            },
        ),
    ])
    .expect("the demo's items are valid")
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
