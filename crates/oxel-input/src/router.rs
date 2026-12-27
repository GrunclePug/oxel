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

#[cfg(test)]
mod tests {
    use super::*;

    const W: KeyCode = KeyCode::KeyW;

    #[test]
    fn unfocused_windows_ignore_input_but_still_receive_lifecycle_events() {
        use winit::event::{Ime, WindowEvent};
        let mut focus = Focus::default();
        let text = WindowEvent::Ime(Ime::Commit("w".into()));
        assert!(focus.accepts(&text));
        assert!(focus.accepts(&WindowEvent::Focused(false)));
        assert!(!focus.accepts(&text));
        assert!(focus.accepts(&WindowEvent::CloseRequested));
        assert!(focus.accepts(&WindowEvent::Focused(true)));
        assert!(focus.accepts(&text));
    }

    /// Applies a route's effect on the pointer the way the window does, with grabs succeeding.
    fn apply(r: &mut Router, route: Route) -> Route {
        match route {
            Route::Grab => r.grabbed(true),
            Route::Release => r.grabbed(false),
            _ => {}
        }
        route
    }

    #[test]
    fn claimed_escape_keeps_pointer_and_releases_after_claim_clears() {
        let mut r = Router::new(true);
        r.grabbed(true);
        assert_eq!(r.key(RELEASE_KEY, true, true, false, true), Route::Ignore);
        assert_eq!(r.key(RELEASE_KEY, true, false, true, true), Route::Ignore);
        assert_eq!(
            r.key(RELEASE_KEY, true, false, false, true),
            Route::Game(Input::Key(RELEASE_KEY), true)
        );
        assert!(r.is_grabbed());
        assert_eq!(
            r.key(RELEASE_KEY, false, false, false, false),
            Route::Game(Input::Key(RELEASE_KEY), false)
        );
        let route = r.set_ui_focus(true);
        apply(&mut r, route);
        assert_eq!(
            r.key(RELEASE_KEY, true, false, false, true),
            Route::Ui(UiEvent::Escape)
        );
        let route = r.set_ui_focus(false);
        apply(&mut r, route);
        assert!(r.is_grabbed());
        assert_eq!(
            r.key(RELEASE_KEY, true, false, false, false),
            Route::Release
        );
    }

    #[test]
    fn escape_releases_then_quits_and_a_click_recaptures() {
        let mut r = Router::new(true);
        apply(&mut r, Route::Grab);
        assert_eq!(
            r.key(W, true, false, false, false),
            Route::Game(Input::Key(W), true)
        );
        let route = r.key(RELEASE_KEY, true, false, false, false);
        assert_eq!(apply(&mut r, route), Route::Release);
        assert_eq!(
            r.key(W, true, false, false, false),
            Route::Ignore,
            "no presses while released"
        );
        assert_eq!(
            r.key(W, false, false, false, false),
            Route::Game(Input::Key(W), false)
        );
        let click = r.button(MouseButton::Left, true);
        assert_eq!(apply(&mut r, click), Route::Grab, "the click is swallowed");
        assert_eq!(
            r.button(MouseButton::Left, false),
            Route::Game(Input::Mouse(MouseButton::Left), false)
        );
        let route = r.key(RELEASE_KEY, true, false, false, false);
        assert_eq!(apply(&mut r, route), Route::Release);
        assert_eq!(r.key(RELEASE_KEY, true, false, false, false), Route::Quit);
    }

    #[test]
    fn ui_focus_captures_input_and_dismissal_restores_game() {
        let mut r = Router::new(true);
        apply(&mut r, Route::Grab);
        assert!(r.is_grabbed());

        // Focus UI: grabs are released
        let route = r.set_ui_focus(true);
        assert_eq!(apply(&mut r, route), Route::Release);
        assert!(!r.is_grabbed());
        assert!(r.is_ui_focused());
        assert!(!r.wants_grab());

        // Inputs are routed to UI, not to Game
        assert_eq!(r.key(W, true, false, false, false), Route::Ignore);
        assert_eq!(
            r.key(KeyCode::Tab, true, false, false, false),
            Route::Ui(UiEvent::Tab)
        );
        assert_eq!(
            r.button(MouseButton::Left, true),
            Route::Ui(UiEvent::Primary(true))
        );

        // Escape when UI is focused goes to UI
        assert_eq!(
            r.key(RELEASE_KEY, true, false, false, false),
            Route::Ui(UiEvent::Escape)
        );

        // Dismiss UI: pointer grab is requested
        let route = r.set_ui_focus(false);
        assert_eq!(apply(&mut r, route), Route::Grab);
        assert!(r.is_grabbed());
        assert!(!r.is_ui_focused());

        // Game input resumes
        assert_eq!(
            r.key(W, true, false, false, false),
            Route::Game(Input::Key(W), true)
        );
    }

    #[test]
    fn focused_widgets_receive_logical_actions_and_modifier_releases() {
        let mut router = Router::new(true);
        router.set_ui_focus(true);
        for (key, action) in [
            (KeyCode::Enter, UiEvent::Enter),
            (KeyCode::NumpadEnter, UiEvent::Enter),
            (KeyCode::Space, UiEvent::Space),
            (KeyCode::ArrowUp, UiEvent::Up),
            (KeyCode::ArrowDown, UiEvent::Down),
        ] {
            assert_eq!(
                router.key(key, true, false, false, false),
                Route::Ui(action)
            );
            assert_eq!(router.key(key, false, false, false, false), Route::Ignore);
        }
        for key in [KeyCode::ShiftLeft, KeyCode::ShiftRight] {
            for down in [true, false] {
                assert_eq!(
                    router.key(key, down, false, false, false),
                    Route::Ui(UiEvent::Shift(down))
                );
            }
        }
        assert_eq!(
            router.button(MouseButton::Right, true),
            Route::Ui(UiEvent::Secondary)
        );
        assert_eq!(router.button(MouseButton::Right, false), Route::Ignore);
    }

