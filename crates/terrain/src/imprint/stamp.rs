//! What a shape leaves in the ground: a sole, the side of a crate, a keel.
//!
//! The cells know how far they went down on average. The print has to say where
//! within them, so the ground is worked out as it really stands: as it was
//! before, but nowhere higher than the lower side of the shape or than the slope
//! at which its material stands beside it. What the cells show already is taken
//! off that. So a hole keeps its outline and its depth whatever the cells are,
//! and a cell that went down shows level ground beside the hole again. Where the
//! cells kept more material than the hole leaves room for, it stands around the
//! hole as a rim.
use super::{
    horizontal,
    store::{Store, Texel, IMPRINT_TEXELS},
    Note, Response, Sheet, TEXEL,
};
use crate::{
    atlas::{add, Atlas, Key},
    ground::GroundCell,
    Location, CELL,
};
use terrain_systems::ground::Underside;

const N: usize = IMPRINT_TEXELS;
/// A load spreads over the four cells around each of its points, and a cell
/// shows as far as the middle of the next.
const BESIDE: i128 = 2;
/// Changes of the ground or of the shape that are drawn, metres.
const STEP: f64 = 1e-3;

/// Heights of the cells of 0.14 m around a place, metres above a level.
///
/// A print is what a shape leaves beyond the ground that a picture shows. A
/// picture has finer cells only near its middle, and reads them between their
/// middles. So a print is measured from the cells that every picture has, and
/// each shows those where one lies, see [`Atlas::shaped`].
#[derive(Clone)]
pub(super) struct Field {
    corner: Key,
    side: [usize; 2],
    level: f64,
    heights: Vec<f32>,
}
impl Field {
    /// The ground as far as something that reaches `reach` metres can move it.
    pub fn around(map: &Atlas, centre: Location, reach: f64) -> Self {
        let ends = [-1., 1.].map(|s| centre.translated([s * reach, 0., s * reach]).cell);
        let corner = ends[0].map(|c| c - BESIDE - 1);
        let side = [0, 1].map(|k| (ends[1][k] + BESIDE + 2 - corner[k]) as usize);
        let level = centre.local[1];
        let cell = |i: usize| add(corner, (i % side[0]) as i128, (i / side[0]) as i128);
        let height = |i: usize| (map.full(cell(i)).env.water.bed - level) as f32;
        Self {
            corner,
            side,
            level,
            heights: (0..side[0] * side[1]).map(height).collect(),
        }
    }
    fn get(&self, cell: Key) -> Option<f32> {
        let at = [0, 1].map(|k| cell[k] - self.corner[k]);
        let inside = (0..2).all(|k| (0..self.side[k] as i128).contains(&at[k]));
        inside.then(|| self.heights[at[1] as usize * self.side[0] + at[0] as usize])
    }
    /// This ground in the frame of another field, which fills in what it lacks.
    fn within(&self, other: &Self) -> Self {
        let shift = (self.level - other.level) as f32;
        let cells = other.heights.iter().enumerate().map(|(i, &h)| {
            let at = [i % other.side[0], i / other.side[0]].map(|v| v as i128);
            self.get([other.corner[0] + at[0], other.corner[1] + at[1]])
                .map_or(h, |h| h + shift)
        });
        Self {
            heights: cells.collect(),
            ..*other
        }
    }
    /// What a cell and those beside it show at the middles of its texels.
    fn texels(&self, cell: Key, out: &mut [f32; N * N]) {
        let at = |dx, dz| {
            self.get(add(cell, dx, dz))
                .expect("the field reaches one cell further")
        };
        let near: [[f32; 3]; 3] =
            std::array::from_fn(|z| std::array::from_fn(|x| at(x as i128 - 1, z as i128 - 1)));
        for (i, out) in out.iter_mut().enumerate() {
            let split = |k: usize| {
                let from_middle = (k as f32 + 0.5) / N as f32 + 0.5;
                (from_middle as usize, from_middle.fract())
            };
            let ((x, u), (z, v)) = (split(i % N), split(i / N));
            let row = |z: usize| near[z][x] * (1. - u) + near[z][x + 1] * u;
            *out = row(z) * (1. - v) + row(z + 1) * v;
        }
    }
}

