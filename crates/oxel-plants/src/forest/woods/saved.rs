//! Only stems somebody has sawn, by name and height and with their original growth, so that another
//! forest density cannot grow different wood in them.
use super::*;
use crate::{
    forest::{Cuts, Forest, drawn::Break, piece::Past},
    moving::motion::Motion,
    species::{BIRCH, HAZEL, OAK, PALM, PINE, SITKA, SPRUCE},
};
use oxel_ground::{Clod, Domain};
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Serialize, Deserialize)]
struct Part {
    origin: Location,
    motion: Motion,
    ends: [Edge; 2],
    end_cuts: [Option<Box<Cuts>>; 2],
    breaks: [Option<Break>; 2],
    work: Option<Box<Sawing>>,
    perch: Option<f64>,
    past: Past,
}

#[derive(Serialize, Deserialize)]
struct StemRecord {
    name: Name,
    seed: u64,
    species: String,
    dbh: f64,
    height: f64,
    dead: f64,
    open: f64,
    yaw: f64,
    leans: [f64; 2],
    canopy: Canopy,
    tough: f64,
    parts: Vec<Part>,
}

/// Wood which has been checked in full before displacing any standing tree.
pub struct SavedCuts(Vec<(Stem, StemRecord)>);

fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("saved wood: {message}"))
}

impl StemRecord {
    fn stem(&self) -> Option<Stem> {
        let kind = [&SPRUCE, &SITKA, &PINE, &BIRCH, &OAK, &PALM, &HAZEL]
            .into_iter()
            .find(|k| k.name == self.species)?;
        let at = self.parts.first()?.origin;
        if !(0.0..=1.).contains(&self.open)
            || !(0.0..=1000.).contains(&self.dead)
            || !(0.001..=10.).contains(&self.dbh)
            || !(0.01..=200.).contains(&self.height)
            || !self.yaw.is_finite()
            || !self.leans.into_iter().all(f64::is_finite)
            || !(0.0..=100.).contains(&self.tough)
            || !self.canopy.top.is_finite()
            || !self.canopy.thick.is_finite()
        {
            return None;
        }
        Some(Stem {
            name: self.name,
            seed: self.seed,
            at,
            yaw: self.yaw,
            leans: self.leans,
            tree: Tree {
                kind,
                dbh: self.dbh,
                height: self.height,
                open: self.open,
                dead: self.dead,
            },
        })
    }
}

impl Part {
    fn valid(&self, stem: &Stem, from: f64) -> bool {
        let (h, past) = (self.work.as_ref().map(|w| w.height()), &self.past);
        let broke = |b: Break| b.energy.is_finite() && b.long.is_finite() && b.age.is_finite();
        let broke = |b: Break| broke(b) && b.age >= 0.;
        let end =
            |(b, e): (Option<Break>, Edge)| (e == Edge::Torn) == b.is_some() && b.is_none_or(broke);
        let volume = |c: &Clod| c.soil.iter().sum::<f64>();
        let clod = |c: Clod| {
            let [a, b, d, e] = c.soil;
            volume(&c) <= past.dug + 1e-10
                && [a, b, d, e, c.water]
                    .into_iter()
                    .all(|x| x.is_finite() && x >= 0.)
                && c.turf.into_iter().chain([c.moisture]).all(f64::is_finite)
        };
        let [a, b] = past.gave;
        let known = [past.stood, past.tears, past.up, past.dug, past.loose, a, b];
        let (pit, own) = (past.pit.1, past.clod);
        let most = (i128::MAX / 2) as u128;
        self.motion.valid(from, &stem.tree, h)
            && self.origin.chart == stem.at.chart
            && self.origin.local == [0.; 3]
            && self.origin.cell.iter().all(|x| x.unsigned_abs() <= most)
            && self.work.as_ref().is_none_or(|w| w.valid(stem))
            && self.end_cuts.iter().flatten().all(|c| c.valid(&stem.tree))
            && self.breaks.into_iter().zip(self.ends).all(end)
            && (0.0..=1.).contains(&past.gust)
            && (0.0..=1.).contains(&past.sways)
            && known.into_iter().all(f64::is_finite)
            && past.pit.0.is_finite()
            && match (self.motion.plate(), own) {
                (None, Some(_)) => false,
                (Some(p), c) if p.roots.is_none() => {
                    c.is_some_and(|c| pit == -p.radius && (p.soil - c.mass()).abs() < 1e-8)
                }
                (Some(p), Some(_)) => (-p.radius..=p.radius).contains(&pit),
                (_, None) => pit == f64::INFINITY && past.dug == 0.,
            }
            && own.is_none_or(clod)
    }
}

