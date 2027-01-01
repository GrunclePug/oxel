//! What falls on soft ground digs itself in.
//!
//! The ground pushes against each slice of the body that has gone in with the
//! pressure that a plate needs to get as deep, and with the inertia of the
//! grains that it pushes aside. The body stands in a pit of its own shape then.
//! The cells of the world show the pit as far as they are fine enough. The rest
//! of its form is known to this body alone.
use crate::{
    floor,
    seat::Cell,
    water::{Cuts, Motion, Placed, upright},
};
use oxel_ground::{Bearing, CELL, Land, Location};
use oxel_systems::ground::Contact;
use oxel_systems::math::*;
use oxel_systems::{Six, Vec3};
use rapier3d_f64::{parry::query::Ray, prelude as engine};
use std::collections::BTreeMap;

/// Steps within one of the engine.
const PARTS: usize = 8;

/// A body on its way into the ground.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(crate) struct Dig {
    /// The ground as it was before the body came, by cell. `None` does not give way.
    soils: BTreeMap<Cell, Option<Bearing>>,
    /// What each cell bore in this tick, N s.
    bore: BTreeMap<Cell, Vec3>,
    /// Depth of the deepest slice, m.
    pub deep: f64,
    /// Whether it has met something hard.
    hard: bool,
    /// Seconds since it began.
    time: f64,
}
/// The ground around a body that has dug itself in.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub(crate) struct Pit {
    pub collider: engine::ColliderHandle,
    /// The box that it covers along X and Z, and the highest point in it, m from
    /// the origin of the bubble.
    pub low: [f64; 2],
    pub high: [f64; 2],
    pub top: f64,
    /// Height of the ground of the world in the middle of it at first, and how
    /// much lower than then it stands.
    bed: f64,
    lower: f64,
}

/// The slices of a body where it is now, upright as far as one way of cutting goes.
fn slices(cuts: &Cuts, now: Motion) -> Vec<Placed> {
    cuts.placed(upright(now.turn).0, now)
}
fn cell(origin: Location, x: f64, z: f64) -> Cell {
    [
        origin.cell[0] + (x / CELL).floor() as i128,
        origin.cell[1] + (z / CELL).floor() as i128,
    ]
}
/// How fast a point goes, m/s.
fn speed([x, y, z, a, b, c]: Six, arm: Vec3) -> Vec3 {
    add([x, y, z], cross([a, b, c], arm))
}