/// A shape on the ground, from one tick to the next.
pub(super) struct Pressed {
    wheel: Option<usize>,
    pub shape: Underside,
    centre: Location,
    forward: [f64; 2],
    normal: [f64; 3],
    /// The ground that its print was last drawn on.
    seen: Field,
    /// Height of the rim that was raised so far, metres.
    rim: f64,
}
impl Pressed {
    /// A shape that has just come down on `seen`.
    pub fn new(n: &Note, shape: &Underside, seen: Field) -> Self {
        Self {
            wheel: n.contact.wheel,
            shape: shape.clone(),
            centre: n.centre,
            forward: horizontal(n.contact.forward),
            normal: n.contact.normal,
            seen,
            rim: 0.,
        }
    }
    /// It meets the ground with another side now.
    pub fn fall_on(&mut self, n: &Note) {
        let height = self.centre.local[1];
        self.centre = n.centre;
        self.centre.local[1] = height;
    }
    /// How far away something like this one touches the ground now, metres. None
    /// when it cannot be this one.
    pub fn way_to(&self, n: &Note) -> Option<f64> {
        let [x, y, z] = self.centre.relative_to(n.centre);
        (self.wheel == n.contact.wheel && x.hypot(z) < 0.3 && y.abs() < 0.5).then_some(x.hypot(z))
    }
}

/// How the lower side of a shape moved over the ground in a tick.
struct Way<'a> {
    was: &'a Pressed,
    now: &'a Pressed,
    /// Places in between that are drawn as well, so that a sole that slips
    /// leaves no comb.
    parts: usize,
}
impl Way<'_> {
    /// Distance beside the shape and height of its lower side above the level of
    /// `now`, for each place on the way.
    fn over(&self, x: f64, z: f64, plastic: f64) -> impl Iterator<Item = [f64; 2]> + '_ {
        let back = self.was.centre.relative_to(self.now.centre);
        (1..=self.parts).filter_map(move |k| {
            let left = 1. - k as f64 / self.parts as f64;
            let [x, z] = [x - left * back[0], z - left * back[2]];
            let ([fx, fz], [nx, ny, nz]) = (self.now.forward, self.now.normal);
            let under = self.now.shape.at(x * fx + z * fz, x * fz - z * fx)?;
            let plane = left * back[1] - (nx * x + nz * z) / ny.max(0.3);
            let up = f64::from(under.rise) + plastic * f64::from(under.groove);
            Some([f64::from(under.away), plane + up])
        })
    }
}

/// One cell of a print while it is worked out.
struct Draft {
    cell: Key,
    ground: GroundCell,
    old: [Texel; N * N],
    height: [f32; N * N],
    mark: [f32; N * N],
    /// How far each point lies outside the edge of the hole, metres.
    outside: [f32; N * N],
}

