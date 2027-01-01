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
    Note, Response, Sheet, TEXEL,
    held::Host,
    horizontal,
    store::{IMPRINT_TEXELS, Store, Texel},
};
use crate::{
    CELL, Location,
    atlas::{Atlas, Key, add, tile},
    ground::GroundCell,
    site::smooth,
};
use oxel_systems::ground::Underside;
use std::collections::{BTreeMap, BTreeSet};

const N: usize = IMPRINT_TEXELS;
/// Whole cells around a shape in which the ground stays where it was although the cells
/// go down. A load spreads over the four around each of its points, and a cell shows as
/// far as the middle of the next. In the last one the prints fade into the cells.
const BESIDE: i128 = 3;
/// Changes of the ground or of the shape that are drawn, metres.
const STEP: f64 = 1e-3;
/// Half of what a texel sees of an edge, metres. A quarter more than its width: with less
/// an edge that runs almost along the grid still waves by a millimetre.
const SEES: f64 = 0.625 * TEXEL;

#[derive(serde::Serialize, serde::Deserialize)]
struct Heights(#[serde(with = "oxel_hydro::flow::snapshot::array")] [f32; N * N]);

/// How high the cells of 0.14 m stood when prints were last drawn on them, metres, for all
/// that lie around a shape on the ground.
///
/// A print is what a shape leaves beyond the ground that a picture shows. A
/// picture has finer cells only near its middle, and reads them between their
/// middles. So a print is measured from the cells that every picture has, and
/// each shows those where one lies, see [`Atlas::shaped`]. Heel and toes of two boots
/// share many of them, and each cell has gone down only once for all of them.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Levels {
    heights: BTreeMap<Key, f64>,
    /// What the steps of a texel left out as prints followed the cells, metres.
    rest: BTreeMap<Key, Heights>,
}
impl Levels {
    pub fn clear(&mut self) {
        self.keep(|_| false);
    }
    /// Forget all cells but these.
    pub fn keep(&mut self, stays: impl Fn(Key) -> bool) {
        self.heights.retain(|&cell, _| stays(cell));
        self.rest.retain(|&cell, _| stays(cell));
    }
}
/// Where things are, by tile. With many of them each place asks only those near it.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Places {
    tiles: BTreeMap<Key, Vec<usize>>,
    /// How many of them were asked.
    #[cfg(test)]
    #[serde(skip)]
    pub asked: std::sync::atomic::AtomicUsize,
}
impl Places {
    /// Forget them. Tiles that nothing was in since the last time go, the others keep
    /// their memory.
    pub fn clear(&mut self) {
        self.tiles.retain(|_, all| !all.is_empty());
        self.tiles.values_mut().for_each(Vec::clear);
    }
    /// Something has one of these cells or all between two.
    pub fn add(&mut self, [low, high]: [Key; 2], thing: usize) {
        let [low, high] = [tile(low), tile(high)];
        for z in low[1]..=high[1] {
            for x in low[0]..=high[0] {
                self.tiles.entry([x, z]).or_default().push(thing);
            }
        }
    }
    /// What may be in a tile.
    pub fn within(&self, tile: Key) -> impl Iterator<Item = usize> {
        let all = self.tiles.get(&tile).map_or(&[][..], |all| all);
        #[cfg(test)]
        self.asked
            .fetch_add(all.len(), std::sync::atomic::Ordering::Relaxed);
        all.iter().copied()
    }
    /// What may have a cell.
    pub fn at(&self, cell: Key) -> impl Iterator<Item = usize> {
        self.within(tile(cell))
    }
    /// What may have its one cell so many metres around a place.
    pub fn around(&self, centre: Location, reach: f64) -> impl Iterator<Item = usize> {
        let [low, high] = [-reach, reach].map(|r| tile(centre.translated([r, 0., r]).cell));
        (low[1]..=high[1])
            .flat_map(move |z| (low[0]..=high[0]).map(move |x| [x, z]))
            .flat_map(|tile| self.within(tile))
    }
}

