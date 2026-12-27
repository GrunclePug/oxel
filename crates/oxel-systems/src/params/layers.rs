//! Store explicit choices, including an override equal to the factory value.
//! Resolve once on entry or an edit. Systems keep reading plain fields between ticks.
use super::{Configuration, Order, Row, Value, below};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Values = BTreeMap<String, Value<String>>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub enum Layer {
    #[default]
    Game,
    World,
    Scene,
}

/// Stable keys supplied by the game. Two worlds may use the same scene name.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Scope<'a> {
    pub world: &'a str,
    pub scene: &'a str,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct World {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: Values,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scenes: BTreeMap<String, Values>,
}

impl Configuration {
    fn at(&self, place: Scope<'_>, layer: Layer) -> Option<&Values> {
        match layer {
            Layer::Game => Some(&self.values),
            Layer::World => Some(&self.worlds.get(place.world)?.values),
            Layer::Scene => self.worlds.get(place.world)?.scenes.get(place.scene),
        }
    }

    /// The value visible at this layer and who supplied it. Unset means the
    /// default of the particular object, which can differ even for the same path.
    pub fn lookup(
        &self,
        place: Scope<'_>,
        through: Layer,
        path: &str,
    ) -> Option<(Layer, &Value<String>)> {
        [Layer::Scene, Layer::World, Layer::Game]
            .into_iter()
            .filter(|layer| *layer <= through)
            .find_map(|layer| Some((layer, self.at(place, layer)?.get(path)?)))
    }

    /// A flat configuration for the existing Order::Load and Order::Add.
    pub fn resolved(&self, place: Scope<'_>) -> Self {
        let mut values = self.values.clone();
        for layer in [Layer::World, Layer::Scene] {
            if let Some(more) = self.at(place, layer) {
                values.extend(more.clone());
            }
        }
        Self {
            name: self.name.clone(),
            values,
            ..Self::default()
        }
    }

    /// Set, inherit, replace or add a named set at one level only. A preset
    /// contributes its flat values here. Use note to load a complete saved game.
    pub fn edit(&mut self, place: Scope<'_>, layer: Layer, order: &Order) {
        let values = match layer {
            Layer::Game => &mut self.values,
            Layer::World => &mut self.worlds.entry(place.world.into()).or_default().values,
            Layer::Scene => self
                .worlds
                .entry(place.world.into())
                .or_default()
                .scenes
                .entry(place.scene.into())
                .or_default(),
        };
        match order {
            Order::Set(path, value) => {
                values.insert(path.clone(), value.clone());
            }
            Order::Reset(top) => values.retain(|path, _| !below(path, top)),
            Order::Load(all) => values.clone_from(&all.values),
            Order::Add(some) => values.extend(some.values.clone()),
        }
        self.prune();
    }

    pub(super) fn extend(&mut self, other: &Self) {
        self.values.extend(other.values.clone());
        for (key, world) in &other.worlds {
            let here = self.worlds.entry(key.clone()).or_default();
            here.values.extend(world.values.clone());
            for (scene, values) in &world.scenes {
                here.scenes
                    .entry(scene.clone())
                    .or_default()
                    .extend(values.clone());
            }
        }
    }

    pub(super) fn prune(&mut self) {
        self.worlds.retain(|_, world| {
            world.scenes.retain(|_, values| !values.is_empty());
            !world.scenes.is_empty() || !world.values.is_empty()
        });
    }

    /// Apply a path migration or a filter to all layers, including other scenes.
    pub fn visit(&mut self, mut f: impl FnMut(&mut Values)) {
        f(&mut self.values);
        for world in self.worlds.values_mut() {
            f(&mut world.values);
            for scene in world.scenes.values_mut() {
                f(scene);
            }
        }
        self.prune();
    }

    pub fn len(&self) -> usize {
        self.values.len()
            + self
                .worlds
                .values()
                .map(|w| w.values.len() + w.scenes.values().map(Values::len).sum::<usize>())
                .sum::<usize>()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Show the setting being edited even when a narrower choice masks it.
    pub fn show(&self, place: Scope<'_>, layer: Layer, row: &mut Row) {
        row.now = self
            .lookup(place, layer, &row.path)
            .and_then(|(_, value)| row.fits(value))
            .map(|v| match v {
                Value::Number(x) => Value::Number(x.clamp(row.spec.range[0], row.spec.range[1])),
                _ => v,
            })
            .unwrap_or(row.made);
    }
}
