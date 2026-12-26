//! Bodies so small and so stiff that one solver must hold them: a nut, the end
//! of its bolt, what lies between them and whoever turns it. All are solved
//! together, implicitly, with every contact and its friction.
use crate::flex::{Flex, dot};
use crate::law::{Face, Law, Link, Shank, Two, galls};
use crate::part::{Blocks, Lead, Mat6, Part, Six, first, last, moved, six, speed_at, times};
use glam::DVec3 as V;

/// Speeds this close are the same, m/s, and turning at a centimetre.
const CLOSE: f64 = 1e-9;
/// The longest step that contacts bear, s. With 1/240 s a loose nut jumps
/// through its thread, and a driver tightens by a third too much. From here
/// down to 1/1920 s the rigs read the same, see `bolts/steps`.
pub const LONGEST: f64 = 1. / 480.;
/// Into so many equal steps a span has to be split.
pub fn steps_in(span: f64) -> usize {
    (span / LONGEST - 1e-9).ceil().max(1.) as usize
}

/// How often a step is halved when it finds no balance, and when it finds one
/// in which friction does not follow its load.
const HALVES: u32 = 5;
const FAIR: u32 = 3;

/// Newton rounds of all steps, those of the worst, and steps that did not end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub steps: usize,
    pub rounds: usize,
    pub worst: usize,
    pub open: usize,
}

#[derive(Default)]
pub struct Cluster {
    pub parts: Vec<Part>,
    pub links: Vec<Link>,
    /// The plate that bends, if there is one.
    pub flex: Option<Flex>,
    pub gravity: V,
    pub work: Work,
    /// Place of each part among the equations, those with the fewest links
    /// first. The bending comes last.
    row: Vec<Option<usize>>,
    order: Vec<usize>,
    goal: Vec<Six>,
    mass: Vec<Mat6>,
    now: Blocks,
    spare: Blocks,
}

impl Cluster {
    pub fn add(&mut self, part: Part) -> usize {
        self.parts.push(part);
        self.parts.len() - 1
    }
    pub fn link(&mut self, on: usize, from: usize, law: Law) -> usize {
        self.links.push(Link {
            on,
            from,
            law,
            force: [0.; 6],
            lifts: vec![],
            off: false,
        });
        self.links.len() - 1
    }
    /// How far the plate is bent up where this link acts.
    pub fn lift(&self, link: usize) -> f64 {
        let flex = self.flex.as_ref();
        flex.map_or(0., |f| f.lift(&self.links[link].lifts))
    }
    /// Links that are there, with both of their bodies.
    fn awake(links: &mut [Link]) -> impl Iterator<Item = &mut Link> {
        links.iter_mut().filter(|l| !l.off)
    }

    /// Goes on by any span, in as many steps as it needs.
    pub fn step(&mut self, span: f64) {
        let n = steps_in(span);
        (0..n).for_each(|_| self.halve(span / n as f64, HALVES));
    }
    /// Nothing changes before the balance is found. If there is none, two
    /// half steps find it, or halves of them.
    fn halve(&mut self, h: f64, left: u32) {
        let mut twist: Vec<Six> = self.parts.iter().map(Part::twist).collect();
        self.gall();
        let bends: &[Six] = self.flex.as_ref().map_or(&[], |f| &f.now);
        for l in Self::awake(&mut self.links) {
            let (on, from) = (&self.parts[l.on], &self.parts[l.from]);
            debug_assert!(!on.off && !from.off, "a link to a body that is not there");
            let twist = [&twist[l.on], &twist[l.from]];
            let lift = dot(&l.lifts, bends);
            l.law.find(&Two {
                on,
                from,
                twist,
                h,
                bends,
                lift,
            });
        }
        self.sort();
        if let Some(flex) = &self.flex {
            twist.extend(&flex.speed);
        }
        // Momentum at the end of the step without links.
        self.goal.clear();
        self.mass.clear();
        for &i in &self.order {
            let p = &self.parts[i];
            let mut force = p.force;
            let down = self.gravity * p.weight();
            (0..3).for_each(|k| force[k] += down[k]);
            let more = moved(&force, p.at);
            self.goal
                .push(std::array::from_fn(|k| p.momentum[k] + h * more[k]));
            self.mass.push(p.matrix());
        }
        let found = self.balance(&mut twist, h);
        if left > found.map_or(0, |fair| if fair { u32::MAX } else { HALVES - FAIR }) {
            self.halve(0.5 * h, left - 1);
            self.halve(0.5 * h, left - 1);
            return;
        }
        self.work.open += usize::from(found.is_none());
        if let Some(flex) = &mut self.flex {
            flex.speed.copy_from_slice(&twist[self.parts.len()..]);
            for (now, v) in flex.now.iter_mut().zip(&flex.speed) {
                (0..6).for_each(|i| now[i] += h * v[i]);
            }
        }
        self.finish(h);
    }

