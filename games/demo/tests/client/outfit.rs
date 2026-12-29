//! What she holds: the staff her equipment hangs from her
//! left hand is drawn in that hand's frame, standing upright at rest and
//! following the hand through her gaits.

use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Clip, InstanceFlags, Tick};
use oxel_demo::assets::{anim, body};
use oxel_demo::outfit::{ITEMS, STAFF, STAFF_BONE};
use oxel_render::HeldPoser;

fn poser() -> HeldPoser {
    let set = oxel_demo::assets::asset_set();
    HeldPoser::new(&set, body::WOMAN).expect("the demo has the woman's body")
}

/// Where the staff is at `tick` of `clip`, in body axes from the feet, and
/// where her left hand is.
fn staff(poser: &HeldPoser, clip: oxel_asset::AnimId, tick: f64) -> ((DVec3, DQuat), DVec3) {
    let held = ITEMS
        .get(STAFF)
        .expect("the staff is an item")
        .kind
        .look
        .held
        .clone()
        .expect("the staff is held");
    assert_eq!(held.bone, STAFF_BONE);
    let state = AnimState::new(Clip::new(clip, Tick(0)));
    // In third person only her right arm holds (the lantern).
    let flags = InstanceFlags::HOLD;
    let at = poser
        .place(&state, tick, flags, &held.bone, held.pos, held.rot)
        .expect("she has the bone");
    let hand = poser
        .place(
            &state,
            tick,
            flags,
            &held.bone,
            DVec3::ZERO,
            DQuat::IDENTITY,
        )
        .expect("she has the bone");
    (at, hand.0)
}

/// Standing, the staff is upright in her left hand (its +Y within 10
/// degrees of up), its grip within 10 cm of the hand bone, on her left.
#[test]
fn staff_stands_upright_in_her_left_hand() {
    let poser = poser();
    let ((pos, rot), hand) = staff(&poser, anim::IDLE, 0.0);
    let up = rot * DVec3::Y;
    assert!(
        up.y > 0.984_807_753, /* cos 10 degrees */
        "staff axis {up:.3}"
    );
    assert!((pos - hand).length() < 0.1, "grip {pos:.3}, hand {hand:.3}");
    assert!(pos.x < 0.0, "her left is -x: {pos:.3}");
}

/// Through each gait the staff stays in her hand: its grip never more than
/// 10 cm from the posed hand bone.
#[test]
fn staff_follows_her_hand_through_gaits() {
    let poser = poser();
    let set = oxel_demo::assets::asset_set();
    for clip in [anim::WALK, anim::RUN, anim::SPRINT] {
        let length = set.anims[usize::try_from(clip.0).expect("index")].length;
        let mut far = 0.0f64;
        for t in 0..length {
            let ((pos, _), hand) = staff(&poser, clip, f64::from(t));
            far = far.max((pos - hand).length());
        }
        assert!(far < 0.1, "{clip:?}: grip strays {far:.3} m");
    }
}
