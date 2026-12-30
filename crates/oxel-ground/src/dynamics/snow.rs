//! Gravity-driven snow sheet. A face donates one fraction of its geometrical
//! volume. That same fraction carries ice, retained liquid, sensible heat,
//! material reference point, loading history and both horizontal momenta.
use super::{Alert, Atlas, Diagnostics, Dynamics, Edge, Network, Patch, Pick};
use crate::{atlas::CellMask, ground::GroundCell};
use oxel_soil::Flux;
use oxel_soil::snow::{self, GRAIN_M, Snow, SnowBondParams, broken_with, grown_with};

/// Bonds count as they were when something last happened to this snow. They hardly grow
/// while it slides.
#[inline]
pub(super) fn pack(c: &GroundCell) -> Snow {
    let s = &c.env;
    Snow {
        bed: c.layer.height(),
        depth: s.snow_depth,
        swe: s.snow_swe,
        liquid: s.snow_liquid,
        temperature: s.snow_temp_c,
        velocity: s.snow_velocity,
        pressed: s.snow_pressed_m,
        bond: s.snow_bond,
        grain: s.snow_grain_m,
    }
}

/// Snow that takes up water takes up its momentum too, and creeps at a ten-millionth of
/// a metre in a second until its friction has that, which is at once. Taken for a slide
/// it kept the banks of a pond awake for as long as they thawed.
fn lying(map: &Atlas, sheet: usize, cell: usize, dt: f64) -> Snow {
    let mut snow = pack(&map.sheet(sheet).data[cell]);
    if super::hardly_moves(snow.velocity, dt) {
        snow.velocity = [0.; 2];
    }
    snow
}

