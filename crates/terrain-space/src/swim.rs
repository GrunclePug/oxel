//! A ship in water. Its tanks and its cabin are closed and carry it. Its walls
//! are not, so water comes in between them, but they still push it aside.
//!
//! The water goes along with a hull that comes down on it (von Karman, NACA TM
//! 321): both share the momentum that the hull had. How much that is follows
//! from the flow around a disc (Lamb, Hydrodynamics, 102). A hull that bobs makes
//! waves, and how much these take is known from how hard waves of that length
//! would lift it (Haskind's relation). Nothing here is fitted, and no ship of
//! this shape was measured in water.
use crate::{Form, Kind, Ship, touch::Footing};
use glam::DVec3;
use std::f64::consts::PI;

/// kg/m³, as all water of the engine.
const DENSE: f64 = 1000.;
/// Drag of a cube that meets the flow with a face, on that face (Hoerner, Fluid-
/// Dynamic Drag, 1965, page 3-17).
const BLUNT: f64 = 1.05;
/// Water that is thinner carries nothing, m.
const FILM: f64 = 0.02;

/// Water at one place: its level and how it flows, in the axes and metres of the
/// ground.
#[derive(Clone, Copy)]
struct Pool {
    level: f64,
    flow: DVec3,
}

/// What the water does in a tick, in the axes of simulation.
#[derive(Default)]
pub struct Swum {
    /// N, and N m about the middle.
    pub force: DVec3,
    pub moment: DVec3,
    /// N on a part at a point of the design.
    pub loads: Vec<(usize, DVec3, DVec3)>,
    /// kg that move up and down with the hull.
    pub along: f64,
    /// N s to hand to the water, and where.
    shoves: Vec<(DVec3, DVec3)>,
}

/// A piece of something closed: its part, its middle, m³ and how tall it is.
type Float = (usize, DVec3, f64, f64);

/// Closed parts, cut into pieces small enough to be all wet or all dry.
fn floats(ship: &Ship) -> Vec<Float> {
    let mut all = vec![];
    let parts = ship
        .design
        .parts
        .iter()
        .enumerate()
        .filter(|(i, _)| ship.has[*i]);
    for (i, p) in parts.filter(|(_, p)| matches!(p.kind, Kind::Tank { .. } | Kind::Cabin { .. })) {
        let half = match p.form {
            Form::Box(h) | Form::Roof(h) => h,
            // A square rod as thick as the tube has pieces in the same places.
            Form::Round { below, above, half } => {
                DVec3::new(0., half, 0.)
                    + DVec3::new(1., 0., 1.) * ((below + above) / 4. * PI.sqrt())
            }
            Form::Ball(r) => DVec3::splat(r * (PI / 6.).cbrt()),
        };
        let n = (half / 0.5).ceil();
        let volume = p.form.volume() / (n.x * n.y * n.z);
        for k in 0..(n.x * n.y * n.z) as usize {
            let k = k as f64;
            let cell = DVec3::new(k % n.x, (k / n.x).floor() % n.y, (k / n.x / n.y).floor());
            all.push((
                i,
                p.at + p.turn * (half * ((2. * cell + 1.) / n - 1.)),
                volume,
                volume.cbrt(),
            ));
        }
    }
    all
}
/// How much of something that is so tall lies below a level that is `up` over
/// its middle.
fn wet(up: f64, tall: f64) -> f64 {
    (0.5 + up / tall).clamp(0., 1.)
}

impl Footing<'_> {
    /// The water at a point. How high the point is counts as in the ground.
    fn pool(&self, p: DVec3) -> Option<(Pool, f64)> {
        let [x, y, z] = self
            .stand
            .place(p)
            .on(self.origin.chart)
            .relative_to(self.origin);
        let s = self.ground.sample(x, z);
        let pool = Pool {
            level: s.height + s.water_depth,
            flow: DVec3::new(s.water_velocity[0], 0., s.water_velocity[1]),
        };
        (s.water_depth > FILM).then_some((pool, y))
    }
    /// How far a point is above the ground or the water there.
    pub fn over(&self, p: DVec3) -> f64 {
        self.pool(p)
            .map_or_else(|| self.below(p).gap, |(pool, y)| y - pool.level)
    }
}

