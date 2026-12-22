//! The demo sound bank matches the IDs emitted by the simulation.

use oxel_app::oxel_audio;
use oxel_demo::{client::sounds, sound};

#[test]
fn the_bank_holds_every_recipe_in_id_order() {
    let bank = sounds().expect("every recipe renders");
    assert_eq!(bank.len(), sound::RECIPES.len());
    for (i, id) in [sound::STEP, sound::SWING, sound::SPLASH, sound::WIND]
        .into_iter()
        .enumerate()
    {
        assert_eq!(usize::try_from(id.0).expect("id"), i);
        let s = bank.get(oxel_audio::SoundId(id.0)).expect("in the bank");
        assert!(s.samples().iter().any(|&x| x != 0.0), "{i} is silent");
    }
}