    #[test]
    fn a_failed_grab_leaves_input_off_and_retries_on_focus() {
        let mut r = Router::new(true);
        r.grabbed(false); // The grab at start-up failed.
        assert!(r.wants_grab() && !r.is_grabbed());
        assert_eq!(r.key(W, true, false, false, false), Route::Ignore);
        assert_eq!(r.focus(true), Route::Grab);
        r.grabbed(true);
        assert_eq!(r.focus(true), Route::Ignore);
        // Escape before any grab worked releases the wish; the next one quits.
        let mut r = Router::new(true);
        assert_eq!(
            r.key(RELEASE_KEY, true, false, false, false),
            Route::Release
        );
        assert!(!r.wants_grab());
        assert_eq!(r.focus(true), Route::Ignore);
        assert_eq!(r.key(RELEASE_KEY, true, false, false, false), Route::Quit);
    }

    #[test]
    fn focus_loss_releases_keys_even_when_the_cursor_is_free() {
        let mut router = Router::new(true);
        router.set_cursor(true);
        assert_eq!(
            router.key(KeyCode::KeyW, true, false, false, false),
            Route::Game(Input::Key(KeyCode::KeyW), true)
        );
        assert_eq!(router.focus(false), Route::Release);
        assert_eq!(router.focus(true), Route::Ignore);
    }

    #[test]
    fn losing_focus_releases_and_regaining_it_recaptures() {
        let mut r = Router::new(true);
        apply(&mut r, Route::Grab);
        let route = r.focus(false);
        assert_eq!(apply(&mut r, route), Route::Release);
        assert_eq!(r.focus(true), Route::Grab);
    }

    #[test]
    fn repeats_and_synthetic_presses_are_dropped() {
        let mut r = Router::new(true);
        apply(&mut r, Route::Grab);
        assert_eq!(r.key(W, true, true, false, false), Route::Ignore);
        assert_eq!(r.key(W, true, false, true, false), Route::Ignore);
        assert_eq!(r.key(RELEASE_KEY, true, false, true, false), Route::Ignore);
        assert_eq!(
            r.key(W, false, false, true, false),
            Route::Game(Input::Key(W), false)
        );
    }

    #[test]
    fn escape_opens_the_menu_when_one_exists_unless_a_screen_claims_it() {
        let mut r = Router::new(true);
        r.set_menu(true);
        apply(&mut r, Route::Grab);
        assert_eq!(r.key(RELEASE_KEY, true, false, false, false), Route::Menu);
        // A game screen claiming Escape still gets it.
        assert_eq!(
            r.key(RELEASE_KEY, true, false, false, true),
            Route::Game(Input::Key(RELEASE_KEY), true)
        );
        r.grabbed(false);
        assert_eq!(
            r.key(RELEASE_KEY, true, false, false, false),
            Route::Menu,
            "with the pointer free, Escape opens the menu rather than quitting"
        );
    }

    #[test]
    fn cursor_mode_frees_the_pointer_but_keys_still_play() {
        let mut r = Router::new(true);
        apply(&mut r, Route::Grab);
        assert_eq!(r.set_cursor(true), Route::Free);
        r.grabbed(false);
        assert!(r.cursor() && !r.wants_grab());
        // Movement keys still reach the game; clicks go to the screens.
        assert_eq!(
            r.key(W, true, false, false, false),
            Route::Game(Input::Key(W), true)
        );
        assert_eq!(
            r.button(MouseButton::Left, true),
            Route::Ui(UiEvent::Primary(true))
        );
        // The right button drags the camera.
        assert_eq!(r.button(MouseButton::Right, true), Route::Look(true));
        assert_eq!(r.button(MouseButton::Right, false), Route::Look(false));
        // Escape in cursor mode closes a game screen when it claims Escape.
        r.set_menu(true);
        assert_eq!(
            r.key(RELEASE_KEY, true, false, false, true),
            Route::Game(Input::Key(RELEASE_KEY), true)
        );
        assert_eq!(
            r.key(RELEASE_KEY, false, false, false, true),
            Route::Game(Input::Key(RELEASE_KEY), false)
        );
        assert_eq!(r.key(RELEASE_KEY, true, false, false, false), Route::Menu);
        // A menu opening and closing leaves the pointer free.
        assert_eq!(r.set_ui_focus(true), Route::Ignore);
        assert_eq!(r.set_ui_focus(false), Route::Ignore);
        // Off again: the pointer is captured.
        assert_eq!(r.set_cursor(false), Route::Grab);
    }

    #[test]
    fn replays_never_grab_and_escape_quits() {
        let mut r = Router::new(false);
        assert!(!r.wants_grab());
        assert_eq!(r.button(MouseButton::Left, true), Route::Ignore);
        assert_eq!(r.focus(true), Route::Ignore);
        assert_eq!(r.key(RELEASE_KEY, true, false, false, false), Route::Quit);
    }
}