/// The cells that something can move, and one more on each side.
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Area {
    corner: Key,
    side: [i128; 2],
}
impl Area {
    pub fn around(centre: Location, reach: f64) -> Self {
        let ends = [-1., 1.].map(|s| centre.translated([s * reach, 0., s * reach]).cell);
        let corner = ends[0].map(|c| c - BESIDE - 1);
        Self {
            corner,
            side: [0, 1].map(|k| ends[1][k] + BESIDE + 2 - corner[k]),
        }
    }
    /// Its first and its last cell.
    pub fn ends(&self) -> [Key; 2] {
        [
            self.corner,
            [0, 1].map(|k| self.corner[k] + self.side[k] - 1),
        ]
    }
    pub fn has(&self, cell: Key) -> bool {
        (0..2).all(|k| (0..self.side[k]).contains(&(cell[k] - self.corner[k])))
    }
    fn is_rim(&self, cell: Key) -> bool {
        (0..2).any(|k| [0, self.side[k] - 1].contains(&(cell[k] - self.corner[k])))
    }
    fn cells(self) -> impl Iterator<Item = Key> {
        let ([x, z], [w, h]) = (self.corner, self.side);
        (0..w * h).map(move |i| [x + i % w, z + i / w])
    }
    /// Remember how high its cells stand, unless that is known.
    pub fn look(&self, map: &Atlas, levels: &mut Levels) {
        for cell in self.cells() {
            let level = levels.heights.entry(cell);
            level.or_insert_with(|| height(map, cell));
        }
    }
}
fn height(map: &Atlas, cell: Key) -> f64 {
    map.read(cell, |c| c.env.water.bed)
}
/// What a cell and those beside it show at the middles of its texels.
fn texels(cell: Key, at: impl Fn(Key) -> f64) -> [f32; N * N] {
    let near: [[f32; 3]; 3] = std::array::from_fn(|z| {
        std::array::from_fn(|x| at(add(cell, x as i128 - 1, z as i128 - 1)) as f32)
    });
    std::array::from_fn(|i| {
        let split = |k: usize| {
            let from_middle = (k as f32 + 0.5) / N as f32 + 0.5;
            (from_middle as usize, from_middle.fract())
        };
        let ((x, u), (z, v)) = (split(i % N), split(i / N));
        let row = |z: usize| near[z][x] * (1. - u) + near[z][x + 1] * u;
        row(z) * (1. - v) + row(z + 1) * v
    })
}

/// A shape on the ground, from one tick to the next.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Pressed {
    wheel: Option<usize>,
    pub shape: Underside,
    centre: Location,
    forward: [f64; 2],
    normal: [f64; 3],
    /// How high the ground stood at each texel around it before the shape came near, with
    /// the prints that were there and the rim since, metres above `base`. Beside the hole
    /// it still does.
    before: BTreeMap<Key, Heights>,
    base: f64,
    /// Height of the rim that was raised so far, metres.
    rim: f64,
    /// The cells around it, how high the outermost of them stood when it came to these, and
    /// how far most of them have gone since, as its prints know.
    pub area: Area,
    outer: Vec<f64>,
    gone: f64,
}
impl Pressed {
    /// A shape that has just come down.
    pub fn new(n: &Note, shape: &Underside) -> Self {
        Self {
            wheel: n.contact.wheel,
            shape: shape.clone(),
            centre: n.centre,
            forward: horizontal(n.contact.forward),
            normal: n.contact.normal,
            before: BTreeMap::new(),
            base: n.centre.local[1],
            rim: 0.,
            area: Area::around(n.centre, shape.reach()),
            outer: Vec::new(),
            gone: 0.,
        }
    }
    /// How far the ground around has gone, metres, since this last said so. No load reaches
    /// the outermost cells, but where something else stands on some, most of them tell.
    fn goes(&mut self, map: &Atlas, area: Area, room: &mut Vec<f64>) -> f64 {
        let outer = area.cells().filter(|&c| area.is_rim(c));
        let outer = outer.map(|c| height(map, c));
        if self.area != area || self.outer.is_empty() {
            self.outer.clear();
            self.outer.extend(outer);
            (self.area, self.gone) = (area, 0.);
            return 0.;
        }
        room.clear();
        room.extend(outer.zip(&self.outer).map(|(now, was)| now - was));
        let middle = room.len() / 2;
        let most = *room.select_nth_unstable_by(middle, f64::total_cmp).1;
        if (most - self.gone).abs() < 0.5 * STEP {
            return 0.;
        }
        most - std::mem::replace(&mut self.gone, most)
    }
    /// It meets the ground with another side now.
    pub fn fall_on(&mut self, n: &Note) {
        let height = self.centre.local[1];
        self.centre = n.centre;
        self.centre.local[1] = height;
    }
    /// The cell of the contact point.
    pub fn cell(&self) -> Key {
        self.centre.cell
    }
    /// As far as this something may have gone in a tick, metres.
    pub const LEAP: f64 = 0.3;
    /// How far away something like this one touches the ground now, metres. None
    /// when it cannot be this one.
    pub fn way_to(&self, n: &Note) -> Option<f64> {
        let [x, y, z] = self.centre.relative_to(n.centre);
        let way = x.hypot(z);
        (self.wheel == n.contact.wheel && way < Self::LEAP && y.abs() < 0.5).then_some(way)
    }
}

