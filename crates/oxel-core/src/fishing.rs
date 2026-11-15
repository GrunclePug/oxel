//! Deterministic fishing primitives. Games own tuning, water identities and catches.
use crate::{
    Dump, DumpError, EntityKey, Inventory, ItemError, ItemId, ItemLog, ItemTable, Registry, Rng,
    Sim, Stack, Water, glam::DVec3,
};
use serde::{Deserialize, Serialize};

/// Stable water identity supplied by the game, never a resident vector index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyId(pub u64);

/// Game-set durations and distances, copied into each cast for saves.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timing {
    /// Maximum straight-line distance to the landing surface.
    pub range: f64,
    /// Maximum distance the character may move from the casting position.
    pub movement: f64,
    /// Ticks from cast to landing, at least one.
    pub casting: u32,
    /// Inclusive minimum wait after landing, at least one.
    pub bite_min: u32,
    /// Inclusive maximum wait after landing.
    pub bite_max: u32,
    /// Catch window duration, at least one.
    pub window: u32,
    /// Ticks from successful reaction to delivery, at least one.
    pub reeling: u32,
}

/// A validated weighted runtime catch table; zero-weight entries are permitted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatchTable {
    entries: Vec<(ItemId, u32)>,
    total: u32,
}
impl CatchTable {
    /// Validate item identities and a nonzero, nonoverflowing total weight.
    ///
    /// # Errors
    /// Unknown item or invalid total weight.
    pub fn new<K>(entries: Vec<(ItemId, u32)>, items: &ItemTable<K>) -> Result<Self, ItemError> {
        let mut total = 0_u32;
        for (id, weight) in &entries {
            items.get(*id)?;
            total = total.checked_add(*weight).ok_or(ItemError::InvalidRecipe)?;
        }
        if total == 0 {
            return Err(ItemError::InvalidRecipe);
        }
        Ok(Self { entries, total })
    }
    fn draw(&self, rng: &mut Rng) -> ItemId {
        let mut pick = rng.below(self.total);
        for &(id, weight) in &self.entries {
            if pick < weight {
                return id;
            }
            pick -= weight;
        }
        unreachable!("validated weights cover every draw")
    }
}

/// The phase of a cast, measured in fixed ticks since its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    /// Flying toward the surface.
    Casting,
    /// Landed, awaiting the bite.
    Waiting,
    /// Reaction window open.
    Bite,
    /// Successful reaction; pulling in a selected catch.
    Reeling,
    /// Terminal, whether caught, lost or cancelled.
    Done,
}

/// Snapshot-only line geometry; no rendering state returns to simulation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bobber {
    /// Character's stable identity.
    pub who: EntityKey,
    /// Line attachment in world coordinates.
    pub from: DVec3,
    /// Bobber in world coordinates.
    pub pos: DVec3,
    /// Current phase.
    pub phase: Phase,
}

