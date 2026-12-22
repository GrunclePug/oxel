//! A conventional grounding transition saved before the old planner was retired.
use oxel_core::{InputFrame, SimRunner};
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
