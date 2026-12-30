//! What crosses the faces of a chunk in one step.
//!
//! Every loop runs over plain rows without a branch, so that the compiler turns
//! four or eight cells at a time into vectors. All widths give the same bits.
#![expect(
    unsafe_code,
    reason = "functions built for wider vectors, called only where the processor has them"
)]
use super::Cargo;
use super::lift::{self, Swell, Waves};
pub(super) use crate::face::G;

/// Cells along a side of a chunk, and with two rings of neighbours.
pub const SIDE: usize = 16;
pub const WIDE: usize = SIDE + 4;
/// Faces across an axis, with those on both borders.
pub const FACES: usize = (SIDE + 1) * SIDE;
pub const ROOM: usize = WIDE * WIDE;
pub const CELLS: usize = SIDE * SIDE;
/// A value of each cell along X, and one along Z.
pub type Pair = [[f64; CELLS]; 2];

/// Waves lower than this share of the depth are too gentle to steepen into a
/// bore within a cell. They run on without a limiter, which would eat their
/// crests.
const GENTLE: f64 = 0.005;
/// The same where vertical motion holds waves up, so that they do not steepen by
/// themselves. White water has less of that.
pub const HELD: f64 = 0.15;
/// Half of a third: with so much of the change to the next cell a face knows the
/// water to the third order.
const THIRD: f64 = 1. / 6.;
/// Smooth water needs upwinding only against what a step gets wrong: this many
/// times the share of a cell that a wave crosses in it. Below 2 waves grow.
const UPWIND: f64 = 2.2;

/// The water of a chunk and two rings of cells around it: elevation of the
/// bed, depth and velocity along both axes. A cell that is not there is a wall:
/// a dry bed beyond any water.
#[derive(Clone)]
pub struct Field {
    pub bed: [f64; ROOM],
    pub depth: [f64; ROOM],
    pub speed: [[f64; ROOM]; 2],
    /// Depth that hides the bumps of the ground under a wide cell. In less, the
    /// surface leans no way that such a cell could know. Its bed is then where its
    /// level less its depth would have it.
    pub bump: [f64; ROOM],
    /// How much of [`HELD`] each cell has. None where all waves have one speed.
    pub held: [f32; ROOM],
}
impl Field {
    /// Bed, depth, bumps and speed of one cell.
    #[inline]
    pub fn put(&mut self, k: usize, [bed, depth, bump]: [f64; 3], [x, z]: [f64; 2]) {
        (self.bed[k], self.depth[k], self.bump[k]) = (bed, depth, bump);
        (self.speed[0][k], self.speed[1][k]) = (x, z);
    }
}
/// Elevation of the bed of a cell that is not there.
pub const WALL: f64 = 1e30;
/// Where own cell `i` of a chunk lies in a field.
#[inline(always)]
pub const fn own(i: usize) -> usize {
    (i / SIDE + 2) * WIDE + i % SIDE + 2
}
impl Default for Field {
    fn default() -> Self {
        Self {
            bed: [WALL; ROOM],
            depth: [0.; ROOM],
            speed: [[0.; ROOM]; 2],
            bump: [0.; ROOM],
            held: [0.; ROOM],
        }
    }
}

/// A face between wide cells whose ground is rough. The water gets through where
/// it stands above the higher bed on either side of each lane.
#[derive(Clone, Debug, Default)]
pub struct Slit {
    pub axis: u8,
    pub face: u16,
    pub lanes: u8,
    pub sills: [f64; LANES],
    /// Height of the water over them that both sides share, on average.
    pub open: f64,
}
/// Fine cells along the widest cell that knows its ground.
pub const LANES: usize = crate::relief::SPAN;
/// Cells of a field in front of a face and behind it.
#[inline(always)]
pub fn around(axis: usize, face: usize) -> [usize; 2] {
    let long = SIDE + 1 - axis;
    let back = (face / long + 2) * WIDE + face % long + 2;
    [back - [1, WIDE][axis], back]
}

/// Per metre of face and second, along one axis. Face `f` of row `r` lies in
/// front of cell `f`, at `r * (SIDE + 1) + f` for X and at `f * SIDE + r` for Z.
#[derive(Clone)]
pub struct Faces {
    /// Water that crosses towards the next cell, m³.
    pub flux: [f64; FACES],
    /// Push along the axis on the cell in front of the face and behind it, over
    /// the density.
    pub push: [[f64; FACES]; 2],
    /// Volume that crosses times its speed across the axis.
    pub aside: [f64; FACES],
}
impl Default for Faces {
    fn default() -> Self {
        Self {
            flux: [0.; FACES],
            push: [[0.; FACES]; 2],
            aside: [0.; FACES],
        }
    }
}

impl Faces {
    /// Let each face run for so long, or for such a part of its time.
    pub fn scale(&mut self, time: &[f64; FACES]) {
        let Self {
            flux,
            push: [front, back],
            aside,
        } = self;
        for (i, t) in time.iter().enumerate() {
            flux[i] *= t;
            front[i] *= t;
            back[i] *= t;
            aside[i] *= t;
        }
    }
}

/// Change from one side of a cell to the other, and where its middle will be
/// after half the step.
struct Slopes {
    level: [[f64; ROOM]; 2],
    bed: [[f64; ROOM]; 2],
    speed: [[[f64; ROOM]; 2]; 2],
    depth: [f64; ROOM],
    half: [[f64; ROOM]; 2],
}

