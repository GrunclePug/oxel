//! Loose soil that gives way. Every sheet works out the faces of its own
//! cells, so a shared face is solved on both sides, from the same old state
//! and to the same bits. No state changes before every donor knows how much
//! of what is asked of it it can give.
use super::bank::{self, Kind, Mover};
use super::{
    Alert, Atlas, Carried, Diagnostics, Dynamics, Edge, Network, Patch, Pick, Span, blocked,
};
use crate::atlas::{CellMask, Key, SIDE};
use oxel_soil::{self as soil, Change, Flux, Layer};
use oxel_systems::GRAVITY;

oxel_systems::params! {
    /// Rest-arrest thresholds for sliding soil films and rubble creeps.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct SoilFlowParams {
        /// Film thickness cutoff in multiples of lodged bed depth.
        pub film_lodged: f64 = 4., "film arrest multiple" [1.0..=15.0, "", 0.5];
        /// Speed below which a thin film re-sticks instead of creeping, m/s.
        pub trickles_mps: f64 = 0.05, "film arrest speed" [0.005..=0.5, "m/s", 0.005];
        /// Speed below which rubble counts as lying at rest, m/s.
        pub creeps_mps: f64 = 1e-4, "rubble rest creep" [1e-5..=1e-2, "m/s", 1e-5];
    }
}

/// Everything here goes by the busy sheets of the alert, but for `ends`.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Solver {
    pub(crate) params: SoilFlowParams,
    #[serde(skip)]
    work: Vec<Sheet>,
    #[serde(skip)]
    held: Vec<Held>,
    /// By cell the share of its outflow that a donor can give.
    #[serde(skip)]
    shares: Vec<Vec<f64>>,
    #[serde(skip)]
    alert: Alert,
    /// By sheet, whether it takes part or only comes to rest.
    #[serde(skip)]
    ends: Vec<End>,
}

/// What one tile or leaf does in a step.
#[derive(Default)]
struct Sheet {
    /// The faces through which something may flow.
    faces: Vec<Asked>,
    /// Whether there are any others.
    idle: bool,
    cells: Vec<Moving>,
    falls: Vec<[[f64; 3]; 2]>,
    rate: f64,
    moved_m3: f64,
}
/// What changed for the plan and for the bank.
#[derive(Default)]
struct End {
    replan: bool,
    /// Cells that came to lie in another place than they were asked about.
    lies: CellMask,
}
/// How the cells of a sheet take part in a step. Their neighbours read it too.
#[derive(Default)]
struct Held {
    /// By cell its place in `movers`, and in the cells of its sheet.
    lookup: Vec<u16>,
    movers: Vec<Mover>,
}
impl Held {
    fn of(&self, i: usize) -> &Mover {
        &self.movers[usize::from(self.lookup[i])]
    }
}
struct Asked {
    span: u32,
    a: u16,
    b: u16,
    flux: Flux,
    /// The part of it that the donor can give.
    share: f64,
}
#[derive(Default)]
struct Moving {
    i: u16,
    transferred: bool,
    /// Whether it mixes with a neighbour that a tyre drags along.
    dragged: bool,
    change: Change,
    carried: Carried,
}
const NONE: u16 = u16::MAX;

/// The ground and who takes part in a step.
#[derive(Clone, Copy)]
struct Scene<'a> {
    map: &'a Atlas,
    net: &'a Network,
    alert: &'a Alert,
    runs_away: f64,
    soil: &'a soil::SoilParams,
}
impl Scene<'_> {
    fn slot(&self, k: usize) -> usize {
        self.alert.place[k].expect("a face of a busy sheet") as usize
    }
}

/// The columns beside a face as the soil meets them.
#[inline]
fn columns(map: &Atlas, s: &Span, [i, j]: [usize; 2], [m, n]: [&Mover; 2]) -> [Layer; 2] {
    blocked(
        [map.sheet(s.a), map.sheet(s.b)],
        [i, j],
        [m.facing(n), n.facing(m)],
    )
}

