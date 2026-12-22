//! Demo story input and presentation data, saved on the player entity.
use std::collections::BTreeSet;
use std::sync::LazyLock;

use oxel_core::{InputFrame, Sim};
use oxel_inventory::{Inventory, Stack};
use oxel_quests::story::{Condition, Effect, Objective};
use oxel_quests::{
    dialogue::DialogueRunner,
    quest::{Event, QuestManager},
};
use serde::{Deserialize, Serialize};

use crate::item_names::ITEM_NAMES;
use crate::outfit::{ITEMS, story_item};

/// Persistent story state, exposed to the UI through the simulation world.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    /// Quest progress, flags, journal and items waiting for the pack.
    pub quests: QuestManager,
    /// The open conversation, if any.
    pub dialogue: DialogueRunner,
}

/// The item names the story mentions, the only ones whose counts it reads.
static STORY_ITEMS: LazyLock<BTreeSet<&'static str>> = LazyLock::new(|| {
    let story = crate::assets::story();
    let mut names = BTreeSet::new();
    let condition = |c: &'static Condition| match c {
        Condition::HasItem(i, _) => Some(i.as_str()),
        _ => None,
    };
    let effect = |e: &'static Effect| match e {
        Effect::GiveItem(i, _) => Some(i.as_str()),
        _ => None,
    };
    for s in story.quests.values().flat_map(|q| &q.stages) {
        names.extend(s.conditions.iter().filter_map(condition));
        names.extend(s.rewards.iter().filter_map(effect));
        names.extend(s.objectives.iter().filter_map(|o| match o {
            Objective::CollectItems(i, _) => Some(i.as_str()),
            _ => None,
        }));
    }
    for c in story
        .dialogues
        .values()
        .flat_map(|d| &d.nodes)
        .flat_map(|n| &n.choices)
    {
        names.extend(c.conditions.iter().filter_map(condition));
        names.extend(c.effects.iter().filter_map(effect));
    }
    names
});

/// Puts the items the story gave into her pack, then writes what the pack
/// holds of each story item back for conditions and objectives. A grant that
/// doesn't fit (the pack is full) stays queued, in order, and goes in on the
/// first tick it fits; nothing is lost and nothing is counted before it's in.
fn sync(quests: &mut QuestManager, pack: &mut Inventory<()>) {
    quests.deliver(|name, n| {
        let id = story_item(name).expect("the build checked story items against ITEM_NAMES");
        match pack.add(&ITEMS, Stack::new(id, n)) {
            Ok(rest) => rest.map_or(0, |s| s.count),
            Err(_) => n,
        }
    });
    quests.items = ITEM_NAMES
        .iter()
        .filter(|(name, _)| STORY_ITEMS.contains(name))
        .map(|(name, id)| (*name, pack.count(oxel_inventory::ItemId(*id))))
        .filter(|(_, n)| *n > 0)
        .map(|(name, n)| (name.to_owned(), n))
        .collect();
}