/// Draw the print of a shape that has moved from `was` to where `n` says.
pub(super) fn draw(
    store: &mut Store,
    sheet: &Sheet<'_>,
    n: &Note,
    was: Pressed,
    fresh: bool,
    r: Response,
) -> Pressed {
    let reach = was.shape.reach();
    let field = Field::around(sheet.map, n.centre, reach);
    let mut now = Pressed::new(n, &was.shape, field);
    now.rim = was.rim;
    let seen = was.seen.within(&now.seen);
    let moved = was.centre.relative_to(n.centre);
    let way = moved[0].hypot(moved[2]);
    let turned = (now.forward[0] - was.forward[0]).hypot(now.forward[1] - was.forward[1]) * reach;
    let settled = seen
        .heights
        .iter()
        .zip(&now.seen.heights)
        .fold(0_f32, |m, (a, b)| m.max((a - b).abs()));
    if !fresh && way.max(moved[1].abs()).max(turned) < STEP && f64::from(settled) < STEP {
        return was;
    }
    if r.plastic <= 0. {
        return now;
    }
    let on = Way {
        was: &was,
        now: &now,
        parts: ((way / TEXEL).ceil() as usize).clamp(1, 12),
    };
    let (mark, flank) = ((0.3 + 0.4 * r.plastic.min(1.)) as f32, 1. / r.wall);

    let mut drafts: Vec<Draft> = Vec::new();
    // Sum of the heights that the print adds to the cells.
    let (mut over, mut deepest) = (0., 0_f64);
    let [w, h] = now.seen.side;
    for i in 0..(w - 2) * (h - 2) {
        let cell = add(
            now.seen.corner,
            (i % (w - 2)) as i128 + 1,
            (i / (w - 2)) as i128 + 1,
        );
        let corner = Location::at_cell(cell[0], cell[1]).relative_to(n.centre);
        let gap = |from: f64| (-from - CELL).max(from).max(0.);
        let near = gap(corner[0]).hypot(gap(corner[2])) < reach + way + Underside::AROUND;
        let (mut a, mut b) = ([0.; N * N], [0.; N * N]);
        seen.texels(cell, &mut a);
        now.seen.texels(cell, &mut b);
        if !near
            && a.iter()
                .zip(&b)
                .all(|(a, b)| (a - b).abs() < 0.5 * STEP as f32)
        {
            continue;
        }
        let ground = sheet.map.full(cell);
        let below = store.below(cell, &ground);
        let [none, far] = [[0.; N * N], [f32::INFINITY; N * N]];
        let mut d = Draft {
            cell,
            ground,
            old: [Texel::default(); N * N],
            height: none,
            mark: none,
            outside: far,
        };
        for t in 0..N * N {
            let (mut top, mut worked) = (0., 0.);
            if let Some((texels, [height, mark])) = below {
                (d.old[t], top, worked) = (
                    texels[t],
                    texels[t].height() * height,
                    texels[t].mark() * mark,
                );
            }
            let top = f64::from(a[t] + top);
            let [x, z] = [t % N, t / N].map(|v| (v as f64 + 0.5) * TEXEL);
            let (mut low, mut outside) = (top, f64::INFINITY);
            for [away, under] in on.over(corner[0] + x, corner[2] + z, r.plastic) {
                deepest = deepest.max(top - under);
                outside = outside.min(away - (top - under).max(0.) * flank);
                low = low.min(under + away.max(0.) * r.wall);
            }
            if low < top - 0.5 * STEP {
                worked = worked.max(mark);
            }
            d.outside[t] = outside as f32;
            d.height[t] = low as f32 - b[t];
            d.mark[t] = worked;
            over += f64::from(d.height[t]);
        }
        drafts.push(d);
    }
    // Snow gives way inside itself, and soil has to go somewhere.
    let most = (r.rim * deepest - was.rim).max(0.);
    let wide = (LIP + 0.25 * deepest.min(0.2)) as f32;
    let ridge = |outside: f32| {
        let part = if (0. ..wide).contains(&outside) {
            (outside / wide).sqrt()
        } else {
            0.
        };
        (std::f32::consts::PI * part).sin().powi(2)
    };
    let ring: f64 = drafts
        .iter()
        .flat_map(|d| d.outside)
        .map(|v| f64::from(ridge(v)))
        .sum();
    let more = if ring > 0. {
        (-over / ring).clamp(0., most)
    } else {
        0.
    };
    now.rim += more;
    for d in drafts {
        let texel =
            |t: usize| Texel::new(d.height[t] + more as f32 * ridge(d.outside[t]), d.mark[t]);
        if (0..N * N).all(|t| texel(t) == d.old[t]) {
            continue;
        }
        store.press(d.cell, &d.ground, sheet.time, sheet.next, |print| {
            print.texels = std::array::from_fn(texel);
            print.shape = true;
            true
        });
    }
    now
}

/// Width of a rim beside a shallow print, metres.
const LIP: f64 = 0.03;