impl Sheet {
    /// Cells that take part in this step, and how short it has to be.
    fn gather(&mut self, k: usize, on: Scene, held: &mut Held) {
        let Scene {
            map,
            net,
            alert,
            runs_away,
            soil,
        } = on;
        self.cells.clear();
        held.movers.clear();
        (self.rate, self.moved_m3) = (0., 0.);
        let me = map.sheet(k);
        let mut part = CellMask::default();
        alert.each_face(k, map, net, |_, s, e| {
            if s.a == k {
                part.mark(e.a);
            }
            if s.b == k {
                part.mark(e.b);
            }
        });
        if !part.any() {
            return;
        }
        held.lookup.clear();
        held.lookup.resize(me.data.len(), NONE);
        for i in part.iter() {
            held.lookup[i] = self.cells.len() as u16;
            self.cells.push(Moving {
                i: i as u16,
                ..Default::default()
            });
            let mover = Mover::of(&me.data[i], me.rubble.runs(i), runs_away, soil);
            if mover.kind != Kind::Firm {
                self.rate = self.rate.max(mover.layer.courant_rate(me.spacing()));
            }
            held.movers.push(mover);
        }
        if held.movers.iter().all(|m| m.grip.lift == 0.) {
            return;
        }
        // Water that runs down through a layer pushes it along.
        self.falls.clear();
        self.falls.resize(held.movers.len(), Default::default());
        alert.each_face(k, map, net, |_, s, e| {
            let own = [(s.a, e.a), (s.b, e.b)]
                .map(|(t, i)| (t == k).then(|| usize::from(held.lookup[i])));
            let lifts = |n: usize| held.movers[n].grip.lift != 0.;
            if !own.into_iter().flatten().any(lifts) {
                return;
            }
            let [h, w] = [&map.sheet(s.a).data[e.a], &map.sheet(s.b).data[e.b]].map(bank::heights);
            for n in own.into_iter().flatten() {
                let [ground, water, faces] = &mut self.falls[n][e.axis];
                *ground += (w[0] - h[0]) / s.distance;
                *water += (w[1] - h[1]) / s.distance;
                *faces += 1.;
            }
        });
        for (m, falls) in held
            .movers
            .iter_mut()
            .zip(&self.falls)
            .filter(|m| m.0.grip.lift != 0.)
        {
            m.grip.fall = bank::along(
                falls.map(|[ground, water, n]| [ground / n.max(1.), water / n.max(1.)]),
            );
        }
    }

    fn solve(&mut self, k: usize, on: Scene, dt: f64, held: &[Held], shares: &mut Vec<f64>) {
        let Scene {
            map, net, alert, ..
        } = on;
        self.faces.clear();
        self.idle = false;
        if self.cells.is_empty() {
            return;
        }
        let own = &held[on.slot(k)];
        alert.each_face(k, map, net, |span, s, e| {
            let sides = [held[on.slot(s.a)].of(e.a), held[on.slot(s.b)].of(e.b)];
            // Firm ground gives nothing to firm ground.
            if sides.iter().all(|m| m.kind == Kind::Firm) {
                self.idle = true;
                return;
            }
            let [l, r] = columns(map, s, [e.a, e.b], sides);
            let (face, offset) = s.face(e);
            let mut flux = soil::flux_held(&l, &r, sides.map(|m| &m.grip), face, offset, dt);
            if !flux.volume.is_finite() {
                let [here, there] = [map.sheet(s.a).point(e.a), map.sheet(s.b).point(e.b)];
                crate::mend::wrong(format_args!(
                    "mineral flux at {here:?} {there:?}, dt={dt}, left={l:?}, right={r:?}"
                ));
                flux = Flux {
                    volume: 0.,
                    force_a: [0.; 2],
                    force_b: [0.; 2],
                    ..flux
                };
            }
            let volume = flux.volume;
            let (donor, i) = if volume >= 0. { (s.a, e.a) } else { (s.b, e.b) };
            if donor == k {
                self.cells[usize::from(own.lookup[i])].change.outgoing += volume.abs();
            }
            self.faces.push(Asked {
                span,
                a: e.a as u16,
                b: e.b as u16,
                flux,
                share: 0.,
            });
        });
        let me = map.sheet(k);
        shares.clear();
        shares.resize(me.data.len(), 0.);
        for (c, m) in self.cells.iter().zip(&own.movers) {
            shares[usize::from(c.i)] = c.change.factor(&m.layer, me.area());
        }
    }

