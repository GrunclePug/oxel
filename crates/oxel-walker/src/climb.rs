//! Overhead clearance, and a step up with a hand on the lip while that is in reach.
use crate::{
    Person, Touch,
    person::{along, dot2, flat, heading, len, level, side},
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
    /// Lower the head for a lintel a step ahead. Crouch in a lower tunnel until clear of it.
    pub(crate) fn headroom(&self) -> f64 {
        if self.floating || self.fall.is_some() || self.decks.is_empty() {
            return 0.;
        }
        let moves = self.moves();
        let speed = len(moves);
        let dist = (0.42 * speed).min(1.45);
        let dir = moves.map(|v| if speed > 1e-6 { v / speed } else { 0. });
        let steps = (dist / 0.35).ceil().max(1.) as usize;
        let mut room = 2.;
        for d in self.decks.iter().filter(|d| !d.boxes.is_empty()) {
            for i in 0..=steps {
                let s = dist * i as f64 / steps as f64;
                let [x, z] = along(flat(self.hip), dir, s);
                if let Some(gap) = d.ceiling([x, self.level, z], self.origin)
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

    /// A jump into a square-on, waist-high obstacle. Free hand and opposite boot need a place.
    pub(crate) fn mount(&self, ahead: f64) -> Option<Mount> {
        if self.decks.is_empty() || self.shovel.is_some() || self.intent.crouch || self.roof > 0.5 {
            return None;
        }
        let speed = len(self.wish);
        if speed < 0.2 || dot2(self.wish, heading(self.yaw)) < 0.72 * speed {
            return None;
        }
        let dir = self.wish.map(|w| w / speed);
        let hand = [1, 0].into_iter().find(|&i| self.hands[i].is_none())?;
        let own = side(self.yaw, hand);
        for i in 0..=8 {
            let over = along(flat(self.hip), dir, 0.2 + 0.06 * f64::from(i));
            let at = |out: f64| {
                let [x, z] = along(over, own, out);
                [x, self.level + 1.04, z]
            };
            let firm = |(_, d): &(usize, &crate::Deck)| !d.boxes.is_empty() && d.grip > 0.3;
            for (deck, d) in self.decks.iter().enumerate().filter(firm) {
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
        let touch = Touch {
            along: level(heading(self.yaw)),
            ..Touch::new(at, DOWN)
        };
        Some((m.hand, touch))
    }

    /// The wrist cannot pull on a surface it rests on, or push harder along it than it grips.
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
        let relative = sub(self.velocity, d.velocity_at(palm, self.origin, ahead));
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
