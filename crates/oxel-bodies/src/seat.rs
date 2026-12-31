//! Where a body stands flat.
//!
//! A cell knows only the mean height of its ground. Where the outline of a flat
//! body cuts through a cell, that mean lies higher than the hole that the body
//! made, and the soil that flowed out lies right beside it. A body on the bare
//! cells would stand on its rim and rock. So one that has come to stand flat
//! gets a plane of its own, its seat. It goes down with the ground under it as
//! a whole, and leans with it.
use crate::press::{Bed, Footing, Patch, Touch, outline};
use crate::solid::{Forms, Shape, Solid};
use oxel_ground::{CELL, Land, Location};
use oxel_systems::math::*;
use oxel_systems::{Quat, Slot, Vec3};

/// A flat side, or as much of a round one as has the same area.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rect {
    pub middle: Vec3,
    /// Away from the body.
    pub out: Vec3,
    pub along: Vec3,
    /// Half of its lengths along `along` and across.
    pub half: [f64; 2],
}
impl Rect {
    pub fn across(&self) -> Vec3 {
        cross(self.out, self.along)
    }
    fn moved(&self, turn: Quat, at: Vec3) -> Self {
        let Self {
            middle,
            out,
            along,
            half,
        } = *self;
        Self {
            middle: add(at, rotate(turn, middle)),
            out: rotate(turn, out),
            along: rotate(turn, along),
            half,
        }
    }
}
/// Sides of a solid in one plane, on which it can stand: the legs of a table.
#[derive(Clone, Debug)]
pub(crate) struct Base {
    pub feet: Vec<Rect>,
}

/// All of them, in its own axes about its solver frame.
pub(crate) fn bases(solid: &Solid, frame: Vec3) -> Vec<Base> {
    let mut all: Vec<Base> = Vec::new();
    for part in solid.parts.iter().filter(|p| p.touches) {
        for side in sides(&part.shape) {
            let side = side.moved(part.turn, sub(part.at, frame));
            let same = |b: &&mut Base| {
                dot(b.feet[0].out, side.out) > 0.9999
                    && dot(sub(side.middle, b.feet[0].middle), side.out).abs() < 1e-3
            };
            match all.iter_mut().find(same) {
                Some(base) => base.feet.push(side),
                None => all.push(Base { feet: vec![side] }),
            }
        }
    }
    all
}
fn sides(shape: &Shape) -> Vec<Rect> {
    match shape {
        Shape::Ball { .. } | Shape::Capsule { .. } => vec![],
        Shape::Cuboid { half } => (0..6)
            .map(|i| {
                let (k, sign) = (i / 2, if i % 2 == 0 { 1. } else { -1. });
                let (out, along) = (scale([X, Y, Z][k], sign), [X, Y, Z][(k + 1) % 3]);
                Rect {
                    middle: scale(out, half[k]),
                    out,
                    along,
                    half: [half[(k + 1) % 3], half[(k + 2) % 3]],
                }
            })
            .collect(),
        Shape::Cylinder { radius, half } => {
            let side = 0.5 * std::f64::consts::PI.sqrt() * radius;
            [Y, scale(Y, -1.)]
                .map(|out| Rect {
                    middle: scale(out, *half),
                    out,
                    along: X,
                    half: [side; 2],
                })
                .to_vec()
        }
        Shape::Hull { .. } => {
            let hull = shape.engine();
            let hull = hull.as_convex_polyhedron().expect("a hull is a polyhedron");
            let sides = hull.faces().iter().map(|face| {
                let first = face.first_vertex_or_edge as usize;
                let corners = &hull.vertices_adj_to_face()
                    [first..first + face.num_vertices_or_edges as usize];
                polygon(
                    corners
                        .iter()
                        .map(|&i| hull.points()[i as usize].to_array())
                        .collect(),
                    face.normal.to_array(),
                )
            });
            sides.collect()
        }
    }
}
fn polygon(corners: Vec<Vec3>, out: Vec3) -> Rect {
    let from = corners[0];
    let u = unit_or(sub(corners[1], from), X);
    let v = cross(out, u);
    let flat: Vec<[f64; 2]> = corners
        .iter()
        .map(|c| sub(*c, from))
        .map(|c| [dot(c, u), dot(c, v)])
        .collect();
    let area: f64 = (0..flat.len())
        .map(|i| (flat[i], flat[(i + 1) % flat.len()]))
        .map(|(a, b)| 0.5 * (a[0] * b[1] - a[1] * b[0]))
        .sum();
    let (way, spans) = outline(flat);
    let along = add(scale(u, way[0]), scale(v, way[1]));
    let [length, width] = spans.map(|[low, high]| high - low);
    let share = (area.abs() / (length * width)).sqrt();
    let to = |axis: Vec3, [low, high]: [f64; 2]| scale(axis, 0.5 * (low + high));
    let middle = add(
        from,
        add(to(along, spans[0]), to(cross(out, along), spans[1])),
    );
    Rect {
        middle,
        out,
        along,
        half: [0.5 * share * length, 0.5 * share * width],
    }
}
impl Base {
    /// Its feet where the body is now.
    pub fn feet(&self, turn: Quat, at: Vec3) -> Vec<Rect> {
        self.feet.iter().map(|f| f.moved(turn, at)).collect()
    }
}

