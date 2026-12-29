//! A conventional grounding transition saved before the old planner was retired.
use oxel_core::{InputFrame, SimRunner};
use oxel_demo::outfit::Outfit;
use oxel_demo::{Demo, Player};

#[test]
fn old_save_resumes_mid_transition() {
    let mut runner =
        SimRunner::<Demo>::load(include_str!("../fixtures/legacy-grounding/yard.ron")).unwrap();
    let transition = |runner: &SimRunner<Demo>| {
        runner
            .sim
            .world
            .query::<&Player>()
            .iter()
            .next()
            .unwrap()
            .walker
            .ground_transition
            .unwrap()
    };
    let initial = transition(&runner);
    assert_eq!(initial.elapsed, 4);
    runner.step(&InputFrame::default()).unwrap();
    let current = transition(&runner);
    assert_eq!(current.elapsed, 5);
    assert_eq!(current.from, initial.from);
    assert_eq!(current.authored, [[0.1, 0.2, 0.3]; 2]);
    assert_eq!(
        runner.dump().unwrap(),
        include_str!("../fixtures/legacy-grounding/yard-101.dump")
    );
}

/// What she wore and carried in a save of version 1 is still there, also after
/// saving again. Saves from before there were outfits get her travel clothes.
#[test]
fn old_saves_keep_her_outfit() {
    let old = include_str!("../fixtures/legacy-grounding/yard.ron");
    let start = old.find("outfit: (").unwrap();
    let end = start + old[start..].find("village: ").unwrap();
    let load = |outfit: &str| {
        let text = format!("{}{outfit}{}", &old[..start], &old[end..]);
        SimRunner::<Demo>::load(&text).unwrap()
    };
    let travel = Outfit::default();
    assert_eq!(load(&old[start..end]).game.outfit(), &travel);
    assert_eq!(load("").game.outfit(), &travel);

    let dress = "item: Some((item: (1), count: 1, data: None))";
    assert!(old[start..end].contains(dress));
    let undressed = load(&old[start..end].replace(dress, "item: None"));
    let outfit = undressed.game.outfit();
    assert_eq!(outfit.equipment.get("chest"), None);
    for slot in ["legs", "feet"] {
        assert_eq!(outfit.equipment.get(slot), travel.equipment.get(slot));
    }
    assert_eq!(outfit.pack, travel.pack);
    let again = SimRunner::<Demo>::load(&undressed.save().unwrap()).unwrap();
    assert_eq!(again.game.outfit(), outfit);
    assert_eq!(again.dump().unwrap(), undressed.dump().unwrap());
}