#[inline(always)]
pub(super) fn pick(yes: bool, a: f64, b: f64) -> f64 {
    if yes { a } else { b }
}
#[inline(always)]
pub(super) fn low(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}
#[inline(always)]
pub(super) fn high(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

/// Whether any of them is not zero.
#[inline(always)]
fn any<const N: usize>(a: &[f64; N]) -> bool {
    a.iter().fold(0, |bits, v| bits | v.to_bits()) << 1 != 0
}

/// A level that is cut into bed and depth is off by a few units of the last place.
#[inline(always)]
pub(super) fn error([y, z, h, k]: [f64; 4]) -> f64 {
    16. * f64::EPSILON * (y.abs() + z.abs() + h + k)
}

/// Slope between two differences: their mean where the water is gentle, or
/// that held within twice the smaller one, and none at a crest.
#[inline(always)]
fn slope(before: f64, after: f64, gentle: bool) -> f64 {
    let mean = 0.5 * (before + after);
    let most = 2. * low(before.abs(), after.abs());
    let held = pick(
        before * after > 0.,
        pick(mean.abs() < most, mean, most.copysign(mean)),
        0.,
    );
    pick(gentle, mean, held)
}

/// The smaller of two slopes, and none where they go against each other.
#[inline(always)]
fn least(a: f64, b: f64) -> f64 {
    pick(a * b > 0., low(a.abs(), b.abs()).copysign(a), 0.)
}

#[inline(always)]
pub(super) fn cut<const N: usize>(a: &[f64; ROOM], at: usize) -> &[f64; N] {
    a[at..at + N].try_into().expect("so many")
}
/// Rows of cells in front of a row of faces, and behind it.
#[inline(always)]
fn pair<const N: usize>(a: &[f64; ROOM], at: usize, next: usize) -> [&[f64; N]; 2] {
    [cut(a, at), cut(a, at + next)]
}

/// `NEXT` is the way to the next cell along the axis. Nothing leans in a row that is
/// dry.
#[inline(always)]
fn slopes<const NEXT: usize>(
    f: &Field,
    wet: &[bool; WIDE],
    axis: usize,
    cell: f64,
    out: &mut Slopes,
) {
    // Only what runs at a bank turns round in the mirror.
    let turned = if NEXT == 1 { [-1., 1.] } else { [1., -1.] };
    for row in (1..WIDE - 1).filter(|&r| wet[r]) {
        let start = row * WIDE + 1;
        let at = |a| [cut(a, start - NEXT), cut(a, start), cut(a, start + NEXT)];
        let (z, h, u, v): ([&[f64; WIDE - 2]; 3], _, _, _) =
            (at(&f.bed), at(&f.depth), at(&f.speed[0]), at(&f.speed[1]));
        let bump: &[f64; WIDE - 2] = cut(&f.bump, start);
        let held: &[f32; WIDE - 2] = f.held[start..start + WIDE - 2].try_into().expect("so many");
        let mut bed = [0.; WIDE - 2];
        let mut level = [0.; WIDE - 2];
        let mut du = [0.; WIDE - 2];
        let mut dv = [0.; WIDE - 2];
        for i in 0..WIDE - 2 {
            // Behind a bank that rises out of the water it goes on as in a mirror.
            let shut = |k: usize| (h[k][i] == 0.) & (z[k][i] >= z[1][i] + h[1][i]);
            let (shut_before, shut_after) = (shut(0), shut(2));
            let near =
                |k: usize, shut: bool| (pick(shut, z[1][i], z[k][i]), pick(shut, h[1][i], h[k][i]));
            let (b, a) = (near(0, shut_before), near(2, shut_after));
            let shallow = low(low(b.1, h[1][i]), a.1);
            let (down, up) = (z[1][i] - b.0, a.0 - z[1][i]);
            let rise = |bed: f64, from: (f64, f64), to: (f64, f64)| {
                let d = bed + (to.1 - from.1);
                pick(d.abs() <= error([from.0, to.0, from.1, to.1]), 0., d)
            };
            let own = (z[1][i], h[1][i]);
            let (before, after) = (rise(down, b, own), rise(up, own, a));
            // Only water that covers the bumps of its bed has a smooth surface
            // over a smooth bed. Of anything thinner no more is known than how far
            // surface and bed go down together. Without that it would fall from step
            // to step, with a push for its own depth and none for the height.
            let shows = (shallow > 0.) & (h[1][i] >= bump[i]);
            let step = high(down.abs(), up.abs());
            let covers = (shallow > 2. * step) & shows;
            let gentle = high(HELD * f64::from(held[i]), GENTLE);
            let calm = high(before.abs(), after.abs()) < gentle * shallow;
            let swift = gentle * gentle * G * shallow;
            // A uniform sheet follows the grade even as its depth passes
            // the height of a step. On taller steps keep the part common
            // to all three columns, fading it out at a doubling of depth.
            let full = high(high(b.1, a.1), h[1][i]);
            let joined = high(2. * shallow - full, 0.) / high(full, 1e-280);
            let over = 1. / high(full, 1e-280);
            let same = low(1., high(2. - (full - shallow) * over / GENTLE, 0.));
            let share = low(1., high((step - full) * over, 0.));
            // A wet cliff cannot pull harder along either axis than gravity.
            let sheet = pick(
                shows,
                high(same, joined * share)
                    * least(least(before, after), least(down, up)).clamp(-cell, cell),
                0.,
            );
            level[i] = pick(covers, slope(before, after, calm), sheet);
            bed[i] = pick(covers, slope(down, up, true), sheet);
            let run = |w: &[&[f64; WIDE - 2]; 3], turned: f64| {
                let a = w[1][i] - pick(shut_before, turned * w[1][i], w[0][i]);
                let b = pick(shut_after, turned * w[1][i], w[2][i]) - w[1][i];
                pick(covers, slope(a, b, calm & (high(a * a, b * b) < swift)), 0.)
            };
            du[i] = run(&u, turned[0]);
            dv[i] = run(&v, turned[1]);
        }
        let to = start..start + WIDE - 2;
        out.level[axis][to.clone()].copy_from_slice(&level);
        out.bed[axis][to.clone()].copy_from_slice(&bed);
        out.speed[axis][0][to.clone()].copy_from_slice(&du);
        out.speed[axis][1][to].copy_from_slice(&dv);
    }
}

/// Where depth and speed of each cell will be after `half`, half a step over
/// the width of a cell.
#[inline(always)]
fn advance(f: &Field, wet: &[bool; WIDE], half: f64, out: &mut Slopes) {
    let Slopes {
        level: [lx, lz],
        bed: [bx, bz],
        speed: [[ux, vx], [uz, vz]],
        depth,
        half: [nu, nv],
    } = out;
    #[inline(always)]
    fn row(a: &mut [f64; ROOM], at: usize) -> &mut [f64; WIDE] {
        (&mut a[at..at + WIDE]).try_into().expect("so many")
    }
    for at in (1..WIDE - 1).filter(|&r| wet[r]).map(|r| r * WIDE) {
        let of = |a| -> &[f64; WIDE] { cut(a, at) };
        let (h, u, v) = (of(&f.depth), of(&f.speed[0]), of(&f.speed[1]));
        let (lx, lz, bx, bz) = (of(lx), of(lz), of(bx), of(bz));
        let (ux, vx, uz, vz) = (of(ux), of(vx), of(uz), of(vz));
        let (depth, nu, nv) = (row(depth, at), row(nu, at), row(nv, at));
        for i in 0..WIDE {
            let (h, u, v) = (h[i], u[i], v[i]);
            depth[i] =
                h - half * (u * (lx[i] - bx[i]) + h * ux[i] + v * (lz[i] - bz[i]) + h * vz[i]);
            nu[i] = u - half * (u * ux[i] + v * uz[i] + G * lx[i]);
            nv[i] = v - half * (u * vx[i] + v * vz[i] + G * lz[i]);
        }
    }
}

/// Water that runs into a gap: Ritter's fan at the face, or all of it where it
/// is faster than its own waves. Returns volume and momentum.
#[inline(always)]
fn fan(h: f64, u: f64, c: f64) -> (f64, f64) {
    let s = high((u + 2. * c) / 3., 0.);
    let q = s * s * s / G;
    let swift = u >= c;
    (
        pick(swift, h * u, q),
        pick(swift, h * (u * u + 0.5 * G * h), 1.5 * s * q),
    )
}
/// Push of water that runs at `u` against a wall, or away from it, beyond what it weighs
/// on it at rest. Waves cross it at `c`. The wave that goes back from the wall leaves the
/// water there at rest, higher than before or lower. Without the pull on what runs away
/// that would keep its speed and take energy out of nothing.
#[inline(always)]
fn stop(u: f64, c: f64) -> f64 {
    // Faster than that it leaves the wall dry.
    let u = high(u, -2. * c);
    let more = u * (c + 0.25 * u);
    0.5 / G * more * (2. * c * c + more)
}

/// Volume and both pushes for the depths `a` and `b` above a common sill, `ha`
/// and `hb` above the beds, and the speeds `u` and `w` along the axis.
///
/// The two waves are those of Harten, Lax and van Leer with the speeds of
/// Einfeldt and Toro. At a dry side it is the exact solution. Each part is
/// written as a difference from still water, so that a lake gives zero and not
/// almost zero.
#[inline(always)]
fn solve(a: f64, b: f64, ha: f64, hb: f64, u: f64, w: f64) -> (f64, f64, f64) {
    let (ca, cb) = ((G * a).sqrt(), (G * b).sqrt());
    let middle = 0.5 * (u + w) + (ca - cb);
    let star = high(0.5 * (ca + cb) + 0.25 * (u - w), 0.);
    let left = low(low(u - ca, middle - star), 0.);
    let right = high(high(w + cb, middle + star), 0.);
    let (qa, qb) = (a * u, b * w);
    let (more, thicker) = (qb - qa, b - a);
    let heavier = (qb * w - qa * u) + 0.5 * G * (b + a) * thicker;
    let per = 1. / (right - left);
    let flux = qa + left * (right * thicker - more) * per;
    let front = -(qa * u + left * (right * more - heavier) * per);
    let back = qb * w + right * (left * more - heavier) * per;
    // One side is dry.
    let (out, push) = fan(a, u, ca);
    let (into, pull) = fan(b, -w, cb);
    let weight = |h: f64| 0.5 * G * h * h;
    let (wet_a, wet_b) = (a > 0., b > 0.);
    let flux = pick(
        wet_a & wet_b,
        flux,
        pick(wet_a, out, pick(wet_b, -into, 0.)),
    );
    let wall = !wet_a & !wet_b;
    let front = pick(wet_a & wet_b, front, pick(wet_a, weight(a) - push, -pull));
    let back = pick(wet_a & wet_b, back, pick(wet_a, push, pull - weight(b)));
    // Neither gets over the sill.
    let front = pick(wall, -stop(pick(ha > 0., u, 0.), (G * ha).sqrt()), front);
    let back = pick(wall, stop(pick(hb > 0., -w, 0.), (G * hb).sqrt()), back);
    (flux, front, back)
}

/// `LONG` faces lie in a row of memory, in `LINES` rows. Nothing crosses between two
/// dry rows of cells.
#[inline(always)]
fn faces<const NEXT: usize, const LONG: usize, const LINES: usize, const WAVES: bool>(
    f: &Field,
    wet: &[bool; WIDE],
    s: &Slopes,
    axis: usize,
    per: f64,
    out: &mut Faces,
) {
    let across = 1 - axis;
    // Middle of the first cell in front of a face.
    let first = 2 * WIDE + 2 - NEXT;
    for line in 0..LINES {
        let to = line * LONG..(line + 1) * LONG;
        if !wet[line + 2 - NEXT / WIDE] && !wet[line + 2] {
            let Faces {
                flux,
                push: [front, back],
                aside,
            } = &mut *out;
            [flux, front, back, aside]
                .into_iter()
                .for_each(|a| a[to.clone()].fill(0.));
            continue;
        }
        let start = first + line * WIDE;
        let at = |a| pair::<LONG>(a, start, NEXT);
        let (z, h, u, v) = (
            at(&f.bed),
            at(&s.depth),
            at(&s.half[axis]),
            at(&s.half[across]),
        );
        let (level, bed) = (at(&s.level[axis]), at(&s.bed[axis]));
        let (du, dv) = (at(&s.speed[axis][axis]), at(&s.speed[axis][across]));
        let held = [start, start + NEXT]
            .map(|k| -> &[f32; LONG] { f.held[k..k + LONG].try_into().expect("so many") });
        let mut flux = [0.; LONG];
        let mut front = [0.; LONG];
        let mut back = [0.; LONG];
        let mut aside = [0.; LONG];
        for i in 0..LONG {
            let ha = high(h[0][i] + 0.5 * (level[0][i] - bed[0][i]), 0.);
            let hb = high(h[1][i] - 0.5 * (level[1][i] - bed[1][i]), 0.);
            let step = (z[1][i] - z[0][i]) - 0.5 * (bed[1][i] + bed[0][i]);
            let a = high(ha - high(step, 0.), 0.);
            let b = high(hb - high(-step, 0.), 0.);
            let ua = u[0][i] + 0.5 * du[0][i];
            let ub = u[1][i] - 0.5 * du[1][i];
            let even = (a - b).abs() <= error([z[0][i], z[1][i], ha, hb]);
            let still = (ua == 0.) & (ub == 0.) & (a > 0.) & (b > 0.) & even;
            let b = pick(still, a, b);
            let (near, far, us, ut) = if WAVES {
                // Upwinding eats what a cell cannot show of a wave. Where all is
                // smooth both sides move together, as far as that stays stable.
                let least = low(a, b);
                let apart = high(G * (a - b) * (a - b), least * (ua - ub) * (ua - ub));
                let held = HELD * low(f64::from(held[0][i]), f64::from(held[1][i]));
                let smooth = (held > GENTLE) & (apart < held * held * G * least * least);
                let share = low(
                    UPWIND * per * (0.5 * (ua + ub).abs() + (G * least).sqrt()),
                    1.,
                );
                let own = pick(smooth, 0.5 + 0.5 * share, 1.);
                let mix = |mine: f64, other: f64| own * mine + (1. - own) * other;
                // And the change to the next cell mends what the slopes get wrong.
                let up = (z[1][i] - z[0][i]) + (h[1][i] - h[0][i]);
                let up = pick(
                    up.abs() <= error([z[0][i], z[1][i], h[0][i], h[1][i]]),
                    0.,
                    up,
                );
                let mend = |step: f64, slope: [f64; 2]| {
                    slope.map(|s| pick(smooth, THIRD * (step - s), 0.))
                };
                let ([ma, mb], [na, nb]) = (
                    mend(up, [level[0][i], level[1][i]]),
                    mend(u[1][i] - u[0][i], [du[0][i], du[1][i]]),
                );
                let (near, far) = (mix(a + ma, b - mb), mix(b - mb, a + ma));
                let (us, ut) = (mix(ua + na, ub - nb), mix(ub - nb, ua + na));
                (near, far, us, ut)
            } else {
                (a, b, ua, ub)
            };
            let (q, l, r) = solve(near, far, ha, hb, us, ut);
            flux[i] = q;
            front[i] = l + 0.5 * G * (a - near) * (a + near);
            back[i] = r + 0.5 * G * (far - b) * (far + b);
            let [va, vb] = [v[0][i] + 0.5 * dv[0][i], v[1][i] - 0.5 * dv[1][i]];
            aside[i] = q * pick(q >= 0., va, vb);
        }
        out.flux[to.clone()].copy_from_slice(&flux);
        out.push[0][to.clone()].copy_from_slice(&front);
        out.push[1][to.clone()].copy_from_slice(&back);
        out.aside[to].copy_from_slice(&aside);
    }
}

/// The same for one face with many lanes. Both sides push with the mean of what
/// stands above the sills.
#[inline(always)]
fn slit(f: &Field, s: &Slopes, slit: &mut Slit, out: &mut [Faces; 2]) {
    let (axis, k) = (usize::from(slit.axis), usize::from(slit.face));
    let across = 1 - axis;
    let [a, b] = around(axis, k);
    let edge = |i: usize, way: f64| {
        let depth = high(
            s.depth[i] + way * 0.5 * (s.level[axis][i] - s.bed[axis][i]),
            0.,
        );
        let level = f.bed[i] + way * 0.5 * s.bed[axis][i] + depth;
        let speed = [axis, across].map(|k| s.half[k][i] + way * 0.5 * s.speed[axis][k][i]);
        (level, depth, speed)
    };
    let ((ea, ha, [ua, va]), (eb, hb, [ub, vb])) = (edge(a, 1.), edge(b, -1.));
    let sills = &slit.sills[..usize::from(slit.lanes)];
    let above = |level: f64, depth: f64| {
        let all: f64 = sills.iter().map(|z| high(level - z, 0.)).sum();
        pick(depth > 0., all / sills.len() as f64, 0.)
    };
    let (ha_, hb_) = (above(ea, ha), above(eb, hb));
    // A level comes from a sum over all lanes.
    let even = (ea - eb).abs() <= 1e-12 * (1. + ea.abs());
    let still = even & (ua == 0.) & (ub == 0.) & (ha_ > 0.) & (hb_ > 0.);
    let hb_ = pick(still, ha_, hb_);
    let (q, l, r) = solve(ha_, hb_, ha, hb, ua, ub);
    let faces = &mut out[axis];
    (faces.flux[k], faces.push[0][k], faces.push[1][k]) = (q, l, r);
    faces.aside[k] = q * pick(q >= 0., va, vb);
    slit.open = low(ha_, hb_);
}

/// What crosses all faces of a chunk whose cells are `cell` metres wide, over a
/// step of `dt` seconds. `lean` is the push of its own surface on each cell in
/// each second, over density and area.
#[inline(always)]
fn run(f: &Field, cell: f64, dt: f64, slits: &mut [Slit], out: &mut [Faces; 2], lean: &mut Pair) {
    let mut s = Slopes {
        level: [[0.; ROOM]; 2],
        bed: [[0.; ROOM]; 2],
        speed: [[[0.; ROOM]; 2]; 2],
        depth: [0.; ROOM],
        half: [[0.; ROOM]; 2],
    };
    let wet = &std::array::from_fn(|r| any(cut::<WIDE>(&f.depth, r * WIDE)));
    slopes::<1>(f, wet, 0, cell, &mut s);
    slopes::<WIDE>(f, wet, 1, cell, &mut s);
    advance(f, wet, 0.5 * dt / cell, &mut s);
    let [x, z] = out;
    // In the shallow-water solve no cell holds a dispersive wave.
    // Check once per field, before the two vector loops over its faces.
    if f.held.iter().all(|&v| v == 0.) {
        faces::<1, { SIDE + 1 }, SIDE, false>(f, wet, &s, 0, dt / cell, x);
        faces::<WIDE, SIDE, { SIDE + 1 }, false>(f, wet, &s, 1, dt / cell, z);
    } else {
        faces::<1, { SIDE + 1 }, SIDE, true>(f, wet, &s, 0, dt / cell, x);
        faces::<WIDE, SIDE, { SIDE + 1 }, true>(f, wet, &s, 1, dt / cell, z);
    }
    slits.iter_mut().for_each(|k| slit(f, &s, k, out));
    for (axis, lean) in lean.iter_mut().enumerate() {
        for row in 0..SIDE {
            for i in 0..SIDE {
                let k = (row + 2) * WIDE + i + 2;
                lean[row * SIDE + i] = -G * s.depth[k] * s.level[axis][k] / cell;
            }
        }
    }
}

/// Natural logarithm of a positive number that is not subnormal, to 1e-13.
#[inline(always)]
fn ln(x: f64) -> f64 {
    // x = m 2^e with m between 0.707 and 1.414.
    let bits = x.to_bits().wrapping_sub(0x3fe6_a09e_667f_3bcd);
    let m = f64::from_bits((bits & ((1 << 52) - 1)).wrapping_add(0x3fe6_a09e_667f_3bcd));
    // The exponent in the last bits of 2^52 + 2^51 is a whole number.
    let e = f64::from_bits((((bits as i64) >> 52) as u64).wrapping_add(0x4338_0000_0000_0000))
        - 6755399441055744.;
    let s = (m - 1.) / (m + 1.);
    let q = s * s;
    let tail =
        1. / 3. + q * (1. / 5. + q * (1. / 7. + q * (1. / 9. + q * (1. / 11. + q * (1. / 13.)))));
    e * std::f64::consts::LN_2 + 2. * s * (1. + q * tail)
}
/// e^x for x between -700 and 700, to 1e-11.
#[inline(always)]
pub(super) fn exp(x: f64) -> f64 {
    let whole = x * std::f64::consts::LOG2_E + 6755399441055744.;
    let r = x - (whole - 6755399441055744.) * std::f64::consts::LN_2;
    let series = |k: f64, rest: f64| 1. + r / k * rest;
    let m = series(
        1.,
        series(
            2.,
            series(
                3.,
                series(
                    4.,
                    series(5., series(6., series(7., series(8., series(9., 1.))))),
                ),
            ),
        ),
    );
    m * f64::from_bits((whole.to_bits() << 52).wrapping_add(0x3ff0_0000_0000_0000))
}
/// [`crate::bed_drag`].
#[inline(always)]
fn drag(depth: f64, rough: f64) -> f64 {
    let bare = high(rough / depth, 1e-300);
    let log = 0.4 / (-ln(bare) - 1.);
    let stony = low(bare / crate::STONE_ROUGH, 1e4);
    let between = 0.4 * stony;
    pick(
        bare < 0.0295,
        log * log,
        exp(ln(stony) / 3.) / (6.5 * 6.5) + between * between,
    )
}

/// What the cells of a chunk get, per square metre: volume, and push along both
/// axes over the density.
pub struct Gain<'a> {
    pub volume: &'a [f64; CELLS],
    pub push: [&'a [f64; CELLS]; 2],
    /// Over the area of a cell.
    pub per: f64,
    /// Seconds that the bed brakes the water, or 0.
    pub dt: f64,
    /// Whether it brakes a steady current too.
    pub steady: bool,
}

/// The water of a chunk, one row of cells after the other, and what it runs over.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Rows {
    /// Where its water sees it, see [`Field::bump`].
    #[serde(with = "crate::flow::snapshot::array")]
    pub bed: [f64; CELLS],
    #[serde(with = "crate::flow::snapshot::array")]
    pub depth: [f64; CELLS],
    #[serde(with = "crate::flow::snapshot::pair")]
    pub speed: Pair,
    /// What pushed it in its last own step, m/s².
    #[serde(with = "crate::flow::snapshot::pair")]
    pub pull: Pair,
    #[serde(with = "crate::flow::snapshot::array")]
    pub rough: [f64; CELLS],
    #[serde(with = "crate::flow::snapshot::array")]
    pub dunes: [f64; CELLS],
}
impl Default for Rows {
    fn default() -> Self {
        let none = [0.; CELLS];
        Self {
            bed: [WALL; CELLS],
            depth: none,
            speed: [none; 2],
            pull: [none; 2],
            rough: none,
            dunes: none,
        }
    }
}

