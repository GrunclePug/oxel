//! Sound recipe integration tests.

use oxel_demo::client::sounds;

#[test]
fn sound_bank_initializes_cleanly() {
    let bank = sounds().expect("sound bank loads");
    assert_eq!(bank.len(), 4);
}
