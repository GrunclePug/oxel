//! Game-controlled weather through stepping and complete save files.
use oxel_core::weather::{WeatherKind, WeatherMode, WeatherState};
use oxel_core::{
    ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, Game, GameState, InputFrame, NoChunks,
    SaveError, SaveKind, Sim, SimRunner, Snapshot,
};

struct WeatherGame {
    phase: u32,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
enum Act {}
impl oxel_core::Action for Act {
    const ALL: &'static [Self] = &[];
    fn index(self) -> u32 {
        match self {}
    }
}

impl Game for WeatherGame {
    type Action = Act;
    type Chunk = ();
    const SAVES: Option<SaveKind> = Some(SaveKind {
        game: "weather",
        version: 1,
    });
    fn chunk_source() -> Box<dyn ChunkSource<()>> {
        Box::new(NoChunks)
    }
    fn start_chunks() -> Vec<ChunkCoord> {
        Vec::new()
    }
    fn new(_: &mut Sim, _: &ChunkView<'_, ()>) -> anyhow::Result<Self> {
        Ok(Self { phase: 0 })
    }
    fn required_chunks(&self, _: &Sim, _: &mut Vec<ChunkCoord>) {}
    fn tick(
        &mut self,
        _: &mut Sim,
        _: &ChunkView<'_, ()>,
        _: &InputFrame<Self::Action>,
    ) -> anyhow::Result<()> {
        self.phase += 1;
        Ok(())
    }
    fn weather_mode(&self, _: &Sim) -> WeatherMode {
        match self.phase {
            301..=700 => WeatherMode::Hold(WeatherKind::Rain),
            701..=1100 => WeatherMode::Off,
            _ => WeatherMode::default(),
        }
    }
    fn extract(&self, _: &Sim, _: &mut Snapshot) {}
    fn dump(&self, _: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("phase", &self.phase)
    }
    fn save(&self, _: &Sim, out: &mut GameState) -> Result<(), SaveError> {
        out.put("phase", &self.phase)
    }
    fn load(_: &mut Sim, _: &ChunkView<'_, ()>, state: &GameState) -> anyhow::Result<Self> {
        Ok(Self {
            phase: state.get("phase")?,
        })
    }
}

#[test]
fn weather_game_modes_save_and_continue_exactly() {
    for save_at in [420, 650, 820, 1050] {
        let mut a = SimRunner::<WeatherGame>::new(42).unwrap();
        let mut expected = WeatherState::new(&a.sim.rng);
        for phase in 1..=save_at {
            let mode = WeatherGame { phase }.weather_mode(&a.sim);
            expected.step_mode(mode);
            a.step(&InputFrame::default()).unwrap();
            assert_eq!(a.sim.weather, expected);
            assert_eq!(a.curr().environment.weather, expected.conditions());
        }
        let save = a.save().unwrap();
        let mut b = SimRunner::<WeatherGame>::load(&save).unwrap();
        assert_eq!(b.save().unwrap(), save);
        for _ in save_at..1500 {
            assert_eq!(a.dump().unwrap(), b.dump().unwrap());
            assert_eq!(a.curr().environment.weather, b.curr().environment.weather);
            a.step(&InputFrame::default()).unwrap();
            b.step(&InputFrame::default()).unwrap();
        }
        assert_eq!(a.dump().unwrap(), b.dump().unwrap());
    }
}
