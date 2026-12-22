//! Doors and interiors in saves: a door saved halfway through
//! its swing loads with the same angle and state and swings on exactly as
//! the run that never stopped; interiors round-trip with it.

use oxel_core::Game;
use oxel_core::glam::DVec3;
use oxel_core::{
    Action, ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, GameState, InputFrame, NoChunks,
    Registry, SaveError, SaveKind, Sim, SimRunner, Snapshot,
};
use oxel_world::{
    Door, DoorState, Doorway, EnvironmentOverride, Hinge, IndoorFog, Indoors, InteriorSpace, door,
    interior,
};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
enum Act {
    Use,
}

impl Action for Act {
    const ALL: &'static [Self] = &[Act::Use];
    fn index(self) -> u32 {
        0
    }
}

/// A house with a front door that auto-closes, and someone walking in.
struct House {
    walker: DVec3,
}

const KIND: SaveKind = SaveKind {
    game: "house",
    version: 1,
};

fn front_door() -> Door {
    Door {
        auto_close: Some(20),
        ..Door::new(
            Hinge {
                pos: DVec3::new(2.4, 0.0, 5.2),
                yaw: 0.0,
                swing: 90.0,
            },
            DVec3::new(1.2, 2.1, 0.08),
        )
    }
}

fn room() -> InteriorSpace {
    InteriorSpace {
        name: "room".into(),
        min: DVec3::ZERO,
        max: DVec3::new(6.0, 3.0, 5.0),
        frame: None,
        doorways: vec![Doorway {
            door: None,
            center: DVec3::new(3.0, 0.0, 5.2),
            inward: DVec3::NEG_Z,
            half_width: 0.6,
            height: 2.1,
        }],
        blend: 1.0,
        environment: EnvironmentOverride {
            ambient: [0.1, 0.08, 0.05],
            fog: Some(IndoorFog {
                color: [0.02, 0.02, 0.01],
                start: 2.0,
                end: 20.0,
            }),
            exposure: 1.5,
        },
    }
}

impl Game for House {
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
        let (_, key) = sim.spawn((front_door(),));
        let mut interior = room();
        interior.doorways[0].door = Some(key);
        sim.spawn((interior,));
        Ok(Self {
            walker: DVec3::new(3.0, 0.0, 8.0),
        })
    }

    fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}

    fn tick(
        &mut self,
        sim: &mut Sim,
        _: &ChunkView<'_, ()>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        if input.pressed(Act::Use)
            && let Some(key) = door::nearest(sim, self.walker, 4.0)
            && let Some(e) = sim.entity(key)
        {
            sim.world.get::<&mut Door>(e)?.toggle();
        }
        let mut passable = false;
        for d in sim.world.query_mut::<&mut Door>() {
            d.step();
            passable |= d.passable();
        }
        // Walks in while the door is open, waits outside while it isn't.
        if passable || self.walker.z < 5.0 {
            self.walker.z -= 0.05;
        } else {
            self.walker.z = (self.walker.z - 0.05).max(5.6);
        }
        Ok(())
    }

    fn extract(&self, _: &Sim, _: &mut Snapshot) {}

    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("walker", &self.walker)?;
        out.resource("Indoors", &Indoors::at(sim, self.walker))?;
        out.component::<Door>(sim, "Door")?;
        out.component::<InteriorSpace>(sim, "InteriorSpace")
    }

    fn components(registry: &mut Registry) {
        door::register(registry);
        interior::register(registry);
    }

    fn save(&self, _: &Sim, out: &mut GameState) -> Result<(), SaveError> {
        out.put("walker", &self.walker)
    }

    fn load(_: &mut Sim, _: &ChunkView<'_, ()>, state: &GameState) -> anyhow::Result<Self> {
        Ok(Self {
            walker: state.get("walker")?,
        })
    }
}

fn the_door(runner: &SimRunner<House>) -> Door {
    let mut query = runner.sim.world.query::<&Door>();
    *query.iter().next().expect("a door")
}

fn step(runner: &mut SimRunner<House>) {
    // Use at tick 10 and again at 100, after it has closed by itself.
    let t = runner.sim.tick.0;
    let pressed = u64::from(t == 10 || t == 100);
    runner
        .step(&InputFrame::new(pressed, pressed, [0, 0]))
        .expect("tick");
}

#[test]
fn a_half_open_door_saves_and_loads_exactly() {
    let mut runner = SimRunner::<House>::new(0).expect("start");
    for _ in 0..25 {
        step(&mut runner);
    }
    let half = the_door(&runner);
    assert_eq!(half.state, DoorState::Opening);
    assert!(half.open > 0.3 && half.open < 0.7, "{}", half.open);

    let saved = runner.save().expect("save");
    assert!(
        saved.contains("Door") && saved.contains("InteriorSpace"),
        "{saved}"
    );
    let mut loaded = SimRunner::<House>::load(&saved).expect("load");
    assert_eq!(the_door(&loaded), half, "the exact angle and state");
    assert_eq!(the_door(&loaded).angle(), half.angle());
    assert_eq!(loaded.dump().expect("dump"), runner.dump().expect("dump"));

    // On through open, auto-close, the walker going in, and another Use.
    for _ in 0..150 {
        step(&mut runner);
        step(&mut loaded);
        assert_eq!(the_door(&loaded), the_door(&runner));
    }
    let dump = runner.dump().expect("dump");
    assert_eq!(loaded.dump().expect("dump"), dump);
    assert!(
        Indoors::at(&runner.sim, runner.game.walker).inside(),
        "{dump}"
    );
}
