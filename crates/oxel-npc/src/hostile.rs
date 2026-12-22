//! Deterministic hostile perception and decisions. Games supply visibility and execute intents.
use glam::DVec3;
use oxel_combat::Health;
use oxel_core::{EntityKey, Registry, Tick, libm};
use serde::{Deserialize, Serialize};

/// A world noise; loudness scales the listener's hearing radius.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Noise {
    /// Emission point.
    pub position: DVec3,
    /// Nonnegative radius multiplier.
    pub loudness: f64,
    /// Emission tick. Retain events for at least one perception cadence.
    pub tick: Tick,
}

/// Configurable perception, with angles in degrees.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Senses {
    /// Sight distance in metres.
    pub range: f64,
    /// Half of the cone opening, in degrees.
    pub half_angle: f64,
    /// Hearing distance at unit loudness.
    pub hearing: f64,
    /// Ticks between checks, staggered by entity key.
    pub cadence: u64,
    /// Ticks before knowledge expires.
    pub memory_ticks: u64,
}

/// Authored behaviour kind, loaded from RON and validated by game build scripts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    /// Perception tuning.
    pub senses: Senses,
    /// Melee distance, zero when not equipped.
    pub melee_range: f64,
    /// Ranged distance, zero when not equipped.
    pub ranged_range: f64,
    /// Minimum delay between attacks.
    pub cooldown: u64,
    /// Concurrent melee reservations per target.
    pub melee_limit: usize,
    /// Health fraction below which to retreat.
    pub flee_fraction: f64,
    /// Distance to back away from the last known target.
    pub flee_distance: f64,
    /// Maximum distance from home before abandoning pursuit.
    pub leash: f64,
}

impl Kind {
    /// Parses an asset, preserving the source name and RON line/column in errors.
    ///
    /// # Errors
    /// Returns a source-labelled syntax or validation error.
    pub fn parse(source: &str, text: &str) -> Result<Self, String> {
        let kind: Self = ron::from_str(text).map_err(|e| format!("{source}: {e}"))?;
        kind.validate().map_err(|e| format!("{source}: {e}"))?;
        Ok(kind)
    }

    /// Checks finite distances, fractions and nonzero tick intervals.
    ///
    /// # Errors
    /// Returns the invalid parameter group.
    pub fn validate(&self) -> Result<(), &'static str> {
        if [
            self.senses.range,
            self.senses.hearing,
            self.melee_range,
            self.ranged_range,
        ]
        .iter()
        .any(|v| !v.is_finite() || *v < 0.0)
            || !self.senses.half_angle.is_finite()
            || !(0.0..=180.0).contains(&self.senses.half_angle)
        {
            return Err("invalid perception or weapon range");
        }
        if self.senses.cadence == 0
            || self.senses.memory_ticks == 0
            || self.cooldown == 0
            || self.melee_limit == 0
        {
            return Err("intervals and melee limit must be positive");
        }
        if !self.flee_fraction.is_finite()
            || !(0.0..=1.0).contains(&self.flee_fraction)
            || !self.flee_distance.is_finite()
            || self.flee_distance <= 0.0
            || !self.leash.is_finite()
            || self.leash <= 0.0
        {
            return Err("invalid retreat fraction, distance or leash");
        }
        Ok(())
    }
}

/// Last observation, retained exactly in saves.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    /// Identified target; a noise alone does not identify anyone.
    pub target: Option<EntityKey>,
    /// Last observed world position.
    pub position: DVec3,
    /// Observation tick.
    pub tick: Tick,
}

/// Small game-configured state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Yield to the normal daily schedule.
    Idle,
    /// Investigate an unidentified sound.
    Alert,
    /// Follow the last known target position.
    Chase,
    /// Execute a weapon attack.
    Attack,
    /// Move away while hurt.
    Flee,
    /// Return to the spawn anchor.
    Home,
    /// No further actions.
    Dead,
}

/// A recorded transition, suitable for exact dumps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    /// Simulation tick.
    pub tick: Tick,
    /// State entered.
    pub state: State,
}