/// A shape in a tick, before its print is drawn.
pub(super) struct Press {
    /// Which note tells of it, and where it touches the ground.
    pub note: usize,
    pub centre: Location,
    pub was: Pressed,
    /// Whether there is anything new to draw.
    pub due: bool,
    pub response: Response,
    pub area: Area,
    /// How far the ground around has gone since the last time, metres.
    pub far: f64,
}
impl Press {
    /// Share of the ground at a place that stays although the cells there go down.
    fn holds(&self, [x, z]: [f64; 2]) -> f64 {
        if self.response.plastic <= 0. {
            return 0.;
        }
        let end = self.was.shape.reach() + BESIDE as f64 * CELL;
        1. - smooth(end - CELL, end, x.hypot(z))
    }
}

/// The shapes whose area has a cell.
fn near<'a>(all: &'a [Press], places: &'a Places, cell: Key) -> impl Iterator<Item = &'a Press> {
    let near = places.at(cell).map(|k| &all[k]);
    near.filter(move |p| p.area.has(cell))
}

/// Follow the cells that went up or down since prints were last drawn on them. Around a
/// shape that is its own work or that of the one beside it, and the ground there stands as
/// it did. What all of the ground does, as snow falls or settles, it does there too.
/// `places` has the area of each shape.
pub(super) fn settle(
    store: &mut Store,
    sheet: &Sheet<'_>,
    levels: &mut Levels,
    all: &mut [Press],
    places: &Places,
    room: &mut Vec<f64>,
) {
    /// How far a cell went up, and what of it prints make good.
    #[derive(Clone, Copy, Default)]
    struct Change {
        up: f64,
        held: f64,
    }
    let mut moved: BTreeMap<Key, Change> = BTreeMap::new();
    for p in &mut *all {
        p.far = p.was.goes(sheet.map, p.area, room);
        if p.far != 0. {
            p.due = true;
            moved.extend(p.area.cells().map(|c| (c, Change::default())));
        }
    }
    for i in 0..all.len() {
        for cell in all[i].area.cells() {
            let now = height(sheet.map, cell);
            let level = levels.heights.entry(cell).or_insert(now);
            let up = now - *level;
            if up.abs() >= 0.5 * STEP {
                *level = now;
                moved.entry(cell).or_default().up = up;
                for k in places.at(cell) {
                    all[k].due |= all[k].area.has(cell);
                }
            }
        }
    }
    for (&cell, change) in &mut moved {
        let (sum, n) = near(all, places, cell).fold((0., 0.), |(sum, n), p| (sum + p.far, n + 1.));
        change.held = change.up - sum / n;
    }
    let change = |cell: Key| moved.get(&cell).copied().unwrap_or_default();
    let around = |&[x, z]: &Key| (0..9).map(move |i| [x + i % 3 - 1, z + i / 3 - 1]);
    let cells: BTreeSet<Key> = moved.keys().flat_map(around).collect();
    for cell in cells {
        let (up, held) = (
            texels(cell, |c| change(c).up),
            texels(cell, |c| change(c).held),
        );
        // How far prints go up there against the cells.
        let mut lift = [0_f32; N * N];
        for p in near(all, places, cell).filter(|_| held != [0.; N * N]) {
            let [x, _, z] = Location::at_cell(cell[0], cell[1]).relative_to(p.centre);
            for (t, lift) in lift.iter_mut().enumerate() {
                let at = [t % N, t / N].map(|v| (v as f64 + 0.5) * TEXEL);
                let share = p.holds([x + at[0], z + at[1]]) as f32;
                // The one that holds most of it.
                if (share * held[t]).abs() > lift.abs() {
                    *lift = -share * held[t];
                }
            }
        }
        for k in places.at(cell) {
            if let Some(Heights(before)) = all[k].was.before.get_mut(&cell) {
                (0..N * N).for_each(|t| before[t] += up[t] + lift[t]);
            }
        }
        if lift == [0.; N * N] {
            continue;
        }
        let ground = sheet.map.full(cell);
        let (old, [height, mark]) = store
            .below(cell, &ground)
            .map_or(([Texel::default(); N * N], [1.; 2]), |(t, s)| (*t, s));
        let floor = -Host::of(&ground).press_depth(&ground) as f32;
        let Heights(rest) = levels.rest.entry(cell).or_insert(Heights([0.; N * N]));
        let new: [Texel; N * N] = std::array::from_fn(|t| {
            let up = (old[t].height() * height + lift[t] + rest[t]).max(floor);
            let new = Texel::new(up, old[t].mark() * mark);
            // More than half a step is beyond what a texel can hold.
            rest[t] = (up - new.height()).clamp(-0.5 * Texel::STEP, 0.5 * Texel::STEP);
            new
        });
        if new != old {
            store.press(cell, &ground, sheet.time, sheet.next, |print| {
                (print.texels, print.shape) = (new, true);
                true
            });
        }
    }
}