/// Mean velocity of a column over a step, when forces or friction change it from the start.
///
/// Snow that stops before the step ends used to keep its starting speed until then (21 %
/// too much moved at 60 Hz vs 240), while snow accelerating from rest stood still until the
/// next step (leaving cold broken-snow heaps a degree too steep at 60 Hz). Averaging over
/// the step handles both using the whole cell's resolved stress.
fn glide(
    old: &Snow,
    stress: oxel_soil::Change,
    area: f64,
    dt: f64,
    bonds: &SnowBondParams,
) -> Option<[f64; 2]> {
    let mut end = *old;
    snow::advance_resolved_with(old, &mut end, area, dt, stress, bonds);
    if end.velocity == old.velocity {
        return None;
    }
    if end.velocity != [0.; 2] {
        return Some([
            0.5 * (old.velocity[0] + end.velocity[0]),
            0.5 * (old.velocity[1] + end.velocity[1]),
        ]);
    }
    // Arrested before `dt`: bisect the stopping fraction so the mean velocity is `0.5 * t_stop / dt * v0`.
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..4 {
        let mid = 0.5 * (lo + hi);
        let mut probe = *old;
        snow::advance_resolved_with(old, &mut probe, area, mid * dt, stress, bonds);
        if probe.velocity == [0.; 2] {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let share = 0.25 * (lo + hi);
    Some([old.velocity[0] * share, old.velocity[1] * share])
}

/// Incoming amounts normalized by destination area. Densities cancel in
/// velocity weighting, as do heat capacity and density in temperature.
#[derive(Default, Clone, Copy)]
pub(super) struct Pack {
    depth: f64,
    ice: f64,
    liquid: f64,
    sensible: f64,
    bond: f64,
    grain: f64,
    pressed: f64,
    momentum: [f64; 2],
    label: [f64; 2],
}
impl Pack {
    /// Take a share of a column that lies this far away and had these bonds.
    fn add(&mut self, c: &GroundCell, ratio: f64, offset: [f64; 2], bond: f64) {
        if ratio <= 0. || c.env.snow_swe <= 0. {
            return;
        }
        let s = &c.env;
        let ice = s.snow_swe * ratio;
        let liquid = s.snow_liquid * ratio;
        self.depth += s.snow_depth * ratio;
        self.ice += ice;
        self.liquid += liquid;
        self.sensible += s.snow_temp_c * ice;
        self.bond += bond * ice;
        self.grain += s.snow_grain_m.max(GRAIN_M) * ice;
        self.pressed += s.snow_pressed_m * ratio;
        for (k, v) in offset.into_iter().enumerate() {
            self.momentum[k] += s.snow_velocity[k] * (ice + liquid);
            self.label[k] += (c.snow_drift[k] + v) * ice;
        }
    }

    fn write(self, c: &mut GroundCell, now: f64) {
        let s = &mut c.env;
        if self.ice > 0. && self.depth > 0. {
            s.snow_depth = self.depth;
            s.snow_swe = self.ice;
            s.snow_liquid = self.liquid;
            s.snow_temp_c = self.sensible / self.ice;
            s.snow_bond = self.bond / self.ice;
            s.snow_grain_m = self.grain / self.ice;
            s.snow_pressed_m = self.pressed;
            s.snow_rested_s = now;
            s.snow_velocity = self.momentum.map(|p| p / (self.ice + self.liquid));
            c.snow_drift = self.label.map(|p| p / self.ice);
        } else {
            s.snow_depth = 0.;
            s.snow_swe = 0.;
            s.snow_liquid = 0.;
            s.snow_temp_c = 0.;
            s.snow_bond = 0.;
            s.snow_grain_m = 0.;
            s.snow_pressed_m = 0.;
            s.snow_rested_s = 0.;
            s.snow_velocity = [0.; 2];
            c.snow_drift = [0.; 2];
        }
        c.sync();
    }
}

/// Fraction of a donor that leaves it. Avoid undershooting a thin one by
/// forming the ratio before multiplying by cell area.
fn outgoing(donor: &Snow, area: f64, requested: f64) -> f64 {
    if donor.depth <= 0. {
        0.
    } else {
        (requested / donor.depth / area).min(donor.mobile_share(area))
    }
}

// A patch evaluates both sides of its interior faces, and its own side
// of shared faces. The two neighbours see identical ordered inputs and
// identical flux bits. Never update either old state until all donor
// fractions and incoming momenta are known.
// Everything here goes by the busy sheets of the alert.
#[derive(Default)]
pub(super) struct Solver {
    work: Vec<PatchStep>,
    requested: Vec<Vec<f64>>,
    /// See [`glide`].
    glides: Vec<Vec<Option<[f64; 2]>>>,
    alert: Alert,
}

#[derive(Default)]
struct PatchStep {
    edges: Vec<(u32, Edge)>,
    lookup: Vec<u16>,
    cells: Vec<CellStep>,
    transfers: Vec<Transfer>,
    /// What passes each edge if nothing slows down.
    fluxes: Vec<Flux>,
    /// By cell: m³ that all faces together ask of it, and its mean velocity.
    amounts: Vec<f64>,
    glides: Vec<Option<[f64; 2]>>,
    rate: f64,
}
#[derive(Default)]
struct CellStep {
    i: usize,
    stress: oxel_soil::Change,
    pack: Pack,
    moved: bool,
    lost: f64,
    velocity: [f64; 2],
}

struct Transfer {
    donor: usize,
    from: usize,
    to: usize,
    receiver: usize,
    offset: [f64; 2],
    requested: f64,
    // Only the negative-axis patch reports a shared face's volume.
    owner: bool,
    moved: f64,
}

#[inline]
fn slot<'a>(cells: &'a mut Vec<CellStep>, lookup: &mut [u16], i: usize) -> &'a mut CellStep {
    if lookup[i] == u16::MAX {
        lookup[i] = cells.len() as u16;
        cells.push(CellStep {
            i,
            ..Default::default()
        });
    }
    &mut cells[lookup[i] as usize]
}

impl Alert {
    /// The place of a sheet beside a face that takes part.
    fn slot(&self, k: usize) -> usize {
        self.place[k].expect("a face of a busy sheet") as usize
    }
}

impl PatchStep {
    fn gather(&mut self, k: usize, map: &Atlas, net: &Network, alert: &Alert) {
        self.edges.clear();
        let mut part = CellMask::default();
        alert.each_face(k, map, net, |id, s, e| {
            self.edges.push((id, *e));
            if k == s.a {
                part.mark(e.a);
            }
            if k == s.b {
                part.mark(e.b);
            }
        });
        let me = map.sheet(k);
        let rate = |i| pack(&me.data[i]).courant_rate(me.spacing());
        self.rate = part.iter().map(rate).fold(0., f64::max);
        self.transfers.clear();
        self.cells.clear();
    }

