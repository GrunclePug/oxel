//! Deterministic inventory transactions and saved timed crafting.
use crate::SkillError;
use crate::recipe::{Quantity, Recipe as AssetRecipe, RecipeId};
use oxel_core::{Dump, DumpError, EntityKey, Registry, Sim};
use oxel_inventory::{Catalog, Container, ItemId, Stack, TradeError};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};

/// Resolved recipe; output stacks have no per-stack data until the game assigns it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipe {
    /// Asset identity, recorded in events.
    pub id: RecipeId,
    /// Ordered input quantities.
    pub inputs: Vec<(ItemId, u64)>,
    /// Ordered output quantities.
    pub outputs: Vec<(ItemId, u64)>,
    /// Required station kind.
    pub station: Option<String>,
    /// Ticks to completion.
    pub duration: u64,
}
impl Recipe {
    /// Resolve text names through the game's catalog.
    ///
    /// # Errors
    /// Returns the missing name, or a malformed recipe error.
    pub fn resolve(
        id: RecipeId,
        asset: &AssetRecipe,
        mut item: impl FnMut(&str) -> Option<ItemId>,
    ) -> Result<Self, String> {
        let mut quantities = |qs: &[Quantity]| {
            qs.iter()
                .map(|q| {
                    item(&q.item)
                        .map(|id| (id, q.count))
                        .ok_or_else(|| format!("unknown item {}", q.item))
                })
                .collect::<Result<Vec<_>, _>>()
        };
        let recipe = Self {
            id,
            inputs: quantities(&asset.inputs)?,
            outputs: quantities(&asset.outputs)?,
            station: asset.station.clone(),
            duration: asset.duration,
        };
        recipe.validate().map_err(|e| e.to_string())?;
        Ok(recipe)
    }
    fn validate(&self) -> Result<(), SkillError> {
        let mut totals = Vec::new();
        for (index, qs) in [&self.inputs, &self.outputs].into_iter().enumerate() {
            if qs.is_empty() {
                return Err(SkillError::InvalidRecipe);
            }
            let mut seen = BTreeSet::new();
            let mut total = BTreeMap::<ItemId, u64>::new();
            for &(id, count) in qs {
                if count == 0 {
                    return Err(SkillError::InvalidRecipe);
                }
                if !seen.insert(id) && index == 0 {
                    return Err(SkillError::InvalidRecipe);
                }
                let sum = total.entry(id).or_default();
                *sum = sum.saturating_add(count);
            }
            totals.push(total);
        }
        if totals[0] == totals[1] {
            return Err(SkillError::InvalidRecipe);
        }
        Ok(())
    }
    fn check<K>(&self, items: &Catalog<K>, station: Option<&str>) -> Result<(), SkillError> {
        self.validate()?;
        if self.station.as_deref().is_some_and(|s| Some(s) != station) {
            return Err(SkillError::WrongStation);
        }
        for &(id, _) in self.inputs.iter().chain(&self.outputs) {
            if items.get(id).is_none() {
                return Err(SkillError::UnknownItem(id));
            }
        }
        Ok(())
    }
}
fn take<D: Clone + PartialEq>(
    inv: &mut Container<D>,
    recipe: &Recipe,
) -> Result<Vec<Stack<D>>, TradeError> {
    let mut taken = Vec::new();
    for &(id, count) in &recipe.inputs {
        taken.extend(inv.take_out(id, count)?);
    }
    Ok(taken)
}
fn produce<K, D: Clone + PartialEq>(
    inv: &mut Container<D>,
    items: &Catalog<K>,
    recipe: &Recipe,
) -> Result<(), TradeError> {
    for &(id, count) in &recipe.outputs {
        inv.make(items, Stack::new(id, count))?;
    }
    Ok(())
}
/// Craft a whole recipe, counting capacity after input removal. Outputs may go
/// to slots with [`oxel_inventory::Rule::Output`], as in a machine.
///
/// # Errors
/// Returns item, station or capacity errors; inventory stays byte-identical on failure.
pub fn craft<K, D: Clone + PartialEq>(
    inv: &mut Container<D>,
    items: &Catalog<K>,
    recipe: &Recipe,
    station: Option<&str>,
) -> Result<(), SkillError> {
    recipe.check(items, station)?;
    let mut staged = inv.clone();
    take(&mut staged, recipe)?;
    produce(&mut staged, items, recipe)?;
    *inv = staged;
    Ok(())
}