/// Persistent hostile state. Save beside its Kind, Npc, Walker and AnimState.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hostile {
    /// Home anchor.
    pub home: DVec3,
    /// Current decision.
    pub state: State,
    /// Last known observation.
    pub memory: Option<Memory>,
    /// Last perception tick; avoids duplicate checks and repeated old noises.
    pub checked: Option<Tick>,
    /// Whether the target was visible at the last check.
    pub visible: bool,
    /// Earliest next attack tick.
    pub ready: Tick,
    /// State transition history.
    pub transitions: Vec<Transition>,
}
impl Hostile {
    /// Starts at home, yielding to the game's routine.
    pub fn new(home: DVec3) -> Self {
        Self {
            home,
            state: State::Idle,
            memory: None,
            checked: None,
            visible: false,
            ready: Tick(0),
            transitions: Vec::new(),
        }
    }

    /// Samples a target and retained noises on this character's staggered cadence.
    /// `clear` must cast against world geometry from eyes to target eyes.
    pub fn perceive(
        &mut self,
        senses: &Senses,
        view: &View,
        noises: &[Noise],
        clear: impl FnOnce(DVec3, DVec3) -> bool,
    ) {
        if senses.cadence == 0
            || self.checked == Some(view.tick)
            || view.tick.0 % senses.cadence != view.key.0 % senses.cadence
        {
            return;
        }
        let previous = self.checked;
        self.checked = Some(view.tick);
        self.visible = false;
        if let Some((key, point)) = view.target {
            let delta = point - view.eyes;
            let distance = delta.length();
            if distance <= senses.range
                && (distance == 0.0
                    || view.forward.normalize_or_zero().dot(delta / distance)
                        >= libm::cos(senses.half_angle.to_radians()))
                && clear(view.eyes, point)
            {
                self.memory = Some(Memory {
                    target: Some(key),
                    position: point,
                    tick: view.tick,
                });
                self.visible = true;
                return;
            }
        }
        // Most recent, then nearest, then input order. Games emit in stable key order.
        let heard = noises
            .iter()
            .filter(|n| {
                n.tick <= view.tick
                    && previous.is_none_or(|t| n.tick > t)
                    && view.tick.0.saturating_sub(n.tick.0) < senses.memory_ticks
                    && n.position.is_finite()
                    && n.loudness.is_finite()
                    && n.loudness > 0.0
                    && n.position.distance(view.eyes) <= senses.hearing * n.loudness
            })
            .max_by(|a, b| {
                a.tick.cmp(&b.tick).then_with(|| {
                    b.position
                        .distance_squared(view.eyes)
                        .total_cmp(&a.position.distance_squared(view.eyes))
                })
            });
        if let Some(n) = heard {
            self.memory = Some(Memory {
                target: None,
                position: n.position,
                tick: n.tick,
            });
        }
    }

    /// Decides once per tick. Process characters in key order with shared melee slots.
    pub fn think(
        &mut self,
        kind: &Kind,
        tick: Tick,
        feet: DVec3,
        health: Health,
        slots: &mut MeleeSlots,
    ) -> Intent {
        if self
            .memory
            .is_some_and(|m| tick.0.saturating_sub(m.tick.0) >= kind.senses.memory_ticks)
        {
            self.memory = None;
            self.visible = false;
        }
        let mut intent = Intent::default();
        let state = if !health.alive() {
            State::Dead
        } else if feet.distance(self.home) > kind.leash || self.state == State::Home {
            self.memory = None;
            if feet.distance(self.home) <= 0.2 {
                State::Idle
            } else {
                intent.destination = Some(self.home);
                State::Home
            }
        } else if let Some(m) = self.memory {
            if f64::from(health.current) < f64::from(health.max) * kind.flee_fraction {
                let away = (feet - m.position).with_y(0.0).normalize_or(DVec3::Z);
                intent.destination = Some(feet + away * kind.flee_distance);
                State::Flee
            } else if let Some(target) = m.target {
                let distance = feet.with_y(0.0).distance(m.position.with_y(0.0));
                if self.visible
                    && tick >= self.ready
                    && distance <= kind.melee_range
                    && kind.melee_range > 0.0
                    && slots.reserve(target, kind.melee_limit)
                {
                    intent.attack = Some(Attack::Melee(target));
                    self.ready = Tick(tick.0.saturating_add(kind.cooldown));
                    State::Attack
                } else if self.visible
                    && tick >= self.ready
                    && distance <= kind.ranged_range
                    && kind.ranged_range > 0.0
                {
                    intent.attack = Some(Attack::Ranged(target));
                    self.ready = Tick(tick.0.saturating_add(kind.cooldown));
                    State::Attack
                } else if self.visible
                    && (distance <= kind.melee_range && kind.melee_range > 0.0
                        || distance <= kind.ranged_range && kind.ranged_range > 0.0)
                {
                    State::Attack
                } else {
                    intent.destination = Some(m.position);
                    State::Chase
                }
            } else {
                intent.destination = Some(m.position);
                State::Alert
            }
        } else if self.state != State::Idle && feet.distance(self.home) > 0.2 {
            intent.destination = Some(self.home);
            State::Home
        } else {
            State::Idle
        };
        if state != self.state {
            self.state = state;
            self.transitions.push(Transition { tick, state });
        }
        intent
    }
}

