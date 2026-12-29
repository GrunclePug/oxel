//! What a game supplies beyond its simulation.

use std::collections::BTreeMap;

use anyhow::Context as _;
use oxel_app::Session;
use oxel_asset::{FontData, FontDef};
use oxel_audio::{AudioError, SoundBank};
use oxel_core::{Action, Command, Game, Sim};
use oxel_input::bindings::Input;
use oxel_tiles::glam::DVec2;
use oxel_tiles::{Aim, LightMap, TileSet};
use oxel_ui::{UiContext, UiDrawList};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::art::{Art, ArtError};
use crate::frame::{Frame, Quad, View};
use crate::menu::Shell;

/// The interface being drawn over a frame.
pub struct Hud<'a> {
    /// Widgets, and [`UiContext::send`] for commands to the game.
    pub ui: &'a mut UiContext,
    /// Where they draw.
    pub list: &'a mut UiDrawList,
    /// The font to lay text out with.
    pub font: &'a FontData,
    /// The game's art, whose sprites are icons here.
    pub art: &'a Art,
    /// The world behind the interface.
    pub view: View,
}

/// Where the pointer's offset is counted from, for games that aim with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    /// The point in the world that [`Aim`] is an offset from, usually the player.
    pub from: DVec2,
    /// The aim the game has now.
    pub aim: Aim,
}

/// Draws a game. It may keep state of its own, such as particles, which
/// follows the simulation and never feeds back into it.
pub trait Scene: Sized {
    /// The game it draws.
    type Game: Game;
    /// What the player can set about this game, or `()` for nothing. The
    /// runner keeps it between runs.
    type Options: Clone + Default + PartialEq + Serialize + DeserializeOwned;

    /// Looks up its sprites and gets ready to draw `game` as it starts.
    ///
    /// # Errors
    ///
    /// Any error stops the game from starting.
    fn new(art: &Art, game: &Self::Game, sim: &Sim) -> anyhow::Result<Self>;

    /// Takes on the player's options and `keys`, which holds the inputs of
    /// every action: at the start, and whenever the menu may have changed them.
    fn set_options(&mut self, _options: &Self::Options, _keys: &Keys<Self>) {}

    /// Follows the simulation, once after every tick.
    fn tick(&mut self, _game: &Self::Game, _sim: &Sim) {}

    /// The point in the world at the middle of the picture, `alpha` of the
    /// way from the last tick to this one.
    fn camera(&self, game: &Self::Game, sim: &Sim, alpha: f64) -> DVec2;

    /// Where the pointer is measured from. With this, the pointer reaches the
    /// game as look counts that keep its [`Aim`] on the cursor.
    fn pointer(&self, _game: &Self::Game, _sim: &Sim) -> Option<Pointer> {
        None
    }

    /// Draws the world.
    fn draw(&mut self, game: &Self::Game, sim: &Sim, alpha: f64, frame: &mut Frame<'_>);

    /// Draws the interface.
    fn hud(&mut self, _game: &Self::Game, _sim: &Sim, _hud: &mut Hud<'_>) {}

    /// Whether a press of `action` holds it until the next press, for players
    /// who would rather not hold a button down.
    fn latches(&self, _game: &Self::Game, _action: ActionOf<Self>) -> bool {
        false
    }

    /// What Escape does instead of pausing, such as closing a window. The
    /// command reaches the game like any other.
    fn escape(&self, _game: &Self::Game) -> Option<Command> {
        None
    }

    /// Draws the menu over a paused game and does what the player picks in it.
    /// Escape pauses the game, and from then on every key goes to the menu
    /// until it calls [`Shell::resume`]. A game without a menu of its own can
    /// be resumed and quit.
    fn paused(
        &mut self,
        _game: &Self::Game,
        _sim: &Sim,
        hud: &mut Hud<'_>,
        shell: &mut Shell<'_, ActionOf<Self>, Self::Options>,
    ) {
        crate::menu::plain(hud, shell);
    }
}

/// The inputs that hold each action.
pub type Keys<S> = BTreeMap<ActionOf<S>, Vec<Input>>;

/// The actions of a scene's game.
pub type ActionOf<S> = <<S as Scene>::Game as Game>::Action;

/// What the runner needs besides the simulation and its scene.
#[derive(Clone, Debug)]
pub struct Client<A: 'static> {
    /// The binary's name, also the window's title.
    pub name: &'static str,
    /// Version, for `--version`.
    pub version: &'static str,
    /// What the game is, in one line for `--help`.
    pub about: &'static str,
    /// The art, as a [`crate::Sheet`] in RON.
    pub sheet: &'static str,
    /// The kinds of tile the sheet must have pictures for.
    pub tiles: TileSet,
    /// Which inputs hold which actions until the player changes them. The
    /// runner keeps Escape for the pause menu. `-` and `=` zoom unless they
    /// are bound here.
    pub bindings: Vec<(Input, A)>,
    /// The sounds that the snapshots' [`oxel_core::SoundEvent`]s index.
    pub sounds: fn() -> Result<SoundBank, AudioError>,
    /// About how many tiles fit from top to bottom until the player zooms.
    pub rows: u32,
    /// The interface's font, as an [`oxel_asset::FontDef`] of text rows in
    /// RON. Without one it is Oxel's own.
    pub font: Option<&'static str>,
}

impl<A: Action> Client<A> {
    /// A client with no bindings, no sounds and 45 rows of tiles in view.
    pub fn new(
        name: &'static str,
        version: &'static str,
        sheet: &'static str,
        tiles: TileSet,
    ) -> Self {
        Self {
            name,
            version,
            about: "A 2D Oxel game.",
            sheet,
            tiles,
            bindings: Vec::new(),
            sounds: || Ok(SoundBank::default()),
            rows: 45,
            font: None,
        }
    }

