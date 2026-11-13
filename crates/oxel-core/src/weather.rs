//! Seeded weather, advanced once per fixed simulation tick.
//!
//! The game supplies local climate without coupling the core to terrain.
//! Serialize the whole state, including its independent RNG and countdown,
//! to resume the same sequence after loading.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::{Dump, DumpError, Rng, TICK_HZ};

// ASCII "weather", a frozen numeric stream name for Rng::fork.
const WEATHER_STREAM: u64 = 0x0077_6561_7468_6572;
const TRANSITION_TICKS: u32 = 5 * TICK_HZ;

/// The prevailing weather regime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeatherKind {
    /// Little cloud and no precipitation.
    #[default]
    Clear,
    /// A continuous cloud layer.
    Overcast,
    /// Liquid precipitation.
    Rain,
    /// Heavy rain and strong wind.
    Thunderstorm,
    /// Dense near-ground fog.
    Fog,
    /// Frozen precipitation in cold regions.
    Snow,
    /// Volcanic airborne ash.
    Ash,
}

/// Local biome influences supplied by the game at each tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherClimate {
    /// Cold enough for precipitation to fall as snow.
    pub cold: bool,
    /// Wetland or humid forest: favours rain and fog.
    pub humid: bool,
    /// Close enough to volcanic terrain for ash fall.
    pub volcanic: bool,
}

/// Game control of the weather process, evaluated each fixed tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WeatherMode {
    /// Run the seeded process with this local climate.
    Dynamic(WeatherClimate),
    /// Keep the running regime target (including wind), or ease to another
    /// regime's fixed conditions, without drawing new random values.
    Hold(WeatherKind),
    /// Ease to neutral sky, lighting, fog and surface conditions.
    Off,
}

impl Default for WeatherMode {
    fn default() -> Self {
        Self::Dynamic(WeatherClimate::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Control {
    Hold(WeatherKind),
    Off,
}

/// Copyable simulation-to-render weather parameters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherConditions {
    /// Current regime; intensities approach it over five seconds.
    pub kind: WeatherKind,
    /// Rain strength in the inclusive range zero to one.
    pub rain: f64,
    /// Snow strength in the inclusive range zero to one.
    pub snow: f64,
    /// Ash strength in the inclusive range zero to one.
    pub ash: f64,
    /// Cloud coverage in the inclusive range zero to one.
    pub cloud: f64,
    /// Multiplier for the scene's height-fog density, at least one.
    pub fog_density: f64,
    /// Horizontal wind in metres per second; Y is always zero.
    pub wind: DVec3,
}

impl Default for WeatherConditions {
    fn default() -> Self {
        Self::for_kind(WeatherKind::Clear)
    }
}

impl WeatherConditions {
    /// Conditions with no weather contribution to rendering.
    pub fn neutral() -> Self {
        Self {
            cloud: 0.0,
            ..Self::default()
        }
    }

    fn for_kind(kind: WeatherKind) -> Self {
        let (rain, snow, ash, cloud, fog_density) = match kind {
            WeatherKind::Clear => (0.0, 0.0, 0.0, 0.1, 1.0),
            WeatherKind::Overcast => (0.0, 0.0, 0.0, 0.9, 1.5),
            WeatherKind::Rain => (0.65, 0.0, 0.0, 1.0, 2.5),
            WeatherKind::Thunderstorm => (1.0, 0.0, 0.0, 1.0, 3.5),
            WeatherKind::Fog => (0.0, 0.0, 0.0, 0.65, 10.0),
            WeatherKind::Snow => (0.0, 0.8, 0.0, 0.9, 3.0),
            WeatherKind::Ash => (0.0, 0.0, 0.7, 0.8, 4.0),
        };
        Self {
            kind,
            rain,
            snow,
            ash,
            cloud,
            fog_density,
            wind: DVec3::ZERO,
        }
    }

    fn blend(from: Self, to: Self, t: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self {
            kind: to.kind,
            rain: mix(from.rain, to.rain),
            snow: mix(from.snow, to.snow),
            ash: mix(from.ash, to.ash),
            cloud: mix(from.cloud, to.cloud),
            fog_density: mix(from.fog_density, to.fog_density),
            wind: from.wind + (to.wind - from.wind) * t,
        }
    }
}

/// A persistent Markov weather process with an isolated random stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherState {
    conditions: WeatherConditions,
    from: WeatherConditions,
    target: WeatherConditions,
    rng: Rng,
    remaining: u32,
    blend_tick: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    control: Option<Control>,
}

impl WeatherState {
    /// Starts clear, deriving the weather stream without advancing `root`.
    pub fn new(root: &Rng) -> Self {
        let conditions = WeatherConditions::default();
        Self {
            conditions,
            from: conditions,
            target: conditions,
            rng: root.fork(WEATHER_STREAM),
            remaining: 0,
            blend_tick: 0,
            control: None,
        }
    }

