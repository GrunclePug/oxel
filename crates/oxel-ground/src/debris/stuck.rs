//! What flies past a body or was stopped by it, for those that wear a coat.
use super::{Debris, Grain, haze::due};
use crate::Location;
use oxel_hydro::{GRAIN_KG_M3, Spray};
use oxel_soil::{BULK_DENSITY, air_drag_rate, pores::WATER_DENSITY, throw_of_dice};
use oxel_systems::math::{Vec3, norm, sub};

/// What floats around a body is looked at this often, s.
const LOOKS: f64 = 0.5;
/// Crowds that have spread farther than this are too thin to matter, m.
const WIDEST: f64 = 2.;

/// Crumbs or crystals of one throw.
pub(crate) struct Thrown {
    pub at: Location,
    pub velocity: Vec3,
    /// Width of the patch that they lie in and of one of them, m.
    pub wide: f64,
    pub piece: f64,
    pub mineral_kg: [f64; 4],
    /// Share of their pores that water fills.
    pub moisture: f64,
    pub snow_kg: f64,
    /// Flight interval swept by this offer, s.
    pub dt: f64,
    /// They do not lie on a body for now.
    pub flies: bool,
}

/// A round cloud of dust, mist or powder.
pub(crate) struct Floating {
    pub at: Location,
    pub sigma: f64,
    /// How strongly still air holds back its grains, 1/s: they fall with the gravity over this.
    pub drag: f64,
    /// Since somebody last looked at it, s.
    pub seconds: f64,
    /// Soils, water and snow.
    pub kg: [f64; 6],
}

/// A box around all grains of a cloud, as its origin counts, and how fast the fastest goes. A
/// grain that is stopped leaves it as it is, so it may be too large, but never too small.
#[derive(Clone, Copy, Debug)]
pub(super) struct Around {
    low: Vec3,
    high: Vec3,
    fastest: f64,
}
impl Around {
    fn of(grains: &[Grain]) -> Self {
        let mut all = Self {
            low: [f64::INFINITY; 3],
            high: [f64::NEG_INFINITY; 3],
            fastest: 0.,
        };
        for g in grains {
            for k in 0..3 {
                all.low[k] = all.low[k].min(g.position[k]);
                all.high[k] = all.high[k].max(g.position[k]);
            }
            all.fastest = all.fastest.max(norm(g.velocity));
        }
        all
    }
    #[cfg(test)]
    fn holds(&self, grains: &[Grain]) -> bool {
        grains
            .iter()
            .all(|g| self.off(g.position) == 0. && norm(g.velocity) <= self.fastest)
    }
    /// How far a place is from all of them at least.
    fn off(&self, place: Vec3) -> f64 {
        norm(std::array::from_fn(|k| {
            (self.low[k] - place[k])
                .max(place[k] - self.high[k])
                .max(0.)
        }))
    }
}
/// How much farther than it goes one in flight may touch something, m.
const PASSES: f64 = 0.05;