/// Height over the middle of the feet, and its slopes along X and Z.
pub(crate) type Slope = [f64; 3];
pub(crate) fn up([_, x, z]: Slope) -> Vec3 {
    unit_or([-x, 1., -z], Y)
}
pub(crate) fn middle(feet: &[Rect]) -> Vec3 {
    feet.iter().fold([0.; 3], |sum, f| {
        add(sum, scale(f.middle, 1. / feet.len() as f64))
    })
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub(crate) struct Seat {
    pub base: usize,
    pub slope: Slope,
    /// The middle of the feet that it belongs to.
    pub spot: Vec3,
    /// How far it lies off the mean ground there.
    rise: Slope,
    /// How far it went down, m.
    pub sunk: f64,
    /// Seconds since it bore something.
    pub idle: f64,
    /// Pressure that the ground here has borne for so long that it gives way only to more, Pa.
    borne: f64,
}
impl Seat {
    /// The plane in which these feet lie now.
    pub fn new(base: usize, feet: &[Rect]) -> Self {
        let [x, y, z] = scale(feet[0].out, -1.);
        let spot = middle(feet);
        Self {
            base,
            slope: [spot[1], -x / y, -z / y],
            spot,
            rise: [0.; 3],
            sunk: 0.,
            idle: 0.,
            borne: 0.,
        }
    }
    /// Of a body that has lain here for long: on the side that faces the ground, which has
    /// taken its form and has borne its weight in N. None if the ground is not there, and it
    /// lies on something else.
    pub fn old(
        bases: &[Base],
        weight: f64,
        origin: Location,
        land: &Land,
        turn: Quat,
        at: Vec3,
    ) -> Option<Self> {
        let faces = |b: &Base| {
            let down = -rotate(turn, b.feet[0].out)[1];
            down * b.feet.iter().map(|f| f.half[0] * f.half[1]).sum::<f64>()
        };
        let base =
            (0..bases.len()).max_by(|a, b| faces(&bases[*a]).total_cmp(&faces(&bases[*b])))?;
        let feet = bases[base].feet(turn, at);
        if feet[0].out[1] > -0.5 {
            return None;
        }
        let mut seat = Self::new(base, &feet);
        seat.sink(0., origin, land, &feet);
        // Frost, floods and whoever climbed on it have tried it with more than its weight.
        let area: f64 = feet
            .iter()
            .map(|f| (2. * f.half[0]) * (2. * f.half[1]))
            .sum();
        seat.borne = 2. * weight / area;
        (seat.rise[0].abs() < 0.5 * long(&feet, seat.spot)).then_some(seat)
    }
    pub fn shift(&mut self, by: Vec3) {
        self.spot = add(self.spot, by);
        self.slope[0] += by[1];
    }
    /// Follow the ground, whoever moved it, and the body over it. What the seat
    /// has of its own stays behind when the body slides on to other ground. False if no
    /// plane lies on the ground there, as on the edge of a pit.
    pub fn follow(&mut self, origin: Location, land: &Land, feet: &[Rect]) -> bool {
        let spot = middle(feet);
        let slid = (spot[0] - self.spot[0]).hypot(spot[2] - self.spot[2]);
        let keep = (1. - 0.5 * slid / long(feet, spot)).max(0.);
        self.spot = spot;
        self.rise = self.rise.map(|v| v * keep);
        self.borne *= keep;
        let (ground, off) = fit(origin, land, feet, spot);
        self.slope = [0, 1, 2].map(|i| ground[i] + self.rise[i]);
        off < STEP + self.sunk
    }
    /// Lay the load of the feet on the ground. The answer is how far they sink,
    /// or nothing when nothing bore on them.
    pub fn press(
        &self,
        bed: &mut Bed,
        feet: &[Rect],
        touches: &mut [(Slot, Touch)],
        foot: &mut Footing,
        dt: f64,
    ) -> Option<f64> {
        let normal = scale(feet[0].out, -1.);
        let near = |t: &(Slot, Touch)| {
            let far = |f: &Rect| norm(sub(t.1.at, f.middle));
            (0..feet.len())
                .min_by(|a, b| far(&feet[*a]).total_cmp(&far(&feet[*b])))
                .expect("a base has feet")
        };
        touches.sort_by_key(near);
        let (mut sunk, mut load) = (0., 0.);
        for part in touches.chunk_by(|a, b| near(a) == near(b)) {
            let points: Vec<Touch> = part.iter().map(|t| t.1).collect();
            if let Some(patch) = Patch::new(&points, normal, dt) {
                sunk += patch.push() * bed.flat(&patch, &feet[near(&part[0])], self.borne, foot);
                load += patch.push();
            }
        }
        (load > 0.).then_some(sunk / load)
    }
    /// It went down by this much, and the ground is as it is now.
    pub fn sink(&mut self, by: f64, origin: Location, land: &Land, feet: &[Rect]) {
        // Where the feet are now, because there they pressed. The ground where they were would
        // tilt it, and leave a terrace in the print of whoever shifts as it sinks.
        let spot = middle(feet);
        let [height, x, z] = self.slope;
        self.slope[0] = height + x * (spot[0] - self.spot[0]) + z * (spot[2] - self.spot[2]) - by;
        self.spot = spot;
        self.sunk += by;
        let (ground, _) = fit(origin, land, feet, spot);
        self.rise = [0, 1, 2].map(|i| self.slope[i] - ground[i]);
    }
}
/// How far they reach from their middle, m.
fn long(feet: &[Rect], spot: Vec3) -> f64 {
    feet.iter()
        .map(|f| norm(sub(f.middle, spot)) + f.half[0].max(f.half[1]))
        .fold(0., f64::max)
}
/// Ground that is off the plane through it by more than this is a step and no seat, m.
const STEP: f64 = 0.1;
/// The plane through the cells under some feet that misses them least, and by how much it
/// misses the worst of them, m.
fn fit(origin: Location, land: &Land, feet: &[Rect], spot: Vec3) -> (Slope, f64) {
    // Moments of the cells, with heights from the middle one.
    let (mut m, mut r) = ([0.; 6], [0.; 3]);
    let from = land.bed(cell(origin, spot[0], spot[2]));
    let mut cells = Vec::new();
    for foot in feet {
        for (cell, share) in cover(origin, foot, 0.5 * CELL)
            .into_iter()
            .filter(|c| c.1 > 0.)
        {
            let at = |k: usize, axis: usize| {
                ((cell[k] - origin.cell[k]) as f64 + 0.5) * CELL - spot[axis]
            };
            let (x, z, y) = (at(0, 0), at(1, 2), land.bed(cell) - from);
            cells.push([x, y, z]);
            for (sum, v) in m.iter_mut().zip([1., x, z, x * x, x * z, z * z]) {
                *sum += share * v;
            }
            for (sum, v) in r.iter_mut().zip([y, x * y, z * y]) {
                *sum += share * v;
            }
        }
    }
    let [n, x, z, xx, xz, zz] = m;
    if n <= 0. {
        return ([from, 0., 0.], 0.);
    }
    // About their centroid. A row of cells says nothing about the slope across.
    let (cx, cz, cy) = (x / n, z / n, r[0] / n);
    let least = 1e-4 * n;
    let (a, b, c) = (
        xx - n * cx * cx + least,
        xz - n * cx * cz,
        zz - n * cz * cz + least,
    );
    let (p, q) = (r[1] - n * cx * cy, r[2] - n * cz * cy);
    let det = a * c - b * b;
    let (gx, gz) = ((c * p - b * q) / det, (a * q - b * p) / det);
    let high = cy - gx * cx - gz * cz;
    let off = (cells.iter()).map(|[x, y, z]| (y - high - gx * x - gz * z).abs());
    ([from + high, gx, gz], off.fold(0., f64::max))
}

pub(crate) type Cell = [i128; 2];
fn cell(origin: Location, x: f64, z: f64) -> Cell {
    [
        origin.cell[0] + (x / CELL).floor() as i128,
        origin.cell[1] + (z / CELL).floor() as i128,
    ]
}
/// Cells under a rectangle that is this much larger all land, each with the
/// share of it that is covered.
pub(crate) fn cover(origin: Location, rect: &Rect, more: f64) -> Vec<(Cell, f64)> {
    let (n, along, across) = (rect.out, rect.along, rect.across());
    let half = rect.half.map(|h| h + more);
    let far = |k: usize| half[0] * along[k].abs() + half[1] * across[k].abs();
    let [low, high] = [-1., 1.].map(|end| {
        cell(
            origin,
            rect.middle[0] + end * far(0),
            rect.middle[2] + end * far(2),
        )
    });
    // How far a place is along both sides, for each metre along X and Z.
    let [along, across] = [along, across].map(|way| [0, 2].map(|k| way[k] - way[1] * n[k] / n[1]));
    let inside = |x: f64, z: f64| {
        let [x, z] = [x - rect.middle[0], z - rect.middle[2]];
        (x * along[0] + z * along[1]).abs() <= half[0]
            && (x * across[0] + z * across[1]).abs() <= half[1]
    };
    const PARTS: usize = 4;
    let share = |cell: Cell| {
        let at = |k: usize, part: usize| {
            ((cell[k] - origin.cell[k]) as f64 + (part as f64 + 0.5) / PARTS as f64) * CELL
        };
        let spots = |every: usize| {
            let steps = move || (0..PARTS).step_by(every);
            steps()
                .flat_map(move |i| steps().map(move |j| (i, j)))
                .filter(|(i, j)| inside(at(0, *i), at(1, *j)))
                .count()
        };
        // Between corners that are all inside everything is.
        if spots(PARTS - 1) == 4 {
            1.
        } else {
            spots(1) as f64 / (PARTS * PARTS) as f64
        }
    };
    let cells = (low[0]..=high[0]).flat_map(|x| (low[1]..=high[1]).map(move |z| [x, z]));
    cells.map(|cell| (cell, share(cell))).collect()
}

/// A seat as the engine asks for it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Held {
    pub at: Vec3,
    pub up: Vec3,
    /// The box around the feet along X and Z.
    pub low: [f64; 2],
    pub high: [f64; 2],
    /// Ground that stands higher over the seat is an obstacle.
    pub wall: f64,
}
impl Held {
    /// `more` is how far the body may go in this tick.
    pub fn new(seat: &Seat, feet: &[Rect], more: f64) -> Self {
        let far = |f: &Rect, k: usize| {
            f.half[0] * f.along[k].abs() + f.half[1] * f.across()[k].abs() + 0.5 * CELL + more
        };
        let edge = |sign: f64| {
            [0, 2].map(|k| {
                sign * feet
                    .iter()
                    .map(|f| sign * f.middle[k] + far(f, k))
                    .fold(f64::NEG_INFINITY, f64::max)
            })
        };
        let at = [seat.spot[0], seat.slope[0], seat.spot[2]];
        Self {
            at,
            up: up(seat.slope),
            low: edge(-1.),
            high: edge(1.),
            wall: 0.03 + seat.sunk,
        }
    }
    /// Whether the seat bears a point of the body and not the ground that it
    /// touches at `ground`.
    pub fn covers(&self, own: Vec3, ground: Vec3) -> bool {
        let within = |v: f64, k: usize| v > self.low[k] && v < self.high[k];
        within(own[0], 0) && within(own[2], 1) && self.rise(ground) < self.wall
    }
    /// Whether the seat covers every possible contact between a body in `low..=high`
    /// and a heightfield triangle with vertices `tri`.
    pub fn covers_triangle(&self, low: Vec3, high: Vec3, tri: [Vec3; 3]) -> bool {
        let inside = [0, 1]
            .iter()
            .all(|&k| low[2 * k] > self.low[k] && high[2 * k] < self.high[k]);
        inside && tri.into_iter().all(|v| self.rise(v) < self.wall)
    }
    fn rise(&self, at: Vec3) -> f64 {
        dot(sub(at, self.at), self.up)
    }
    /// Whether all ground is as low as the seat in the box around a body, m from
    /// the origin, with the triangles that reach into it.
    pub fn is_clear(&self, origin: Location, land: &Land, low: Vec3, high: Vec3) -> bool {
        let inside = [0, 1]
            .iter()
            .all(|&k| low[2 * k] > self.low[k] && high[2 * k] < self.high[k]);
        let (first, last) = (
            cell(origin, low[0] - CELL, low[2] - CELL),
            cell(origin, high[0] + CELL, high[2] + CELL),
        );
        let place = |c: i128, k: usize| ((c - origin.cell[k]) as f64 + 0.5) * CELL;
        let lies = |x: i128, z: i128| {
            self.rise([place(x, 0), land.bed([x, z]) - origin.local[1], place(z, 1)]) < self.wall
        };
        inside && (first[0]..=last[0]).all(|x| (first[1]..=last[1]).all(|z| lies(x, z)))
    }
}