    /// A bolt that yields wears the seat of its nut.
    fn gall(&mut self) {
        for i in 0..self.links.len() {
            let Law::Face(Face { shank: Some(k), .. }) = &self.links[i].law else {
                continue;
            };
            let spent = match &self.links[*k].law {
                Law::Shank(Shank { metal: Some(m), .. }) => m.spent(),
                _ => 0.,
            };
            if let Law::Face(face) = &mut self.links[i].law {
                face.pile.rub = face.rub * galls(spent);
            }
        }
    }

    /// Bodies with few links go first, so that few blocks fill up.
    fn sort(&mut self) {
        let mut links = vec![0; self.parts.len()];
        for l in Self::awake(&mut self.links) {
            links[l.on] += 1;
            links[l.from] += 1;
        }
        self.order.clear();
        self.order.extend(
            (0..self.parts.len()).filter(|i| !self.parts[*i].off && !self.parts[*i].is_told()),
        );
        self.order.sort_by_key(|i| (links[*i], *i));
        self.row.clear();
        self.row.resize(self.parts.len(), None);
        for (row, i) in self.order.iter().enumerate() {
            self.row[*i] = Some(row);
        }
    }

    /// Find the twists at which momentum balances, if there are any, and say
    /// whether friction there follows its load. Leaves the force of each
    /// contact in its link.
    fn balance(&mut self, u: &mut Vec<Six>, h: f64) -> Option<bool> {
        let mut left = vec![];
        let mut rounds = 0;
        let (mut done, mut fair) = (false, true);
        for attempt in 0..3 {
            // Newton on the whole law, friction limits with it. Smooth steps
            // end here after a few rounds. It has no bottom to walk down to,
            // so it may only go on while its strides shrink.
            if attempt < 2 {
                let (mut v, mut before, mut slack) = (u.clone(), f64::MAX, 2);
                while !done && slack > 0 {
                    self.gap::<true>(false, &v, &mut left, h);
                    rounds += 1;
                    let change = self.solve(&left);
                    self.walk(&mut v, &change, 1.);
                    let far = self.stride(&change);
                    done = far < CLOSE;
                    slack -= i32::from(far > 0.5 * before) + i32::from(far > 2. * before);
                    before = far;
                }
                if done {
                    // The momentum follows from the forces, and steel turns the
                    // last small stride into a large one. So look once more.
                    *u = v;
                    self.gap::<false>(false, u, &mut left, h);
                    rounds += 1;
                    fair = true;
                    break;
                }
            }
            // With the limits of friction held, the balance is the slope of a
            // convex energy, and there is always a way down. Those limits come
            // from the last balance, first of all from the last step.
            let mut far = f64::MAX;
            self.gap::<true>(true, u, &mut left, h);
            rounds += 1;
            let mut looks = 0;
            while far > if attempt < 2 { 1e-4 } else { CLOSE } && looks < 100 {
                let change = self.solve(&left);
                far = self.stride(&change);
                let along = |g: &[Six]| -> f64 {
                    g.iter()
                        .flatten()
                        .zip(change.iter().flatten())
                        .map(|(a, b)| a * b)
                        .sum()
                };
                let downhill = along(&left);
                let (mut low, mut high, mut share) = (0., 1., 1.);
                loop {
                    let mut next = u.clone();
                    self.walk(&mut next, &change, share);
                    self.gap::<true>(true, &next, &mut left, h);
                    looks += 1;
                    let rest = along(&left);
                    // Either far enough down, or not past the bottom at all.
                    if rest.abs() <= 0.5 * downhill
                        || (share == 1. && rest > 0.)
                        || looks >= 100
                        || far < CLOSE
                    {
                        *u = next;
                        break;
                    }
                    *(if rest > 0. { &mut low } else { &mut high }) = share;
                    share += rest / self.now.bend(&change);
                    if share <= low || share >= high {
                        share = 0.5 * (low + high);
                    }
                }
            }
            rounds += looks;
            done = attempt == 2 && far < CLOSE;
            let [sum, off] = Self::awake(&mut self.links).fold([0.; 2], |sums, l| {
                let more = l.law.limit();
                [sums[0] + more[0], sums[1] + more[1]]
            });
            fair = off <= 0.1 * sum + 0.1;
        }
        self.work.steps += 1;
        self.work.rounds += rounds;
        self.work.worst = self.work.worst.max(rounds);
        done.then_some(fair)
    }
    fn solve(&mut self, left: &[Six]) -> Vec<Six> {
        let mut change = left.to_vec();
        self.spare.clone_from(&self.now);
        self.spare.solve(&mut change);
        change
    }
    fn walk(&self, u: &mut [Six], change: &[Six], share: f64) {
        let rows = self.order.iter().copied().chain(self.parts.len()..);
        for (i, c) in rows.zip(change) {
            (0..6).for_each(|k| u[i][k] -= share * c[k]);
        }
    }
    /// The largest change of speed of a body's centre, and of its turning.
    fn stride(&self, change: &[Six]) -> f64 {
        let parts = self.order.iter().zip(change).fold(0f64, |most, (i, c)| {
            let v = speed_at(c, self.parts[*i].at).abs().max_element();
            most.max(v).max(0.01 * last(c).abs().max_element())
        });
        let bends = change[self.order.len()..].iter().flatten();
        bends.fold(parts, |most, x| most.max(x.abs()))
    }

