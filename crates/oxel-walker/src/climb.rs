//! Overhead clearance and a step up with a hand on the lip. The hand has a
//! place on a real deck, just as a foot has. It can help only while in reach.
use crate::{
    Person, Touch,
    person::{heading, side},
};
use oxel_systems::math::*;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
pub(crate) struct Mount {
    pub deck: usize,
    pub hand: usize,
    pub palm: Vec3,
    pub life: f64,
}

impl Mount {
    pub(crate) fn valid(&self, decks: usize) -> bool {
        self.deck < decks
            && self.hand < 2
            && self.palm.into_iter().all(f64::is_finite)
            && (0.0..=1.1).contains(&self.life)
    }
}
impl Person {
    /// Look a step ahead for a lintel. Lower the head for one at eye level.
    /// A tunnel lower than that calls for a crouch, then keeps it until clear.
    pub(crate) fn headroom(&self) -> f64 {
        if self.floating || self.fall.is_some() || self.decks.is_empty() {
            return 0.;
        }
        let [x, _, z] = self.hip;
        let [vx, _, vz] = sub(self.velocity, self.carried);
        let speed = vx.hypot(vz);
        let dist = (0.42 * speed).min(1.45);
        let dir = if speed > 1e-6 {
            [vx / speed, vz / speed]
        } else {
            [0., 0.]
        };
        let steps = (dist / 0.35).ceil().max(1.) as usize;
        let mut room = 2.;
        for d in self.decks.iter().filter(|d| !d.boxes.is_empty()) {
            for i in 0..=steps {
                let s = dist * i as f64 / steps as f64;
                let at = [x + dir[0] * s, self.level, z + dir[1] * s];
                if let Some(gap) = d.ceiling(at, self.origin)
                    && gap >= 1.23
                    && gap < room
                    && (gap >= 1.51 || self.limbs.crouches() > 0.5)
                {
                    room = gap;
                }
            }
        }
        ((1.83 - room) / 0.42).clamp(0., 1.)
    }

    /// A jump into a square-on, waist-high obstacle with a free hand.
    /// The hand and the opposite boot must both have somewhere to go.
    pub(crate) fn mount(&self, ahead: f64) -> Option<Mount> {
        if self.decks.is_empty() || self.shovel.is_some() || self.intent.crouch || self.roof > 0.5 {
            return None;
        }
        let [x, z] = self.wish;
        let speed = x.hypot(z);
        let [fx, fz] = heading(self.yaw);
        if speed < 0.2 || x * fx + z * fz < 0.72 * speed {
            return None;
        }
        let dir = [x / speed, z / speed];
        let hand = [1, 0].into_iter().find(|&i| self.hands[i].is_none())?;
        let [ox, oz] = side(self.yaw, hand);
        for i in 0..=8 {
            let far = 0.2 + 0.06 * f64::from(i);
            let at = |out: f64| {
                [
                    self.hip[0] + dir[0] * far + ox * out,
                    self.level + 1.04,
                    self.hip[2] + dir[1] * far + oz * out,
                ]
            };
            for (deck, d) in self
                .decks
                .iter()
                .enumerate()
                .filter(|(_, d)| !d.boxes.is_empty() && d.grip > 0.3)
            {
                let put = |out| d.top(at(out), self.origin, ahead);
                let Some((top, n)) = put(0.24) else { continue };
                if n[1] < 0.94
                    || top < self.level + self.habit.step_up + 0.01
                    || put(-0.12).is_none_or(|(foot, _)| (foot - top).abs() > 0.06)
                {
                    continue;
                }
                let [x, _, z] = at(0.24);
                let palm = d.local([x, top, z], self.origin, ahead);
                return Some(Mount {
                    deck,
                    hand,
                    palm,
                    life: 0.,
                });
            }
        }
        None
    }

    pub(crate) fn lip(&self, ahead: f64) -> Option<Vec3> {
        let m = self.mount?;
        let d = self.decks.get(m.deck)?;
        (!d.boxes.is_empty()).then(|| d.world(m.palm, self.origin, ahead))
    }

    pub(crate) fn helping_hand(&self, ahead: f64) -> Option<(usize, Touch)> {
        let m = self.mount?;
        let at = sub(self.lip(ahead)?, self.hip);
        if self.hands[m.hand].is_some() || at[1] < -0.38 || norm(at) > 0.82 {
            return None;
        }
        let [x, z] = heading(self.yaw);
        Some((
            m.hand,
            Touch {
                along: [x, 0., z],
                ..Touch::new(at, [0., -1., 0.])
            },
        ))
    }

    /// Push forward off the lip as the knees come up. The wrist cannot pull
    /// on a surface it merely rests on, or push harder along it than it grips.
    pub(crate) fn vault(&mut self, ahead: f64, h: f64) -> Vec3 {
        let Some(mut m) = self.mount.take() else {
            return [0.; 3];
        };
        m.life += h;
        let Some(d) = self.decks.get(m.deck).filter(|d| !d.boxes.is_empty()) else {
            return [0.; 3];
        };
        let palm = d.world(m.palm, self.origin, ahead);
        let arm = sub(palm, self.hip);
        if m.life > 1.1
            || self.level > palm[1] - 0.05
            || norm(arm) > 1.1
            || self.hands[m.hand].is_some()
        {
            return [0.; 3];
        }
        self.mount = Some(m);
        let reach =
            ((0.40 + arm[1]) / 0.18).clamp(0., 1.) * ((0.8 - norm(arm)) / 0.15).clamp(0., 1.);
        let weight = self.mass() * self.gravity;
        let up = 0.35 * weight * self.grasps[m.hand].0 * reach;
        let centre = d.world([0.; 3], self.origin, ahead);
        let relative = sub(self.velocity, d.velocity_at(sub(palm, centre)));
        if up <= 0. || relative[1] <= 0. || self.spring.is_some_and(|s| s.speed == 0.) {
            return [0.; 3];
        }
        let [x, z] = [0, 1].map(|k| self.wish[k] - relative[2 * k]);
        let give = (self.mass() / 0.14).min(d.grip * up / x.hypot(z).max(1e-9));
        let force = [give * x, up, give * z];
        let impulse = scale(force, h);
        self.decks[m.deck].push(palm, scale(impulse, -1.), self.origin, ahead);
        self.books.feet = add(self.books.feet, impulse);
        force
    }
}
