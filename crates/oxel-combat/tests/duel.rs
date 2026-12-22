//! A scripted fight replays to identical dumps, and the dumps carry health,
//! swings and each tick's damage events.

use oxel_character::Character;
use oxel_combat::{Damages, Health};
use oxel_combat::{Swing, SwingArc, SwingTiming};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::hecs::Entity;
use oxel_core::{
    Action, ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, EntityKey, Game, GameState,
    InputFrame, InputScript, NoChunks, Registry, SaveError, SaveKind, Sim, SimRunner, Snapshot,
};
use oxel_physics::{Capsule, Physics};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Act {
    Attack,
    Forward,
}

impl Action for Act {
    const ALL: &'static [Self] = &[Act::Attack, Act::Forward];
    fn index(self) -> u32 {
        self as u32
    }
}

const BODY: Capsule = Capsule {
    radius: 0.3,
    height: 1.8,
};

/// The one who swings.
#[derive(Serialize, Deserialize)]
struct Fighter;

/// Two damage a hit; a swing as in the melee unit tests.
const DAMAGE: u32 = 2;

fn swing() -> Swing {
    Swing::new(
        SwingTiming {
            startup: 3,
            active: 4,
            recovery: 5,
        },
        SwingArc {
            pivot: DVec3::new(0.0, 1.3, 0.0),
            start: DVec3::new(1.0, 0.0, -1.0),
            end: DVec3::new(-1.0, 0.0, -1.0),
            reach: 1.5,
            radius: 0.05,
        },
    )
}

struct Duel {
    physics: Physics,
    damages: Damages,
}

const KIND: SaveKind = SaveKind {
    game: "duel",
    version: 1,
};

impl Duel {
    fn add_colliders(physics: &mut Physics) {
        physics.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        // A wall 2.4 m ahead, with the third target beyond it, out of reach.
        physics.add_box(
            DVec3::new(0.0, 1.5, -2.5),
            DQuat::IDENTITY,
            DVec3::new(3.0, 1.5, 0.1),
        );
    }
}

impl Game for Duel {
    type Action = Act;
    type Chunk = ();

    const SAVES: Option<SaveKind> = Some(KIND);

    fn chunk_source() -> Box<dyn ChunkSource<()>> {
        Box::new(NoChunks)
    }

    fn start_chunks() -> Vec<ChunkCoord> {
        Vec::new()
    }

    fn components(registry: &mut Registry) {
        oxel_character::register(registry);
        oxel_combat::register(registry);
        registry.component::<Fighter>("Fighter");
    }

    fn new(sim: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
        let mut physics = Physics::new();
        Self::add_colliders(&mut physics);
        sim.spawn((Fighter, Character::new(BODY, DVec3::ZERO), Health::new(10)));
        for (x, z, max) in [(0.0, -1.2, 3), (0.8, -0.8, 5), (0.0, -2.9, 4)] {
            sim.spawn((
                Character::new(BODY, DVec3::new(x, 0.0, z)),
                Health::new(max),
            ));
        }
        Ok(Self {
            physics,
            damages: Damages::new(),
        })
    }

    fn save(&self, _: &Sim, out: &mut GameState) -> Result<(), SaveError> {
        out.put("damages", &self.damages)
    }

    fn load(
        sim: &mut Sim,
        _: &ChunkView<'_, Self::Chunk>,
        state: &GameState,
    ) -> anyhow::Result<Self> {
        let damages = state.get::<Damages>("damages")?;
        let mut physics = Physics::new();
        Self::add_colliders(&mut physics);
        for (key, body, health) in sim
            .world
            .query::<(&EntityKey, &Character, &Health)>()
            .iter()
        {
            if health.alive() {
                body.place_hit_capsule(&mut physics, *key);
            }
        }
        Ok(Self { physics, damages })
    }

    fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}

    fn tick(
        &mut self,
        sim: &mut Sim,
        _: &ChunkView<'_, ()>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        // Move, then place every living body's hit capsule; the dead lose theirs.
        for (key, body, health, fighter) in
            sim.world
                .query_mut::<(&EntityKey, &mut Character, &Health, Option<&Fighter>)>()
        {
            let walk = if fighter.is_some() && input.held(Act::Forward) {
                DVec3::new(0.0, 0.0, -0.02)
            } else {
                DVec3::ZERO
            };
            body.step(&mut self.physics, walk);
            if health.alive() {
                body.place_hit_capsule(&mut self.physics, *key);
            } else {
                self.physics.remove_hit_capsule(*key);
            }
        }
        // Start a swing on a press, unless one is under way.
        if input.pressed(Act::Attack) {
            let idle: Vec<Entity> = sim
                .world
                .query::<(Entity, &Fighter)>()
                .without::<&Swing>()
                .iter()
                .map(|(e, _)| e)
                .collect();
            for e in idle {
                sim.world.insert_one(e, swing())?;
            }
        }
        let mut finished = Vec::new();
        for (e, key, body, swing) in sim
            .world
            .query_mut::<(Entity, &EntityKey, &Character, &mut Swing)>()
        {
            for hit in swing.step(&mut self.physics, *key, body.feet, 0.0) {
                self.damages.push(hit.target, Some(*key), DAMAGE);
            }
            if swing.finished() {
                finished.push(e);
            }
        }
        for e in finished {
            sim.world.remove_one::<Swing>(e)?;
        }
        self.damages.apply(sim);
        self.physics.step();
        Ok(())
    }

    fn extract(&self, _: &Sim, _: &mut Snapshot) {}

    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.component::<Character>(sim, "Body")?;
        out.component::<Swing>(sim, "Swing")?;
        self.damages.dump(sim, out)
    }
}

