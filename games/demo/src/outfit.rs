//! What the player wears and holds: her travel clothes as items
//! in equipment slots, each putting on one of her body's garments, and a
//! staff that hangs from her left hand. Taking an item off puts it in her
//! pack and draws her without it.

use std::sync::LazyLock;

use oxel_core::Garments;
use oxel_inventory::{
    Catalog, Container, Equipment, Held, ItemId, Look, Rule, Slot, Stack, SwapError,
};
use serde::{Deserialize, Serialize};

use crate::assets;

/// What the demo knows about an item.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    /// The equipment slot that takes it, if any.
    pub slot: Option<&'static str>,
    /// What it looks like there.
    pub look: Look,
}

/// Her dress: the chest slot, with sleeves.
pub const DRESS: ItemId = ItemId(0);
/// Her leggings.
pub const LEGGINGS: ItemId = ItemId(1);
/// Her boots.
pub const BOOTS: ItemId = ItemId(2);
/// A walking staff, held in her left hand.
pub const STAFF: ItemId = ItemId(3);
/// The welcome token the guide gives (`token` in the story).
pub const TOKEN: ItemId = ItemId(4);

/// The ID of a story item name.
pub fn story_item(name: &str) -> Option<ItemId> {
    ITEMS.find(name)
}

/// The equipment slots, in order. Each takes the items tagged with its name.
pub const SLOTS: [&str; 4] = ["chest", "legs", "feet", "hand_l"];

/// How many slots her pack has.
const PACK: usize = 8;

/// The bone the staff hangs from.
pub const STAFF_BONE: &str = "hand_l";

/// The demo's items, from the same declarations used by asset validation.
pub static ITEMS: LazyLock<Catalog<Kind>> = LazyLock::new(|| {
    let kind = |slot, look| Kind { slot, look };
    Catalog::new(crate::item_names::definitions(assets::model::STAFF, kind))
        .expect("the demo items are valid")
        .tagged(|item| item.kind.slot.map(String::from).into_iter().collect())
});

/// What she wears and carries: equipment slots, and a pack for what she
/// takes off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outfit {
    /// The slots.
    pub equipment: Equipment,
    /// Her pack.
    pub pack: Container,
}

impl Default for Outfit {
    /// Her travel clothes on, the staff in her pack.
    fn default() -> Self {
        let mut outfit = Self::empty();
        for (item, slot) in [(DRESS, "chest"), (LEGGINGS, "legs"), (BOOTS, "feet")] {
            outfit.equipment.put(&ITEMS, slot, Stack::new(item, 1));
        }
        outfit.pack.put_in(&ITEMS, 0, Stack::new(STAFF, 1));
        outfit
    }
}

impl Outfit {
    /// Nothing on and nothing in her pack.
    fn empty() -> Self {
        let slot = |name: &str| (name.to_owned(), Slot::new(Rule::Tag(name.into()), Some(1)));
        Self {
            equipment: Equipment::new(SLOTS.map(slot)),
            pack: Container::open(PACK),
        }
    }

    /// Takes off what is in `slot`, or puts on the first item in the pack
    /// that fits it.
    ///
    /// # Errors
    ///
    /// Why neither can happen (the slot is empty and nothing in the pack
    /// fits it, or the pack is full); nothing changes then.
    pub fn toggle(&mut self, slot: &str) -> Result<(), SwapError> {
        let Self { equipment, pack } = self;
        if equipment.get(slot).is_some() {
            return equipment.unequip(&ITEMS, slot, pack);
        }
        let mut from = 0..pack.slots().len();
        let equipped = from.any(|from| equipment.equip(&ITEMS, slot, pack, from).is_ok());
        equipped.then_some(()).ok_or(SwapError::Empty)
    }

    /// The garments she wears, over her body's garment list.
    pub fn garments(&self) -> Garments {
        let body = usize::try_from(assets::body::WOMAN.0)
            .ok()
            .and_then(|i| crate::ASSETS.bodies.get(i));
        body.map_or(Garments::NONE, |b| {
            (self.equipment).garments(&ITEMS, |kind| &kind.look, &b.garments)
        })
    }

    /// The models her equipment hangs from her body, each with its slot.
    pub fn held(&self) -> Vec<(&str, &Held)> {
        self.equipment.held(&ITEMS, |kind| &kind.look)
    }
}

