//! Numbers, switches and choices that shape behaviour and can be turned while the game
//! runs.
//!
//! [`params!`](crate::params!) declares a struct together with what a menu has to know of its
//! fields. A field with a name in quotes is a parameter, one without is plain data:
//!
//! ```
//! use oxel_systems::{params, params::*};
//!
//! params! {
//!     /// An engine.
//!     #[derive(Clone, Debug, PartialEq)]
//!     pub struct Engine {
//!         /// At the crank, with the throttle wide open.
//!         pub power: f64 = 110e3, "power" [5e3..=2e6, unit::KILOWATT];
//!         /// Of crank and flywheel. The third part is the step of a menu.
//!         pub inertia: f64 = 0.25, "inertia" [0.01..=10., "kg m²", 0.01];
//!         /// Starts by itself after it stalled.
//!         pub helps: bool = true, "restarts by itself";
//!         /// What it burns.
//!         pub fuel: Fuel = Fuel::Petrol, "fuel";
//!         /// Turns so far.
//!         pub turns: f64 = 0.;
//!     }
//! }
//! params! {
//!     #[derive(Debug)]
//!     pub enum Fuel { Petrol = "petrol", Diesel = "diesel" }
//! }
//! params! {
//!     #[derive(Clone, Debug, PartialEq)]
//!     pub struct Boat {
//!         /// Both are alike.
//!         pub engine: Engine = Engine::default(), "engine";
//!         /// Of the hull without a load.
//!         pub mass: f64 = 3200., "mass" [500.0..=20e3, "kg"];
//!     }
//! }
//!
//! // Its system owns it. To read one costs what a field costs.
//! let mut boat = Tuned::new(Boat::default());
//! assert_eq!(boat.engine.power, 110e3);
//!
//! // Somebody turns it between two ticks.
//! let faults = Order::Set("engine/power".into(), Value::Number(1e6)).obey(&mut boat);
//! assert!(faults.is_empty() && boat.engine.power == 1e6);
//! // The system asks before each step whether to derive anew what hangs on them.
//! let mut seen = 0;
//! assert!(boat.news(&mut seen) && !boat.news(&mut seen));
//!
//! // What differs from how it was made is a configuration.
//! let strong = Configuration::of("strong", &mut boat);
//! assert_eq!(strong.json(), r#"{
//!   "name": "strong",
//!   "values": {
//!     "engine/power": 1000000.0
//!   }
//! }"#);
//!
//! // A menu shows this.
//! let mut board = Board::default();
//! board.read(&mut boat);
//! let row = board.search("eng pow").next().unwrap();
//! assert_eq!(row.to_string(), "1000 kW");
//! assert_eq!(row.spec.help(), "At the crank, with the throttle wide open.");
//! ```
//!
//! A number has to say its range, or it does not compile:
//! ```compile_fail
//! oxel_systems::params! {
//!     pub struct Engine {
//!         /// At the crank.
//!         pub power: f64 = 110e3, "power";
//!     }
//! }
//! ```
//!
//! Whoever holds several systems implements [`Params`] and gives each a group. Then the
//! whole game is one tree, and the path to a parameter goes through it:
//!
//! ```
//! # use oxel_systems::params::*;
//! # struct Craft { key: &'static str, parts: Box<dyn Params> }
//! struct Game { fleet: Vec<Craft> }
//! impl Params for Game {
//!     fn params(&mut self, to: &mut Walk<'_>) {
//!         for craft in &mut self.fleet {
//!             to.group(craft.key, |to| craft.parts.params(to));
//!         }
//!     }
//! }
//! ```
//!
//! Parameters in a port of a [`Graph`](crate::Graph) are led to by
//! [`Graph::params`](crate::Graph::params), so that nobody wakes up because a menu looks:
//!
//! ```
//! # use oxel_systems::{Graph, Port, Time, params, params::*};
//! # params! {
//! #     #[derive(Clone, Debug, PartialEq)]
//! #     pub struct Kite { /// Of cloth.
//! #         pub area: f64 = 8., "area" [1.0..=30., "m²"]; }
//! # }
//! struct Sky { place: Graph, kite: Port<Tuned<Kite>> }
//! impl Params for Sky {
//!     fn params(&mut self, to: &mut Walk<'_>) {
//!         to.group("kite", |to| self.place.params(&self.kite, to));
//!     }
//! }
//! let mut place = Graph::new(Time(0));
//! // Its name, its unit and what is in it. `PartialEq` tells its readers what is new.
//! let kite = place.port("kite", "", Tuned::new(Kite::default()));
//! let mut sky = Sky { place, kite };
//! assert!(Order::Set("kite/area".into(), Value::Number(12.)).obey(&mut sky).is_empty());
//! ```
//!
//! A save of the graph holds the parameters. What is plain data beside them, and what they
//! were made with, has to be there already when it loads.
//!
//! A shader reads them by the same names, see [`shader`].
//!
//! Names are for good: configurations and replays hold them. A game that has to change one
//! says so in a list for [`moved`], and old files go on working. Names are in
//! lower case, and a menu uses them as labels too. Values are in SI everywhere but on the
//! screen.
mod layers;
pub mod shader;
use crate::{Keep, Tape};
pub use layers::{Layer, Scope, Values, World};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use std::{
    collections::BTreeMap,
    fmt::{self, Display, Write},
    ops::{Deref, RangeInclusive},
};

