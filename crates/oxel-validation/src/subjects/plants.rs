//! Trees that are pulled, dug at, soaked, blown at and lifted, against the
//! people who did that. The numbers and their sources stand in
//! `crates/oxel-plants/data/expected.json`.
use crate::{Bench, Rig, Targets, tick, ticks};
use oxel_ground::{
    Column, Domain, Location, Wind,
    systems::pieces::{Gives, Piece},
};
use oxel_plants::{
    around::*,
    beam::Chain,
    forest::{Drawn, End, Forest},
    math::*,
    moving::*,
    roots::*,
    soil::Ground,
    species::*,
    strength::{rocks, strained},
    sway::Sway,
    water,
};
use std::sync::LazyLock;

pub const RIGS: &[Rig] = &[
    Rig::new(
        "plants/winch-british",
        "Nicoll 2006, 2000 conifers winched to failure",
        winch_british,
    ),
    Rig::new(
        "plants/winch-swiss",
        "Lundström 2007, 66 Norway spruces, doi:10.1093/treephys/27.8.1163",
        winch_swiss,
    ),
    Rig::new(
        "plants/winch-broadleaves",
        "Krišāns 2021, Andreozzi 2025, Jin 2022",
        winch_broadleaves,
    ),
    Rig::new(
        "plants/shares",
        "Coutts 1986 through Quine 1995; Yang 2017",
        shares,
    ),
    Rig::new("plants/soaked", "Fan 2022; Zhang 2022, centrifuge", soaked),
    Rig::new(
        "plants/stem-or-roots",
        "Nicoll 2006; Krišāns 2022",
        breaking,
    ),
    Rig::new(
        "plants/trench-and-flood",
        "Smiley 2008; Samarakoon 2013 through Zhou 2024",
        damage,
    ),
    Rig::new("plants/stump-lift", "Lindroos 2010, loam", stumps),
    Rig::new(
        "plants/sway",
        "Jonsson 2007, Milne 1991, DeSalvo, Jackson 2019",
        sway,
    ),
    Rig::new("plants/wind", "Enhanced Fujita scale, conifers", wind),
    Rig::new("plants/float", "Archimedes; Häggblom 1982", float),
    Rig::new(
        "plants/start",
        "Braudrick 2000, logs in a flume that fills",
        start,
    ),
    Rig::new("plants/drift", "Archimedes", drift),
    Rig::new("plants/sways", "The moving tree against its beam", sways),
    Rig::new(
        "plants/falls",
        "The moving tree against the slow pull",
        falls,
    ),
    Rig::new("plants/lands", "The moving tree at two steps", lands),
    Rig::new("plants/steps", "The moving tree at its longest step", steps),
    Rig::new(
        "plants/wakes",
        "A stem that turns into a body and back",
        wakes,
    ),
    Rig::new(
        "plants/books",
        "A plate of roots pulled out of the ground",
        books,
    ),
    Rig::new(
        "plants/hit",
        "Lundström 2009, 15 Norway spruces hit by a trolley, doi:10.1093/treephys/tpn046",
        hit,
    )
    .slow(),
    Rig::new(
        "plants/knock",
        "Nicoll 2006, 1292 conifers pulled down; Lundström 2009, 15 hit by a trolley",
        knock,
    )
    .slow(),
    Rig::new("plants/mass", "Repola 2008 and 2009", mass),
];

static TARGETS: LazyLock<Targets> =
    LazyLock::new(|| Targets::read(include_str!("../../../oxel-plants/data/expected.json")));

/// Misses that nobody has closed, by the reason. Each is compared all the same.
const GAPS: &[(&str, &[&str])] = &[
    (
        "15 % over the range with a root law fitted to spruces alone",
        &["pull.scots"],
    ),
    (
        "the angle hardly falls with the size of the tree, and the reach of its roots does not set it",
        &["turn.peak_20", "turn.peak_60"],
    ),
    (
        "packed soil bears more since the last fit of the root law, which wants another",
        &["pull.birch", "pull.oak_23", "break.scots"],
    ),
    (
        "twice as strong as the one tree pulled, reason unknown, a smaller oak fits",
        &["pull.oak_37"],
    ),
    (
        "a third over the range, heart roots have little data, reason unknown",
        &["pull.gravel"],
    ),
    (
        "the plate is too light without the peat and litter of wet ground",
        &["share.roots", "share.weight"],
    ),
    (
        "wet soil holds a tree as well as dry, reason unknown",
        &["wet.ratio"],
    ),
    (
        "soaked ground lets go after the peak, the measured one holds, and roots that keep their grip make it worse",
        &["wet.plateau"],
    ),
    (
        "a trench close to the stem costs a little too much, reason unknown",
        &["cut.trench_1", "cut.trench_0"],
    ),
    (
        "five times too strong, though old stumps were partly rotten, reason unknown",
        &["lift.stump_30", "lift.stump_45"],
    ),
    (
        "single trees scatter, and the mean of 24 is right",
        &["sway.norway_48"],
    ),
    (
        "trees that are thick for their height come out too stiff",
        &["sway.pine_31", "sway.birch_28"],
    ),
    (
        "shallow plates widen a little too much for thick trees, as one power serves all",
        &["pull.davos_49"],
    ),
    (
        "the paper does not give shape and weight of the root disk",
        &["float.start_rootwad"],
    ),
    (
        "the stub below a blow has no give in shear, by estimate half of it, so the stem moves \
         late and breaks too soon",
        &["hit.breaks", "hit.turns", "hit.moves", "hit.scatter"],
    ),
    (
        "the blow breaks the stem, and then the pickup drives on over the stub, which is higher \
         than its floor, and levers it out of shallow soil; it comes with up to twenty times \
         what a tree bears, the trolley of the paper with once or twice that",
        &["knock.both"],
    ),
];
fn judge(bench: &mut Bench, id: &str, got: f64) {
    let reading = bench.target(&TARGETS, id, got);
    if let Some((why, _)) = GAPS.iter().find(|(_, ids)| ids.contains(&id)) {
        reading.gap(why);
    }
}

/// Share of the height at which British trees were winched. Swiss: 0.2.
const ROPE: f64 = 0.35;

