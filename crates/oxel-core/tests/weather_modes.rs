//! Game-controlled weather through stepping and complete save files.
use oxel_core::weather::{WeatherKind, WeatherMode, WeatherState};
use oxel_core::{
    ChunkCoord, ChunkSource, ChunkView, Dump, DumpError, Game, GameState, InputFrame, NoChunks,
    SaveError, SaveKind, Sim, SimRunner, Snapshot,
};

struct WeatherGame<const ENABLED: bool> {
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

impl<const ENABLED: bool> Game for WeatherGame<ENABLED> {
    const WEATHER: bool = ENABLED;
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
    fn extract(&self, _: &Sim, out: &mut Snapshot) {
        // A game can author conditions without asking the runner to simulate them.
        out.environment.weather.rain = 0.25;
    }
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
        let mut a = SimRunner::<WeatherGame<true>>::new(42).unwrap();
        let mut expected = WeatherState::new(&a.sim.rng);
        for phase in 1..=save_at {
            let mode = WeatherGame::<true> { phase }.weather_mode(&a.sim);
            expected.step_mode(mode);
            a.step(&InputFrame::default()).unwrap();
            assert_eq!(a.sim.weather.as_ref(), Some(&expected));
            assert_eq!(a.curr().environment.weather, expected.conditions());
        }
        let save = a.save().unwrap();
        let mut b = SimRunner::<WeatherGame<true>>::load(&save).unwrap();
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

#[test]
fn a_game_can_leave_weather_out_even_when_another_consumer_enables_it() {
    let mut game = SimRunner::<WeatherGame<false>>::new(42).unwrap();
    for _ in 0..4 {
        assert!(game.sim.weather.is_none());
        assert_eq!(game.curr().environment.weather.rain, 0.25);
        game.step(&InputFrame::default()).unwrap();
    }
    let saved = game.save().unwrap();
    assert!(!saved.contains("weather:"));
    assert!(!game.dump().unwrap().contains("\"weather\":"));
    let loaded = SimRunner::<WeatherGame<false>>::load(&saved).unwrap();
    assert!(loaded.sim.weather.is_none());
    assert_eq!(loaded.curr().environment.weather.rain, 0.25);
    assert_eq!(loaded.save().unwrap(), saved);

    // A format-1 save with no weather field still seeds an opted-in process.
    let enabled = SimRunner::<WeatherGame<true>>::load(&saved).unwrap();
    let expected = WeatherState::new(&enabled.sim.rng);
    assert_eq!(enabled.sim.weather.as_ref(), Some(&expected));
    assert_eq!(enabled.curr().environment.weather, expected.conditions());

    let disabled = SimRunner::<WeatherGame<false>>::load(&enabled.save().unwrap()).unwrap();
    assert_eq!(disabled.save().unwrap(), saved);
    assert_eq!(disabled.curr().environment.weather.rain, 0.25);
}
