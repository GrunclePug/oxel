//! From a grown tree of a hundred thousand nodes to a thousand limbs and
//! clusters.
use crate::*;
use std::collections::BTreeMap;
use telperion_core::tree::Tree;

/// The most limbs and clusters of a shape.
const LIMBS: usize = 900;
const CLUSTERS: usize = 1100;

pub struct Limb {
    pub parent: usize,
    pub order: u8,
    pub from: V3,
    pub to: V3,
    pub radius: [f64; 2],
}
pub struct Cluster {
    pub limb: usize,
    pub at: V3,
    pub out: V3,
    pub size: f64,
}
pub struct Shape {
    pub height: f64,
    /// Where the crown starts, in heights.
    pub base: f64,
    /// Of the crown and at 1.3 m, metres.
    pub radius: f64,
    pub dbh: f64,
    pub limbs: Vec<Limb>,
    pub clusters: Vec<Cluster>,
}

/// The value below which a share of them lies.
pub fn quantile(mut v: Vec<f64>, share: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * share) as usize]
}

struct Wood {
    at: Vec<V3>,
    up: Vec<usize>,
    kids: Vec<Vec<usize>>,
    thick: Vec<f64>,
    stem: Vec<bool>,
}
impl Wood {
    fn new(tree: &Tree) -> Self {
        let n = &tree.nodes;
        let at: Vec<V3> = n
            .iter()
            .map(|k| [k.position.x, k.position.y, k.position.z])
            .collect();
        let up: Vec<usize> = n.iter().map(|k| k.parent.unwrap_or(0) as usize).collect();
        let thick: Vec<f64> = n.iter().map(|k| k.radius).collect();
        let mut kids = vec![vec![]; n.len()];
        let mut reach: Vec<f64> = at.iter().map(|p| p[1]).collect();
        for i in (1..n.len()).rev() {
            kids[up[i]].push(i);
            reach[up[i]] = reach[up[i]].max(reach[i]);
        }
        // The stem climbs to the highest tip, but never leaves by a twig.
        let mut stem = vec![false; n.len()];
        let mut i = 0;
        loop {
            stem[i] = true;
            let most = kids[i].iter().map(|&k| thick[k]).fold(0., f64::max);
            let next = kids[i]
                .iter()
                .filter(|&&k| thick[k] >= 0.6 * most)
                .max_by(|a, b| reach[**a].total_cmp(&reach[**b]));
            let Some(&next) = next else { break };
            i = next;
        }
        Self {
            at,
            up,
            kids,
            thick,
            stem,
        }
    }
    /// Straight limbs of the wood thicker than a radius, and the limb of each
    /// node.
    fn limbs(&self, cut: f64, bend: f64) -> (Vec<Limb>, Vec<Option<usize>>) {
        let mut limbs: Vec<Limb> = vec![];
        let mut of = vec![None; self.at.len()];
        of[0] = Some(0);
        // First nodes of axes, with the order of the axis.
        let mut starts = std::collections::VecDeque::from([(0, 0u8)]);
        while let Some((first, order)) = starts.pop_front() {
            let foot = if first == 0 { 0 } else { self.up[first] };
            let mut run = vec![foot];
            let mut parent = of[foot].unwrap();
            let mut next = (first != 0).then_some(first);
            if first == 0 {
                next = self.next(0, cut, &mut starts, 0)
            }
            let mut end = |run: &[usize], limbs: &mut Vec<Limb>| {
                let (a, b) = (run[0], *run.last().unwrap());
                let index = limbs.len();
                for &i in &run[1..] {
                    of[i] = Some(index)
                }
                limbs.push(Limb {
                    parent,
                    order,
                    from: self.at[a],
                    to: self.at[b],
                    // A limb leaves with its own thickness, not its parent's.
                    radius: [self.thick[run[1]], self.thick[b]],
                });
                parent = index;
            };
            while let Some(i) = next {
                run.push(i);
                if self.off(&run) > bend {
                    run.pop();
                    end(&run, &mut limbs);
                    run = vec![*run.last().unwrap(), i];
                }
                next = self.next(i, cut, &mut starts, order);
            }
            if run.len() > 1 {
                end(&run, &mut limbs)
            }
        }
        (limbs, of)
    }
    /// The node that carries an axis on. The others start axes of their own.
    fn next(
        &self,
        i: usize,
        cut: f64,
        starts: &mut std::collections::VecDeque<(usize, u8)>,
        order: u8,
    ) -> Option<usize> {
        let kept = self.kids[i]
            .iter()
            .copied()
            .filter(|&k| self.thick[k] >= cut || self.stem[k]);
        let on = kept.clone().max_by(|&a, &b| {
            (self.stem[a], self.thick[a])
                .partial_cmp(&(self.stem[b], self.thick[b]))
                .unwrap()
        });
        // Canes from the ground share a root and nothing else.
        let on = on.filter(|&k| self.stem[k] || order > 0);
        starts.extend(kept.filter(|k| Some(*k) != on).map(|k| (k, order + 1)));
        on
    }
    /// How far a run leaves the line between its ends.
    fn off(&self, run: &[usize]) -> f64 {
        let a = self.at[run[0]];
        let d = sub(self.at[*run.last().unwrap()], a);
        run.iter()
            .map(|&i| {
                let e = sub(self.at[i], a);
                let t = (dot(e, d) / dot(d, d).max(1e-12)).clamp(0., 1.);
                norm(sub(e, scale(d, t)))
            })
            .fold(0., f64::max)
    }
}