#[cfg(test)]
thread_local! {
    /// How many grains somebody has looked at for a coat.
    pub(crate) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Debris {
    pub(crate) fn has_thrown(&self) -> bool {
        !self.clouds.is_empty() || !self.flakes.is_empty()
    }
    pub(crate) fn has_floating(&self) -> bool {
        !self.haze.puffs.is_empty()
    }
    /// Offer what floats in the air within range of `(place, reach)` to somebody, who answers
    /// with the kg that they keep. In each tick that is only a part of the clouds.
    pub(crate) fn floating(
        &mut self,
        (place, reach): (Location, f64),
        dt: f64,
        mut offer: impl FnMut(&Floating) -> [f64; 6],
    ) {
        let body_reach = f64::from(4u8) * reach;
        for p in &mut self.haze.puffs {
            // Each at moments of its own, or nobody would ever see a cloud younger than that.
            let phase = 0.5 + 0.5 * throw_of_dice(p.id, 70);
            if !due(p.age + phase * LOOKS, LOOKS, dt) {
                continue;
            }
            let at = p.origin.translated(p.at);
            let d = at.relative_to(place);
            let limit = f64::from(3u8) * p.sigma + body_reach;
            if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > limit * limit {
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
                at,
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
    /// Offer all of them that may touch something so far around a place, m, to somebody, who
    /// answers with the share that is left of each mineral and of the snow. That goes on
    /// flying.
    pub(crate) fn thrown(
        &mut self,
        (place, reach): (Location, f64),
        motion: (Vec3, f64, f64),
        mut offer: impl FnMut(&Thrown) -> ([f64; 4], f64, Option<f64>, bool),
    ) {
        let (body_vel, spin_speed, dt) = motion;
        let wide_reach = reach + WIDEST;
        let mut excess_spray = Vec::new();
        for cloud in &mut self.clouds {
            let middle = place.relative_to(cloud.origin);
            let around = *cloud
                .around
                .get_or_insert_with(|| Around::of(&cloud.grains));
            #[cfg(test)]
            assert!(around.holds(&cloud.grains), "a grain left its box");
            // As far as they can come towards each other, and a hair for the rounding.
            let meets = (around.fastest + norm(body_vel) + spin_speed) * dt + PASSES + 1e-6;
            if around.off(middle) > wide_reach + meets {
                continue;
            }
            #[cfg(test)]
            LOOKED.with(|n| n.set(n.get() + cloud.grains.len()));
            let mut kept = 0;
            for i in 0..cloud.grains.len() {
                if !cloud.tags[i].spent {
                    let grain = &mut cloud.grains[i];
                    let flies = cloud.tags[i].rides.0 <= 0.;
                    let d = sub(grain.position, middle);
                    let (c2, pad) = if flies && dt > 0. {
                        // World-frame closest point along relative flight over [0, dt]:
                        // rejects tangential or receding grains before computing patch extent
                        // or quaternions.
                        let v = sub(grain.velocity, body_vel);
                        let vv = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
                        let t = if vv > 1e-12 {
                            ((d[0] * v[0] + d[1] * v[1] + d[2] * v[2]) / vv).clamp(0., dt)
                        } else {
                            0.
                        };
                        let cx = d[0] - t * v[0];
                        let cy = d[1] - t * v[1];
                        let cz = d[2] - t * v[2];
                        (cx * cx + cy * cy + cz * cz, spin_speed * dt + PASSES)
                    } else {
                        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2], 0.)
                    };
                    let wide_limit = wide_reach + pad;
                    if c2 <= wide_limit * wide_limit {
                        let (width, hits) = if grain.solid_count() <= 1. {
                            let r = reach + pad;
                            (0., c2 <= r * r)
                        } else {
                            let (sides, scatter) = grain.patch();
                            let w = wide(sides, scatter);
                            let r = reach + w + pad;
                            (w, c2 <= r * r)
                        };
                        if hits {
                            let drop_diameter = (2. * grain.solid_radius()).clamp(1e-3, 1e-2);
                            let (left, _, rest_water_kg, spent) = offer(&Thrown {
                                at: cloud.origin.translated(grain.position),
                                velocity: grain.velocity,
                                wide: width,
                                piece: 2. * grain.solid_radius(),
                                mineral_kg: std::array::from_fn(|n| {
                                    grain.volumes[n] * BULK_DENSITY[n]
                                }),
                                moisture: grain.moisture,
                                snow_kg: 0.,
                                dt,
                                flies,
                            });
                            if left != [1.; 4] {
                                grain.retain_fragments(left);
                            }
                            let mut water_left_m3 = 0.;
                            if let Some(water_kg) = rest_water_kg {
                                let water_m3 = (water_kg / WATER_DENSITY).max(0.);
                                if grain.volume() <= 0. {
                                    water_left_m3 = water_m3;
                                } else {
                                    let solids: f64 =
                                        (0..4).map(|n| grain.volumes[n] * BULK_DENSITY[n]).sum();
                                    let pores = (grain.volume() - solids / GRAIN_KG_M3).max(0.);
                                    let kept = water_m3.min(pores);
                                    grain.moisture = if pores > 0. { kept / pores } else { 0. };
                                    water_left_m3 = water_m3 - kept;
                                }
                            }
                            if water_left_m3 > 0. {
                                excess_spray.push((
                                    cloud.origin,
                                    Spray {
                                        position: grain.position,
                                        velocity: grain.velocity,
                                        volume: water_left_m3,
                                        diameter: drop_diameter,
                                        ..Spray::default()
                                    },
                                ));
                            }
                            if grain.volume() <= 0. {
                                continue;
                            }
                            if spent {
                                // Excess paste turned away by a full cake stops being offered
                                // to coats without altering its flight momentum.
                                cloud.tags[i].spent = true;
                            }
                        }
                    }
                }
                if kept != i {
                    cloud.grains[kept] = cloud.grains[i];
                    cloud.tags[kept] = cloud.tags[i];
                    cloud.meta[kept] = cloud.meta[i];
                }
                kept += 1;
            }
            cloud.grains.truncate(kept);
            cloud.tags.truncate(kept);
            cloud.meta.truncate(kept);
        }
        self.clouds.retain(|c| !c.grains.is_empty());
        for (origin, drop) in excess_spray {
            self.splash(origin, drop);
        }
        self.flakes.retain_mut(|f| {
            if f.off(place) <= wide_reach {
                f.cargo.snow_kg *= offer(&f.offers(dt)).1;
            }
            f.cargo.snow_kg > 0.
        });
    }
}
/// Of a crowd with these sides.
pub(super) fn wide([a, b]: [Vec3; 2], scatter: f64) -> f64 {
    let a2 = a[0] * a[0] + a[1] * a[1] + a[2] * a[2];
    let b2 = b[0] * b[0] + b[1] * b[1] + b[2] * b[2];
    a2.max(b2).sqrt() + 2. * scatter
}