fn free(depth: f64) -> Ground {
    Ground::new([0.1, 0.35, 0.55, 0.], depth, 0.3)
}
/// Above Davos, where Lundström pulled and hit his trees: 5 to 40 cm of dystric Cambisol with
/// "frequent stones", which are 15 to 40 % of a soil (FAO 1998).
fn davos() -> Ground {
    Ground::new([0.3, 0.28, 0.42, 0.], 0.4, 0.3)
}
fn gley(depth: f64) -> Ground {
    Ground::new([0., 0.1, 0.5, 0.4], depth, 0.7).wet_below(0.3)
}
fn silty(depth: f64, moisture: f64) -> Ground {
    Ground::new([0., 0.75, 0.25, 0.], depth, moisture)
}
fn grown(tree: &Tree, home: Ground, now: Ground) -> Roots {
    let now = now.strata();
    Roots::grow(tree, &home, |_| now, &LAW)
}
/// A slow pull at a share of the height.
fn pull(tree: &Tree, home: Ground, now: Ground, rope: f64) -> Vec<Moment> {
    pull_over(tree, &mut grown(tree, home, now), rope * tree.height, 1.2)
}
fn peak(curve: &[Moment]) -> f64 {
    strongest(curve).holds
}
fn at(curve: &[Moment], angle: f64) -> f64 {
    oxel_plants::strength::at(curve, angle)
}
fn plot(bench: &mut Bench, name: &str, curve: &[Moment]) {
    bench.curve(
        name,
        ["deg", "kN m"],
        curve.iter().map(|m| [m.angle.to_degrees(), m.holds / 1e3]),
    );
}

fn winch_british(bench: &mut Bench) {
    let sitka = Tree::new(&SITKA, 0.21, 14.6);
    let norway = Tree::new(&SPRUCE, 0.206, 13.3);
    let scots = Tree::new(&PINE, 0.211, 13.5);
    for (id, tree, ground) in [
        ("pull.sitka_free", &sitka, free(0.6)),
        ("pull.sitka_gley", &sitka, gley(0.6)),
        ("pull.sitka_shallow", &sitka, free(0.3)),
        ("pull.sitka_deep", &sitka, free(1.0)),
        ("pull.sitka_gley_shallow", &sitka, gley(0.3)),
        ("pull.norway_gley", &norway, gley(0.6)),
        ("pull.scots", &scots, free(0.6)),
    ] {
        let c = pull(tree, ground, ground, ROPE);
        plot(bench, id, &c);
        judge(bench, id, peak(&c) / tree.stem_mass());
    }
}

/// Work of the roots until the tree's own weight pulls it over.
fn work(curve: &[Moment]) -> f64 {
    let top = strongest(curve).angle;
    let falls = curve
        .iter()
        .position(|m| m.angle > top && m.leans > m.holds)
        .unwrap_or(curve.len() - 1);
    let first = 0.5 * curve[0].holds * curve[0].angle;
    first
        + curve[..=falls]
            .windows(2)
            .map(|w| 0.5 * (w[0].holds + w[1].holds) * (w[1].angle - w[0].angle))
            .sum::<f64>()
}
fn winch_swiss(bench: &mut Bench) {
    let [small, mid, large] =
        [(0.20, 18.9), (0.40, 31.2), (0.60, 41.8)].map(|(d, h)| Tree::new(&SPRUCE, d, h));
    let c = [small, mid, large].map(|t| pull(&t, free(1.2), free(1.2), 0.2));
    for (id, tree, c) in [
        ("pull.norway_20", small, &c[0]),
        ("pull.norway_40", mid, &c[1]),
        ("pull.norway_60", large, &c[2]),
    ] {
        plot(bench, id, c);
        let size = tree.dbh.powi(2) * tree.height;
        judge(bench, id, peak(c) / 1e3 / size);
    }
    for (id, d, h) in [
        ("pull.davos_25", 0.25, 21.),
        ("pull.davos_35", 0.35, 26.),
        ("pull.davos_49", 0.49, 29.),
    ] {
        let c = pull(&Tree::new(&SPRUCE, d, h), davos(), davos(), 0.2);
        judge(bench, id, peak(&c) / 1e3 / (d * d * h));
    }
    let tops = c.each_ref().map(|c| strongest(c).angle);
    for (id, angle) in ["turn.peak_20", "turn.peak_40", "turn.peak_60"]
        .iter()
        .zip(tops)
    {
        judge(bench, id, angle.to_degrees());
    }
    let (c40, top) = (&c[1], tops[1]);
    for (id, share) in [
        ("turn.quarter", 0.25),
        ("turn.half", 0.5),
        ("turn.three", 0.75),
    ] {
        judge(bench, id, reaches(c40, share) / top);
    }
    for (id, more) in [("turn.after_2", 2.), ("turn.after_4", 4.)] {
        judge(bench, id, at(c40, more * top) / peak(c40));
    }
    judge(bench, "turn.work_20", work(&c[0]) / 1e3);
    judge(bench, "turn.work_40", work(&c[1]) / 1e3);
    let radius = grown(&mid, free(1.2), free(1.2)).radius;
    let hinge = strongest(c40).answer.hinge / radius;
    judge(bench, "turn.hinge", hinge);
    let thrown = grown(&Tree::new(&SPRUCE, 0.30, 25.4), free(1.2), free(1.2));
    judge(bench, "pit.volume_30", thrown.volume);
}

fn winch_broadleaves(bench: &mut Bench) {
    let birch = Tree::new(&BIRCH, 0.225, 24.3);
    let c = pull(&birch, free(1.0), free(1.0), 0.5);
    judge(bench, "pull.birch", peak(&c) / 1e3 / birch.stem_volume());
    let gravel = Ground::new([0.75, 0.23, 0.02, 0.], 1.0, 0.3);
    for (id, d, h, ground) in [
        ("pull.oak_23", 0.226, 13.0, free(1.0)),
        ("pull.oak_37", 0.37, 17.0, free(1.0)),
        ("pull.gravel", 0.15, 11.0, gravel),
    ] {
        let c = pull(&Tree::new(&OAK, d, h), ground, ground, ROPE);
        judge(bench, id, peak(&c) / 1e3);
    }
}

