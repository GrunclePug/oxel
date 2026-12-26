//! What one cluster looks like: a card with a twig of that species, or the frond of a palm.
use super::array::*;
use super::{
    mesh::Skin,
    pictures::{Card, Kind},
    stand::{dice, unit},
};

pub const UP: V3 = [0., 1., 0.];
/// Golden angle.
const TURN: f64 = 2.399_963;
/// One cluster in the tree, m.
#[derive(Clone, Copy)]
pub struct Tuft {
    pub at: V3,
    pub out: V3,
    /// Level and square to `out`.
    pub side: V3,
    pub long: f64,
    /// The place on its limb that is nearest to where it grew. The thin wood between
    /// them is not in the shape, and near the eye its twig stands for that too.
    pub seat: Option<V3>,
    pub seed: u32,
    pub hangs: f64,
    pub limb: u16,
    /// 0 deep inside the crown to 1.
    pub open: f64,
    /// Away from the middle of the crown.
    pub away: V3,
    /// Breadth of a leaf over its breadth in a full cluster.
    pub fat: f64,
    /// Which of its colours, 0 to 1.
    pub tone: f64,
}
impl Tuft {
    fn dice(&self, i: usize) -> f64 {
        dice(self.seed, i as u32)
    }
    /// A place on its twig, which droops by a share of its length.
    fn axis(&self, t: f64, droop: f64) -> V3 {
        let along = add(self.at, scale(self.out, self.long * t));
        sub(along, scale(UP, droop * self.long * t * t))
    }
}

/// One of the cards of a page, as a strip along its twig that droops and hangs down on both
/// sides. Its first two corners are its foot.
pub fn card(skin: &mut Skin, cards: &[Card], kind: Kind, t: &Tuft, rows: usize) {
    let some = || cards.iter().filter(|c| c.kind == kind);
    let which = (t.dice(3) * some().count() as f64) as usize;
    let Some(card) = some().nth(which) else {
        return;
    };
    let [left, top, right, bottom] = card.at.map(f64::from);
    let [wide, high] = card.size.map(f64::from);
    let foot = card.foot.map(f64::from);
    let from = t.seat.unwrap_or(t.at);
    let tip = t.axis(1., 0.);
    let long = norm(sub(tip, from)).max(0.2 * t.long);
    let out = unit(sub(tip, from));
    // Turned about its twig, mostly with its broad side up.
    let roll = 0.9 * (t.dice(5) - 0.5);
    let flat = unit(cross(out, add(UP, scale(t.side, roll))));
    let up = cross(flat, out);
    let scale_by = long / (foot[1] * high).max(0.05);
    let half = wide * scale_by * t.fat;
    let mirror = if t.dice(6) < 0.5 { -1. } else { 1. };
    (skin.tone, skin.open) = (t.tone, t.open);
    let mut last = [0; 2];
    for row in 0..=rows {
        let share = row as f64 / rows as f64;
        let middle = sub(
            add(from, scale(out, share * long)),
            scale(UP, 0.22 * long * share * share),
        );
        let ends = [0., 1.].map(|x: f64| {
            let aside = (x - foot[0]) * half * mirror;
            let p = add(
                add(middle, scale(flat, aside)),
                scale(up, -0.35 * aside.abs()),
            );
            // Lit as a piece of the crown and as what it is.
            let face = add(scale(up, 0.6), scale(flat, 0.5 * aside.signum()));
            let n = unit(add(t.away, face));
            let uv = [
                left + x * (right - left),
                top + (1. - share) * foot[1] * (bottom - top),
            ];
            skin.vertex(p, n, uv, t.hangs, t.limb, 0.35 + 0.65 * share)
        });
        if row > 0 {
            skin.face(last[0], last[1], ends[0]);
            skin.face(last[1], ends[1], ends[0]);
        }
        last = ends;
    }
}