/// What a parameter holds. A choice goes by the name of what is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Value<S = &'static str> {
    Switch(bool),
    Number(f64),
    Choice(S),
}
impl Value {
    fn owned(self) -> Value<String> {
        match self {
            Self::Switch(on) => Value::Switch(on),
            Self::Number(x) => Value::Number(x),
            Self::Choice(name) => Value::Choice(name.into()),
        }
    }
}
impl<S> Value<S> {
    /// A number so many times as large. Nothing else can be.
    #[must_use]
    pub fn times(self, by: f64) -> Self {
        match self {
            Self::Number(x) => Self::Number(x * by),
            other => other,
        }
    }
}

/// From JSON, and with all bits of a number, which `serde_json` rounds twice by itself. What
/// is none of the three becomes a choice that fits nowhere, so that the rest of a file holds.
impl<'de> Deserialize<'de> for Value<String> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let raw = Box::<RawValue>::deserialize(from)?;
        let text = raw.get();
        Ok(match (text, text.parse()) {
            (_, Ok(x)) => Self::Number(x),
            ("true" | "false", _) => Self::Switch(text == "true"),
            _ => Self::Choice(serde_json::from_str(text).unwrap_or_else(|_| text.to_owned())),
        })
    }
}

/// How a number is shown: its sign, and how much one of it is in SI. With `one` you get steps
/// and differences. A value goes through [`shown`](Self::shown) and [`si`](Self::si), since
/// 0 °C is not 0 K.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub sign: &'static str,
    pub one: f64,
}
impl Unit {
    /// A value in SI as people read it.
    pub fn shown(self, si: f64) -> f64 {
        (si - self.zero()) / self.one
    }
    /// A value in SI from what people type.
    pub fn si(self, shown: f64) -> f64 {
        shown * self.one + self.zero()
    }
    /// Its 0 in SI. Only temperatures have one of their own.
    fn zero(self) -> f64 {
        if self.sign == unit::CELSIUS.sign {
            unit::celsius(0.)
        } else {
            0.
        }
    }
    /// What people type who search for it.
    fn words(self) -> &'static str {
        match self.sign {
            "rev/min" => "rpm",
            "°C" => "celsius degrees",
            "°" => "degrees",
            "°/s" => "degrees per second",
            "%" => "percent",
            "km/h" => "kmh kph",
            "m²" => "m2 square metres",
            "m³" => "m3 cubic metres",
            _ => "",
        }
    }
}
/// Units that differ from SI. One of SI is given by its sign alone, `"kg"`.
pub mod unit {
    use super::Unit;
    use std::f64::consts::PI;
    const fn of(sign: &'static str, one: f64) -> Unit {
        Unit { sign, one }
    }
    /// The value itself is in K, `celsius(90.)`. A difference has the unit `"K"`.
    pub const CELSIUS: Unit = of("°C", 1.);
    /// K of a temperature in °C.
    pub const fn celsius(t: f64) -> f64 {
        t + 273.15
    }
    pub const PERCENT: Unit = of("%", 0.01);
    pub const DEGREE: Unit = of("°", PI / 180.);
    pub const DEGREE_PER_SECOND: Unit = of("°/s", DEGREE.one);
    pub const RPM: Unit = of("rev/min", PI / 30.);
    pub const KMH: Unit = of("km/h", 1. / 3.6);
    pub const MILLIMETRE: Unit = of("mm", 1e-3);
    pub const CENTIMETRE: Unit = of("cm", 1e-2);
    pub const KILOMETRE: Unit = of("km", 1e3);
    pub const LITRE: Unit = of("L", 1e-3);
    pub const KILOWATT: Unit = of("kW", 1e3);
    pub const KILONEWTON: Unit = of("kN", 1e3);
    pub const KILOPASCAL: Unit = of("kPa", 1e3);
    pub const BAR: Unit = of("bar", 1e5);
}