/// A completed transaction, appended only after the outputs commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crafted {
    /// Crafter's stable entity key.
    pub crafter: EntityKey,
    /// Recipe asset identity.
    pub recipe: RecipeId,
    /// Actual quantities produced.
    pub outputs: Vec<(ItemId, u64)>,
}
/// Ordered crafting events, cleared by the game each tick.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftLog {
    events: Vec<Crafted>,
}
impl CraftLog {
    /// Successful crafts in call order.
    pub fn events(&self) -> &[Crafted] {
        &self.events
    }
    /// Clear events at a tick boundary.
    pub fn clear(&mut self) {
        self.events.clear();
    }
    fn record(&mut self, crafter: EntityKey, recipe: &Recipe) {
        self.events.push(Crafted {
            crafter,
            recipe: recipe.id,
            outputs: recipe.outputs.clone(),
        });
    }
    /// Perform and log an instant transaction.
    ///
    /// # Errors
    /// As [`craft`]; failed calls change neither inventory nor log.
    pub fn craft<K, D: Clone + PartialEq>(
        &mut self,
        crafter: EntityKey,
        inv: &mut Container<D>,
        items: &Catalog<K>,
        recipe: &Recipe,
        station: Option<&str>,
    ) -> Result<(), SkillError> {
        craft(inv, items, recipe, station)?;
        self.record(crafter, recipe);
        Ok(())
    }
    /// Dump progress components and the event resource.
    ///
    /// # Errors
    /// Returns serialization errors.
    pub fn dump<D: Clone + PartialEq + Serialize + Send + Sync + 'static>(
        &self,
        sim: &Sim,
        out: &mut Dump,
    ) -> Result<(), DumpError> {
        out.component::<Crafting<D>>(sim, "Crafting")?;
        out.resource("crafting", self)
    }
}

/// Saved transaction state; refund stacks retain their exact per-stack data.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Crafting<D> {
    /// Ready to start.
    #[default]
    Idle,
    /// Inputs are held outside the inventory until completion or cancellation.
    Working {
        /// Snapshot of the recipe so balance edits cannot change a pending craft.
        recipe: Recipe,
        /// Completed ticks, saturated at duration.
        elapsed: u64,
        /// Exact removed stacks.
        taken: Vec<Stack<D>>,
    },
    /// Unreturned inputs after cancellation or blocked completion.
    Refund(Vec<Stack<D>>),
}
impl<D: Clone + PartialEq> Crafting<D> {
    /// Take inputs atomically and start work. Station permission is checked at start.
    ///
    /// # Errors
    /// Busy, station, invalid recipe or missing input; no state changes on error.
    pub fn start<K>(
        &mut self,
        inv: &mut Container<D>,
        items: &Catalog<K>,
        recipe: &Recipe,
        station: Option<&str>,
    ) -> Result<(), SkillError> {
        if !matches!(self, Self::Idle) {
            return Err(SkillError::CraftBusy);
        }
        recipe.check(items, station)?;
        let mut staged = inv.clone();
        let taken = take(&mut staged, recipe)?;
        *inv = staged;
        *self = Self::Working {
            recipe: recipe.clone(),
            elapsed: 0,
            taken,
        };
        Ok(())
    }
    /// Cancel work. Call [`Self::refund`] to deliver the retained inputs.
    pub fn cancel(&mut self) {
        if let Self::Working { taken, .. } = self {
            *self = Self::Refund(std::mem::take(taken));
        }
    }
    /// Advance one tick. Blocked completion becomes a refund without committing outputs.
    /// Refunds are explicitly retried by the game with [`Self::refund`].
    ///
    /// # Errors
    /// Capacity on completion; inputs remain in pending refund.
    pub fn tick<K>(
        &mut self,
        crafter: EntityKey,
        inv: &mut Container<D>,
        items: &Catalog<K>,
        log: &mut CraftLog,
    ) -> Result<(), SkillError> {
        let Self::Working {
            recipe,
            elapsed,
            taken,
        } = self
        else {
            return Ok(());
        };
        *elapsed = elapsed.saturating_add(1).min(recipe.duration);
        if *elapsed < recipe.duration {
            return Ok(());
        }
        let mut staged = inv.clone();
        if let Err(error) = produce(&mut staged, items, recipe) {
            *self = Self::Refund(std::mem::take(taken));
            return Err(error.into());
        }
        *inv = staged;
        log.record(crafter, recipe);
        *self = Self::Idle;
        Ok(())
    }
    /// Deliver as much pending refund as fits, retaining every leftover in order.
    pub fn refund<K>(&mut self, inv: &mut Container<D>, items: &Catalog<K>) {
        let Self::Refund(stacks) = self else {
            return;
        };
        stacks.retain_mut(|stack| {
            stack.count -= inv.put_some(items, stack.clone());
            stack.count > 0
        });
        if stacks.is_empty() {
            *self = Self::Idle;
        }
    }
}
/// Register a game's crafting component for exact saves.
///
/// # Panics
/// Panics if the component was already registered.
pub fn register<D: Clone + PartialEq + Serialize + DeserializeOwned + Send + Sync + 'static>(
    registry: &mut Registry,
) {
    registry.component::<Crafting<D>>("Crafting");
}
