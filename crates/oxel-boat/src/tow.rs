//! A towing tank: a hull held on its course and pulled at its centre of mass,
//! free to rise and pitch.
use crate::body::*;
use crate::hull::{Hull, Wet};
use crate::waves::{Among, Patch};
use glam::{DQuat, DVec3};
use oxel_ground::systems::GRAVITY;

pub struct Tank {
    pub hull: Hull,
    pub mass: f64,
    /// Centre of mass from the transom at the keel.
    pub centre: DVec3,
    /// Radii of gyration: pitch and yaw, roll.
    pub gyration: [f64; 2],
    pub sea: Sea,
    /// Cells of the wave patch, or none.
    pub patch: Option<usize>,
    pub step: f64,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    /// Newtons that hold the hull back, and the part of friction.
    pub drag: f64,
    pub friction: f64,
    /// Degrees, bow up.
    pub trim: f64,
    /// Rise of the centre of mass from rest, m.
    pub rise: f64,
    /// Side force to port, N, and moments about the transom at the keel, in
    /// axes of the hull, N m.
    pub side: f64,
    pub turning: f64,
    pub rolling: f64,
}

impl Tank {
    pub fn body(&self) -> Body {
        let [pitch, roll] = self.gyration;
        let k = DVec3::new(pitch * pitch, pitch * pitch, roll * roll);
        Body::new(self.mass, k * self.mass)
    }
    /// Lets the hull settle at rest.
    pub fn rest(&self) -> Body {
        let mut body = self.body();
        let weight = self.mass / crate::foil::RHO;
        for _ in 0..4000 {
            let (volume, centre) = self.hull.afloat(&body, self.centre);
            let area = weight / (0.2 * self.hull.length());
            body.at.y += (volume - weight) / (area * self.hull.length()).max(1e-9) * 0.1;
            let tip = volume * centre.z / (weight * self.hull.length() * 2.);
            body.turn = DQuat::from_rotation_x(-tip.clamp(-0.01, 0.01) * 0.5) * body.turn;
        }
        body
    }
    /// Runs at `speed` for `time` seconds. Reads the mean of the last quarter
    /// and hands every step to `watch`.
    pub fn run(
        &mut self,
        speed: f64,
        time: f64,
        start: &Body,
        mut watch: impl FnMut(f64, &Body, &Wet, Option<&Patch>),
    ) -> Reading {
        let mut body = *start;
        let rest = body.at.y;
        body.free = [0., body.free[1], 0., body.free[3], 0., 0.];
        body.velocity = DVec3::new(0., 0., speed);
        self.hull.forget();
        let mut patch = self
            .patch
            .map(|n| Patch::of(&mut self.hull, &body, self.centre, n));
        let count = (time / self.step) as usize;
        let mut sum = Reading::default();
        let mut taken = 0.;
        let mut sea = self.sea;
        for i in 0..count {
            let water = Among {
                sea: &sea,
                patch: patch.as_ref(),
            };
            let free = [0., -GRAVITY * self.step * body.free[1], 0., 0., 0., 0.];
            let wet = self.hull.step(&body, self.centre, &free, &water, self.step);
            let w = self.mass * GRAVITY;
            let mut all = wet.impulse;
            all[1] -= w * self.step;
            body.push(&all);
            if let Some(p) = &mut patch {
                p.sunk = wet.sunk;
                for (at, half, load) in &wet.loads {
                    p.press(*at, *half, *load);
                }
                p.follow(body.at, body.velocity, self.step, 1e3);
            }
            body.drift(self.step);
            if let Some(p) = patch.as_mut().filter(|p| p.fresh()) {
                p.read(self.hull.lines(&body, self.centre));
            }
            sea.time += self.step;
            watch(i as f64 * self.step, &body, &wet, patch.as_ref());
            if i >= count * 3 / 4 {
                let f = DVec3::new(wet.impulse[0], wet.impulse[1], wet.impulse[2]) / self.step;
                let m = DVec3::new(wet.impulse[3], wet.impulse[4], wet.impulse[5]) / self.step;
                let own = body.turn.inverse();
                let (force, about) = (own * f, own * m + self.centre.cross(own * f));
                taken += 1.;
                sum.drag -= f.z;
                sum.friction -= wet.rubbed.z / self.step;
                sum.trim += (body.turn * DVec3::Z).y.asin().to_degrees();
                sum.rise += body.at.y - rest;
                sum.side += force.x;
                sum.turning += about.y;
                sum.rolling += about.z;
            }
        }
        for v in [
            &mut sum.drag,
            &mut sum.friction,
            &mut sum.trim,
            &mut sum.rise,
            &mut sum.side,
            &mut sum.turning,
            &mut sum.rolling,
        ] {
            *v /= taken;
        }
        sum
    }
}