impl Forest {
    pub const CUT_VERSION: u32 = 1;

    /// Begin holding the terrain as soon as the first order for work is queued.
    pub fn keeps_record(&self, world: &Domain) -> bool {
        let woods = self.see(world);
        let works = |order: &Order| matches!(order, Order::Work(_));
        !woods.sawn.is_empty() || woods.orders.iter().any(works)
    }

    /// A new record when work was done, a cut tree moved, or a log settled.
    pub fn cut_record(&self, world: &mut Domain) -> io::Result<Option<Vec<u8>>> {
        if !self.see(world).saw_dirty {
            return Ok(None);
        }
        let mut woods = self.edit(world);
        let mut records = BTreeMap::new();
        let sawn = woods.pieces.iter().map(|p| p.1);
        for p in sawn.filter(|p| woods.sawn.contains(&p.name)) {
            let t = p.body.tree;
            let stem = records.entry(p.name).or_insert_with(|| StemRecord {
                name: p.name,
                seed: p.seed,
                species: t.kind.name.into(),
                dbh: t.dbh,
                height: t.height,
                open: t.open,
                dead: t.dead,
                yaw: p.yaw,
                leans: p.leans,
                canopy: p.canopy,
                tough: p.body.tough,
                parts: Vec::new(),
            });
            let below = p.perch.and_then(|s| woods.pieces.get(s));
            let perch = below.filter(|b| b.name == p.name).map(|b| b.body.span()[1]);
            stem.parts.push(Part {
                origin: p.origin,
                motion: Motion::of(&p.body),
                ends: p.ends,
                end_cuts: p.end_cuts.clone(),
                work: p.sawing.clone(),
                perch,
                breaks: p.breaks,
                past: p.past,
            });
        }
        let mut records: Vec<_> = records.into_values().collect();
        let order = |a: &Part, b: &Part| a.motion.high().total_cmp(&b.motion.high());
        records
            .iter_mut()
            .for_each(|stem| stem.parts.sort_unstable_by(order));
        let bytes = postcard::to_allocvec(&records).map_err(invalid)?;
        woods.saw_dirty = false;
        Ok(Some(bytes))
    }

    /// Validate every part and both sides of every joint before changing a tree.
    pub fn read_cuts(&self, world: &Domain, version: u32, bytes: &[u8]) -> io::Result<SavedCuts> {
        if version != Self::CUT_VERSION {
            return Err(invalid(format!("unknown version {version}")));
        }
        let (records, tail): (Vec<StemRecord>, _) =
            postcard::take_from_bytes(bytes).map_err(invalid)?;
        if !tail.is_empty() {
            return Err(invalid("extra bytes"));
        }
        let woods = self.see(world);
        let existing: BTreeSet<_> = woods.pieces.iter().map(|(_, p)| p.name).collect();
        let mut last: Option<Name> = None;
        let mut ready = Vec::with_capacity(records.len());
        for record in records {
            let name = record.name;
            let far = |x: &i128| x.unsigned_abs() > (i128::MAX / (4 * SIDE)) as u128;
            let again = last.is_some_and(|n| n >= name) || existing.contains(&name);
            if again || name.tile.iter().any(far) {
                return Err(invalid("invalid or repeated tree name"));
            }
            last = Some(name);
            let stem = record.stem();
            let stem = stem.ok_or_else(|| invalid(format!("invalid tree {name:?}")))?;
            let mut from = 0.;
            let mut cuts = None;
            let mut edge = Edge::Grown;
            let mut splinter = None;
            let fracture = |b: Option<Break>| b.map(|b| (b.long, b.energy));
            for (i, part) in record.parts.iter().enumerate() {
                let under = |h| {
                    record.parts[..i]
                        .iter()
                        .any(|below| h == below.motion.high())
                };
                if !part.valid(&stem, from)
                    || part.end_cuts[0].as_deref() != cuts
                    || fracture(part.breaks[0]) != splinter
                    || part.ends[0] != edge
                    || (i > 0 && edge == Edge::Grown)
                    || !part.perch.is_none_or(under)
                {
                    return Err(invalid(format!("invalid piece of {name:?} at {from:.3} m")));
                }
                cuts = part.end_cuts[1].as_deref();
                edge = part.ends[1];
                splinter = fracture(part.breaks[1]);
                from = part.motion.high();
            }
            if (from - stem.tree.height).abs() > 1e-6 || cuts.is_some() || edge != Edge::Grown {
                return Err(invalid("incomplete stem"));
            }
            ready.push((stem, record));
        }
        Ok(SavedCuts(ready))
    }

