//! One player with two axes and any number of buttons, sampled at simulation ticks.
use crate::pad::{Button, Pads, Reader, Settings, Throttle};

use winit::{
    event::WindowEvent,
    keyboard::{KeyCode, PhysicalKey},
};

/// Keyboard and pad controls for vehicles, characters and similar games.
/// Use [Pads] directly for multiple layouts or custom handover.
pub struct Controller {
    pub settings: Settings,
    reader: Reader,
    pads: Pads<Button>,
    keys: Vec<KeyCode>,
    taps: Vec<KeyCode>,
    focused: bool,
}

impl Controller {
    pub fn open() -> Self {
        Self::new(Reader::open())
    }
    fn new(reader: Reader) -> Self {
        Self {
            settings: Settings::default(),
            reader,
            pads: Pads::default(),
            keys: Vec::new(),
            taps: Vec::new(),
            focused: true,
        }
    }
    /// Forward the window events accepted by the focus filter.
    pub fn input(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::Focused(focused) => {
                self.focused = *focused;
                if !focused {
                    self.keys.clear();
                    self.taps.clear();
                    self.pads.overlook(&self.settings);
                    self.reader.forget();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.key(code, event.state.is_pressed());
                }
            }
            _ => {}
        }
    }
    fn key(&mut self, key: KeyCode, down: bool) {
        if down && self.focused {
            if !self.keys.contains(&key) {
                self.keys.push(key);
                self.taps.push(key);
            }
        } else {
            self.keys.retain(|k| *k != key);
        }
    }
    /// Sample once per tick. Each key pair drives one axis in its positive and
    /// negative directions. A short press between ticks lasts one tick.
    pub fn sample<const N: usize>(
        &mut self,
        throttle: Throttle,
        keys: [[KeyCode; 2]; 2],
        actions: [(KeyCode, Button); N],
        dt: f64,
    ) -> ([f64; 2], [bool; N]) {
        let like = &self.settings;
        self.reader.pass(&mut self.pads, self.focused, like);
        let mut buttons = [false; N];
        while let Some(button) = self.pads.next_press(throttle, like, self.focused, Some) {
            if self.pads.take_loss() {
                buttons.fill(false);
            }
            for (pressed, (_, bound)) in buttons.iter_mut().zip(actions) {
                *pressed |= button == bound;
            }
        }
        if self.pads.take_loss() {
            buttons.fill(false);
        }
        let down = |k| self.keys.contains(&k) || self.taps.contains(&k);
        for (pressed, (k, b)) in buttons.iter_mut().zip(actions) {
            *pressed |= down(k) || self.pads.binding(b).is_some();
        }
        let held = keys
            .map(|[a, b]| f64::from(self.keys.contains(&a)) - f64::from(self.keys.contains(&b)));
        let tapped = keys.map(|[a, b]| f64::from(down(a)) - f64::from(down(b)));
        let grip = self.pads.grip(throttle, held, tapped, like, dt);
        let axes = if self.pads.flicked() || tapped != held {
            self.pads.flicks(tapped)
        } else {
            grip
        };
        self.taps.clear();
        self.pads.clear_flicks();
        (axes, buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{Axis, Event, What::*};
    use winit::keyboard::KeyCode::*;

    #[test]
    fn short_presses_last_one_tick_and_focus_loss_lets_go() {
        let (_sender, events) = std::sync::mpsc::channel();
        let mut input = Controller::new(Reader::of(events));
        let sample = |c: &mut Controller| {
            c.sample(
                Throttle::Triggers,
                [[KeyW, KeyS], [KeyA, KeyD]],
                [(Space, Button::South)],
                1. / 60.,
            )
        };
        input.key(KeyA, true);
        input.key(KeyA, false);
        for what in [
            Comes,
            Down(Button::South),
            Up(Button::South),
            Moves(Axis::RightTrigger, 1.),
            Moves(Axis::RightTrigger, 0.),
        ] {
            input.pads.queue(Event { pad: 0, what });
        }
        assert_eq!(sample(&mut input), ([1., 1.], [true]));
        assert_eq!(sample(&mut input), ([0.; 2], [false]));
        input.key(KeyW, true);
        input.key(Space, true);
        assert_eq!(sample(&mut input), ([1., 0.], [true]));
        input.input(&WindowEvent::Focused(false));
        assert_eq!(sample(&mut input), ([0.; 2], [false]));
    }
}
