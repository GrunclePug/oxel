//! The carried lantern's light in third person (SPEC 7.7): the tables in
//! `oxel_demo::carry` keep the light by the lamp drawn in her right hand at
//! every tick of each gait and through every gait change.

use oxel_asset::{AnimId, AssetSet};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{AnimState, Carry, Clip, InstanceFlags, Tick};
use oxel_demo::assets::{anim, body};
use oxel_demo::carry::{HELD_BONE, carry};
use oxel_render::HeldPoser;

/// The largest distance between the light and the drawn lamp, in metres
/// (the light grid's 1/16 m, SPEC 7.5).
const BOUND: f64 = 0.06;
/// Gaits in order of speed; any one may crossfade into any other.
const GAITS: [(&str, AnimId); 4] = [
    ("idle", anim::IDLE),
    ("walk", anim::WALK),
    ("run", anim::RUN),
    ("sprint", anim::SPRINT),
];

fn length(set: &AssetSet, id: AnimId) -> u32 {
    set.anims[usize::try_from(id.0).expect("anim ids index the set")].length
}

fn poser(set: &AssetSet) -> HeldPoser {
    HeldPoser::new(set, body::WOMAN).expect("the demo has the woman's body")
}

/// Where the lamp attached to her hand is drawn at sample tick `tick`, in
/// body axes from the feet.
fn lamp(poser: &HeldPoser, carry: &Carry, state: &AnimState, tick: f64) -> DVec3 {
    poser
        .place(
            state,
            tick,
            InstanceFlags::HOLD,
            HELD_BONE,
            carry.in_hand,
            carry.in_hand_rot,
        )
        .expect("the woman has the held bone")
        .0
}

/// The light the renderer draws at sample tick `tick`: the snapshots' light
/// offsets at the ticks around it, lerped.
fn light(carry: &Carry, state: &AnimState, tick: f64) -> DVec3 {
    // Sample ticks here are small and non-negative, so the cast is exact.
    let k = tick.floor() as u64;
    let a = carry.body_offset(state, Tick(k));
    let b = carry.body_offset(state, Tick(k + 1));
    a.lerp(b, tick - tick.floor())
}

/// The largest light-to-lamp distance over quarter ticks of `ticks`.
fn worst(poser: &HeldPoser, carry: &Carry, state: &AnimState, ticks: std::ops::Range<u64>) -> f64 {
    let mut max = 0.0f64;
    for t in ticks {
        assert_eq!(
            Carry::fade_weight(state, Tick(t)),
            oxel_anim::fade_weight(state, t as f64),
            "the light fades with the pose at tick {t}"
        );
        for q in 0..4 {
            let tick = t as f64 + f64::from(q) / 4.0;
            let d = lamp(poser, carry, state, tick).distance(light(carry, state, tick));
            max = max.max(d);
        }
    }
    max
}

#[test]
fn the_carried_light_follows_the_attached_lamp() {
    let set = oxel_demo::assets::asset_set();
    let poser = poser(&set);
    let carry = carry();

    // At rest the lamp hangs at `Carry::body`, upright.
    let rest = AnimState::new(Clip::new(anim::IDLE, Tick(0)));
    let (pos, rot) = poser
        .place(
            &rest,
            0.0,
            InstanceFlags::HOLD | InstanceFlags::STEADY,
            HELD_BONE,
            carry.in_hand,
            carry.in_hand_rot,
        )
        .expect("the woman has the held bone");
    assert!(
        pos.distance(carry.body) < 0.001,
        "rest lamp {pos} vs {}",
        carry.body
    );
    assert!(
        rot.angle_between(DQuat::IDENTITY) < 0.5f64.to_radians(),
        "rest lamp turned {rot}"
    );

    for table in carry.clips {
        let n = table.offsets.len();
        let len = usize::try_from(length(&set, table.anim)).expect("small");
        assert!(
            n == 1 || n == len,
            "{:?}: {n} offsets for {len} ticks",
            table.anim
        );
    }

    let mut overall = 0.0f64;
    for (name, id) in GAITS {
        let state = AnimState::new(Clip::new(id, Tick(7)));
        let max = worst(&poser, &carry, &state, 7..7 + u64::from(length(&set, id)));
        eprintln!("{name}: {:.2} cm", max * 100.0);
        overall = overall.max(max);
    }
    // Play goes between any two gaits (Forward from a standstill is idle to
    // run), so check every ordered pair of different gaits.
    for from in GAITS {
        for to in GAITS {
            if from.1 == to.1 {
                continue;
            }
            let mut max = 0.0f64;
            for s in 0..u64::from(length(&set, from.1)) {
                let mut state = AnimState::new(Clip::new(from.1, Tick(0)));
                state.play(Clip::new(to.1, Tick(s + 100)), oxel_demo::ANIM_FADE);
                max = max.max(worst(&poser, &carry, &state, s + 99..s + 110));
            }
            eprintln!("{} to {}: {:.2} cm", from.0, to.0, max * 100.0);
            overall = overall.max(max);
        }
    }
    eprintln!("overall: {:.2} cm", overall * 100.0);
    assert!(
        overall < BOUND,
        "the light strays {overall} m from the lamp"
    );
}

/// Prints the tables in `oxel_demo::carry`: the lamp attached to her hand at
/// each whole tick of each gait clip, and for idle the centre of the smallest
/// ball around its cycle.
#[test]
#[ignore = "regenerates the carry tables; run with --ignored --nocapture"]
fn print_carry_tables() {
    let set = oxel_demo::assets::asset_set();
    let carry = carry();
    for (name, id) in GAITS {
        let mut offsets = oxel_render::held_offsets(
            &set,
            body::WOMAN,
            id,
            HELD_BONE,
            carry.in_hand,
            carry.in_hand_rot,
        )
        .expect("the demo has the body, clip and bone");
        if id == anim::IDLE {
            offsets = vec![ball_centre(&offsets)];
        }
        println!("{} ({}):", name.to_uppercase(), offsets.len());
        for p in offsets {
            println!("    DVec3::new({:.4}, {:.4}, {:.4}),", p.x, p.y, p.z);
        }
    }
}

/// The centre of the smallest ball around `points` (Badoiu-Clarkson).
fn ball_centre(points: &[DVec3]) -> DVec3 {
    let mut c = points[0];
    for i in 0..20000 {
        let far = points
            .iter()
            .copied()
            .max_by(|a, b| a.distance(c).total_cmp(&b.distance(c)))
            .expect("points is not empty");
        c += (far - c) / f64::from(i + 1);
    }
    c
}
