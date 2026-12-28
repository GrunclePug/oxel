//! Each craft binds buttons to its own keys and view controls. The same
//! table supplies the controls panel and the actions under the player's fingers.
use crate::{craft::Card, drive::Desk, tuning::Gamepad};
use egui::Key;
use oxel_input::pad::{self, Button, Settings, Throttle};
#[cfg(test)]
pub use oxel_input::pad::{Axis, Event, What};
use std::mem::take;

/// What a button does: a key, or something of the view while it is down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Key(Key),
    Nearer,
    Farther,
    /// The right stick up and down comes nearer and goes farther.
    Zooms,
}
use Does::{Farther, Key as K, Nearer, Zooms};

struct Layout {
    throttle: Throttle,
    /// At idle the steering stick can move the driver across the craft.
    shift: Option<[Key; 2]>,
    /// The first line of a button that the craft has a use for counts.
    buttons: &'static [(Button, Does)],
}

/// In every craft, unless its own table has something else on the button.
const ALWAYS: &[(Button, Does)] = &[
    (Button::North, K(Key::E)),
    (Button::RightThumb, K(Key::C)),
    (Button::Select, K(Key::R)),
    (Button::Start, K(Key::P)),
    (Button::LeftThumb, K(Key::M)),
    (Button::DPadUp, Nearer),
    (Button::DPadDown, Farther),
];
/// Whatever has a throttle, also crafts that are not made yet.
const DRIVE: Layout = Layout {
    shift: None,
    throttle: Throttle::Triggers,
    buttons: &[
        (Button::South, K(Key::Space)),
        (Button::East, Zooms),
        (Button::West, K(Key::G)),
        (Button::RightTrigger, K(Key::Q)),
        (Button::LeftTrigger, K(Key::Z)),
        (Button::DPadUp, K(Key::F)),
        (Button::DPadDown, K(Key::L)),
        (Button::DPadLeft, K(Key::X)),
        (Button::DPadRight, K(Key::T)),
    ],
};
/// Both oars can be pulled together while the thumbs work the sticks.
const SKIFF: Layout = Layout {
    throttle: Throttle::Triggers,
    shift: Some([Key::U, Key::O]),
    buttons: &[
        (Button::LeftTrigger, K(Key::J)),
        (Button::RightTrigger, K(Key::K)),
        (Button::West, K(Key::I)),
        (Button::East, K(Key::B)),
        (Button::South, K(Key::Space)),
        (Button::DPadUp, K(Key::Q)),
        (Button::DPadDown, K(Key::Z)),
        (Button::DPadLeft, K(Key::N)),
        (Button::DPadRight, K(Key::Y)),
    ],
};
/// On foot, and with the hands against a crate.
const FOOT: Layout = Layout {
    shift: None,
    throttle: Throttle::LeftStick,
    buttons: &[
        (Button::South, K(Key::Space)),
        (Button::East, K(Key::Q)),
        (Button::West, K(Key::G)),
        (Button::West, K(Key::B)),
        (Button::RightTrigger, K(Key::ShiftLeft)),
        (Button::LeftTrigger, K(Key::F)),
        (Button::LeftTrigger2, K(Key::I)),
        (Button::RightTrigger2, K(Key::T)),
        (Button::DPadLeft, K(Key::U)),
        (Button::DPadRight, K(Key::O)),
    ],
};
const BENCH: Layout = Layout {
    shift: None,
    throttle: Throttle::Triggers,
    buttons: &[
        (Button::South, K(Key::Space)),
        (Button::East, K(Key::Q)),
        (Button::West, K(Key::G)),
        (Button::RightTrigger, K(Key::ShiftLeft)),
    ],
};
/// It has more keys than a pad has buttons. The ramp, the tanks and "engines off" stay on the
/// keyboard.
const SHIP: Layout = Layout {
    shift: None,
    throttle: Throttle::LeftStick,
    buttons: &[
        (Button::RightTrigger2, K(Key::Space)),
        (Button::LeftTrigger2, K(Key::ShiftLeft)),
        (Button::LeftTrigger, K(Key::Z)),
        (Button::RightTrigger, K(Key::X)),
        (Button::South, K(Key::G)),
        (Button::East, K(Key::B)),
        (Button::West, K(Key::Q)),
        (Button::DPadUp, K(Key::T)),
        (Button::DPadDown, K(Key::N)),
        (Button::DPadLeft, K(Key::Comma)),
        (Button::DPadRight, K(Key::Period)),
    ],
};
/// In front of an experiment.
const HALL: Layout = Layout {
    shift: None,
    throttle: Throttle::None,
    buttons: &[
        (Button::South, K(Key::Space)),
        (Button::DPadLeft, K(Key::A)),
        (Button::DPadRight, K(Key::D)),
    ],
};
fn layout(card: &Card) -> &'static Layout {
    match card.key {
        "person" | "crate" => &FOOT,
        "lander" | "rocket" | "orbiter" => &SHIP,
        "skiff" => &SKIFF,
        "exhibit" => &HALL,
        _ if card.bench => &BENCH,
        _ => &DRIVE,
    }
}
/// As it is written on the pads of most players.
fn name(button: Button) -> &'static str {
    match button {
        Button::South => "A",
        Button::East => "B",
        Button::West => "X",
        Button::North => "Y",
        Button::LeftTrigger => "LB",
        Button::RightTrigger => "RB",
        Button::LeftTrigger2 => "LT",
        Button::RightTrigger2 => "RT",
        Button::Select => "Back",
        Button::Start => "Start",
        Button::LeftThumb => "Left stick in",
        Button::RightThumb => "Right stick in",
        Button::DPadUp => "D-pad up",
        Button::DPadDown => "D-pad down",
        Button::DPadLeft => "D-pad left",
        Button::DPadRight => "D-pad right",
        _ => "",
    }
}
impl Layout {
    /// All that its buttons do in this craft.
    fn lines(&self, card: &Card) -> impl Iterator<Item = (Button, Does)> {
        let fits = |does: Does| match does {
            K(key) if card.keys.contains(&key) => true,
            K(Key::F | Key::L | Key::X | Key::T) => {
                matches!(does, K(key) if card.switched_by(key))
            }
            K(Key::G) => card.is_person() || !card.hooks.is_empty(),
            K(Key::Q | Key::Z | Key::B | Key::ShiftLeft) => false,
            _ => true,
        };
        let all = move || self.buttons.iter().chain(ALWAYS).copied();
        let mine = move || all().filter(move |line| fits(line.1));
        (mine().enumerate())
            .filter(move |(i, line)| !mine().take(*i).any(|before| before.0 == line.0))
            .map(|(_, line)| line)
    }
    fn does(&self, card: &Card, button: Button) -> Option<Does> {
        self.lines(card).find(|l| l.0 == button).map(|l| l.1)
    }
    fn button(&self, card: &Card, does: Does) -> Option<&'static str> {
        if let Some([left, right]) = self.shift {
            if does == K(left) {
                return Some("Left stick left at idle");
            }
            if does == K(right) {
                return Some("Left stick right at idle");
            }
        }
        if does == K(Key::B) && rear_brake(card) {
            return Some("B + A");
        }
        self.lines(card).find(|l| l.1 == does).map(|l| name(l.0))
    }
}
/// Other craft use B for their own actions, including the cargo and the ship.
pub fn rear_brake(card: &Card) -> bool {
    card.keys.contains(&Key::B) && layout(card).does(card, Button::East) == Some(Zooms)
}
/// The same help as for the keys, with the buttons that do it. What no button does is left out.
pub fn help(card: &Card, keys: &[(&'static str, &'static str)]) -> Vec<(String, String)> {
    let layout = layout(card);
    let on = |key: &str| match (key, layout.throttle) {
        ("W S", Throttle::Triggers) => Some("Right trigger, left trigger"),
        ("W S", Throttle::LeftStick) => Some("Left stick up, down"),
        ("A D", Throttle::None) => Some("D-pad left, right"),
        ("A D", _) if layout.shift.is_some() => Some("Left stick under power"),
        ("A D", _) => Some("Left stick"),
        ("Shift", _) => layout.button(card, K(Key::ShiftLeft)),
        _ => layout.button(card, K(Key::from_name(key)?)),
    };
    let mut all: Vec<(String, String)> = vec![];
    // The lines of the craft come first. What a button does there it does nowhere else.
    let mut said = vec![];
    for (what, keys) in keys {
        // Four spaces stand between two keys, and a comma between what they do.
        let keys: Vec<_> = keys.split("    ").map(str::trim).collect();
        let mut parts: Vec<_> = what.split(", ").collect();
        if keys.len() == 1 {
            parts = vec![what];
        }
        if parts.len() != keys.len() {
            continue;
        }
        let both = parts.iter().zip(&keys);
        let (parts, buttons): (Vec<_>, Vec<_>) = both
            .filter_map(|(part, key)| Some((*part, on(key)?)))
            .filter(|line| !said.contains(&line.1))
            .unzip();
        said.extend(&buttons);
        if !parts.is_empty() {
            let pad = buttons.iter().map(|b| b.strip_prefix("D-pad "));
            let buttons = match pad.collect::<Option<Vec<_>>>() {
                Some(ways) => format!("D-pad {}", ways.join(", ")),
                None => buttons.join("    "),
            };
            all.push((parts.join(", "), buttons));
        }
    }
    all.push(("Look around".into(), "Right stick".into()));
    if layout.button(card, Nearer).is_some() {
        all.push(("Nearer, farther".into(), "D-pad up, down".into()));
    } else if let Some(hold) = layout.button(card, Zooms) {
        all.push(("Nearer, farther".into(), format!("{hold} and right stick")));
    }
    all
}

