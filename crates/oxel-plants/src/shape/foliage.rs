//! What hangs on wood: a card with a twig of that species, a frond, and the snow on them.
use super::array::*;
use super::{
    mesh::Skin,
    pictures::{Card, Kind},
    stand::{dice, unit},
};
use crate::math::DVec3;

pub const UP: V3 = [0., 1., 0.];
/// Golden angle.
const TURN: f64 = 2.399_963;
/// One twig in the tree, m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuft {
    /// Its foot, on wood.
    pub at: V3,
    pub out: V3,
    /// Where its broad side looks.
    pub face: V3,
    pub long: f64,
    /// Share of its length by which its tip hangs down.
    pub sags: f64,
    pub seed: u32,
    pub hangs: f64,
    pub limb: u16,
    /// 0 deep inside the crown to 1.
    pub open: f64,
    /// Away from the middle of the crown.
    pub away: V3,
    /// Which of its colours, 0 to 1.
    pub tone: f64,
    /// Outer spray that keeps the outline when fewer are drawn.
    pub rim: bool,
}
impl Tuft {
    fn dice(&self, i: usize) -> f64 {
        dice(self.seed, i as u32)
    }
    /// A place on its twig.
    fn axis(&self, t: f64) -> V3 {
        let along = add(self.at, scale(self.out, self.long * t));
        sub(along, scale(UP, self.sags * self.long * t * t))
    }
    /// The way across it and the way out of its broad side.
    fn sides(&self) -> [V3; 2] {
        let mut flat = cross(self.out, self.face);
        if norm(flat) < 0.05 {
            flat = cross(self.out, [0.31, 0.2, 0.93]);
        }
        let flat = unit(flat);
        [flat, cross(flat, self.out)]
    }
}
/// How finely a card is cut: pieces along it, and whether it is folded along its twig.
#[derive(Clone, Copy)]
pub struct Cut {
    pub rows: usize,
    pub folded: bool,
}
impl Cut {
    pub const fn triangles(self) -> usize {
        self.rows * if self.folded { 4 } else { 2 }
    }
}

/// The card that a twig shows, and its breadth over its length.
fn choose<'a>(cards: &'a [Card], kind: Kind, t: &Tuft) -> Option<(&'a Card, f64)> {
    let some = || cards.iter().filter(|c| c.kind == kind);
    let which = (t.dice(3) * some().count() as f64) as usize;
    let card = some().nth(which)?;
    let [wide, high] = card.size.map(f64::from);
    Some((card, wide / (f64::from(card.foot[1]) * high)))
}
/// The tip, two pairs of shoulders, and the heel of a spray of
/// leaves. The sheet can be markedly asymmetric about its midrib.
pub(super) fn profile(cards: &[Card], kind: Kind, t: &Tuft, flat: bool) -> [DVec3; 6] {
    let [across, up] = t.sides().map(DVec3::from);
    let (foot, width) =
        choose(cards, kind, t).map_or((0.5, 0.68), |(card, w)| (f64::from(card.foot[0]), w));
    let reverse = if t.dice(6) < 0.5 { -1. } else { 1. };
    let left = -foot * reverse * width * t.long;
    let right = (1. - foot) * reverse * width * t.long;
    let drop = (left.abs() * (1. - foot) + right.abs() * foot) * 0.30;
    let on = |s: f64, side: f64| {
        let (mid, down) = if flat {
            (DVec3::from(t.at).lerp(t.axis(1.).into(), s), drop)
        } else {
            (DVec3::from(t.axis(s)), 0.30 * side.abs())
        };
        mid + side * across - down * up
    };
    [
        on(0.98, 0.),
        on(0.07, 0.),
        on(0.32, left * 0.83),
        on(0.32, right * 0.83),
        on(0.66, left * 0.91),
        on(0.66, right * 0.91),
    ]
}
/// One of the cards of a page, as a strip along its twig that droops and hangs down on both
/// sides. Its first two corners are its foot.
pub fn card(skin: &mut Skin, cards: &[Card], kind: Kind, t: &Tuft, cut: Cut) {
    let Some((card, broad)) = choose(cards, kind, t) else {
        return;
    };
    let [left, top, right, bottom] = card.at.map(f64::from);
    let foot = card.foot.map(f64::from);
    let [flat, up] = t.sides();
    let wide = broad * t.long;
    let mirror = if t.dice(6) < 0.5 { -1. } else { 1. };
    (skin.tone, skin.open) = (t.tone, t.open);
    // A strip without a fold lies as deep as the middle of the folded one.
    let columns: &[f64] = if cut.folded {
        &[0., 1., f64::NAN]
    } else {
        &[0., 1.]
    };
    let mut last = [0; 3];
    for row in 0..=cut.rows {
        // It begins as narrow as the twig and is soon as wide as the picture. A card of one
        // piece has no foot.
        let share = match (row, cut.rows) {
            (0, _) => 0.,
            (_, 1) => 1.,
            _ => 0.14 + 0.86 * (row - 1) as f64 / (cut.rows - 1) as f64,
        };
        let narrow = row == 0 && cut.rows > 1;
        let middle = t.axis(share);
        let mut now = [0; 3];
        for (k, x) in columns.iter().enumerate() {
            let x = match x {
                x if x.is_nan() => foot[0],
                x if narrow => foot[0] + 0.06 * (x - 0.5),
                x => *x,
            };
            let aside = (x - foot[0]) * wide * mirror;
            let down = 0.30 * aside.abs();
            let p = sub(add(middle, scale(flat, aside)), scale(up, down));
            // Lit as a piece of the crown and as what it is.
            let bent = scale(flat, 0.45 * (aside / wide * 3.).clamp(-1., 1.));
            let n = unit(add(t.away, add(scale(up, 0.6), bent)));
            let uv = [
                left + x * (right - left),
                top + (1. - share) * foot[1] * (bottom - top),
            ];
            now[k] = skin.vertex(p, n, uv, t.hangs, t.limb, 0.35 + 0.65 * share);
            skin.part.vertices[now[k] as usize].rim = t.rim;
        }
        if row > 0 {
            if cut.folded {
                for [a, b, c, d] in [
                    [last[0], last[2], now[0], now[2]],
                    [last[2], last[1], now[2], now[1]],
                ] {
                    skin.face(a, b, c);
                    skin.face(b, d, c);
                }
            } else {
                skin.face(last[0], last[1], now[0]);
                skin.face(last[1], now[1], now[0]);
            }
        }
        last = now;
    }
}