/// Give the water what came to it.
#[inline(always)]
fn give(gain: &Gain, rows: &mut Rows) {
    let Rows {
        depth,
        speed: [x, z],
        pull: [ax, az],
        rough,
        dunes,
        ..
    } = rows;
    let (per, dt) = (gain.per, gain.dt);
    let steady = pick(gain.steady, 1., 0.);
    let within = pick(dt > 0., 1. / high(dt, 1e-12), 0.);
    for at in (0..CELLS).step_by(SIDE) {
        #[inline(always)]
        fn row(a: &[f64; CELLS], at: usize) -> &[f64; SIDE] {
            a[at..at + SIDE].try_into().expect("so many")
        }
        #[inline(always)]
        fn into(a: &mut [f64; CELLS], at: usize) -> &mut [f64; SIDE] {
            (&mut a[at..at + SIDE]).try_into().expect("so many")
        }
        let (volume, px, pz) = (
            row(gain.volume, at),
            row(gain.push[0], at),
            row(gain.push[1], at),
        );
        let (depth, x, z) = (into(depth, at), into(x, at), into(z, at));
        let (ax, az) = (into(ax, at), into(az, at));
        let (rough, dunes) = (row(rough, at), row(dunes, at));
        // Dry rows get nothing, and neither does water at rest.
        if !(any(volume) | any(px) | any(pz) | any(x) | any(z)) {
            if dt > 0. {
                (*ax, *az) = ([0.; SIDE], [0.; SIDE]);
            }
            continue;
        }
        for i in 0..SIDE {
            let (volume, px, pz) = (volume[i], px[i], pz[i]);
            let (h, u, v) = (depth[i], x[i], z[i]);
            let now = high(h + per * volume, 0.);
            let wet = now >= f64::MIN_POSITIVE;
            let over = 1. / pick(wet, now, 1.);
            let (nu, nv) = ((h * u + per * px) * over, (h * v + per * pz) * over);
            // What pushes the water, and not what flows in at its speed.
            let (gu, gv) = (
                per * (px - u * volume) * over,
                per * (pz - v * volume) * over,
            );
            ax[i] = pick(dt > 0., gu * within, ax[i]);
            az[i] = pick(dt > 0., gv * within, az[i]);
            let pushed = (gu * gu + gv * gv).sqrt();
            let speed = (nu * nu + nv * nv).sqrt();
            let rough = rough[i] + dunes[i] * crate::dunes(now, speed);
            let cf = drag(high(now, 1e-280), rough);
            // Solve (1 + 3ν dt/h² + Cf dt/h |u|) u = u* for the speed after drag.
            // Using the unbraked speed in both factors overcharges a steady slope.
            let film = 3. * crate::cell::VISCOSITY * over;
            let step = steady * dt * over;
            let linear = 1. + step * film;
            let kept = 2. / (linear + (linear * linear + 4. * step * cf * speed).sqrt());
            let held = steady * (cf * speed * kept + film);
            let (du, dv) = (gu / high(pushed, 1e-150), gv / high(pushed, 1e-150));
            // What the bed holds already does not speed the water up. A sheet that runs
            // down a slope is pushed all the time and yet is no wave.
            let with = kept * high(nu * du + nv * dv, 0.);
            let change = high(pushed * within - held * with * over, 0.);
            let beyond = high(0.88 * (rough * change).sqrt() - cf * speed, 0.);
            // The layer at the bed that a sudden push begins anew lies along that push.
            // A current across the waves goes on over it.
            let less = now / (now + dt * (held + beyond)) - kept;
            let along = less * (nu * du + nv * dv);
            let (nu, nv) = (nu * kept + along * du, nv * kept + along * dv);
            // An even current gets as much as it gives, but the bed brakes it too.
            let runs = (held * dt > 0.) & ((u != 0.) | (v != 0.));
            let touched = (volume != 0.) | (px != 0.) | (pz != 0.) | runs;
            let to = |new: f64, old: f64| {
                let new = high(low(pick(wet, new, 0.), super::FASTEST), -super::FASTEST);
                pick(touched, new, old)
            };
            x[i] = to(nu, u);
            z[i] = to(nv, v);
            depth[i] = pick(touched, now, h);
        }
    }
}

