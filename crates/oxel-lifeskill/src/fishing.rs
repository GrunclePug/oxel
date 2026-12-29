//! Deterministic fishing primitives. Games own tuning, water identities and catches.
use crate::{SkillError, deliver};
use oxel_asset::{AssetSet, MeshData, ModelAsset, ModelId};
use oxel_core::{Dump, DumpError, EntityKey, Registry, Rng, Sim, glam::DVec3};
use oxel_core::{InstanceFlags, Line};
use oxel_inventory::{Catalog, ChangeLog, Container, ItemId, Stack};
use oxel_water::Water;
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
    pub fn new<K>(entries: Vec<(ItemId, u32)>, items: &Catalog<K>) -> Result<Self, SkillError> {
        let mut total = 0_u32;
        for (id, weight) in &entries {
            if items.get(*id).is_none() {
                return Err(SkillError::UnknownItem(*id));
            }
            total = total
                .checked_add(*weight)
                .ok_or(SkillError::InvalidCatchTable)?;
        }
        if total == 0 {
            return Err(SkillError::InvalidCatchTable);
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

/// Outcome of advancing a [`FishingLine`] toward a bite when a game drives its
/// own interactive reeling minigame (see [`ReelMinigame`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookStep {
    /// Still casting, waiting, or inside the bite window.
    Pending,
    /// Hooked inside the bite window: the drawn item and deterministic minigame seed.
    Hooked {
        /// Item drawn from the line's [`CatchTable`].
        item: ItemId,
        /// Deterministic seed forked from this cast for [`ReelMinigame::new`].
        seed: u64,
    },
    /// Early reaction, missed bite, out-of-range movement, or already done.
    Lost,
}

/// Oscillating cast-power gauge (`0.0..=1.0`) driven deterministically at 60 Hz.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SavedCastCharge")]
pub struct CastCharge {
    power: f32,
    rising: bool,
    hold_max: u8,
}

impl Default for CastCharge {
    fn default() -> Self {
        Self::new()
    }
}

impl CastCharge {
    /// Minimum normalized cast power (`0.0..=1.0`) that qualifies for the `MAX` sweet spot.
    pub const MAX_POWER_THRESHOLD: f32 = 0.92;
    /// Speed per 60 Hz tick: 0 -> 1 takes ~0.75 s.
    const STEP: f32 = 1.0 / 45.0;
    /// Brief sweet-spot dwell at full power so hitting MAX feels fair.
    const MAX_DWELL: u8 = 5;

    /// A fresh charge starting at zero power and rising.
    pub fn new() -> Self {
        Self {
            power: 0.0,
            rising: true,
            hold_max: 0,
        }
    }

    /// Advance the charge gauge by one fixed tick.
    pub fn tick(&mut self) {
        if self.hold_max > 0 {
            self.hold_max -= 1;
            if self.hold_max == 0 {
                self.rising = false;
            }
            return;
        }
        if self.rising {
            self.power = (self.power + Self::STEP).min(1.0);
            if self.power >= 1.0 {
                self.hold_max = Self::MAX_DWELL;
            }
        } else {
            self.power = (self.power - Self::STEP).max(0.0);
            if self.power <= 0.0 {
                self.rising = true;
            }
        }
    }

    /// Current cast charge in `0.0..=1.0`.
    pub fn power(&self) -> f32 {
        self.power
    }

    /// True when the gauge is in the top `MAX` sweet spot.
    pub fn is_max(&self) -> bool {
        self.power >= Self::MAX_POWER_THRESHOLD
    }
}

/// Movement AI profile for a hooked fish inside [`ReelMinigame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FishBehavior {
    /// Balanced rises, dips, and mid-track cruising.
    Mixed,
    /// Steady, gradual glides with few abrupt direction changes.
    Smooth,
    /// Heavy bottom-dweller that pulls strongly downward and hugs the floor.
    Sinker,
    /// Buoyant surface-cruiser that drifts toward the top of the track.
    Floater,
    /// Fast, agile bursts and sudden vertical reversals.
    Dart,
}

