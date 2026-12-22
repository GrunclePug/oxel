//! A client built from only its required fields gets every default.

use oxel_app::{Client, Input, KeyCode, Look, saves};
use oxel_asset::AssetSet;
use oxel_core::Action;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Act {
    Jump,
}

impl Action for Act {
    const ALL: &'static [Self] = &[Act::Jump];
    fn index(self) -> u32 {
        0
    }
}

fn assets() -> AssetSet {
    AssetSet::default()
}

#[test]
fn minimal_client_has_defaults() {
    let client = Client::<Act>::new("game", "1.2.3", assets);
    assert_eq!(client.name, "game");
    assert_eq!(client.version, "1.2.3");
    assert_eq!(client.look, Look::default());
    assert!(client.bindings.is_empty());
    assert!(client.ui.is_none());
    #[cfg(feature = "audio")]
    {
        let bank = (client.sounds)().expect("the default sound bank builds");
        assert!(bank.is_empty());
    }
    assert_eq!(client.autosave_minutes, saves::AUTOSAVE_MINUTES);
    assert_eq!(client.autosave_minutes, 5);
}

#[test]
fn setters_override_defaults() {
    const BINDINGS: &[(Input, Act)] = &[(Input::Key(KeyCode::Space), Act::Jump)];
    let look = Look {
        exposure: Look::default().exposure * 2.0,
        ..Look::default()
    };
    let client = Client::<Act>::new("game", "1.2.3", assets)
        .look(look)
        .bindings(BINDINGS)
        .autosave_minutes(0);
    assert_eq!(client.look, look);
    assert_eq!(client.bindings, BINDINGS);
    assert_eq!(client.autosave_minutes, 0);
}