    /// Conditions at the last completed weather tick.
    pub fn conditions(&self) -> WeatherConditions {
        self.conditions
    }

    /// Advances game-controlled weather, preserving transitions and the RNG in saves.
    pub fn step_mode(&mut self, mode: WeatherMode) {
        let control = match mode {
            WeatherMode::Dynamic(climate) => {
                if self.control.take().is_some() {
                    self.remaining = 0;
                }
                self.step(climate);
                return;
            }
            WeatherMode::Hold(kind) => Control::Hold(kind),
            WeatherMode::Off => Control::Off,
        };
        if self.control != Some(control) {
            let keep_target = self.control != Some(Control::Off)
                && matches!(control, Control::Hold(kind) if kind == self.target.kind);
            self.control = Some(control);
            // Continue any transition already in progress toward a held regime.
            if !keep_target {
                self.from = self.conditions;
                self.target = match control {
                    Control::Hold(kind) => WeatherConditions::for_kind(kind),
                    Control::Off => WeatherConditions::neutral(),
                };
                self.blend_tick = 0;
            }
        }
        self.blend_tick = (self.blend_tick + 1).min(TRANSITION_TICKS);
        self.conditions = WeatherConditions::blend(
            self.from,
            self.target,
            f64::from(self.blend_tick) / f64::from(TRANSITION_TICKS),
        );
    }

    /// Advances exactly one 60 Hz tick, choosing a regime every 30–120 seconds.
    /// Climate gates snow and ash at regime selection; existing precipitation
    /// fades out over the normal transition when leaving a region.
    pub fn step(&mut self, climate: WeatherClimate) {
        if self.remaining == 0 {
            self.from = self.conditions;
            self.target = WeatherConditions::for_kind(self.choose(climate));
            let speed = if self.target.kind == WeatherKind::Thunderstorm {
                12.0
            } else {
                4.0
            };
            self.target.wind = DVec3::new(
                self.rng.range_f64(-speed, speed),
                0.0,
                self.rng.range_f64(-speed, speed),
            );
            self.remaining = (30 + self.rng.below(91)) * TICK_HZ;
            self.blend_tick = 0;
        }
        self.remaining -= 1;
        self.blend_tick = (self.blend_tick + 1).min(TRANSITION_TICKS);
        let t = f64::from(self.blend_tick) / f64::from(TRANSITION_TICKS);
        self.conditions = WeatherConditions::blend(self.from, self.target, t);
    }

    fn choose(&mut self, climate: WeatherClimate) -> WeatherKind {
        use WeatherKind::*;
        let precipitation = if climate.cold { Snow } else { Rain };
        let wet = if climate.humid { 3 } else { 1 };
        let choices = [
            (Clear, 30),
            (Overcast, 25),
            (precipitation, 15 * wet),
            (Thunderstorm, if climate.cold { 0 } else { 5 * wet }),
            (Fog, 10 * wet),
            (Ash, if climate.volcanic { 40 } else { 0 }),
        ];
        // Persistence makes this a Markov chain rather than independent draws.
        let weight = |kind, base| {
            if kind == self.target.kind {
                base * 2
            } else {
                base
            }
        };
        let total = choices.iter().map(|&(k, w)| weight(k, w)).sum();
        let mut draw = self.rng.below(total);
        for (kind, base) in choices {
            let w = weight(kind, base);
            if draw < w {
                return kind;
            }
            draw -= w;
        }
        unreachable!("positive weather weights partition the bounded draw")
    }