/// Game-owned tuning for one [`ReelMinigame`] encounter.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReelParams {
    /// Fish agility/aggression rating (`10.0..=110.0`).
    pub difficulty: f32,
    /// Fish AI movement profile.
    pub behavior: FishBehavior,
    /// Catch bar height as a fraction of the track (`0.10..=0.55`).
    pub bar_height: f32,
    /// Catch progress gained per tick while the fish overlaps the bar.
    pub fill_rate: f32,
    /// Catch progress lost per tick while the fish is outside the bar.
    pub drain_rate: f32,
    /// Whether an optional bonus treasure chest spawns during this fight.
    pub has_treasure: bool,
    /// Treasure progress gained per tick while the bar covers the chest.
    pub treasure_fill_rate: f32,
}

impl Default for ReelParams {
    fn default() -> Self {
        Self {
            difficulty: 30.0,
            behavior: FishBehavior::Mixed,
            bar_height: 0.22,
            fill_rate: 0.0020,
            drain_rate: 0.0024,
            has_treasure: false,
            treasure_fill_rate: 0.013,
        }
    }
}

/// Terminal or ongoing result of one tick of [`ReelMinigame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReelOutcome {
    /// Fight is still in progress.
    Active,
    /// Fish reached 100% catch progress.
    Caught {
        /// True when the fish never left the catch bar after the start grace window.
        perfect: bool,
        /// True when the bonus treasure chest was also filled to 100%.
        treasure: bool,
    },
    /// Catch progress dropped to zero and the fish escaped.
    Escaped,
}

/// Deterministic 60 Hz vertical catch-bar minigame (`0.0` bottom .. `1.0` top).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SavedReelMinigame")]
pub struct ReelMinigame {
    params: ReelParams,
    rng: Rng,
    bar_pos: f32,
    bar_vel: f32,
    fish_pos: f32,
    fish_vel: f32,
    fish_target: f32,
    float_sink_accel: f32,
    /// Brief post-burst dwell ticks before a `Dart` fish launches its next jump.
    #[serde(default)]
    dart_cooldown: u16,
    progress: f32,
    in_bar: bool,
    perfect: bool,
    ticks: u32,
    treasure_pos: f32,
    treasure_appear_tick: u32,
    treasure_expire_tick: u32,
    treasure_progress: f32,
    treasure_caught: bool,
}

impl ReelMinigame {
    /// Catch bar vertical acceleration per 60 Hz tick (`0.26 / 568` normalized).
    const BAR_ACCEL: f32 = 0.00046;
    /// Maximum vertical bar velocity per tick.
    const BAR_MAX_VEL: f32 = 0.028;
    /// Half-hitbox overlap margin around the fish/treasure center.
    const HIT_MARGIN: f32 = 0.025;
    /// Start grace ticks before leaving the bar clears `perfect`.
    const PERFECT_GRACE_TICKS: u32 = 15;

    /// Starts a new deterministic catch fight from `params` and `seed`.
    pub fn new(mut params: ReelParams, seed: u64) -> Self {
        params.difficulty = params.difficulty.clamp(10.0, 110.0);
        params.bar_height = params.bar_height.clamp(0.10, 0.55);
        params.fill_rate = params.fill_rate.clamp(0.0004, 0.02);
        params.drain_rate = params.drain_rate.clamp(0.0004, 0.02);
        params.treasure_fill_rate = params.treasure_fill_rate.clamp(0.002, 0.05);
        let mut rng = Rng::new(seed).fork(0x7265_656c);
        let fish_start = match params.behavior {
            FishBehavior::Sinker => 0.14,
            FishBehavior::Floater => 0.30,
            _ => 0.18,
        };
        let bar_start = (fish_start - params.bar_height * 0.5).clamp(0.0, 1.0 - params.bar_height);
        let treasure_pos = 0.14 + rng_unit(&mut rng) * 0.72;
        let appear = 75 + rng.below(90);
        let expire = appear + 450 + rng.below(180);
        Self {
            params,
            rng,
            bar_pos: bar_start,
            bar_vel: 0.0,
            fish_pos: fish_start,
            fish_vel: 0.0,
            fish_target: fish_start,
            float_sink_accel: 0.0,
            dart_cooldown: 0,
            progress: 0.30,
            in_bar: true,
            perfect: true,
            ticks: 0,
            treasure_pos,
            treasure_appear_tick: appear,
            treasure_expire_tick: expire,
            treasure_progress: 0.0,
            treasure_caught: false,
        }
    }