/// Fastest that a wave could cross a cell in each direction, m/s. `sag` is how much
/// deeper its water is at its lowest place.
#[inline(always)]
fn fastest(depth: &[f64; CELLS], [x, z]: &Pair, sag: Option<&[f64; CELLS]>) -> f64 {
    const WIDTH: usize = 8;
    let mut most = [0_f64; WIDTH];
    let sag = sag.unwrap_or(&[0.; CELLS]);
    for r in 0..CELLS / WIDTH {
        for (k, most) in most.iter_mut().enumerate() {
            let i = r * WIDTH + k;
            let wave = 2. * (G * (depth[i] + sag[i])).sqrt();
            *most = high(
                *most,
                pick(depth[i] > 0., x[i].abs() + z[i].abs() + wave, 0.),
            );
        }
    }
    most.iter().fold(0., |a, b| high(a, *b))
}

/// Add up what the faces that a chunk worked out bring its own cells.
#[inline(always)]
fn sum(
    faces: &[Faces; 2],
    lean: &Pair,
    volume: &mut [f64; CELLS],
    push: &mut Pair,
    lost: &mut [f64; CELLS],
) {
    #[inline(always)]
    fn cut(a: &[f64; FACES], at: usize) -> &[f64; SIDE] {
        a[at..at + SIDE].try_into().expect("so many")
    }
    #[inline(always)]
    fn row(a: &mut [f64; CELLS], r: usize) -> &mut [f64; SIDE] {
        (&mut a[r * SIDE..(r + 1) * SIDE])
            .try_into()
            .expect("so many")
    }
    let [px, pz] = push;
    for (axis, f) in faces.iter().enumerate() {
        let (along, across) = if axis == 0 {
            (&mut *px, &mut *pz)
        } else {
            (&mut *pz, &mut *px)
        };
        for r in 0..SIDE {
            // Faces in front of a row of cells, and behind it.
            let (near, far) = match axis {
                0 => (r * (SIDE + 1), r * (SIDE + 1) + 1),
                _ => (r * SIDE, (r + 1) * SIDE),
            };
            let (into, out) = (cut(&f.flux, near), cut(&f.flux, far));
            let (ahead, behind) = (cut(&f.push[1], near), cut(&f.push[0], far));
            let (brings, takes) = (cut(&f.aside, near), cut(&f.aside, far));
            let lean: &[f64; SIDE] = lean[axis][r * SIDE..(r + 1) * SIDE]
                .try_into()
                .expect("so many");
            let (volume, lost) = (row(volume, r), row(lost, r));
            let (along, across) = (row(along, r), row(across, r));
            for i in 0..SIDE {
                volume[i] += into[i] - out[i];
                lost[i] += high(out[i], 0.) - low(into[i], 0.);
                along[i] += ahead[i] + behind[i] + lean[i];
                across[i] += brings[i] - takes[i];
            }
        }
    }
}

