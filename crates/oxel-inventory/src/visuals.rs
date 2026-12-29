//! What equipped items look like on a body: the garments they put on and the
//! models that hang from its bones.

use oxel_core::Garments;
use oxel_core::glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::container::{Catalog, Slot};
use crate::equipment::Equipment;

/// What an item looks like on whoever equips it. A game keeps it in the kind
/// of its items.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// The names of the garments it puts on the body.
    pub garments: Vec<String>,
    /// The model it hangs from a bone, such as a weapon or a torch in a hand.
    pub held: Option<Held>,
}

/// A model that hangs from one of the body's bones. The game draws it as an
/// [`oxel_core::Attached`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Held {
    /// The model.
    pub model: oxel_asset::ModelId,
    /// The bone it hangs from, such as `hand_r`.
    pub bone: String,
    /// Its position in the bone's frame, in metres.
    pub pos: DVec3,
    /// Its orientation in the bone's frame.
    pub rot: DQuat,
}

impl<D: Clone + PartialEq> Equipment<D> {
    /// The garments that its items put on a body with these, in the bit order
    /// of [`Garments`]. The body can't show one it lacks, so that is left out.
    /// `look` finds the look in an item's kind.
    pub fn garments<K>(
        &self,
        catalog: &Catalog<K>,
        look: impl Fn(&K) -> &Look,
        body: &[String],
    ) -> Garments {
        let items = self.container().stacks();
        let items = items.filter_map(|stack| catalog.get(stack.item));
        items
            .flat_map(|item| &look(&item.kind).garments)
            .filter_map(|name| body.iter().position(|garment| garment == name))
            .fold(Garments::NONE, Garments::with)
    }

    /// The models that its items hang from a body, each with the name of its
    /// slot, in the order of the slots. `look` finds the look in an item's kind.
    pub fn held<'a, K>(
        &'a self,
        catalog: &'a Catalog<K>,
        look: impl Fn(&K) -> &Look,
    ) -> Vec<(&'a str, &'a Held)> {
        let held = |(name, slot): (&'a str, &'a Slot<D>)| {
            let item = catalog.get(slot.stack.as_ref()?.item)?;
            Some((name, look(&item.kind).held.as_ref()?))
        };
        self.iter().filter_map(held).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ItemId;
    use crate::container::{Item, Rule, Stack};

    #[test]
    fn equipment_shows_its_garments_and_held_models() {
        let grip = Held {
            model: oxel_asset::ModelId(7),
            bone: "hand_r".into(),
            pos: DVec3::new(0.0, 0.1, 0.0),
            rot: DQuat::IDENTITY,
        };
        let item = |name: &str, kind| Item {
            name: name.to_owned(),
            weight: 1,
            stack: Some(1),
            kind,
        };
        let all = Catalog::new(vec![
            item(
                "helm",
                Look {
                    garments: ["hood", "cape", "missing"].map(String::from).into(),
                    held: None,
                },
            ),
            item(
                "sword",
                Look {
                    garments: Vec::new(),
                    held: Some(grip.clone()),
                },
            ),
        ])
        .unwrap();
        fn look(kind: &Look) -> &Look {
            kind
        }
        let body = ["boots", "cape", "hood"].map(String::from);
        let slot = |name| (name, Slot::new(Rule::Any, Some(1)));
        let mut worn: Equipment = Equipment::new(["head", "hand"].map(slot));
        assert_eq!(worn.garments(&all, look, &body), Garments::NONE);
        assert!(worn.held(&all, look).is_empty());
        worn.put(&all, "head", Stack::new(ItemId(0), 1));
        worn.put(&all, "hand", Stack::new(ItemId(1), 1));
        // The cape is garment 1 and the hood 2. This body has no "missing".
        assert_eq!(worn.garments(&all, look, &body), Garments(0b110));
        assert_eq!(worn.held(&all, look), [("hand", &grip)]);
        worn.take("head");
        assert_eq!(worn.garments(&all, look, &body), Garments::NONE);
    }

    #[test]
    fn garment_sets_ignore_bits_past_64() {
        let worn = Garments::NONE.with(0).with(63).with(64);
        assert_eq!(worn, Garments(1 | 1 << 63));
        assert!(worn.contains(63) && !worn.contains(1) && !worn.contains(64));
    }
}
