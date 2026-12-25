//! What one cluster looks like: a twig of that species and small opaque
//! triangles that grow on it. All of them take a number of triangles and stay
//! near it. The last corner of a triangle is the point of the leaf, so that
//! whoever cuts leaves out of them knows which way they grow.
use super::array::*;
use super::{
    mesh::Skin,
    stand::{dice, unit},
};

pub const UP: V3 = [0., 1., 0.];
/// Golden angle.
const TURN: f64 = 2.399_963;
/// Share of the way from the point of a leafy twig to the wood that carries it that its
/// triangle covers. Whoever cuts leaves out of it lets it go on to there.
pub const BLADE: f64 = 0.65;

/// One cluster in the tree, m.
#[derive(Clone, Copy)]
pub struct Tuft {
    pub at: V3,
    pub out: V3,
    /// Level and square to `out`, and what is left of up.
    pub side: V3,
    pub up: V3,
    pub long: f64,
    /// Share of its length that lies behind the place where it grew, as it is drawn
    /// longer than it was. 0 where that does not show.
    pub behind: f64,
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
    /// A direction from its own axes.
    fn way(&self, out: f64, side: f64, up: f64) -> V3 {
        let flat = add(scale(self.out, out), scale(self.side, side));
        unit(add(flat, scale(self.up, up)))
    }
    /// A twig as it grew, moved so that it begins at its limb and has the same tip:
    /// the stretch of it that carries something.
    fn carries(&self, [from, to]: [V3; 2]) -> [V3; 2] {
        let Some(seat) = self.seat else {
            return [from, to];
        };
        let way = sub(to, seat);
        let bare = dot(sub(from, seat), way) / dot(way, way).max(1e-12);
        [along([seat, to], bare.clamp(-1., 1.)), to]
    }
    /// Where such a twig begins. Some reach across their limb.
    fn begins(&self, [from, to]: [V3; 2]) -> V3 {
        let far = |p: V3| norm(sub(to, p));
        let seat = self.seat.filter(|s| far(*s) > far(from));
        seat.unwrap_or(from)
    }
}

/// Both ends of the twig that carries the leaves of a cluster.
fn twig(shape: &str, t: &Tuft) -> [V3; 2] {
    let grew = t.axis(t.behind, 0.);
    t.carries(match shape {
        // It hangs on both sides of the limb.
        "spruce" => [t.at, t.axis(1., 0.15)],
        "pine" => [grew, add(t.axis(0.15, 0.), scale(brush(t), 0.62 * t.long))],
        "birch" => [grew, t.axis(1., 0.35)],
        _ => [grew, t.axis(0.9, 0.05)],
    })
}
fn along([from, to]: [V3; 2], share: f64) -> V3 {
    add(from, scale(sub(to, from), share))
}
/// The way of a shoot of pine, which turns up.
fn brush(t: &Tuft) -> V3 {
    unit(add(t.out, scale(UP, 0.6)))
}
/// That twig as one triangle from its limb on, without which its leaves would hang
/// in the air.
pub fn stalk(skin: &mut Skin, shape: &str, t: &Tuft) {
    let ends = twig(shape, t);
    let from = t.begins(ends);
    let long = norm(sub(ends[1], from));
    skin.blade(t, from, ends[1], (0.015 * long).max(0.008), 0)
}
/// A leaf from a place on the twig to a tip, across a way and on so many m², which
/// lie on the share `blade` of that way that ends at the tip.
fn pointed(
    skin: &mut Skin,
    t: &Tuft,
    [foot, tip]: [V3; 2],
    across: V3,
    area: f64,
    blade: f64,
    i: usize,
) {
    let from = along([tip, foot], blade);
    let long = norm(sub(tip, from)).max(0.05 * t.long);
    let wide = scale(unit(across), area / long);
    skin.leaf(t, [add(from, wide), sub(from, wide), tip], i)
}

/// Leaves of a cluster in about `count` triangles.
pub fn leaves(skin: &mut Skin, shape: &str, t: &Tuft, count: usize) {
    if count == 1 {
        return sheet(skin, shape, t);
    }
    match shape {
        "spruce" => spruce(skin, t, count),
        "pine" => pine(skin, t, count),
        "birch" => birch(skin, t, count),
        "palm" => frond(skin, t, count),
        "oak" => broad(skin, shape, t, count, [0.46, 0.2, 0.9]),
        _ => broad(skin, shape, t, count, [0.42, 0.36, 0.55]),
    }
}