/// A frond of a coconut palm: a card that arches under its weight and folds its leaflets
/// down on both sides of the rib.
pub fn frond(
    skin: &mut Skin,
    cards: &[Card],
    kind: Kind,
    t: &Tuft,
    number: u8,
    rows: usize,
    entire: bool,
) {
    let some = || cards.iter().filter(|c| c.kind == kind);
    let Some(card) = some().nth((t.dice(3) * some().count() as f64) as usize) else {
        return;
    };
    let [left, top, right, bottom] = card.at.map(f64::from);
    let foot = card.foot.map(f64::from);
    let wide = f64::from(card.size[0] / card.size[1]) * t.long * 0.95;
    let [side, _] = t.sides();
    (skin.tone, skin.open) = (t.tone, t.open);
    let mut last = [0; 3];
    let rib = arch(t.at, t.out, t.long, rows);
    for (row, (middle, way)) in rib.iter().enumerate() {
        let share = row as f64 / rows as f64;
        let up = cross(side, *way);
        // Half open near its foot, a roof farther out.
        let fold = 0.35 + 0.30 * share;
        let now = [0., 1., foot[0]].map(|x| {
            // The first leaves are unsplit, pleated blades. Draw a tapering
            // fold from the central strip of the same leaf texture.
            let span = if entire {
                0.04 + 0.52 * (4. * share * (1. - share))
            } else {
                1.
            };
            let aside = (x - foot[0]) * wide * span;
            let p = sub(
                add(*middle, scale(side, aside * (1. - 0.3 * fold))),
                scale(up, fold * aside.abs()),
            );
            let n = unit(add(up, scale(side, 0.8 * (aside / wide * 2.))));
            let x = if entire {
                foot[0] + (x - foot[0]) * 0.04
            } else {
                x
            };
            let uv = [left + x * (right - left), bottom + share * (top - bottom)];
            let vertex = skin.vertex(p, n, uv, t.hangs, t.limb, 0.5 * share);
            skin.part.vertices[vertex as usize].rib = Some(number);
            vertex
        });
        if row > 0 {
            for [a, b, c, d] in [
                [last[0], last[2], now[0], now[2]],
                [last[2], last[1], now[2], now[1]],
            ] {
                skin.face(a, b, c);
                skin.face(b, d, c);
            }
        }
        last = now;
    }
}
/// Places and directions along a frond that arches under its weight.
pub(super) fn arch(mut at: V3, mut way: V3, long: f64, steps: usize) -> Vec<(V3, V3)> {
    const FINE: usize = 24;
    let mut all = Vec::with_capacity(steps + 1);
    for k in 0..=FINE {
        if (k * steps).is_multiple_of(FINE) {
            all.push((at, way));
        }
        at = add(at, scale(way, long / FINE as f64));
        // The stalk is stiff, the end thin.
        let share = k as f64 / FINE as f64;
        way = unit(sub(way, scale(UP, (0.5 + 2.6 * share) / FINE as f64)));
    }
    all
}