/// How much water changes places over the faces of a chunk, for each metre of face
/// and second.
pub struct Mixing<'a> {
    pub flux: &'a [f64; FACES],
    pub aside: &'a mut [f64; FACES],
    pub shear: bool,
    /// Seconds that each face runs times its width.
    pub time: &'a [f64; FACES],
    /// Between the middles of the cells beside it.
    pub apart: &'a [f64; FACES],
    /// Height of the water over the sills of a slit, and `NAN` elsewhere.
    pub open: &'a [f64; FACES],
    /// Area of a cell.
    pub area: f64,
}
/// Work out how much water changes places over each face, m³, where it runs along it.
/// It takes along what drifts in it, and no more than a little of a cell.
#[inline(always)]
fn stir<const NEXT: usize, const LONG: usize, const LINES: usize>(
    f: &Field,
    m: &mut Mixing,
    axis: usize,
    out: &mut [f64; FACES],
) {
    let first = 2 * WIDE + 2 - NEXT;
    for line in 0..LINES {
        let start = first + line * WIDE;
        let at = |a| pair::<LONG>(a, start, NEXT);
        let (z, h, along) = (at(&f.bed), at(&f.depth), at(&f.speed[1 - axis]));
        let to = line * LONG..(line + 1) * LONG;
        let of =
            |a: &'_ [f64; FACES]| -> [f64; LONG] { a[to.clone()].try_into().expect("so many") };
        let (flux, time, apart, open) = (of(m.flux), of(m.time), of(m.apart), of(m.open));
        let mut mix = [0.; LONG];
        let mut stress = [0.; LONG];
        for i in 0..LONG {
            let speed = 0.5 * (along[0][i].abs() + along[1][i].abs());
            let shallow = low(h[0][i], h[1][i]);
            let wet = low(z[0][i] + h[0][i], z[1][i] + h[1][i]) - high(z[0][i], z[1][i]);
            let wet = pick(open[i].is_nan(), wet, open[i]);
            let exchange = crate::mixing::mixing(speed, wet, apart[i]) * time[i];
            let limit = 0.02 * shallow * m.area;
            let more = low(high(exchange - 0.5 * flux[i].abs(), 0.), limit);
            let runs = (time[i] > 0.) & (speed > 0.) & (shallow > 0.) & (wet > 0.);
            mix[i] = pick(runs, more, 0.);
            // The tracer is upwinded at first order. Momentum uses
            // reconstructed velocities, so it gets no such credit.
            stress[i] = pick(runs, low(exchange, limit), 0.);
        }
        // A slip surface carries momentum even if no tracer is present
        // and the normal discharge is zero. Use the same exchange for
        // both (unit turbulent Schmidt number). The 0.15 in mixing()
        // is in the 0.1 to 0.2 range for straight uniform channels,
        // USGS OFR 85-96, §7, before eq. 7.22. With no bed stress the
        // inviscid tests retain their contact discontinuity.
        if m.shear {
            let aside = &mut m.aside[to.clone()];
            for i in 0..LONG {
                aside[i] += stress[i] * (along[0][i] - along[1][i]);
            }
        }
        out[to].copy_from_slice(&mix);
    }
}