const SCRIPT: &str = "InputScript(
    seed: 7,
    ticks: 60,
    segments: [
        (from: 5, to: 5, press: [Attack]),
        (from: 8, to: 8, press: [Attack]),
        (from: 30, to: 30, press: [Attack]),
        (from: 44, to: 59, hold: [Forward]),
    ],
)";

/// Every tick's dump.
fn play() -> Vec<String> {
    let script: InputScript<Act> = InputScript::parse(SCRIPT).expect("script parses");
    let frames = script.compile().expect("compiles");
    let mut runner = SimRunner::<Duel>::new(script.seed).expect("duel builds");
    frames
        .iter()
        .map(|frame| {
            runner.step(frame).expect("duel ticks");
            runner.dump().expect("duel dumps")
        })
        .collect()
}

#[test]
fn a_scripted_fight_replays_identically_and_dumps_its_damage() {
    let a = play();
    assert_eq!(a, play(), "two runs differ");
    // Find the ticks with damage events: the first swing hits on its active
    // ticks (6 to 9 after the press on tick 5), the press on tick 8 is ignored
    // while it runs, and the second swing (pressed on tick 30) kills the first
    // target. The target behind the wall is never hit.
    let dealt: Vec<(usize, &str)> = a
        .iter()
        .enumerate()
        .filter_map(|(i, d)| {
            let start = d.find("dealt: [(")?;
            let end = d[start..].find("])")? + start;
            Some((i + 1, &d[start + 8..end]))
        })
        .collect();
    let ticks: Vec<usize> = dealt.iter().map(|(t, _)| *t).collect();
    assert_eq!(ticks.len(), 4, "{dealt:?}");
    assert!(
        ticks.iter().take(2).all(|t| (9..=12).contains(t)),
        "{dealt:?}"
    );
    assert!(
        ticks.iter().skip(2).all(|t| (34..=37).contains(t)),
        "{dealt:?}"
    );
    for (_, text) in &dealt {
        assert!(text.contains("source: Some((1))"), "{text}");
        assert!(
            !text.contains("target: (4)"),
            "hit through the wall: {text}"
        );
    }
    let last = a.last().expect("60 dumps");
    for want in [
        "\"Health\": (current: 10, max: 10)",
        "\"Health\": (current: 0, max: 3)",
        "\"Health\": (current: 1, max: 5)",
        "\"Health\": (current: 4, max: 4)",
    ] {
        assert!(last.contains(want), "missing {want} in\n{last}");
    }
    let deaths: Vec<_> = a
        .iter()
        .filter(|d| d.contains("died: [(target: (2), source: Some((1)))]"))
        .collect();
    assert_eq!(deaths.len(), 1, "one death event, on one tick");
    // The swing shows in the dump while it runs.
    assert!(a[6].contains("\"Swing\": (timing: (startup: 3, active: 4, recovery: 5)"));
    assert!(!last.contains("\"Swing\""));
}

#[test]
fn mid_fight_saves_continue_identically() {
    let script: InputScript<Act> = InputScript::parse(SCRIPT).expect("script parses");
    let frames = script.compile().expect("compiles");

    let straight_dumps = play();

    for save_tick in [8, 32, 50] {
        let mut runner = SimRunner::<Duel>::new(script.seed).expect("duel builds");
        for frame in &frames[..save_tick] {
            runner.step(frame).expect("step");
        }
        let saved = runner.save().expect("save");

        let mut loaded = SimRunner::<Duel>::load(&saved).expect("load");
        assert_eq!(
            loaded.dump().expect("dump"),
            straight_dumps[save_tick - 1],
            "dump at save tick {save_tick} does not match"
        );

        for (i, frame) in frames[save_tick..].iter().enumerate() {
            loaded.step(frame).expect("step");
            let tick = save_tick + i;
            assert_eq!(
                loaded.dump().expect("dump"),
                straight_dumps[tick],
                "dump mismatch after loading from tick {save_tick} at tick {}",
                tick + 1
            );
        }
    }
}

#[test]
fn the_dumps_depend_on_the_input() {
    let quiet = "InputScript(seed: 7, ticks: 60, segments: [])";
    let script: InputScript<Act> = InputScript::parse(quiet).expect("parses");
    let frames = script.compile().expect("compiles");
    let mut runner = SimRunner::<Duel>::new(script.seed).expect("duel builds");
    for frame in &frames {
        runner.step(frame).expect("ticks");
    }
    let dump = runner.dump().expect("dumps");
    assert!(dump.contains("\"Health\": (current: 3, max: 3)"), "{dump}");
    assert_ne!(Some(&dump), play().last());
}
