//! What air does to cloth. Four parts, each at every point: the drag of a plate
//! that the flow crosses, friction along both faces, the lift of a thin wing, and the
//! air that the cloth pushes ahead of itself and that the stream carries along it. The
//! last one makes a flag flap. It weighs more than thin cloth does. Lift turns the flag
//! back into the wind: without it a flag that is bent to one side stays there, for drag
//! goes with the square of a small angle and is too weak.
use crate::cloth::params::Physics;
use crate::cloth::sheet::Sheet;
use crate::cloth::wide::{Job, N, Trio, Way, Wide, each};
use std::f32::consts::PI;

/// The air around one cloth.
#[derive(Clone, Debug)]
pub struct Air {
    /// kg/m³. 0 for a cloth in nothing.
    pub density: f32,
    /// How fast it goes at each point, m/s.
    pub wind: Trio,
    /// The way each point faces.
    pub normal: Trio,
    /// 1 where there is a next point: along the warp forth and back, along the
    /// weft forth and back.
    next: [Vec<f32>; 4],
    /// m², m between points, and points in each direction.
    area: Vec<f32>,
    cell: [f32; 2],
    count: [usize; 2],
    wide: usize,
    /// How far from the middle to the edge a point is, -1 to 1, both ways.
    from_mid: [Vec<f32>; 2],
    /// Momentum of the air beside the cloth across it in the last step, against the
    /// stream, kg/(m s). With two rows and columns of nothing all around.
    beside: Vec<f32>,
    /// Along the cloth, cells per second, and across it, m/s, then what that air has of
    /// momentum.
    flow: [Vec<f32>; 2],
    across: Vec<f32>,
    /// What the air gave to the cloth in this tick, N s.
    pub push: glam::Vec3A,
    /// Part of the cloth that faces the same way. Air does not go through layers.
    open: f32,
}
const RIM: usize = 2;