    /// What pushes each cell, and what that makes of its speed.
    fn forces(
        &mut self,
        k: usize,
        map: &Atlas,
        net: &Network,
        dt: f64,
        awake: CellMask,
        bonds: &SnowBondParams,
    ) {
        self.fluxes.clear();
        if self.edges.is_empty() {
            return;
        }
        let me = map.sheet(k);
        self.lookup.resize(me.data.len(), u16::MAX);
        self.lookup.fill(u16::MAX);
        for (id, e) in &self.edges {
            let s = net.span(*id);
            let (face, offset) = s.face(e);
            let [l, r] = [(s.a, e.a), (s.b, e.b)].map(|(t, i)| lying(map, t, i, dt));
            let mut f = snow::flux_between_with(&l, &r, face, offset, dt, bonds);
            if !f.volume.is_finite() {
                crate::mend::wrong(format_args!("snow flux {f:?} between {l:?} and {r:?}"));
                f = Flux {
                    volume: 0.,
                    force_a: [0.; 2],
                    force_b: [0.; 2],
                    ..f
                };
            }
            // Preserve also pressure-only and closed-wall constraints.
            for (t, i, first) in [(s.a, e.a, true), (s.b, e.b, false)] {
                if t == k {
                    let own = slot(&mut self.cells, &mut self.lookup, i);
                    snow::add_force_with(&mut own.stress, &l, &r, &f, first, bonds);
                }
            }
            self.fluxes.push(f);
        }
        self.glides.clear();
        self.glides.resize(me.data.len(), None);
        // The others have faces that take no part, so nobody knows what pushes them.
        for c in self.cells.iter().filter(|c| awake.contains(c.i)) {
            self.glides[c.i] = glide(&lying(map, k, c.i, dt), c.stress, me.area(), dt, bonds);
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "per-patch snow flux update takes patch id, map, network, step, glides, alert and live bond parameters"
    )]
    fn fluxes(
        &mut self,
        k: usize,
        map: &Atlas,
        net: &Network,
        dt: f64,
        glides: &[Vec<Option<[f64; 2]>>],
        alert: &Alert,
        bonds: &SnowBondParams,
    ) {
        if self.edges.is_empty() {
            return;
        }
        let amounts = &mut self.amounts;
        amounts.clear();
        amounts.resize(map.sheet(k).data.len(), 0.);
        for ((id, e), f) in self.edges.iter().zip(&self.fluxes) {
            let s = net.span(*id);
            let ends = [(s.a, e.a), (s.b, e.b)];
            let means = ends.map(|(t, i)| glides[alert.slot(t)][i]);
            let volume = if means == [None; 2] {
                f.volume
            } else {
                let (face, offset) = s.face(e);
                let [l, r] = [0, 1].map(|n| {
                    let mut snow = lying(map, ends[n].0, ends[n].1, dt);
                    if let Some(velocity) = means[n] {
                        snow.velocity = velocity;
                    }
                    snow
                });
                snow::flux_between_with(&l, &r, face, offset, dt, bonds).volume
            };
            if volume == 0. {
                continue;
            }
            let (donor, from, receiver, to, sign) = if volume > 0. {
                (s.a, e.a, s.b, e.b, 1.)
            } else {
                (s.b, e.b, s.a, e.a, -1.)
            };
            if donor == k {
                amounts[from] += volume.abs();
            }
            self.transfers.push(Transfer {
                donor,
                from,
                to,
                receiver,
                offset: f.center_delta.map(|v| sign * v),
                requested: volume.abs(),
                owner: s.a == k,
                moved: 0.,
            });
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "per-patch snow transport takes patch id, map, network, step, requests, alert and live bond parameters"
    )]
    fn transport(
        &mut self,
        k: usize,
        map: &Atlas,
        net: &Network,
        dt: f64,
        requests: &[Vec<f64>],
        alert: &Alert,
        bonds: &SnowBondParams,
    ) {
        if self.edges.is_empty() {
            return;
        }
        let patch = map.sheet(k);
        let awake = alert.cells[k];
        let area = patch.area();
        let broken = broken_with(bonds);
        let mut complete = false;
        for t in &mut self.transfers {
            let donor = map.sheet(t.donor);
            let c = &donor.data[t.from];
            let total = requests[alert.slot(t.donor)][t.from];
            let take = outgoing(&pack(c), donor.area(), total) * (t.requested / total);
            if take <= 4. * f64::EPSILON {
                continue;
            }
            if t.donor == k {
                let from = &mut self.cells[self.lookup[t.from] as usize];
                from.moved = true;
                from.lost += take;
                complete |= !awake.contains(t.from);
            }
            if t.receiver == k {
                let dest = &mut self.cells[self.lookup[t.to] as usize];
                // What slides over an edge comes apart.
                dest.pack
                    .add(c, take * (donor.area() / area), t.offset, broken);
                dest.moved = true;
                complete |= !awake.contains(t.to);
            }
            if t.owner {
                t.moved = take * c.env.snow_depth * donor.area();
            }
        }
        // A new receiver needs all remaining pressure faces now. It
        // cannot cascade new transfers from inactive neighbours yet.
        if complete {
            let mut moved = CellMask::default();
            self.cells
                .iter()
                .filter(|c| c.moved)
                .for_each(|c| moved.mark(c.i));
            let pick = |t: usize| Pick {
                any: if t == k { moved } else { CellMask::default() },
                none: alert.cells[t],
            };
            let picks = |s: &super::Span| Some([pick(s.a), pick(s.b)]);
            net.each_face(map, k, picks, |_, s, e| {
                let (face, offset) = s.face(e);
                let l = pack(&map.sheet(s.a).data[e.a]);
                let r = pack(&map.sheet(s.b).data[e.b]);
                let f = snow::flux_between_with(&l, &r, face, offset, dt, bonds);
                for (t, i, first) in [(s.a, e.a, true), (s.b, e.b, false)] {
                    if t == k && moved.contains(i) {
                        let own = &mut self.cells[self.lookup[i] as usize].stress;
                        snow::add_force_with(own, &l, &r, &f, first, bonds);
                    }
                }
            });
        }
        for slot in &mut self.cells {
            if !awake.contains(slot.i) && !slot.moved {
                continue;
            }
            let c = &patch.data[slot.i];
            let old = pack(c);
            let mut next = old;
            if slot.moved {
                let rested = map.now - c.env.snow_rested_s;
                let bond = grown_with(c.env.snow_bond, rested, c.env.snow_temp_c, bonds);
                slot.pack.add(c, 1. - slot.lost, [0.; 2], bond);
                if slot.pack.ice > 0. && slot.pack.depth > 0. {
                    next.depth = slot.pack.depth;
                    next.swe = slot.pack.ice;
                    next.liquid = slot.pack.liquid;
                    next.temperature = slot.pack.sensible / slot.pack.ice;
                    next.pressed = slot.pack.pressed;
                    next.bond = slot.pack.bond / slot.pack.ice;
                    next.grain = slot.pack.grain / slot.pack.ice;
                    next.velocity = slot
                        .pack
                        .momentum
                        .map(|v| v / (slot.pack.ice + slot.pack.liquid));
                } else {
                    next = Snow {
                        bed: old.bed,
                        ..Default::default()
                    };
                }
            }
            snow::advance_resolved_with(&old, &mut next, area, dt, slot.stress, bonds);
            if !next.velocity.into_iter().all(f64::is_finite) {
                crate::mend::wrong(format_args!("snow {old:?} became {next:?}"));
                next = old;
            }
            slot.velocity = if next.mobile_share(area) > 0. {
                next.velocity
            } else {
                [0.; 2]
            };
        }
    }