    fn collect(&mut self, k: usize, on: Scene, dt: f64, held: &[Held], shares: &[Vec<f64>]) {
        if self.cells.is_empty() {
            return;
        }
        let Scene {
            map,
            net,
            alert,
            runs_away,
            soil,
        } = on;
        let own = &held[on.slot(k)];
        let slot = |i: usize| usize::from(own.lookup[i]);
        // First what moves.
        for f in &mut self.faces {
            if f.flux.volume == 0. {
                continue;
            }
            let s = net.span(f.span);
            let (i, j) = (usize::from(f.a), usize::from(f.b));
            let (p, q) = (on.slot(s.a), on.slot(s.b));
            let sides = [held[p].of(i), held[q].of(j)];
            let forth = f.flux.volume > 0.;
            let (t, donor, share, c) = if forth {
                (map.sheet(s.a), sides[0].facing(sides[1]), shares[p][i], i)
            } else {
                (map.sheet(s.b), sides[1].facing(sides[0]), shares[q][j], j)
            };
            let (area, c) = (t.area(), &t.data[c]);
            let amount = f.flux.volume.abs() * share;
            let least = (4. * f64::EPSILON * donor.loose_depth()).max(super::least_slide(
                super::hardly_moves(donor.velocity, dt),
                dt,
            ));
            f.share = if amount <= least * area { 0. } else { share };
            if f.flux.volume.abs() * f.share <= 0. {
                continue;
            }
            if s.a == k {
                self.moved_m3 += amount;
            }
            let mixes = sides.iter().any(|m| m.kind == Kind::Dragged);
            let part = (amount / (donor.loose_depth() * area)).min(1.);
            let water = c.pores_above(donor.depth()).map(|v| v * part * area);
            for (sheet, i, gives) in [(s.a, i, forth), (s.b, j, !forth)] {
                if sheet != k {
                    continue;
                }
                let own = &mut self.cells[slot(i)];
                own.transferred = true;
                own.dragged |= mixes;
                if gives {
                    own.carried
                        .out
                        .iter_mut()
                        .zip(water)
                        .for_each(|(o, w)| *o += w);
                } else {
                    own.carried.gained += amount;
                    own.carried.came += water[0] + water[1];
                    own.carried.damp += amount * c.env.damp;
                }
            }
        }
        // Then what that does to the cells that can move, over all of their faces.
        let (mut firm, mut grew) = (false, CellMask::default());
        for (c, m) in self
            .cells
            .iter()
            .zip(&own.movers)
            .filter(|c| c.0.transferred)
        {
            firm |= m.kind == Kind::Firm;
            if !alert.cells[k].contains(c.i.into()) {
                grew.mark(c.i.into());
            }
        }
        let cells = &mut self.cells;
        let mut meet =
            |s: &Span, [i, j]: [usize; 2], flux: Flux, share: f64, sides: [&Mover; 2]| {
                let counts = |t: usize, i: usize| {
                    let n = slot(i);
                    (t == k && cells[n].takes_part(&own.movers[n], alert.cells[k])).then_some(n)
                };
                let [p, q] =
                    [(s.a, i), (s.b, j)].map(|(t, i)| if t == k { counts(t, i) } else { None });
                if p.is_none() && q.is_none() {
                    return;
                }
                let [l, r] = columns(map, s, [i, j], sides);
                let mut scratch = Change::default();
                match [p, q] {
                    [Some(p), Some(q)] => {
                        let [p, q] = cells.get_disjoint_mut([p, q]).expect("two cells");
                        soil::exchange(&l, &r, flux, share, &mut p.change, &mut q.change);
                    }
                    [Some(p), None] => {
                        soil::exchange(&l, &r, flux, share, &mut cells[p].change, &mut scratch)
                    }
                    [None, Some(q)] => {
                        soil::exchange(&l, &r, flux, share, &mut scratch, &mut cells[q].change)
                    }
                    _ => {}
                }
            };
        // A face through which nothing flows is still one of those around a cell.
        let still = |s: &Span, e: &Edge| {
            let (face, center_delta) = s.face(e);
            Flux {
                face,
                center_delta,
                ..Default::default()
            }
        };
        let sides =
            |s: &Span, i: usize, j: usize| [held[on.slot(s.a)].of(i), held[on.slot(s.b)].of(j)];
        if self.idle && firm {
            // Soil has come to firm ground, whose own faces count now. All in their order.
            let mut known = self.faces.iter().peekable();
            alert.each_face(k, map, net, |span, s, e| {
                let mine = known.next_if(|f| (f.span, f.a, f.b) == (span, e.a as u16, e.b as u16));
                let (flux, share) = mine.map_or_else(|| (still(s, e), 0.), |f| (f.flux, f.share));
                meet(s, [e.a, e.b], flux, share, sides(s, e.a, e.b));
            });
        } else {
            for f in &self.faces {
                let (s, i, j) = (net.span(f.span), usize::from(f.a), usize::from(f.b));
                meet(s, [i, j], f.flux, f.share, sides(s, i, j));
            }
        }
        if !grew.any() {
            return;
        }
        // A recipient first released by this transfer needs its remaining
        // gradients and wall impulses now. Include the static side in the
        // pressure stencil only: it must not become a second flux source.
        let pick = |t: usize| Pick {
            any: if t == k { grew } else { CellMask::default() },
            none: alert.cells[t],
        };
        net.each_face(
            map,
            k,
            |s| Some([pick(s.a), pick(s.b)]),
            |_, s, e| {
                let sides = [(s.a, e.a), (s.b, e.b)].map(|(t, i)| {
                    let t = map.sheet(t);
                    Mover::of(&t.data[i], t.rubble.runs(i), runs_away, soil)
                });
                let [l, r] = columns(map, s, [e.a, e.b], sides.each_ref());
                let own = [(s.a, e.a), (s.b, e.b)]
                    .map(|(t, i)| (t == k && grew.contains(i)).then(|| slot(i)));
                let [mut p, mut q] =
                    own.map(|n| n.map_or_else(Change::default, |n| cells[n].change));
                soil::exchange(&l, &r, still(s, e), 0., &mut p, &mut q);
                for (n, change) in own.into_iter().zip([p, q]) {
                    if let Some(n) = n {
                        cells[n].change = change;
                    }
                }
            },
        );
    }
}
impl Moving {
    /// Whether anything can change in it but the memory of a load.
    ///
    /// An unperturbed bed carries its own static stresses. A partial stencil from an
    /// adjacent moving cell alone cannot integrate it. Actual transferred volume
    /// releases either the donor or the recipient in this same substep.
    fn takes_part(&self, m: &Mover, awake: CellMask) -> bool {
        self.transferred || awake.contains(self.i.into()) && m.kind != Kind::Firm
    }
}
impl End {
    /// Nothing around this sheet moves.
    fn rest(&mut self, tile: &mut Patch, dt: f64) {
        *self = Self::default();
        if std::mem::take(&mut tile.soil_active) {
            tile.released.fill(false);
            tile.rubble.stop_all();
            self.replan = tile.split.is_none();
        }
        if std::mem::take(&mut tile.fading) {
            tile.fade(tile.own(), dt);
        }
    }