impl Air {
    pub fn new(sheet: &Sheet, wide: usize, rows: usize, area: &[f32]) -> Self {
        let n = wide * rows + N;
        let [nu, nv] = sheet.size;
        let mut next = each!(4, _k => vec![0.; n]);
        let mut from_mid = each!(2, _k => vec![0.; n]);
        for j in 0..nv {
            for i in 0..nu {
                let (k, i, j) = (j * wide + i, i as isize, j as isize);
                if !sheet.there_unwrapped(i, j) {
                    continue;
                }
                for (next, (a, b)) in next.iter_mut().zip([(1, 0), (-1, 0), (0, 1), (0, -1)]) {
                    next[k] = sheet.there_unwrapped(i + a, j + b) as u8 as f32;
                }
                for (axis, (to, (a, b))) in from_mid.iter_mut().zip([(1, 0), (0, 1)]).enumerate() {
                    if sheet.wrap[axis] {
                        to[k] = 0.;
                        continue;
                    }
                    let run = |s: isize| {
                        (1..)
                            .take_while(|d| sheet.there_unwrapped(i + a * d * s, j + b * d * s))
                            .count() as f32
                    };
                    let (forth, back) = (run(1), run(-1));
                    // Half a cell of its own belongs to the last point.
                    to[k] = (back - forth) / (back + forth + 1.);
                }
            }
        }
        let flat = |a: usize, b: usize| Some(sheet.flat[a]?.distance(sheet.flat[b]?));
        let mean = |way: usize| {
            let step = [1, nu][way];
            let all = (0..sheet.flat.len() - step).filter(|k| way == 1 || k % nu + 1 < nu);
            let all: Vec<f64> = all.filter_map(|k| flat(k, k + step)).collect();
            if all.is_empty() {
                1.
            } else {
                (all.iter().sum::<f64>() / all.len() as f64) as f32
            }
        };
        Self {
            density: Physics::default().air_density,
            wind: Trio::new(n),
            normal: Trio::new(n),
            next,
            area: area.to_vec(),
            cell: [mean(0), mean(1)],
            count: [nu, nv],
            wide,
            from_mid,
            beside: vec![0.; (nu + 2 * RIM) * (nv + 2 * RIM)],
            flow: each!(2, _k => vec![0.; n]),
            across: vec![0.; n],
            push: glam::Vec3A::ZERO,
            open: 1.,
        }
    }
    /// Clears carried-air momentum history after a teleport or motion reset.
    pub fn reset(&mut self) {
        self.beside.fill(0.);
        self.across.fill(0.);
        self.flow[0].fill(0.);
        self.flow[1].fill(0.);
        self.push = glam::Vec3A::ZERO;
    }
    /// Updates aerodynamic neighbor masks, edge-distance profiles and upstream momentum
    /// after tearing the link from `(i, j)` along `axis` (`0` = warp `+i`, `1` = weft `+j`).
    pub fn tear_link(&mut self, i: usize, j: usize, axis: usize) {
        let [nu, nv] = self.count;
        let wide = self.wide;
        if i >= nu || j >= nv || axis > 1 {
            return;
        }
        let mut clear_beside = |px: usize, py: usize| {
            let row = nu + 2 * RIM;
            let cy = py + RIM;
            let cx = px + RIM;
            for dy in cy.saturating_sub(RIM)..=(cy + RIM).min(nv + 2 * RIM - 1) {
                for dx in cx.saturating_sub(RIM)..=(cx + RIM).min(row - 1) {
                    self.beside[dy * row + dx] = 0.;
                }
            }
        };
        if axis == 0 {
            if i + 1 < nu {
                let a = j * wide + i;
                self.next[0][a] = 0.;
                self.next[1][a + 1] = 0.;
                clear_beside(i, j);
                clear_beside(i + 1, j);
            }
            // Recompute `from_mid[0]` along row `j`, stopping at broken links.
            for col in 0..nu {
                let k = j * wide + col;
                if self.area[k] <= 0. {
                    self.from_mid[0][k] = 0.;
                    continue;
                }
                let mut forth = 0usize;
                let mut c = col;
                while c + 1 < nu && self.next[0][j * wide + c] > 0. {
                    forth += 1;
                    c += 1;
                }
                let mut back = 0usize;
                let mut c = col;
                while c > 0 && self.next[1][j * wide + c] > 0. {
                    back += 1;
                    c -= 1;
                }
                self.from_mid[0][k] = (back as f32 - forth as f32) / (back + forth + 1) as f32;
            }
        } else {
            if j + 1 < nv {
                let a = j * wide + i;
                self.next[2][a] = 0.;
                self.next[3][a + wide] = 0.;
                clear_beside(i, j);
                clear_beside(i, j + 1);
            }
            // Recompute `from_mid[1]` along column `i`, stopping at broken links.
            for row in 0..nv {
                let k = row * wide + i;
                if self.area[k] <= 0. {
                    self.from_mid[1][k] = 0.;
                    continue;
                }
                let mut forth = 0usize;
                let mut r = row;
                while r + 1 < nv && self.next[2][r * wide + i] > 0. {
                    forth += 1;
                    r += 1;
                }
                let mut back = 0usize;
                let mut r = row;
                while r > 0 && self.next[3][r * wide + i] > 0. {
                    back += 1;
                    r -= 1;
                }
                self.from_mid[1][k] = (back as f32 - forth as f32) / (back + forth + 1) as f32;
            }
        }
    }
    /// What went beside the cloth `back` cells from here, third order along each
    /// thread: less damps what flutters. Inlined into the loop over points, or each of
    /// them would leave the code that is made for AVX.
    #[inline(always)]
    fn was(&self, i: usize, j: usize, back: [f32; 2]) -> f32 {
        let across = self.count[0] + 2 * RIM;
        let place = |i: usize, back: f32, n: usize| {
            let x = (i as f32 - back).clamp(-1., n as f32);
            let whole = x.floor().min(n as f32 - 1.);
            ((whole + RIM as f32) as usize - 1, x - whole)
        };
        let ((i, s), (j, t)) = (
            place(i, back[0], self.count[0]),
            place(j, back[1], self.count[1]),
        );
        let four = |t: f32| {
            let (one, two) = (1. - t, 2. - t);
            [
                -t * one * two / 6.,
                (1. - t * t) * two / 2.,
                t * (1. + t) * two / 2.,
                -t * (1. - t * t) / 6.,
            ]
        };
        let (s, t) = (four(s), four(t));
        let mut sum = 0.;
        for (k, t) in t.iter().enumerate() {
            let at = (j + k) * across + i;
            let row = &self.beside[at..at + 4];
            sum += t * (row[0] * s[0] + row[1] * s[1] + row[2] * s[2] + row[3] * s[3]);
        }
        sum
    }
}