/// Places and directions along a frond that arches under its weight.
fn arch(t: &Tuft, steps: usize) -> Vec<(V3, V3)> {
    const FINE: usize = 24;
    let mut at = add(t.at, scale(t.out, 0.02 * t.long));
    let mut way = t.out;
    let all = (0..=FINE).map(|_| {
        let here = (at, way);
        at = add(at, scale(way, t.long / FINE as f64));
        way = unit(sub(way, scale(UP, 1.75 / FINE as f64)));
        here
    });
    all.step_by(FINE / steps).collect()
}
/// A frond of a coconut palm: a long arched rib with a curtain of narrow
/// leaflets on both sides.
pub fn frond(skin: &mut Skin, t: &Tuft, count: usize) {
    let l = t.long;
    (skin.tone, skin.open) = (t.tone, t.open);
    if count < 12 {
        // Two roofs that share the rib.
        let rib = arch(t, 2);
        for (i, s) in [1., -1.].into_iter().enumerate() {
            let edge = add(
                rib[1].0,
                sub(
                    scale(t.side, s * 0.21 * t.fat * l),
                    scale(UP, 0.12 * t.fat * l),
                ),
            );
            skin.leaf(t, [rib[0].0, edge, rib[1].0], i);
            skin.leaf(t, [rib[1].0, edge, rib[2].0], i);
        }
        return;
    }
    let fine = count > 200;
    let rib = arch(t, 24);
    let on = |s: f64| {
        let i = ((s * 24.) as usize).min(23);
        let part = s * 24. - i as f64;
        let ((a, u), (b, v)) = (rib[i], rib[i + 1]);
        let mix = |a: V3, b: V3| add(a, scale(sub(b, a), part));
        (mix(a, b), unit(mix(u, v)))
    };
    let each = if fine { 3 } else { 1 };
    let pairs = count / each / 2;
    for i in 0..2 * pairs {
        let s = if i % 2 == 0 { 1. } else { -1. };
        let along = 0.13 + 0.87 * (i as f64 + 0.5) / (2 * pairs) as f64;
        let (from, way) = on(along);
        let level = 0.75 + 0.35 * t.dice(i);
        let long = l * 0.27 * (3.4 * (along - 0.08)).min(1.) * (1.1 - 0.92 * along.powi(4));
        let first = unit(sub(
            add(scale(t.side, s * level), scale(way, 0.55)),
            scale(UP, 0.25),
        ));
        let last = unit(sub(first, scale(UP, 0.9)));
        let knee = add(from, scale(first, 0.5 * long));
        let tip = add(knee, scale(last, 0.5 * long));
        let half = scale(way, 0.0062 * l * t.fat);
        if fine {
            let (a, b) = (add(knee, half), sub(knee, half));
            let foot = scale(half, 0.7);
            skin.leaf(t, [add(from, foot), sub(from, foot), a], i);
            skin.leaf(t, [sub(from, foot), b, a], i);
            skin.leaf(t, [a, b, tip], i);
        } else {
            skin.leaf(t, [add(from, half), sub(from, half), tip], i);
        }
    }
}
/// The rib of a frond.
pub fn rib(skin: &mut Skin, t: &Tuft, steps: usize) {
    let rib = arch(t, steps);
    for (i, w) in rib.windows(2).enumerate() {
        let r = |i: usize| 0.028 * (1. - 0.88 * i as f64 / steps as f64);
        skin.tube([w[0].0, w[1].0], [r(i), r(i + 1)], 3, t.hangs, t.limb, 0.3);
    }
}

/// A coconut under the fronds.
pub fn nut(skin: &mut Skin, t: &Tuft, index: usize) {
    let a = index as f64 * TURN;
    let r = 0.11;
    let at = add(
        t.at,
        [0.24 * a.cos(), -0.12 - 0.1 * t.dice(index), 0.24 * a.sin()],
    );
    let ring = |y: f64, r: f64| (add(at, [0., y, 0.]), r, 0., t.hangs, 0.);
    let rings = [
        ring(-1.2 * r, 0.02),
        ring(-0.6 * r, 0.85 * r),
        ring(0.5 * r, 0.9 * r),
        ring(1.2 * r, 0.02),
    ];
    skin.rings(&rings, [[1., 0., 0.], [0., 0., -1.]], 6, t.limb)
}

/// Snow along a bare twig, one triangle on edge.
pub fn line(skin: &mut Skin, t: &Tuft, depth: f64) {
    let high = scale(UP, depth.min(0.12 * t.long));
    skin.leaf(t, [t.at, add(t.at, high), t.axis(0.9, 0.1)], 0)
}
/// Snow that lies on a cluster: a low roof over it of three triangles.
pub fn pad(skin: &mut Skin, shape: &str, t: &Tuft, depth: f64) {
    let (long, wide, foot) = match shape {
        "spruce" => (0.92, 0.36, 0.),
        "pine" => (0.8, 0.42, 0.1),
        _ => (0.85, 0.3, 0.05),
    };
    let l = t.long;
    let lift = scale(UP, 0.02 + 0.03 * l);
    let flat = unit([t.out[0], 0.45 * t.out[1], t.out[2]]);
    let on = |a: f64, s: f64| {
        let p = add(t.at, scale(flat, a * l));
        add(add(p, scale(t.side, s * l)), lift)
    };
    let (a, b, tip) = (on(foot, wide), on(foot + 0.1, -wide), on(long, 0.));
    let top = add(on(0.4 * long + foot, 0.), scale(UP, depth.min(0.3 * l)));
    for (i, [p, q]) in [[a, b], [b, tip], [tip, a]].into_iter().enumerate() {
        skin.leaf(t, [p, q, top], i);
    }
}