/// How the lower side of a shape moved over the ground in a tick.
struct Way<'a> {
    /// Previous contact point relative to the current one, metres.
    back: [f64; 3],
    now: &'a Pressed,
    /// Places in between that are drawn as well, so that a sole that slips
    /// leaves no comb.
    parts: usize,
}
impl Way<'_> {
    /// Distance beside the shape and height of its lower side above the level of
    /// `now`, for each place on the way.
    fn over(&self, x: f64, z: f64, plastic: f64) -> impl Iterator<Item = [f64; 2]> + '_ {
        let back = self.back;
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
    deepest: f64,
    first: Option<Box<[f32; N * N]>>,
}

/// Draw the print of a shape that has moved, on cells that [`settle`] has followed.
pub(super) fn draw(
    store: &mut Store,
    sheet: &Sheet<'_>,
    levels: &Levels,
    n: &Note,
    press: Press,
) -> Pressed {
    let Press {
        was,
        due,
        response: r,
        area,
        ..
    } = press;
    let reach = was.shape.reach();
    let moved = was.centre.relative_to(n.centre);
    let way = moved[0].hypot(moved[2]);
    let forward = horizontal(n.contact.forward);
    let turned = (forward[0] - was.forward[0]).hypot(forward[1] - was.forward[1]) * reach;
    if !due && way.max(moved[1].abs()).max(turned) < STEP {
        return was;
    }
    let mut now = Pressed {
        centre: n.centre,
        forward,
        normal: n.contact.normal,
        ..was
    };
    if r.plastic <= 0. {
        return now;
    }
    let mut before = std::mem::take(&mut now.before);
    before.retain(|&cell, _| area.has(cell));
    let on = Way {
        back: moved,
        now: &now,
        parts: ((way / TEXEL).ceil() as usize).clamp(1, 12),
    };
    let (mark, flank) = (0.3 + 0.4 * r.plastic.min(1.), 1. / r.wall);
    let lift = now.base - n.centre.local[1];

    let mut drafts = Vec::new();
    // Sum of the heights that the print adds to the cells.
    let (mut over, mut deepest, mut rim) = (0., 0_f64, now.rim);
    for cell in area.cells().filter(|&c| !area.is_rim(c)) {
        let corner = Location::at_cell(cell[0], cell[1]).relative_to(n.centre);
        let gap = |from: f64| (-from - CELL).max(from).max(0.);
        if gap(corner[0]).hypot(gap(corner[2])) >= reach + way + Underside::AROUND {
            continue;
        }
        drafts.push(Draft {
            cell,
            ground: sheet.map.full(cell),
            old: [Texel::default(); N * N],
            height: [0.; N * N],
            mark: [0.; N * N],
            outside: [f32::INFINITY; N * N],
            deepest: 0.,
            first: None,
        });
    }
    // All cells see the same shape and the surface before it came down.
    // Only the rim needs the sum over the whole print, in cell order.
    crate::workers::each(&mut drafts, 4, |_, d| {
        let cell = d.cell;
        let corner = Location::at_cell(cell[0], cell[1]).relative_to(n.centre);
        let shown = texels(cell, |c| levels.heights[&c] - n.centre.local[1]);
        let below = store.below(cell, &d.ground);
        let known = before.get(&cell);
        let depth = Host::of(&d.ground).press_depth(&d.ground);
        if known.is_none() {
            d.first = Some(Box::new([0.; N * N]));
        }
        for t in 0..N * N {
            let (mut top, mut worked) = (0., 0.);
            if let Some((texels, [height, mark])) = below {
                (d.old[t], top, worked) = (
                    texels[t],
                    texels[t].height() * height,
                    texels[t].mark() * mark,
                );
            }
            // The rigid contact can overlap the solver surface. Only the
            // mobile layer can take a print, even if that contact is lower.
            let floor = f64::from(shown[t]) - depth;
            let top = f64::from(shown[t] + top).max(floor);
            let was = match known {
                Some(Heights(row)) => row[t],
                None => {
                    let value = (top - lift) as f32;
                    d.first.as_mut().expect("a new cell")[t] = value;
                    value
                }
            };
            let level = f64::from(was) + lift;
            let [x, z] = [t % N, t / N].map(|v| (v as f64 + 0.5) * TEXEL);
            let (mut low, mut outside) = (top, f64::INFINITY);
            for [away, under] in on.over(corner[0] + x, corner[2] + z, r.plastic) {
                let under = under.max(floor);
                d.deepest = d.deepest.max(top - under);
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
            d.height[t] = low as f32 - shown[t];
            d.mark[t] = worked;
        }
    });
    for d in &mut drafts {
        if let Some(first) = d.first.take() {
            before.insert(d.cell, Heights(*first));
        }
        deepest = deepest.max(d.deepest);
        for h in d.height {
            over += f64::from(h);
        }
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
    let mut ring = 0.;
    if most > 0. && over < 0. {
        for d in &mut drafts {
            for v in &mut d.outside {
                *v = ridge(*v);
                ring += f64::from(*v);
            }
        }
    }
    let more = if ring > 0. {
        (-over / ring).clamp(0., most)
    } else {
        0.
    };
    rim += more;
    for mut d in drafts {
        if more > 0. {
            let Heights(before) = before
                .get_mut(&d.cell)
                .expect("the cell was under the shape");
            for ((base, high), share) in before.iter_mut().zip(&mut d.height).zip(d.outside) {
                let raised = more as f32 * share;
                *base += raised;
                *high += raised;
            }
        }
        let texel = |t: usize| Texel::new(d.height[t], d.mark[t]);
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