/// The node nearest to each leaf.
fn seats(nodes: &[V3], leaves: &[V3]) -> Vec<usize> {
    const CELL: f64 = 0.25;
    let cell = |p: V3| p.map(|v| (v / CELL).floor() as i32);
    let mut grid: BTreeMap<[i32; 3], Vec<usize>> = BTreeMap::new();
    for (i, p) in nodes.iter().enumerate() {
        grid.entry(cell(*p)).or_default().push(i)
    }
    leaves
        .iter()
        .filter_map(|&p| {
            let c = cell(p);
            let mut best = (f64::MAX, 0);
            for i in 0..27 {
                let c = [c[0] + i % 3 - 1, c[1] + i / 3 % 3 - 1, c[2] + i / 9 - 1];
                for &n in grid.get(&c).into_iter().flatten() {
                    let far = norm(sub(nodes[n], p));
                    if far < best.0 {
                        best = (far, n)
                    }
                }
            }
            (best.0 < CELL).then_some(best.1)
        })
        .collect()
}

/// Points spread as evenly as can be: each is the farthest from all before
/// it, so any first few cover the crown too.
fn spread(points: &[V3], count: usize) -> Vec<V3> {
    let mut far = vec![f64::MAX; points.len()];
    let mut picked = vec![];
    let mut next = 0;
    while picked.len() < count {
        let p = points[next];
        picked.push(p);
        next = 0;
        for (i, q) in points.iter().enumerate() {
            let d = sub(*q, p);
            far[i] = far[i].min(dot(d, d));
            if far[i] > far[next] {
                next = i
            }
        }
        if far[next] == 0. {
            break;
        }
    }
    picked
}