/// Saved cast component. All tuning and random state belong to this cast.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FishingLine {
    who: EntityKey,
    body: BodyId,
    origin: DVec3,
    landing: DVec3,
    timing: Timing,
    table: CatchTable,
    rng: Rng,
    elapsed: u64,
    bite: u64,
    phase: Phase,
    reel_end: u64,
    caught: Option<ItemId>,
}
impl FishingLine {
    /// Probe below an above-target point and start a cast. `identify` maps the
    /// resident body index to a stable game identity. Tuning may vary per body.
    /// Invalid tuning, dry targets, missing identities and range failures return None.
    #[expect(
        clippy::too_many_arguments,
        reason = "cast has explicit game-owned inputs"
    )]
    pub fn cast(
        who: EntityKey,
        origin: DVec3,
        above: DVec3,
        water: &Water,
        identify: impl FnOnce(usize) -> Option<BodyId>,
        timing: Timing,
        table: CatchTable,
        seed: u64,
    ) -> Option<Self> {
        if !origin.is_finite()
            || !timing.range.is_finite()
            || timing.range <= 0.0
            || !timing.movement.is_finite()
            || timing.movement < 0.0
            || timing.casting == 0
            || timing.bite_min == 0
            || timing.bite_max < timing.bite_min
            || timing.window == 0
            || timing.reeling == 0
        {
            return None;
        }
        let (index, landing) = water.cast_surface(above)?;
        if origin.distance(landing) > timing.range {
            return None;
        }
        let body = identify(index)?;
        let mut rng = Rng::new(seed).fork(body.0);
        let wait = timing.bite_min + rng.below(timing.bite_max - timing.bite_min + 1);
        Some(Self {
            who,
            body,
            origin,
            landing,
            timing,
            table,
            rng,
            elapsed: 0,
            bite: u64::from(timing.casting) + u64::from(wait),
            phase: Phase::Casting,
            reel_end: 0,
            caught: None,
        })
    }
    /// Current phase.
    pub fn phase(&self) -> Phase {
        self.phase
    }
    /// Bite tick relative to cast start. Window is `[bite_tick, bite_tick + window)`.
    pub fn bite_tick(&self) -> u64 {
        self.bite
    }
    /// Cancel without a catch, including during reeling.
    pub fn cancel(&mut self) {
        self.phase = Phase::Done;
        self.caught = None;
    }
    /// Geometry for the renderer; terminal lines disappear.
    pub fn bobber(&self) -> Option<Bobber> {
        if self.phase == Phase::Done {
            return None;
        }
        let pos = match self.phase {
            Phase::Casting => self.origin.lerp(
                self.landing,
                self.elapsed as f64 / f64::from(self.timing.casting),
            ),
            Phase::Reeling => self.landing.lerp(
                self.origin,
                1.0 - (self.reel_end - self.elapsed) as f64 / f64::from(self.timing.reeling),
            ),
            _ => self.landing,
        };
        Some(Bobber {
            who: self.who,
            from: self.origin,
            pos,
            phase: self.phase,
        })
    }
    /// Advance one tick, then apply this tick's reaction. Early/late reactions
    /// lose the catch; moving too far cancels in every active phase. Reeling
    /// delivers once through ItemLog and returns any remainder for the game to
    /// retain or drop, even if nothing fits. Errors leave all state unchanged.
    ///
    /// # Errors
    /// Delivery errors from the supplied item table.
    pub fn tick<K, D: Clone + PartialEq>(
        &mut self,
        pos: DVec3,
        react: bool,
        inventory: &mut Inventory<D>,
        items: &ItemTable<K>,
        log: &mut ItemLog,
    ) -> Result<Option<Stack<D>>, ItemError> {
        if self.phase == Phase::Done {
            return Ok(None);
        }
        if !pos.is_finite() || pos.distance(self.origin) > self.timing.movement {
            self.cancel();
            return Ok(None);
        }
        let elapsed = self.elapsed + 1;
        if self.phase == Phase::Reeling {
            if elapsed >= self.reel_end {
                let id = self.caught.expect("reeling has a selected catch");
                let left = log.pick_up(items, self.who, inventory, Stack::new(id, 1))?;
                self.elapsed = elapsed;
                self.phase = Phase::Done;
                return Ok(left);
            }
        } else if react {
            if elapsed >= self.bite && elapsed < self.bite + u64::from(self.timing.window) {
                self.caught = Some(self.table.draw(&mut self.rng));
                self.reel_end = elapsed + u64::from(self.timing.reeling);
                self.phase = Phase::Reeling;
            } else {
                self.cancel();
            }
        } else if elapsed >= self.bite + u64::from(self.timing.window) {
            self.cancel();
        } else if elapsed >= self.bite {
            self.phase = Phase::Bite;
        } else if elapsed >= u64::from(self.timing.casting) {
            self.phase = Phase::Waiting;
        }
        self.elapsed = elapsed;
        Ok(None)
    }
}

/// Register cast components for saves.
/// # Panics
/// Duplicate component registration panics.
pub fn register(registry: &mut Registry) {
    registry.component::<FishingLine>("FishingLine");
}
/// Dump cast components in stable entity order.
/// # Errors
/// Returns serialization errors.
pub fn dump(sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
    out.component::<FishingLine>(sim, "FishingLine")
}
