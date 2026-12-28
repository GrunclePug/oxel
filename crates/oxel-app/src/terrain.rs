//! The runner accepts any terrain field. The default `generated-terrain`
//! feature also supplies an adapter for `oxel_landscape::World`.

use std::ffi::OsString;
use std::path::PathBuf;

use oxel_render::Terrain;

#[cfg(feature = "generated-terrain")]
mod generated;
#[cfg(feature = "generated-terrain")]
pub use generated::{WorldField, weights};

/// What the runner gives a game's [`TerrainFn`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerrainEnv {
    /// Where the game can cache terrain data:
    /// `$XDG_CACHE_HOME/<game>/terrain`, else `~/.cache/<game>/terrain`;
    /// `None` when neither variable is set.
    pub cache: Option<PathBuf>,
    /// How many threads generation may use.
    pub threads: usize,
}

impl TerrainEnv {
    /// The environment for the game called `name`, from the process's
    /// `XDG_CACHE_HOME` and `HOME`, with one thread per
    /// available CPU (one thread if the count is unknown).
    pub fn for_game(name: &str) -> Self {
        Self {
            cache: cache_dir(
                name,
                std::env::var_os("XDG_CACHE_HOME"),
                std::env::var_os("HOME"),
            ),
            threads: std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
        }
    }
}

/// `<xdg>/<name>/terrain`, or `<home>/.cache/<name>/terrain` when `xdg` is
/// unset, empty or relative (as the XDG base directory rules say).
fn cache_dir(name: &str, xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let base = match xdg.map(PathBuf::from) {
        Some(x) if x.is_absolute() => x,
        _ => PathBuf::from(home.filter(|h| !h.is_empty())?).join(".cache"),
    };
    Some(base.join(name).join("terrain"))
}

/// A game's terrain hook ([`crate::Client::terrain`]). The game supplies a
/// [`crate::TerrainField`] over its own data or a generated world. Share the
/// same world with the simulation when both sides sample the terrain.
/// The runner calls the hook once per run before the simulation starts,
/// on the main thread when headless or a worker while the window loads.
///
/// # Errors
///
/// Any error ends the run.
pub type TerrainFn = fn(&TerrainEnv) -> anyhow::Result<Terrain>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_follows_the_xdg_rules() {
        let os = |s: &str| Some(OsString::from(s));
        let cases = [
            (os("/c"), os("/h"), Some("/c/game/terrain")),
            (os(""), os("/h"), Some("/h/.cache/game/terrain")),
            (os("rel"), os("/h"), Some("/h/.cache/game/terrain")),
            (None, os("/h"), Some("/h/.cache/game/terrain")),
            (None, os(""), None),
            (None, None, None),
        ];
        for (xdg, home, want) in cases {
            assert_eq!(
                cache_dir("game", xdg.clone(), home.clone()),
                want.map(PathBuf::from),
                "{xdg:?} {home:?}"
            );
        }
    }
}