/// Changes how far points want to go in a step of `h` seconds, from how fast they
/// were, where they are, and what the air does. Everything is a pull towards a
/// speed, so no step is too long for it.
pub struct Blow<'a> {
    pub air: &'a mut Air,
    pub physics: &'a Physics,
    pub place: &'a Trio,
    pub speed: &'a Trio,
    pub light: &'a [f32],
    /// Where to, m from where the step begins.
    pub gone: &'a Trio,
    pub go: &'a mut Trio,
    pub h: f32,
}
impl Job for Blow<'_> {
    type Out = ();
    #[inline(always)]
    fn run<W: Wide>(self) {
        let Self {
            air,
            physics,
            place,
            speed,
            light,
            gone,
            go,
            h,
        } = self;
        let stall = physics.stall();
        let n = go.len() - N;
        // Rows past the last one of the cloth only fill up the last eight.
        let there = air.wide * air.count[1];
        let (wide, zero, one, tiny) = (air.wide, W::all(0.), W::all(1.), W::all(1e-12));
        let (mut sum, mut all) = (Way::<W>::zero(), zero);
        for k in (0..there).step_by(N) {
            let x = Way::<W>::read(place, k);
            let next = each!(4, i => W::read(&air.next[i], k));
            // Before the first and after the last there is nothing to read.
            let read = [k + 1, k.saturating_sub(1), k + wide, k.saturating_sub(wide)];
            let [a, b, c, d] = each!(4, i => if i == 1 && k == 0 { shifted::<W>(place) } else { Way::<W>::read(place, read[i].min(n)) });
            let u = (a - x) * next[0] + (x - b) * next[1];
            let v = (c - x) * next[2] + (x - d) * next[3];
            let u = u * (one / ((next[0] + next[1]).max(one) * W::all(air.cell[0])));
            let v = v * (one / ((next[2] + next[3]).max(one) * W::all(air.cell[1])));
            let face = u.cross(v);
            let area = W::read(&air.area, k);
            (sum, all) = (sum + face * area, all + face.dot(face).root() * area);
            let face = face * (one / face.dot(face).root().max(tiny));
            let off = Way::read(speed, k) - Way::read(&air.wind, k);
            let across = off.dot(face);
            let along = face * across - off;
            let (uu, vv, uv) = (u.dot(u), v.dot(v), u.dot(v));
            let (pu, pv) = (along.dot(u), along.dot(v));
            let over = one
                / (uu * vv - uv * uv)
                    .max(uu * vv * W::all(1e-2))
                    .max(W::all(1e-6));
            ((pu * vv - pv * uv) * over * W::all(1. / air.cell[0])).write(&mut air.flow[0], k);
            ((pv * uu - pu * uv) * over * W::all(1. / air.cell[1])).write(&mut air.flow[1], k);
            face.write(&mut air.normal, k);
            across.write(&mut air.across, k);
        }
        let total = |w: W| w.array().iter().sum::<f32>();
        let sum = glam::Vec3A::new(total(sum.0), total(sum.1), total(sum.2)).length();
        air.open = (sum / total(all).max(1e-9)).max(physics.min_open);
        let size = each!(2, i => air.cell[i] * air.count[i] as f32);
        let mut push = Way::<W>::zero();
        let (hw, half) = (W::all(h), W::all(0.5 * air.density));
        for k in (0..there).step_by(N) {
            let mut was = [0.; N];
            let (i, j) = (k % wide, k / wide);
            for l in 0..N.min(air.count[0].saturating_sub(i)) {
                was[l] = air.was(i + l, j, [air.flow[0][k + l] * h, air.flow[1][k + l] * h]);
            }
            let (across, area) = (W::read(&air.across, k), W::read(&air.area, k));
            let flow = each!(2, i => W::read(&air.flow[i], k) * W::all(air.cell[i]));
            let swift = (flow[0] * flow[0] + flow[1] * flow[1]).root();
            // Parts of the stream along warp and weft.
            let to = each!(2, i => flow[i] / swift.max(W::all(1e-6)));
            let part = to[0] * to[0];
            let part = [part, one - part];
            // Air that moves with the cloth, by the size of what it must flow
            // around: the width across the stream and half a wave along it.
            let chord = part[0] * W::all(size[0]) + part[1] * W::all(size[1]);
            let span = part[1] * W::all(size[0]) + part[0] * W::all(size[1]);
            let layer = one / (W::all(4. / PI) / span + W::all(PI) / chord);
            // Towards an edge it gets less, as around an ellipse.
            let mid = each!(2, i => W::read(&air.from_mid[i], k));
            let side = each!(2, i => (one - mid[i] * mid[i]).root() * W::all(4. / PI));
            let dense = W::all(air.density * air.open);
            let layer = dense * layer * side[0] * side[1];
            let carried = layer * area;
            // Lift by the angle to the flow, of a wing as short as this, Helmbold 1942. Along
            // the chord it is as Glauert 1926 has it, less what the air that is carried gives
            // up on its way: together they end without a jump of pressure behind.
            let slim = span / chord;
            let slope = W::all(2. * PI) * slim / (W::all(2.) + (slim * slim + W::all(4.)).root());
            let along = (part[0] * side[1] / side[0] + part[1] * side[0] / side[1])
                * W::all(4. / (PI * PI));
            let fast = (across * across + swift * swift).root().max(W::all(1e-6));
            let steep = across.max(zero - across) / fast;
            let clings = (W::all(stall[1]) - steep) * W::all(1. / (stall[1] - stall[0]));
            let clings = clings.max(zero).min(one);
            let lift = dense * slope * along * clings * swift * area * hw;
            // By how much the cloth carries less air a second further along the stream. Lift
            // outweighs that push while there is any.
            let thins = each!(2, i => {
                flow[i] * mid[i] / (one - mid[i] * mid[i]) * W::all(2. / size[i])
            });
            let thins = (thins[0] + thins[1]).max(zero);
            let lost = carried * thins * (one - clings) * W::all(physics.wake_loss) * hw;
            let plate = half * W::all(physics.plate_drag) * across.max(zero - across) * area * hw;
            let rub = half * W::all(physics.skin_friction) * swift * area * hw;
            let light = W::read(light, k);
            let face = Way::<W>::read(&air.normal, k);
            let (start, wind) = (Way::<W>::read(gone, k), Way::<W>::read(&air.wind, k));
            let way = Way::read(go, k) - start - wind * hw;
            let on = way.dot(face);
            // What the stream brings along is momentum. Where less air goes with the cloth
            // than did upstream, it leaves the rest there, Lighthill 1971.
            let across = (on + (area * W::of(was) * hw) * light)
                / (one + (plate + lift + lost + carried) * light);
            let rest = (way - face * on) * (one / (one + rub * light));
            let free = zero.below(light, one, zero);
            // The air goes at the speed that it and the cloth agree on here. What
            // threads change after this they change without it, and it takes part
            // in that in the next step. Were its speed that at the end of the step,
            // it would get the difference for nothing.
            (layer * across / hw).write(&mut air.across, k);
            let to = face * across + rest + wind * hw - Way::read(go, k) + start;
            let to = to * free;
            // Held points take their share, too, but someone else moves them.
            let heavy = free / light.max(W::all(1e-9)) / hw;
            push = push + to * heavy;
            (Way::read(go, k) + to).write(go, k);
        }
        let row = air.count[0] + 2 * RIM;
        for j in 0..air.count[1] {
            let to = (j + RIM) * row + RIM;
            air.beside[to..to + air.count[0]]
                .copy_from_slice(&air.across[j * wide..j * wide + air.count[0]]);
        }
        air.push += glam::Vec3A::new(total(push.0), total(push.1), total(push.2));
    }
}
/// Eight points from the first on, each with the one before it.
#[inline(always)]
fn shifted<W: Wide>(from: &Trio) -> Way<W> {
    let one = |v: &[f32]| W::of([v[0], v[0], v[1], v[2], v[3], v[4], v[5], v[6]]);
    Way(one(&from.x), one(&from.y), one(&from.z))
}
