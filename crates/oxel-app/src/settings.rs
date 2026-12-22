//! Player settings kept between runs: `<config dir>/<game>/settings.ron`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow};
use serde::{Deserialize, Serialize};

use crate::cli::Resolution;

/// The pixel-art canvas scales the pause menu offers, in halves: 1x, 1.5x and 2x
/// of the game's base canvas.
pub const SCALES: [u32; 3] = [2, 3, 4];

/// What the player chose in the pause menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Canvas scale in halves of the base canvas (2 is 1x, 4 is 2x); `None`
    /// keeps the game's default.
    pub scale_halves: Option<u32>,
}

impl Settings {
    /// Reads `path`; a missing file is the defaults.
    ///
    /// # Errors
    ///
    /// Returns read and parse errors of an existing file.
    pub fn read(path: &Path) -> anyhow::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => ron::from_str(&text).with_context(|| format!("parse {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("read {}", path.display())),
        }
    }

    /// Writes the settings to `path`, creating its directory.
    ///
    /// # Errors
    ///
    /// Returns serialisation and write errors.
    pub fn write(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())?;
        oxel_core::save::write_atomic(path, &text)?;
        Ok(())
    }
}

/// `base` scaled by `halves / 2`, rounded down to even sides.
pub fn scaled(base: Resolution, halves: u32) -> Resolution {
    let side = |n: u32| (n * halves / 2) & !1;
    Resolution {
        width: side(base.width).max(2),
        height: side(base.height).max(2),
    }
}

/// The config directory: `$XDG_CONFIG_HOME` when it is set to an absolute
/// path, else `$HOME/.config`.
pub fn config_dir(xdg_config_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    if let Some(dir) = xdg_config_home.map(PathBuf::from)
        && dir.is_absolute()
    {
        return Some(dir);
    }
    let home = home.map(PathBuf::from).filter(|h| h.is_absolute())?;
    Some(home.join(".config"))
}

/// `<config dir>/<game>/settings.ron`, from the environment.
///
/// # Errors
///
/// Fails when neither `XDG_CONFIG_HOME` nor `HOME` is set to an absolute path.
pub fn settings_path(game: &str) -> anyhow::Result<PathBuf> {
    let dir = config_dir(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
    .ok_or_else(|| anyhow!("neither XDG_CONFIG_HOME nor HOME is an absolute path"))?;
    Ok(dir.join(game).join("settings.ron"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_keep_even_sides() {
        let base = Resolution {
            width: 384,
            height: 216,
        };
        let cases = [(2, (384, 216)), (3, (576, 324)), (4, (768, 432))];
        for (halves, (w, h)) in cases {
            assert_eq!(
                scaled(base, halves),
                Resolution {
                    width: w,
                    height: h
                }
            );
        }
        let odd = Resolution {
            width: 322,
            height: 182,
        };
        let r = scaled(odd, 3);
        assert!(
            r.width.is_multiple_of(2) && r.height.is_multiple_of(2),
            "{r:?}"
        );
    }

    #[test]
    fn settings_round_trip_and_missing_file_is_default() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("game").join("settings.ron");
        assert_eq!(Settings::read(&path).expect("missing"), Settings::default());
        let settings = Settings {
            scale_halves: Some(4),
        };
        settings.write(&path).expect("write");
        assert_eq!(Settings::read(&path).expect("read"), settings);
    }

    #[test]
    fn settings_reject_misspelled_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.ron");
        std::fs::write(&path, "(scale_halve: Some(4))").unwrap();
        let err = Settings::read(&path).unwrap_err();
        assert!(format!("{err:#}").contains("scale_halve"), "{err:#}");
    }

    #[test]
    fn config_dir_prefers_absolute_xdg() {
        let cases: &[(Option<&str>, Option<&str>, Option<&str>)] = &[
            (Some("/x"), Some("/h"), Some("/x")),
            (Some("rel"), Some("/h"), Some("/h/.config")),
            (None, Some("/h"), Some("/h/.config")),
            (None, None, None),
        ];
        for (xdg, home, want) in cases {
            assert_eq!(
                config_dir(xdg.map(OsString::from), home.map(OsString::from)),
                want.map(PathBuf::from),
                "{xdg:?} {home:?}"
            );
        }
    }
}