/// A cluster from afar: one triangle that hangs or stands along its twig.
fn sheet(skin: &mut Skin, shape: &str, t: &Tuft) {
    let turn = if t.dice(7) < 0.5 { -1. } else { 1. };
    let way = match shape {
        "spruce" | "birch" => sub(scale(t.side, 0.5 * turn), UP),
        _ => add(scale(t.side, turn), scale(UP, 0.7)),
    };
    let middle = t.axis(0.35 + 0.3 * t.dice(8), 0.);
    let third = add(middle, scale(unit(way), 0.6 * t.fat * t.long));
    skin.leaf(t, [t.at, t.axis(1., 0.), third], 0)
}
/// A shoot with side shoots that hang from it like a fringe.
fn spruce(skin: &mut Skin, t: &Tuft, count: usize) {
    let l = t.long;
    let wide = scale(t.side, 0.075 * l * t.fat);
    let twig = twig("spruce", t);
    skin.leaf(t, [add(twig[0], wide), sub(twig[0], wide), twig[1]], 0);
    for i in 1..count {
        let share = 0.8 * (i as f64 - 0.7) / (count - 1) as f64;
        let side = if i % 2 == 0 { 1. } else { -1. };
        let from = along(twig, share);
        let long = l * (0.8 - 0.5 * share) * (0.8 + 0.4 * t.dice(i));
        let way = unit(sub(t.way(0.55, 0.6 * side, 0.), scale(UP, 0.75)));
        let tip = add(from, scale(way, long));
        let base = scale(t.out, 0.085 * l * t.fat);
        skin.leaf(t, [sub(from, base), add(from, base), tip], i);
    }
}
/// Tufts of needles all round a shoot that turns up. Each hangs on the shoot by the
/// point of its triangle and opens to the outside like a brush.
fn pine(skin: &mut Skin, t: &Tuft, count: usize) {
    let l = t.long;
    let axis = brush(t);
    let twig = twig("pine", t);
    let side = unit(cross(axis, [0.31, 0.17, 0.93]));
    let other = cross(side, axis);
    for i in 0..count {
        let share = (i as f64 + 0.5) / count as f64;
        let round = i as f64 * TURN + 6. * t.dice(90);
        let from = add(t.axis(0.15, 0.), scale(axis, 0.62 * l * share));
        let spread = 1. - 0.6 * share;
        let way = unit(add(
            scale(axis, 0.45),
            add(
                scale(side, spread * round.cos()),
                scale(other, spread * round.sin()),
            ),
        ));
        let long = l * (0.2 + 0.08 * t.dice(i)) * t.fat.sqrt();
        let ends = [add(from, scale(way, long)), along(twig, share)];
        let across = cross(sub(ends[1], ends[0]), t.away);
        pointed(skin, t, ends, across, 0.0215 * l * l * t.fat, 1., i);
    }
}
/// Small pointed leaves that hang from a hanging twig.
fn birch(skin: &mut Skin, t: &Tuft, count: usize) {
    let l = t.long;
    let twig = twig("birch", t);
    for i in 0..count {
        let share = (i as f64 + 0.3 + 0.5 * t.dice(i)) / count as f64;
        let round = i as f64 * TURN + 6. * t.dice(90);
        let from = add(
            t.axis(share, 0.35),
            scale(t.way(0., round.cos(), round.sin()), 0.16 * l),
        );
        let way = unit(add(
            t.way(0.35, 0.9 * round.cos(), 0.6 * round.sin()),
            scale(UP, -0.6),
        ));
        let long = 0.3 * l * t.fat * (0.8 + 0.4 * t.dice(i + 40));
        let ends = [along(twig, share), add(from, scale(way, long))];
        let turn = scale(t.away, t.dice(i + 80) - 0.5);
        let across = add(unit(cross(sub(ends[1], ends[0]), t.away)), turn);
        pointed(skin, t, ends, across, 0.4 * long * long, BLADE, i);
    }
}
/// Broad leaves, `long` and `half` as wide over the cluster's length, that
/// spread by `up` out of the level.
fn broad(skin: &mut Skin, shape: &str, t: &Tuft, count: usize, [long, half, up]: [f64; 3]) {
    let l = t.long;
    let twig = twig(shape, t);
    for i in 0..count {
        let share = (i as f64 + 0.5) / count as f64;
        let round = i as f64 * TURN + 6. * t.dice(90);
        let from = add(
            t.axis(0.85 * share, 0.05),
            scale(t.way(0., round.cos(), up * round.sin()), 0.12 * l),
        );
        let way = t.way(0.25 + 0.9 * share, round.cos(), up * round.sin());
        let long = l * long * t.fat * (0.8 + 0.4 * t.dice(i));
        // The blade faces the light, more or less.
        let face = unit(add(
            add(t.away, scale(UP, 0.4)),
            scale(t.way(0., t.dice(i + 20) - 0.5, t.dice(i + 40) - 0.5), 1.4),
        ));
        let ends = [along(twig, share), add(from, scale(way, long))];
        let across = cross(sub(ends[1], ends[0]), face);
        pointed(
            skin,
            t,
            ends,
            across,
            0.5 * half * l * t.fat * long,
            BLADE,
            i,
        );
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
fn frond(skin: &mut Skin, t: &Tuft, count: usize) {
    let l = t.long;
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

/// A bare twig with side twigs, each a thin triangle.
pub fn twigs(skin: &mut Skin, shape: &str, t: &Tuft, count: usize, thick: f64) {
    // How far twigs spread, whether they climb or hang, and how much they bow.
    let (spread, climb, droop) = match shape {
        "birch" => (0.55, -0.75, 0.3),
        "oak" => (1., 0.1, 0.),
        "spruce" => (0.8, -0.6, 0.15),
        "pine" => (0.7, 0.3, 0.),
        _ => (0.5, 0.5, -0.1),
    };
    let l = t.long;
    let main = t.carries([t.at, t.axis(1., droop)]);
    skin.blade(t, t.begins(main), main[1], thick, 0);
    for i in 1..count {
        let share = 0.85 * (i as f64 - 0.5) / (count - 1) as f64;
        let round = i as f64 * TURN + 6. * t.dice(90);
        let from = along(main, share);
        let way = add(
            t.way(0.8, spread * round.cos(), spread * round.sin()),
            scale(UP, climb),
        );
        let long = l * (0.75 - 0.45 * share) * (0.7 + 0.6 * t.dice(i));
        skin.blade(t, from, add(from, scale(unit(way), long)), 0.7 * thick, i);
    }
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
