//! Demo story input and presentation data, saved on the player entity.
use oxel_core::{
    InputFrame, Sim,
    dialogue::DialogueRunner,
    quest::{Event, QuestManager},
};
use serde::{Deserialize, Serialize};

/// Persistent story state, exposed to the UI through the simulation world.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub quests: QuestManager,
    pub dialogue: DialogueRunner,
}

pub fn tick(
    sim: &mut Sim,
    player: oxel_core::EntityKey,
    input: &InputFrame<crate::Act>,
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
    if input.pressed(crate::Act::Talk) {
        state
            .dialogue
            .start(&story, "welcome")
            .map_err(anyhow::Error::msg)?;
    }
    for (action, index) in [(crate::Act::ChooseFirst, 0), (crate::Act::ChooseSecond, 1)] {
        if input.pressed(action)
            && state
                .dialogue
                .choices(&story, &state.quests)
                .iter()
                .any(|(i, _)| *i == index)
        {
            state
                .dialogue
                .select(&story, &mut state.quests, index)
                .map_err(anyhow::Error::msg)?;
        }
    }
    state
        .quests
        .update(&story, &Event::Refresh)
        .map_err(anyhow::Error::msg)?;
    Ok(())
}