    fn apply(
        &mut self,
        (sheet, held): (&Sheet, &Held),
        tile: &mut Patch,
        dt: f64,
        serial: u64,
        awake: CellMask,
        flow: SoilFlowParams,
    ) {
        *self = Self::default();
        let area = tile.area();
        let active_before = tile.soil_active;
        tile.soil_active = false;
        tile.fading = false;
        let mut changed = CellMask::default();
        let mut moves = CellMask::default();
        for (c, _) in sheet
            .cells
            .iter()
            .zip(&held.movers)
            .filter(|(c, m)| c.takes_part(m, awake))
        {
            moves.mark(c.i.into());
        }
        // All others stand. So does a cell without any face, like one that thrown soil
        // hits beyond the wall of a box.
        let rest = tile.own().without(moves);
        for i in rest.iter() {
            tile.released[i] = false;
            tile.rubble.stop(i);
        }
        tile.fade(rest, dt);
        let level = tile.level;
        let data = &mut *tile.data;
        for i in moves.iter() {
            let (c, slot, m) = (
                &mut data[i],
                &sheet.cells[usize::from(held.lookup[i])],
                held.of(i),
            );
            let old = c.layer;
            let whole = matches!(m.kind, Kind::Loose | Kind::Dragged) || slot.dragged;
            // What lands on firm ground lies on top of it.
            let was = match m.kind {
                _ if whole => old,
                Kind::Firm => m.rock(),
                _ => m.layer,
            };
            let mut top = was;
            let mut rests = soil::advance_held(&mut top, Some(&m.grip), area, dt, slot.change);
            // What a load still holds together may give way when that fades.
            let loaded = top.confinement > 1e-3 * top.mass_per_area() * GRAVITY;
            if !loaded && !slot.transferred && super::hardly_moves(top.velocity, dt) {
                top.velocity = [0.; 2];
                rests = true;
            }
            // Soil that sticks takes hold again once it hardly creeps. A film would thin out
            // for ten seconds and more. One that has gathered speed is the start of a slide.
            let [now, before] = [top, was].map(|l| l.velocity[0].hypot(l.velocity[1]));
            let thins_out = top.depth() < flow.film_lodged * soil::LODGED_M
                && (now <= before || now < flow.trickles_mps);
            let creeps = (thins_out || now < flow.creeps_mps)
                && (top.height() - was.height()).abs() < flow.creeps_mps * dt;
            if m.kind == Kind::Rubble && !whole && creeps {
                top.velocity = [0.; 2];
                rests = true;
            }
            if !whole {
                soil::fade(&mut c.layer, dt);
            }
            c.layer.retop(&was, &top);
            if slot.transferred {
                let high = c.layer.height();
                // Of a column that moves as a whole only what came on top is broken.
                let deep = if whole {
                    high - old.height()
                } else {
                    top.depth()
                };
                tile.rubble.breaks(i, high, deep);
            }
            match m.kind {
                _ if whole || rests => tile.rubble.stop(i),
                // Dust on firm ground runs once enough of it has come.
                Kind::Firm => tile.rubble.add(i, top.depth()),
                _ => tile.rubble.set(i, top.depth()),
            }
            let speed = top.velocity[0].hypot(top.velocity[1]);
            tile.slid[i] += speed * dt + (c.layer.height() - old.height()).abs();
            // Where it came to lie it is one with the ground again, and that
            // ground may be too weak for its slope.
            if rests && std::mem::take(&mut tile.slid[i]) > 1e-4 && m.kind != Kind::Loose {
                self.lies.mark(i);
            }
            if slot.transferred {
                let firm = if whole { 0. } else { top.bed - c.layer.bed };
                slot.carried
                    .settle(c, area, firm, old.height(), &mut tile.wet);
                tile.seeping |= c.env.pore_water > 0.;
            }
            if c.layer.confinement > 0. {
                tile.loads.mark(i);
                tile.fading = true;
            }
            if !c
                .layer
                .velocity
                .iter()
                .chain(&c.layer.travel)
                .chain(&c.layer.soil)
                .all(|a| a.is_finite())
            {
                let (key, change, new) = (tile.key, slot.change, c.layer);
                crate::mend::wrong(format_args!(
                    "mineral state in {key:?}, i={i} dt={dt} area={area}: {old:?} {change:?} -> {new:?}"
                ));
                c.layer = old;
            }
            if (Layer {
                confinement: old.confinement,
                ..c.layer
            }) != old
            {
                c.sync();
                changed.mark_block(i, level);
                if c.env.snow_swe > 0. {
                    tile.snow_active = true;
                    tile.snow_released[i] = true;
                }
            }
            // The full-resolution receiving faces follow the loose rim.
            self.replan |= tile.pool.is_some() && tile.released[i] == rests;
            tile.released[i] = !rests;
            tile.soil_active |= !rests;
        }
        self.replan |= active_before != tile.soil_active;
        if changed.any() {
            self.replan |= tile.awake <= 0.;
            tile.awake = 1.;
            tile.touch_cells(serial, changed);
        }
        // The plan of the tiles follows what their leaves do as a whole.
        self.replan &= tile.split.is_none();
    }
}

