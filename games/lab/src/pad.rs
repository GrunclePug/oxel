//! Gamepads. A thread of its own reads them with `gilrs` and passes plain [`Event`]s on, and
//! [`Pads`] makes of these what the hands do, beside the keyboard. A button is a key of the
//! keyboard under another finger, so whatever a key can do, a button can. Which one is which
//! stands in the table below and nowhere else.
use crate::{craft::Card, drive::Desk, tuning::Gamepad};
use egui::Key;
use gilrs::{
    Axis as Named, Button, EventType, GilrsBuilder,
    ev::filter::{Filter, axis_dpad_to_button},
};
use std::{
    mem::take,
    sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    thread,
    time::{Duration, Instant, SystemTime},
};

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

/// What drives ahead and back, as W and S do. The left stick steers in any case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Throttle {
    /// The right one ahead, the left one back.
    Triggers,
    LeftStick,
    /// Nothing moves, and the left stick is of no use either.
    None,
}
struct Layout {
    throttle: Throttle,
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
/// On foot, and with the hands against a crate.
const FOOT: Layout = Layout {
    throttle: Throttle::LeftStick,
    buttons: &[
        (Button::South, K(Key::Space)),
        (Button::East, K(Key::Q)),
        (Button::West, K(Key::G)),
        (Button::West, K(Key::B)),
        (Button::RightTrigger, K(Key::ShiftLeft)),
        (Button::LeftTrigger, K(Key::F)),
        (Button::RightTrigger2, K(Key::T)),
    ],
};
const BENCH: Layout = Layout {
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
        self.lines(card).find(|l| l.1 == does).map(|l| name(l.0))
    }
}
/// The same help as for the keys, with the buttons that do it. What no button does is left out.
pub fn help(card: &Card, keys: &[(&'static str, &'static str)]) -> Vec<(String, String)> {
    let layout = layout(card);
    let on = |key: &str| match (key, layout.throttle) {
        ("W S", Throttle::Triggers) => Some("Right trigger, left trigger"),
        ("W S", Throttle::LeftStick) => Some("Left stick up, down"),
        ("A D", Throttle::None) => Some("D-pad left, right"),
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
    /// The left stick, the left and the right trigger were let go for the player. They count
    /// again once they have been at rest.
    waits: [bool; 3],
}
impl Known {
    fn new(pad: usize) -> Self {
        Self {
            pad,
            axes: [None; 6],
            left: [0.; 6],
            waits: [false; 3],
        }
    }
    fn at(&self) -> [f64; 6] {
        self.axes.map(Option::unwrap_or_default)
    }
    /// Whatever has come to rest counts again.
    fn rest(&mut self, like: &Gamepad) {
        let [x, y, _, _, left, right] = self.at();
        let moves = [
            x.hypot(y) > like.dead,
            left > like.slack,
            right > like.slack,
        ];
        for (waits, moves) in self.waits.iter_mut().zip(moves) {
            *waits &= moves;
        }
    }
    /// Whether a hand moves this axis, and it does not only tremble where it lies.
    fn moves(&self, axis: Axis, like: &Gamepad) -> bool {
        let (i, to) = (axis as usize, self.at()[axis as usize]);
        to.abs() > like.dead && (to - self.left[i]).abs() > like.takes
    }
    /// Throttle and steering, first as they lie and then as they count.
    fn reads(&self, throttle: Throttle, like: &Gamepad) -> [(f64, f64); 2] {
        let [x, y, _, _, left, right] = self.at();
        let [stick, l, r] = self.waits.map(|waits| if waits { 0. } else { 1. });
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
#[derive(Default)]
pub struct Pads {
    queue: Vec<Event>,
    known: Vec<Known>,
    /// The one that was used last.
    now: Option<usize>,
    /// Its buttons that are down, with what they did when they went down.
    down: Vec<(Button, Does)>,
    /// Throttle and steering.
    hands: [Hand; 2],
    /// The player used a pad last, and not the keys.
    leads: bool,
}

/// A stick or a trigger from the end of its dead zone, as a share of its way.
fn shape(x: f64, dead: f64, full: f64, curve: f64) -> f64 {
    let share = ((x.abs() - dead) / (full - dead)).clamp(0., 1.);
    share.powf(curve).copysign(x)
}
/// The same for a stick that goes any way and not along two axes.
fn round([x, y]: [f64; 2], dead: f64, full: f64, curve: f64) -> [f64; 2] {
    let long = x.hypot(y);
    if long <= dead {
        return [0.; 2];
    }
    let share = shape(long, dead, full, curve) / long;
    [x * share, y * share]
}

impl Pads {
    /// Whether there is any.
    pub fn here(&self) -> bool {
        !self.known.is_empty()
    }
    /// What happened since the last frame, in its order.
    pub fn queue(&mut self, event: Event) {
        self.queue.push(event);
    }
    /// The keys under the buttons that are down.
    pub fn held(&self) -> impl Iterator<Item = Key> {
        self.down.iter().filter_map(|(_, does)| match does {
            K(key) => Some(*key),
            _ => None,
        })
    }
    /// Whether the player used a pad last, and not the keys.
    pub fn leads(&self) -> bool {
        self.leads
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
    fn track(&mut self, Event { pad, what }: Event, like: &Gamepad) {
        if what == What::Goes {
            self.known.retain(|k| k.pad != pad);
            if self.now == Some(pad) {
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
            if to.abs() <= like.dead || first && other {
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
    pub fn release(&mut self, like: &Gamepad) {
        self.let_go();
        for known in &mut self.known {
            known.waits = [true; 3];
            known.rest(like);
        }
    }
    /// It happened while nobody played, so it only says where the pad is now.
    pub fn missed(&mut self, event: Event, like: &Gamepad) {
        self.track(event, like);
        let Event { pad, what } = event;
        let of = match what {
            What::Up(button) => {
                if self.now == Some(pad) {
                    self.down.retain(|d| d.0 != button);
                }
                return;
            }
            What::Moves(Axis::LeftX | Axis::LeftY, _) => 0,
            What::Moves(Axis::LeftTrigger, _) => 1,
            What::Moves(Axis::RightTrigger, _) => 2,
            _ => return,
        };
        if let Some(known) = self.known.iter_mut().find(|k| k.pad == pad) {
            known.waits[of] = true;
            known.rest(like);
        }
    }
    /// Nobody plays, but the pads go on.
    pub fn overlook(&mut self, like: &Gamepad) {
        let mut queue = take(&mut self.queue);
        for event in queue.drain(..) {
            self.track(event, like);
        }
        self.queue = queue;
        self.release(like);
    }
    /// Throttle and steering of keys and pad together. Whoever moved last has it. `keys` is
    /// what they say now, and `tapped` the same with those that are up again.
    fn grip(
        &mut self,
        reads: [(f64, f64); 2],
        keys: [f64; 2],
        tapped: [f64; 2],
        like: &Gamepad,
        elapsed: f64,
    ) -> [f64; 2] {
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
            let to = if hand.pad { value } else { keys[i] };
            if hand.pad != before {
                // To let go and to begin is meant as it is done.
                hand.gap = if hand.out == 0. { 0. } else { hand.out - to };
            }
            if to == 0. {
                hand.gap = 0.;
            }
            hand.gap *= (-elapsed / like.hands).exp();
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
    pub fn flicks(&self, keys: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|i| match &self.hands[i] {
            hand if hand.flick != 0. => hand.flick,
            hand if hand.pad => hand.out,
            _ => keys[i],
        })
    }
}

/// What the pad does at the desk. The keyboard asks for it in every frame.
impl Desk {
    /// Goes through what happened since the last frame.
    pub fn feel(&mut self) {
        let mut queue = take(&mut self.pads.queue);
        for event in queue.drain(..) {
            self.felt(event);
        }
        self.pads.queue = queue;
    }
    fn felt(&mut self, event: Event) {
        let like = self.comfort.gamepad.clone();
        let Event { pad, what } = event;
        let throttle = layout(self.craft).throttle;
        let known = self.pads.known(pad);
        let (from, reads) = known.map_or(([0.; 6], [(0., 0.); 2]), |k| {
            (k.at(), k.reads(throttle, &like))
        });
        self.pads.track(event, &like);
        match what {
            What::Comes | What::Goes => {}
            What::Down(button) => {
                self.pads.take(pad);
                self.button(button);
            }
            What::Up(button) => {
                if self.pads.now == Some(pad) {
                    self.pads.down.retain(|d| d.0 != button);
                }
            }
            What::Moves(axis, to) => {
                if self.pads.known(pad).is_some_and(|k| k.moves(axis, &like)) {
                    self.pads.take(pad);
                }
                // The first one needs no more than to leave its rest.
                let pads = &mut self.pads;
                pads.now = pads.now.or((to.abs() > like.slack).then_some(pad));
                if self.pads.now == Some(pad) {
                    self.moved(axis, from[axis as usize], to, reads);
                }
            }
        }
    }
    /// An axis of the pad in the hand went from one place to another.
    fn moved(&mut self, axis: Axis, from: f64, to: f64, before: [(f64, f64); 2]) {
        let like = &self.comfort.gamepad;
        let Some(known) = self.pads.hand() else {
            return;
        };
        let (now, waits) = (known.reads(layout(self.craft).throttle, like), known.waits);
        if !self.paused || self.single_step {
            for (hand, (now, before)) in self.pads.hands.iter_mut().zip(now.iter().zip(before)) {
                let begins = before.1 == 0. || hand.flick != 0.;
                if begins && now.1.abs() > hand.flick.abs() {
                    hand.flick = now.1;
                }
            }
        }
        let (button, waits) = match axis {
            Axis::LeftTrigger => (Button::LeftTrigger2, waits[1]),
            Axis::RightTrigger => (Button::RightTrigger2, waits[2]),
            _ => return,
        };
        let (press, up) = (like.press, 0.5 * like.press);
        if from < press && to >= press && !waits {
            self.button(button);
        } else if to < up {
            self.pads.down.retain(|d| d.0 != button);
        }
    }
    /// A button goes down.
    fn button(&mut self, button: Button) {
        let does = layout(self.craft).does(self.craft, button);
        let Some(does) = does.filter(|_| self.pads.down.iter().all(|d| d.0 != button)) else {
            return;
        };
        self.pads.down.push((button, does));
        if let K(key) = does {
            self.press(key, false);
        }
    }
    /// The sticks after `elapsed` seconds of the player, when the keys have had their say.
    pub fn sticks(&mut self, elapsed: f64) {
        let like = self.comfort.gamepad.clone();
        let tapped = self.axes(true);
        let c = &mut self.control;
        let known = self.pads.hand();
        let reads = known.map_or([(0., 0.); 2], |k| {
            k.reads(layout(self.craft).throttle, &like)
        });
        let at = known.map_or([0.; 6], Known::at);
        let (keys, tapped) = ([c.throttle, c.steer], [tapped.throttle, tapped.steer]);
        [c.throttle, c.steer] = self.pads.grip(reads, keys, tapped, &like, elapsed);

        // After a frame that took long nobody wants to look elsewhere.
        let elapsed = elapsed.min(0.1);
        let [_, _, x, y, ..] = at;
        let [x, mut y] = round([x, y], like.dead, like.full, like.looks);
        let holds = |does| self.pads.down.iter().any(|d| d.1 == does);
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

/// How long the thread waits for the next event.
const WAIT: Duration = Duration::from_millis(250);
/// And between two looks, on systems where `gilrs` does not wait.
const LOOK: Duration = Duration::from_millis(4);
/// So many events wait for a window that does not draw. Then the thread waits too.
const ROOM: usize = 256;

/// The thread that reads the pads. On some systems `gilrs` takes long to open or to answer, and
/// if it does not work at all the game goes on without.
pub struct Reader {
    /// Each with the time at which it happened, which may be long before it comes out here:
    /// what finds no room waits in the system.
    events: Receiver<(SystemTime, Event)>,
    /// What happened until then was not meant for the game.
    missed: SystemTime,
}
impl Reader {
    pub fn open() -> Self {
        let (tell, events) = sync_channel(ROOM);
        let thread = thread::Builder::new().name("lab-pads".into());
        if let Err(e) = thread.spawn(move || read(&tell)) {
            eprintln!("No gamepads: {e}");
        }
        Self::of(events)
    }
    fn of(events: Receiver<(SystemTime, Event)>) -> Self {
        Self {
            events,
            missed: SystemTime::now(),
        }
    }
    /// What happened until now does nothing, since the player was not in the game.
    pub fn forget(&mut self) {
        self.missed = SystemTime::now();
    }
    /// Passes on what happened since the last frame.
    pub fn pass(&mut self, desk: &mut Desk, focused: bool) {
        // Somebody may have set the clock back.
        let now = SystemTime::now();
        self.missed = if focused { self.missed.min(now) } else { now };
        loop {
            match self.events.try_recv() {
                Ok((time, event)) if time <= self.missed => {
                    desk.pads.missed(event, &desk.comfort.gamepad);
                }
                Ok((_, event)) => desk.pads.queue(event),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // It ended, and nobody will say that a trigger is let go.
                    if desk.pads.here() {
                        desk.pads = Pads::default();
                    }
                    break;
                }
            }
        }
        if !focused {
            desk.pads.overlook(&desk.comfort.gamepad);
        }
    }
}
/// Of an axis with a name of `gilrs`. Pads that it does not know have their triggers on Z, or
/// the right stick if there is no other one.
fn axis(named: Named, to: f64, has_right: bool) -> Option<(Axis, f64)> {
    Some(match named {
        Named::LeftStickX => (Axis::LeftX, to),
        Named::LeftStickY => (Axis::LeftY, to),
        Named::RightStickX => (Axis::RightX, to),
        Named::RightStickY => (Axis::RightY, to),
        Named::LeftZ if has_right => (Axis::LeftTrigger, 0.5 * (to + 1.)),
        Named::RightZ if has_right => (Axis::RightTrigger, 0.5 * (to + 1.)),
        Named::LeftZ => (Axis::RightX, to),
        // Down is ahead there.
        Named::RightZ => (Axis::RightY, -to),
        _ => return None,
    })
}
/// Some keyboards have a part for volume and sleep that calls itself a joystick.
fn plays(pad: &gilrs::Gamepad<'_>) -> bool {
    pad.axis_code(Named::LeftStickX).is_some() && pad.button_code(Button::South).is_some()
}
fn read(tell: &SyncSender<(SystemTime, Event)>) {
    // Dead zones are for the player to choose, so its filters stay out.
    let pads = GilrsBuilder::new()
        .with_default_filters(false)
        .set_update_state(false)
        .with_force_feedback(false)
        .build();
    let mut pads = match pads {
        Ok(pads) => pads,
        Err(e) => {
            eprintln!("No gamepads: {e}");
            return;
        }
    };
    for (id, _) in pads.gamepads().filter(|(_, pad)| plays(pad)) {
        let (pad, what) = (id.into(), What::Comes);
        if tell.send((SystemTime::now(), Event { pad, what })).is_err() {
            return;
        }
    }
    loop {
        let asked = Instant::now();
        let event = pads.next_event_blocking(Some(WAIT));
        let Some(event) = event.filter_ev(&axis_dpad_to_button, &mut pads) else {
            if asked.elapsed() < LOOK {
                thread::sleep(LOOK);
            }
            continue;
        };
        pads.update(&event);
        if !plays(&pads.gamepad(event.id)) {
            continue;
        }
        let trigger = |b| match b {
            Button::LeftTrigger2 => Some(Axis::LeftTrigger),
            Button::RightTrigger2 => Some(Axis::RightTrigger),
            _ => None,
        };
        let what = match event.event {
            EventType::Connected => Some(What::Comes),
            EventType::Disconnected => Some(What::Goes),
            EventType::ButtonPressed(b, _) if trigger(b).is_none() => Some(What::Down(b)),
            EventType::ButtonReleased(b, _) if trigger(b).is_none() => Some(What::Up(b)),
            // Also of one that is only on or off.
            EventType::ButtonChanged(b, to, _) => {
                trigger(b).map(|axis| What::Moves(axis, to.into()))
            }
            EventType::AxisChanged(named, to, _) => {
                let has_right = pads.gamepad(event.id).axis_code(Named::RightStickX);
                axis(named, to.into(), has_right.is_some()).map(|(axis, to)| What::Moves(axis, to))
            }
            _ => None,
        };
        let pad = event.id.into();
        if let Some(what) = what
            && tell.send((event.time, Event { pad, what })).is_err()
        {
            return;
        }
    }
}

#[cfg(test)]
#[path = "pad/tests.rs"]
mod tests;
