//! Isolated village resource scenario with a cumulative clock and saved node store.
use crate::{assets, outfit};
use oxel_core::glam::DVec3;
use oxel_core::{Dump, EntityKey, Sim};
use oxel_inventory::{ChangeLog, Container, Stack};
use oxel_lifeskill::gather::{NodeKey, NodeStore, ResourceNode};
use serde::{Deserialize, Serialize};

/// Game time since the start; advances even away from the village.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GatherClock {
    /// Total game hours, never wrapped at midnight.
    pub hours: f64,
}
impl GatherClock {
    /// Advance fixed ticks using the same day length as VillageClock.
    pub fn advance(&mut self, ticks: u32, day_minutes: f64) {
        if day_minutes.is_finite() && day_minutes > 0.0 {
            self.hours += f64::from(ticks) * oxel_core::TICK_DT * 24.0 / (day_minutes * 60.0);
        }
    }
}

/// Recorded scenario commands.
#[derive(Deserialize)]
pub enum Step {
    /// Start a node by placement index.
    Start(usize),
    /// Advance work and clock by fixed ticks.
    Tick(u32),
    /// Advance the clock while chunks are absent.
    Advance(u32),
    /// Round trip all scenario state through text.
    SaveLoad,
}

#[derive(Serialize, Deserialize)]
struct State {
    clock: GatherClock,
    store: NodeStore,
    pack: Container<u32>,
    log: ChangeLog<EntityKey>,
    drops: Vec<Stack<u32>>,
}

/// Replay two independently authored node kinds beside the village.
/// Dumps include all state, including nodes absent from streaming residency.
///
/// # Errors
/// Returns script, item or serialization errors.
pub fn run(script: &str) -> anyhow::Result<Vec<String>> {
    let steps: Vec<Step> = ron::from_str(script)?;
    let mut sim = Sim::new(101);
    let (_, who) = sim.spawn(());
    let pos = DVec3::new(2050.0, 0.0, 2.0);
    let mut pack = Container::open(1);
    pack.set_limit(Some(30));
    let mut state = State {
        clock: GatherClock::default(),
        store: NodeStore::default(),
        pack,
        log: ChangeLog::new(),
        drops: Vec::new(),
    };
    let mut keys = Vec::new();
    for (i, (_, kind)) in assets::gather_kinds().iter().enumerate() {
        let key = NodeKey {
            kind: oxel_lifeskill::gather::KindId(u32::try_from(i)?),
            x: 256,
            z: 0,
        };
        keys.push(key);
        state.store.load(
            ResourceNode::new(key, pos, kind.clone(), 101 + u64::try_from(i)?),
            0.0,
        );
    }
    let mut dumps = Vec::new();
    for step in steps {
        state.log.clear();
        let mut started = None;
        match step {
            Step::Start(i) => {
                let node = state
                    .store
                    .0
                    .get_mut(keys.get(i).ok_or_else(|| anyhow::anyhow!("unknown node"))?)
                    .expect("placement exists");
                started = Some(node.start(who, pos, state.clock.hours));
            }
            Step::Tick(ticks) => {
                for _ in 0..ticks {
                    state.clock.advance(1, 24.0);
                    sim.tick.0 += 1;
                    for node in state.store.0.values_mut() {
                        node.refresh(state.clock.hours);
                        if let Some(left) = node.tick(
                            who,
                            pos,
                            &mut state.pack,
                            &outfit::ITEMS,
                            &mut state.log,
                            outfit::story_item,
                        )? {
                            state.drops.push(left);
                        }
                    }
                }
            }
            Step::Advance(ticks) => {
                state.clock.advance(ticks, 24.0);
                sim.tick.0 += u64::from(ticks);
            }
            Step::SaveLoad => {
                state = ron::from_str(&ron::to_string(&state)?)?;
            }
        }
        let mut dump = Dump::new(&sim);
        dump.resource("state", &state)?;
        dump.resource("started", &started)?;
        dumps.push(dump.finish());
    }
    Ok(dumps)
}
