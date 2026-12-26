//! Fuel burns, gas gets hot, and thrust follows from it.
//!
//! [`gas`] solves what a mixture becomes when it burns, [`table`] keeps the
//! answers.
//!
//! * A rocket: [`tank`], [`engine`] and [`nozzle`] make thrust of a tank's mass,
//!   [`cool`] says what the wall bears. [`system`] bolts engines and tanks to a
//!   body of the world as one system of its graph. [`makes`] has some to start
//!   with.
//! * Its exhaust: [`plume`] is the jet in air and on the ground, [`blast`] the load
//!   on a place there, [`scour`] what it carries away, [`flame`] what one sees.
//! * A crank: [`piston`] turns petrol and air into torque, [`gears`] bring it to
//!   wheels.
//!
//! Every law takes the step that it is given. The rig `burn/any-step` compares
//! 1/240 to 1/10 s: 0.03 % in the push of a rocket engine and 0.7 % in how fast a
//! pickup gets going. Rocket engines split what is longer than 1/30 s themselves.
//!
//! `cargo run --release -p oxel-validation -- burn` shows how well it does against
//! measured engines, jets, craters and landings. `data/` has the numbers and
//! where they come from.
pub mod blast;
pub mod cool;
pub mod engine;
pub mod flame;
pub mod gas;
pub mod gears;
pub mod makes;
pub mod nozzle;
pub mod piston;
pub mod plume;
pub mod scour;
pub mod system;
pub mod table;
pub mod tank;
pub mod tuning;
