//! What a paused game can ask of the runner, and a plain menu for games
//! without one of their own.

use oxel_core::{Action, SoundEvent};
use oxel_input::bindings::{Input, KeyCode};

use crate::options::Options;
use crate::scene::Hud;

/// Whether the game as it is now is on the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    /// It isn't kept, as in a replay or a game without saves.
    Never,
    /// It is saved, or about to be.
    Yes,
    /// The last save didn't work. The log says why.
    Failed,
}

/// The runner, as a paused game's menu sees it. `O` is
/// [`crate::Scene::Options`].
pub struct Shell<'a, A: Action, O> {
    /// How the runner plays.
    pub runner: &'a mut Options<A>,
    /// The game's own options.
    pub game: &'a mut O,
    /// The game's own bindings, which [`Options::keys`] changes.
    pub bindings: &'a [(Input, A)],
    /// Whether this is the first picture since the game paused.
    pub opened: bool,
    /// What went down since the last picture, in order.
    pub pressed: &'a [Input],
    /// Seconds since the last picture.
    pub elapsed: f32,
    /// Whether the game is saved.
    pub saved: Saved,
    /// The zoom in use, whichever way it was picked.
    pub zoom: u32,
    /// Sounds of the menu, to play now.
    pub sounds: Vec<SoundEvent>,
    pub(crate) wish: Option<Wish>,
}

/// How a pause ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wish {
    Resume,
    Quit,
}

impl<A: Action, O> Shell<'_, A, O> {
    /// Goes on with the game.
    pub fn resume(&mut self) {
        self.wish = Some(Wish::Resume);
    }

    /// Ends the game, which saves it first if it can be.
    pub fn quit(&mut self) {
        self.wish = Some(Wish::Quit);
    }

    /// The inputs that hold `action` now.
    pub fn inputs(&self, action: A) -> Vec<Input> {
        self.runner.inputs(self.bindings, action)
    }

    /// Whether `key` went down since the last picture.
    pub fn key(&self, key: KeyCode) -> bool {
        self.pressed.contains(&Input::Key(key))
    }
}

/// A menu that resumes or quits, over a darkened game.
pub(crate) fn plain<A: Action, O>(hud: &mut Hud<'_>, shell: &mut Shell<'_, A, O>) {
    if shell.key(KeyCode::Escape) {
        shell.resume();
    }
    let (w, h) = (hud.view.size.0 as f32, hud.view.size.1 as f32);
    let s = hud.ui.scale() as f32;
    hud.list.push_rect([0.0, 0.0, w, h], [0.0, 0.0, 0.0, 0.55]);
    let (width, line) = (180.0 * s, 28.0 * s);
    let height = line * 3.4;
    let (x, y) = ((w - width) / 2.0, (h - height) / 2.0);
    hud.ui
        .panel(hud.list, hud.font, [x, y, width, height], Some("Paused"));
    for (i, (label, wish)) in [("Resume", Wish::Resume), ("Quit", Wish::Quit)]
        .into_iter()
        .enumerate()
    {
        let top = y + line * (1.1 + i as f32 * 1.1);
        let rect = [x + 10.0 * s, top, width - 20.0 * s, line];
        // Any two ids no game is likely to use.
        let id = 0x7061_7573_6500 + i as u64;
        if hud.ui.button(hud.list, hud.font, id, rect, label) {
            shell.wish = Some(wish);
        }
    }
}