impl Gamepad {
    fn settings(&self) -> Settings {
        Settings {
            dead: self.dead,
            full: self.full,
            slack: self.slack,
            steers: self.steers,
            pulls: self.pulls,
            looks: self.looks,
            press: self.press,
            takes: self.takes,
            hands: self.hands,
        }
    }
}

#[derive(Default)]
pub struct Pads {
    input: pad::Pads<Does>,
    disabled: bool,
}

impl Pads {
    #[cfg(test)]
    pub fn queue(&mut self, event: Event) {
        self.input.queue(event);
    }
    pub fn here(&self) -> bool {
        !self.disabled && self.input.here()
    }
    pub fn held(&self) -> impl Iterator<Item = Key> {
        self.input.held().filter_map(|does| match does {
            K(key) => Some(key),
            _ => None,
        })
    }
    pub fn leads(&self) -> bool {
        self.input.leads()
    }
    /// Hold B with A to use the rear brake. B alone still zooms.
    pub fn handbrake(&self) -> bool {
        self.input.binding(Button::East) == Some(Zooms)
            && self.input.binding(Button::South) == Some(K(Key::Space))
    }
    pub fn drives(&self) -> bool {
        self.input.drives()
    }
    pub fn follows(&mut self, key: Key) {
        self.input.follows();
        if matches!(key, Key::Space | Key::B) {
            self.input.drive_button(false);
        }
    }
    pub fn release(&mut self, like: &Gamepad) {
        self.input.release(&like.settings());
        self.input.take_loss();
    }
    pub fn overlook(&mut self, like: &Gamepad) {
        self.input.overlook(&like.settings());
    }
    pub fn flicked(&self) -> bool {
        self.input.flicked()
    }
    pub fn clear_flicks(&mut self) {
        self.input.clear_flicks();
    }
    pub fn flicks(&self, keys: [f64; 2]) -> [f64; 2] {
        self.input.flicks(keys)
    }
}

