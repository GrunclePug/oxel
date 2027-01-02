//! Pre-set benchmark targets loaded from JSON.
use crate::Use;
use serde_json::Value;
use std::{collections::BTreeMap, ops::RangeInclusive};

/// The `targets` of an `expected.json` file, by `id`.
pub struct Targets(BTreeMap<String, Target>);

pub struct Target {
    pub what: String,
    pub unit: &'static str,
    pub range: RangeInclusive<f64>,
    pub use_: Use,
}

impl Targets {
    /// Reads a list of targets, or an object that has one under `targets`. Each
    /// has an `id`, a `quantity`, a `unit`, a `use` and either `value` with
    /// `tolerance`, or `min`, `max` or both.
    ///
    /// # Panics
    /// Where one has no bounds or an unknown `use`, or two share an id.
    pub fn read(json: &str) -> Self {
        let whole: Value = serde_json::from_str(json).expect("targets are JSON");
        let list = whole
            .get("targets")
            .unwrap_or(&whole)
            .as_array()
            .expect("a list of targets");
        let mut all = BTreeMap::new();
        for t in list {
            let text = |key: &str| t[key].as_str().unwrap_or_default();
            let id = text("id");
            let number = |key: &str| t[key].as_f64();
            let range = match (
                number("value"),
                number("tolerance"),
                number("min"),
                number("max"),
            ) {
                (Some(v), Some(d), ..) => v - d..=v + d,
                (_, _, None, None) => panic!("{id} has no bounds"),
                (.., low, high) => low.unwrap_or(f64::NEG_INFINITY)..=high.unwrap_or(f64::INFINITY),
            };
            let use_ = match text("use") {
                "fit" => Use::Fit,
                "held out" => Use::HeldOut,
                "seen while building" => Use::Seen,
                "table" => Use::Table,
                "requirement" => Use::Must,
                other => panic!("{id} has an unknown use: {other:?}"),
            };
            let what = format!("{id}: {}, {}", text("quantity"), text("conditions"));
            let unit = Box::leak(text("unit").to_owned().into_boxed_str());
            assert!(
                all.insert(
                    id.to_owned(),
                    Target {
                        what,
                        unit,
                        range,
                        use_
                    }
                )
                .is_none(),
                "{id} is there twice"
            );
        }
        Self(all)
    }
    pub fn get(&self, id: &str) -> &Target {
        self.0.get(id).unwrap_or_else(|| panic!("no target {id}"))
    }
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "a has no bounds")]
    fn a_target_without_bounds_is_refused() {
        Targets::read(r#"[{"id": "a", "value": 2}]"#);
    }

    #[test]
    #[should_panic(expected = "a has an unknown use: \"finished\"")]
    fn a_word_that_nobody_knows_is_refused() {
        Targets::read(r#"[{"id": "a", "max": 2, "use": "finished"}]"#);
    }
}