/// What never changes about a parameter. [`params!`](crate::params!) writes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    /// Its name in its group, and its label.
    pub name: &'static str,
    /// Of a number, in SI.
    pub range: [f64; 2],
    pub unit: Unit,
    step: f64,
    help: &'static str,
}
impl Spec {
    #[doc(hidden)]
    pub const fn new(name: &'static str, help: &'static str) -> Self {
        Self {
            name,
            range: [f64::NEG_INFINITY, f64::INFINITY],
            unit: Unit { sign: "", one: 1. },
            step: 0.,
            help,
        }
    }
    #[doc(hidden)]
    pub const fn within(mut self, range: &RangeInclusive<f64>) -> Self {
        assert!(*range.start() <= *range.end(), "a range from low to high");
        self.range = [*range.start(), *range.end()];
        self
    }
    #[doc(hidden)]
    pub const fn shown(mut self, unit: Unit, step: f64) -> Self {
        (self.unit, self.step) = (unit, step);
        self
    }
    /// What it does, in a sentence.
    pub fn help(&self) -> &'static str {
        self.help.trim_start()
    }
    /// Whether a number lies in the range. The end of it, as an `f32` has it, does.
    fn holds(&self, x: f64) -> bool {
        let hair = f64::from(f32::EPSILON) * x.abs();
        (self.range[0] - hair..=self.range[1] + hair).contains(&x)
    }
    /// The range covers so much that a slider should go by factors.
    pub fn wide(&self) -> bool {
        let [low, high] = self.range;
        low > 0. && high >= 100. * low && self.unit.zero() == 0.
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Number,
    /// A number that counts something.
    Whole,
    Switch,
    /// One of these.
    Choice(&'static [&'static str]),
}
/// One parameter as it stands. `path` leads to it from the top, `boat/engine/power`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row<P = String> {
    pub path: P,
    pub spec: &'static Spec,
    pub kind: Kind,
    pub now: Value,
    /// As it was made. A pickup and a truck may share a struct and differ in this.
    pub made: Value,
}
impl<P> Row<P> {
    pub fn differs(&self) -> bool {
        self.now != self.made
    }
    fn options(&self) -> &'static [&'static str] {
        match self.kind {
            Kind::Choice(names) => names,
            _ => &[],
        }
    }
    /// How large it was made, where that says something: not for 0, nor on a scale whose zero
    /// lies elsewhere.
    fn size(&self) -> Option<f64> {
        match self.made {
            Value::Number(made) if made != 0. && self.spec.unit.zero() == 0. => Some(made.abs()),
            _ => None,
        }
    }
    /// The part of the range that a slider needs, in SI. The whole range is for typing.
    pub fn usual(&self) -> [f64; 2] {
        let [low, high] = self.spec.range;
        self.size()
            .map(|size| 5. * size)
            .map_or([low, high], |far| [low.max(-far), high.min(far)])
    }
    /// A sensible step for a number, in SI: the one it was given, or 1, 2 or 5 of some
    /// decimal place, about a hundredth of what it was made with.
    pub fn step(&self) -> f64 {
        if !matches!(self.made, Value::Number(_)) {
            return 1.;
        }
        if self.kind == Kind::Whole {
            return self.spec.step.round().max(1.);
        }
        if self.spec.step > 0. {
            return self.spec.step;
        }
        let [low, high] = self.spec.range;
        let size = self.size().unwrap_or(high - low);
        let near = 0.01 * (size / self.spec.unit.one).abs();
        if !near.is_normal() {
            return self.spec.unit.one;
        }
        let ten = 10f64.powf(near.log10().floor());
        let lead = [1., 2., 5.].into_iter().rfind(|n| n * ten <= near * 1.001);
        lead.unwrap_or(1.) * ten * self.spec.unit.one
    }
    /// Digits behind the point that its step needs, in the unit it is shown in.
    pub fn decimals(&self) -> usize {
        let step = self.step() / self.spec.unit.one;
        let first = (-(step.log10() + 1e-9).floor()).clamp(0., 12.) as usize;
        let whole = |digits: &usize| {
            let n = step * 10f64.powi(*digits as i32);
            (n - n.round()).abs() < 1e-6 * n
        };
        // A step of 0.25 needs two.
        (first..first + 3).find(whole).unwrap_or(first)
    }
    /// The value, if it can hold it, whatever its range.
    pub fn fits(&self, to: &Value<String>) -> Option<Value> {
        match (self.now, to) {
            (Value::Switch(_), Value::Switch(on)) => Some(Value::Switch(*on)),
            (Value::Number(_), Value::Number(x)) if x.is_finite() => Some(Value::Number(*x)),
            (Value::Choice(_), Value::Choice(name)) => {
                let known = self.options().iter().find(|o| *o == name);
                known.map(|&o| Value::Choice(o))
            }
            _ => None,
        }
    }
}
/// The value with its unit, as exact as its step.
impl<P> Display for Row<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.now {
            Value::Switch(on) => f.write_str(if on { "on" } else { "off" }),
            Value::Choice(name) => f.write_str(name),
            Value::Number(x) => {
                let (unit, digits) = (self.spec.unit, self.decimals());
                let ten = 10f64.powi(digits as i32);
                // Nothing shows as -0.
                let shown = (unit.shown(x) * ten).round() / ten + 0.;
                write!(f, "{shown:.digits$}")?;
                match unit.sign {
                    "" | "°" | "%" => f.write_str(unit.sign),
                    sign => write!(f, " {sign}"),
                }
            }
        }
    }
}

