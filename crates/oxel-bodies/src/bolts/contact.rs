//! Points that touch a surface: hard, a little rough, with friction that
//! sticks before it slides.
use crate::bolts::part::{Mat6, Six, cross_matrix, six, speed_at};
use glam::DVec3 as V;

/// Rough steel is soft until its peaks lie flat, over about this depth.
pub const ROUGH: f64 = 1e-6;
/// Depth at which a contact bears this load over full stiffness.
pub fn squeezed(load: f64) -> f64 {
    0.5 * (load + (load * (load + 4. * ROUGH)).sqrt())
}

/// How a surface answers to a point that lies in it.
pub trait Skin: Copy {
    /// Load over full stiffness at a depth, and its slope. `worn` is what the
    /// point has lost for good.
    fn press(&self, depth: f64, worn: f64) -> (f64, f64);
}
#[derive(Clone, Copy, Debug)]
pub struct Steel;
impl Skin for Steel {
    #[inline(always)]
    fn press(&self, depth: f64, worn: f64) -> (f64, f64) {
        let depth = depth - worn;
        if depth <= 0. {
            return (0., 0.);
        }
        let part = depth / (depth + ROUGH);
        (depth * part, part * (2. - part))
    }
}
/// Mindlin: a contact is a fifth softer sideways.
fn sideways(depth: f64) -> f64 {
    0.8 * (depth / (depth + ROUGH)).max(0.05)
}

/// A place on a body, and the friction and load it had after the last step.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    /// In the axes of the body that has it.
    pub at: V,
    /// Friction, in the axes of the other body.
    pub held: V,
    pub load: f64,
    /// How far this piece has been pushed away for good.
    pub worn: f64,
}
impl Point {
    pub fn new(at: V) -> Self {
        Self {
            at,
            held: V::ZERO,
            load: 0.,
            worn: 0.,
        }
    }
    pub(crate) fn leave(&mut self) {
        self.ease(0.);
    }
    /// Only this share of the load is left.
    pub(crate) fn ease(&mut self, share: f64) {
        self.held *= share;
        self.load *= share;
    }
}
/// A contact as this step sees it, about the fixed point.
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub point: usize,
    pub at: V,
    pub normal: V,
    pub force: V,
    depth: f64,
    worn: f64,
    held: V,
    /// Stiffness sideways, as a share. As hard as at the start of the step.
    side: f64,
    /// The most friction it bore at the last balance.
    held_most: f64,
}
/// Depth of four contacts, and how it shrinks with the six parts of a twist.
/// Most points only come close, and to see that is all they need.
#[derive(Clone, Copy, Debug)]
struct Four {
    deep: [f64; 4],
    row: [[f64; 4]; 6],
    /// Bit `i` is set if contact `i` had friction at the last balance.
    held: u8,
}
/// One kind of contact between two bodies.
#[derive(Clone, Debug)]
pub struct Pile {
    pub points: Vec<Point>,
    pub touches: Vec<Touch>,
    /// Stiffness of one point, N/m.
    pub stiff: f64,
    pub rub: f64,
    fours: Vec<Four>,
    /// Those of the touches that bear something, or could with friction held.
    live: Vec<usize>,
}
impl Pile {
    pub fn new(points: impl IntoIterator<Item = V>, stiff: f64, rub: f64) -> Self {
        Self {
            points: points.into_iter().map(Point::new).collect(),
            touches: vec![],
            stiff,
            rub,
            fours: vec![],
            live: vec![],
        }
    }
    /// A step begins, and nobody touches yet.
    pub(crate) fn clear(&mut self) {
        self.touches.clear();
        self.fours.clear();
        self.live.clear();
    }
    /// Point `i` can touch in this step. `held` is its friction in the axes of
    /// the cluster.
    #[inline]
    pub(crate) fn touch(&mut self, i: usize, at: V, normal: V, depth: f64, held: V) {
        let p = &self.points[i];
        let lane = self.touches.len() % 4;
        let held_most = self.rub * p.load;
        if lane == 0 {
            self.fours.push(Four {
                deep: [f64::NEG_INFINITY; 4],
                row: [[0.; 4]; 6],
                held: 0,
            });
        }
        if let Some(four) = self.fours.last_mut() {
            four.deep[lane] = depth - p.worn;
            if held_most > 0. {
                four.held |= 1 << lane;
            }
            for (all, x) in four.row.iter_mut().zip(six(normal, at.cross(normal))) {
                all[lane] = x;
            }
        }
        self.touches.push(Touch {
            point: i,
            at,
            normal,
            depth,
            worn: p.worn,
            held,
            force: V::ZERO,
            side: sideways(depth - p.worn),
            held_most,
        });
    }
    /// Friction limits from the balance that was just found. Returns the sum
    /// of them, and how far they are from those that it was found with, N.
    pub(crate) fn limit(&mut self) -> [f64; 2] {
        let mut sums = [0.; 2];
        for (k, four) in self.fours.iter_mut().enumerate() {
            let mut mask = 0u8;
            let base = 4 * k;
            let end = (base + 4).min(self.touches.len());
            for (lane, t) in self.touches[base..end].iter_mut().enumerate() {
                let most = self.rub * t.force.dot(t.normal);
                sums = [sums[0] + most, sums[1] + (most - t.held_most).abs()];
                t.held_most = most;
                if most > 0. {
                    mask |= 1 << lane;
                }
            }
            four.held = mask;
        }
        sums
    }
    /// Force and moment of all contacts about a place.
    pub fn sum(&self, about: V) -> (V, V) {
        self.touches.iter().fold((V::ZERO, V::ZERO), |(f, m), t| {
            (f + t.force, m + (t.at - about).cross(t.force))
        })
    }
    /// Stiffness along a direction for a small further move, N/m.
    pub fn hard(&self, along: V) -> f64 {
        let slope = |t: &Touch| {
            let push = t.force.dot(t.normal);
            let deep = squeezed(push / self.stiff);
            Steel.press(deep, 0.).1 * t.normal.dot(along).powi(2)
        };
        self.stiff * self.touches.iter().map(slope).sum::<f64>()
    }
    pub fn count(&self) -> usize {
        self.touches.iter().filter(|t| t.force != V::ZERO).count()
    }
    /// Candidate contacts that entered the inner loop of the last `pull`.
    pub(crate) fn active(&self) -> usize {
        self.live.len()
    }
    /// Energy that lies in squeezed steel.
    pub fn energy(&self) -> f64 {
        let k = self.stiff;
        self.touches
            .iter()
            .map(|t| {
                let push = t.force.dot(t.normal);
                let deep = squeezed(push / k);
                let pressed =
                    0.5 * deep * deep - ROUGH * deep + ROUGH * ROUGH * (deep / ROUGH).ln_1p();
                pressed * k + 0.5 * (t.force - t.normal * push).length_squared() / (0.8 * k)
            })
            .sum()
    }

