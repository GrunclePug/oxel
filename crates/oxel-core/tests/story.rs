//! Story prerequisites, objective progression, and exact save continuation.
use oxel_asset::story::*;
use oxel_core::{
    GameState,
    dialogue::DialogueRunner,
    quest::{Event, QuestManager, Status},
};

fn fixture() -> Story {
    Story {
        quests: [(
            "gift".into(),
            Quest {
                id: "gift".into(),
                title: "Gift".into(),
                stages: vec![Stage {
                    id: "collect".into(),
                    journal: "Find two tokens".into(),
                    objectives: vec![Objective::CollectItems("token".into(), 2)],
                    conditions: vec![],
                    rewards: vec![Effect::SetFlag("done".into(), true)],
                    next: None,
                }],
            },
        )]
        .into(),
        dialogues: [(
            "guide".into(),
            Dialogue {
                id: "guide".into(),
                npc: 7,
                nodes: vec![Node {
                    id: "hello".into(),
                    speaker: "Guide".into(),
                    lines: vec!["Hello".into()],
                    choices: vec![
                        Choice {
                            text: "Take".into(),
                            conditions: vec![],
                            effects: vec![
                                Effect::SetQuestStage("gift".into(), "collect".into()),
                                Effect::GiveItem("token".into(), 1),
                            ],
                            next: Some("hello".into()),
                        },
                        Choice {
                            text: "Finish".into(),
                            conditions: vec![Condition::HasItem("token".into(), 2)],
                            effects: vec![Effect::SetFlag("left".into(), true)],
                            next: None,
                        },
                    ],
                }],
            },
        )]
        .into(),
    }
}
#[test]
fn locked_branch_and_saved_cursor_continue_exactly() {
    let story = fixture();
    let mut q = QuestManager::default();
    let mut d = DialogueRunner::default();
    d.start(&story, "guide").unwrap();
    assert_eq!(d.choices(&story, &q).len(), 1);
    assert!(d.select(&story, &mut q, 1).is_err());
    assert!(q.flags.is_empty());
    d.select(&story, &mut q, 0).unwrap();
    q.update(&story, &Event::Refresh).unwrap();
    assert_eq!(q.quests["gift"].counts, [1]);
    assert_eq!(q.journal, ["Find two tokens"]);
    let mut save = GameState::default();
    save.put("quests", &q).unwrap();
    save.put("dialogue", &d).unwrap();
    let mut loaded_q: QuestManager = save.get("quests").unwrap();
    let mut loaded_d: DialogueRunner = save.get("dialogue").unwrap();
    assert_eq!(loaded_d.current(&story).unwrap().id, "hello");
    for (q, d) in [(&mut q, &mut d), (&mut loaded_q, &mut loaded_d)] {
        d.select(&story, q, 0).unwrap();
        q.update(&story, &Event::Refresh).unwrap();
        assert_eq!(q.quests["gift"].status, Status::Completed);
        assert_eq!(q.quests["gift"].counts, [2]);
        assert!(q.flags["done"]);
        d.select(&story, q, 1).unwrap();
        assert!(d.current(&story).is_none());
        q.update(&story, &Event::Refresh).unwrap();
        assert_eq!(q.journal.len(), 1);
    }
    assert_eq!(
        ron::to_string(&q).unwrap(),
        ron::to_string(&loaded_q).unwrap()
    );
    assert_eq!(
        ron::to_string(&d).unwrap(),
        ron::to_string(&loaded_d).unwrap()
    );
}

