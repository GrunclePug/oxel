//! A standalone hearth crafting scenario, driven by a saved text script.
use oxel_core::crafting::{CraftLog, Crafting, Recipe};
use oxel_core::{Dump, Inventory, Sim, Stack};
use serde::Deserialize;

use crate::{assets, outfit};

/// Recorded operations for the small crafting scenario.
#[derive(Clone, Debug, Deserialize)]
pub enum Step {
    /// Put a game item in the pack.
    Add(String, u32),
    /// Take an item out of the pack.
    Remove(String, u32),
    /// Attempt a whole transaction by recipe name.
    Craft(String),
    /// Start timed work at the hearth.
    Start(String),
    /// Advance the requested number of fixed ticks.
    Tick(u32),
    /// Cancel work, retaining a refund.
    Cancel,
    /// Retry a pending refund.
    Refund,
}

/// Replay the demo's one-slot pack beside a hearth, dumping each operation.
/// Errors from item operations appear in the dump and do not stop the scenario.
///
/// # Errors
/// Returns invalid script, item or recipe names, or serialization errors.
pub fn run(script: &str) -> anyhow::Result<Vec<String>> {
    let steps: Vec<Step> = ron::from_str(script)?;
    let mut sim = Sim::new(100);
    let (_, key) = sim.spawn((Inventory::<u32>::fixed(1, None), Crafting::<u32>::default()));
    let mut inv = Inventory::<u32>::fixed(1, None);
    let mut progress = Crafting::<u32>::default();
    let mut log = CraftLog::default();
    let mut dumps = Vec::new();
    for step in steps {
        log.clear();
        let mut errors = Vec::new();
        let item = |name: &str| {
            outfit::story_item(name).ok_or_else(|| anyhow::anyhow!("unknown item {name}"))
        };
        let recipe = |name: &str| -> anyhow::Result<Recipe> {
            let (index, (_, asset)) = assets::recipes()
                .iter()
                .enumerate()
                .find(|(_, (n, _))| n == name)
                .ok_or_else(|| anyhow::anyhow!("unknown recipe {name}"))?;
            Recipe::resolve(
                oxel_asset::craft::RecipeId(u32::try_from(index)?),
                asset,
                outfit::story_item,
            )
            .map_err(anyhow::Error::msg)
        };
        let result = match step {
            Step::Add(name, count) => inv
                .add(&outfit::ITEMS, Stack::new(item(&name)?, count))
                .and_then(|left| {
                    if left.is_some() {
                        Err(oxel_core::ItemError::NoRoom)
                    } else {
                        Ok(())
                    }
                }),
            Step::Remove(name, count) => inv.remove(item(&name)?, count).map(|_| ()),
            Step::Craft(name) => log.craft(
                key,
                &mut inv,
                &outfit::ITEMS,
                &recipe(&name)?,
                Some("hearth"),
            ),
            Step::Start(name) => {
                progress.start(&mut inv, &outfit::ITEMS, &recipe(&name)?, Some("hearth"))
            }
            Step::Tick(ticks) => {
                for _ in 0..ticks {
                    sim.tick.0 += 1;
                    if let Err(e) = progress.tick(key, &mut inv, &outfit::ITEMS, &mut log) {
                        errors.push(e.to_string());
                    }
                }
                Ok(())
            }
            Step::Cancel => {
                progress.cancel();
                Ok(())
            }
            Step::Refund => progress.refund(&mut inv, &outfit::ITEMS),
        };
        if let Err(e) = result {
            errors.push(e.to_string());
        }
        let entity = sim.entity(key).expect("scenario entity exists");
        *sim.world.get::<&mut Inventory<u32>>(entity)? = inv.clone();
        *sim.world.get::<&mut Crafting<u32>>(entity)? = progress.clone();
        let mut dump = Dump::new(&sim);
        dump.component::<Inventory<u32>>(&sim, "Inventory")?;
        log.dump::<u32>(&sim, &mut dump)?;
        dump.resource("station", &"hearth")?;
        dump.resource("errors", &errors)?;
        dumps.push(dump.finish());
    }
    Ok(dumps)
}
