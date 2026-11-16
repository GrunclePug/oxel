//! Continuation pinned to the pre-retirement runtime, including conventional probes.
use oxel_core::{InputScript, SimRunner};
use oxel_demo::{Act, Demo, Player};

#[test]
fn old_conventional_saves_continue_exactly() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/legacy-grounding");
    for (name, script, stop) in [
        (
            "yard",
            "InputScript(seed:0,ticks:150,segments:[(from:10,to:10,press:[Travel]),(from:12,to:12,press:[Camera])])",
            100,
        ),
        ("gallery", "InputScript(seed:0,ticks:60,segments:[])", 20),
    ] {
        let input = InputScript::<Act>::parse(script).unwrap();
        let saved = std::fs::read_to_string(root.join(format!("{name}.ron"))).unwrap();
        let compact: String = saved.chars().filter(|c| !c.is_whitespace()).collect();
        let mode = if name == "yard" { 1 } else { 2 };
        assert!(compact.contains(&format!("ground_mode:Some({mode})")));
        if name == "yard" {
            assert!(compact.contains("elapsed:4"));
        }
        let mut runner = SimRunner::<Demo>::load(&saved).unwrap();
        let initial_transition = runner
            .sim
            .world
            .query::<&Player>()
            .iter()
            .next()
            .unwrap()
            .walker
            .ground_transition;
        if name == "yard" {
            let mut query = runner.sim.world.query::<&Player>();
            let player = query.iter().next().unwrap();
            assert!(player.walker.body.grounded);
            let ground = player.ground.unwrap();
            assert!((ground.feet[0].height_offset - ground.feet[1].height_offset).abs() > 0.1);
        }
        let mut resumed = SimRunner::<Demo>::load(&runner.save().unwrap()).unwrap();
        for (index, frame) in input
            .compile()
            .unwrap()
            .iter()
            .enumerate()
            .skip(stop)
            .take(10)
        {
            runner.step(frame).unwrap();
            resumed.step(frame).unwrap();
            if name == "yard" && index == stop {
                let mut query = runner.sim.world.query::<&Player>();
                let player = query.iter().next().unwrap();
                let transition = player.walker.ground_transition.unwrap();
                assert_eq!(transition.elapsed, 5);
                assert_eq!(transition.from, initial_transition.unwrap().from);
                assert_eq!(transition.authored, [[0.1, 0.2, 0.3]; 2]);
                let saved = runner.save().unwrap();
                let compact: String = saved.chars().filter(|c| !c.is_whitespace()).collect();
                assert!(compact.contains("ground_mode:Some(1)"));
            }
            assert_eq!(runner.save().unwrap(), resumed.save().unwrap());
            assert_eq!(
                format!("{:?}\n", runner.curr()),
                std::fs::read_to_string(root.join(format!("{name}-{}.snapshot", index + 1)))
                    .unwrap()
            );
            assert_eq!(
                runner.dump().unwrap(),
                std::fs::read_to_string(root.join(format!("{name}-{}.dump", index + 1))).unwrap()
            );
            resumed = SimRunner::load(&resumed.save().unwrap()).unwrap();
        }
    }
}
