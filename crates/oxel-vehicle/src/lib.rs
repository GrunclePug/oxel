//! Vehicles on ground that they can press, cut and throw. What one is made of is a
//! [`Build`], and [`Vehicle`] drives any of them: a pickup, a motorcycle, a truck on
//! six wheels. Its wheels, driveline, panels and frame meet the world only through
//! [`Road`], in a local right-handed frame with y up, in SI units.
pub mod build;
pub mod burn;
pub mod fleet;
pub mod rigid;
pub mod state;
pub mod traffic;
pub mod tuning;
pub mod ways;
pub use build::Build;
pub use rigid::{
    Cargo, CoatLoad, Controls, Detail, DrivingHelp, PatchPlane, Road, Rolling, Tread, TreadCell,
    TyreKind, Vehicle, Wheel,
};

#[cfg(feature = "work")]
pub mod work;
