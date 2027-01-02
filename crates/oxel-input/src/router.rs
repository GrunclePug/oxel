//! Where window input goes: to the game, to the UI layer, to the pointer grab, or nowhere.
//!
//! Focus filters native events. Router works with buttons and keys without a window.

use crate::UiEvent;

use crate::bindings::{Input, KeyCode, MouseButton, RELEASE_KEY};

/// Filter device presses before shortcuts or a UI can act on them. Focus
/// arrives after opening on some platforms, so only an explicit loss mutes it.
#[derive(Default)]
pub struct Focus {
    away: bool,
}
impl Focus {
    pub fn accepts(&mut self, event: &winit::event::WindowEvent) -> bool {
        use winit::event::{ElementState, WindowEvent};
        match event {
            WindowEvent::Focused(focused) => {
                self.away = !focused;
                true
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => event.state == ElementState::Released || (!self.away && !is_synthetic),
            WindowEvent::MouseInput { state, .. } => !self.away || *state == ElementState::Released,
            WindowEvent::MouseWheel { .. }
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::Ime(_) => !self.away,
            _ => true,
        }
    }
}

/// What to do with an input event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Pass it to the session.
    Game(Input, bool),
    /// Pass it to the UI layer.
    Ui(UiEvent),
    /// Try to capture the pointer, then report with [`Router::grabbed`].
    Grab,
    /// Release the pointer and let go of every held input.
    Release,
    /// Open the pause menu (it takes UI focus, releasing the pointer).
    Menu,
    /// Free the pointer for the UI without letting go of held keys (cursor mode).
    Free,
    /// Cursor mode's camera drag: capture the pointer while the button is
    /// down so motion turns the camera, then free it again.
    Look(bool),
    /// Close the window.
    Quit,
    /// Drop it.
    Ignore,
}

impl Route {
    fn ui_key(code: KeyCode, down: bool) -> Self {
        Self::Ui(match code {
            KeyCode::ShiftLeft | KeyCode::ShiftRight => UiEvent::Shift(down),
            KeyCode::Tab if down => UiEvent::Tab,
            KeyCode::Enter | KeyCode::NumpadEnter if down => UiEvent::Enter,
            KeyCode::Space if down => UiEvent::Space,
            KeyCode::ArrowUp if down => UiEvent::Up,
            KeyCode::ArrowDown if down => UiEvent::Down,
            KeyCode::Escape if down => UiEvent::Escape,
            _ => return Self::Ignore,
        })
    }

    pub fn ui_button(button: MouseButton, down: bool) -> Self {
        match button {
            MouseButton::Left => Self::Ui(UiEvent::Primary(down)),
            MouseButton::Right if down => Self::Ui(UiEvent::Secondary),
            _ => Self::Ignore,
        }
    }
}

/// The pointer's state and the routing rules.
///
/// The pointer counts as captured only once a grab has succeeded. Until then
/// (on X11, a grab before the window is viewable fails) the router keeps
/// wanting it, and tries again when the window gains focus or is clicked.
#[derive(Clone, Debug)]
pub struct Router {
    live: bool,
    grabbed: bool,
    wanted: bool,
    ui_focused: bool,
    escape_down: bool,
    menu: bool,
    cursor: bool,
}

impl Router {
    /// A router for live play (which wants the pointer from the start) or replay.
    pub fn new(live: bool) -> Self {
        Self {
            live,
            grabbed: false,
            wanted: live,
            ui_focused: false,
            escape_down: false,
            menu: false,
            cursor: false,
        }
    }

    /// Whether cursor mode is on: the pointer is free for the game's screens
    /// while the keys still play.
    pub fn cursor(&self) -> bool {
        self.cursor
    }

    /// Turns cursor mode on or off. Returns the route that frees or captures the pointer.
    pub fn set_cursor(&mut self, on: bool) -> Route {
        if self.cursor == on || !self.live {
            return Route::Ignore;
        }
        self.cursor = on;
        if self.ui_focused {
            Route::Ignore
        } else if on {
            Route::Free
        } else {
            self.wanted = true;
            Route::Grab
        }
    }