/// An outfit in saves of version 1, whose items counted from 1.
#[derive(Deserialize)]
pub(crate) struct OutfitV1 {
    equipment: EquipmentV1,
    pack: PackV1,
}

#[derive(Deserialize)]
struct EquipmentV1 {
    slots: Vec<SlotV1>,
}

#[derive(Deserialize)]
struct SlotV1 {
    name: String,
    item: Option<Stack>,
}

#[derive(Deserialize)]
struct PackV1 {
    slots: Vec<Option<Stack>>,
}

impl From<OutfitV1> for Outfit {
    fn from(old: OutfitV1) -> Self {
        let stack = |old: Stack| Stack {
            item: ItemId(old.item.0.saturating_sub(1)),
            ..old
        };
        let mut outfit = Self::empty();
        for slot in old.equipment.slots {
            if let Some(item) = slot.item {
                outfit.equipment.put(&ITEMS, &slot.name, stack(item));
            }
        }
        for (slot, item) in old.pack.slots.into_iter().enumerate() {
            if let Some(item) = item {
                outfit.pack.put_in(&ITEMS, slot, stack(item));
            }
        }
        outfit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn story_validation_uses_the_item_declarations() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut catalog = oxel_quests::story::Catalog {
            items: ITEMS.iter().map(|(_, item)| item.name.clone()).collect(),
            npcs: [1].into(),
        };
        assert!(oxel_quests::story::Story::load(&root, &catalog).is_ok());
        // Removing the declaration removes its build catalog entry too.
        catalog.items.remove("token");
        let error = oxel_quests::story::Story::load(&root, &catalog).unwrap_err();
        assert!(error.contains("unknown item token"), "{error}");
    }

    /// The named constants agree with the items' names, and every slot has
    /// something to go in it.
    #[test]
    fn item_names_match_the_catalog() {
        let named = [
            ("dress", DRESS),
            ("leggings", LEGGINGS),
            ("boots", BOOTS),
            ("staff", STAFF),
            ("token", TOKEN),
        ];
        assert_eq!(ITEMS.len(), named.len());
        for (name, id) in named {
            assert_eq!(story_item(name), Some(id));
        }
        assert_eq!(story_item("gift"), None);
        for slot in SLOTS {
            let rule = Rule::Tag(slot.to_owned());
            assert!(ITEMS.iter().any(|(id, _)| ITEMS.takes(&rule, id)), "{slot}");
        }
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
        assert!(outfit.held().is_empty());
        outfit.toggle("chest").expect("the dress comes off");
        let dress = woman
            .garments
            .iter()
            .position(|g| g == "dress")
            .expect("she has a dress");
        assert!(!outfit.garments().contains(dress));
        assert_eq!(outfit.garments().0.count_ones(), 2);
        outfit.toggle("hand_l").expect("the staff goes in her hand");
        assert_eq!(outfit.held().len(), 1);
        outfit.toggle("chest").expect("the dress goes back on");
        outfit.toggle("hand_l").expect("the staff goes back");
        assert_eq!(outfit, Outfit::default());
    }

    /// Every place in an old outfit has the same item in the new one.
    #[test]
    fn an_old_outfit_keeps_its_places() {
        let old = "(equipment: (slots: [(name: \"chest\", item: None), (name: \"legs\", item: Some((item: (2), count: 1, data: None))), (name: \"feet\", item: None), (name: \"hand_l\", item: Some((item: (4), count: 1, data: None)))]), pack: (slots: [None, Some((item: (5), count: 7, data: None)), Some((item: (1), count: 1, data: None)), None, None, None, None, Some((item: (3), count: 1, data: None))], fixed: true, max_weight: None))";
        let outfit = Outfit::from(ron::from_str::<OutfitV1>(old).unwrap());
        let worn: Vec<_> = SLOTS.map(|slot| outfit.equipment.get(slot).copied()).into();
        let one = |item| Some(Stack::new(item, 1));
        assert_eq!(worn, [None, one(LEGGINGS), None, one(STAFF)]);
        let mut pack = [None; PACK];
        pack[1] = Some(Stack::new(TOKEN, 7));
        pack[2] = one(DRESS);
        pack[7] = one(BOOTS);
        let packed: Vec<_> = (outfit.pack.slots().iter())
            .map(|slot| slot.stack)
            .collect();
        assert_eq!(packed, pack);
    }
}