impl Ship {
    /// Water on all of it. `pull` is what gravity gives it, m/s², `other` the N of
    /// all else that pushes, and `along` the kg of water that went with it so far.
    pub(crate) fn swim(
        &self,
        feet: &Footing,
        pull: DVec3,
        other: DVec3,
        along: f64,
        dt: f64,
    ) -> Option<Swum> {
        // One look at its middle says whether it may be wet at all.
        let (middle, own) = feet.pool(self.at.p)?;
        if own - middle.level > self.reach() {
            return None;
        }
        let (up, weight) = (-pull.normalize_or_zero(), pull.length());
        let place = |own: DVec3| self.at.q * (own - self.weighed.centre);
        let level = |arm: DVec3| {
            feet.pool(self.at.p + arm)
                .map_or((middle.level - 1e3, middle), |(p, y)| (p.level - y, p))
        };
        let mut out = Swum::default();
        let push = |out: &mut Swum, part: usize, own: DVec3, arm: DVec3, f: DVec3| {
            out.force += f;
            out.moment += arm.cross(f);
            out.loads.push((part, own, f));
        };
        // One level for each closed part, and how much more it would carry for
        // each metre deeper.
        let mut carried: Option<(usize, f64)> = None;
        let mut plan = 0.;
        let mut held = 0.;
        for (part, own, volume, tall) in floats(self) {
            let arm = place(own);
            let top = match carried {
                Some((p, top)) if p == part => top,
                _ => {
                    level(place(self.design.parts[part].at)).0 + place(self.design.parts[part].at).y
                }
            };
            carried = Some((part, top));
            let share = wet(top - arm.y, tall);
            if share > 0. {
                push(
                    &mut out,
                    part,
                    own,
                    arm,
                    up * (DENSE * weight * volume * share),
                );
                held += volume * share;
                plan += if share < 1. { volume / tall } else { 0. };
            }
        }
        // Faces that move into the water, and those that look down.
        let mut faces = vec![];
        let mut below = 0.;
        for piece in self
            .design
            .skin
            .iter()
            .filter(|s| self.has[s.part] && s.under.is_none_or(|u| !self.has[u]))
        {
            let (arm, n) = (place(piece.at), self.at.q * piece.normal);
            let (top, pool) = level(arm);
            let share = wet(
                top,
                piece.area.sqrt() * (1. - n.y * n.y).max(0.).sqrt() + 0.1,
            );
            if share > 0. {
                below += piece.area * share * (-n.y).max(0.);
                faces.push((piece.part, piece.at, arm, n, piece.area * share, pool.flow));
            }
        }
        // What has lost its walls still is as wide as what it holds.
        if faces.is_empty() && held > 0. || self.design.skin.iter().all(|s| !self.has[s.part]) {
            let size: f64 = self
                .design
                .parts
                .iter()
                .zip(&self.has)
                .filter(|(_, has)| **has)
                .map(|(p, _)| p.form.volume())
                .sum();
            let (top, pool) = level(DVec3::ZERO);
            let (share, way) = (
                wet(top, size.cbrt()),
                (self.at.v - pool.flow).normalize_or_zero(),
            );
            if share > 0. {
                faces.push((
                    self.has.iter().position(|h| *h)?,
                    self.weighed.centre,
                    DVec3::ZERO,
                    way,
                    size.powf(2. / 3.) * share,
                    pool.flow,
                ));
            }
        }
        if out.loads.is_empty() && faces.is_empty() {
            return None;
        }

        // The water that a disc as large as its wet bottom takes along on one side.
        out.along = 4. / 3. * DENSE * (below / PI).powf(1.5);
        let mass = self.weighed.mass;
        // Waves as long as it bobs with lift it with this much of the weight of
        // the water under it.
        let waves = if plan > 0. {
            let fast = (DENSE * weight * plan / (mass + out.along)).sqrt();
            let k = fast * fast / weight;
            let (x, deep) = (0.5 * k * plan.sqrt(), held / plan);
            DENSE * fast.powi(3) * plan * plan / (2. * weight)
                * ((x.sin() / x) * (-k * deep).exp()).powi(2)
        } else {
            0.
        };
        // All that only brakes, and how fast it takes energy. It does so for as long
        // as the step lasts and grows weaker as the ship slows down. With the
        // square of the speed this is exact for any step.
        let mut brakes = vec![];
        let mut power = 0.;
        for &(part, own, arm, n, area, flow) in &faces {
            let u = self.at.v + self.at.w.cross(arm) - flow;
            let into = u.dot(n).max(0.);
            let share = if below > 0. {
                area * (-n.y).max(0.) / below
            } else {
                0.
            };
            let f =
                -n * (0.5 * DENSE * BLUNT * area * into * into) - up * (waves * share * u.dot(up));
            power -= f.dot(u);
            brakes.push((part, own, arm, f));
        }
        let flow = middle.flow;
        let (v, w) = (self.at.v - flow, self.at.w);
        let rise = v.dot(up);
        let energy = mass * v.length_squared()
            + out.along * rise * rise
            + w.dot(self.inertia(self.at.q) * w);
        let left = if energy > 0. {
            1. / (1. + power * dt / energy)
        } else {
            0.
        };
        for (part, own, arm, f) in brakes {
            push(&mut out, part, own, arm, f * left);
            out.shoves.push((arm, -f * left * dt));
        }

        // More water comes along: it has to be brought to the speed of the hull.
        // What stays behind keeps its own.
        let more = (out.along - along).max(0.);
        let slowed = -rise * more / (mass + out.along) * mass / dt;
        // It is as heavy to move as the hull and the water together.
        let all = (out.force + other + pull * mass).dot(up);
        let lazy = -all * out.along / (mass + out.along);
        for &(part, own, arm, n, area, _) in faces.iter().filter(|_| below > 0.) {
            let share = area * (-n.y).max(0.) / below;
            if share > 0. {
                push(&mut out, part, own, arm, up * ((slowed + lazy) * share));
            }
        }
        Some(out)
    }
    /// Hands the current what the hull gave it. The water of a world has one speed
    /// from the top to the bed, so only shallows can take it, as for the boat. What
    /// deep water got is in [`Ship::deep`]. All that presses down goes through the
    /// water into the bed.
    pub(crate) fn shove(&mut self, feet: &mut Footing, swum: &Swum) {
        for (arm, push) in swum.shoves.iter().filter(|(_, p)| p.x.hypot(p.z) > 0.) {
            let p = self.at.p + *arm;
            let at = feet
                .stand
                .place(p)
                .on(feet.origin.chart)
                .relative_to(feet.origin);
            let t =
                ((2.5 - feet.ground.sample(at[0], at[2]).water_depth) / (2.5 - 1.)).clamp(0., 1.);
            let push = DVec3::new(push.x, 0., push.z);
            let mut took = DVec3::ZERO;
            if t > 0. {
                took = feet
                    .ground
                    .stir(at, (push * (t * t * (3. - 2. * t))).to_array())
                    .into();
            }
            self.deep += push - took;
        }
    }
}