/// Less than this of a load does not cross a face in one step, m. Otherwise a load
/// spreads over the whole lake as numbers so small that the processor takes a
/// hundred times as long for each.
pub const TRACE: f64 = 1e-30;
/// What the water takes along over the faces between the cells of a chunk.
pub struct Drift<'a> {
    pub faces: &'a [Faces; 2],
    /// Water that changes places over each face.
    pub mix: &'a [[f64; FACES]; 2],
    /// Its own cells, a bit for each in a row.
    pub mine: &'a [u16; SIDE],
    pub depth: &'a [f64; CELLS],
    pub cargo: &'a [Cargo; CELLS],
    /// Over the area of a cell.
    pub per: f64,
}
/// What goes along over one face, of the loads in front of it and behind it. `parts`
/// is how much of each crosses, and less than `trace` does not.
#[inline(always)]
fn cross([out, into]: [f64; 2], [front, back]: [&Cargo; 2], trace: f64) -> Cargo {
    let mut sum = Cargo::default();
    for l in 0..16 {
        let change = out * front[l] - into * back[l];
        sum[l] = pick(change.abs() < trace, 0., change);
    }
    sum
}
/// Add what comes to each cell to `got`, and mark cells where anything did.
#[inline(always)]
fn carry(d: &Drift, got: &mut [Cargo; CELLS], moved: &mut [u16; SIDE]) {
    let mine = |i: usize| d.mine[i / SIDE] >> (i % SIDE) & 1 != 0;
    for axis in 0..2 {
        let (long, next) = [(SIDE + 1, 1), (SIDE, SIDE)][axis];
        for k in 0..SIDE * (SIDE - 1) {
            // Faces that lie between two cells of the chunk.
            let (f, a) = match axis {
                0 => (
                    k / (SIDE - 1) * long + k % (SIDE - 1) + 1,
                    k / (SIDE - 1) * SIDE + k % (SIDE - 1),
                ),
                _ => (k + SIDE, k),
            };
            let b = a + next;
            let (q, mixes) = (d.faces[axis].flux[f], d.mix[axis][f]);
            let (out, into) = (high(q, 0.) + mixes, high(-q, 0.) + mixes);
            if out + into == 0. || !(mine(a) && mine(b)) {
                continue;
            }
            for i in [a, b] {
                moved[i / SIDE] |= 1 << (i % SIDE);
            }
            let part = |volume: f64, i: usize| pick(volume > 0., d.per * (volume / d.depth[i]), 0.);
            let (out, into) = (part(out, a), part(into, b));
            let sum = cross([out, into], [&d.cargo[a], &d.cargo[b]], TRACE);
            for l in 0..16 {
                got[a][l] -= sum[l];
                got[b][l] += sum[l];
            }
        }
    }
}