/// Whatever holds parameters: a [`Tuned`] struct, or something with several of those.
pub trait Params {
    /// Leads the walk past all of them, always in the same order.
    fn params(&mut self, to: &mut Walk<'_>);
}

/// Somebody on the way past the parameters, who sees each and may turn it.
pub struct Walk<'a> {
    path: &'a mut String,
    /// Where they want to go. They leave out what does not lie there.
    only: &'a str,
    turned: usize,
    each: &'a mut dyn FnMut(Row<&str>) -> Option<Value>,
}
/// Whether `path` is `top` or lies below it.
fn below(path: &str, top: &str) -> bool {
    let rest = path.strip_prefix(top);
    top.is_empty() || rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}
impl Walk<'_> {
    /// All that `inside` shows has this name before its own.
    pub fn group(&mut self, name: impl Display, inside: impl FnOnce(&mut Self)) {
        let was = self.path.len();
        let slash = if was == 0 { "" } else { "/" };
        write!(self.path, "{slash}{name}").expect("a string takes everything");
        if below(self.path, self.only) || below(self.only, self.path) {
            inside(self);
        }
        self.path.truncate(was);
    }
    fn meet(&mut self, spec: &'static Spec, kind: Kind, [now, made]: [Value; 2]) -> Option<Value> {
        if !below(self.path, self.only) {
            return None;
        }
        let row = Row {
            path: self.path.as_str(),
            spec,
            kind,
            now,
            made,
        };
        (self.each)(row)
    }
    fn put<T: PartialEq>(&mut self, now: &mut T, new: T) {
        self.turned += usize::from(*now != new);
        *now = new;
    }
    /// How many it has turned so far.
    pub(crate) fn turned(&self) -> usize {
        self.turned
    }
}
fn walk(
    root: &mut dyn Params,
    path: &mut String,
    only: &str,
    each: &mut dyn FnMut(Row<&str>) -> Option<Value>,
) {
    path.clear();
    root.params(&mut Walk {
        path,
        only,
        turned: 0,
        each,
    });
}

