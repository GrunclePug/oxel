//! What players saved outlives the version that wrote it. A parameter that gets another name,
//! or another group, leaves its old path here with the new one, and the value of the player
//! follows. Configurations go through this list, `Configuration::read(text)?.moved(MOVED)`,
//! and so does `set` in a replay.

use oxel_ground::systems::params::Move;

/// Old paths of parameters with the new ones, and how many times the old number stands there
/// now, the oldest first. `""` in the place of the new one is for what is gone for good, and
/// the menu says so to whoever loads it. An old path never comes back with another meaning.
pub const MOVED: &[Move] = &[
    ("ground/world kept in the store", "", 1.),
    // It was that of one engine of the two that the boat is made with.
    ("boat/engine/power", "boat/engine/total power", 2.),
    // These were those of the whole boat, and are now those of the hull without engines.
    ("boat/hull/mass", "", 1.),
    ("boat/hull/centre of mass, height", "", 1.),
    ("boat/hull/centre of mass, ahead", "", 1.),
    ("boat/hull/gyration, pitch", "", 1.),
    ("boat/hull/gyration, roll", "", 1.),
    // On two wheels the hand controls belong to the player.
    ("motorcycle/engine/top speed", "", 1.),
    ("motorcycle/driver aids/brake delay", "", 1.),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        craft::{Craft, FLEET},
        field::Field,
        game::Game,
        options::Options,
    };
    use clap::Parser;
    use oxel_ground::systems::params::{
        Board, Configuration, Kind, Order, Params, Row, Value, Walk, moved,
    };
    use std::{collections::BTreeMap, env, fs, path::Path};

    /// Whatever a player can turn, with every craft there is.
    struct Everything {
        game: Game,
        field: Field,
        crafts: Vec<(&'static str, Box<dyn Craft>)>,
    }
    impl Everything {
        fn new() -> Self {
            let opts = Options::parse_from(["test", "--map", "grounds"]);
            let site = opts.site().unwrap();
            let mut field = Field::new(opts.map, site, opts.seed, opts.craft);
            Self {
                game: Game::new(&opts, site, &mut field),
                field,
                crafts: FLEET.iter().map(|c| (c.key, (c.build)())).collect(),
            }
        }
        fn rows(&mut self) -> Vec<Row> {
            let mut board = Board::default();
            board.read(self);
            board.rows
        }
    }
    impl Params for Everything {
        fn params(&mut self, to: &mut Walk<'_>) {
            self.game.desk.params(to);
            self.field.params(to);
            for (key, craft) in &mut self.crafts {
                if let Some(craft) = craft.params() {
                    to.group(key, |to| craft.params(to));
                }
            }
        }
    }

    /// Files as players of older versions have them. Before a version goes out,
    /// `SAVE=<its date> cargo test -p oxel-lab saved` adds one from it.
    #[test]
    fn what_was_saved_long_ago_still_loads() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/saved");
        let mut all = Everything::new();
        if let Ok(date) = env::var("SAVE") {
            let rows = all.rows();
            let values = rows.iter().map(|row| (row.path.clone(), other(row)));
            let turned = Configuration {
                name: String::new(),
                values: values.collect(),
                ..Configuration::default()
            };
            assert_eq!(Order::Load(turned).obey(&mut all), []);
            // As they hold it, which may be a little less than what they were given.
            let file = Configuration::of(&*date, &mut all).json() + "\n";
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(format!("{date}.json")), file).unwrap();
        }
        let files = fs::read_dir(&folder).unwrap();
        let files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
        assert!(!files.is_empty());
        for file in files {
            let saved = Configuration::read(&fs::read_to_string(&file).unwrap()).unwrap();
            assert!(!saved.values.is_empty(), "{} is empty", file.display());
            let (saved, _) = saved.moved(MOVED);
            let faults = Order::Load(saved.clone()).obey(&mut all);
            let faults: String = faults.iter().map(|f| format!("\n  {f}")).collect();
            assert!(
                faults.is_empty(),
                "A player who saved {} loses this:{faults}\nA parameter with a new path belongs \
                 in MOVED with both, one that is gone for good with \"\" behind it. A range may \
                 only grow.",
                file.display()
            );
            let rows = all.rows();
            let now: BTreeMap<_, _> = rows.iter().map(|r| (&r.path, r.now)).collect();
            for (path, value) in &saved.values {
                let same = match (now[path], value) {
                    (Value::Number(a), Value::Number(b)) => a == *b,
                    (Value::Switch(a), Value::Switch(b)) => a == *b,
                    (Value::Choice(a), Value::Choice(b)) => a == b,
                    _ => false,
                };
                assert!(same, "{path} was saved as {value:?} and is {:?}", now[path]);
            }
        }
    }
    /// Two engines of 582.5 kW are a boat of 1165 kW, and it does not fall back to 220.
    #[test]
    fn a_strong_boat_stays_strong() {
        let file = include_str!("../data/saved/2026-12-26.json");
        let (saved, gone) = Configuration::read(file).unwrap().moved(MOVED);
        assert_eq!(gone, [""; 0]);
        assert_eq!(
            saved.values.get("boat/engine/total power"),
            Some(&Value::Number(1.165e6))
        );
        assert!(!saved.values.contains_key("boat/engine/power"));
    }

    #[test]
    fn a_riders_old_driving_aids_are_retired_only_on_the_motorcycle() {
        let mut saved = Configuration::default();
        for craft in ["motorcycle", "pickup"] {
            for path in ["engine/top speed", "driver aids/brake delay"] {
                saved
                    .values
                    .insert(format!("{craft}/{path}"), Value::Number(1.));
            }
        }
        let (saved, gone) = saved.moved(MOVED);
        assert_eq!(gone.len(), 2);
        assert_eq!(saved.values.len(), 2);
        assert!(saved.values.keys().all(|p| p.starts_with("pickup/")));
    }
    /// What is saved under it today would move as well.
    #[test]
    fn no_path_of_today_is_an_old_one() {
        for Row { path, .. } in Everything::new().rows() {
            assert_eq!(moved(&path, MOVED), Some((path.clone(), 1.)));
        }
    }
    /// A value that is not its own.
    fn other(row: &Row) -> Value<String> {
        match (row.made, row.kind) {
            (Value::Number(made), kind) => {
                let [low, high] = row.spec.range;
                let to = if made < high { high } else { low };
                let part = made + 0.25 * (to - made);
                Value::Number(if kind == Kind::Whole {
                    part.round()
                } else {
                    part
                })
            }
            (Value::Switch(on), _) => Value::Switch(!on),
            (Value::Choice(made), Kind::Choice(names)) => {
                let other = names.iter().find(|name| **name != made);
                Value::Choice(other.unwrap().to_string())
            }
            (Value::Choice(_), _) => unreachable!("a choice has its names"),
        }
    }
}
