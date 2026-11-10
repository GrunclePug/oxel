//! The demo's sounds (SPEC 5.21): which events its snapshots carry, and the
//! audio they mix to, bit for bit. The simulation runs without a GPU here;
//! `headless.rs` runs the binary with `--audio`.

use std::path::{Path, PathBuf};

use oxel_app::Sounder;
use oxel_app::oxel_audio::{self, CHANNELS, FRAMES_PER_TICK, MemoryOutput};
use oxel_core::{InputFrame, InputScript, SimRunner, Snapshot, SoundEvent, SoundId};
use oxel_demo::client::sounds;
use oxel_demo::{Act, Demo, sound};

fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/scripts/{name}.input.ron"))
}

/// Runs a script, calling `each` with every snapshot after the start.
fn run(name: &str, mut each: impl FnMut(&Snapshot)) -> SimRunner<Demo> {
    let text = std::fs::read_to_string(script(name)).expect("read script");
    let script = InputScript::<Act>::parse(&text).expect("parse script");
    let frames = script.compile().expect("compile script");
    let mut runner = SimRunner::<Demo>::new(script.seed).expect("start");
    let idle = InputFrame::default();
    for t in 0..script.ticks {
        let i = usize::try_from(t).expect("tick index");
        runner.step(frames.get(i).unwrap_or(&idle)).expect("tick");
        each(runner.curr());
    }
    runner
}

type TimedEvents = Vec<(u64, SoundEvent)>;

/// Every one-shot and every ambience entry of a run, with its tick.
fn events(name: &str) -> (TimedEvents, TimedEvents) {
    let (mut shots, mut loops) = (Vec::new(), Vec::new());
    run(name, |s| {
        shots.extend(s.sounds.iter().map(|e| (s.tick.0, *e)));
        loops.extend(s.ambience.iter().map(|e| (s.tick.0, *e)));
    });
    (shots, loops)
}

fn ticks_of(events: &[(u64, SoundEvent)], sound: SoundId) -> Vec<u64> {
    events
        .iter()
        .filter(|(_, e)| e.sound == sound)
        .map(|&(t, _)| t)
        .collect()
}

#[test]
fn the_bank_holds_every_recipe_in_id_order() {
    let bank = sounds().expect("every recipe renders");
    assert_eq!(bank.len(), sound::RECIPES.len());
    for (i, id) in [sound::STEP, sound::SWING, sound::SPLASH, sound::WIND]
        .into_iter()
        .enumerate()
    {
        assert_eq!(usize::try_from(id.0).expect("id"), i);
        let s = bank.get(oxel_audio::SoundId(id.0)).expect("in the bank");
        assert!(s.samples().iter().any(|&x| x != 0.0), "{i} is silent");
    }
}

/// A walk into the pond, a swing and a run out: each kind of sound is
/// emitted, and only where it should be.
#[test]
fn a_walk_a_swing_and_a_wade_emit_each_sound() {
    let (shots, loops) = events("sounds");
    // The swing pressed at tick 100 starts with the snapshot of tick 101.
    assert_eq!(ticks_of(&shots, sound::SWING), [101]);
    // The first splash is her feet entering the water at full volume, during
    // the walk (ticks 30 to 89, so snapshots 31 to 90).
    let enter = shots
        .iter()
        .find(|(_, e)| e.sound == sound::SPLASH)
        .expect("a splash");
    assert!((31..=90).contains(&enter.0), "{enter:?}");
    assert_eq!((enter.1.volume, enter.1.pitch), (1.0, 1.0));
    // Wading steps after it splash quietly and higher; dry steps come on the
    // walk to the pond and the run out of it, nowhere between.
    let wading = shots
        .iter()
        .filter(|(t, e)| e.sound == sound::SPLASH && *t > enter.0)
        .count();
    assert!(wading >= 2, "{shots:?}");
    assert!(
        shots
            .iter()
            .filter(|(t, e)| e.sound == sound::SPLASH && *t > enter.0)
            .all(|(_, e)| e.volume < 0.5 && e.pitch > 1.1),
        "{shots:?}"
    );
    let steps = ticks_of(&shots, sound::STEP);
    let (to, out): (Vec<u64>, Vec<u64>) = steps.iter().partition(|&&t| t < enter.0);
    assert!(!to.is_empty(), "no step on the way to the pond: {shots:?}");
    assert!(out.len() >= 3, "few steps on the run out: {shots:?}");
    assert!(out.iter().all(|&t| t > 141), "{shots:?}");
    // Each sound is placed at her, in the yard's chunk.
    for (_, e) in &shots {
        let pos = e.pos.expect("placed");
        assert!(pos.x > 1024.0 && pos.x < 1088.0, "{e:?}");
    }
    // The wind plays from the travel on, once a tick, unplaced.
    let wind = ticks_of(&loops, sound::WIND);
    assert_eq!(wind, (11..=300).collect::<Vec<_>>());
    assert!(loops.iter().all(|(_, e)| e.pos.is_none()));
}

/// Indoors there is no wind and no water: the tour only walks.
#[test]
fn the_tour_only_steps() {
    let (shots, loops) = events("tour");
    assert!(loops.is_empty());
    assert!(
        shots.iter().all(|(_, e)| e.sound == sound::STEP),
        "{shots:?}"
    );
    let steps = shots.len();
    // About 0.8 m a step over the tour's walk, run and sprint.
    assert!((20..80).contains(&steps), "{steps} steps");
    // None while she stands for the first 30 ticks.
    assert!(shots.iter().all(|&(t, _)| t > 31));
}

/// The scripted run's audio, mixed tick by tick, pinned bit for bit.
fn mix(name: &str) -> Vec<f32> {
    let mut sounder = Sounder::new(sounds().expect("bank"), MemoryOutput::default());
    run(name, |s| sounder.tick(s));
    sounder.into_output().samples
}

/// The checksum of the `sounds` run's mix: change it only on purpose, when
/// a recipe, a trigger or the mixer changes.
const SOUNDS_SUM: u64 = 0x91ee_0a85_1b9a_9d80;

#[test]
fn the_scripted_run_mixes_the_same_bits() {
    let a = mix("sounds");
    let b = mix("sounds");
    assert_eq!(a.len(), 300 * FRAMES_PER_TICK * CHANNELS);
    assert!(
        a.iter()
            .map(|x| x.to_bits())
            .eq(b.iter().map(|x| x.to_bits()))
    );
    let peak = a.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.05 && peak < 1.0, "peak {peak}");
    let sum = oxel_audio::checksum(&a);
    assert_eq!(sum, SOUNDS_SUM, "checksum {sum:#018x}");
}