/// `hang` lets boughs droop by this share of their reach.
pub fn reduce(tree: &Tree, leaves: &[V3], hang: f64) -> Shape {
    let wood = Wood::new(tree);
    let height = wood.at.iter().map(|p| p[1]).fold(0., f64::max);
    let mut cut = (0.0006 * height).clamp(0.003, 0.01);
    let (mut limbs, mut of) = wood.limbs(cut, 0.0022 * height);
    while limbs.len() > LIMBS {
        cut *= 1.08;
        (limbs, of) = wood.limbs(cut, 0.0022 * height);
    }
    // Leaves near one of evenly spread points are a cluster.
    let seat = seats(&wood.at, leaves);
    let points: Vec<V3> = seat.iter().map(|&i| wood.at[i]).collect();
    let mut centres = spread(&points, CLUSTERS);
    let mut near = vec![0; points.len()];
    for _ in 0..3 {
        let mut sum = vec![([0.; 3], 0.); centres.len()];
        for (p, n) in points.iter().zip(&mut near) {
            let d = |c: &V3| {
                let d = sub(*c, *p);
                dot(d, d)
            };
            *n = (0..centres.len())
                .min_by(|&a, &b| d(&centres[a]).total_cmp(&d(&centres[b])))
                .unwrap();
            sum[*n] = (add(sum[*n].0, *p), sum[*n].1 + 1.);
        }
        for (c, (s, n)) in centres.iter_mut().zip(sum) {
            if n > 0. {
                *c = scale(s, 1. / n)
            }
        }
    }
    let mut of_cluster = vec![vec![]; centres.len()];
    for (&n, &s) in near.iter().zip(&seat) {
        of_cluster[n].push(s)
    }
    // Of about the size at which they would cover the crown twice, seen from
    // the side.
    let across = 2. * quantile(points.iter().map(|p| p[0].hypot(p[2])).collect(), 0.95);
    let heights: Vec<f64> = points.iter().map(|p| p[1]).collect();
    let tall = quantile(heights.clone(), 0.98) - quantile(heights, 0.02);
    let reach = 1.4 * (0.7 * across * tall / centres.len() as f64).sqrt();
    let clusters: Vec<Cluster> = centres
        .iter()
        .zip(&of_cluster)
        .filter(|(_, seats)| !seats.is_empty())
        .map(|(&c, seats)| {
            // It points the way its shoots grew over its own length.
            let mut out = [0., -1e-6, 0.];
            for &s in seats {
                let mut i = s;
                while i != 0 && norm(sub(wood.at[i], wood.at[s])) < 1.5 * reach {
                    i = wood.up[i]
                }
                out = add(out, sub(wood.at[s], wood.at[i]));
            }
            let out = scale(out, 1. / norm(out));
            let along: Vec<f64> = seats
                .iter()
                .map(|&s| dot(sub(wood.at[s], c), out))
                .collect();
            let (low, high) = (quantile(along.clone(), 0.05), quantile(along, 0.95));
            let size = (high - low).clamp(reach, 1.6 * reach);
            let mut i = *seats
                .iter()
                .min_by(|a, b| norm(sub(wood.at[**a], c)).total_cmp(&norm(sub(wood.at[**b], c))))
                .unwrap();
            while of[i].is_none() {
                i = wood.up[i]
            }
            Cluster {
                limb: of[i].unwrap(),
                at: add(c, scale(out, 0.5 * (low + high) - 0.5 * size)),
                out,
                size,
            }
        })
        .collect();
    finish(limbs, clusters, height, hang)
}