    pub fn restore_cuts(&self, world: &mut Domain, records: SavedCuts) {
        let mut woods = self.edit(world);
        for (stem, record) in records.0 {
            woods.sawn.insert(record.name);
            woods.mark(record.name, true);
            let (gravity, grip) = (woods.gravity, woods.hold.wood);
            let mut ends = Vec::new();
            for part in record.parts {
                let high = part.motion.high();
                let motion = part.motion;
                let mut body = motion.restore(&stem.tree, gravity, record.tough, grip);
                if let Some(w) = &part.work {
                    body.sawn = Some(w.section(&stem.tree, record.tough));
                }
                let under = |h| ends.iter().find(|end: &&(f64, Slot)| h == end.0);
                let slot = woods.pieces.add(Piece {
                    canopy: record.canopy,
                    sawing: part.work,
                    ends: part.ends,
                    end_cuts: part.end_cuts,
                    breaks: part.breaks,
                    past: part.past,
                    perch: part.perch.map(|h| under(h).expect("checked support").1),
                    ..Piece::new(&stem, body, part.origin)
                });
                ends.push((high, slot));
                woods.awake.insert(slot);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forest::saw::POWER;
    use oxel_ground::Column;

    fn empty() -> (Domain, Forest) {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            hardness: 1.,
            soil: [0.1, 0.4, 0.7, 0.],
            moisture: 0.3,
            ..Column::default()
        });
        let forest = Forest::join(&mut world);
        (world, forest)
    }

    #[test]
    fn a_wood_record_keeps_the_original_tree_and_does_not_dig_its_pit_twice() -> io::Result<()> {
        let at = Location::new(3., 0., 3.);
        let (mut world, forest) = empty();
        let name = forest.plant(&mut world, Tree::alone(&PINE, 0.26), at, 1.4);
        let which = Which::Stem(name);
        let dt = 1. / 60.;
        let lay = forest.lay(&world, which, DVec3::X).unwrap();
        forest.work(&mut world, which, 11, &lay.work, lay.work.pass(), POWER);
        world.step_empty(dt, at);
        let first = forest.cut_record(&mut world)?.unwrap();
        assert_eq!(
            postcard::from_bytes::<Vec<StemRecord>>(&first)
                .unwrap()
                .len(),
            1
        );
        let mut empty_pads: Vec<StemRecord> = postcard::from_bytes(&first).unwrap();
        empty_pads[0].parts[0].motion.remove_pads();
        let (other, f) = empty();
        assert!(
            f.read_cuts(
                &other,
                Forest::CUT_VERSION,
                &postcard::to_allocvec(&empty_pads).unwrap()
            )
            .is_err()
        );
        let mut wrong: Vec<StemRecord> = postcard::from_bytes(&first).unwrap();
        let cut = wrong[0].parts[0].work.as_mut().unwrap();
        let mut finished = **cut;
        finished.cuts.notch[1] = Some(cut.pass().unwrap().cut);
        cut.cuts.notch[0] = Some(finished.pass().unwrap().cut);
        // Both planes are correct, but the lower cannot already have
        // reached the apex while the upper has just entered the bark.
        assert!(
            f.read_cuts(
                &other,
                Forest::CUT_VERSION,
                &postcard::to_allocvec(&wrong).unwrap()
            )
            .is_err()
        );
        let height = world.sample(at).height;
        // Force the last root out of the ground. The simulation must
        // lift the real clod and remember exactly which soil it took.
        {
            let mut w = world.graph_mut().edit(&forest.woods);
            let slot = w.slot(which).unwrap();
            let piece = w.pieces.get_mut(slot).unwrap();
            piece.body.plate.as_mut().unwrap().roots = None;
            piece.past.gust = 0.73;
            piece.past.sways = 0.27;
        }
        world.step_empty(dt, at);
        let dug = world.sample(at).height;
        assert!(dug < height - 1e-3, "no pit {height} -> {dug}");
        let observe = |world: &Domain, f: &Forest| {
            let w = world.graph().look(&f.woods);
            let p = w.pieces.get(w.slot(which).unwrap()).unwrap();
            (
                p.past.dug,
                p.past.clod.unwrap().mass(),
                p.past.gust,
                p.past.sways,
                p.body.tree.dbh,
            )
        };
        let mut state = observe(&world, &forest);
        assert!(state.0 > 0. && state.1 > 0.);
        let mut record = forest.cut_record(&mut world)?.unwrap();
        for _ in 0..2 {
            // No such tree in the new plan. The worked tree has to keep
            // its own growth data even when stand density was turned off.
            let (mut world, f) = empty();
            let mut bad: Vec<StemRecord> = postcard::from_bytes(&record).unwrap();
            let frontier = bad[0].parts[0].past.pit.1;
            bad[0].parts[0].past.clod.as_mut().unwrap().soil[1] += 1.;
            assert!(
                f.read_cuts(
                    &world,
                    Forest::CUT_VERSION,
                    &postcard::to_allocvec(&bad).unwrap()
                )
                .is_err()
            );
            bad[0].parts[0].past.clod.as_mut().unwrap().soil[1] -= 1.;
            bad[0].parts[0].past.pit.1 = frontier / 2.;
            assert!(
                f.read_cuts(
                    &world,
                    Forest::CUT_VERSION,
                    &postcard::to_allocvec(&bad).unwrap()
                )
                .is_err()
            );
            let changed = f.read_cuts(&world, Forest::CUT_VERSION, &record)?;
            f.restore_cuts(&mut world, changed);
            assert_eq!(observe(&world, &f), state);
            let before = world.sample(at).height;
            world.step_empty(dt, at);
            let after = observe(&world, &f);
            assert_eq!((after.0, after.1), (state.0, state.1));
            // This is a new, unexcavated world. A landing plate can
            // compact the surface. Neither the total volume lifted from
            // the pit nor the exact mass of the clod may grow at all.
            let press = before - world.sample(at).height;
            eprintln!(
                "pit depth {:.5} m fresh plate contact {press:.5} m",
                height - dug
            );
            assert!(press < height - dug, "dug the pit again: {press}");
            state = after;
            record = f.cut_record(&mut world)?.unwrap();
        }
        Ok(())
    }

    #[test]
    fn a_wood_record_checks_matching_ends_and_keeps_real_splinters() -> io::Result<()> {
        let (mut world, f) = empty();
        let at = Location::new(4., 0., 4.);
        let name = f.plant(&mut world, Tree::alone(&BIRCH, 0.28), at, 1.4);
        f.saw(&mut world, name, 0.4, [1., 0., 0.]);
        world.step_empty(1. / 60., at);
        {
            let mut woods = world.graph_mut().edit(&f.woods);
            woods.sawn.insert(name);
            woods.saw_dirty = true;
        }
        let bytes = f.cut_record(&mut world)?.unwrap();
        let mut parts: Vec<StemRecord> = postcard::from_bytes(&bytes).unwrap();
        let (mut next, g) = empty();
        let read = |parts: &[StemRecord]| {
            g.read_cuts(
                &next,
                Forest::CUT_VERSION,
                &postcard::to_allocvec(parts).unwrap(),
            )
        };
        parts[0].parts[1].perch = Some(0.125);
        assert!(read(&parts).is_err());
        let z = parts[0].parts[0].motion.high();
        parts[0].parts[1].perch = Some(z);
        for i in 0..2 {
            let p = &mut parts[0].parts[i];
            p.ends[1 - i] = Edge::Torn;
            p.breaks[1 - i] = Some(Break {
                energy: 5.,
                long: 0.7,
                age: 1.2,
            });
            if i == 0 {
                assert!(read(&parts).is_err());
            }
        }
        let ready = read(&parts)?;
        g.restore_cuts(&mut next, ready);
        let moved = g.moved(&next);
        assert_eq!(moved.len(), 2);
        for (i, p) in moved.iter().enumerate() {
            let end = p.breaks[1 - i].unwrap();
            assert_eq!([end.energy, end.long, end.age], [5., 0.7, 1.2]);
        }
        Ok(())
    }
}