/// What can be a parameter, or a group of them, by its type alone.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no switch, choice or group of parameters",
    note = "a number needs its range: `\"name\" [0.0..=1., \"unit\"]`"
)]
pub trait Part {
    fn walk(&mut self, made: &Self, spec: &'static Spec, to: &mut Walk<'_>);
}
/// A number, or several with one range.
pub trait Ranged {
    fn walk(&mut self, made: &Self, spec: &'static Spec, to: &mut Walk<'_>);
}
macro_rules! numbers { ($kind:ident $fit:path: $($t:ty)*) => { $(impl Ranged for $t {
    fn walk(&mut self, made: &Self, spec: &'static Spec, to: &mut Walk<'_>) {
        let both = [*self, *made].map(|x| Value::Number(x as f64));
        if let Some(Value::Number(x)) = to.meet(spec, Kind::$kind, both) {
            to.put(self, $fit(x) as $t);
        }
    }
})* } }
numbers!(Number f64::from: f64 f32);
numbers!(Whole f64::round: i32 u8 u32 u64 usize);
impl Part for bool {
    fn walk(&mut self, made: &Self, spec: &'static Spec, to: &mut Walk<'_>) {
        if let Some(Value::Switch(on)) =
            to.meet(spec, Kind::Switch, [*self, *made].map(Value::Switch))
        {
            to.put(self, on);
        }
    }
}
/// The first one is `1`.
impl<T: Ranged, const N: usize> Ranged for [T; N] {
    fn walk(&mut self, made: &Self, spec: &'static Spec, to: &mut Walk<'_>) {
        for (i, (now, made)) in self.iter_mut().zip(made).enumerate() {
            to.group(i + 1, |to| now.walk(made, spec, to));
        }
    }
}
impl<T: Part, const N: usize> Part for [T; N] {
    fn walk(&mut self, made: &Self, spec: &'static Spec, to: &mut Walk<'_>) {
        for (i, (now, made)) in self.iter_mut().zip(made).enumerate() {
            to.group(i + 1, |to| now.walk(made, spec, to));
        }
    }
}
/// For [`params!`](crate::params!): one of several names.
#[doc(hidden)]
pub fn choose<T: Copy + PartialEq>(
    now: &mut T,
    made: &T,
    (all, names): (&[T], &'static [&'static str]),
    spec: &'static Spec,
    to: &mut Walk<'_>,
) {
    let name = |x: &T| {
        let i = all.iter().position(|a| a == x);
        Value::Choice(names[i.expect("the list has every one")])
    };
    if let Some(Value::Choice(new)) = to.meet(spec, Kind::Choice(names), [name(now), name(made)])
        && let Some(i) = names.iter().position(|n| *n == new)
    {
        to.put(now, all[i]);
    }
}

/// Parameters in the hands of the system that reads them, with the values that they were
/// made with.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Tuned<T> {
    now: T,
    made: T,
    stamp: u64,
}
impl<T: Part + Clone> Tuned<T> {
    pub fn new(made: T) -> Self {
        Self {
            now: made.clone(),
            made,
            stamp: 0,
        }
    }
}
impl<T> Tuned<T> {
    /// Whether some of them were turned since you asked last. Ask before each step, derive
    /// anew what hangs on them, and keep `seen`, 0 at first, beside it.
    pub fn news(&self, seen: &mut u64) -> bool {
        std::mem::replace(seen, self.stamp) != self.stamp
    }
    pub fn made(&self) -> &T {
        &self.made
    }
}
impl<T> Deref for Tuned<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.now
    }
}
impl<T: Part> Params for Tuned<T> {
    fn params(&mut self, to: &mut Walk<'_>) {
        static TOP: Spec = Spec::new("", "");
        let was = to.turned;
        self.now.walk(&self.made, &TOP, to);
        self.stamp += u64::from(to.turned != was);
    }
}
impl<T: Part + Send + Sync + 'static> Keep for Tuned<T> {
    fn keep(&mut self, tape: &mut Tape) {
        walk(self, &mut String::new(), "", &mut |row| {
            Some(match row.now {
                Value::Number(mut x) => {
                    x.keep(tape);
                    Value::Number(x)
                }
                Value::Switch(mut on) => {
                    on.keep(tape);
                    Value::Switch(on)
                }
                Value::Choice(name) => {
                    let at = row.options().iter().position(|o| *o == name);
                    let mut at = at.expect("the list has every one");
                    at.keep(tape);
                    Value::Choice(row.options().get(at).copied().unwrap_or(name))
                }
            })
        });
        // Whoever has derived something from them goes on where they were.
        self.stamp.keep(tape);
    }
}

