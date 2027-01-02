//! Gamepad events, analog response and handover between devices.
//!
//! Feed events from a [Reader] or queue them directly. Drain [Pads::next_press]
//! before sampling [Pads::grip]. Bindings are chosen by the caller on press
//! and stay with the button until release.
use std::collections::VecDeque;

mod reader;
pub use reader::Reader;

/// Physical buttons. Face buttons are named by their positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    South,
    East,
    North,
    West,
    C,
    Z,
    LeftTrigger,
    LeftTrigger2,
    RightTrigger,
    RightTrigger2,
    Select,
    Start,
    Mode,
    LeftThumb,
    RightThumb,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
}

/// Analog response. All distances are fractions of full travel.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Sticks are at rest within this radius.
    pub dead: f64,
    /// Radius at which the stick reaches full travel.
    pub full: f64,
    /// Trigger dead zone.
    pub slack: f64,
    /// Response exponents for left stick, triggers and right stick.
    pub steers: f64,
    pub pulls: f64,
    pub looks: f64,
    /// Threshold for a trigger to act as a button. It lets go halfway back.
    pub press: f64,
    /// How far an axis moves to take over from a held key.
    pub takes: f64,
    /// Time constant for a change of hands, in seconds.
    pub hands: f64,
}

impl Settings {
    /// Starting point for a pair of sticks and analogue triggers.
    pub const STANDARD: Self = Self {
        dead: 0.12,
        full: 0.95,
        slack: 0.04,
        steers: 1.5,
        pulls: 1.2,
        looks: 1.8,
        press: 0.5,
        takes: 0.1,
        hands: 0.1,
    };
}
impl Default for Settings {
    fn default() -> Self {
        Self::STANDARD
    }
}

/// What drives ahead and back, as W and S do. The left stick steers in any case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Throttle {
    /// The right one ahead, the left one back.
    Triggers,
    LeftStick,
    /// Nothing moves, and the left stick is of no use either.
    None,
}

/// Sticks go from -1 to 1, to the right and up, and triggers from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}
impl Axis {
    fn threshold(self, like: &Settings) -> f64 {
        match self {
            Self::LeftTrigger | Self::RightTrigger => like.slack,
            _ => like.dead,
        }
    }

    /// The axes of a stick must return to neutral together.
    fn group(self) -> usize {
        match self {
            Self::LeftX | Self::LeftY => 0,
            Self::LeftTrigger => 1,
            Self::RightTrigger => 2,
            Self::RightX | Self::RightY => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Comes,
    Goes,
    Down(Button),
    Up(Button),
    Moves(Axis, f64),
}
/// What happened to one of the pads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub pad: usize,
    pub what: What,
}

/// One that is plugged in.
struct Known {
    pad: usize,
    /// None until the first news of one.
    axes: [Option<f64>; 6],
    /// Where they lay when they were last at rest, or when the keys or another pad took over.
    left: [f64; 6],
    /// Left stick, each trigger and right stick wait for rest after a forced release.
    waits: [bool; 4],
}
impl Known {
    fn new(pad: usize) -> Self {
        Self {
            pad,
            axes: [None; 6],
            left: [0.; 6],
            waits: [false; 4],
        }
    }
    fn at(&self) -> [f64; 6] {
        self.axes.map(Option::unwrap_or_default)
    }
    /// Whatever has come to rest counts again.
    fn rest(&mut self, like: &Settings) {
        let [x, y, u, v, left, right] = self.at();
        let moves = [
            libm::hypot(x, y) > like.dead,
            left > like.slack,
            right > like.slack,
            libm::hypot(u, v) > like.dead,
        ];
        for (waits, moves) in self.waits.iter_mut().zip(moves) {
            *waits &= moves;
        }
    }
    /// Whether a hand moves this axis, and it does not only tremble where it lies.
    fn moves(&self, axis: Axis, like: &Settings) -> bool {
        let (i, to) = (axis as usize, self.at()[axis as usize]);
        to.abs() > axis.threshold(like) && (to - self.left[i]).abs() > like.takes
    }
    fn triggers(&self, like: &Settings) -> [f64; 2] {
        let [_, _, _, _, left, right] = self.at();
        let [_, l, r, _] = self.waits;
        [(right, r), (left, l)].map(|(x, waits)| {
            if waits {
                0.
            } else {
                shape(x, like.slack, 1., like.pulls)
            }
        })
    }
    /// Throttle and steering, first as they lie and then as they count.
    fn reads(&self, throttle: Throttle, like: &Settings) -> [(f64, f64); 2] {
        let [x, y, _, _, left, right] = self.at();
        let [stick, l, r, _] = self.waits.map(|waits| if waits { 0. } else { 1. });
        let (dead, full, curve) = (like.dead, like.full, like.steers);
        let pull = |x| shape(x, like.slack, 1., like.pulls);
        let way = round([x, y], dead, full, curve);
        match throttle {
            Throttle::Triggers => [
                (right - left, pull(right) * r - pull(left) * l),
                (-x, -shape(x, dead, full, curve) * stick),
            ],
            // +X is to the left of whoever drives.
            Throttle::LeftStick => [(y, way[1] * stick), (-x, -way[0] * stick)],
            Throttle::None => [(0., 0.); 2],
        }
    }
}
/// Throttle or steering, which keys and pad share.
#[derive(Clone, Copy, Default)]
struct Hand {
    /// The pad has it, and not the keys.
    pad: bool,
    /// Where the pad lay when it was last at rest or when the keys took over.
    left: f64,
    /// What the keys said last, with those that are up again.
    keys: f64,
    out: f64,
    /// What is left of the way from one to the other.
    gap: f64,
    /// The farthest that the pad went since the last tick, if it came from rest.
    flick: f64,
}
/// State of all connected pads. B is the action chosen by the caller.
pub struct Pads<B> {
    queue: VecDeque<Event>,
    known: Vec<Known>,
    /// The one that was used last.
    now: Option<usize>,
    /// Its buttons that are down, with what they did when they went down.
    down: Vec<(Button, B)>,
    /// Throttle and steering.
    hands: [Hand; 2],
    /// The player used a pad last, and not the keys.
    leads: bool,
    /// Pad that last drove, or None for keys. Looking around does not change it.
    driver: Option<usize>,
    /// An active device left while a tap could still be awaiting a tick.
    lost: bool,
}

impl<B> Default for Pads<B> {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            known: Vec::new(),
            now: None,
            down: Vec::new(),
            hands: [Hand::default(); 2],
            leads: false,
            driver: None,
            lost: false,
        }
    }
}

