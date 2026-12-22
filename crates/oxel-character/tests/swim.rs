//! A scripted dive replays to identical dumps, and the dumps carry the
//! swimmer's mode and breath and the drowning damage, in order.

use oxel_character::{Gaits, Stride, Stroke, Swimmer, Swims, Walker, WaterMode};
use oxel_combat::{Damages, Health};
use oxel_core::glam::{DQuat, DVec2, DVec3};
use oxel_core::{
    Action, ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, EntityKey, Game, GameState,
    InputFrame, InputScript, NoChunks, Registry, SaveError, SaveKind, Sim, SimRunner, Snapshot,
};
use oxel_physics::{Capsule, Physics};
use oxel_water::{Area, Pool, Water, WaterBody};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Act {
    Forward,
    Dive,
    Ascend,
    Descend,
}

impl Action for Act {
    const ALL: &'static [Self] = &[Act::Forward, Act::Dive, Act::Ascend, Act::Descend];
    fn index(self) -> u32 {
        self as u32
    }
}

const BODY: Capsule = Capsule {
    radius: 0.3,
    height: 1.8,
};

/// Two seconds of breath, then 10 damage every half second.
fn swims() -> Swims {
    Swims {
        breath: 2.0,
        drown_every: 30,
        drown_damage: 10,
        ..Swims::default()
    }
}

struct Dip {
    physics: Physics,
    water: Water,
    damages: Damages,
}

const KIND: SaveKind = SaveKind {
    game: "dip",
    version: 1,
};

impl Dip {
    fn make_physics_and_water() -> (Physics, Water) {
        let mut physics = Physics::new();
        physics.add_box(
            DVec3::new(0.0, -10.5, 0.0),
            DQuat::IDENTITY,
            DVec3::new(50.0, 0.5, 50.0),
        );
        let water = Water {
            bodies: vec![WaterBody::Pool(Pool {
                surface: 0.0,
                area: Area::Rect {
                    min: DVec2::splat(-50.0),
                    max: DVec2::splat(50.0),
                },
            })],
        };
        (physics, water)
    }
}

impl Game for Dip {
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
    }

    fn new(sim: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
        let (physics, water) = Self::make_physics_and_water();
        let walker = Walker::new(BODY, DVec3::new(0.0, -swims().float, 0.0), 0.0, 0.0, 100.0);
        sim.spawn((Swimmer::new(walker, &swims()), Health::new(100)));
        Ok(Self {
            physics,
            water,
            damages: Damages::new(),
        })
    }

    fn save(&self, _: &Sim, out: &mut GameState) -> Result<(), SaveError> {
        out.put("damages", &self.damages)
    }

    fn load(
        _sim: &mut Sim,
        _: &ChunkView<'_, Self::Chunk>,
        state: &GameState,
    ) -> anyhow::Result<Self> {
        let damages = state.get::<Damages>("damages")?;
        let (physics, water) = Self::make_physics_and_water();
        Ok(Self {
            physics,
            water,
            damages,
        })
    }

    fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}

    fn tick(
        &mut self,
        sim: &mut Sim,
        _: &ChunkView<'_, ()>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        let stroke = Stroke {
            stride: Stride {
                forward: input.held(Act::Forward),
                ..Stride::default()
            },
            ascend: input.held(Act::Ascend),
            descend: input.held(Act::Descend),
            dive: input.pressed(Act::Dive),
        };
        let swims = swims();
        for (key, swimmer) in sim.world.query_mut::<(&EntityKey, &mut Swimmer)>() {
            swimmer.step(
                &mut self.physics,
                &self.water,
                &stroke,
                &Gaits::default(),
                &swims,
                0.1,
            );
            let amount = swimmer.take_drowning_damage();
            if amount > 0 {
                self.damages.push(*key, None, amount);
            }
        }
        self.damages.apply(sim);
        self.physics.step();
        Ok(())
    }

    fn extract(&self, _: &Sim, _: &mut Snapshot) {}

    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.component::<Swimmer>(sim, "Swimmer")?;
        self.damages.dump(sim, out)
    }
}

/// Dives at tick 5, holds descend to tick 160, then ascends.
const SCRIPT: &str = "InputScript(
    seed: 3,
    ticks: 420,
    segments: [
        (from: 5, to: 5, press: [Dive]),
        (from: 5, to: 159, hold: [Descend]),
        (from: 160, to: 419, hold: [Ascend]),
    ],
)";

/// Every tick's dump.
fn play(script: &str) -> Vec<String> {
    let script: InputScript<Act> = InputScript::parse(script).expect("script parses");
    let frames = script.compile().expect("compiles");
    let mut runner = SimRunner::<Dip>::new(script.seed).expect("dip builds");
    frames
        .iter()
        .map(|frame| {
            runner.step(frame).expect("dip ticks");
            runner.dump().expect("dip dumps")
        })
        .collect()
}

/// The text of a dump's `dealt` list, if it has events.
fn dealt(dump: &str) -> Option<&str> {
    let start = dump.find("dealt: [(")?;
    let end = dump[start..].find(")]")? + start;
    Some(&dump[start + 8..=end])
}

