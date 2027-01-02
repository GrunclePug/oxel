use super::{Location, Mould, Obstacles, SolidHit};
use oxel_systems::math::{Quat, Vec3};
use std::sync::Arc;

/// The rigid surfaces offered by all the systems that ran before the vehicles.
#[derive(Clone, Default)]
pub(crate) struct Solids(pub Vec<Arc<dyn Obstacles>>);

impl Solids {
    fn number(&self, source: usize, mut hit: SolidHit) -> SolidHit {
        hit.body = hit.body.map(|n| n * self.0.len() + source);
        hit
    }
}

impl Obstacles for Solids {
    fn near(&self, at: Location, reach: f64) -> bool {
        self.0.iter().any(|o| o.near(at, reach))
    }
    fn moves(&self) -> bool {
        self.0.iter().any(|o| o.moves())
    }
    fn moving_near(&self, at: Location, reach: f64) -> bool {
        self.0.iter().any(|o| o.moving_near(at, reach))
    }
    fn advance(&self, alpha: f64) {
        for o in &self.0 {
            o.advance(alpha);
        }
    }
    fn contacts(
        &self,
        hub: Location,
        tyre: &Mould,
        axle: Vec3,
        travel: f64,
        send: &mut dyn FnMut(SolidHit),
    ) {
        for (i, o) in self.0.iter().enumerate() {
            o.contacts(hub, tyre, axle, travel, &mut |hit| {
                send(self.number(i, hit))
            });
        }
    }
    fn hull(
        &self,
        at: Location,
        turn: Quat,
        shell: &[[Vec3; 2]],
        travel: f64,
        send: &mut dyn FnMut(SolidHit, f64),
    ) {
        for (i, o) in self.0.iter().enumerate() {
            o.hull(at, turn, shell, travel, &mut |hit, gap| {
                send(self.number(i, hit), gap)
            });
        }
    }
    fn push(&self, body: usize, point: Location, normal: Vec3, impulse: Vec3) -> Vec3 {
        let n = self.0.len();
        self.0[body % n].push(body / n, point, normal, impulse)
    }
}