    /// Sets the line that `--help` begins with.
    #[must_use]
    pub fn about(mut self, about: &'static str) -> Self {
        self.about = about;
        self
    }

    /// Sets which inputs hold which actions.
    #[must_use]
    pub fn bindings(mut self, bindings: &[(Input, A)]) -> Self {
        self.bindings = bindings.to_vec();
        self
    }

    /// Sets the sound bank.
    #[must_use]
    pub fn sounds(mut self, sounds: fn() -> Result<SoundBank, AudioError>) -> Self {
        self.sounds = sounds;
        self
    }

    /// Sets about how many tiles fit from top to bottom.
    #[must_use]
    pub fn rows(mut self, rows: u32) -> Self {
        self.rows = rows;
        self
    }

    /// Sets the interface's font.
    #[must_use]
    pub fn font(mut self, font: &'static str) -> Self {
        self.font = Some(font);
        self
    }

    pub(crate) fn typeface(&self) -> anyhow::Result<FontData> {
        let Some(text) = self.font else {
            return Ok(FontData::default_font());
        };
        let def: FontDef = ron::from_str(text).context("read the font")?;
        FontData::from_def(self.name, &def).context("build the font")
    }

    pub(crate) fn art(&self) -> Result<Art, ArtError> {
        Art::from_ron(self.sheet, &self.tiles)
    }

    /// Screen pixels per art pixel that fit about [`Client::rows`] into `height`.
    pub(crate) fn zoom(&self, height: u32, art: &Art) -> u32 {
        let wanted = (self.rows * art.tile()).max(1);
        ((height + wanted / 2) / wanted).clamp(1, 16)
    }
}

/// Buffers a stage hands from one frame to the next.
#[derive(Default)]
struct Spare {
    quads: Vec<Quad>,
    light: LightMap,
}

/// A scene with everything it draws with, apart from the GPU.
pub(crate) struct Stage<S> {
    pub scene: S,
    pub art: Art,
    pub font: FontData,
    pub ui: UiContext,
    pub list: UiDrawList,
    spare: Spare,
}

impl<S: Scene> Stage<S> {
    pub fn new(
        client: &Client<ActionOf<S>>,
        art: Art,
        session: &Session<S::Game>,
    ) -> anyhow::Result<Self> {
        let runner = session.runner();
        let scene = S::new(&art, &runner.game, &runner.sim)?;
        let font = client.typeface()?;
        let mut ui = UiContext::new();
        ui.set_interactive(true);
        Ok(Self {
            scene,
            list: UiDrawList::with_white_uv(font.white_uv()),
            art,
            font,
            ui,
            spare: Spare::default(),
        })
    }

    /// The view the scene wants of the current tick.
    pub fn view(
        &self,
        session: &Session<S::Game>,
        alpha: f64,
        size: (u32, u32),
        zoom: u32,
    ) -> View {
        let runner = session.runner();
        let middle = self.scene.camera(&runner.game, &runner.sim, alpha);
        View::new(size, middle, zoom * self.art.tile())
    }

    /// Draws the world and the interface, then hands both to `show`. `over`
    /// draws on top of the game's own interface.
    pub fn draw<T>(
        &mut self,
        session: &Session<S::Game>,
        alpha: f64,
        view: View,
        over: impl FnOnce(&mut S, &S::Game, &Sim, &mut Hud<'_>),
        show: impl FnOnce(&Frame<'_>, &UiDrawList) -> T,
    ) -> T {
        let runner = session.runner();
        let Spare { quads, light } = std::mem::take(&mut self.spare);
        let mut frame = Frame::new(&self.art, view, quads, light);
        self.scene
            .draw(&runner.game, &runner.sim, alpha, &mut frame);
        self.ui
            .begin_frame(view.size, UiContext::recommend_scale(view.size.1));
        self.list.clear();
        let mut hud = Hud {
            ui: &mut self.ui,
            list: &mut self.list,
            font: &self.font,
            art: &self.art,
            view,
        };
        self.scene.hud(&runner.game, &runner.sim, &mut hud);
        over(&mut self.scene, &runner.game, &runner.sim, &mut hud);
        self.ui.end_frame();
        let shown = show(&frame, &self.list);
        let Frame { quads, light, .. } = frame;
        self.spare = Spare { quads, light };
        shown
    }
}
