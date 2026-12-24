//! Quest and dialogue text schemas, independent of rendering assets.
mod locations;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// References available from the game item table and stable NPC keys.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Catalog {
    /// Item names in the game table. A game that hands its item table's names
    /// to [`crate::build::compile`] leaves this out of the file.
    #[serde(default)]
    pub items: BTreeSet<String>,
    /// NPC keys in the game world.
    pub npcs: BTreeSet<u64>,
}

/// A prerequisite shared by stages and dialogue choices.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Condition {
    /// The named quest has never been started.
    QuestNotStarted(String),
    /// At least this many items.
    HasItem(String, u32),
    /// The named quest is at this stage.
    QuestStageIs(String, String),
    /// A persistent flag is true.
    FlagTrue(String),
}
/// A deterministic state effect.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Effect {
    /// Grant items: queued in the quest manager for the game to put in the
    /// receiving inventory.
    GiveItem(String, u32),
    /// Fail a quest. A quest already completed or failed stays as it is.
    FailQuest(String),
    /// Start or move a quest to a stage.
    SetQuestStage(String, String),
    /// Set a persistent flag.
    SetFlag(String, bool),
    /// Queue combat with a stable NPC key.
    StartCombat(u64),
}
/// A stage objective; counts are retained in saves.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Objective {
    /// Reach a sphere in world coordinates.
    GoToLocation([f64; 3], f64),
    /// Speak to an NPC.
    TalkToNpc(u64),
    /// Hold a quantity of an item.
    CollectItems(String, u32),
    /// Defeat an NPC.
    DefeatTarget(u64),
}
/// One quest stage. No successor completes the quest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stage {
    /// Stable identifier.
    pub id: String,
    /// Journal entry on entering the stage.
    pub journal: String,
    /// All objectives must be satisfied.
    pub objectives: Vec<Objective>,
    /// Additional completion prerequisites.
    pub conditions: Vec<Condition>,
    /// Effects applied exactly once on completion.
    pub rewards: Vec<Effect>,
    /// Successor stage, or quest completion.
    pub next: Option<String>,
}
/// A quest definition, starting at its first stage.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Quest {
    /// Stable identifier.
    pub id: String,
    /// Journal title.
    pub title: String,
    /// Ordered stages.
    pub stages: Vec<Stage>,
}
/// A response; `None` explicitly exits the conversation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Choice {
    /// Display text.
    pub text: String,
    /// All prerequisites must hold.
    pub conditions: Vec<Condition>,
    /// Effects on selection.
    pub effects: Vec<Effect>,
    /// Next node or exit.
    pub next: Option<String>,
}
/// A dialogue node.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    /// Stable identifier.
    pub id: String,
    /// Speaker name.
    pub speaker: String,
    /// UTF-8 text lines.
    pub lines: Vec<String>,
    /// Responses in presentation order.
    pub choices: Vec<Choice>,
}
/// A conversation starting at its first node.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dialogue {
    /// Stable identifier.
    pub id: String,
    /// NPC owning this conversation.
    pub npc: u64,
    /// Nodes in authored order.
    pub nodes: Vec<Node>,
}
/// Validated story assets.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Story {
    /// Quests by stable ID.
    pub quests: BTreeMap<String, Quest>,
    /// Dialogues by stable ID.
    pub dialogues: BTreeMap<String, Dialogue>,
}
impl Story {
    /// Load and validate `quest/*.ron` and `dialogue/*.ron`. Either directory can be omitted.
    ///
    /// # Errors
    /// Parse errors include file, line and column; reference errors include the authored field path.
    pub fn load(root: &std::path::Path, catalog: &Catalog) -> Result<Self, String> {
        let mut story = Self::default();
        let mut locations = BTreeMap::new();
        for kind in ["quest", "dialogue"] {
            let dir = root.join(kind);
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && root.is_dir() => continue,
                Err(e) => return Err(format!("{}: {e}", dir.display())),
            };
            let mut paths = entries
                .map(|e| e.map(|e| e.path()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            paths.sort();
            for path in paths {
                if path.extension().is_none_or(|e| e != "ron") {
                    continue;
                }
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                if kind == "quest" {
                    let q: Quest =
                        ron::from_str(&text).map_err(|e| format!("{}:{e}", path.display()))?;
                    locations.insert(format!("quest/{}", q.id), (path.clone(), text.clone()));
                    if story.quests.insert(q.id.clone(), q).is_some() {
                        return Err(format!("{}: duplicate quest", path.display()));
                    }
                } else {
                    let d: Dialogue =
                        ron::from_str(&text).map_err(|e| format!("{}:{e}", path.display()))?;
                    locations.insert(format!("dialogue/{}", d.id), (path.clone(), text.clone()));
                    if story.dialogues.insert(d.id.clone(), d).is_some() {
                        return Err(format!("{}: duplicate dialogue", path.display()));
                    }
                }
            }
        }
        let mut location = (String::new(), String::new());
        story.validate_at(catalog, &mut location).map_err(|e| {
            if let Some((path, text)) = locations.get(&location.0) {
                let spans = locations::locations(text);
                let offset = spans.get(&location.1).copied().unwrap_or(0);
                let before = &text[..offset];
                let line = before.bytes().filter(|v| *v == b'\n').count() + 1;
                let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
                format!(
                    "{}:{line}:{column}: {}{}: {e}",
                    path.display(),
                    location.0,
                    location.1
                )
            } else {
                format!("{}: {e}", root.display())
            }
        })?;
        Ok(story)
    }
    /// Validate cross references and ensure every dialogue node can reach an exit.
    /// Returns an asset field path for semantic errors.
    pub fn validate(&self, catalog: &Catalog) -> Result<(), String> {
        self.validate_at(catalog, &mut (String::new(), String::new()))
    }
    fn validate_at(
        &self,
        catalog: &Catalog,
        location: &mut (String, String),
    ) -> Result<(), String> {
        let stage = |q: &str, s: &str| {
            self.quests
                .get(q)
                .is_some_and(|q| q.stages.iter().any(|v| v.id == s))
        };
        let item = |i: &str| {
            if catalog.items.contains(i) {
                Ok(())
            } else {
                Err(format!("unknown item {i}"))
            }
        };
        let npc = |n: &u64| {
            if catalog.npcs.contains(n) {
                Ok(())
            } else {
                Err(format!("unknown NPC {n}"))
            }
        };
        let condition = |c: &Condition| match c {
            Condition::QuestNotStarted(q) if !self.quests.contains_key(q) => {
                Err(format!("unknown quest {q}"))
            }
            Condition::HasItem(i, _) => item(i),
            Condition::QuestStageIs(q, s) if !stage(q, s) => {
                Err(format!("unknown quest/stage {q}/{s}"))
            }
            _ => Ok(()),
        };
        let effect = |e: &Effect| match e {
            Effect::GiveItem(i, _) => item(i),
            Effect::StartCombat(n) => npc(n),
            Effect::FailQuest(q) if !self.quests.contains_key(q) => {
                Err(format!("unknown quest {q}"))
            }
            Effect::SetQuestStage(q, s) if !stage(q, s) => {
                Err(format!("unknown quest/stage {q}/{s}"))
            }
            _ => Ok(()),
        };
        for (id, q) in &self.quests {
            // Each quest sets its own location first, so no error inherits another's.
            *location = (format!("quest/{id}"), "/id".into());
            if id != &q.id {
                return Err(format!("quest/{id}: invalid ID"));
            }
            location.1 = "/stages".into();
            if q.stages.is_empty() {
                return Err(format!("quest/{id}: empty stages"));
            }
            let mut ids = BTreeSet::new();
            for (si, s) in q.stages.iter().enumerate() {
                location.1 = format!("/stages/{si}");
                let check = || -> Result<(), String> {
                    if !ids.insert(&s.id) {
                        return Err("duplicate stage".into());
                    }
                    location.1 = format!("/stages/{si}/next/0");
                    if s.next.as_ref().is_some_and(|n| !stage(id, n)) {
                        return Err("unknown successor".into());
                    }
                    if s.next.as_ref() == Some(&s.id) {
                        return Err("stage names itself as next".into());
                    }
                    for (ci, c) in s.conditions.iter().enumerate() {
                        location.1 = format!("/stages/{si}/conditions/{ci}");
                        condition(c)?;
                    }
                    for (ei, e) in s.rewards.iter().enumerate() {
                        location.1 = format!("/stages/{si}/rewards/{ei}");
                        effect(e)?;
                    }
                    for (oi, o) in s.objectives.iter().enumerate() {
                        location.1 = format!("/stages/{si}/objectives/{oi}");
                        match o {
                            Objective::CollectItems(i, n) => {
                                item(i)?;
                                if *n == 0 {
                                    return Err("zero count".into());
                                }
                            }
                            Objective::TalkToNpc(n) | Objective::DefeatTarget(n) => npc(n)?,
                            Objective::GoToLocation(p, r)
                                if !r.is_finite()
                                    || *r <= 0.0
                                    || p.iter().any(|v| !v.is_finite()) =>
                            {
                                return Err("invalid location".into());
                            }
                            _ => (),
                        }
                    }
                    Ok(())
                };
                let mut check = check;
                check().map_err(|e| format!("quest/{id}/stage/{}: {e}", s.id))?;
            }
        }
        for (id, d) in &self.dialogues {
            // Each dialogue sets its own location first, so no error inherits another's.
            *location = (format!("dialogue/{id}"), "/id".into());
            if id != &d.id {
                return Err(format!("dialogue/{id}: invalid ID"));
            }
            location.1 = "/nodes".into();
            if d.nodes.is_empty() {
                return Err(format!("dialogue/{id}: empty nodes"));
            }
            location.1 = "/npc".into();
            npc(&d.npc).map_err(|e| format!("dialogue/{id}: {e}"))?;
            let mut ids = BTreeSet::new();
            for (ni, n) in d.nodes.iter().enumerate() {
                location.1 = format!("/nodes/{ni}");
                if !ids.insert(&n.id) || n.choices.is_empty() {
                    return Err(format!(
                        "dialogue/{id}/node/{}: duplicate or dead end",
                        n.id
                    ));
                }
                for (i, c) in n.choices.iter().enumerate() {
                    let mut check = || -> Result<(), String> {
                        location.1 = format!("/nodes/{ni}/choices/{i}/next/0");
                        if c.next
                            .as_ref()
                            .is_some_and(|next| !d.nodes.iter().any(|v| &v.id == next))
                        {
                            return Err("dangling branch".into());
                        }
                        for (ci, c) in c.conditions.iter().enumerate() {
                            location.1 = format!("/nodes/{ni}/choices/{i}/conditions/{ci}");
                            condition(c)?;
                        }
                        for (ei, e) in c.effects.iter().enumerate() {
                            location.1 = format!("/nodes/{ni}/choices/{i}/effects/{ei}");
                            effect(e)?;
                        }
                        Ok(())
                    };
                    check().map_err(|e| format!("dialogue/{id}/node/{}/choice/{i}: {e}", n.id))?;
                }
            }
            let mut exits = BTreeSet::new();
            loop {
                let old = exits.len();
                for n in &d.nodes {
                    if n.choices
                        .iter()
                        .any(|c| c.next.as_ref().is_none_or(|v| exits.contains(v)))
                    {
                        exits.insert(n.id.clone());
                    }
                }
                if exits.len() == old {
                    break;
                }
            }
            let stuck: Vec<_> = d
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| !exits.contains(&n.id))
                .collect();
            if let Some((_, first)) = stuck.first() {
                // Every stuck node has a successor that is also stuck. Follow
                // one deterministic edge until a node repeats; the prefix is
                // merely an approach to the cycle and must not be reported.
                let mut path = Vec::new();
                let mut node = *first;
                let cycle_start = loop {
                    if let Some(index) = path.iter().position(|id| *id == node.id.as_str()) {
                        break index;
                    }
                    path.push(node.id.as_str());
                    let next = node
                        .choices
                        .iter()
                        .find_map(|c| c.next.as_ref())
                        .expect("stuck nodes have successors");
                    node = stuck
                        .iter()
                        .find(|(_, n)| n.id == *next)
                        .expect("stuck successors cannot reach exits")
                        .1;
                };
                let ids = &path[cycle_start..];
                let (ni, first) = stuck
                    .iter()
                    .find(|(_, n)| n.id == ids[0])
                    .expect("cycle member is stuck");
                location.1 = format!("/nodes/{ni}");
                return Err(format!(
                    "dialogue/{id}/node/{}: cycle without exit through {}",
                    first.id,
                    ids.join(", ")
                ));
            }
            let mut reachable = BTreeSet::from([d.nodes[0].id.clone()]);
            loop {
                let old = reachable.len();
                for n in &d.nodes {
                    if reachable.contains(&n.id) {
                        for c in &n.choices {
                            if let Some(v) = &c.next {
                                reachable.insert(v.clone());
                            }
                        }
                    }
                }
                if old == reachable.len() {
                    break;
                }
            }
            if let Some((ni, n)) = d
                .nodes
                .iter()
                .enumerate()
                .find(|(_, n)| !reachable.contains(&n.id))
            {
                location.1 = format!("/nodes/{ni}");
                return Err(format!("dialogue/{id}/node/{}: unreachable", n.id));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_locates_reference_in_effect_instead_of_spoken_text() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("quest")).unwrap();
        std::fs::create_dir(root.path().join("dialogue")).unwrap();
        let path = root.path().join("dialogue/welcome.ron");
        let text = "(\n id: \"welcome\", npc: 1,\n nodes: [(id: \"greeting\", speaker: \"Guide\", lines: [\"gift\"],\n choices: [(text: \"Accept gift\", conditions: [],\n effects: [GiveItem(\"gift\", 1)], next: None)])],\n)";
        std::fs::write(&path, text).unwrap();
        let error = Story::load(
            root.path(),
            &Catalog {
                items: BTreeSet::new(),
                npcs: [1].into(),
            },
        )
        .unwrap_err();
        assert_eq!(
            error,
            format!(
                "{}:5:12: dialogue/welcome/nodes/0/choices/0/effects/0: dialogue/welcome/node/greeting/choice/0: unknown item gift",
                path.display()
            )
        );
    }

    /// Copies the demo story into a temporary root, applies `edit` to the
    /// named file's text (or writes a new file), and returns the load error.
    fn broken(file: &str, edit: impl Fn(&str) -> String) -> (tempfile::TempDir, String) {
        let source =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
        let root = tempfile::tempdir().unwrap();
        for dir in ["quest", "dialogue"] {
            std::fs::create_dir(root.path().join(dir)).unwrap();
            let rel = format!("{dir}/welcome.ron");
            let text = std::fs::read_to_string(source.join(&rel)).unwrap();
            let text = if rel == file { edit(&text) } else { text };
            std::fs::write(root.path().join(&rel), text).unwrap();
        }
        if !file.ends_with("welcome.ron") {
            std::fs::write(root.path().join(file), edit("")).unwrap();
        }
        let catalog = Catalog {
            items: ["token".to_owned()].into(),
            npcs: [1].into(),
        };
        let error = Story::load(root.path(), &catalog).unwrap_err();
        (root, error)
    }

    /// Graph errors and empty quests point at their own node or file, never
    /// at a location an earlier check left behind (the three cases a review
    /// of the first story change reproduced, and a self-successor stage).
    #[test]
    fn errors_locate_their_own_node_and_file() {
        let extra = |node: &'static str| {
            move |text: &str| text.replacen("    )],\n)", &format!("    ), {node}],\n)"), 1)
        };
        let orphan = "(\n        id: \"orphan\", speaker: \"Guide\", lines: [],\n        choices: [(text: \"Bye\", conditions: [], effects: [], next: None)],\n    )";
        let cycle = "(\n        id: \"loop\", speaker: \"Guide\", lines: [],\n        choices: [(text: \"Again\", conditions: [], effects: [], next: Some(\"spin\"))],\n    ), (\n        id: \"spin\", speaker: \"Guide\", lines: [],\n        choices: [(text: \"Again\", conditions: [], effects: [], next: Some(\"loop\"))],\n    )";
        type Edit = Box<dyn Fn(&str) -> String>;
        let cases: [(&str, Edit, &str); 4] = [
            (
                "quest/zzz.ron",
                Box::new(|_: &str| "(\n    id: \"zzz\", title: \"Z\",\n    stages: [],\n)".into()),
                "quest/zzz.ron:3:13: quest/zzz/stages: quest/zzz: empty stages",
            ),
            (
                "dialogue/welcome.ron",
                Box::new(extra(orphan)),
                "dialogue/welcome.ron:14:8: dialogue/welcome/nodes/2: dialogue/welcome/node/orphan: unreachable",
            ),
            (
                "dialogue/welcome.ron",
                Box::new(extra(cycle)),
                "dialogue/welcome.ron:14:8: dialogue/welcome/nodes/2: dialogue/welcome/node/loop: cycle without exit through loop, spin",
            ),
            (
                "quest/welcome.ron",
                Box::new(|text: &str| text.replacen("next: None", "next: Some(\"gift\")", 1)),
                "quest/welcome.ron:6:58: quest/welcome/stages/0/next/0: quest/welcome/stage/gift: stage names itself as next",
            ),
        ];
        for (file, edit, expected) in cases {
            let (root, error) = broken(file, edit);
            assert_eq!(error, format!("{}/{expected}", root.path().display()));
        }
    }