impl Dig {
    /// Conservative fine-grid check: returns `false` only when every cell under the
    /// body's padded footprint is resident fine and lies strictly below `low[1] - drop`.
    pub fn can_reach(
        land: &Land,
        origin: Location,
        low: Vec3,
        high: Vec3,
        drop: f64,
        margin: f64,
    ) -> bool {
        let a = cell(origin, low[0] - margin, low[2] - margin);
        let b = cell(origin, high[0] + margin, high[2] + margin);
        let span_x = b[0] - a[0] + 1;
        let span_z = b[1] - a[1] + 1;
        if span_x <= 0 || span_z <= 0 || span_x.saturating_mul(span_z) > 64 {
            return true;
        }
        let floor = low[1] - drop - margin;
        for x in a[0]..=b[0] {
            for z in a[1]..=b[1] {
                let Some(pool) = land.pool([x, z]) else {
                    return true;
                };
                if floor < pool.bed - origin.local[1] {
                    return true;
                }
            }
        }
        false
    }
    /// Begin, if a body is about to hit soft ground.
    pub fn begin(
        land: &Land,
        origin: Location,
        cuts: &Cuts,
        now: Motion,
        dt: f64,
        motion: &crate::tuning::Motion,
    ) -> Option<Self> {
        let placed = slices(cuts, now);
        // Resident fine cells share `pool.bed == land.bed == bearing.top`, so check impact
        // speeds before paying for `land.bearing` soil-plate fits that would be discarded.
        let mut fine_beds: BTreeMap<Cell, (Option<f64>, bool)> = BTreeMap::new();
        let mut coarse_beds: BTreeMap<Cell, f64> = BTreeMap::new();
        let mut dig = Self::default();
        let mut hits = false;
        for slice in &placed {
            let fast = -speed(now.twist, slice.low)[1];
            let [x, y, z] = add(now.at, slice.low);
            let c = cell(origin, x, z);
            let (fine_top, touched) = fine_beds
                .entry(c)
                .or_insert_with(|| (land.pool(c).map(|p| p.bed - origin.local[1]), false));
            if let Some(top) = *fine_top {
                if y - fast.max(0.) * dt < top {
                    *touched = true;
                    hits |= fast > motion.dig_entry;
                }
            } else {
                let soil = dig.soil(land, origin, c);
                let top = soil.map_or_else(
                    || {
                        *coarse_beds
                            .entry(c)
                            .or_insert_with(|| land.bed(c) - origin.local[1])
                    },
                    |s| s.top,
                );
                if y - fast.max(0.) * dt < top {
                    // Something that does not give way stops it.
                    soil?;
                    hits |= fast > motion.dig_entry;
                }
            }
        }
        if !hits {
            return None;
        }
        for (&c, &(fine_top, touched)) in &fine_beds {
            if fine_top.is_some() && touched {
                // Something that does not give way stops it.
                dig.soil(land, origin, c)?;
            }
        }
        for (&c, &(fine_top, touched)) in &fine_beds {
            if fine_top.is_some() && !touched {
                dig.soil(land, origin, c);
            }
        }
        Some(dig)
    }
    fn soil(&mut self, land: &Land, origin: Location, cell: Cell) -> Option<Bearing> {
        *self.soils.entry(cell).or_insert_with(|| {
            let soil = land.bearing(cell)?;
            Some(Bearing {
                top: soil.top - origin.local[1],
                rock: soil.rock - origin.local[1],
                ..soil
            })
        })
    }
    /// What the ground does to the body over the next `h` seconds, as a mean in
    /// N and N m. `force` is what else acts, and `heavy` its mass and inertia.
    #[expect(
        clippy::too_many_arguments,
        reason = "inner soil-penetration step takes split borrows and kinematics directly"
    )]
    pub fn press(
        &mut self,
        land: &Land,
        origin: Location,
        cuts: &Cuts,
        now: Motion,
        force: Six,
        heavy: Six,
        h: f64,
    ) -> Six {
        let places = slices(cuts, now);
        let part = h / PARTS as f64;
        let (mut twist, mut moved, mut sum) = (now.twist, [0.; 6], [0.; 6]);
        for _ in 0..PARTS {
            for k in 0..6 {
                twist[k] += force[k] * part / heavy[k];
            }
            let mut push = [0.; 6];
            let mut gives = Vec::new();
            for slice in &places {
                let v = speed(twist, slice.low);
                let at = add(add(now.at, slice.low), speed(moved, slice.low));
                if v[1] >= 0. {
                    continue;
                }
                let cell = cell(origin, at[0], at[2]);
                let Some(soil) = self.soil(land, origin, cell) else {
                    self.hard |= at[1] < land.bed(cell) - origin.local[1];
                    continue;
                };
                let deep = soil.top - at[1];
                if deep <= 0. {
                    continue;
                }
                self.hard |= at[1] < soil.rock;
                self.deep = self.deep.max(deep);
                let up = slice.area * soil.pressure(deep, v[1]);
                let across = v[0].hypot(v[2]);
                let rub = -soil.grip * up / across.max(0.05);
                let f = [rub * v[0], up, rub * v[2]];
                let couple = cross(slice.low, f);
                (0..3).for_each(|k| push[k] += f[k]);
                (0..3).for_each(|k| push[k + 3] += couple[k]);
                gives.push((cell, f));
            }
            // It takes energy until nothing moves that way any more, and gives none.
            let loss: f64 = -(0..6).map(|k| push[k] * twist[k]).sum::<f64>();
            let stiff: f64 = (0..6).map(|k| push[k] * push[k] / heavy[k]).sum();
            let calm = if stiff > 0. {
                (loss / (stiff * part)).clamp(0., 1.)
            } else {
                0.
            };
            for k in 0..6 {
                twist[k] += calm * push[k] * part / heavy[k];
                sum[k] += calm * push[k] * part / h;
                moved[k] += twist[k] * part;
            }
            for (cell, f) in gives {
                let bore = self.bore.entry(cell).or_default();
                (0..3).for_each(|k| bore[k] -= calm * f[k] * part);
            }
        }
        sum
    }
    /// Whether it has come to rest, or is gone.
    pub fn done(&self, cuts: &Cuts, now: Motion, motion: &crate::tuning::Motion) -> bool {
        let slow = |s: &Placed| {
            let [x, y, z] = speed(now.twist, s.low);
            y > -motion.dig_rest && x.hypot(z) < motion.dig_entry
        };
        self.hard || self.time > 4. || slices(cuts, now).iter().all(slow)
    }
    /// The ground gives way under the body and books what it bore.
    pub fn dent(&mut self, land: &mut Land, origin: Location, cuts: &Cuts, now: Motion, dt: f64) {
        self.time += dt;
        // Area, and depth and place times area.
        let mut cells: BTreeMap<Cell, [f64; 4]> = BTreeMap::new();
        for slice in slices(cuts, now) {
            let [x, y, z] = add(now.at, slice.low);
            let cell = cell(origin, x, z);
            let Some(Some(soil)) = self.soils.get(&cell) else {
                continue;
            };
            let deep = soil.top - y;
            if deep > 0. {
                let sum = cells.entry(cell).or_default();
                for (sum, v) in sum.iter_mut().zip([1., deep, x, z]) {
                    *sum += slice.area * v;
                }
            }
        }
        for (cell, bore) in std::mem::take(&mut self.bore) {
            let (Some(Some(soil)), Some([area, deep, x, z])) =
                (self.soils.get(&cell), cells.get(&cell))
            else {
                continue;
            };
            let side = area.sqrt().min(CELL);
            let point = [x / area, soil.top, z / area];
            let load = -bore[1] / dt;
            let contact = Contact {
                point,
                normal: Y,
                forward: X,
                impulse: bore,
                normal_load: load,
                pressure: load / (side * side),
                length: side,
                width: side,
                dt,
                target_sinkage: Some(soil.rut + deep / area),
                ..Contact::default()
            };
            land.meet(origin.translated(point), |ground, local| {
                let point = add(point, origin.relative_to(local));
                ground.apply(Contact {
                    point,
                    sinkage: soil.rut + deep / area,
                    ..contact
                });
            });
        }
    }
    /// Highest ground that gives way to it, m. Pressure uses the undisturbed
    /// surface. The rigid height field already has the spoil around the dent,
    /// which must not strike the body a second time. Keep hard cells out.
    pub fn top(&self, land: &Land, origin: Location) -> f64 {
        self.soils
            .iter()
            .filter_map(|(&cell, soil)| soil.map(|s| s.top.max(land.bed(cell) - origin.local[1])))
            .fold(f64::NEG_INFINITY, f64::max)
    }
}