/// What somebody wants turned. A game takes them between two ticks, and a replay holds them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Order {
    /// The parameter at a path, in SI. All of them, if several things have the same path.
    Set(String, Value<String>),
    /// The one at this path or all below it back to how they were made. `""` is everything.
    Reset(String),
    /// Everything to how a configuration has it.
    Load(Configuration),
    /// Only what a configuration names, and the rest stays. `Reset("boat")` before it gives
    /// the boat of somebody else as they have it.
    Add(Configuration),
}
/// Why an order was not followed to the letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Unknown,
    /// Another kind of value than it holds, or a choice that it does not offer.
    Unfit,
    /// It stands at the end of its range now.
    Beyond,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub path: String,
    pub why: Why,
}
impl Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self.why {
            Why::Unknown => "there is no such parameter",
            Why::Unfit => "it cannot hold this value",
            Why::Beyond => "the value was beyond its range and is at the end of it now",
        };
        write!(f, "{}: {why}", self.path)
    }
}
impl std::error::Error for Fault {}
impl Order {
    /// Does it at once, so call it between two ticks. What did not fit is in the list, and
    /// everything else holds.
    #[must_use]
    pub fn obey(&self, root: &mut dyn Params) -> Vec<Fault> {
        match self {
            Self::Set(path, value) => {
                let one = BTreeMap::from([(path.clone(), value.clone())]);
                turn(root, path, &one, false)
            }
            Self::Reset(path) => {
                let mut met = path.is_empty();
                walk(root, &mut String::new(), path, &mut |row| {
                    met = true;
                    Some(row.made)
                });
                let fault = || Fault {
                    path: path.clone(),
                    why: Why::Unknown,
                };
                (!met).then(fault).into_iter().collect()
            }
            Self::Load(all) => turn(root, "", &all.values, true),
            Self::Add(some) => turn(root, "", &some.values, false),
        }
    }
}
/// Turns whatever lies below `top` and has a value in the list to that, and the `others` to
/// how they were made. None turns twice, so nobody is told of what stays as it was.
fn turn(
    root: &mut dyn Params,
    top: &str,
    to: &BTreeMap<String, Value<String>>,
    others: bool,
) -> Vec<Fault> {
    let mut met: BTreeMap<&str, Option<Why>> = BTreeMap::new();
    walk(root, &mut String::new(), top, &mut |row| {
        let Some((path, value)) = to.get_key_value(row.path) else {
            return others.then_some(row.made);
        };
        let [low, high] = row.spec.range;
        let (new, why) = match row.fits(value) {
            Some(Value::Number(x)) => {
                let beyond = (!row.spec.holds(x)).then_some(Why::Beyond);
                (Some(Value::Number(x.clamp(low, high))), beyond)
            }
            Some(new) => (Some(new), None),
            None => (others.then_some(row.made), Some(Why::Unfit)),
        };
        // Two of the same path may differ in what they can hold.
        let fault = met.entry(path).or_insert(None);
        *fault = fault.or(why);
        new
    });
    let fault = |path: &String| {
        let why = met
            .get(path.as_str())
            .copied()
            .unwrap_or(Some(Why::Unknown))?;
        Some(Fault {
            path: path.clone(),
            why,
        })
    };
    to.keys().filter_map(fault).collect()
}