    /// Advance the catch bar, fish AI, treasure chest, and catch progress by one tick.
    pub fn tick(&mut self, holding: bool) -> ReelOutcome {
        self.ticks = self.ticks.saturating_add(1);
        self.step_bar(holding);
        self.step_fish();

        let bar_lo = self.bar_pos - Self::HIT_MARGIN;
        let bar_hi = self.bar_pos + self.params.bar_height + Self::HIT_MARGIN;
        self.in_bar = self.fish_pos >= bar_lo && self.fish_pos <= bar_hi;

        let treasure_active = self.treasure_visible();
        let in_treasure =
            treasure_active && self.treasure_pos >= bar_lo && self.treasure_pos <= bar_hi;
        if in_treasure {
            self.treasure_progress =
                (self.treasure_progress + self.params.treasure_fill_rate).min(1.0);
            if self.treasure_progress >= 1.0 {
                self.treasure_caught = true;
            }
        }

        if self.in_bar {
            self.progress = (self.progress + self.params.fill_rate).min(1.0);
        } else {
            let drain = if in_treasure {
                self.params.drain_rate * 0.55
            } else {
                self.params.drain_rate
            };
            self.progress = (self.progress - drain).max(0.0);
            if self.ticks > Self::PERFECT_GRACE_TICKS {
                self.perfect = false;
            }
        }

        if self.progress >= 1.0 {
            ReelOutcome::Caught {
                perfect: self.perfect,
                treasure: self.treasure_caught,
            }
        } else if self.progress <= 0.0 {
            ReelOutcome::Escaped
        } else {
            ReelOutcome::Active
        }
    }

    fn step_bar(&mut self, holding: bool) {
        let accel = if holding {
            Self::BAR_ACCEL
        } else {
            -Self::BAR_ACCEL
        };
        self.bar_vel = (self.bar_vel + accel).clamp(-Self::BAR_MAX_VEL, Self::BAR_MAX_VEL);
        self.bar_pos += self.bar_vel;

        let max_pos = 1.0 - self.params.bar_height;
        if self.bar_pos >= max_pos {
            self.bar_pos = max_pos;
            if self.bar_vel > 0.0 {
                self.bar_vel = 0.0;
            }
        } else if self.bar_pos <= 0.0 {
            self.bar_pos = 0.0;
            // Elastic 2/3 bottom bounce unless cushioned by holding the button.
            if !holding && self.bar_vel < -0.0022 {
                self.bar_vel = -self.bar_vel * (2.0 / 3.0);
            } else if self.bar_vel < 0.0 {
                self.bar_vel = 0.0;
            }
        }
    }