fn shares(bench: &mut Bench) {
    let curve = pull(&Tree::new(&SITKA, 0.21, 14.6), gley(0.4), gley(0.4), ROPE);
    let m = curve
        .iter()
        .max_by(|a, b| (a.holds - a.leans).total_cmp(&(b.holds - b.leans)))
        .expect("a pull has moments");
    let roots = |m: &Moment| m.answer.by[..3].iter().sum::<f64>();
    let all = |m: &Moment| roots(m) + m.answer.by[3] + m.plate;
    let soil = curve
        .iter()
        .max_by(|a, b| a.answer.by[3].total_cmp(&b.answer.by[3]))
        .expect("a pull has moments");
    judge(bench, "share.roots", roots(m) / all(m));
    judge(bench, "share.weight", m.plate / all(m));
    judge(bench, "share.soil", m.answer.by[3] / all(m));
    judge(bench, "share.soil_peak", soil.lift);
    let sand = Ground::new([0., 1., 0., 0.], 1.2, 0.15);
    let pine = pull(&Tree::new(&PINE, 0.20, 14.), sand, sand, ROPE);
    let p = strongest(&pine);
    judge(bench, "share.tap", p.answer.by[2] / all(p));
}

fn soaked(bench: &mut Bench) {
    let camphor = Tree::new(&OAK, 0.20, 11.);
    let wet = |m| peak(&pull(&camphor, silty(1.0, 0.3), silty(1.0, m), ROPE));
    judge(bench, "wet.ratio", wet(0.75) / wet(0.075));
    let pine = Tree::new(&PINE, 0.20, 14.);
    let home = silty(1.8, 0.3);
    let dry = pull(&pine, home, home, ROPE);
    let full = pull(&pine, home, silty(1.8, 1.).wet_below(0.), ROPE);
    plot(bench, "drained", &dry);
    plot(bench, "saturated", &full);
    judge(bench, "wet.saturated", peak(&full) / peak(&dry));
    let left = |c: &[Moment]| at(c, 4. * strongest(c).angle) / peak(c);
    judge(bench, "wet.plateau", left(&full) - left(&dry));
}

/// Scatter between trees of one species: anchorage from Nicoll 2006, rupture of
/// live stems from ForestGALES.
const SCATTER: [f64; 2] = [0.25, 0.18];
fn breaking(bench: &mut Bench) {
    let sitka = Tree::new(&SITKA, 0.21, 14.6);
    let scots = Tree::new(&PINE, 0.211, 13.5);
    let birch = Tree::new(&BIRCH, 0.20, 21.);
    let (f, b) = (free(0.6), free(1.0));
    for (id, tree, home, now, rope) in [
        ("break.sitka", &sitka, f, f, ROPE),
        ("break.scots", &scots, f, f, ROPE),
        ("break.birch", &birch, b, b, 0.5),
        ("break.birch_frozen", &birch, b, b.frozen(0.34, -1.), 0.5),
    ] {
        let c = pull(tree, home, now, rope);
        let used = strained(tree, strongest(&c), rope * tree.height, false);
        let mut draw = Draw(7);
        let n = 2000;
        let broken = (0..n)
            .filter(|_| used * draw.factor(SCATTER[0]) > draw.factor(SCATTER[1]))
            .count();
        judge(bench, id, broken as f64 / n as f64);
    }
}

fn damage(bench: &mut Bench) {
    let oak = Tree::new(&OAK, 0.15, 9.);
    // Force that tilts the stem by one degree, with a trench so many stem
    // diameters from the bark on the pulled side.
    let tilts = |trench: Option<f64>| {
        let mut roots = grown(&oak, free(1.0), free(1.0));
        if let Some(far) = trench {
            roots.cut(-DVec3::X, (far + 0.5) * oak.dbh);
        }
        let angle = 1f64.to_radians();
        let c = pull_over(&oak, &mut roots, ROPE * oak.height, 0.1);
        at(&c, angle) - oak.mass() * STANDARD_GRAVITY * oak.centre() * angle.sin()
    };
    let whole = tilts(None);
    for (id, far) in [
        ("cut.trench_3", 3.),
        ("cut.trench_2", 2.),
        ("cut.trench_1", 1.),
        ("cut.trench_0", 0.),
    ] {
        judge(bench, id, 1. - tilts(Some(far)) / whole);
    }
    // The plate of 1.0 m asks for this stem.
    let robinia = Tree::thick(&OAK, (1f64 / 2.65).powf(1. / 0.77));
    let home = silty(1.2, 0.3);
    let left = |gone| peak(&pull(&robinia, home, home.without(gone), ROPE));
    let whole = left(0.);
    judge(bench, "flood.scour_25", 1. - left(0.25) / whole);
    judge(bench, "flood.scour_50", 1. - left(0.50) / whole);
}

fn stumps(bench: &mut Bench) {
    for (id, d) in [("lift.stump_30", 0.23), ("lift.stump_45", 0.344)] {
        let roots = grown(&Tree::thick(&SPRUCE, d), free(0.6), free(0.6));
        judge(bench, id, roots.lifts() / 1e3);
    }
}

/// DBH, height and measured period of 24 spruces near Davos (Jonsson 2007).
const DAVOS: [[f64; 3]; 24] = include!("../../../oxel-plants/data/davos.in");
fn sway(bench: &mut Bench) {
    let period = |kind, d, h| {
        let tree = Tree::new(kind, d, h);
        Chain::new(&tree, 40, rocks(&tree, &free(1.2))).period(STANDARD_GRAVITY)
    };
    for (id, kind, d, h) in [
        ("sway.norway_22", &SPRUCE, 0.22, 20.7),
        ("sway.norway_38", &SPRUCE, 0.38, 24.6),
        ("sway.norway_48", &SPRUCE, 0.48, 32.9),
        ("sway.sitka", &SITKA, 0.145, 14.2),
        ("sway.pine_24", &PINE, 0.235, 16.5),
        ("sway.pine_31", &PINE, 0.305, 16.5),
        ("sway.birch_25", &BIRCH, 0.245, 19.9),
        ("sway.birch_28", &BIRCH, 0.279, 16.1),
        ("sway.oak_66", &OAK, 0.656, 18.1),
    ] {
        judge(bench, id, period(kind, d, h));
    }
    let all = DAVOS.map(|[d, h, s]| period(&SPRUCE, d, h) / s);
    judge(bench, "sway.davos", all.iter().sum::<f64>() / 24.);
}