impl Desk {
    /// A/D keeps its usual meaning. With either trigger down the stick
    /// steers the motor too. The swimmer still gets both movement axes.
    pub fn lean(&self) -> f64 {
        let c = &self.control;
        if layout(self.craft).shift.is_some()
            && self.pads.drives()
            && c.throttle == 0.
            && self.axes(false).steer == 0.
        {
            c.steer
        } else {
            0.
        }
    }

    pub fn feel(&mut self) {
        let like = &self.comfort.gamepad;
        if !like.enabled {
            self.pads.disabled = true;
            self.pads.overlook(like);
            self.released |= self.pads.input.take_loss();
            return;
        }
        self.pads.disabled = false;
        let settings = like.settings();
        loop {
            let card = self.craft;
            let layout = layout(card);
            let pressed = self.pads.input.next_press(
                layout.throttle,
                &settings,
                !self.paused || self.single_step,
                |button| layout.does(card, button),
            );
            self.released |= self.pads.input.take_loss();
            match pressed {
                Some(K(key)) => {
                    if key == Key::Space {
                        self.pads.input.drive_button(true);
                    }
                    self.press(key, false);
                }
                Some(_) => {}
                None => break,
            }
        }
    }

    /// The sticks after `elapsed` seconds of the player, when the keys have had their say.
    pub fn sticks(&mut self, elapsed: f64) {
        let like = &self.comfort.gamepad;
        if !like.enabled {
            return;
        }
        let settings = like.settings();
        let tapped = self.axes(true);
        let c = &mut self.control;
        [c.throttle, c.steer] = self.pads.input.grip(
            layout(self.craft).throttle,
            [c.throttle, c.steer],
            [tapped.throttle, tapped.steer],
            &settings,
            elapsed,
        );
        let [gas, back] = self.pads.input.triggers(&settings);
        if gas > 0. && back > 0. && self.pads.input.drives() && rear_brake(self.craft) {
            // The gas, and the rear brake against it.
            (c.throttle, c.handbrake) = (gas, true);
        }
        // After a frame that took long nobody wants to look elsewhere.
        let elapsed = elapsed.min(0.1);
        let [x, mut y] = self.pads.input.look(&settings);
        let holds = |does| self.pads.input.held().any(|binding| binding == does);
        let mut steps = f64::from(u8::from(holds(Nearer))) - f64::from(u8::from(holds(Farther)));
        if holds(Zooms) {
            steps += take(&mut y);
        }
        if x != 0. || y != 0. {
            let up = if like.inverted { -y } else { y };
            let fine = self.fine();
            let [aside, over] = [like.turns * x, like.tilts * up].map(|w| w * fine * elapsed);
            self.camera.turn(-aside, -over);
        }
        if steps != 0. {
            self.zoom(steps * like.zooms * elapsed);
        }
    }
}

pub struct Reader(pad::Reader);

impl Reader {
    pub fn open() -> Self {
        Self(pad::Reader::open())
    }
    pub fn forget(&mut self) {
        self.0.forget();
    }
    pub fn pass(&mut self, desk: &mut Desk, focused: bool) {
        let like = &desk.comfort.gamepad;
        desk.pads.disabled = !like.enabled;
        self.0.pass(
            &mut desk.pads.input,
            focused && like.enabled,
            &like.settings(),
        );
    }
}

#[cfg(test)]
#[path = "pad/tests.rs"]
mod tests;