    /// Returns whether the plan of the tiles has to follow.
    fn apply(&self, tile: &mut Patch, serial: u64, now: f64, awake: CellMask) -> bool {
        let active_before = tile.snow_active;
        tile.snow_active = false;
        let mut changed = CellMask::default();
        for slot in &self.cells {
            let i = slot.i;
            if !awake.contains(i) && !slot.moved {
                continue;
            }
            let c = &mut tile.data[i];
            if slot.moved || c.env.snow_velocity != slot.velocity {
                changed.mark_block(i, tile.level);
            }
            if slot.moved {
                slot.pack.write(c, now);
            }
            c.env.snow_velocity = slot.velocity;
            tile.snow_released[i] = slot.moved || slot.velocity != [0.; 2];
            tile.snow_active |= tile.snow_released[i];
        }
        let mut replan = active_before != tile.snow_active;
        if changed.any() {
            replan |= tile.awake <= 0.;
            tile.awake = 1.;
            tile.touch_cells(serial, changed);
        }
        replan && tile.split.is_none()
    }
}

/// The next of as few equal steps as the rest of a tick can have. A tick just longer than
/// one step used to take a second one of a quarter of a millisecond.
///
/// A step may be a fifth longer than [`super::next_step`] says, so that waves pass 0.48
/// cells in it. What an explicit scheme for shallow water on a square grid stands is
/// half a cell.
pub(super) fn even_step(left: f64, dt: f64, rate: f64, cut: &mut usize) -> f64 {
    const LONGER: f64 = 1.2;
    let most = LONGER * super::next_step(f64::INFINITY, dt, rate, cut);
    left / (left / most).ceil().max(1.)
}

