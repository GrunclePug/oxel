//! Waves from the horizon to the wet sand.
//!
//! [`far`] is the sea that nobody touches: a fixed set of waves, each bent over
//! the ground once, whose surface is a sum that can be read at any place and
//! time. [`surf`] is water that has to be moved step by step, because waves
//! break there, run up a beach and carry things. At its [`rim`] the two meet.
//! [`foam`] is what breaking and stirred water leaves on it, for any body.
//! [`wind`] says how high the waves are, and [`lip`] what a plunging crest throws.
pub mod airy;
pub mod far;
pub mod foam;
pub mod lip;
pub mod rim;
pub mod surf;
pub mod swell;
pub mod wind;
pub mod wind_sea;