/// An old path, the new one, and how many times the old number stands under it now.
pub type Move = (&'static str, &'static str, f64);

/// Where a path from an older version leads now, and by what a number there is multiplied. Each
/// [`Move`] takes all that lies below along, in the order in which they changed. `""` as the
/// new path is for what is gone for good, and then there is none.
///
/// Files do not say from which version they are, so an old path must never get another
/// meaning: what is written under it today would move as well.
///
/// ```
/// # use oxel_systems::params::moved;
/// let paths = [("ship", "boat", 1.), ("boat/horn", "", 1.), ("boat/screw", "boat/screws", 2.)];
/// assert_eq!(moved("ship/mass", &paths), Some(("boat/mass".into(), 1.)));
/// assert_eq!(moved("ship/screw/thrust", &paths), Some(("boat/screws/thrust".into(), 2.)));
/// assert_eq!(moved("ship/horn", &paths), None);
/// ```
pub fn moved(path: &str, paths: &[Move]) -> Option<(String, f64)> {
    let start = (path.to_owned(), 1.);
    paths
        .iter()
        .try_fold(start, |(path, times), (old, new, more)| {
            if old.is_empty() || !below(&path, old) {
                return Some((path, times));
            }
            (!new.is_empty()).then(|| (format!("{new}{}", &path[old.len()..]), times * more))
        })
}
/// A name for the values that differ from how things were made, by path.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Configuration {
    pub name: String,
    pub values: Values,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub worlds: BTreeMap<String, World>,
}
impl Configuration {
    pub fn of(name: impl Into<String>, root: &mut dyn Params) -> Self {
        let mut values = BTreeMap::new();
        walk(root, &mut String::new(), "", &mut |row| {
            if row.differs() {
                values.insert(row.path.to_owned(), row.now.owned());
            }
            None
        });
        Self {
            name: name.into(),
            values,
            ..Self::default()
        }
    }
    /// Remembers an order, for things that come into the world after it.
    pub fn note(&mut self, order: &Order) {
        match order {
            Order::Set(path, value) => {
                self.values.insert(path.clone(), value.clone());
            }
            Order::Reset(top) => self.values.retain(|path, _| !below(path, top)),
            Order::Load(all) => self.clone_from(all),
            Order::Add(some) => self.extend(some),
        }
    }
    /// The same after some paths have got others, see [`moved`], and the paths of what is gone
    /// for good. A value that is there under the new path already goes first.
    #[must_use]
    pub fn moved(mut self, paths: &[Move]) -> (Self, Vec<String>) {
        let mut gone = vec![];
        self.visit(|values| {
            let mut led = vec![];
            for (path, value) in std::mem::take(values) {
                match moved(&path, paths) {
                    Some((new, _)) if new == path => drop(values.insert(path, value)),
                    Some((new, times)) => led.push((new, value.times(times))),
                    None => gone.push(path),
                }
            }
            for (path, value) in led {
                values.entry(path).or_insert(value);
            }
        });
        (self, gone)
    }
    /// The text of its file.
    pub fn json(&self) -> String {
        serde_json::to_string_pretty(self).expect("text, numbers and switches")
    }
    pub fn read(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

/// All parameters at a moment, for a menu that is open.
#[derive(Clone, Debug, Default)]
pub struct Board {
    pub rows: Vec<Row>,
    path: String,
}
impl Board {
    /// Looks at them again. It takes no memory unless there are others than last time.
    pub fn read(&mut self, root: &mut dyn Params) {
        let (rows, mut n) = (&mut self.rows, 0);
        walk(root, &mut self.path, "", &mut |row| {
            match rows.get_mut(n) {
                Some(old) if old.path == row.path => {
                    (old.now, old.made) = (row.now, row.made);
                    (old.spec, old.kind) = (row.spec, row.kind);
                }
                _ => {
                    rows.truncate(n);
                    rows.push(Row {
                        path: row.path.to_owned(),
                        spec: row.spec,
                        kind: row.kind,
                        now: row.now,
                        made: row.made,
                    });
                }
            }
            n += 1;
            None
        });
        self.rows.truncate(n);
    }
    /// Those that were made with a number beyond their range. A test of each crate wants none.
    pub fn astray(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| match row.made {
            Value::Number(x) => !row.spec.holds(x),
            _ => false,
        })
    }
    /// Those that have every word in their path come first, then those that need their
    /// sentence, their unit or their options for it. Upper and lower case are the same.
    pub fn search<'a>(&'a self, words: &str) -> impl Iterator<Item = &'a Row> {
        let by_path = |row: &Row, word: &str| holds(&row.path, word);
        let by_all = move |row: &Row, word: &str| {
            let unit = row.spec.unit;
            let more = [row.spec.help(), unit.sign, unit.words()];
            by_path(row, word)
                || more
                    .iter()
                    .chain(row.options())
                    .any(|text| holds(text, word))
        };
        let first = move |row: &Row| words.split_whitespace().all(|word| by_path(row, word));
        let then = move |row: &Row| words.split_whitespace().all(|word| by_all(row, word));
        let near = self.rows.iter().filter(move |row| first(row));
        near.chain(self.rows.iter().filter(move |row| !first(row) && then(row)))
    }
}
fn holds(text: &str, word: &str) -> bool {
    let (text, word) = (text.as_bytes(), word.as_bytes());
    word.is_empty()
        || text
            .windows(word.len())
            .any(|w| w.eq_ignore_ascii_case(word))
}