impl Dynamics {
    pub(super) fn slide_snow(&mut self, map: &mut Atlas, dt: f64, d: &mut Diagnostics) {
        d.snow_steps = 0;
        if !map.patches.iter().chain(&map.leaves).any(|t| t.snow_active) {
            return;
        }
        let count = map.patches.len();
        let net = &self.network;
        let bonds = &self.bank.soil.snow_bonds;
        let Solver {
            work,
            requested,
            glides,
            alert,
        } = &mut self.snow;
        let mut remaining = dt;
        while remaining > 0. {
            alert.rouse(map, net, |t| t.snow_active.then_some(&t.snow_released));
            let alert = &*alert;
            let busy = &alert.busy[..];
            if work.len() < busy.len() {
                work.resize_with(busy.len(), Default::default);
                requested.resize_with(busy.len(), Default::default);
                glides.resize_with(busy.len(), Default::default);
            }
            let (work, requested) = (&mut work[..busy.len()], &mut requested[..busy.len()]);
            crate::workers::each(work, 8, |n, p| p.gather(busy[n], map, net, alert));
            let rate = work.iter().map(|p| p.rate).fold(0_f64, f64::max);
            let step = even_step(remaining, dt, rate, &mut d.cut_steps);
            crate::workers::each(work, 4, |n, p| {
                p.forces(busy[n], map, net, step, alert.cells[busy[n]], bonds)
            });
            for (p, all) in work.iter_mut().zip(&mut *glides) {
                std::mem::swap(&mut p.glides, all);
            }
            crate::workers::each(work, 4, |n, p| {
                p.fluxes(busy[n], map, net, step, glides, alert, bonds);
            });
            for (p, all) in work.iter_mut().zip(&mut *requested) {
                std::mem::swap(&mut p.amounts, all);
            }
            crate::workers::each(work, 4, |n, p| {
                p.transport(busy[n], map, net, step, requested, alert, bonds);
            });
            let (work, serial, now) = (&*work, map.serial, map.now);
            // Snow moves in few of the hundreds of tiles.
            let mut moving: Vec<_> = map
                .patches
                .iter_mut()
                .chain(&mut map.leaves)
                .enumerate()
                .filter_map(|(k, t)| {
                    let own = alert.place[k]
                        .map(|n| &work[n as usize])
                        .filter(|p| !p.edges.is_empty());
                    (own.is_some() || t.snow_active).then_some((k, own, t, false))
                })
                .collect();
            crate::workers::each(&mut moving, 4, |_, (k, own, t, replan)| {
                *replan = if let Some(p) = own {
                    p.apply(t, serial, now, alert.cells[*k])
                } else {
                    t.snow_active = false;
                    t.snow_released.fill(false);
                    t.active && t.split.is_none()
                };
            });
            map.replan |= moving.iter().any(|m| m.3);
            let mut active = false;
            for k in net
                .tiles
                .iter()
                .copied()
                .chain(net.live.iter().map(|i| count + i))
            {
                active |= map.sheet(k).snow_active;
                // Face and reduction order is physical key order regardless
                // of worker count and changing in-memory patch addresses.
                for t in alert.place[k]
                    .iter()
                    .flat_map(|&n| &work[n as usize].transfers)
                {
                    if t.owner {
                        d.moved_snow_m3 += t.moved;
                    }
                }
            }
            remaining -= step;
            d.snow_steps += 1;
            if !active {
                break;
            }
        }
    }
}