impl Pit {
    /// Fit the ground to the underside of a body where it is now.
    pub fn new(
        world: &mut engine::PhysicsWorld,
        land: &mut Land,
        origin: Location,
        body: engine::RigidBodyHandle,
        cuts: &Cuts,
        dig: &Dig,
        slot: u32,
    ) -> Option<Self> {
        let now = Motion::of(&world.bodies[body]);
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for slice in slices(cuts, now) {
            let [x, y, z] = add(now.at, slice.low);
            let soil = dig.soils.get(&cell(origin, x, z)).copied().flatten();
            if soil.is_some_and(|s| y < s.top) {
                low = [low[0].min(x), low[1].min(z)];
                high = [high[0].max(x), high[1].max(z)];
            }
        }
        if low[0] > high[0] {
            return None;
        }
        // Nine points under it each way and two more on each side, where the ground
        // is as the world has it.
        const SIDE: usize = 13;
        let pitch = [0, 1].map(|k| ((high[k] - low[k]) / 8.).max(0.002));
        let first = [0, 1].map(|k| 0.5 * (low[k] + high[k] - pitch[k] * (SIDE - 1) as f64));
        let shapes: Vec<_> = world.bodies[body]
            .colliders()
            .iter()
            .map(|c| &world.colliders[*c])
            .collect();
        let deepest = now.at[1] - 100.;
        let heights = land.meet(
            origin.translated([now.at[0], 0., now.at[2]]),
            |ground, local| {
                let [ox, oy, oz] = origin.relative_to(local);
                let point = |i: usize| {
                    let (x, z) = (
                        first[0] + (i / SIDE) as f64 * pitch[0],
                        first[1] + (i % SIDE) as f64 * pitch[1],
                    );
                    let bed = ground.height(x + ox, z + oz) - oy;
                    let ray = Ray::new(
                        engine::Vector::new(x, deepest, z),
                        engine::Vector::new(0., 1., 0.),
                    );
                    let under = shapes
                        .iter()
                        .filter_map(|c| c.shape().cast_ray(c.position(), &ray, 200., true));
                    under.fold(bed, |low, far| low.min(deepest + far))
                };
                (0..SIDE * SIDE).map(point).collect::<Vec<f64>>()
            },
        );
        // Each as low as the lowest one beside it. Otherwise the straight lines
        // between them would cut into a round body and lift it.
        let near = |i: usize| i.saturating_sub(1)..=(i + 1).min(SIDE - 1);
        let height = |a: usize, b: usize| heights[a * SIDE + b];
        let lowest = |i: usize| {
            near(i / SIDE)
                .flat_map(|a| near(i % SIDE).map(move |b| (a, b)))
                .map(|(a, b)| height(a, b))
                .fold(f64::INFINITY, f64::min)
        };
        let heights: Vec<f64> = (0..SIDE * SIDE).map(lowest).collect();
        let middle = [0, 1].map(|k| first[k] + 0.5 * pitch[k] * (SIDE - 1) as f64);
        let size = [0, 1].map(|k| pitch[k] * (SIDE - 1) as f64);
        let top = heights
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max)
            .max(dig.top(land, origin));
        let collider = floor::Part::Pit(slot)
            .collider(floor::field(heights, size))
            .translation(engine::Vector::new(middle[0], 0., middle[1]));
        let collider = world.insert_collider(collider, None);
        let bed = land.bed(cell(origin, middle[0], middle[1])) - origin.local[1];
        Some(Self {
            collider,
            low: first,
            high: [0, 1].map(|k| first[k] + size[k]),
            top,
            bed,
            lower: 0.,
        })
    }
    /// When the ground under it goes down it goes too. Ground that flows in
    /// comes to lie around the body and does not lift it. The answer is up to
    /// where the pit stands for the ground of the world, m.
    pub fn follow(
        &mut self,
        world: &mut engine::PhysicsWorld,
        land: &Land,
        origin: Location,
        tol: f64,
    ) -> f64 {
        let middle = [0, 1].map(|k| 0.5 * (self.low[k] + self.high[k]));
        let rise = land.bed(cell(origin, middle[0], middle[1])) - origin.local[1] - self.bed;
        let lower = rise.min(0.);
        if (lower - self.lower).abs() >= tol {
            let pit = &mut world.colliders[self.collider];
            let at = pit.translation() + engine::Vector::new(0., lower - self.lower, 0.);
            pit.set_translation(at);
            self.lower = lower;
        }
        self.top + rise.max(0.)
    }
    /// For another bubble, whose origin lies `by` from the last one. The answer is
    /// its form there.
    pub fn shift(&mut self, old: &engine::PhysicsWorld, by: Vec3) -> engine::Collider {
        let mut pit = old.colliders[self.collider].clone();
        pit.set_translation(pit.translation() + engine::Vector::from_array(by));
        (self.top, self.bed) = (self.top + by[1], self.bed + by[1]);
        for k in 0..2 {
            (self.low[k], self.high[k]) = (self.low[k] + by[2 * k], self.high[k] + by[2 * k]);
        }
        pit
    }
    /// Whether a body with its centre here has left it.
    pub fn is_left(&self, at: Vec3) -> bool {
        let out = |k: usize, v: f64| v < self.low[k] || v > self.high[k];
        out(0, at[0]) || out(1, at[2])
    }
}