/// Inputs to perception, in world coordinates.
pub struct View {
    /// Current tick.
    pub tick: Tick,
    /// Observer identity for staggering.
    pub key: EntityKey,
    /// Eye position.
    pub eyes: DVec3,
    /// Facing direction.
    pub forward: DVec3,
    /// A living candidate's identity and eye position.
    pub target: Option<(EntityKey, DVec3)>,
}
/// Weapon request; games execute with Swing or Projectile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attack {
    /// Reserve a melee attack against this target.
    Melee(EntityKey),
    /// Launch a ranged attack against this target.
    Ranged(EntityKey),
}
/// One tick's game actions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Intent {
    /// Destination for the shared NPC path follower.
    pub destination: Option<DVec3>,
    /// Weapon activation, if ready and permitted.
    pub attack: Option<Attack>,
}
/// Per-tick melee reservations. Seed with active swings before thinking; retain through recovery.
#[derive(Default)]
pub struct MeleeSlots(Vec<EntityKey>);
impl MeleeSlots {
    /// Includes an attack already in progress, even when a game lowers its limit.
    pub fn active(&mut self, target: EntityKey) {
        self.0.push(target);
    }
    /// Reserves a slot if fewer than `limit` attacks target this entity.
    pub fn reserve(&mut self, target: EntityKey, limit: usize) -> bool {
        if self.0.iter().filter(|t| **t == target).count() >= limit {
            return false;
        }
        self.0.push(target);
        true
    }
}
/// Registers authored kinds and all perception/decision progress for saves and dumps.
pub fn register(registry: &mut Registry) {
    registry
        .component::<Kind>("HostileKind")
        .component::<Senses>("Senses")
        .component::<Hostile>("Hostile");
}