/// A tree in level ground, in still air, on dry land.
fn planted(tree: &Tree, ground: Ground) -> Moving {
    Moving::whole(tree, DVec3::ZERO, grown(tree, ground, ground))
}
fn level(tree: &Moving) -> Around {
    Around::of(tree, |_| Bed::flat(0.), |_| None, |_| DVec3::ZERO)
}
/// The wind over open grass (Davenport's class 3) at a height, over that at
/// another.
fn over_grass(z: f64, top: f64) -> f64 {
    const ROUGH: f64 = 0.03;
    (z.max(2. * ROUGH) / ROUGH).ln() / (top / ROUGH).ln()
}
/// A winch 40 m away on the ground.
fn winch(on: f64, winds: f64) -> Cable {
    Cable {
        on,
        to: dvec3(40., 0., 0.),
        guest: None,
        long: 40f64.hypot(on),
        stiff: 2e5,
        winds,
        most: 1e9,
        pull: 0.,
    }
}

/// Wind that blows at 0.6 of the gust and rises once to it: its mean over the
/// three strongest seconds is the gust, as wind speeds are given. Lower down it
/// blows less.
fn wind(bench: &mut Bench) {
    let tree = Tree::new(&SPRUCE, 0.30, 16.5).in_the_open();
    let throws = |gust: f64| {
        const LONG: f64 = 6.;
        // Mean of sin² over its middle half.
        let mean = 0.5 + 1. / PI;
        let mut t = planted(&tree, free(1.2));
        for i in 0..ticks(30.) {
            let time = f64::from(i) * tick();
            let rises = (time / 5.).min(1.) * 0.6;
            let swell = ((time - 12.) / LONG).clamp(0., 1.);
            let speed = gust * (rises + 0.4 * (PI * swell).sin().powi(2) / mean);
            let wind = |p: DVec3| dvec3(speed * over_grass(p.y, tree.height), 0., 0.);
            let around = Around::of(&t, |_| Bed::flat(0.), |_| None, wind);
            t.step(tick(), &around, &mut [], &mut []);
            if t.lean() > 1. || t.strain()[1] >= 1. {
                return true;
            }
        }
        false
    };
    let (mut low, mut high) = (10., 90.);
    for _ in 0..10 {
        let mid = 0.5 * (low + high);
        if throws(mid) { high = mid } else { low = mid }
    }
    judge(bench, "wind.uproot", high);
}

/// A tree that is let go from a small lean against the same beam solved as an
/// eigenvalue, on ground as stiff as the roots are in that sway.
fn sways(bench: &mut Bench) {
    let tree = Tree::new(&SPRUCE, 0.38, 24.6);
    let mut t = planted(&tree, free(1.2));
    let (mut x, mut foot) = (vec![], vec![]);
    let dt = tick() / 4.;
    for i in 0..4 * ticks(30.) {
        let mut rope = [Cable {
            stiff: 10.,
            long: 0.,
            ..winch(12., 0.)
        }];
        let ropes = if i < 4 * ticks(5.) {
            &mut rope[..]
        } else {
            &mut []
        };
        let around = level(&t);
        t.begin();
        t.step(dt, &around, &mut [], ropes);
        if i > 4 * ticks(6.) {
            x.push(t.point(24.)[0].x);
            foot.push([t.links[0].axis().x, t.books.roots_moment.z / dt]);
        }
    }
    let middle = x.iter().sum::<f64>() / x.len() as f64;
    let ups: Vec<_> = (1..x.len())
        .filter(|&i| x[i - 1] < middle && x[i] >= middle)
        .collect();
    let period = (ups[ups.len() - 1] - ups[0]) as f64 / (ups.len() - 1) as f64 * dt;
    bench.curve(
        "top",
        ["s", "m"],
        x.iter()
            .enumerate()
            .step_by(12)
            .map(|(i, x)| [i as f64 * dt, *x]),
    );
    let [turns, moments] = [0, 1].map(|k| {
        let all = foot.iter().map(|f| f[k]);
        all.clone().fold(f64::MIN, f64::max) - all.fold(f64::MAX, f64::min)
    });
    let ground = moments / turns;
    judge(
        bench,
        "sway.engine",
        period / Chain::new(&tree, 40, ground).period(STANDARD_GRAVITY),
    );
}

/// One tree pulled over by a slow winch. Gives the largest pull, the largest
/// moment of the roots, and the lean over time from 5 degrees on.
fn felled(tree: &Tree, chain: Chain, rate: f64) -> (f64, f64, Vec<[f64; 2]>) {
    let mut t = Moving::of(chain, tree, DVec3::ZERO, grown(tree, free(1.2), free(1.2)));
    let mut ropes = [winch(0.35 * tree.height, 0.1)];
    let (mut pull, mut moment, mut path) = (0f64, 0f64, vec![]);
    for i in 0..(rate * 60.).round() as usize {
        t.begin();
        let around = level(&t);
        t.step(1. / rate, &around, &mut [], &mut ropes);
        pull = pull.max(ropes[0].pull);
        moment = moment.max(t.books.roots_moment.z * rate);
        let to = t.point(0.35 * tree.height)[0] - t.at;
        let lean = to.x.atan2(to.y).to_degrees();
        if lean > 5. {
            path.push([i as f64 / rate, lean]);
        }
        if t.lean() > 60f64.to_radians() {
            break;
        }
    }
    (pull, moment, path)
}
fn falls(bench: &mut Bench) {
    let tree = Tree::new(&SPRUCE, 0.30, 25.4);
    let few = || Chain::few(&tree, 1e15);
    let slow = peak(&pull(&tree, free(1.2), free(1.2), 0.35));
    let (coarse, ..) = felled(&tree, few(), 1. / tick());
    let (_, moment, path) = felled(&tree, few(), 240.);
    let (fine, ..) = felled(&tree, few(), 480.);
    bench.curve("lean", ["s", "deg"], path.iter().copied());
    judge(bench, "fall.static", moment / slow);
    judge(bench, "fall.rate", coarse / fine);
    // Both from the moment at which they lean by 5 degrees.
    let (.., rod) = felled(&tree, Chain::of(&tree, vec![0., tree.height], 1e15), 240.);
    let far = path
        .iter()
        .zip(&rod)
        .map(|(a, b)| (a[1] - b[1]).abs())
        .fold(0., f64::max);
    judge(bench, "fall.path", far);
}

