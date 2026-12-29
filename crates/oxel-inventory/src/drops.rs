//! Drop tables: what comes out of a chest, a creature or a rock.
//!
//! A game writes them by item name, as in this RON, and [`Tables::new`]
//! checks them against its [`Catalog`]:
//!
//! ```
//! # use std::collections::BTreeMap;
//! # use oxel_inventory::container::{Catalog, Item, Stack};
//! # use oxel_inventory::drops::{Drops, Rng, Tables};
//! # let item = |name: &str| Item { name: name.into(), weight: 1, stack: None, kind: () };
//! # let catalog = Catalog::new(["coin", "dagger", "arrow", "ruby"].map(item).into())?;
//! let text = r#"{
//!     "goblin": All([
//!         Items("coin", 2, 10),
//!         Chance(0.25, Item("dagger")),
//!         Times(1, 3, Pick([
//!             (5, Nothing),
//!             (3, Items("arrow", 5, 10)),
//!             (1, Table("gems")),
//!         ])),
//!     ]),
//!     "gems": Item("ruby"),
//! }"#;
//! let drops: BTreeMap<String, Drops> = ron::from_str(text)?;
//! let tables = Tables::new(&drops, &catalog)?;
//! let mut rng = Rng::new(7);
//! let loot: Vec<Stack> = tables.roll("goblin", &mut rng).expect("it was in the text");
//! assert!(loot[0].count >= 2);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeMap;

pub use oxel_asset::rng::Rng;
use serde::{Deserialize, Serialize};

use crate::ItemId;
use crate::container::{Catalog, Stack};

/// What drops, by the names of items and other tables.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Drops {
    /// Nothing.
    Nothing,
    /// One of an item.
    Item(String),
    /// Some of an item, from the first count to the second.
    Items(String, u64, u64),
    /// What another table gives.
    Table(String),
    /// All of these.
    All(Vec<Drops>),
    /// One of these, each as likely as its weight.
    Pick(Vec<(u32, Drops)>),
    /// This with a chance from 0 to 1, or else nothing.
    Chance(f64, Box<Drops>),
    /// This a number of times, from the first count to the second.
    Times(u32, u32, Box<Drops>),
}

/// What is wrong with a table.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("drop table {table:?}: {problem}")]
pub struct TableError {
    /// The table's name.
    pub table: String,
    /// What is wrong with it.
    pub problem: Problem,
}

/// What can be wrong with a table.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum Problem {
    /// The catalog has no such item.
    #[error("there is no item {0:?}")]
    NoItem(String),
    /// There is no such table.
    #[error("there is no table {0:?}")]
    NoTable(String),
    /// It would never stop giving.
    #[error("it never ends")]
    Endless,
    /// A pick has nothing to choose from.
    #[error("a pick has no weight")]
    NoWeight,
    /// A range ends before it starts.
    #[error("{0} to {1} is no range")]
    Range(u64, u64),
    /// A chance isn't from 0 to 1.
    #[error("{0} is no chance from 0 to 1")]
    Chance(f64),
}

/// Drop tables, checked and ready to roll.
#[derive(Clone, Debug, PartialEq)]
pub struct Tables {
    /// The index in `tables` of each name.
    names: BTreeMap<String, usize>,
    tables: Vec<Node>,
}

/// [`Drops`] with every name looked up.
#[derive(Clone, Debug, PartialEq)]
enum Node {
    Nothing,
    Items(ItemId, u64, u64),
    Table(usize),
    All(Vec<Node>),
    /// The sum of the weights comes first.
    Pick(u64, Vec<(u32, Node)>),
    Chance(f64, Box<Node>),
    Times(u32, u32, Box<Node>),
}

impl Tables {
    /// Checks tables by name.
    ///
    /// # Errors
    ///
    /// Returns the first table with something wrong and what that is.
    pub fn new<K>(
        drops: &BTreeMap<String, Drops>,
        catalog: &Catalog<K>,
    ) -> Result<Self, TableError> {
        let error = |table: &String, problem| TableError {
            table: table.clone(),
            problem,
        };
        let names: BTreeMap<String, usize> = drops.keys().cloned().zip(0..).collect();
        let mut tables = Vec::new();
        for (name, drops) in drops {
            let node = Node::new(drops, &names, catalog);
            tables.push(node.map_err(|problem| error(name, problem))?);
        }
        let mut ends = vec![false; tables.len()];
        for (name, &index) in &names {
            if !tables[index].ends(&tables, &mut ends, &mut vec![index]) {
                return Err(error(name, Problem::Endless));
            }
            ends[index] = true;
        }
        Ok(Self { names, tables })
    }