    fn step_fish(&mut self) {
        let diff = self.params.difficulty;
        let norm_d = (diff - 10.0) / 100.0;
        let behavior = self.params.behavior;

        let dist = self.fish_target - self.fish_pos;
        self.dart_cooldown = self.dart_cooldown.saturating_sub(1);
        let retarget_scale = match behavior {
            FishBehavior::Smooth => 0.55,
            FishBehavior::Sinker | FishBehavior::Floater => 0.85,
            FishBehavior::Mixed => 1.0,
            FishBehavior::Dart => 1.25,
        };
        let base_chance = diff * 0.00056 * retarget_scale;
        let near_chance = if dist.abs() < 0.045 {
            0.020 + norm_d * 0.028
        } else {
            0.0
        };
        let can_retarget = behavior != FishBehavior::Dart || self.dart_cooldown == 0;
        if can_retarget && rng_unit(&mut self.rng) < (base_chance + near_chance).min(0.24) {
            let span = (0.18 + norm_d * 0.62).clamp(0.18, 0.82);
            let next = match behavior {
                FishBehavior::Smooth => {
                    let delta = (rng_unit(&mut self.rng) * 2.0 - 1.0) * span * 0.65;
                    (self.fish_pos + delta).clamp(0.06, 0.94)
                }
                FishBehavior::Sinker => {
                    // Heavy bottom-dwellers hug the lower track; high-difficulty giants breach upward.
                    let breach = ((norm_d - 0.48).max(0.0) * 0.90).min(0.42);
                    if rng_unit(&mut self.rng) < breach {
                        (0.32 + rng_unit(&mut self.rng) * (0.32 + norm_d * 0.28)).clamp(0.10, 0.92)
                    } else {
                        let ceiling = 0.42 + norm_d * 0.35;
                        let r = rng_unit(&mut self.rng);
                        let biased = r * r;
                        (0.04 + biased * (ceiling - 0.04)).clamp(0.04, 0.90)
                    }
                }
                FishBehavior::Floater => {
                    // Buoyant swimmers favor the upper track; high-difficulty giants dive deeper.
                    let dive = ((norm_d - 0.48).max(0.0) * 0.90).min(0.42);
                    if rng_unit(&mut self.rng) < dive {
                        (0.68 - rng_unit(&mut self.rng) * (0.32 + norm_d * 0.28)).clamp(0.08, 0.90)
                    } else {
                        let floor = 0.58 - norm_d * 0.35;
                        let r = rng_unit(&mut self.rng);
                        let biased = 1.0 - r * r;
                        (floor + biased * (0.96 - floor)).clamp(0.10, 0.96)
                    }
                }
                FishBehavior::Mixed => {
                    let delta = (rng_unit(&mut self.rng) * 2.0 - 1.0) * span;
                    (self.fish_pos + delta).clamp(0.05, 0.95)
                }
                FishBehavior::Dart => {
                    // Sharp bursts with a brief post-dart dwell so reactive tracking can recover.
                    let dir = if self.fish_pos < 0.25 {
                        1.0
                    } else if self.fish_pos > 0.75 {
                        -1.0
                    } else if rng_unit(&mut self.rng) < 0.5 {
                        1.0
                    } else {
                        -1.0
                    };
                    let jump = (0.18 + rng_unit(&mut self.rng) * (0.22 + norm_d * 0.20)).min(0.56);
                    let cooldown = 66.0 - norm_d * 14.0;
                    self.dart_cooldown = (48u16..=66)
                        .find(|&t| f32::from(t) + 0.5 > cooldown)
                        .unwrap_or(66);
                    (self.fish_pos + dir * jump).clamp(0.05, 0.95)
                }
            };
            self.fish_target = next;
            self.float_sink_accel = 0.0;
        }

        // Persistent buoyancy or sinker gravity between retargets.
        match behavior {
            FishBehavior::Sinker => {
                self.float_sink_accel = (self.float_sink_accel - 0.000016).max(-0.00022);
            }
            FishBehavior::Floater => {
                self.float_sink_accel = (self.float_sink_accel + 0.000016).min(0.00022);
            }
            _ => {
                self.float_sink_accel = 0.0;
            }
        }

        let (speed_cap, spring, response) = match behavior {
            FishBehavior::Smooth => (0.0030 + norm_d * 0.0062, 0.08, 0.08),
            FishBehavior::Sinker | FishBehavior::Floater => (0.0035 + norm_d * 0.0084, 0.11, 0.11),
            FishBehavior::Mixed => (0.0038 + norm_d * 0.0102, 0.14, 0.14),
            FishBehavior::Dart => (0.0048 + norm_d * 0.0102, 0.17, 0.18),
        };
        let desired = ((self.fish_target - self.fish_pos) * spring).clamp(-speed_cap, speed_cap);
        self.fish_vel += (desired - self.fish_vel) * response + self.float_sink_accel;
        self.fish_vel = self.fish_vel.clamp(-speed_cap * 1.20, speed_cap * 1.20);
        self.fish_pos += self.fish_vel;

        if self.fish_pos < 0.03 {
            self.fish_pos = 0.03;
            if self.fish_vel < 0.0 {
                self.fish_vel = -self.fish_vel * 0.35;
            }
        } else if self.fish_pos > 0.97 {
            self.fish_pos = 0.97;
            if self.fish_vel > 0.0 {
                self.fish_vel = -self.fish_vel * 0.35;
            }
        }
    }

