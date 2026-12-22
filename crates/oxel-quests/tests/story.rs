//! Story prerequisites, objective progression, and exact save continuation.
use oxel_core::GameState;
use oxel_quests::story::*;
use oxel_quests::{
    dialogue::DialogueRunner,
    quest::{Event, QuestManager, Status},
};

/// Puts queued gifts straight into the item counts, as a game with room for
/// everything would.
fn ledger(q: &mut QuestManager) {
    let mut items = q.items.clone();
    q.deliver(|i, n| {
        *items.entry(i.to_owned()).or_default() += n;
        0
    });
    q.items = items;
}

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
    ledger(&mut q);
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
        ledger(q);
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
    assert_eq!(q.gives, [("token".to_owned(), 1)]);
    ledger(&mut q);
    assert_eq!(q.items["token"], 1);
    q.update(&story, &Event::Talk(7)).unwrap();
    assert_eq!(q.quests["gift"].status, Status::Completed);
    // Entering a completed quest changes nothing and is no error.
    q.enter(&story, "gift", "collect").unwrap();
    assert_eq!(q.quests["gift"].status, Status::Completed);
    assert_eq!(q.quests["gift"].stage, "return");
    q.update(&story, &Event::Talk(7)).unwrap();
    assert!(q.gives.is_empty());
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
    // Refusing fails the quest, and the gift can't be taken afterwards.
    {
        let mut q = QuestManager::default();
        let mut d = DialogueRunner::default();
        d.start(&story, "welcome").unwrap();
        d.select(&story, &mut q, 1).unwrap();
        assert_eq!(q.quests["welcome"].status, Status::Failed);
        d.start(&story, "welcome").unwrap();
        assert_eq!(
            d.choices(&story, &q)
                .iter()
                .map(|(i, _)| *i)
                .collect::<Vec<_>>(),
            [2]
        );
    }
    let mut q = QuestManager::default();
    let mut d = DialogueRunner::default();
    d.start(&story, "welcome").unwrap();
    d.select(&story, &mut q, 0).unwrap();
    ledger(&mut q);
    q.update(&story, &Event::Refresh).unwrap();
    d.select(&story, &mut q, 0).unwrap();
    d.start(&story, "welcome").unwrap();
    assert_eq!(
        d.choices(&story, &q)
            .iter()
            .map(|(i, _)| *i)
            .collect::<Vec<_>>(),
        [2]
    );
    assert!(d.select(&story, &mut q, 0).is_err());
    assert!(d.select(&story, &mut q, 1).is_err());
    ledger(&mut q);
    q.update(&story, &Event::Refresh).unwrap();
    assert_eq!(q.items["token"], 1);
    assert_eq!(q.journal, ["Collect the welcome token."]);
}

/// A quest failed by an effect stays failed: a later `SetQuestStage` from an
/// ungated choice is a no-op instead of an error, nothing is repaid, and a save
/// taken after the failure loads and replays to the same state.
#[test]
fn failed_quest_saves_and_ignores_later_stage_changes() {
    let mut story = fixture();
    let nodes = &mut story.dialogues.get_mut("guide").unwrap().nodes;
    nodes[0].choices.push(Choice {
        text: "Refuse".into(),
        conditions: vec![],
        effects: vec![Effect::FailQuest("gift".into())],
        next: Some("hello".into()),
    });
    let catalog = Catalog {
        items: ["token".into()].into(),
        npcs: [7].into(),
    };
    story.validate(&catalog).unwrap();
    let mut q = QuestManager::default();
    let mut d = DialogueRunner::default();
    d.start(&story, "guide").unwrap();
    d.select(&story, &mut q, 0).unwrap();
    ledger(&mut q);
    d.select(&story, &mut q, 2).unwrap();
    assert_eq!(q.quests["gift"].status, Status::Failed);
    let mut save = GameState::default();
    save.put("quests", &q).unwrap();
    save.put("dialogue", &d).unwrap();
    let mut loaded_q: QuestManager = save.get("quests").unwrap();
    let mut loaded_d: DialogueRunner = save.get("dialogue").unwrap();
    for (q, d) in [(&mut q, &mut d), (&mut loaded_q, &mut loaded_d)] {
        // Choice 0 is ungated and sets the failed quest's stage again.
        d.select(&story, q, 0).unwrap();
        ledger(q);
        q.update(&story, &Event::Refresh).unwrap();
        assert_eq!(q.quests["gift"].status, Status::Failed);
        assert_eq!(q.items["token"], 2);
        assert!(!q.flags.contains_key("done"));
        assert_eq!(q.journal, ["Find two tokens"]);
        d.select(&story, q, 1).unwrap();
    }
    assert_eq!(
        ron::to_string(&q).unwrap(),
        ron::to_string(&loaded_q).unwrap()
    );
    assert!(ron::to_string(&q).unwrap().contains("Failed"));
    let mut broken = story.clone();
    broken.dialogues.get_mut("guide").unwrap().nodes[0].choices[2].effects =
        vec![Effect::FailQuest("missing".into())];
    assert!(
        broken
            .validate(&catalog)
            .unwrap_err()
            .contains("unknown quest missing")
    );
}

/// A failed quest that was never started fails at its first stage.
#[test]
fn failing_an_unstarted_quest_records_it() {
    let story = fixture();
    let mut q = QuestManager::default();
    q.effect(&story, &Effect::FailQuest("gift".into())).unwrap();
    assert_eq!(q.quests["gift"].stage, "collect");
    assert_eq!(q.quests["gift"].status, Status::Failed);
    assert!(!q.allows(&Condition::QuestNotStarted("gift".into())));
    q.enter(&story, "gift", "collect").unwrap();
    assert_eq!(q.quests["gift"].status, Status::Failed);
    assert!(q.journal.is_empty());
}

#[test]
fn a_reward_cannot_forward_the_same_conversation_to_a_new_stage() {
    for source in ["before", "later"] {
        let mut story = fixture();
        let mut grant = story.quests["gift"].clone();
        grant.id = source.into();
        grant.stages[0].objectives = vec![Objective::TalkToNpc(7)];
        let mut gated = grant.clone();
        gated.id = "gate".into();
        gated.stages[0].conditions = vec![Condition::FlagTrue("met".into())];
        gated.stages[0].rewards.clear();
        story.quests.insert("gate".into(), gated);
        grant.stages[0].rewards = vec![
            Effect::SetQuestStage("gift".into(), "return".into()),
            Effect::SetFlag("met".into(), true),
        ];
        story.quests.insert(source.into(), grant);
        story.quests.get_mut("gift").unwrap().stages.push(Stage {
            id: "return".into(),
            journal: "Return".into(),
            objectives: vec![Objective::TalkToNpc(7)],
            conditions: vec![],
            rewards: vec![],
            next: None,
        });
        let mut q = QuestManager::default();
        q.enter(&story, "gift", "collect").unwrap();
        q.enter(&story, source, "collect").unwrap();
        q.enter(&story, "gate", "collect").unwrap();
        q.update(&story, &Event::Talk(7)).unwrap();
        assert_eq!(q.quests["gate"].status, Status::Active);
        assert_eq!(q.quests["gift"].stage, "return");
        assert_eq!(q.quests["gift"].status, Status::Active);
        q.update(&story, &Event::Talk(7)).unwrap();
        assert_eq!(q.quests["gift"].status, Status::Completed);
    }
}
