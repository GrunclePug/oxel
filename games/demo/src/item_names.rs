// One declaration supplies both build validation names and runtime definitions.
use oxel_core::glam::{DQuat, DVec3};
use oxel_inventory::{Held, ItemDef, ItemId};
use std::sync::LazyLock;

/// Each item name and ID, derived from the runtime item declarations.
pub static ITEM_NAMES: LazyLock<Vec<(&str, u32)>> = LazyLock::new(|| {
    definitions((), (), (), oxel_asset::ModelId(0))
        .into_iter()
        .map(|(name, id, _)| (name, id.0))
        .collect()
});

fn clothing<K>(kind: K, slot: &str, garment: &str) -> ItemDef<K> {
    ItemDef {
        max_stack: 1,
        weight: 500,
        slots: vec![slot.into()],
        kind,
        garments: vec![garment.into()],
        held: None,
    }
}

/// The demo item declarations, with game kinds and the generated staff model ID.
pub fn definitions<K: Clone>(
    clothing_kind: K,
    tool_kind: K,
    keepsake_kind: K,
    staff_model: oxel_asset::ModelId,
) -> Vec<(&'static str, ItemId, ItemDef<K>)> {
    vec![
        (
            "dress",
            ItemId(1),
            clothing(clothing_kind.clone(), "chest", "dress"),
        ),
        (
            "leggings",
            ItemId(2),
            clothing(clothing_kind.clone(), "legs", "leggings"),
        ),
        (
            "boots",
            ItemId(3),
            clothing(clothing_kind.clone(), "feet", "boots"),
        ),
        (
            "staff",
            ItemId(4),
            ItemDef {
                max_stack: 1,
                weight: 1200,
                slots: vec!["hand_l".into()],
                kind: tool_kind,
                garments: Vec::new(),
                held: Some(Held {
                    model: staff_model,
                    bone: "hand_l".into(),
                    // Through her fist, upright while she idles: the
                    // inverse of `hand_l`'s idle rotation in body axes,
                    // measured with `oxel_render::HeldPoser` (tests/client/outfit.rs).
                    pos: DVec3::new(0.0, 0.08, 0.0),
                    rot: DQuat::from_xyzw(-0.855813, 0.147251, -0.390442, -0.305706).normalize(),
                }),
            },
        ),
        (
            "token",
            ItemId(5),
            ItemDef {
                max_stack: 10,
                weight: 10,
                slots: Vec::new(),
                kind: keepsake_kind,
                garments: Vec::new(),
                held: None,
            },
        ),
    ]
}
