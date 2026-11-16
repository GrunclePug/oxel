//! Deterministic fishing primitives. Games own tuning, water identities and catches.
use crate::{
    Dump, DumpError, EntityKey, Inventory, ItemError, ItemId, ItemLog, ItemTable, Registry, Rng,
    Sim, Stack, Water, glam::DVec3,
};
use serde::{Deserialize, Serialize};

/// Stable water identity supplied by the game, never a resident vector index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaterBodyId(pub u64);

/// Game-set durations and distances, copied into each cast for saves.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SavedTiming")]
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
#[serde(try_from = "SavedCatchTable")]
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
    /// Cast seed, which must differ for successive casts by this character.
    pub cast_serial: u64,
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
#[serde(try_from = "SavedFishingLine")]
pub struct FishingLine {
    who: EntityKey,
    body: WaterBodyId,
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
    /// Supply a distinct seed for successive casts to reset render interpolation.
    #[expect(
        clippy::too_many_arguments,
        reason = "cast has explicit game-owned inputs"
    )]
    pub fn cast(
        who: EntityKey,
        origin: DVec3,
        above: DVec3,
        water: &Water,
        identify: impl FnOnce(usize) -> Option<WaterBodyId>,
        timing: Timing,
        table: CatchTable,
        seed: u64,
    ) -> Option<Self> {
        if !origin.is_finite() || timing.validate().is_err() {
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
                f64::from(
                    u32::try_from(self.elapsed).expect("casting elapsed fits its u32 duration"),
                ) / f64::from(self.timing.casting),
            ),
            Phase::Reeling => self.landing.lerp(
                self.origin,
                1.0 - f64::from(
                    u32::try_from(self.reel_end - self.elapsed)
                        .expect("remaining reeling fits its u32 duration"),
                ) / f64::from(self.timing.reeling),
            ),
            _ => self.landing,
        };
        Some(Bobber {
            cast_serial: self.rng.seed(),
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

#[derive(Deserialize)]
struct SavedTiming {
    pub range: f64,
    pub movement: f64,
    pub casting: u32,
    pub bite_min: u32,
    pub bite_max: u32,
    pub window: u32,
    pub reeling: u32,
}
impl TryFrom<SavedTiming> for Timing {
    type Error = String;
    fn try_from(v: SavedTiming) -> Result<Self, String> {
        let value = Self {
            range: v.range,
            movement: v.movement,
            casting: v.casting,
            bite_min: v.bite_min,
            bite_max: v.bite_max,
            window: v.window,
            reeling: v.reeling,
        };
        value.validate()?;
        Ok(value)
    }
}

#[derive(Deserialize)]
struct SavedCatchTable {
    entries: Vec<(ItemId, u32)>,
    total: u32,
}
impl TryFrom<SavedCatchTable> for CatchTable {
    type Error = String;
    fn try_from(v: SavedCatchTable) -> Result<Self, String> {
        let value = Self {
            entries: v.entries,
            total: v.total,
        };
        value.validate()?;
        Ok(value)
    }
}

#[derive(Deserialize)]
struct SavedFishingLine {
    who: EntityKey,
    body: WaterBodyId,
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
impl TryFrom<SavedFishingLine> for FishingLine {
    type Error = String;
    fn try_from(v: SavedFishingLine) -> Result<Self, String> {
        let value = Self {
            who: v.who,
            body: v.body,
            origin: v.origin,
            landing: v.landing,
            timing: v.timing,
            table: v.table,
            rng: v.rng,
            elapsed: v.elapsed,
            bite: v.bite,
            phase: v.phase,
            reel_end: v.reel_end,
            caught: v.caught,
        };
        value.validate()?;
        Ok(value)
    }
}

impl Timing {
    fn validate(&self) -> Result<(), String> {
        if !self.range.is_finite()
            || self.range <= 0.0
            || !self.movement.is_finite()
            || self.movement < 0.0
            || self.casting == 0
            || self.bite_min == 0
            || self.bite_max < self.bite_min
            || self.window == 0
            || self.reeling == 0
        {
            return Err("invalid fishing timing".into());
        }
        Ok(())
    }
}
impl CatchTable {
    fn validate(&self) -> Result<(), String> {
        let total = self
            .entries
            .iter()
            .try_fold(0_u32, |sum, (_, w)| sum.checked_add(*w));
        if self.total == 0 || total != Some(self.total) {
            return Err("invalid fishing catch weights".into());
        }
        Ok(())
    }
}
impl FishingLine {
    fn validate(&self) -> Result<(), String> {
        self.timing.validate()?;
        self.table.validate()?;
        let cast = u64::from(self.timing.casting);
        let end = self
            .bite
            .checked_add(u64::from(self.timing.window))
            .ok_or("fishing window overflow")?;
        let valid_phase = match self.phase {
            Phase::Casting => self.elapsed < cast && self.caught.is_none(),
            Phase::Waiting => {
                self.elapsed >= cast && self.elapsed < self.bite && self.caught.is_none()
            }
            Phase::Bite => self.elapsed >= self.bite && self.elapsed < end && self.caught.is_none(),
            Phase::Reeling => {
                self.caught
                    .is_some_and(|id| self.table.entries.iter().any(|(i, w)| *i == id && *w > 0))
                    && self.reel_end > self.elapsed
                    && self
                        .reel_end
                        .checked_sub(u64::from(self.timing.reeling))
                        .is_some_and(|t| t >= self.bite && t < end && t <= self.elapsed)
            }
            Phase::Done => true,
        };
        if !valid_phase
            || !self.origin.is_finite()
            || !self.landing.is_finite()
            || self.origin.distance(self.landing) > self.timing.range
            || self.bite < cast + u64::from(self.timing.bite_min)
            || self.bite > cast + u64::from(self.timing.bite_max)
            || self.elapsed == u64::MAX
        {
            return Err("inconsistent fishing line state".into());
        }
        Ok(())
    }
}
