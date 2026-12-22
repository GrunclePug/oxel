//! Text dumps of the simulation state, compared exactly in tests.

use std::collections::BTreeMap;
use std::fmt::Write;

use hecs::Component;
use serde::Serialize;

use crate::sim::{EntityKey, Sim};

/// Errors from building a dump.
#[derive(Debug, thiserror::Error)]
pub enum DumpError {
    /// A value couldn't be written as RON.
    #[error("dump {name}: {source}")]
    Serialize {
        /// Component or resource name.
        name: String,
        /// The serializer's error.
        source: ron::Error,
    },
}

/// Writes `value` as RON on one line, with spaces after separators.
pub(crate) fn one_line<T: Serialize + ?Sized>(value: &T) -> Result<String, ron::Error> {
    let config = ron::ser::PrettyConfig::new()
        .compact_arrays(true)
        .compact_structs(true)
        .compact_maps(true)
        .new_line("\n".to_string())
        .separator(" ".to_string());
    ron::ser::to_string_pretty(value, config)
}

/// A dump being built: the game registers components and resources, then calls [`Dump::finish`].
///
/// Entities appear in key order; components and resources in the order they
/// were added. Floats use their shortest round-trip form, so a dump is exact.
pub struct Dump {
    tick: u64,
    rng: String,
    seed: u64,
    resources: Vec<(String, String)>,
    entities: BTreeMap<EntityKey, Vec<(String, String)>>,
}

impl Dump {
    /// Starts a dump of `sim`, listing every keyed entity.
    pub fn new(sim: &Sim) -> Self {
        Self {
            tick: sim.tick.0,
            seed: sim.seed(),
            rng: one_line(&sim.rng).expect("Rng is three integers"),
            resources: Vec::new(),
            // From the world itself, so an entity despawned behind Sim's back can't linger.
            entities: sim
                .world
                .query::<&EntityKey>()
                .iter()
                .map(|k| (*k, Vec::new()))
                .collect(),
        }
    }

    /// Adds component `T` of every keyed entity that has one, under `name`.
    ///
    /// # Errors
    ///
    /// Returns [`DumpError::Serialize`] if a value can't be written as RON.
    pub fn component<T: Component + Serialize>(
        &mut self,
        sim: &Sim,
        name: &str,
    ) -> Result<(), DumpError> {
        let mut query = sim.world.query::<(&EntityKey, &T)>();
        for (key, value) in query.iter() {
            let text = one_line(value).map_err(|source| DumpError::Serialize {
                name: name.to_string(),
                source,
            })?;
            if let Some(list) = self.entities.get_mut(key) {
                list.push((name.to_string(), text));
            }
        }
        Ok(())
    }

    /// Adds a value that isn't an entity component, such as a field of the game.
    ///
    /// # Errors
    ///
    /// Returns [`DumpError::Serialize`] if the value can't be written as RON.
    pub fn resource<T: Serialize>(&mut self, name: &str, value: &T) -> Result<(), DumpError> {
        let text = one_line(value).map_err(|source| DumpError::Serialize {
            name: name.to_string(),
            source,
        })?;
        self.resources.push((name.to_string(), text));
        Ok(())
    }

    /// Writes the dump as RON text.
    pub fn finish(self) -> String {
        let mut out = String::new();
        // Writing to a String can't fail.
        let _ = writeln!(out, "Dump(");
        let _ = writeln!(out, "    tick: {},", self.tick);
        let _ = writeln!(out, "    seed: {},", self.seed);
        let _ = writeln!(out, "    rng: {},", self.rng);
        let _ = writeln!(out, "    resources: {{");
        for (name, text) in &self.resources {
            let _ = writeln!(out, "        {name:?}: {text},");
        }
        let _ = writeln!(out, "    }},");
        let _ = writeln!(out, "    entities: [");
        for (key, components) in &self.entities {
            let _ = writeln!(out, "        (key: {}, components: {{", key.0);
            for (name, text) in components {
                let _ = writeln!(out, "            {name:?}: {text},");
            }
            let _ = writeln!(out, "        }}),");
        }
        let _ = writeln!(out, "    ],");
        let _ = writeln!(out, ")");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Serialize, Deserialize)]
    struct Pos(f64, f64);

    #[test]
    fn dump_lists_entities_in_key_order() {
        let mut sim = Sim::new(9);
        sim.spawn((Pos(0.1, 2.0),));
        sim.spawn((7u32,));
        sim.spawn((Pos(-1.5, 1e-9), 8u32));
        let mut dump = Dump::new(&sim);
        dump.component::<Pos>(&sim, "Pos").expect("serializes");
        dump.component::<u32>(&sim, "Count").expect("serializes");
        dump.resource("Score", &12).expect("serializes");
        let text = dump.finish();
        let want = r#"Dump(
    tick: 0,
    seed: 9,
    rng: (seed: 9, stream: 0, state: 8301130017339275203, inc: 1),
    resources: {
        "Score": 12,
    },
    entities: [
        (key: 1, components: {
            "Pos": (0.1, 2.0),
        }),
        (key: 2, components: {
            "Count": 7,
        }),
        (key: 3, components: {
            "Pos": (-1.5, 1e-9),
            "Count": 8,
        }),
    ],
)
"#;
        assert_eq!(text, want);
    }
}
