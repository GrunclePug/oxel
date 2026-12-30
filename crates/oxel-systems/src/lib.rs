//! Systems that own their state, share values through ports and hand amounts
//! over through inboxes, each at its own step.
//!
//! The [`guide`] shows how to add your own physics to a world.
//!
//! ```
//! use oxel_systems::*;
//! let mut place = Graph::new(Time(0));
//! let Ports { bodies, pushes, .. } = Ports::new(&mut place);
//! let ship = Slot::fixed(0);
//! place.add("thruster", Step::within(1. / 240.), |w| {
//!     let (bodies, pushes) = (w.reads(&bodies), w.gives(&pushes));
//!     move |io: &Io, over: Span| {
//!         let Some(b) = io.read(&bodies).at(ship, 0, over.from) else { return Next::Sleep };
//!         let push = Push::at(b.at.chart, [0., -2., 0.], [0., 4e4 * over.dt(), 0.]);
//!         io.give(&pushes).give(ship, 0, push, over);
//!         Next::Again
//!     }
//! });
//! place.advance();
//! ```
//!
//! A giver holds no way to take:
//! ```compile_fail
//! # use oxel_systems::*;
//! # let mut place = Graph::new(Time(0));
//! # let rain = place.port("rain", "kg", Inbox::<f64>::default());
//! place.add("cloud", Step::new(6), |w| {
//!     let rain = w.gives(&rain);
//!     move |io: &Io, over: Span| { io.take(&rain).take(Slot::fixed(0), over, |_, _| ()); Next::Again }
//! });
//! ```
//! A step cannot look into a port without a handle. Only the graph has `look`,
//! and it is borrowed while it runs:
//! ```compile_fail
//! # use oxel_systems::*;
//! # let mut place = Graph::new(Time(0));
//! let secret = place.port("secret", "", 42.);
//! place.add("sneak", Step::new(0), |_| move |_: &Io, _: Span| { println!("{}", *place.look(&secret)); Next::Again });
//! ```
mod agenda;
pub mod clock;
pub mod cores;
mod exchange;
mod field;
mod graph;
pub mod ground;
mod keep;
mod ladder;
pub mod math;
pub mod params;
pub mod person;
pub mod pieces;
mod shared;
pub mod skin;
mod slots;
mod spin;
pub mod state;
mod types;
pub use agenda::{Agenda, Border, Due};
pub use exchange::*;
pub use field::*;
pub use graph::{Graph, Info, Loop, Node};
pub use keep::{Keep, Tape};
pub use ladder::{Ladder, Step, TICK};
pub use shared::*;
pub use slots::{Blend, Inbox, Linear, Look, Slot, Store};
pub use spin::{compose, tumble};
pub use types::*;

#[doc = include_str!("../guide.md")]
pub mod guide {}

/// Writes a struct of `f64` lanes that is an amount.
#[macro_export]
macro_rules! amounts {
    ($(#[$m:meta])* $v:vis struct $n:ident { $($(#[$f:meta])* $k:ident),* $(,)? }) => {
        $(#[$m])* #[derive(Clone, Copy, Debug, Default, PartialEq)] $v struct $n { $($(#[$f])* pub $k: f64),* }
        impl $crate::Linear for $n {
            fn plus(self, o: Self) -> Self { Self { $($k: self.$k + o.$k),* } }
            fn times(self, s: f64) -> Self { Self { $($k: self.$k * s),* } }
        }
        $crate::keep!($n { $($k),* });
    };
}
impl Linear for f64 {
    fn plus(self, other: Self) -> Self {
        self + other
    }
    fn times(self, factor: f64) -> Self {
        self * factor
    }
}
