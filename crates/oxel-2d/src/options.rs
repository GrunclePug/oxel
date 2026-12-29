//! What the player sets, kept between runs in `<config dir>/<game>/settings.ron`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use oxel_app::settings::settings_path;
use oxel_core::Action;
use oxel_input::bindings::Input;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// How the runner plays any game. A menu changes these in its
/// [`crate::Shell`], and they take effect with the next picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, bound = "")]
pub struct Options<A: Action> {
    /// Whether the game covers the whole screen.
    pub fullscreen: bool,
    /// Whether pictures wait for the screen, so that they never tear.
    pub vsync: bool,
    /// Screen pixels per art pixel, or `None` to follow the window's height.
    pub zoom: Option<u32>,
    /// The loudness of everything, from 0 to 1.
    pub volume: f32,
    /// The loudness of sound effects, from 0 to 1.
    pub effects: f32,
    /// The loudness of ambient loops, from 0 to 1.
    pub ambience: f32,
    /// The loudness of music, from 0 to 1.
    pub music: f32,
    /// Whether the game is silent while another window has the keyboard.
    pub mute_away: bool,
    /// Whether the game pauses when another window gets the keyboard.
    pub pause_away: bool,
    /// Minutes of play from one autosave to the next, or 0 for none.
    pub autosave: u32,
    /// The inputs of every action whose inputs the player changed.
    #[serde(with = "by_name")]
    pub keys: BTreeMap<A, Vec<Input>>,
}

impl<A: Action> Default for Options<A> {
    fn default() -> Self {
        Self {
            fullscreen: false,
            vsync: true,
            zoom: None,
            volume: 0.8,
            effects: 1.0,
            ambience: 1.0,
            music: 1.0,
            mute_away: false,
            pause_away: true,
            autosave: 5,
            keys: BTreeMap::new(),
        }
    }
}

impl<A: Action> Options<A> {
    /// The inputs that hold `action`, given the game's own `bindings`.
    pub fn inputs(&self, bindings: &[(Input, A)], action: A) -> Vec<Input> {
        match self.keys.get(&action) {
            Some(inputs) => inputs.clone(),
            None => bindings
                .iter()
                .filter(|(_, bound)| *bound == action)
                .map(|&(input, _)| input)
                .collect(),
        }
    }

    /// The inputs of every action, given the game's own `bindings`.
    pub(crate) fn table(&self, bindings: &[(Input, A)]) -> BTreeMap<A, Vec<Input>> {
        A::ALL
            .iter()
            .map(|&action| (action, self.inputs(bindings, action)))
            .collect()
    }
}

/// Actions in the file go by the names they have in code, and those that
/// another version had are skipped.
mod by_name {
    use std::collections::BTreeMap;

    use oxel_core::Action;
    use oxel_input::bindings::Input;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<A: Action, S: Serializer>(
        keys: &BTreeMap<A, Vec<Input>>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        let named = keys
            .iter()
            .map(|(act, inputs)| (format!("{act:?}"), inputs));
        named.collect::<BTreeMap<_, _>>().serialize(to)
    }

    pub fn deserialize<'de, A: Action, D: Deserializer<'de>>(
        from: D,
    ) -> Result<BTreeMap<A, Vec<Input>>, D::Error> {
        let mut named = BTreeMap::<String, Vec<Input>>::deserialize(from)?;
        let known = A::ALL
            .iter()
            .filter_map(|&act| Some((act, named.remove(&format!("{act:?}"))?)));
        Ok(known.collect())
    }
}

/// Everything in the settings file. Fields that another version wrote are
/// skipped, so that an update doesn't cost the player the rest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    default,
    rename = "Settings",
    bound(
        serialize = "O: Serialize",
        deserialize = "A: Action + DeserializeOwned, O: Default + DeserializeOwned"
    )
)]
pub(crate) struct Settings<A: Action, O> {
    pub runner: Options<A>,
    pub game: O,
}

impl<A: Action, O: Default> Default for Settings<A, O> {
    fn default() -> Self {
        Self {
            runner: Options::default(),
            game: O::default(),
        }
    }
}

impl<A, O> Settings<A, O>
where
    A: Action + DeserializeOwned,
    O: Default + Serialize + DeserializeOwned,
{
    /// The settings of `game` and their file. Without a file, or a place for
    /// one, they are the defaults. A file that doesn't read is set aside.
    pub fn open(game: &str) -> (Self, Option<PathBuf>) {
        match settings_path(game) {
            Ok(path) => (Self::read(&path), Some(path)),
            Err(e) => {
                log::warn!("settings won't be kept: {e:#}");
                (Self::default(), None)
            }
        }
    }

    fn read(path: &Path) -> Self {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                log::warn!("read {}: {e}", path.display());
                return Self::default();
            }
        };
        ron::from_str(&text).unwrap_or_else(|e| {
            let aside = path.with_extension("ron.bad");
            log::warn!(
                "parse {}: {e}; using the defaults and keeping the file as {}",
                path.display(),
                aside.display()
            );
            if let Err(e) = std::fs::rename(path, &aside) {
                log::warn!("rename {}: {e}", path.display());
            }
            Self::default()
        })
    }

    pub fn write(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())?;
        crate::write(path, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_input::bindings::KeyCode;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    enum Act {
        Go,
        Stop,
    }

    impl Action for Act {
        const ALL: &'static [Self] = &[Self::Go, Self::Stop];

        fn index(self) -> u32 {
            self as u32
        }
    }

    type Mine = Settings<Act, u32>;

    const KEYS: &[(Input, Act)] = &[
        (Input::Key(KeyCode::KeyG), Act::Go),
        (Input::Key(KeyCode::KeyS), Act::Stop),
        (Input::Wheel(true), Act::Go),
    ];

    #[test]
    fn settings_are_read_back_and_damaged_ones_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game/settings.ron");
        assert_eq!(Mine::read(&path), Mine::default());
        let mut settings = Mine {
            game: 7,
            ..Mine::default()
        };
        settings.runner.keys.insert(Act::Go, Vec::new());
        settings.write(&path).unwrap();
        assert_eq!(Mine::read(&path), settings);

        // Another version's fields are no reason to lose the rest.
        let other = r#"(runner: (vsync: false, gone: 3, keys: {"Fly": [Wheel(true)], "Stop": []}), game: 5)"#;
        std::fs::write(&path, other).unwrap();
        let read = Mine::read(&path);
        assert!(!read.runner.vsync && read.game == 5);
        assert_eq!(read.runner.keys, [(Act::Stop, Vec::new())].into());

        std::fs::write(&path, "(runner: (vsync: 3))").unwrap();
        assert_eq!(Mine::read(&path), Mine::default());
        assert!(!path.exists() && path.with_extension("ron.bad").exists());
    }

    #[test]
    fn changed_keys_replace_only_their_own_action() {
        let mut options = Options::<Act>::default();
        let go = [Input::Key(KeyCode::KeyG), Input::Wheel(true)];
        assert_eq!(options.inputs(KEYS, Act::Go), go);
        options.keys.insert(Act::Stop, vec![Input::Wheel(false)]);
        let table = options.table(KEYS);
        assert_eq!(table[&Act::Go], go);
        assert_eq!(table[&Act::Stop], [Input::Wheel(false)]);
    }
}
