//! A six-axis articulated truck on ground it can press, cut and throw.
//! Its wheels, driveline, panels and frame meet the world only through
//! [`Road`], in a local right-handed frame with y up, in SI units.
pub mod rigid;
pub use rigid::{
    Cargo, Controls, PatchPlane, Road, Rolling, Tread, TreadCell, TyreKind, Vehicle, Wheel,
};