fn lands(bench: &mut Bench) {
    let rest = |rate: f64| {
        let tree = Tree::new(&SPRUCE, 0.30, 25.4);
        let mut t = planted(&tree, free(1.2)).part(0.3).expect("tall enough");
        let mut ropes = [winch(9., 0.3)];
        for _ in 0..(rate * 40.).round() as usize {
            // The butt stands on its stump until it slips off.
            let stump = |p: DVec3| Bed::flat(if p.x.hypot(p.z) < 0.17 { 0.3 } else { 0. });
            let around = Around::of(&t, stump, |_| None, |_| DVec3::ZERO);
            let pulls = if t.lean() < 0.3 {
                &mut ropes[..]
            } else {
                &mut []
            };
            t.step(1. / rate, &around, &mut [], pulls);
        }
        t.joints()
    };
    let (coarse, fine) = (rest(1. / tick()), rest(480.));
    // The thin end lies on the ground or on one of its limbs, as chance has it.
    let far = coarse
        .iter()
        .zip(&fine)
        .rev()
        .skip(1)
        .map(|(a, b)| (*a - *b).length());
    judge(bench, "land.rate", far.fold(0., f64::max));
}

/// How the longest step at which a tree sways compares with a short one.
fn steps(bench: &mut Bench) {
    let tree = Tree::new(&SPRUCE, 0.38, 24.6);
    let gust = |rate: usize| {
        let mut t = planted(&tree, free(1.2));
        let mut most = 0f64;
        for i in 0..rate * 20 {
            let time = i as f64 / rate as f64;
            let blows = 10. + 10. * (2. * PI * time / 3.2).sin();
            let around = Around::of(&t, |_| Bed::flat(0.), |_| None, |_| dvec3(blows, 0., 0.));
            t.step(1. / rate as f64, &around, &mut [], &mut []);
            most = most.max(t.lean());
        }
        most
    };
    judge(bench, "steps.gust", gust(20) / gust(480));
    let damping = |rate: usize| {
        let mut t = planted(&tree, free(1.2));
        let mut x = vec![];
        for i in 0..rate * 40 {
            let mut rope = [Cable {
                stiff: 10.,
                long: 0.,
                ..winch(12., 0.)
            }];
            let ropes = if i < 5 * rate { &mut rope[..] } else { &mut [] };
            let around = level(&t);
            t.step(1. / rate as f64, &around, &mut [], ropes);
            if i > 5 * rate {
                x.push(t.point(24.)[0].x);
            }
        }
        let rests = x[x.len() - 1];
        let peaks: Vec<f64> = x
            .windows(3)
            .filter(|w| w[1] > w[0] && w[1] >= w[2])
            .map(|w| w[1] - rests)
            .take(6)
            .collect();
        (peaks[0] / peaks[5]).ln() / (2. * PI * 5.)
    };
    judge(bench, "steps.damping", damping(20) / damping(480));

    let trees = [
        (&SPRUCE, 0.2),
        (&SPRUCE, 0.38),
        (&PINE, 0.3),
        (&BIRCH, 0.25),
        (&OAK, 0.3),
        (&PALM, 0.25),
    ];
    let drawn = trees.map(|(kind, dbh)| {
        let tree = Tree::thick(kind, dbh);
        let mut t = planted(&tree, free(1.2));
        t.calm(8.);
        for _ in 0..20 * 40 {
            let around = Around::of(&t, |_| Bed::flat(0.), |_| None, |_| dvec3(10., 0., 0.));
            t.step(1. / 20., &around, &mut [], &mut []);
        }
        Sway::of(&tree, STANDARD_GRAVITY).top / t.point(tree.height)[0].x
    });
    judge(bench, "sway.drawn", drawn.iter().sum::<f64>() / 6.);
}