    #[test]
    fn cycle_location_excludes_its_predecessor() {
        let (root, error) = broken("dialogue/welcome.ron", |_| {
            "(id: \"welcome\", npc: 1, nodes: [\n (id: \"greeting\", speaker: \"Guide\", lines: [], choices: [(text: \"Go\", conditions: [], effects: [], next: Some(\"loop\"))]),\n (id: \"loop\", speaker: \"Guide\", lines: [], choices: [(text: \"Go\", conditions: [], effects: [], next: Some(\"spin\"))]),\n (id: \"spin\", speaker: \"Guide\", lines: [], choices: [(text: \"Go\", conditions: [], effects: [], next: Some(\"loop\"))])])".into()
        });
        assert_eq!(
            error,
            format!(
                "{}/dialogue/welcome.ron:3:2: dialogue/welcome/nodes/1: dialogue/welcome/node/loop: cycle without exit through loop, spin",
                root.path().display()
            )
        );
    }

    #[test]
    fn demo_source_locations() {
        let source =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
        let cases = [
            (
                "quest",
                "    )],",
                "    ), (\n        id: \"second\", journal: \"text: CollectItems(\\\"gift\\\", 1)\",\n        objectives: [CollectItems(\"gift\", 1)], conditions: [], rewards: [], next: None,\n    )],",
                9,
                22,
                "/stages/1/objectives/0",
                "quest/welcome/stage/second: unknown item gift",
            ),
            (
                "dialogue",
                "GiveItem(\"token\", 1)",
                "SetFlag(r#\"text: GiveItem(\"gift\", 1)\"#, true), GiveItem(\"gift\", 1)",
                7,
                105,
                "/nodes/0/choices/0/effects/2",
                "dialogue/welcome/node/greeting/choice/0: unknown item gift",
            ),
            (
                "dialogue",
                "effects: [SetQuestStage(\"welcome\", \"gift\"), GiveItem(\"token\", 1)]",
                "effects: [GiveItem(\"token\", 1), /* text: GiveItem(\"gift\", 1) /* nested */ */\n SetFlag(\"é\", true), GiveItem ( \"gift\", 1)]",
                8,
                22,
                "/nodes/0/choices/0/effects/2",
                "dialogue/welcome/node/greeting/choice/0: unknown item gift",
            ),
            (
                "dialogue",
                "GiveItem(\"token\", 1)",
                "GiveItem(\"gift\", 1)",
                7,
                58,
                "/nodes/0/choices/0/effects/1",
                "dialogue/welcome/node/greeting/choice/0: unknown item gift",
            ),
            (
                "dialogue",
                "SetQuestStage(\"welcome\", \"gift\")",
                "SetQuestStage(\"welcom\", \"gift\")",
                7,
                24,
                "/nodes/0/choices/0/effects/0",
                "dialogue/welcome/node/greeting/choice/0: unknown quest/stage welcom/gift",
            ),
            (
                "dialogue",
                "HasItem(\"token\", 1)",
                "HasItem(\"gift\", 1)",
                13,
                50,
                "/nodes/1/choices/0/conditions/0",
                "dialogue/welcome/node/farewell/choice/0: unknown item gift",
            ),
            (
                "quest",
                "CollectItems(\"token\", 1)",
                "CollectItems(\"welcome\", 1)",
                5,
                22,
                "/stages/0/objectives/0",
                "quest/welcome/stage/gift: unknown item welcome",
            ),
            (
                "dialogue",
                "QuestNotStarted(\"welcome\")",
                "QuestNotStarted(\"welcom\")",
                6,
                52,
                "/nodes/0/choices/0/conditions/0",
                "dialogue/welcome/node/greeting/choice/0: unknown quest welcom",
            ),
            (
                "dialogue",
                "QuestNotStarted(\"welcome\")",
                "QuestStageIs(\"welcom\", \"gift\")",
                6,
                52,
                "/nodes/0/choices/0/conditions/0",
                "dialogue/welcome/node/greeting/choice/0: unknown quest/stage welcom/gift",
            ),
            (
                "dialogue",
                "QuestNotStarted(\"welcome\")",
                "QuestStageIs(\"welcome\", \"bad\")",
                6,
                52,
                "/nodes/0/choices/0/conditions/0",
                "dialogue/welcome/node/greeting/choice/0: unknown quest/stage welcome/bad",
            ),
            (
                "dialogue",
                "npc: 1",
                "npc: 99",
                2,
                25,
                "/npc",
                "dialogue/welcome: unknown NPC 99",
            ),
            (
                "dialogue",
                "GiveItem(\"token\", 1)",
                "StartCombat(99)",
                7,
                58,
                "/nodes/0/choices/0/effects/1",
                "dialogue/welcome/node/greeting/choice/0: unknown NPC 99",
            ),
            (
                "quest",
                "CollectItems(\"token\", 1)",
                "TalkToNpc(99)",
                5,
                22,
                "/stages/0/objectives/0",
                "quest/welcome/stage/gift: unknown NPC 99",
            ),
            (
                "quest",
                "CollectItems(\"token\", 1)",
                "DefeatTarget(99)",
                5,
                22,
                "/stages/0/objectives/0",
                "quest/welcome/stage/gift: unknown NPC 99",
            ),
            (
                "dialogue",
                "next: Some(\"farewell\")",
                "next: Some(\n  \"missing\")",
                8,
                3,
                "/nodes/0/choices/0/next/0",
                "dialogue/welcome/node/greeting/choice/0: dangling branch",
            ),
        ];
        for (kind, old, new, line, column, field, message) in cases {
            let root = tempfile::tempdir().unwrap();
            for dir in ["quest", "dialogue"] {
                std::fs::create_dir(root.path().join(dir)).unwrap();
                let text = std::fs::read_to_string(source.join(dir).join("welcome.ron")).unwrap();
                std::fs::write(
                    root.path().join(dir).join("welcome.ron"),
                    if kind == dir {
                        text.replacen(old, new, 1)
                    } else {
                        text
                    },
                )
                .unwrap();
            }
            let catalog = Catalog {
                items: ["token".to_owned()].into(),
                npcs: [1].into(),
            };
            assert_eq!(
                Story::load(root.path(), &catalog).unwrap_err(),
                format!(
                    "{}:{line}:{column}: {kind}/welcome{field}: {message}",
                    root.path().join(kind).join("welcome.ron").display()
                ),
                "{new}"
            );
        }
    }
}
