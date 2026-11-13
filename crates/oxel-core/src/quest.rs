//! Deterministic quest progression and persistent story effects.
use oxel_asset::story::{Condition, Effect, Objective, Story};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Quest lifecycle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// Objectives are being tracked.
    Active,
    /// The final stage completed.
    Completed,
    /// The game marked the quest as failed.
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
    /// Story item ledger; games synchronize their inventory before evaluating.
    pub items: BTreeMap<String, u32>,
    /// Journal entries in occurrence order.
    pub journal: Vec<String>,
    /// Combat requests for the game to drain in order.
    pub combat: Vec<u64>,
}
/// Recorded world event, supplied by the game simulation.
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
    /// Enter a stage, recording its journal entry. Unknown IDs and terminal quests return an error.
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
            return Err(format!("quest {quest} is terminal"));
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
    pub fn effect(&mut self, story: &Story, effect: &Effect) -> Result<(), String> {
        match effect {
            Effect::GiveItem(i, n) => {
                let count = self.items.entry(i.clone()).or_default();
                *count = count.saturating_add(*n);
            }
            Effect::SetFlag(f, b) => {
                self.flags.insert(f.clone(), *b);
            }
            Effect::SetQuestStage(q, s) => self.enter(story, q, s)?,
            Effect::StartCombat(n) => self.combat.push(*n),
        }
        Ok(())
    }
    /// Update objectives and complete satisfied stages. One event applies only to the stage active at its arrival.
    pub fn update(&mut self, story: &Story, event: &Event) -> Result<(), String> {
        let ids: Vec<_> = self.quests.keys().cloned().collect();
        for id in ids {
            let p = &self.quests[&id];
            if p.status != Status::Active {
                continue;
            }
            let s = story
                .quests
                .get(&id)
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
            self.quests
                .get_mut(&id)
                .expect("quest remains present")
                .counts = counts;
            if done {
                self.quests
                    .get_mut(&id)
                    .expect("quest remains present")
                    .status = if s.next.is_some() {
                    Status::Active
                } else {
                    Status::Completed
                };
                for e in &s.rewards {
                    self.effect(story, e)?;
                }
                if let Some(next) = &s.next {
                    self.enter(story, &id, next)?;
                }
            }
        }
        Ok(())
    }
}