/// One tick of the story: Talk (J) opens the guide's dialogue, K and L pick
/// the first and second available responses, and J while it is open picks
/// the third or, when there is none, closes the conversation, so it can
/// always be left. Given items go into `pack`, and the quests update.
pub fn tick(
    sim: &mut Sim,
    player: oxel_core::EntityKey,
    input: &InputFrame<crate::Act>,
    pack: &mut Inventory<()>,
) -> anyhow::Result<()> {
    let Some(entity) = sim.entity(player) else {
        return Ok(());
    };
    if input.pressed(crate::Act::Talk) && sim.world.get::<&State>(entity).is_err() {
        sim.world.insert_one(entity, State::default())?;
    }
    let Ok(mut state) = sim.world.get::<&mut State>(entity) else {
        return Ok(());
    };
    let story = crate::assets::story();
    let state = &mut *state;
    let was_open = state.dialogue.current(story).is_some();
    // Escape closes an open conversation; the quests still sync below.
    let closing = was_open && input.pressed(crate::Act::CloseDialogue);
    if closing {
        state.dialogue = DialogueRunner::default();
    }
    if input.pressed(crate::Act::Talk) && !was_open {
        state
            .dialogue
            .start(story, "welcome")
            .map_err(anyhow::Error::msg)?;
    }
    for (action, nth) in [
        (crate::Act::ChooseFirst, 0),
        (crate::Act::ChooseSecond, 1),
        (crate::Act::Talk, 2),
    ] {
        if closing || !input.pressed(action) || (action == crate::Act::Talk && !was_open) {
            continue;
        }
        let index = state
            .dialogue
            .choices(story, &state.quests)
            .get(nth)
            .map(|(i, _)| *i);
        if let Some(index) = index {
            state
                .dialogue
                .select(story, &mut state.quests, index)
                .map_err(anyhow::Error::msg)?;
        } else if action == crate::Act::Talk {
            state.dialogue = DialogueRunner::default();
        }
    }
    sync(&mut state.quests, pack);
    state
        .quests
        .update(story, &Event::Refresh)
        .map_err(anyhow::Error::msg)?;
    sync(&mut state.quests, pack);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outfit::{Outfit, STAFF, TOKEN};
    use oxel_quests::quest::Status;

    #[test]
    fn story_third_response_leaves_unstarted_and_replays() {
        use oxel_core::{Action, SimRunner};
        let mut a = SimRunner::<crate::Demo>::new(17).unwrap();
        let mut b = SimRunner::<crate::Demo>::new(17).unwrap();
        for action in [Some(crate::Act::Talk), None, Some(crate::Act::Talk)] {
            let frame = InputFrame::new(0, action.map_or(0, |a| 1 << a.index()), [0, 0]);
            a.step(&frame).unwrap();
            b.step(&frame).unwrap();
            assert_eq!(a.dump().unwrap(), b.dump().unwrap());
        }
        let mut query = a.sim.world.query::<&State>();
        let state = query.iter().next().unwrap();
        assert!(state.dialogue.current(crate::assets::story()).is_none());
        assert!(state.quests.quests.is_empty());
    }

    /// J closes a conversation whose node has no third response, here the
    /// farewell after accepting the gift.
    #[test]
    fn talk_closes_a_node_without_a_third_response() {
        use oxel_core::{Action, SimRunner};
        let mut runner = SimRunner::<crate::Demo>::new(17).unwrap();
        for action in [
            Some(crate::Act::Talk),
            None,
            Some(crate::Act::ChooseFirst),
            None,
            Some(crate::Act::Talk),
        ] {
            let frame = InputFrame::new(0, action.map_or(0, |a| 1 << a.index()), [0, 0]);
            runner.step(&frame).unwrap();
        }
        let mut query = runner.sim.world.query::<&State>();
        let state = query.iter().next().unwrap();
        assert!(state.dialogue.current(crate::assets::story()).is_none());
        assert_eq!(state.quests.quests["welcome"].status, Status::Completed);
    }

    /// Escape (`CloseDialogue`) closes an open conversation, and the run replays.
    #[test]
    fn close_dialogue_closes_and_replays() {
        use oxel_core::{Action, SimRunner};
        let mut a = SimRunner::<crate::Demo>::new(17).unwrap();
        let mut b = SimRunner::<crate::Demo>::new(17).unwrap();
        for action in [
            Some(crate::Act::Talk),
            None,
            Some(crate::Act::CloseDialogue),
        ] {
            let frame = InputFrame::new(0, action.map_or(0, |a| 1 << a.index()), [0, 0]);
            a.step(&frame).unwrap();
            b.step(&frame).unwrap();
            assert_eq!(a.dump().unwrap(), b.dump().unwrap());
        }
        let mut query = a.sim.world.query::<&State>();
        let state = query.iter().next().unwrap();
        assert!(state.dialogue.current(crate::assets::story()).is_none());
    }

    fn accept(pack: &mut Inventory<()>) -> State {
        let story = crate::assets::story();
        let mut state = State::default();
        state.dialogue.start(story, "welcome").unwrap();
        state.dialogue.select(story, &mut state.quests, 0).unwrap();
        sync(&mut state.quests, pack);
        state.quests.update(story, &Event::Refresh).unwrap();
        state
    }

    /// The token the guide gives lands in her pack and completes the quest.
    #[test]
    fn a_given_item_reaches_the_pack() {
        let mut pack = Outfit::default().pack;
        let state = accept(&mut pack);
        assert_eq!(pack.count(TOKEN), 1);
        assert_eq!(state.quests.items["token"], 1);
        assert!(state.quests.gives.is_empty());
        assert_eq!(state.quests.quests["welcome"].status, Status::Completed);
    }

    /// With a full pack the token waits, the quest doesn't count it, and it
    /// goes in on the first sync after a slot frees.
    #[test]
    fn a_full_pack_keeps_the_gift_queued() {
        let story = crate::assets::story();
        let mut pack = Inventory::fixed(2, None);
        for _ in 0..2 {
            pack.add(&ITEMS, Stack::new(STAFF, 1)).unwrap();
        }
        let mut state = accept(&mut pack);
        assert_eq!(pack.count(TOKEN), 0);
        assert_eq!(state.quests.gives, [("token".to_owned(), 1)]);
        assert!(!state.quests.items.contains_key("token"));
        assert_eq!(state.quests.quests["welcome"].status, Status::Active);
        pack.remove(STAFF, 1).unwrap();
        sync(&mut state.quests, &mut pack);
        state.quests.update(story, &Event::Refresh).unwrap();
        assert_eq!(pack.count(TOKEN), 1);
        assert!(state.quests.gives.is_empty());
        assert_eq!(state.quests.quests["welcome"].status, Status::Completed);
    }

    /// The story is parsed once: every call hands out the same instance.
    #[test]
    fn the_story_is_parsed_once() {
        assert!(std::ptr::eq(crate::assets::story(), crate::assets::story()));
    }
}