    /// The names of the tables, in order.
    pub fn names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.names.keys().map(String::as_str)
    }

    /// Rolls a table and returns what it gives, each item once and in the
    /// catalog's order, or `None` if there is no such table.
    pub fn roll<D>(&self, table: &str, rng: &mut Rng) -> Option<Vec<Stack<D>>> {
        let &index = self.names.get(table)?;
        let mut out = BTreeMap::new();
        self.tables[index].roll(&self.tables, rng, &mut out);
        let stack = |(item, count)| Stack::new(item, count);
        Some(out.into_iter().map(stack).collect())
    }
}

impl Node {
    fn new<K>(
        drops: &Drops,
        names: &BTreeMap<String, usize>,
        catalog: &Catalog<K>,
    ) -> Result<Self, Problem> {
        let find = |name: &String| {
            let id = catalog.find(name);
            id.ok_or_else(|| Problem::NoItem(name.clone()))
        };
        let node = |drops: &Drops| Self::new(drops, names, catalog);
        Ok(match drops {
            Drops::Nothing => Self::Nothing,
            Drops::Item(name) => Self::Items(find(name)?, 1, 1),
            Drops::Items(_, least, most) if least > most => {
                return Err(Problem::Range(*least, *most));
            }
            Drops::Items(name, least, most) => Self::Items(find(name)?, *least, *most),
            Drops::Table(name) => {
                let index = names.get(name).copied();
                Self::Table(index.ok_or_else(|| Problem::NoTable(name.clone()))?)
            }
            Drops::All(all) => Self::All(all.iter().map(node).collect::<Result<_, _>>()?),
            Drops::Pick(some) => {
                let total = some.iter().map(|(weight, _)| u64::from(*weight)).sum();
                if total == 0 {
                    return Err(Problem::NoWeight);
                }
                let some = some
                    .iter()
                    .map(|(weight, drops)| Ok((*weight, node(drops)?)));
                Self::Pick(total, some.collect::<Result<_, _>>()?)
            }
            Drops::Chance(chance, _) if !(0.0..=1.0).contains(chance) => {
                return Err(Problem::Chance(*chance));
            }
            Drops::Chance(chance, drops) => Self::Chance(*chance, Box::new(node(drops)?)),
            Drops::Times(least, most, _) if least > most => {
                return Err(Problem::Range(u64::from(*least), u64::from(*most)));
            }
            Drops::Times(least, most, drops) => Self::Times(*least, *most, Box::new(node(drops)?)),
        })
    }

    /// Whether it never leads back to a table in `path`, given which tables
    /// are known not to lead back to themselves.
    fn ends(&self, tables: &[Self], known: &mut [bool], path: &mut Vec<usize>) -> bool {
        match self {
            Self::Nothing | Self::Items(..) => true,
            Self::Table(index) if known[*index] => true,
            Self::Table(index) if path.contains(index) => false,
            Self::Table(index) => {
                path.push(*index);
                let ends = tables[*index].ends(tables, known, path);
                path.pop();
                known[*index] = ends;
                ends
            }
            Self::All(all) => all.iter().all(|node| node.ends(tables, known, path)),
            Self::Pick(_, some) => some.iter().all(|(_, node)| node.ends(tables, known, path)),
            Self::Chance(_, node) | Self::Times(_, _, node) => node.ends(tables, known, path),
        }
    }

    fn roll(&self, tables: &[Self], rng: &mut Rng, out: &mut BTreeMap<ItemId, u64>) {
        match self {
            Self::Nothing => {}
            Self::Items(item, least, most) => {
                let count = between(rng, *least, *most);
                if count > 0 {
                    let held = out.entry(*item).or_default();
                    *held = held.saturating_add(count);
                }
            }
            Self::Table(index) => tables[*index].roll(tables, rng, out),
            Self::All(all) => {
                for node in all {
                    node.roll(tables, rng, out);
                }
            }
            Self::Pick(total, some) => {
                let mut left = between(rng, 0, total - 1);
                for (weight, node) in some {
                    let weight = u64::from(*weight);
                    if left < weight {
                        return node.roll(tables, rng, out);
                    }
                    left -= weight;
                }
            }
            Self::Chance(chance, node) => {
                if rng.chance(*chance) {
                    node.roll(tables, rng, out);
                }
            }
            Self::Times(least, most, node) => {
                for _ in 0..between(rng, u64::from(*least), u64::from(*most)) {
                    node.roll(tables, rng, out);
                }
            }
        }
    }
}

