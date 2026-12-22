//! Saves: a toy game whose every tick depends on the RNG, the key
//! allocator, query order and its own state continues after a save and load
//! exactly as the run that never stopped; bad saves fail with clear errors.

use oxel_combat::{Damages, Health};
use oxel_core::{
    Action, ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, EntityKey, Game, GameState,
    InputFrame, NoChunks, Registry, SaveError, SaveFile, SaveKind, Sim, SimRunner, Snapshot,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Act {
    Go,
}

impl Action for Act {
    const ALL: &'static [Self] = &[Act::Go];
    fn index(self) -> u32 {
        0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Pos(f64, f64);

/// A marker that comes and goes, moving its entity between archetypes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Marked(u32);

/// A component whose dump form leaves out a field the save must keep.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
struct Memory {
    seen: u32,
    #[serde(skip)]
    last: u32,
}

#[derive(Serialize, Deserialize)]
struct MemorySave(u32, u32);

/// Bugs that wander, mark each other, bite and breed.
struct Bugs {
    score: u64,
    damages: Damages,
}

const KIND: SaveKind = SaveKind {
    game: "bugs",
    version: 3,
};

impl Game for Bugs {
    #[cfg(feature = "weather")]
    const WEATHER: bool = true;
    type Action = Act;
    type Chunk = ();

    const SAVES: Option<SaveKind> = Some(KIND);

    fn chunk_source() -> Box<dyn ChunkSource<()>> {
        Box::new(NoChunks)
    }

    fn start_chunks() -> Vec<ChunkCoord> {
        Vec::new()
    }

    fn new(sim: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
        for i in 0..6 {
            let x = f64::from(i);
            sim.spawn((Pos(x, -x), Health::new(60), Memory { seen: 0, last: 0 }));
        }
        Ok(Self {
            score: 0,
            damages: Damages::new(),
        })
    }

    fn required_chunks(&self, sim: &Sim, out: &mut Vec<ChunkCoord>) {
        // One chunk under the first bug, so saves carry a chunk list.
        if let Some(p) = sim.world.query::<&Pos>().iter().next() {
            out.push(ChunkCoord::new(i32::from(p.0 > 0.0), 0, 0));
        }
    }

    fn tick(
        &mut self,
        sim: &mut Sim,
        _: &ChunkView<'_, ()>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        let t = sim.tick.0;
        // Query order decides who gets which draw.
        let mut order = Vec::new();
        for (key, pos, memory) in sim.world.query_mut::<(&EntityKey, &mut Pos, &mut Memory)>() {
            let dx = f64::from(sim.rng.range_i32(-100, 100)) / 100.0;
            let dy = sim.rng.unit_f64();
            pos.0 += dx;
            pos.1 += dy * if input.held(Act::Go) { 2.0 } else { 1.0 };
            memory.seen += 1;
            memory.last = u32::try_from(t).unwrap_or(0);
            order.push(*key);
        }
        // Mark and unmark by draw: entities change archetype, and swap
        // removal shuffles the order within each.
        for key in &order {
            let Some(e) = sim.entity(*key) else { continue };
            if sim.rng.chance(0.2) {
                if sim.world.get::<&Marked>(e).is_ok() {
                    sim.world.remove_one::<Marked>(e)?;
                } else {
                    sim.world.insert_one(e, Marked(sim.rng.below(9)))?;
                }
            }
        }
        // The first marked bug in query order bites the last one.
        let marked: Vec<EntityKey> = sim
            .world
            .query::<(&EntityKey, &Marked)>()
            .iter()
            .map(|(k, _)| *k)
            .collect();
        if let (Some(&a), Some(&b), 0) = (marked.first(), order.last(), t % 3) {
            self.damages.push(b, Some(a), 1 + sim.rng.below(3));
        }
        self.damages.apply(sim);
        for died in self.damages.died() {
            sim.despawn(died.target);
            self.score += 10;
        }
        if t % 5 == 4 {
            let at = Pos(sim.rng.unit_f64(), sim.rng.unit_f64());
            sim.spawn((at, Health::new(30), Memory { seen: 0, last: 0 }));
        }
        self.score += u64::try_from(order.len())?;
        Ok(())
    }

    fn extract(&self, _: &Sim, _: &mut Snapshot) {}

    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("score", &self.score)?;
        // Query order, so a load that reorders entities shows in the dump.
        let order: Vec<u64> = sim
            .world
            .query::<&EntityKey>()
            .iter()
            .map(|k| k.0)
            .collect();
        out.resource("order", &order)?;
        out.component::<Pos>(sim, "Pos")?;
        out.component::<Marked>(sim, "Marked")?;
        out.component::<Memory>(sim, "Memory")?;
        self.damages.dump(sim, out)
    }

    fn components(registry: &mut Registry) {
        oxel_combat::register(registry);
        registry
            .component::<Pos>("Pos")
            .component::<Marked>("Marked")
            .component_as::<Memory, MemorySave>(
                "Memory",
                |m| MemorySave(m.seen, m.last),
                |MemorySave(seen, last)| Ok(Memory { seen, last }),
            );
    }

    fn save(&self, _: &Sim, out: &mut GameState) -> Result<(), SaveError> {
        out.put("score", &self.score)?;
        out.put("damages", &self.damages)
    }

    fn load(sim: &mut Sim, _: &ChunkView<'_, ()>, state: &GameState) -> anyhow::Result<Self> {
        let _ = sim;
        Ok(Self {
            score: state.get("score")?,
            damages: state.get("damages")?,
        })
    }

    fn migrate(save: &mut SaveFile) -> Result<(), SaveError> {
        // Version 2 called the score "points".
        if save.version == 2 {
            save.rename_state("points", "score")?;
            save.version = 3;
            return Ok(());
        }
        Err(SaveError::NoMigration {
            game: save.game.clone(),
            found: save.version,
            supported: 3,
        })
    }
}

fn input(t: u64) -> InputFrame<Act> {
    let held = u64::from(t % 5 < 2);
    InputFrame::new(held, 0, [0, 0])
}

fn step(runner: &mut SimRunner<Bugs>) {
    let t = runner.sim.tick.0;
    runner.step(&input(t)).expect("tick");
}

const SAVE_AT: u64 = 120;
const END: u64 = 240;

/// The run's dumps from `SAVE_AT` to `END`, and its save at `SAVE_AT`.
fn straight() -> (Vec<String>, String) {
    let mut runner = SimRunner::<Bugs>::new(5).expect("start");
    for _ in 0..SAVE_AT {
        step(&mut runner);
    }
    let save = runner.save().expect("save");
    let mut dumps = vec![runner.dump().expect("dump")];
    for _ in SAVE_AT..END {
        step(&mut runner);
        dumps.push(runner.dump().expect("dump"));
    }
    (dumps, save)
}

#[test]
fn a_loaded_run_continues_exactly() {
    let (want, save) = straight();
    // The run must be one a key-order load would get wrong.
    let at_save = &want[0];
    let line = at_save
        .lines()
        .find(|l| l.contains("\"order\""))
        .expect("order line");
    let order: Vec<u64> = line
        .split(['[', ']'])
        .nth(1)
        .expect("a list")
        .split(", ")
        .map(|n| n.parse().expect("key"))
        .collect();
    let mut sorted = order.clone();
    sorted.sort_unstable();
    assert_ne!(
        order, sorted,
        "query order is key order: the test proves nothing"
    );
    assert!(
        at_save.contains("\"Marked\""),
        "nothing is marked at the save"
    );

    let mut runner = SimRunner::<Bugs>::load(&save).expect("load");
    let mut got = vec![runner.dump().expect("dump")];
    for _ in SAVE_AT..END {
        step(&mut runner);
        got.push(runner.dump().expect("dump"));
    }
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        assert!(
            g == w,
            "tick {}: the loaded run differs\n{g}\nvs\n{w}",
            SAVE_AT + i as u64
        );
    }
    // Saving the loaded run again writes the same file.
    let again = SimRunner::<Bugs>::load(&save)
        .expect("load")
        .save()
        .expect("save");
    assert_eq!(again, save);
    // The private field the dump leaves out is in the save.
    assert!(save.contains("\"Memory\""), "{save}");
    assert_eq!(at_save.contains("\"weather\""), cfg!(feature = "weather"));
}

#[cfg(feature = "weather")]
#[test]
fn weather_runs_once_per_tick_and_resumes_mid_transition() {
    use oxel_core::weather::{WeatherClimate, WeatherState};
    let mut a = SimRunner::<Bugs>::new(5).unwrap();
    let mut repeat = SimRunner::<Bugs>::new(5).unwrap();
    let mut other = SimRunner::<Bugs>::new(6).unwrap();
    let mut expected = WeatherState::new(&a.sim.rng);
    assert_eq!(a.curr().environment.weather, expected.conditions());
    for _ in 0..120 {
        expected.step(WeatherClimate::default());
        step(&mut a);
        step(&mut repeat);
        step(&mut other);
        assert_eq!(a.sim.weather.as_ref(), Some(&expected));
        assert_eq!(a.curr().environment.weather, expected.conditions());
        assert_eq!(a.dump().unwrap(), repeat.dump().unwrap());
    }
    assert_ne!(a.sim.weather, other.sim.weather);
    let before = a.sim.weather.as_ref().unwrap().conditions();
    let mut loaded = SimRunner::<Bugs>::load(&a.save().unwrap()).unwrap();
    assert_eq!(loaded.sim.weather, a.sim.weather);
    assert_eq!(loaded.curr().environment.weather, before);
    for _ in 0..7500 {
        step(&mut a);
        step(&mut loaded);
        assert_eq!(a.sim.weather, loaded.sim.weather);
        assert_eq!(
            a.curr().environment.weather,
            loaded.curr().environment.weather
        );
    }
    assert_ne!(before, a.curr().environment.weather);
    assert_eq!(a.dump().unwrap(), loaded.dump().unwrap());
}

#[test]
fn the_save_reads_as_text() {
    let (_, save) = straight();
    for want in [
        "Save(\n",
        "    format: 1,\n",
        "    game: \"bugs\",\n",
        "    version: 3,\n",
        "    tick: Tick(120),\n",
        "\"Health\"",
        "(\"score\", ",
    ] {
        assert!(save.contains(want), "no {want:?} in\n{save}");
    }
}

/// A save rewritten by `edit`.
fn edited(save: &str, from: &str, to: &str) -> String {
    assert!(save.contains(from), "{from:?} isn't in the save");
    save.replacen(from, to, 1)
}

fn load_err(text: &str) -> String {
    match SimRunner::<Bugs>::load(text) {
        Ok(_) => panic!("loaded"),
        Err(e) => format!("{e:#}"),
    }
}

#[test]
fn bad_saves_fail_naming_the_problem() {
    let (_, save) = straight();
    let cases = [
        (
            edited(&save, "game: \"bugs\"", "game: \"moths\""),
            "the save is for game \"moths\", not \"bugs\"",
        ),
        (
            edited(&save, "format: 1,", "format: 2,"),
            "the save format 2 is newer than 1",
        ),
        (
            edited(&save, "format: 1,", "format: 0,"),
            "the save format 0 is older than 1",
        ),
        (
            edited(&save, "version: 3,", "version: 4,"),
            "bugs save data version 4, newer than 3",
        ),
        (
            edited(&save, "version: 3,", "version: 1,"),
            "bugs has no migration to 3",
        ),
        (
            edited(&save, "\"Pos\"", "\"Place\""),
            "component \"Place\" isn't registered",
        ),
        (edited(&save, "Save(", "Sav("), "the save is malformed"),
    ];
    for (text, want) in cases {
        let err = load_err(&text);
        assert!(err.contains(want), "want {want:?}, got {err}");
    }
    // Cut anywhere, the file fails as truncated.
    for n in 1..=16 {
        let cut = save.len() * n / 17;
        let err = load_err(&save[..cut]);
        assert!(err.contains("the save is truncated"), "cut at {cut}: {err}");
    }
}

#[test]
fn older_game_data_migrates() {
    let (_, save) = straight();
    let old = edited(
        &edited(&save, "version: 3,", "version: 2,"),
        "(\"score\", ",
        "(\"points\", ",
    );
    let mut a = SimRunner::<Bugs>::load(&old).expect("migrates");
    let mut b = SimRunner::<Bugs>::load(&save).expect("loads");
    for _ in 0..20 {
        step(&mut a);
        step(&mut b);
    }
    assert_eq!(a.dump().expect("dump"), b.dump().expect("dump"));
}

/// A game that holds a component it doesn't register.
struct Leaky;

impl Game for Leaky {
    type Action = Act;
    type Chunk = ();
    const SAVES: Option<SaveKind> = Some(SaveKind {
        game: "leaky",
        version: 1,
    });
    fn chunk_source() -> Box<dyn ChunkSource<()>> {
        Box::new(NoChunks)
    }
    fn start_chunks() -> Vec<ChunkCoord> {
        Vec::new()
    }
    fn new(sim: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
        sim.spawn((Pos(0.0, 0.0),));
        sim.spawn((Pos(1.0, 0.0), Marked(1)));
        Ok(Self)
    }
    fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}
    fn tick(
        &mut self,
        _: &mut Sim,
        _: &ChunkView<'_, ()>,
        _: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    fn extract(&self, _: &Sim, _: &mut Snapshot) {}
    fn dump(&self, _: &Sim, _: &mut Dump) -> Result<(), DumpError> {
        Ok(())
    }
    fn components(registry: &mut Registry) {
        registry.component::<Pos>("Pos");
    }
}

#[test]
fn unregistered_components_fail_the_save() {
    let runner = SimRunner::<Leaky>::new(1).expect("start");
    let err = runner.save().expect_err("Marked isn't registered");
    assert_eq!(
        err.to_string(),
        "entity 2 has a component no registry entry names"
    );
}
