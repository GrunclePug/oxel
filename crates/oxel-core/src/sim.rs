//! The simulation state shared by every game: world, tick, RNG and entity keys.

use std::collections::BTreeMap;

use hecs::{DynamicBundle, Entity, EntityBuilder, World};
use serde::{Deserialize, Serialize};

use crate::Rng;

/// Simulation ticks per second.
pub const TICK_HZ: u32 = 60;

/// Length of one tick in seconds.
pub const TICK_DT: f64 = 1.0 / 60.0;

/// A count of simulation ticks.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Tick(pub u64);

/// A stable entity identity, used by dumps, snapshots and (later) saves.
///
/// Unlike hecs's `Entity`, keys are never reused.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct EntityKey(pub u64);

/// The simulation: the ECS world, the current tick and the root RNG.
pub struct Sim {
    /// Entities and components. Spawn and despawn keyed entities through
    /// [`Sim::spawn`] and [`Sim::despawn`], so keys stay in step with the world.
    pub world: World,
    /// Ticks completed so far.
    pub tick: Tick,
    /// The root random stream (stream 0 of the seed).
    pub rng: Rng,
    #[cfg(feature = "weather")]
    /// The independent process of a game that opts into [`crate::Game::WEATHER`].
    pub weather: Option<crate::weather::WeatherState>,
    keys: BTreeMap<EntityKey, Entity>,
    next_key: u64,
}

impl Sim {
    /// Creates an empty simulation at tick 0.
    pub fn new(seed: u64) -> Self {
        Self {
            world: World::new(),
            tick: Tick(0),
            rng: Rng::new(seed),
            #[cfg(feature = "weather")]
            weather: None,
            keys: BTreeMap::new(),
            next_key: 1,
        }
    }

    /// The seed the simulation was created with.
    pub fn seed(&self) -> u64 {
        self.rng.seed()
    }

    /// Spawns an entity with `components` and a new [`EntityKey`].
    pub fn spawn(&mut self, components: impl DynamicBundle) -> (Entity, EntityKey) {
        let key = EntityKey(self.next_key);
        self.next_key += 1;
        // Building the key into the bundle avoids moving the entity between archetypes.
        let mut builder = EntityBuilder::new();
        builder.add_bundle(components).add(key);
        let entity = self.world.spawn(builder.build());
        self.keys.insert(key, entity);
        (entity, key)
    }

    /// Despawns the entity with `key`. Returns false if there was none.
    pub fn despawn(&mut self, key: EntityKey) -> bool {
        match self.keys.remove(&key) {
            Some(entity) => self.world.despawn(entity).is_ok(),
            None => false,
        }
    }

    /// The entity with `key`, if it exists.
    pub fn entity(&self, key: EntityKey) -> Option<Entity> {
        self.keys
            .get(&key)
            .copied()
            .filter(|&e| self.world.contains(e))
    }

    /// Every live key, in ascending order.
    pub fn keys(&self) -> impl Iterator<Item = EntityKey> + '_ {
        self.keys.keys().copied()
    }

    /// The key the next spawn will get.
    pub fn next_key(&self) -> EntityKey {
        EntityKey(self.next_key)
    }

    /// An empty simulation at `tick` with the RNG and key allocator of a save.
    pub(crate) fn restored(tick: Tick, rng: Rng, next_key: u64) -> Self {
        Self {
            world: World::new(),
            tick,
            #[cfg(feature = "weather")]
            weather: None,
            rng,
            keys: BTreeMap::new(),
            next_key,
        }
    }

    /// Spawns a loaded entity under the key it was saved with. `builder`
    /// already holds the key component. Returns false if the key is taken or
    /// not below the allocator, adding nothing.
    pub(crate) fn spawn_saved(&mut self, key: EntityKey, builder: &mut EntityBuilder) -> bool {
        if key.0 >= self.next_key || self.keys.contains_key(&key) {
            return false;
        }
        let entity = self.world.spawn(builder.build());
        self.keys.insert(key, entity);
        true
    }

    /// The raw key counter, for saves.
    pub(crate) fn key_counter(&self) -> u64 {
        self.next_key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_ordered() {
        let mut sim = Sim::new(1);
        let (_, a) = sim.spawn((1u8,));
        let (_, b) = sim.spawn((2u8,));
        assert!(sim.despawn(a));
        assert!(!sim.despawn(a));
        let (_, c) = sim.spawn((3u8,));
        assert_eq!((a, b, c), (EntityKey(1), EntityKey(2), EntityKey(3)));
        assert_eq!(sim.keys().collect::<Vec<_>>(), [b, c]);
        let e = sim.entity(c).expect("c is alive");
        assert_eq!(*sim.world.get::<&u8>(e).expect("has u8"), 3);
        assert_eq!(*sim.world.get::<&EntityKey>(e).expect("has key"), c);
    }
}