    /// Forces on the body that has the points, about the fixed point, and their
    /// stiffness against `twist`, its motion over the surface.
    pub(crate) fn pull<const SLOPES: bool, S: Skin>(
        &mut self,
        skin: S,
        twist: &Six,
        hold: bool,
        h: f64,
    ) -> (Six, Mat6) {
        for i in self.live.drain(..) {
            self.touches[i].force = V::ZERO;
        }
        let hv = twist.map(|v| h * v);
        let len = self.touches.len();
        for (k, four) in self.fours.iter().enumerate() {
            let mut deep = four.deep;
            for (row, &v) in four.row.iter().zip(&hv) {
                (0..4).for_each(|i| deep[i] -= v * row[i]);
            }
            let mask = if hold { four.held } else { 0 };
            let base = 4 * k;
            let end = (len - base).min(4);
            for (i, &d) in deep.iter().enumerate().take(end) {
                if d > 0. || (mask & (1 << i)) != 0 {
                    self.live.push(base + i);
                }
            }
        }
        if self.live.is_empty() {
            return ([0.; 6], [[0.; 6]; 6]);
        }
        let mut force = [0.; 6];
        let mut matrix = [[0.; 6]; 6];
        let (stiff, rub) = (self.stiff, self.rub);
        // The part that is alike in all directions: sum, first and second moment.
        let (mut k0, mut k1, mut k2) = (0., V::ZERO, [V::ZERO; 3]);
        for &i in &self.live {
            let t = &mut self.touches[i];
            let n = t.normal;
            let speed = speed_at(twist, t.at);
            let (load, slope) = skin.press(t.depth - h * n.dot(speed), t.worn);
            let (push, hard) = (stiff * load, stiff * slope);
            // A limit that is held stays when the contact opens for a round, or
            // friction would begin with a jump.
            let most = if hold { t.held_most } else { rub * push };
            if push <= 0. && most <= 0. {
                continue;
            }
            let side = stiff * t.side;
            let reach = t.held - speed * (side * h);
            let trial = reach - n * n.dot(reach);
            let long = trial.length_squared();
            let slides = long > most * most;
            // One over the length.
            let short = if slides { 1. / long.sqrt() } else { 0. };
            let way = trial * short;
            t.force = n * push + if slides { way * most } else { trial };
            let turn = t.at.cross(t.force);
            for (sum, x) in force
                .iter_mut()
                .zip([t.force.x, t.force.y, t.force.z, turn.x, turn.y, turn.z])
            {
                *sum += x;
            }
            if !SLOPES {
                continue;
            }
            // Stiffness: `even` in all directions, `hard` instead of it along the
            // normal, none along the way it slides, and friction follows the load.
            let even = if slides { most * short * side } else { side };
            k0 += even;
            k1 += t.at * even;
            for (r, sum) in k2.iter_mut().enumerate() {
                *sum += t.at * (t.at[r] * even);
            }
            let along = six(n, t.at.cross(n));
            if slides {
                let away = six(way, t.at.cross(way));
                let more = if hold { 0. } else { rub * hard };
                for r in 0..6 {
                    let (a, b) = ((hard - even) * along[r] + more * away[r], even * away[r]);
                    for s in 0..6 {
                        matrix[r][s] += a * along[s] - b * away[s];
                    }
                }
            } else {
                for r in 0..6 {
                    let a = (hard - even) * along[r];
                    for s in 0..6 {
                        matrix[r][s] += a * along[s];
                    }
                }
            }
        }
        if SLOPES && k0 > 0. {
            let c = cross_matrix(k1);
            let far = k2[0].x + k2[1].y + k2[2].z;
            for r in 0..3 {
                matrix[r][r] += k0;
                matrix[r + 3][r + 3] += far;
                for s in 0..3 {
                    matrix[r][s + 3] -= c.col(s)[r];
                    matrix[r + 3][s] += c.col(s)[r];
                    matrix[r + 3][s + 3] -= k2[r][s];
                }
            }
        }
        (force, matrix)
    }
    /// Keep what the step left. `own` turns a vector into the axes of the other
    /// body, and `flow` says how much a point wears under a load.
    pub(crate) fn finish(&mut self, own: impl Fn(V) -> V, flow: impl Fn(usize, f64) -> f64) {
        for t in &self.touches {
            let push = t.force.dot(t.normal);
            let p = &mut self.points[t.point];
            (p.held, p.load) = (own(t.force - t.normal * push), push);
            p.worn += flow(t.point, push);
        }
    }
}