#[cfg(test)]
mod tests {
    use super::*;
    fn kind() -> Kind {
        Kind {
            senses: Senses {
                range: 20.0,
                half_angle: 60.0,
                hearing: 10.0,
                cadence: 4,
                memory_ticks: 12,
            },
            melee_range: 2.0,
            ranged_range: 0.0,
            cooldown: 10,
            melee_limit: 1,
            flee_fraction: 0.3,
            flee_distance: 5.0,
            leash: 30.0,
        }
    }
    #[test]
    fn cone_cadence_hearing_and_expiry() {
        let k = kind();
        for (position, clear, seen) in [
            (DVec3::NEG_Z * 5.0, true, true),
            (DVec3::NEG_Z * 5.0, false, false),
            (DVec3::Z * 5.0, true, false),
            (DVec3::NEG_Z * 21.0, true, false),
        ] {
            let mut h = Hostile::new(DVec3::ZERO);
            for tick in [0, 1] {
                h.perceive(
                    &k.senses,
                    &View {
                        tick: Tick(tick),
                        key: EntityKey(1),
                        eyes: DVec3::ZERO,
                        forward: DVec3::NEG_Z,
                        target: Some((EntityKey(9), position)),
                    },
                    &[],
                    |_, _| clear,
                );
                assert_eq!(h.memory.is_some(), seen && tick == 1);
            }
        }
        for (distance, loudness, heard) in [
            (8.0, 1.0, true),
            (12.0, 1.0, false),
            (12.0, 2.0, true),
            (1.0, 0.0, false),
        ] {
            let mut h = Hostile::new(DVec3::ZERO);
            h.perceive(
                &k.senses,
                &View {
                    tick: Tick(1),
                    key: EntityKey(1),
                    eyes: DVec3::ZERO,
                    forward: DVec3::NEG_Z,
                    target: None,
                },
                &[Noise {
                    position: DVec3::X * distance,
                    loudness,
                    tick: Tick(1),
                }],
                |_, _| true,
            );
            assert_eq!(h.memory.is_some(), heard);
            h.think(
                &k,
                Tick(12),
                DVec3::ZERO,
                Health::new(100),
                &mut MeleeSlots::default(),
            );
            assert_eq!(h.memory.is_some(), heard);
            h.think(
                &k,
                Tick(13),
                DVec3::ZERO,
                Health::new(100),
                &mut MeleeSlots::default(),
            );
            assert!(h.memory.is_none());
        }
    }
    #[test]
    fn transitions_cooldown_limit_and_exact_continuation() {
        let k = kind();
        let mut h = Hostile::new(DVec3::ZERO);
        h.memory = Some(Memory {
            target: Some(EntityKey(9)),
            position: DVec3::NEG_Z,
            tick: Tick(1),
        });
        h.visible = true;
        let attack = h.think(
            &k,
            Tick(1),
            DVec3::ZERO,
            Health::new(100),
            &mut MeleeSlots::default(),
        );
        assert_eq!(attack.attack, Some(Attack::Melee(EntityKey(9))));
        let saved = ron::to_string(&h).unwrap();
        let mut loaded: Hostile = ron::from_str(&saved).unwrap();
        for tick in 2..30 {
            let health = Health {
                current: if tick < 5 { 100 } else { 10 },
                max: 100,
            };
            assert_eq!(
                h.think(&k, Tick(tick), DVec3::X, health, &mut MeleeSlots::default()),
                loaded.think(&k, Tick(tick), DVec3::X, health, &mut MeleeSlots::default())
            );
            assert_eq!(h, loaded);
        }
        assert_eq!(
            h.transitions
                .iter()
                .map(|t| (t.tick.0, t.state))
                .collect::<Vec<_>>(),
            [(1, State::Attack), (5, State::Flee), (13, State::Home)]
        );
        let mut slots = MeleeSlots::default();
        slots.active(EntityKey(9));
        assert!(!(0..3).any(|_| slots.reserve(EntityKey(9), 1)));
        assert!(slots.reserve(EntityKey(10), 1));
    }
    #[test]
    fn invalid_assets_name_the_source() {
        assert!(
            Kind::parse("beast.ron", "(bad: 1)")
                .unwrap_err()
                .starts_with("beast.ron:")
        );
        let mut k = kind();
        k.senses.cadence = 0;
        assert!(k.validate().is_err());
    }
    #[test]
    fn three_melee_attackers_share_slots_and_take_turns() {
        let k = kind();
        let mut hs: Vec<_> = (0..3)
            .map(|_| {
                let mut h = Hostile::new(DVec3::ZERO);
                h.visible = true;
                h.memory = Some(Memory {
                    target: Some(EntityKey(9)),
                    position: DVec3::NEG_Z,
                    tick: Tick(0),
                });
                h
            })
            .collect();
        let mut active_until = [0; 3];
        let mut starts = Vec::new();
        for tick in 0..12 {
            let mut slots = MeleeSlots::default();
            for end in active_until {
                if tick < end {
                    slots.active(EntityKey(9));
                }
            }
            let attacks: Vec<_> = hs
                .iter_mut()
                .enumerate()
                .filter_map(|(i, h)| {
                    h.think(&k, Tick(tick), DVec3::ZERO, Health::new(100), &mut slots)
                        .attack
                        .map(|_| i)
                })
                .collect();
            for i in attacks {
                // Model a four-tick swing, including recovery, like the demo's seeding.
                active_until[i] = tick + 4;
                starts.push((tick, i));
            }
            assert!(active_until.iter().filter(|end| tick < **end).count() <= 1);
        }
        assert_eq!(starts, [(0, 0), (4, 1), (8, 2)]);
    }
}