/// Coconuts under the fronds.
pub fn nut(skin: &mut Skin, bud: V3, index: usize, seed: u32) {
    let a = index as f64 * TURN;
    let r = 0.10 + 0.03 * dice(seed, 900 + index as u32);
    let low = 0.45 + 0.25 * dice(seed, 950 + index as u32);
    let at = add(bud, [0.27 * a.cos(), -low, 0.27 * a.sin()]);
    let ring = |y: f64, r: f64| (add(at, [0., y, 0.]), r, 0., bud[1], 0.);
    let rings = [
        ring(-1.2 * r, 0.02),
        ring(-0.6 * r, 0.85 * r),
        ring(0.5 * r, 0.9 * r),
        ring(1.2 * r, 0.02),
    ];
    skin.rings(&rings, [[1., 0., 0.], [0., 0., -1.]], 6, 0)
}

/// Snow along a bare twig, one triangle on edge.
pub fn line(skin: &mut Skin, t: &Tuft, depth: f64, flat: bool) {
    // In the distance the narrow ridge represents the sides of the
    // snow and some of its top. Leave a sloping face visible from above.
    let high = depth.min(0.1 * t.long);
    let side = if !flat {
        0.
    } else if t.seed & 1 == 0 {
        0.50
    } else {
        -0.50
    };
    let high = add(scale(UP, high), scale(cross(t.out, UP), side * high));
    (skin.tone, skin.open) = (t.tone, t.open);
    let n = unit(add(UP, scale(t.away, 0.3)));
    let p = [t.at, add(t.axis(0.45), high), t.axis(0.92)];
    let v = p.map(|p| {
        let i = skin.vertex(p, n, [0.; 2], t.hangs, t.limb, 0.35);
        skin.part.vertices[i as usize].rim = t.rim;
        i
    });
    skin.face(v[0], v[1], v[2]);
}
/// Triangles of a cushion with so many pieces along it.
pub const fn cushion(rows: usize) -> usize {
    if rows < 2 { 2 } else { 4 * rows }
}
/// Snow on a twig: a cushion, round on top, that hangs over its edges. A single piece is a
/// flat sheet.
pub fn pad(skin: &mut Skin, cards: &[Card], t: &Tuft, depth: f64, rows: usize) {
    let Some((_, broad)) = choose(cards, Kind::Leafy, t) else {
        return;
    };
    let [flat, mut up] = t.sides();
    if up[1] < 0. {
        up = scale(up, -1.);
    }
    // A flat sheet has no sides that show, so it is a little wider.
    let half = if rows < 2 {
        0.70
    } else if rows == 2 {
        0.42
    } else {
        0.36
    } * broad
        * t.long;
    // No higher than it is wide, and little on what is steep.
    let high = depth.min(0.55 * half) * (0.6 + 0.4 * up[1]);
    (skin.tone, skin.open) = (t.tone, t.open);
    let mut put = |along: f64, aside: f64| {
        let round = (4. * along * (1. - along)).max(0.).sqrt();
        let wide = half * (0.50 + 0.50 * round);
        let over = high * (0.25 + 0.75 * round) * (1. - aside * aside);
        let on = add(t.axis(0.10 + 0.78 * along), scale(flat, aside * wide));
        let edge = 0.30 * (aside * wide).abs() + 0.12 * high * aside * aside;
        let p = add(sub(on, scale(up, edge)), scale(UP, over + 0.01));
        let slope = add(
            scale(flat, 0.9 * aside),
            scale(t.out, 0.9 * (2. * along - 1.)),
        );
        let n = unit(add(add(UP, scale(up, 0.3)), slope));
        skin.vertex(p, n, [0.; 2], t.hangs, t.limb, 0.35 + 0.65 * along)
    };
    if rows < 2 {
        let v = [[0., -1.], [0., 1.], [1., -1.], [1., 1.]].map(|[s, a]| put(s, 0.8 * a));
        skin.face(v[0], v[1], v[2]);
        skin.face(v[1], v[3], v[2]);
        return;
    }
    let all: Vec<[u32; 3]> = (0..=rows)
        .map(|i| [-1., 0., 1.].map(|a| put(i as f64 / rows as f64, a)))
        .collect();
    for w in all.windows(2) {
        for k in 0..2 {
            skin.face(w[0][k], w[0][k + 1], w[1][k]);
            skin.face(w[0][k + 1], w[1][k + 1], w[1][k]);
        }
    }
}
