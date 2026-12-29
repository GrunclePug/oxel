//! The player's saved worlds: one file for each, named after its seed.

use std::thread::JoinHandle;

use anyhow::Context as _;
use oxel_app::Session;
use oxel_app::saves::{SaveManager, save_dir};
use oxel_core::Game;
use oxel_core::save::SaveMeta;

use crate::menu::Saved;

/// Ticks in a minute.
const MINUTE: u64 = 60 * 60;

/// Saves one world, on a thread so that play goes on.
pub(crate) struct World {
    saves: SaveManager,
    slot: String,
    /// The tick of the last save, if there is one.
    tick: Option<u64>,
    saved: Saved,
    writing: Option<JoinHandle<anyhow::Result<()>>>,
}

fn slot(seed: u64) -> String {
    format!("world-{seed}")
}

impl World {
    /// Finds the world to play: the one with this `seed`, or else the last one
    /// played. The text is its save, unless it is a new one. `fresh` leaves
    /// out what is saved.
    ///
    /// # Errors
    ///
    /// Returns I/O errors, and why the last world can't be read: starting
    /// another instead would hide it from the player.
    pub fn find(
        game: &str,
        seed: Option<u64>,
        fresh: bool,
    ) -> anyhow::Result<(u64, Option<String>, Self)> {
        Self::find_in(SaveManager::new(save_dir(game)?), seed, fresh)
    }

    fn find_in(
        saves: SaveManager,
        seed: Option<u64>,
        fresh: bool,
    ) -> anyhow::Result<(u64, Option<String>, Self)> {
        let last = || {
            anyhow::Ok(saves.list()?.into_iter().find_map(|save| {
                let seed = save.name.strip_prefix("world-")?;
                seed.parse::<u64>().ok()
            }))
        };
        let (seed, keep) = match seed {
            Some(seed) => (seed, !fresh),
            None if fresh => (surprise(), false),
            None => match last()? {
                Some(seed) => (seed, true),
                None => (surprise(), false),
            },
        };
        let slot = slot(seed);
        let text = if keep && saves.path(&slot)?.is_file() {
            Some(saves.read(&slot)?)
        } else {
            None
        };
        let world = Self {
            saves,
            slot,
            tick: None,
            saved: Saved::Yes,
            writing: None,
        };
        Ok((seed, text, world))
    }

    pub fn saved(&self) -> Saved {
        self.saved
    }

    /// Whether `minutes` of play passed since the last save. Never for 0.
    pub fn due(&self, tick: u64, minutes: u32) -> bool {
        minutes > 0 && tick >= self.tick.unwrap_or(0) + u64::from(minutes) * MINUTE
    }

    /// Notes that the world was loaded at `tick`.
    pub fn loaded(&mut self, tick: u64) {
        self.tick = Some(tick);
    }

    /// Saves the world as it is, unless it already is. Trouble goes to the log
    /// and [`World::saved`].
    pub fn save<G: Game>(&mut self, session: &Session<G>) {
        self.check();
        let tick = Some(session.ticks());
        if self.tick == tick && self.saved != Saved::Failed {
            return;
        }
        self.tick = tick;
        let meta = SaveMeta {
            saved_at: now(),
            label: String::new(),
        };
        self.wait();
        self.saved = Saved::Yes;
        match session.save(None, Some(&meta)) {
            Ok(text) => {
                let (saves, slot) = (self.saves.clone(), self.slot.clone());
                self.writing = Some(std::thread::spawn(move || {
                    saves.write(&slot, &text).map(|_| ())
                }));
            }
            Err(e) => self.failed(&e),
        }
    }

    fn failed(&mut self, error: &anyhow::Error) {
        log::error!("the world isn't saved: {error:#}");
        self.saved = Saved::Failed;
    }

    /// Learns how the last save went, once it is done.
    pub fn check(&mut self) {
        if self.writing.as_ref().is_some_and(JoinHandle::is_finished) {
            self.wait();
        }
    }

    /// Waits for the last save to be on the disk.
    pub fn wait(&mut self) {
        if let Some(writing) = self.writing.take() {
            let done = writing
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("the thread that writes it panicked")));
            if let Err(e) = done.context("write the save") {
                self.failed(&e);
            }
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "saves carry the date, and nothing in the simulation reads it"
)]
fn clock() -> std::time::Duration {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.unwrap_or_default()
}

fn now() -> u64 {
    clock().as_secs()
}

/// A seed for a new world, short enough to tell someone.
fn surprise() -> u64 {
    u64::from(clock().subsec_nanos()) % 1_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A save as far as a list of saves cares.
    fn save(saved_at: u64) -> String {
        format!(
            "Save(format: 1, game: \"walk\", version: 1, tick: (0), meta: Some(Meta(saved_at: {saved_at})))"
        )
    }

    #[test]
    fn it_goes_on_with_the_last_world_unless_told_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let find = |seed, fresh| {
            let saves = SaveManager::new(dir.path().join("saves"));
            let (seed, text, _) = World::find_in(saves, seed, fresh).unwrap();
            (seed, text.is_some())
        };
        assert_eq!(find(Some(5), false), (5, false));
        assert!(!find(None, false).1, "there is nothing to go on with");

        let saves = SaveManager::new(dir.path().join("saves"));
        for (name, saved_at) in [("world-5", 10), ("world-8", 30), ("other", 40)] {
            saves.write(name, &save(saved_at)).unwrap();
        }
        assert_eq!(find(None, false), (8, true));
        assert_eq!(find(Some(5), false), (5, true));
        assert_eq!(find(Some(5), true), (5, false));
        assert!(!find(None, true).1);
    }

    #[test]
    fn autosaves_count_minutes_of_play() {
        let dir = tempfile::tempdir().unwrap();
        let saves = SaveManager::new(dir.path().to_path_buf());
        let (_, _, mut world) = World::find_in(saves, Some(1), false).unwrap();
        world.loaded(1000);
        for (tick, minutes, due) in [
            (1000, 5, false),
            (18_999, 5, false),
            (19_000, 5, true),
            (90_000, 0, false),
        ] {
            assert_eq!(world.due(tick, minutes), due, "{tick} {minutes}");
        }
    }
}
