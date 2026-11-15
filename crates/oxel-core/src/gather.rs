//! Saved, deterministic harvesting, independent of render residency.
use crate::glam::DVec3;
use crate::{
    Dump, DumpError, EntityKey, Inventory, ItemError, ItemId, ItemLog, ItemTable, Registry, Sim,
    Stack,
};
use oxel_asset::gather::Kind;
pub use oxel_asset::gather::KindId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Stable identity: kind and global eight-metre lattice coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NodeKey {
    /// Resource kind.
    pub kind: KindId,
    /// Global lattice x.
    pub x: i64,
    /// Global lattice z.
    pub z: i64,
}

/// Saved work in progress; only this character may advance it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Harvest {
    /// Stable character key.
    pub who: EntityKey,
    /// Completed fixed ticks.
    pub elapsed: u64,
}

/// Mutable node state. Keep it in a store even when its chunk unloads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResourceNode {
    /// Stable identity.
    pub key: NodeKey,
    /// Fixed world position.
    pub pos: DVec3,
    /// Immutable tuning snapshot, preserving active work across balance edits.
    pub kind: Kind,
    /// Independent seed.
    pub seed: u64,
    /// Lifetime completed harvest counter; regrowth never resets it.
    pub counter: u64,
    /// Harvests left in this cycle.
    pub remaining: u32,
    /// Cumulative game hour at depletion.
    pub depleted_at: Option<f64>,
    /// Largest observed cumulative game hour.
    pub observed_hours: f64,
    /// Active character and progress.
    pub active: Option<Harvest>,
}

impl ResourceNode {
    /// Construct a node from build-validated tuning.
    pub fn new(key: NodeKey, pos: DVec3, kind: Kind, seed: u64) -> Self {
        Self {
            key,
            pos,
            remaining: kind.harvests,
            kind,
            seed,
            counter: 0,
            depleted_at: None,
            observed_hours: 0.0,
            active: None,
        }
    }
    /// Advance the clock high-water mark and regrow if due. Invalid times are ignored.
    pub fn refresh(&mut self, hours: f64) {
        if hours.is_finite() {
            self.observed_hours = self.observed_hours.max(hours);
        }
        if self
            .depleted_at
            .is_some_and(|at| self.observed_hours - at >= self.kind.respawn_hours)
        {
            self.remaining = self.kind.harvests;
            self.depleted_at = None;
        }
    }
    fn in_range(&self, pos: DVec3) -> bool {
        pos.is_finite() && self.pos.distance_squared(pos) <= self.kind.range * self.kind.range
    }
    /// Start within range after updating the game clock. Returns false if busy or depleted.
    pub fn start(&mut self, who: EntityKey, pos: DVec3, hours: f64) -> bool {
        self.refresh(hours);
        if self.active.is_some() || self.remaining == 0 || !self.in_range(pos) {
            return false;
        }
        self.active = Some(Harvest { who, elapsed: 0 });
        true
    }
    /// Cancel only the named character's work.
    pub fn cancel(&mut self, who: EntityKey) {
        if self.active.as_ref().is_some_and(|h| h.who == who) {
            self.active = None;
        }
    }
    /// Advance one fixed tick. Leaving range cancels. A completed harvest consumes
    /// one charge and returns the stack that did not fit, for the game to drop.
    /// The node, inventory and pick-up events commit together.
    ///
    /// # Errors
    /// Unknown runtime item or invalid tuning; completion changes nothing on error.
    pub fn tick<K, D: Clone + PartialEq>(
        &mut self,
        who: EntityKey,
        pos: DVec3,
        inventory: &mut Inventory<D>,
        table: &ItemTable<K>,
        log: &mut ItemLog,
        mut item: impl FnMut(&str) -> Option<ItemId>,
    ) -> Result<Option<Stack<D>>, ItemError> {
        let Some(work) = self.active.as_ref() else {
            return Ok(None);
        };
        if work.who != who {
            return Ok(None);
        }
        if !self.in_range(pos) {
            self.active = None;
            return Ok(None);
        }
        let elapsed = work.elapsed.saturating_add(1);
        if elapsed < self.kind.duration {
            self.active.as_mut().expect("active work exists").elapsed = elapsed;
            return Ok(None);
        }
        let total = self
            .kind
            .yields
            .iter()
            .try_fold(0_u32, |sum, y| sum.checked_add(y.weight))
            .filter(|t| *t > 0)
            .ok_or(ItemError::InvalidRecipe)?;
        let mut choice = mix(self.seed ^ mix(self.counter)) % u64::from(total);
        let entry = self
            .kind
            .yields
            .iter()
            .find(|y| {
                if choice < u64::from(y.weight) {
                    true
                } else {
                    choice -= u64::from(y.weight);
                    false
                }
            })
            .ok_or(ItemError::InvalidRecipe)?;
        if entry.min == 0 || entry.max < entry.min || self.remaining == 0 {
            return Err(ItemError::InvalidRecipe);
        }
        let count = entry.min
            + u32::try_from(
                mix(self.seed ^ mix(self.counter) ^ 1)
                    % (u64::from(entry.max) - u64::from(entry.min) + 1),
            )
            .expect("count range fits u32");
        let id = item(&entry.item).ok_or(ItemError::InvalidRecipe)?;
        let left = log.pick_up(table, who, inventory, Stack::new(id, count))?;
        self.remaining -= 1;
        self.counter = self.counter.wrapping_add(1);
        self.active = None;
        if self.remaining == 0 {
            self.depleted_at = Some(self.observed_hours);
        }
        Ok(left)
    }
}

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Saved state for loaded and unloaded nodes, in stable key order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NodeStore(pub BTreeMap<NodeKey, ResourceNode>);
impl NodeStore {
    /// Load a placement without replacing previously saved state; catch up regrowth.
    pub fn load(&mut self, node: ResourceNode, hours: f64) -> &mut ResourceNode {
        let node = self.0.entry(node.key).or_insert(node);
        node.refresh(hours);
        node
    }
    /// Dump all nodes, including those whose chunks are unloaded.
    ///
    /// # Errors
    /// Returns serialization errors.
    pub fn dump(&self, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("gathering", self)
    }
}

/// Register node components for saves. Save a NodeStore through the game's resource state.
///
/// # Panics
/// Panics on duplicate registration.
pub fn register(registry: &mut Registry) {
    registry.component::<ResourceNode>("ResourceNode");
}

/// Dump node components alongside a game's store.
///
/// # Errors
/// Returns serialization errors.
pub fn dump(sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
    out.component::<ResourceNode>(sim, "ResourceNode")
}
