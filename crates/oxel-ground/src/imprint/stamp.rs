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
//!
//! A wall is mostly thinner than a texel. So each texel gets the mean of what the
//! outline leaves of it, and an edge that turns shows no steps.
use super::{
    Note, Response, Sheet, TEXEL, horizontal,
    store::{IMPRINT_TEXELS, Store, Texel},
};
use crate::{
    CELL, Location,
    atlas::{Atlas, Key, add},
    ground::GroundCell,
};
use oxel_systems::ground::Underside;
use std::collections::BTreeMap;

const N: usize = IMPRINT_TEXELS;
/// A load spreads over the four cells around each of its points, and a cell
/// shows as far as the middle of the next.
const BESIDE: i128 = 2;
/// Changes of the ground or of the shape that are drawn, metres.
const STEP: f64 = 1e-3;
/// Half of what a texel sees of an edge, metres. A quarter more than its width: with less
/// an edge that runs almost along the grid still waves by a millimetre.
const SEES: f64 = 0.625 * TEXEL;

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
    /// How high the ground stood at each texel around it before the shape came near, with
    /// the prints that were there and the rim since, metres above `base`. Beside the hole
    /// it still does.
    before: BTreeMap<Key, [f32; N * N]>,
    base: f64,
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
            before: BTreeMap::new(),
            base: seen.level,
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
    /// The contact point before.
    from: Location,
    now: &'a Pressed,
    /// Places in between that are drawn as well, so that a sole that slips
    /// leaves no comb.
    parts: usize,
}
impl Way<'_> {
    /// Distance beside the shape and height of its lower side above the level of
    /// `now`, for each place on the way.
    fn over(&self, x: f64, z: f64, plastic: f64) -> impl Iterator<Item = [f64; 2]> + '_ {
        let back = self.from.relative_to(self.now.centre);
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

/// How high the ground stands on average over what a texel sees of it, metres above the
/// floor of a hole. The texel lies `away` metres beside the outline, and the wall rises
/// from there to the ground, which is `deep` metres above the floor. No limit where the
/// texel sees nothing of the hole.
fn stands(away: f64, wall: f64, deep: f64) -> f64 {
    let top = deep / wall;
    if away <= -SEES {
        return 0.;
    }
    if away >= top + SEES {
        return f64::INFINITY;
    }
    let sum = |to: f64| {
        if to <= 0. {
            0.
        } else if to < top {
            0.5 * wall * to * to
        } else {
            deep * (to - 0.5 * top)
        }
    };
    (sum(away + SEES) - sum(away - SEES)) / (2. * SEES)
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
    let seen = was.seen.within(&field);
    let moved = was.centre.relative_to(n.centre);
    let way = moved[0].hypot(moved[2]);
    let forward = horizontal(n.contact.forward);
    let turned = (forward[0] - was.forward[0]).hypot(forward[1] - was.forward[1]) * reach;
    let settled = seen
        .heights
        .iter()
        .zip(&field.heights)
        .fold(0_f32, |m, (a, b)| m.max((a - b).abs()));
    if !fresh && way.max(moved[1].abs()).max(turned) < STEP && f64::from(settled) < STEP {
        return was;
    }
    let from = was.centre;
    let mut now = Pressed {
        centre: n.centre,
        forward,
        normal: n.contact.normal,
        seen: field,
        ..was
    };
    if r.plastic <= 0. {
        return now;
    }
    let mut before = std::mem::take(&mut now.before);
    before.retain(|&cell, _| now.seen.get(cell).is_some());
    let on = Way {
        from,
        now: &now,
        parts: ((way / TEXEL).ceil() as usize).clamp(1, 12),
    };
    let (mark, flank) = (0.3 + 0.4 * r.plastic.min(1.), 1. / r.wall);
    let lift = now.base - now.seen.level;

    let mut drafts: Vec<Draft> = Vec::new();
    // Sum of the heights that the print adds to the cells.
    let (mut over, mut deepest, mut rim) = (0., 0_f64, now.rim);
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
        let [mut a, mut b] = [[0.; N * N]; 2];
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
        let known = before.contains_key(&cell);
        let before = before.entry(cell).or_insert([0.; N * N]);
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
            if !known {
                before[t] = (top - lift) as f32;
            }
            let level = f64::from(before[t]) + lift;
            let [x, z] = [t % N, t / N].map(|v| (v as f64 + 0.5) * TEXEL);
            let (mut low, mut outside) = (top, f64::INFINITY);
            for [away, under] in on.over(corner[0] + x, corner[2] + z, r.plastic) {
                deepest = deepest.max(top - under);
                outside = outside.min(away - (top - under).max(0.) * flank);
                let deep = (level - under).max(0.);
                low = low.min(under + stands(away, r.wall, deep));
                // What it touched is marked, and of a texel on the edge that share.
                if top > under - 0.5 * STEP {
                    let share = 0.5 - 0.5 * (away - deep * flank) / SEES;
                    let firmly = (0.5 * deep / STEP).min(1.);
                    worked = worked.max((mark * firmly * share.clamp(0., 1.)) as f32);
                }
            }
            d.outside[t] = outside as f32;
            d.height[t] = low as f32 - b[t];
            d.mark[t] = worked;
            over += f64::from(d.height[t]);
        }
        drafts.push(d);
    }
    // Snow gives way inside itself, and soil has to go somewhere.
    let most = (r.rim * deepest - rim).max(0.);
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
    rim += more;
    for d in drafts {
        let raised = |t: usize| more as f32 * ridge(d.outside[t]);
        let texel = |t: usize| Texel::new(d.height[t] + raised(t), d.mark[t]);
        if let Some(before) = before.get_mut(&d.cell).filter(|_| more > 0.) {
            (0..N * N).for_each(|t| before[t] += raised(t));
        }
        if (0..N * N).all(|t| texel(t) == d.old[t]) {
            continue;
        }
        store.press(d.cell, &d.ground, sheet.time, sheet.next, |print| {
            print.texels = std::array::from_fn(texel);
            print.shape = true;
            true
        });
    }
    (now.rim, now.before) = (rim, before);
    now
}

/// Width of a rim beside a shallow print, metres.
const LIP: f64 = 0.03;