    /// Adds the complete process state as the resource `weather`.
    ///
    /// # Errors
    /// Returns a dump serialization error if the state cannot be encoded.
    pub fn dump(&self, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("weather", self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sim;

    fn storm() -> WeatherState {
        let mut state = WeatherState::new(&Rng::new(42));
        for _ in 0..100_000 {
            state.step(WeatherClimate::default());
            if state.target.kind == WeatherKind::Thunderstorm
                && state.blend_tick == TRANSITION_TICKS
            {
                assert_ne!(state.conditions.wind, DVec3::ZERO);
                return state;
            }
        }
        panic!("seed must reach a settled storm");
    }

    #[test]
    fn weather_hold_running_storm_keeps_conditions_for_ten_minutes() {
        let mut state = storm();
        let conditions = state.conditions;
        assert_eq!(
            conditions.wind,
            DVec3::new(3.9827677179984224, 0.0, -3.396738547012365)
        );
        let rng = state.rng.clone();
        for _ in 0..36_000 {
            state.step_mode(WeatherMode::Hold(WeatherKind::Thunderstorm));
            assert_eq!(state.conditions, conditions);
        }
        assert_eq!(state.rng, rng);
    }

    #[test]
    fn weather_hold_during_transition_keeps_original_target_and_progress() {
        let mut dynamic = WeatherState::new(&Rng::new(42));
        dynamic.step(WeatherClimate::default());
        let mut held = dynamic.clone();
        let kind = dynamic.target.kind;
        for _ in 1..TRANSITION_TICKS {
            dynamic.step(WeatherClimate::default());
            held.step_mode(WeatherMode::Hold(kind));
            assert_eq!(dynamic.conditions, held.conditions);
            assert_eq!(dynamic.target, held.target);
            assert_eq!(dynamic.blend_tick, held.blend_tick);
        }
    }

    #[test]
    fn weather_hold_of_the_kind_being_left_eases_back_from_where_it_is() {
        let mut state = WeatherState::new(&Rng::new(42));
        for _ in 0..100_000 {
            state.step(WeatherClimate::default());
            if state.blend_tick == TRANSITION_TICKS / 2 && state.from.kind != state.target.kind {
                break;
            }
        }
        assert_eq!(
            state.blend_tick,
            TRANSITION_TICKS / 2,
            "seed must reach a mid-transition"
        );
        let leaving = state.from.kind;
        let from = state.conditions;
        let rng = state.rng.clone();
        for tick in 1..=TRANSITION_TICKS {
            state.step_mode(WeatherMode::Hold(leaving));
            assert_eq!(
                state.conditions,
                WeatherConditions::blend(
                    from,
                    WeatherConditions::for_kind(leaving),
                    f64::from(tick) / f64::from(TRANSITION_TICKS)
                )
            );
        }
        assert_eq!(state.conditions.kind, leaving);
        assert_eq!(state.rng, rng);
    }

    #[test]
    fn weather_hold_clear_after_off_eases_to_clear_not_neutral() {
        let mut state = storm();
        for _ in 0..TRANSITION_TICKS {
            state.step_mode(WeatherMode::Off);
        }
        assert_eq!(state.conditions, WeatherConditions::neutral());
        for _ in 0..TRANSITION_TICKS {
            state.step_mode(WeatherMode::Hold(WeatherKind::Clear));
        }
        let clear = WeatherConditions::for_kind(WeatherKind::Clear);
        assert_eq!(state.conditions, clear);
        assert_eq!(state.conditions.cloud, 0.1);
    }

    #[test]
    fn weather_mid_regime_switches_ease_and_replay() {
        for sequence in [
            [WeatherMode::Off, WeatherMode::Hold(WeatherKind::Snow)],
            [
                WeatherMode::Hold(WeatherKind::Rain),
                WeatherMode::Hold(WeatherKind::Fog),
            ],
        ] {
            let mut a = storm();
            let mut b = storm();
            let dump = |state: &WeatherState| {
                let mut dump = Dump::new(&Sim::new(42));
                state.dump(&mut dump).unwrap();
                dump.finish()
            };
            for mode in sequence {
                let from = a.conditions;
                let target = match mode {
                    WeatherMode::Off => WeatherConditions::neutral(),
                    WeatherMode::Hold(kind) => WeatherConditions::for_kind(kind),
                    _ => unreachable!(),
                };
                let rng = a.rng.clone();
                for tick in 1..=TRANSITION_TICKS {
                    a.step_mode(mode);
                    b.step_mode(mode);
                    // The normal transition is linear over exactly 300 ticks.
                    assert_eq!(
                        a.conditions,
                        WeatherConditions::blend(
                            from,
                            target,
                            f64::from(tick) / f64::from(TRANSITION_TICKS)
                        )
                    );
                    assert_eq!(dump(&a), dump(&b));
                }
                assert_eq!(a.rng, rng);
            }
        }
    }

    #[test]
    fn controlled_modes_hold_resume_and_serialize_exactly() {
        for mode in [
            WeatherMode::Off,
            WeatherMode::Hold(WeatherKind::Clear),
            WeatherMode::Hold(WeatherKind::Overcast),
            WeatherMode::Hold(WeatherKind::Rain),
            WeatherMode::Hold(WeatherKind::Thunderstorm),
            WeatherMode::Hold(WeatherKind::Fog),
            WeatherMode::Hold(WeatherKind::Snow),
            WeatherMode::Hold(WeatherKind::Ash),
        ] {
            let mut a = WeatherState::new(&Rng::new(42));
            let mut b = a.clone();
            let rng = a.rng.clone();
            for tick in 0..36_000 {
                a.step_mode(mode);
                b.step_mode(mode);
                assert_eq!(a, b);
                if tick == 120 {
                    b = ron::from_str(&ron::to_string(&a).unwrap()).unwrap();
                }
                if tick >= TRANSITION_TICKS {
                    assert_eq!(
                        a.conditions,
                        match mode {
                            WeatherMode::Off => WeatherConditions::neutral(),
                            WeatherMode::Hold(kind) => WeatherConditions::for_kind(kind),
                            _ => unreachable!(),
                        }
                    );
                }
            }
            assert_eq!(a.rng, rng);
            b = ron::from_str(&ron::to_string(&a).unwrap()).unwrap();
            let from = a.conditions;
            for tick in 1..=TRANSITION_TICKS {
                a.step_mode(WeatherMode::default());
                b.step_mode(WeatherMode::default());
                assert_eq!(a, b);
                assert_eq!(
                    a.conditions,
                    WeatherConditions::blend(
                        from,
                        a.target,
                        f64::from(tick) / f64::from(TRANSITION_TICKS)
                    )
                );
            }
            let dump = |state: &WeatherState| {
                let mut dump = Dump::new(&Sim::new(42));
                state.dump(&mut dump).unwrap();
                dump.finish()
            };
            assert_eq!(dump(&a), dump(&b));
        }
    }

    #[test]
    fn default_mode_preserves_original_process_and_dump_schema() {
        let mut old = WeatherState::new(&Rng::new(7));
        let mut current = old.clone();
        for _ in 0..36_000 {
            old.step(WeatherClimate::default());
            current.step_mode(WeatherMode::default());
            assert_eq!(old, current);
        }
        assert!(!ron::to_string(&current).unwrap().contains("control"));
    }

    #[test]
    fn root_draws_do_not_change_weather_and_save_resumes_it() {
        let mut root = Rng::new(42);
        let mut a = WeatherState::new(&root);
        for _ in 0..100 {
            root.next_u32();
        }
        let mut b = WeatherState::new(&root);
        let climate = WeatherClimate {
            humid: true,
            ..Default::default()
        };
        for _ in 0..9000 {
            a.step(climate);
            b.step(climate);
        }
        assert_eq!(a, b);
        let text = ron::to_string(&a).unwrap();
        let mut restored: WeatherState = ron::from_str(&text).unwrap();
        for _ in 0..9000 {
            a.step(climate);
            restored.step(climate);
        }
        assert_eq!(a, restored);
        let dump = |weather: &WeatherState| {
            let mut dump = Dump::new(&Sim::new(42));
            weather.dump(&mut dump).unwrap();
            dump.finish()
        };
        assert_eq!(dump(&a), dump(&restored));
        assert!(dump(&a).contains("\"weather\":"));
    }

    #[test]
    fn climate_gates_and_all_regimes_have_bounded_parameters() {
        for climate in [
            WeatherClimate::default(),
            WeatherClimate {
                cold: true,
                humid: true,
                volcanic: true,
            },
        ] {
            let mut state = WeatherState::new(&Rng::new(7));
            let mut kinds = Vec::new();
            for _ in 0..1000 {
                let kind = state.choose(climate);
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
                assert!(climate.volcanic || kind != WeatherKind::Ash);
                assert!(climate.cold || kind != WeatherKind::Snow);
                assert!(
                    !climate.cold || !matches!(kind, WeatherKind::Rain | WeatherKind::Thunderstorm)
                );
                let p = WeatherConditions::for_kind(kind);
                for v in [p.rain, p.snow, p.ash, p.cloud] {
                    assert!((0.0..=1.0).contains(&v));
                }
                assert!(p.fog_density >= 1.0);
            }
            assert_eq!(kinds.len(), 5);
        }
    }

    #[test]
    fn transitions_finish_at_exact_target_and_countdown_is_fixed() {
        let mut state = WeatherState::new(&Rng::new(7));
        state.step(WeatherClimate::default());
        let remaining = state.remaining;
        assert!((30 * TICK_HZ - 1..=120 * TICK_HZ - 1).contains(&remaining));
        for _ in 1..TRANSITION_TICKS {
            state.step(WeatherClimate::default());
        }
        assert_eq!(state.conditions, state.target);
        assert_eq!(state.remaining, remaining - (TRANSITION_TICKS - 1));
        assert_eq!(state.conditions.wind.y, 0.0);
    }
}