fn loam(_: [f64; 2]) -> Column {
    Column {
        soil: [0.12, 0.42, 0.66, 0.],
        moisture: 0.3,
        ..Column::default()
    }
}
fn top(d: &Drawn) -> DVec3 {
    let l = d.links.last().expect("a tree has links");
    l.put(l.span[1] * DVec3::Y) + DVec3::from_array(d.origin.relative_to(Location::ZERO))
}
/// A cable pulls a tree to half of what it bears and lets go. Wind blows.
fn wakes(bench: &mut Bench) {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let tree = Tree::new(&SPRUCE, 0.30, 25.4);
    let name = forest.plant(&mut world, tree, Location::ZERO, 0.);
    world.set_wind(Wind {
        speed: 12.,
        towards: 0.,
        roughness: 0.1,
    });
    let on = 0.35 * tree.height;
    let half = 0.5 * peak(&pull(&tree, free(1.2), free(1.2), 0.35)) / on;
    let post = End::Place(Location::new(40., 1., 0.));
    let cable = forest.tie(&mut world, name, on, post);
    forest.wind(&mut world, cable, 0.1, 1e6);
    let (mut first, mut back) = (f64::NAN, 0.);
    let mut lean: Vec<[f64; 2]> = vec![];
    let mut tied = true;
    for i in 0..ticks(120.) {
        world.step_empty(tick(), Location::ZERO);
        let moved = forest.moved(&world);
        let Some(body) = moved.first() else {
            if let Some([_, last]) = lean.last().filter(|_| !tied) {
                back = *last;
                break;
            }
            continue;
        };
        if first.is_nan() {
            first = (top(body) - tree.height * DVec3::Y).length();
        }
        let axis = body.links[0].turn * DVec3::Y;
        lean.push([
            f64::from(i) * tick(),
            axis.y.clamp(-1., 1.).acos().to_degrees(),
        ]);
        if tied && forest.cable(&world, cable).is_some_and(|c| c.0[0] > half) {
            forest.untie(&mut world, cable);
            tied = false;
        }
        if body.asleep {
            // It stays the body that it is, as crooked as it stands.
            break;
        }
    }
    bench.curve("lean", ["s", "deg"], lean);
    judge(bench, "swap.jump", first);
    judge(bench, "swap.back", if tied { f64::NAN } else { back });
}
/// A cable throws a tree and drags it away until its roots are bare.
fn books(bench: &mut Bench) {
    let mut world = Domain::new_empty(loam);
    let forest = Forest::join(&mut world);
    let tree = Tree::new(&SPRUCE, 0.15, 10.);
    let name = forest.plant(&mut world, tree, Location::ZERO, 0.);
    let cable = forest.tie(&mut world, name, 3., End::Place(Location::new(40., 1., 0.)));
    forest.wind(&mut world, cable, 1., 1e5);
    let (mut lost, mut most) = (0f64, 0f64);
    for i in 0..ticks(40.) {
        if i == ticks(30.) {
            forest.untie(&mut world, cable);
        }
        world.step_empty(tick(), Location::ZERO);
        let (is, out) = (world.inventory(), forest.carried(&world));
        let [a, b, c, d] = is.minerals_m3;
        let changed = [a, b, c, d, is.water_equivalent_m3()];
        let off = changed.iter().zip(out).map(|(g, o)| (g + o).abs());
        lost = off.fold(lost, f64::max);
        most = most.max(out.iter().sum());
    }
    let borne = DVec3::from_array(forest.borne(&world));
    let ground = DVec3::from_array(world.diagnostics().ground_impulse_ns);
    judge(bench, "books.soil", lost / most);
    judge(
        bench,
        "books.push",
        (ground + borne).length() / borne.length(),
    );
}
/// A dowel: a trunk without taper, limbs or leaves.
static DOWEL: Species = Species {
    name: "dowel",
    green: 600.,
    crown: 0.,
    width: [0., 0.],
    taper: 0.,
    ..PINE
};
/// A dowel on the ground, across a flow along X.
fn dowel(d: f64, long: f64) -> Moving {
    let flat = DQuat::from_rotation_x(0.5 * PI);
    Moving::trunk(&Tree::new(&DOWEL, d, long), dvec3(0., 0.5 * d, 0.), flat)
}
/// Mean speed of shallow water over gravel, from the law of the wall.
fn over_gravel(depth: f64, slope: f64, grain: f64) -> f64 {
    2.5 * (STANDARD_GRAVITY * depth * slope).sqrt() * (11. * depth / (2. * grain)).max(1.).ln()
}
/// The flume of Braudrick, twelve times larger: slope 1 %, dowels of 0.0254 by
/// 0.3 m, roots of 0.0381 m, grains of 8 mm.
fn start(bench: &mut Bench) {
    const SIZE: f64 = 12.;
    let (d, long) = (0.0254 * SIZE, 0.3 * SIZE);
    let floats = d * water::draught(DOWEL.green);
    let starts = |roots: Option<[f64; 2]>| {
        let mut log = dowel(d, long);
        if let Some([wide, thick]) = roots {
            let wood = DOWEL.green * PI / 4. * wide * wide * thick;
            log.root(Plate::bare(0.5 * wide, thick, wood));
            log.at.y = 0.5 * wide;
        }
        for i in 0..ticks(200.) {
            let deep = floats * (0.2 + 1.6 * f64::from(i) / f64::from(ticks(200.)));
            let speed = over_gravel(deep, 0.01, 0.008 * SIZE);
            let water = Some(Flow {
                level: deep,
                speed: dvec3(speed, 0., 0.),
            });
            // It lies between two grains.
            let bed = Bed {
                rough: 0.004 * SIZE,
                ..Bed::flat(0.)
            };
            let around = Around::of(&log, |_| bed, |_| water, |_| DVec3::ZERO);
            log.step(tick(), &around, &mut [], &mut []);
            if log.point(0.5 * long)[0].x > d {
                return deep / floats;
            }
        }
        f64::NAN
    };
    judge(bench, "float.start_across", starts(None));
    let roots = [0.0381 * SIZE, 0.02 * SIZE];
    judge(bench, "float.start_rootwad", starts(Some(roots)));
}
fn drift(bench: &mut Bench) {
    let mut log = dowel(0.3, 5.);
    log.at.y = 1.6;
    let water = Some(Flow {
        level: 1.5,
        speed: dvec3(1.5, 0., 0.),
    });
    for _ in 0..ticks(120.) {
        let around = Around::of(&log, |_| Bed::flat(0.), |_| water, |_| DVec3::ZERO);
        log.step(tick(), &around, &mut [], &mut []);
    }
    let [at, speed] = log.point(2.5);
    judge(bench, "drift.draught", (1.5 - (at.y - 0.15)) / 0.3);
    judge(bench, "drift.speed", speed.x / 1.5);
}

