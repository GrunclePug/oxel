//! Horizontal pressure on the excluded body. The mechanical contact solve
//! needs a prediction before braking and support. The hydraulic update owns
//! the final impulse. Differences are reconciled about a common world point.
mod fleet;
use crate::{
    CELL, Location,
    atlas::{Atlas, Key, KeyMap, Patch, SIDE, add, distance, tile},
};
pub(crate) use fleet::{Fleet, check_contact};
use oxel_systems::{ground::Reaction, math::cross};

/// What the bodies of a system of its own displace in one cell, in m over the
/// whole cell, and the level in m of the water that they displace.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Afloat {
    pub cell: Key,
    pub depth: f64,
    pub level: f64,
}

/// The water under bodies that take their turn after the pickup. The pickup
/// starts every pass of its own with a clean slate, and these stay on it.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Floats {
    /// In the order of their cells.
    cells: Vec<Afloat>,
    /// A face keeps asking for both columns during contact and the
    /// hydraulic substeps. The sorted cells alone survive a checkpoint.
    #[serde(skip)]
    slots: KeyMap<usize>,
    /// What the water did to each since they last asked, N s: on its faces towards
    /// -X, -Z, +X and +Z. A face between two of them counts for the first.
    felt: Vec<[f64; 4]>,
    /// The same for those that have moved on before anybody asked.
    left: crate::Waves,
}
impl Floats {
    pub fn new(cells: Vec<Afloat>, mut before: Self) -> (Self, Vec<Afloat>) {
        let left = before.take();
        let mut slots = before.slots;
        slots.clear();
        slots.extend(cells.iter().enumerate().map(|(i, f)| (f.cell, i)));
        (
            Self {
                felt: Vec::new(),
                cells,
                slots,
                left,
            },
            before.cells,
        )
    }
    pub fn cells(&self) -> &[Afloat] {
        &self.cells
    }
    /// Nothing displaces so much in a cell any more.
    pub fn less(&mut self, cell: Key, depth: f64) {
        if let Some(i) = self.find(cell) {
            self.cells[i].depth = rest(self.cells[i].depth, depth);
        }
    }
    /// Retain displacement for buoyancy and any impulse already owed.
    /// Pressure scratch is needed again only when the water runs.
    pub fn stop(&mut self) {
        self.left = self.take();
        self.felt = Vec::new();
    }
    fn find(&self, cell: Key) -> Option<usize> {
        if self.slots.is_empty() {
            self.cells.binary_search_by_key(&cell, |f| f.cell).ok()
        } else {
            self.slots.get(&cell).copied()
        }
    }
    pub fn at(&self, cell: Key) -> Option<Afloat> {
        self.find(cell).map(|i| self.cells[i])
    }
    /// How much of what others hold back in a cell is left, m.
    pub fn others(&self, cell: Key, all: f64) -> f64 {
        rest(all, self.at(cell).map_or(0., |f| f.depth))
    }
    fn depths(&self, at: [Option<usize>; 2]) -> [f64; 2] {
        at.map(|i| i.map_or(0., |i| self.cells[i].depth))
    }
    /// Book their share of the impulses in N s on one face, and return it.
    pub fn feel(
        &mut self,
        cells: [Key; 2],
        all: [f64; 2],
        axis: usize,
        pushes: impl IntoIterator<Item = f64>,
    ) -> f64 {
        if self.cells.is_empty() {
            return 0.;
        }
        let at = cells.map(|c| self.find(c));
        let share = part(self.depths(at), all);
        if share == 0. {
            return 0.;
        }
        if self.felt.is_empty() {
            self.felt.resize(self.cells.len(), [0.; 4]);
        }
        let total = match at {
            [Some(front), _] => &mut self.felt[front][2 + axis],
            [_, Some(back)] => &mut self.felt[back][axis],
            _ => return 0.,
        };
        for push in pushes {
            *total += push * share;
        }
        share
    }
    /// All that they felt since the last time.
    pub fn take(&mut self) -> crate::Waves {
        let mut all = std::mem::take(&mut self.left);
        for (Afloat { cell, .. }, felt) in self.cells.iter().zip(&mut self.felt) {
            for (k, push) in std::mem::take(felt)
                .into_iter()
                .enumerate()
                .filter(|(_, push)| *push != 0.)
            {
                let mut front = *cell;
                if k < 2 {
                    front[k] -= 1;
                }
                all.push(((front, k % 2), push));
            }
        }
        all
    }
}
/// Share of the pressure on a face that belongs to bodies that hold back `own` of `all` in
/// the two cells beside it.
fn part(own: [f64; 2], all: [f64; 2]) -> f64 {
    if own == [0.; 2] {
        return 0.;
    }
    let others = [0, 1].map(|k| rest(all[k], own[k]));
    let step = (own[0] - own[1]).abs();
    let rest = (others[0] - others[1]).abs();
    if step + rest > 0. {
        step / (step + rest)
    } else if others[0] > 0. {
        0.
    } else {
        1.
    }
}
/// The places in the water of bodies that are still to come. In a saved world the water stays
/// out of the place of a wall, and no body is there yet that holds it back.
#[derive(Clone, Default)]
pub(crate) struct Kept {
    kept: KeyMap<Afloat>,
    /// Those whose body has come since the last [`Land::float`](crate::Land::float).
    found: Vec<Afloat>,
    /// Tiles with a vehicle near, which says by itself what it holds back.
    near: Vec<Key>,
    /// How much of a cell was left free for one that the world has put away, m.
    away: KeyMap<f64>,
}
impl Kept {
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }
    /// The place of a body that is still to come.
    pub fn keep(&mut self, place: Afloat) {
        self.kept.insert(place.cell, place);
    }
    /// The place of one that goes and will come back, beside those of others.
    pub fn add(&mut self, place: Afloat) {
        let all = self
            .kept
            .get(&place.cell)
            .map_or(place, |f| both(*f, place));
        self.keep(all);
        *self.away.entry(place.cell).or_default() += place.depth;
    }
    /// How much of a cell is kept, m.
    pub fn at(&self, cell: Key) -> f64 {
        self.kept.get(&cell).map_or(0., |f| f.depth)
    }
    /// What floats in a cell, and what is kept there. No vehicle holds that back.
    pub fn with(&self, floats: &Floats, cell: Key) -> Option<Afloat> {
        match (floats.at(cell), self.kept.get(&cell)) {
            (Some(a), Some(b)) => Some(both(a, *b)),
            (one, other) => one.or(other.copied()),
        }
    }
    /// The same in some tiles alone.
    pub fn within(&self, holds: impl Fn(Key) -> bool) -> Self {
        let some = self.kept.iter().filter(|(cell, _)| holds(tile(**cell)));
        Self {
            kept: some.map(|(cell, f)| (*cell, *f)).collect(),
            ..Self::default()
        }
    }
    /// Something floats in a tile for the first time since that came into memory. What is
    /// displaced there besides, `floats` not counted, is from before the world was saved.
    pub fn settle(
        &mut self,
        t: &mut Patch,
        floats: &[Afloat],
        mut vehicles: impl Iterator<Item = Key>,
    ) {
        if std::mem::replace(&mut t.contacted, true) {
            return;
        }
        for i in 0..t.data.len() {
            let (e, cell) = (&t.data[i].env, t.point(i).cell);
            if e.displacement == 0. {
                continue;
            }
            let own = floats.binary_search_by_key(&cell, |f| f.cell);
            let depth = rest(e.displacement, own.map_or(0., |i| floats[i].depth));
            if depth > 0. {
                let level = e.displacement_level_m.unwrap_or_else(|| e.head());
                self.keep(Afloat { cell, depth, level });
            }
        }
        // No vehicle holds back water further from its middle.
        if vehicles.any(|at| distance(at, t.key) <= 2) {
            self.near.push(t.key);
        }
    }
    /// A body has come that displaces so much of a cell, m. The answer is what was kept of
    /// that, which is now its own.
    pub fn claim(&mut self, cell: Key, depth: f64) -> Option<Afloat> {
        let kept = self.kept.get_mut(&cell).filter(|_| depth > 0.)?;
        let claimed = Afloat {
            depth: depth.min(kept.depth),
            ..*kept
        };
        let left = rest(kept.depth, claimed.depth);
        kept.depth = left;
        if left == 0. {
            self.kept.remove(&cell);
        }
        // Nobody can tell whose place it was. It counts as that of a body which was there all
        // along, or the one that is still away would find water in its own.
        if let Some(away) = self.away.get_mut(&cell) {
            *away = away.min(left);
            if *away == 0. {
                self.away.remove(&cell);
            }
        }
        Some(claimed)
    }
    /// The same for one that floats only from the next [`Land::float`](crate::Land::float) on.
    pub fn find(&mut self, cell: Key, depth: f64) -> f64 {
        let claimed = self.claim(cell, depth);
        self.found.extend(claimed);
        claimed.map_or(0., |f| f.depth)
    }
    /// Count those found as if they had floated all along. `floats` lie in the order of their
    /// cells.
    pub fn join(&mut self, floats: &mut Vec<Afloat>) {
        if self.found.is_empty() {
            return;
        }
        floats.append(&mut self.found);
        floats.sort_by_key(|f| f.cell);
        floats.dedup_by(|b, a| {
            let same = a.cell == b.cell;
            if same {
                *a = both(*a, *b);
            }
            same
        });
    }
    /// All bodies that are near a vehicle have come. What is left there was the vehicle, but
    /// for the places of those that the world has put away: no water filled them, so they stay
    /// free until their bodies come back.
    pub fn leave_vehicles(&mut self) {
        let near = std::mem::take(&mut self.near);
        if near.is_empty() {
            return;
        }
        let away = &self.away;
        self.kept.retain(|cell, f| {
            if near.contains(&tile(*cell)) {
                f.depth = away.get(cell).map_or(0., |depth| depth.min(f.depth));
            }
            f.depth > 0.
        });
    }
}
/// Two that hold back water in one cell.
fn both(a: Afloat, b: Afloat) -> Afloat {
    let depth = a.depth + b.depth;
    Afloat {
        depth,
        level: a.level + (b.level - a.level) * b.depth / depth,
        ..a
    }
}
/// Share of the pressure on a face between two fine cells that belongs to a vehicle.
pub(crate) fn of_vehicles(map: &Atlas, cells: [Key; 2], all: [f64; 2]) -> f64 {
    let bodies = map.floats.depths(cells.map(|c| map.floats.find(c)));
    1. - part([0, 1].map(|k| bodies[k] + map.kept.at(cells[k])), all)
}
/// Who drives through the water, by the number of the first wheel, and where. What a cell
/// holds back belongs to the nearest of them, for no two of them can be in one place.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Holder {
    pub first: usize,
    pub at: Location,
    /// The tick in which it last moved.
    pub tick: u64,
}
pub(crate) fn owner(holders: &[Holder], place: Location) -> usize {
    if let [one] = holders {
        return one.first;
    }
    let far = |h: &Holder| {
        let [x, _, z] = place.relative_to(h.at);
        x * x + z * z
    };
    holders
        .iter()
        .map(|h| (h.first, far(h)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(0, |(first, _)| first)
}
/// What is left of `all` without a part. The sum of both was rounded.
pub(crate) fn rest(all: f64, part: f64) -> f64 {
    let rest = all - part;
    if rest > 1e-12 { rest } else { 0. }
}

#[derive(Default)]
pub(crate) struct Load {
    pub force: [f64; 3],
    pub torque: [f64; 3],
}

impl Load {
    /// `arm` points from the sprung centre to the face at datum elevation.
    /// Keep the first vertical moment even for equal and opposite forces.
    pub fn add(&mut self, axis: usize, length: f64, [p, my]: [f64; 2], arm: [f64; 3]) {
        let scale = 1000. * length;
        let f = p * scale;
        let moment = (my + arm[1] * p) * scale;
        self.force[axis * 2] += f;
        if axis == 0 {
            self.torque[1] += arm[2] * f;
            self.torque[2] -= moment;
        } else {
            self.torque[0] += moment;
            self.torque[1] -= arm[0] * f;
        }
    }
}

/// Only cells actually borrowed by the immersion pass can carry exclusion.
/// These cells and their immediate neighbours use the finest truck spacing.
/// Visit each occupied/occupied face once, including across chart seams.
/// Only what the vehicle with this first wheel holds back counts.
fn footprint(map: &Atlas, fleet: &mut Fleet, centre: Location, first: usize) -> Load {
    let mut load = Load::default();
    // The tiles lie in the order they were loaded in, which an observer has
    // a part in. A sum in that order would let the truck feel the camera.
    fleet.tiles.sort_unstable_by_key(|&k| map.patches[k].key);
    let alone = map.floats.cells.is_empty() && map.kept.is_empty();
    let bodies = |cell: Key| {
        #[cfg(test)]
        tests::ASKED.with(|n| n.set(n.get() + 1));
        map.floats.at(cell).map_or(0., |f| f.depth) + map.kept.at(cell)
    };
    for &k in &fleet.tiles {
        let t = &map.patches[k];
        // What bodies hold back in the cells of this tile. Up to five faces ask for each, and a
        // quay fills whole tiles.
        let mut known = [f64::NAN; SIDE * SIDE];
        let holders = fleet.holders(t.key, &map.holders);
        let shared = holders.iter().any(|h| h.first != first);
        for (i, c) in t.data.iter().enumerate() {
            if c.env.displacement == 0. {
                continue;
            }
            debug_assert_eq!(t.level, 0);
            let p = t.point(i);
            let mut arm = None;
            for (dx, dz, axis) in [(-1, 0, 0), (1, 0, 0), (0, -1, 1), (0, 1, 1)] {
                // Most faces are inside this tile. Only the outer ring
                // needs the map, including a change of pitch at a seam.
                let neighbour = add(p.cell, dx, dz);
                let within = tile(neighbour) == t.key;
                let (spot, other) = if within {
                    let j = t.index(neighbour);
                    (j, &t.data[j].env)
                } else if let Some((j, k)) = map.index(neighbour) {
                    (k, &map.patches[j].data[k].env)
                } else {
                    continue;
                };
                let plus = dx + dz > 0;
                if !plus && other.displacement != 0. {
                    continue;
                }
                // Most faces of a floating hull have nothing to do
                // with the vehicle. Ask who owns the rest only once.
                let own = if alone {
                    1.
                } else {
                    let mut ask = |i: usize, cell: Key| {
                        if known[i].is_nan() {
                            known[i] = bodies(cell);
                        }
                        known[i]
                    };
                    let here = ask(i, p.cell);
                    let there = if within {
                        ask(spot, neighbour)
                    } else {
                        bodies(neighbour)
                    };
                    1. - part([here, there], [c.env.displacement, other.displacement])
                };
                if own == 0. {
                    continue;
                }
                if arm.is_none() && shared && !fleet.owns(holders, p, first) {
                    break;
                }
                let mut r = *arm.get_or_insert_with(|| p.relative_to(centre));
                let (a, b) = if plus {
                    (&c.env, other)
                } else {
                    (other, &c.env)
                };
                let (f, m) = oxel_hydro::column_pressure_moment(a, b);
                if f == 0. && m == 0. {
                    continue;
                }
                let (f, m) = (f * own, m * own);
                r[axis * 2] += if plus { 0.5 * CELL } else { -0.5 * CELL };
                load.add(axis, CELL, [f, m], r);
            }
        }
    }
    load
}

/// Sum of the pressure reactions already paid, about the *initial* local
/// chart origin of this tick. This avoids forming absolute float positions.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Prediction(Reaction);
impl Prediction {
    /// The push of the water on a vehicle for `dt` seconds. That on the pickup, whose
    /// first wheel is 0, is settled with what the water then really did.
    pub fn predict(
        &mut self,
        map: &Atlas,
        fleet: &mut Fleet,
        origin: Location,
        point: [f64; 3],
        first: usize,
        dt: f64,
    ) -> Reaction {
        let load = footprint(map, fleet, origin.translated(point), first);
        let r = Reaction {
            impulse: load.force.map(|f| dt * f),
            moment: load.torque.map(|m| dt * m),
        };
        if first == 0 {
            self.record(point, r);
        }
        r
    }
    fn record(&mut self, point: [f64; 3], r: Reaction) {
        let shift = cross(point, r.impulse);
        for (k, v) in shift.into_iter().enumerate() {
            self.0.impulse[k] += r.impulse[k];
            self.0.moment[k] += r.moment[k] + v;
        }
    }
    pub fn reconcile(&mut self, point: [f64; 3], actual: Reaction) -> Reaction {
        let prior = std::mem::take(&mut self.0);
        let shift = cross(point, prior.impulse);
        Reaction {
            impulse: std::array::from_fn(|i| actual.impulse[i] - prior.impulse[i]),
            moment: std::array::from_fn(|i| actual.moment[i] - (prior.moment[i] - shift[i])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    std::thread_local! {
        /// How often a footprint looked up what bodies hold back in a cell.
        pub(super) static ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Each face of a hull that fills a tile asked for both of its cells.
    #[test]
    fn a_footprint_asks_once_for_each_cell_that_a_hull_fills() {
        let mut map = Atlas::new(crate::site::Site::new(std::sync::Arc::new(
            crate::TestBed::default(),
        )));
        let mut cells = Vec::new();
        for key in [[0, 0], [1, 0], [0, 1], [-1, 0], [0, -1]] {
            let k = map.ensure(key, 0);
            let t = &mut map.patches[k];
            t.contacted = key == [0, 0];
            for i in 0..t.data.len() {
                t.data[i] = Default::default();
                t.data[i].env.water.depth = 1.;
                if !t.contacted {
                    continue;
                }
                let body = Afloat {
                    cell: t.point(i).cell,
                    depth: 0.1,
                    level: 1.,
                };
                t.data[i].env.displacement = body.depth;
                t.data[i].env.displacement_level_m = Some(body.level);
                cells.push(body);
            }
        }
        cells.sort_unstable_by_key(|f| f.cell);
        map.floats = Floats::new(cells, Floats::default()).0;
        let mut fleet = Fleet::default();
        fleet.select(&map, None);
        ASKED.set(0);
        let load = footprint(&map, &mut fleet, Location::ZERO, 0);
        assert_eq!([load.force, load.torque], [[0.; 3]; 2]);
        assert_eq!(ASKED.get(), SIDE * SIDE + 4 * SIDE);
    }

    /// A wall from a saved world and a body that the world has put away share a cell. The
    /// wall comes back first. The other found water in its place then.
    #[test]
    fn who_comes_back_first_leaves_the_place_of_the_other() {
        let cell = [3, 5];
        let at = |depth| Afloat {
            cell,
            depth,
            level: 0.,
        };
        let mut kept = Kept::default();
        kept.keep(at(0.3));
        kept.add(at(0.5));
        assert_eq!(kept.claim(cell, 0.3).map(|f| f.depth), Some(0.3));
        kept.near.push(tile(cell));
        kept.leave_vehicles();
        assert!((kept.at(cell) - 0.5).abs() < 1e-12, "{}", kept.at(cell));
        assert!((kept.find(cell, 0.5) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn floats_alone_need_no_vehicle_pressure_search() {
        let mut map = Atlas::new(crate::site::Site::new(std::sync::Arc::new(
            crate::TestBed::default(),
        )));
        // A floating body ends just before the boundary of a tile.
        let k = map.ensure([-1, 0], 0);
        let n = map.ensure([0, 0], 0);
        let cell = [-1, 1];
        let body = Afloat {
            cell,
            depth: 0.1,
            level: 1.,
        };
        map.floats = Floats::new(vec![body], Floats::default()).0;
        for k in [k, n] {
            let t = &mut map.patches[k];
            t.contacted = true;
            for c in t.data.iter_mut() {
                *c = Default::default();
                c.env.water.depth = 1.;
            }
        }
        let i = map.patches[k].index(cell);
        let a = &mut map.patches[k].data[i].env;
        a.displacement = body.depth;
        a.displacement_level_m = Some(body.level);
        map.holders.extend([0, 4].map(|first| Holder {
            first,
            at: Location::at_cell(10 * first as i128, 0),
            tick: 0,
        }));
        let mut fleet = Fleet::default();
        fleet.select(&map, None);
        let before = footprint(&map, &mut fleet, Location::ZERO, 0);
        assert_eq!([before.force, before.torque], [[0.; 3]; 2]);
        assert_eq!(
            fleet.comparisons.load(std::sync::atomic::Ordering::Relaxed),
            0
        );
        // Nor does a vehicle feel one that is still to come.
        let floats = std::mem::take(&mut map.floats);
        map.kept.keep(body);
        let before = footprint(&map, &mut fleet, Location::ZERO, 0);
        assert_eq!([before.force, before.torque], [[0.; 3]; 2]);
        assert_eq!(of_vehicles(&map, [cell, [0, 1]], [body.depth, 0.]), 0.);
        (map.floats, map.kept) = (floats, Kept::default());
        // At the seam the float owns the negative side, the pickup the
        // positive. Their common face still contributes to both.
        let j = map.patches[n].index([0, 1]);
        let b = &mut map.patches[n].data[j].env;
        b.displacement = 0.25;
        b.displacement_level_m = Some(body.level);
        let after = footprint(&map, &mut fleet, Location::ZERO, 0);
        let [a, b, c] = [
            &map.patches[k].data[i].env,
            &map.patches[n].data[j].env,
            &map.patches[n].data[j + 1].env,
        ];
        let (left, _) = oxel_hydro::column_pressure_moment(a, b);
        let (right, _) = oxel_hydro::column_pressure_moment(b, c);
        let share = b.displacement / (a.displacement + b.displacement);
        assert_ne!(left, 0.);
        assert!((after.force[0] - 1000. * CELL * (left * share + right)).abs() < 1e-12);
    }

    #[test]
    fn stopping_flow_frees_pressure_scratch_and_keeps_the_last_push_once() {
        let body = Afloat {
            cell: [0, 0],
            depth: 0.1,
            level: 0.,
        };
        let (mut floats, _) = Floats::new(vec![body], Floats::default());
        assert_eq!(floats.felt.capacity(), 0);
        let push = |floats: &mut Floats| floats.feel([[0, 0], [1, 0]], [0.1, 0.], 0, [1.5, 0.5]);
        assert_eq!(push(&mut floats), 1.);
        floats.stop();
        assert_eq!(floats.felt.capacity(), 0);
        assert_eq!(floats.cells(), &[body]);
        assert_eq!(floats.take(), vec![(([0, 0], 0), 2.)]);
        assert!(floats.take().is_empty());
        assert_eq!(push(&mut floats), 1.);
    }

    /// Tiles are stored in the order they were last loaded, and an observer
    /// loads tiles too. The truck may not feel that, not even by rounding.
    #[test]
    fn the_sum_does_not_depend_on_the_order_tiles_were_loaded_in() {
        use crate::divide::Scenario;
        use crate::site::Site;
        let keys = [[0, 0], [1, 0], [0, 1], [1, 1], [-1, 0]];
        let load = |order: &[usize]| {
            let mut map = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
            for &k in order {
                let i = map.ensure(keys[k], 0);
                let t = &mut map.patches[i];
                t.contacted = true;
                for (i, c) in t.data.iter_mut().enumerate() {
                    *c = Default::default();
                    c.env.water.depth = 0.3;
                    c.env.displacement = 0.01 * ((7 * k + 3 * i) % 11) as f64;
                }
            }
            let mut fleet = Fleet::default();
            fleet.select(&map, None);
            let l = footprint(&map, &mut fleet, Location::new(0.7, 1.3, 0.9), 0);
            [l.force, l.torque].map(|v| v.map(f64::to_bits))
        };
        let first = load(&[0, 1, 2, 3, 4]);
        for order in [[4, 3, 2, 1, 0], [2, 0, 4, 1, 3], [1, 4, 0, 3, 2]] {
            assert_eq!(load(&order), first, "{order:?}");
        }
    }

    #[test]
    fn moving_reaction_reconciles_once_despite_rebase_and_unloading() {
        let points = [[10.9, 2., -11.], [11.1, 2.1, -10.85]];
        let effects = [
            Reaction {
                impulse: [4., 0., -1.],
                moment: [-1., 0.5, 0.],
            },
            Reaction {
                impulse: [-2., 0., 3.],
                moment: [1., 0., -3.],
            },
        ];
        let initial = Location::at_cell(-(1 << 99), 1 << 88);
        let final_centre = initial.translated([11.6, 2.1, -10.7]);
        let rebased = Location::at_cell(initial.cell[0] + 80, initial.cell[1] - 80);
        let point = rebased
            .translated(final_centre.relative_to(rebased))
            .relative_to(initial);
        for actual in [
            Reaction::default(),
            Reaction {
                impulse: [-1., 0., 3.],
                moment: [1., 2., 3.],
            },
        ] {
            let mut predicted = Prediction::default();
            for i in 0..2 {
                predicted.record(points[i], effects[i]);
            }
            let mut sum = predicted.reconcile(point, actual);
            for i in 0..2 {
                let relative = std::array::from_fn(|k| points[i][k] - point[k]);
                for (j, m) in cross(relative, effects[i].impulse).into_iter().enumerate() {
                    sum.impulse[j] += effects[i].impulse[j];
                    sum.moment[j] += m + effects[i].moment[j];
                }
            }
            assert_eq!(sum.impulse, actual.impulse);
            for k in 0..3 {
                assert!((sum.moment[k] - actual.moment[k]).abs() < 1e-12);
            }
            assert_eq!(predicted.reconcile(point, actual), actual);
        }
    }
}
