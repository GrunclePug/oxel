//! Where window input goes: to the game, to the pointer grab, or nowhere (SPEC 5.10).
//!
//! Kept apart from winit's event types so the rules can be tested without a window.

use crate::bindings::{Input, KeyCode, MouseButton, RELEASE_KEY};

/// What to do with an input event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// Pass it to the session.
    Game(Input, bool),
    /// Try to capture the pointer, then report with [`Router::grabbed`].
    Grab,
    /// Release the pointer and let go of every held input.
    Release,
    /// Close the window.
    Quit,
    /// Drop it.
    Ignore,
}

/// The pointer's state and the routing rules.
///
/// The pointer counts as captured only once a grab has succeeded. Until then
/// (on X11, a grab before the window is viewable fails) the router keeps
/// wanting it, and tries again when the window gains focus or is clicked.
#[derive(Clone, Debug)]
pub(crate) struct Router {
    live: bool,
    grabbed: bool,
    wanted: bool,
}

impl Router {
    /// A router for live play (which wants the pointer from the start) or replay.
    pub(crate) fn new(live: bool) -> Self {
        Self {
            live,
            grabbed: false,
            wanted: live,
        }
    }

    /// Whether the pointer should be captured now but isn't.
    pub(crate) fn wants_grab(&self) -> bool {
        self.wanted && !self.grabbed
    }

    /// Whether pointer motion reaches the game.
    pub(crate) fn is_grabbed(&self) -> bool {
        self.grabbed
    }

    /// Reports whether a grab or release left the pointer captured.
    pub(crate) fn grabbed(&mut self, on: bool) {
        self.grabbed = on;
    }

    /// A key event. `synthetic` presses are the ones X11 invents for keys
    /// already held when focus arrives.
    pub(crate) fn key(
        &mut self,
        code: KeyCode,
        down: bool,
        repeat: bool,
        synthetic: bool,
    ) -> Route {
        if repeat {
            return Route::Ignore;
        }
        if code == RELEASE_KEY {
            if !down || synthetic {
                return Route::Ignore;
            }
            return if self.grabbed || self.wanted {
                self.wanted = false;
                Route::Release
            } else {
                Route::Quit
            };
        }
        // Releases always pass, so nothing sticks down.
        if !down || (self.grabbed && !synthetic) {
            Route::Game(Input::Key(code), down)
        } else {
            Route::Ignore
        }
    }

    /// A mouse button event.
    pub(crate) fn button(&mut self, button: MouseButton, down: bool) -> Route {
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
    pub(crate) fn focus(&mut self, focused: bool) -> Route {
        if !focused && self.grabbed {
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
    fn escape_releases_then_quits_and_a_click_recaptures() {
        let mut r = Router::new(true);
        apply(&mut r, Route::Grab);
        assert_eq!(
            r.key(W, true, false, false),
            Route::Game(Input::Key(W), true)
        );
        let route = r.key(RELEASE_KEY, true, false, false);
        assert_eq!(apply(&mut r, route), Route::Release);
        assert_eq!(
            r.key(W, true, false, false),
            Route::Ignore,
            "no presses while released"
        );
        assert_eq!(
            r.key(W, false, false, false),
            Route::Game(Input::Key(W), false)
        );
        let click = r.button(MouseButton::Left, true);
        assert_eq!(apply(&mut r, click), Route::Grab, "the click is swallowed");
        assert_eq!(
            r.button(MouseButton::Left, false),
            Route::Game(Input::Mouse(MouseButton::Left), false)
        );
        let route = r.key(RELEASE_KEY, true, false, false);
        assert_eq!(apply(&mut r, route), Route::Release);
        assert_eq!(r.key(RELEASE_KEY, true, false, false), Route::Quit);
    }

    #[test]
    fn a_failed_grab_leaves_input_off_and_retries_on_focus() {
        let mut r = Router::new(true);
        r.grabbed(false); // The grab at start-up failed.
        assert!(r.wants_grab() && !r.is_grabbed());
        assert_eq!(r.key(W, true, false, false), Route::Ignore);
        assert_eq!(r.focus(true), Route::Grab);
        r.grabbed(true);
        assert_eq!(r.focus(true), Route::Ignore);
        // Escape before any grab worked releases the wish; the next one quits.
        let mut r = Router::new(true);
        assert_eq!(r.key(RELEASE_KEY, true, false, false), Route::Release);
        assert!(!r.wants_grab());
        assert_eq!(r.focus(true), Route::Ignore);
        assert_eq!(r.key(RELEASE_KEY, true, false, false), Route::Quit);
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
        assert_eq!(r.key(W, true, true, false), Route::Ignore);
        assert_eq!(r.key(W, true, false, true), Route::Ignore);
        assert_eq!(r.key(RELEASE_KEY, true, false, true), Route::Ignore);
        assert_eq!(
            r.key(W, false, false, true),
            Route::Game(Input::Key(W), false)
        );
    }

    #[test]
    fn replays_never_grab_and_escape_quits() {
        let mut r = Router::new(false);
        assert!(!r.wants_grab());
        assert_eq!(r.button(MouseButton::Left, true), Route::Ignore);
        assert_eq!(r.focus(true), Route::Ignore);
        assert_eq!(r.key(RELEASE_KEY, true, false, false), Route::Quit);
    }
}
