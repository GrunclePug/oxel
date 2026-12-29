// One declaration supplies both build validation names and runtime items.
use oxel_core::glam::{DQuat, DVec3};
use oxel_inventory::{Held, Item, Look};

/// The demo's items in the order of their IDs. `kind` gets the slot that takes
/// the item, if any, and its look there.
pub fn definitions<K>(
    staff_model: oxel_asset::ModelId,
    kind: impl Fn(Option<&'static str>, Look) -> K,
) -> Vec<Item<K>> {
    let clothing = |name: &str, slot| Item {
        name: name.to_owned(),
        weight: 500,
        stack: Some(1),
        kind: kind(
            Some(slot),
            Look {
                garments: vec![name.to_owned()],
                held: None,
            },
        ),
    };
    let staff = Held {
        model: staff_model,
        bone: "hand_l".into(),
        // Through her fist, upright while she idles: the inverse of
        // `hand_l`'s idle rotation in body axes, measured with
        // `oxel_render::HeldPoser` (tests/client/outfit.rs).
        pos: DVec3::new(0.0, 0.08, 0.0),
        rot: DQuat::from_xyzw(-0.855813, 0.147251, -0.390442, -0.305706).normalize(),
    };
    vec![
        clothing("dress", "chest"),
        clothing("leggings", "legs"),
        clothing("boots", "feet"),
        Item {
            name: "staff".to_owned(),
            weight: 1200,
            stack: Some(1),
            kind: kind(
                Some("hand_l"),
                Look {
                    garments: Vec::new(),
                    held: Some(staff),
                },
            ),
        },
        Item {
            name: "token".to_owned(),
            weight: 10,
            stack: Some(10),
            kind: kind(None, Look::default()),
        },
    ]
}