    /// Bottom edge of the player's catch bar (`0.0..=1.0 - bar_height`).
    pub fn bar_pos(&self) -> f32 {
        self.bar_pos
    }

    /// Height of the player's catch bar (`0.10..=0.55`).
    pub fn bar_height(&self) -> f32 {
        self.params.bar_height
    }

    /// Vertical position of the fish on the track (`0.03..=0.97`).
    pub fn fish_pos(&self) -> f32 {
        self.fish_pos
    }

    /// Catch completion progress (`0.0..=1.0`).
    pub fn progress(&self) -> f32 {
        self.progress
    }

    /// Whether the fish is currently overlapping the catch bar.
    pub fn in_bar(&self) -> bool {
        self.in_bar
    }

    /// Whether the catch is still eligible for a Perfect bonus.
    pub fn perfect(&self) -> bool {
        self.perfect
    }

    /// Fish movement AI profile for this encounter.
    pub fn behavior(&self) -> FishBehavior {
        self.params.behavior
    }

    /// Whether the bonus treasure chest is currently visible on the track.
    pub fn treasure_visible(&self) -> bool {
        self.params.has_treasure
            && !self.treasure_caught
            && self.ticks >= self.treasure_appear_tick
            && self.ticks < self.treasure_expire_tick
    }

    /// Vertical position of the bonus treasure chest (`0.0..=1.0`).
    pub fn treasure_pos(&self) -> f32 {
        self.treasure_pos
    }

    /// Capture progress of the bonus treasure chest (`0.0..=1.0`).
    pub fn treasure_progress(&self) -> f32 {
        self.treasure_progress
    }

    /// Whether the bonus treasure chest has already been captured during this fight.
    pub fn treasure_caught(&self) -> bool {
        self.treasure_caught
    }
}

fn rng_unit(rng: &mut Rng) -> f32 {
    u16::try_from(rng.below(10_000)).map_or(0.0, |n| f32::from(n) / 10_000.0)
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
    /// Optional game-supplied model override for the waiting float (`None` uses the default).
    pub float_model: Option<ModelId>,
    /// Optional game-supplied model override for line segments (`None` uses the default).
    pub line_model: Option<ModelId>,
}

/// Models for drawing a cast. Games may supply their own or use [`Self::add_to`].
#[derive(Clone, Copy, Debug)]
pub struct FishingModels {
    /// Waiting or moving float.
    pub float: ModelId,
    /// Float signalling a bite.
    pub bite: ModelId,
    /// Unit-sized line segment.
    pub line: ModelId,
}

impl FishingModels {
    /// Append the default float, bite indicator and line segment before
    /// uploading the game's assets. Existing model IDs stay unchanged.
    ///
    /// # Panics
    /// Panics if the asset set exceeds the model ID range.
    pub fn add_to(assets: &mut AssetSet) -> Self {
        let mut add = |name: &str, mesh| {
            let id = ModelId(u32::try_from(assets.models.len()).expect("model index fits u32"));
            assets.models.push(ModelAsset::from_mesh(name, mesh));
            id
        };
        Self {
            float: add(
                "fishing_float",
                MeshData::cuboid([0.16, 0.18, 0.16], [0.95, 0.12, 0.025]),
            ),
            bite: add(
                "fishing_bite",
                MeshData::cuboid([0.16, 0.18, 0.16], [0.95, 0.8, 0.15]),
            ),
            line: add(
                "fishing_line",
                MeshData::cuboid([1.0; 3], [0.65, 0.65, 0.55]),
            ),
        }
    }

