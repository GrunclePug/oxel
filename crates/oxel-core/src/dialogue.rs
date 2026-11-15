//! Saved branching dialogue traversal. Presentation reads available choices.
use crate::quest::QuestManager;
use oxel_asset::story::{Choice, Node, Story};
use serde::{Deserialize, Serialize};

/// Exact persistent conversation cursor.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DialogueRunner {
    /// Conversation ID, absent after exiting.
    pub dialogue: Option<String>,
    /// Current node ID.
    pub node: Option<String>,
}
impl DialogueRunner {
    /// Start a conversation. Unknown IDs leave the cursor unchanged.
    ///
    /// # Errors
    ///
    /// An unknown or empty dialogue.
    pub fn start(&mut self, story: &Story, id: &str) -> Result<(), String> {
        let first = story
            .dialogues
            .get(id)
            .and_then(|d| d.nodes.first())
            .ok_or("unknown or empty dialogue")?;
        self.dialogue = Some(id.into());
        self.node = Some(first.id.clone());
        Ok(())
    }
    /// Resolve the current node for presentation.
    pub fn current<'a>(&self, story: &'a Story) -> Option<&'a Node> {
        story
            .dialogues
            .get(self.dialogue.as_ref()?)?
            .nodes
            .iter()
            .find(|n| Some(&n.id) == self.node.as_ref())
    }
    /// Available responses with stable authored indices for input recording.
    pub fn choices<'a>(&self, story: &'a Story, quests: &QuestManager) -> Vec<(usize, &'a Choice)> {
        self.current(story)
            .map(|n| {
                n.choices
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.conditions.iter().all(|v| quests.allows(v)))
                    .collect()
            })
            .unwrap_or_default()
    }
    /// Select an authored index, rechecking prerequisites, and apply its
    /// effects atomically. Invalid choices change nothing.
    ///
    /// # Errors
    ///
    /// An unknown choice, unmet prerequisites, or an effect naming an unknown
    /// quest or stage.
    pub fn select(
        &mut self,
        story: &Story,
        quests: &mut QuestManager,
        index: usize,
    ) -> Result<(), String> {
        let c = self
            .current(story)
            .and_then(|n| n.choices.get(index))
            .ok_or("unknown choice")?;
        if !c.conditions.iter().all(|v| quests.allows(v)) {
            return Err("choice prerequisites unmet".into());
        }
        let mut next = quests.clone();
        for e in &c.effects {
            next.effect(story, e)?;
        }
        *quests = next;
        self.node = c.next.clone();
        if self.node.is_none() {
            self.dialogue = None;
        }
        Ok(())
    }
}
