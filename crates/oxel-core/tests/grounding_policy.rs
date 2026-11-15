use oxel_core::anim_state::GroundingPolicy;
use oxel_core::glam::DVec3;
use oxel_core::{EntityKey, save::GameState};

#[test]
fn ranks_ranges_and_equal_distances_use_persisted_hysteresis() {
    let mut policy = GroundingPolicy {
        nearest: 1,
        range: 10.0,
        range_hysteresis: 2.0,
        dwell_ticks: 3,
        ..Default::default()
    };
    let keys = [EntityKey(2), EntityKey(3)];
    let focus = DVec3::ZERO;
    let mut candidates = [(keys[1], DVec3::X), (keys[0], -DVec3::X)];
    for _ in 0..2 {
        policy.begin_tick(EntityKey(1), focus, &candidates);
        assert!(!policy.planned(keys[0]));
    }
    policy.begin_tick(EntityKey(1), focus, &candidates);
    assert!(policy.planned(EntityKey(1)));
    assert!(policy.planned(keys[0]));
    assert!(!policy.planned(keys[1]));
    // Reordering inputs has no effect on key ties or serialized scheduling.
    let mut reversed = policy.clone();
    candidates.reverse();
    reversed.begin_tick(EntityKey(1), focus, &candidates);
    candidates.reverse();
    policy.begin_tick(EntityKey(1), focus, &candidates);
    assert_eq!(policy, reversed);
    candidates = [(keys[1], DVec3::X), (keys[0], DVec3::X * 11.0)];
    for _ in 0..2 {
        policy.begin_tick(EntityKey(1), focus, &candidates);
        assert!(policy.planned(keys[0]));
    }
    policy.begin_tick(EntityKey(1), focus, &candidates);
    assert!(!policy.planned(keys[0]));
    assert!(policy.planned(keys[1]));
    candidates = [(keys[1], DVec3::X * 11.0), (keys[0], DVec3::X * 13.0)];
    for _ in 0..6 {
        policy.begin_tick(EntityKey(1), focus, &candidates);
    }
    assert!(
        policy.planned(keys[1]),
        "range hysteresis must retain the incumbent within 12 m"
    );
    candidates[0].1 = DVec3::X * 12.1;
    for _ in 0..3 {
        policy.begin_tick(EntityKey(1), focus, &candidates);
    }
    assert!(!policy.planned(keys[1]));
}

#[test]
fn save_mid_rank_crossing_retains_budget_focus_and_schedule() {
    let mut original = GroundingPolicy {
        nearest: 2,
        dwell_ticks: 4,
        work_budget: 90,
        ..Default::default()
    };
    let candidates = [
        (EntityKey(9), DVec3::X * 3.0),
        (EntityKey(4), DVec3::X * 2.0),
    ];
    original.begin_tick(EntityKey(1), DVec3::new(1.0, 0.0, 0.0), &candidates);
    original.charge(23);
    let mut save = GameState::default();
    save.put("grounding", &original).unwrap();
    let mut restored: GroundingPolicy = save.get("grounding").unwrap();
    assert_eq!(original, restored);
    for _ in 0..12 {
        original.begin_tick(EntityKey(1), DVec3::ZERO, &candidates);
        restored.begin_tick(EntityKey(1), DVec3::ZERO, &candidates);
        assert_eq!(original.order(), restored.order());
        original.charge(17);
        restored.charge(17);
        assert_eq!(original, restored);
        assert_eq!(original.remaining, 73);
    }
    original.charge(u32::MAX);
    assert_eq!(original.remaining, 0);
}