    /// Turn a live float into a line and endpoint for [`oxel_core::Snapshot::lines`].
    pub fn geometry(self, b: Bobber) -> Option<Line> {
        if b.phase == Phase::Done {
            return None;
        }
        let float = if b.phase == Phase::Bite {
            self.bite
        } else {
            b.float_model.unwrap_or(self.float)
        };
        Some(Line {
            key: b.who,
            serial: b.cast_serial,
            from: b.from,
            to: b.pos + DVec3::Y * 0.07,
            model: b.line_model.unwrap_or(self.line),
            end_model: Some(float),
            flags: if matches!(b.phase, Phase::Waiting | Phase::Bite) {
                InstanceFlags::STATIC
            } else {
                InstanceFlags::default()
            },
        })
    }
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
    /// Advance through casting, waiting, and the bite window for games that
    /// drive an interactive minigame (such as [`ReelMinigame`]) after hooking.
    ///
    /// On a bite reaction, draws the catch from the line's [`CatchTable`] and
    /// returns [`HookStep::Hooked`] while holding the bobber at the surface in
    /// [`Phase::Bite`]. Follow up with [`FishingLine::begin_reel_in`] on win
    /// or [`FishingLine::cancel`] on escape.
    pub fn tick_until_hook(&mut self, pos: DVec3, react: bool) -> HookStep {
        if self.phase == Phase::Done || self.phase == Phase::Reeling {
            return HookStep::Lost;
        }
        if !pos.is_finite() || pos.distance(self.origin) > self.timing.movement {
            self.cancel();
            return HookStep::Lost;
        }
        let elapsed = self.elapsed + 1;
        if react {
            if elapsed >= self.bite && elapsed < self.bite + u64::from(self.timing.window) {
                let item = self.table.draw(&mut self.rng);
                let seed = self.rng.next_u64();
                self.elapsed = self.bite;
                self.phase = Phase::Bite;
                return HookStep::Hooked { item, seed };
            }
            self.cancel();
            return HookStep::Lost;
        }
        if elapsed >= self.bite + u64::from(self.timing.window) {
            self.cancel();
            return HookStep::Lost;
        }
        if elapsed >= self.bite {
            self.phase = Phase::Bite;
        } else if elapsed >= u64::from(self.timing.casting) {
            self.phase = Phase::Waiting;
        }
        self.elapsed = elapsed;
        HookStep::Pending
    }
    /// Keep the bobber active at the water surface while an external minigame
    /// runs, cancelling if the fisher moves beyond `timing.movement`.
    pub fn hold_hooked(&mut self, pos: DVec3) -> bool {
        if self.phase != Phase::Bite {
            return false;
        }
        if !pos.is_finite() || pos.distance(self.origin) > self.timing.movement {
            self.cancel();
            return false;
        }
        true
    }
    /// Transition a hooked line into [`Phase::Reeling`] so the bobber returns
    /// to the rod tip and delivers `item` via [`FishingLine::tick`].
    ///
    /// Returns `false` (leaving the line unchanged) unless the line is in
    /// [`Phase::Bite`] and `item` is a positive-weight entry in the cast's
    /// [`CatchTable`], guaranteeing that any serialized reeling state reloads cleanly.
    pub fn begin_reel_in(&mut self, item: ItemId) -> bool {
        if self.phase != Phase::Bite
            || !self.table.entries.iter().any(|(i, w)| *i == item && *w > 0)
        {
            return false;
        }
        self.caught = Some(item);
        self.reel_end = self.elapsed + u64::from(self.timing.reeling);
        self.phase = Phase::Reeling;
        true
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
            float_model: None,
            line_model: None,
        })
    }
    /// Advance one tick, then apply this tick's reaction. Early/late reactions
    /// lose the catch; moving too far cancels in every active phase. Reeling
    /// delivers once through the log and returns any remainder for the game to
    /// retain or drop, even if nothing fits. Errors leave all state unchanged.
    ///
    /// # Errors
    /// The catalog lacks the caught item.
    pub fn tick<K, D: Clone + PartialEq>(
        &mut self,
        pos: DVec3,
        react: bool,
        inventory: &mut Container<D>,
        items: &Catalog<K>,
        log: &mut ChangeLog<EntityKey>,
    ) -> Result<Option<Stack<D>>, SkillError> {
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
                let left = deliver(self.who, inventory, items, log, id, 1)?;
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
struct SavedCastCharge {
    power: f32,
    rising: bool,
    hold_max: u8,
}
impl TryFrom<SavedCastCharge> for CastCharge {
    type Error = String;
    fn try_from(v: SavedCastCharge) -> Result<Self, String> {
        if !v.power.is_finite() || !(0.0..=1.0).contains(&v.power) || v.hold_max > Self::MAX_DWELL {
            return Err("invalid saved cast charge".into());
        }
        Ok(Self {
            power: v.power,
            rising: v.rising,
            hold_max: v.hold_max,
        })
    }
}

#[derive(Deserialize)]
struct SavedReelMinigame {
    params: ReelParams,
    rng: Rng,
    bar_pos: f32,
    bar_vel: f32,
    fish_pos: f32,
    fish_vel: f32,
    fish_target: f32,
    float_sink_accel: f32,
    #[serde(default)]
    dart_cooldown: u16,
    progress: f32,
    in_bar: bool,
    perfect: bool,
    ticks: u32,
    treasure_pos: f32,
    treasure_appear_tick: u32,
    treasure_expire_tick: u32,
    treasure_progress: f32,
    treasure_caught: bool,
}
impl TryFrom<SavedReelMinigame> for ReelMinigame {
    type Error = String;
    fn try_from(v: SavedReelMinigame) -> Result<Self, String> {
        let p = v.params;
        let finite = [
            p.difficulty,
            p.bar_height,
            p.fill_rate,
            p.drain_rate,
            p.treasure_fill_rate,
            v.bar_pos,
            v.bar_vel,
            v.fish_pos,
            v.fish_vel,
            v.fish_target,
            v.float_sink_accel,
            v.progress,
            v.treasure_pos,
            v.treasure_progress,
        ]
        .into_iter()
        .all(f32::is_finite);
        if !finite
            || !(10.0..=110.0).contains(&p.difficulty)
            || !(0.10..=0.55).contains(&p.bar_height)
            || !(0.0004..=0.02).contains(&p.fill_rate)
            || !(0.0004..=0.02).contains(&p.drain_rate)
            || !(0.002..=0.05).contains(&p.treasure_fill_rate)
            || !(0.0..=1.0).contains(&v.bar_pos)
            || !(0.0..=1.0).contains(&v.fish_pos)
            || !(0.0..=1.0).contains(&v.fish_target)
            || !(0.0..=1.0).contains(&v.progress)
            || !(0.0..=1.0).contains(&v.treasure_pos)
            || !(0.0..=1.0).contains(&v.treasure_progress)
            || v.bar_pos > 1.0 - p.bar_height + 1e-4
        {
            return Err("invalid saved reel minigame".into());
        }
        Ok(Self {
            params: v.params,
            rng: v.rng,
            bar_pos: v.bar_pos,
            bar_vel: v.bar_vel,
            fish_pos: v.fish_pos,
            fish_vel: v.fish_vel,
            fish_target: v.fish_target,
            float_sink_accel: v.float_sink_accel,
            dart_cooldown: v.dart_cooldown,
            progress: v.progress,
            in_bar: v.in_bar,
            perfect: v.perfect,
            ticks: v.ticks,
            treasure_pos: v.treasure_pos,
            treasure_appear_tick: v.treasure_appear_tick,
            treasure_expire_tick: v.treasure_expire_tick,
            treasure_progress: v.treasure_progress,
            treasure_caught: v.treasure_caught,
        })
    }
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