/// DBH and height, m, measured rupture, MPa, and stiffness, GPa; mass of the
/// trolley, kg, height of the hit, m, slope of the wires, degrees, and the
/// energy that the tree could take, kJ. Tables 1, 5 and 6 of Lundström 2009.
#[rustfmt::skip]
const TROLLEY: [[f64; 8]; 15] = [
    [0.35, 26., 57.8, 11.8, 692., 0.83, 27., 90.],
    [0.48, 33., 49.0, 12.8, 692., 1.10, 27., 131.],
    [0.44, 30., 44.4, 14.5, 692., 0.72, 30., 169.],
    [0.58, 35., 57.1, 17.0, 792., 0.95, 26., 226.],
    [0.43, 28., 54.6, 14.5, 792., 1.20, 26., 129.],
    [0.22, 21., 59.7, 16.5, 492., 1.20, 26., 11.],
    [0.38, 23., 54.2, 12.3, 492., 1.16, 29., 54.],
    [0.35, 26., 53.3, 12.8, 592., 1.36, 28., 50.],
    [0.50, 35., 49.0, 12.3, 792., 1.40, 30., 137.],
    [0.51, 32., 46.5, 12.8, 792., 1.48, 27., 162.],
    [0.40, 31., 51.2, 12.8, 892., 1.85, 32., 96.],
    [0.39, 34., 61.6, 15.3, 892., 0.70, 33., 128.],
    [0.49, 33., 63.1, 15.3, 592., 0.90, 33., 159.],
    [0.43, 32., 60.5, 13.9, 492., 1.80, 33., 98.],
    [0.43, 32., 50.0, 13.3, 492., 0.95, 35., 139.],
];
/// How a tree took a hit: whether it stands, whether its stem broke, and the
/// share of the energy that went below the ground until the trolley stopped: into roots and
/// soil that gave way, and into the plate that moves (groups IV to VII of table 6).
struct Took {
    stands: bool,
    breaks: bool,
    below: f64,
}
/// A trolley on its wires, about to hit a tree with an energy, and the way that it goes.
fn rolls(tree: &Tree, row: &[f64; 8], energy: f64) -> (Moving, [Guest; 1], DVec3) {
    let [.., mass, height, slope, _] = *row;
    let slope = slope.to_radians();
    let way = dvec3(slope.cos(), -slope.sin(), 0.);
    let speed = (2. * energy / mass).sqrt();
    let guest = [Guest {
        name: 0,
        at: dvec3(-0.5 * tree.diameter(height) - 0.01, height, 0.),
        turn: DQuat::IDENTITY,
        speed: speed * way,
        spin: DVec3::ZERO,
        // On its wires it only goes one way.
        mobility: std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                if i < 3 && j < 3 {
                    way[i] * way[j] / mass
                } else {
                    0.
                }
            })
        }),
        shapes: vec![Shape::of(&Piece::block([
            [-0.6, -0.15, -0.3],
            [0., 0.15, 0.3],
        ]))],
        size: 0.7,
        got: [DVec3::ZERO; 2],
    }];
    let roots = grown(tree, davos(), davos());
    (Moving::struck(tree, DVec3::ZERO, roots, height), guest, way)
}
/// The tree of a row of the table.
fn hit_tree(row: &[f64; 8]) -> Tree {
    let [d, h, rupture, stiff, ..] = *row;
    let kind = Species {
        rupture: rupture * 1e6,
        stiffness: stiff * 1e9,
        ..SPRUCE
    };
    Tree::new(Box::leak(Box::new(kind)), d, h)
}
fn trolley(tree: &Tree, row: &[f64; 8], energy: f64, rate: f64) -> Took {
    let (mut t, mut guest, way) = rolls(tree, row, energy);
    let speed = guest[0].speed.length();
    let dt = 1. / rate;
    let (mut roots, mut below) = (0., None);
    let took = |below: Option<f64>, stands, breaks| Took {
        stands,
        breaks,
        below: below.unwrap_or(f64::NAN),
    };
    for i in 0..(rate * 8.).round() as usize {
        t.begin();
        let around = level(&t);
        let at = t.at;
        t.step(dt, &around, &mut guest, &mut []);
        let (force, moment) = (
            t.books.roots,
            t.books.roots_moment - at.cross(t.books.roots),
        );
        roots -= force.dot(t.speed) + moment.dot(t.links[0].spin);
        if below.is_none() && guest[0].speed.dot(way) < 0.03 * speed {
            below = Some((roots + t.foot_goes()) / energy);
        }
        let [z, used] = t.strain();
        // Tops that whip off leave the tree standing, as they did there.
        if used >= 1. && z < 0.35 * tree.height {
            return took(below, false, true);
        }
        if t.lean() > 0.6 {
            return took(below, false, false);
        }
        if i as f64 > rate * 3. && t.still() {
            break;
        }
    }
    took(below, true, false)
}
fn hit(bench: &mut Bench) {
    let most = |row: &[f64; 8], rate: f64| {
        let tree = hit_tree(row);
        let measured = row[7] * 1e3;
        let (mut low, mut high) = (0.1 * measured, 5. * measured);
        let (mut below, mut breaks) = (f64::NAN, false);
        for _ in 0..7 {
            let mid = (low * high).sqrt();
            let took = trolley(&tree, row, mid, rate);
            if took.stands {
                (low, below) = (mid, took.below);
            } else {
                (high, breaks) = (mid, took.breaks);
            }
        }
        ((low * high).sqrt(), below, breaks)
    };
    let all = TROLLEY.map(|row| most(&row, 1920.));
    let n = all.len() as f64;
    let ratios: Vec<f64> = all
        .iter()
        .zip(TROLLEY)
        .map(|(a, r)| a.0 / (1e3 * r[7]))
        .collect();
    bench.curve(
        "taken",
        ["kJ measured", "kJ"],
        all.iter().zip(TROLLEY).map(|(a, r)| [r[7], a.0 / 1e3]),
    );
    judge(bench, "hit.capacity", ratios.iter().sum::<f64>() / n);
    let middle = ratios.iter().map(|r| r.ln()).sum::<f64>() / n;
    let spread = ratios
        .iter()
        .map(|r| (r.ln() - middle).powi(2))
        .sum::<f64>()
        / n;
    judge(bench, "hit.scatter", spread.sqrt());
    judge(bench, "hit.below", all.iter().map(|a| a.1).sum::<f64>() / n);
    judge(
        bench,
        "hit.breaks",
        all.iter().filter(|a| a.2).count() as f64 / n,
    );
    let coarse = TROLLEY
        .iter()
        .zip(&all)
        .map(|(row, fine)| most(row, 4. / tick()).0 / fine.0);
    judge(bench, "hit.rate", coarse.sum::<f64>() / n);
    // Tree A8 was filmed: 592 kg at 13.3 m/s, and what had moved after 34 ms.
    let row = &TROLLEY[7];
    let (mut t, mut guest, _) = rolls(&hit_tree(row), row, 0.5 * 592. * 13.3 * 13.3);
    let dt = 1. / 1920.;
    let mut until = None;
    for i in 0..400 {
        let around = level(&t);
        t.step(dt, &around, &mut guest, &mut []);
        // Its front begins a centimetre from the bark.
        if until.is_none() && !t.is_touched() {
            continue;
        }
        if i >= *until.get_or_insert(i + (0.034 / dt) as usize) {
            break;
        }
    }
    judge(bench, "hit.turns", t.lean().to_degrees());
    judge(bench, "hit.slides", 1e3 * t.at.x);
    judge(bench, "hit.moves", 1e3 * t.point(2.1)[0].x);
}

