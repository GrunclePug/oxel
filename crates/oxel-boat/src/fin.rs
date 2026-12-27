//! Rudders, skegs and the legs of outboards: short wings in whatever water
//! reaches them. Lift and stall follow Whicker and Fehlner 1958.
use crate::body::*;
use crate::foil::*;
use glam::DVec3;
use std::f64::consts::PI;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct Fin {
    /// Quarter chord at the root, in axes of the hull.
    pub root: DVec3,
    /// From root to tip, and from nose to tail, both of their true length.
    pub span: DVec3,
    pub chord: DVec3,
    /// Thickness over chord.
    pub thick: f64,
    /// Span over chord, doubled where a hull or plate closes the root.
    pub aspect: f64,
}

impl Fin {
    /// Coefficients at a flow of `s` across and `c` along the chord.
    pub fn foil(&self, reynolds: f64) -> Foil {
        let a = self.aspect;
        let section = 0.9 * 2. * PI;
        Foil {
            slope: section * a / ((a * a + 4.).sqrt() + 1.8),
            camber: 0.,
            // Half the lift is lost 3 degrees past the largest one, which was
            // measured at aspect ratios 1 and 3, ahead and astern.
            stall: [19.2 + 23.2 / a, 11. + 21. / a].map(|d| (d.to_radians()).sin()),
            soft: 0.02,
            plate: 1.17,
            skin: 2. * friction(reynolds) * (1. + 2. * self.thick + 60. * self.thick.powi(4)),
            cross: 0.8 / a,
            induced: 1. / (0.9 * PI * a),
            thick: self.thick,
        }
    }
    /// Force of the water in strips along the span. `turned` is the hull's
    /// turn times the fin's own, `flow` gives the water at a place in the world
    /// and `level` its surface. Returns the wrench about the body's centre.
    pub fn load(
        &self,
        body: &Body,
        centre: DVec3,
        steer: glam::DQuat,
        level: f64,
        flow: impl Fn(DVec3) -> DVec3,
    ) -> Six {
        self.strips(
            body,
            centre,
            steer,
            |p| (p.y < level).then(|| (level, flow(p))),
            |_, _| {},
        )
    }

    /// A long moving blade may cross a shore or a wave between root and tip.
    /// Sample each strip and return its load at the point where it acts.
    pub(crate) fn strips(
        &self,
        body: &Body,
        centre: DVec3,
        steer: glam::DQuat,
        water: impl Fn(DVec3) -> Option<(f64, DVec3)>,
        mut loaded: impl FnMut(DVec3, DVec3),
    ) -> Six {
        const STRIPS: usize = 6;
        let turn = body.turn;
        let along = turn * steer * self.chord;
        let chord = along.length();
        let tail = along / chord;
        let down = turn * steer * self.span;
        let across = down.normalize().cross(tail);
        let mut sum = [0.; 6];
        for i in 0..STRIPS {
            let arm = turn * (self.root - centre) + down * ((i as f64 + 0.5) / STRIPS as f64);
            let place = body.at + arm;
            let Some((level, flow)) = water(place) else {
                continue;
            };
            let depth = level - place.y;
            if depth <= 0. {
                continue;
            }
            // Water past the strip, without what runs along the span.
            let past = flow - body.point(arm);
            let (s, c) = (past.dot(across), past.dot(tail));
            let speed = s.hypot(c);
            if speed < 1e-6 {
                continue;
            }
            let q = 0.5 * RHO * speed * speed;
            let foil = self.foil(speed * chord / NU);
            // The back is open to the air when the fin pierces the surface at
            // a steep angle, else only vapour can fill it.
            let steep = ((s / speed).abs() / foil.stall[usize::from(c < 0.)]).min(1.);
            let pierced =
                self.span.length() * 0.2 > level - (body.at + turn * (self.root - centre)).y;
            let head = RHO * body.gravity * depth;
            let sigma = if pierced && steep > 0.6 {
                head / q
            } else {
                (crate::prop::AIR - crate::prop::VAPOUR + head) / q
            };
            let f = foil.force(s / speed, c / speed, sigma, f64::INFINITY);
            let area = chord * down.length() / STRIPS as f64;
            let force = (across * f.normal + tail * f.along) * (q * area);
            loaded(place, force);
            let k = wrench(arm, force);
            add(&mut sum, 1., &k);
        }
        sum
    }
}