    /// Lets Escape open the pause menu instead of releasing the pointer and quitting.
    pub fn set_menu(&mut self, menu: bool) {
        self.menu = menu;
    }

    /// Whether the UI layer currently captures input focus.
    pub fn is_ui_focused(&self) -> bool {
        self.ui_focused
    }

    /// Toggles or sets UI focus. Returns the route needed to adjust the pointer grab.
    pub fn set_ui_focus(&mut self, focused: bool) -> Route {
        if self.ui_focused == focused {
            return Route::Ignore;
        }
        self.ui_focused = focused;
        if focused {
            if self.grabbed {
                self.grabbed = false;
                Route::Release
            } else {
                Route::Ignore
            }
        } else if self.live && !self.cursor {
            self.wanted = true;
            Route::Grab
        } else {
            Route::Ignore
        }
    }

    /// Whether the pointer should be captured now but isn't.
    pub fn wants_grab(&self) -> bool {
        !self.ui_focused && !self.cursor && self.wanted && !self.grabbed
    }

    /// Whether pointer motion reaches the game.
    pub fn is_grabbed(&self) -> bool {
        !self.ui_focused && self.grabbed
    }

    /// Reports whether a grab or release left the pointer captured.
    pub fn grabbed(&mut self, on: bool) {
        self.grabbed = on;
        if !on {
            self.escape_down = false;
        }
    }

    /// A key event. `synthetic` presses are the ones X11 invents for keys
    /// already held when focus arrives.
    pub fn key(
        &mut self,
        code: KeyCode,
        down: bool,
        repeat: bool,
        synthetic: bool,
        wants_escape: bool,
    ) -> Route {
        if repeat {
            return Route::Ignore;
        }
        if self.ui_focused {
            if synthetic {
                return Route::Ignore;
            }
            return Route::ui_key(code, down);
        }
        if code == RELEASE_KEY {
            if !down && self.escape_down {
                self.escape_down = false;
                return Route::Game(Input::Key(code), false);
            }
            if down
                && !synthetic
                && (self.grabbed || self.cursor)
                && (wants_escape || self.escape_down)
            {
                self.escape_down = true;
                return Route::Game(Input::Key(code), true);
            }
            if !down || synthetic {
                return Route::Ignore;
            }
            if self.menu {
                return Route::Menu;
            }
            return if self.grabbed || self.wanted {
                self.wanted = false;
                Route::Release
            } else {
                Route::Quit
            };
        }
        // Releases always pass, so nothing sticks down. In cursor mode the
        // keys play although the pointer is free.
        if !down || ((self.grabbed || self.cursor) && !synthetic) {
            Route::Game(Input::Key(code), down)
        } else {
            Route::Ignore
        }
    }

    /// A mouse button event.
    pub fn button(&mut self, button: MouseButton, down: bool) -> Route {
        if self.ui_focused {
            return Route::ui_button(button, down);
        }
        if self.cursor {
            // The right button drags the camera; the others are the screens'.
            return if button == MouseButton::Right {
                Route::Look(down)
            } else {
                Route::ui_button(button, down)
            };
        }
        if !down || self.grabbed {
            Route::Game(Input::Mouse(button), down)
        } else if self.live {
            // The click that captures the pointer isn't game input.
            self.wanted = true;
            Route::Grab
        } else {
            Route::Ignore
        }
    }

    /// Focus moving to or from the window. Losing it releases the pointer, but
    /// the router still wants it back when focus returns.
    pub fn focus(&mut self, focused: bool) -> Route {
        if !focused && (self.grabbed || self.cursor) {
            Route::Release
        } else if focused && self.wants_grab() {
            Route::Grab
        } else {
            Route::Ignore
        }
    }
}
