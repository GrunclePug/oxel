//! Save error and header tests.

use oxel_core::SaveKind;

#[test]
fn save_kind_properties() {
    let kind = SaveKind {
        game: "test",
        version: 1,
    };
    assert_eq!(kind.game, "test");
    assert_eq!(kind.version, 1);
}
