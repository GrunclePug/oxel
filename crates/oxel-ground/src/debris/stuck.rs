//! What a body has stopped in the air, for those that wear a coat.
use super::{Debris, haze::due};
use crate::Location;
use oxel_soil::{BULK_DENSITY, air_drag_rate, pores::WATER_DENSITY};
use oxel_systems::math::{Vec3, norm};

/// What floats around a body is looked at this often, s.
const LOOKS: f64 = 0.25;

/// Crumbs or crystals of one throw that lie on a body for now.
pub(crate) struct Stopped {
    pub at: Location,
    pub velocity: Vec3,
    /// Width of the patch that they lie in and of one of them, m.
    pub wide: f64,
    pub piece: f64,
    pub mineral_kg: [f64; 4],
    /// Share of their pores that water fills.
    pub moisture: f64,
    pub snow_kg: f64,
}

/// A round cloud of dust, mist or powder.
pub(crate) struct Floating {
    pub at: Location,
    pub velocity: Vec3,
    pub sigma: f64,
    /// How strongly still air holds back its grains, 1/s: they fall with the gravity over this.
    pub drag: f64,
    /// Since somebody last looked at it, s.
    pub seconds: f64,
    /// Soils, water and snow.
    pub kg: [f64; 6],
}

impl Debris {
    /// Offer what floats in the air to somebody, who answers with the kg that they keep. In
    /// each tick that is only a part of the clouds.
    pub(crate) fn floating(&mut self, dt: f64, mut offer: impl FnMut(&Floating) -> [f64; 6]) {
        for p in &mut self.haze.puffs {
            if !due(p.age, LOOKS, dt) {
                continue;
            }
            // The rest of it lies on the ground already.
            let aloft = 1. - p.settled;
            let mud = |n: usize| p.cargo[4 + 3 * n..7 + 3 * n].iter().sum::<f64>();
            let kg: [f64; 6] = std::array::from_fn(|k| match k {
                0..4 => (p.minerals[k] + mud(k)) * BULK_DENSITY[k] * aloft,
                4 => p.water * WATER_DENSITY * aloft,
                _ => p.snow[0] * aloft,
            });
            let kept = offer(&Floating {
                at: p.origin.translated(p.at),
                velocity: p.velocity,
                sigma: p.sigma,
                drag: air_drag_rate(0., 0.5 * p.diameter, p.density).max(1.),
                seconds: LOOKS.max(dt),
                kg,
            });
            if kept == [0.; 6] {
                continue;
            }
            let left: [f64; 6] = std::array::from_fn(|k| {
                if kg[k] > 0. {
                    1. - aloft * (kept[k] / kg[k]).min(1.)
                } else {
                    1.
                }
            });
            let had: f64 = (0..4).map(mud).sum();
            for n in 0..4 {
                p.minerals[n] *= left[n];
                p.cargo[4 + 3 * n..7 + 3 * n]
                    .iter_mut()
                    .for_each(|v| *v *= left[n]);
            }
            // The same grains also count for how murky it looks.
            let has: f64 = p.cargo[4..].iter().sum();
            if had > 0. {
                p.cargo[1..4].iter_mut().for_each(|v| *v *= has / had);
            }
            p.water *= left[4];
            p.snow.iter_mut().for_each(|v| *v *= left[5]);
        }
    }
    /// Offer all of them to somebody, who answers with the share that is left of each
    /// mineral and of the snow. That goes on flying.
    pub(crate) fn stopped(&mut self, mut offer: impl FnMut(&Stopped) -> ([f64; 4], f64)) {
        for cloud in &mut self.clouds {
            let mut kept = 0;
            for i in 0..cloud.grains.len() {
                let (mut grain, tag) = (cloud.grains[i], cloud.tags[i]);
                if tag.rides.0 > 0. {
                    let (sides, scatter) = grain.patch();
                    let (left, _) = offer(&Stopped {
                        at: cloud.origin.translated(grain.position),
                        velocity: grain.velocity,
                        wide: wide(sides, scatter),
                        piece: 2. * grain.solid_radius(),
                        mineral_kg: std::array::from_fn(|n| grain.volumes[n] * BULK_DENSITY[n]),
                        moisture: grain.moisture,
                        snow_kg: 0.,
                    });
                    grain
                        .volumes
                        .iter_mut()
                        .zip(left)
                        .for_each(|(v, share)| *v *= share);
                    if grain.volumes.iter().sum::<f64>() <= 0. {
                        continue;
                    }
                }
                (cloud.grains[kept], cloud.tags[kept]) = (grain, tag);
                kept += 1;
            }
            cloud.grains.truncate(kept);
            cloud.tags.truncate(kept);
        }
        self.clouds.retain(|c| !c.grains.is_empty());
        self.flakes.retain_mut(|f| {
            if let Some(lies) = f.lies() {
                f.cargo.snow_kg *= offer(&lies).1;
            }
            f.cargo.snow_kg > 0.
        });
    }
}
/// Of a crowd with these sides.
pub(super) fn wide([a, b]: [Vec3; 2], scatter: f64) -> f64 {
    norm(a).max(norm(b)) + 2. * scatter
}
