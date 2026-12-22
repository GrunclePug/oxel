//! Deterministic health and damage. Enable `physics` for melee and projectile attacks.

mod damage;
#[cfg(feature = "physics")]
mod melee;
#[cfg(feature = "physics")]
mod projectile;

pub use damage::{Damage, Damages, Dealt, Died, Health};
#[cfg(feature = "physics")]
pub use melee::{MAX_PIECE_DEGREES, MeleeHit, Swing, SwingArc, SwingPhase, SwingTiming};
#[cfg(feature = "physics")]
pub use projectile::{
    Draw, Payload, Projectile, ProjectileHit, ProjectileState, dump_projectiles, step_projectiles,
};

/// Registers health and the enabled attack components under their stable save names.
pub fn register(registry: &mut oxel_core::Registry) {
    registry.component::<Health>("Health");
    #[cfg(feature = "physics")]
    registry
        .component::<Swing>("Swing")
        .component::<Projectile>("Projectile");
}