    /// What is missing in the momentum balance of each row, and with `SLOPES`
    /// how that changes with the twists. The limits of friction are those of
    /// the last balance with `hold`, or follow the load.
    fn gap<const SLOPES: bool>(&mut self, hold: bool, u: &[Six], left: &mut Vec<Six>, h: f64) {
        left.clear();
        let (first_bend, bent) = (self.order.len(), self.parts.len());
        for (row, i) in self.order.iter().enumerate() {
            let have = times(&self.mass[row], &u[*i]);
            left.push(std::array::from_fn(|k| have[k] - self.goal[row][k]));
        }
        let bends = self.flex.as_ref().map_or(0, Flex::rows);
        if let Some(flex) = &self.flex {
            let end: Vec<Six> = (0..bends)
                .map(|r| std::array::from_fn(|k| flex.now[r][k] + h * u[bent + r][k]))
                .collect();
            left.extend((0..bends).map(|r| flex.pull(r, &end).map(|x| h * x)));
        }
        if SLOPES {
            self.now.clear(first_bend + bends);
            if let Some(flex) = &self.flex {
                for (i, k) in flex.stiff.iter().enumerate() {
                    let (r, s) = (first_bend + i / bends, first_bend + i % bends);
                    self.now.add(r, s, k, h * h);
                }
            }
            for (row, mass) in self.mass.iter().enumerate() {
                self.now.add(row, row, mass, 1.);
            }
        }
        for l in Self::awake(&mut self.links) {
            let mut twist: Six = std::array::from_fn(|k| u[l.on][k] - u[l.from][k]);
            // The plate lifts this place by its bending too.
            let out = match &self.flex {
                Some(flex) if !l.lifts.is_empty() => {
                    let sign = if l.on == flex.of { 1. } else { -1. };
                    let up = self.parts[flex.of].turn * V::Y * sign;
                    let rate = up * dot(&l.lifts, &u[bent..]);
                    (0..3).for_each(|k| twist[k] += rate[k]);
                    six(up, V::ZERO)
                }
                _ => [0.; 6],
            };
            let (force, slope) = l.law.pull::<SLOPES>(&twist, &u[bent..], hold, h);
            l.force = force;
            let rows = [self.row[l.on], self.row[l.from]];
            for (row, sign) in [(rows[0], -h), (rows[1], h)] {
                let Some(row) = row else { continue };
                (0..6).for_each(|k| left[row][k] += sign * force[k]);
                if SLOPES {
                    self.now.add(row, row, &slope, h * h);
                }
            }
            if let ([Some(a), Some(b)], true) = (rows, SLOPES) {
                self.now.add(a, b, &slope, -h * h);
                self.now.add(b, a, &slope, -h * h);
            }
            let sides = [(rows[0], h * h), (rows[1], -h * h)];
            if let Law::Bed(bed) = &l.law {
                for (r, bend) in bed.bends.iter().enumerate() {
                    (0..6).for_each(|k| left[first_bend + r][k] -= h * bend[k]);
                }
                if SLOPES {
                    for (i, own) in bed.own.iter().enumerate() {
                        let (r, s) = (first_bend + i / bends, first_bend + i % bends);
                        self.now.add(r, s, own, h * h);
                    }
                    for (r, cross) in bed.cross.iter().enumerate() {
                        for (row, by) in sides.iter().filter_map(|(row, by)| Some(((*row)?, by))) {
                            self.now.add(row, first_bend + r, cross, *by);
                            self.now.add(first_bend + r, row, &flipped(cross), *by);
                        }
                    }
                }
                continue;
            }
            if l.lifts.is_empty() {
                continue;
            }
            let along = one(&out, &force);
            for (r, lift) in l.lifts.iter().enumerate() {
                (0..6).for_each(|k| left[first_bend + r][k] -= h * lift[k] * along);
            }
            if SLOPES {
                // Force on the parts for a push along `out`, and the push along
                // it for a motion of the parts.
                let to = times(&slope, &out);
                let back: Six = std::array::from_fn(|s| (0..6).map(|r| out[r] * slope[r][s]).sum());
                let stiff = one(&out, &to);
                for (r, lift) in l.lifts.iter().enumerate() {
                    for (row, by) in sides.iter().filter_map(|(row, by)| Some(((*row)?, by))) {
                        self.now.add(row, first_bend + r, &outer(&to, lift), *by);
                        self.now.add(first_bend + r, row, &outer(lift, &back), *by);
                    }
                    for (s, other) in l.lifts.iter().enumerate() {
                        let own = outer(lift, other);
                        self.now
                            .add(first_bend + r, first_bend + s, &own, h * h * stiff);
                    }
                }
            }
        }
    }