impl Dynamics {
    pub(super) fn slide_soil(&mut self, map: &mut Atlas, dt: f64, d: &mut Diagnostics) {
        d.soil_steps = 0;
        let count = map.patches.len();
        let (net, bank) = (&self.network, &mut self.bank);
        let Solver {
            params: flow,
            work,
            held,
            shares,
            alert,
            ends,
        } = &mut self.soil;
        let flow = *flow;
        let (runs_away, soil) = (bank.params.runs_away, bank.soil);
        ends.resize_with(count + map.leaves.len(), Default::default);
        let rouse = |alert: &mut Alert, map: &Atlas| {
            alert.rouse(map, net, |t| t.soil_active.then_some(&t.released))
        };
        rouse(alert, map);
        bank.woken.clear();
        let mut stale = bank.judge(map, net, alert);
        let mut left = dt;
        while left > 0. {
            if std::mem::replace(&mut stale, true) {
                rouse(alert, map);
            }
            // Fading loads and newly released banks still need their turn,
            // even when no face has anything to carry.
            if alert.busy.is_empty()
                && !map
                    .patches
                    .iter()
                    .chain(&map.leaves)
                    .any(|t| t.soil_active || t.fading)
            {
                break;
            }
            let on = Scene {
                map,
                net,
                alert,
                runs_away,
                soil: &soil,
            };
            let busy = &alert.busy[..];
            if work.len() < busy.len() {
                work.resize_with(busy.len(), Default::default);
                held.resize_with(busy.len(), Default::default);
                shares.resize_with(busy.len(), Default::default);
            }
            let (work, held, shares) = (
                &mut work[..busy.len()],
                &mut held[..busy.len()],
                &mut shares[..busy.len()],
            );
            crate::workers::zip_each(work, held, |n, p, held| p.gather(busy[n], on, held));
            let held = &*held;
            let rate = work.iter().map(|p| p.rate).fold(0_f64, f64::max);
            let step = super::next_step(left, dt, rate, &mut d.cut_steps);
            crate::workers::zip_each(work, shares, |n, p, out| {
                p.solve(busy[n], on, step, held, out)
            });
            crate::workers::each(work, 4, |n, p| p.collect(busy[n], on, step, held, shares));
            let (work, serial, alert) = (&*work, map.serial, &*alert);
            let settle =
                |k: usize, end: &mut End, t: &mut Patch| match alert.place[k].map(|n| n as usize) {
                    Some(n) if !work[n].cells.is_empty() => {
                        end.apply((&work[n], &held[n]), t, step, serial, alert.cells[k], flow)
                    }
                    _ => end.rest(t, step),
                };
            let (tiles, leaves) = ends.split_at_mut(count);
            crate::workers::zip_each(tiles, &mut map.patches, settle);
            crate::workers::zip_each(leaves, &mut map.leaves, |l, end, t| {
                settle(count + l, end, t)
            });
            // Sums run in the order of the ground, whoever did the work.
            for &k in &net.tiles {
                d.moved_soil_m3 += alert.place[k].map_or(0., |n| work[n as usize].moved_m3);
                map.replan |= ends[k].replan;
                let t = &map.patches[k];
                let (key, level, n) = (t.key, t.level, t.n());
                bank.asked.extend(ends[k].lies.iter().map(|i| {
                    let fine = ((i / n) << level) * SIDE + ((i % n) << level);
                    (key, fine)
                }));
            }
            for (l, end) in ends[count..].iter().enumerate() {
                d.moved_soil_m3 += alert.place[count + l].map_or(0., |n| work[n as usize].moved_m3);
                if end.lies.any() {
                    let host: Key = map.split.host(map.leaves[l].key);
                    bank.asked.extend(
                        map.cells_above(l, |_, i| end.lies.contains(i))
                            .iter()
                            .map(|i| (host, i)),
                    );
                }
            }
            bank.woke(&alert.cells, |k| ends[k].lies);
            left -= step;
            d.soil_steps += 1;
        }
    }
    /// Cells that took part in the latest step.
    #[cfg(test)]
    pub(super) fn soil_cells(&self) -> usize {
        self.soil.work[..self.soil.alert.busy.len()]
            .iter()
            .map(|p| p.cells.len())
            .sum()
    }
}