/// A stick or a trigger from the end of its dead zone, as a share of its way.
fn shape(x: f64, dead: f64, full: f64, curve: f64) -> f64 {
    if full <= dead {
        return if x.abs() <= dead { 0. } else { x.signum() };
    }
    let share = ((x.abs() - dead) / (full - dead)).clamp(0., 1.);
    libm::pow(share, curve).copysign(x)
}
/// The same for a stick that goes any way and not along two axes.
fn round([x, y]: [f64; 2], dead: f64, full: f64, curve: f64) -> [f64; 2] {
    let long = libm::hypot(x, y);
    if long <= dead {
        return [0.; 2];
    }
    let share = shape(long, dead, full, curve) / long;
    [x * share, y * share]
}

impl<B: Copy> Pads<B> {
    /// Whether there is any.
    pub fn here(&self) -> bool {
        !self.known.is_empty()
    }
    /// What happened since the last frame, in its order.
    pub fn queue(&mut self, event: Event) {
        if event.what == What::Goes {
            // The device left before we sampled it. Cancel its pending presses.
            self.queue.retain(|other| other.pad != event.pad);
        }
        self.queue.push_back(event);
    }
    /// Bindings of the buttons still held on the active device.
    pub fn held(&self) -> impl Iterator<Item = B> {
        self.down.iter().map(|(_, binding)| *binding)
    }
    /// The action bound when this button went down, while it is held.
    pub fn binding(&self, button: Button) -> Option<B> {
        self.down
            .iter()
            .find(|(b, _)| *b == button)
            .map(|&(_, action)| action)
    }
    /// Whether pending taps need to be dropped after losing the active pad or focus.
    pub fn take_loss(&mut self) -> bool {
        std::mem::take(&mut self.lost)
    }
    /// Whether the player used a pad last, and not the keys.
    pub fn leads(&self) -> bool {
        self.leads
    }
    /// Whether the last driving input came from a pad.
    pub fn drives(&self) -> bool {
        self.driver.is_some()
    }
    /// The game decides which buttons and keys count as driving.
    pub fn drive_button(&mut self, from_pad: bool) {
        self.driver = if from_pad { self.now } else { None };
    }
    /// The player uses the keys.
    pub fn follows(&mut self) {
        self.leads = false;
        if let Some(known) = self.known.iter_mut().find(|k| Some(k.pad) == self.now) {
            known.left = known.at();
        }
    }
    fn known(&self, pad: usize) -> Option<&Known> {
        self.known.iter().find(|k| k.pad == pad)
    }
    /// The one in the hand.
    fn hand(&self) -> Option<&Known> {
        self.known(self.now?)
    }
    /// Notes where a pad is, and does nothing with it.
    fn track(&mut self, Event { pad, what }: Event, like: &Settings) {
        if what == What::Goes {
            self.known.retain(|k| k.pad != pad);
            if self.driver == Some(pad) {
                self.driver = None;
            }
            if self.now == Some(pad) {
                // Once the keyboard leads, pending taps belong to it.
                self.lost |= self.leads;
                (self.now, self.leads) = (None, false);
                self.release(like);
            }
            return;
        }
        let i = self.known.iter().position(|k| k.pad == pad);
        let i = i.unwrap_or_else(|| {
            self.known.push(Known::new(pad));
            self.known.len() - 1
        });
        if let What::Moves(axis, to) = what {
            let other = self.now.is_some_and(|now| now != pad);
            let known = &mut self.known[i];
            let first = known.axes[axis as usize].replace(to).is_none();
            // A pad that lies there with a bent stick is no hand that takes over.
            if to.abs() <= axis.threshold(like) || first && other {
                known.left[axis as usize] = to;
            }
            known.rest(like);
        }
    }
    /// The player takes this pad in the hand.
    fn take(&mut self, pad: usize) {
        self.leads = true;
        if self.now == Some(pad) {
            return;
        }
        if let Some(old) = self.known.iter_mut().find(|k| Some(k.pad) == self.now) {
            old.left = old.at();
        }
        let out = self.hands.map(|h| h.out);
        self.let_go();
        self.now = Some(pad);
        // The craft does not know that it is another one.
        for (hand, out) in self.hands.iter_mut().zip(out) {
            hand.out = out;
        }
    }
    fn let_go(&mut self) {
        self.down.clear();
        // A key that stays down is no news to the next pad.
        self.hands = self.hands.map(|Hand { keys, .. }| Hand {
            keys,
            ..Hand::default()
        });
    }
    /// Lets everything go. What is still pulled then counts no more until it has been let go
    /// for real, on every pad.
    pub fn release(&mut self, like: &Settings) {
        self.let_go();
        for known in &mut self.known {
            known.left = known.at();
            known.waits = [true; 4];
            known.rest(like);
        }
    }
    /// It happened while nobody played, so it only says where the pad is now.
    pub fn missed(&mut self, event: Event, like: &Settings) {
        if event.what == What::Goes {
            self.queue.retain(|other| other.pad != event.pad);
        }
        self.track(event, like);
        let Event { pad, what } = event;
        let of = match what {
            What::Up(button) => {
                if self.now == Some(pad) {
                    self.down.retain(|d| d.0 != button);
                }
                return;
            }
            What::Moves(axis, _) => axis.group(),
            _ => return,
        };
        if let Some(known) = self.known.iter_mut().find(|k| k.pad == pad) {
            known.waits[of] = true;
            known.rest(like);
        }
    }
    /// Nobody plays, but the pads go on.
    pub fn overlook(&mut self, like: &Settings) {
        while let Some(event) = self.queue.pop_front() {
            self.track(event, like);
        }
        self.lost |= self.leads;
        self.now = None;
        self.driver = None;
        self.leads = false;
        self.release(like);
    }
    /// Drain events up to the next bound button. Dispatch it before continuing,
    /// since the binding or pause state may change as a result.
    pub fn next_press(
        &mut self,
        throttle: Throttle,
        like: &Settings,
        running: bool,
        bind: impl Fn(Button) -> Option<B>,
    ) -> Option<B> {
        while let Some(event) = self.queue.pop_front() {
            if let Some(button) = self.update(event, throttle, like, running)
                && self.down.iter().all(|d| d.0 != button)
                && let Some(action) = bind(button)
            {
                self.down.push((button, action));
                return Some(action);
            }
        }
        None
    }
    fn update(
        &mut self,
        event: Event,
        throttle: Throttle,
        like: &Settings,
        running: bool,
    ) -> Option<Button> {
        let Event { pad, what } = event;
        let (before, reads) = self.known(pad).map_or(([0.; 6], [(0., 0.); 2]), |k| {
            (k.at(), k.reads(throttle, like))
        });
        self.track(event, like);
        match what {
            What::Comes | What::Goes => {}
            What::Down(button) => {
                self.take(pad);
                return Some(button);
            }
            What::Up(button) if self.now == Some(pad) => self.down.retain(|d| d.0 != button),
            What::Up(_) => {}
            What::Moves(axis, to) => {
                let source = self.known(pad)?;
                if source.waits[axis.group()] {
                    return None;
                }
                if source.moves(axis, like) {
                    self.take(pad);
                }
                // Track even a resting stick before the keyboard takes over.
                // A small drift across its dead zone must not steal a held key.
                self.now = self.now.or((to.abs() > like.slack).then_some(pad));
                if self.now != Some(pad) {
                    return None;
                }
                let known = self.hand()?;
                let (now, waits) = (known.reads(throttle, like), known.waits);
                if running {
                    for (hand, (now, was)) in self.hands.iter_mut().zip(now.iter().zip(reads)) {
                        let begins = was.1 == 0. || hand.flick != 0.;
                        if begins && now.1.abs() > hand.flick.abs() {
                            hand.flick = now.1;
                            self.leads |= hand.keys == 0.;
                        }
                    }
                }
                let (button, waits) = match axis {
                    Axis::LeftTrigger => (Button::LeftTrigger2, waits[1]),
                    Axis::RightTrigger => (Button::RightTrigger2, waits[2]),
                    _ => return None,
                };
                if before[axis as usize] < like.press && to >= like.press && !waits {
                    return Some(button);
                }
                if to < 0.5 * like.press {
                    self.down.retain(|d| d.0 != button);
                }
            }
        }
        None
    }
    /// Right stick after the radial dead zone and the look curve.
    pub fn look(&self, like: &Settings) -> [f64; 2] {
        let Some(known) = self.hand().filter(|k| !k.waits[3]) else {
            return [0.; 2];
        };
        let [_, _, x, y, ..] = known.at();
        round([x, y], like.dead, like.full, like.looks)
    }
    /// Throttle and steering of keys and pad together. Whoever moved last has it. `keys` is
    /// what they say now, and `tapped` the same with those that are up again.
    pub fn grip(
        &mut self,
        throttle: Throttle,
        keys: [f64; 2],
        tapped: [f64; 2],
        like: &Settings,
        elapsed: f64,
    ) -> [f64; 2] {
        let reads = self
            .hand()
            .map_or([(0., 0.); 2], |k| k.reads(throttle, like));
        for (i, hand) in self.hands.iter_mut().enumerate() {
            let ((at, value), before) = (reads[i], hand.pad);
            let pressed = tapped[i] != 0. && tapped[i] != hand.keys;
            hand.keys = tapped[i];
            if pressed {
                (hand.pad, hand.left) = (false, at);
            } else if value != 0. {
                // A stick that lies somewhere trembles, and that is no hand that takes over.
                let free = keys[i] == 0. && hand.left == 0.;
                hand.pad |= free || (at - hand.left).abs() > like.takes;
            }
            if value == 0. {
                // Beside a key that is down it counts from where it lies now.
                hand.left = if keys[i] == 0. { 0. } else { at };
                hand.pad = false;
            }
            if pressed {
                self.driver = None;
            } else if hand.pad && !before || hand.flick != 0. {
                self.driver = self.now;
            }
            let to = if hand.pad { value } else { keys[i] };
            if hand.pad != before {
                // To let go and to begin is meant as it is done.
                hand.gap = if hand.out == 0. { 0. } else { hand.out - to };
            }
            if to == 0. {
                hand.gap = 0.;
            }
            if like.hands > 0. {
                hand.gap *= libm::exp(-elapsed / like.hands);
            } else {
                hand.gap = 0.;
            }
            if hand.gap.abs() < 1e-3 {
                hand.gap = 0.;
            }
            hand.out = to + hand.gap;
            if !hand.pad && keys[i] != 0. {
                hand.flick = 0.;
            }
        }
        self.hands.map(|h| h.out)
    }
    /// Whether a stick or a trigger left its rest since the last tick.
    pub fn flicked(&self) -> bool {
        self.hands.iter().any(|h| h.flick != 0.)
    }
    pub fn clear_flicks(&mut self) {
        for hand in &mut self.hands {
            hand.flick = 0.;
        }
    }
    /// What a tick has to see of throttle and steering, where the keys that were tapped say this.
    /// How far the right and the left trigger are pulled, each by itself.
    pub fn triggers(&self, like: &Settings) -> [f64; 2] {
        self.hand().map_or([0.; 2], |k| k.triggers(like))
    }
    pub fn flicks(&self, keys: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|i| match &self.hands[i] {
            hand if hand.flick != 0. => hand.flick,
            hand if hand.pad => hand.out,
            _ => keys[i],
        })
    }
}

#[cfg(test)]
mod tests;
