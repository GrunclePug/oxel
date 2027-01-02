//! Published experiments, rebuilt small and judged against their own numbers.
//!
//! A [`Rig`] is one experiment: a plate pressed into snow, one wheel in a soil
//! bin, a gate that lets water go. It runs alone, without a map, a renderer or
//! the truck, and hands its readings to a [`Bench`]. Each subject has a file and
//! a list of its own, so adding a rig touches nothing else.
//!
//! `cargo run --release -p oxel-validation -- snow` runs what has `snow` in its
//! name and prints the scoreboard. `cargo nextest run` runs each rig as a test.
//! With `--steps` it runs them at several lengths of a tick and prints how far each
//! reading moves, and with `--step 1/144` at that one.
//!
//! The small worlds of the experiments are in [`scenes`]. The rest needs the feature `rigs`.
pub mod scenes;
pub use scenes::{hand, pace, plate, scaled, scene, soil_bin, tick, ticks, wheel};
#[cfg(feature = "rigs")]
mod rigs;
#[cfg(feature = "rigs")]
pub use rigs::*;