#[test]
fn a_scripted_dive_replays_identically_and_dumps_breath_and_drowning_in_order() {
    let a = play(SCRIPT);
    assert_eq!(a, play(SCRIPT), "two runs differ");
    assert!(a[3].contains("mode: Swimming"), "{}", a[3]);
    assert!(a[10].contains("mode: Diving"), "{}", a[10]);
    assert!(a[30].contains("head_under: true"), "{}", a[30]);
    // Breath drains while under: it shows in the dump falling.
    let breath = |d: &str| -> f64 {
        let start = d.find("breath: ").expect("breath dumped") + 8;
        let end = d[start..].find(',').expect("a field after it") + start;
        d[start..end].parse().expect("a number")
    };
    assert!(breath(&a[60]) < breath(&a[30]) && breath(&a[30]) < 2.0);
    // Damage events: one at a time, 30 ticks apart, health falling by 10.
    let events: Vec<(usize, &str)> = a
        .iter()
        .enumerate()
        .filter_map(|(i, d)| Some((i + 1, dealt(d)?)))
        .collect();
    assert!(events.len() >= 3, "{events:?}");
    for (n, (tick, text)) in events.iter().enumerate() {
        let left = 90 - 10 * n;
        let want = format!("(target: (1), source: None, seq: 0, taken: 10, left: {left})");
        assert_eq!(*text, want, "tick {tick}");
        if n > 0 {
            assert_eq!(tick - events[n - 1].0, 30, "{events:?}");
        }
    }
    // The first comes 30 ticks after the breath ran out: the dive starts on
    // tick 6, the eyes go under a few ticks later, and 2 s is 120 ticks.
    let first = events[0].0;
    assert!((156..=170).contains(&first), "{first}");
    // Ascending ends it: back at the surface the breath refills to full.
    let last = a.last().expect("420 dumps");
    assert!(last.contains("mode: Swimming"), "{last}");
    assert!(last.contains("breath: 2.0,"), "{last}");
    assert!(last.contains("head_under: false"), "{last}");
    let left = 100 - 10 * u32::try_from(events.len()).expect("few events");
    assert!(
        last.contains(&format!("\"Health\": (current: {left}, max: 100)")),
        "{last}"
    );
    assert!(events.last().expect("events").0 < 400);
}

#[test]
fn staying_at_the_surface_never_drowns() {
    let quiet = "InputScript(seed: 3, ticks: 420, segments: [(from: 0, to: 419, hold: [Forward])])";
    let dumps = play(quiet);
    assert!(dumps.iter().all(|d| dealt(d).is_none()));
    let last = dumps.last().expect("420 dumps");
    assert!(
        last.contains("\"Health\": (current: 100, max: 100)"),
        "{last}"
    );
    assert_ne!(Some(last), play(SCRIPT).last());
}

#[test]
fn swimmer_in_each_water_mode_round_trips_through_ron() {
    let walker = Walker::new(BODY, DVec3::new(1.0, 2.0, 3.0), 0.5, -0.2, 85.0);
    for mode in [
        WaterMode::Walking,
        WaterMode::Wading,
        WaterMode::Swimming,
        WaterMode::Diving,
    ] {
        let swimmer = Swimmer {
            walker,
            mode,
            velocity: DVec3::new(1.2, -0.5, 3.4),
            speed: 3.64,
            breath: 12.5,
            head_under: true,
            drowning: 15,
            owed: 20,
        };
        let mut state = GameState::default();
        state.put("swimmer", &swimmer).expect("serializes to RON");
        let back: Swimmer = state.get("swimmer").expect("deserializes from RON");
        assert_eq!(back.mode, mode);
        assert_eq!(back.velocity, swimmer.velocity);
        assert_eq!(back.speed, swimmer.speed);
        assert_eq!(back.breath, swimmer.breath);
        assert_eq!(back.head_under, swimmer.head_under);
        assert_eq!(back.drowning, swimmer.drowning);
        assert_eq!(back.owed, swimmer.owed);
        assert_eq!(swimmer, back);
    }
}

#[test]
fn mid_swim_saves_continue_identically() {
    let script: InputScript<Act> = InputScript::parse(SCRIPT).expect("script parses");
    let frames = script.compile().expect("compiles");

    let straight_dumps = play(SCRIPT);

    // Save at the surface (Swimming) and under water (Diving, with breath below full).
    for save_tick in [4, 60] {
        let mut runner = SimRunner::<Dip>::new(script.seed).expect("dip builds");
        for frame in &frames[..save_tick] {
            runner.step(frame).expect("step");
        }
        let straight_dump = &straight_dumps[save_tick - 1];
        if save_tick == 4 {
            assert!(
                straight_dump.contains("mode: Swimming"),
                "expected Swimming at tick {save_tick}, got:\n{straight_dump}"
            );
        } else if save_tick == 60 {
            assert!(
                straight_dump.contains("mode: Diving"),
                "expected Diving at tick {save_tick}, got:\n{straight_dump}"
            );
            assert!(
                straight_dump.contains("head_under: true"),
                "expected head_under at tick {save_tick}, got:\n{straight_dump}"
            );
            let start = straight_dump.find("breath: ").expect("breath dumped") + 8;
            let end = straight_dump[start..]
                .find(',')
                .expect("comma after breath")
                + start;
            let breath: f64 = straight_dump[start..end].parse().expect("breath float");
            assert!(
                breath < 2.0,
                "expected breath below full (2.0) at tick {save_tick}, got {breath}"
            );
        }

        let saved = runner.save().expect("save");

        let mut loaded = SimRunner::<Dip>::load(&saved).expect("load");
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
