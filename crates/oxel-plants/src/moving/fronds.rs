//! A palm carries individual ribs, all at its bud. Its crown is built only
//! for a moving tree near a body. A rib shares its centreline with the leaf.
use super::{Comb, Contact, Moving};
use crate::{around::Guest, math::*, shape};
use std::sync::Arc;

/// Tip displacement and translation after the stalk parts, in world axes, m.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frond {
    pub bend: DVec3,
    pub travel: DVec3,
    pub broken: bool,
}

impl Frond {
    pub(crate) fn towards(self, next: Self, share: f64) -> Self {
        Self {
            bend: self.bend.lerp(next.bend, share),
            travel: self.travel.lerp(next.travel, share),
            broken: next.broken,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Tip {
    at: Frond,
    speed: DVec3,
}

#[derive(Clone, Debug)]
pub(super) struct Crown {
    ribs: Arc<[shape::Rib]>,
    tips: Vec<Tip>,
}

// Green petiole, 70 by 30 mm at full size. Measured section and assumptions
// about elasticity, rupture stress and damping are in data/GROWTH.md.
const WIDTH: f64 = 0.070;
const DEPTH: f64 = 0.030;
const BENDS: f64 = 1.5e9 * WIDTH * DEPTH * DEPTH * DEPTH / 4.; // 3 EI, N m²
const BREAKS: f64 = 18e6 * WIDTH * DEPTH * DEPTH / 6.; // stress times section modulus, N m

/// From a fraction along the rib to its share of the bend at the tip.
/// The renderer uses the same cantilever curve.
fn flex(s: f64) -> f64 {
    s * s * (1.5 - 0.5 * s)
}

impl Crown {
    pub(super) fn for_body(body: &Moving, look: u32, turn: DQuat) -> Self {
        let ribs = shape::ribs(&body.tree, look, turn);
        Self {
            tips: vec![Tip::default(); ribs.len()],
            ribs: ribs.into(),
        }
    }

    pub(super) fn moving(&self) -> bool {
        self.tips
            .iter()
            .any(|t| t.speed.length_squared() > 1e-5 || t.at.bend.length_squared() > 1e-5)
    }
    pub(super) fn damaged(&self) -> bool {
        self.tips.iter().any(|t| t.at.broken)
    }

    /// Exact free response of a damped spring between two observations.
    /// A broken stalk falls under local gravity. Its separate translation
    /// leaves the rest of the crown on the tree.
    pub(super) fn advance(&mut self, dt: f64, gravity: f64, high: f64) {
        let (sin, cos) = (10. * dt).sin_cos();
        let decay = (-7. * dt).exp();
        for (blade, tip) in self.ribs.iter().zip(&mut self.tips) {
            if tip.at.broken {
                tip.at.bend *= decay;
                let floor = -high - blade.long;
                let gap = tip.at.travel.y - floor;
                if gap <= 0. {
                    continue;
                }
                let fall = dt * (tip.speed - 0.5 * gravity * dt * DVec3::Y);
                if fall.y > -gap {
                    tip.at.travel += fall;
                    tip.speed.y -= gravity * dt;
                } else {
                    // Integrate only to impact, also along the ground. A
                    // longer last observation must not throw it farther.
                    let down = (tip.speed.y.powi(2) + 2. * gravity * gap).sqrt();
                    let time = 2. * gap / (down - tip.speed.y);
                    tip.at.travel += tip.speed * time;
                    tip.at.travel.y = floor;
                    tip.speed = DVec3::ZERO;
                }
                continue;
            }
            let (x, v) = (tip.at.bend, tip.speed);
            tip.at.bend = decay * (x * cos + (v + 7. * x) * (sin / 10.));
            tip.speed = decay * (v * cos - (149. * x + 7. * v) * (sin / 10.));
        }
    }

    /// One resultant per rib and vehicle. The broad, flexible fans either
    /// side of the rachis first open a quarter of the way along the leaf.
    pub(super) fn touch(&self, body: &Moving, guests: &[Guest], into: &mut Vec<Comb>) {
        let Some(last) = body.links.last() else {
            return;
        };
        let mut link = body.links.len() - 1;
        let mut base = body.at;
        for l in &body.links[..link] {
            base += l.long * l.axis();
        }
        for (index, (blade, tip)) in self.ribs.iter().zip(&self.tips).enumerate() {
            if tip.at.broken || blade.hangs > last.from + last.long {
                continue;
            }
            // Ribs come from the youngest to the oldest, down the collar.
            while link > 0 && blade.hangs <= body.links[link].from {
                link -= 1;
                let lower = &body.links[link];
                base -= lower.long * lower.axis();
            }
            let l = &body.links[link];
            if blade.hangs < l.from {
                break;
            }
            let position = |k: usize| {
                let s = k as f64 / shape::RIB_STEPS as f64;
                base + l.turn * (blade.points[k] - l.from * DVec3::Y) + flex(s) * tip.at.bend
            };
            let start = position(0);
            for (guest, g) in guests.iter().enumerate() {
                if g.is_tree()
                    || start.distance_squared(g.at)
                        > (g.size + blade.long + 1. + tip.at.bend.length()).powi(2)
                {
                    continue;
                }
                let mut best = None;
                let mut most = 0.;
                let mut a = start;
                for k in 0..shape::RIB_STEPS {
                    let b = position(k + 1);
                    let mid = (k as f64 + 0.5) / shape::RIB_STEPS as f64;
                    let spread = ((mid - 0.22) * 6.).min(4. * (1. - mid)).clamp(0., 1.);
                    let radius = (0.035 + 0.43 * spread) * blade.scale();
                    if a.distance_squared(g.at) < (g.size + radius + a.distance(b)).powi(2) {
                        for shape in &g.shapes {
                            if !shape.is_near(g, a, b, radius) {
                                continue;
                            }
                            let (s, on, out, gap) = shape.near(g, a, b);
                            if gap >= radius {
                                continue;
                            }
                            let share = (k as f64 + s) / shape::RIB_STEPS as f64;
                            let weight = flex(share);
                            let deep = radius - gap + weight * tip.at.bend.dot(out);
                            let lever = (share * blade.long).max(0.15);
                            let score = deep / lever;
                            if score <= most {
                                continue;
                            }
                            most = score;
                            best = Some(Comb {
                                link,
                                contact: Contact::Frond(index),
                                arm: on - base,
                                out,
                                deep,
                                across: (on - start).cross(out).length() / lever,
                                lever,
                                speed: g.speed(on),
                                guest,
                            });
                        }
                    }
                    a = b;
                }
                into.extend(best);
            }
        }
    }
    pub(super) fn drag(&self, i: usize, c: &Comb) -> DVec3 {
        -flex((c.lever / self.ribs[i].long).min(1.)) * self.tips[i].at.bend
    }
    /// A short arm on the petiole is stiff. At the same pressure near the
    /// tip the leaf folds aside. Limit the load at the breaking moment.
    pub(super) fn load(&self, i: usize, c: &Comb, deep: f64) -> [f64; 2] {
        let scale = self.ribs[i].scale();
        let k = (BENDS * scale.powi(4) / c.lever.powi(3)).min(12000.);
        let limit = BREAKS * scale.powi(3) / (c.lever * c.across.max(0.25));
        if k * deep >= limit {
            [limit, 0.]
        } else {
            [k * deep, k]
        }
    }
    pub(super) fn press(
        &mut self,
        i: usize,
        c: &Comb,
        deep: f64,
        force: DVec3,
        relative: DVec3,
        dt: f64,
    ) {
        let blade = &self.ribs[i];
        let tip = &mut self.tips[i];
        let w = flex((c.lever / blade.long).min(1.)).max(0.03);
        let along = relative.dot(c.out);
        let slide = relative - along * c.out;
        let drag = slide * (0.45 * dt);
        let target = tip.at.bend + c.out * (deep / w - tip.at.bend.dot(c.out)) + drag / w;
        let moment = force.dot(c.out) * c.lever * c.across.max(0.25);
        if moment >= 0.999 * BREAKS * blade.scale().powi(3) || target.length() > 0.88 * blade.long {
            tip.at.broken = true;
            tip.speed = (0.45 * relative).clamp_length_max(5.);
        } else {
            tip.at.bend = target;
            tip.speed = ((along * c.out + 0.45 * slide) / w).clamp_length_max(6.);
        }
    }
}

impl Moving {
    /// Only an awake palm can carry these. No standing tree owns any ribs.
    pub(crate) fn face_fronds(&mut self, look: u32, turn: DQuat) {
        if self.tree.kind.palm > 0. && self.fronds.is_none() {
            self.fronds = Some(Box::new(Crown::for_body(self, look, turn)));
        }
    }
    pub fn fronds(&self) -> impl Iterator<Item = Frond> + '_ {
        self.fronds.iter().flat_map(|c| c.tips.iter().map(|t| t.at))
    }
}

#[test]
fn a_frond_follows_the_car_then_recovers_or_breaks_at_the_stalk() {
    let tree = crate::Tree::new(&crate::species::PALM, 0.30, 2.);
    let palm = Moving::trunk(&tree, DVec3::ZERO, DQuat::IDENTITY);
    let during = |hz: u32| {
        let mut crown = Crown::for_body(&palm, 1, DQuat::IDENTITY);
        let blade = 10;
        let hit = Comb {
            contact: Contact::Frond(blade),
            link: 0,
            arm: DVec3::ZERO,
            out: DVec3::Z,
            speed: DVec3::X * 3.,
            across: 1.,
            lever: 0.8 * crown.ribs[blade].long,
            deep: 0.2,
            guest: 0,
        };
        let force = crown.load(blade, &hit, hit.deep)[0];
        crown.press(blade, &hit, hit.deep, force * hit.out, hit.speed, 0.02);
        let tip = &crown.tips[blade].at;
        assert!(!tip.broken && tip.bend.z >= hit.deep && tip.bend.x > 0.01);
        let dt = 1. / f64::from(hz);
        for _ in 0..hz {
            crown.advance(dt, STANDARD_GRAVITY, tree.height);
        }
        let back = crown.tips[blade].at.bend;
        assert!(back.length() < 0.001, "{back:?}");
        let stalk = Comb { lever: 0.55, ..hit };
        let load = crown.load(blade, &stalk, hit.deep)[0];
        assert!(load > 10. * force);
        crown.press(blade, &stalk, hit.deep, load * hit.out, hit.speed, 0.02);
        assert!(crown.tips[blade].at.broken);
        for _ in 0..2 * hz {
            crown.advance(dt, STANDARD_GRAVITY, tree.height);
        }
        let fallen = crown.tips[blade].at.travel;
        assert!(fallen.y < -tree.height && fallen.x > 0.5);
        assert!(!crown.moving() && crown.tips.iter().filter(|t| t.at.broken).count() == 1);
        (back, fallen)
    };
    let (back, fallen) = during(30);
    for hz in [60, 144] {
        let (b, f) = during(hz);
        assert!(b.distance(back) < 1e-10);
        assert!(
            f.distance(fallen) < 1e-10,
            "{f:?} at {hz} Hz, {fallen:?} at 30 Hz"
        );
    }
}