    fn finish(&mut self, h: f64) {
        // Books: momentum changes by the forces, not by the velocity that the
        // solver found, so its small error cannot make or lose any.
        for (row, &i) in self.order.iter().enumerate() {
            self.parts[i].momentum = self.goal[row];
        }
        for l in Self::awake(&mut self.links) {
            let force = l.force;
            for (i, sign) in [(l.on, h), (l.from, -h)] {
                let p = &mut self.parts[i];
                let own = six(first(&force), last(&force) - p.at.cross(first(&force)));
                for k in 0..6 {
                    p.got[k] += sign * own[k];
                    if !p.is_told() {
                        p.momentum[k] += sign * force[k];
                    }
                }
            }
        }
        let there = self.parts.iter().filter(|p| !p.off);
        // The first of the heaviest.
        let lead = there.reduce(|a, b| if b.heavy() > a.heavy() { b } else { a });
        let Some(lead) = lead.map(|p| Lead::new(p, h)) else {
            return;
        };
        for p in self.parts.iter_mut().filter(|p| !p.off) {
            p.drift(&lead, h);
        }
        let nothing = [0.; 6];
        let bends: &[Six] = self.flex.as_ref().map_or(&[], |f| &f.now);
        for l in Self::awake(&mut self.links) {
            l.law.finish(&Two {
                on: &self.parts[l.on],
                from: &self.parts[l.from],
                twist: [&nothing; 2],
                h,
                bends,
                lift: dot(&l.lifts, bends),
            });
        }
    }

