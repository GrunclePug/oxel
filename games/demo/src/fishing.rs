//! Recorded fishing scenario at a small sea-side jetty.
use oxel_core::{
    glam::{DVec2, DVec3},
    *,
};
use oxel_inventory::{Inventory, ItemDef, ItemId, ItemLog, ItemTable, Stack};
use oxel_lifeskill::fishing::*;
use oxel_water::{Area, Pool, Water, WaterBody, WaterScene};
use serde::{Deserialize, Serialize};

/// Recorded game commands; timings and fish belong to this scenario.
#[derive(Deserialize)]
pub enum Step {
    /// Cast from the jetty toward the sea.
    Cast,
    /// Advance fixed ticks without a reaction.
    Tick(u32),
    /// React on the next tick.
    React,
    /// Cancel the active line.
    Cancel,
    /// Save and reload scenario state as text.
    SaveLoad,
}
/// The scenario state, including every landed catch that did not fit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// Active or completed line.
    pub line: Option<FishingLine>,
    /// Small pack to exercise no-room handling on the second catch.
    pub pack: Inventory<()>,
    /// Ordered pick-up events.
    pub log: ItemLog,
    /// Catches left at the character's feet.
    pub drops: Vec<Stack<()>>,
    /// Fixed scenario tick.
    pub tick: u64,
    /// Independent cast seed sequence.
    pub casts: u64,
}
/// Character at the end of the jetty, in world metres.
pub const ORIGIN: DVec3 = DVec3::new(0.0, 0.5, 2.5);

/// Exact flat sea for this independently authored scenario.
pub fn water() -> Water {
    Water {
        bodies: vec![WaterBody::Pool(Pool {
            surface: 0.0,
            area: Area::Rect {
                min: DVec2::new(-64.0, -64.0),
                max: DVec2::new(64.0, 2.0),
            },
        })],
    }
}
fn items() -> ItemTable<()> {
    ItemTable::new([0, 1].map(|i| {
        (
            ItemId(i),
            ItemDef {
                max_stack: 1,
                weight: 1,
                slots: vec![],
                kind: (),
                garments: vec![],
                held: None,
            },
        )
    }))
    .expect("valid demo fish")
}
impl Default for State {
    fn default() -> Self {
        Self {
            line: None,
            pack: Inventory::fixed(1, None),
            log: ItemLog::new(),
            drops: vec![],
            tick: 0,
            casts: 0,
        }
    }
}
impl State {
    /// Apply a recorded command, returning the exact resulting dump.
    /// # Errors
    /// Invalid script data, delivery or text serialization.
    pub fn apply(&mut self, step: Step) -> anyhow::Result<String> {
        self.log.clear();
        match step {
            Step::Cast => {
                if self.line.as_ref().is_none_or(|l| l.phase() == Phase::Done) {
                    self.line = FishingLine::cast(
                        EntityKey(1),
                        ORIGIN,
                        DVec3::new(0.0, 3.0, -1.0),
                        &water(),
                        |_| Some(WaterBodyId(42)),
                        Timing {
                            range: 8.0,
                            movement: 0.5,
                            casting: 3,
                            bite_min: 4,
                            bite_max: 8,
                            window: 3,
                            reeling: 2,
                        },
                        CatchTable::new(
                            ron::from_str(include_str!("../data/fish-table.ron"))?,
                            &items(),
                        )?,
                        101 + self.casts,
                    );
                    self.casts += 1;
                }
            }
            Step::Tick(n) => {
                for _ in 0..n {
                    self.advance(false)?;
                }
            }
            Step::React => self.advance(true)?,
            Step::Cancel => {
                if let Some(l) = &mut self.line {
                    l.cancel();
                }
            }
            Step::SaveLoad => {
                let mut sim = Sim::new(101);
                sim.tick = Tick(self.tick);
                let kind = SaveKind {
                    game: "fishing-demo",
                    version: 1,
                };
                let registry = Registry::engine();
                let mut state = GameState::default();
                state.put("fishing", self)?;
                let text = save::write(kind, &registry, &sim, &[], state)?;
                let loaded = save::restore(save::read(&text, kind)?, &registry)?;
                *self = loaded.state.get("fishing")?;
            }
        }
        let mut sim = Sim::new(101);
        sim.tick = Tick(self.tick);
        let mut dump = Dump::new(&sim);
        dump.resource("fishing", self)?;
        Ok(dump.finish())
    }
    fn advance(&mut self, react: bool) -> anyhow::Result<()> {
        self.tick += 1;
        if let Some(l) = &mut self.line
            && let Some(left) = l.tick(ORIGIN, react, &mut self.pack, &items(), &mut self.log)?
        {
            self.drops.push(left);
        }
        Ok(())
    }
    /// Extract geometry and exact water for either renderer runner.
    pub fn extract(&self, out: &mut Snapshot, models: FishingModels) {
        out.tick = Tick(self.tick);
        out.water = Some(std::sync::Arc::new(WaterScene {
            water: water(),
            looks: vec![],
        }));
        out.lines = self
            .line
            .as_ref()
            .and_then(FishingLine::bobber)
            .and_then(|b| models.geometry(b))
            .into_iter()
            .collect();
    }
}
/// Replay the scenario and return a dump after each command.
/// # Errors
/// Script parsing, item or serialization errors.
pub fn run(script: &str) -> anyhow::Result<Vec<String>> {
    let mut state = State::default();
    ron::from_str::<Vec<Step>>(script)?
        .into_iter()
        .map(|s| state.apply(s))
        .collect()
}