/// Declares a struct with parameters, or a choice of one. See [`params`](crate::params).
#[macro_export]
macro_rules! params {
    ($(#[$m:meta])* $v:vis struct $n:ident { $(
        $(#[doc = $help:literal])+ $(#[serde $saved:tt])?
        $f:vis $k:ident: $t:ty = $made:expr $(, $name:literal $([$range:expr $(, $($shown:tt)+)?])?)?;
    )* }) => {
        $(#[$m])* $v struct $n { $($(#[doc = $help])+ $(#[serde $saved])? $f $k: $t),* }
        impl Default for $n {
            fn default() -> Self { Self { $($k: $made),* } }
        }
        impl $crate::params::Part for $n {
            fn walk(&mut self, made: &Self, _: &'static $crate::params::Spec, to: &mut $crate::params::Walk<'_>) {
                $($crate::params!(@field self made to $k ($($help)+) $(, $name $([$range $(, $($shown)+)?])?)?);)*
            }
        }
    };
    ($(#[$m:meta])* $v:vis enum $n:ident { $($(#[$o:meta])* $k:ident = $name:literal),+ $(,)? }) => {
        $(#[$m])* #[derive(Clone, Copy, PartialEq, Eq)] $v enum $n { $($(#[$o])* $k),+ }
        impl $crate::params::Part for $n {
            fn walk(&mut self, made: &Self, spec: &'static $crate::params::Spec, to: &mut $crate::params::Walk<'_>) {
                $crate::params::choose(self, made, (&[$(Self::$k),+], &[$($name),+]), spec, to);
            }
        }
    };
    (@field $s:tt $made:tt $to:tt $k:ident ($($help:literal)+)) => {};
    (@field $s:tt $made:tt $to:tt $k:ident ($($help:literal)+), $name:literal $([$range:expr $(, $($shown:tt)+)?])?) => {{
        static SPEC: $crate::params::Spec = $crate::params::Spec::new($name, concat!($($help),+))
            $(.within(&$range)$(.shown($crate::params!(@unit $($shown)+), $crate::params!(@step $($shown)+)))?)?;
        $to.group($name, |to| $crate::params!(@walk $(($range))?)(&mut $s.$k, &$made.$k, &SPEC, to));
    }};
    (@walk) => { $crate::params::Part::walk };
    (@walk ($range:expr)) => { $crate::params::Ranged::walk };
    (@unit $sign:literal $(, $step:expr)?) => { $crate::params::Unit { sign: $sign, one: 1. } };
    (@unit $unit:expr $(, $step:expr)?) => { $unit };
    (@step $unit:expr) => { 0. };
    (@step $unit:expr, $step:expr) => { $step };
}