    /// Energy of motion, height, squeezed contacts and springs.
    pub fn energy(&self) -> f64 {
        let parts = self.parts.iter().filter(|p| !p.off);
        let links = self.links.iter().filter(|l| !l.off);
        parts
            .map(|p| p.energy() - self.gravity.dot(p.at) * p.weight())
            .sum::<f64>()
            + links.map(|l| l.law.energy()).sum::<f64>()
            + self.flex.as_ref().map_or(0., Flex::energy)
    }
}
fn one(a: &Six, b: &Six) -> f64 {
    (0..6).map(|i| a[i] * b[i]).sum()
}
fn outer(a: &Six, b: &Six) -> Mat6 {
    a.map(|x| b.map(|y| x * y))
}
fn flipped(k: &Mat6) -> Mat6 {
    std::array::from_fn(|r| std::array::from_fn(|s| k[s][r]))
}

#[cfg(test)]
mod tests {
    use crate::part::{Part, Six, carried, moved};
    use crate::{Exhibit, Tool, law::Law, stand::H};
    use glam::DVec3 as V;
    use std::collections::BTreeMap;

    fn name(law: &Law) -> &'static str {
        match law {
            Law::Thread(_) => "thread",
            Law::Face(_) => "face",
            Law::Shank(_) => "shank",
            Law::Hold(_) => "hold",
            Law::Turn(_) => "turn",
            Law::Still(_) => "still",
            Law::Bed(_) => "bed",
            Law::Hex(_) => "hex",
            Law::Dogs(_) => "dogs",
            Law::Posts(_) => "posts",
        }
    }
    /// Each law says how its force changes with the motion. A wrong slope still
    /// ends in the right balance, only after a hundred times the work, so
    /// nothing else notices. A contact that starts to slide just here has two
    /// slopes, so some may differ.
    #[test]
    fn every_law_knows_its_slope() {
        let mut seen: BTreeMap<_, [u32; 2]> = BTreeMap::new();
        for kind in [Exhibit::Wheel, Exhibit::Flange] {
            for (_, tool) in kind.tools() {
                let mut on = kind.build();
                on.all.gravity = V::Y * -oxel_systems::GRAVITY;
                on.take(tool, 0, 0.);
                if matches!(tool, Tool::Fingers) {
                    on.press(5., V::ZERO);
                }
                on.squeeze(-1.);
                on.push(-30., 0.4);
                for k in 0..60 {
                    on.step(H);
                    // A driver pushes, then strikes.
                    if k % 5 == 0 {
                        look(&mut on.all, &mut seen);
                    }
                }
            }
        }
        assert_eq!(seen.len(), 10, "{seen:?}");
        for (law, [of, off]) in seen {
            assert!(5 * off < of, "{law}: {off} of {of} slopes are wrong");
        }
    }
    fn look(all: &mut super::Cluster, seen: &mut BTreeMap<&'static str, [u32; 2]>) {
        let bends = all.flex.as_ref().map_or(vec![], |f| f.speed.clone());
        let twist: Vec<Six> = all.parts.iter().map(Part::twist).collect();
        for l in all.links.iter_mut().filter(|l| !l.off) {
            let now: Six = std::array::from_fn(|k| twist[l.on][k] - twist[l.from][k]);
            let place = all.parts[l.on].at;
            let slope = l.law.pull::<true>(&now, &bends, false, H).1;
            // About the middle of the part, not about the fixed point.
            let slope = carried(&slope, -place);
            for (axis, row) in slope.iter().enumerate() {
                let by = 1e-9;
                let mut force = |by: f64| {
                    let mut way = [0.; 6];
                    way[axis] = by;
                    if axis > 2 {
                        let v = place.cross(V::AXES[axis - 3] * by);
                        way[..3].copy_from_slice(&v.to_array());
                    }
                    let there = std::array::from_fn(|k| now[k] + way[k]);
                    let force = l.law.pull::<false>(&there, &bends, false, H).0;
                    moved(&force, -place)[axis]
                };
                let real = (force(-by) - force(by)) / (2. * by * H);
                let big = real.abs().max(row[axis].abs());
                if big > 1. {
                    let count = seen.entry(name(&l.law)).or_default();
                    count[0] += 1;
                    count[1] += u32::from((real - row[axis]).abs() > 0.02 * big);
                }
            }
        }
    }
}