/// A number from `least` to `most`, all as likely.
fn between(rng: &mut Rng, least: u64, most: u64) -> u64 {
    let Some(span) = (most - least).checked_add(1) else {
        return rng.next_u64();
    };
    if let Ok(span) = u32::try_from(span) {
        return least + u64::from(rng.below(span));
    }
    // As in `Rng::below`, the lowest numbers would come up too often.
    let skip = span.wrapping_neg() % span;
    loop {
        let number = rng.next_u64();
        if number >= skip {
            return least + number % span;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::Item;

    const COIN: ItemId = ItemId(0);
    const DAGGER: ItemId = ItemId(1);
    const ARROW: ItemId = ItemId(2);
    const RUBY: ItemId = ItemId(3);

    fn catalog() -> Catalog<()> {
        let item = |name: &str| Item {
            name: name.to_owned(),
            weight: 1,
            stack: None,
            kind: (),
        };
        Catalog::new(["coin", "dagger", "arrow", "ruby"].map(item).into()).unwrap()
    }

    fn tables(text: &str) -> Result<Tables, TableError> {
        Tables::new(&ron::from_str(text).unwrap(), &catalog())
    }

    #[test]
    fn a_table_gives_what_it_says() {
        let text = r#"{
            "goblin": All([
                Items("coin", 2, 10),
                Chance(0.25, Item("dagger")),
                Times(1, 3, Pick([
                    (5, Nothing),
                    (3, Items("arrow", 5, 10)),
                    (1, Table("gems")),
                ])),
            ]),
            "gems": All([Item("ruby"), Chance(0.0, Item("coin")), Items("dagger", 0, 0)]),
        }"#;
        let tables = tables(text).unwrap();
        assert_eq!(tables.names().collect::<Vec<_>>(), ["gems", "goblin"]);
        let mut rng = Rng::new(3);
        let gems: Vec<Stack> = tables.roll("gems", &mut rng).unwrap();
        assert_eq!(gems, [Stack::new(RUBY, 1)]);
        assert_eq!(tables.roll::<()>("dragon", &mut rng), None);
        let rolls = 9_000_u32;
        let (mut daggers, mut arrows, mut rubies) = (0, 0, 0);
        for _ in 0..rolls {
            let loot: Vec<Stack> = tables.roll("goblin", &mut rng).unwrap();
            assert!(loot.is_sorted_by_key(|stack| stack.item));
            let count = |item| {
                let found = loot.iter().find(|stack| stack.item == item);
                found.map_or(0, |stack| stack.count)
            };
            assert!((2..=10).contains(&count(COIN)));
            assert!(count(DAGGER) <= 1 && count(ARROW) <= 30 && count(RUBY) <= 3);
            daggers += count(DAGGER);
            arrows += count(ARROW);
            rubies += count(RUBY);
        }
        // Twice a goblin on average, a third of picks give 7.5 arrows and a
        // ninth a ruby.
        for (what, got, want) in [
            ("daggers", daggers, 2_250),
            ("arrows", arrows, 45_000),
            ("rubies", rubies, 2_000),
        ] {
            assert!(got.abs_diff(want) < want / 10, "{got} {what}, not {want}");
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_loot() {
        let text = r#"{"all": Times(4, 4, Pick([
            (1, Items("coin", 1, 1000000000000)),
            (1, Items("ruby", 0, 18446744073709551615)),
        ]))}"#;
        let tables = tables(text).unwrap();
        let roll = |seed| tables.roll::<()>("all", &mut Rng::new(seed)).unwrap();
        assert_eq!(roll(5), roll(5));
        assert_ne!(roll(5), roll(6));
    }

    #[test]
    fn mistakes_are_found_by_name() {
        for (drops, problem) in [
            (r#"Item("gold")"#, "there is no item \"gold\""),
            (r#"All([Table("b")])"#, "there is no table \"b\""),
            (r#"Chance(0.5, Pick([(1, Table("a"))]))"#, "it never ends"),
            (r#"Pick([(0, Item("coin"))])"#, "a pick has no weight"),
            ("Pick([])", "a pick has no weight"),
            (r#"Items("coin", 3, 2)"#, "3 to 2 is no range"),
            ("Times(1, 0, Nothing)", "1 to 0 is no range"),
            ("Chance(1.5, Nothing)", "1.5 is no chance from 0 to 1"),
            ("Chance(NaN, Nothing)", "NaN is no chance from 0 to 1"),
        ] {
            let error = tables(&format!(r#"{{"a": {drops}}}"#)).unwrap_err();
            assert_eq!(error.to_string(), format!("drop table \"a\": {problem}"));
        }
        // Around a longer way, too, but twice over the same table is fine.
        let round = r#"{"a": Table("b"), "b": Table("c"), "c": Table("b")}"#;
        assert_eq!(tables(round).unwrap_err().problem, Problem::Endless);
        let twice = r#"{"a": All([Table("b"), Table("c")]), "b": Table("c"), "c": Item("coin")}"#;
        let coins: Vec<Stack> = tables(twice).unwrap().roll("a", &mut Rng::new(1)).unwrap();
        assert_eq!(coins, [Stack::new(COIN, 2)]);
    }
}
