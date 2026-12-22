//! Deterministic quest progression and persistent story effects.
use crate::story::{Condition, Effect, Objective, Story};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Quest lifecycle. Completed and failed quests are terminal: nothing moves them again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// Objectives are being tracked.
    Active,
    /// The final stage completed.
    Completed,
    /// A [`Effect::FailQuest`] failed the quest.
    Failed,
}
/// Saved progress of a quest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Progress {
    /// Current stage ID, retained on completion.
    pub stage: String,
    /// Objective counts in authored order.
    pub counts: Vec<u32>,
    /// Lifecycle state.
    pub status: Status,
}
/// Story state. Ordered collections make serialization and dumps deterministic.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct QuestManager {
    /// Started quests.
    pub quests: BTreeMap<String, Progress>,
    /// Persistent flags.
    pub flags: BTreeMap<String, bool>,
    /// Counts of story items the player holds, by name. The game writes them
    /// from its inventory before evaluating conditions and objectives.
    pub items: BTreeMap<String, u32>,
    /// Items given by effects and not yet in an inventory, in order. The game
    /// drains them with [`QuestManager::deliver`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gives: Vec<(String, u32)>,
    /// Journal entries in occurrence order.
    pub journal: Vec<String>,
    /// Combat requests for the game to drain in order.
    pub combat: Vec<u64>,
}
/// Recorded world event, supplied by the game simulation.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Player position.
    Position([f64; 3]),
    /// Conversation with an NPC.
    Talk(u64),
    /// NPC defeated.
    Defeat(u64),
    /// Reevaluate inventory and conditions.
    Refresh,
}
impl QuestManager {
    /// Check a prerequisite against persistent state.
    pub fn allows(&self, c: &Condition) -> bool {
        match c {
            Condition::QuestNotStarted(q) => !self.quests.contains_key(q),
            Condition::HasItem(i, n) => self.items.get(i).copied().unwrap_or(0) >= *n,
            Condition::FlagTrue(f) => self.flags.get(f).copied().unwrap_or(false),
            Condition::QuestStageIs(q, s) => self
                .quests
                .get(q)
                .is_some_and(|p| p.status == Status::Active && &p.stage == s),
        }
    }
    /// Enter a stage, recording its journal entry. Entering a completed or
    /// failed quest changes nothing, so a late `SetQuestStage` can't revive
    /// it or stop the game.
    ///
    /// # Errors
    ///
    /// An unknown quest or stage.
    pub fn enter(&mut self, story: &Story, quest: &str, stage: &str) -> Result<(), String> {
        let s = story
            .quests
            .get(quest)
            .and_then(|q| q.stages.iter().find(|s| s.id == stage))
            .ok_or_else(|| format!("unknown quest/stage {quest}/{stage}"))?;
        if self
            .quests
            .get(quest)
            .is_some_and(|p| p.status != Status::Active)
        {
            return Ok(());
        }
        if self
            .quests
            .get(quest)
            .is_some_and(|p| p.stage == stage && p.status == Status::Active)
        {
            return Ok(());
        }
        self.quests.insert(
            quest.into(),
            Progress {
                stage: stage.into(),
                counts: vec![0; s.objectives.len()],
                status: Status::Active,
            },
        );
        self.journal.push(s.journal.clone());
        Ok(())
    }
    /// Apply a validated effect.
    ///
    /// # Errors
    ///
    /// An unknown quest or stage in the effect.
    pub fn effect(&mut self, story: &Story, effect: &Effect) -> Result<(), String> {
        match effect {
            Effect::GiveItem(i, n) => self.gives.push((i.clone(), *n)),
            Effect::FailQuest(q) => self.fail(story, q)?,
            Effect::SetFlag(f, b) => {
                self.flags.insert(f.clone(), *b);
            }
            Effect::SetQuestStage(q, s) => self.enter(story, q, s)?,
            Effect::StartCombat(n) => self.combat.push(*n),
        }
        Ok(())
    }
    /// Fail a quest: an active one keeps its stage and counts, and one never
    /// started fails at its first stage. A terminal quest stays as it is.
    ///
    /// # Errors
    ///
    /// An unknown or empty quest.
    pub fn fail(&mut self, story: &Story, quest: &str) -> Result<(), String> {
        let first = story
            .quests
            .get(quest)
            .and_then(|q| q.stages.first())
            .ok_or_else(|| format!("unknown quest {quest}"))?;
        let p = self.quests.entry(quest.into()).or_insert_with(|| Progress {
            stage: first.id.clone(),
            counts: vec![0; first.objectives.len()],
            status: Status::Active,
        });
        if p.status == Status::Active {
            p.status = Status::Failed;
        }
        Ok(())
    }
    /// Hand queued items to the game in order. `put` places a grant in the
    /// receiving inventory and returns how many didn't fit; those stay queued,
    /// in order, for the next call.
    pub fn deliver(&mut self, mut put: impl FnMut(&str, u32) -> u32) {
        let mut left = Vec::new();
        for (item, n) in std::mem::take(&mut self.gives) {
            let rest = put(&item, n);
            if rest > 0 {
                left.push((item, rest));
            }
        }
        self.gives = left;
    }
    /// Update objectives and complete satisfied stages. One event applies only to the stage active at its arrival.
    ///
    /// # Errors
    ///
    /// A saved stage or objective count that no longer matches the story.
    pub fn update(&mut self, story: &Story, event: &Event) -> Result<(), String> {
        // Evaluate every stage against the same pre-reward flags and quest states.
        let mut updates = Vec::new();
        for (id, p) in &self.quests {
            if p.status != Status::Active {
                continue;
            }
            let s = story
                .quests
                .get(id)
                .and_then(|q| q.stages.iter().find(|s| s.id == p.stage))
                .ok_or("saved quest stage missing")?;
            if p.counts.len() != s.objectives.len() {
                return Err("saved objective count mismatch".into());
            }
            let mut counts = p.counts.clone();
            for (i, o) in s.objectives.iter().enumerate() {
                let met = match (o, event) {
                    (Objective::GoToLocation(target, radius), Event::Position(pos)) => {
                        target
                            .iter()
                            .zip(pos)
                            .map(|(a, b)| (a - b) * (a - b))
                            .sum::<f64>()
                            <= radius * radius
                    }
                    (Objective::TalkToNpc(a), Event::Talk(b))
                    | (Objective::DefeatTarget(a), Event::Defeat(b)) => a == b,
                    _ => false,
                };
                if let Objective::CollectItems(item, required) = o {
                    counts[i] = self.items.get(item).copied().unwrap_or(0).min(*required);
                } else if met {
                    counts[i] = 1;
                }
            }
            let done = s.objectives.iter().zip(&counts).all(|(o, n)| {
                *n >= match o {
                    Objective::CollectItems(_, n) => *n,
                    _ => 1,
                }
            }) && s.conditions.iter().all(|c| self.allows(c));
            if done || counts != p.counts {
                updates.push((id.clone(), counts, done.then_some(s)));
            }
        }

        let mut rewards = Vec::new();
        for (id, counts, completed) in updates {
            let progress = self.quests.get_mut(&id).expect("quest remains present");
            progress.counts = counts;
            if let Some(stage) = completed {
                if let Some(next) = &stage.next {
                    self.enter(story, &id, next)?;
                } else {
                    progress.status = Status::Completed;
                }
                rewards.extend(&stage.rewards);
            }
        }
        for effect in rewards {
            self.effect(story, effect)?;
        }
        Ok(())
    }
}
