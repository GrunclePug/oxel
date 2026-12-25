//! Gravity-driven snow sheet. A face donates one fraction of its geometrical
//! volume. That same fraction carries ice, retained liquid, sensible heat,
//! material reference point, loading history and both horizontal momenta.
use super::{Alert, Atlas, Diagnostics, Dynamics, Edge, Network, Patch, Pick};
use crate::{atlas::CellMask, ground::GroundCell};
use terrain_soil::native::snow::{self, broken, grown, Snow, GRAIN_M};
use terrain_soil::native::Flux;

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
fn lying(mut snow: Snow, dt: f64) -> Snow {
    if super::hardly_moves(snow.velocity, dt) {
        snow.velocity = [0.; 2];
    }
    snow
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
// Everything here goes by the busy sheets of the alert, but for `ends`.
#[derive(Default)]
pub(super) struct Solver {
    work: Vec<PatchStep>,
    requested: Vec<Vec<f64>>,
    alert: Alert,
    /// By sheet whether the plan of the tiles has to follow what it does.
    ends: Vec<bool>,
}

#[derive(Default)]
struct PatchStep {
    edges: Vec<(u32, Edge)>,
    lookup: Vec<u16>,
    cells: Vec<CellStep>,
    transfers: Vec<Transfer>,
    rate: f64,
}
#[derive(Default)]
struct CellStep {
    i: usize,
    stress: terrain_soil::native::Change,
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

    fn fluxes(&mut self, k: usize, map: &Atlas, net: &Network, dt: f64, amounts: &mut Vec<f64>) {
        if self.edges.is_empty() {
            return;
        }
        let len = map.sheet(k).data.len();
        self.lookup.resize(len, u16::MAX);
        self.lookup.fill(u16::MAX);
        amounts.resize(len, 0.);
        amounts.fill(0.);
        for (id, e) in &self.edges {
            let s = net.span(*id);
            let a = map.sheet(s.a);
            let b = map.sheet(s.b);
            let (face, offset) = s.face(e);
            let [l, r] = [&a.data[e.a], &b.data[e.b]].map(|c| lying(pack(c), dt));
            let mut f = snow::flux_between(&l, &r, face, offset, dt);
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
            if s.a == k {
                snow::add_force(
                    &mut slot(&mut self.cells, &mut self.lookup, e.a).stress,
                    &l,
                    &r,
                    &f,
                    true,
                );
            }
            if s.b == k {
                snow::add_force(
                    &mut slot(&mut self.cells, &mut self.lookup, e.b).stress,
                    &l,
                    &r,
                    &f,
                    false,
                );
            }
            if f.volume == 0. {
                continue;
            }
            let (donor, from, receiver, to, sign) = if f.volume > 0. {
                (s.a, e.a, s.b, e.b, 1.)
            } else {
                (s.b, e.b, s.a, e.a, -1.)
            };
            if donor == k {
                amounts[from] += f.volume.abs();
            }
            self.transfers.push(Transfer {
                donor,
                from,
                to,
                receiver,
                offset: f.center_delta.map(|v| sign * v),
                requested: f.volume.abs(),
                owner: s.a == k,
                moved: 0.,
            });
        }
    }

    fn transport(
        &mut self,
        k: usize,
        map: &Atlas,
        net: &Network,
        dt: f64,
        requests: &[Vec<f64>],
        alert: &Alert,
    ) {
        let slot = |k: usize| alert.place[k].expect("a face of a busy sheet") as usize;
        if self.edges.is_empty() {
            return;
        }
        let patch = map.sheet(k);
        let awake = alert.cells[k];
        let area = patch.area();
        let mut complete = false;
        for t in &mut self.transfers {
            let donor = map.sheet(t.donor);
            let c = &donor.data[t.from];
            let total = requests[slot(t.donor)][t.from];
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
                    .add(c, take * (donor.area() / area), t.offset, broken());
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
                let f = snow::flux_between(&l, &r, face, offset, dt);
                for (t, i, first) in [(s.a, e.a, true), (s.b, e.b, false)] {
                    if t == k && moved.contains(i) {
                        let own = &mut self.cells[self.lookup[i] as usize].stress;
                        snow::add_force(own, &l, &r, &f, first);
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
                let bond = grown(c.env.snow_bond, rested, c.env.snow_temp_c);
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
            snow::advance_resolved(&old, &mut next, area, dt, slot.stress);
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

impl Dynamics {
    pub(super) fn slide_snow(&mut self, map: &mut Atlas, dt: f64, d: &mut Diagnostics) {
        d.snow_steps = 0;
        if !map.patches.iter().chain(&map.leaves).any(|t| t.snow_active) {
            return;
        }
        let count = map.patches.len();
        let net = &self.network;
        let Solver {
            work,
            requested,
            alert,
            ends,
        } = &mut self.snow;
        ends.resize(count + map.leaves.len(), false);
        let mut remaining = dt;
        while remaining > 0. {
            alert.rouse(map, net, |t| t.snow_active.then_some(&t.snow_released));
            let alert = &*alert;
            let busy = &alert.busy[..];
            if work.len() < busy.len() {
                work.resize_with(busy.len(), Default::default);
                requested.resize_with(busy.len(), Default::default);
            }
            let (work, requested) = (&mut work[..busy.len()], &mut requested[..busy.len()]);
            crate::workers::each(work, 8, |n, p| p.gather(busy[n], map, net, alert));
            let rate = work.iter().map(|p| p.rate).fold(0_f64, f64::max);
            let step = super::next_step(remaining, dt, rate, &mut d.cut_steps);
            crate::workers::zip_each(work, requested, |n, p, out| {
                p.fluxes(busy[n], map, net, step, out)
            });
            crate::workers::each(work, 4, |n, p| {
                p.transport(busy[n], map, net, step, requested, alert);
            });
            let (work, serial, now) = (&*work, map.serial, map.now);
            let settle = |k: usize, replan: &mut bool, t: &mut Patch| {
                let own = alert.place[k]
                    .map(|n| &work[n as usize])
                    .filter(|p| !p.edges.is_empty());
                *replan = if let Some(p) = own {
                    p.apply(t, serial, now, alert.cells[k])
                } else if std::mem::take(&mut t.snow_active) {
                    t.snow_released.fill(false);
                    t.split.is_none()
                } else {
                    false
                };
            };
            let (tiles, leaves) = ends.split_at_mut(count);
            crate::workers::zip_each(tiles, &mut map.patches, settle);
            crate::workers::zip_each(leaves, &mut map.leaves, |l, end, t| {
                settle(count + l, end, t)
            });
            let mut active = false;
            for k in net
                .tiles
                .iter()
                .copied()
                .chain(net.live.iter().map(|i| count + i))
            {
                active |= map.sheet(k).snow_active;
                map.replan |= ends[k];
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
