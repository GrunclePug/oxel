//! The player's animations on the woman's rig: each loops seamlessly, and in
//! each gait cycle the planted foot moves back at the gait's speed, so feet do
//! not slide when the body walks at that speed.

use oxel_anim::{Rig, compose, sample_clip};
use oxel_asset::{AnimData, AnimId};
use oxel_character::Gaits;
use oxel_core::glam::DVec3;
use oxel_demo::assets::{anim, skeleton};

/// How far above its rest height the ball of a foot may be and still count as planted.
const PLANTED: f64 = 0.003;
/// Samples per tick.
const SUB: u32 = 8;

fn rig() -> (oxel_asset::AssetSet, Rig) {
    let set = oxel_demo::assets::asset_set();
    let sk = &set.skeletons[usize::try_from(skeleton::WOMAN.0).expect("small")];
    let rig = Rig::new(skeleton::WOMAN, sk);
    (set, rig)
}

fn get(set: &oxel_asset::AssetSet, id: AnimId) -> &AnimData {
    &set.anims[usize::try_from(id.0).expect("small")]
}

fn bone(set: &oxel_asset::AssetSet, name: &str) -> usize {
    let sk = &set.skeletons[usize::try_from(skeleton::WOMAN.0).expect("small")];
    sk.bones
        .iter()
        .position(|b| b.name == name)
        .unwrap_or_else(|| panic!("no bone {name}"))
}

/// Body-space positions of `bones` at clip time `t`.
fn at(rig: &Rig, a: &AnimData, bones: &[usize], t: f64) -> Vec<DVec3> {
    let pose = sample_clip(rig, a, t).expect("sample");
    let m = compose(rig, &pose).expect("compose");
    bones.iter().map(|&b| m[b].w_axis.truncate()).collect()
}

/// The planted feet's backward speed over one cycle in m/s, and the share of
/// the cycle a foot is planted, averaged over both feet.
fn planted_speed(rig: &Rig, a: &AnimData, balls: &[usize], ground: f64) -> (f64, f64) {
    let n = a.length * SUB;
    let dt = 1.0 / f64::from(SUB);
    let (mut back, mut time, mut planted) = (0.0, 0.0, 0u32);
    for i in 0..n {
        let t = f64::from(i) * dt;
        let p0 = at(rig, a, balls, t);
        let p1 = at(rig, a, balls, t + dt);
        for (q0, q1) in p0.iter().zip(&p1) {
            if q0.y <= ground + PLANTED && q1.y <= ground + PLANTED {
                // +Z is back; ticks are 1/60 s.
                back += q1.z - q0.z;
                time += dt / 60.0;
                planted += 1;
            }
        }
    }
    let share = f64::from(planted) / f64::from(n * u32::try_from(balls.len()).expect("small"));
    (back / time, share)
}

#[test]
fn every_animation_loops_seamlessly() {
    let (set, rig) = rig();
    for id in [anim::IDLE, anim::WALK, anim::RUN, anim::SPRINT] {
        let a = get(&set, id);
        assert!(a.looped, "{}", a.name);
        assert_eq!(a.skeleton, skeleton::WOMAN, "{}", a.name);
        for track in &a.tracks {
            for keys in [&track.rot, &track.pos] {
                let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
                    continue;
                };
                assert_eq!(first.tick, 0, "{}: bone {}", a.name, track.bone);
                assert_eq!(last.tick, a.length, "{}: bone {}", a.name, track.bone);
                assert_eq!(first.value, last.value, "{}: bone {}", a.name, track.bone);
            }
        }
        // Just before the loop point, the pose is just after time 0.
        let all: Vec<usize> = (0..rig.len()).collect();
        let end = at(&rig, a, &all, f64::from(a.length) - 1e-6);
        let start = at(&rig, a, &all, 0.0);
        for (e, s) in end.iter().zip(&start) {
            assert!((*e - *s).length() < 1e-4, "{}: {e} vs {s}", a.name);
        }
    }
}

#[test]
fn strides_match_the_gait_speeds() {
    let (set, rig) = rig();
    let balls = [bone(&set, "ball_l"), bone(&set, "ball_r")];
    let rest = at(&rig, get(&set, anim::IDLE), &balls, 0.0);
    let ground = rest[0].y.min(rest[1].y);
    let gaits = Gaits::default();
    for (id, speed) in [
        (anim::WALK, gaits.walk),
        (anim::RUN, gaits.run),
        (anim::SPRINT, gaits.sprint),
    ] {
        let a = get(&set, id);
        let (measured, share) = planted_speed(&rig, a, &balls, ground);
        let stride = measured * f64::from(a.length) / 60.0;
        let want = speed * f64::from(a.length) / 60.0;
        println!(
            "{}: planted {:.0}% of the cycle, foot speed {measured:.3} m/s for {speed} m/s, stride {stride:.3} m for {want:.3} m",
            a.name,
            share * 100.0
        );
        assert!(share > 0.15, "{}: the feet are barely planted", a.name);
        assert!(
            (measured - speed).abs() <= 0.15 * speed,
            "{}: the planted foot moves back at {measured:.3} m/s, not {speed}",
            a.name
        );
    }
}

#[test]
fn idle_keeps_the_feet_still_and_above_ground() {
    let (set, rig) = rig();
    let feet = [
        bone(&set, "foot_l"),
        bone(&set, "foot_r"),
        bone(&set, "ball_l"),
        bone(&set, "ball_r"),
    ];
    let idle = get(&set, anim::IDLE);
    let rest = at(&rig, idle, &feet, 0.0);
    for t in 0..idle.length {
        for (p, r) in at(&rig, idle, &feet, f64::from(t)).iter().zip(&rest) {
            assert!((*p - *r).length() < 1e-3, "idle tick {t}: a foot moved");
        }
    }
    // No gait pushes a foot through the floor.
    for id in [anim::WALK, anim::RUN, anim::SPRINT] {
        let a = get(&set, id);
        for i in 0..a.length * 2 {
            for p in at(&rig, a, &feet[2..], f64::from(i) / 2.0) {
                assert!(
                    p.y > rest[2].y - 0.01,
                    "{} at {i}/2: a foot sinks to {p}",
                    a.name
                );
            }
        }
    }
}