/// The same code for the widest vectors that this processor has.
#[derive(Clone, Copy)]
pub struct Kernel {
    pub begin: fn(&mut Waves, &Swell, f64, bool, f64),
    pub again: fn(&mut Waves),
    pub act: fn(&mut Waves, f64),
    pub add: fn(&Field, &[[f32; ROOM]; 2], f64, &mut [Faces; 2]),
    pub faces: fn(&Field, f64, f64, &mut [Slit], &mut [Faces; 2], &mut Pair),
    pub give: fn(&Gain, &mut Rows),
    pub sum: fn(&[Faces; 2], &Pair, &mut [f64; CELLS], &mut Pair, &mut [f64; CELLS]),
    pub stir: fn(&Field, &mut Mixing, usize, &mut [f64; FACES]),
    pub cross: fn([f64; 2], [&Cargo; 2], f64) -> Cargo,
    pub carry: fn(&Drift, &mut [Cargo; CELLS], &mut [u16; SIDE]),
    pub fastest: fn(&[f64; CELLS], &Pair, Option<&[f64; CELLS]>) -> f64,
}
macro_rules! with {
    ($($features:literal)?) => {{
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_faces(f: &Field, cell: f64, dt: f64, slits: &mut [Slit], out: &mut [Faces; 2], lean: &mut Pair) {
            run(f, cell, dt, slits, out, lean);
        }
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_give(gain: &Gain, rows: &mut Rows) {
            give(gain, rows);
        }
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_sum(
            faces: &[Faces; 2],
            lean: &Pair,
            volume: &mut [f64; CELLS],
            push: &mut Pair,
            lost: &mut [f64; CELLS],
        ) {
            sum(faces, lean, volume, push, lost);
        }
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_stir(f: &Field, mixing: &mut Mixing, axis: usize, out: &mut [f64; FACES]) {
            if axis == 0 {
                stir::<1, { SIDE + 1 }, SIDE>(f, mixing, axis, out);
            } else {
                stir::<WIDE, SIDE, { SIDE + 1 }>(f, mixing, axis, out);
            }
        }
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_cross(parts: [f64; 2], loads: [&Cargo; 2], trace: f64) -> Cargo {
            cross(parts, loads, trace)
        }
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_carry(drift: &Drift, got: &mut [Cargo; CELLS], moved: &mut [u16; SIDE]) {
            carry(drift, got, moved);
        }
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_fastest(depth: &[f64; CELLS], speed: &Pair, sag: Option<&[f64; CELLS]>) -> f64 {
            fastest(depth, speed, sag)
        }
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_begin(waves: &mut Waves, old: &Swell, since: f64, due: bool, cell: f64) {
            waves.begin(old, since, due, cell);
        }
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_again(waves: &mut Waves) {
            waves.again();
        }
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_act(waves: &mut Waves, dt: f64) {
            waves.act(dt);
        }
        $(#[target_feature(enable = $features)])?
        unsafe fn wide_add(f: &Field, pull: &[[f32; ROOM]; 2], cell: f64, out: &mut [Faces; 2]) {
            lift::add(f, pull, cell, out);
        }
        // SAFETY: `kernel` asked the processor.
        Kernel {
            begin: |waves, old, since, due, cell| unsafe { wide_begin(waves, old, since, due, cell) },
            again: |waves| unsafe { wide_again(waves) },
            act: |waves, dt| unsafe { wide_act(waves, dt) },
            add: |f, pull, cell, out| unsafe { wide_add(f, pull, cell, out) },
            faces: |f, cell, dt, slits, out, lean| unsafe { wide_faces(f, cell, dt, slits, out, lean) },
            give: |gain, rows| unsafe { wide_give(gain, rows) },
            sum: |faces, lean, volume, push, lost| unsafe { wide_sum(faces, lean, volume, push, lost) },
            stir: |f, mixing, axis, out| unsafe { wide_stir(f, mixing, axis, out) },
            cross: |parts, loads, trace| unsafe { wide_cross(parts, loads, trace) },
            carry: |drift, got, moved| unsafe { wide_carry(drift, got, moved) },
            fastest: |depth, speed, sag| unsafe { wide_fastest(depth, speed, sag) },
        }
    }};
}
pub fn kernel() -> Kernel {
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx512vl") && is_x86_feature_detected!("avx512dq") {
            return with!("avx512f,avx512vl,avx512dq,avx2");
        }
        if is_x86_feature_detected!("avx2") {
            return with!("avx2");
        }
    }
    with!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drag_is_that_of_the_scalar_law() {
        for k in 0..4000 {
            let bare = 10_f64.powf(-9. + 0.004 * f64::from(k));
            let (a, b) = (drag(1., bare), crate::bed_drag(1., bare));
            assert!((a / b - 1.).abs() < 1e-9, "{bare}: {a} {b}");
        }
    }
}

#[test]
fn diagonal_advection_does_not_cancel_the_tangential_stress() {
    let mut field = Field::default();
    for i in 0..ROOM {
        field.put(
            i,
            [0., 0.2, 0.],
            [0.1, if i % WIDE < 3 { 0.2 } else { 0.1 }],
        );
    }
    let mut aside = [0.; FACES];
    let mut tracer = [0.; FACES];
    let mut m = Mixing {
        flux: &[0.2 * 0.1 * 0.01 * 0.14; FACES],
        aside: &mut aside,
        shear: true,
        time: &[0.01 * 0.14; FACES],
        apart: &[0.14; FACES],
        open: &[f64::NAN; FACES],
        area: 0.14 * 0.14,
    };
    stir::<1, { SIDE + 1 }, SIDE>(&field, &mut m, 0, &mut tracer);
    assert_eq!(tracer[1], 0.);
    let stress = crate::mixing::mixing(0.15, 0.2, 0.14) * 0.01 * 0.14 * 0.1;
    assert!((aside[1] - stress).abs() < 1e-16);
}
