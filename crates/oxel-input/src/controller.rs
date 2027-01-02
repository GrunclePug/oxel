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
    hidden: bool,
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
            hidden: false,
        }
    }
    /// Forward the window events accepted by the focus filter.
    pub fn input(&mut self, event: &WindowEvent) {
        let active = self.active();
        match event {
            WindowEvent::Focused(focused) => self.focused = *focused,
            WindowEvent::Occluded(hidden) => self.hidden = *hidden,
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.key(code, event.state.is_pressed());
                }
            }
            _ => {}
        }
        if active && !self.active() {
            self.keys.clear();
            self.taps.clear();
            self.pads.overlook(&self.settings);
        } else if !active && self.active() {
            // A hidden window may receive no ticks between focus events.
            self.reader.forget();
        }
    }
    fn active(&self) -> bool {
        self.focused && !self.hidden
    }
    /// Right stick after the dead zone and response curve.
    pub fn look(&self) -> [f64; 2] {
        self.pads.look(&self.settings)
    }
    fn key(&mut self, key: KeyCode, down: bool) {
        if down && self.active() {
            if !self.keys.contains(&key) {
                self.pads.follows();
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
        let active = self.active();
        let like = &self.settings;
        self.reader.pass(&mut self.pads, active, like);
        let mut buttons = [false; N];
        while let Some(button) = self.pads.next_press(throttle, like, active, Some) {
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