/// Stand it upright and measure it in its own height, crown and thickness.
pub fn finish(mut limbs: Vec<Limb>, mut clusters: Vec<Cluster>, height: f64, hang: f64) -> Shape {
    let top = limbs
        .iter()
        .filter(|l| l.order == 0)
        .map(|l| l.to)
        .max_by(|a, b| a[1].total_cmp(&b[1]))
        .unwrap();
    let foot = limbs[0].from;
    let slope = [0, 2].map(|k| (top[k] - foot[k]) / (top[1] - foot[1]));
    let middle = |p: &V3| {
        let y = p[1] - foot[1];
        [
            p[0] - foot[0] - slope[0] * y,
            y,
            p[2] - foot[2] - slope[1] * y,
        ]
    };
    for l in &mut limbs {
        (l.from, l.to) = (middle(&l.from), middle(&l.to))
    }
    for c in &mut clusters {
        c.at = middle(&c.at)
    }
    // Canes leave the ground each at a place of its own. The generator joins
    // them by runs along it.
    let cane = |l: &Limb| l.order == 1 && l.from[1] < 0.01 * height;
    if limbs.iter().any(cane) {
        let first = [limbs[0].to[0], 0., limbs[0].to[2]];
        for l in &mut limbs {
            (l.from, l.to) = (sub(l.from, first), sub(l.to, first))
        }
        for c in &mut clusters {
            c.at = sub(c.at, first)
        }
        limbs[0].from = [0.; 3];
        for l in limbs.iter_mut().filter(|l| cane(l)) {
            l.from = [0.75 * l.to[0], 0., 0.75 * l.to[2]]
        }
    }
    let mut carrier: Vec<usize> = vec![];
    for (i, l) in limbs.iter().enumerate() {
        carrier.push(match l.order {
            0 => 0,
            _ if limbs[l.parent].order == 0 => i,
            _ => carrier[l.parent],
        })
    }
    // The generator's spruce holds flat boughs in level rings. Those of a
    // spruce in a forest hang, turn up at the end, and are not all as long.
    let feet: Vec<V3> = (0..limbs.len()).map(|i| limbs[carrier[i]].from).collect();
    let sag = |i: usize, p: V3| {
        let k = carrier[i];
        if hang == 0. || k == 0 {
            return p;
        }
        let dice = (k as f64 * 0.618_034).fract();
        let up = feet[i][1] / height;
        // The crown narrows to a point.
        let long = (0.84 + 0.2 * dice) * (1.25 * (1. - up)).min(1.).powf(0.5);
        let d = sub(p, feet[i]);
        let out = long * d[0].hypot(d[2]);
        let far = out / (0.16 * height);
        let droop = hang * (0.6 + 0.8 * (7.3 * dice).fract()) * (1.15 - up);
        let y = d[1] * long - droop * out * (1. - 0.4 * far.min(1.));
        add(feet[i], [d[0] * long, y, d[2] * long])
    };
    for c in &mut clusters {
        let tip = sag(c.limb, add(c.at, scale(c.out, c.size)));
        c.at = sag(c.limb, c.at);
        let out = sub(tip, c.at);
        c.out = scale(out, 1. / norm(out).max(1e-9));
    }
    for i in 0..limbs.len() {
        (limbs[i].from, limbs[i].to) = (sag(i, limbs[i].from), sag(i, limbs[i].to))
    }
    // The crown starts where branches with leaves start. A last few below it
    // would hang alone on the long bare stem of a tree in a forest.
    let foot = |c: &Cluster, limbs: &[Limb]| match carrier[c.limb] {
        0 => c.at[1],
        k => limbs[k].from[1],
    };
    let base = quantile(clusters.iter().map(|c| foot(c, &limbs)).collect(), 0.1).max(0.);
    clusters.retain(|c| foot(c, &limbs) >= base);
    // Of the branches below only stubs are left, as on a tree that shed them.
    let mut now = vec![None; limbs.len()];
    let mut kept: Vec<Limb> = vec![];
    for (i, mut l) in limbs.into_iter().enumerate() {
        let first = carrier[i] == i;
        if i > 0 && now[l.parent].is_none_or(|p: (usize, bool)| p.1) {
            continue;
        }
        let stub = first && i > 0 && l.from[1] < base;
        if stub {
            let d = sub(l.to, l.from);
            l.to = add(l.from, scale(d, (0.025 * height / norm(d)).min(1.)));
        }
        l.parent = now[l.parent].map_or(0, |p| p.0);
        now[i] = Some((kept.len(), stub));
        kept.push(l);
    }
    let mut limbs = kept;
    for c in &mut clusters {
        c.limb = now[c.limb].expect("a branch above the foot of the crown").0
    }
    let tips = || clusters.iter().map(|c| add(c.at, scale(c.out, c.size)));
    let radius = quantile(tips().map(|p| p[0].hypot(p[2])).collect(), 0.99);
    // Thickness of the stem at a height, from the limb that is there.
    let stem: Vec<[f64; 4]> = limbs
        .iter()
        .filter(|l| l.order == 0)
        .map(|l| [l.from[1], l.to[1], l.radius[0], l.radius[1]])
        .collect();
    let at = |y: f64| {
        let l = stem.iter().find(|l| y <= l[1]).or(stem.last()).unwrap();
        let t = ((y - l[0]) / (l[1] - l[0]).max(1e-9)).clamp(0., 1.);
        l[2] + t * (l[3] - l[2])
    };
    // Canes that rise from the ground share one stem's section.
    let canes: f64 = limbs
        .iter()
        .filter(|l| l.order == 1 && l.from[1] < 0.03 * height)
        .map(|l| l.radius[0].powi(2))
        .sum();
    let dbh = if canes > 0. {
        2. * (canes + limbs[0].radius[0].powi(2)).sqrt()
    } else {
        2. * at(1.3f64.min(0.3 * height))
    };
    // The stem of a game's tree tapers by its own law. A branch keeps its
    // share of the stem where it leaves, and what it carries keeps its share
    // of the branch.
    let mut share = vec![1.; limbs.len()];
    for i in 0..limbs.len() {
        let l = &limbs[i];
        share[i] = if l.order == 0 {
            1. / dbh
        } else if limbs[l.parent].order == 0 && l.from[1] > 0.03 * height {
            let there = 0.5 * (1. - l.from[1] / height).max(0.02).powf(0.75);
            let whole = there / at(l.from[1]).max(l.radius[0]).max(1e-4);
            whole.min(3. / dbh)
        } else {
            share[l.parent]
        };
    }
    for (l, s) in limbs.iter_mut().zip(&share) {
        l.radius = l.radius.map(|r| r * s);
        for p in [&mut l.from, &mut l.to] {
            *p = [p[0] / radius, p[1] / height, p[2] / radius]
        }
    }
    for c in &mut clusters {
        c.at = [c.at[0] / radius, c.at[1] / height, c.at[2] / radius];
        c.size /= radius;
    }
    Shape {
        height,
        base: base / height,
        radius,
        dbh,
        limbs,
        clusters,
    }
}