/// What gave way as a pickup ran into a tree: its stem, its roots, or both.
struct Yields {
    stem: bool,
    roots: bool,
}
/// 2.1 t on four springs, with the front 0.41 to 1.3 m above the ground, up against a tree at a
/// steady 1.5 m/s or let go at a speed.
fn rammed(tree: &Tree, ground: Ground, speed: f64, pushed: bool) -> Yields {
    const MASS: f64 = 2100.;
    const HIGH: f64 = 0.72;
    const SPRING: f64 = 4e4;
    let block = |low, high| Shape::of(&Piece::block([low, high]).gives(Gives::SHEET));
    let inertia = [700., 3600., 3600.];
    let mut truck = [Guest {
        name: 0,
        at: dvec3(-2.3 - 0.5 * tree.dbh - 0.2, HIGH, 0.),
        turn: DQuat::IDENTITY,
        speed: speed * DVec3::X,
        spin: DVec3::ZERO,
        mobility: std::array::from_fn(|i| {
            std::array::from_fn(|j| match (i == j, i) {
                (true, 0..3) => 1. / MASS,
                (true, _) => 1. / inertia[i - 3],
                _ => 0.,
            })
        }),
        shapes: vec![
            block([-2.5, -0.31, -1.], [2.3, 0.59, 1.]),
            block([-0.6, 0.58, -0.93], [0.6, 1.5, 0.93]),
        ],
        size: 3.4,
        got: [DVec3::ZERO; 2],
    }];
    let mut parts = vec![Moving::struck(
        tree,
        DVec3::ZERO,
        grown(tree, ground, ground),
        // Over the lower edge of its front, as in the woods.
        HIGH - 0.11,
    )];
    let dt = 0.25 * tick();
    let mut stem = false;
    for _ in 0..(4. / dt) as usize {
        for mut part in std::mem::take(&mut parts) {
            let around = level(&part);
            part.once(dt, &around, &mut truck, &mut []);
            let top = part.snap(0.5);
            // Tops that whip off do not count, as in table 5.
            let low = |z: f64| z < 0.35 * tree.height;
            let torn = part.links.iter().any(|l| l.tear.is_some() && low(l.from));
            stem |= torn || top.as_ref().is_some_and(|top| low(top.span()[0]));
            parts.extend([part].into_iter().chain(top));
        }
        let truck = &mut truck[0];
        for (x, z) in [(-1.3, -0.84), (-1.3, 0.84), (1.3, -0.84), (1.3, 0.84)] {
            let arm = truck.turn * dvec3(x, 0., z);
            let down = HIGH + 0.25 * MASS * STANDARD_GRAVITY / SPRING - (truck.at + arm).y;
            let push = SPRING * down - 4e3 * truck.speed(truck.at + arm).y;
            let push = push.max(0.) * dt * DVec3::Y;
            truck.take([push, arm.cross(push)]);
        }
        truck.take([-MASS * STANDARD_GRAVITY * dt * DVec3::Y, DVec3::ZERO]);
        if pushed {
            truck.speed.x = speed;
        }
        truck.drift(dt);
    }
    // A stump that sinks back into its hole has not come out.
    let foot = parts.iter().find(|p| p.plate.is_some()).expect("a foot");
    Yields {
        stem,
        roots: !foot.is_rooted() || foot.lean() > 0.35,
    }
}
/// Break or tip over, over species, thickness, soil and speed.
fn knock(bench: &mut Bench) {
    let shallow = Ground::new([0.1, 0.35, 0.55, 0.], 0.3, 0.3);
    let run = |kinds: &[&'static Species], soils: &[Ground], speeds: &[f64], pushed: bool| {
        let mut all = vec![];
        for kind in kinds {
            for d in [0.08, 0.14, 0.2, 0.3, 0.45, 0.6] {
                for soil in soils {
                    for &speed in speeds {
                        all.push(rammed(&Tree::thick(kind, d), *soil, speed, pushed));
                    }
                }
            }
        }
        all.retain(|y| y.stem || y.roots);
        all
    };
    let share = |all: &[Yields], of: fn(&Yields) -> bool| {
        all.iter().filter(|y| of(y)).count() as f64 / all.len() as f64
    };
    let conifers = [&SPRUCE, &PINE];
    let every = [&SPRUCE, &PINE, &BIRCH, &OAK];
    let slow = run(&conifers, &[free(0.6), gley(0.6), shallow], &[1.5], true);
    judge(bench, "knock.slow", share(&slow, |y| y.roots && !y.stem));
    let blows = [8., 15.];
    let there = run(&every, &[davos()], &blows, false);
    let firm = run(&every, &[free(1.2)], &blows, false);
    let weak = run(&every, &[gley(1.2), shallow], &blows, false);
    judge(bench, "knock.stem", share(&there, |y| y.stem && !y.roots));
    let both = |all: &[Yields]| share(all, |y| y.roots && y.stem);
    judge(bench, "knock.both", both(&there));
    judge(bench, "knock.both_firm", both(&firm));
    let tips = |all: &[Yields]| share(all, |y| y.roots && !y.stem);
    judge(bench, "knock.weak", tips(&weak) - tips(&firm));
}

fn float(bench: &mut Bench) {
    for density in [400., 600., 800., 950.] {
        let id = format!("float.draught_{density}");
        judge(bench, &id, water::draught(density));
    }
    let months = |k: &Species| water::sinks_after(k.green, k.basic, 0.25) / (86400. * 30.4);
    judge(bench, "sink.spruce", months(&SPRUCE));
    judge(bench, "sink.birch", months(&BIRCH));
}

fn mass(bench: &mut Bench) {
    let spruce = Tree::new(&SPRUCE, 0.30, 23.1);
    let crown = spruce.crown_mass() / spruce.stem_mass();
    judge(bench, "form.crown_spruce", crown);
    for (id, kind, d, h) in [
        ("form.stem_spruce", &SPRUCE, 0.40, 27.5),
        ("form.stem_birch", &BIRCH, 0.30, 18.9),
    ] {
        let dry = Tree::new(kind, d, h).stem_volume() * kind.basic;
        judge(bench, id, dry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Targets in `crates/oxel-plants/data/expected.json` that no rig reads, and why.
    const LEFT_OUT: [&str; 2] = [
        // Times on a clock differ between machines and belong in a benchmark of their own.
        "cost.forest",
        "cost.fall",
    ];

    #[test]
    fn every_target_is_read() {
        let here = include_str!("plants.rs");
        let missing: Vec<_> = TARGETS
            .ids()
            .filter(|id| {
                !LEFT_OUT.contains(id)
                    && !here.contains(&format!("\"{id}\""))
                    && !id.starts_with("float.draught_")
            })
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        assert!(LEFT_OUT.iter().all(|id| TARGETS.ids().any(|t| t == *id)));
        for &(_, ids) in GAPS {
            for &id in ids {
                assert!(TARGETS.ids().any(|t| t == id), "unknown gap target {id}");
            }
        }
    }
}