#[test]
fn validation_rejects_broken_branches_and_references() {
    let catalog = Catalog {
        items: ["token".into()].into(),
        npcs: [7].into(),
    };
    let story = fixture();
    story.validate(&catalog).unwrap();
    for (effect, expected) in [
        (Effect::GiveItem("missing".into(), 1), "unknown item"),
        (
            Effect::SetQuestStage("missing".into(), "x".into()),
            "unknown quest",
        ),
        (Effect::StartCombat(99), "unknown NPC"),
    ] {
        let mut broken = fixture();
        broken.dialogues.get_mut("guide").unwrap().nodes[0].choices[0].effects = vec![effect];
        let error = broken.validate(&catalog).unwrap_err();
        assert!(
            error.contains("dialogue/guide/node/hello/choice/0"),
            "{error}"
        );
        assert!(error.contains(expected), "{error}");
    }
    let mut broken = fixture();
    broken.dialogues.get_mut("guide").unwrap().nodes[0].choices[0].next = Some("missing".into());
    assert!(
        broken
            .validate(&catalog)
            .unwrap_err()
            .contains("dangling branch")
    );
    let mut broken = fixture();
    broken.dialogues.get_mut("guide").unwrap().nodes[0]
        .choices
        .pop();
    assert!(
        broken
            .validate(&catalog)
            .unwrap_err()
            .contains("cycle without exit")
    );
}

#[test]
fn world_objectives_and_stage_transition() {
    let mut story = fixture();
    let stage = &mut story.quests.get_mut("gift").unwrap().stages[0];
    stage.objectives = vec![
        Objective::GoToLocation([0.0; 3], 2.0),
        Objective::TalkToNpc(7),
        Objective::DefeatTarget(8),
    ];
    stage.next = Some("return".into());
    stage.rewards.push(Effect::GiveItem("token".into(), 1));
    story.quests.get_mut("gift").unwrap().stages.push(Stage {
        id: "return".into(),
        journal: "Return to the guide".into(),
        objectives: vec![Objective::TalkToNpc(7)],
        conditions: vec![],
        rewards: vec![],
        next: None,
    });
    let mut q = QuestManager::default();
    q.enter(&story, "gift", "collect").unwrap();
    for e in [
        Event::Position([3.0, 0.0, 0.0]),
        Event::Talk(8),
        Event::Defeat(7),
    ] {
        q.update(&story, &e).unwrap();
    }
    assert_eq!(q.quests["gift"].counts, [0, 0, 0]);
    for e in [
        Event::Position([1.0, 0.0, 0.0]),
        Event::Talk(7),
        Event::Defeat(8),
    ] {
        q.update(&story, &e).unwrap();
    }
    assert_eq!(q.quests["gift"].stage, "return");
    assert_eq!(q.quests["gift"].counts, [0]);
    assert_eq!(q.quests["gift"].status, Status::Active);
    assert_eq!(q.journal, ["Find two tokens", "Return to the guide"]);
    assert_eq!(q.items["token"], 1);
    q.update(&story, &Event::Talk(7)).unwrap();
    assert_eq!(q.quests["gift"].status, Status::Completed);
    assert!(q.enter(&story, "gift", "collect").is_err());
    q.update(&story, &Event::Talk(7)).unwrap();
    assert_eq!(q.items["token"], 1);
    assert_eq!(q.journal.len(), 2);
}

#[test]
fn demo_conversation_cannot_repeat_rewards() {
    let story = Story::load(
        std::path::Path::new("../../games/demo/assets"),
        &Catalog {
            items: ["token".into()].into(),
            npcs: [1].into(),
        },
    )
    .unwrap();
    let mut q = QuestManager::default();
    let mut d = DialogueRunner::default();
    d.start(&story, "welcome").unwrap();
    d.select(&story, &mut q, 0).unwrap();
    q.update(&story, &Event::Refresh).unwrap();
    d.select(&story, &mut q, 0).unwrap();
    d.start(&story, "welcome").unwrap();
    assert_eq!(
        d.choices(&story, &q)
            .iter()
            .map(|(i, _)| *i)
            .collect::<Vec<_>>(),
        [1]
    );
    assert!(d.select(&story, &mut q, 0).is_err());
    q.update(&story, &Event::Refresh).unwrap();
    assert_eq!(q.items["token"], 1);
    assert_eq!(q.journal, ["Collect the welcome token."]);
}
